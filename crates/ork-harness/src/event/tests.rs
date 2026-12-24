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
    let alone = Harness::ClaudeCode.answer(Moment::Start, None, Some("strorbel-04"));
    assert_eq!(
        alone,
        Some(Answer::Json(json!({
            "hookSpecificOutput": {
                "hookEventName": "SessionStart",
                "sessionTitle": "strorbel-04",
            }
        })))
    );
    let both = Harness::ClaudeCode.answer(Moment::Start, Some("hello"), Some("strorbel-04"));
    assert_eq!(
        both,
        Some(Answer::Json(json!({
            "hookSpecificOutput": {
                "hookEventName": "SessionStart",
                "additionalContext": "hello",
                "sessionTitle": "strorbel-04",
            }
        })))
    );
    assert_eq!(
        Harness::Codex.answer(Moment::Start, None, Some("strorbel-04")),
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
