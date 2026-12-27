use super::*;
use crate::runner::tests::{helper, wait_for_child};
use crate::test_support::Directory;
use alondra_domain_model::command_runs::{CommandStart, CommandToRun};
use alondra_domain_model::{Actor, CommandEnvelope, CommandOutcome, DomainEffect, NodeEvent, Pause, PauseCleanup, PauseReason, RuntimeObservation};
use alondra_domain_rules::Apply as _;
use serde_json::json;
use std::collections::BTreeSet;
use std::sync::mpsc;

pub(crate) fn state_with(dir: &Directory, commands: &[Vec<String>], started_by: Option<&str>) -> DomainState {
    let mut state = DomainState::new("epoch");
    let commands: Vec<_> = commands.iter().map(|arguments| json!({"arguments": arguments, "time_limit_minutes": 120})).collect();
    let mut task: Task = serde_json::from_value(json!({
        "id": "t-1", "request_id": "r-1", "agent_id": "a", "title": "Fix the crash", "state": "running", "revision": 1,
        "started": true, "review_prs": false, "dependencies": [], "documents": {}, "archived": false,
        "worktrees": {dir.display().to_string(): {"origin": "task"}},
        "command_runs": [{"id": "t-1-run-1", "commands": commands}],
    })).unwrap();
    if let Some(boot) = started_by {
        for command in &mut task.command_runs[0].commands {
            command.started = Some(CommandStart { boot: boot.into(), at_ms: 1 });
        }
    }
    state.tasks.insert(task.id.clone(), task);
    state
}

fn execute(state: &mut DomainState, actor: Actor, command: Command) -> CommandOutcome {
    let envelope = CommandEnvelope {
        protocol_version: alondra_domain_model::PROTOCOL_VERSION, data_epoch: state.data_epoch.clone(),
        command_id: format!("c-{}", state.revision).into(), expected_revision: state.revision, command,
    };
    state.execute(&actor, &envelope).unwrap()
}

/// Task "t-1" of node "a", built with the task flow's own rules: its turn runs and handed Alondra
/// `arguments` as call "t-1-run-1"; its worktree is `dir`.
fn handed_over(dir: &Directory, arguments: Vec<String>) -> DomainState {
    let mut state = DomainState::new("epoch");
    let task = TaskId::from("t-1");
    for (actor, command) in [
        (Actor::System, Command::RegisterAgent { agent_id: "a".into(), name: "a".into(), at: 0 }),
        (Actor::User { user_id: "u".into() }, Command::CreateRequest { request_id: "r-1".into(), body: "Fix the crash".into(), auto_merge: false, maintenance: false, message: false }),
        (Actor::Orchestrator { generation: 0 }, Command::CreateTask { priority: Default::default(), plan_items: None, continues: None, task_id: task.clone(), request_id: "r-1".into(),
            title: "Fix the crash".into(), agent_id: None, review_prs: false, dependencies: BTreeSet::new(), stack: None,
            launch: Some(alondra_domain_model::LaunchPlan::new("node", dir.display().to_string())) }),
        (Actor::System, Command::AdmitExecution { provider: Default::default(), task_id: task.clone(), agent_id: "a".into(), conversation: "conversation-t-1".into(),
            instance: "instance-t-1".into(), host: "sdk-host".into(), model: None, account: None, leaves_limit: None }),
    ] {
        execute(&mut state, actor, command);
    }
    let input = state.lifecycle_of(&task).unwrap().pending_inputs()[0].as_str().to_owned();
    execute(&mut state, Actor::System, Command::RecordRuntimeFacts { task_id: task.clone(), generation: 1, facts: vec![
        RuntimeObservation::ResourceAvailable, RuntimeObservation::TurnStarted { turn: "turn-1".into(), input }] });
    execute(&mut state, Actor::Agent { agent_id: "a".into() }, Command::RunCommands { task_id: task.clone(), interaction_id: "t-1-run-1".into(),
        commands: vec![CommandToRun { arguments, time_limit_minutes: None }] });
    state.tasks.get_mut(&task).unwrap().worktrees.insert(dir.display().to_string(), serde_json::from_value(json!({"origin": "task"})).unwrap());
    state
}

pub(crate) fn fixture() -> Directory {
    let dir = Directory::new();
    std::fs::create_dir_all(&*dir).unwrap();
    dir
}

fn is_running(pid: i32) -> bool {
    alondra_process_group::process(pid).unwrap().is_some_and(|process| !process.zombie)
}

#[test]
fn a_command_the_node_handed_over_starts_in_its_tasks_worktree() {
    let dir = fixture();
    let (sender, ended) = mpsc::channel();
    let mut runs = Runs::new("boot-1", sender);
    let state = state_with(&dir, &[helper("prints_and_passes")], None);

    let recorded = runs.reconcile(&state, 1_000);

    assert_eq!(recorded, [Command::RecordCommandStarted { task_id: "t-1".into(), run: "t-1-run-1".into(), index: 0, boot: "boot-1".into(), at_ms: 1_000 }]);
    assert!(runs.reconcile(&state, 2_000).is_empty(), "a command that runs is not started again");
    let end = ended.recv().unwrap();
    assert!(matches!(&end.end, CommandEnd::Exited { code: 0, .. }), "{end:?}");
    assert!(matches!(runs.ended(end), Command::RecordCommandEnded { index: 0, .. }));
    assert!(dir.join(".scratch/.gitignore").exists(), "the outputs stay out of the repository's changes");
}

// spec: command-runs/run-and-wake/task-closed-stops-commands [unit]
#[test]
fn the_commands_of_a_task_that_is_cancelled_or_closed_stop_without_a_word() {
    for ended_as in ["cancelled", "done"] {
        let dir = fixture();
        let (sender, _ended) = mpsc::channel();
        let mut runs = Runs::new("boot-1", sender);
        let mut state = state_with(&dir, &[helper("starts_a_child_and_waits"), helper("waits_until_it_is_stopped")], None);
        assert_eq!(runs.reconcile(&state, 1_000).len(), 2);
        let child = wait_for_child(&dir);
        let pids: Vec<i32> = runs.running().map(|(_, pid)| pid).collect();
        state.tasks.get_mut(&TaskId::from("t-1")).unwrap().state = serde_json::from_value(json!(ended_as)).unwrap();

        let recorded = runs.reconcile(&state, 2_000);

        assert!(recorded.is_empty(), "the node of a task that ended hears nothing: {recorded:?}");
        assert_eq!(runs.running().count(), 0);
        for pid in pids.into_iter().chain([child]) {
            assert!(!is_running(pid), "process {pid} still runs after the task was {ended_as}");
        }
    }
}

// spec: command-runs/run-and-wake/alondra-restarts [unit]
#[test]
fn a_restart_stops_what_the_earlier_run_started_and_reports_it_cut_short() {
    let dir = fixture();
    let (sender, _ended) = mpsc::channel();
    let mut before = Runs::new("boot-1", sender);
    before.reconcile(&state_with(&dir, &[helper("starts_a_child_and_waits")], None), 1_000);
    let child = wait_for_child(&dir);
    let leader: Vec<i32> = before.running().map(|(_, pid)| pid).collect();
    std::mem::forget(before);
    let (sender, _ended) = mpsc::channel();
    let mut after = Runs::new("boot-2", sender);

    let recorded = after.reconcile(&state_with(&dir, &[helper("starts_a_child_and_waits")], Some("boot-1")), 2_000);

    assert_eq!(recorded, [Command::RecordCommandEnded { task_id: "t-1".into(), run: "t-1-run-1".into(), index: 0, end: CommandEnd::Cut }]);
    for pid in leader.into_iter().chain([child]) {
        assert!(!is_running(pid), "process {pid} of the earlier run still runs");
    }
    assert_eq!(after.running().count(), 0, "a command cut short is not started again by itself");
}

// spec: command-runs/run-and-wake/node-paused-meanwhile [unit]
// spec: command-runs/run-and-wake/node-paused-meanwhile-2 [unit]
#[test]
fn a_command_keeps_running_while_its_node_is_paused_and_its_end_waits_for_the_node() {
    let dir = fixture();
    let (sender, ended) = mpsc::channel();
    let mut runs = Runs::new("boot-1", sender);
    let mut state = handed_over(&dir, helper("passes_once_told_to_go"));
    for command in runs.reconcile(&state, 1_000) {
        execute(&mut state, Actor::System, command);
    }
    let pids: Vec<i32> = runs.running().map(|(_, pid)| pid).collect();
    execute(&mut state, Actor::System, Command::MoveNode { agent_id: "a".into(), event: NodeEvent::Paused {
        pause: Pause { reason: PauseReason::Memory, since: 1, cut: None, turn_since: None, cleanup: PauseCleanup::Done, released: false } } });
    execute(&mut state, Actor::System, Command::RecordTurnBoundary { task_id: "t-1".into(), generation: 1, turn: "turn-1".into(), failure: None, failed: None });
    assert!(state.node_pause(&"a".into()).is_some(), "the node is paused for the Mac's memory");

    let recorded = runs.reconcile(&state, 2_000);

    assert!(recorded.is_empty(), "a pause changes nothing of the command: {recorded:?}");
    assert_eq!(pids.len(), 1);
    assert!(is_running(pids[0]), "the command keeps running while its node is paused");
    std::fs::write(dir.join("go"), "").unwrap();
    let end = ended.recv().unwrap();
    let outcome = execute(&mut state, Actor::System, runs.ended(end));
    let command = &state.tasks[&TaskId::from("t-1")].command_runs[0].commands[0];
    assert!(matches!(command.end, Some(CommandEnd::Exited { code: 0, .. })), "{:?}", command.end);
    assert!(state.node_pause(&"a".into()).is_some(), "its end does not resume the node");
    assert!(outcome.effects.iter().any(|effect| matches!(effect, DomainEffect::NotifyAgent { agent_id, message, .. }
        if agent_id.0 == "a" && message.contains("exit 0"))), "the outcome is kept for the node: {:?}", outcome.effects);
}

// spec: command-runs/run-and-wake/time-limit [unit]
#[test]
fn a_command_past_its_time_limit_is_stopped_and_reported_timed_out() {
    let dir = fixture();
    let (sender, ended) = mpsc::channel();
    let mut runs = Runs::new("boot-1", sender);
    let limit = Duration::from_secs(120 * 60);
    let before = clock::instant();
    runs.reconcile(&state_with(&dir, &[helper("waits_until_it_is_stopped")], None), 1_000);
    let deadline = runs.next_deadline().expect("a command that runs has a time limit");
    assert!(deadline >= before + limit && deadline <= clock::instant() + limit, "its time limit is 120 minutes from its start");
    let pids: Vec<i32> = runs.running().map(|(_, pid)| pid).collect();
    runs.expire(deadline - Duration::from_secs(1));
    assert!(is_running(pids[0]), "a command within its time limit keeps running");

    runs.expire(deadline);

    let end = ended.recv().unwrap();
    assert!(matches!(end.end, CommandEnd::TimedOut { .. }), "{end:?}");
    assert_eq!(runs.next_deadline(), None, "a command stopped at its time limit is not stopped again");
    assert!(matches!(runs.ended(end), Command::RecordCommandEnded { end: CommandEnd::TimedOut { .. }, .. }));
    assert!(!is_running(pids[0]));
}

// spec: node-calls/spec-tools/the-spec-tools-work-in-another-worktree-of-the-task [unit]
#[test]
fn a_command_that_names_a_folder_runs_there_and_not_in_the_tasks_worktree() {
    let (dir, other) = (fixture(), fixture());
    let (sender, ended) = mpsc::channel();
    let mut runs = Runs::new("boot-1", sender);
    let mut state = state_with(&dir, &[helper("prints_where_it_runs")], None);
    state.tasks.get_mut(&TaskId::from("t-1")).unwrap().command_runs[0].commands[0].folder = Some(other.display().to_string());

    runs.reconcile(&state, 1_000);

    let end = ended.recv().unwrap();
    let CommandEnd::Exited { tail, output, .. } = &end.end else { panic!("{end:?}") };
    assert!(tail.contains(&format!("runs in {}\n", other.canonicalize().unwrap().display())) || tail.contains(&format!("runs in {}\n", other.display())), "{tail}");
    assert!(std::path::Path::new(&output.to_string()).starts_with(&*other), "{output}");
    assert!(!dir.join(".scratch").exists(), "nothing is written in the task's own worktree");
}

#[test]
fn a_task_without_a_worktree_cannot_start_its_command() {
    let dir = fixture();
    let (sender, _ended) = mpsc::channel();
    let mut runs = Runs::new("boot-1", sender);
    let mut state = state_with(&dir, &[helper("prints_and_passes")], None);
    state.tasks.get_mut(&TaskId::from("t-1")).unwrap().worktrees.clear();

    let recorded = runs.reconcile(&state, 1_000);

    assert!(matches!(&recorded[..], [Command::RecordCommandEnded { end: CommandEnd::CannotStart { .. }, .. }]), "{recorded:?}");
}

#[test]
fn an_end_the_domain_never_recorded_is_recorded_again_by_the_next_pass() {
    let dir = fixture();
    let (sender, ended) = mpsc::channel();
    let mut runs = Runs::new("boot-1", sender);
    let state = state_with(&dir, &[helper("prints_and_passes")], None);
    runs.reconcile(&state, 1_000);
    let lost = runs.ended(ended.recv().unwrap());
    assert!(matches!(lost, Command::RecordCommandEnded { .. }));

    let recorded = runs.reconcile(&state, 2_000);

    assert_eq!(recorded, [lost], "the command is not left running in the domain for good");
}

/// A gate that gives a slot only once told to.
#[derive(Default)]
struct Gate {
    open: std::sync::atomic::AtomicBool,
    asked: std::sync::Mutex<Vec<TaskId>>,
}

impl Slots for Gate {
    fn may_start(&self, task: &TaskId) -> bool {
        self.asked.lock().unwrap().push(task.clone());
        self.open.load(std::sync::atomic::Ordering::SeqCst)
    }
}

// spec: command-runs/slot/command-waits-for-a-slot [unit]
// spec: command-runs/slot/command-waits-for-a-slot-2 [unit]
#[test]
fn a_command_starts_only_once_its_task_holds_a_slot() {
    let dir = fixture();
    let (sender, ended) = mpsc::channel();
    let gate = Arc::new(Gate::default());
    let mut runs = Runs::new("boot-1", sender).gated(gate.clone());
    let state = state_with(&dir, &[helper("prints_and_passes"), helper("prints_and_passes")], None);

    assert!(runs.reconcile(&state, 1_000).is_empty(), "with no slot, neither command starts");
    assert_eq!(runs.running().count(), 0);
    assert_eq!(*gate.asked.lock().unwrap(), [TaskId::from("t-1")], "the gate is asked once for the task, however many commands wait");

    gate.open.store(true, std::sync::atomic::Ordering::SeqCst);
    let recorded = runs.reconcile(&state, 2_000);

    assert_eq!(recorded.len(), 2, "once the task holds a slot, both start: {recorded:?}");
    for _ in 0..2 {
        ended.recv().unwrap();
    }
}
