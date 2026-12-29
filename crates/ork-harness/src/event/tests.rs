use serde_json::json;

use super::{Answer, BEFORE_TOOL, EventContext, Moment, Phase, START};
use crate::Harness;

#[test]
fn compaction_is_a_phase_of_its_own_in_claude_code_and_codex() {
    let compact = json!({ "source": "compact" });
    for harness in [Harness::ClaudeCode, Harness::Codex] {
        assert_eq!(
            harness.phase(START, &compact, EventContext::default()),
            Some(Phase::Compacted)
        );
    }
}

#[test]
fn every_event_that_calls_ork_means_something() {
    for harness in Harness::ALL {
        let events = harness.events().iter();
        for event in events.filter(|event| **event != BEFORE_TOOL) {
            let phase = harness.phase(event, &json!({}), EventContext::default());
            assert!(phase.is_some(), "{harness:?}: {event}");
        }
    }
}

#[test]
fn claude_code_takes_a_title_alone_or_beside_a_text() {
    assert_eq!(
        Harness::ClaudeCode.answer(Moment::Start, None, Some("internal")),
        None
    );
    let alone = Harness::ClaudeCode.answer(Moment::Prompt, None, Some("Fix parser recovery"));
    assert_eq!(
        alone,
        Some(Answer::Json(json!({
            "hookSpecificOutput": {
                "hookEventName": "UserPromptSubmit",
                "sessionTitle": "Fix parser recovery",
            }
        })))
    );
    let both =
        Harness::ClaudeCode.answer(Moment::Prompt, Some("hello"), Some("Fix parser recovery"));
    assert_eq!(
        both,
        Some(Answer::Json(json!({
            "hookSpecificOutput": {
                "hookEventName": "UserPromptSubmit",
                "additionalContext": "hello",
                "sessionTitle": "Fix parser recovery",
            }
        })))
    );
    assert_eq!(
        Harness::Codex.answer(Moment::Prompt, None, Some("Fix parser recovery")),
        None
    );
}

#[test]
fn kiro_takes_plain_text_at_a_prompt_and_json_after_a_tool() {
    assert_eq!(
        Harness::Kiro.answer(Moment::Prompt, Some("hello"), None),
        Some(Answer::Text("hello".to_owned()))
    );
    assert_eq!(
        Harness::Kiro.answer(Moment::AfterTool, Some("mail"), None),
        Some(Answer::Json(json!({
            "hookSpecificOutput": {
                "hookEventName": "PostToolUse",
                "additionalContext": "mail",
            }
        })))
    );
    assert_eq!(
        Harness::Kiro.answer(Moment::Stop, Some("never"), None),
        None
    );
    assert!(!Harness::Kiro.can_keep_going(0));
}

#[test]
fn codex_memory_consolidation_turns_are_not_sessions() {
    let home = std::path::Path::new("/u/.codex");
    let context = EventContext {
        session_id: None,
        home: Some(home),
    };
    let prompt = json!({
        "hook_event_name": "UserPromptSubmit",
        "session_id": "mem-1",
        "cwd": "/u/.codex/memories/sub",
    });
    assert!(matches!(
        Harness::Codex.event(prompt.to_string().as_bytes(), context),
        Ok(super::Event::Other)
    ));

    let shell = json!({
        "hook_event_name": "PreToolUse",
        "tool_name": "Bash",
        "tool_input": { "command": "python3 consolidate.py" },
        "session_id": "mem-1",
        "cwd": "/u/.codex/memories",
    });
    match Harness::Codex
        .event(shell.to_string().as_bytes(), context)
        .unwrap()
    {
        super::Event::Command(cmd) => assert!(cmd.reader.is_none() && cmd.session.is_none()),
        _ => panic!("expected command event"),
    }

    let real = json!({
        "hook_event_name": "UserPromptSubmit",
        "session_id": "real-1",
        "cwd": "/u/work/memories",
    });
    assert!(matches!(
        Harness::Codex.event(real.to_string().as_bytes(), context),
        Ok(super::Event::Session(_))
    ));
}
