//! A task the user answers goes back to work before anything new starts, one over the limit while
//! its prompt cache lives. The clock is the test's: every look of the gate names its time.
use super::tests::{Home, ask, enqueue, healthy, run, start, start_admitted, world};
use super::*;
use crate::domain_runtime::DomainRuntime;
use alondra_core::Machine;
use alondra_domain_model::{Actor, AgentId, CardKind, CardSpec, Command, CommandEnvelope, DecisionPrompt, InputValue, PROTOCOL_VERSION, Recipient};
use alondra_engine_ports::disk::Space;
use alondra_engine_ports::sdk::LastRequest;
use std::sync::Arc;

const MINUTE: Millis = 60_000;
const HOUR: Millis = 60 * MINUTE;

/// The virtual clock's `hours:minutes`.
fn at(hours: Millis, minutes: Millis) -> Millis {
    hours * HOUR + minutes * MINUTE
}

fn create(domain: &DomainRuntime, id: &str) {
    run(domain, Actor::Orchestrator { generation: 0 }, Command::CreateTask { priority: Default::default(), plan_items: None, continues: None,
        task_id: id.into(), request_id: "r".into(), title: format!("Task {id}"), agent_id: None, review_prs: false,
        dependencies: Default::default(), stack: None, launch: Some(alondra_domain_model::LaunchPlan::new("node", "/tmp")),
    });
}

fn three_slots(domain: &DomainRuntime) {
    domain.admission().tune(Tuning { spacing: 0, limit: Some(Limit::Fixed(3)) });
}

/// The limit is 3 and `tasks` work since 9:00.
fn working(tasks: &[&str]) -> (Home, Arc<DomainRuntime>) {
    let (home, domain) = world();
    three_slots(&domain);
    for id in tasks {
        create(&domain, id);
        start(&domain, id, at(9, 0));
    }
    (home, domain)
}

fn prioritize(domain: &DomainRuntime, id: &str, priority: TaskPriority) {
    run(domain, Actor::User { user_id: "u".into() }, Command::SetPriority { task_id: id.into(), priority });
}

fn requested(domain: &DomainRuntime, id: &str, requested_at: Millis) {
    crate::wiring::engine(domain).script().last_requests.insert(id.into(), LastRequest { tokens: 150_000, requested_at, cache_ms: HOUR });
}

fn end_turn(domain: &DomainRuntime, id: &str) {
    let turn = domain.state().unwrap().lifecycle_of(&id.into()).unwrap().turn().expect("a turn runs").as_str().to_owned();
    run(domain, Actor::System, Command::RecordTurnBoundary { task_id: id.into(), generation: 1, turn, failure: None, failed: None });
}

/// `id` asks the user a blocking question and waits for the answer.
fn asks(domain: &DomainRuntime, id: &str) -> String {
    let card = format!("q-{id}");
    let options = vec![alondra_domain_model::QuestionOption { id: "yes".into(), label: "Yes".into(), description: None }];
    run(domain, Actor::Agent { agent_id: AgentId(format!("agent-{id}")) }, Command::AskQuestion {
        attachments: vec![], interaction_id: card.as_str().into(), scope: alondra_domain_model::Scope::Task { task_id: id.into() },
        recipient: Recipient::User, body: "Ship it?".into(), blocking: true,
        card: CardSpec::question("Ship it?", &options), options,
    });
    end_turn(domain, id);
    card
}

fn answer(domain: &DomainRuntime, card: &str, option: &str) -> Result<(), impl std::fmt::Debug> {
    let state = domain.state().unwrap();
    domain.execute(&Actor::User { user_id: "u".into() }, &CommandEnvelope {
        protocol_version: PROTOCOL_VERSION, data_epoch: state.data_epoch.clone(), command_id: alondra_foundation::random_hex(8).into(),
        expected_revision: state.revision, command: Command::AnswerQuestion { attachments: vec![], interaction_id: card.into(), option_id: option.into(),
            inputs: std::collections::BTreeMap::from([(alondra_domain_model::ANSWER_TEXT.to_owned(), InputValue::Text("Yes".into()))]) },
    }, None, || Ok(())).map(|_| ())
}

/// The user answers the card of `id`, and what Alondra's outbox does next: the node is told.
fn answers(domain: &DomainRuntime, id: &str) {
    let card = format!("q-{id}");
    answer(domain, &card, "yes").unwrap();
    if domain.state().unwrap().lifecycle_of(&id.into()).unwrap().pending_inputs().is_empty() {
        run(domain, Actor::System, Command::TellNode { task_id: id.into(), text: "Answer: yes".into(), from_user: true, answers: Some(card.as_str().into()) });
    }
}

/// `id` waits for the user, with its last request to the model at `requested_at`.
fn waits_for_the_user(domain: &DomainRuntime, id: &str, requested_at: Millis) {
    create(domain, id);
    start(domain, id, requested_at);
    requested(domain, id, requested_at);
    asks(domain, id);
}

fn answered_at(domain: &DomainRuntime, id: &str, now: Millis) -> bool {
    answers(domain, id);
    takes_turn(domain, id, now)
}

fn takes_turn(domain: &DomainRuntime, id: &str, now: Millis) -> bool {
    domain.admission().may_take_turn(domain, &id.into(), now)
}

fn pass(domain: &DomainRuntime, home: &Home, now: Millis) {
    tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap()
        .block_on(pass_at(domain, &home.0, now)).unwrap();
}

fn ends(domain: &DomainRuntime, id: &str) {
    run(domain, Actor::User { user_id: "u".into() }, Command::CancelTask { task_id: id.into(), reason: None });
}

fn count(domain: &DomainRuntime, now: Millis) -> usize {
    domain.admission().snapshot(domain, now).unwrap().working
}

/// The first of the queue and why it waits.
fn head(domain: &DomainRuntime, now: Millis) -> (Key, Hold) {
    let snapshot = domain.admission().snapshot(domain, now).unwrap();
    let (waiting, hold) = snapshot.next_held().expect("something waits");
    (waiting.key.clone(), hold)
}

fn turn(id: &str) -> Key {
    Key::Turn(id.into())
}

fn short_memory(domain: &DomainRuntime, now: Millis) {
    crate::machine_watch::pace(domain, &Machine { at: now, memory_total: 16 << 30, memory_available: 1 << 30,
        memory_free_percent: Some(8), cpus: 11, ..Machine::default() });
}

fn plenty_of_memory(domain: &DomainRuntime, from: Millis) {
    for step in 0..40 {
        crate::machine_watch::pace(domain, &Machine { at: from + step * 10_000, memory_total: 16 << 30, memory_available: 12 << 30,
            memory_free_percent: Some(75), cpus: 11, ..Machine::default() });
    }
}

// spec: disk-gate.answered-turn/waiting-takes-no-slot
#[test]
fn a_task_waiting_for_the_user_holds_no_slot() {
    let (_home, domain) = working(&["alpha", "bravo"]);
    waits_for_the_user(&domain, "charlie", at(10, 0));
    create(&domain, "delta");
    enqueue(&domain, "delta", at(10, 1));
    assert_eq!(count(&domain, at(10, 2)), 2);
    assert_eq!(ask(&domain, "delta", at(10, 2)), Ok(()));
}

// spec: disk-gate.answered-turn/answer-goes-over-the-cap
#[test]
fn an_answer_within_the_hour_goes_back_to_work_with_every_slot_busy() {
    let (_home, domain) = working(&["alpha", "bravo", "delta"]);
    waits_for_the_user(&domain, "charlie", at(10, 0));
    assert!(answered_at(&domain, "charlie", at(10, 40)));
    assert_eq!(count(&domain, at(10, 40)), 4);
    let snapshot = domain.admission().snapshot(&*domain, at(10, 40)).unwrap();
    for id in ["alpha", "bravo", "delta"] {
        assert!(snapshot.working_tasks.contains(&id.into()), "{id} goes on working");
    }
}

/// "charlie" works over the limit next to "alpha", "bravo" and "delta".
fn one_over() -> (Home, Arc<DomainRuntime>) {
    let (home, domain) = working(&["alpha", "bravo", "delta"]);
    waits_for_the_user(&domain, "charlie", at(10, 0));
    assert!(answered_at(&domain, "charlie", at(10, 5)));
    start_turn(&domain, "charlie", at(10, 5));
    assert_eq!(count(&domain, at(10, 5)), 4);
    (home, domain)
}

/// The node of `id` takes the input that waited for its slot.
fn start_turn(domain: &DomainRuntime, id: &str, now: Millis) {
    let input = domain.state().unwrap().lifecycle_of(&id.into()).unwrap().pending_inputs()[0].as_str().to_owned();
    run(domain, Actor::System, Command::RecordRuntimeFacts { task_id: id.into(), generation: 1,
        facts: vec![alondra_domain_model::RuntimeObservation::TurnStarted { turn: format!("turn-{id}-{now}"), input }] });
}

// spec: disk-gate.answered-turn/over-the-cap-holds-new-starts
#[test]
fn while_a_task_works_over_the_limit_nothing_new_starts() {
    let (_home, domain) = one_over();
    create(&domain, "echo");
    enqueue(&domain, "echo", at(10, 6));
    ends(&domain, "alpha");
    assert_eq!(count(&domain, at(10, 7)), 3);
    assert!(matches!(ask(&domain, "echo", at(10, 7)), Err(Hold::Slots { working: 3, limit: 3 })));
    ends(&domain, "bravo");
    assert_eq!(ask(&domain, "echo", at(10, 8)), Ok(()));
}

// spec: disk-gate.answered-turn/one-over-the-cap
#[test]
fn only_one_answered_task_goes_over_the_limit_at_a_time() {
    let (_home, domain) = working(&["alpha", "bravo"]);
    waits_for_the_user(&domain, "foxtrot", at(10, 30));
    create(&domain, "delta");
    start(&domain, "delta", at(10, 31));
    waits_for_the_user(&domain, "charlie", at(10, 32));
    create(&domain, "golf");
    start(&domain, "golf", at(10, 33));
    assert_eq!(count(&domain, at(10, 33)), 4);
    assert!(!answered_at(&domain, "foxtrot", at(10, 45)));
    assert_eq!(head(&domain, at(10, 45)).0, turn("foxtrot"));
    assert_eq!(count(&domain, at(10, 45)), 4);
}

// spec: disk-gate.answered-turn/expired-cache-waits-for-a-slot
#[test]
fn an_answer_after_the_hour_waits_for_a_slot() {
    let (_home, domain) = working(&["alpha", "bravo", "delta"]);
    waits_for_the_user(&domain, "charlie", at(10, 0));
    assert!(!answered_at(&domain, "charlie", at(11, 0)));
    assert_eq!(head(&domain, at(11, 0)), (turn("charlie"), Hold::Slots { working: 3, limit: 3 }));
    assert_eq!(count(&domain, at(11, 0)), 3);
}

// spec: disk-gate.answered-turn/unknown-last-request-waits
#[test]
fn an_answered_task_whose_last_request_is_unknown_waits_for_a_slot() {
    let (_home, domain) = working(&["alpha", "bravo", "delta"]);
    create(&domain, "charlie");
    start(&domain, "charlie", at(10, 0));
    asks(&domain, "charlie");
    assert!(!answered_at(&domain, "charlie", at(10, 1)));
    assert_eq!(head(&domain, at(10, 1)).0, turn("charlie"));
}

// spec: disk-gate.answered-turn/answered-ahead-of-new-starts
#[test]
fn an_answered_task_takes_a_freed_slot_before_a_new_start_of_higher_priority() {
    let (home, domain) = working(&["alpha", "bravo", "delta"]);
    create(&domain, "echo");
    prioritize(&domain, "echo", TaskPriority::High);
    enqueue(&domain, "echo", at(9, 0));
    create(&domain, "charlie");
    start(&domain, "charlie", at(9, 30));
    asks(&domain, "charlie");
    assert!(!answered_at(&domain, "charlie", at(11, 0)));
    ends(&domain, "alpha");
    assert!(ask(&domain, "echo", at(11, 1)).is_err(), "asked before the gate looks, the slot is still the answered task's");
    pass(&domain, &home, at(11, 1));
    assert!(domain.admission().gave_slot(&"charlie".into()));
    assert!(ask(&domain, "echo", at(11, 2)).is_err());
}

// spec: disk-gate.answered-turn/answered-tasks-by-priority-then-age
#[test]
fn among_answered_tasks_priority_goes_first_and_then_the_oldest_answer() {
    let (home, domain) = working(&["alpha", "bravo", "delta"]);
    for id in ["charlie", "golf", "hotel"] {
        create(&domain, id);
        start(&domain, id, at(9, 30));
        asks(&domain, id);
    }
    prioritize(&domain, "golf", TaskPriority::High);
    for (id, now) in [("hotel", at(10, 50)), ("charlie", at(11, 0)), ("golf", at(11, 10))] {
        assert!(!answered_at(&domain, id, now));
    }
    let mut order = vec![];
    for ending in ["alpha", "bravo", "delta"] {
        ends(&domain, ending);
        pass(&domain, &home, at(11, 20));
        for id in ["charlie", "golf", "hotel"] {
            if domain.admission().gave_slot(&id.into()) && !order.contains(&id) {
                order.push(id);
            }
        }
    }
    assert_eq!(order, ["golf", "hotel", "charlie"]);
}

// spec: disk-gate.answered-turn/permission-answer-goes-over-the-cap
#[test]
fn an_answer_to_a_permission_held_inside_a_turn_goes_on_the_same_way() {
    let (_home, domain) = working(&["alpha", "bravo", "delta"]);
    create(&domain, "charlie");
    start_admitted(&domain, "charlie", at(10, 0), crate::domain_store::admit_deciding_through_sdk);
    requested(&domain, "charlie", at(10, 0));
    crate::domain_store::keep_permission_request(&domain, &"charlie".into(), 1);
    run(&domain, Actor::System, Command::RecordDecisionRequest { task_id: "charlie".into(), generation: 1, epoch: 1,
        hold: alondra_domain_model::Hold::Permission, tool: Some("Bash".into()), input: serde_json::json!({"command": "make"}), mcp_server: None,
        prompt: DecisionPrompt::Card { body: "Run make".into(), options: alondra_domain_model::Hold::Permission.options(),
            card: CardSpec::new(CardKind::Authorize, "Run make") } });
    let card = domain.state().unwrap().interactions.values().find(|card| card.body == "Run make").expect("the permission's card").id.0.clone();
    answer(&domain, &card, alondra_domain_model::Hold::ALLOW).unwrap();
    assert!(takes_turn(&domain, "charlie", at(10, 5)));
    assert_eq!(count(&domain, at(10, 5)), 4);
}

// spec: disk-gate.answered-turn/memory-holds-the-extra-place
#[test]
fn memory_with_no_room_for_one_more_node_holds_the_answered_task() {
    let (_home, domain) = working(&["alpha", "bravo", "delta"]);
    waits_for_the_user(&domain, "charlie", at(10, 0));
    short_memory(&domain, at(10, 9));
    assert!(!answered_at(&domain, "charlie", at(10, 10)));
    let (key, hold) = head(&domain, at(10, 10));
    assert!(key == turn("charlie") && matches!(hold, Hold::Memory { .. }), "{key:?} {hold:?}");
    assert_eq!(count(&domain, at(10, 10)), 3);
}

// spec: disk-gate.answered-turn/disk-holds-the-extra-place
#[test]
fn a_disk_under_its_floor_holds_the_answered_task() {
    let (_home, domain) = working(&["alpha", "bravo", "delta"]);
    waits_for_the_user(&domain, "charlie", at(10, 0));
    domain.machine_watch().measure_disk(Space { free: 1 << 30, purgeable: 0, total: 500 << 30 });
    assert!(!answered_at(&domain, "charlie", at(10, 10)));
    let (key, hold) = head(&domain, at(10, 10));
    assert!(key == turn("charlie") && matches!(hold, Hold::Disk { .. }), "{key:?} {hold:?}");
}

// spec: disk-gate.answered-turn/right-survives-a-restart
#[test]
fn the_right_to_go_over_the_limit_survives_a_restart() {
    let (home, domain) = working(&["alpha", "bravo", "delta"]);
    waits_for_the_user(&domain, "charlie", at(10, 0));
    short_memory(&domain, at(10, 9));
    assert!(!answered_at(&domain, "charlie", at(10, 10)));
    drop(domain);
    let domain = crate::wiring::open(&home.0).unwrap();
    three_slots(&domain);
    requested(&domain, "charlie", at(10, 0));
    healthy(&domain);
    plenty_of_memory(&domain, at(11, 20));
    pass(&domain, &home, at(11, 30));
    let held = domain.admission().snapshot(&domain, at(11, 30)).unwrap().next_held().map(|(waiting, hold)| (waiting.key.clone(), hold));
    assert!(domain.admission().gave_slot(&"charlie".into()), "the answer came at 10:10, within the hour: {held:?}");
    assert_eq!(count(&domain, at(11, 30)), 4);
}

// spec: disk-gate.answered-turn/answer-arrives-twice
#[test]
fn the_same_answer_arriving_twice_gives_one_turn() {
    let (home, domain) = working(&["alpha", "bravo", "delta"]);
    waits_for_the_user(&domain, "charlie", at(10, 0));
    answers(&domain, "charlie");
    assert!(answer(&domain, "q-charlie", "yes").is_err());
    assert!(takes_turn(&domain, "charlie", at(10, 10)));
    pass(&domain, &home, at(10, 10));
    assert!(takes_turn(&domain, "charlie", at(10, 10)));
    assert_eq!(count(&domain, at(10, 10)), 4);
}

#[test]
fn a_message_that_answers_nothing_never_goes_over_the_limit() {
    let (_home, domain) = working(&["alpha", "bravo", "delta"]);
    create(&domain, "charlie");
    start(&domain, "charlie", at(10, 0));
    requested(&domain, "charlie", at(10, 0));
    end_turn(&domain, "charlie");
    run(&domain, Actor::System, Command::TellNode { task_id: "charlie".into(), text: "Go on".into(), from_user: true, answers: None });
    assert!(!takes_turn(&domain, "charlie", at(10, 1)));
    assert_eq!(count(&domain, at(10, 1)), 3);
}

#[test]
fn each_answer_keeps_when_its_next_turn_started_and_what_its_first_request_cost() {
    let (_home, domain) = working(&["alpha"]);
    let rows = || domain.store.lock().unwrap().metrics_inputs(alondra_core::now_millis()).unwrap().answers;
    asks(&domain, "alpha");
    answers(&domain, "alpha");
    domain.store.lock().unwrap().record_answer_request("alpha", 7, 3).unwrap();
    let [waiting] = &rows()[..] else { panic!("one answer: {:?}", rows()) };
    assert_eq!((waiting.started_at, waiting.written), (None, None), "a request before the turn starts is not the answer's");
    start_turn(&domain, "alpha", at(10, 0));
    for (written, read) in [(2_000, 150_000), (9, 9)] {
        domain.store.lock().unwrap().record_answer_request("alpha", written, read).unwrap();
    }
    let [taken] = &rows()[..] else { panic!("one answer: {:?}", rows()) };
    assert!(taken.started_at >= Some(taken.answered_at), "{taken:?}");
    assert_eq!((taken.written, taken.read), (Some(2_000), Some(150_000)), "only the first request counts");
}
