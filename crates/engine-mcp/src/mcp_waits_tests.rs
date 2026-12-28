use super::*;

const LINEAR: &str = "https://mcp.linear.app/mcp";

fn server(name: &str, status: McpStatus, url: &str) -> McpServerState {
    McpServerState { name: name.into(), status, error: None, source: None, transport: Some("http".into()), url: Some(url.into()), traits: Default::default() }
}

// One node signed in to Linear: every other node that reports it signed out connects it again at
// once and, as Claude may still read its old sign-in for 30 s, once that is over; never more than
// three times, and never a node whose Linear is another server of the same name.
#[test]
fn a_server_one_node_connected_is_connected_again_on_the_nodes_that_report_it_signed_out() {
    let connected = [server("linear", McpStatus::Connected, LINEAR)];
    let signed_out = [server("linear", McpStatus::NeedsAuth, LINEAR), server("files", McpStatus::NeedsAuth, "https://files.example.com")];
    let elsewhere = [server("linear", McpStatus::NeedsAuth, "https://linear.internal.example.com/mcp")];
    let servers_by_task = |second: &[McpServerState]| -> Vec<(TaskId, Vec<McpServerState>)> {
        vec![("t".into(), connected.to_vec()), ("u".into(), second.to_vec()), ("w".into(), elsewhere.to_vec())]
    };
    let mut reconnects = Reconnects::default();
    let mut due = |second: &[McpServerState], now: Millis| {
        let servers = servers_by_task(second);
        let nodes: Vec<(TaskId, &[McpServerState])> = servers.iter().map(|(task, servers)| (task.clone(), servers.as_slice())).collect();
        reconnects.due(&nodes, now)
    };
    let owed = vec![(TaskId::from("u"), "linear".to_owned())];
    assert_eq!(due(&signed_out, 1_000), (owed.clone(), Some(1_000 + SIGN_IN_CACHE)));
    assert_eq!(due(&signed_out, 1_000 + SIGN_IN_CACHE - 1), (vec![], Some(1_000 + SIGN_IN_CACHE)), "not inside Claude's cache");
    let again = 1_000 + SIGN_IN_CACHE;
    assert_eq!(due(&signed_out, again), (owed.clone(), Some(again + SIGN_IN_CACHE)));
    assert_eq!(due(&signed_out, again + SIGN_IN_CACHE), (owed, None), "the third and last");
    assert_eq!(due(&signed_out, again + 10 * SIGN_IN_CACHE), (vec![], None));
    assert_eq!(due(&connected, again + 11 * SIGN_IN_CACHE), (vec![], None));
    assert_eq!(due(&signed_out, again + 12 * SIGN_IN_CACHE).0.len(), 1, "a node signed out again starts over");
}

#[test]
fn nothing_is_owed_while_no_node_has_the_server_connected() {
    let signed_out = [server("linear", McpStatus::NeedsAuth, LINEAR)];
    let mut reconnects = Reconnects::default();
    assert_eq!(reconnects.due(&[("t".into(), &signed_out[..]), ("u".into(), &signed_out[..])], 1_000), (vec![], None));
}

fn due_after_sign_in(reconnects: &mut Reconnects, first: &[McpServerState], second: &[McpServerState], now: Millis) -> (Vec<(TaskId, String)>, Option<Millis>) {
    let elsewhere = [server("linear", McpStatus::NeedsAuth, "https://linear.internal.example.com/mcp")];
    reconnects.due(&[("t".into(), first), ("u".into(), second), ("w".into(), &elsewhere[..])], now)
}

// The user signed in to Linear on one node, but Claude connects it only after it has answered the
// browser, so that node still reports it signed out: it connects it again, as every other node
// that reports it signed out, at once and once Claude's cache is over, never more than three times.
#[test]
fn a_sign_in_that_ended_is_connected_again_on_every_node_that_reports_it_signed_out() {
    let signed_out = [server("linear", McpStatus::NeedsAuth, LINEAR)];
    let connected = [server("linear", McpStatus::Connected, LINEAR)];
    let mut reconnects = Reconnects::default();
    let mut due = |first: &[McpServerState], second: &[McpServerState], now: Millis| due_after_sign_in(&mut reconnects, first, second, now);
    assert_eq!(due(&signed_out, &signed_out, 1_000), (vec![], None), "nothing is owed before a sign-in ends");
    reconnects.signed_in(McpServerKey::of(&signed_out[0]));
    let mut due = |first: &[McpServerState], second: &[McpServerState], now: Millis| due_after_sign_in(&mut reconnects, first, second, now);
    let both = vec![(TaskId::from("t"), "linear".to_owned()), (TaskId::from("u"), "linear".to_owned())];
    assert_eq!(due(&signed_out, &signed_out, 2_000), (both.clone(), Some(2_000 + SIGN_IN_CACHE)));
    assert_eq!(due(&signed_out, &signed_out, 2_000 + SIGN_IN_CACHE - 1), (vec![], Some(2_000 + SIGN_IN_CACHE)), "not inside Claude's cache");
    let again = 2_000 + SIGN_IN_CACHE;
    assert_eq!(due(&signed_out, &signed_out, again), (both.clone(), Some(again + SIGN_IN_CACHE)));
    assert_eq!(due(&signed_out, &signed_out, again + SIGN_IN_CACHE), (both, None), "the third and last");
    assert_eq!(due(&signed_out, &signed_out, again + 10 * SIGN_IN_CACHE), (vec![], None));
    assert_eq!(due(&connected, &connected, again + 11 * SIGN_IN_CACHE), (vec![], None));
    assert_eq!(due(&signed_out, &signed_out, again + 12 * SIGN_IN_CACHE), (vec![], None), "a spent sign-in is not owed again");
    reconnects.signed_in(McpServerKey::of(&signed_out[0]));
    let owed = due_after_sign_in(&mut reconnects, &connected, &signed_out, again + 13 * SIGN_IN_CACHE).0;
    assert_eq!(owed, [(TaskId::from("u"), "linear".to_owned())], "a node that reports it connected is not owed");
}

#[test]
fn a_host_without_the_capability_is_refused_as_a_conflict_through_any_context() {
    let wrapped = anyhow::Error::new(alondra_store::Error::UnsupportedCapability).context("commit the wait");
    assert_eq!(refusal(crate::domain_store::StoreError::Storage(wrapped)).code, "conflict");
    let other = anyhow::anyhow!("UnsupportedCapability in a message");
    assert_eq!(refusal(crate::domain_store::StoreError::Storage(other)).code, "storage_unavailable");
}

// Connect answers before the apps give up on its reply, with room for the trip through the relay
// or iroh: a longer wait made the first press do nothing.
// spec: mcp-sign-in/connect-while-opening/still-opening-answer [unit]
#[test]
fn connect_answers_well_before_the_apps_give_up_on_its_reply() {
    assert_eq!(ANSWER, Duration::from_secs(12));
    assert!(ANSWER + Duration::from_secs(5) <= APPS_GIVE_UP, "{ANSWER:?} leaves the apps' {APPS_GIVE_UP:?} no room");
}

// spec: mcp-sign-in/failing-calls/connect-signs-in-anew [unit]
#[test]
fn every_other_node_that_uses_a_server_connects_it_again_after_one_forgot_its_sign_in() {
    use alondra_domain_model::McpNodeReading;
    let reading = |task: &str, servers: Vec<McpServerState>| McpNodeReading { task: task.into(), agent: format!("agent-{task}").as_str().into(), generation: 1, servers, signing_in: vec![] };
    let nodes = vec![
        reading("t-1", vec![server("linear", McpStatus::Connected, LINEAR)]),
        reading("t-2", vec![server("linear", McpStatus::Connected, LINEAR)]),
        reading("t-3", vec![server("linear", McpStatus::Connected, "https://linear.internal.example.com/mcp")]),
        reading("t-4", vec![server("files", McpStatus::Connected, "https://files.example.com")]),
    ];
    let key = McpServerKey::of(&server("linear", McpStatus::Connected, LINEAR));
    assert_eq!(others_using(nodes, &key, &TaskId::from("t-1")), [TaskId::from("t-2")]);
}
