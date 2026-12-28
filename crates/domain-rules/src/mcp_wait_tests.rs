use super::lifecycle_tests::{exec, last, must, node, refused_unchanged, sdk_turn, user, world};
use super::*;
use std::collections::BTreeMap;

fn server(name: &str, status: McpStatus) -> McpServerState {
    McpServerState { name: name.into(), status, error: None, source: None, transport: Some("http".into()), url: Some(format!("https://mcp.{name}.app/mcp")), traits: Default::default() }
}
fn report(task: &str, servers: Vec<McpServerState>) -> Command {
    Command::RecordMcpServers { task_id: task.into(), generation: 1, servers }
}
fn wait(task: &str, name: &str) -> Command {
    Command::WaitForMcp { task_id: task.into(), server: name.into(), failing: None }
}
fn notices(outcome: &CommandOutcome) -> usize {
    outcome.effects.iter().filter(|e| matches!(e, DomainEffect::NotifyUser { .. })).count()
}
fn waiting(s: &DomainState) -> Vec<(String, String)> {
    s.mcp_waiting().into_iter().map(|w| (w.task.0, w.server.name)).collect()
}
/// The MCP waits' cards Waiting for You lists.
fn listed(s: &DomainState) -> Vec<String> {
    alondra_domain_model::inbox_items(s).into_iter().filter(|item| item.pending).filter_map(|item| {
        let InboxSubject::Interaction { interaction_id, .. } = item.subject;
        interaction_id.0.starts_with(MCP_WAIT_PREFIX).then_some(interaction_id.0)
    }).collect()
}
fn resumed_with(s: &DomainState, task: &str) -> Option<String> {
    match last(s, task) {
        LifecycleRecord::Resumed { text, .. } => text,
        _ => None,
    }
}
/// Two SDK tasks whose nodes both report Linear signed out, and a third node with it connected.
fn signed_out() -> DomainState {
    let mut s = world();
    must(&mut s, Actor::System, Command::RegisterAgent { agent_id: "c".into(), name: "c".into(), at: 0 });
    for (task, agent) in [("t", "a"), ("u", "b"), ("v", "c")] {
        sdk_turn(&mut s, task, agent);
    }
    for task in ["t", "u"] {
        must(&mut s, Actor::System, report(task, vec![server("linear", McpStatus::NeedsAuth), server("files", McpStatus::Connected)]));
    }
    must(&mut s, Actor::System, report("v", vec![server("linear", McpStatus::NeedsAuth), server("off", McpStatus::Disabled)]));
    s
}

#[test]
fn only_a_task_s_own_node_waits_for_a_server_its_claude_reported_and_not_connected() {
    let mut s = signed_out();
    assert_eq!(refused_unchanged(&mut s, user(), wait("t", "linear")), "not_assigned");
    assert_eq!(refused_unchanged(&mut s, node("b"), wait("t", "linear")), "not_assigned", "another task's node");
    assert_eq!(refused_unchanged(&mut s, Actor::System, wait("t", "linear")), "not_assigned");
    assert_eq!(refused_unchanged(&mut s, node("a"), wait("t", "missing")), "not_found", "a server Claude never reported");
    assert_eq!(refused_unchanged(&mut s, node("a"), wait("t", "files")), "conflict", "a connected server is used, not waited for");
    let first = must(&mut s, node("a"), wait("t", "linear"));
    assert_eq!(notices(&first), 1, "the user hears of the server once");
    assert!(matches!(last(&s, "t"), LifecycleRecord::Paused { card, .. } if card.0.starts_with(MCP_WAIT_PREFIX)), "the task is paused on its card");
    must(&mut s, Actor::System, Command::RecordTurnBoundary { task_id: "t".into(), generation: 1, turn: "turn-1".into(), failure: None, failed: None });
    let generic = InteractionId::from(format!("{TURN_ENDED_PREFIX}t-1-turn-1").as_str());
    assert!(!s.interactions.contains_key(&generic), "the wait explains why its turn ended");
    assert_eq!(refused_unchanged(&mut s, node("a"), wait("t", "linear")), "conflict", "one wait at a time");
    let second = must(&mut s, node("b"), wait("u", "linear"));
    assert_eq!(notices(&second), 0, "another task that waits for it is not announced");
    must(&mut s, node("c"), wait("v", "off"));
    assert_eq!(waiting(&s), [("t".into(), "linear".into()), ("u".into(), "linear".into()), ("v".into(), "off".into())]);
    let shown = listed(&s);
    assert_eq!(shown.len(), 2, "one card per server: {shown:?}");
    assert_eq!(shown[0], s.mcp_waiting()[0].card.0, "the oldest card stands for its server");
    let card = &s.interactions[&s.mcp_waiting()[0].card];
    assert_eq!(McpServerKey::of_card(card), Some(McpServerKey { name: "linear".into(), url: Some("https://mcp.linear.app/mcp".into()) }));
}

#[test]
fn a_wait_ends_only_when_its_own_node_reports_the_server_connected() {
    let mut s = signed_out();
    must(&mut s, node("a"), wait("t", "linear"));
    must(&mut s, node("b"), wait("u", "linear"));
    let (t_card, u_card) = (s.mcp_waiting()[0].card.clone(), s.mcp_waiting()[1].card.clone());
    must(&mut s, Actor::System, report("t", vec![server("linear", McpStatus::NeedsAuth)]));
    assert_eq!(waiting(&s).len(), 2, "still signed out");
    must(&mut s, Actor::System, report("v", vec![server("linear", McpStatus::Connected)]));
    assert_eq!(waiting(&s).len(), 2, "another node connecting it is no fact about these nodes");
    must(&mut s, Actor::System, report("t", vec![server("linear", McpStatus::Connected)]));
    assert_eq!(waiting(&s), [("u".into(), "linear".into())]);
    assert!(s.interactions[&t_card].withdrawn, "its card is withdrawn in the same step");
    assert_eq!(resumed_with(&s, "t").as_deref(), Some("linear is connected: go on with your task from where it stopped."));
    assert_eq!(listed(&s), [u_card.0.clone()], "the next task's card stands for the server now");
    must(&mut s, Actor::System, report("u", vec![server("linear", McpStatus::Connected)]));
    assert!(waiting(&s).is_empty());
    assert!(listed(&s).is_empty(), "no card once nothing waits");
}

#[test]
fn going_on_without_the_server_sends_every_task_that_waits_for_it_on() {
    let mut s = signed_out();
    must(&mut s, node("a"), wait("t", "linear"));
    must(&mut s, node("b"), wait("u", "linear"));
    must(&mut s, node("c"), wait("v", "off"));
    let card = s.mcp_waiting()[0].card.clone();
    let answer = |option: &str, text: Option<&str>| Command::AnswerQuestion {
        attachments: vec![], interaction_id: card.clone(), option_id: option.into(),
        inputs: text.map(|text| BTreeMap::from([(ANSWER_TEXT.to_owned(), InputValue::Text(text.into()))])).unwrap_or_default(),
    };
    assert_eq!(refused_unchanged(&mut s, user(), answer("connect", None)), "invalid_input", "Connect opens the sign-in, it answers nothing");
    assert_eq!(refused_unchanged(&mut s, user(), answer("", Some("later"))), "invalid_input", "words alone would leave the tasks waiting");
    must(&mut s, user(), answer(MCP_GO_ON_WITHOUT, None));
    assert_eq!(waiting(&s), [("v".into(), "off".into())], "only the tasks that waited for Linear go on");
    for task in ["t", "u"] {
        assert_eq!(resumed_with(&s, task).as_deref(), Some("linear is not available: go on with your task without it."), "{task}");
    }
    assert_eq!(exec(&mut s, user(), answer(MCP_GO_ON_WITHOUT, None)).unwrap_err().code, "question_already_answered");
}

#[test]
fn a_waiting_task_that_ends_leaves_no_card_behind() {
    let mut s = signed_out();
    must(&mut s, node("a"), wait("t", "linear"));
    must(&mut s, node("b"), wait("u", "linear"));
    must(&mut s, user(), Command::CancelTask { task_id: "t".into(), reason: None });
    assert_eq!(waiting(&s), [("u".into(), "linear".into())]);
    assert_eq!(listed(&s), [s.mcp_waiting()[0].card.0.clone()], "the task still waiting stands for the server");
}

fn failing(task: &str, name: &str, error: &str) -> Command {
    Command::WaitForMcp { task_id: task.into(), server: name.into(), failing: Some(error.into()) }
}
fn card_of(s: &DomainState, task: &str) -> InteractionId {
    s.mcp_waiting().into_iter().find(|waiting| waiting.task.0 == task).unwrap().card
}
/// One SDK task whose node reports Linear connected and the claude.ai connector "claude.ai Linear".
fn connected() -> DomainState {
    let mut s = world();
    sdk_turn(&mut s, "t", "a");
    let mut connector = server("claude.ai Linear", McpStatus::NeedsAuth);
    connector.url = None;
    must(&mut s, Actor::System, report("t", vec![server("linear", McpStatus::Connected), connector]));
    s
}

// spec: mcp-sign-in/failing-calls/connected-without-failing-refused [unit]
#[test]
fn a_wait_for_a_connected_server_that_says_nothing_of_its_calls_is_refused_and_says_how_to_wait() {
    let mut s = connected();
    let error = exec(&mut s, node("a"), wait("t", "linear")).unwrap_err();
    assert_eq!((error.code.as_str(), error.message.as_str()), ("conflict",
        "linear is connected: use its tools and go on. If its calls fail, wait for it again with failing set to the error they answer."));
}

// spec: mcp-sign-in/failing-calls/connected-and-failing-waits [unit]
#[test]
fn a_node_whose_calls_fail_waits_for_a_connected_server_on_its_card() {
    let mut s = connected();
    must(&mut s, node("a"), failing("t", "linear", "403: this member is disabled"));
    assert_eq!(waiting(&s), [("t".into(), "linear".into())]);
    let card = &s.interactions[&card_of(&s, "t")];
    assert_eq!(McpServerKey::failing_of_card(card).as_deref(), Some("403: this member is disabled"));
    assert!(matches!(last(&s, "t"), LifecycleRecord::Paused { card: paused, .. } if paused == card.id));
}

// spec: mcp-sign-in/failing-calls/failing-text-limits [unit]
#[test]
fn the_error_a_node_reports_is_kept_as_one_line_of_at_most_240_characters() {
    let mut s = connected();
    for blank in ["", "   \n "] {
        let error = exec(&mut s.clone(), node("a"), failing("t", "linear", blank)).unwrap_err();
        assert_eq!((error.code.as_str(), error.subject.as_deref()), ("invalid_input", Some("failing")), "{blank:?}");
    }
    let long = format!("{}\n{}", "a".repeat(150), "b".repeat(149));
    must(&mut s, node("a"), failing("t", "linear", &long));
    let kept = McpServerKey::failing_of_card(&s.interactions[&card_of(&s, "t")]).unwrap();
    assert_eq!(kept, format!("{} {}", "a".repeat(150), "b".repeat(89)));
    assert_eq!(kept.chars().count(), alondra_domain_model::MAX_FAILING_CHARS);
}

// spec: mcp-sign-in/failing-calls/connected-report-keeps-failing-wait [unit]
// spec: mcp-sign-in/failing-calls/connects-again-ends-failing-wait [unit]
#[test]
fn a_wait_for_failing_calls_ends_only_once_the_server_connects_again_after_it_dropped() {
    let mut s = connected();
    must(&mut s, node("a"), failing("t", "linear", "403: this member is disabled"));
    must(&mut s, Actor::System, report("t", vec![server("linear", McpStatus::Connected)]));
    assert_eq!(waiting(&s), [("t".into(), "linear".into())], "still connected is no news");
    must(&mut s, Actor::System, report("t", vec![server("linear", McpStatus::NeedsAuth)]));
    assert_eq!(waiting(&s).len(), 1, "it needs a sign-in now");
    must(&mut s, Actor::System, report("t", vec![server("linear", McpStatus::Connected)]));
    assert!(waiting(&s).is_empty());
    assert_eq!(resumed_with(&s, "t").as_deref(), Some("linear is connected: go on with your task from where it stopped."));
}

// spec: mcp-sign-in/failing-calls/reconnect-ends-failing-wait [unit]
#[test]
fn reconnect_has_a_task_that_waits_for_failing_calls_try_them_again() {
    let mut s = connected();
    let mut connector = server("claude.ai Linear", McpStatus::Connected);
    connector.url = None;
    must(&mut s, Actor::System, report("t", vec![connector.clone()]));
    must(&mut s, node("a"), failing("t", "claude.ai Linear", "403: this member is disabled"));
    must(&mut s, Actor::System, Command::ReconnectMcp { task_id: "t".into(), server: "claude.ai Linear".into() });
    assert_eq!(waiting(&s).len(), 1, "until Claude reports it");
    must(&mut s, Actor::System, report("t", vec![connector]));
    assert!(waiting(&s).is_empty());
    assert_eq!(resumed_with(&s, "t").as_deref(),
        Some("claude.ai Linear was connected again: try your call again. If it still fails, wait for it again with the error."));
}

// spec: mcp-sign-in/server-names/tool-name-stands-for-server [unit]
#[test]
fn the_name_in_a_server_s_tools_stands_for_the_server_claude_lists() {
    let mut s = connected();
    must(&mut s, node("a"), wait("t", "claude_ai_Linear"));
    assert_eq!(waiting(&s), [("t".into(), "claude.ai Linear".into())]);
}

// spec: mcp-sign-in/server-names/unknown-server-lists-what-claude-has [unit]
#[test]
fn a_server_claude_does_not_have_is_refused_with_the_servers_it_has() {
    let mut s = world();
    sdk_turn(&mut s, "t", "a");
    must(&mut s, Actor::System, report("t", vec![server("linear", McpStatus::NeedsAuth), server("tracker", McpStatus::Connected)]));
    let before = last(&s, "t");
    let error = exec(&mut s, node("a"), wait("t", "claude.ai Tracker")).unwrap_err();
    assert_eq!((error.code.as_str(), error.message.as_str()), ("not_found",
        "Claude has no MCP server named claude.ai Tracker. Its servers: linear, tracker. Claude Code leaves out a claude.ai connector when a server of its own configuration reaches the same address: wait for that one."));
    assert_eq!(last(&s, "t"), before, "the task goes on working");
}

// spec: mcp-sign-in/failing-calls/cards-before-failing-read [unit]
#[test]
fn a_card_stored_before_waits_said_how_calls_fail_is_a_wait_for_a_sign_in() {
    let mut s = signed_out();
    must(&mut s, node("a"), wait("t", "linear"));
    let card = card_of(&s, "t");
    s.interactions.get_mut(&card).unwrap().body = r#"{"name":"linear","url":"https://mcp.linear.app/mcp","connect":"sign_in"}"#.into();
    assert_eq!(McpServerKey::failing_of_card(&s.interactions[&card]), None);
    must(&mut s, Actor::System, report("t", vec![server("linear", McpStatus::Connected)]));
    assert_eq!(resumed_with(&s, "t").as_deref(), Some("linear is connected: go on with your task from where it stopped."));
}

// spec: mcp-sign-in/failing-calls/one-card-shows-failing [unit]
#[test]
fn one_card_stands_for_a_server_that_one_task_waits_to_sign_in_to_and_another_because_its_calls_fail() {
    let mut s = signed_out();
    must(&mut s, Actor::System, report("u", vec![server("linear", McpStatus::Connected)]));
    must(&mut s, node("a"), wait("t", "linear"));
    must(&mut s, node("b"), failing("u", "linear", "403: this member is disabled"));
    assert_eq!(listed(&s).len(), 1, "one card for linear");
}
