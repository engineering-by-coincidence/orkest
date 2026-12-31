//! How a CLI is opened with a task for a person who looks on and can type to it.

use std::collections::BTreeMap;
use std::path::Path;

use serde_json::json;

use crate::turn::{ANTIGRAVITY_WORKS, KIRO_WORKS, OPENCODE_WORKS};
use crate::worker::{Launcher, Worker};
use crate::{Harness, servers};

/// It takes variables away and then becomes the program, which so keeps the process that was started.
const ENV: &str = "/usr/bin/env";

/// What a session begins with.
#[derive(Clone, Copy, Debug)]
pub struct Opening<'a> {
    pub model: &'a str,
    pub effort: Option<&'a str>,
    pub text: &'a str,
    /// The program that its agent sends mail with.
    pub ork: &'a Path,
    /// Where it works. It is absolute and has no links in it.
    pub directory: &'a Path,
    /// True when it asks nobody before it acts, because its user has allowed that.
    pub yolo: bool,
}

/// What a terminal has to run for it. Another process starts that, so its variables are not ours.
#[derive(Debug, Eq, PartialEq)]
pub struct Opened {
    pub argv: Vec<String>,
    pub variables: BTreeMap<String, String>,
}

impl Launcher {
    /// The command for a session that works in the automatic mode of its CLI and with the same limits as a
    /// turn without a person. What that mode does not allow is a question to its user, and no option here
    /// answers one: not whether to trust a folder either. Only with `yolo` it goes ahead with everything.
    pub fn open(&self, opening: &Opening<'_>) -> Opened {
        let mut variables = self.own_variables();
        let mut argv = vec![ENV.to_owned()];
        for name in self.unwanted() {
            if !variables.contains_key(&name) {
                argv.extend(["-u".to_owned(), name]);
            }
        }
        argv.push(self.program.to_string_lossy().into_owned());
        argv.extend(arguments(self.worker, opening));
        if self.worker == Worker::OpenCode {
            let config = opencode_config(opening);
            variables.insert("OPENCODE_CONFIG_CONTENT".to_owned(), config);
        }
        Opened { argv, variables }
    }

    /// What leads to the home with its login, if that is not the usual one.
    fn own_variables(&self) -> BTreeMap<String, String> {
        let home = self.home.as_deref();
        let place = match self.worker {
            Worker::OpenCode => home.and_then(Path::parent),
            _ => home,
        };
        let place = place.map(|it| it.to_string_lossy().into_owned());
        let variable = self.place_variable().map(str::to_owned);
        variable.zip(place).into_iter().collect()
    }

    fn place_variable(&self) -> Option<&'static str> {
        match self.worker {
            Worker::OpenCode => Some("XDG_DATA_HOME"),
            worker => worker.home_variable(),
        }
    }

    /// The variables that whoever starts the terminal could have, and that would lead to another
    /// session or another account.
    fn unwanted(&self) -> Vec<String> {
        let without = self.without.iter().map(|it| it.to_string_lossy());
        let mut names: Vec<_> = without.map(std::borrow::Cow::into_owned).collect();
        let of_a_session = Harness::ALL.into_iter().map(Harness::session_variable);
        let of_an_account = self.worker.key_variables().iter().copied();
        let others = of_a_session
            .chain(of_an_account)
            .chain(self.place_variable());
        names.extend(others.map(str::to_owned));
        names.sort_unstable();
        names.dedup();
        names
    }
}

fn arguments(worker: Worker, opening: &Opening<'_>) -> Vec<String> {
    let Opening {
        model,
        effort,
        text,
        ork,
        directory,
        yolo,
    } = *opening;
    let with_effort = |option: &str| {
        let effort = effort.map(|effort| [option.to_owned(), effort.to_owned()]);
        effort.into_iter().flatten()
    };
    let words = |words: &[&str]| words.iter().map(|it| (*it).to_owned()).collect::<Vec<_>>();
    match worker {
        // With any settings it reports its status to Herdr, even if its own ones turn titles off. What ork
        // tells its agent names the tools of ork.
        Worker::ClaudeCode => {
            let own = servers::alone(Harness::ClaudeCode, ork);
            let mut all = words(&["--mcp-config", &own, "--strict-mcp-config"]);
            all.extend(words(&["--settings", "{}", "--model", model]));
            all.extend(with_effort("--effort"));
            let mode = if yolo { "bypassPermissions" } else { "auto" };
            all.extend(words(&["--permission-mode", mode, "--", text]));
            all
        }
        // Sessions of the shared server have the variables of whoever started that.
        Worker::Codex => {
            let mut all = words(&["--no-daemon", "--disable", "apps", "--disable", "plugins"]);
            all.extend(words(&["--model", model]));
            if let Some(effort) = effort {
                let effort = format!("model_reasoning_effort=\"{effort}\"");
                all.extend(["-c".to_owned(), effort]);
            }
            let mode = if yolo {
                "--dangerously-bypass-approvals-and-sandbox"
            } else {
                "--approve-for-me"
            };
            all.extend(words(&[mode, "--", text]));
            all
        }
        Worker::Antigravity => {
            let mut all = words(&["--model", model]);
            all.extend(with_effort("--effort"));
            if yolo {
                // The option leaves the question about the folder. These settings are never saved.
                let settings = json!({
                    "permissions": { "deny": ["mcp(*)"] },
                    "trustedWorkspaces": [directory.to_string_lossy()],
                });
                let settings = settings.to_string();
                all.extend(words(&[
                    "--dangerously-skip-permissions",
                    "--settings",
                    &settings,
                ]));
            } else {
                all.extend(words(&["--mode", "auto", "--settings", ANTIGRAVITY_WORKS]));
            }
            all.extend(words(&["--prompt-interactive", text]));
            all
        }
        // Only its command `run` has options for the agent and the model. It never asks: what its rules do
        // not name is refused.
        Worker::OpenCode => words(&["--standalone", "--auto", "--prompt", text]),
        Worker::Kiro => {
            let mut all = words(&["chat", "--agent-engine", "v3", "--model", model]);
            all.extend(with_effort("--effort"));
            all.extend(words(&["--agent", "vibe"]));
            if yolo {
                all.extend(words(&["--trust-all-tools", "--trust-workspace"]));
            } else {
                all.extend(words(&[KIRO_WORKS]));
            }
            all.push(text.to_owned());
            all
        }
    }
}

/// What its agent may do is the same as without a person.
fn opencode_config(opening: &Opening<'_>) -> String {
    let effort = opening.effort.map(|effort| format!("#{effort}"));
    let model = opening.model.to_owned() + &effort.unwrap_or_default();
    let first = format!("{{\"model\":{},\"default_agent\":\"build\",", json!(model));
    OPENCODE_WORKS.replacen('{', &first, 1)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::path::{Path, PathBuf};

    use serde_json::Value;

    use super::{Opened, Opening};
    use crate::worker::{Launcher, Worker};

    fn open(worker: Worker, home: Option<&str>, effort: Option<&str>) -> Opened {
        open_with(worker, home, effort, false)
    }

    fn open_with(worker: Worker, home: Option<&str>, effort: Option<&str>, yolo: bool) -> Opened {
        let launcher = Launcher {
            worker,
            program: format!("/bin/{}", worker.program()).into(),
            without: vec!["CLAUDE_PID".into(), "ORK_RUN".into()],
            home: home.map(PathBuf::from),
        };
        launcher.open(&Opening {
            model: "m-1",
            effort,
            text: "-Fix it.",
            ork: Path::new("/bin/ork"),
            directory: Path::new("/work"),
            yolo,
        })
    }

    /// The words after the part that takes variables away.
    fn words(opened: &Opened, worker: Worker) -> String {
        let program = format!("/bin/{}", worker.program());
        let start = opened.argv.iter().position(|it| *it == program).unwrap();
        opened.argv[start + 1..].join(" ")
    }

    #[test]
    fn each_harness_begins_with_the_task_and_the_limits_of_a_run_without_a_pane() {
        let trusted = "--trust-tools=fs_read,grep,glob,fs_write,shell";
        let no_mcp = r#"{"permissions":{"deny":["mcp(*)"]}}"#;
        let own = r#"{"mcpServers":{"ork":{"args":["mcp","claude-code"],"command":"/bin/ork"}}}"#;
        for (worker, expected) in [
            (
                Worker::ClaudeCode,
                format!(
                    "--mcp-config {own} --strict-mcp-config --settings {{}} --model m-1 --effort high \
                     --permission-mode auto -- -Fix it."
                ),
            ),
            (
                Worker::Codex,
                "--no-daemon --disable apps --disable plugins --model m-1 \
                 -c model_reasoning_effort=\"high\" --approve-for-me -- -Fix it."
                    .to_owned(),
            ),
            (
                Worker::Antigravity,
                format!(
                    "--model m-1 --effort high --mode auto --settings {no_mcp} --prompt-interactive -Fix it."
                ),
            ),
            (
                Worker::OpenCode,
                "--standalone --auto --prompt -Fix it.".to_owned(),
            ),
            (
                Worker::Kiro,
                format!(
                    "chat --agent-engine v3 --model m-1 --effort high --agent vibe {trusted} -Fix it."
                ),
            ),
        ] {
            let opened = open(worker, None, Some("high"));
            assert_eq!(words(&opened, worker), expected);
            assert_eq!(opened.argv.last().unwrap(), "-Fix it.");
            let without = words(&open(worker, None, None), worker);
            assert!(!without.contains("effort"), "{without}");
        }
    }

    #[test]
    fn no_harness_is_told_to_skip_its_questions_unless_the_user_allows_that() {
        for worker in Worker::ALL {
            let opened = open(worker, None, Some("high"));
            let all = format!("{opened:?}").to_lowercase();
            for word in [
                "dangerously", "bypass", "yolo", "skip", "trust-workspace", "trust-all",
            ] {
                assert!(!all.contains(word), "{word}: {all}");
            }
        }
        for (worker, with, without) in [
            (
                Worker::ClaudeCode,
                "--permission-mode bypassPermissions -- -Fix it.",
                "auto",
            ),
            (
                Worker::Codex,
                "--dangerously-bypass-approvals-and-sandbox -- -Fix it.",
                "--approve-for-me",
            ),
            (
                Worker::Antigravity,
                r#"--dangerously-skip-permissions --settings {"permissions":{"deny":["mcp(*)"]},"trustedWorkspaces":["/work"]} --prompt"#,
                "--mode auto",
            ),
            (Worker::OpenCode, "--auto --prompt -Fix it.", "yolo"),
            (
                Worker::Kiro,
                "--agent vibe --trust-all-tools --trust-workspace -Fix it.",
                "--trust-tools",
            ),
        ] {
            let words = words(&open_with(worker, None, None, true), worker);
            assert!(words.contains(with), "{words}");
            assert!(!words.contains(without), "{words}");
        }
    }

    #[test]
    fn a_terminal_takes_no_session_and_no_account_from_whoever_starts_it() {
        for (worker, home, own, unwanted) in [
            (
                Worker::ClaudeCode,
                "/h/.claude-2",
                ("CLAUDE_CONFIG_DIR", "/h/.claude-2"),
                "ANTHROPIC_API_KEY",
            ),
            (
                Worker::Codex,
                "/h/.codex-2",
                ("CODEX_HOME", "/h/.codex-2"),
                "CODEX_API_KEY",
            ),
            (
                Worker::OpenCode,
                "/h/data/opencode",
                ("XDG_DATA_HOME", "/h/data"),
                "OPENROUTER_API_KEY",
            ),
        ] {
            let taken_away = |opened: &Opened, name: &str| {
                let mut pairs = opened.argv.windows(2);
                pairs.any(|pair| pair[0] == "-u" && pair[1] == name)
            };
            let other = open(worker, Some(home), None);
            assert_eq!(other.argv[0], "/usr/bin/env");
            assert_eq!(other.variables[own.0], own.1);
            assert!(!taken_away(&other, own.0), "{:?}", other.argv);
            let usual = open(worker, None, None);
            assert!(!usual.variables.contains_key(own.0));
            for name in [own.0, unwanted, "CLAUDE_PID", "ORK_RUN", "CODEX_SESSION_ID"] {
                assert!(taken_away(&usual, name), "{name}: {:?}", usual.argv);
            }
        }
    }

    #[test]
    fn opencode_gets_its_model_and_its_rules_in_its_configuration() {
        let opened = open(Worker::OpenCode, None, Some("high"));
        assert_eq!(
            opened.variables.keys().collect::<Vec<_>>(),
            ["OPENCODE_CONFIG_CONTENT"]
        );
        let config: BTreeMap<String, Value> =
            serde_json::from_str(&opened.variables["OPENCODE_CONFIG_CONTENT"]).unwrap();
        assert_eq!(config["model"], "m-1#high");
        assert_eq!(config["default_agent"], "build");
        assert_eq!(config["permission"]["*"], "deny");
        assert_eq!(config["permission"]["edit"], "allow");
    }
}
