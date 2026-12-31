// implements: session-recovery/refused-launch
// implements: task-close/session-change
use alondra_foundation::HOST_STARTUP_DATA_LIMIT;
use alondra_engine_ports::agent_host::{AdoptedEndpoint, AgentHost, HostLaunch, LaunchedHost, StopHandle};
pub use alondra_engine_ports::agent_host::{DiagnosticCode, EndedHost, HostFolder, HostStop, LaunchIdentity, LaunchRefusal, ProbeOutput, ProbeRun, Retained, VerifiedArtifact};
use alondra_store::OwnerGrant;
use std::collections::{BTreeMap, VecDeque};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::os::fd::AsFd;
use std::os::unix::fs::{FileTypeExt, MetadataExt, OpenOptionsExt};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::os::unix::process::ExitStatusExt;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::{Arc, Mutex, mpsc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

const HINT: &[u8] = b"Alondra host: socket listening";
const LINE_LIMIT: usize = 4096;
const TAIL_LIMIT: usize = 16_384;
const ERROR_TAIL_LIMIT: usize = 4096;
const CONNECT_LIMIT: usize = 8;
/// How often, in real time, a host that is opening its socket has its exit and the daemon's clock
/// looked at. Its socket, its exit or the end of its output ends the wait; the I/O timeout is only
/// the net under a host that hangs, and it runs on the daemon's clock, which a virtual clock holds
/// while the daemon works, so a slow Mac never runs it out in a test.
const LOOK_AT_THE_CLOCK_EVERY: Duration = Duration::from_millis(100);
const SWEEP_ROUNDS: usize = 16;

/// Everything that starts a host process, handed to a [`HostLauncher`] once the lock file and the
/// bootstrap are ready; `stdin` is the bootstrap file the host reads.
pub struct HostSpawn<'a> {
    pub executable: &'a Path,
    pub artifact: &'a Path,
    pub state_dir: &'a Path,
    pub environment: &'a BTreeMap<String, String>,
    pub confinement: Option<&'a Path>,
    pub stdin: File,
}

/// The one place a host process comes into existence: production starts the real host, a
/// scenario starts a stand-in that speaks the same protocol.
pub trait HostLauncher: Send + Sync + 'static {
    fn spawn(&self, spawn: HostSpawn<'_>) -> io::Result<Child>;

    /// Runs the provider's own command line, or its host in a probe mode, to its end: what the
    /// checks of an account's sign-in, usage and models read. It goes through the same edge as the
    /// hosts, so a scenario answers it from the world it plays.
    fn run(&self, run: ProbeRun) -> io::Result<ProbeOutput> {
        run_to_end(run)
    }
}

/// Starts the command in a process group of its own and keeps what it prints. Past its timeout
/// the group is killed together, with whatever it started, and the run ends as `TimedOut`.
pub fn run_to_end(mut run: ProbeRun) -> io::Result<ProbeOutput> {
    let mut child = run.command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).process_group(0).spawn()?;
    let mut stdin = child.stdin.take().ok_or_else(|| io::Error::other("piped stdin"))?;
    let input = std::mem::take(&mut run.input);
    let writer = thread::spawn(move || stdin.write_all(&input));
    let (mut stdout, mut stderr) = (child.stdout.take().ok_or_else(|| io::Error::other("piped stdout"))?, child.stderr.take().ok_or_else(|| io::Error::other("piped stderr"))?);
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let read = stdout.read_to_end(&mut out).and_then(|_| stderr.read_to_end(&mut err));
        let _ = sender.send(read.map(|_| (out, err)));
    });
    let read = match run.timeout {
        Some(timeout) => match receiver.recv_timeout(timeout) {
            Ok(read) => read,
            Err(_) => {
                let _ = rustix::process::kill_process_group(rustix::process::Pid::from_child(&child), rustix::process::Signal::KILL);
                let _ = child.wait();
                return Err(io::Error::new(io::ErrorKind::TimedOut, format!("no answer within {} s", timeout.as_secs())));
            }
        },
        None => receiver.recv().map_err(|_| io::Error::other("the reader of the output ended"))?,
    };
    let status = child.wait()?;
    let _ = writer.join();
    let (stdout, stderr) = read?;
    Ok(ProbeOutput { success: status.success(), stdout, stderr })
}

/// Starts the host executable as a child in its own process group, under Seatbelt when asked.
pub struct ProcessLauncher;
impl HostLauncher for ProcessLauncher {
    fn spawn(&self, spawn: HostSpawn<'_>) -> io::Result<Child> {
        let mut command = match spawn.confinement {
            Some(profile) => {
                let mut command = Command::new("/usr/bin/sandbox-exec");
                command.arg("-f").arg(profile).arg(spawn.executable);
                command
            }
            None => Command::new(spawn.executable),
        };
        command
            .arg(spawn.artifact)
            .current_dir(spawn.state_dir)
            .env_clear()
            .envs(spawn.environment)
            .stdin(Stdio::from(spawn.stdin))
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .process_group(0);
        command.spawn()
    }
}

/// The launcher a configuration carries; the real one unless a scenario swaps it.
#[derive(Clone)]
pub struct Launcher(Arc<dyn HostLauncher>);
impl Launcher {
    pub fn new(launcher: impl HostLauncher) -> Self {
        Self(Arc::new(launcher))
    }
    pub fn get(&self) -> &dyn HostLauncher {
        &*self.0
    }
}
impl Default for Launcher {
    fn default() -> Self {
        Self::new(ProcessLauncher)
    }
}
impl std::fmt::Debug for Launcher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Launcher")
    }
}

#[derive(Clone, Copy)]
enum Wake {
    Hint,
    Closed,
}
struct DiagnosticDrain {
    cancel: UnixStream,
    thread: Option<JoinHandle<()>>,
}
impl DiagnosticDrain {
    fn stop(&mut self) -> bool {
        let _ = self.cancel.shutdown(std::net::Shutdown::Both);
        self.thread
            .take()
            .is_some_and(|thread| thread.join().is_err())
    }
}
impl Drop for DiagnosticDrain {
    fn drop(&mut self) {
        self.stop();
    }
}
/// No query or native mission is authorized by this handle. The private adapter must
/// authenticate the endpoint and consume active dispatch authority before requesting work.
/// `O` is the authority that owns the host: the store's `OwnerGrant` for a task, or another
/// owner its own authority issued and nothing else can make.
pub struct OwnedHost<O = OwnerGrant> {
    owner: O,
    identity: LaunchIdentity,
    child: Arc<Mutex<HostChild>>,
    pid: rustix::process::Pid,
    exit_status: Arc<Mutex<Option<ExitStatus>>>,
    leader: Arc<Mutex<Option<rustix::process::Pid>>>,
    wake: mpsc::Receiver<Wake>,
    tail: Arc<Mutex<VecDeque<DiagnosticCode>>>,
    errors: Arc<Mutex<VecDeque<u8>>>,
    drains: Vec<DiagnosticDrain>,
    lock_identity: (u64, u64),
}
struct HostChild {
    child: Child,
    reaped: Option<ExitStatus>,
    reap_failure: Option<io::Error>,
}
impl<O> OwnedHost<O> {
    /// The builder belongs to the concrete private adapter and validates its bootstrap
    /// semantics against this issued grant and verified manifest. It must perform no I/O.
    pub fn launch(
        owner: O,
        artifact: VerifiedArtifact,
        state_dir: &Path,
        environment: &BTreeMap<String, String>,
        build: impl FnOnce(&O, &LaunchIdentity) -> io::Result<Vec<u8>>,
    ) -> io::Result<Self> {
        Self::launch_confined(owner, artifact, state_dir, environment, None, build)
    }
    /// `launch`, with the whole host process, and every process it starts, under the Seatbelt
    /// profile `confinement` when one is given. `sandbox-exec` execs the host in place, so the
    /// child is still the host itself.
    pub fn launch_confined(
        owner: O,
        artifact: VerifiedArtifact,
        state_dir: &Path,
        environment: &BTreeMap<String, String>,
        confinement: Option<&Path>,
        build: impl FnOnce(&O, &LaunchIdentity) -> io::Result<Vec<u8>>,
    ) -> io::Result<Self> {
        Self::launch_through(&ProcessLauncher, owner, artifact, state_dir, environment, confinement, build)
    }
    /// `launch_confined`, with `launcher` starting the process.
    pub fn launch_through(
        launcher: &dyn HostLauncher,
        owner: O,
        artifact: VerifiedArtifact,
        state_dir: &Path,
        environment: &BTreeMap<String, String>,
        confinement: Option<&Path>,
        build: impl FnOnce(&O, &LaunchIdentity) -> io::Result<Vec<u8>>,
    ) -> io::Result<Self> {
        private_directory(state_dir)?;
        let state_dir = state_dir.canonicalize()?;
        let identity = LaunchIdentity::new(HostFolder::at(state_dir), artifact);
        use std::os::unix::ffi::OsStrExt;
        if identity.socket_path().as_os_str().as_bytes().len() > 103 {
            return Err(refused("owned Unix endpoint path is too long"));
        }
        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
            .open(identity.ownership_path())?;
        let metadata = file.metadata()?;
        if !metadata.is_file()
            || metadata.nlink() != 1
            || metadata.uid() != rustix::process::geteuid().as_raw()
            || metadata.mode() & 0o777 != 0o600
        {
            return Err(refused("private lock file refused"));
        }
        file.try_lock()
            .map_err(|error| io::Error::other(format!("owned host lock unavailable: {error}")))?;
        let metadata = file.metadata()?;
        let named = fs::symlink_metadata(identity.ownership_path())?;
        if named.is_symlink() || (named.dev(), named.ino()) != (metadata.dev(), metadata.ino()) {
            return Err(refused("owned lock inode changed before handoff"));
        }
        if metadata.len() != 0 {
            return Err(refused("retained host bootstrap requires reconciliation"));
        }
        let rollback = file.try_clone()?;
        let prepared = (|| -> io::Result<Self> {
            let bootstrap = build(&owner, &identity)?;
            if let Some(refusal) = startup_data_refusal(&bootstrap) {
                return Err(refusal.error());
            }
            file.set_len(0)?;
            file.seek(SeekFrom::Start(0))?;
            file.write_all(&bootstrap)?;
            file.sync_all()?;
            file.seek(SeekFrom::Start(0))?;
            identity.artifact().revalidate()?;
            let lock_identity = (metadata.dev(), metadata.ino());
            let (sender, wake) = mpsc::sync_channel(CONNECT_LIMIT);
            let tail = Arc::new(Mutex::new(VecDeque::with_capacity(TAIL_LIMIT)));
            let errors = Arc::new(Mutex::new(VecDeque::with_capacity(ERROR_TAIL_LIMIT)));
            let (stdout_sender, stdout_drain) = prepare_drain(Some(sender), tail.clone(), None)?;
            let (stderr_sender, stderr_drain) = match prepare_drain(None, tail.clone(), Some(errors.clone())) {
                Ok(value) => value,
                Err(error) => {
                    drop(stdout_sender);
                    drop(stdout_drain);
                    return Err(error);
                }
            };
            let leader = Arc::new(Mutex::new(None));
            let exit_status = Arc::new(Mutex::new(None));
            let reap_sender = match prepare_reaper(leader.clone(), exit_status.clone(), tail.clone()) {
                Ok(sender) => sender,
                Err(error) => {
                    drop(stdout_sender);
                    drop(stderr_sender);
                    drop(stdout_drain);
                    drop(stderr_drain);
                    return Err(error);
                }
            };
            let spawned = launcher.spawn(HostSpawn {
                executable: identity.artifact().executable(),
                artifact: identity.artifact().artifact(),
                state_dir: identity.state_dir(),
                environment,
                confinement,
                stdin: file,
            });
            let mut child = match spawned {
                Ok(child) => child,
                Err(error) => {
                    drop(stdout_sender);
                    drop(stderr_sender);
                    drop(stdout_drain);
                    drop(stderr_drain);
                    return Err(error);
                }
            };
            // All fallible monitor-thread creation finished before spawn. Command's source
            // descriptor dropped without unlock; the child retains the inherited lock.
            let stdout = child.stdout.take().expect("piped child stdout");
            let stderr = child.stderr.take().expect("piped child stderr");
            stdout_sender
                .send(Box::new(stdout))
                .expect("prepared stdout reader");
            stderr_sender
                .send(Box::new(stderr))
                .expect("prepared stderr reader");
            let drains = vec![stdout_drain, stderr_drain];
            let pid = rustix::process::Pid::from_child(&child);
            *leader.lock().expect("owned host leader poisoned") = Some(pid);
            let child = Arc::new(Mutex::new(HostChild { child, reaped: None, reap_failure: None }));
            reap_sender.send(child.clone()).expect("prepared host reaper");
            Ok(Self {
                owner,
                identity,
                child,
                pid,
                exit_status,
                leader,
                wake,
                tail,
                errors,
                drains,
                lock_identity,
            })
        })();
        if prepared.is_err() {
            rollback
                .set_len(0)
                .and_then(|_| rollback.sync_all())
                .map_err(|_| io::Error::other("fresh host bootstrap cleanup unresolved"))?;
        }
        drop(rollback);
        prepared
    }
    pub fn owner(&self) -> &O {
        &self.owner
    }
    pub fn identity(&self) -> &LaunchIdentity {
        &self.identity
    }
    /// Returns an unauthenticated connection. Hints, file ownership and Hello fields
    /// never replace the concrete adapter's full expected-transcript mutual proof.
    /// An error retains this host; elapsed time never proves that its work ended.
    pub fn wait_for_socket(&mut self, deadline: Instant) -> io::Result<UnixStream> {
        let mut attempts = AttemptBudget::new();
        match self.connect(deadline) {
            Ok(stream) => return Ok(stream),
            Err(error)
                if error.kind() == io::ErrorKind::NotFound
                    || error.kind() == io::ErrorKind::ConnectionRefused
                    || error.kind() == io::ErrorKind::WouldBlock => {}
            Err(error) => return Err(error),
        }
        loop {
            if let Some(status) = self.exit()? {
                return Err(io::Error::new(
                    io::ErrorKind::ConnectionAborted,
                    format!("owned host exited before authentication: {status}"),
                ));
            }
            let remaining = deadline
                .checked_duration_since(alondra_foundation::clock::instant().into_std())
                .filter(|remaining| !remaining.is_zero())
                .ok_or_else(|| {
                    io::Error::new(
                        io::ErrorKind::TimedOut,
                        "the host did not open its socket before the I/O timeout; host retained",
                    )
                })?;
            match self.wake.recv_timeout(remaining.min(LOOK_AT_THE_CLOCK_EVERY)) {
                Ok(Wake::Hint) if attempts.on_hint() => match self.connect(deadline) {
                    Ok(stream) => return Ok(stream),
                    Err(error)
                        if error.kind() == io::ErrorKind::NotFound
                            || error.kind() == io::ErrorKind::ConnectionRefused
                            || error.kind() == io::ErrorKind::WouldBlock => {}
                    Err(error) => return Err(error),
                },
                Ok(Wake::Hint) => {
                    return Err(io::Error::other(
                        "owned readiness attempt budget exhausted; host retained",
                    ));
                }
                Ok(Wake::Closed) => {
                    return Err(io::Error::new(
                        io::ErrorKind::UnexpectedEof,
                        "owned diagnostic pipe closed before authentication; host retained",
                    ));
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    return Err(io::Error::new(
                        io::ErrorKind::UnexpectedEof,
                        "owned startup observation unresolved; host retained",
                    ));
                }
            }
        }
    }
    fn connect(&self, deadline: Instant) -> io::Result<UnixStream> {
        connect_identity(self.identity.folder(), self.lock_identity, deadline)
    }
    /// The host's exit, including the status retained after its group was swept and it was reaped.
    pub fn observed_exit(&mut self) -> io::Result<Option<ExitStatus>> {
        self.exit()
    }
    fn exit(&self) -> io::Result<Option<ExitStatus>> {
        let mut observed = self.exit_status.lock().expect("owned host exit status poisoned");
        if observed.is_none() { *observed = child_exit(self.pid, false)?; }
        Ok(*observed)
    }
    /// The host's process id: it leads its own process group, which Claude runs in.
    pub fn process_id(&self) -> u32 {
        self.pid.as_raw_nonzero().get().try_into().expect("positive child pid")
    }
    /// Requests graceful shutdown of this unreaped child. This is fixture cleanup, not
    /// current-owner control after adoption; production control requires authenticated fencing.
    /// Only actual exit can be observed by wait.
    pub fn request_stop(&mut self) -> io::Result<()> {
        self.stopper().request()
    }
    /// The process group this host led. Use `stopper` for control protected against PID reuse.
    pub fn process_group(&self) -> i32 {
        self.pid.as_raw_nonzero().get()
    }
    /// A handle that asks this host to stop from another thread, and never signals it once reaped.
    pub fn stopper(&self) -> HostStop {
        HostStop::new(Arc::new(Stopper(Leader::Launched(self.leader.clone()))))
    }
    /// The last 4 KB the host wrote on its error output.
    pub fn error_tail(&self) -> Vec<u8> {
        self.errors.lock().expect("host error tail poisoned").iter().copied().collect()
    }
    pub fn diagnostic_tail(&self) -> Vec<DiagnosticCode> {
        self.tail
            .lock()
            .expect("diagnostic tail poisoned")
            .iter()
            .copied()
            .collect()
    }
    /// Waits for the host to exit, then kills and waits out every process left in its group while
    /// the unreaped host still reserves the group's number, and only then reaps it. A group that
    /// does not empty keeps the host unreaped and names what is left.
    pub fn wait(&mut self) -> io::Result<ExitStatus> {
        let status = reap_child(&self.child, &self.leader, &self.exit_status)?;
        for drain in &mut self.drains {
            if drain.stop() {
                push_code(&self.tail, DiagnosticCode::ReaderFailed);
            }
        }
        Ok(status)
    }
}
fn child_exit(pid: rustix::process::Pid, block: bool) -> io::Result<Option<ExitStatus>> {
    use rustix::process::{WaitId, WaitIdOptions, waitid};
    let mut options = WaitIdOptions::EXITED | WaitIdOptions::NOWAIT;
    if !block { options |= WaitIdOptions::NOHANG; }
    loop {
        match waitid(WaitId::Pid(pid), options) {
            Ok(Some(status)) if status.exited() || status.killed() || status.dumped() => {
                let raw = match (status.exit_status(), status.terminating_signal()) {
                    (Some(code), _) => (code & 0xff) << 8,
                    (None, Some(signal)) => signal | if status.dumped() { 0x80 } else { 0 },
                    (None, None) => return Err(io::Error::other("owned host exit without status")),
                };
                return Ok(Some(ExitStatus::from_raw(raw)));
            }
            Ok(_) if !block => return Ok(None),
            Ok(_) => continue,
            Err(rustix::io::Errno::INTR) => continue,
            Err(error) => return Err(error.into()),
        }
    }
}
fn reap_child(child: &Mutex<HostChild>, leader: &Mutex<Option<rustix::process::Pid>>, exit_status: &Mutex<Option<ExitStatus>>) -> io::Result<ExitStatus> {
    let mut child = child.lock().expect("owned host child poisoned");
    if let Some(status) = child.reaped { return Ok(status); }
    if let Some(error) = child.reap_failure.take() { return Err(error); }
    let pid = rustix::process::Pid::from_child(&child.child);
    let status = child_exit(pid, true)?.ok_or_else(|| io::Error::other("owned host exit unobserved"))?;
    *exit_status.lock().expect("owned host exit status poisoned") = Some(status);
    sweep(pid)?;
    let mut leader = leader.lock().expect("owned host leader poisoned");
    *leader = None;
    child.child.wait()?;
    child.reaped = Some(status);
    Ok(status)
}
fn prepare_reaper(leader: Arc<Mutex<Option<rustix::process::Pid>>>, exit_status: Arc<Mutex<Option<ExitStatus>>>, tail: Arc<Mutex<VecDeque<DiagnosticCode>>>) -> io::Result<mpsc::SyncSender<Arc<Mutex<HostChild>>>> {
    let mut exits = alondra_process_group::Exits::new()?;
    let (sender, receiver) = mpsc::sync_channel::<Arc<Mutex<HostChild>>>(1);
    thread::Builder::new().name("owned-host-reaper".into()).spawn(move || {
        let Ok(child) = receiver.recv() else { return; };
        let (pid, watched) = {
            let child = child.lock().expect("owned host child poisoned");
            if child.reaped.is_some() { return; }
            let pid = rustix::process::Pid::from_child(&child.child);
            let watched = alondra_process_group::process(pid.as_raw_nonzero().get()).and_then(|host| {
                if let Some(host) = host { exits.watch(&host)?; }
                Ok(())
            });
            (pid, watched)
        };
        let observed = watched.and_then(|_| exits.wait());
        // A failed kernel subscription still waits for actual exit without blocking the owner's
        // child mutex. Dropping an owner never signals its host or waits for its work to finish.
        if observed.is_err() { let _ = child_exit(pid, true); }
        if let Err(error) = reap_child(&child, &leader, &exit_status) {
            let mut child = child.lock().expect("owned host child poisoned");
            if child.reaped.is_none() {
                child.reap_failure = Some(error);
                push_code(&tail, DiagnosticCode::ReapFailed);
            }
        }
    })?;
    Ok(sender)
}
/// Asks a host to stop from another thread. A launched host is signalled only while unreaped: the
/// reap takes the same lock and clears the leader first. An adopted host is signalled only while
/// the process at its endpoint is still the one this daemon reached.
struct Stopper(Leader);
#[derive(Clone)]
enum Leader {
    Launched(Arc<Mutex<Option<rustix::process::Pid>>>),
    Adopted(Arc<Mutex<Option<alondra_process_group::Member>>>),
}
impl StopHandle for Stopper {
    /// The bound host while it is still the same live process, with its kernel birth identity.
    fn process(&self) -> io::Result<Option<alondra_process_group::Member>> {
        match &self.0 {
            Leader::Launched(leader) => {
                let leader = leader.lock().expect("owned host leader poisoned");
                match *leader {
                    Some(pid) => Ok(alondra_process_group::process(pid.as_raw_nonzero().get())?.filter(|host| !host.zombie)),
                    None => Ok(None),
                }
            }
            Leader::Adopted(peer) => match *peer.lock().expect("adopted host peer poisoned") {
                Some(host) if alondra_process_group::alive(&host)? => Ok(Some(host)),
                _ => Ok(None),
            },
        }
    }
    fn native(&self) -> io::Result<Option<alondra_process_group::Member>> {
        let Some(host) = self.process()? else { return Ok(None) };
        for member in alondra_process_group::members(host.pid)? {
            if !member.zombie && alondra_process_group::parent(member.pid)? == Some(host) {
                return Ok(Some(member));
            }
        }
        Ok(None)
    }
    fn alive(&self, member: &alondra_process_group::Member) -> io::Result<bool> {
        alondra_process_group::alive(member)
    }
    /// Interrupts an unresponsive host under the same lease that protects it from PID reuse.
    /// Its exit monitor sweeps its descendants before reaping it.
    fn kill(&self) -> io::Result<()> {
        self.send(rustix::process::Signal::KILL)
    }

    fn request(&self) -> io::Result<()> {
        self.send(rustix::process::Signal::TERM)
    }
    /// Lets a live host finish draining native output before forced cleanup. A stopped host is
    /// continued so it can handle TERM; the kernel exit watch bounds how long the caller waits.
    fn request_graceful_stop(&self, timeout: Duration) -> io::Result<bool> {
        let Some(host) = self.process()? else { return Ok(true); };
        let mut exits = alondra_process_group::Exits::new()?;
        exits.watch(&host)?;
        self.request()?;
        self.send(rustix::process::Signal::CONT)?;
        exits.wait_for(timeout)
    }
    /// Asks the host to stop once Claude's running turn, if any, has ended as an interrupted turn.
    fn request_after_interrupt(&self) -> io::Result<()> {
        self.send(rustix::process::Signal::INT)
    }
    /// The process group the host leads, named by its PID: Claude and every command it runs
    /// that did not move to a group of its own. `None` once the host is gone or before an adopted
    /// host was reached.
    fn process_group(&self) -> Option<i32> {
        match &self.0 {
            Leader::Launched(leader) => (*leader.lock().expect("owned host leader poisoned")).map(|pid| pid.as_raw_nonzero().get()),
            Leader::Adopted(peer) => (*peer.lock().expect("adopted host peer poisoned")).map(|host| host.pid),
        }
    }
    /// A launched host is gone once reaped. An adopted one is gone when no process has the PID this
    /// daemon reached; one it never reached is taken as running.
    fn gone(&self) -> io::Result<bool> {
        match &self.0 {
            Leader::Launched(leader) => match *leader.lock().expect("owned host leader poisoned") {
                Some(pid) => Ok(alondra_process_group::process(pid.as_raw_nonzero().get())?.is_none()),
                None => Ok(true),
            },
            Leader::Adopted(peer) => match *peer.lock().expect("adopted host peer poisoned") {
                Some(host) => Ok(alondra_process_group::process(host.pid)?.is_none()),
                None => Ok(false),
            },
        }
    }
    fn tree(&self) -> io::Result<Vec<alondra_process_group::Member>> {
        self.process_group().map_or(Ok(vec![]), alondra_process_group::tree)
    }
    fn end_tree(&self, tree: &[alondra_process_group::Member], grace: Duration) -> io::Result<()> {
        alondra_process_group::end_tree(tree, grace)
    }
    fn commands(&self) -> io::Result<Vec<String>> {
        let Some(group) = self.process_group() else { return Ok(vec![]) };
        alondra_process_group::commands_outside(group, &alondra_process_group::tree(group)?)
    }
    fn footprint(&self) -> io::Result<Option<u64>> {
        self.process_group().map(alondra_process_group::footprint).transpose()
    }
}
impl Stopper {
    fn send(&self, sig: rustix::process::Signal) -> io::Result<()> {
        let pid = match &self.0 {
            Leader::Launched(leader) => {
                let leader = leader.lock().expect("owned host leader poisoned");
                let Some(pid) = *leader else {
                    return Ok(());
                };
                return signal(pid, sig);
            }
            Leader::Adopted(peer) => match *peer.lock().expect("adopted host peer poisoned") {
                Some(host) if alondra_process_group::alive(&host)? => host.pid,
                _ => return Ok(()),
            },
        };
        signal(rustix::process::Pid::from_raw(pid).ok_or_else(|| refused("adopted host without a process"))?, sig)
    }
}
fn signal(pid: rustix::process::Pid, sig: rustix::process::Signal) -> io::Result<()> {
    match rustix::process::kill_process(pid, sig) {
        Ok(()) | Err(rustix::io::Errno::SRCH) => Ok(()),
        Err(error) => Err(error.into()),
    }
}
/// Kills what is left in the exited leader's group and waits for each process's exit, round
/// after round, until only the unreaped leader is left.
fn sweep(leader: rustix::process::Pid) -> io::Result<()> {
    let group = leader.as_raw_nonzero().get();
    let left = || -> io::Result<Vec<alondra_process_group::Member>> {
        Ok(alondra_process_group::members(group)?
            .into_iter()
            .filter(|member| member.pid != group && !member.zombie)
            .collect())
    };
    for _ in 0..SWEEP_ROUNDS {
        match rustix::process::kill_process_group(leader, rustix::process::Signal::KILL) {
            Ok(()) | Err(rustix::io::Errno::SRCH | rustix::io::Errno::PERM) => {}
            Err(error) => return Err(error.into()),
        }
        let live = left()?;
        if live.is_empty() {
            return Ok(());
        }
        let mut exits = alondra_process_group::Exits::new()?;
        for member in &live {
            exits.watch(member)?;
        }
        exits.wait()?;
    }
    let names = left()?.iter().map(ToString::to_string).collect::<Vec<_>>().join(", ");
    Err(io::Error::other(format!(
        "owned host group {group} still holds {names} after {SWEEP_ROUNDS} rounds; the host stays unreaped"
    )))
}
/// Kills what is left of a group whose leader already exited, round after round, waiting for each
/// process's exit, until no live process is left in it. While a member is left the group's number
/// cannot name another group.
fn end_group(group: i32) -> io::Result<()> {
    let leader = rustix::process::Pid::from_raw(group).ok_or_else(|| refused("process group without a leader number"))?;
    let live = || -> io::Result<Vec<alondra_process_group::Member>> {
        Ok(alondra_process_group::members(group)?.into_iter().filter(|member| !member.zombie).collect())
    };
    for _ in 0..SWEEP_ROUNDS {
        let left = live()?;
        if left.is_empty() {
            return Ok(());
        }
        let mut exits = alondra_process_group::Exits::new()?;
        for member in &left {
            exits.watch(member)?;
        }
        match rustix::process::kill_process_group(leader, rustix::process::Signal::KILL) {
            Ok(()) | Err(rustix::io::Errno::SRCH | rustix::io::Errno::PERM) => {}
            Err(error) => return Err(error.into()),
        }
        exits.wait()?;
    }
    let names = live()?.iter().map(ToString::to_string).collect::<Vec<_>>().join(", ");
    Err(io::Error::other(format!("process group {group} still holds {names} after {SWEEP_ROUNDS} rounds")))
}
impl OwnedHost<OwnerGrant> {
    pub fn replace_owner(&mut self, owner: OwnerGrant) -> io::Result<()> {
        if owner.scope() != self.owner.scope()
            || owner.execution() != self.owner.execution()
            || owner.binding() != self.owner.binding()
            || owner.generation() <= self.owner.generation()
        {
            return Err(refused("owned host generation mismatch"));
        }
        self.owner = owner;
        Ok(())
    }
}
/// An existing endpoint's retained private material, without an invented child handle.
/// It conveys no authenticated peer state until the concrete adapter verifies mutual proof.
pub struct AdoptedHost<O = OwnerGrant> {
    owner: O,
    identity: HostFolder,
    lock_identity: (u64, u64),
    /// The process this daemon reached at the host's endpoint, by PID and start time.
    peer: Arc<Mutex<Option<alondra_process_group::Member>>>,
}
impl<O> AdoptedHost<O> {
    /// Reads the bootstrap a host running in `state_dir` was launched with and lets `inspect` check
    /// it. Nothing of the host's release is read from disk: the host may run a release that is no
    /// longer installed, and only its bootstrap says what it runs.
    pub fn adopt<T>(
        owner: O,
        state_dir: &Path,
        inspect: impl FnOnce(&O, &HostFolder, &[u8]) -> io::Result<T>,
    ) -> io::Result<(Self, T)> {
        private_directory(state_dir)?;
        let identity = HostFolder::at(state_dir.to_path_buf());
        let mut file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
            .open(identity.ownership_path())?;
        let before = file.metadata()?;
        if !before.is_file()
            || before.nlink() != 1
            || before.uid() != rustix::process::geteuid().as_raw()
            || before.mode() & 0o777 != 0o600
            || before.len() == 0
            || before.len() > HOST_STARTUP_DATA_LIMIT as u64
        {
            return Err(refused("retained private host material refused"));
        }
        let mut bytes = vec![
            0;
            usize::try_from(before.len())
                .map_err(|_| refused("retained material capacity"))?
        ];
        file.read_exact(&mut bytes)?;
        let after = file.metadata()?;
        let named = fs::symlink_metadata(identity.ownership_path())?;
        if (
            before.dev(),
            before.ino(),
            before.len(),
            before.mtime(),
            before.mtime_nsec(),
            before.ctime(),
            before.ctime_nsec(),
        ) != (
            after.dev(),
            after.ino(),
            after.len(),
            after.mtime(),
            after.mtime_nsec(),
            after.ctime(),
            after.ctime_nsec(),
        ) || named.is_symlink()
            || (named.dev(), named.ino()) != (before.dev(), before.ino())
        {
            return Err(refused("retained private host material changed"));
        }
        let value = inspect(&owner, &identity, &bytes)?;
        let lock_identity = (before.dev(), before.ino());
        Ok((
            Self {
                owner,
                identity,
                lock_identity,
                peer: Arc::new(Mutex::new(None)),
            },
            value,
        ))
    }
    pub fn owner(&self) -> &O {
        &self.owner
    }
    pub fn identity(&self) -> &HostFolder {
        &self.identity
    }
    /// Does not acquire the launch lock, rotate material, spawn or authenticate the peer.
    /// Also records the process at the endpoint, which a later stop is addressed to: never this
    /// process itself, which a stop would end.
    pub fn connect(&self, deadline: Instant) -> io::Result<UnixStream> {
        let stream = connect_identity(&self.identity, self.lock_identity, deadline)?;
        let me = i32::try_from(std::process::id()).map_err(|_| refused("this process has no PID"))?;
        *self.peer.lock().expect("adopted host peer poisoned") = alondra_process_group::peer(&stream)?.filter(|peer| peer.pid != me);
        Ok(stream)
    }
    /// Asks the process at the endpoint to stop from another thread, while it is still that process.
    pub fn stopper(&self) -> HostStop {
        HostStop::new(Arc::new(Stopper(Leader::Adopted(self.peer.clone()))))
    }
    /// Ends an unusable adopted host and the processes whose group membership a live host or
    /// retained native identity still proves. Without that anchor, leftover processes are refused.
    pub fn stop_with_anchor(&mut self, anchor: Option<alondra_process_group::Member>, force: bool) -> io::Result<()> {
        if !force { return self.stop(); }
        let Some(host) = *self.peer.lock().expect("adopted host peer poisoned") else { return Ok(()); };
        let pivot = if alondra_process_group::alive(&host)? { Some(host) } else { anchor };
        let pivot = pivot.filter(|member| member.pid > 0);
        let anchored = live_group_anchor(pivot, host.pid)?;
        let targets = alondra_process_group::members(host.pid)?.into_iter().filter(|member| !member.zombie).collect::<Vec<_>>();
        if !adopted_snapshot_needs_cleanup(&host, pivot.filter(|_| anchored), &targets)? { return Ok(()); }
        let mut exits = alondra_process_group::Exits::new()?;
        for member in &targets { exits.watch(member)?; }
        self.stopper().request_graceful_stop(Duration::from_secs(5))?;
        for member in &targets {
            if alondra_process_group::alive(member)? {
                signal(rustix::process::Pid::from_raw(member.pid).ok_or_else(|| refused("adopted group member without a process"))?, rustix::process::Signal::KILL)?;
            }
        }
        exits.wait()?;
        let left = alondra_process_group::members(host.pid)?.into_iter().filter(|member| !member.zombie).map(|member| member.to_string()).collect::<Vec<_>>();
        if left.is_empty() { Ok(()) } else {
            Err(io::Error::other(format!("the adopted host's group still holds {}; its cleanup is unresolved", left.join(", "))))
        }
    }
    /// Stops the host this daemon adopted and waits for its exit. It is not this daemon's child, so
    /// its exit cannot be held unreaped: whatever of its group outlives it is named, never signalled.
    pub fn stop(&mut self) -> io::Result<()> {
        let Some(host) = *self.peer.lock().expect("adopted host peer poisoned") else {
            return Ok(());
        };
        let mut exits = alondra_process_group::Exits::new()?;
        exits.watch(&host)?;
        self.stopper().request()?;
        exits.wait()?;
        let left: Vec<String> = alondra_process_group::members(host.pid)?
            .into_iter()
            .filter(|member| !member.zombie)
            .map(|member| member.to_string())
            .collect();
        if left.is_empty() {
            Ok(())
        } else {
            Err(io::Error::other(format!("the adopted host {host} exited, but its group still holds {}", left.join(", "))))
        }
    }
}
impl AdoptedHost<OwnerGrant> {
    pub fn replace_owner(&mut self, owner: OwnerGrant) -> io::Result<()> {
        if owner.scope() != self.owner.scope()
            || owner.execution() != self.owner.execution()
            || owner.binding() != self.owner.binding()
            || owner.generation() <= self.owner.generation()
        {
            return Err(refused("adopted host generation mismatch"));
        }
        self.owner = owner;
        Ok(())
    }
}
fn live_group_anchor(anchor: Option<alondra_process_group::Member>, group: i32) -> io::Result<bool> {
    match anchor {
        Some(member) => Ok(alondra_process_group::alive(&member)? && alondra_process_group::group(member.pid)? == Some(group)),
        None => Ok(false),
    }
}
fn adopted_snapshot_needs_cleanup(host: &alondra_process_group::Member, anchor: Option<alondra_process_group::Member>, targets: &[alondra_process_group::Member]) -> io::Result<bool> {
    if live_group_anchor(anchor, host.pid)? { return Ok(true); }
    if !alondra_process_group::alive(host)? {
        let mut completed = true;
        for member in targets { completed &= !alondra_process_group::alive(member)?; }
        if completed && alondra_process_group::members(host.pid)?.iter().all(|member| member.zombie) { return Ok(false); }
    }
    Err(io::Error::other("the adopted host's group has no stable live identity anchor and its cleanup is unresolved"))
}
/// The lock of an ended host's folder, taken by this daemon. A child another thread forks holds a
/// copy of its descriptor until that child's `exec`, and closing only this copy would leave the
/// lock with it: the host would read as alive. Unlocking releases every copy.
struct Claimed(File);
impl Drop for Claimed {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}
/// What is left in the folder where a host ran; see [`Retained`].
pub fn claim(state_dir: &Path) -> io::Result<Retained> {
    match fs::symlink_metadata(state_dir) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Retained::Absent),
        Err(error) => return Err(error),
        Ok(_) => private_directory(state_dir)?,
    }
    let path = state_dir.join("host.lock");
    let file = match OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC).open(&path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Retained::Absent),
        other => other?,
    };
    let metadata = file.metadata()?;
    if !metadata.is_file()
        || metadata.nlink() != 1
        || metadata.uid() != rustix::process::geteuid().as_raw()
        || metadata.mode() & 0o777 != 0o600
        || metadata.len() > HOST_STARTUP_DATA_LIMIT as u64
    {
        return Err(refused("retained private host material refused"));
    }
    match file.try_lock() {
        Ok(()) => {}
        Err(fs::TryLockError::WouldBlock) => return Ok(Retained::Held),
        Err(fs::TryLockError::Error(error)) => return Err(error),
    }
    let mut claimed = Claimed(file);
    let named = fs::symlink_metadata(&path)?;
    if named.is_symlink() || (named.dev(), named.ino()) != (metadata.dev(), metadata.ino()) {
        return Err(refused("retained lock inode changed while claimed"));
    }
    let mut bootstrap = Vec::new();
    claimed.0.read_to_end(&mut bootstrap)?;
    if bootstrap.is_empty() {
        return Ok(Retained::Absent);
    }
    Ok(Retained::Ended(EndedHost::new(state_dir.to_path_buf(), bootstrap, Box::new(claimed))))
}
/// Ends the host that still holds the lock of `state_dir` though no owner can adopt it, then
/// claims its folder. Each process holding the lock is asked to stop and waited out until it
/// exits, and what is left of a group it led is killed and waited out too: the lock the kernel
/// then frees is the fact that the host ended. Nothing here waits for a clock.
pub fn end_holders(state_dir: &Path) -> io::Result<Retained> {
    private_directory(state_dir)?;
    let lock = fs::symlink_metadata(state_dir.join("host.lock"))?;
    if !lock.is_file() || lock.uid() != rustix::process::geteuid().as_raw() {
        return Err(refused("retained private host material refused"));
    }
    let holders = other_holders(&lock)?;
    let mut groups = Vec::new();
    for holder in &holders {
        if alondra_process_group::group(holder.pid)? == Some(holder.pid) {
            groups.push(holder.pid);
        }
    }
    let mut exits = alondra_process_group::Exits::new()?;
    for holder in &holders {
        exits.watch(holder)?;
    }
    for holder in &holders {
        if alondra_process_group::alive(holder)? {
            signal(rustix::process::Pid::from_raw(holder.pid).ok_or_else(|| refused("host lock holder without a process"))?, rustix::process::Signal::TERM)?;
        }
    }
    exits.wait()?;
    for group in groups {
        end_group(group)?;
    }
    loop {
        #[cfg(target_os = "macos")]
        let starting = starting_holders(&lock)?;
        return match claim(state_dir)? {
            #[cfg(target_os = "macos")]
            Retained::Held if !starting.is_empty() => {
                alondra_process_group::wait_started(&starting)?;
                continue;
            }
            Retained::Held if other_holders(&lock)?.is_empty() => Err(alondra_engine_ports::agent_host::HeldByAlondra(state_dir.to_path_buf()).error()),
            Retained::Held => Err(io::Error::other(format!(
                "the host lock of {} is still held after {} holder(s) ended",
                state_dir.display(),
                holders.len()
            ))),
            claimed => Ok(claimed),
        };
    }
}
/// The live processes other than this one that hold the lock `lock` names. A child another thread
/// is starting is not one: it only carries a copy of the descriptor until its `exec`, and it may be
/// the host of another task. One that was past its `exec` when looked at, and holds the lock in a
/// later look, holds it itself.
fn other_holders(lock: &fs::Metadata) -> io::Result<Vec<alondra_process_group::Member>> {
    let mut settled = Vec::new();
    for holder in live_holders(lock)? {
        if !alondra_process_group::starting(holder.pid)? {
            settled.push(holder);
        }
    }
    if !settled.is_empty() {
        let still = live_holders(lock)?;
        settled.retain(|holder| still.contains(holder));
    }
    Ok(settled)
}
/// The children this process is starting that carry a copy of the lock's descriptor.
#[cfg(target_os = "macos")]
fn starting_holders(lock: &fs::Metadata) -> io::Result<Vec<alondra_process_group::Member>> {
    let mut starting = Vec::new();
    for holder in live_holders(lock)? {
        if alondra_process_group::starting(holder.pid)? {
            starting.push(holder);
        }
    }
    Ok(starting)
}
fn live_holders(lock: &fs::Metadata) -> io::Result<Vec<alondra_process_group::Member>> {
    let me = i32::try_from(std::process::id()).map_err(|_| refused("this process has no PID"))?;
    Ok(alondra_process_group::holders(lock.dev(), lock.ino())?
        .into_iter()
        .filter(|holder| holder.pid != me && !holder.zombie)
        .collect())
}
fn connect_identity(
    identity: &HostFolder,
    expected_lock: (u64, u64),
    deadline: Instant,
) -> io::Result<UnixStream> {
    private_directory(identity.state_dir())?;
    let lock = fs::symlink_metadata(identity.ownership_path())?;
    if !lock.is_file()
        || lock.is_symlink()
        || lock.nlink() != 1
        || lock.uid() != rustix::process::geteuid().as_raw()
        || lock.mode() & 0o777 != 0o600
        || (lock.dev(), lock.ino()) != expected_lock
    {
        return Err(refused("owned lock inode or permissions changed"));
    }
    let socket = fs::symlink_metadata(identity.socket_path())?;
    if !socket.file_type().is_socket()
        || socket.uid() != rustix::process::geteuid().as_raw()
        || socket.mode() & 0o777 != 0o600
    {
        return Err(refused("private Unix endpoint refused"));
    }
    connect_deadline(identity.socket_path(), deadline)
}
pub(super) fn connect_socket() -> io::Result<std::os::fd::OwnedFd> {
    use rustix::net::{AddressFamily, SocketType, socket};
    let socket = socket(AddressFamily::UNIX, SocketType::STREAM, None)?;
    rustix::io::fcntl_setfd(&socket, rustix::io::FdFlags::CLOEXEC)?;
    rustix::io::ioctl_fionbio(&socket, true)?;
    Ok(socket)
}
pub(super) fn connect_deadline(path: &Path, deadline: Instant) -> io::Result<UnixStream> {
    use rustix::event::{PollFd, PollFlags, Timespec, poll};
    use rustix::net::sockopt::socket_error;
    use rustix::net::{SocketAddrUnix, connect, getpeername};
    if alondra_foundation::clock::instant().into_std() >= deadline {
        return Err(io::ErrorKind::TimedOut.into());
    }
    let socket = connect_socket()?;
    let address = SocketAddrUnix::new(path)?;
    match connect(&socket, &address) {
        Ok(()) => {}
        Err(rustix::io::Errno::INPROGRESS | rustix::io::Errno::ALREADY) => loop {
            let remaining = deadline
                .checked_duration_since(alondra_foundation::clock::instant().into_std())
                .filter(|remaining| !remaining.is_zero())
                .ok_or(io::ErrorKind::TimedOut)?;
            let timeout = Timespec::try_from(remaining).map_err(|_| io::ErrorKind::InvalidInput)?;
            let mut fds = [PollFd::new(&socket, PollFlags::OUT)];
            match poll(&mut fds, Some(&timeout)) {
                Ok(0) => return Err(io::ErrorKind::TimedOut.into()),
                Ok(_) => {
                    socket_error(&socket)??;
                    break;
                }
                Err(rustix::io::Errno::INTR) => continue,
                Err(error) => return Err(error.into()),
            }
        },
        Err(error) => return Err(error.into()),
    }
    if alondra_foundation::clock::instant().into_std() >= deadline {
        return Err(io::ErrorKind::TimedOut.into());
    }
    getpeername(&socket)?.ok_or(io::ErrorKind::NotConnected)?;
    let stream = UnixStream::from(socket);
    stream.set_nonblocking(false)?;
    Ok(stream)
}
impl<O> Drop for OwnedHost<O> {
    fn drop(&mut self) {
        for drain in &mut self.drains {
            drain.stop();
        }
    }
}
/// Why a host may not start with `bootstrap` as its startup data: a cause every launch with the same
/// data meets again, so it is told by its type, never by its text.
fn startup_data_refusal(bootstrap: &[u8]) -> Option<LaunchRefusal> {
    if bootstrap.is_empty() {
        Some(LaunchRefusal::StartupDataEmpty)
    } else if bootstrap.len() > HOST_STARTUP_DATA_LIMIT {
        Some(LaunchRefusal::StartupDataTooLarge)
    } else {
        None
    }
}
fn refused(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, message)
}
fn private_directory(path: &Path) -> io::Result<()> {
    let metadata = fs::symlink_metadata(path)?;
    if !metadata.is_dir()
        || metadata.is_symlink()
        || metadata.uid() != rustix::process::geteuid().as_raw()
        || metadata.mode() & 0o777 != 0o700
        || path.canonicalize()? != path
    {
        return Err(refused("private canonical host directory refused"));
    }
    Ok(())
}

struct WakeDecoder {
    line: [u8; LINE_LIMIT],
    length: usize,
    overflow: bool,
}
impl WakeDecoder {
    fn new() -> Self {
        Self {
            line: [0; LINE_LIMIT],
            length: 0,
            overflow: false,
        }
    }
    fn feed(&mut self, bytes: &[u8]) -> usize {
        let mut hints = 0;
        for byte in bytes {
            if *byte == b'\n' {
                if !self.overflow && &self.line[..self.length] == HINT {
                    hints += 1;
                }
                self.length = 0;
                self.overflow = false;
            } else if self.length < LINE_LIMIT && !self.overflow {
                self.line[self.length] = *byte;
                self.length += 1;
            } else {
                self.overflow = true;
            }
        }
        hints
    }
}
trait DiagnosticReader: Read + AsFd {}
impl<T: Read + AsFd> DiagnosticReader for T {}
type Reader = Box<dyn DiagnosticReader + Send>;
fn prepare_drain(
    sender: Option<mpsc::SyncSender<Wake>>,
    tail: Arc<Mutex<VecDeque<DiagnosticCode>>>,
    errors: Option<Arc<Mutex<VecDeque<u8>>>>,
) -> io::Result<(mpsc::SyncSender<Reader>, DiagnosticDrain)> {
    let (reader_sender, reader_receiver) = mpsc::sync_channel::<Reader>(1);
    let (cancel, stop) = UnixStream::pair()?;
    let handle = thread::Builder::new()
        .name("owned-host-diagnostics".into())
        .spawn(move || {
            let Ok(mut reader) = reader_receiver.recv() else {
                return;
            };

            let mut decoder = WakeDecoder::new();
            let mut buffer = [0_u8; 4096];
            loop {
                let cancelled = {
                    use rustix::event::{PollFd, PollFlags, poll};
                    let mut fds = [
                        PollFd::from_borrowed_fd(reader.as_fd(), PollFlags::IN),
                        PollFd::new(&stop, PollFlags::IN),
                    ];
                    let outcome = loop {
                        match poll(&mut fds, None) {
                            Err(rustix::io::Errno::INTR) => continue,
                            value => break value,
                        }
                    };
                    outcome.is_err() || !fds[1].revents().is_empty()
                };
                if cancelled {
                    break;
                }
                let count = match reader.read(&mut buffer) {
                    Ok(0) => break,
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                    Err(_) => {
                        push_code(&tail, DiagnosticCode::ReaderFailed);
                        break;
                    }
                    Ok(count) => count,
                };
                push_code(&tail, DiagnosticCode::OutputDiscarded);
                if let Some(errors) = &errors {
                    keep_errors(errors, &buffer[..count]);
                }
                if let Some(sender) = &sender {
                    for _ in 0..decoder.feed(&buffer[..count]) {
                        push_code(&tail, DiagnosticCode::ReadinessHint);
                        let _ = sender.try_send(Wake::Hint);
                    }
                }
            }
            push_code(&tail, DiagnosticCode::PipeClosed);
            if let Some(sender) = sender {
                let _ = sender.try_send(Wake::Closed);
            }
        })?;
    Ok((
        reader_sender,
        DiagnosticDrain {
            cancel,
            thread: Some(handle),
        },
    ))
}
fn keep_errors(errors: &Mutex<VecDeque<u8>>, bytes: &[u8]) {
    let mut errors = errors.lock().expect("host error tail poisoned");
    errors.extend(bytes);
    let excess = errors.len().saturating_sub(ERROR_TAIL_LIMIT);
    errors.drain(..excess);
}
fn push_code(tail: &Arc<Mutex<VecDeque<DiagnosticCode>>>, code: DiagnosticCode) {
    let mut tail = tail.lock().expect("diagnostic code tail poisoned");
    if tail.len() == TAIL_LIMIT {
        tail.pop_front();
    }
    tail.push_back(code);
}
struct AttemptBudget {
    used: usize,
}
impl AttemptBudget {
    fn new() -> Self {
        Self { used: 1 }
    }
    fn on_hint(&mut self) -> bool {
        if self.used == CONNECT_LIMIT {
            return false;
        }
        self.used += 1;
        true
    }
}
/// The port's implementation: hosts started through `launcher`, the real one unless a scenario
/// swaps it.
pub struct ProcessHosts {
    launcher: Launcher,
}
impl ProcessHosts {
    pub fn new(launcher: Launcher) -> Self {
        Self { launcher }
    }
}
impl AgentHost for ProcessHosts {
    fn launch(&self, launch: HostLaunch<'_>, build: &mut dyn FnMut(&LaunchIdentity) -> io::Result<Vec<u8>>) -> io::Result<Box<dyn LaunchedHost>> {
        let host = OwnedHost::launch_through(self.launcher.get(), (), launch.artifact, launch.state_dir, launch.environment, launch.confinement, |_, identity| build(identity))?;
        Ok(Box::new(host))
    }
    fn adopt(&self, state_dir: &Path, inspect: &mut dyn FnMut(&HostFolder, &[u8]) -> io::Result<()>) -> io::Result<Box<dyn AdoptedEndpoint>> {
        let (host, ()) = AdoptedHost::adopt((), state_dir, |_, folder, bytes| inspect(folder, bytes))?;
        Ok(Box::new(host))
    }
    fn claim(&self, state_dir: &Path) -> io::Result<Retained> {
        claim(state_dir)
    }
    fn end_holders(&self, state_dir: &Path) -> io::Result<Retained> {
        end_holders(state_dir)
    }
    fn run(&self, run: ProbeRun) -> io::Result<ProbeOutput> {
        self.launcher.get().run(run)
    }
}
impl LaunchedHost for OwnedHost<()> {
    fn identity(&self) -> &LaunchIdentity {
        OwnedHost::identity(self)
    }
    fn wait_for_socket(&mut self, deadline: Instant) -> io::Result<UnixStream> {
        OwnedHost::wait_for_socket(self, deadline)
    }
    fn observed_exit(&mut self) -> io::Result<Option<ExitStatus>> {
        OwnedHost::observed_exit(self)
    }
    fn process_id(&self) -> u32 {
        OwnedHost::process_id(self)
    }
    fn stopper(&self) -> HostStop {
        OwnedHost::stopper(self)
    }
    fn diagnostic_tail(&self) -> Vec<DiagnosticCode> {
        OwnedHost::diagnostic_tail(self)
    }
    fn error_tail(&self) -> Vec<u8> {
        OwnedHost::error_tail(self)
    }
    fn wait(&mut self) -> io::Result<ExitStatus> {
        OwnedHost::wait(self)
    }
}
impl AdoptedEndpoint for AdoptedHost<()> {
    fn identity(&self) -> &HostFolder {
        AdoptedHost::identity(self)
    }
    fn connect(&self, deadline: Instant) -> io::Result<UnixStream> {
        AdoptedHost::connect(self, deadline)
    }
    fn stopper(&self) -> HostStop {
        AdoptedHost::stopper(self)
    }
    fn stop_with_anchor(&mut self, anchor: Option<alondra_process_group::Member>, force: bool) -> io::Result<()> {
        AdoptedHost::stop_with_anchor(self, anchor, force)
    }
    fn stop(&mut self) -> io::Result<()> {
        AdoptedHost::stop(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn an_adopted_snapshot_already_cleaned_by_its_reaper_needs_no_live_anchor() {
        struct Blocked(Child);
        impl Blocked {
            fn spawn(group: i32) -> Self {
                Self(Command::new("/bin/cat").env_clear().stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).process_group(group).spawn().unwrap())
            }
            fn end(&mut self) {
                self.0.kill().unwrap();
                self.0.wait().unwrap();
            }
        }
        impl Drop for Blocked {
            fn drop(&mut self) {
                let _ = self.0.kill();
                let _ = self.0.wait();
            }
        }
        let mut host = Blocked::spawn(0);
        let group = i32::try_from(host.0.id()).unwrap();
        let mut descendant = Blocked::spawn(group);
        let identity = alondra_process_group::process(group).unwrap().unwrap();
        let targets = alondra_process_group::members(group).unwrap();
        assert_eq!(targets.len(), 2);
        assert!(adopted_snapshot_needs_cleanup(&identity, Some(identity), &targets).unwrap());
        host.end();
        assert!(adopted_snapshot_needs_cleanup(&identity, Some(identity), &targets).is_err(), "a captured live descendant prevents an unanchored cleanup");
        descendant.end();
        assert!(!adopted_snapshot_needs_cleanup(&identity, Some(identity), &targets).unwrap(), "the same snapshot is complete when the original reaper already ended its processes");
        assert!(!adopted_snapshot_needs_cleanup(&identity, None, &targets).unwrap());
    }
    #[test]
    fn observing_an_exit_does_not_wait_for_the_child_cleanup_mutex() {
        let executable = Path::new("/usr/bin/true");
        let digest = alondra_foundation::artifact_digest::digest(executable).unwrap();
        let artifact = VerifiedArtifact::verify(executable, executable, &digest, &digest).unwrap();
        let child = Command::new(executable).env_clear().stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).process_group(0).spawn().unwrap();
        let pid = rustix::process::Pid::from_child(&child);
        let status = child_exit(pid, true).unwrap().unwrap();
        let child = Arc::new(Mutex::new(HostChild { child, reaped: None, reap_failure: None }));
        let cleanup_child = child.clone();
        let cleanup = cleanup_child.lock().unwrap();
        let (_, wake) = mpsc::sync_channel(1);
        let mut host = OwnedHost {
            owner: (),
            identity: LaunchIdentity::new(HostFolder::at(std::path::PathBuf::new()), artifact),
            child,
            pid,
            exit_status: Arc::new(Mutex::new(Some(status))),
            leader: Arc::new(Mutex::new(Some(pid))),
            wake,
            tail: Arc::new(Mutex::new(VecDeque::new())),
            errors: Arc::default(),
            drains: Vec::new(),
            lock_identity: (0, 0),
        };
        let (answer, observed) = mpsc::sync_channel(1);
        let observer = thread::spawn(move || {
            answer.send(host.observed_exit()).unwrap();
            host
        });
        let completed = observed.recv_timeout(Duration::from_secs(10));
        drop(cleanup);
        let mut host = observer.join().unwrap();
        assert_eq!(host.wait().unwrap(), status);
        assert_eq!(completed.expect("observing the exit waited for unrelated descendant cleanup").unwrap(), Some(status));
    }
    #[test]
    fn fragmented_hint_requires_exact_complete_line_and_oversized_suffix_never_matches() {
        let mut decoder = WakeDecoder::new();
        assert_eq!(decoder.feed(&HINT[..10]), 0);
        assert_eq!(decoder.feed(&HINT[10..]), 0);
        assert_eq!(decoder.feed(b"\n"), 1);
        assert_eq!(decoder.feed(&vec![b'x'; LINE_LIMIT + 100]), 0);
        assert_eq!(decoder.feed(HINT), 0);
        assert_eq!(decoder.feed(b"\n"), 0);
        assert_eq!(decoder.feed(HINT), 0);
        assert_eq!(decoder.feed(b"\n"), 1);
    }
    #[test]
    fn initial_connect_counts_toward_exact_eight_attempt_budget() {
        let mut budget = AttemptBudget::new();
        for _ in 1..CONNECT_LIMIT {
            assert!(budget.on_hint());
        }
        assert!(!budget.on_hint());
        assert!(!budget.on_hint());
        assert_eq!(budget.used, 8);
    }
    // 21 December: the close of a task tried to end the host of a session Alondra itself held the
    // folder of, as the proof a change of session keeps, and failed with "still held after 0
    // holder(s) ended". A lock only this process holds is named as Alondra's own, with a type.
    #[test]
    fn a_host_lock_only_this_process_holds_is_named_as_held_by_alondra_itself() {
        use std::os::unix::fs::DirBuilderExt as _;
        let root = crate::test_support::Directory::new();
        let folder = root.join("sdk-held");
        fs::DirBuilder::new().recursive(true).mode(0o700).create(&folder).unwrap();
        let folder = folder.canonicalize().unwrap();
        let mut lock = OpenOptions::new().read(true).write(true).create_new(true).mode(0o600).open(folder.join("host.lock")).unwrap();
        lock.write_all(b"{}").unwrap();
        lock.try_lock().unwrap();
        let Err(error) = end_holders(&folder) else { panic!("a lock only this process holds is not ended") };
        assert_eq!(alondra_engine_ports::agent_host::HeldByAlondra::of(&error), Some(&alondra_engine_ports::agent_host::HeldByAlondra(folder.clone())), "{error}");
        assert_eq!(error.to_string(), format!("the host lock of {} is held by Alondra itself", folder.display()));
        assert!(!error.to_string().contains("holder(s) ended"), "{error}");
        drop(lock);
    }
}
