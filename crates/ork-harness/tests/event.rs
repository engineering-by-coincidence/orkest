use ork_harness::{Answer, Event, EventContext, Harness, Moment};
use serde_json::json;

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
        Ok(Event::Other)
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
        Event::Command(cmd) => assert!(cmd.reader.is_none() && cmd.session.is_none()),
        _ => panic!("expected command event"),
    }

    let real = json!({
        "hook_event_name": "UserPromptSubmit",
        "session_id": "real-1",
        "cwd": "/u/work/memories",
    });
    assert!(matches!(
        Harness::Codex.event(real.to_string().as_bytes(), context),
        Ok(Event::Session(_))
    ));
}

#[test]
fn the_end_of_a_turn_brings_the_last_words_of_the_agent_of_the_session() {
    let last = |harness: Harness, name: &str, agent: Option<&str>| {
        let event = json!({
            "hook_event_name": name,
            "session_id": "s-1",
            "agent_id": agent,
            "cwd": "/",
            "last_assistant_message": "Done.\n\nAll of it.",
        });
        match harness.event(event.to_string().as_bytes(), EventContext::default()) {
            Ok(Event::Session(event)) => event.last_message,
            _ => panic!("expected a session event"),
        }
    };
    for harness in [Harness::ClaudeCode, Harness::Codex] {
        let words = Some("Done.\n\nAll of it.".to_owned());
        assert_eq!(last(harness, "Stop", None), words);
        assert_eq!(last(harness, "Stop", Some("sub-1")), None);
        assert_eq!(last(harness, "UserPromptSubmit", None), None);
    }
    // Nobody has seen what this one says there.
    assert_eq!(last(Harness::OpenCode, "Stop", None), None);
}
