//! Streams as the real CLIs print them.

use super::{News, Stream};
use crate::worker::Worker;

/// What someone who follows along sees, and how the turn ends.
fn read(worker: Worker, lines: &str) -> (Vec<String>, Result<String, Option<String>>) {
    let mut stream = Stream::new(worker);
    let news = lines.lines().flat_map(|line| stream.read(line));
    let news = news.map(|it| match it {
        News::Thought(text) => format!("thinking: {text}"),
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
fn antigravity_calls_it_a_success_when_it_gives_up() {
    let tried = r#"{"event":"step_update","step_update":{"state":"DONE","step_type":"agent_response","text_delta":"I look."}}
{"event":"step_update","step_update":{"state":"ACTIVE","step_type":"tool","tool_name":"read_file","tool_info":{"parameters":{"Path":"/.git"}}}}"#;
    let refused = r#""denied_actions":[{"action":"read_file"}]}}"#;
    let said = r#"{"event":"step_update","step_update":{"state":"DONE","step_type":"agent_response","text_delta":"I may not."}}"#;
    let result =
        r#"{"event":"result","conversation_id":"s-1","result":{"status":"SUCCESS","response":"#;
    let gave_up = Err(Some("it was refused read_file".to_owned()));
    for (lines, expected) in [
        (format!("{result}\"\",{refused}"), gave_up.clone()),
        (format!("{tried}\n{result}\"I look.\",{refused}"), gave_up),
        // When a rule refuses it, the agent goes on.
        (
            format!("{tried}\n{said}\n{result}\"I may not.\",{refused}"),
            Ok("I may not.".to_owned()),
        ),
    ] {
        assert_eq!(read(Worker::Antigravity, &lines).1, expected);
    }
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

#[test]
fn every_harness_reports_thinking_without_making_it_part_of_the_answer() {
    let (claude_news, claude_end) = read(
        Worker::ClaudeCode,
        r#"{"type":"assistant","session_id":"s-1","message":{"content":[{"type":"thinking","thinking":"Check the parser."},{"type":"text","text":"Done."}]}}
{"type":"assistant","parent_tool_use_id":"sub","message":{"content":[{"type":"thinking","thinking":"sub-agent thought"}]}}
{"type":"result","subtype":"success","is_error":false,"result":"Done."}"#,
    );
    assert_eq!(claude_news, ["thinking: Check the parser.", "Done."]);
    assert_eq!(claude_end, Ok("Done.".to_owned()));

    let (codex_news, codex_end) = read(
        Worker::Codex,
        r#"{"type":"thread.started","thread_id":"s-1"}
{"type":"item.started","item":{"type":"reasoning","text":""}}
{"type":"item.completed","item":{"type":"reasoning","text":"First check types."}}
{"type":"item.completed","item":{"type":"agent_message","text":"All good."}}
{"type":"item.completed","item":{"type":"reasoning","summary":[{"text":"Trailing note."}]}}
{"type":"turn.completed"}"#,
    );
    assert_eq!(
        codex_news,
        [
            "thinking: First check types.", "All good.", "thinking: Trailing note.",
        ]
    );
    assert_eq!(codex_end, Ok("All good.".to_owned()));

    let (agy_news, agy_end) = read(
        Worker::Antigravity,
        r#"{"event":"init","conversation_id":"s-1"}
{"event":"step_update","step_update":{"state":"ACTIVE","step_type":"thinking","thinking_delta":"Plan "}}
{"event":"step_update","step_update":{"state":"DONE","step_type":"thinking","thinking_delta":"it."}}
{"event":"step_update","step_update":{"state":"DONE","step_type":"agent_response","text_delta":"Fixed."}}
{"event":"result","result":{"status":"SUCCESS","response":"Fixed."}}"#,
    );
    assert_eq!(agy_news, ["thinking: Plan it.", "Fixed."]);
    assert_eq!(agy_end, Ok("Fixed.".to_owned()));

    let (oc_news, oc_end) = read(
        Worker::OpenCode,
        r#"{"type":"reasoning","sessionID":"s-1","part":{"type":"reasoning","text":"Inspecting."}}
{"type":"text","sessionID":"s-1","part":{"type":"text","text":"Ready."}}
{"type":"reasoning","sessionID":"s-1","part":{"type":"reasoning","text":"Double check."}}
{"type":"step_finish","sessionID":"s-1","part":{"reason":"stop"}}"#,
    );
    assert_eq!(
        oc_news,
        ["thinking: Inspecting.", "Ready.", "thinking: Double check."]
    );
    assert_eq!(oc_end, Ok("Ready.".to_owned()));

    let (kiro_news, kiro_end) = read(
        Worker::Kiro,
        r#"{"type":"sessionUpdate","data":{"sessionId":"s-1","update":{"sessionUpdate":"agent_thought_chunk","content":{"type":"text","text":"Look "}}}}
{"type":"sessionUpdate","data":{"sessionId":"s-1","update":{"sessionUpdate":"agent_thought_chunk","content":{"type":"text","text":"closely."}}}}
{"type":"sessionUpdate","data":{"sessionId":"s-1","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"Solved."}}}}
{"type":"sessionUpdate","data":{"sessionId":"s-1","update":{"sessionUpdate":"agent_thought_chunk","content":{"type":"text","text":"Postscript."}}}}
{"type":"runFinished","data":{"sessionId":"s-1","status":"success","stopReason":"end_turn"}}"#,
    );
    assert_eq!(
        kiro_news,
        [
            "thinking: Look closely.", "Solved.", "thinking: Postscript."
        ]
    );
    assert_eq!(kiro_end, Ok("Solved.".to_owned()));
}
