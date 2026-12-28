//! What searching finished work keeps and takes, SQLite's own memory included.
use crate::allocation::{kept_by, peak_of};
use alondra_engine_ports::finished_work::{FinishedWork, Reach, Search};
use alondra_engine_ports::journal::Journal as _;
use alondra_store_sqlite::DomainStore;
use alondra_store_sqlite::testing::Fixture;
use crate::finished_history::{FinishedHistory, known_word};
use std::sync::Arc;

const MB: i64 = 1024 * 1024;

/// The build turns SQLite's count of its memory off, and SQLite takes the choice only before its
/// first use, so it is made as the process loads.
extern "C" fn count_sqlite_memory() {
    unsafe { rusqlite::ffi::sqlite3_config(rusqlite::ffi::SQLITE_CONFIG_MEMSTATUS, 1) };
}

#[used]
#[cfg_attr(target_os = "macos", unsafe(link_section = "__DATA,__mod_init_func"))]
#[cfg_attr(target_os = "linux", unsafe(link_section = ".init_array"))]
static COUNT_SQLITE_MEMORY: extern "C" fn() = count_sqlite_memory;

fn history(tasks: usize, cards: usize) -> (Fixture, Arc<dyn FinishedWork>) {
    let fixture = Fixture::new();
    let store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    let work = store.finished_work().unwrap();
    drop(store);
    FinishedHistory::on(&fixture.path()).many(tasks, cards, 40);
    (fixture, work)
}

fn search(work: &dyn FinishedWork, word: usize) -> usize {
    work.search(&Search { words: known_word(word), reach: Reach::Everything, offset: 0, limit: 20 }).unwrap().total
}

fn sqlite_keeps() -> i64 {
    unsafe { rusqlite::ffi::sqlite3_memory_used() }
}

/// The most memory in use while the first search makes the index: the peak of the process and that
/// of SQLite, which together are never less than the peak of both at once.
fn peak_of_the_first_search(tasks: usize, cards: usize) -> i64 {
    let (_fixture, work) = history(tasks, cards);
    let before = sqlite_keeps();
    unsafe { rusqlite::ffi::sqlite3_memory_highwater(1) };
    let (total, rust) = peak_of(|| search(&*work, 0));
    let sqlite = unsafe { rusqlite::ffi::sqlite3_memory_highwater(0) } - before;
    assert_eq!(total, cards / 60);
    assert!(sqlite > MB, "SQLite counts what it allocates: {sqlite} bytes");
    println!("indexing takes {rust} bytes of the process and {sqlite} of SQLite");
    rust + sqlite
}

// spec: finished-work/index/searching-keeps-no-memory [unit]
#[test]
fn searching_keeps_no_memory() {
    let (_fixture, work) = history(2_500, 15_600);
    unsafe { rusqlite::ffi::sqlite3_memory_highwater(1) };
    search(&*work, 0);
    assert!(unsafe { rusqlite::ffi::sqlite3_memory_highwater(0) } > MB, "SQLite counts what it allocates");
    let before = sqlite_keeps();
    let ((), rust) = kept_by(|| (0..100).for_each(|n| assert_eq!(search(&*work, n % 40), 260)));
    let kept = rust + sqlite_keeps() - before;
    println!("100 searches keep {kept} bytes");
    assert!(kept <= MB, "{kept} bytes kept");
}

// spec: finished-work/index/making-the-index-takes-no-more-memory-for-a-longer-history [unit]
#[test]
fn making_the_index_takes_no_more_memory_for_a_longer_history() {
    let short = peak_of_the_first_search(250, 1_560);
    let long = peak_of_the_first_search(2_500, 15_600);
    println!("indexing takes {short} bytes for the short history and {long} for the long one");
    assert!(long - short <= 4 * MB, "{long} bytes against {short}");
}
