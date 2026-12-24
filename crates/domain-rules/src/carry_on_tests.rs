//! No card asks the user only to let a task go on: Alondra goes on by itself, and what going on
//! by itself cannot fix goes to the orchestrator as a stopped node.
use super::lifecycle_tests::{assert_aggregate_rules, last, must, sdk_turn, sdk_turn_on_provider, user, working_after_the_merge, world};
use super::*;
use serde_json::json;
use std::collections::BTreeMap;

fn user_cards(s: &DomainState) -> Vec<String> {
    s.interactions.values().filter(|card| card.recipient == Recipient::User && s.open(card)).map(|card| card.id.0.clone()).collect()
}

/// The open stall case of `t`, for the orchestrator.
fn stall_case(s: &DomainState) -> &Interaction {
    s.interactions.values().find(|card| card.recipient == Recipient::Orchestrator && card.system_card == Some(SystemCard::Stalled) && s.open(card))
        .expect("a stall case for the orchestrator")
}

fn host_ended(s: &mut DomainState, resumes: bool) -> CommandOutcome {
    must(s, Actor::System, Command::RecordHostEnded { task_id: "t".into(), generation: 1, resumes, ended_work: vec![], by_alondra: false, end: None })
}

fn start_turn(s: &mut DomainState, turn: &str, input: String) {
    must(s, Actor::System, Command::RecordRuntimeFacts { task_id: "t".into(), generation: 1, facts: vec![
        RuntimeObservation::TurnStarted { turn: turn.into(), input },
    ] });
}

fn failed_turn(s: &mut DomainState, turn: &str) {
    must(s, Actor::System, Command::RecordTurnBoundary { task_id: "t".into(), generation: 1, turn: turn.into(), failure: None, failed: Some("error_during_execution".into()) });
}

// spec: task-flow/no-carry-on-cards/session-keeps-closing-goes-to-the-orchestrator [unit]
#[test]
fn a_resumed_session_that_closes_again_before_a_turn_ends_goes_to_the_orchestrator() {
    let mut s = world();
    sdk_turn(&mut s, "t", "a");
    host_ended(&mut s, true);
    let LifecycleRecord::HostEnded { resume: Some(input), .. } = last(&s, "t") else { panic!("resumed: {:?}", last(&s, "t")) };
    start_turn(&mut s, "turn-2", input);
    let again = host_ended(&mut s, true);
    assert!(stall_case(&s).body.contains("Its session closed again before it finished a turn, so Alondra stopped resuming it."), "{}", stall_case(&s).body);
    assert_eq!(user_cards(&s), Vec::<String>::new());
    assert!(!again.effects.iter().any(|effect| matches!(effect, DomainEffect::NotifyUser { .. })));
    assert_aggregate_rules(&s);
}

// spec: task-flow/no-carry-on-cards/unresumable-session-goes-to-the-orchestrator [unit]
#[test]
fn a_host_that_ends_mid_turn_with_nothing_to_resume_it_goes_to_the_orchestrator() {
    let mut s = world();
    sdk_turn(&mut s, "t", "a");
    host_ended(&mut s, false);
    assert!(stall_case(&s).body.contains("Its session closed in the middle of its work and no host could resume it."), "{}", stall_case(&s).body);
    assert_eq!(user_cards(&s), Vec::<String>::new());
    assert_aggregate_rules(&s);
}

// spec: task-flow/no-carry-on-cards/after-merge-session-goes-to-the-orchestrator [unit]
#[test]
fn work_after_the_merge_cut_with_nothing_to_resume_it_goes_to_the_orchestrator() {
    let mut s = world();
    working_after_the_merge(&mut s);
    host_ended(&mut s, false);
    assert!(stall_case(&s).body.contains("release.sh publishes 0.3.0"), "{}", stall_case(&s).body);
    assert_eq!(user_cards(&s), Vec::<String>::new());
    assert_aggregate_rules(&s);
}

// spec: task-flow/no-carry-on-cards/failed-turn-wakes-the-node [unit]
#[test]
fn a_turn_claude_code_ends_as_failed_wakes_the_node_with_its_code() {
    let mut s = world();
    sdk_turn(&mut s, "t", "a");
    failed_turn(&mut s, "turn-1");
    let LifecycleRecord::TurnEnded { wake: Some(_), text: Some(text), .. } = last(&s, "t") else { panic!("woken: {:?}", last(&s, "t")) };
    assert!(text.starts_with("Your turn ended with an error (`error_during_execution`) and your task is still open."), "{text}");
    assert_eq!(user_cards(&s), Vec::<String>::new());
    assert_aggregate_rules(&s);
}

// spec: task-flow/no-carry-on-cards/failed-turns-past-the-wakes-go-to-the-orchestrator [unit]
#[test]
fn turns_that_keep_failing_past_the_wakes_go_to_the_orchestrator() {
    let mut s = world();
    sdk_turn(&mut s, "t", "a");
    failed_turn(&mut s, "turn-1");
    for wake in 1..=alondra_domain::EMPTY_TURN_WAKES {
        let LifecycleRecord::TurnEnded { wake: Some(input), .. } = last(&s, "t") else { panic!("wake {wake}: {:?}", last(&s, "t")) };
        let turn = format!("woken-{wake}");
        start_turn(&mut s, &turn, input);
        failed_turn(&mut s, &turn);
    }
    assert!(stall_case(&s).body.contains("Its turn ended with an error (`error_during_execution`)."), "{}", stall_case(&s).body);
    assert_eq!(user_cards(&s), Vec::<String>::new());
    assert_aggregate_rules(&s);
}

// spec: task-flow/no-carry-on-cards/cancelled-decision-goes-on [unit]
#[test]
fn a_decision_claude_code_stops_waiting_for_tells_the_node_to_go_on() {
    let mut s = world();
    sdk_turn(&mut s, "t", "a");
    let options = vec![
        QuestionOption { id: "postgres".into(), label: "Postgres".into(), description: None },
        QuestionOption { id: "sqlite".into(), label: "SQLite".into(), description: None },
    ];
    must(&mut s, Actor::System, Command::RecordDecisionRequest {
        task_id: "t".into(), generation: 1, epoch: 6, hold: Hold::Question, tool: Some("AskUserQuestion".into()), input: json!({}), mcp_server: None,
        prompt: DecisionPrompt::Card { body: "Which database?".into(), options, card: CardSpec::new(CardKind::Decide, "Which database?") },
    });
    let asked = decision_card_id(&"t".into(), 1, 6);
    must(&mut s, Actor::System, Command::RecordTurnBoundary { task_id: "t".into(), generation: 1, turn: "turn-1".into(), failure: None, failed: None });
    must(&mut s, Actor::System, Command::RecordDecisionAborted { task_id: "t".into(), generation: 1, epoch: 6 });
    assert!(!s.open(&s.interactions[&asked]), "the question's card is closed");
    let journal: Vec<&LifecycleRecord> = s.lifecycle_journal[&TaskId::from("t")].iter().collect();
    let [.., LifecycleRecord::Told { text: Some(told), .. }, LifecycleRecord::DecisionAborted { .. }] = journal.as_slice() else {
        panic!("the node is told before the decision ends, so no card nobody wrote is ever held: {journal:?}")
    };
    assert_eq!(told, DECISION_CANCELLED_GO_ON);
    assert_eq!(DECISION_CANCELLED_GO_ON, "Claude Code stopped waiting for the decision you asked the user for. Go on with your task; if you still need the user's decision, ask it again.");
    assert_eq!(user_cards(&s), Vec::<String>::new());
    assert_aggregate_rules(&s);
}

// spec: task-flow/no-carry-on-cards/stored-card-still-answers [unit]
#[test]
fn a_session_ended_card_stored_by_an_earlier_version_still_answers_carry_on() {
    let mut s = world();
    sdk_turn(&mut s, "t", "a");
    let card = "session-ended-t-a-1-5";
    let stored: LifecycleRecord = serde_json::from_value(json!({"kind": "host_ended", "unheard_card": card})).unwrap();
    s.lifecycle_journal.get_mut(&TaskId::from("t")).unwrap().push(stored);
    let options = vec![
        QuestionOption { id: CARRY_ON.into(), label: "Carry on".into(), description: None },
        QuestionOption { id: CANCEL_TASK.into(), label: CANCEL_TASK_LABEL.into(), description: None },
    ];
    s.interactions.insert(card.into(), Interaction {
        attachments: vec![], id: card.into(), scope: Scope::Task { task_id: "t".into() }, author: Author::System, recipient: Recipient::User,
        body: "“Work” was interrupted when its session closed: tell it how to go on".into(), blocking: true, subject: None,
        payload: InteractionPayload::Question { options, answer: None }, revision: s.revision, order: s.revision, withdrawn: false,
        card: CardSpec::new(CardKind::Decide, "“Work” was interrupted when its session closed: tell it how to go on"),
        clarification: None, snoozed_until: None, resurfaced_at_revision: None, system_card: Some(SystemCard::SessionEnded), shortened: false,
    });
    must(&mut s, user(), Command::AnswerQuestion { attachments: vec![], interaction_id: card.into(), option_id: CARRY_ON.into(), inputs: BTreeMap::new() });
    let LifecycleRecord::Answered { text: Some(text), .. } = last(&s, "t") else { panic!("answered: {:?}", last(&s, "t")) };
    assert_eq!(text, "Go on with your task: deliver your result, or ask the user through a card when you need them.");
}

// 2026-12-04, Ochito «la build de TestFlight incluye widgets y fuentes»: a turn that went idle with
// no result reached the user as «Claude's turn ended with an error (ended_without_result): tell it
// how to go on» with only «Que siga» and «Cancelar la tarea».
#[test]
fn a_turn_that_ends_without_a_result_wakes_the_node_and_then_goes_to_the_orchestrator_on_every_provider() {
    use alondra_core::accounts::Provider;
    let ended = "ended_without_result";
    for provider in [Provider::Claude, Provider::Codex] {
        let mut s = world();
        sdk_turn_on_provider(&mut s, provider, "t", "a", "turn-1", None);
        let fail = |s: &mut DomainState, turn: &str| {
            must(s, Actor::System, Command::RecordTurnBoundary { task_id: "t".into(), generation: 1, turn: turn.into(), failure: None, failed: Some(ended.into()) });
            assert_eq!(user_cards(s), Vec::<String>::new(), "{provider:?}: no card for the user after {turn}");
        };
        fail(&mut s, "turn-1");
        for wake in 1..=alondra_domain::EMPTY_TURN_WAKES {
            let LifecycleRecord::TurnEnded { wake: Some(input), text: Some(text), .. } = last(&s, "t") else { panic!("{provider:?} wake {wake}: {:?}", last(&s, "t")) };
            assert!(text.starts_with(&format!("Your turn ended with an error (`{ended}`)")), "{provider:?}: {text}");
            let turn = format!("woken-{wake}");
            start_turn(&mut s, &turn, input);
            fail(&mut s, &turn);
        }
        assert!(stall_case(&s).body.contains(&format!("Its turn ended with an error (`{ended}`).")), "{provider:?}: {}", stall_case(&s).body);
        assert_aggregate_rules(&s);
    }
}
