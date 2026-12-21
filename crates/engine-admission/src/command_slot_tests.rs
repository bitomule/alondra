//! A task whose commands run holds its working slot: the gate counts it once, hands that slot to
//! the turn that reads how its commands ended, and holds a command of a task without a slot until
//! one is free.
use super::tests::{finish, run, start, world};
use super::*;
use crate::domain_runtime::DomainRuntime;
use alondra_domain_model::command_runs::{CommandEnd, CommandRun, CommandToRun};
use alondra_domain_model::{Actor, AgentId, Command, Pause, PauseCleanup, ReadIndex, RunningReason, RuntimeObservation};

const MIN: Millis = 60_000;
const BASE: Millis = 1_000_000;

fn create(domain: &DomainRuntime, id: &str, priority: TaskPriority) {
    run(domain, Actor::Orchestrator { generation: 0 }, Command::CreateTask { priority, plan_items: None, continues: None,
        task_id: id.into(), request_id: "r".into(), title: format!("Task {id}"), agent_id: None, review_prs: false,
        dependencies: Default::default(), stack: None,
        launch: Some(alondra_domain_model::LaunchPlan::new("node", "/tmp")),
    });
}

fn limit(domain: &DomainRuntime, slots: u32) {
    domain.admission().tune(Tuning { spacing: 0, limit: Some(Limit::Fixed(slots)) });
}

/// The node of `id` hands Alondra `count` commands in the call `call`.
fn hand_commands(domain: &DomainRuntime, id: &str, call: &str, count: usize) {
    let commands = (0..count).map(|index| CommandToRun {
        arguments: vec!["bazelisk".into(), "test".into(), format!("//crates/core:core_test_{index}")],
        time_limit_minutes: None,
    }).collect();
    run(domain, Actor::Agent { agent_id: AgentId(format!("agent-{id}")) }, Command::RunCommands { task_id: id.into(), interaction_id: call.into(), commands });
}

fn command_starts(domain: &DomainRuntime, id: &str, call: &str, index: usize) {
    run(domain, Actor::System, Command::RecordCommandStarted { task_id: id.into(), run: call.into(), index, boot: "boot-1".into(), at_ms: BASE });
}

fn command_ends(domain: &DomainRuntime, id: &str, call: &str, index: usize, end: CommandEnd) {
    run(domain, Actor::System, Command::RecordCommandEnded { task_id: id.into(), run: call.into(), index, end });
}

fn exited() -> CommandEnd {
    CommandEnd::Exited { code: 0, millis: 60_000, tail: "ok".into(), output: String::new() }
}

/// The node's turn ends with nothing for anyone.
fn end_turn(domain: &DomainRuntime, id: &str) {
    let turn = domain.state().unwrap().lifecycle_of(&id.into()).unwrap().turn().expect("a turn runs").as_str().to_owned();
    run(domain, Actor::System, Command::RecordTurnBoundary { task_id: id.into(), generation: 1, turn, failure: None, failed: None });
    crate::wiring::engine(domain).working(&format!("agent-{id}"), None);
}

/// The node of `id` takes the turn the gate gave it, with what waited for it.
fn turn_starts(domain: &DomainRuntime, id: &str, now: Millis) {
    let input = domain.state().unwrap().lifecycle_of(&id.into()).unwrap().pending_inputs().first().map(|input| input.as_str().to_owned())
        .expect("an input waits for the node");
    run(domain, Actor::System, Command::RecordRuntimeFacts { task_id: id.into(), generation: 1, facts: vec![
        RuntimeObservation::TurnStarted { turn: format!("turn-{id}-given-{now}"), input },
    ] });
    crate::wiring::engine(domain).working(&format!("agent-{id}"), Some(now));
}

/// One look of the gate at `now`: it gives the free slots to what waits, as its loop does.
fn look(domain: &DomainRuntime, now: Millis) {
    tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap()
        .block_on(pass_at(domain, domain.home(), now)).unwrap();
}

fn gave_slot(domain: &DomainRuntime, id: &str) -> bool {
    domain.admission().gave_slot(&id.into())
}

/// The commands of `id` ended by themselves and the node is told how.
fn commands_end_and_node_is_told(domain: &DomainRuntime, id: &str) {
    domain.admission().commands_ended(&id.into());
    command_ends(domain, id, "call-1", 0, exited());
    message(domain, id, "The commands you handed Alondra with run_command ended");
}

/// The node of `id` hands Alondra one command, which Alondra starts, and ends its turn on it.
fn runs_a_command(domain: &DomainRuntime, id: &str) {
    start(domain, id, BASE);
    hand_commands(domain, id, "call-1", 1);
    command_starts(domain, id, "call-1", 0);
    end_turn(domain, id);
}

/// A message for the node of `id` reaches it: resting, it waits for a turn.
fn message(domain: &DomainRuntime, id: &str, text: &str) {
    run(domain, Actor::System, Command::TellNode { task_id: id.into(), text: text.into(), from_user: false, answers: None });
}

/// The node of `id` rests, and a message waits for it.
fn waits_for_its_turn(domain: &DomainRuntime, id: &str) {
    start(domain, id, BASE);
    end_turn(domain, id);
    message(domain, id, "The user wrote again");
    assert!(domain.state().unwrap().waits_for_turn(&id.into()), "{id} waits for its turn");
}

fn working(domain: &DomainRuntime) -> usize {
    domain.admission().snapshot(domain, BASE).unwrap().working
}

/// What the task list's header counts.
fn header(domain: &DomainRuntime) -> usize {
    ReadIndex::build(&domain.state().unwrap()).slots().len()
}

fn may_run(domain: &DomainRuntime, id: &str, now: Millis) -> bool {
    domain.admission().may_run_commands(domain, &id.into(), now)
}

fn may_take_turn(domain: &DomainRuntime, id: &str, now: Millis) -> bool {
    domain.admission().may_take_turn(domain, &id.into(), now)
}

fn running_reason(domain: &DomainRuntime, id: &str) -> Option<RunningReason> {
    domain.admission().record_turn_holds(domain, BASE);
    domain.state().unwrap().tasks[&TaskId::from(id)].running_reason
}

// spec: command-runs/slot/command-holds-the-slot [unit]
#[test]
fn a_task_whose_node_ended_its_turn_on_a_command_keeps_its_slot() {
    let (_home, domain) = world();
    limit(&domain, 2);
    create(&domain, "t-a", TaskPriority::Normal);

    runs_a_command(&domain, "t-a");

    assert_eq!(running_reason(&domain, "t-a"), Some(RunningReason::Commands));
    assert_eq!(working(&domain), 1, "t-a takes 1 of the 2 slots while its command runs");
    assert_eq!(header(&domain), 1, "the header counts the same working tasks as the gate");
    assert_eq!(working_tasks(&*domain, &domain.state().unwrap()), BTreeSet::from([TaskId::from("t-a")]));
}

/// With the limit at 3 and 9 open tasks, the header counts as working exactly the 3 the gate gives a
/// slot: two turns and a task whose command runs while it asks the user something.
#[test]
fn with_three_slots_and_nine_open_tasks_the_header_counts_three_working() {
    let (_home, domain) = world();
    limit(&domain, 3);
    for n in 0..9 {
        create(&domain, &format!("t-{n}"), TaskPriority::Normal);
    }
    for id in ["t-3", "t-4", "t-5"] {
        waits_for_its_turn(&domain, id);
    }
    for id in ["t-6", "t-7"] {
        start(&domain, id, BASE);
        finish(&domain, id, BASE);
    }
    start(&domain, "t-0", BASE);
    start(&domain, "t-1", BASE);
    start(&domain, "t-2", BASE);
    hand_commands(&domain, "t-2", "call-1", 1);
    command_starts(&domain, "t-2", "call-1", 0);
    finish(&domain, "t-2", BASE);

    assert_eq!(working(&domain), 3, "the gate gives 3 of 3 slots");
    let activity = ReadIndex::build(&domain.state().unwrap()).activity();
    assert_eq!((activity.needs_you, activity.working, activity.queued), (2, 3, 4),
        "the header counts the 3 tasks with a slot as working, t-2 too while it asks: {activity:?}");
}

// spec: command-runs/slot/several-commands-one-slot [unit]
#[test]
fn a_task_with_a_turn_and_four_commands_running_takes_one_slot() {
    let (_home, domain) = world();
    limit(&domain, 3);
    create(&domain, "t-a", TaskPriority::Normal);
    start(&domain, "t-a", BASE);
    hand_commands(&domain, "t-a", "call-1", 4);
    for index in 0..4 {
        command_starts(&domain, "t-a", "call-1", index);
    }

    assert_eq!(working(&domain), 1, "its turn and its 4 commands take exactly 1 of the 3 slots");
    assert_eq!(header(&domain), 1);
}

// spec: command-runs/slot/paused-node-command-holds-the-slot [unit]
#[test]
fn a_command_that_runs_while_its_node_is_paused_holds_the_slot_until_it_ends() {
    let (_home, domain) = world();
    limit(&domain, 2);
    create(&domain, "t-a", TaskPriority::Normal);
    runs_a_command(&domain, "t-a");
    run(&domain, Actor::System, Command::MoveNode { agent_id: "agent-t-a".into(), event: alondra_domain_model::NodeEvent::Paused {
        pause: Pause { reason: PauseReason::Memory, since: BASE, cut: None, turn_since: None, cleanup: PauseCleanup::Done, released: false } } });
    assert!(domain.state().unwrap().node_pause(&"agent-t-a".into()).is_some(), "its node is paused for the Mac's memory");

    assert_eq!(working(&domain), 1, "its command still holds 1 of the 2 slots");
    assert_eq!(header(&domain), 1);

    command_ends(&domain, "t-a", "call-1", 0, exited());

    assert_eq!(working(&domain), 0, "once its command ends, a paused node holds no slot");
}

// spec: command-runs/slot/stored-running-command-counts [unit]
#[test]
fn a_command_recorded_as_running_by_version_0_3_99_counts_once_read() {
    let stored = r#"{"id":"call-1","commands":[{"arguments":["bazelisk","build","//crates/core"],"time_limit_minutes":120,"started":{"boot":"boot-1","at_ms":5}}]}"#;
    let run_of_0_3_99: CommandRun = serde_json::from_str(stored).unwrap();
    let (_home, domain) = world();
    create(&domain, "t-a", TaskPriority::Normal);
    let mut task = domain.state().unwrap().tasks[&TaskId::from("t-a")].clone();
    task.command_runs = vec![run_of_0_3_99];
    assert!(alondra_domain_model::runs_commands(&task), "a command started and not ended, as 0.3.99 stored it, runs");

    runs_a_command(&domain, "t-a");
    let home = domain.home().to_path_buf();
    drop(domain);
    let reopened = crate::wiring::open(&home).unwrap();

    assert_eq!(reopened.admission().snapshot(&reopened, BASE).unwrap().working, 1, "read again, t-a takes one slot until its command ends");
    assert_eq!(ReadIndex::build(&reopened.state().unwrap()).slots().len(), 1);
}

// spec: command-runs/slot/outcome-turn-keeps-the-slot [unit]
#[test]
fn the_turn_that_reads_a_commands_outcome_takes_its_slot_without_queueing() {
    let (_home, domain) = world();
    limit(&domain, 2);
    for id in ["t-a", "t-b", "t-c"] {
        create(&domain, id, TaskPriority::Normal);
    }
    runs_a_command(&domain, "t-a");
    runs_a_command(&domain, "t-b");
    waits_for_its_turn(&domain, "t-c");
    look(&domain, BASE);
    assert!(!gave_slot(&domain, "t-c"), "both slots are taken by running commands");

    domain.admission().commands_ended(&"t-a".into());
    command_ends(&domain, "t-a", "call-1", 0, exited());
    assert_eq!(working(&domain), 2, "the outcome of t-a has not reached its node yet: it still counts");
    look(&domain, BASE + MIN);
    assert!(!gave_slot(&domain, "t-c"), "t-c still waits while t-a hands its slot over");

    message(&domain, "t-a", "The commands you handed Alondra with run_command ended");
    assert_eq!(working(&domain), 2);
    assert!(!domain.admission().waits_for_slot(&*domain, &domain.state().unwrap(), &"t-a".into()), "t-a does not wait for its own work");
    look(&domain, BASE + 2 * MIN);
    assert!(!gave_slot(&domain, "t-c"), "t-c still waits for its turn");
    assert!(may_take_turn(&domain, "t-a", BASE + 2 * MIN), "the node of t-a is woken with the outcome at once");
    assert_eq!(working(&domain), 2, "the gate counts 2 working tasks during the whole handover");
    turn_starts(&domain, "t-a", BASE + 2 * MIN);
    assert_eq!(working(&domain), 2);
    assert!(!may_take_turn(&domain, "t-c", BASE + 2 * MIN));
}

// spec: command-runs/slot/command-waits-for-a-slot [unit]
// spec: command-runs/slot/command-waits-for-a-slot-2 [unit]
#[test]
fn a_command_of_a_task_that_holds_no_slot_waits_for_its_turn() {
    let (_home, domain) = world();
    limit(&domain, 2);
    for id in ["t-a", "t-b", "t-c"] {
        create(&domain, id, TaskPriority::Normal);
    }
    start(&domain, "t-a", BASE);
    start(&domain, "t-b", BASE);
    start(&domain, "t-c", BASE);
    hand_commands(&domain, "t-c", "call-1", 1);
    end_turn(&domain, "t-c");

    assert!(!may_run(&domain, "t-c", BASE), "t-a and t-b hold both slots");
    assert_eq!(running_reason(&domain, "t-c"), Some(RunningReason::Turn), "its line says it waits for its turn");
    assert_eq!(working(&domain), 2);

    finish(&domain, "t-a", BASE + MIN);
    look(&domain, BASE + MIN);

    assert!(may_run(&domain, "t-c", BASE + MIN), "the slot t-a freed goes to the command of t-c");
    command_starts(&domain, "t-c", "call-1", 0);
    assert_eq!(running_reason(&domain, "t-c"), Some(RunningReason::Commands));
    assert_eq!(working(&domain), 2, "t-c takes the freed slot");
    assert_eq!(working_tasks(&*domain, &domain.state().unwrap()), BTreeSet::from([TaskId::from("t-b"), TaskId::from("t-c")]));
}

// spec: command-runs/slot/started-work-goes-first [unit]
#[test]
fn a_waiting_command_of_a_started_task_goes_before_a_new_start_of_its_priority() {
    let (_home, domain) = world();
    limit(&domain, 1);
    for id in ["t-holder", "t-a", "t-n"] {
        create(&domain, id, TaskPriority::Normal);
    }
    start(&domain, "t-holder", BASE);
    let new_start = Waiting { key: Key::Task("t-n".into()), priority: TaskPriority::Normal, resuming: false, since: 0 };
    assert!(domain.admission().ask(&*domain, new_start.clone(), BASE).is_err(), "the slot is taken");
    start(&domain, "t-a", BASE + MIN);
    hand_commands(&domain, "t-a", "call-1", 1);
    end_turn(&domain, "t-a");
    assert!(!may_run(&domain, "t-a", BASE + MIN));

    finish(&domain, "t-holder", BASE + 2 * MIN);
    look(&domain, BASE + 2 * MIN);

    assert!(domain.admission().ask(&*domain, new_start, BASE + 2 * MIN).is_err(), "the new start of t-n, waiting since earlier, does not get it");
    assert!(may_run(&domain, "t-a", BASE + 2 * MIN), "the waiting command of started task t-a gets it");
}

// spec: command-runs/slot/started-work-goes-first [unit]
#[test]
fn a_new_start_of_higher_priority_goes_before_a_waiting_command() {
    let (_home, domain) = world();
    limit(&domain, 1);
    create(&domain, "t-holder", TaskPriority::Normal);
    create(&domain, "t-a", TaskPriority::Normal);
    create(&domain, "t-h", TaskPriority::High);
    start(&domain, "t-holder", BASE);
    start(&domain, "t-a", BASE);
    hand_commands(&domain, "t-a", "call-1", 1);
    end_turn(&domain, "t-a");
    assert!(!may_run(&domain, "t-a", BASE), "the slot is taken");
    let high = Waiting { key: Key::Task("t-h".into()), priority: TaskPriority::High, resuming: false, since: BASE + MIN };
    assert!(domain.admission().ask(&*domain, high.clone(), BASE + MIN).is_err());

    finish(&domain, "t-holder", BASE + 2 * MIN);
    look(&domain, BASE + 2 * MIN);

    assert!(!may_run(&domain, "t-a", BASE + 2 * MIN), "the command of normal priority t-a, waiting since earlier, does not get it");
    assert_eq!(domain.admission().ask(&*domain, high, BASE + 2 * MIN), Ok(()), "the start of high priority task t-h gets it");
}

// spec: command-runs/slot/lower-limit-cuts-nothing [unit]
#[test]
fn lowering_the_limit_cuts_no_running_command_and_holds_new_work() {
    let (_home, domain) = world();
    limit(&domain, 3);
    for id in ["t-a", "t-b", "t-c", "t-d"] {
        create(&domain, id, TaskPriority::Normal);
    }
    for id in ["t-a", "t-b", "t-c"] {
        runs_a_command(&domain, id);
    }

    limit(&domain, 2);

    for id in ["t-a", "t-b", "t-c"] {
        assert!(alondra_domain_model::runs_commands(&domain.state().unwrap().tasks[&TaskId::from(id)]), "the command of {id} keeps running");
        assert!(may_run(&domain, id, BASE), "{id} keeps its slot, so a command it hands on starts");
    }
    assert_eq!(working(&domain), 3);
    waits_for_its_turn(&domain, "t-d");
    look(&domain, BASE);
    assert!(!gave_slot(&domain, "t-d"), "no new work gets a slot while 3 work for a limit of 2");
    commands_end_and_node_is_told(&domain, "t-a");
    assert!(may_take_turn(&domain, "t-a", BASE), "t-a reads its outcome with the slot it held");
    turn_starts(&domain, "t-a", BASE);
    end_turn(&domain, "t-a");
    look(&domain, BASE + MIN);
    assert!(!gave_slot(&domain, "t-d"), "2 still work for a limit of 2");
    commands_end_and_node_is_told(&domain, "t-b");
    assert!(may_take_turn(&domain, "t-b", BASE + MIN));
    turn_starts(&domain, "t-b", BASE + MIN);
    end_turn(&domain, "t-b");
    look(&domain, BASE + 2 * MIN);
    assert!(may_take_turn(&domain, "t-d", BASE + 2 * MIN), "fewer than 2 work: t-d gets a slot");
}

// spec: command-runs/slot/restart-frees-the-slot [unit]
#[test]
fn after_a_restart_the_turn_that_reads_a_cut_command_queues_like_any_other() {
    let (_home, domain) = world();
    limit(&domain, 1);
    create(&domain, "t-a", TaskPriority::Normal);
    create(&domain, "t-b", TaskPriority::Normal);
    runs_a_command(&domain, "t-a");
    waits_for_its_turn(&domain, "t-b");
    look(&domain, BASE);
    assert!(!gave_slot(&domain, "t-b"), "t-a holds the only slot");
    let home = domain.home().to_path_buf();
    drop(domain);
    let domain = crate::wiring::open(&home).unwrap();
    limit(&domain, 1);

    command_ends(&domain, "t-a", "call-1", 0, CommandEnd::Cut);
    message(&domain, "t-a", "The commands you handed Alondra with run_command ended");

    assert_eq!(working(&domain), 0, "the slot of t-a is free until its turn is granted");
    look(&domain, BASE + MIN);
    assert!(may_take_turn(&domain, "t-b", BASE + MIN), "t-b waited first and takes the slot");
    assert!(!may_take_turn(&domain, "t-a", BASE + MIN), "the turn of t-a that reads it was cut waits in the queue");
}
