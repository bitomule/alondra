use super::*;
use crate::runner::tests::{helper, wait_for_child};
use crate::test_support::Directory;
use alondra_domain_model::command_runs::CommandStart;
use serde_json::json;
use std::sync::mpsc;

fn state_with(dir: &Directory, commands: &[Vec<String>], started_by: Option<&str>) -> DomainState {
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

fn fixture() -> Directory {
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

// spec: command-runs.run-and-wake/task-closed-stops-commands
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

// spec: command-runs.run-and-wake/alondra-restarts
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
