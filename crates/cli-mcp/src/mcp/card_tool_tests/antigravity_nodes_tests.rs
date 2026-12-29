use super::*;

// spec: antigravity-nodes/nodes/blocked-tools-hold-the-task-and-the-account [unit]
#[test]
fn the_node_tells_its_tools_started_until_the_daemon_answers() {
    for answer in [Daemon::Answers(r#"{"ok":true}"#), Daemon::Refuses(r#"{"code":"forbidden","message":"A current node capability is required"}"#)] {
        let (base, daemon) = scripted_daemon(vec![Daemon::CutsTheConnection, answer]);
        let pauses = std::cell::Cell::new(0);
        tell_tools_started(&crate::test_client(base), &"a".repeat(64), |_| pauses.set(pauses.get() + 1));
        assert_eq!(daemon.join().unwrap(), ["{}", "{}"], "told again after the cut, and not after an answer");
        assert_eq!(pauses.get(), 1);
    }
}
