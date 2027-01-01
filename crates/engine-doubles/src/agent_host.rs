// implements: session-recovery/refused-launch
// implements: task-close/session-change
//! The hosts of a test's agents, with no process behind them: each folder holds, in memory, the
//! host that runs there, and a test says what a host does on its connections. They speak no
//! provider's protocol and pass the contract the real hosts pass (`contract::agent_host`).
use alondra_foundation::HOST_STARTUP_DATA_LIMIT;
use alondra_engine_ports::Registry;
use alondra_engine_ports::agent_host::{
    AdoptedEndpoint, AgentHost, DiagnosticCode, EndedHost, HostFolder, HostLaunch, HostStop, LaunchIdentity, LaunchRefusal, LaunchedHost, ProbeOutput, ProbeRun, Retained, StopHandle,
};
use alondra_process_group::Member;
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::io;
use std::os::unix::fs::{MetadataExt as _, OpenOptionsExt as _};
use std::os::unix::net::UnixStream;
use std::os::unix::process::ExitStatusExt as _;
use std::path::{Path, PathBuf};
use std::process::ExitStatus;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// No kernel gives a process an id this high, so a number of these hosts never names a real one.
const FIRST_PROCESS: u32 = 1_000_000_000;
static NEXT_PROCESS: AtomicU32 = AtomicU32::new(FIRST_PROCESS);
/// What a connection holds before the host's write waits for the daemon to read. A real host
/// queues its events in memory, so it never waits; one that did would deadlock with a test that
/// looks at its model before it reads a long answer.
const HOST_BUFFER: libc::c_int = 4 << 20;

fn buffered(host: &UnixStream, daemon: &UnixStream) -> io::Result<()> {
    for (stream, option) in [(host, libc::SO_SNDBUF), (daemon, libc::SO_RCVBUF)] {
        let size = std::mem::size_of::<libc::c_int>() as libc::socklen_t;
        // SAFETY: the descriptor is the open socket of `stream`, and the value is a c_int of `size` bytes.
        let set = unsafe { libc::setsockopt(std::os::fd::AsRawFd::as_raw_fd(stream), libc::SOL_SOCKET, option, std::ptr::from_ref(&HOST_BUFFER).cast(), size) };
        if set != 0 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}
const FORCED_STOP_GRACE: Duration = Duration::from_secs(5);

/// What a host does, as a test plays it.
pub trait Serve: Send + Sync {
    /// A connection to `host` opened; `stream` is the host's end of it. It runs on the thread that
    /// connects: a host that answers does it on a thread of its own.
    fn connect(&self, host: &Served, stream: UnixStream);

    /// `host` was asked to stop. It ends as a process that signal ends, unless a test plays a host
    /// that goes on.
    fn stop(&self, host: &Served, stop: Stop) {
        host.end(stop.status());
    }
}

/// A host that accepts its connections and says nothing on them.
struct Silent;
impl Serve for Silent {
    fn connect(&self, host: &Served, stream: UnixStream) {
        host.hold(stream);
    }
}

/// What was asked of a host to make it stop.
static TRACED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    Request,
    AfterInterrupt,
    Kill,
}
impl Stop {
    /// The exit of a process the signal of this stop ended.
    pub fn status(self) -> ExitStatus {
        ExitStatus::from_raw(match self {
            Self::Request => libc::SIGTERM,
            Self::AfterInterrupt => libc::SIGINT,
            Self::Kill => libc::SIGKILL,
        })
    }
}

/// A command a provider asked to run to its end.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Probed {
    pub program: OsString,
    pub arguments: Vec<OsString>,
    pub input: Vec<u8>,
}

type Probe = dyn Fn(&ProbeRun) -> io::Result<ProbeOutput> + Send + Sync;

/// A process under a host, as a command its native agent left running: numbered as the hosts are,
/// so it never names a real one.
struct Descendant {
    /// The host's process, or the descendant that started it.
    parent: u32,
    /// The host's group, unless it or a process above it moved to a session of its own.
    group: u32,
    /// What it runs, as its command line.
    command: String,
    exit: Option<ExitStatus>,
}

/// Every process the hosts of one `InProcessHosts` started, which may outlive its host.
#[derive(Default)]
struct Descendants {
    processes: Mutex<BTreeMap<u32, Descendant>>,
    ended: Condvar,
}
impl Descendants {
    fn processes(&self) -> MutexGuard<'_, BTreeMap<u32, Descendant>> {
        self.processes.lock().unwrap_or_else(PoisonError::into_inner)
    }
    /// The live descendant `member` names.
    fn live(processes: &BTreeMap<u32, Descendant>, member: &Member) -> Option<u32> {
        let process = u32::try_from(member.pid).ok()?;
        (descendant(process) == *member && processes.get(&process).is_some_and(|descendant| descendant.exit.is_none())).then_some(process)
    }
    fn runs(&self, member: &Member) -> bool {
        Self::live(&self.processes(), member).is_some()
    }
    /// `roots` and the live processes under them by parentage, whatever their group: the children
    /// of a process that ended are under it no more.
    fn under(processes: &BTreeMap<u32, Descendant>, roots: BTreeSet<u32>) -> BTreeSet<u32> {
        let mut found = roots;
        loop {
            let children: Vec<u32> = processes.iter()
                .filter(|(process, descendant)| descendant.exit.is_none() && found.contains(&descendant.parent) && !found.contains(*process))
                .map(|(process, _)| *process)
                .collect();
            if children.is_empty() {
                return found;
            }
            found.extend(children);
        }
    }
    /// The command lines of the live descendants of `host` that lead a group of their own.
    fn commands(&self, host: u32) -> Vec<String> {
        let processes = self.processes();
        Self::under(&processes, BTreeSet::from([host])).into_iter()
            .filter_map(|process| processes.get(&process).filter(|descendant| descendant.group == process).map(|descendant| descendant.command.clone()))
            .collect()
    }
    fn tree(&self, host: u32) -> Vec<Member> {
        Self::under(&self.processes(), BTreeSet::from([host])).into_iter().filter(|process| *process != host).map(descendant).collect()
    }
    /// Every live descendant `ends` picks exits with `status`.
    fn end(&self, processes: &mut BTreeMap<u32, Descendant>, ends: &BTreeSet<u32>, status: ExitStatus) {
        for process in ends {
            if let Some(descendant) = processes.get_mut(process).filter(|descendant| descendant.exit.is_none()) {
                descendant.exit = Some(status);
            }
        }
        self.ended.notify_all();
    }
    /// The processes of `group` die with the host that leads it, as the real host's group is swept.
    fn end_group(&self, group: u32) {
        let mut processes = self.processes();
        let ends: BTreeSet<u32> = processes.iter().filter(|(_, descendant)| descendant.group == group).map(|(process, _)| *process).collect();
        self.end(&mut processes, &ends, Stop::Kill.status());
    }
    fn end_tree(&self, tree: &[Member]) {
        let mut processes = self.processes();
        let roots: BTreeSet<u32> = tree.iter().filter_map(|member| Self::live(&processes, member)).collect();
        let ends = Self::under(&processes, roots);
        self.end(&mut processes, &ends, Stop::Request.status());
    }
    fn wait(&self, member: &Member) -> Option<ExitStatus> {
        let process = u32::try_from(member.pid).ok().filter(|process| descendant(*process) == *member)?;
        let mut processes = self.processes();
        loop {
            if let Some(status) = processes.get(&process)?.exit {
                return Some(status);
            }
            processes = self.ended.wait(processes).unwrap_or_else(PoisonError::into_inner);
        }
    }
}

/// The process a descendant numbered `process` is.
fn descendant(process: u32) -> Member {
    Member { pid: i32::try_from(process).expect("a doubled process id fits a process id"), started: (u64::from(process), 0), zombie: false }
}

struct Host {
    process: u32,
    folder: HostFolder,
    bootstrap: Vec<u8>,
    life: Mutex<Life>,
    ended: Condvar,
    descendants: Arc<Descendants>,
}
#[derive(Default)]
struct Life {
    exit: Option<ExitStatus>,
    /// What the host wrote on its error output.
    errors: Vec<u8>,
    claimed: bool,
    footprint: u64,
    held: Vec<UnixStream>,
    /// The host started its native agent, which runs while this holds.
    native: bool,
    /// The host's socket is gone: it lives on and no owner can reach it again.
    stranded: bool,
    /// It runs and never answers on its socket.
    mute: bool,
    /// The host is stopped where it is, as SIGSTOP stops a process: only a kill ends it.
    frozen: bool,
    /// Its process reads as gone while its endpoint answers, and no stop changes that.
    haunts: bool,
    /// A host takes the first stop asked of it and ignores the ones that follow, as the real one does.
    stopping: bool,
}
impl Host {
    fn life(&self) -> MutexGuard<'_, Life> {
        self.life.lock().unwrap_or_else(PoisonError::into_inner)
    }
    fn exit(&self) -> Option<ExitStatus> {
        self.life().exit
    }
    fn alive(&self) -> bool {
        self.exit().is_none()
    }
    fn first_stop(&self) -> bool {
        !std::mem::replace(&mut self.life().stopping, true)
    }
    fn end(&self, status: ExitStatus) {
        if TRACED.load(std::sync::atomic::Ordering::SeqCst) == std::ptr::from_ref(self) as usize {
            eprintln!("TEMPORARY ended with {status:?} by:\n{}", std::backtrace::Backtrace::force_capture());
        }
        let closed = {
            let mut life = self.life();
            if life.exit.is_some() {
                return;
            }
            life.exit = Some(status);
            self.descendants.end_group(self.process);
            std::mem::take(&mut life.held)
        };
        drop(closed);
        self.ended.notify_all();
    }
    fn wait(&self) -> ExitStatus {
        let mut life = self.life();
        loop {
            match life.exit {
                Some(status) => return status,
                None if life.haunts => return Stop::Request.status(),
                None => life = self.ended.wait(life).unwrap_or_else(PoisonError::into_inner),
            }
        }
    }
    fn ended_within(&self, timeout: Duration) -> bool {
        if self.life().haunts {
            return true;
        }
        if self.life().frozen {
            return self.exit().is_some();
        }
        let (life, _) = self.ended.wait_timeout_while(self.life(), timeout, |life| life.exit.is_none()).unwrap_or_else(PoisonError::into_inner);
        life.exit.is_some()
    }
    fn member(&self) -> Member {
        Member { pid: self.group(), started: (u64::from(self.process), 0), zombie: false }
    }
    /// The native agent the host starts, as its process: a member of the host's group.
    fn native(&self) -> Member {
        Member { pid: self.group(), started: (u64::from(self.process), 1), zombie: false }
    }
    fn native_runs(&self) -> bool {
        let life = self.life();
        life.exit.is_none() && life.native
    }
    fn group(&self) -> i32 {
        i32::try_from(self.process).expect("a doubled process id fits a process group number")
    }
}

/// A host as the test that plays it sees it.
#[derive(Clone)]
pub struct Served(Arc<Host>);
impl Served {
    pub fn bootstrap(&self) -> &[u8] {
        &self.0.bootstrap
    }
    pub fn state_dir(&self) -> &Path {
        self.0.folder.state_dir()
    }
    pub fn process_id(&self) -> u32 {
        self.0.process
    }
    pub fn alive(&self) -> bool {
        self.0.alive()
    }
    /// The host writes `text` on its error output.
    pub fn write_errors(&self, text: &[u8]) {
        self.0.life().errors.extend_from_slice(text);
    }
    pub fn trace_end(&self) {
        TRACED.store(std::sync::Arc::as_ptr(&self.0) as usize, std::sync::atomic::Ordering::SeqCst);
    }
    /// The host ends by itself with `status`, and its connections close.
    pub fn end(&self, status: ExitStatus) {
        self.0.end(status);
    }
    /// Waits until the host ends, however it ends, and returns how.
    pub fn wait(&self) -> ExitStatus {
        self.0.wait()
    }
    /// The host stops where it is, as SIGSTOP stops a process: no request ends it, only a kill.
    pub fn freeze(&self) {
        self.0.life().frozen = true;
    }
    /// The host goes on, as SIGCONT resumes a stopped process.
    pub fn thaw(&self) {
        self.0.life().frozen = false;
    }
    /// The host started its native agent, or that agent exited.
    pub fn set_native(&self, runs: bool) {
        self.0.life().native = runs;
    }
    /// The host's native agent starts a process that runs on after its turn, under `parent`, one
    /// it started before, or under the host. It is in the group of what started it, which it dies
    /// with, or in a session of its own when `own_session`, which outlives the host unless it is
    /// ended.
    pub fn start_descendant(&self, parent: Option<&Member>, own_session: bool) -> Member {
        self.start_command(parent, own_session, "")
    }
    /// Starts a descendant as `start_descendant` does, running `command`.
    pub fn start_command(&self, parent: Option<&Member>, own_session: bool, command: &str) -> Member {
        let process = NEXT_PROCESS.fetch_add(1, Ordering::Relaxed);
        let mut processes = self.0.descendants.processes();
        let (parent, group) = parent
            .and_then(|parent| Descendants::live(&processes, parent))
            .and_then(|parent| processes.get(&parent).map(|started| (parent, started.group)))
            .unwrap_or((self.0.process, self.0.process));
        processes.insert(process, Descendant { parent, group: if own_session { process } else { group }, command: command.to_owned(), exit: None });
        descendant(process)
    }
    /// Waits until `process`, a descendant of a host, ends, and returns how; none for a process no
    /// host started.
    pub fn wait_descendant(&self, process: &Member) -> Option<ExitStatus> {
        self.0.descendants.wait(process)
    }
    /// Keeps the host's end of a connection open until the host ends.
    pub fn hold(&self, stream: UnixStream) {
        let mut life = self.0.life();
        if life.exit.is_none() {
            life.held.push(stream);
        }
    }
}

#[derive(Default)]
struct Folder {
    host: Option<Arc<Host>>,
    launching: bool,
    launches: usize,
    connections: usize,
    stops: Vec<Stop>,
}

struct Shared {
    folders: Mutex<BTreeMap<PathBuf, Folder>>,
    serve: Mutex<Arc<dyn Serve>>,
    probe: Mutex<Option<Arc<Probe>>>,
    probed: Mutex<Vec<Probed>>,
    descendants: Arc<Descendants>,
    /// How many of the next launches fail before their host starts.
    launches_to_block: AtomicUsize,
    /// The next host launched starts and never answers on its socket.
    next_mute: AtomicBool,
    /// How many launches were refused because the doubled launches are blocked.
    blocked_launches: AtomicUsize,
    startup_data: Mutex<Option<(LaunchRefusal, Arc<Refuses>)>>,
}

/// Which startup data a test makes a launch refuse, as the real launch refuses data that is empty
/// or over its limit.
type Refuses = dyn Fn(&[u8]) -> bool + Send + Sync;
impl Shared {
    fn folders(&self) -> MutexGuard<'_, BTreeMap<PathBuf, Folder>> {
        self.folders.lock().unwrap_or_else(PoisonError::into_inner)
    }
    fn serve(&self) -> Arc<dyn Serve> {
        self.serve.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// The host whose bootstrap `state_dir` still holds. One whose folder went, retired or
    /// deleted, is forgotten, and ends if it ran.
    fn host(&self, state_dir: &Path) -> Option<Arc<Host>> {
        let mut folders = self.folders();
        let folder = folders.get_mut(state_dir)?;
        let host = folder.host.clone()?;
        if std::fs::symlink_metadata(host.folder.ownership_path()).is_ok() {
            return Some(host);
        }
        folder.host = None;
        drop(folders);
        host.end(Stop::Kill.status());
        None
    }

    fn connect(&self, host: &Arc<Host>, deadline: Instant, ended: io::ErrorKind) -> io::Result<UnixStream> {
        if Instant::now() >= deadline {
            return Err(io::ErrorKind::TimedOut.into());
        }
        if !host.alive() {
            return Err(io::Error::new(ended, "the doubled host ended"));
        }
        if host.life().mute {
            return Err(io::ErrorKind::TimedOut.into());
        }
        if host.life().stranded {
            return Err(io::Error::new(io::ErrorKind::NotFound, "the doubled host's socket is gone"));
        }
        let (ours, theirs) = UnixStream::pair()?;
        buffered(&theirs, &ours)?;
        if let Some(folder) = self.folders().get_mut(host.folder.state_dir()) {
            folder.connections += 1;
        }
        self.serve().connect(&Served(host.clone()), theirs);
        Ok(ours)
    }

    fn ask(&self, host: &Arc<Host>, stop: Stop) {
        if !host.alive() {
            return;
        }
        if let Some(folder) = self.folders().get_mut(host.folder.state_dir()) {
            folder.stops.push(stop);
        }
        if host.life().haunts {
            return;
        }
        match stop {
            Stop::Kill => host.end(stop.status()),
            Stop::Request | Stop::AfterInterrupt if host.life().frozen => {}
            Stop::Request | Stop::AfterInterrupt if host.first_stop() => self.serve().stop(&Served(host.clone()), stop),
            Stop::Request | Stop::AfterInterrupt => {}
        }
    }
}

/// The doubled hosts. They outlive the runtime they were given to: a test that restarts its daemon
/// gives the next runtime the same ones (`provide`), and finds there the hosts the one before left.
pub struct InProcessHosts(Arc<Shared>);

impl Default for InProcessHosts {
    fn default() -> Self {
        Self(Arc::new(Shared { folders: Mutex::default(), serve: Mutex::new(Arc::new(Silent)), probe: Mutex::default(), probed: Mutex::default(), descendants: Arc::default(), launches_to_block: AtomicUsize::new(0), next_mute: AtomicBool::new(false), blocked_launches: AtomicUsize::new(0), startup_data: Mutex::default() }))
    }
}

/// Gives `registry` new doubled hosts, both as the port and as themselves for the test to set.
pub fn wire(registry: &Registry) -> Arc<InProcessHosts> {
    let hosts = Arc::new(InProcessHosts::default());
    hosts.provide(registry);
    hosts
}

/// The doubled hosts `registry` was given.
pub fn of(registry: &Registry) -> Arc<InProcessHosts> {
    registry.port::<InProcessHosts>().expect("the test's runtime has the doubled hosts")
}

impl InProcessHosts {
    /// Gives `registry` these hosts, with whatever runs in them.
    pub fn provide(self: &Arc<Self>, registry: &Registry) {
        registry.provide::<dyn AgentHost>(self.clone());
        registry.provide::<InProcessHosts>(self.clone());
    }

    /// What every host does from now on.
    pub fn set_serve(&self, serve: impl Serve + 'static) {
        *self.0.serve.lock().unwrap_or_else(PoisonError::into_inner) = Arc::new(serve);
    }

    /// Whether every launch fails before its host starts, until it is allowed again, for a cause
    /// that can pass: nothing in the error says it would fail the same way again.
    pub fn block_launches(&self, blocked: bool) {
        self.block_next_launches(if blocked { usize::MAX } else { 0 });
    }

    /// The next `count` launches fail as `block_launches` makes them fail, and those after them
    /// start: a test that wants the launches to work again never races who tries them meanwhile.
    pub fn block_next_launches(&self, count: usize) {
        self.0.launches_to_block.store(count, Ordering::SeqCst);
    }

    /// The next host launched starts and never answers on its socket; those after it answer.
    pub fn mute_next_host(&self) {
        self.0.next_mute.store(true, Ordering::SeqCst);
    }

    /// From now on, a launch whose startup data `which` picks is refused with `refusal` once that
    /// data is built, before any host starts, as the real launch refuses data that is empty or
    /// over 256 KiB. `None` lets every launch start again.
    pub fn refuse_startup_data(&self, refused: Option<(LaunchRefusal, Box<dyn Fn(&[u8]) -> bool + Send + Sync>)>) {
        *self.0.startup_data.lock().unwrap_or_else(PoisonError::into_inner) = refused.map(|(refusal, which)| (refusal, Arc::from(which)));
    }

    /// What a provider's command line answers from now on. It is never run.
    pub fn set_probe(&self, probe: impl Fn(&ProbeRun) -> io::Result<ProbeOutput> + Send + Sync + 'static) {
        *self.0.probe.lock().unwrap_or_else(PoisonError::into_inner) = Some(Arc::new(probe));
    }

    /// The memory the live host in `state_dir` holds from now on.
    pub fn set_footprint(&self, state_dir: &Path, bytes: u64) {
        if let Some(host) = self.0.host(state_dir) {
            host.life().footprint = bytes;
        }
    }

    /// The live host in `state_dir`, to end it or read what it was launched with.
    pub fn served(&self, state_dir: &Path) -> Option<Served> {
        self.0.host(state_dir).filter(|host| host.alive()).map(Served)
    }

    /// From now on, while `haunts`, the host in `state_dir` is found live again each time it is
    /// ended: its endpoint answers, its process reads as gone and no stop ends it.
    pub fn haunt(&self, state_dir: &Path, haunts: bool) {
        self.0.host(state_dir).expect("a host runs in the folder to haunt").life().haunts = haunts;
    }

    /// The folders where a host runs.
    /// The socket of the host in `state_dir` goes: the host lives on and no owner can reach it
    /// again.
    pub fn strand(&self, state_dir: &Path) {
        self.0.host(state_dir).expect("a host runs in the folder to strand").life().stranded = true;
    }
    pub fn live(&self) -> Vec<PathBuf> {
        self.0.folders().iter().filter(|(_, folder)| folder.host.as_ref().is_some_and(|host| host.alive())).map(|(path, _)| path.clone()).collect()
    }

    /// How many launches were refused, in any folder, while the doubled launches were blocked.
    pub fn blocked_launches(&self) -> usize {
        self.0.blocked_launches.load(Ordering::SeqCst)
    }

    /// How many hosts were launched in `state_dir`.
    pub fn launches(&self, state_dir: &Path) -> usize {
        self.0.folders().get(state_dir).map_or(0, |folder| folder.launches)
    }

    /// How many connections the hosts of `state_dir` took.
    pub fn connections(&self, state_dir: &Path) -> usize {
        self.0.folders().get(state_dir).map_or(0, |folder| folder.connections)
    }

    /// What was asked of the hosts of `state_dir` to make them stop, in order.
    pub fn stops(&self, state_dir: &Path) -> Vec<Stop> {
        self.0.folders().get(state_dir).map_or_else(Vec::new, |folder| folder.stops.clone())
    }

    /// A SIGTERM from outside the daemon reaches the host whose process goes by `process`: the host
    /// stops as it does when asked to, though nothing of the daemon asked it, so no stop is
    /// recorded. A frozen host takes no signal until it thaws.
    pub fn terminate_process(&self, process: u32) {
        let host = self.0.folders().values().filter_map(|folder| folder.host.clone()).find(|host| host.process == process);
        if let Some(host) = host.filter(|host| host.alive() && !host.life().frozen && host.first_stop()) {
            self.0.serve().stop(&Served(host), Stop::Request);
        }
    }

    /// How the host whose process goes by `process` ended, once it did: what the runtime that
    /// launched it reads when it reaps it.
    pub fn exit_of_process(&self, process: u32) -> Option<ExitStatus> {
        self.0.folders().values().filter_map(|folder| folder.host.as_ref()).find(|host| host.process == process).and_then(|host| host.exit())
    }

    /// The native agent the host whose process goes by `process` runs, while it runs.
    pub fn native_of_process(&self, process: u32) -> Option<Member> {
        let host = self.0.folders().values().filter_map(|folder| folder.host.clone()).find(|host| host.process == process)?;
        host.native_runs().then(|| host.native())
    }

    /// What the daemon asked of the host whose process goes by `process` to make it stop, in order.
    pub fn stops_of_process(&self, process: u32) -> Vec<Stop> {
        self.0.folders().values().find(|folder| folder.host.as_ref().is_some_and(|host| host.process == process)).map_or_else(Vec::new, |folder| folder.stops.clone())
    }

    /// The command lines asked to run, in order.
    pub fn probed(&self) -> Vec<Probed> {
        self.0.probed.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// Whether `process`, a descendant of a host, still runs.
    pub fn descendant_runs(&self, process: &Member) -> bool {
        self.0.descendants.runs(process)
    }

    /// `process`, a descendant of a host, ends by itself with `status`.
    pub fn end_descendant(&self, process: &Member, status: ExitStatus) {
        let descendants = &self.0.descendants;
        let mut processes = descendants.processes();
        let ends: BTreeSet<u32> = Descendants::live(&processes, process).into_iter().collect();
        descendants.end(&mut processes, &ends, status);
    }
}

impl AgentHost for InProcessHosts {
    fn launch(&self, launch: HostLaunch<'_>, build: &mut dyn FnMut(&LaunchIdentity) -> io::Result<Vec<u8>>) -> io::Result<Box<dyn LaunchedHost>> {
        private_directory(launch.state_dir)?;
        if self.0.launches_to_block.fetch_update(Ordering::SeqCst, Ordering::SeqCst, |left| left.checked_sub(1)).is_ok() {
            self.0.blocked_launches.fetch_add(1, Ordering::SeqCst);
            return Err(refused("the doubled launches are blocked"));
        }
        let retained = self.0.host(launch.state_dir);
        {
            let mut folders = self.0.folders();
            let folder = folders.entry(launch.state_dir.to_path_buf()).or_default();
            let held = folder.launching || retained.as_ref().is_some_and(|host| { let life = host.life(); life.exit.is_none() || life.claimed });
            if held {
                return Err(io::Error::other("the doubled host's folder is held"));
            }
            if retained.is_some() {
                return Err(refused("retained host bootstrap requires reconciliation"));
            }
            folder.launching = true;
        }
        let identity = LaunchIdentity::new(HostFolder::at(launch.state_dir.to_path_buf()), launch.artifact);
        let refuses = self.0.startup_data.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let built = build(&identity).and_then(|bootstrap| match refuses {
            Some((refusal, which)) if which(bootstrap.as_slice()) => Err(refusal.error()),
            _ => retain(identity.folder(), bootstrap),
        });
        let mut folders = self.0.folders();
        let folder = folders.entry(launch.state_dir.to_path_buf()).or_default();
        folder.launching = false;
        let bootstrap = built?;
        let host = Arc::new(Host {
            process: NEXT_PROCESS.fetch_add(1, Ordering::Relaxed),
            folder: HostFolder::at(launch.state_dir.to_path_buf()),
            bootstrap,
            life: Mutex::default(),
            ended: Condvar::new(),
            descendants: self.0.descendants.clone(),
        });
        host.life().mute = self.0.next_mute.swap(false, Ordering::SeqCst);
        folder.host = Some(host.clone());
        folder.launches += 1;
        Ok(Box::new(Launched { shared: self.0.clone(), identity, host }))
    }

    fn adopt(&self, state_dir: &Path, inspect: &mut dyn FnMut(&HostFolder, &[u8]) -> io::Result<()>) -> io::Result<Box<dyn AdoptedEndpoint>> {
        private_directory(state_dir)?;
        let host = self.0.host(state_dir).ok_or(io::ErrorKind::NotFound)?;
        let folder = HostFolder::at(state_dir.to_path_buf());
        inspect(&folder, &host.bootstrap)?;
        Ok(Box::new(Adopted { shared: self.0.clone(), folder, host, reached: Arc::default() }))
    }

    fn claim(&self, state_dir: &Path) -> io::Result<Retained> {
        match std::fs::symlink_metadata(state_dir) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Retained::Absent),
            Err(error) => return Err(error),
            Ok(_) => private_directory(state_dir)?,
        }
        let Some(host) = self.0.host(state_dir) else { return Ok(Retained::Absent) };
        let mut life = host.life();
        if life.exit.is_none() || life.claimed {
            return Ok(Retained::Held);
        }
        life.claimed = true;
        drop(life);
        Ok(Retained::Ended(EndedHost::new(state_dir.to_path_buf(), host.bootstrap.clone(), Box::new(Claim(host)))))
    }

    fn end_holders(&self, state_dir: &Path) -> io::Result<Retained> {
        private_directory(state_dir)?;
        let host = self.0.host(state_dir).ok_or(io::ErrorKind::NotFound)?;
        self.0.ask(&host, Stop::Request);
        host.wait();
        match self.claim(state_dir)? {
            Retained::Held if host.life().haunts => Ok(Retained::Held),
            Retained::Held if host.life().claimed => Err(alondra_engine_ports::agent_host::HeldByAlondra(state_dir.to_path_buf()).error()),
            Retained::Held => Err(io::Error::other(format!("the host lock of {} is still held after its holder ended", state_dir.display()))),
            claimed => Ok(claimed),
        }
    }

    fn run(&self, run: ProbeRun) -> io::Result<ProbeOutput> {
        self.0.probed.lock().unwrap_or_else(PoisonError::into_inner).push(Probed {
            program: run.command.get_program().to_owned(),
            arguments: run.command.get_args().map(ToOwned::to_owned).collect(),
            input: run.input.clone(),
        });
        let probe = self.0.probe.lock().unwrap_or_else(PoisonError::into_inner).clone();
        match probe {
            Some(probe) => probe(&run),
            None => Err(io::Error::new(io::ErrorKind::Unsupported, "the test set no answer for a provider's command line")),
        }
    }
}

/// Writes the bootstrap where a host keeps it, so the folder holds what the real one's holds when
/// it is read or retired.
fn retain(folder: &HostFolder, bootstrap: Vec<u8>) -> io::Result<Vec<u8>> {
    if bootstrap.is_empty() {
        return Err(LaunchRefusal::StartupDataEmpty.error());
    }
    if bootstrap.len() > HOST_STARTUP_DATA_LIMIT {
        return Err(LaunchRefusal::StartupDataTooLarge.error());
    }
    let mut file = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(folder.ownership_path())?;
    io::Write::write_all(&mut file, &bootstrap)?;
    Ok(bootstrap)
}

/// The claim of an ended host's folder, released when the claim is retired or dropped.
struct Claim(Arc<Host>);
impl Drop for Claim {
    fn drop(&mut self) {
        self.0.life().claimed = false;
    }
}

struct Launched {
    shared: Arc<Shared>,
    identity: LaunchIdentity,
    host: Arc<Host>,
}
impl LaunchedHost for Launched {
    fn identity(&self) -> &LaunchIdentity {
        &self.identity
    }
    fn wait_for_socket(&mut self, deadline: Instant) -> io::Result<UnixStream> {
        self.shared.connect(&self.host, deadline, io::ErrorKind::ConnectionAborted)
    }
    fn observed_exit(&mut self) -> io::Result<Option<ExitStatus>> {
        Ok(self.host.exit())
    }
    fn process_id(&self) -> u32 {
        self.host.process
    }
    fn stopper(&self) -> HostStop {
        HostStop::new(Arc::new(Stopper { shared: self.shared.clone(), bound: Bound::Launched(self.host.clone()) }))
    }
    fn diagnostic_tail(&self) -> Vec<DiagnosticCode> {
        Vec::new()
    }
    fn error_tail(&self) -> Vec<u8> {
        self.host.life().errors.clone()
    }
    fn wait(&mut self) -> io::Result<ExitStatus> {
        Ok(self.host.wait())
    }
}

struct Adopted {
    shared: Arc<Shared>,
    folder: HostFolder,
    host: Arc<Host>,
    reached: Arc<Mutex<Option<Arc<Host>>>>,
}
impl Adopted {
    fn reached(&self) -> Option<Arc<Host>> {
        self.reached.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }
}
impl AdoptedEndpoint for Adopted {
    fn identity(&self) -> &HostFolder {
        &self.folder
    }
    fn connect(&self, deadline: Instant) -> io::Result<UnixStream> {
        match self.shared.host(self.folder.state_dir()) {
            None => return Err(io::ErrorKind::NotFound.into()),
            Some(current) if !Arc::ptr_eq(&current, &self.host) => return Err(refused("another host took the folder")),
            Some(_) => {}
        }
        let stream = self.shared.connect(&self.host, deadline, io::ErrorKind::ConnectionRefused)?;
        *self.reached.lock().unwrap_or_else(PoisonError::into_inner) = Some(self.host.clone());
        Ok(stream)
    }
    fn stopper(&self) -> HostStop {
        HostStop::new(Arc::new(Stopper { shared: self.shared.clone(), bound: Bound::Adopted(self.reached.clone()) }))
    }
    fn stop_with_anchor(&mut self, _: Option<Member>, force: bool) -> io::Result<()> {
        if !force {
            return self.stop();
        }
        let Some(host) = self.reached() else { return Ok(()) };
        self.shared.ask(&host, Stop::Request);
        if !host.ended_within(FORCED_STOP_GRACE) {
            self.shared.ask(&host, Stop::Kill);
        }
        Ok(())
    }
    fn stop(&mut self) -> io::Result<()> {
        let Some(host) = self.reached() else { return Ok(()) };
        self.shared.ask(&host, Stop::Request);
        host.wait();
        Ok(())
    }
}

/// A launched host is bound from its launch; an adopted one once its endpoint was reached, as the
/// real one learns its process there.
enum Bound {
    Launched(Arc<Host>),
    Adopted(Arc<Mutex<Option<Arc<Host>>>>),
}
struct Stopper {
    shared: Arc<Shared>,
    bound: Bound,
}
impl Stopper {
    fn host(&self) -> Option<Arc<Host>> {
        match &self.bound {
            Bound::Launched(host) => Some(host.clone()),
            Bound::Adopted(reached) => reached.lock().unwrap_or_else(PoisonError::into_inner).clone(),
        }
    }
    fn running(&self) -> Option<Arc<Host>> {
        self.host().filter(|host| host.alive() && !host.life().haunts)
    }
    fn ask(&self, stop: Stop) {
        if let Some(host) = self.running() {
            self.shared.ask(&host, stop);
        }
    }
}
impl StopHandle for Stopper {
    fn process(&self) -> io::Result<Option<Member>> {
        Ok(self.running().map(|host| host.member()))
    }
    fn kill(&self) -> io::Result<()> {
        self.ask(Stop::Kill);
        Ok(())
    }
    fn request(&self) -> io::Result<()> {
        self.ask(Stop::Request);
        Ok(())
    }
    fn request_graceful_stop(&self, timeout: Duration) -> io::Result<bool> {
        let Some(host) = self.running() else { return Ok(true) };
        self.shared.ask(&host, Stop::Request);
        Ok(host.ended_within(timeout))
    }
    fn request_after_interrupt(&self) -> io::Result<()> {
        self.ask(Stop::AfterInterrupt);
        Ok(())
    }
    /// A launched host names its group until it ended; an adopted one keeps naming the process it
    /// reached, as the real one does.
    fn process_group(&self) -> Option<i32> {
        match &self.bound {
            Bound::Launched(_) => self.running().map(|host| host.group()),
            Bound::Adopted(_) => self.host().map(|host| host.group()),
        }
    }
    fn gone(&self) -> io::Result<bool> {
        Ok(self.host().is_some_and(|host| !host.alive() || host.life().haunts))
    }
    fn tree(&self) -> io::Result<Vec<Member>> {
        Ok(self.running().map_or_else(Vec::new, |host| self.shared.descendants.tree(host.process)))
    }
    fn end_tree(&self, tree: &[Member], _: Duration) -> io::Result<()> {
        self.shared.descendants.end_tree(tree);
        Ok(())
    }
    fn commands(&self) -> io::Result<Vec<String>> {
        Ok(self.running().map_or_else(Vec::new, |host| self.shared.descendants.commands(host.process)))
    }
    fn native(&self) -> io::Result<Option<Member>> {
        Ok(self.running().filter(|host| host.native_runs()).map(|host| host.native()))
    }
    fn alive(&self, member: &Member) -> io::Result<bool> {
        Ok(self.host().is_some_and(|host| host.native() == *member && host.native_runs()))
    }
    fn footprint(&self) -> io::Result<Option<u64>> {
        Ok(self.process_group().and(self.host()).map(|host| { let life = host.life(); if life.exit.is_none() { life.footprint } else { 0 } }))
    }
}

fn refused(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, message)
}

/// The folder a host runs in is a private directory named by its real path, as the real hosts ask.
fn private_directory(path: &Path) -> io::Result<()> {
    let metadata = std::fs::symlink_metadata(path)?;
    if !metadata.is_dir() || metadata.mode() & 0o777 != 0o700 || path.canonicalize()? != path {
        return Err(refused("private canonical host directory refused"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contract::HostFixture;
    use crate::test_support::Directory;
    use alondra_engine_ports::agent_host::VerifiedArtifact;
    use std::io::{BufRead as _, BufReader, Write as _};

    const EMPTY_SHA256: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

    /// A host that answers its process id and ends by itself when told to.
    struct Answering;
    impl Serve for Answering {
        fn connect(&self, host: &Served, mut stream: UnixStream) {
            let host = host.clone();
            std::thread::spawn(move || {
                let mut asked = String::new();
                if BufReader::new(stream.try_clone().unwrap()).read_line(&mut asked).is_err() {
                    return;
                }
                match asked.trim() {
                    "identity" => writeln!(stream, "{}", host.process_id()).unwrap(),
                    "exit" => host.end(ExitStatus::from_raw(0)),
                    _ => {}
                }
            });
        }
    }

    struct Fixture(Directory);
    impl Fixture {
        fn new() -> Self {
            let directory = Directory::new();
            std::fs::create_dir_all(&directory).unwrap();
            std::fs::write(directory.join("host"), b"").unwrap();
            Self(directory)
        }
    }
    impl HostFixture for Fixture {
        fn artifact(&self) -> VerifiedArtifact {
            let host = self.0.join("host");
            VerifiedArtifact::verify(&host, &host, EMPTY_SHA256, EMPTY_SHA256).unwrap()
        }
        fn environment(&self, _: &Path) -> BTreeMap<String, String> {
            BTreeMap::new()
        }
        fn process_id(&self, mut stream: UnixStream) -> u32 {
            stream.write_all(b"identity\n").unwrap();
            let mut answer = String::new();
            BufReader::new(stream).read_line(&mut answer).unwrap();
            answer.trim().parse().expect("the host answers its process id")
        }
        fn exit(&self, mut stream: UnixStream) {
            stream.write_all(b"exit\n").unwrap();
        }
    }

    fn private(directory: &Directory) -> PathBuf {
        use std::os::unix::fs::DirBuilderExt as _;
        let state = directory.join("state");
        std::fs::DirBuilder::new().mode(0o700).create(&state).unwrap();
        state
    }

    fn launch(hosts: &dyn AgentHost, fixture: &Fixture, state: &Path) -> Box<dyn LaunchedHost> {
        let launch = HostLaunch { artifact: fixture.artifact(), state_dir: state, environment: &BTreeMap::new(), confinement: None };
        hosts.launch(launch, &mut |_| Ok(b"bootstrap".to_vec())).unwrap()
    }

    #[test]
    fn the_doubled_hosts_keep_the_contract_the_real_hosts_keep() {
        let hosts = InProcessHosts::default();
        hosts.set_serve(Answering);
        crate::contract::agent_host(&hosts, &Fixture::new());
        assert_eq!(hosts.live(), Vec::<PathBuf>::new(), "the contract leaves no host running");
    }

    #[test]
    fn a_doubled_host_never_has_the_number_of_a_process() {
        let fixture = Fixture::new();
        let state = private(&fixture.0);
        let hosts = InProcessHosts::default();
        let host = launch(&hosts, &fixture, &state);
        assert!(host.process_id() >= FIRST_PROCESS && i32::try_from(host.process_id()).is_ok());
        assert_eq!(alondra_process_group::process(host.process_id() as i32).unwrap(), None, "no process has it");
        assert_eq!(host.diagnostic_tail(), vec![]);
    }

    #[test]
    fn a_test_reads_what_ran_in_a_folder_and_what_was_asked_of_it() {
        let fixture = Fixture::new();
        let state = private(&fixture.0);
        let hosts = InProcessHosts::default();
        let mut host = launch(&hosts, &fixture, &state);
        assert_eq!(hosts.live(), std::slice::from_ref(&state));
        assert_eq!(hosts.served(&state).unwrap().bootstrap(), b"bootstrap");
        let mut stream = host.wait_for_socket(Instant::now() + Duration::from_secs(10)).unwrap();
        stream.set_nonblocking(true).unwrap();
        assert_eq!(io::Read::read(&mut stream, &mut [0]).unwrap_err().kind(), io::ErrorKind::WouldBlock, "a host nobody plays keeps its connection open and says nothing");
        hosts.set_footprint(&state, 4096);
        let stop = host.stopper();
        assert_eq!(stop.footprint().unwrap(), Some(4096));
        stop.request_after_interrupt().unwrap();
        assert_eq!(host.wait().unwrap().signal(), Some(libc::SIGINT));
        assert_eq!(io::Read::read(&mut stream, &mut [0]).unwrap(), 0, "the connections of a host close when it ends");
        stop.kill().unwrap();
        assert_eq!((hosts.launches(&state), hosts.connections(&state), hosts.stops(&state)), (1, 1, vec![Stop::AfterInterrupt]));
        assert_eq!(hosts.live(), Vec::<PathBuf>::new());
        assert!(hosts.served(&state).is_none());
    }

    #[test]
    fn a_host_a_test_keeps_running_is_stopped_only_by_a_kill() {
        struct Stubborn;
        impl Serve for Stubborn {
            fn connect(&self, host: &Served, stream: UnixStream) {
                host.hold(stream);
            }
            fn stop(&self, _: &Served, _: Stop) {}
        }
        let fixture = Fixture::new();
        let state = private(&fixture.0);
        let hosts = InProcessHosts::default();
        hosts.set_serve(Stubborn);
        let mut host = launch(&hosts, &fixture, &state);
        let stop = host.stopper();
        assert!(!stop.request_graceful_stop(Duration::ZERO).unwrap(), "a host that goes on has not stopped");
        assert_eq!(host.observed_exit().unwrap(), None);
        stop.kill().unwrap();
        assert_eq!(host.wait().unwrap().signal(), Some(libc::SIGKILL));
        assert_eq!(hosts.stops(&state), [Stop::Request, Stop::Kill]);
    }

    #[test]
    fn what_a_host_left_running_dies_with_its_group_unless_it_has_a_session_of_its_own() {
        let fixture = Fixture::new();
        let state = private(&fixture.0);
        let hosts = InProcessHosts::default();
        let mut host = launch(&hosts, &fixture, &state);
        let served = hosts.served(&state).unwrap();
        let command = served.start_descendant(None, false);
        let released = served.start_descendant(None, false);
        let shell = served.start_descendant(None, true);
        let child = served.start_descendant(Some(&shell), false);
        assert!(u32::try_from(command.pid).unwrap() >= FIRST_PROCESS && alondra_process_group::process(command.pid).unwrap().is_none(), "no process has its number");
        hosts.end_descendant(&released, ExitStatus::from_raw(0));
        assert_eq!(served.wait_descendant(&released), Some(ExitStatus::from_raw(0)), "it ended by itself");
        let stop = host.stopper();
        let tree = stop.tree().unwrap();
        assert_eq!(tree, [command, shell, child], "what runs under the host, whatever its group");
        stop.request().unwrap();
        assert_eq!(host.wait().unwrap().signal(), Some(libc::SIGTERM));
        assert!(!hosts.descendant_runs(&command), "the host's group is swept as it ends");
        assert_eq!(served.wait_descendant(&command).and_then(|status| status.signal()), Some(libc::SIGKILL));
        assert!(hosts.descendant_runs(&shell) && hosts.descendant_runs(&child), "a session of its own outlives the host");
        assert_eq!(stop.tree().unwrap(), vec![], "nothing is under a host that ended");
        stop.end_tree(&tree, Duration::ZERO).unwrap();
        assert!(!hosts.descendant_runs(&shell) && !hosts.descendant_runs(&child), "ending what the host left ends it all");
        assert_eq!(served.wait_descendant(&child).and_then(|status| status.signal()), Some(libc::SIGTERM));
    }

    #[test]
    fn a_frozen_host_answers_no_stop_request_at_once_and_only_a_kill_ends_it() {
        let fixture = Fixture::new();
        let state = private(&fixture.0);
        let hosts = InProcessHosts::default();
        let host = launch(&hosts, &fixture, &state);
        hosts.served(&state).unwrap().freeze();
        let stop = host.stopper();
        let asked = Instant::now();
        assert!(!stop.request_graceful_stop(Duration::from_secs(60)).unwrap(), "a frozen host does not stop on a request");
        assert!(asked.elapsed() < Duration::from_secs(1), "nothing waits for a host that cannot answer");
        stop.kill().unwrap();
        assert_eq!(hosts.live(), Vec::<PathBuf>::new(), "a kill ends it");
    }

    #[test]
    fn a_host_takes_the_first_stop_and_ignores_the_ones_that_follow() {
        #[derive(Clone, Default)]
        struct Heard(Arc<Mutex<Vec<Stop>>>);
        impl Serve for Heard {
            fn connect(&self, host: &Served, stream: UnixStream) {
                host.hold(stream);
            }
            fn stop(&self, _: &Served, stop: Stop) {
                self.0.lock().unwrap().push(stop);
            }
        }
        let fixture = Fixture::new();
        let state = private(&fixture.0);
        let heard = Heard::default();
        let hosts = InProcessHosts::default();
        hosts.set_serve(heard.clone());
        let host = launch(&hosts, &fixture, &state);
        let stop = host.stopper();
        stop.request_after_interrupt().unwrap();
        stop.request_after_interrupt().unwrap();
        stop.request().unwrap();
        assert_eq!(*heard.0.lock().unwrap(), [Stop::AfterInterrupt]);
        assert_eq!(hosts.stops(&state), [Stop::AfterInterrupt, Stop::AfterInterrupt, Stop::Request], "every stop asked is recorded");
        stop.kill().unwrap();
        assert_eq!(hosts.live(), Vec::<PathBuf>::new());
    }

    #[test]
    fn a_stranded_host_lives_on_and_no_owner_reaches_it() {
        let fixture = Fixture::new();
        let state = private(&fixture.0);
        let hosts = InProcessHosts::default();
        let host = launch(&hosts, &fixture, &state);
        hosts.strand(&state);
        let adopted = hosts.adopt(&state, &mut |_, _| Ok(())).unwrap();
        assert_eq!(adopted.connect(Instant::now() + Duration::from_secs(10)).unwrap_err().kind(), io::ErrorKind::NotFound, "its socket is gone");
        assert!(matches!(hosts.claim(&state).unwrap(), Retained::Held), "it still holds its folder");
        host.stopper().kill().unwrap();
        assert_eq!(hosts.live(), Vec::<PathBuf>::new());
    }

    #[test]
    fn the_hosts_of_one_runtime_are_there_for_the_next() {
        let fixture = Fixture::new();
        let state = private(&fixture.0);
        let before = Registry::default();
        let hosts = wire(&before);
        let host = launch(&*alondra_engine_ports::agent_host::of(&before).unwrap(), &fixture, &state);
        let process = host.process_id();
        drop((host, before));
        let after = Registry::default();
        hosts.provide(&after);
        assert!(Arc::ptr_eq(&of(&after), &hosts));
        let port = alondra_engine_ports::agent_host::of(&after).unwrap();
        assert!(matches!(port.claim(&state).unwrap(), Retained::Held));
        let adopted = port.adopt(&state, &mut |_, bootstrap| { assert_eq!(bootstrap, b"bootstrap"); Ok(()) }).unwrap();
        drop(adopted.connect(Instant::now() + Duration::from_secs(10)).unwrap());
        assert_eq!(adopted.stopper().process_group(), Some(process as i32));
    }

    #[test]
    fn a_providers_command_line_is_answered_by_the_test_and_never_run() {
        let hosts = InProcessHosts::default();
        let run = || {
            let mut command = alondra_foundation::outside::Command::new("/usr/bin/false");
            command.arg("--version");
            ProbeRun { command, input: b"in".to_vec(), timeout: None }
        };
        assert_eq!(hosts.run(run()).unwrap_err().kind(), io::ErrorKind::Unsupported);
        hosts.set_probe(|run| Ok(ProbeOutput { success: true, stdout: run.input.clone(), stderr: vec![] }));
        assert_eq!(hosts.run(run()).unwrap(), ProbeOutput { success: true, stdout: b"in".to_vec(), stderr: vec![] });
        let asked = Probed { program: "/usr/bin/false".into(), arguments: vec!["--version".into()], input: b"in".to_vec() };
        assert_eq!(hosts.probed(), [asked.clone(), asked]);
    }
}
