use serde_json::json;

use super::{BEFORE_TOOL, EventContext, Phase, START};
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
