//! The 30-day summary run on a copy of a real HOME's domain database, named by
//! `ALONDRA_SUMMARY_COPY`: opening it upgrades the journal's guards without losing an event, a
//! retention pass summarizes what ended 30 days ago, history and metrics read the same, and a
//! summarized task reopens. Only on request (`--ignored`), never on the real database.
use crate::home::Home;
use crate::runtime::{open, run, user};
use alondra_domain_model::{Actor, Command, TaskId};
use alondra_store_sqlite::DomainStore;
use rusqlite::Connection;

fn rows(database: &Connection, sql: &str) -> Vec<String> {
    let mut statement = database.prepare(sql).unwrap();
    let columns = statement.column_count();
    statement.query_map([], |row| Ok((0..columns).map(|n| format!("{:?}", row.get_ref(n).unwrap())).collect::<Vec<_>>().join("|"))).unwrap().map(Result::unwrap).collect()
}

fn count(database: &Connection, sql: &str) -> i64 {
    database.query_row(sql, [], |row| row.get(0)).unwrap()
}

fn size(home: &Home) -> u64 {
    ["", "-wal"].iter().map(|suffix| {
        let mut path = home.database().into_os_string();
        path.push(suffix);
        std::fs::metadata(path).map_or(0, |metadata| metadata.len())
    }).sum()
}

const READ_THE_SAME: [&str; 5] = [
    "SELECT h.task_id,h.revision,h.state,a.at FROM task_history h JOIN command_audit a ON a.revision=h.revision ORDER BY h.revision",
    "SELECT * FROM sdd_records ORDER BY task_id",
    "SELECT * FROM task_metrics ORDER BY 1",
    "SELECT * FROM task_model_usage ORDER BY 1,2",
    "SELECT * FROM metric_weeks ORDER BY 1,2",
];

#[test]
#[ignore]
fn the_summary_on_a_copy_of_a_real_home() {
    let source = std::env::var("ALONDRA_SUMMARY_COPY").expect("ALONDRA_SUMMARY_COPY names a copy of a domain database");
    let home = Home::empty();
    std::fs::copy(&source, home.database()).unwrap();
    std::fs::set_permissions(home.database(), std::os::unix::fs::PermissionsExt::from_mode(0o600)).unwrap();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64;

    let events = count(&Connection::open(home.database()).unwrap(), "SELECT count(*) FROM lifecycle_events");
    let runtime = open(&home);
    drop(runtime);
    let database = Connection::open(home.database()).unwrap();
    assert_eq!(count(&database, "SELECT count(*) FROM lifecycle_events"), events, "opening keeps every event");
    let guard: String = database.query_row("SELECT sql FROM sqlite_master WHERE name='lifecycle_event_retained'", [], |row| row.get(0)).unwrap();
    assert!(guard.contains("lifecycle_summaries"), "the guard was upgraded: {guard}");
    let fold = |home: &Home| {
        let mut store = DomainStore::open(&home.database(), &alondra_domain_rules::Rules).unwrap();
        while store.fold_ended_tasks(256).unwrap() == 256 {}
        while store.record_ended_tasks(256).unwrap() == 256 {}
    };
    fold(&home);
    let before: Vec<Vec<String>> = READ_THE_SAME.iter().map(|sql| rows(&database, sql)).collect();
    let bytes: i64 = count(&database, "SELECT coalesce(sum(length(event)),0) FROM lifecycle_events");
    drop(database);
    let size_before = size(&home);

    let mut store = DomainStore::open(&home.database(), &alondra_domain_rules::Rules).unwrap();
    let (mut summarized_tasks, mut replaced, mut passes, mut first, mut longest) = (0, 0, 0, std::time::Duration::ZERO, std::time::Duration::ZERO);
    let started = std::time::Instant::now();
    loop {
        let pass_started = std::time::Instant::now();
        let pass = store.summarize_ended_journals(now, 2_000).unwrap();
        if passes == 0 {
            first = pass_started.elapsed();
        } else {
            longest = longest.max(pass_started.elapsed());
        }
        passes += 1;
        summarized_tasks += pass.tasks;
        replaced += pass.events;
        if pass.tasks == 0 {
            break;
        }
    }
    let took = started.elapsed();
    drop(store);
    let runtime = open(&home);
    let retain_started = std::time::Instant::now();
    runtime.retain(now).unwrap();
    let retain_took = retain_started.elapsed();
    drop(runtime);
    fold(&home);

    let database = Connection::open(home.database()).unwrap();
    let after: Vec<Vec<String>> = READ_THE_SAME.iter().map(|sql| rows(&database, sql)).collect();
    for (sql, (before, after)) in READ_THE_SAME.iter().zip(before.iter().zip(&after)) {
        assert_eq!(before, after, "{sql} reads the same");
    }
    let left = count(&database, "SELECT count(*) FROM lifecycle_events");
    let bytes_left: i64 = count(&database, "SELECT coalesce(sum(length(event)),0) FROM lifecycle_events");
    let summaries = count(&database, "SELECT count(*) FROM lifecycle_summaries");
    let summarized: String = database
        .query_row("SELECT s.task_id FROM lifecycle_summaries s JOIN tasks t ON t.id=s.task_id JOIN requests r ON r.id=t.request_id WHERE r.closed=0 ORDER BY s.revision DESC LIMIT 1", [], |row| row.get(0))
        .unwrap();
    drop(database);
    println!(
        "summarized {summarized_tasks} tasks ({summaries} summaries), {replaced} events replaced in {took:?} over {passes} passes, the first, which loads the state, {first:?}, the longest after it {longest:?}; the rest of retention {retain_took:?}; events {events} -> {left}, {bytes} -> {bytes_left} bytes; file {size_before} -> {} bytes",
        size(&home)
    );

    let task = TaskId::from(summarized.as_str());
    let runtime = open(&home);
    let revision = runtime.state().unwrap().lifecycle_of(&task).unwrap().revision();
    run(&runtime, &user(), "reopen", Command::ReopenTask { task_id: task.clone() }).unwrap();
    run(&runtime, &Actor::System, "go-on", Command::TellNode { task_id: task.clone(), text: "Go on".into(), from_user: true, answers: None }).unwrap();
    let state = runtime.state().unwrap();
    state.kept_lifecycles_match_journals().unwrap();
    assert!(state.lifecycle_of(&task).unwrap().revision() > revision);
    println!("reopened the summarized task of an open request with the most events at revision {revision}; it went on to {}", state.lifecycle_of(&task).unwrap().revision());
}
