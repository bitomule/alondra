//! A task whose commands run uses its working slot: the gate counts it once, the turn that reads how
//! its commands ended goes on with it, and a command of a task without a slot waits until one is free.
use super::tests::{Home, finish, run, sample, start, world};
use super::*;
use crate::domain_runtime::DomainRuntime;
use alondra_domain_model::command_runs::{CommandEnd, CommandRun, CommandToRun};
use alondra_domain_model::{Actor, AgentId, CardSpec, Command, DeliveryTarget, MergeMethod, Pause, PauseCleanup, PrState, ReadIndex, RunningReason, RuntimeObservation, Tally};

pub(super) const MIN: Millis = 60_000;
pub(super) const BASE: Millis = 1_000_000;

pub(super) fn create(domain: &DomainRuntime, id: &str, priority: TaskPriority) {
    run(domain, Actor::Orchestrator { generation: 0 }, Command::CreateTask { priority, plan_items: None, continues: None,
        task_id: id.into(), request_id: "r".into(), title: format!("Task {id}"), agent_id: None, review_prs: false,
        dependencies: Default::default(), stack: None,
        launch: Some(alondra_domain_model::LaunchPlan::new("node", "/tmp")),
    });
}

pub(super) fn limit(domain: &DomainRuntime, slots: u32) {
    domain.admission().tune(Tuning { spacing: 0, limit: Some(Limit::Fixed(slots)) });
}

/// The node of `id` hands Alondra `count` commands in the call `call`.
pub(super) fn hand_commands(domain: &DomainRuntime, id: &str, call: &str, count: usize) {
    let commands = (0..count).map(|index| CommandToRun {
        arguments: vec!["bazelisk".into(), "test".into(), format!("//crates/core:core_test_{index}")],
        time_limit_minutes: None,
    }).collect();
    run(domain, Actor::Agent { agent_id: AgentId(format!("agent-{id}")) }, Command::RunCommands { task_id: id.into(), interaction_id: call.into(), commands });
}

pub(super) fn command_starts(domain: &DomainRuntime, id: &str, call: &str, index: usize) {
    run(domain, Actor::System, Command::RecordCommandStarted { task_id: id.into(), run: call.into(), index, boot: "boot-1".into(), at_ms: BASE });
}

pub(super) fn command_ends(domain: &DomainRuntime, id: &str, call: &str, index: usize, end: CommandEnd) {
    run(domain, Actor::System, Command::RecordCommandEnded { task_id: id.into(), run: call.into(), index, end });
}

pub(super) fn exited() -> CommandEnd {
    CommandEnd::Exited { code: 0, millis: 60_000, tail: "ok".into(), output: String::new() }
}

/// The node's turn ends with nothing for anyone.
pub(super) fn end_turn(domain: &DomainRuntime, id: &str) {
    let turn = domain.state().unwrap().lifecycle_of(&id.into()).unwrap().turn().expect("a turn runs").as_str().to_owned();
    run(domain, Actor::System, Command::RecordTurnBoundary { task_id: id.into(), generation: 1, turn, failure: None, failed: None });
    crate::wiring::engine(domain).working(&format!("agent-{id}"), None);
}

/// The node of `id` takes the turn the gate gave it, with what waited for it.
pub(super) fn turn_starts(domain: &DomainRuntime, id: &str, now: Millis) {
    let input = domain.state().unwrap().lifecycle_of(&id.into()).unwrap().pending_inputs().first().map(|input| input.as_str().to_owned())
        .expect("an input waits for the node");
    run(domain, Actor::System, Command::RecordRuntimeFacts { task_id: id.into(), generation: 1, facts: vec![
        RuntimeObservation::TurnStarted { turn: format!("turn-{id}-given-{now}"), input },
    ] });
    crate::wiring::engine(domain).working(&format!("agent-{id}"), Some(now));
}

/// One look of the gate at `now`: it gives the free slots to what waits, as its loop does.
pub(super) fn look(domain: &DomainRuntime, now: Millis) {
    tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap()
        .block_on(pass_at(domain, domain.home(), now)).unwrap();
}

pub(super) fn gave_slot(domain: &DomainRuntime, id: &str) -> bool {
    domain.admission().gave_slot(&id.into())
}

/// The commands of `id` ended by themselves and the node is told how.
fn commands_end_and_node_is_told(domain: &DomainRuntime, id: &str) {
    command_ends(domain, id, "call-1", 0, exited());
    message(domain, id, "The commands you handed Alondra with run_command ended");
}

/// The node of `id` hands Alondra one command, which Alondra starts, and ends its turn on it.
pub(super) fn runs_a_command(domain: &DomainRuntime, id: &str) {
    start(domain, id, BASE);
    hand_commands(domain, id, "call-1", 1);
    command_starts(domain, id, "call-1", 0);
    end_turn(domain, id);
}

/// A message for the node of `id` reaches it: resting, it waits for a turn.
pub(super) fn message(domain: &DomainRuntime, id: &str, text: &str) {
    run(domain, Actor::System, Command::TellNode { task_id: id.into(), text: text.into(), from_user: false, answers: None });
}

/// The node of `id` rests, and a message waits for it.
pub(super) fn waits_for_its_turn(domain: &DomainRuntime, id: &str) {
    start(domain, id, BASE);
    end_turn(domain, id);
    message(domain, id, "The user wrote again");
    assert!(domain.state().unwrap().waits_for_turn(&id.into()), "{id} waits for its turn");
}

pub(super) fn working(domain: &DomainRuntime) -> usize {
    domain.admission().snapshot(domain, BASE).unwrap().working
}

/// What the task list's header counts.
pub(super) fn header(domain: &DomainRuntime) -> usize {
    ReadIndex::build(&domain.state().unwrap()).slots().len()
}

fn may_run(domain: &DomainRuntime, id: &str, now: Millis) -> bool {
    domain.admission().may_run_commands(domain, &id.into(), now)
}

pub(super) fn may_take_turn(domain: &DomainRuntime, id: &str, now: Millis) -> bool {
    domain.admission().may_take_turn(domain, &id.into(), now)
}

pub(super) fn running_reason(domain: &DomainRuntime, id: &str) -> Option<RunningReason> {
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

/// With the limit at 3 and 9 open tasks, the header counts as working exactly the 3 that use a slot of
/// the gate: two turns and a task whose command runs. One that asks the user while its command runs
/// lends its slot and counts in the inbox.
#[test]
fn with_three_slots_and_nine_open_tasks_the_header_counts_three_working() {
    let (_home, domain) = world();
    limit(&domain, 3);
    for n in 0..9 {
        create(&domain, &format!("t-{n}"), TaskPriority::Normal);
    }
    start(&domain, "t-0", BASE);
    start(&domain, "t-1", BASE);
    runs_a_command(&domain, "t-2");
    for id in ["t-6", "t-7"] {
        start(&domain, id, BASE);
        finish(&domain, id, BASE);
    }
    start(&domain, "t-8", BASE);
    hand_commands(&domain, "t-8", "call-1", 1);
    command_starts(&domain, "t-8", "call-1", 0);
    finish(&domain, "t-8", BASE);
    for id in ["t-3", "t-4", "t-5"] {
        waits_for_its_turn(&domain, id);
    }
    look(&domain, BASE);

    assert_eq!(working(&domain), 3, "the gate gives 3 of 3 slots");
    let activity = ReadIndex::build(&domain.state().unwrap()).activity();
    assert_eq!((activity.needs_you, activity.working, activity.queued), (3, 3, 3),
        "the header counts the 3 tasks that use a slot as working, and t-8 in the inbox while it asks: {activity:?}");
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

    assert!(may_run(&domain, "t-c", BASE + MIN), "the command of t-c starts in the slot t-a lends");
    command_starts(&domain, "t-c", "call-1", 0);
    assert_eq!(running_reason(&domain, "t-c"), Some(RunningReason::Commands));
    assert_eq!(working(&domain), 2, "t-c works in the slot t-a lends");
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
    finish(&domain, "t-a", BASE);
    look(&domain, BASE + MIN);
    assert!(!gave_slot(&domain, "t-d"), "2 still work for a limit of 2");
    commands_end_and_node_is_told(&domain, "t-b");
    assert!(may_take_turn(&domain, "t-b", BASE + MIN));
    turn_starts(&domain, "t-b", BASE + MIN);
    finish(&domain, "t-b", BASE + MIN);
    look(&domain, BASE + 2 * MIN);
    assert!(may_take_turn(&domain, "t-d", BASE + 2 * MIN), "fewer than 2 work: t-d gets a slot");
}

/// What is left for the node of a task whose pull request merged.
#[derive(Clone, Copy, Debug)]
enum Left {
    WorkAfterTheMerge,
    Cleanup,
}

const LEFT: [Left; 2] = [Left::WorkAfterTheMerge, Left::Cleanup];

/// The pull request of `id`, whose first turn runs, merges with `left` to do, and `id` gives its
/// slot back.
fn merges(domain: &DomainRuntime, id: &str, left: Left) {
    let (agent, user) = (Actor::Agent { agent_id: AgentId(format!("agent-{id}")) }, Actor::User { user_id: "u".into() });
    let pr = format!("pr-{id}");
    let targets = || vec![DeliveryTarget::PullRequest { pr_id: pr.clone().into(), head: "head1".into() }];
    run(domain, agent.clone(), Command::RegisterPr {
        task_id: id.into(), pr_id: pr.clone().into(), host: "github.com".into(), repository: "owner/repo".into(), number: 1,
        head: "head1".into(), base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None,
    });
    if let Left::WorkAfterTheMerge = left {
        run(domain, agent.clone(), Command::DeclarePostMergeWork { task_id: id.into(), reason: Some("Watch the release".into()), waits_for: vec![] });
    }
    run(domain, agent, Command::PresentResult {
        attachments: vec![], task_id: id.into(), interaction_id: format!("final-{id}").into(), body: "Done".into(), is_final: true, nothing_to_review: false,
        targets: targets(), checklist: vec![], card: CardSpec::delivery("Review the result", &[], true),
    });
    end_turn(domain, id);
    let accept = Command::AcceptDelivery { presentation_id: format!("final-{id}").into(), targets: targets() };
    for observation in domain.state().unwrap().mergeable_observations(&accept) {
        run(domain, Actor::System, observation);
    }
    run(domain, user, accept);
    run(domain, Actor::System, Command::ObservePrState {
        pr_id: pr.into(), head: "head1".into(), base: "main".into(), state: PrState::Merged, merged_head: Some("head1".into()),
    });
    run(domain, Actor::System, Command::ReturnSlots { task_ids: [id.into()].into() });
    let state = domain.state().unwrap();
    let task = &state.tasks[&TaskId::from(id)];
    assert!(task.closing() && !task.over() && !task.owns_slot(), "{left:?}: {id} merged, is not over and holds no slot");
}

/// The node of `id` hands Alondra the command in the turn it does what is left in, and ends it.
fn hands_a_command_after_the_merge(domain: &DomainRuntime, id: &str) {
    if domain.state().unwrap().lifecycle_of(&id.into()).unwrap().pending_inputs().is_empty() {
        message(domain, id, "Your pull request merged");
    }
    turn_starts(domain, id, BASE);
    hand_commands(domain, id, "after-merge", 1);
    end_turn(domain, id);
}

/// With a limit of 1, «t-b» works and the command «t-a» handed over after its merge waits.
fn command_waits(left: Left) -> (Home, Arc<DomainRuntime>) {
    let (home, domain) = world();
    limit(&domain, 1);
    create(&domain, "t-a", TaskPriority::Normal);
    create(&domain, "t-b", TaskPriority::Normal);
    start(&domain, "t-a", BASE);
    merges(&domain, "t-a", left);
    start(&domain, "t-b", BASE);
    hands_a_command_after_the_merge(&domain, "t-a");
    (home, domain)
}

fn tally(domain: &DomainRuntime, id: &str) -> Option<Tally> {
    ReadIndex::build(&domain.state().unwrap()).task(&id.into()).unwrap().tally()
}

// spec: command-runs/slot/command-after-the-merge-waits [unit]
#[test]
fn a_command_handed_over_after_the_merge_waits_for_a_slot_in_the_queue_of_the_turns() {
    for left in LEFT {
        let (_home, domain) = command_waits(left);
        look(&domain, BASE + MIN);

        assert!(!may_run(&domain, "t-a", BASE + MIN), "{left:?}: it does not start while t-b works");
        assert_eq!(waiting_turns(&domain.state().unwrap()), BTreeSet::from([TaskId::from("t-a")]), "{left:?}: t-a waits in the queue of the turns");
        assert_eq!((working(&domain), header(&domain)), (1, 1), "{left:?}: only t-b counts");
        assert_eq!(tally(&domain, "t-a"), Some(Tally::Queued), "{left:?}");
        let in_progress = matches!(left, Left::WorkAfterTheMerge);
        assert_eq!(running_reason(&domain, "t-a"), in_progress.then_some(RunningReason::Turn), "{left:?}");
    }
}

// spec: command-runs/slot/command-after-the-merge-starts [unit]
#[test]
fn a_command_handed_over_after_the_merge_starts_before_a_new_task_of_its_priority_and_counts() {
    for left in LEFT {
        let (_home, domain) = command_waits(left);
        create(&domain, "t-n", TaskPriority::Normal);
        let new_start = Waiting { key: Key::Task("t-n".into()), priority: TaskPriority::Normal, resuming: false, since: 0 };
        assert!(domain.admission().ask(&*domain, new_start.clone(), BASE).is_err(), "{left:?}: the slot is taken");
        assert!(!may_run(&domain, "t-a", BASE + MIN), "{left:?}");

        finish(&domain, "t-b", BASE + 2 * MIN);
        look(&domain, BASE + 2 * MIN);

        assert!(domain.admission().ask(&*domain, new_start.clone(), BASE + 2 * MIN).is_err(), "{left:?}: t-n, waiting since earlier, does not start");
        assert!(may_run(&domain, "t-a", BASE + 2 * MIN), "{left:?}: the command of t-a starts");
        command_starts(&domain, "t-a", "after-merge", 0);
        look(&domain, BASE + 3 * MIN);
        assert_eq!((working(&domain), header(&domain)), (1, 1), "{left:?}: 1 of 1 works while the command runs");
        assert_eq!(tally(&domain, "t-a"), Some(Tally::Working), "{left:?}");
        assert!(domain.admission().ask(&*domain, new_start, BASE + 3 * MIN).is_err(), "{left:?}: t-n still waits while the command runs");
    }
}

// spec: command-runs/slot/message-after-the-merge-goes-first [unit]
#[test]
fn a_message_for_the_node_of_a_merged_task_does_not_wait_for_its_command() {
    for left in LEFT {
        let (_home, domain) = command_waits(left);
        look(&domain, BASE + MIN);
        run(&domain, Actor::System, Command::TellNode { task_id: "t-a".into(), text: "Which version is it?".into(), from_user: true, answers: None });

        assert!(!may_run(&domain, "t-a", BASE + MIN), "{left:?}: the command does not start with that message");
        assert!(may_take_turn(&domain, "t-a", BASE + MIN), "{left:?}: the turn that reads it goes on with t-b at work and a limit of 1");
        assert_eq!((working(&domain), header(&domain)), (1, 1), "{left:?}: and counts for nobody");
        assert!(!may_run(&domain, "t-a", BASE + MIN), "{left:?}: the command still waits once the turn was given");
        turn_starts(&domain, "t-a", BASE + MIN);

        assert!(!domain.state().unwrap().tasks[&TaskId::from("t-a")].owns_slot(), "{left:?}: the turn that reads the message takes no slot");
        assert!(domain.state().unwrap().lifecycle_of(&"t-b".into()).unwrap().turn().is_some(), "{left:?}: t-b still works");
        assert!(!may_run(&domain, "t-a", BASE + MIN), "{left:?}: the command still waits while the turn runs");
        end_turn(&domain, "t-a");
        look(&domain, BASE + 2 * MIN);
        assert!(!may_run(&domain, "t-a", BASE + 2 * MIN), "{left:?}: and after it");
        assert_eq!(waiting_turns(&domain.state().unwrap()), BTreeSet::from([TaskId::from("t-a")]), "{left:?}");
    }
}

// spec: command-runs/slot/message-after-the-merge-goes-first [unit]
#[test]
fn a_message_for_a_merged_task_whose_host_rested_waits_only_for_memory() {
    for left in LEFT {
        let (_home, domain) = command_waits(left);
        run(&domain, Actor::System, Command::RecordHostReleased { task_id: "t-a".into(), generation: 1 });
        sample(&domain, 3, BASE, BASE + MIN);
        run(&domain, Actor::System, Command::TellNode { task_id: "t-a".into(), text: "Which version is it?".into(), from_user: true, answers: None });
        look(&domain, BASE + MIN);
        assert!(!may_take_turn(&domain, "t-a", BASE + MIN), "{left:?}: memory has no room for its host");

        sample(&domain, 60, BASE + MIN, BASE + 4 * MIN);
        look(&domain, BASE + 4 * MIN);

        assert!(gave_slot(&domain, "t-a"), "{left:?}: it goes on with t-b at work and a limit of 1");
        assert_eq!((working(&domain), header(&domain)), (1, 1), "{left:?}: and counts for nobody");
        assert!(!may_run(&domain, "t-a", BASE + 4 * MIN), "{left:?}: its command still waits");
    }
}

// spec: command-runs/slot/stored-command-after-the-merge-starts [unit]
#[test]
fn a_command_version_0_3_106_stored_and_never_started_starts_once() {
    let (_home, domain) = world();
    create(&domain, "t-a", TaskPriority::Normal);
    start(&domain, "t-a", BASE);
    merges(&domain, "t-a", Left::WorkAfterTheMerge);
    hands_a_command_after_the_merge(&domain, "t-a");
    let home = domain.home().to_path_buf();
    drop(domain);

    let read = crate::wiring::open(&home).unwrap();
    limit(&read, 1);
    let waits_to_start = || read.state().unwrap().tasks[&TaskId::from("t-a")].command_runs[0].commands[0].waits_to_start();
    let mut starts = 0;
    for pass in 0..3 {
        look(&read, BASE + pass * MIN);
        if waits_to_start() && may_run(&read, "t-a", BASE + pass * MIN) {
            command_starts(&read, "t-a", "after-merge", 0);
            starts += 1;
        }
    }

    assert_eq!(starts, 1);
    assert_eq!(working(&read), 1, "it counts while it runs");
}

fn host(generation: u64, owner: u64) -> alondra_domain_model::slot::HostIncarnation {
    alondra_domain_model::slot::HostIncarnation { generation, owner }
}

fn task(domain: &DomainRuntime, id: &str) -> alondra_domain_model::Task {
    domain.state().unwrap().tasks[&TaskId::from(id)].clone()
}

fn queued(domain: &DomainRuntime, id: &str) -> bool {
    task(domain, id).queued()
}

fn owns_slot(domain: &DomainRuntime, id: &str) -> bool {
    task(domain, id).owns_slot()
}

/// `keeper` works in the only slot, and each of `others`, that worked over the limit, gave its own
/// back once `rests` stopped it.
pub(super) fn give_their_slots_back(domain: &DomainRuntime, keeper: &str, others: &[&str], rests: impl Fn(&str)) {
    limit(domain, 1);
    for id in std::iter::once(&keeper).chain(others) {
        create(domain, id, TaskPriority::Normal);
        start(domain, id, BASE);
    }
    look(domain, BASE);
    for id in others {
        rests(id);
    }
    look(domain, BASE);
    assert!(owns_slot(domain, keeper) && others.iter().all(|id| !owns_slot(domain, id)), "only {keeper} owns a slot");
}

/// The node of `id` asks the user something it cannot go on without.
fn asks_the_user(domain: &DomainRuntime, id: &str) {
    let options = vec![alondra_domain_model::QuestionOption { id: "yes".into(), label: "Yes".into(), description: None }];
    run(domain, Actor::Agent { agent_id: AgentId(format!("agent-{id}")) }, Command::AskQuestion {
        attachments: vec![], interaction_id: format!("q-{id}").as_str().into(), scope: alondra_domain_model::Scope::Task { task_id: id.into() },
        recipient: alondra_domain_model::Recipient::User, body: "Ship it?".into(), blocking: true,
        card: alondra_domain_model::CardSpec::question("Ship it?", &options), options,
    });
}

// spec: task-flow/slot/turn-means-queued [unit]
#[test]
fn a_task_that_reads_waits_for_its_turn_is_queued_and_gets_a_free_slot() {
    let (_home, domain) = world();
    give_their_slots_back(&domain, "t-w", &["t-a", "t-b"], |id| {
        finish(&domain, id, BASE);
        run(&domain, Actor::System, Command::RecordHostReleased { task_id: id.into(), generation: 1 });
    });
    limit(&domain, 3);
    for id in ["t-a", "t-b"] {
        run(&domain, Actor::System, Command::TellNode { task_id: id.into(), text: "Run the suites again".into(), from_user: true, answers: None });
        assert_eq!(running_reason(&domain, id), Some(RunningReason::Turn), "{id} reads that it waits for its turn");
        assert!(queued(&domain, id), "{id} is in the queue");
    }

    look(&domain, BASE + MIN);

    for id in ["t-a", "t-b"] {
        assert!(gave_slot(&domain, id), "{id} gets a slot in the same decision");
        assert!(may_take_turn(&domain, id, BASE + MIN), "the node of {id} takes its turn");
        assert_ne!(running_reason(&domain, id), Some(RunningReason::Turn));
    }
    assert_eq!(working(&domain), 3);
}

// spec: task-flow/slot/lapsed-task-wait-queues [unit]
#[test]
fn a_task_whose_awaited_task_is_cancelled_is_queued_and_takes_its_turn_with_the_cancellation() {
    let (_home, domain) = world();
    limit(&domain, 3);
    for id in ["t-w", "t-a", "t-b"] {
        create(&domain, id, TaskPriority::Normal);
    }
    start(&domain, "t-w", BASE);
    start(&domain, "t-a", BASE);
    run(&domain, Actor::Agent { agent_id: "agent-t-a".into() }, Command::WaitForTasks { task_id: "t-a".into(), tasks: [TaskId::from("t-b")].into() });
    end_turn(&domain, "t-a");
    assert!(!queued(&domain, "t-a") && !owns_slot(&domain, "t-a"), "waiting for t-b, t-a asks for no slot");

    let state = domain.state().unwrap();
    let cancelled = domain.execute(&Actor::User { user_id: "u".into() }, &alondra_domain_model::CommandEnvelope {
        protocol_version: alondra_domain_model::PROTOCOL_VERSION, data_epoch: state.data_epoch.clone(), command_id: "cancel-t-b".into(),
        expected_revision: state.revision, command: Command::CancelTask { task_id: "t-b".into(), reason: None },
    }, None, || Ok(())).unwrap();
    for effect in cancelled.effects {
        if let alondra_domain_model::DomainEffect::NotifyAgent { task_id: Some(task), message: told, .. } = effect {
            run(&domain, Actor::System, Command::TellNode { task_id: task, text: told, from_user: false, answers: None });
        }
    }

    assert!(queued(&domain, "t-a"), "t-a is queued with no message from the user");
    look(&domain, BASE + MIN);
    assert!(may_take_turn(&domain, "t-a", BASE + MIN));
    let state = domain.state().unwrap();
    let input = state.lifecycle_of(&"t-a".into()).unwrap().pending_inputs().first().map(|input| input.as_str().to_owned()).unwrap();
    assert!(state.lifecycle_journal[&TaskId::from("t-a")].iter().any(|record| matches!(record,
        alondra_domain_model::LifecycleRecord::Told { input: told, .. } if told.as_str() == input)),
        "the input its turn takes is what Alondra told it when t-b was cancelled");
}

// spec: task-flow/slot/host-ends-before-its-turn [unit]
#[test]
fn a_host_that_exits_before_taking_its_input_is_recorded_gone_and_its_task_goes_on_in_its_slot() {
    let (_home, domain) = world();
    give_their_slots_back(&domain, "t-a", &["t-b"], |id| end_turn(&domain, id));
    message(&domain, "t-b", "Go on with the plan");
    end_turn(&domain, "t-a");
    message(&domain, "t-a", "Go on with the plan");
    assert!(may_take_turn(&domain, "t-a", BASE + MIN));
    run(&domain, Actor::System, Command::RecordHostStarted { task_id: "t-a".into(), incarnation: host(1, 1) });

    run(&domain, Actor::System, Command::RecordHostExited { task_id: "t-a".into(), incarnation: host(1, 1) });

    assert_eq!(task(&domain, "t-a").slot.host(), None, "t-a has no live host");
    assert!(!domain.state().unwrap().lifecycle_of(&"t-a".into()).unwrap().pending_inputs().is_empty(), "the input is still owed to t-a");
    assert!(owns_slot(&domain, "t-a") && !queued(&domain, "t-a"), "t-a still owns its slot");
    look(&domain, BASE + 2 * MIN);
    assert_eq!((working(&domain), header(&domain)), (1, 1));
    assert!(!gave_slot(&domain, "t-b") && queued(&domain, "t-b"), "t-b gets no slot");
    assert!(may_take_turn(&domain, "t-a", BASE + 2 * MIN), "its next host takes the input without waiting for its turn");
}

// spec: task-flow/slot/old-host-exit-frees-nothing [unit]
#[test]
fn the_exit_of_a_replaced_host_frees_nothing() {
    let (_home, domain) = world();
    limit(&domain, 3);
    create(&domain, "t-a", TaskPriority::Normal);
    start(&domain, "t-a", BASE);
    run(&domain, Actor::System, Command::RecordHostStarted { task_id: "t-a".into(), incarnation: host(1, 1) });
    run(&domain, Actor::System, Command::RecordHostStarted { task_id: "t-a".into(), incarnation: host(1, 2) });

    run(&domain, Actor::System, Command::RecordHostExited { task_id: "t-a".into(), incarnation: host(1, 1) });

    assert_eq!(task(&domain, "t-a").slot.host(), Some(host(1, 2)), "t-a holds its slot through host 2");
    assert!(owns_slot(&domain, "t-a"));
    assert_eq!(working(&domain), 1);
    assert_eq!(header(&domain), 1);
}

// spec: task-flow/slot/user-wait-is-not-queued [unit]
#[test]
fn a_message_for_a_task_that_waits_for_the_user_neither_queues_it_nor_counts_it() {
    let (_home, domain) = world();
    limit(&domain, 3);
    create(&domain, "t-a", TaskPriority::Normal);
    start(&domain, "t-a", BASE);
    asks_the_user(&domain, "t-a");
    end_turn(&domain, "t-a");

    run(&domain, Actor::System, Command::TellNode { task_id: "t-a".into(), text: "Also check the release notes".into(), from_user: true, answers: None });
    look(&domain, BASE + MIN);

    assert!(!queued(&domain, "t-a"), "t-a is not in the queue: {:?}", task(&domain, "t-a").slot);
    assert!(owns_slot(&domain, "t-a"), "t-a still owns its slot");
    assert_eq!(working(&domain), 0);
    let state = domain.state().unwrap();
    let index = ReadIndex::build(&state);
    assert_eq!(index.slots().len(), 0);
    assert_eq!(index.activity().needs_you, 1, "the header counts t-a once, among the tasks waiting for the user");
}

/// The daemon's gate log of 23 December, 11:14, named two tasks both as working and as waiting on the user.
// spec: task-flow/slot/one-group-in-the-log [unit]
#[test]
fn the_log_names_a_task_whose_command_runs_with_its_card_open_only_as_working() {
    let (_home, domain) = world();
    give_their_slots_back(&domain, "t-a", &["t-b", "t-c"], |id| {
        if id == "t-c" {
            asks_the_user(&domain, id);
        }
        end_turn(&domain, id);
    });
    message(&domain, "t-b", "Go on with the plan");
    hand_commands(&domain, "t-a", "call-1", 1);
    command_starts(&domain, "t-a", "call-1", 0);
    asks_the_user(&domain, "t-a");
    end_turn(&domain, "t-a");
    let state = domain.state().unwrap();
    assert!(state.agents_waiting_on_user().contains(&AgentId("agent-t-a".into())), "the card of t-a waits for the user");

    let line = domain.admission().snapshot(&*domain, BASE).unwrap().held_line(&state, 0).unwrap();

    assert_eq!(line, "the admission gate holds 1 waiting (next t-b waiting for its turn, Normal): 1 of 1 working (t-a); waiting on the user, not counted: t-c");
}

// spec: task-flow/slot/next-is-the-first-position [unit]
#[test]
fn the_task_the_log_names_next_has_the_first_place_and_one_the_user_paused_has_none() {
    let (_home, domain) = world();
    give_their_slots_back(&domain, "t-x", &["t-p", "t-a", "t-b"], |id| end_turn(&domain, id));
    let gate = &domain.admission();
    message(&domain, "t-p", "Go on with the plan");
    look(&domain, BASE);
    gate.pause_by_user(&*domain, "agent-t-p", BASE).unwrap();
    for id in ["t-a", "t-b"] {
        message(&domain, id, "Go on with the plan");
    }

    let line = gate.snapshot(&*domain, BASE + MIN).unwrap().held_line(&domain.state().unwrap(), 1).unwrap();
    let shown = gate.live(&*domain, BASE + MIN).unwrap();

    assert!(line.starts_with("the admission gate holds 2 waiting (next t-a waiting for its turn, Normal): 1 of 1 working (t-x)"), "{line}");
    let taken = LiveHold::Slots { working: 1, limit: 1, back: None };
    assert_eq!(shown.queued.iter().map(|queued| (queued.task_id.as_str(), queued.position, queued.of, &queued.hold)).collect::<Vec<_>>(),
        [("t-a", 1, 2, &taken), ("t-b", 2, 2, &taken)]);
}

/// A node that comes back by itself from a pause of Alondra's waits in the queue like any other: it has
/// its place there, so the next task the log names is the one every screen shows first.
#[test]
fn the_task_the_log_names_next_is_the_first_place_the_screens_show() {
    let (_home, domain) = world();
    give_their_slots_back(&domain, "t-x", &["t-p", "t-a", "t-b", "t-u"], |id| end_turn(&domain, id));
    let gate = &domain.admission();
    assert!(gate.hold_back(&*domain, "agent-t-p", Reason::Memory, BASE - MIN));
    gate.pause_by_user(&*domain, "agent-t-u", BASE - MIN).unwrap();
    for id in ["t-a", "t-b"] {
        message(&domain, id, "Go on with the plan");
    }
    let state = domain.state().unwrap();
    let snapshot = gate.snapshot(&*domain, BASE + MIN).unwrap();
    let shown = gate.live(&*domain, BASE + MIN).unwrap();

    let line = snapshot.held_line(&state, 2).unwrap();
    assert!(line.starts_with("the admission gate holds 3 waiting (next t-p coming back, Normal): 1 of 1 working (t-x)"), "{line}");
    assert_eq!(shown.queued.iter().map(|queued| (queued.task_id.as_str(), queued.position, queued.of)).collect::<Vec<_>>(),
        [("t-p", 1, 3), ("t-a", 2, 3), ("t-b", 3, 3)], "the task the user paused has no place");
}

// spec: task-flow/slot/stored-grants-read [unit]
#[test]
fn the_admission_file_of_0_3_102_gives_no_slot_and_keeps_the_time_a_turn_waits_since() {
    let (home, domain) = world();
    give_their_slots_back(&domain, "t-w", &["t-a", "t-b"], |id| {
        if id == "t-a" {
            asks_the_user(&domain, id);
        }
        end_turn(&domain, id);
    });
    message(&domain, "t-b", "Go on with the plan");
    drop(domain);
    let waits_since = BASE - MIN;
    std::fs::write(home.0.join(FILE), format!(
        r#"{{"last_admission":7,"pauses":{{"paused":{{}},"owed":{{}},"held":{{}},"resumed":{{}}}},"turn_waits":{{"t-b":{waits_since}}},"granted":{{"t-a":1000}}}}"#)).unwrap();
    let domain = crate::wiring::open(&home.0).unwrap();
    run(&domain, Actor::System, Command::ReconcileHosts { alive: Default::default() });
    domain.admission().snapshot(&domain, waits_since + MIN).unwrap();

    assert!(!owns_slot(&domain, "t-a") && !queued(&domain, "t-a"), "the grant of that file gives t-a no slot");
    assert!(queued(&domain, "t-b"));
    assert_eq!(task(&domain, "t-b").slot.waits_since(), Some(waits_since));
}
