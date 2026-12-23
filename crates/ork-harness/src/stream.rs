//! What a CLI prints while it works without a person.

#[cfg(test)]
mod tests;
mod words;

use std::mem;

use serde_json::Value;

use crate::worker::Worker;
use words::{call, is_true, line, reason, text};

/// Something that a worker reports.
#[derive(Debug, Eq, PartialEq)]
pub enum News {
    /// What the model thinks before or between its answers.
    Thought(String),
    Said(String),
    /// It uses a tool.
    Did(String),
    /// A tool refused, or did not work.
    Failed(String),
}

/// Reads what a worker prints in one turn, line by line.
#[derive(Debug)]
pub struct Stream {
    worker: Worker,
    session: Option<String>,
    /// True once the model answers. Before that the session may not know what it was told.
    has_begun: bool,
    /// What it has said since it last used a tool. For a CLI that does not mark it, this is the answer.
    said: String,
    /// The start of a text that comes in parts.
    part: String,
    /// The start of a thought that comes in parts.
    thought: String,
    /// The answer, or why there is none. What the CLI says last counts, because it may try again.
    end: Option<Result<String, String>>,
    gave_up: bool,
}

impl Stream {
    pub fn new(worker: Worker) -> Self {
        Self {
            worker,
            session: None,
            has_begun: false,
            said: String::new(),
            part: String::new(),
            thought: String::new(),
            end: None,
            gave_up: false,
        }
    }

    /// What the CLI calls the session, once a later turn can go on with it.
    pub fn session(&self) -> Option<&str> {
        self.session.as_deref().filter(|_| self.has_begun)
    }

    /// What the CLI calls the session, as soon as the stream has named it.
    pub fn session_id(&self) -> Option<&str> {
        self.session.as_deref()
    }

    /// Reads a line. One that makes no sense is no news, because a newer version may print more.
    pub fn read(&mut self, line: &str) -> Vec<News> {
        let Ok(message) = serde_json::from_str::<Value>(line) else {
            return Vec::new();
        };
        let mut news = match self.worker {
            Worker::ClaudeCode => self.claude_code(&message),
            Worker::Codex => self.codex(&message),
            Worker::Antigravity => self.antigravity(&message),
            Worker::OpenCode => self.opencode(&message),
            Worker::Kiro => self.kiro(&message),
        };
        news.retain(
            |it| !matches!(it, News::Said(text) | News::Thought(text) if text.trim().is_empty()),
        );
        self.has_begun |= !news.is_empty();
        for it in &news {
            match it {
                News::Said(text) if self.said.is_empty() => self.said.clone_from(text),
                News::Said(text) => self.said = format!("{}\n\n{text}", self.said),
                News::Did(_) => self.said.clear(),
                News::Thought(_) | News::Failed(_) => {}
            }
        }
        news
    }

    /// True once the CLI has ended its turn with an answer. It can stay open after that.
    pub fn has_answer(&self) -> bool {
        matches!(&self.end, Some(Ok(answer)) if !answer.trim().is_empty())
    }

    /// True when the CLI has ended the turn because something was refused. The other CLIs tell their
    /// agent, and let it go on.
    pub fn gave_up(&self) -> bool {
        self.gave_up
    }

    /// The answer, or why there is none if the CLI has said why.
    pub fn finish(self) -> Result<String, Option<String>> {
        match self.end {
            Some(Ok(answer)) if !answer.trim().is_empty() => Ok(answer),
            Some(Err(reason)) if !reason.is_empty() => Err(Some(reason)),
            _ => Err(None),
        }
    }

    fn meet(&mut self, session: &str) {
        if self.session.is_none() && !session.is_empty() {
            self.session = Some(session.to_owned());
        }
    }

    fn claude_code(&mut self, message: &Value) -> Vec<News> {
        self.meet(text(message, "session_id"));
        let from = text(message, "type");
        if from == "result" {
            let result = text(message, "result").to_owned();
            self.end = Some(match text(message, "subtype") {
                "success" if !is_true(message, "is_error") => Ok(result),
                _ if !result.is_empty() => Err(result),
                kind => Err(format!("{kind} {}", line(message.get("errors")))),
            });
        }
        // What a sub-agent says is meant for the agent that started it. What the CLI says in place of
        // the model comes again in the result.
        let is_own = message.get("parent_tool_use_id").is_none_or(Value::is_null)
            && message.pointer("/message/model") != Some(&"<synthetic>".into());
        let news = |item: &Value| match (from, text(item, "type")) {
            ("assistant", "thinking") if is_own => {
                Some(News::Thought(text(item, "thinking").to_owned()))
            }
            ("assistant", "text") if is_own => Some(News::Said(text(item, "text").to_owned())),
            ("assistant", "tool_use") => {
                let call = call(text(item, "name"), item.get("input"));
                Some(News::Did(call))
            }
            ("user", "tool_result") if is_true(item, "is_error") => {
                Some(News::Failed(line(item.get("content"))))
            }
            _ => None,
        };
        let items = message.pointer("/message/content");
        let items = items.and_then(Value::as_array).into_iter().flatten();
        items.filter_map(news).collect()
    }

    fn codex(&mut self, message: &Value) -> Vec<News> {
        self.meet(text(message, "thread_id"));
        let item = message.get("item").unwrap_or(&Value::Null);
        let kind = text(item, "type");
        match text(message, "type") {
            "turn.completed" => self.end = Some(Ok(mem::take(&mut self.said))),
            // It says this as well when it is about to try again.
            "error" => self.end = Some(Err(reason(text(message, "message")))),
            "turn.failed" => {
                let error = message.pointer("/error/message").and_then(Value::as_str);
                self.end = Some(Err(reason(error.unwrap_or_default())));
            }
            "item.started" if !matches!(kind, "agent_message" | "reasoning" | "tool_call") => {
                let subject = ["command", "changes", "query", "server", "tool", "arguments"];
                let subject = subject.into_iter().filter_map(|field| item.get(field));
                return vec![News::Did(call(kind, Some(&subject.cloned().collect())))];
            }
            "item.completed" if kind == "reasoning" => {
                return vec![News::Thought(codex_thought(item))];
            }
            "item.completed" if kind == "agent_message" => {
                return vec![News::Said(text(item, "text").to_owned())];
            }
            "item.completed" if matches!(text(item, "status"), "failed" | "declined") => {
                let reason = item.get("aggregated_output").or_else(|| item.get("error"));
                return vec![News::Failed(line(reason))];
            }
            _ => {}
        }
        Vec::new()
    }

    fn antigravity(&mut self, message: &Value) -> Vec<News> {
        self.meet(text(message, "conversation_id"));
        let mut out = Vec::new();
        if let Some(result) = message.get("result") {
            out.push(News::Thought(mem::take(&mut self.thought)));
            let is_success = text(result, "status") == "SUCCESS";
            // It gives up when something is refused that no rule is about, and calls that a success. Its
            // response is then what the agent said before it tried.
            let denied = result.get("denied_actions");
            let denied = denied.filter(|_| is_success && self.said.is_empty());
            self.gave_up = denied.is_some();
            self.end = Some(match denied {
                Some(denied) => Err(format!("it was refused {}", line(Some(denied)))),
                None if is_success => Ok(text(result, "response").to_owned()),
                None => Err(text(result, "error").to_owned()),
            });
        }
        let step = message.get("step_update").unwrap_or(&Value::Null);
        let thought_delta =
            non_empty(step, "thinking_delta").or_else(|| non_empty(step, "thought_delta"));
        let whole_thought = non_empty(step, "thought").or_else(|| non_empty(step, "thinking"));
        if let Some(delta) = thought_delta {
            self.thought.push_str(delta);
        } else if let Some(whole) = whole_thought.filter(|_| self.thought.is_empty()) {
            self.thought.push_str(whole);
        }
        let reply_delta = text(step, "text_delta");
        if !reply_delta.is_empty() {
            out.push(News::Thought(mem::take(&mut self.thought)));
            self.part.push_str(reply_delta);
        }
        let about = |path| step.pointer(path);
        match (text(step, "step_type"), text(step, "state")) {
            ("thinking" | "thought" | "agent_thought", "DONE") => {
                out.push(News::Thought(mem::take(&mut self.thought)));
            }
            (_, "" | "DONE") if thought_delta.is_none() && whole_thought.is_some() => {
                out.push(News::Thought(mem::take(&mut self.thought)));
            }
            ("tool", "ACTIVE") => {
                out.push(News::Thought(mem::take(&mut self.thought)));
                let call = call(text(step, "tool_name"), about("/tool_info/parameters"));
                out.push(News::Did(call));
            }
            ("tool", "ERROR") => {
                out.push(News::Thought(mem::take(&mut self.thought)));
                out.push(News::Failed(line(about("/tool_info/error/message"))));
            }
            ("agent_response", "DONE") => {
                out.push(News::Thought(mem::take(&mut self.thought)));
                out.push(News::Said(mem::take(&mut self.part)));
            }
            _ => {}
        }
        out
    }

    fn opencode(&mut self, message: &Value) -> Vec<News> {
        self.meet(text(message, "sessionID"));
        let part = message.get("part").unwrap_or(&Value::Null);
        match text(message, "type") {
            // It reports a tool only when that has ended, so this comes long before any news.
            "step_start" => {
                self.has_begun = true;
                Vec::new()
            }
            "reasoning" => vec![News::Thought(text(part, "text").to_owned())],
            "text" => vec![News::Said(text(part, "text").to_owned())],
            "tool_use" => {
                let call = call(text(part, "tool"), part.pointer("/state/input"));
                let error = part.pointer("/state/error");
                let failed = error.map(|error| News::Failed(line(Some(error))));
                [News::Did(call)].into_iter().chain(failed).collect()
            }
            // The CLI goes on by itself after a step that was cut off at its limit. It does so after an
            // empty step as well, but that ends like the last one, so what was said before it is kept.
            "step_finish" if !matches!(text(part, "reason"), "tool-calls" | "length") => {
                self.end = Some(Ok(self.said.clone()));
                Vec::new()
            }
            "error" => {
                self.end = Some(Err(line(message.pointer("/error/message"))));
                Vec::new()
            }
            _ if text(part, "type") == "reasoning" => {
                vec![News::Thought(text(part, "text").to_owned())]
            }
            _ => Vec::new(),
        }
    }

    fn kiro(&mut self, message: &Value) -> Vec<News> {
        let data = message.get("data").unwrap_or(&Value::Null);
        self.meet(text(data, "sessionId"));
        let update = data.get("update").unwrap_or(&Value::Null);
        let chunk = || {
            update
                .pointer("/content/text")
                .and_then(Value::as_str)
                .unwrap_or_default()
        };
        let news = match (text(message, "type"), text(update, "sessionUpdate")) {
            ("runError", _) => {
                self.end = Some(Err(text(data, "message").to_owned()));
                None
            }
            ("runFinished", _) => {
                let stop = text(data, "stopReason");
                let answer = kiro_answer(&self.said, &self.part);
                self.end = Some(match text(data, "status") {
                    "success" if stop == "end_turn" => Ok(answer),
                    "success" => Err(format!("its answer was cut off: {stop}")),
                    status => Err(format!("{status} {stop}")),
                });
                None
            }
            (_, "tool_call") => {
                let call = call(text(update, "title"), update.get("rawInput"));
                Some(News::Did(call))
            }
            (_, "tool_call_update") if text(update, "status") == "failed" => {
                Some(News::Failed(line(update.get("content"))))
            }
            (_, "agent_thought_chunk") => {
                let said = News::Said(mem::take(&mut self.part));
                self.thought.push_str(chunk());
                self.has_begun = true;
                return vec![said];
            }
            (_, "agent_message_chunk") => {
                let thought = News::Thought(mem::take(&mut self.thought));
                self.part.push_str(chunk());
                self.has_begun = true;
                return vec![thought];
            }
            _ => return Vec::new(),
        };
        // Nothing marks the end of a thought or a text. Each is over when something else happens.
        let thought = News::Thought(mem::take(&mut self.thought));
        let said = News::Said(mem::take(&mut self.part));
        [thought, said].into_iter().chain(news).collect()
    }
}

fn non_empty<'a>(value: &'a Value, field: &str) -> Option<&'a str> {
    let text = text(value, field);
    (!text.is_empty()).then_some(text)
}

fn codex_thought(item: &Value) -> String {
    let direct = text(item, "text");
    if !direct.trim().is_empty() {
        return direct.to_owned();
    }
    let summary = item.get("summary").and_then(Value::as_array);
    let parts: Vec<&str> = summary
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.as_str().or_else(|| non_empty(entry, "text")))
        .filter(|part| !part.trim().is_empty())
        .collect();
    parts.join("\n\n")
}

fn kiro_answer(said: &str, part: &str) -> String {
    match (said.is_empty(), part.trim().is_empty()) {
        (true, _) => part.to_owned(),
        (_, true) => said.to_owned(),
        (false, false) => format!("{said}\n\n{part}"),
    }
}
