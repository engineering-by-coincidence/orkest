//! ork models, with programs that answer as the real ones do.

use std::ffi::OsStr;

use serde_json::{Value, json};

use crate::support::Sandbox;

/// It answers on its standard output once it has been asked on its standard input.
const CLAUDE: &str = r#"case " $* " in
*' -p --input-format stream-json '*'--settings {"disableAllHooks":true} '*) ;;
*) exit 1 ;;
esac
read -r line
case "$line" in
*'"subtype":"initialize"'*) echo 'ANSWER' ;;
esac"#;

/// It has more models than fit on a page.
const CODEX: &str = r#"[ "$*" = 'app-server --stdio' ] || exit 1
while read -r line; do
    case "$line" in
    *'"initialize"'*) echo '{"id":1,"result":{}}' ;;
    *'"model/list"'*'"cursor":"next"'* | *'"cursor":"next"'*'"model/list"'*)
        echo '{"id":3,"result":{"data":[{"id":"2","model":"gpt-small"}],"nextCursor":null}}' ;;
    *'"model/list"'*)
        echo '{"method":"account/updated","params":{}}'
        echo '{"id":2,"result":{"data":[{"id":"1","model":"gpt-large","supportedReasoningEfforts":[{"reasoningEffort":"low"},{"reasoningEffort":"max"}]}],"nextCursor":"next"}}' ;;
    esac
done"#;

const ANTIGRAVITY: &str = r#"[ "$*" = models ] || exit 1
echo 'Fetching available models...'
printf 'gemini-high\tGemini (High)\ngemini-low\tGemini (Low)\n'"#;

const OPENCODE: &str = r#"[ "$*" = models ] || exit 1
echo opencode/free
echo openrouter/vendor/model:tag"#;

const KIRO: &str = r#"[ "$*" = 'chat --list-models --format json' ] || exit 1
echo '{"models":[{"model_id":"auto","model_name":"Auto"}],"default_model":"auto"}'"#;

/// What Claude Code answers. Short names stand for models that it lists as well.
fn claude() -> String {
    let models = json!([
        { "value": "default", "resolvedModel": "claude-large", "supportedEffortLevels": ["low", "high"] },
        { "value": "large", "resolvedModel": "claude-large", "supportedEffortLevels": ["low", "high"] },
        { "value": "claude-small", "resolvedModel": "claude-small" },
    ]);
    let answer =
        json!({ "type": "control_response", "response": { "response": { "models": models } } });
    CLAUDE.replace("ANSWER", &answer.to_string())
}

fn machine() -> Sandbox {
    let sandbox = Sandbox::new();
    sandbox.script("bin/claude", &claude());
    sandbox.script("bin/codex", CODEX);
    sandbox.script("bin/agy", ANTIGRAVITY);
    sandbox.script("bin/opencode", OPENCODE);
    sandbox.script("bin/kiro-cli", KIRO);
    sandbox
}

#[test]
fn every_cli_says_what_it_offers() {
    let run = machine().ork(&["models"]);
    let expected = "\
claude-code  claude-large                 low high
claude-code  claude-small
codex        gpt-large                    low max
codex        gpt-small
antigravity  gemini-high
antigravity  gemini-low
opencode     opencode/free
opencode     openrouter/vendor/model:tag
kiro         auto
";
    assert_eq!((run.code, run.stderr.as_str()), (Some(0), ""));
    assert_eq!(run.stdout, expected);
}

#[test]
fn one_cli_can_be_asked_alone() {
    let run = machine().ork(&["models", "codex", "--json"]);
    assert_eq!((run.code, run.stderr.as_str()), (Some(0), ""));
    let report: Value = serde_json::from_str(&run.stdout).unwrap();
    let models = json!([
        { "harness": "codex", "id": "gpt-large", "efforts": ["low", "max"] },
        { "harness": "codex", "id": "gpt-small", "efforts": [] },
    ]);
    assert_eq!(report, json!({ "models": models }));

    let run = machine().ork(&["models", "gemini"]);
    assert_eq!(run.code, Some(2));
    let names = "the harnesses are claude-code, codex, antigravity, opencode, kiro";
    assert!(run.stderr.contains(names), "{}", run.stderr);
}

#[test]
fn one_that_fails_does_not_hide_the_others() {
    let sandbox = Sandbox::new();
    sandbox.script("bin/claude", "echo 'please log in' >&2; exit 1");
    sandbox.script("bin/codex", CODEX);
    sandbox.script("bin/opencode", "echo 'Nothing here.'");
    let run = sandbox.ork(&["models"]);
    assert_eq!(run.code, Some(1));
    assert_eq!(run.stdout, "codex  gpt-large  low max\ncodex  gpt-small\n");
    let notes = "\
claude-code said: please log in
opencode said: nothing about its models
If that is not so outside of a sandbox, run this command there.
";
    assert_eq!(run.stderr, notes);
}

#[test]
fn what_a_cli_leaves_behind_does_not_hold_up_its_answer() {
    // One is silent, and the other one writes for half a minute, or until nobody reads it any more.
    let writer = "(i=0; while [ $((i += 1)) -le 1500 ]; do echo; /bin/sleep 0.02; done)";
    for left in ["/bin/sleep 30", writer] {
        let sandbox = Sandbox::new();
        sandbox.script("bin/kiro-cli", &format!("{KIRO}\n{left} &"));
        let run = sandbox.ork(&["models"]);
        assert_eq!((run.code, run.stdout.as_str()), (Some(0), "kiro  auto\n"));
    }
}

#[test]
fn a_cli_that_is_not_installed_is_left_out() {
    let sandbox = Sandbox::new();
    let run = sandbox.ork(&["models"]);
    let way_out = "If that is not so outside of a sandbox, run this command there.\n";
    let missing =
        format!("error: not on your PATH: claude, codex, agy, opencode, kiro-cli\n{way_out}");
    assert_eq!((run.code, run.stderr), (Some(1), missing));

    sandbox.script("bin/opencode", OPENCODE);
    let run = sandbox.ork(&["models", "codex"]);
    let missing = format!("error: not on your PATH: codex\n{way_out}");
    assert_eq!((run.code, run.stderr), (Some(1), missing));
}

#[test]
fn a_cli_does_not_take_the_session_that_calls_for_its_own() {
    let sandbox = Sandbox::new();
    let variables = [
        "CLAUDECODE", "CLAUDE_CODE_SESSION_ID", "CODEX_THREAD_ID", "ANTIGRAVITY_CSRF_TOKEN",
        "CODEX_HOME", "CLAUDE_CODE_OAUTH_TOKEN",
    ];
    let shown = variables.map(|name| format!("${name}")).join("-");
    sandbox.script("bin/opencode", &format!("echo /{shown}"));
    let set = variables.map(|name| (name, OsStr::new("set")));
    let run = sandbox.ork_with(&["models"], &set);
    assert_eq!((run.code, run.stderr.as_str()), (Some(0), ""));
    assert_eq!(run.stdout, "opencode  /----set-set\n");
}

#[test]
fn opencode_leaves_out_models_that_have_a_cli_of_their_own() {
    let sandbox = Sandbox::new();
    sandbox.script(
        "bin/opencode",
        r#"[ "$*" = models ] || exit 1
/bin/cat <<'END'
opencode/free
opencode/claude-opus-4-6
opencode/gpt-5-nano
opencode/gpt-oss-120b
openrouter/anthropic/claude-sonnet-4
openrouter/~anthropic/claude-fable-5
openrouter/openai/gpt-6-sol
openrouter/~openai/gpt-oss-20b:free
openrouter/google/gemini-3-pro
openrouter/~google/gemma-3-27b-it
openrouter/deepseek/deepseek-v4
END"#,
    );
    let run = sandbox.ork(&["models", "opencode"]);
    let expected = "\
opencode  opencode/free
opencode  opencode/gpt-oss-120b
opencode  openrouter/~openai/gpt-oss-20b:free
opencode  openrouter/~google/gemma-3-27b-it
opencode  openrouter/deepseek/deepseek-v4
";
    assert_eq!((run.code, run.stderr.as_str()), (Some(0), ""));
    assert_eq!(run.stdout, expected);
}
