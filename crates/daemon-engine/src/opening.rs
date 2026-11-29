//! How the tests open the engine's runtimes: as the test said on its thread with `open_with`. No
//! library carries it: each test crate that opens the engine's fixtures compiles this file as its
//! own `engine_opening` module, and so does `alondrad`, the only crate that opens the runtime in
//! production.
use alondra_engine_kernel::domain_runtime::DomainRuntime;
use alondra_engine_ports::journal::JournalFiles;
use std::path::Path;

/// How a test opens a runtime at a home, its database and the journal it is kept in.
pub type Opener = fn(&Path, &Path, &dyn JournalFiles) -> anyhow::Result<DomainRuntime>;

thread_local! {
    static OPEN: std::cell::Cell<Option<Opener>> = const { std::cell::Cell::new(None) };
}

/// How the engine's fixtures open runtimes on this thread: a crate above the engine opens them with
/// its observers and ports, as `alondrad` does when it puts the daemon together.
pub fn open_with(open: Opener) {
    OPEN.with(|current| current.set(Some(open)));
}

/// The opener this thread was given.
pub fn opener() -> Option<Opener> {
    OPEN.with(std::cell::Cell::get)
}

/// The runtime at `home`'s active database, opened as the thread says.
pub fn open(home: &Path) -> anyhow::Result<DomainRuntime> {
    open_at(home, &alondra_engine_ports::journal::active_path(home))
}

/// `open` at `database`, on the journal the test set (`alondra_engine_kernel::TEST_JOURNAL`).
pub fn open_at(home: &Path, database: &Path) -> anyhow::Result<DomainRuntime> {
    open_on(home, database, alondra_engine_kernel::test_journal())
}

/// `open_at` on `files`.
pub fn open_on(home: &Path, database: &Path, files: &dyn JournalFiles) -> anyhow::Result<DomainRuntime> {
    let open = opener().expect("a test that opens the engine's fixtures says how on its thread, with open_with");
    open(home, database, files)
}
