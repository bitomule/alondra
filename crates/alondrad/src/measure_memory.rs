// implements: daemon-memory
//! `alondrad --measure-memory <home>`: the memory the domain of a stopped HOME keeps once opened,
//! in total and by part, read from a private copy of its database so nothing of the HOME changes.
use alondra_domain_model::{DomainState, ReadIndex};
use alondra_engine_kernel::domain_runtime::DomainRuntime;
use alondra_engine_ports::journal::JournalFiles;
use alondra_store_sqlite::DomainStore;
use anyhow::{Context, Result, ensure};
use std::alloc::{GlobalAlloc, Layout, System};
use std::fs::{self, OpenOptions};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering::Relaxed};

static COUNTING: AtomicBool = AtomicBool::new(false);
static LIVE: AtomicI64 = AtomicI64::new(0);

/// The process's allocator, counting the bytes it keeps allocated once a measurement asks it to.
pub struct LiveBytes;

unsafe impl GlobalAlloc for LiveBytes {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if COUNTING.load(Relaxed) {
            LIVE.fetch_add(layout.size() as i64, Relaxed);
        }
        unsafe { System.alloc(layout) }
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        if COUNTING.load(Relaxed) {
            LIVE.fetch_add(layout.size() as i64, Relaxed);
        }
        unsafe { System.alloc_zeroed(layout) }
    }
    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        if COUNTING.load(Relaxed) {
            LIVE.fetch_sub(layout.size() as i64, Relaxed);
        }
        unsafe { System.dealloc(pointer, layout) }
    }
    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        if COUNTING.load(Relaxed) {
            LIVE.fetch_add(size as i64 - layout.size() as i64, Relaxed);
        }
        unsafe { System.realloc(pointer, layout, size) }
    }
}

fn live() -> i64 {
    LIVE.load(Relaxed)
}

/// How a measurement reads the bytes the process keeps allocated, and switches the count on and off.
pub struct Counter {
    pub live: fn() -> i64,
    pub counting: fn(bool),
}

/// The counter of the process whose global allocator is `LiveBytes`.
pub const LIVE_BYTES: Counter = Counter { live, counting: |on| COUNTING.store(on, Relaxed) };

/// What taking a part out of the state and dropping it gives back.
fn weigh<T>(counter: &Counter, part: T) -> i64 {
    let before = (counter.live)();
    drop(part);
    before - (counter.live)()
}

/// The bytes the domain keeps allocated, in total and by part.
#[derive(Debug, PartialEq, Eq)]
pub struct Measurement {
    pub total: i64,
    pub parts: Vec<(&'static str, i64)>,
}

impl std::fmt::Display for Measurement {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        writeln!(f, "total: {}", self.total)?;
        for (name, bytes) in &self.parts {
            writeln!(f, "{name}: {bytes}")?;
        }
        Ok(())
    }
}

/// What `alondrad --measure-memory <home>` prints: the measurement of the HOME, one line per part.
pub fn print(out: &mut dyn std::io::Write, counter: &Counter, home: &Path, files: &dyn JournalFiles, rules: &'static dyn alondra_domain_model::DomainRules, open: fn(&Path, &Path, &dyn JournalFiles) -> Result<DomainRuntime>) -> Result<()> {
    let measured = run(counter, home, files, rules, open)?;
    write!(out, "{measured}")?;
    Ok(())
}

pub fn run(counter: &Counter, home: &Path, files: &dyn JournalFiles, rules: &'static dyn alondra_domain_model::DomainRules, open: fn(&Path, &Path, &dyn JournalFiles) -> Result<DomainRuntime>) -> Result<Measurement> {
    let home = fs::canonicalize(home).with_context(|| format!("reading {}", home.display()))?;
    let database = alondra_engine_ports::journal::active_path(&home);
    let lock = OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW).open(home.join("service-home.lock"))
        .context("measuring needs the service-home.lock beside the database; use a stopped HOME or its private copy")?;
    ensure!(lock.metadata()?.is_file(), "HOME lock must be a regular file");
    lock.try_lock().context("Alondra HOME is busy; measure a stopped HOME or its private copy")?;
    let scratch = Scratch::new()?;
    let copy_home = scratch.0.join("home");
    fs::DirBuilder::new().mode(0o700).create(&copy_home)?;
    let copy = alondra_engine_ports::journal::active_path(&copy_home);
    copy_database(&database, &copy)?;
    drop(lock);
    drop(open(&copy_home, &copy, files)?);
    (counter.counting)(true);
    let parts = parts_of(counter, &copy, rules)?;
    let before = (counter.live)();
    let runtime = open(&copy_home, &copy, files)?;
    let total = (counter.live)() - before;
    drop(runtime);
    (counter.counting)(false);
    Ok(Measurement { total, parts })
}

fn parts_of(counter: &Counter, database: &Path, rules: &'static dyn alondra_domain_model::DomainRules) -> Result<Vec<(&'static str, i64)>> {
    let mut store = DomainStore::open_readonly(database, rules)?;
    let mut state: DomainState = store.load_owned()?;
    drop(store);
    let index = weigh_building(counter, &state);
    let journals = weigh(counter, std::mem::take(&mut state.lifecycle_journal));
    let cards = weigh(counter, std::mem::take(&mut state.interactions));
    let mut taken = vec![];
    state.tasks.update_all(|_, task| taken.push(std::mem::take(&mut task.validation)));
    let validations = weigh(counter, taken);
    let tasks = weigh(counter, std::mem::take(&mut state.tasks));
    let other = weigh(counter, state);
    Ok(vec![("tasks", tasks), ("cards", cards), ("validations", validations), ("journals", journals), ("read index", index), ("other", other)])
}

fn weigh_building(counter: &Counter, state: &DomainState) -> i64 {
    let before = (counter.live)();
    let index = ReadIndex::build(state);
    let weight = (counter.live)() - before;
    drop(index);
    weight
}

fn copy_database(source: &Path, target: &Path) -> Result<()> {
    copy_file(source, target)?;
    for suffix in ["-wal", "-journal"] {
        let mut from = source.as_os_str().to_owned();
        from.push(suffix);
        let mut to = target.as_os_str().to_owned();
        to.push(suffix);
        match copy_file(Path::new(&from), Path::new(&to)) {
            Ok(()) => {}
            Err(error) if error.downcast_ref::<std::io::Error>().is_some_and(|e| e.kind() == std::io::ErrorKind::NotFound) => {}
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

fn copy_file(source: &Path, target: &Path) -> Result<()> {
    let mut source = OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW).open(source)?;
    ensure!(source.metadata()?.is_file(), "database and journal must be regular files");
    let mut target = OpenOptions::new().write(true).create_new(true).mode(0o600).open(target)?;
    std::io::copy(&mut source, &mut target)?;
    Ok(())
}

struct Scratch(PathBuf);
impl Scratch {
    #[expect(clippy::disallowed_methods, reason = "The measurement owns and removes this private directory in Drop.")]
    fn new() -> Result<Self> {
        let path = std::env::temp_dir().join(format!("alondrad-measure-memory-{}-{}", std::process::id(), alondra_foundation::random_hex(8)));
        fs::DirBuilder::new().mode(0o700).create(&path)?;
        Ok(Self(path))
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
