//! A task in progress reads with exactly one reason from a closed list, stored with it: what its
//! node does, or what it waits for, also once its host rested with nothing in it.
use super::lifecycle_tests::{must, node, sdk_turn, user, world};
use super::*;
use crate::command_runs::CommandToRun;

fn t(s: &DomainState) -> &Task {
    &s.tasks[&TaskId::from("t")]
}
fn end_turn(s: &mut DomainState) {
    must(s, Actor::System, Command::RecordTurnBoundary { task_id: "t".into(), generation: 1, turn: "turn-1".into(), failure: None, failed: None });
}
fn rest(s: &mut DomainState) {
    must(s, Actor::System, Command::RecordHostReleased { task_id: "t".into(), generation: 1 });
}
fn tell(s: &mut DomainState) {
    must(s, Actor::System, Command::TellNode { task_id: "t".into(), text: "Run the suites again".into(), from_user: true, answers: None });
}
fn hold(s: &mut DomainState, hold: TurnHold) {
    must(s, Actor::System, Command::RecordTurnHolds { holds: [("t".into(), hold)].into() });
}
fn pause(s: &mut DomainState, reason: PauseReason) {
    must(s, Actor::System, Command::MoveNode { agent_id: "a".into(), event: NodeEvent::Paused {
        pause: Pause { reason, since: 1, cut: None, turn_since: None, cleanup: PauseCleanup::Done, released: false } } });
}
fn working() -> DomainState {
    let mut s = world();
    sdk_turn(&mut s, "t", "a");
    s
}
/// The task "t", whose turn ended waiting for the task "b", titled "Fix refunds".
fn waiting_for_another() -> DomainState {
    let mut s = world();
    must(&mut s, Actor::Orchestrator { generation: 0 }, Command::CreateTask { priority: Default::default(),
        task_id: "b".into(), request_id: "r".into(), title: "Fix refunds".into(), agent_id: None, review_prs: false,
        dependencies: Default::default(), stack: None, launch: Some(LaunchPlan::new("node", "/tmp")), plan_items: None, continues: None });
    sdk_turn(&mut s, "t", "a");
    must(&mut s, node("a"), Command::WaitForTasks { task_id: "t".into(), tasks: [TaskId::from("b")].into() });
    end_turn(&mut s);
    s
}
fn resting() -> DomainState {
    let mut s = waiting_for_another();
    rest(&mut s);
    s
}
fn resting_with_a_message(held: TurnHold) -> DomainState {
    let mut s = resting();
    tell(&mut s);
    hold(&mut s, held);
    s
}
fn commands_running() -> DomainState {
    let mut s = working();
    must(&mut s, node("a"), Command::RunCommands { task_id: "t".into(), interaction_id: "t-run-1".into(),
        commands: vec![CommandToRun { arguments: vec!["make".into(), "test".into()], time_limit_minutes: None }] });
    started(&mut s, 0);
    end_turn(&mut s);
    rest(&mut s);
    s
}

/// Alondra started command `index` of the call the node made.
fn started(s: &mut DomainState, index: usize) {
    must(s, Actor::System, Command::RecordCommandStarted { task_id: "t".into(), run: "t-run-1".into(), index, boot: "boot-1".into(), at_ms: 1 });
}

// spec: running-reason/declared-wait/working [unit]
#[test]
fn a_task_whose_node_is_in_a_turn_reads_working() {
    assert_eq!(t(&working()).running_reason, Some(RunningReason::Working));
}

// spec: running-reason/declared-wait/rests-on-its-commands [unit]
#[test]
fn a_task_whose_host_rested_while_its_commands_run_keeps_that_reason() {
    let s = commands_running();
    assert!(s.lifecycle_of(&"t".into()).unwrap().host_released());
    assert_eq!(t(&s).running_reason, Some(RunningReason::Commands));
}

// spec: running-reason/declared-wait/runs-several-commands [unit]
#[test]
fn a_task_whose_host_rested_while_two_commands_run_keeps_the_reason_until_the_last_one_ends() {
    let mut s = working();
    let commands = [["bazelisk", "build", "//crates/core"], ["bazelisk", "test", "//crates/core:core_test"]]
        .map(|arguments| CommandToRun { arguments: arguments.map(str::to_owned).to_vec(), time_limit_minutes: None }).to_vec();
    must(&mut s, node("a"), Command::RunCommands { task_id: "t".into(), interaction_id: "t-run-1".into(), commands });
    started(&mut s, 0);
    started(&mut s, 1);
    end_turn(&mut s);
    rest(&mut s);
    assert_eq!(t(&s).running_reason, Some(RunningReason::Commands));

    must(&mut s, Actor::System, Command::RecordCommandEnded { task_id: "t".into(), run: "t-run-1".into(), index: 0,
        end: alondra_domain_model::command_runs::CommandEnd::Exited { code: 0, millis: 1, tail: String::new(), output: String::new() } });
    assert_eq!(t(&s).running_reason, Some(RunningReason::Commands), "one command still runs");
}

// spec: running-reason/declared-wait/rests-on-usage-limit [unit]
#[test]
fn a_task_whose_host_rested_on_the_usage_limit_keeps_that_reason() {
    let mut s = working();
    must(&mut s, Actor::System, Command::RecordTurnBoundary { task_id: "t".into(), generation: 1, turn: "turn-1".into(),
        failure: Some(SdkApiFailure { error: "rate_limit".into(), status: Some(429), resets_at: Some(4_102_444_800), ..Default::default() }), failed: None });
    rest(&mut s);
    assert_eq!(t(&s).running_reason, Some(RunningReason::Usage));
}

// spec: running-reason/declared-wait/rests-on-other-tasks [unit]
#[test]
fn a_task_whose_host_rested_while_it_waits_for_another_task_keeps_that_reason() {
    let s = resting();
    assert!(s.lifecycle_of(&"t".into()).unwrap().host_released());
    assert_eq!(t(&s).running_reason, Some(RunningReason::Tasks));
}

// spec: running-reason/declared-wait/held-for-the-disk [unit]
#[test]
fn a_task_whose_next_turn_the_disk_holds_reads_the_disk() {
    let mut s = working();
    pause(&mut s, PauseReason::Disk);
    end_turn(&mut s);
    rest(&mut s);
    assert_eq!(t(&s).running_reason, Some(RunningReason::Disk));
    assert_eq!(t(&resting_with_a_message(TurnHold::Disk)).running_reason, Some(RunningReason::Disk));
}

// spec: running-reason/declared-wait/held-for-memory [unit]
#[test]
fn a_task_whose_next_turn_memory_holds_reads_memory() {
    assert_eq!(t(&resting_with_a_message(TurnHold::Memory)).running_reason, Some(RunningReason::Memory));
}

// spec: running-reason/declared-wait/waits-for-its-turn [unit]
#[test]
fn a_task_in_the_gates_queue_for_a_slot_reads_its_turn() {
    let s = resting_with_a_message(TurnHold::Slot);
    assert_eq!(t(&s).running_reason, Some(RunningReason::Turn));
    assert!(s.lifecycle_of(&"t".into()).unwrap().waits_for_slot());
}

// spec: running-reason/declared-wait/paused-by-the-user [unit]
#[test]
fn a_task_the_user_paused_reads_paused() {
    let mut s = working();
    pause(&mut s, PauseReason::ByUser);
    assert_eq!(t(&s).running_reason, Some(RunningReason::Paused));
}

#[test]
fn a_reason_goes_with_the_turn_it_held_and_only_the_tasks_in_progress_have_one() {
    let mut s = resting_with_a_message(TurnHold::Memory);
    must(&mut s, Actor::System, Command::RecordTurnHolds { holds: Default::default() });
    assert_eq!((t(&s).turn_held, t(&s).running_reason), (None, Some(RunningReason::Turn)));
    must(&mut s, user(), Command::CancelTask { task_id: "t".into(), reason: None });
    assert_eq!((t(&s).turn_held, t(&s).running_reason), (None, None));
}

#[test]
fn a_message_told_while_the_host_closes_keeps_the_task_waiting_for_its_turn() {
    let mut s = waiting_for_another();
    tell(&mut s);
    assert!(!s.lifecycle_of(&"t".into()).unwrap().can_release_host(), "nobody closes a host with a message to hand");
    hold(&mut s, TurnHold::Slot);
    assert_eq!(s.lifecycle_of(&"t".into()).unwrap().pending_inputs().len(), 1);
    assert_eq!(t(&s).running_reason, Some(RunningReason::Turn));
}

// spec: running-reason/declared-wait/stored-before-reasons [unit]
#[test]
fn a_task_stored_before_the_reasons_reads_the_one_its_lifecycle_gives() {
    let s = commands_running();
    let mut value = serde_json::to_value(&s).unwrap();
    let task = value["tasks"]["t"].as_object_mut().unwrap();
    assert!(task.remove("running_reason").is_some());
    assert!(task.remove("turn_held").is_some());
    let mut loaded: DomainState = serde_json::from_value(value).unwrap();
    loaded.derive_loaded_states();
    assert_eq!(t(&loaded).running_reason, Some(RunningReason::Commands));
}
