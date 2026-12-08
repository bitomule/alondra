use std::io::Write;
#[path = "../../test_support.rs"]
mod test_support;

use std::process::{Command, Stdio};

/// What `alondra hook` prints for one event of a session, with `ALONDRA_SDK_HOST` set when the
/// Agent SDK host started it. The hook never needs the daemon: `ALONDRA_HOME` holds none.
fn hook(home: &std::path::Path, sdk_host: bool, event: &serde_json::Value) -> Option<serde_json::Value> {
    let mut command = Command::new(env!("CARGO_BIN_EXE_alondra"));
    command.arg("hook").env("ALONDRA_HOME", home).env_remove("ALONDRA_SDK_HOST");
    if sdk_host {
        command.env("ALONDRA_SDK_HOST", "1");
    }
    let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
    child.stdin.take().unwrap().write_all(event.to_string().as_bytes()).unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    (!output.stdout.is_empty()).then(|| serde_json::from_slice(&output.stdout).unwrap())
}

fn bash(command: &str) -> serde_json::Value {
    serde_json::json!({"session_id": "s", "hook_event_name": "PreToolUse", "tool_name": "Bash", "tool_input": {"command": command}})
}

fn refusal(reply: Option<serde_json::Value>) -> String {
    let reply = reply.expect("refused");
    assert_eq!(reply["hookSpecificOutput"]["hookEventName"], "PreToolUse");
    assert_eq!(reply["hookSpecificOutput"]["permissionDecision"], "deny");
    reply["hookSpecificOutput"]["permissionDecisionReason"].as_str().unwrap().to_owned()
}

/// A tool an allow rule or the permission mode approves never reaches the SDK host, so the node
/// plugin's PreToolUse hook refuses what nodes may never do: act as the user or open Alondra's
/// database for writing. Everything else runs as Claude Code decides.
#[test]
fn a_node_under_the_sdk_host_is_refused_what_nodes_may_never_do() {
    let home = test_support::Directory::new();
    let database = home.join(".alondra").join("domain.db");
    let decide = |command: String| hook(&home, true, &bash(&command));
    let user_only = refusal(decide("alondra answer 55 Merge".into()));
    assert!(user_only.contains("they act as the user"), "{user_only}");
    let writable = refusal(decide(format!("sqlite3 {} 'select 1'", database.display())));
    assert!(writable.contains("sqlite3 -readonly"), "{writable}");
    assert_eq!(decide(format!("sqlite3 -readonly {} .tables", database.display())), None);
    assert_eq!(decide("make test".into()), None);
}

/// Only PreToolUse decides anything: any other event the plugin might be given passes in silence.
#[test]
fn another_event_of_a_node_passes_in_silence() {
    let home = test_support::Directory::new();
    for event in ["SessionStart", "PostToolUse", "Stop"] {
        let mut payload = bash("alondra answer 55 Merge");
        payload["hook_event_name"] = event.into();
        assert_eq!(hook(&home, true, &payload), None, "{event}");
    }
    assert_eq!(hook(&home, true, &serde_json::json!("not an event")), None);
}

/// Alondra loads the node plugin only into the sessions its SDK host starts; a session it did not
/// start is left alone, whatever it runs.
#[test]
fn a_session_the_sdk_host_did_not_start_is_left_alone() {
    let home = test_support::Directory::new();
    assert_eq!(hook(&home, false, &bash("alondra answer 55 Merge")), None);
}
