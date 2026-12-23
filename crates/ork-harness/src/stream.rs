//! What a CLI prints while it works without a person.

mod words;

use std::mem;

use serde_json::Value;

use crate::worker::Worker;
use words::{call, is_true, line, reason, text};

/// Something that a worker reports.
#[derive(Debug, Eq, PartialEq)]
pub enum News {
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
    /// The answer, or why there is none. What the CLI says last counts, because it may try again.
    end: Option<Result<String, String>>,
}

impl Stream {
    pub fn new(worker: Worker) -> Self {
        Self {
            worker,
            session: None,
            has_begun: false,
            said: String::new(),
            part: String::new(),
            end: None,
        }
    }

    /// What the CLI calls the session, once a later turn can go on with it.
    pub fn session(&self) -> Option<&str> {
        self.session.as_deref().filter(|_| self.has_begun)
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
        news.retain(|it| !matches!(it, News::Said(text) if text.trim().is_empty()));
        self.has_begun |= !news.is_empty();
        for it in &news {
            match it {
                News::Said(text) if self.said.is_empty() => self.said.clone_from(text),
                News::Said(text) => self.said = format!("{}\n\n{text}", self.said),
                News::Did(_) => self.said.clear(),
                News::Failed(_) => {}
            }
        }
        news
    }

    /// True once the CLI has ended its turn with an answer. It can stay open after that.
    pub fn has_answer(&self) -> bool {
        matches!(&self.end, Some(Ok(answer)) if !answer.trim().is_empty())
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
        if let Some(result) = message.get("result") {
            let answer = text(result, "response").to_owned();
            self.end = Some(
                match (text(result, "status"), result.get("denied_actions")) {
                    // It gives up when something is refused that no rule is about.
                    ("SUCCESS", Some(denied)) if answer.is_empty() => {
                        Err(format!("it was refused {}", line(Some(denied))))
                    }
                    ("SUCCESS", _) => Ok(answer),
                    _ => Err(text(result, "error").to_owned()),
                },
            );
        }
        let step = message.get("step_update").unwrap_or(&Value::Null);
        self.part.push_str(text(step, "text_delta"));
        let about = |path| step.pointer(path);
        match (text(step, "step_type"), text(step, "state")) {
            ("tool", "ACTIVE") => {
                let call = call(text(step, "tool_name"), about("/tool_info/parameters"));
                vec![News::Did(call)]
            }
            ("tool", "ERROR") => vec![News::Failed(line(about("/tool_info/error/message")))],
            ("agent_response", "DONE") => vec![News::Said(mem::take(&mut self.part))],
            _ => Vec::new(),
        }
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
            _ => Vec::new(),
        }
    }

    fn kiro(&mut self, message: &Value) -> Vec<News> {
        let data = message.get("data").unwrap_or(&Value::Null);
        self.meet(text(data, "sessionId"));
        let update = data.get("update").unwrap_or(&Value::Null);
        let news = match (text(message, "type"), text(update, "sessionUpdate")) {
            ("runError", _) => {
                self.end = Some(Err(text(data, "message").to_owned()));
                None
            }
            ("runFinished", _) => {
                let stop = text(data, "stopReason");
                self.end = Some(match text(data, "status") {
                    "success" if stop == "end_turn" => Ok(self.part.clone()),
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
            (_, "agent_message_chunk") => {
                let part = update.pointer("/content/text").and_then(Value::as_str);
                self.part.push_str(part.unwrap_or_default());
                self.has_begun = true;
                return Vec::new();
            }
            _ => return Vec::new(),
        };
        // Nothing marks the end of a text. It is over when something else happens.
        let said = News::Said(mem::take(&mut self.part));
        [said].into_iter().chain(news).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::{News, Stream};
    use crate::Worker;

    /// What someone who follows along sees, and how the turn ends.
    fn read(worker: Worker, lines: &str) -> (Vec<String>, Result<String, Option<String>>) {
        let mut stream = Stream::new(worker);
        let news = lines.lines().flat_map(|line| stream.read(line));
        let news = news.map(|it| match it {
            News::Said(text) => text,
            News::Did(call) => format!("- {call}"),
            News::Failed(reason) => format!("! {reason}"),
        });
        let news: Vec<_> = news.collect();
        assert_eq!(stream.session(), (!news.is_empty()).then_some("s-1"));
        (news, stream.finish())
    }

    #[test]
    fn claude_code_marks_its_answer() {
        let (news, end) = read(
            Worker::ClaudeCode,
            r#"{"type":"system","subtype":"init","session_id":"s-1","model":"claude-small"}
not json
{"type":"assistant","message":{"content":[{"type":"thinking","thinking":""},{"type":"text","text":"I look."}]}}
{"type":"assistant","message":{"content":[{"type":"tool_use","name":"Read","input":{"limit":5,"file_path":"/a.txt"}}]}}
{"type":"user","message":{"content":[{"type":"tool_result","content":[{"type":"text","text":"No such\nfile"}],"is_error":true}]}}
{"type":"user","message":{"content":[{"type":"tool_result","content":"fine"}]}}
{"type":"assistant","parent_tool_use_id":"t-1","message":{"content":[{"type":"text","text":"from a sub-agent"}]}}
{"type":"assistant","message":{"content":[{"type":"text","text":"There is none."}]}}
{"type":"result","subtype":"success","is_error":false,"result":"There is none."}"#,
        );
        assert_eq!(
            news,
            [
                "I look.", "- Read /a.txt", "! No such file", "There is none."
            ]
        );
        assert_eq!(end, Ok("There is none.".to_owned()));
    }

    #[test]
    fn claude_code_says_why_there_is_no_answer() {
        let (news, end) = read(
            Worker::ClaudeCode,
            r#"{"type":"assistant","session_id":"s-1","message":{"model":"<synthetic>","content":[{"type":"text","text":"No such model."}]}}
{"type":"result","subtype":"success","is_error":true,"result":"No such model."}"#,
        );
        assert_eq!(news, [""; 0]);
        assert_eq!(end, Err(Some("No such model.".to_owned())));
        let (_, end) = read(
            Worker::ClaudeCode,
            r#"{"type":"result","session_id":"s-1","subtype":"error_max_turns","is_error":true,"errors":["too many"]}"#,
        );
        assert_eq!(end, Err(Some("error_max_turns too many".to_owned())));
    }

    #[test]
    fn the_answer_of_codex_is_what_it_says_after_its_last_command() {
        let (news, end) = read(
            Worker::Codex,
            r#"{"type":"thread.started","thread_id":"s-1"}
{"type":"item.completed","item":{"type":"error","message":"a mere warning"}}
{"type":"item.completed","item":{"type":"agent_message","text":"I look."}}
{"type":"item.started","item":{"type":"tool_call","tool":"exec"}}
{"type":"item.started","item":{"id":"i-1","type":"command_execution","command":"cat a.txt","status":"in_progress"}}
{"type":"item.completed","item":{"id":"i-1","type":"command_execution","command":"cat a.txt","aggregated_output":"No such file\n","status":"failed"}}
{"type":"item.started","item":{"id":"i-2","type":"file_change","changes":[{"path":"/b.txt","kind":"add"}],"status":"in_progress"}}
{"type":"error","message":"Reconnecting... 2/5"}
{"type":"item.completed","item":{"type":"agent_message","text":"There is none."}}
{"type":"item.completed","item":{"type":"agent_message","text":"I made one."}}
{"type":"turn.completed","usage":{}}"#,
        );
        assert_eq!(
            news,
            [
                "I look.",
                "- command_execution cat a.txt",
                "! No such file",
                "- file_change add /b.txt",
                "There is none.",
                "I made one.",
            ]
        );
        assert_eq!(end, Ok("There is none.\n\nI made one.".to_owned()));
    }

    #[test]
    fn codex_can_pass_on_an_error_as_json() {
        let (_, end) = read(
            Worker::Codex,
            r#"{"type":"thread.started","thread_id":"s-1"}
{"type":"item.completed","item":{"type":"agent_message","text":"I look."}}
{"type":"turn.failed","error":{"message":"{\"error\":{\"message\":\"No such effort.\"}}"}}"#,
        );
        assert_eq!(end, Err(Some("No such effort.".to_owned())));
        let (_, end) = read(
            Worker::Codex,
            r#"{"type":"thread.started","thread_id":"s-1"}
{"type":"item.completed","item":{"type":"agent_message","text":"I look, and am killed."}}"#,
        );
        assert_eq!(end, Err(None));
    }

    #[test]
    fn antigravity_sends_its_texts_in_parts() {
        let (news, end) = read(
            Worker::Antigravity,
            r#"{"event":"init","conversation_id":"s-1","init":{"model":"gemini-low"}}
{"event":"step_update","step_update":{"state":"DONE","step_type":"agent_response"}}
{"event":"step_update","step_update":{"state":"ACTIVE","step_type":"tool","tool_name":"write_file","tool_info":{"parameters":{"Path":"/b.txt"}}}}
{"event":"step_update","step_update":{"state":"ERROR","step_type":"tool","tool_name":"write_file","tool_info":{"error":{"type":"TOOL_ERROR","message":"denied"}}}}
{"event":"step_update","step_update":{"state":"ACTIVE","step_type":"agent_response","text_delta":"I may "}}
{"event":"step_update","step_update":{"state":"DONE","step_type":"agent_response","text_delta":"not."}}
{"event":"result","result":{"status":"SUCCESS","response":"I may not."}}"#,
        );
        assert_eq!(news, ["- write_file /b.txt", "! denied", "I may not."]);
        assert_eq!(end, Ok("I may not.".to_owned()));
    }

    #[test]
    fn antigravity_can_call_nothing_a_success() {
        let (_, end) = read(
            Worker::Antigravity,
            r#"{"event":"init","conversation_id":"s-1"}
{"event":"result","result":{"status":"SUCCESS","response":"","denied_actions":[{"action":"write_file"}]}}"#,
        );
        assert_eq!(end, Err(Some("it was refused write_file".to_owned())));
        let (_, end) = read(
            Worker::Antigravity,
            r#"{"event":"init","conversation_id":"s-1"}
{"event":"result","result":{"status":"ERROR","response":"","error":"no such model"}}"#,
        );
        assert_eq!(end, Err(Some("no such model".to_owned())));
    }

    #[test]
    fn opencode_ends_with_a_step_that_calls_no_tool() {
        let (news, end) = read(
            Worker::OpenCode,
            r#"{"type":"text","sessionID":"s-1","part":{"text":"I look."}}
{"type":"tool_use","sessionID":"s-1","part":{"tool":"read","state":{"status":"error","input":{"path":"/a.txt"},"error":"denied"}}}
{"type":"step_finish","sessionID":"s-1","part":{"reason":"tool-calls"}}
{"type":"text","sessionID":"s-1","part":{"text":"I may not."}}
{"type":"step_finish","sessionID":"s-1","part":{"reason":"stop"}}"#,
        );
        assert_eq!(news, ["I look.", "- read /a.txt", "! denied", "I may not."]);
        assert_eq!(end, Ok("I may not.".to_owned()));
        let (_, end) = read(
            Worker::OpenCode,
            r#"{"type":"error","sessionID":"s-1","error":{"type":"provider.no-route","message":"no such model"}}"#,
        );
        assert_eq!(end, Err(Some("no such model".to_owned())));
    }

    #[test]
    fn opencode_goes_on_after_a_step_that_was_cut_off() {
        let half = r#"{"type":"text","sessionID":"s-1","part":{"text":"The first half."}}
{"type":"step_finish","sessionID":"s-1","part":{"reason":"length"}}"#;
        assert_eq!(read(Worker::OpenCode, half).1, Err(None));
        let rest = r#"{"type":"text","sessionID":"s-1","part":{"text":"The second half."}}"#;
        let stop = r#"{"type":"step_finish","sessionID":"s-1","part":{"reason":"stop"}}"#;
        // In the second one, a step without a word comes between the two.
        for lines in [&[half, rest, stop][..], &[half, stop, rest, stop]] {
            let (_, end) = read(Worker::OpenCode, &lines.join("\n"));
            assert_eq!(end, Ok("The first half.\n\nThe second half.".to_owned()));
        }
    }

    #[test]
    fn opencode_begins_before_it_reports_a_tool() {
        let mut stream = Stream::new(Worker::OpenCode);
        let news = stream.read(r#"{"type":"step_start","sessionID":"s-1","part":{}}"#);
        assert_eq!((news, stream.session()), (Vec::new(), Some("s-1")));
    }

    #[test]
    fn a_text_of_kiro_ends_where_something_else_begins() {
        let (news, end) = read(
            Worker::Kiro,
            r#"{"type":"runStarted","data":{"engine":"v3"}}
{"type":"sessionUpdate","data":{"sessionId":"s-1","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"I "}}}}
{"type":"sessionUpdate","data":{"sessionId":"s-1","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"look."}}}}
{"type":"sessionUpdate","data":{"sessionId":"s-1","update":{"sessionUpdate":"tool_call","title":"Read File","rawInput":{"path":"/a.txt","limit":null}}}}
{"type":"sessionUpdate","data":{"sessionId":"s-1","update":{"sessionUpdate":"tool_call_update","status":"failed","content":[{"type":"content","content":{"type":"text","text":"denied"}}]}}}
{"type":"sessionUpdate","data":{"sessionId":"s-1","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"I may not."}}}}
{"type":"runFinished","data":{"sessionId":"s-1","status":"success","stopReason":"end_turn"}}"#,
        );
        let expected = ["I look.", "- Read File /a.txt", "! denied", "I may not."];
        assert_eq!(news, expected);
        assert_eq!(end, Ok("I may not.".to_owned()));
        let (news, end) = read(
            Worker::Kiro,
            r#"{"type":"sessionUpdate","data":{"sessionId":"s-1","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"I look, and"}}}}
{"type":"runError","data":{"sessionId":"s-1","stage":"interrupted","message":"a signal"}}"#,
        );
        assert_eq!(news, ["I look, and"]);
        assert_eq!(end, Err(Some("a signal".to_owned())));
        let line = r#"{"type":"runFinished","data":{"status":"error","stopReason":"refusal"}}"#;
        let (_, end) = read(Worker::Kiro, line);
        assert_eq!(end, Err(Some("error refusal".to_owned())));
    }

    #[test]
    fn kiro_can_call_a_part_of_an_answer_a_success() {
        let (news, end) = read(
            Worker::Kiro,
            r#"{"type":"sessionUpdate","data":{"sessionId":"s-1","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"The first half of the ans"}}}}
{"type":"runFinished","data":{"sessionId":"s-1","status":"success","stopReason":"max_tokens","finalText":"The first half of the ans","finalTextTruncated":false}}"#,
        );
        assert_eq!(news, ["The first half of the ans"]);
        let reason = "its answer was cut off: max_tokens";
        assert_eq!(end, Err(Some(reason.to_owned())));
    }

    #[test]
    fn a_call_does_not_say_its_name_twice() {
        let line = r#"{"type":"sessionUpdate","data":{"sessionId":"s-1","update":{"sessionUpdate":"tool_call","title":"Print hi to confirm the shell works","kind":"execute","rawInput":{"command":"echo hi","description":"Print hi to confirm the shell works"}}}}"#;
        let (news, _) = read(Worker::Kiro, line);
        assert_eq!(news, ["- Print hi to confirm the shell works echo hi"]);
    }

    #[test]
    fn a_long_call_is_cut() {
        let command = "long ".repeat(100);
        let line = format!(
            r#"{{"type":"assistant","session_id":"s-1","message":{{"content":[{{"type":"tool_use","name":"Bash","input":{{"command":"{command}"}}}}]}}}}"#
        );
        let (news, _) = read(Worker::ClaudeCode, &line);
        let expected = format!("- Bash {}...", "long ".repeat(40));
        assert_eq!(news, [expected]);
    }
}
