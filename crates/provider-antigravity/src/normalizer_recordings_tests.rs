use super::*;
use super::tests::{batch, input};
use serde_json::json;

/// The context each recording of a real agy leaves the task: the frames of its session, folded in turn.
fn recorded_context(text: &str) -> Vec<(String, Option<i64>)> {
    let mut state = Checkpoint { initialized: true, session: Some("40000000-0000-4000-8000-000000000001".into()), process: "process-1".into(), ..Checkpoint::default() };
    let mut context = vec![];
    for line in text.lines() {
        let value: Value = serde_json::from_str(line).unwrap();
        let Some(payload) = value.pointer("/frame/payload").filter(|_| value.pointer("/frame/type") == Some(&json!("sdk"))) else { continue };
        let method = string(payload, "method").unwrap_or("");
        if method == "alondra/sessionReady" {
            continue;
        }
        fold(&batch(), &mut state, method, payload.get("params").unwrap_or(&Value::Null), &mut vec![], &mut context, input).unwrap();
    }
    context.into_iter().filter(|item| item.source == ContextSource::ToolResult).map(|item| (item.content, item.exit_code)).collect()
}

// spec: antigravity/conformance/real-agy-recordings [unit]
#[test]
fn a_real_command_s_output_is_kept_with_its_exit_code_and_a_denied_call_keeps_none() {
    let recordings = crate::conformance_tests::RECORDINGS;
    let commands = recorded_context(recordings.iter().find(|(name, _)| *name == "agy-mcp-tool-and-bypass-command").unwrap().1);
    assert!(commands.contains(&("«command output»".into(), Some(1))), "the command agy ran outside the sandbox exited 1: {commands:?}");
    let denied = recorded_context(recordings.iter().find(|(name, _)| *name == "agy-edit-outside-denied").unwrap().1);
    assert!(denied.is_empty(), "the denied edit keeps no result: {denied:?}");
}
