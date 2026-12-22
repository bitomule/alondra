use crate::home::{DAY, Home, NOW, SMALL, Shape, record_state};
use crate::runtime::{open, run, user};
use alondra_domain_model::{Actor, Command, LifecycleRecord, ReportedFailure, TaskId};
use alondra_store_sqlite::DomainStore;
use rusqlite::{Connection, params};
use std::collections::BTreeSet;

const T0: i64 = NOW;
const ECHO: &str = "echo";
const MINUTE: i64 = 60_000;
const SUMMARY_PASS: usize = 20_000;

fn ended_at_t0(_: usize) -> i64 {
    T0
}

fn connect(home: &Home) -> Connection {
    Connection::open(home.database()).unwrap()
}

/// A HOME whose task "echo" was done at `T0` after `told` messages, with its node admitted on
/// "node-a" and then "node-b", each host ending on its own, beside an ended and a running task.
fn home_with_echo(told: usize) -> Home {
    home_with_echo_paused(told, None)
}

/// How "echo" was paused, each pause with its card.
#[derive(Clone, Copy)]
enum EchoPause {
    /// The user paused each of its nodes, and each host ended while paused.
    User,
    /// Alondra lost the host of its last node after it ended and paused the task for the user.
    HostLost,
}

const USER_PAUSE_OF_NODE_A: &str = "node-pause-user-5-echo";
const USER_PAUSE_OF_NODE_B: &str = "node-pause-user-6-echo";
const HOST_LOST: &str = "host-lost-echo-40";

impl EchoPause {
    /// Its cards and what each is.
    fn cards(self) -> Vec<(&'static str, &'static str)> {
        match self {
            Self::User => vec![
                (USER_PAUSE_OF_NODE_A, r#"{"kind":"node_pause","pause":"user","since":5}"#),
                (USER_PAUSE_OF_NODE_B, r#"{"kind":"node_pause","pause":"user","since":6}"#),
            ],
            Self::HostLost => vec![(HOST_LOST, r#"{"kind":"host_lost","signed_out":false}"#)],
        }
    }
}

fn pause_on(card: &str) -> String {
    format!(r#"{{"kind":"pause","data":{{"card":"{card}","owner":"user"}}}}"#)
}

fn home_with_echo_paused(told: usize, pause: Option<EchoPause>) -> Home {
    let home = Home::built(&Shape { tasks: 3, running: 1, ended_events: 6, busiest_events: 3, running_events: 300, cards: 0, validations: 0, outputs: 0, ended_at: ended_at_t0, ..SMALL });
    let database = connect(&home);
    insert_echo(&database, told, pause);
    record_state(&database, ECHO, "running", T0 - DAY);
    record_state(&database, ECHO, "done", T0);
    drop(database);
    home
}

fn insert_echo(database: &Connection, told: usize, pause: Option<EchoPause>) {
    database.execute_batch("BEGIN; PRAGMA defer_foreign_keys=ON;").unwrap();
    let epoch: String = database.query_row("SELECT data_epoch FROM command_audit ORDER BY revision DESC LIMIT 1", [], |row| row.get(0)).unwrap();
    database.execute("INSERT INTO tasks(id,request_id,agent_id,title,state,revision,started,review_prs,archived) VALUES(?1,'request-1',NULL,'Echo','done',0,1,1,1)", [ECHO]).unwrap();
    database.execute("INSERT INTO task_launch_plans(task_id,plan,at) SELECT ?1,plan,0 FROM task_launch_plans LIMIT 1", [ECHO]).unwrap();
    let input = |n: usize| format!("input:{ECHO}:{n}");
    let stamp = |node: &str, generation: u64| format!(r#"{{"task":"{ECHO}","node":"{node}","conversation":"conversation-{node}","instance":"{node}","host":"alondra-sdk","generation":{generation}}}"#);
    let admit = |node: &str| format!(r#"{{"kind":"admit","data":{{"node":"{node}","conversation":"conversation-{node}","instance":"{node}","host":"alondra-sdk"}}}}"#);
    let fact = |node: &str, generation: u64, cursor: u64, fact: &str| format!(r#"{{"kind":"runtime","data":{{"stamp":{},"cursor":{cursor},"fact":{fact}}}}}"#, stamp(node, generation));
    let mut events = Vec::new();
    let mut inputs = vec![input(0)];
    let turn_facts = |node: &str, generation: u64, started_with: &str| {
        let turn = format!("turn-{node}");
        [
            fact(node, generation, 1, r#"{"kind":"resource_available"}"#),
            fact(node, generation, 2, &format!(r#"{{"kind":"turn_started","data":{{"turn":"{turn}","trigger":{{"kind":"input","data":"{started_with}"}}}}}}"#)),
            fact(node, generation, 3, &format!(r#"{{"kind":"input_consumed","data":{{"input":"{started_with}"}}}}"#)),
        ]
    };
    let turn_ended = |node: &str, generation: u64, cursor: u64| fact(node, generation, cursor, &format!(r#"{{"kind":"turn_ended","data":{{"turn":"turn-{node}","unheard_card":"unheard-{ECHO}-{generation}"}}}}"#));
    let host_ended = |node: &str, generation: u64, cursor: u64| fact(node, generation, cursor, &format!(r#"{{"kind":"host_ended","data":{{"unheard_card":"session-ended-{ECHO}-{generation}"}}}}"#));

    events.push(admit("node-a"));
    events.extend(turn_facts("node-a", 1, &input(0)));
    let mut cursor = 3;
    for n in 0..told {
        let told_input = input(1_000 + n);
        inputs.push(told_input.clone());
        events.push(format!(r#"{{"kind":"tell","data":{{"input":"{told_input}"}}}}"#));
        cursor += 1;
        events.push(fact("node-a", 1, cursor, &format!(r#"{{"kind":"input_consumed","data":{{"input":"{told_input}"}}}}"#)));
    }
    events.push(turn_ended("node-a", 1, cursor + 1));
    if matches!(pause, Some(EchoPause::User)) {
        events.push(pause_on(USER_PAUSE_OF_NODE_A));
    }
    events.push(r#"{"kind":"host_released"}"#.into());
    events.push(host_ended("node-a", 1, cursor + 2));
    if matches!(pause, Some(EchoPause::User)) {
        events.push(format!(r#"{{"kind":"end_pause","data":{{"card":"{USER_PAUSE_OF_NODE_A}"}}}}"#));
    }
    inputs.push(input(1));
    events.push(format!(r#"{{"kind":"execution_released","data":{{"input":"{}"}}}}"#, input(1)));

    events.push(admit("node-b"));
    events.extend(turn_facts("node-b", 2, &input(1)));
    events.push(format!(r#"{{"kind":"present","data":{{"delivery":"delivery:{ECHO}:1"}}}}"#));
    let accept_and_finish = [
        format!(r#"{{"kind":"accept","data":{{"delivery":"delivery:{ECHO}:1","merge":null}}}}"#),
        format!(r#"{{"kind":"finish","data":{{"intent":{{"kind":"complete"}},"cleanup":"cleanup:{ECHO}:3","post_merge":null}}}}"#),
    ];
    let recovered = |card: &str| format!(r#"{{"kind":"recovery_ended","data":{{"card":"{card}"}}}}"#);
    match pause {
        None => {
            events.extend(accept_and_finish);
            events.push(host_ended("node-b", 2, 4));
        }
        Some(EchoPause::User) => {
            events.push(pause_on(USER_PAUSE_OF_NODE_B));
            events.push(host_ended("node-b", 2, 4));
            events.push(recovered(USER_PAUSE_OF_NODE_B));
            events.extend(accept_and_finish);
        }
        Some(EchoPause::HostLost) => {
            events.push(host_ended("node-b", 2, 4));
            events.push(pause_on(HOST_LOST));
            events.push(recovered(HOST_LOST));
            events.extend(accept_and_finish);
        }
    }
    events.push(format!(r#"{{"kind":"drain_observed","data":{{"obligation":{{"kind":"cleanup","data":"cleanup:{ECHO}:3"}}}}}}"#));
    events.push(r#"{"kind":"drain_observed","data":{"obligation":{"kind":"execution","data":"node-b"}}}"#.into());
    database.execute("INSERT INTO lifecycle_tasks(task_id,epoch,initial_input,revision) VALUES(?1,?2,?3,?4)", params![ECHO, epoch, input(0), events.len() as i64]).unwrap();
    for (generation, node) in [(1, "node-a"), (2, "node-b")] {
        database.execute("INSERT OR IGNORE INTO agents(id,name,phase,since) VALUES(?1,?1,'{\"kind\":\"closed\"}',0)", [node]).unwrap();
        database
            .execute("INSERT INTO lifecycle_executions(task_id,generation,node_id,instance_id,conversation_id,host_id,backend) VALUES(?1,?2,?3,?3,?4,'alondra-sdk','sdk')", params![ECHO, generation, node, format!("conversation-{node}")])
            .unwrap();
    }
    for input in inputs {
        database.execute("INSERT INTO lifecycle_inputs(task_id,input_id,body) VALUES(?1,?2,NULL)", params![ECHO, input]).unwrap();
    }
    for (order, (card, system_card)) in pause.map(EchoPause::cards).unwrap_or_default().into_iter().enumerate() {
        database
            .execute(
                "INSERT INTO interactions(id,scope_kind,task_id,author_kind,recipient_kind,body,blocking,kind,revision,ordering,card,system_card) \
                 VALUES(?1,'task',?2,'system','user','Paused',0,'information',1,?4,'{\"kind\":\"know\",\"need\":\"Paused\",\"why\":\"\"}',?3)",
                params![card, ECHO, system_card, order as i64 + 1],
            )
            .unwrap();
    }
    for (n, event) in events.iter().enumerate() {
        database.execute("INSERT INTO lifecycle_events(task_id,revision,command_id,event) VALUES(?1,?2,?3,?4)", params![ECHO, n as i64 + 1, format!("lifecycle-{}", n + 1), event]).unwrap();
    }
    database.execute_batch("COMMIT").unwrap();
}

/// The revision "echo" ends at with `told` messages.
fn echo_revision(told: usize) -> i64 {
    2 * told as i64 + 18
}

fn summarize_at(home: &Home, now: i64) -> (usize, usize) {
    let mut store = DomainStore::open(&home.database(), &alondra_domain_rules::Rules).unwrap();
    let pass = store.summarize_ended_journals(now, SUMMARY_PASS).unwrap();
    (pass.tasks, pass.events)
}

fn events_of(home: &Home, task: &str) -> i64 {
    connect(home).query_row("SELECT count(*) FROM lifecycle_events WHERE task_id=?1", [task], |row| row.get(0)).unwrap()
}

fn summary_of(home: &Home, task: &str) -> Option<i64> {
    connect(home).query_row("SELECT max(revision) FROM lifecycle_summaries WHERE task_id=?1", [task], |row| row.get(0)).unwrap()
}

fn kept_of(home: &Home, task: &str) -> String {
    connect(home).query_row("SELECT kept FROM lifecycle_summaries WHERE task_id=?1", [task], |row| row.get(0)).unwrap()
}

fn task() -> TaskId {
    TaskId::from(ECHO)
}

// spec: daemon-memory/history-summary/summarized-after-thirty-days [unit]
#[test]
fn the_events_of_a_task_ended_thirty_days_ago_give_way_to_its_summary() {
    let home = home_with_echo(240);
    let revision = echo_revision(240);
    assert_eq!(events_of(&home, ECHO), revision);

    summarize_at(&home, T0 + 30 * DAY + MINUTE);

    assert_eq!((events_of(&home, ECHO), summary_of(&home, ECHO)), (0, Some(revision)));
    let runtime = open(&home);
    let state = runtime.state().unwrap();
    assert_eq!(state.tasks[&task()].state, alondra_domain_model::TaskState::Done);
    assert_eq!(state.lifecycle_of(&task()).unwrap().revision(), revision as u64);
}

// spec: daemon-memory/history-summary/kept-before-thirty-days [unit]
#[test]
fn a_task_ended_less_than_thirty_days_ago_or_running_keeps_its_events() {
    let home = home_with_echo(240);
    let running = events_of(&home, "running-0");
    assert_eq!(running, 300);

    summarize_at(&home, T0 + 30 * DAY - MINUTE);

    assert_eq!((events_of(&home, ECHO), summary_of(&home, ECHO)), (echo_revision(240), None));
    assert_eq!((events_of(&home, "running-0"), summary_of(&home, "running-0")), (running, None));
}

// spec: daemon-memory/history-summary/days-count-from-the-last-end [unit]
// spec: daemon-memory/history-summary/days-count-from-the-last-end-2 [unit]
#[test]
fn the_thirty_days_count_from_the_last_time_the_task_ended() {
    let home = home_with_echo(20);
    let database = connect(&home);
    record_state(&database, ECHO, "running", T0 + 20 * DAY);
    record_state(&database, ECHO, "done", T0 + 25 * DAY);
    drop(database);

    summarize_at(&home, T0 + 50 * DAY + MINUTE);
    assert_eq!((events_of(&home, ECHO), summary_of(&home, ECHO)), (echo_revision(20), None));

    summarize_at(&home, T0 + 55 * DAY + MINUTE);
    assert_eq!((events_of(&home, ECHO), summary_of(&home, ECHO)), (0, Some(echo_revision(20))));
}

// spec: daemon-memory/history-summary/history-reads-the-same [unit]
#[test]
fn the_tasks_history_of_states_and_times_reads_the_same_after_the_summary() {
    let home = home_with_echo(20);
    let database = connect(&home);
    record_state(&database, ECHO, "planning", T0 - 3 * DAY);
    record_state(&database, ECHO, "running", T0 - 2 * DAY);
    record_state(&database, ECHO, "review", T0 - DAY);
    record_state(&database, ECHO, "done", T0);
    drop(database);
    let history = |home: &Home| DomainStore::open(&home.database(), &alondra_domain_rules::Rules).unwrap().task_history(&task()).unwrap();
    let before = history(&home);
    assert_eq!(before.len(), 6);

    summarize_at(&home, T0 + 31 * DAY);

    assert_eq!(summary_of(&home, ECHO), Some(echo_revision(20)));
    assert_eq!(history(&home), before);
}

fn metrics_of(home: &Home) -> Vec<String> {
    let database = connect(home);
    ["sdd_records", "task_metrics", "task_model_usage", "metric_weeks"].iter().flat_map(|table| {
        let mut statement = database.prepare(&format!("SELECT * FROM {table} ORDER BY 1")).unwrap();
        let columns = statement.column_count();
        statement.query_map([], |row| {
            let values: Vec<String> = (0..columns).map(|n| match row.get_ref(n).unwrap() {
                rusqlite::types::ValueRef::Text(text) => String::from_utf8_lossy(text).into_owned(),
                value => format!("{value:?}"),
            }).collect();
            Ok(format!("{table}: {}", values.join(" | ")))
        }).unwrap().map(Result::unwrap).collect::<Vec<_>>()
    }).collect()
}

fn fold(home: &Home) {
    let mut store = DomainStore::open(&home.database(), &alondra_domain_rules::Rules).unwrap();
    while store.fold_ended_tasks(256).unwrap() == 256 {}
    while store.record_ended_tasks(256).unwrap() == 256 {}
}

// spec: daemon-memory/history-summary/metrics-read-the-same [unit]
#[test]
fn metrics_and_the_tasks_lasting_record_read_the_same_after_the_summary() {
    let home = home_with_echo(20);
    fold(&home);
    let before = metrics_of(&home);
    assert!(before.iter().any(|row| row.starts_with("sdd_records: ") && row.contains(ECHO)), "echo has its lasting record: {before:?}");
    assert!(before.iter().any(|row| row.starts_with("task_metrics: ") && row.contains(ECHO)), "echo has its metrics: {before:?}");

    summarize_at(&home, T0 + 31 * DAY);
    fold(&home);

    assert_eq!(summary_of(&home, ECHO), Some(echo_revision(20)));
    assert_eq!(metrics_of(&home), before);
}

/// The node folders "echo" claims, as the sweep of host folders reads them: each node and execution
/// instance its journal admitted.
fn echo_folders(home: &Home) -> BTreeSet<String> {
    let runtime = open(home);
    let journal = runtime.state().unwrap().lifecycle_journal.read(&task()).unwrap();
    journal.iter().filter_map(|record| match record {
        LifecycleRecord::Admitted { node, execution } => Some(std::iter::once(node.0.clone()).chain(execution.iter().map(|execution| execution.instance.clone()))),
        _ => None,
    }).flatten().collect()
}

fn echo_failure(home: &Home) -> Option<ReportedFailure> {
    open(home).state().unwrap().with_details_of([&task()]).unwrap().task_failure(&task())
}

// spec: daemon-memory/history-summary/later-facts-kept [unit]
#[test]
fn what_is_read_again_about_an_ended_task_survives_the_summary() {
    let home = home_with_echo(20);
    assert_eq!(echo_folders(&home), BTreeSet::from(["node-a".to_owned(), "node-b".to_owned()]));
    let failure = echo_failure(&home);
    assert_eq!(failure, Some(ReportedFailure::SessionEnded));

    summarize_at(&home, T0 + 31 * DAY);

    assert_eq!(events_of(&home, ECHO), 0);
    assert_eq!(echo_folders(&home), BTreeSet::from(["node-a".to_owned(), "node-b".to_owned()]));
    assert_eq!(echo_failure(&home), failure);
}

// spec: daemon-memory/history-summary/later-facts-kept [unit]
#[test]
fn the_summary_of_a_released_task_keeps_the_failure_its_pause_cards_explain() {
    for (pause, expected) in [(EchoPause::User, None), (EchoPause::HostLost, Some(ReportedFailure::NotResumed))] {
        let home = home_with_echo_paused(20, Some(pause));
        let state = open(&home).state().unwrap();
        assert!(state.ended_details.is_released(&task()), "echo is ended and archived: its cards are on disk only");
        assert!(pause.cards().iter().all(|(card, _)| !state.interactions.contains_key(&alondra_domain_model::InteractionId::from(*card))));
        assert_eq!(echo_failure(&home), expected);

        summarize_at(&home, T0 + 31 * DAY);

        assert_eq!(events_of(&home, ECHO), 0);
        assert_eq!(echo_failure(&home), expected, "the summary keeps the failure the pause card explains");
    }
}

fn reopen_and_tell(runtime: &alondra_engine_kernel::domain_runtime::DomainRuntime) {
    run(runtime, &user(), "reopen", Command::ReopenTask { task_id: task() }).unwrap();
    run(runtime, &Actor::System, "go-on", Command::TellNode { task_id: task(), text: "Go on".into(), from_user: true, answers: None }).unwrap();
}

fn first_revision_after(home: &Home, revision: i64) -> Option<i64> {
    connect(home).query_row("SELECT min(revision) FROM lifecycle_events WHERE task_id=?1 AND revision>?2", params![ECHO, revision], |row| row.get(0)).unwrap()
}

/// The lifecycle "echo" runs with once reopened and told to go on, on a copy of `home` that kept
/// its events.
fn reopened_with_its_events(home: &Home) -> std::sync::Arc<alondra_domain::TaskLifecycle> {
    let copy = home.copy();
    let runtime = open(&copy);
    reopen_and_tell(&runtime);
    runtime.state().unwrap().lifecycle_of(&task()).unwrap()
}

// spec: daemon-memory/history-summary/reopened-summarized-task [unit]
#[test]
fn a_summarized_task_reopens_from_its_summary() {
    let home = home_with_echo(240);
    let revision = echo_revision(240);
    let kept = reopened_with_its_events(&home);
    summarize_at(&home, T0 + 31 * DAY);
    let runtime = open(&home);

    reopen_and_tell(&runtime);

    let state = runtime.state().unwrap();
    assert_eq!(state.lifecycle_of(&task()).unwrap(), kept);
    state.kept_lifecycles_match_journals().unwrap();
    drop(runtime);
    assert_eq!(first_revision_after(&home, revision), Some(revision + 1));
}

// spec: daemon-memory/history-summary/reopened-after-restart [unit]
#[test]
fn a_summarized_task_reopens_after_a_restart() {
    let home = home_with_echo(240);
    let revision = echo_revision(240);
    let kept = reopened_with_its_events(&home);
    summarize_at(&home, T0 + 31 * DAY);
    let before_restart = open(&home).state().unwrap().lifecycle_of(&task()).unwrap();

    let runtime = open(&home);
    assert_eq!(runtime.state().unwrap().lifecycle_of(&task()).unwrap(), before_restart);
    reopen_and_tell(&runtime);

    assert_eq!(runtime.state().unwrap().lifecycle_of(&task()).unwrap(), kept);
    drop(runtime);
    assert_eq!(first_revision_after(&home, revision), Some(revision + 1));
}

/// "echo" summarized, reopened and cancelled again at `again`.
fn summarized_and_ended_again(home: &Home, again: i64) -> i64 {
    summarize_at(home, T0 + 31 * DAY);
    let runtime = open(home);
    reopen_and_tell(&runtime);
    run(&runtime, &user(), "cancel", Command::CancelTask { task_id: task(), reason: None }).unwrap();
    run(&runtime, &Actor::System, "cleanup", Command::RecordTaskCleanup { task_id: task() }).unwrap();
    let revision = runtime.state().unwrap().lifecycle_of(&task()).unwrap().revision() as i64;
    drop(runtime);
    let database = connect(home);
    record_state(&database, ECHO, "cancelled", again);
    drop(database);
    revision
}

// spec: daemon-memory/history-summary/summarized-again [unit]
#[test]
fn a_reopened_summarized_task_is_summarized_again_thirty_days_after_it_ends_again() {
    let home = home_with_echo(240);
    let first = echo_revision(240);
    let again = summarized_and_ended_again(&home, T0 + 40 * DAY);
    assert!(again > first);
    assert_eq!(events_of(&home, ECHO), again - first);

    summarize_at(&home, T0 + 70 * DAY + MINUTE);

    assert_eq!((events_of(&home, ECHO), summary_of(&home, ECHO)), (0, Some(again)));
    let kept = kept_of(&home, ECHO);
    assert!(kept.contains("node-a") && kept.contains("node-b"), "the summary keeps the admissions of revision {first}: {kept}");
    assert_eq!(echo_folders(&home), BTreeSet::from(["node-a".to_owned(), "node-b".to_owned()]));
}

// spec: daemon-memory/history-summary/only-summarized-events-go [unit]
#[test]
fn the_store_refuses_to_delete_events_no_summary_covers() {
    let home = home_with_echo(240);
    let first = echo_revision(240);
    let again = summarized_and_ended_again(&home, T0 + 40 * DAY);
    let after = again - first;
    let target = first + after / 2;

    let refused = connect(&home).execute("DELETE FROM lifecycle_events WHERE task_id=?1 AND revision=?2", params![ECHO, target]).unwrap_err();

    assert_eq!(refused.to_string(), "lifecycle journal is retained");
    assert_eq!(events_of(&home, ECHO), after);
}

const PREVIOUS_GUARD: &str = "CREATE TRIGGER lifecycle_event_retained BEFORE DELETE ON lifecycle_events\n BEGIN SELECT RAISE(ABORT,'lifecycle journal is retained'); END";

// spec: daemon-memory/history-summary/existing-database-upgrades [unit]
#[test]
fn a_database_written_before_the_summary_opens_and_keeps_every_event() {
    let home = Home::built(&Shape { tasks: 2_000, running: 60, ended_events: 20_000, busiest_events: 300, running_events: 600, cards: 0, validations: 0, outputs: 0, ..SMALL });
    let database = connect(&home);
    database.execute_batch(&format!(
        "DROP TRIGGER lifecycle_event_retained; {PREVIOUS_GUARD};
         DROP TRIGGER lifecycle_summary_of_ended_task; DROP TRIGGER lifecycle_summary_moves_forward; DROP TRIGGER lifecycle_summary_retained;
         DROP TABLE lifecycle_summaries;"
    )).unwrap();
    let events: i64 = database.query_row("SELECT count(*) FROM lifecycle_events", [], |row| row.get(0)).unwrap();
    drop(database);

    let runtime = open(&home);
    assert_eq!(runtime.state().unwrap().tasks.len(), 2_000);
    drop(runtime);

    let database = connect(&home);
    assert_eq!(database.query_row("SELECT count(*) FROM lifecycle_events", [], |row| row.get::<_, i64>(0)).unwrap(), events);
    let guard: String = database.query_row("SELECT sql FROM sqlite_master WHERE name='lifecycle_event_retained'", [], |row| row.get(0)).unwrap();
    assert_ne!(guard, PREVIOUS_GUARD);
    assert!(database.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='lifecycle_summaries')", [], |row| row.get::<_, bool>(0)).unwrap());
    let refused = database.execute("DELETE FROM lifecycle_events WHERE task_id='ended-0' AND revision=1", []).unwrap_err();
    assert_eq!(refused.to_string(), "lifecycle journal is retained");
}

fn size_of_files(home: &Home) -> u64 {
    ["", "-wal"].iter().map(|suffix| {
        let mut path = home.database().into_os_string();
        path.push(suffix);
        std::fs::metadata(path).map_or(0, |metadata| metadata.len())
    }).sum()
}

// spec: daemon-memory/history-summary/space-given-back [unit]
#[test]
fn the_space_the_summarized_events_took_is_given_back_to_the_disk() {
    let home = Home::built(&Shape { tasks: 400, running: 10, ended_events: 460_000, busiest_events: 3_000, running_events: 100, cards: 0, validations: 0, outputs: 0, ended_at: ended_at_t0, ..SMALL });
    let held: i64 = connect(&home).query_row("SELECT sum(length(event)) FROM lifecycle_events WHERE task_id GLOB 'ended-*'", [], |row| row.get(0)).unwrap();
    assert!(held >= 40_000_000, "the ended tasks hold {held} bytes of events");
    let runtime = open(&home);
    let before = size_of_files(&home);

    runtime.retain(T0 + 31 * DAY).unwrap();

    let after = size_of_files(&home);
    assert!(before - after >= 30_000_000, "the database and its log went from {before} to {after} bytes");
}

#[test]
fn a_summary_pass_keeps_the_state_it_left_cached() {
    let home = home_with_echo(20);
    let mut store = DomainStore::open(&home.database(), &alondra_domain_rules::Rules).unwrap();
    assert_eq!(store.summarize_ended_journals(T0 + 31 * DAY, 1).unwrap().tasks, 1);
    let loads = || alondra_store_sqlite::FULL_LOADS.with(std::cell::Cell::get);
    let before = loads();

    assert_eq!(store.summarize_ended_journals(T0 + 31 * DAY, 1).unwrap().tasks, 1);

    assert_eq!(loads(), before, "the second pass started from the state the first one cached");
}
