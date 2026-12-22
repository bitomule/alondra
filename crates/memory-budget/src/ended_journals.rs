use crate::allocation::{kept_by, live};
use crate::home::{Home, REALISTIC, SMALL, Shape};
use crate::runtime::{open, run, user};
use alondra_domain_model::{Actor, Command, NodeEnd, TaskId, replay};
use rusqlite::{Connection, OpenFlags};

fn kept_by_opening(home: &Home) -> i64 {
    let (runtime, kept) = kept_by(|| open(home));
    drop(runtime);
    kept
}

// spec: daemon-memory/ended-journals/ended-journal-holds-no-memory [unit]
#[test]
fn ended_tasks_events_take_no_memory_once_loaded() {
    let ended = REALISTIC.tasks - REALISTIC.running;
    let realistic = Home::realistic();
    let cut = Home::built(&Shape { ended_events: 3 * ended, busiest_events: 3, ..REALISTIC });

    let kept = kept_by_opening(&realistic);
    let kept_cut = kept_by_opening(&cut);

    assert!(kept <= kept_cut + 1_000_000, "the realistic HOME keeps {kept} bytes, the one with its journals cut {kept_cut}");
}

fn one_running_task(events: usize) -> Home {
    Home::built(&Shape { tasks: 20, running: 1, ended_events: 60, busiest_events: 3, running_events: events, cards: 0, validations: 0, outputs: 0, ..SMALL })
}

// spec: daemon-memory/ended-journals/task-ending-releases-journal [unit]
#[test]
fn a_task_that_ends_releases_its_events() {
    let task = TaskId::from("running-0");
    let weight = {
        let long = kept_by_opening(&one_running_task(5_002));
        long - kept_by_opening(&one_running_task(2))
    };
    let home = one_running_task(5_002);
    let before = live();
    let runtime = open(&home);
    let held = live() - before;

    run(&runtime, &user(), "cancel", Command::CancelTask { task_id: task.clone(), reason: None }).unwrap();
    run(&runtime, &Actor::System, "end", Command::RecordNodeEnd { task_id: task.clone(), end: NodeEnd::Closed, agent_id: None }).unwrap();

    let after = live() - before;
    assert!(runtime.state().unwrap().lifecycle_journal.is_released(&task));
    assert!(held - after >= weight * 9 / 10, "ending the task freed {} of the {weight} bytes its events took", held - after);
}

fn ended_with_500_events() -> Home {
    Home::built(&Shape { tasks: 10, running: 1, ended_events: 500 + 8 * 3, busiest_events: 500, running_events: 2, cards: 0, validations: 0, outputs: 0, ..SMALL })
}

fn first_revision_after(home: &Home, task: &str, revision: i64) -> i64 {
    let database = Connection::open_with_flags(home.database(), OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    database.query_row("SELECT min(revision) FROM lifecycle_events WHERE task_id=?1 AND revision>?2", rusqlite::params![task, revision], |row| row.get(0)).unwrap()
}

fn reopen_and_tell(runtime: &alondra_engine_kernel::domain_runtime::DomainRuntime, task: &TaskId) {
    run(runtime, &user(), "reopen", Command::ReopenTask { task_id: task.clone() }).unwrap();
    run(runtime, &Actor::System, "go-on", Command::TellNode { task_id: task.clone(), text: "Go on".into(), from_user: true, answers: None }).unwrap();
}

fn assert_runs_as_its_whole_journal_says(runtime: &alondra_engine_kernel::domain_runtime::DomainRuntime, task: &TaskId) {
    let state = runtime.state().unwrap();
    let journal = state.lifecycle_journal.get(task).expect("the reopened task has its journal in memory");
    assert_eq!(*state.lifecycle_of(task).unwrap(), replay(task, journal.iter()).unwrap());
    state.kept_lifecycles_match_journals().unwrap();
}

// spec: daemon-memory/ended-journals/reopened-task-reads-its-journal [unit]
#[test]
fn a_reopened_task_goes_on_from_the_state_its_whole_journal_left() {
    let home = ended_with_500_events();
    let task = TaskId::from("ended-0");
    let runtime = open(&home);
    assert!(runtime.state().unwrap().lifecycle_journal.is_released(&task));

    reopen_and_tell(&runtime, &task);

    assert_runs_as_its_whole_journal_says(&runtime, &task);
    drop(runtime);
    assert_eq!(first_revision_after(&home, "ended-0", 500), 501);
}

// spec: daemon-memory/ended-journals/restart-keeps-ended-journal-on-disk [unit]
#[test]
fn after_a_restart_an_ended_task_is_loaded_without_its_events_and_still_reopens() {
    let home = ended_with_500_events();
    let task = TaskId::from("ended-0");
    let lifecycle_before = {
        let runtime = open(&home);
        runtime.state().unwrap().lifecycle_of(&task).unwrap()
    };

    let runtime = open(&home);
    assert!(runtime.state().unwrap().lifecycle_journal.is_released(&task));
    assert_eq!(runtime.state().unwrap().lifecycle_of(&task).unwrap(), lifecycle_before);
    reopen_and_tell(&runtime, &task);

    assert_runs_as_its_whole_journal_says(&runtime, &task);
}
