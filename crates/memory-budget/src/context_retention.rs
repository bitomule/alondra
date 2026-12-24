use crate::home::{DAY, Home, NOW, SMALL, Shape, add_outputs, record_state};
use crate::runtime::open;
use alondra_store_sqlite::DomainStore;
use alondra_store_sqlite::retention::POLICIES;
use rusqlite::Connection;

const T0: i64 = NOW;
const OUTPUTS: &str = "saved tool outputs of tasks ended a week ago";

fn ended_at_t0(_: usize) -> i64 {
    T0
}

fn an_ended_and_a_running_task() -> Home {
    Home::built(&Shape { tasks: 2, running: 1, ended_events: 3, busiest_events: 3, running_events: 2, cards: 0, validations: 0, outputs: 0, ended_at: ended_at_t0, ..SMALL })
}

fn connect(home: &Home) -> Connection {
    Connection::open(home.database()).unwrap()
}

fn retain_at(home: &Home, now: i64) {
    let mut store = DomainStore::open(&home.database(), &alondra_domain_rules::Rules).unwrap();
    let policy = POLICIES.iter().find(|policy| policy.name == OUTPUTS).unwrap();
    store.retain(policy, now, 100_000).unwrap();
}

fn outputs_of(home: &Home, task: &str) -> i64 {
    connect(home).query_row("SELECT count(*) FROM task_context_items WHERE task_id=?1", [task], |row| row.get(0)).unwrap()
}

fn with_outputs(home: Home) -> Home {
    let database = connect(&home);
    add_outputs(&database, "ended-0", 200, 1_500);
    add_outputs(&database, "running-0", 50, 1_500);
    drop(database);
    home
}

// spec: daemon-memory/context-retention/kept-for-seven-days [unit]
#[test]
fn saved_outputs_stay_during_the_week_after_the_task_ends() {
    let home = with_outputs(an_ended_and_a_running_task());

    retain_at(&home, T0 + 7 * DAY - 60_000);

    assert_eq!(outputs_of(&home, "ended-0"), 200);
}

// spec: daemon-memory/context-retention/deleted-after-seven-days [unit]
#[test]
fn saved_outputs_go_once_the_task_has_been_ended_for_seven_days() {
    let home = with_outputs(an_ended_and_a_running_task());

    retain_at(&home, T0 + 7 * DAY + 60_000);

    assert_eq!(outputs_of(&home, "ended-0"), 0);
    assert_eq!(outputs_of(&home, "running-0"), 50);
}

// spec: daemon-memory/context-retention/reopened-task-keeps-its-outputs [unit]
#[test]
fn a_task_reopened_within_the_week_keeps_its_outputs_while_it_runs() {
    let home = with_outputs(an_ended_and_a_running_task());
    let database = connect(&home);
    record_state(&database, "ended-0", "running", T0 + 3 * DAY);
    database.execute("UPDATE tasks SET state='running', running_reason='working' WHERE id='ended-0'", []).unwrap();
    drop(database);

    retain_at(&home, T0 + 12 * DAY);

    assert_eq!(outputs_of(&home, "ended-0"), 200);
}

// spec: daemon-memory/context-retention/week-counts-from-the-last-end [unit]
#[test]
fn the_week_counts_from_the_last_time_the_task_ended() {
    let home = with_outputs(an_ended_and_a_running_task());
    let database = connect(&home);
    record_state(&database, "ended-0", "running", T0 + 3 * DAY);
    record_state(&database, "ended-0", "cancelled", T0 + 5 * DAY);
    drop(database);

    retain_at(&home, T0 + 12 * DAY - 60_000);

    assert_eq!(outputs_of(&home, "ended-0"), 200);
}

fn size_of_files(home: &Home) -> u64 {
    ["", "-wal"].iter().map(|suffix| {
        let mut path = home.database().into_os_string();
        path.push(suffix);
        std::fs::metadata(path).map_or(0, |metadata| metadata.len())
    }).sum()
}

// spec: daemon-memory/context-retention/space-given-back [unit]
#[test]
fn the_space_of_deleted_outputs_is_given_back_to_the_disk() {
    let home = an_ended_and_a_running_task();
    let database = connect(&home);
    add_outputs(&database, "ended-0", 13_400, 1_500);
    drop(database);
    let runtime = open(&home);
    let before = size_of_files(&home);

    runtime.retain(T0 + 8 * DAY).unwrap();

    let after = size_of_files(&home);
    assert!(before - after >= 18_000_000, "the database and its log went from {before} to {after} bytes");
}
