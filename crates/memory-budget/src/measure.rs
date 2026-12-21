use crate::allocation;
use crate::home::Home;
use crate::measure_memory::{self, Counter};
use alondra_engine_kernel::domain_runtime::DomainRuntime;
use alondra_engine_ports::journal::JournalFiles;
use alondra_store_sqlite::Sqlite;
use rusqlite::{Connection, OpenFlags};
use std::io::Read;
use std::path::Path;

fn count(connection: &Connection, query: &str) -> i64 {
    connection.query_row(query, [], |row| row.get(0)).unwrap()
}

// spec: daemon-memory/measure/realistic-home-shape [unit]
#[test]
fn the_realistic_home_has_the_shape_of_a_real_one() {
    let home = Home::realistic();
    let database = Connection::open_with_flags(home.database(), OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    assert_eq!(count(&database, "SELECT count(*) FROM tasks"), 2_300);
    assert_eq!(count(&database, "SELECT count(*) FROM tasks WHERE state='running'"), 60);
    assert_eq!(count(&database, "SELECT count(*) FROM tasks WHERE state IN('done','cancelled')"), 2_240);
    let events = count(&database, "SELECT count(*) FROM lifecycle_events");
    assert!((395_000..=397_000).contains(&events), "{events} journal events");
    let busiest = count(&database, "SELECT max(n) FROM (SELECT count(*) n FROM lifecycle_events GROUP BY task_id)");
    assert!((109_900..=110_100).contains(&busiest), "{busiest} events in the busiest task");
    let ended_with_events = count(
        &database,
        "SELECT count(*) FROM (SELECT task_id FROM lifecycle_events GROUP BY task_id HAVING count(*) > 100000) busy \
         JOIN tasks ON tasks.id = busy.task_id WHERE tasks.state IN('done','cancelled')",
    );
    assert_eq!(ended_with_events, 1, "the task with about 110,000 events is not an ended one");
    assert_eq!(count(&database, "SELECT count(*) FROM tasks WHERE state IN('done','cancelled') AND archived=0"), 170);
    assert_eq!(count(&database, "SELECT count(*) FROM interactions"), 8_000);
    assert_eq!(count(&database, "SELECT count(*) FROM interactions JOIN tasks ON tasks.final_presentation=interactions.id \
         WHERE tasks.state IN('done','cancelled') AND interactions.kind='delivery' AND interactions.is_final=1"), 2_240);
    assert_eq!(count(&database, "SELECT count(*) FROM interactions JOIN tasks ON tasks.id=interactions.task_id \
         WHERE interactions.kind='information' AND tasks.archived=0 AND tasks.state IN('done','cancelled') \
         AND NOT EXISTS(SELECT 1 FROM interaction_reads WHERE interaction_id=interactions.id)"), 300);
    assert_eq!(count(&database, "SELECT count(*) FROM task_specs JOIN tasks ON tasks.id=task_specs.task_id WHERE tasks.state IN('done','cancelled')"), 90);
    let specs = count(&database, "SELECT min(length(specs)) FROM task_specs");
    assert!((70_000..72_000).contains(&specs), "specs of {specs} bytes");
    assert_eq!(count(&database, "SELECT count(*) FROM task_stages JOIN tasks ON tasks.id=task_stages.task_id WHERE tasks.state IN('done','cancelled')"), 200);
    assert_eq!(count(&database, "SELECT count(*) FROM task_validations"), 1_500);
    assert!(count(&database, "SELECT min(length(validation)) FROM task_validations") >= 40_000);
    assert_eq!(count(&database, "SELECT count(*) FROM task_context_items"), 240_000);
    assert_eq!(count(&database, "SELECT min(length(content)) FROM task_context_items"), 1_500);
    assert_eq!(count(&database, "SELECT max(length(content)) FROM task_context_items"), 1_500);
}

fn same_bytes(a: &Path, b: &Path) -> bool {
    let (mut a, mut b) = (std::fs::File::open(a).unwrap(), std::fs::File::open(b).unwrap());
    let (mut left, mut right) = (vec![0; 1 << 20], vec![0; 1 << 20]);
    loop {
        let (read_left, read_right) = (a.read(&mut left).unwrap(), b.read(&mut right).unwrap());
        if read_left != read_right || left[..read_left] != right[..read_right] {
            return false;
        }
        if read_left == 0 {
            return true;
        }
    }
}

fn files_of(home: &Home) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(home.path()).unwrap().map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect();
    names.sort();
    names
}

fn opened(home: &Path, database: &Path, files: &dyn JournalFiles) -> anyhow::Result<DomainRuntime> {
    Ok(DomainRuntime::open_observed(home, database, files, None, vec![])?)
}

// spec: daemon-memory/measure/measure-a-home-copy [unit]
#[test]
fn measuring_a_home_copy_prints_the_heap_by_part_and_changes_nothing() {
    let home = Home::realistic();
    let witness = home.copy();
    let files = files_of(&home);
    let counter = Counter { live: allocation::live, counting: |_| {} };

    let measured = measure_memory::run(&counter, home.path(), &Sqlite(&alondra_domain_rules::Rules), &alondra_domain_rules::Rules, opened).unwrap();

    let parts: Vec<&str> = measured.parts.iter().map(|(name, _)| *name).collect();
    assert_eq!(parts, ["tasks", "cards", "validations", "journals", "read index", "other"]);
    assert!(measured.total > 0 && measured.parts.iter().all(|(_, bytes)| *bytes >= 0), "{measured}");
    let same = home.copy();
    drop(opened(same.path(), &same.database(), &Sqlite(&alondra_domain_rules::Rules)).unwrap());
    let (runtime, kept) = allocation::kept_by(|| opened(same.path(), &same.database(), &Sqlite(&alondra_domain_rules::Rules)).unwrap());
    drop(runtime);
    assert!((measured.total - kept).abs() <= kept / 10, "the measurement says {} bytes, opening the same HOME keeps {kept}", measured.total);
    let state = alondra_store_sqlite::DomainStore::open_readonly(&same.database(), &alondra_domain_rules::Rules).unwrap().load_owned().unwrap();
    let (cards, kept_cards) = allocation::kept_by(|| state.interactions.values().cloned().collect::<Vec<_>>());
    let part = |name: &str| measured.parts.iter().find(|(part, _)| *part == name).unwrap().1;
    assert!(part("cards") >= kept_cards / 2 && part("cards") <= measured.total, "cards: {} bytes measured, {kept_cards} to copy the {} cards in memory", part("cards"), cards.len());
    let printed = measured.to_string();
    for part in ["total", "tasks", "cards", "validations", "journals", "read index"] {
        assert!(printed.lines().any(|line| line.starts_with(&format!("{part}: "))), "no {part} in {printed:?}");
    }
    assert_eq!(files_of(&home), files, "the measurement left files in the HOME");
    for file in files.iter().filter(|name| name.starts_with("domain.db")) {
        assert!(same_bytes(&home.path().join(file), &witness.path().join(file)), "{file} changed");
    }
}

fn printed_bytes(output: &str, part: &str) -> i64 {
    let line = output.lines().find_map(|line| line.strip_prefix(&format!("{part}: "))).unwrap_or_else(|| panic!("no {part} in {output:?}"));
    line.parse().unwrap_or_else(|_| panic!("{part} is not a number in {output:?}"))
}

// spec: daemon-memory/measure/measure-a-home-copy [unit]
#[test]
fn the_daemon_command_prints_the_heap_of_a_home_by_part_and_starts_nothing() {
    let home = Home::realistic();
    let witness = home.copy();
    let files = files_of(&home);
    let counter = Counter { live: allocation::live, counting: |_| {} };
    let mut stdout = Vec::new();

    measure_memory::print(&mut stdout, &counter, home.path(), &Sqlite(&alondra_domain_rules::Rules), &alondra_domain_rules::Rules, opened).unwrap();

    let printed = String::from_utf8(stdout).unwrap();
    let lines: Vec<&str> = printed.lines().map(|line| line.split(':').next().unwrap()).collect();
    assert_eq!(lines, ["total", "tasks", "cards", "validations", "journals", "read index", "other"], "{printed:?}");
    for part in ["total", "tasks", "cards", "validations", "journals", "read index"] {
        assert!(printed_bytes(&printed, part) > 0, "{part} is empty in {printed:?}");
    }
    assert_eq!(files_of(&home), files, "the measurement left files in the HOME");
    for file in files.iter().filter(|name| name.starts_with("domain.db")) {
        assert!(same_bytes(&home.path().join(file), &witness.path().join(file)), "{file} changed");
    }
}

// spec: daemon-memory/measure/measure-a-home-copy [unit]
#[test]
fn the_daemons_counter_follows_every_allocation_and_release_while_it_counts() {
    use std::alloc::{GlobalAlloc, Layout};
    let counter = measure_memory::LIVE_BYTES;
    let layout = Layout::from_size_align(4096, 8).unwrap();
    let before = (counter.live)();

    (counter.counting)(true);
    let pointer = unsafe { measure_memory::LiveBytes.alloc(layout) };
    let allocated = (counter.live)() - before;
    let grown = unsafe { measure_memory::LiveBytes.realloc(pointer, layout, 10_000) };
    let reallocated = (counter.live)() - before;
    unsafe { measure_memory::LiveBytes.dealloc(grown, Layout::from_size_align(10_000, 8).unwrap()) };
    let released = (counter.live)() - before;
    let zeroed = unsafe { measure_memory::LiveBytes.alloc_zeroed(layout) };
    let zeroed_bytes = (counter.live)() - before;
    (counter.counting)(false);
    unsafe { measure_memory::LiveBytes.dealloc(zeroed, layout) };

    assert_eq!((allocated, reallocated, released, zeroed_bytes), (4096, 10_000, 0, 4096));
    assert_eq!((counter.live)() - before, 4096, "nothing is counted once the count is off");
}
