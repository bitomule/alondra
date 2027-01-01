// implements: github-reads
//! Carries a scenario out: assembles the daemon over fake edges on a virtual clock, runs the
//! steps, and reads the checkpoints.

use alondra_engine_sdk::sdk_owner::SdkOwners as _;
use crate::checkpoint::{self, Files};
use crate::claude_peer::{Activity, Calm, Hosts, Seen};
use crate::error::ScenarioError;
use crate::format::{Checkpoint, ChecksState, Expect, GithubChange, Scenario, Step, parse_duration};
use crate::http::{PHONE_SECRET, Phone};
use crate::timing::{self, Timings};
use alondra_agent_runtime::owned_host::{HostLauncher, HostSpawn, Launcher};
use crate::claude_host::{ApiError, ClaudeEdge};
use alondra_domain_model::{
    Actor, CardKind, CardSpec, Command, CommandEnvelope, DeliveryTarget, LaunchPlan, MergeMethod, NodeEnd, PROTOCOL_VERSION, Recipient, Scope,
    StackDependency, StageChoice,
};
use alondra_foundation::outside::{Isolation, Mac, Reply, Run};
use alondra_views::action_id::ActionId;
use alondra_engine_github::github_world::GithubWorld;
use alondra_engine_ports::machine::MachineProbe;
use alondrad::assemble::{self, Assembled, Backend, GithubSeams, Pushes, Seams};
use alondrad::push_transport::{RecordedPushes, SentPush};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The moment every commit of a scenario is made, so the commits a case makes have the same hash on every run.
const GIT_DATE: &str = "2026-11-15T09:00:00+00:00";

/// How long the daemon must stay unchanged, in virtual seconds, for it to count as resting. The
/// scenario daemon polls every couple of seconds, so this outlasts every loop's period.
const QUIET: u64 = 30;
/// Where the pushes of the scenario's phone go: the push binding the app registers, 32 bytes.
const PUSH_DESTINATION: &str = "BAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQ";
const REPOSITORY_HOST: &str = "github.com";
/// Why the orchestrator chose stages for a task a scenario starts in stages.
const STAGED: &str = "A large change: one agent plans it and another builds the approved plan";

pub struct Outcome {
    /// Every checkpoint passed, in order, with the files it read.
    pub checkpoints: Vec<(String, Files)>,
    /// The real time the run took, by phase.
    pub timings: Timings,
}

/// The Mac of a scenario: always rested, with room for everything unless a `disk` step sets its
/// disk. It counts the samples the daemon takes of it.
#[derive(Clone, Default)]
pub struct CalmMac(Arc<std::sync::atomic::AtomicU64>, pub Arc<Publication>, Arc<Mutex<Option<MeasuredDisk>>>, Arc<Mutex<Option<Duration>>>);

/// The disk a `disk` step set, in bytes.
#[derive(Clone, Copy)]
struct MeasuredDisk {
    usable: u64,
    free: u64,
}

impl CalmMac {
    fn set_disk(&self, usable: u64, free: u64) {
        *self.2.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(MeasuredDisk { usable, free });
    }

    /// The first sample the daemon takes of the Mac takes `by` of real time, as on a loaded Mac.
    pub fn slow_first_sample(&self, by: Duration) {
        *self.3.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(by);
    }

    pub async fn wait_for_first_publication(&self) {
        self.1.wait_for(1).await;
    }

    pub async fn wait_for_second_publication(&self) {
        self.1.wait_for(2).await;
    }

    /// Waits until the daemon stored and published every sample it started. A sample is taken in
    /// the blocking pool and published by the sampler's task once the job ends, so a step that
    /// advanced the clock can end with the sample of its instant still unpublished.
    pub async fn wait_for_published_samples(&self) {
        loop {
            let changed = self.1.changed.notified();
            if self.1.count.load(std::sync::atomic::Ordering::SeqCst) >= self.0.load(std::sync::atomic::Ordering::SeqCst) {
                return;
            }
            changed.await;
        }
    }
}

#[derive(Default)]
pub struct Publication {
    count: std::sync::atomic::AtomicU64,
    changed: tokio::sync::Notify,
}

impl Publication {
    pub fn publish(&self) {
        self.count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.changed.notify_one();
    }

    async fn wait_for(&self, count: u64) {
        loop {
            let changed = self.changed.notified();
            if self.count.load(std::sync::atomic::Ordering::SeqCst) >= count {
                return;
            }
            changed.await;
        }
    }
}

impl MachineProbe for CalmMac {
    fn sample(&self) -> alondra_core::Machine {
        let taken = self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        if let Some(by) = taken.eq(&0).then(|| *self.3.lock().unwrap_or_else(std::sync::PoisonError::into_inner)).flatten() {
            std::thread::sleep(by);
        }
        let disk = *self.2.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let (disk_available, disk_purgeable) = disk.map_or((1 << 39, 0), |disk| (disk.free, disk.usable.saturating_sub(disk.free)));
        alondra_core::Machine {
            at: alondra_core::now_millis(),
            memory_total: 16 << 30,
            memory_available: 12 << 30,
            memory_free_percent: Some(75),
            memory_pressure: None,
            compressor: None,
            load: [0.5; 3],
            cpus: 8,
            cpu_usage: 5.0,
            disk_total: 1 << 40,
            disk_available,
            disk_purgeable,
            unreliable: false,
            memory_holders: None,
        }
    }

    fn size(&self) -> (usize, u64) {
        (8, 16 << 30)
    }
}

/// Starts no process: a scenario that reached for one has left the world it controls.
struct RefusingLauncher(Arc<Mutex<Vec<String>>>);
impl HostLauncher for RefusingLauncher {
    fn spawn(&self, spawn: HostSpawn<'_>) -> std::io::Result<std::process::Child> {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(format!("process {}", spawn.executable.display()));
        Err(std::io::Error::other("a scenario starts no process"))
    }
}

pub fn run(scenario: &Scenario, accepted: Option<&Path>) -> Result<Outcome, ScenarioError> {
    run_with(scenario, accepted, |_| ())
}

/// What a test of the harness reaches once the daemon is assembled: the launcher the daemon starts
/// processes through, and the processes of the stand-in hosts the run starts.
pub struct Probe<'a> {
    pub launcher: &'a Launcher,
    pub hosts: Hosts,
}

/// Ends the processes of the stand-in hosts when the run ends, whether it passed, failed or panicked.
struct Ending(Hosts);

impl Drop for Ending {
    fn drop(&mut self) {
        if let Err(error) = self.0.end() {
            eprintln!("a host of the scenario outlived it: {error}");
        }
    }
}

/// Runs the scenario as far as it goes: the checkpoints it passed, and the failure that stopped it.
pub fn run_partial(scenario: &Scenario) -> (Outcome, Option<ScenarioError>) {
    match run_inner(scenario, None, |_| (), Slowness::default()) {
        Ok((outcome, failure)) => (outcome, failure),
        Err(error) => (Outcome { checkpoints: Vec::new(), timings: Timings::default() }, Some(error)),
    }
}

/// `run`, with `probe` handed the launcher and the hosts once the daemon is assembled: how a test of
/// the harness makes something reach for a process, or looks at what the run started.
pub fn run_with(scenario: &Scenario, accepted: Option<&Path>, probe: impl FnOnce(&Probe)) -> Result<Outcome, ScenarioError> {
    match run_inner(scenario, accepted, probe, Slowness::default())? {
        (outcome, None) => Ok(outcome),
        (_, Some(failure)) => Err(failure),
    }
}

/// `run`, with every Claude host taking `by` to exit once the daemon tells it to stop.
pub fn run_with_slow_host_exits(scenario: &Scenario, by: Duration) -> Result<Outcome, ScenarioError> {
    match run_inner(scenario, None, |_| {}, Slowness { exit: Some(by), ..Slowness::default() })? {
        (outcome, None) => Ok(outcome),
        (_, Some(failure)) => Err(failure),
    }
}

/// `run`, with every Claude host taking `by` to open its socket while the daemon gives each one
/// `io_timeout_seconds` for its I/O: a start that outlasts that timeout in real time, as on a
/// loaded Mac.
pub fn run_with_slow_host_starts(scenario: &Scenario, by: Duration, io_timeout_seconds: u64) -> Result<Outcome, ScenarioError> {
    match run_inner(scenario, None, |_| {}, Slowness { start: Some((by, io_timeout_seconds)), ..Slowness::default() })? {
        (outcome, None) => Ok(outcome),
        (_, Some(failure)) => Err(failure),
    }
}

/// `run`, with every run of a command line or a probe around the hosts taking `by`.
pub fn run_with_slow_probes(scenario: &Scenario, by: Duration) -> Result<Outcome, ScenarioError> {
    match run_inner(scenario, None, |_| {}, Slowness { probe: Some(by), ..Slowness::default() })? {
        (outcome, None) => Ok(outcome),
        (_, Some(failure)) => Err(failure),
    }
}

/// `run`, with the daemon's first sample of the Mac taking `by` of real time.
pub fn run_with_slow_first_sample(scenario: &Scenario, by: Duration) -> Result<Outcome, ScenarioError> {
    match run_inner(scenario, None, |_| {}, Slowness { first_sample: Some(by), ..Slowness::default() })? {
        (outcome, None) => Ok(outcome),
        (_, Some(failure)) => Err(failure),
    }
}

/// `run`, with every run of a command line or a probe around the Claude hosts starting `by` after
/// the daemon submitted the blocking job that runs it.
pub fn run_with_late_probes(scenario: &Scenario, by: Duration) -> Result<Outcome, ScenarioError> {
    match run_inner(scenario, None, |_| {}, Slowness { probe_late: Some(by), ..Slowness::default() })? {
        (outcome, None) => Ok(outcome),
        (_, Some(failure)) => Err(failure),
    }
}

/// How slow, in real time, the Claude hosts of a run are.
#[derive(Clone, Copy, Default)]
struct Slowness {
    exit: Option<Duration>,
    start: Option<(Duration, u64)>,
    probe: Option<Duration>,
    probe_late: Option<Duration>,
    first_sample: Option<Duration>,
}

fn run_inner(
    scenario: &Scenario,
    accepted: Option<&Path>,
    probe: impl FnOnce(&Probe),
    slowness: Slowness,
) -> Result<(Outcome, Option<ScenarioError>), ScenarioError> {
    let hosts = Hosts::default();
    let _ending = Ending(hosts.clone());
    if std::env::var("TZ").as_deref() != Ok("UTC") {
        return Err(ScenarioError::Invalid("scenarios run with TZ=UTC: the views show local time, which differs from Mac to Mac".into()));
    }
    let leaks = Arc::new(Mutex::new(Vec::new()));
    let world = short_root()?;
    let programs = Box::new(move |run: &Run<'_>| scenario_mac(run, &world));
    let isolation = Isolation::new(leaks.clone(), Mac { account: "Ana".into(), computer: "Ana's Mac".into(), programs });
    let for_threads = isolation.clone();
    let runtime = alondra_core::clock::VirtualRuntime::with_thread_start(EPOCH_MILLIS, move || std::mem::forget(for_threads.enter()))
        .map_err(|error| ScenarioError::Invalid(error.to_string()))?;
    let _entered = isolation.enter();
    runtime.block_on(execute(scenario, accepted, Launched { leaks, hosts, probe }, slowness))
}

/// What the run hands the daemon it assembles: where leaks go, the hosts to end, and the probe.
struct Launched<P> {
    leaks: Arc<Mutex<Vec<String>>>,
    hosts: Hosts,
    probe: P,
}

/// The scenario's Mac runs nothing but the commands its nodes hand Alondra, which the scenario plays
/// itself, and `git`. `git` on a repository the scenario made in `world`,
/// the test's own temporary folder, runs; `git` in a folder that is in no repository answers as git does there, as on a checkout
/// the scenario only names. It has no worktree volume: listing its volumes gives none. Any other
/// program, or `git` on a repository outside `world`, is a leak.
fn scenario_mac(run: &Run<'_>, world: &Path) -> Reply {
    use std::os::unix::process::ExitStatusExt as _;
    if crate::fake_command::is_one(run.program, &run.args) {
        return Reply::Runs;
    }
    if run.program == alondra_core::worktree_volume::DISKUTIL && run.args == ["apfs", "list", "-plist"] {
        return Reply::Gives(std::process::Output {
            status: std::process::ExitStatus::from_raw(1 << 8),
            stdout: Vec::new(),
            stderr: Vec::new(),
        });
    }
    if run.program != "git" {
        return Reply::Refuses;
    }
    let named = run.args.windows(2).find(|pair| pair[0] == "-C").map(|pair| Path::new(pair[1]));
    let Some(folder) = named.or(run.dir) else { return Reply::Refuses };
    let repository = |folder: &Path| folder.join("HEAD").is_file() || folder.join(".git").join("HEAD").is_file() || folder.join(".git").is_file();
    match folder.ancestors().find(|folder| repository(folder)) {
        Some(_) if folder.starts_with(world) => Reply::Runs,
        Some(_) => Reply::Refuses,
        None => Reply::Gives(std::process::Output {
            status: std::process::ExitStatus::from_raw(128 << 8),
            stdout: Vec::new(),
            stderr: b"fatal: not a git repository (or any of the parent directories): .git\n".to_vec(),
        }),
    }
}

/// 2026-11-15 09:00 UTC: every scenario starts at the same instant.
const EPOCH_MILLIS: i64 = 1_794_733_200_000;

/// The stand-in for the provider's host: what it saw, and how much it is still moving.
struct Peer {
    seen: Arc<Mutex<Seen>>,
    activity: Activity,
    hosts: usize,
    /// What starts the provider's hosts, and the provider: a daemon that starts over takes them up.
    launcher: Launcher,
    provider: alondra_core::accounts::Provider,
}

/// Only a hang ends a wait for the hosts: a run whose hosts stop short of their transcripts fails
/// naming what is left, instead of waiting for the test's own limit.
const WATCHDOG: Duration = Duration::from_secs(120);

/// Real time a wait for calm may last with nothing of the daemon moving: it watches for a hang,
/// never decides that the daemon is calm. A daemon whose work keeps starting and ending, however
/// slowly on a loaded Mac, is waited for, and so is one whose threads or hosts' processes still wait
/// for a core; one that stopped ends the run with what is left.
const PATIENCE: Duration = Duration::from_secs(20);

/// [`PATIENCE`] on this Mac as it is loaded now: the same while it has cores to spare, longer by the
/// threads waiting for each core (`cores::patience_under`).
fn patience() -> Duration {
    crate::cores::patience_under(PATIENCE, crate::cores::load_per_core())
}
/// How often the daemon samples the Mac and the accounts' usage for the gauges the apps show: by
/// then a scenario has started.
const MACHINE_SAMPLE: Duration = Duration::from_secs(10);
struct Context<'a> {
    /// What the daemon logged since the run began.
    daemon_log: alondra_core::run_log::RunLog,
    peer: Option<Peer>,
    scenario: &'a Scenario,
    accepted: Option<&'a Path>,
    config: alondra_core::config::Config,
    /// Holds the daemon's port for the whole scenario, restarts included.
    reserved: std::net::TcpListener,
    /// How many nodes the user lets work at once, a setting every daemon of the case keeps.
    node_limit: Option<u32>,
    /// The home the phone kept on its screen, as the case's last `keep_home` read it.
    kept_home: Option<Value>,
    /// The provider of the Claude nodes, when the case runs any.
    claude: Option<ClaudeEdge>,
    mac: CalmMac,
    daemon: Option<Assembled>,
    github: Arc<GithubWorld>,
    pushes: RecordedPushes,
    leaks: Arc<Mutex<Vec<String>>>,
    phone: Phone,
    heads: BTreeMap<u64, String>,
    advanced: std::collections::BTreeSet<u64>,
    /// What the daemon said when it last refused a command of a node.
    refusal: Option<String>,
    /// The capability the daemon issued to each task's node, by task.
    capabilities: BTreeMap<String, String>,
    /// The inputs the user's messages became, by task, in the order the user wrote them.
    told: BTreeMap<String, std::collections::VecDeque<(String, String)>>,
    request: Option<String>,
    /// The worktree each task has on disk, by task.
    worktrees: BTreeMap<String, PathBuf>,
    /// The bare repository the repository of each task pushes to, by task, when it has one.
    origins: BTreeMap<String, PathBuf>,
    /// The worktree each task opened of another repository, by task and repository.
    others: BTreeMap<(String, String), PathBuf>,
    /// The worktrees another program added that no task records, by name.
    unrecorded: BTreeMap<String, PathBuf>,
    /// The repository of each pull request opened in another repository than the scenario's.
    pr_repositories: BTreeMap<u64, String>,
    commands: u64,
    /// The cards the user has open, each with the view that showed it and its reply.
    opened: BTreeMap<String, (Value, Value)>,
    spent: Duration,
    budget: Duration,
    outcome: Outcome,
}

async fn execute(
    scenario: &Scenario,
    accepted: Option<&Path>,
    launched: Launched<impl FnOnce(&Probe)>,
    slowness: Slowness,
) -> Result<(Outcome, Option<ScenarioError>), ScenarioError> {
    let Launched { leaks, hosts, probe } = launched;
    // Tokio jumps a paused clock to its next timer whenever the runtime waits, as it does on a view
    // read over HTTP, unless a blocking task runs: one runs for the whole scenario, so virtual time
    // moves only when a step moves it.
    let assembling = Instant::now();
    let daemon_log = alondra_core::run_log::record_run();
    let (thaw, frozen) = std::sync::mpsc::channel::<()>();
    let freeze = alondra_core::clock::spawn_blocking_unwatched(move || frozen.recv().ok());
    let budget = parse_duration(&scenario.max_virtual)?;
    let home = tempfile::Builder::new().prefix("sc-").tempdir_in(short_root()?).map_err(|error| ScenarioError::Invalid(error.to_string()))?;
    let invalid = |error: &dyn std::fmt::Display| ScenarioError::Invalid(error.to_string());
    let reserved = std::net::TcpListener::bind("127.0.0.1:0").map_err(|e| invalid(&e))?;
    let port = reserved.local_addr().map_err(|e| invalid(&e))?.port();
    let mut config = alondra_core::config::Config::resolve(
        home.path().canonicalize().map_err(|e| invalid(&e))?.join("home"),
        &alondra_core::config::FileConfig::default(),
        |_| None,
        || Some("Ana".to_owned()),
    );
    std::fs::create_dir_all(&config.home).map_err(|e| invalid(&e))?;
    config.port = port;
    config.listen = [127, 0, 0, 1].into();
    config.wake = false;
    config.auto_update = false;
    config.fast_timing = true;
    config.sandbox = false;
    config.private_names = Vec::new();

    let github = Arc::new(GithubWorld::new());
    let pushes = RecordedPushes::default();
    let native = native_transcripts(scenario)?;
    write_accounts(&config.home, &scenario.world.accounts, !scenario.world.separate_conversations, scenario.world.moving).map_err(|e| invalid(&e))?;
    let mut claude = None;
    let mut startup_probe = None;
    let (launcher, backend, peer) = if let Some((provider, transcripts)) = &native {
        let case = scenario.case.as_deref().ok_or_else(|| ScenarioError::Invalid("a step that starts a provider reads the transcripts of its case".into()))?;
        let mut peer = match provider {
            alondra_core::accounts::Provider::Claude => crate::claude_peer::launcher(case, transcripts)?,
            alondra_core::accounts::Provider::Antigravity => {
                let without: Vec<String> = scenario.steps.iter().filter_map(|step| match step { Step::AntigravityNode { without_tools, .. } => Some(without_tools), _ => None }).flatten().cloned().collect();
                crate::antigravity_peer::launcher(case, transcripts, &without, ([127, 0, 0, 1], port).into())?
            }
            _ => crate::codex_peer::launcher(case, transcripts)?,
        };
        peer.hosts = hosts.clone();
        peer.probe_takes = slowness.probe.unwrap_or_default();
        let (seen, activity) = (peer.seen.clone(), peer.activity.clone());
        let launcher = Launcher::new(peer);
        let backend = native_backend(&config.home, *provider).map_err(|e| invalid(&e))?;
        (launcher.clone(), Backend::Given(Some(backend)), Some(Peer { seen, activity, hosts: transcripts.len(), launcher, provider: *provider }))
    } else {
        let edge = ClaudeEdge::new(&config.home, leaks.clone()).ending_with(hosts.clone());
        edge.set_context_window(scenario.world.context_window);
        if let Some(by) = slowness.exit {
            edge.set_slow_exit(by);
        }
        if let Some(by) = slowness.probe {
            edge.set_slow_probe(by);
        }
        if let Some(by) = slowness.probe_late {
            edge.set_late_probe(by);
        }
        if let Some((by, io_timeout_seconds)) = slowness.start {
            edge.set_slow_start(by);
            edge.set_io_timeout(io_timeout_seconds);
        }
        startup_probe = Some(edge.hold_startup_probe());
        let launcher = Launcher::new(edge.clone());
        let backend = claude_backend(&config.home, &scenario.world.release, edge.io_timeout_seconds()).map_err(|e| invalid(&e))?;
        claude = Some(edge);
        (launcher, Backend::Given(Some(backend)), None)
    };
    probe(&Probe { launcher: &launcher, hosts });
    let mac = CalmMac::default();
    if let Some(by) = slowness.first_sample {
        mac.slow_first_sample(by);
    }
    let user_home = user_home_of(&config.home);
    make_checkout(&user_home, &scenario.world.repository).map_err(|e| invalid(&e))?;
    github.set_repository(&scenario.world.repository);
    if scenario.world.squash_merges {
        github.squash_on_merge();
    }
    let orchestrator = scenario.world.orchestrator.then(|| orchestrator_home(&config.home));
    let seams = seams_of(&github, &pushes, &mac, launcher, backend, &leaks, user_home, reserved.try_clone().map_err(|e| invalid(&e))?, orchestrator);
    alondrad::scenario_phone::prepare(&config.home).map_err(|e| invalid(&format!("{e:#}")))?;
    let domain = crate::engine::open(&config.home).map_err(|e| invalid(&format!("{e:#}")))?;
    let daemon = assemble::start_over(&config, domain, seams).await.map_err(|e| invalid(&format!("{e:#}")))?;
    if scenario.world.start_watch {
        watch_starts(&daemon, &config.home);
    }
    let phone = Phone::pair(&daemon, std::net::SocketAddr::new(config.listen, config.port)).map_err(|e| invalid(&e))?;
    if claude.is_none() {
        first_look_told(&daemon).await?;
    }
    let destination = alondrad::scenario_phone::Phone::new(phone.device(), PHONE_SECRET).map_err(|e| invalid(&format!("{e:#}")))?;
    daemon.register_phone_push(&destination, PUSH_DESTINATION).await.map_err(|e| invalid(&format!("{e:#}")))?;
    let mut context = Context {
        daemon_log,
        peer,
        scenario,
        accepted,
        config,
        reserved,
        node_limit: None,
        kept_home: None,
        claude,
        mac,
        daemon: Some(daemon),
        github,
        pushes,
        leaks,
        phone,
        heads: BTreeMap::new(),
        advanced: std::collections::BTreeSet::new(),
        refusal: None,
        capabilities: BTreeMap::new(),
        told: BTreeMap::new(),
        request: None,
        worktrees: BTreeMap::new(),
        origins: BTreeMap::new(),
        others: BTreeMap::new(),
        unrecorded: BTreeMap::new(),
        pr_repositories: BTreeMap::new(),
        commands: 0,
        opened: BTreeMap::new(),
        spent: Duration::ZERO,
        budget,
        outcome: Outcome { checkpoints: Vec::new(), timings: Timings::default() },
    };
    context.outcome.timings.assembled(assembling);
    let warming = Instant::now();
    let checked = context.accounts_checked().await;
    context.outcome.timings.accounts_checked(warming);
    drop(startup_probe);
    let result = match checked {
        Ok(()) => steps(&mut context).await,
        Err(error) => Err(error),
    };
    let tearing_down = Instant::now();
    drop(thaw);
    freeze.await.ok();
    if let Some(daemon) = &context.daemon {
        daemon.tasks.abort();
        let domain = daemon.domain.clone();
        alondra_core::clock::spawn_blocking_unwatched(move || domain.stop_sdk_owners()).await.ok();
    }
    if let Some(edge) = &context.claude {
        edge.end_all();
    }
    drop(home);
    context.outcome.timings.torn_down(tearing_down);
    Ok((context.outcome, result.err()))
}

/// The hosts a transcript plays answer no probe, so the daemon's first look at the accounts finds none
/// signed in and tells every phone. The scenario's phone registers for pushes once that was said: its
/// first checkpoint reads the same however late the look ends.
async fn first_look_told(daemon: &assemble::Assembled) -> Result<(), ScenarioError> {
    let domain = daemon.domain.clone();
    if !within_patience(move || alondra_daemon_engine::accounts::require_initial_check(&*domain).is_ok()).await {
        return Err(ScenarioError::Invalid("the daemon never finished its first look at the accounts".into()));
    }
    Context::threads_rest().await
}

/// Whether `done` holds before the patience ends, looked at in the runtime's blocking pool, which
/// keeps the clock where it is.
async fn within_patience(done: impl Fn() -> bool + Send + 'static) -> bool {
    let patience = patience();
    alondra_core::clock::spawn_blocking_unwatched(move || {
        for _ in 0..patience.as_millis() / 2 {
            if done() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        done()
    })
    .await
    .unwrap_or(false)
}

/// Runs the daemon's watch over starts that went wrong after every change of the domain, as the
/// loop of automatic launches runs it on a Mac.
fn watch_starts(daemon: &assemble::Assembled, home: &Path) {
    let domain = daemon.domain.clone();
    let home = home.to_owned();
    daemon.tasks.spawn(async move {
        let mut changed = domain.subscribe();
        loop {
            if let Err(error) = alondra_engine_sdk::start_retries::react(&*domain, &home).await {
                alondra_core::run_log::line(format_args!("the scenario's watch over starts failed: {error:#}"));
            }
            if changed.changed().await.is_err() {
                return;
            }
        }
    });
}

/// The home of the scenario's user, beside the daemon's: its projects are what the daemon sweeps.
fn user_home_of(daemon_home: &Path) -> std::path::PathBuf {
    daemon_home.parent().unwrap_or(daemon_home).join("user")
}

/// A checkout of `repository` in the user's projects folder, whose origin is that repository.
fn make_checkout(user_home: &Path, repository: &str) -> Result<(), String> {
    let name = repository.rsplit('/').next().unwrap_or(repository);
    let git = user_home.join("Projects").join(name).join(".git");
    std::fs::create_dir_all(&git).map_err(|e| e.to_string())?;
    std::fs::write(git.join("config"), format!("[remote \"origin\"]\n\turl = https://github.com/{repository}.git\n")).map_err(|e| e.to_string())
}

fn seams_of(github: &Arc<GithubWorld>, pushes: &RecordedPushes, mac: &CalmMac, launcher: Launcher, backend: Backend, leaks: &Arc<Mutex<Vec<String>>>, user_home: std::path::PathBuf, listener: std::net::TcpListener, orchestrator: Option<std::path::PathBuf>) -> Seams {
    Seams {
        github: GithubSeams::of(github.clone()),
        push: Pushes::new(pushes.clone()),
        machine: Some(Arc::new(mac.clone())),
        machine_published: Some({
            let publication = mac.1.clone();
            Arc::new(move || publication.publish())
        }),
        launcher: Launcher::new(crate::reports_cli::ReportsCli { inner: launcher, leaks: leaks.clone() }),
        backend,
        world: assemble::World::Isolated,
        own_cli: Some(crate::reports_cli::SCENARIO_CLI.into()),
        user_home,
        listener: Some(listener),
        orchestrator,
    }
}

async fn steps(context: &mut Context<'_>) -> Result<(), ScenarioError> {
    for (index, step) in context.scenario.steps.iter().enumerate() {
        let started = Instant::now();
        let carried = carry_out(context, index, step).await;
        context.outcome.timings.stepped(timing::kind(step), started);
        carried?;
    }
    Ok(())
}

async fn carry_out(context: &mut Context<'_>, index: usize, step: &Step) -> Result<(), ScenarioError> {
    let waited = context.hosts_waiting_for(&step.name());
    context.step(index, step).await?;
    context.release_hosts(&step.name(), &waited);
    if context.daemon.is_some() {
        context.settle().await?;
    }
    context.peer_failure()?;
    if let Some(what) = context.leaks.lock().unwrap_or_else(std::sync::PoisonError::into_inner).first() {
        return Err(ScenarioError::Leak(what.clone()));
    }
    Ok(())
}

/// Claude's own folder of a daemon that runs the orchestrator, with Alondra's plugins registered.
fn orchestrator_home(home: &Path) -> std::path::PathBuf {
    alondra_engine_orchestrator::domain_orchestrator::testing::registered_plugins(home)
}

/// The key file of the Antigravity account `key`, as saving it in Accounts writes it.
fn write_key(home: &Path, key: &alondra_core::accounts::AccountKey, secret: &str) -> Result<(), String> {
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
    let folder = alondra_core::accounts::provider_folder(home, key).ok_or("the account has no folder of its own")?;
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&folder).map_err(|error| error.to_string())?;
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(folder.join(alondra_core::antigravity_account::KEY_FILE)).map_err(|error| error.to_string())?;
    std::io::Write::write_all(&mut file, secret.as_bytes()).map_err(|error| error.to_string())
}

/// The provider of the scenario's `claude_node`, `codex_node` or `antigravity_node` steps, and the transcripts of
/// every host they start, in order: one provider's peer plays them all.
fn native_transcripts(scenario: &Scenario) -> Result<Option<(alondra_core::accounts::Provider, Vec<String>)>, ScenarioError> {
    use alondra_core::accounts::Provider;
    let mut native: Option<(Provider, Vec<String>)> = None;
    for step in &scenario.steps {
        let (provider, transcripts) = match step {
            Step::ClaudeNode { transcripts, .. } => (Provider::Claude, transcripts),
            Step::CodexNode { transcripts, .. } => (Provider::Codex, transcripts),
            Step::AntigravityNode { transcripts, .. } => (Provider::Antigravity, transcripts),
            _ => continue,
        };
        let (known, all) = native.get_or_insert_with(|| (provider, Vec::new()));
        if *known != provider {
            return Err(ScenarioError::Invalid("a scenario plays the hosts of one provider: its `claude_node`, `codex_node` or `antigravity_node` steps name one, never two".into()));
        }
        all.extend(transcripts.iter().cloned());
    }
    Ok(native)
}

fn runs_on_a_native(scenario: &Scenario, task: &str) -> bool {
    scenario.steps.iter().any(|step| matches!(step, Step::ClaudeNode { task: named, .. } | Step::CodexNode { task: named, .. } | Step::AntigravityNode { task: named, .. } if named == task))
}

/// The test's own folder short enough for a host's socket to live deep inside it, which the test
/// wrapper makes: never a shared one.
fn short_root() -> Result<std::path::PathBuf, ScenarioError> {
    let temporary = std::env::var_os("ALONDRA_SHORT_TMPDIR").or_else(|| std::env::var_os("TMPDIR")).map(std::path::PathBuf::from).and_then(|path| path.canonicalize().ok());
    match temporary {
        Some(root) if root.as_os_str().len() <= 32 => Ok(root),
        _ => Err(ScenarioError::Invalid("scenarios need a short temporary folder for host sockets: run them through Bazel, whose test wrapper makes one in ALONDRA_SHORT_TMPDIR".into())),
    }
}

fn native_backend(home: &Path, provider: alondra_core::accounts::Provider) -> Result<alondra_engine_sdk::sdk_owner::backend::SdkBackend, String> {
    sdk_backend(home, provider, provider.as_str(), &alondra_engine_sdk::sdk_owner::backend::this_release())
}

/// The backend of a daemon whose Claude nodes run `release`.
fn claude_backend(home: &Path, release: &str, io_timeout_seconds: u64) -> Result<alondra_engine_sdk::sdk_owner::backend::SdkBackend, String> {
    sdk_backend(home, alondra_core::accounts::Provider::Claude, "claude", release).map(|backend| alondra_engine_sdk::sdk_owner::backend::SdkBackend { io_timeout_seconds, ..backend })
}

/// The backend of a daemon: three files that stand where the
/// host and the native executable stand, named by their digests as a real configuration names them.
/// Each release installs its own host, so the files of two releases differ.
fn sdk_backend(
    home: &Path,
    provider: alondra_core::accounts::Provider,
    name: &str,
    release: &str,
) -> Result<alondra_engine_sdk::sdk_owner::backend::SdkBackend, String> {
    use alondra_engine_sdk::sdk_owner::backend::{SdkBackend, digest};
    let file = |kind: &str| -> Result<(std::path::PathBuf, String), String> {
        let path = home.join(format!("{name}-{kind}-{release}"));
        std::fs::write(&path, format!("{name} {kind} {release}")).map_err(|e| e.to_string())?;
        let sha = digest(&path).map_err(|e| format!("{e:#}"))?;
        Ok((path, sha))
    };
    let ((node, node_sha256), (native, native_sha256)) = (file("host")?, file("native")?);
    let environment = BTreeMap::from([("HOME".to_owned(), home.display().to_string()), ("PATH".to_owned(), "/usr/bin:/bin".to_owned())]);
    Ok(SdkBackend {
        provider,
        origin: None,
        host: node.clone(),
        host_sha256: node_sha256.clone(),
        node,
        node_sha256,
        native,
        native_sha256,
        host_environment: environment.clone(),
        native_environment: environment,
        confinement: None,
        state_root: home.join("sdk"),
        io_timeout_seconds: 30,
        installed_native: false,
        release: release.to_owned(),
    })
}

/// The accounts of the scenario's world, as the user set them up in Settings: each but the
/// default one has its own folder for Claude's configuration.
/// Registers the Claude `accounts`, each with a folder of its own; with `shared`, every folder
/// reads the conversations of Claude's own, in the HOME the hosts run in; with `moving`, the user
/// turned on moving a node to another account when its own runs out.
fn write_accounts(home: &Path, accounts: &[String], shared: bool, moving: bool) -> Result<(), String> {
    use alondra_core::accounts::{AccountId, AccountsConfig, Provider, ProviderAccount};
    let mut settings = AccountsConfig::fresh();
    settings.connect(Provider::Claude);
    settings.distribution.move_when_exhausted = moving;
    let conversations = home.join(".claude").join("projects");
    std::fs::create_dir_all(&conversations).map_err(|e| e.to_string())?;
    for id in accounts {
        let id = AccountId::parse(id)?;
        if let Some(folder) = alondra_core::accounts::folder(home, &id) {
            std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
            if shared {
                std::os::unix::fs::symlink(&conversations, folder.join("projects")).map_err(|e| e.to_string())?;
            }
        }
        let mut name = id.as_str().to_owned();
        name[..1].make_ascii_uppercase();
        settings.claude.push(ProviderAccount { id, name, enabled: true, billing: Default::default() });
    }
    std::fs::write(alondra_core::options::path_in(home), settings.to_toml()).map_err(|e| e.to_string())
}

/// What Claude writes in the folder of `account` when its session works: when it did.
fn record_session(home: &Path, account: &str) -> Result<(), String> {
    let id = alondra_core::accounts::AccountId::parse(account)?;
    let record = alondra_core::claude_account::settings_file(alondra_core::accounts::folder(home, &id).as_deref(), home);
    let worked = json!({"oauthAccount": {"emailAddress": format!("{account}@example.com"), "profileFetchedAt": alondra_core::now_millis()}});
    std::fs::write(record, worked.to_string()).map_err(|e| e.to_string())
}

fn agent_of(task: &str) -> String {
    format!("agent-{task}")
}


impl Context<'_> {
    fn daemon(&self) -> &Assembled {
        self.daemon.as_ref().expect("a daemon is assembled between steps")
    }

    /// The id the daemon gives the scenario's PR `number`: its host, repository and number.
    fn pr_id(&self, number: u64) -> alondra_domain_model::PrId {
        let repository = self.pr_repositories.get(&number).unwrap_or(&self.scenario.world.repository);
        alondra_domain_model::hosted_pr_id(REPOSITORY_HOST, repository, number)
    }

    /// The open records of pull request `number` the task holds besides the first, with their
    /// heads: the delivery names those, as the node's `pull_request` target does.
    fn later_records(&self, index: usize, task: &str, number: u64) -> Result<Vec<(alondra_domain_model::PrId, String)>, ScenarioError> {
        let state = self.daemon().domain.state().map_err(|e| Self::failed(index, e))?;
        let Some(task) = state.tasks.get(&task.into()) else { return Ok(Vec::new()) };
        let first = self.pr_id(number);
        Ok(state.open_prs(task).filter(|pr| pr.number == number && pr.id != first).map(|pr| (pr.id.clone(), pr.head.clone())).collect())
    }

    /// The subject a case names a card by: `pr7` stands for the card of the scenario's PR 7.
    fn subject(&self, named: &str) -> String {
        match named.strip_prefix("pr").and_then(|number| number.parse().ok()) {
            Some(number) => self.pr_id(number).0,
            None => named.to_owned(),
        }
    }

    fn role_of(&self, task: &str) -> Result<Option<alondra_domain_model::ExecutionRole>, ScenarioError> {
        let state = self.daemon().domain.state().map_err(|e| Self::failed(0, e))?;
        Ok(state.tasks.get(&task.into()).filter(|task| task.stages.staged).and_then(|task| task.stages.role()))
    }

    fn failed(index: usize, reason: impl std::fmt::Display) -> ScenarioError {
        ScenarioError::Step { index, reason: reason.to_string() }
    }

    fn head(&self, index: usize, number: u64) -> Result<String, ScenarioError> {
        self.heads.get(&number).cloned().ok_or_else(|| Self::failed(index, format!("PR {number} was not opened on GitHub before")))
    }

    /// Runs a command as `actor`; a revision that moved under it is read again.
    fn command(&mut self, index: usize, actor: Actor, command: Command) -> Result<(), ScenarioError> {
        self.commands += 1;
        let id = format!("scenario-{}", self.commands);
        let mut last = String::new();
        for _ in 0..8 {
            let state = self.daemon().domain.state().map_err(|e| Self::failed(index, e))?;
            let envelope = CommandEnvelope {
                protocol_version: PROTOCOL_VERSION,
                data_epoch: state.data_epoch.clone(),
                command_id: id.clone().into(),
                expected_revision: state.revision,
                command: command.clone(),
            };
            match self.daemon().domain.execute(&actor, &envelope, None, || Ok(())) {
                Ok(_) => return Ok(()),
                Err(error) => last = error.to_string(),
            }
        }
        Err(Self::failed(index, format!("the domain refused {command:?}: {last}")))
    }

    /// Runs `command` once: the domain accepts it, or refuses it with the code `refused` names.
    fn refusable(&mut self, index: usize, actor: Actor, refused: Option<&str>, command: Command) -> Result<(), ScenarioError> {
        let Some(wanted) = refused else { return self.command(index, actor, command) };
        self.commands += 1;
        let state = self.daemon().domain.state().map_err(|e| Self::failed(index, e))?;
        let envelope = CommandEnvelope {
            protocol_version: PROTOCOL_VERSION, data_epoch: state.data_epoch.clone(),
            command_id: format!("scenario-{}", self.commands).into(), expected_revision: state.revision, command,
        };
        match self.daemon().domain.execute(&actor, &envelope, None, || Ok(())) {
            Err(alondra_engine_ports::journal::StoreError::Domain(error)) if error.code == wanted => Ok(()),
            Err(error) => Err(Self::failed(index, format!("the domain refused it with {error}; the case expects {wanted}"))),
            Ok(_) => Err(Self::failed(index, format!("the domain accepted it; the case expects it refused with {wanted}"))),
        }
    }

    async fn step(&mut self, index: usize, step: &Step) -> Result<(), ScenarioError> {
        let orchestrator = || Actor::Orchestrator { generation: 0 };
        match step {
            Step::Request { text, task, title } => {
                self.command(index, Actor::System, Command::RegisterAgent { agent_id: agent_of(task).into(), name: task.clone(), at: 0 })?;
                let request = self.new_request(index, text).await?;
                self.command(index, orchestrator(), Command::TitleRequest { request_id: request.clone().into(), title: title.clone() })?;
                self.request = Some(request);
                self.create_task(index, task, title, None, &[], None)?;
            }
            Step::NewRequest { text } => {
                self.request = Some(self.new_request(index, text).await?);
            }
            Step::OrchestratorBroken { broken } => {
                self.edge(index)?.orchestrator().mark(broken.then_some("fixture:exit-before-init"));
            }
            Step::Task { id, title, stack_on, after, continues } => {
                self.command(index, Actor::System, Command::RegisterAgent { agent_id: agent_of(id).into(), name: id.clone(), at: 0 })?;
                let stack = match stack_on {
                    Some(on) => Some(StackDependency {
                        upstream_task: on.upstream.clone().into(),
                        presentation_id: on.presentation.clone().into(),
                        pr_id: self.pr_id(on.pr),
                        head: self.head(index, on.pr)?,
                    }),
                    None => None,
                };
                self.create_task(index, id, title, stack, after, continues.as_deref())?;
            }
            Step::OrchestratorCancel { task, reason, refused } => {
                self.refusable(index, orchestrator(), refused.as_deref(), Command::CancelTask { task_id: task.clone().into(), reason: reason.clone() })?;
                self.settle().await?;
            }
            Step::OrchestratorDependencies { task, on, reason } => {
                self.command(index, orchestrator(), Command::SetDependencies {
                    task_id: task.clone().into(), dependencies: on.iter().map(|id| id.clone().into()).collect(), stack: None, reason: reason.clone(),
                })?;
                self.settle().await?;
            }
            Step::WaitForTasks { task, on, refused } => {
                self.node_command_with(index, task, "PUT", &format!("/tasks/{task}/task-wait"), refused.as_deref(), Command::WaitForTasks {
                    task_id: task.clone().into(), tasks: on.iter().map(|id| id.clone().into()).collect(),
                }).await?;
                self.settle().await?;
            }
            Step::OrchestratorAssign { task, refused } => {
                let agent = format!("{}-again", agent_of(task));
                self.command(index, Actor::System, Command::RegisterAgent { agent_id: agent.clone().into(), name: agent.clone(), at: 0 })?;
                self.refusable(index, orchestrator(), refused.as_deref(), Command::AssignTask { task_id: task.clone().into(), agent_id: agent.into(), model: None })?;
                self.settle().await?;
            }
            Step::RegisterPr { task, number, repository, worktree } => {
                let head = self.head(index, *number)?;
                let repository = repository.clone().or_else(|| self.pr_repositories.get(number).cloned()).unwrap_or_else(|| self.scenario.world.repository.clone());
                let (branch, worktree) = if *worktree {
                    let top = self.others.get(&(task.clone(), repository.clone())).cloned()
                        .ok_or_else(|| Self::failed(index, format!("task {task} made no worktree of {repository}")))?;
                    let branch = git_output(&top, &["symbolic-ref", "--short", "HEAD"]).map_err(|e| Self::failed(index, e))?;
                    (Some(branch), Some(top.display().to_string()))
                } else {
                    (None, None)
                };
                self.node_command(index, task, &format!("/tasks/{task}/pull-requests"), None, Command::RegisterPr {
                    task_id: task.clone().into(),
                    pr_id: alondra_domain_model::hosted_pr_id(REPOSITORY_HOST, &repository, *number),
                    host: REPOSITORY_HOST.into(),
                    repository,
                    number: *number,
                    head,
                    base: match self.pr_repositories.get(number) {
                        Some(other) => self.github.base_in(other, *number),
                        None => self.github.base_of(*number),
                    },
                    allowed_methods: vec![MergeMethod::Squash, MergeMethod::Merge], branch, worktree,
                }).await?;
            }
            Step::Present { task, id, prs, text, body, refused, attachments, scenarios, links, says, omits, naming_head, own_decisions, unsaid } => {
                let validator = self.role_of(task)? == Some(alondra_domain_model::ExecutionRole::Validator);
                let own_decisions = (!unsaid && !validator).then(|| own_decisions.clone());
                let mut targets = Vec::new();
                for number in prs {
                    let records = self.later_records(index, task, *number)?;
                    if records.is_empty() {
                        let head = if self.origins.contains_key(task) || self.advanced.contains(number) { self.github.head_of(*number) } else { self.head(index, *number)? };
                        targets.push(DeliveryTarget::PullRequest { pr_id: self.pr_id(*number), head });
                    } else {
                        targets.extend(records.into_iter().map(|(pr_id, head)| DeliveryTarget::PullRequest { pr_id, head }));
                    }
                }
                if refused.is_none() {
                    self.read_without_specs(index, task, &targets)?;
                }
                targets.extend(text.iter().map(|text| DeliveryTarget::Text { text: text.clone() }));
                let evidence: Vec<alondra_domain_model::Evidence> = scenarios.iter()
                    .map(|scenario| alondra_domain_model::Evidence { kind: alondra_domain_model::EvidenceKind::Scenario, value: scenario.clone(), detail: None })
                    .chain(links.iter().map(|link| alondra_domain_model::Evidence { kind: alondra_domain_model::EvidenceKind::Link, value: link.clone(), detail: None })).collect();
                let attachments = attachments.iter().map(|path| self.attached(index, task, path)).collect::<Result<Vec<_>, _>>()?;
                self.node_command(index, task, &format!("/tasks/{task}/results"), refused.as_deref(), Command::PresentResult {
                    checklist: if evidence.is_empty() { Vec::new() } else { vec![alondra_domain_model::ChecklistMark { item: "1".into(), evidence }] },
                    attachments,
                    task_id: task.clone().into(),
                    interaction_id: id.clone().into(),
                    body: body.clone(),
                    targets,
                    is_final: true,
                    nothing_to_review: false,
                    card: CardSpec { own_decisions, summary: Some(Box::new(alondra_domain_model::spec_summary::SpecSummary::plain("The work is ready"))), ..CardSpec::delivery("Review the result", &[], true) },
                }).await?;
                let said = std::mem::take(&mut self.refusal).unwrap_or_default();
                let named = naming_head.map(|number| self.github.head_of(number));
                for wanted in says.iter().chain(&named) {
                    if !said.contains(wanted.as_str()) {
                        return Err(Self::failed(index, format!("the refusal does not say {wanted:?}: {said}")));
                    }
                }
                if let Some(unwanted) = omits.iter().find(|unwanted| said.contains(unwanted.as_str())) {
                    return Err(Self::failed(index, format!("the refusal says {unwanted:?}: {said}")));
                }
            }
            Step::Ask { task, id, title, body, replaces } => {
                let mut card = CardSpec::derived(CardKind::Provide, title);
                card.replaces = replaces.as_deref().map(Into::into);
                self.node_command(index, task, "/questions", None, Command::AskQuestion {
                    attachments: Vec::new(),
                    interaction_id: id.clone().into(),
                    scope: Scope::Task { task_id: task.clone().into() },
                    recipient: Recipient::User,
                    body: body.clone(),
                    blocking: true,
                    options: Vec::new(),
                    card,
                }).await?;
            }
            Step::StackReady { task, presentation, pr } => {
                let head = self.head(index, *pr)?;
                self.node_command(index, task, &format!("/tasks/{task}/stack-readiness"), None, Command::PublishStackReadiness {
                    task_id: task.clone().into(),
                    presentation_id: presentation.clone().into(),
                    pr_id: self.pr_id(*pr),
                    head,
                    ready: true,
                }).await?;
            }
            Step::ClaudeNode { task, .. } => self.start_native_node(index, task, alondra_core::accounts::Provider::Claude, None).await?,
            Step::CodexNode { task, .. } => self.start_native_node(index, task, alondra_core::accounts::Provider::Codex, None).await?,
            Step::AntigravityNode { task, key_account, .. } => self.start_native_node(index, task, alondra_core::accounts::Provider::Antigravity, key_account.as_deref()).await?,
            Step::SaveKey { account } => self.save_key(index, account).await?,
            Step::RefuseTurnEnd => alondra_daemon_engine::domain_store::refuse_next(alondra_daemon_engine::domain_store::Refuse::WholeTurnEnd),
            Step::OrchestratorTurnEnds { turns } => {
                let domain: &dyn alondra_engine_ports::Runtime = &*self.daemon().domain;
                for _ in 0..*turns {
                    {
                        let mut store = domain.store().lock().map_err(|error| ScenarioError::Invalid(error.to_string()))?;
                        let pending = store.pending_messages().map_err(|error| ScenarioError::Invalid(error.to_string()))?;
                        for message in pending.into_iter().filter(|message| message.recipient_kind == "orchestrator") {
                            if let Some(claim) = store.claim_message(message.id).map_err(|error| ScenarioError::Invalid(error.to_string()))? {
                                store.finish_message(claim.attempt_id, claim.version, alondra_core::delivery::State::Handed, None)
                                    .map_err(|error| ScenarioError::Invalid(error.to_string()))?;
                            }
                        }
                    }
                    alondra_engine_orchestrator::orchestrator_inbox::settle(domain);
                }
            }
            Step::Github(change) => match change {
                GithubChange::OpenPr { number, head, base, draft, repository: None } => {
                    let commit = self.github.open_pr(*number, head, base);
                    self.github.set_draft(*number, *draft);
                    self.heads.insert(*number, commit);
                }
                GithubChange::OpenPr { number, head, base, draft: _, repository: Some(repository) } => {
                    let worktree = self.others.iter().find(|((_, held), _)| held == repository).map(|(_, path)| path.clone())
                        .ok_or_else(|| Self::failed(index, format!("no task has a worktree of {repository}")))?;
                    let commit = git_output(&worktree, &["rev-parse", head]).map_err(|e| Self::failed(index, e))?;
                    self.github.open_pr_in_at(repository, *number, head, base, &commit);
                    self.pr_repositories.insert(*number, repository.clone());
                    self.heads.insert(*number, commit);
                }
                GithubChange::Advance { number } => {
                    self.github.set_head(*number, &format!("{:040x}", 0xad0000 + index));
                    self.advanced.insert(*number);
                }
                GithubChange::CheckOut { task, branch } => {
                    let dir = self.worktrees.get(task).ok_or_else(|| Self::failed(index, format!("task {task} has no worktree")))?;
                    self.github.check_out(dir, branch);
                }
                GithubChange::Describe { number, body } => self.github.set_body(*number, body),
                GithubChange::MarkReady { number } => self.github.set_draft(*number, false),
                GithubChange::MergeExternally { number } => self.github.merge_externally(*number),
                GithubChange::CloseExternally { number } => self.github.close_externally(*number),
                GithubChange::MoveRepository { to } => self.github.move_repository(&self.scenario.world.repository, to),
                GithubChange::ReuseName { repository, number, head, base } => {
                    self.github.reuse_name(repository);
                    let commit = self.github.open_pr_in(repository, *number, head, base);
                    if *repository == self.scenario.world.repository {
                        self.heads.insert(*number, commit);
                    }
                }
                GithubChange::RequireReview { number } => self.github.set_verdict(*number,
                    alondra_domain_model::MergeVerdict::Blocked { blockers: vec![alondra_domain_model::MergeBlocker::ReviewRequired] }),
                GithubChange::ApproveReview { number } => self.github.set_verdict(*number, alondra_domain_model::MergeVerdict::mergeable()),
                GithubChange::Computing { number } => {
                    self.github.set_merge_state(*number, alondra_engine_ports::github::MergeState::Computing);
                    self.github.set_verdict(*number, alondra_domain_model::MergeVerdict::Unknown);
                }
                GithubChange::Computed { number } => {
                    self.github.set_merge_state(*number, alondra_engine_ports::github::MergeState::Clean);
                    self.github.set_verdict(*number, alondra_domain_model::MergeVerdict::mergeable());
                }
                GithubChange::Conflict { number } => self.github.set_merge_state(*number, alondra_engine_ports::github::MergeState::Conflicting),
                GithubChange::Resolve { number } => self.github.set_merge_state(*number, alondra_engine_ports::github::MergeState::Clean),
                GithubChange::Checks { number, run, failed, required } => {
                    use alondra_engine_ports::github::Checks;
                    self.github.require_checks(*number, &required.iter().map(String::as_str).collect::<Vec<_>>());
                    self.github.set_checks(*number, match run {
                        ChecksState::Running => Checks::Pending,
                        ChecksState::Finished if failed.is_empty() => Checks::Passed,
                        ChecksState::Finished => Checks::Failed(failed.clone()),
                    });
                }
                GithubChange::RateLimit { lasts } => self.github.rate_limit(parse_duration(lasts)?),
                GithubChange::HoldGraphql { lasts } => self.github.hold_graphql(parse_duration(lasts)?),
            },
            Step::Press { presentation, action, text, screen } => self.press(index, presentation, action, text.as_deref(), screen.as_deref().unwrap_or("home")).await?,
            Step::Answer { card, option, text } => self.answer(index, card, option, text.as_deref()).await?,
            Step::KeepHome => self.kept_home = Some(self.view("home", "ios", "es").await?),
            Step::AnswerKept { card, option, stamp } => {
                let view = self.kept_home.clone().ok_or_else(|| Self::failed(index, "the phone kept no home: keep_home comes first"))?;
                let action = find_option(&view, card, option)
                    .ok_or_else(|| ScenarioError::ActionMissing { presentation: card.clone(), action: option.clone(), view: checkpoint::render(&view) })?;
                let (_, response) = self.post_action(index, &view, &action, json!({}), "ios", "es").await?;
                let answered = response.json();
                if response.status >= 300 || answered["outcome"] != "applied" || answered["stamp"] != stamp.as_str() {
                    return Err(ScenarioError::ActionRefused { action: option.clone(), code: response.status, body: response.body });
                }
                self.settle().await?;
            }
            Step::Inform { card, title, body } => {
                self.command(index, orchestrator(), Command::PublishInformation {
                    attachments: Vec::new(), interaction_id: card.clone().into(), scope: Scope::Orchestrator { request_id: None },
                    recipient: Recipient::User, body: body.clone(), card: CardSpec::new(CardKind::Know, title),
                })?;
                self.settle().await?;
            }
            Step::OrchestratorAction { task, card, title, refused } => {
                let mut spec = CardSpec::new(CardKind::Do, title).why("The task needs it");
                spec.verify = Some("The task's node checks it".into());
                self.refusable(index, orchestrator(), refused.as_deref(), Command::RequestAction {
                    attachments: Vec::new(), interaction_id: card.clone().into(), scope: Scope::Task { task_id: task.clone().into() },
                    recipient: Recipient::User, body: title.clone(), blocking: false,
                    options: vec![alondra_domain_model::QuestionOption { id: "done".into(), label: "Done".into(), description: None }], card: spec,
                })?;
                self.settle().await?;
            }
            Step::SettleStall { task, text, close, refused } => {
                let state = self.daemon().domain.state().map_err(|e| Self::failed(index, e))?;
                let task_id = alondra_domain_model::TaskId::from(task.as_str());
                let case_id = state.interactions.values()
                    .find(|i| alondra_domain_model::is_stall_case(i) && state.open(i) && i.scope == (Scope::Task { task_id: task_id.clone() }))
                    .map(|i| i.id.clone())
                    .ok_or_else(|| Self::failed(index, format!("no open case about the stopped node of {task}")))?;
                let outcome = match (text, close) {
                    (Some(text), None) => alondra_domain_model::StallOutcome::Instruct { text: text.clone() },
                    (None, Some(result)) => alondra_domain_model::StallOutcome::Close { result: result.clone() },
                    _ => return Err(Self::failed(index, "settle_stall takes either text or close")),
                };
                self.refusable(index, orchestrator(), refused.as_deref(), Command::SettleStall { case_id, task_id, outcome })?;
                self.settle().await?;
            }
            Step::OpenCard { card } => {
                let opened = self.replying(card).await?;
                self.opened.insert(card.clone(), opened);
            }
            Step::Reply { card, text, replaced_by } => {
                let (client, lang) = ("ios", "en");
                let (view, action) = match self.opened.remove(card) {
                    Some(opened) => opened,
                    None => self.replying(card).await?,
                };
                match replaced_by {
                    None => self.send_action(index, &view, &action, "reply", typed_input(Some(text)), client, lang).await.map(drop)?,
                    Some(newer) => {
                        let (_, response) = self.post_action(index, &view, &action, typed_input(Some(text)), client, lang).await?;
                        let answer = response.json();
                        if answer["outcome"] != "no_longer_available" || answer["replaced_by"] != newer.as_str() {
                            return Err(ScenarioError::ActionRefused { action: format!("reply to {card}, replaced by {newer}"), code: response.status, body: response.body });
                        }
                    }
                }
                self.settle().await?;
            }
            Step::Node { task, account, model, stages, in_worktree } => self.start_claude_node(index, task, account, model.as_deref(), *stages, *in_worktree).await?,
            Step::Conversation { task, tokens } => self.edge(index)?.set_conversation(task, *tokens),
            Step::Worktree { task, from: Some(other), .. } => {
                let path = self.worktrees.get(other).cloned().ok_or_else(|| Self::failed(index, format!("task {other} has no worktree")))?;
                self.command(index, Actor::System, Command::RecordTaskWorktree {
                    task_id: task.clone().into(), path: path.display().to_string(), origin: alondra_domain_model::WorktreeOrigin::Entered, branch: None,
                })?;
                self.worktrees.insert(task.clone(), path);
            }
            Step::Worktree { task, beside: Some(other), .. } => self.worktree_beside(index, task, other)?,
            Step::Worktree { task, files, outside_link, from: None, beside: None, base, images, ledger, origin } => {
                self.worktree(index, task, files, outside_link.as_deref(), base, *ledger, *origin)?;
                self.write_files(index, task, images)?;
            }
            Step::OtherRepository { task, repository, branch, base, files, made_by_node } => self.other_repository(index, task, repository, branch, base, files, !made_by_node)?,
            Step::ProposeSpecs { task, level, files, refused } => {
                let level = alondra_domain_model::SpecLevel::parse(level).ok_or_else(|| Self::failed(index, format!("{level} is not a level")))?;
                let files = files.iter().map(|file| alondra_domain_model::SpecFile { path: file.path.clone(), text: file.text.clone(), source: file.source.clone(), mockup: None }).collect();
                self.node_command(index, task, &format!("/tasks/{task}/specs"), refused.as_deref(), Command::ProposeSpecs {
                    task_id: task.clone().into(), level, files, check: Default::default(), summary: Some(alondra_domain_model::spec_summary::SpecSummary::plain("Refunds give back what is left")) }).await?;
                self.settle().await?;
            }
            Step::RequestSpecChange { task, reason } => {
                self.node_command(index, task, &format!("/tasks/{task}/spec-changes"), None, Command::RequestSpecChange { task_id: task.clone().into(), reason: reason.clone() }).await?;
                self.settle().await?;
            }
            Step::ReadyForValidation { task, refused, own_decisions, unsaid } => {
                self.node_command(index, task, &format!("/tasks/{task}/validation-ready"), refused.as_deref(), Command::ReadyForValidation {
                    pull_request: None, task_id: task.clone().into(), head: String::new(), items: vec![], scope: vec![], unpassed: vec![], own_decisions: (!unsaid).then(|| own_decisions.clone()), language: None
                }).await?;
                self.settle().await?;
            }
            Step::RecordValidation { task, subject, check, verdict, evidence, refused } => {
                let kind = alondra_domain_model::ValidationKind::parse(check).ok_or_else(|| Self::failed(index, format!("{check} is not a check")))?;
                let verdict = alondra_domain_model::ValidationVerdict::parse(verdict).ok_or_else(|| Self::failed(index, format!("{verdict} is not a verdict")))?;
                let judged = kind.judgment() || verdict == alondra_domain_model::ValidationVerdict::Incomplete;
                self.probata_judge(index, task, subject, kind, verdict)?;
                self.node_command(index, task, &format!("/tasks/{task}/validations"), refused.as_deref(), Command::RecordValidation {
                    task_id: task.clone().into(), subject: subject.clone(), check: kind, verdict,
                    reasoning: judged.then(|| "Read the scenario and the tests that declare it".to_owned()),
                    nearest_wrong: (kind == alondra_domain_model::ValidationKind::Adequate).then(|| "Refunding the whole order".to_owned()),
                    output: (kind == alondra_domain_model::ValidationKind::Suite).then(|| "test result: ok".to_owned()),
                    evidence: evidence.clone(), inputs: String::new(), listed: None, head: None,
                }).await?;
                self.settle().await?;
            }
            Step::RecordValidations { task, results, refused } => {
                let mut listed = Vec::with_capacity(results.len());
                for result in results {
                    let kind = alondra_domain_model::ValidationKind::parse(&result.check).ok_or_else(|| Self::failed(index, format!("{} is not a check", result.check)))?;
                    let verdict = alondra_domain_model::ValidationVerdict::parse(&result.verdict).ok_or_else(|| Self::failed(index, format!("{} is not a verdict", result.verdict)))?;
                    let judged = kind.judgment() || verdict == alondra_domain_model::ValidationVerdict::Incomplete;
                    self.probata_judge(index, task, &result.subject, kind, verdict)?;
                    listed.push(alondra_domain_model::ValidationResult {
                        subject: result.subject.clone(), kind, verdict,
                        reasoning: judged.then(|| "Read the scenario and the tests that declare it".to_owned()),
                        nearest_wrong: (kind == alondra_domain_model::ValidationKind::Adequate).then(|| "Refunding the whole order".to_owned()),
                        output: (kind == alondra_domain_model::ValidationKind::Suite).then(|| "test result: ok".to_owned()),
                        evidence: result.evidence.clone(), inputs: String::new(),
                    });
                }
                self.node_command(index, task, &format!("/tasks/{task}/validations"), refused.as_deref(), Command::RecordValidations {
                    task_id: task.clone().into(), results: listed, listed: None, head: None,
                }).await?;
                self.settle().await?;
            }
            Step::EndValidation { task, findings } => {
                self.node_command(index, task, &format!("/tasks/{task}/validation-end"), None, Command::EndValidation { task_id: task.clone().into(), findings: findings.clone() }).await?;
                self.settle().await?;
            }
            Step::SpecLedger { task, message } => self.spec_ledger(index, task, message)?,
            Step::SpecRun { task, message } => self.spec_run(index, task, message)?,
            Step::Commit { task, files, message } => self.commit(index, task, files, message)?,
            Step::Push { task, number } => {
                if self.origins.contains_key(task) {
                    let branch = format!("HEAD:refs/heads/{}", self.github.head_ref_of(*number));
                    self.git_output(index, task, &["push", "-q", "-f", "origin", &branch])?;
                }
                let head = self.git_output(index, task, &["rev-parse", "HEAD"])?;
                self.github.set_head(*number, head.trim());
                self.heads.insert(*number, head.trim().to_owned());
            }
            Step::OriginCommit { task, files, message, ledger } => self.origin_commit(index, task, files, message, *ledger)?,
            Step::Checkout { task, to } => {
                self.git_output(index, task, &["checkout", "-q", "--detach", to])?;
            }
            Step::MergeMain { task, message } => {
                self.git_output(index, task, &["fetch", "-q", "origin", "main"])?;
                let merge = ["-c", "user.name=Ana", "-c", "user.email=ana@example.com", "merge", "-q", "--no-ff", "-m", message, "FETCH_HEAD"];
                if let Err(conflict) = self.git_output(index, task, &merge) {
                    let conflicted = self.git_output(index, task, &["diff", "--name-only", "--diff-filter=U"])?;
                    let entries: Vec<&str> = conflicted.lines().collect();
                    if entries.is_empty() || entries.iter().any(|path| !path.starts_with("specs/ledger/")) {
                        return Err(conflict);
                    }
                    self.git_output(index, task, &[&["checkout", "--theirs", "--"][..], &entries].concat())?;
                    self.git_output(index, task, &[&["add", "--"][..], &entries].concat())?;
                    self.git_output(index, task, &["-c", "user.name=Ana", "-c", "user.email=ana@example.com", "commit", "-q", "--no-edit"])?;
                }
            }
            Step::EditSpec { task, item, fields } => self.edit_spec(index, task, item, fields).await?,
            Step::Permission { task, request, command, cwd } => {
                let top = self.worktrees.get(task).ok_or_else(|| Self::failed(index, format!("task {task} has no worktree")))?;
                let cwd = cwd.as_deref().map_or_else(|| top.clone(), |cwd| top.join(cwd));
                self.edge(index)?.ask_permission(task, request, command, &cwd.display().to_string()).map_err(|why| Self::failed(index, why))?;
                self.settle().await?;
            }
            Step::Plan { task, request, plan } => {
                self.edge(index)?.ask_plan(task, request, plan).map_err(|why| Self::failed(index, why))?;
                self.settle().await?;
            }
            Step::TurnEnd { task } => {
                self.edge(index)?.end_turn(task, None).map_err(|why| Self::failed(index, why))?;
                self.settle().await?;
            }
            Step::Background { task, command } => {
                self.edge(index)?.leave_running(task, command).map_err(|why| Self::failed(index, why))?;
                self.settle().await?;
            }
            Step::LostResponse { task, marked_failed } => {
                self.edge(index)?.lose_response(task, *marked_failed).map_err(|why| Self::failed(index, why))?;
                self.settle().await?;
            }
            Step::ApiError { task, error, status } => {
                let error = api_error(index, error, *status)?;
                self.edge(index)?.end_turn(task, Some(error)).map_err(|why| Self::failed(index, why))?;
                self.settle().await?;
            }
            Step::ProviderDown { error, status, tasks, detail, said, without_reset } => {
                let error = ApiError { detail: detail.clone(), said: said.clone(), without_reset: *without_reset, ..api_error(index, error, *status)? };
                self.edge(index)?.set_outage(Some((error, tasks.clone())));
            }
            Step::ProviderUp => self.edge(index)?.set_outage(None),
            Step::LoginExpired { account } => self.edge(index)?.set_signed_in(account, false),
            Step::LoginRestored { account, recorded } => {
                self.edge(index)?.set_signed_in(account, true);
                if *recorded {
                    record_session(&self.config.home, account).map_err(|why| Self::failed(index, why))?;
                    self.settle().await?;
                }
            }
            Step::WeeklyLimit { account, resets_in } => {
                let resets_at = alondra_core::now_millis() + i64::try_from(parse_duration(resets_in)?.as_millis()).unwrap_or(i64::MAX);
                self.edge(index)?.set_weekly_limit(account, Some(resets_at));
            }
            Step::WeeklyUsage { account, used } => self.edge(index)?.set_weekly_used(account, *used),
            Step::MoveTask { task, account } => self.move_task(index, task, account).await?,
            Step::HostExit { task } => {
                self.edge(index)?.kill(task);
                self.settle().await?;
            }
            Step::PressTask { task, action, option } => self.press_task(index, task, action, option.as_deref()).await?,
            Step::NodeLimit { count } => {
                self.node_limit = Some(*count);
                self.daemon().limit_nodes(*count);
                self.settle().await?;
            }
            Step::Disk { usable, free, project, peaks } => {
                let bytes = |gb: f64| (gb * 1e9).round() as u64;
                self.mac.set_disk(bytes(*usable), bytes(*free));
                self.daemon().measure_disk_peaks(project, &peaks.iter().map(|peak| bytes(*peak)).collect::<Vec<_>>(), bytes(*usable));
                self.pass(Duration::from_secs(20), index).await?;
            }
            Step::BuildDisk { name, free } => {
                let free = (free * 1e9).round() as u64;
                crate::engine::disks(&self.config.home).set_volume(format!("/Volumes/{name}"), alondra_engine_ports::disk::Space { free, purgeable: 0, total: 1 << 40 });
                self.pass(Duration::from_secs(20), index).await?;
            }
            Step::WaitForDisk { task, path } => {
                let capability = self.capability(index, task)?;
                let body = json!({"resource": "disk", "reason": "the build disk is full", "path": path});
                let addr = std::net::SocketAddr::new(self.config.listen, self.config.port);
                let response = crate::http::node_post(addr, &capability, "/agents/waiting-machine", &body).await.map_err(|e| Self::failed(index, e))?;
                if response.status >= 300 {
                    return Err(ScenarioError::ActionRefused { action: "wait_for_machine".into(), code: response.status, body: response.body });
                }
                self.settle().await?;
            }
            Step::WaitForMcp { task, server } => {
                self.node_command_with(index, task, "PUT", &format!("/tasks/{task}/mcp-wait"), None, Command::WaitForMcp {
                    task_id: task.clone().into(), server: server.clone(),
                }).await?;
                self.settle().await?;
            }
            Step::RunCommand { task, call } => {
                let commands = vec![alondra_domain_model::command_runs::CommandToRun {
                    arguments: crate::fake_command::arguments(&self.command_go(call)), time_limit_minutes: None,
                }];
                self.node_command_with(index, task, "POST", &format!("/tasks/{task}/command-runs"), None, Command::RunCommands {
                    task_id: task.clone().into(), interaction_id: call.clone(), commands,
                }).await?;
                self.settle().await?;
            }
            Step::CommandEnds { task, call } => {
                std::fs::write(self.command_go(call), "").map_err(|e| Self::failed(index, e))?;
                let domain = self.daemon().domain.clone();
                let (task_id, run) = (alondra_domain_model::TaskId::from(task.as_str()), call.clone());
                let ended = move || domain.state().ok().and_then(|state| state.tasks.get(&task_id)
                    .and_then(|own| own.command_runs.iter().find(|kept| kept.id == run).map(|kept| kept.running() == 0))).unwrap_or(false);
                let patience = patience();
                let recorded = alondra_core::clock::spawn_blocking_unwatched(move || {
                    let started = Instant::now();
                    while !ended() {
                        if started.elapsed() > patience {
                            return false;
                        }
                        std::thread::sleep(Duration::from_millis(20));
                    }
                    true
                }).await.unwrap_or(false);
                if !recorded {
                    return Err(Self::failed(index, format!("the command of call {call} of {task} ended, and the daemon did not record it")));
                }
                self.settle().await?;
            }
            Step::McpConnect { card, opens } => {
                let answer = self.mcp_sign_in(index, card, "connect").await?;
                if let Some(url) = opens
                    && answer["url"].as_str() != Some(url.as_str())
                {
                    return Err(Self::failed(index, format!("Connect answered {answer}; the case expects the page {url}")));
                }
                self.settle().await?;
            }
            Step::McpReconnect { card } => {
                self.mcp_sign_in(index, card, "reconnect").await?;
                self.settle().await?;
            }
            Step::Tell { task, text, from_user: true } => self.tell(index, task, text).await?,
            Step::Tell { task, text, from_user: false } => {
                self.command(index, Actor::System, Command::TellNode { task_id: task.clone().into(), text: text.clone(), from_user: false, answers: None })?;
            }
            Step::ReadMessage { task } => {
                let text = self.message_waiting(index, task)?;
                self.edge(index)?.read(task, &text).map_err(|why| Self::failed(index, why))?;
                self.settle().await?;
            }
            Step::CleanupDone { task, not_done, refused } => {
                self.node_command(index, task, &format!("/tasks/{task}/cleanup"), refused.as_deref(),
                    Command::ConfirmCleanup { task_id: task.clone().into(), discard: Vec::new(), not_done: not_done.clone() }).await?;
            }
            Step::PostMergeWork { task, reason } => {
                self.node_command_with(index, task, "PUT", &format!("/tasks/{task}/post-merge-work"), None, Command::DeclarePostMergeWork {
                    task_id: task.clone().into(), reason: reason.clone(), waits_for: Vec::new(),
                }).await?;
            }
            Step::NodeEnd { task } => {
                self.command(index, Actor::System, Command::RecordNodeEnd { task_id: task.clone().into(), end: NodeEnd::Closed, agent_id: Some(agent_of(task).into()) })?;
            }
            Step::Restart { lose, full_disk, uncertain } => self.restart(index, lose, full_disk, uncertain, None).await?,
            Step::Update => self.restart(index, &[], &[], &[], Some(alondra_engine_sdk::sdk_owner::backend::this_release())).await?,
            Step::OwnerPanics { task } => {
                let domain = self.daemon().domain.clone();
                let task = alondra_domain_model::TaskId::from(task.as_str());
                alondra_core::clock::spawn_blocking_unwatched(move || domain.panic_sdk_owner(&task)).await.ok();
                self.settle().await?;
            }
            Step::HostCanStart { task } => self.edge(index)?.set_startable(task, true),
            Step::HistoryLost { task } => self.edge(index)?.forget_history(task).map_err(|why| Self::failed(index, why))?,
            Step::SessionUnopenable { task } => self.edge(index)?.forget_sessions(task, false).map_err(|why| Self::failed(index, why))?,
            Step::ClaudeBroken { task, starts: Some(starts), .. } => self.edge(index)?.break_claude_starts(task, *starts),
            Step::ClaudeBroken { task, broken, starts: None } => self.edge(index)?.set_claude_broken(task, *broken),
            Step::LaunchRefused { task, refused } => self.edge(index)?.set_launch_refused(task, *refused),
            Step::NewSessionUnstartable { task, unstartable } => self.edge(index)?.set_new_session_unstartable(task, *unstartable),
            Step::UnrecordedWorktree { task, name } => self.unrecorded_worktree(index, task, name)?,
            Step::LockWorktree { task, locked } => self.lock_worktree(index, task, *locked)?,
            Step::DeleteWorktree { task, branch, leaves } => {
                self.delete_worktree(index, task, *branch)?;
                if let Some(file) = leaves {
                    self.leave_in_worktree(index, task, file)?;
                }
            }
            Step::WriteHome { files } => {
                for file in files {
                    self.write_home(index, &file.path, &file.text)?;
                }
            }
            Step::Advance { by } => self.pass(parse_duration(by)?, index).await?,
            Step::Rest { max } => self.rest(parse_duration(max)?, index).await?,
            Step::Checkpoint(checkpoint) => self.checkpoint(index, checkpoint).await?,
        }
        Ok(())
    }

    /// The hosts that wait for a step named `name`, each with how many waits it has gone past.
    fn hosts_waiting_for(&self, name: &str) -> Vec<(usize, u64)> {
        let Some(peer) = &self.peer else { return Vec::new() };
        peer.seen.lock().unwrap_or_else(std::sync::PoisonError::into_inner).waiting_for(name)
    }

    /// The hosts that waited for a step named `name` before it ran wait for the daemon again.
    fn release_hosts(&self, name: &str, waited: &[(usize, u64)]) {
        let Some(peer) = &self.peer else { return };
        peer.seen.lock().unwrap_or_else(std::sync::PoisonError::into_inner).step_ran(name, waited);
    }

    /// The first thing that went wrong between the daemon and the provider's host, if anything did.

    fn peer_failure(&self) -> Result<(), ScenarioError> {
        let Some(peer) = &self.peer else { return Ok(()) };
        match peer.seen.lock().unwrap_or_else(std::sync::PoisonError::into_inner).failure.clone() {
            Some(error) => Err(error.into()),
            None => Ok(()),
        }
    }

    /// The Claude hosts answer the daemon in real time, beside the virtual clock: waits, in the
    /// runtime's blocking pool (which keeps the clock where it is), for one condition, looked at
    /// each time the last thread of the daemon rests (`clock::until_idle`): nothing of the daemon
    /// works (`clock::working`: the threads the clock or a notification woke, the jobs of its
    /// blocking pool, the owners an input rang, the frames written to a host it has not handled),
    /// the daemon is attached to every host that runs and acknowledged what each said, and no
    /// takeover of a host is under way. The next step then reads what the daemon did. Past the
    /// patience with nothing moving, and no host's process nor thread of the daemon waiting for a
    /// core, the run ends, naming what is left.
    async fn settle(&self) -> Result<(), ScenarioError> {
        let started = Instant::now();
        let settled = self.wait_for_calm().await;
        self.outcome.timings.settled(started);
        settled
    }

    async fn wait_for_calm(&self) -> Result<(), ScenarioError> {
        if let Some(edge) = &self.claude {
            let edge = edge.clone();
            let patience = patience();
            let domain = self.daemon.as_ref().map(|daemon| daemon.domain.clone());
            let retaking = move || domain.as_ref().is_some_and(|domain| domain.retaking());
            let unsettled = alondra_core::clock::spawn_blocking_unwatched(move || {
                let calm = || edge.committed() && !retaking();
                if edge.until_calm(patience, calm) {
                    return None;
                }
                let (working, frames) = (alondra_core::clock::working(), alondra_core::clock::frames_in_transit());
                let mut moving = Vec::new();
                if frames > 0 {
                    moving.push(format!("{frames} frames written to a host it has not handled"));
                }
                let jobs = alondra_core::clock::running_jobs();
                for (at, running) in &jobs {
                    moving.push(format!("{running} job(s) of the daemon's blocking pool submitted at {at}"));
                }
                if working > frames + jobs.iter().map(|(_, running)| running).sum::<usize>() {
                    moving.push("a thread of the daemon, still working".to_owned());
                }
                if !alondra_core::clock::runtime_idle() {
                    moving.push("a task of the daemon's runtime".to_owned());
                }
                if !edge.committed() {
                    moving.push("a host the daemon did not attach to or acknowledge".to_owned());
                }
                if retaking() {
                    moving.push("a takeover of a host".to_owned());
                }
                Some(moving.join(", "))
            })
            .await
            .unwrap_or_else(|error| Some(error.to_string()));
            if let Some(what) = unsettled {
                return Err(ScenarioError::Unsettled(format!("{what}, after {} s", patience.as_secs())));
            }
        }
        self.settle_peer().await
    }

    /// The hosts and the daemon's owners of them answer each other at once, without virtual time
    /// passing: once the first host started, the runner waits, on each exchange of frames, until
    /// every host of the scenario played its transcript, or each one started waits where its
    /// transcript says a later step acts first (`wait_for_step`), and the daemon committed what
    /// each said, with no thread of it working at that moment (`Activity::until_calm`), so the next
    /// step reads what the daemon did with them. The wait is in the runtime's blocking pool, which
    /// keeps the clock where it is.
    async fn settle_peer(&self) -> Result<(), ScenarioError> {
        let Some(peer) = &self.peer else { return Self::threads_rest().await };
        let (activity, seen, hosts, patience) = (peer.activity.clone(), peer.seen.clone(), peer.hosts, patience());
        let calm = alondra_core::clock::spawn_blocking_unwatched(move || {
            let reached = || {
                let seen = seen.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                seen.remaining.is_empty() || seen.failure.is_some() || seen.played(hosts) || seen.waiting_for_a_step()
            };
            activity.until_calm(reached, WATCHDOG, patience)
        })
        .await
        .unwrap_or(Calm::HostsStalled);
        match calm {
            Calm::Reached => Ok(()),
            Calm::StillWorking => Err(Self::still_working(patience)),
            Calm::HostsStalled => {
                let seen = peer.seen.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                Err(ScenarioError::HostsStalled { started: seen.remaining.len(), expected: hosts, remaining: seen.remaining.clone() })
            }
        }
    }

    /// Waits, in the blocking pool, until no thread of the daemon works on what the clock woke it
    /// for (`clock::working`), so the next step reads what each did with its instant.
    async fn threads_rest() -> Result<(), ScenarioError> {
        let patience = patience();
        let rested = alondra_core::clock::spawn_blocking_unwatched(move || alondra_core::clock::until_idle(patience, || true)).await.unwrap_or(false);
        if rested { Ok(()) } else { Err(Self::still_working(patience)) }
    }

    fn still_working(patience: Duration) -> ScenarioError {
        let (working, frames, jobs) = (alondra_core::clock::working(), alondra_core::clock::frames_in_transit(), alondra_core::clock::running_jobs());
        let mut moving = vec![format!("{working} unit(s) of the daemon's work, still working")];
        if frames > 0 {
            moving.push(format!("{frames} of them frames written to a host it has not handled"));
        }
        moving.extend(jobs.iter().map(|(at, running)| format!("{running} job(s) of the daemon's blocking pool submitted at {at}")));
        ScenarioError::Unsettled(format!("{}, after {} s", moving.join(", "), patience.as_secs()))
    }

    /// The task's node starts on Codex or Antigravity as a launch in production starts it: the daemon
    /// picks the account and model, writes the mission and starts the host it supervises.
    async fn start_native_node(&mut self, index: usize, task: &str, provider: alondra_core::accounts::Provider, key_account: Option<&str>) -> Result<(), ScenarioError> {
        use alondra_core::accounts::{AccountId, AccountKey, AccountState, AccountStatus, Provider};
        use alondra_core::model_selection::{AccountModelCatalog, CatalogModel, ModelKey, ModelProfile, ModelSelection, TaskSelection};
        // The daemon's first look at its accounts finishes before the scenario says which exist.
        for _ in 0..5 {
            self.pass(Duration::from_secs(1), index).await?;
        }
        let mut settings = alondra_core::accounts::AccountsConfig::fresh();
        settings.connect(provider);
        let access = if key_account.is_some() { alondra_core::antigravity_account::Access::ApiKey } else { Default::default() };
        let antigravity = alondra_core::antigravity_account::Settings::of(access);
        let account = key_account.map_or_else(|| Ok(AccountId::default_account()), AccountId::parse).map_err(|e| Self::failed(index, format!("{e:?}")))?;
        let key = AccountKey { provider, account: account.clone() };
        if let Some(name) = key_account {
            settings = settings.changed(provider, &alondra_core::accounts::AccountChange::Add { name: name.into(), antigravity: Some(antigravity.clone()) }).map_err(|e| Self::failed(index, format!("{e:?}")))?;
            write_key(&self.config.home, &key, "demo-key-one").map_err(|e| Self::failed(index, e))?;
        }
        std::fs::write(alondra_core::options::path_in(&self.config.home), settings.to_toml()).map_err(|e| Self::failed(index, e))?;
        let state = self.daemon().domain.state().map_err(|e| Self::failed(index, e))?;
        let mut accounts = state.accounts.clone();
        accounts.retain(|account| !(account.provider == provider && account.id == key.account));
        let antigravity = (provider == Provider::Antigravity).then(|| alondra_core::accounts::AntigravityStatus::of(&antigravity, key_account.is_some()));
        accounts.push(AccountStatus { antigravity,
            provider, id: account.clone(), name: key_account.unwrap_or(provider.display_name()).into(), state: AccountState::SignedIn,
            native_identity: Some("demo-workspace".into()), email: Some("ana@example.com".into()), plan: None, billing: access.default_billing(),
            sign_ins: 0, profile: None,
        });
        self.command(index, Actor::System, Command::RecordAccounts { accounts, reserve: state.account_reserve })?;
        self.command(index, Actor::System, Command::RecordModelCatalog { catalog: AccountModelCatalog {
            account: key.clone(), revision: "demo-catalog".into(), measured_at: 1, native_default: Some("demo-model".into()),
            models: vec![CatalogModel {
                model: "demo-model".into(), display_name: "Demo model".into(), reasoning_efforts: vec!["high".into()],
                default_reasoning_effort: Some("high".into()), context_window: None, input_modalities: vec!["text".into()],
                is_default: true, hidden: false,
            }],
        } })?;
        alondra_daemon_engine::accounts::finish_initial_check(&*self.daemon().domain);
        let model = ModelKey { provider, model: "demo-model".into() };
        let mut selection = TaskSelection::automatic(ModelProfile::General);
        selection.request_model(Some(model.clone()));
        selection.effective = Some(ModelSelection { model, reasoning_effort: Some("high".into()), catalog_revision: "demo-catalog".into() });
        selection.paid_account_grant = key_account.map(|_| key.clone());
        selection.account = Some(key);
        selection.native_tool_denials = Some(Vec::new());
        let home = &self.config.home;
        let (directory, plugin) = (home.join("work"), home.join("plugin"));
        std::fs::create_dir_all(plugin.join("skills/alondra")).and_then(|()| std::fs::create_dir_all(&directory)).map_err(|e| Self::failed(index, e))?;
        std::fs::write(plugin.join("skills/alondra/SKILL.md"), "You are an Alondra task node. Follow the task request and report the result through Alondra.")
            .map_err(|e| Self::failed(index, e))?;
        let title = state.tasks.get(&task.to_owned().into()).map(|task| task.title.clone()).unwrap_or_default();
        let options = alondra_engine_sdk::sdk_owner::LaunchOptions {
            provider, model: Some("demo-model".into()), effort: Some("high".into()), selection: Some(selection),
            ..Default::default()
        };
        alondra_engine_sdk::sdk_owner::launch(&*self.daemon().domain, alondra_engine_sdk::sdk_owner::Launch {
            task: task.to_owned().into(), name: task.to_owned(), directory: directory.display().to_string(), prompt: title, plugin, options,
            model: None, account,
        })
        .await
        .map_err(|error| Self::failed(index, format!("the node did not start: {}", error.message)))?;
        Ok(())
    }

    async fn save_key(&mut self, index: usize, account: &str) -> Result<(), ScenarioError> {
        use alondra_core::accounts::{AccountId, AccountKey, AccountState, Provider};
        let key = AccountKey::new(Provider::Antigravity, AccountId::parse(account).map_err(|e| Self::failed(index, format!("{e:?}")))?);
        let secret = alondra_core::antigravity_account::Secret::new("demo-key-two".into());
        alondra_daemon_engine::accounts::set_credential_authorized(&*self.daemon().domain, &self.config.home, &Actor::User { user_id: "ana".into() }, &key, Some(secret), || Ok(()))
            .map_err(|e| Self::failed(index, format!("the key was not saved: {e:?}")))?;
        let state = self.daemon().domain.state().map_err(|e| Self::failed(index, e))?;
        let mut accounts = state.accounts.clone();
        for status in accounts.iter_mut().filter(|status| status.provider == key.provider && status.id == key.account) {
            status.state = AccountState::SignedIn;
        }
        self.command(index, Actor::System, Command::RecordAccounts { accounts, reserve: state.account_reserve })?;
        self.settle().await
    }

    fn create_task(&mut self, index: usize, task: &str, title: &str, stack: Option<StackDependency>, after: &[String], continues: Option<&str>) -> Result<(), ScenarioError> {
        let request = self.request.clone().ok_or_else(|| Self::failed(index, "a task needs a request before it"))?;
        self.command(index, Actor::Orchestrator { generation: 0 }, Command::CreateTask { priority: Default::default(),
            task_id: task.to_owned().into(),
            request_id: request.into(),
            title: title.to_owned(),
            agent_id: (!runs_on_a_native(self.scenario, task) && !self.runs_on_a_provider(task)).then(|| agent_of(task).into()),
            review_prs: true,
            dependencies: after.iter().map(|task| task.clone().into()).collect(),
            stack,
            launch: Some(LaunchPlan { stages: self.staged(task).then(|| StageChoice { staged: true, reason: STAGED.into() }), ..LaunchPlan::new("node", "/work") }),
            plan_items: None,
            continues: continues.map(|original| original.to_owned().into()),
        })
    }

    /// Every input the journal of `task` records as someone telling its node something. The journal
    /// keeps an input after the node took it, so a message is found whether its node was already
    /// told by the time this reads (a task whose host starts as the message arrives) or not.
    fn told_inputs(&self, index: usize, task: &str) -> Result<Vec<String>, ScenarioError> {
        let state = self.daemon().domain.state().map_err(|e| Self::failed(index, e))?;
        let journal = state.lifecycle_journal.get(&task.to_owned().into());
        Ok(journal.into_iter().flat_map(|journal| journal.iter()).filter_map(|record| match record {
            alondra_domain_model::LifecycleRecord::Told { input, .. }
                | alondra_domain_model::LifecycleRecord::Resumed { input, text: Some(_), .. } => Some(input.clone()),
            _ => None,
        }).collect())
    }

    fn pending_inputs(&self, index: usize, task: &str) -> Result<Vec<String>, ScenarioError> {
        let state = self.daemon().domain.state().map_err(|e| Self::failed(index, e))?;
        let lifecycle = state.lifecycle_of(&task.to_owned().into()).map_err(|e| Self::failed(index, e))?;
        Ok(lifecycle.pending_inputs().into_iter().map(|input| input.as_str().to_owned()).collect())
    }

    /// The daemon's first look at the sign-in of the Claude accounts goes through the edge as it
    /// starts: the scenario begins once it is done and the machine was sampled after it, which is
    /// when the apps' gauges show those accounts.
    async fn accounts_checked(&mut self) -> Result<(), ScenarioError> {
        use alondra_core::accounts::{AccountState, Provider};
        if self.claude.is_none() {
            return Ok(());
        }
        let domain = self.daemon().domain.clone();
        let checked = within_patience(move || {
            alondra_daemon_engine::accounts::require_initial_check(&*domain).is_ok()
                && domain.read().state().accounts.iter().any(|account| account.provider == Provider::Claude && account.state != AccountState::Unchecked)
        })
        .await;
        if !checked {
            return Err(ScenarioError::Invalid("the daemon never finished its first look at the Claude accounts".into()));
        }
        // The daemon samples the Mac as it starts, and again a sampling period later: that second
        // sample comes after the accounts were checked, whenever the first one came.
        self.mac.wait_for_first_publication().await;
        self.settle().await?;
        while self.mac.0.load(std::sync::atomic::Ordering::SeqCst) < 2 {
            if self.spent > MACHINE_SAMPLE * 2 {
                return Err(ScenarioError::Invalid("the daemon did not sample the Mac a second time".into()));
            }
            self.pass(Duration::from_secs(1), 0).await?;
        }
        self.mac.wait_for_second_publication().await;
        // The daemon's background sampler may have cached the initial, unchecked accounts before
        // the scenario starts. Its first visible view must use the completed startup sample.
        self.daemon().clear_scenario_gauges();
        self.view("home", "ios", "en").await?;
        Ok(())
    }

    /// Deletes the folder of the worktree of `task`, as `rm -rf` leaves it: git keeps its record.
    /// With `branch`, git forgets the record and the task's branch goes too.
    fn delete_worktree(&mut self, index: usize, task: &str, branch: bool) -> Result<(), ScenarioError> {
        let failed = |why: &dyn std::fmt::Display| Self::failed(index, why);
        let top = self.worktrees.get(task).cloned().ok_or_else(|| failed(&format!("task {task} has no worktree")))?;
        let released = !top.exists();
        if !branch {
            return if released { Ok(()) } else { std::fs::remove_dir_all(&top).map_err(|e| failed(&format!("{}: {e}", top.display()))) };
        }
        let place = self.config.home.parent().ok_or_else(|| failed(&"the home has no folder"))?.join("repos").join(task);
        let folder = top.to_string_lossy().into_owned();
        let branch_name = format!("worktree-{task}");
        let (remove, drop_branch) = (vec!["worktree", "remove", "--force", "--force", &folder], vec!["branch", "-D", &branch_name]);
        for args in if released { vec![drop_branch] } else { vec![remove, drop_branch] } {
            let output = std::process::Command::new("git").current_dir(&place).env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_NOSYSTEM", "1").env("GIT_AUTHOR_DATE", GIT_DATE).env("GIT_COMMITTER_DATE", GIT_DATE).args(&args).output().map_err(|e| failed(&e))?;
            if !output.status.success() {
                return Err(failed(&format!("git {args:?}: {}", String::from_utf8_lossy(&output.stderr))));
            }
        }
        Ok(())
    }

    fn leave_in_worktree(&mut self, index: usize, task: &str, file: &str) -> Result<(), ScenarioError> {
        let failed = |why: &dyn std::fmt::Display| Self::failed(index, why);
        let path = self.worktrees.get(task).ok_or_else(|| failed(&format!("task {task} has no worktree")))?.join(file);
        std::fs::create_dir_all(path.parent().ok_or_else(|| failed(&"the file has no folder"))?).map_err(|e| failed(&e))?;
        std::fs::write(&path, "left behind\n").map_err(|e| failed(&format!("{}: {e}", path.display())))
    }

    /// Makes the worktree of `task` as Alondra does, a linked worktree of a repository of its own,
    /// and records it as the task's.
    #[allow(clippy::too_many_arguments)]
    /// The file whose writing ends the command of the call `call`.
    fn command_go(&self, call: &str) -> PathBuf {
        self.config.home.join(format!("command-{call}.go"))
    }

    fn worktree(&mut self, index: usize, task: &str, files: &[String], outside_link: Option<&str>, base: &[crate::format::HomeFile], ledger: bool, origin: bool) -> Result<(), ScenarioError> {
        let failed = |why: &dyn std::fmt::Display| Self::failed(index, why);
        let place = self.config.home.parent().ok_or_else(|| failed(&"the home has no folder"))?.join("repos").join(task);
        let top = place.join(".claude").join("worktrees").join(task);
        let branch = format!("worktree-{task}");
        let git = |dir: &Path, args: &[&str]| -> Result<(), ScenarioError> {
            let output = std::process::Command::new("git").current_dir(dir).env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_NOSYSTEM", "1").env("GIT_AUTHOR_DATE", GIT_DATE).env("GIT_COMMITTER_DATE", GIT_DATE)
                .args(["-c", "user.name=Ana", "-c", "user.email=ana@example.com"]).args(args).output().map_err(|e| failed(&e))?;
            if !output.status.success() {
                return Err(failed(&format!("git {args:?}: {}", String::from_utf8_lossy(&output.stderr))));
            }
            Ok(())
        };
        std::fs::create_dir_all(&place).map_err(|e| failed(&e))?;
        git(&place, &["init", "-q", "-b", "main"])?;
        for file in base {
            let path = place.join(&file.path);
            std::fs::create_dir_all(path.parent().unwrap_or(&place)).and_then(|()| std::fs::write(&path, &file.text)).map_err(|e| failed(&e))?;
            if file.text.starts_with("#!") {
                std::fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o755)).map_err(|e| failed(&e))?;
            }
        }
        if ledger {
            for file in owed_ledger(&place, Owed::Everything).map_err(|e| failed(&e))? {
                let path = place.join(&file.path);
                std::fs::create_dir_all(path.parent().unwrap_or(&place)).and_then(|()| std::fs::write(&path, file.bytes().unwrap_or_default())).map_err(|e| failed(&e))?;
            }
        }
        if !base.is_empty() {
            git(&place, &["add", "-A"])?;
        }
        git(&place, &["commit", "-q", "--allow-empty", "-m", "Start"])?;
        let start = std::process::Command::new("git").current_dir(&place).args(["rev-parse", "HEAD"]).output().map_err(|e| failed(&e))?;
        self.github.set_branch("main", String::from_utf8_lossy(&start.stdout).trim());
        if origin {
            let bare = self.config.home.parent().ok_or_else(|| failed(&"the home has no folder"))?.join("remotes").join(format!("{task}.git"));
            std::fs::create_dir_all(&bare).map_err(|e| failed(&e))?;
            git(&bare, &["init", "-q", "--bare", "-b", "main"])?;
            let bare = bare.canonicalize().map_err(|e| failed(&e))?;
            git(&place, &["remote", "add", "origin", &bare.display().to_string()])?;
            git(&place, &["config", "user.name", "Ana"])?;
            git(&place, &["config", "user.email", "ana@example.com"])?;
            git(&place, &["push", "-q", "-u", "origin", "main"])?;
            git(&place, &["remote", "set-head", "origin", "main"])?;
            self.github.follow(&bare);
            self.origins.insert(task.to_owned(), bare);
        }
        git(&place, &["worktree", "add", "-q", "-b", &branch, &top.display().to_string()])?;
        for file in files {
            let path = top.join(file);
            std::fs::create_dir_all(path.parent().unwrap_or(&top)).and_then(|()| std::fs::write(&path, "a\n")).map_err(|e| failed(&e))?;
        }
        if let Some(link) = outside_link {
            let outside = place.join("outside");
            std::fs::create_dir_all(&outside).and_then(|()| std::fs::write(outside.join("secret"), "a\n")).map_err(|e| failed(&e))?;
            std::os::unix::fs::symlink(&outside, top.join(link)).map_err(|e| failed(&e))?;
        }
        let top = top.canonicalize().map_err(|e| failed(&e))?;
        self.command(index, Actor::System, Command::RecordTaskWorktree {
            task_id: task.to_owned().into(), path: top.display().to_string(), origin: alondra_domain_model::WorktreeOrigin::Task, branch: Some(branch),
        })?;
        self.worktrees.insert(task.to_owned(), top);
        Ok(())
    }

    fn worktree_beside(&mut self, index: usize, task: &str, other: &str) -> Result<(), ScenarioError> {
        let failed = |why: &dyn std::fmt::Display| Self::failed(index, why);
        let place = self.config.home.parent().ok_or_else(|| failed(&"the home has no folder"))?.join("repos").join(other);
        let top = place.join(".claude").join("worktrees").join(task);
        let branch = format!("worktree-{task}");
        let origin = self.origins.get(other).cloned().ok_or_else(|| failed(&format!("the repository of task {other} has no remote")))?;
        git_output(&place, &["fetch", "-q", "origin", "main"]).map_err(|e| failed(&e))?;
        git_output(&place, &["worktree", "add", "-q", "--no-track", "-b", &branch, &top.display().to_string(), "origin/main"]).map_err(|e| failed(&e))?;
        let top = top.canonicalize().map_err(|e| failed(&e))?;
        self.command(index, Actor::System, Command::RecordTaskWorktree {
            task_id: task.to_owned().into(), path: top.display().to_string(), origin: alondra_domain_model::WorktreeOrigin::Task, branch: Some(branch),
        })?;
        self.origins.insert(task.to_owned(), origin);
        self.worktrees.insert(task.to_owned(), top);
        Ok(())
    }

    fn lock_worktree(&self, index: usize, task: &str, locked: bool) -> Result<(), ScenarioError> {
        let unlocked = self.git_output(index, task, &["worktree", "unlock", "."]);
        if !locked {
            return unlocked.map(|_| ());
        }
        self.git_output(index, task, &["worktree", "lock", "--reason", "release running", "."]).map(|_| ())
    }

    /// The worktree `name` another program adds to the repository of `task`, as
    /// `Step::UnrecordedWorktree` says.
    fn unrecorded_worktree(&mut self, index: usize, task: &str, name: &str) -> Result<(), ScenarioError> {
        let failed = |why: &dyn std::fmt::Display| Self::failed(index, why);
        let place = self.config.home.parent().ok_or_else(|| failed(&"the home has no folder"))?.join("repos").join(task);
        let top = place.join(".claude").join("worktrees").join(name);
        git_output(&place, &["worktree", "add", "-q", "-b", name, &top.display().to_string(), "main"]).map_err(|e| failed(&e))?;
        let top = top.canonicalize().map_err(|e| failed(&e))?;
        self.unrecorded.insert(name.to_owned(), top);
        Ok(())
    }

    /// The worktree of `repository` the node of `task` opens, as `Step::OtherRepository` says, recorded
    /// as the task's as EnterWorktree records it when `recorded`.
    #[allow(clippy::too_many_arguments)]
    fn other_repository(&mut self, index: usize, task: &str, repository: &str, branch: &str, base: &str, files: &[crate::format::ProposedFile], recorded: bool) -> Result<(), ScenarioError> {
        let failed = |why: &dyn std::fmt::Display| Self::failed(index, why);
        let place = self.config.home.parent().ok_or_else(|| failed(&"the home has no folder"))?.join("repos").join(format!("{task}-{}", repository.replace('/', "-")));
        let top = place.join(".claude").join("worktrees").join(branch);
        std::fs::create_dir_all(&place).map_err(|e| failed(&e))?;
        let git = |dir: &Path, args: &[&str]| git_output(dir, args).map_err(|e| failed(&e));
        git(&place, &["init", "-q", "-b", base])?;
        git(&place, &["remote", "add", "origin", &format!("https://{REPOSITORY_HOST}/{repository}.git")])?;
        git(&place, &["commit", "-q", "--allow-empty", "-m", "Start"])?;
        let start = git(&place, &["rev-parse", "HEAD"])?;
        self.github.set_branch(base, &start);
        git(&place, &["worktree", "add", "-q", "-b", branch, &top.display().to_string()])?;
        for file in files {
            let path = top.join(&file.path);
            std::fs::create_dir_all(path.parent().unwrap_or(&top)).and_then(|()| std::fs::write(&path, file.text.as_deref().unwrap_or_default())).map_err(|e| failed(&e))?;
        }
        git(&top, &["add", "-A"])?;
        git(&top, &["commit", "-q", "-m", "Work in the other repository"])?;
        let top = top.canonicalize().map_err(|e| failed(&e))?;
        if recorded {
            self.command(index, Actor::System, Command::RecordTaskWorktree {
                task_id: task.to_owned().into(), path: top.display().to_string(), origin: alondra_domain_model::WorktreeOrigin::Entered, branch: Some(branch.to_owned()),
            })?;
        }
        self.others.insert((task.to_owned(), repository.to_owned()), top);
        Ok(())
    }

    /// The node of `task` writes the ledger entries the spec engine owes in its worktree, met, and
    /// commits them.
    fn spec_ledger(&mut self, index: usize, task: &str, message: &str) -> Result<(), ScenarioError> {
        let top = self.worktrees.get(task).cloned().ok_or_else(|| Self::failed(index, format!("task {task} has no worktree")))?;
        let files = owed_ledger(&top, Owed::Everything).map_err(|e| Self::failed(index, e))?;
        self.commit(index, task, &files, message)
    }

    fn spec_run(&mut self, index: usize, task: &str, message: &str) -> Result<(), ScenarioError> {
        let top = self.worktrees.get(task).cloned().ok_or_else(|| Self::failed(index, format!("task {task} has no worktree")))?;
        if reads_probata(&top) {
            return self.probata_run(index, task, top);
        }
        let files = owed_ledger(&top, Owed::Suites).map_err(|e| Self::failed(index, e))?;
        if files.is_empty() {
            return Ok(());
        }
        self.commit(index, task, &files, message)
    }

    /// A Probata project keeps its results outside the branches, so there is nothing to commit.
    fn probata_run(&mut self, index: usize, task: &str, worktree: PathBuf) -> Result<(), ScenarioError> {
        let failed = |why: &dyn std::fmt::Display| Self::failed(index, why);
        let head = self.git_output(index, task, &["rev-parse", "HEAD"])?.trim().to_owned();
        let runs = self.daemon().domain.ports().suite_runs().ok_or_else(|| failed(&"nothing runs tests"))?;
        match runs.run(&alondra_engine_ports::suite_runs::RunRequest { worktree, head }) {
            alondra_engine_ports::suite_runs::Ran::Tested(untested) if untested.is_empty() => Ok(()),
            other => Err(failed(&format!("the tests of {task} did not all pass: {other:?}"))),
        }
    }

    /// The node's tool writes a judgment of a Probata project to its ledger before it tells the
    /// daemon, as `alondra mcp-node` does.
    fn probata_judge(&self, index: usize, task: &str, subject: &str, kind: alondra_domain_model::ValidationKind, verdict: alondra_domain_model::ValidationVerdict) -> Result<(), ScenarioError> {
        use alondra_domain_model::{ValidationKind, ValidationVerdict};
        use alondra_spec_cli::{LedgerJudgment, RecordKind, RecordVerdict};
        let Some(top) = self.worktrees.get(task).filter(|top| reads_probata(top)) else { return Ok(()) };
        let kind = match kind {
            ValidationKind::Composition => RecordKind::Composition,
            ValidationKind::Judged => RecordKind::Judged,
            _ => return Ok(()),
        };
        let verdict = match verdict {
            ValidationVerdict::Met => RecordVerdict::Met,
            ValidationVerdict::Unmet => RecordVerdict::Unmet,
            _ => return Ok(()),
        };
        let judgment = LedgerJudgment {
            subject: subject.to_owned(), kind, verdict, evidence: vec![],
            reasoning: Some("Read the rule and what it rests on".to_owned()), nearest_wrong: Some("One part changes and the other does not follow".to_owned()),
        };
        let mut said = vec![];
        match alondra_spec_cli::record_at(top, &judgment, &mut said) {
            Ok(true) => Ok(()),
            Ok(false) => Err(Self::failed(index, format!("{subject} was not judged: {}", String::from_utf8_lossy(&said)))),
            Err(error) => Err(Self::failed(index, format!("{subject} was not judged: {error:#}"))),
        }
    }

    /// Someone else commits `files` on `main` of the remote of the repository of `task`, from a
    /// clone of their own, with the ledger entries `ledger` says.
    fn origin_commit(&mut self, index: usize, task: &str, files: &[crate::format::ProposedFile], message: &str, ledger: Option<crate::format::MainLedger>) -> Result<(), ScenarioError> {
        use crate::format::MainLedger;
        let failed = |why: &dyn std::fmt::Display| Self::failed(index, why);
        let origin = self.origins.get(task).cloned().ok_or_else(|| failed(&format!("the repository of task {task} has no remote")))?;
        let clone = tempfile::Builder::new().prefix("main-").tempdir_in(self.config.home.parent().ok_or_else(|| failed(&"the home has no folder"))?).map_err(|e| failed(&e))?;
        let top = clone.path().join("main");
        let git = |args: &[&str]| -> Result<(), ScenarioError> {
            let output = std::process::Command::new("git").current_dir(clone.path()).env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_NOSYSTEM", "1").env("GIT_AUTHOR_DATE", GIT_DATE).env("GIT_COMMITTER_DATE", GIT_DATE)
                .args(["-c", "user.name=Ana", "-c", "user.email=ana@example.com", "-C"]).arg(&top).args(args).output().map_err(|e| failed(&e))?;
            if !output.status.success() {
                return Err(failed(&format!("git {args:?}: {}", String::from_utf8_lossy(&output.stderr))));
            }
            Ok(())
        };
        let cloned = std::process::Command::new("git").current_dir(clone.path()).env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_NOSYSTEM", "1").env("GIT_AUTHOR_DATE", GIT_DATE).env("GIT_COMMITTER_DATE", GIT_DATE)
            .args(["clone", "-q", "-b", "main"]).arg(&origin).arg(&top).output().map_err(|e| failed(&e))?;
        if !cloned.status.success() {
            return Err(failed(&format!("git clone: {}", String::from_utf8_lossy(&cloned.stderr))));
        }
        let write = |file: &crate::format::ProposedFile| -> Result<(), ScenarioError> {
            let path = top.join(&file.path);
            match file.bytes() {
                Some(bytes) => std::fs::create_dir_all(path.parent().unwrap_or(&top)).and_then(|()| std::fs::write(&path, bytes)).map_err(|e| failed(&e)),
                None => std::fs::remove_file(&path).map_err(|e| failed(&e)),
            }
        };
        for file in files {
            write(file)?;
        }
        let entries = match ledger {
            None => Vec::new(),
            Some(MainLedger::Owed) => owed_ledger(&top, Owed::Everything).map_err(|e| failed(&e))?,
            Some(kind @ (MainLedger::Task | MainLedger::Own)) => {
                let worktree = self.worktrees.get(task).ok_or_else(|| failed(&format!("task {task} has no worktree")))?;
                let (theirs, ours) = (WorkingTree::of(worktree).map_err(|e| failed(&e))?, WorkingTree::of(&top).map_err(|e| failed(&e))?);
                let project = alondra_domain_model::specs::engine::load(&theirs).map_err(|problems| failed(&format!("{problems:?}")))?;
                let dir = format!("{}/ledger/", project.settings().specs.dir.trim_end_matches('/'));
                theirs.0.iter().filter(|(path, bytes)| path.starts_with(&dir) && ours.0.get(*path) != Some(*bytes))
                    .map(|(path, bytes)| crate::format::ProposedFile {
                        path: path.clone(), text: Some(recorded_on_main(kind, &String::from_utf8_lossy(bytes))), source: None, png: None,
                    }).collect()
            }
        };
        for file in &entries {
            write(file)?;
        }
        git(&["add", "-A"])?;
        git(&["commit", "-q", "--allow-empty", "-m", message])?;
        git(&["push", "-q", "origin", "main"])
    }

    /// Records what Alondra reads of a delivery in a project without specs, for each commit of
    /// `targets` the scenario only named: no worktree holds it, so Alondra cannot read it itself.
    fn read_without_specs(&mut self, index: usize, task: &str, targets: &[DeliveryTarget]) -> Result<(), ScenarioError> {
        for target in targets {
            let DeliveryTarget::PullRequest { head, .. } = target else { continue };
            if self.origins.contains_key(task) || self.git_output(index, task, &["cat-file", "-e", head]).is_ok() || self.others.keys().any(|(holder, _)| holder == task) {
                continue;
            }
            let reading = alondra_domain_model::CommitReading {
                commit: head.clone(), worktree: false, specs: false, owed: vec![], rejected: vec![], problems: vec![], since: None, changed: vec![],
                base: Some(head.clone()), tip: None, pr_base: None, default_branch: None, spec_changes: vec![], uncovered: vec![], uncovered_count: 0,
                repository: None, shared_ledger: None, merged: None,
            };
            self.command(index, Actor::System, Command::RecordCommitReading { task_id: task.to_owned().into(), reading })?;
        }
        Ok(())
    }

    fn git_output(&self, index: usize, task: &str, args: &[&str]) -> Result<String, ScenarioError> {
        let failed = |why: &dyn std::fmt::Display| Self::failed(index, why);
        let top = self.worktrees.get(task).cloned().ok_or_else(|| failed(&format!("task {task} has no worktree")))?;
        let output = std::process::Command::new("git").current_dir(&top).env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_NOSYSTEM", "1").env("GIT_AUTHOR_DATE", GIT_DATE).env("GIT_COMMITTER_DATE", GIT_DATE)
            .args(args).output().map_err(|e| failed(&e))?;
        if !output.status.success() {
            return Err(failed(&format!("git {args:?}: {}", String::from_utf8_lossy(&output.stderr))));
        }
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    }

    /// The node of `task` writes `files` in its worktree.
    /// The file `path` of the task's worktree as a node attaches it: by its own path, which Alondra
    /// has not copied yet.
    fn attached(&self, index: usize, task: &str, path: &str) -> Result<alondra_domain_model::AttachmentRef, ScenarioError> {
        let failed = |why: &dyn std::fmt::Display| Self::failed(index, why);
        let file = self.worktrees.get(task).ok_or_else(|| failed(&format!("task {task} has no worktree")))?.join(path);
        let folder = file.parent().and_then(Path::parent).ok_or_else(|| failed(&format!("{path} is in no folder named files")))?;
        let name = file.file_name().ok_or_else(|| failed(&format!("{path} names no file")))?.to_string_lossy().into_owned();
        let mut attachment = alondra_engine_ports::stored_files::attachment_ref(folder, name.clone(), name, &file).map_err(|e| failed(&e))?;
        attachment.content_reference = file.to_string_lossy().into_owned();
        Ok(attachment)
    }

    fn write_files(&mut self, index: usize, task: &str, files: &[crate::format::ProposedFile]) -> Result<(), ScenarioError> {
        let failed = |why: &dyn std::fmt::Display| Self::failed(index, why);
        if files.is_empty() {
            return Ok(());
        }
        let top = self.worktrees.get(task).cloned().ok_or_else(|| failed(&format!("task {task} has no worktree")))?;
        for file in files {
            let path = top.join(&file.path);
            match file.bytes() {
                Some(bytes) => std::fs::create_dir_all(path.parent().unwrap_or(&top)).and_then(|()| std::fs::write(&path, bytes)).map_err(|e| failed(&e))?,
                None => std::fs::remove_file(&path).map_err(|e| failed(&e))?,
            }
        }
        Ok(())
    }

    /// The node of `task` writes `files` in its worktree and commits them.
    fn commit(&mut self, index: usize, task: &str, files: &[crate::format::ProposedFile], message: &str) -> Result<(), ScenarioError> {
        let failed = |why: &dyn std::fmt::Display| Self::failed(index, why);
        let top = self.worktrees.get(task).cloned().ok_or_else(|| failed(&format!("task {task} has no worktree")))?;
        self.write_files(index, task, files)?;
        for args in [&["add", "-A"][..], &["commit", "-q", "--allow-empty", "-m", message][..]] {
            let output = std::process::Command::new("git").current_dir(&top).env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_NOSYSTEM", "1").env("GIT_AUTHOR_DATE", GIT_DATE).env("GIT_COMMITTER_DATE", GIT_DATE)
                .args(["-c", "user.name=Ana", "-c", "user.email=ana@example.com"]).args(args).output().map_err(|e| failed(&e))?;
            if !output.status.success() {
                return Err(failed(&format!("git {args:?}: {}", String::from_utf8_lossy(&output.stderr))));
            }
        }
        Ok(())
    }

    fn edge(&self, index: usize) -> Result<&ClaudeEdge, ScenarioError> {
        self.claude.as_ref().ok_or_else(|| Self::failed(index, "a case with Codex or Antigravity nodes plays no Claude"))
    }

    /// The task's node starts on Claude as a launch in production starts it, on `account`: the
    /// daemon picks the model, writes the mission and starts the host it supervises, after the
    /// accounts were checked through the same edge.
    async fn start_claude_node(&mut self, index: usize, task: &str, account: &str, model: Option<&str>, staged: bool, in_worktree: bool) -> Result<(), ScenarioError> {
        use alondra_core::accounts::{AccountId, Provider};
        for _ in 0..30 {
            if alondra_daemon_engine::accounts::require_initial_check(&*self.daemon().domain).is_ok() {
                break;
            }
            self.pass(Duration::from_secs(1), index).await?;
        }
        let account = AccountId::parse(account).map_err(|why| Self::failed(index, why))?;
        let home = &self.config.home;
        let directory = match in_worktree {
            true => self.worktrees.get(task).cloned().ok_or_else(|| Self::failed(index, format!("task {task} has no worktree to start in")))?,
            false => home.join("work"),
        };
        let plugin = home.join("plugin");
        std::fs::create_dir_all(plugin.join("skills/alondra")).and_then(|()| if in_worktree { Ok(()) } else { std::fs::create_dir_all(&directory) }).map_err(|e| Self::failed(index, e))?;
        std::fs::write(plugin.join("skills/alondra/SKILL.md"), "You are an Alondra task node. Follow the task request and report the result through Alondra.")
            .map_err(|e| Self::failed(index, e))?;
        let state = self.daemon().domain.state().map_err(|e| Self::failed(index, e))?;
        let title = state.tasks.get(&task.to_owned().into()).map(|task| task.title.clone()).unwrap_or_default();
        let mut options = alondra_engine_sdk::sdk_owner::LaunchOptions { provider: Provider::Claude, ..Default::default() };
        if let Some(model) = model {
            use alondra_core::model_selection::{ModelCandidate, ModelProfile, TaskSelection};
            let key = alondra_core::accounts::AccountKey::new(Provider::Claude, account.clone());
            let catalog = state.model_catalogs.iter().find(|catalog| catalog.account == key).ok_or_else(|| Self::failed(index, format!("{account} has no model catalog")))?;
            let effective = catalog.resolve(&ModelCandidate { model: model.to_owned(), reasoning_effort: Some("high".into()) }).map_err(|why| Self::failed(index, why))?;
            let mut selection = TaskSelection::automatic(if staged { ModelProfile::Design } else { ModelProfile::General });
            selection.request_model(Some(effective.model.clone()));
            selection.account = Some(key);
            selection.native_tool_denials = Some(vec![]);
            (options.model, options.effort) = (Some(model.to_owned()), effective.reasoning_effort.clone());
            selection.effective = Some(effective);
            options.selection = Some(selection);
        }
        let mut prompt = title.clone();
        if staged {
            use alondra_core::model_selection::{ModelProfile, TaskSelection};
            let chosen = state.tasks.get(&task.to_owned().into()).and_then(|task| task.selection.clone()).or_else(|| options.selection.clone())
                .unwrap_or_else(|| TaskSelection::automatic(ModelProfile::Implementation));
            self.record_stages(index, task, &chosen)?;
            prompt = format!("{prompt}\n\n{}", alondra_engine_kernel::launches::AUTHOR_MISSION);
        }
        alondra_engine_sdk::sdk_owner::launch(&*self.daemon().domain, alondra_engine_sdk::sdk_owner::Launch {
            task: task.to_owned().into(), name: task.to_owned(), directory: directory.display().to_string(), prompt, plugin, options,
            model: None, account,
        })
        .await
        .map_err(|error| Self::failed(index, format!("the node did not start: {}", error.message)))?;
        let request_id = state.tasks.get(&task.to_owned().into()).map(|task| task.request_id.0.clone()).unwrap_or_default();
        alondra_daemon_engine::domain_orchestrator_tools::record(&*self.daemon().domain, alondra_engine_ports::journal::metrics::Decision {
            task_id: task.to_owned(), request_id, agent_id: None, at: alondra_core::now_millis(),
            kind: alondra_engine_ports::journal::metrics::DecisionKind::Launch, model: model.map(str::to_owned), effort: None,
            approach: None, chosen_by: alondra_domain_model::ModelChooser::Orchestrator, reason: None, title, provider: Some(Provider::Claude), tags: None,
        });
        self.settle().await?;
        if self.edge(index)?.running(task).is_none() {
            return Err(Self::failed(index, format!("the daemon started no host for {task}")));
        }
        Ok(())
    }

    /// The daemon stops as a crash stops it: its loops end and its owners let go of their hosts
    /// without stopping them, which run on. A daemon starts over the same home, of `release` when
    /// an update installs one (its hosts are files of their own), and takes the hosts over. The
    /// hosts of `lose` die with the first daemon, and no new one can start for their tasks; those of
    /// `full_disk` die leaving their last event in their journal twice.
    async fn restart(&mut self, index: usize, lose: &[String], full_disk: &[String], uncertain: &[String], release: Option<String>) -> Result<(), ScenarioError> {
        if let Some(old) = self.daemon.take() {
            old.tasks.abort();
            let domain = old.domain.clone();
            drop(old);
            alondra_core::clock::spawn_blocking_unwatched(move || domain.crash_sdk_owners()).await.ok();
        }
        for _ in 0..64 {
            tokio::task::yield_now().await;
        }
        for task in uncertain {
            self.edge(index)?.mark_storage_uncertain(task);
        }
        for task in lose {
            let edge = self.edge(index)?;
            if full_disk.contains(task) {
                edge.kill_on_a_full_disk(task);
            }
            edge.kill(task);
            edge.set_startable(task, false);
        }
        let backend = match (&self.claude, &self.peer) {
            (Some(edge), _) => {
                let release = release.unwrap_or_else(|| self.scenario.world.release.clone());
                let launcher = Launcher::new(edge.clone());
                Some(claude_backend(&self.config.home, &release, edge.io_timeout_seconds()).map(|backend| (launcher, backend)).map_err(|e| Self::failed(index, e))?)
            }
            (None, Some(peer)) => Some((peer.launcher.clone(), native_backend(&self.config.home, peer.provider).map_err(|e| Self::failed(index, e))?)),
            (None, None) => None,
        };
        let (launcher, backend) = match backend {
            Some((launcher, backend)) => (launcher, Backend::Given(Some(backend))),
            None => (Launcher::new(RefusingLauncher(self.leaks.clone())), Backend::Given(None)),
        };
        let seams = seams_of(&self.github, &self.pushes, &self.mac, launcher, backend, &self.leaks, user_home_of(&self.config.home), self.reserved.try_clone().map_err(|e| Self::failed(index, e))?, self.scenario.world.orchestrator.then(|| orchestrator_home(&self.config.home)));
        let domain = crate::engine::open(&self.config.home).map_err(|e| Self::failed(index, format!("{e:#}")))?;
        let daemon = assemble::start_over(&self.config, domain, seams).await.map_err(|e| Self::failed(index, format!("{e:#}")))?;
        if self.scenario.world.start_watch {
            watch_starts(&daemon, &self.config.home);
        }
        self.daemon = Some(daemon);
        if let Some(count) = self.node_limit {
            self.daemon().limit_nodes(count);
        }
        self.settle().await?;
        self.pass(Duration::from_secs(1), index).await
    }

    /// The stages the task's stored launch plan chose, recorded as a launch in production records
    /// them before the task's first node starts, from what the user chose for the task.
    fn record_stages(&self, index: usize, task: &str, chosen: &alondra_core::model_selection::TaskSelection) -> Result<(), ScenarioError> {
        use alondra_engine_kernel::domain_runtime::RuntimeRecords as _;
        let task_id = alondra_domain_model::TaskId::from(task.to_owned());
        let plan = self.daemon().domain.stored_launch_plan(&task_id).map_err(|e| Self::failed(index, format!("{e:#}")))?;
        let choice = plan.and_then(|plan| plan.stages).ok_or_else(|| Self::failed(index, format!("the launch plan of {task} chose no stages")))?;
        alondra_daemon_engine::domain_orchestrator_tools::record_stages(&*self.daemon().domain, &task_id, &choice, chosen)
            .map_err(|error| Self::failed(index, format!("the stages of {task} were not recorded: {}", error.message)))
    }

    /// Whether the scenario starts the node of the task in stages.
    fn staged(&self, task: &str) -> bool {
        self.scenario.steps.iter().any(|step| matches!(step, Step::Node { task: named, stages: true, .. } if named == task))
    }

    /// Whether the scenario starts a node of the task on the provider, which then admits it.
    fn runs_on_a_provider(&self, task: &str) -> bool {
        self.scenario.steps.iter().any(|step| matches!(step, Step::Node { task: named, .. } if named == task))
    }

    fn write_home(&self, index: usize, path: &str, text: &str) -> Result<(), ScenarioError> {
        let relative = Path::new(path);
        if relative.components().any(|part| !matches!(part, std::path::Component::Normal(_))) {
            return Err(Self::failed(index, format!("{path} is not a path inside the daemon's home")));
        }
        let file = self.config.home.join(relative);
        if let Some(parent) = file.parent() {
            std::fs::create_dir_all(parent).map_err(|e| Self::failed(index, e))?;
        }
        let next = file.with_extension("next");
        std::fs::write(&next, text).map_err(|e| Self::failed(index, e))?;
        std::fs::rename(&next, &file).map_err(|e| Self::failed(index, e))
    }

    /// Lets virtual time pass, with the daemon's loops running through it, one pending deadline at a
    /// time: each wait wakes at its own instant and the daemon settles before the next, so two loops
    /// whose deadlines lie hours apart never meet in one instant, as in real time. The daemon was calm
    /// before (every step ends settled, with no thread of it working), so a stretch in which no timed
    /// wait ends wakes nobody and needs no settle.
    async fn pass(&mut self, by: Duration, index: usize) -> Result<(), ScenarioError> {
        self.spent += by;
        if self.spent > self.budget {
            return Err(ScenarioError::NoRest { at_step: index, spent_secs: self.spent.as_secs() });
        }
        let advancing = Instant::now();
        let idle = !advance_by_deadlines(by, async || self.settle().await).await?;
        self.outcome.timings.advanced(advancing, idle);
        self.peer_failure()?;
        match self.claude.as_ref().and_then(ClaudeEdge::trouble) {
            Some(trouble) => Err(Self::failed(index, format!("the Claude host: {}", trouble.0))),
            None => Ok(()),
        }
    }

    async fn rest(&mut self, max: Duration, index: usize) -> Result<(), ScenarioError> {
        let mut waited = Duration::ZERO;
        let mut quiet = 0;
        let mut revision = self.daemon().domain.state().map_err(|e| Self::failed(index, e))?.revision;
        while quiet < QUIET {
            if waited >= max {
                return Err(ScenarioError::NoRest { at_step: index, spent_secs: self.spent.as_secs() });
            }
            self.pass(Duration::from_secs(1), index).await?;
            waited += Duration::from_secs(1);
            let now = self.daemon().domain.state().map_err(|e| Self::failed(index, e))?.revision;
            if now == revision {
                quiet += 1;
            } else {
                revision = now;
                quiet = 0;
            }
        }
        Ok(())
    }

    async fn view(&self, screen: &str, client: &str, lang: &str) -> Result<Value, ScenarioError> {
        let screen = match &self.request {
            Some(request) if screen == "request:last" => format!("request:{request}"),
            _ => screen.to_owned(),
        };
        let key = screen.replace(':', "%3A");
        let path = format!("/views/{key}?protocol={}&client={client}&lang={lang}", alondra_views::VIEWS_PROTOCOL);
        let response = self.phone.get(&path).await.map_err(|e| ScenarioError::Invalid(e.to_string()))?;
        if response.status != 200 {
            return Err(ScenarioError::ActionRefused { action: format!("GET {path}"), code: response.status, body: response.body });
        }
        Ok(response.json())
    }

    async fn press(&mut self, index: usize, presentation: &str, verb: &str, typed: Option<&str>, screen: &str) -> Result<(), ScenarioError> {
        let (client, lang) = ("ios", "en");
        let view = self.view(screen, client, lang).await?;
        let found = find_action(&view, &self.subject(presentation), verb);
        let Some(action) = found else {
            return Err(ScenarioError::ActionMissing { presentation: presentation.to_owned(), action: verb.to_owned(), view: checkpoint::render(&view) });
        };
        self.send_action(index, &view, &action, verb, typed_input(typed), client, lang).await.map(drop)
    }

    /// The user edits one spec, scenario or decision of the task's proposal from its editor.
    async fn edit_spec(&mut self, index: usize, task: &str, item: &str, fields: &serde_json::Map<String, Value>) -> Result<(), ScenarioError> {
        let (client, lang) = ("ios", "en");
        let editor = self.view(&format!("task_specs:{task}"), client, lang).await?;
        let key = editor["sections"].as_array().into_iter().flatten()
            .filter(|section| section["id"] == "documents")
            .flat_map(|section| section["items"].as_array().into_iter().flatten())
            .flat_map(|item| item["items"].as_array().into_iter().flatten())
            .find(|fact| fact["value"] == item)
            .and_then(|fact| fact["link"]["key"].as_str().map(str::to_owned))
            .ok_or_else(|| ScenarioError::ActionMissing { presentation: format!("task_specs:{task}"), action: item.to_owned(), view: checkpoint::render(&editor) })?;
        let form_view = self.view(&key, client, lang).await?;
        let form = form_view["sections"].as_array().into_iter().flatten()
            .flat_map(|section| section["items"].as_array().into_iter().flatten())
            .find(|item| item["kind"] == "form" || item.get("form").is_some() || item.get("submit").is_some())
            .cloned()
            .ok_or_else(|| ScenarioError::ActionMissing { presentation: key.clone(), action: "form".into(), view: checkpoint::render(&form_view) })?;
        let form = form.get("form").cloned().unwrap_or(form);
        let mut values = serde_json::Map::new();
        for field in form["fields"].as_array().into_iter().flatten() {
            if let Some(id) = field["id"].as_str() {
                values.insert(id.to_owned(), field["value"].clone());
            }
        }
        values.extend(fields.clone());
        self.send_action(index, &form_view, &form["submit"], "spec_edit", json!({"fields": values}), client, lang).await?;
        self.settle().await
    }

    /// The user presses `verb` on the task's screen, whether the action names the task or its node.
    async fn press_task(&mut self, index: usize, task: &str, verb: &str, option: Option<&str>) -> Result<(), ScenarioError> {
        let (client, lang) = ("ios", "en");
        let screen = format!("task:{task}");
        let view = self.view(&screen, client, lang).await?;
        let state = self.daemon().domain.state().map_err(|e| Self::failed(index, e))?;
        let node = state.tasks.get(&task.to_owned().into()).and_then(|task| task.agent_id.clone()).map(|agent| agent.0);
        let found = std::iter::once(task.to_owned()).chain(node).find_map(|subject| find_action(&view, &subject, verb));
        let Some(mut action) = found else {
            return Err(ScenarioError::ActionMissing { presentation: screen, action: verb.to_owned(), view: checkpoint::render(&view) });
        };
        if let Some(option) = option {
            if !action["options"].as_array().is_some_and(|options| options.iter().any(|offered| offered["id"] == option)) {
                return Err(ScenarioError::ActionMissing { presentation: screen, action: format!("{verb} {option}"), view: checkpoint::render(&view) });
            }
            action["option_id"] = json!(option);
        }
        self.send_action(index, &view, &action, verb, json!({}), client, lang).await?;
        self.settle().await
    }

    /// The user moves `task` to the Claude account `account` with the move the task's screen offers.
    async fn move_task(&mut self, index: usize, task: &str, account: &str) -> Result<(), ScenarioError> {
        let (client, lang) = ("ios", "en");
        let screen = format!("task:{task}");
        let view = self.view(&screen, client, lang).await?;
        let Some(mut action) = find_action(&view, task, "move_task") else {
            return Err(ScenarioError::ActionMissing { presentation: screen, action: "move_task".into(), view: checkpoint::render(&view) });
        };
        let key = alondra_core::accounts::AccountKey::new(alondra_core::accounts::Provider::Claude, alondra_core::accounts::AccountId::parse(account).map_err(|why| Self::failed(index, why))?);
        action["option_id"] = key.wire_id().into();
        self.send_action(index, &view, &action, "move_task", json!({}), client, lang).await?;
        self.settle().await
    }

    /// The user writes a request on the app's new request screen; the daemon names it by the
    /// command that sent it.
    async fn new_request(&mut self, index: usize, text: &str) -> Result<String, ScenarioError> {
        let (client, lang) = ("ios", "en");
        let view = self.view("new_request", client, lang).await?;
        let Some(action) = find_action(&view, "view", "new_request") else {
            return Err(ScenarioError::ActionMissing { presentation: "new_request".into(), action: "new_request".into(), view: checkpoint::render(&view) });
        };
        self.send_action(index, &view, &action, "new_request", json!({"fields": {"text": text}}), client, lang).await
    }

    /// The user writes to the task's node from the task's screen, with the composer the app shows
    /// there: to the node that runs it, or kept on the task for the node that starts it.
    async fn tell(&mut self, index: usize, task: &str, text: &str) -> Result<(), ScenarioError> {
        let (client, lang) = ("ios", "en");
        let screen = format!("task:{task}");
        let view = self.view(&screen, client, lang).await?;
        let Some(action) = find_message(&view, task) else {
            return Err(ScenarioError::ActionMissing { presentation: screen, action: "msg".into(), view: checkpoint::render(&view) });
        };
        let before = self.told_inputs(index, task)?;
        self.send_action(index, &view, &action, "msg", json!({"text": text}), client, lang).await?;
        let Some(input) = self.told_inputs(index, task)?.into_iter().find(|input| !before.contains(input)) else {
            return Err(Self::failed(index, format!("the message to {task} left no input for its node")));
        };
        let node_has_it = self.claude.as_ref().is_some_and(|edge| edge.running(task).is_some()) && !self.pending_inputs(index, task)?.contains(&input);
        if !node_has_it {
            self.told.entry(task.to_owned()).or_default().push_back((input, text.to_owned()));
        }
        Ok(())
    }

    /// The text of the oldest message the user wrote to `task` that its node has not read: the
    /// input it became must still wait for the node, whatever happened since it was written.
    fn message_waiting(&mut self, index: usize, task: &str) -> Result<String, ScenarioError> {
        let (input, text) = self
            .told
            .get_mut(task)
            .and_then(std::collections::VecDeque::pop_front)
            .ok_or_else(|| Self::failed(index, format!("nobody wrote to {task}")))?;
        if !self.pending_inputs(index, task)?.contains(&input) {
            return Err(Self::failed(index, format!("the message the user wrote to {task} no longer waits for its node")));
        }
        Ok(text)
    }

    /// The capability the daemon issues to the node of `task` when it binds its session: once,
    /// kept by the node for as long as it runs, across restarts of the daemon. A node the daemon
    /// launched on a provider gets a new one whenever it acts, since each host that takes over its
    /// session revokes the one before.
    fn capability(&mut self, index: usize, task: &str) -> Result<String, ScenarioError> {
        if let Some(host) = self.claude.as_ref().and_then(|edge| edge.running(task)) {
            return Ok(host.capability.clone());
        }
        if let Some(capability) = self.capabilities.get(task) {
            return Ok(capability.clone());
        }
        // A node launched as in production (Codex) is the agent its launch made, not the
        // scenario's own.
        let state = self.daemon().domain.state().map_err(|e| Self::failed(index, e))?;
        let launched = state.tasks.get(&task.to_owned().into()).and_then(|task| task.agent_id.clone());
        let agent = launched.as_ref().map_or_else(|| agent_of(task), |agent| agent.0.clone());
        let capability = self.daemon().domain.bind_agent(&agent).map_err(|e| Self::failed(index, e))?;
        let capability = capability.expose_for_child_environment().to_owned();
        if launched.is_none() {
            self.capabilities.insert(task.to_owned(), capability.clone());
        }
        Ok(capability)
    }

    /// A tool of the node of `task`, called as `alondra mcp-node` calls it: the command's fields at
    /// the tool's route, with the session's capability. With `refused`, the daemon must turn it
    /// down with that code.
    async fn node_command(&mut self, index: usize, task: &str, path: &str, refused: Option<&str>, command: Command) -> Result<(), ScenarioError> {
        self.node_command_with(index, task, "POST", path, refused, command).await
    }

    /// Runs `command` as the node of `task` calls it, with `method` on `path`.
    async fn node_command_with(&mut self, index: usize, task: &str, method: &str, path: &str, refused: Option<&str>, command: Command) -> Result<(), ScenarioError> {
        let capability = self.capability(index, task)?;
        self.commands += 1;
        let state = self.daemon().domain.state().map_err(|e| Self::failed(index, e))?;
        let mut body = serde_json::to_value(&command).map_err(|e| Self::failed(index, e))?;
        let fields = body.as_object_mut().ok_or_else(|| Self::failed(index, "a command is an object"))?;
        fields.remove("kind");
        fields.insert("data_epoch".into(), json!(state.data_epoch));
        fields.insert("command_id".into(), json!(format!("node-{}", self.commands)));
        fields.insert("expected_revision".into(), json!(0));
        let addr = std::net::SocketAddr::new(self.config.listen, self.config.port);
        let response = crate::http::node_call(addr, method, &capability, path, &body).await.map_err(|e| Self::failed(index, e))?;
        let code = (response.status >= 300).then(|| response.json()["code"].as_str().unwrap_or_default().to_owned());
        self.refusal = code.is_some().then(|| response.json()["message"].as_str().unwrap_or_default().to_owned());
        match (refused, code) {
            (None, None) => Ok(()),
            (Some(wanted), Some(code)) if wanted == code => Ok(()),
            (Some(wanted), None) => Err(Self::failed(index, format!("the daemon accepted {path}; the case expects it refused with {wanted}"))),
            (_, Some(_)) => Err(ScenarioError::ActionRefused { action: format!("{method} {path}"), code: response.status, body: response.body }),
        }
    }

    /// A step of the sign-in of the card of the tasks that wait for an MCP server whose id starts
    /// with `card`, sent as the apps send it, and what the daemon answered.
    async fn mcp_sign_in(&mut self, index: usize, card: &str, step: &str) -> Result<Value, ScenarioError> {
        let state = self.daemon().domain.state().map_err(|e| Self::failed(index, e))?;
        let Some(waiting) = state.mcp_waiting().into_iter().find(|waiting| waiting.card.0.starts_with(card)) else {
            return Err(Self::failed(index, format!("no task waits for an MCP server on a card {card}…")));
        };
        let path = format!("/mcp-sign-ins/{}/{step}", waiting.card.0);
        let response = self.phone.post(&path, &json!({})).await.map_err(|e| Self::failed(index, e))?;
        if response.status >= 300 {
            return Err(ScenarioError::ActionRefused { action: format!("POST {path}"), code: response.status, body: response.body });
        }
        Ok(response.json())
    }

    /// The user presses the option of a card, as the app does it from the view of the home.
    async fn answer(&mut self, index: usize, card: &str, option: &str, typed: Option<&str>) -> Result<(), ScenarioError> {
        let (client, lang) = ("ios", "en");
        let view = self.view("home", client, lang).await?;
        let Some(action) = find_option(&view, card, option) else {
            return Err(ScenarioError::ActionMissing { presentation: card.to_owned(), action: option.to_owned(), view: checkpoint::render(&view) });
        };
        self.send_action(index, &view, &action, option, typed_input(typed), client, lang).await.map(drop)
    }

    /// The home as the user reads it now, and the reply it offers on `card`.
    async fn replying(&self, card: &str) -> Result<(Value, Value), ScenarioError> {
        let view = self.view("home", "ios", "en").await?;
        match find_reply(&view, card) {
            Some(action) => Ok((view, action)),
            None => Err(ScenarioError::ActionMissing { presentation: card.to_owned(), action: "reply".into(), view: checkpoint::render(&view) }),
        }
    }

    /// Sends the action as the app does and answers the id of the command that carried it.
    async fn send_action(&mut self, index: usize, view: &Value, action: &Value, verb: &str, input: Value, client: &str, lang: &str) -> Result<String, ScenarioError> {
        let (command_id, response) = self.post_action(index, view, action, input, client, lang).await?;
        if response.status >= 300 || response.json()["outcome"] != "applied" {
            return Err(ScenarioError::ActionRefused { action: verb.to_owned(), code: response.status, body: response.body });
        }
        Ok(command_id)
    }

    async fn post_action(&mut self, index: usize, view: &Value, action: &Value, input: Value, client: &str, lang: &str) -> Result<(String, crate::http::Response), ScenarioError> {
        self.commands += 1;
        let command_id = format!("00000000-0000-4000-8000-{:012x}", self.commands);
        let body = json!({
            "protocol": alondra_views::VIEWS_PROTOCOL,
            "command_id": command_id,
            "data_epoch": view["data_epoch"],
            "client": client, "lang": lang,
            "action_id": action["id"],
            "option_id": action.get("option_id").cloned().unwrap_or(Value::Null),
            "input": input,
        });
        let response = self.phone.post("/actions", &body).await.map_err(|e| Self::failed(index, e))?;
        Ok((command_id, response))
    }

    async fn checkpoint(&mut self, _index: usize, checkpoint: &Checkpoint) -> Result<(), ScenarioError> {
        let started = Instant::now();
        let read = self.read_checkpoint(checkpoint).await;
        self.outcome.timings.checkpointed(started);
        read
    }

    async fn read_checkpoint(&mut self, checkpoint: &Checkpoint) -> Result<(), ScenarioError> {
        // The gauges of the home screen come from the sample of the Mac taken at this instant: the
        // checkpoint waits until the sampler published it, however late its blocking job ran.
        self.mac.wait_for_published_samples().await;
        if checkpoint.settled_accounts {
            self.daemon().settle_scenario_gauges();
        }
        let mut files = Files::new();
        let scenario_folder = self.config.home.parent().ok_or_else(|| ScenarioError::Invalid("the home has no folder".into()))?.to_string_lossy().into_owned();
        let world = &self.scenario.world;
        for screen in &checkpoint.screens {
            for client in &world.clients {
                for lang in &world.langs {
                    let mut view = self.view(screen, client, lang).await?;
                    checkpoint::normalize(&mut view, &scenario_folder);
                    files.insert(format!("{}.{client}.{lang}.json", screen.replace(':', "-")), checkpoint::render(&view));
                }
            }
        }
        let sent = checkpoint.pushes.then(|| self.pushes.take());
        if let Some(sent) = &sent {
            let mut rendered = Value::Array(
                checkpoint::settled(sent)
                    .into_iter()
                    .map(|push| {
                        let device = if push.device == self.phone.device() { "<phone>" } else { push.device.as_str() };
                        json!({"device": device, "delivery": push.delivery, "with_sound": push.with_sound, "payload": push.payload})
                    })
                    .collect(),
            );
            checkpoint::normalize(&mut rendered, &scenario_folder);
            files.insert("pushes.json".into(), checkpoint::render(&rendered));
        }
        for expect in &checkpoint.expect {
            self.expect(&checkpoint.name, expect, sent.as_deref()).await?;
        }
        if let Some(case) = self.accepted {
            let differences = checkpoint::compare(&checkpoint::accepted(case, &checkpoint.name), &files);
            if !differences.is_empty() {
                return Err(ScenarioError::CheckpointDiff { checkpoint: checkpoint.name.clone(), differences, daemon_log: self.daemon_log.lines() });
            }
        }
        self.outcome.checkpoints.push((checkpoint.name.clone(), files));
        Ok(())
    }

    async fn expect(&self, checkpoint: &str, expect: &Expect, sent: Option<&[SentPush]>) -> Result<(), ScenarioError> {
        let failed = |expected: String, actual: String| ScenarioError::ExpectFailed { checkpoint: checkpoint.to_owned(), expected, actual };
        match expect {
            Expect::SharedTuiFeed { max_requests, max_verifications } => {
                let (requests, verifications) = self.phone.shared_tui_feed_work(self.daemon()).await
                    .map_err(|error| failed("two pending signed TUI feeds".into(), error))?;
                if requests > *max_requests || verifications > *max_verifications {
                    return Err(failed(format!("at most {max_requests} feed requests and {max_verifications} signature verifications"),
                        format!("requests={requests}, verifications={verifications}")));
                }
            }
            Expect::ReadIndexCards { max_passes } => {
                let state = self.daemon().domain.state().map_err(|error| ScenarioError::Invalid(error.to_string()))?;
                let cards = state.interactions.len() as u64;
                let waiting = state.tasks.values().filter(|task| !task.over() && !task.archived && !task.started && task.agent_id.is_none()).count();
                if cards == 0 || waiting < 2 {
                    return Err(failed("multiple unstarted tasks and nonempty card history".into(), format!("waiting={waiting}, cards={cards}")));
                }
                let before = alondra_domain_model::measure::cards_read();
                std::hint::black_box(alondra_domain_model::ReadIndex::build(&state));
                let reads = alondra_domain_model::measure::cards_read() - before;
                let limit = max_passes.saturating_mul(cards);
                if reads > limit {
                    return Err(failed(format!("at most {limit} card reads to build the read index"),
                        format!("reads={reads}, waiting={waiting}, cards={cards}")));
                }
            }
            Expect::TaskPresentationReads { max_reads } => {
                use alondra_views::{Client, Lang, LiveSnapshot, LiveStartWait, RenderContext, Transport};
                let read = self.daemon().domain.read();
                let state = read.state();
                let cards = state.interactions.len();
                let waiting: Vec<_> = state.tasks.values()
                    .filter(|task| !task.over() && !task.archived && !task.started && task.agent_id.is_none())
                    .collect();
                if cards == 0 || waiting.len() < 2 {
                    return Err(failed("multiple unstarted tasks and nonempty card history".into(),
                        format!("waiting={}, cards={cards}", waiting.len())));
                }
                let mut live = LiveSnapshot::default();
                let mut screens = vec!["tasks".to_owned()];
                for task in &waiting {
                    let situation = read.index().task(&task.id).map(|reading| reading.situation);
                    if situation != Some(alondra_domain_model::Situation::Waiting(alondra_domain_model::WaitsFor::Slot)) {
                        return Err(failed(format!("unstarted task {} waits for a slot", task.id), format!("{situation:?}")));
                    }
                    live.start_waits.insert(task.id.0.clone(), LiveStartWait::Room);
                    screens.push(format!("task:{}", task.id));
                }
                for lang in [Lang::En, Lang::Es] {
                    for client in [Client::Ios, Client::Mac, Client::Tui] {
                        for screen in &screens {
                            let context = RenderContext { domain: state, index: read.index(), live: &live,
                                client, lang, transport: Transport::Relay, cursor: "scenario", rendered_at: "" };
                            let before = alondra_domain_model::measure::cards_read();
                            let view = std::hint::black_box(alondra_views::build(screen, context));
                            let reads = alondra_domain_model::measure::cards_read() - before;
                            view.map_err(|error| failed(format!("{screen} renders for {client:?} in {lang:?}"), format!("{error:?}")))?;
                            if reads > *max_reads {
                                return Err(failed(format!("at most {max_reads} card reads to render {screen} for {client:?} in {lang:?}"),
                                    format!("reads={reads}, waiting={}, cards={cards}", waiting.len())));
                            }
                        }
                    }
                }
            }
            Expect::StartProblemReads { max_passes } => {
                let state = self.daemon().domain.state().map_err(|error| ScenarioError::Invalid(error.to_string()))?;
                let cards = state.interactions.len() as u64;
                let tasks = state.tasks.values().filter(|task| !task.over() && !task.archived).count();
                if cards == 0 || tasks < 2 {
                    return Err(failed("multiple open tasks and nonempty card history".into(), format!("{tasks} tasks, {cards} cards")));
                }
                let rest = self.daemon().domain.orchestrator_rests.load(std::sync::atomic::Ordering::Relaxed);
                let before = alondra_domain_model::measure::cards_read();
                std::hint::black_box(alondra_engine_orchestrator::orchestrator_inbox::replans(&state, rest));
                let replans = alondra_domain_model::measure::cards_read() - before;
                let before = alondra_domain_model::measure::cards_read();
                std::hint::black_box(state.react(&Default::default()));
                let reactions = alondra_domain_model::measure::cards_read() - before;
                let limit = max_passes.saturating_mul(cards);
                if replans > limit || reactions > limit {
                    return Err(failed(format!("at most {limit} card reads per start-problem pass"),
                        format!("replans={replans}, reactions={reactions}, tasks={tasks}, cards={cards}")));
                }
            }
            Expect::GhCalls { calls } => {
                let actual = self.github.gh_calls();
                if &actual != calls {
                    return Err(failed(format!("{calls:?}"), format!("{actual:?}")));
                }
            }
            Expect::SweepReads { reads } => {
                let actual = self.github.sweep_reads();
                if &actual != reads {
                    return Err(failed(format!("{reads:?}"), format!("{actual:?}")));
                }
            }
            Expect::PrStateIn { repository, pr, state } => {
                let actual = self.github.state_in(repository, *pr);
                if actual != Some(*state) {
                    return Err(failed(format!("PR {pr} of {repository} {state:?}"), format!("{actual:?}")));
                }
            }
            Expect::GithubReads { min, max } => {
                let reads = self.github.pr_reads();
                if !(*min..=*max).contains(&reads) {
                    return Err(failed(format!("between {min} and {max} reads of pull requests"), reads.to_string()));
                }
            }
            Expect::PrMergedInto { pr, branch } => {
                let actual = self.github.merged_into(*pr);
                if actual.as_deref() != Some(branch.as_str()) {
                    return Err(failed(format!("PR {pr} merged into {branch}"), format!("{actual:?}")));
                }
            }
            Expect::TranscriptsPlayed => {
                let peer = self.peer.as_ref().ok_or_else(|| ScenarioError::Invalid("no step of this case starts a provider".into()))?;
                let seen = peer.seen.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if seen.remaining.len() != peer.hosts || seen.unplayed() != 0 {
                    return Err(failed(
                        format!("{} hosts that played their transcripts to the end", peer.hosts),
                        format!("{} hosts started, {} lines left to play: {:?}", seen.remaining.len(), seen.unplayed(), seen.remaining),
                    ));
                }
            }
            Expect::HandedOff { host, holds } => {
                let peer = self.peer.as_ref().ok_or_else(|| ScenarioError::Invalid("no step of this case starts a provider".into()))?;
                let seen = peer.seen.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                let handed = host.checked_sub(1).and_then(|index| seen.handoffs.get(index));
                if !handed.and_then(Option::as_deref).is_some_and(|context| context.contains(holds.as_str())) {
                    return Err(failed(format!("host {host} handed the task's context, holding {holds:?}"), format!("{handed:?}")));
                }
            }
            Expect::NoPushes { delivery } => {
                let sent = sent.ok_or_else(|| ScenarioError::Invalid("a check on pushes needs `pushes = true` on its checkpoint".into()))?;
                let unwanted: Vec<&SentPush> = sent.iter().filter(|push| delivery.as_deref().is_none_or(|kind| push.delivery == kind)).collect();
                if !unwanted.is_empty() {
                    let kind = delivery.as_deref().unwrap_or("any");
                    return Err(failed(format!("no {kind} push"), format!("{unwanted:?}")));
                }
            }
            Expect::Badge { count } => {
                let sent = sent.ok_or_else(|| ScenarioError::Invalid("a check on pushes needs `pushes = true` on its checkpoint".into()))?;
                let actual = sent.iter().rev().find(|push| push.delivery == "badge").and_then(|push| push.payload.pointer("/aps/badge").and_then(Value::as_u64));
                if actual != Some(*count) {
                    return Err(failed(format!("the icon badge set to {count}"), format!("{actual:?}")));
                }
            }
            Expect::ViewShows { screen, text: wanted, present } => {
                let rendered = checkpoint::render(&self.view(screen, "ios", "en").await?);
                if rendered.contains(wanted.as_str()) != *present {
                    let verb = if *present { "shows" } else { "does not show" };
                    return Err(failed(format!("{screen} {verb} {wanted:?}"), rendered));
                }
            }
            Expect::OrchestratorStarts { count } => {
                let edge = self.claude.as_ref().ok_or_else(|| ScenarioError::Invalid("a case with Codex or Antigravity nodes plays no orchestrator".into()))?;
                let started = edge.orchestrator().starts().len();
                if started != *count {
                    return Err(failed(format!("{count} batches of the orchestrator started"), format!("{started}")));
                }
            }
            Expect::Answered { task, request, answer } => {
                let edge = self.claude.as_ref().ok_or_else(|| ScenarioError::Invalid("a case with Codex or Antigravity nodes plays no Claude host".into()))?;
                let actual = edge.answer_of(task, request).unwrap_or_else(|| "none".into());
                if actual != *answer {
                    return Err(failed(format!("the permission {request} of {task} answered {answer}"), actual));
                }
            }
            Expect::Hosts { task, started, running, sessions, last_account } => {
                let (count, alive, held) = match (&self.claude, &self.peer) {
                    (Some(edge), _) => {
                        let hosts = edge.hosts_of(task);
                        let held: BTreeSet<&str> = hosts.iter().map(|host| host.session.as_str()).collect();
                        (hosts.len(), hosts.iter().filter(|host| host.alive()).count(), held.len())
                    }
                    (None, Some(peer)) => {
                        let seen = peer.seen.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                        (seen.hosts.len(), seen.running(), seen.sessions())
                    }
                    (None, None) => return Err(ScenarioError::Invalid("a case with no node of a provider starts no host".into())),
                };
                if (started.unwrap_or(count), alive, held) != (count, *running, *sessions) {
                    let started = started.map_or_else(|| "any number of".to_owned(), |started| started.to_string());
                    return Err(failed(
                        format!("{started} hosts started for {task}, {running} running, {sessions} sessions"),
                        format!("{count} started, {alive} running, {held} sessions"),
                    ));
                }
                if let Some(account) = last_account {
                    let edge = self.claude.as_ref().ok_or_else(|| ScenarioError::Invalid("a case with Codex or Antigravity nodes plays no Claude host".into()))?;
                    let last = edge.hosts_of(task).last().map(|host| host.account.clone());
                    if last.as_deref() != Some(account.as_str()) {
                        return Err(failed(format!("the last host of {task} ran on {account}"), last.map_or_else(|| "no host started".to_owned(), |last| format!("it ran on {last}"))));
                    }
                }
            }
            Expect::CacheWritten { task, max } => {
                let edge = self.claude.as_ref().ok_or_else(|| ScenarioError::Invalid("a case with Codex or Antigravity nodes plays no Claude host".into()))?;
                match edge.first_written(task) {
                    Some(written) if written <= *max => {}
                    written => return Err(failed(format!("the first request of the last host of {task} wrote at most {max} tokens to the prompt cache"),
                        written.map_or_else(|| "it answered nothing that says".to_owned(), |written| format!("it wrote {written}")))),
                }
            }
            Expect::WorktreeRemoved { task } => {
                let top = self.worktrees.get(task).ok_or_else(|| ScenarioError::Invalid(format!("task {task} has no worktree")))?;
                if top.exists() {
                    return Err(failed(format!("the worktree of {task} is removed"), format!("{} is on disk", top.display())));
                }
            }
            Expect::UnrecordedWorktreeKept { name } => {
                let top = self.unrecorded.get(name).ok_or_else(|| ScenarioError::Invalid(format!("no worktree {name} was added")))?;
                if !top.is_dir() {
                    return Err(failed(format!("the worktree {name} no task recorded is on disk"), format!("{} is gone", top.display())));
                }
                let listed: Vec<PathBuf> = alondra_core::unrecorded_worktrees::read(&self.config.home).into_iter().map(|path| path.canonicalize().unwrap_or(path)).collect();
                if !listed.contains(top) {
                    return Err(failed(format!("the home lists {} for doctor", top.display()), format!("{listed:?}")));
                }
            }
            Expect::WorktreeFile { task, path, text, png } => {
                let top = self.worktrees.get(task).ok_or_else(|| ScenarioError::Invalid(format!("task {task} has no worktree")))?;
                if let Some(size) = png {
                    let actual = std::fs::read(top.join(path)).ok();
                    if actual.as_deref() != Some(&crate::format::synthetic_png(*size)[..]) {
                        return Err(failed(format!("{path} of {task}: the PNG of {size:?}"), format!("{:?} bytes", actual.map(|bytes| bytes.len()))));
                    }
                    return Ok(());
                }
                let actual = std::fs::read_to_string(top.join(path)).ok();
                if actual != *text {
                    return Err(failed(format!("{path} of {task}: {text:?}"), format!("{actual:?}")));
                }
            }
            Expect::WorktreeBranch { task, branch, at } => {
                let on = self.git_output(0, task, &["symbolic-ref", "--short", "HEAD"]).map(|name| name.trim().to_owned()).unwrap_or_default();
                if on != *branch {
                    return Err(failed(format!("the worktree of {task} has branch {branch} checked out"), format!("{on:?}")));
                }
                if let Some(reference) = at {
                    let head = self.git_output(0, task, &["rev-parse", "HEAD"]).map(|head| head.trim().to_owned()).unwrap_or_default();
                    let wanted = self.git_output(0, task, &["rev-parse", reference]).map(|commit| commit.trim().to_owned()).unwrap_or_default();
                    if head.is_empty() || head != wanted {
                        return Err(failed(format!("branch {branch} of {task} at {reference}"), format!("{head} where {reference} is {wanted:?}")));
                    }
                }
            }
            Expect::PrOwner { pr, task } => {
                let domain_state = self.daemon().domain.state().map_err(|e| ScenarioError::Invalid(e.to_string()))?;
                let actual = domain_state.pull_requests.get(&self.pr_id(*pr)).map(|pr| pr.task_id.0.clone());
                if actual.as_deref() != Some(task.as_str()) {
                    return Err(failed(format!("pull request {pr} belongs to {task}"), format!("{actual:?}")));
                }
            }
            Expect::OpenRecords { pr, task, records } => {
                let domain_state = self.daemon().domain.state().map_err(|e| ScenarioError::Invalid(e.to_string()))?;
                let actual = domain_state.tasks.get(&task.as_str().into()).map_or(0, |held| domain_state.open_prs(held).filter(|record| record.number == *pr).count());
                if actual != *records {
                    return Err(failed(format!("task {task} holds {records} open records of pull request {pr}"), actual.to_string()));
                }
            }
            Expect::NoBranchUpdate { pr } => {
                let domain_state = self.daemon().domain.state().map_err(|e| ScenarioError::Invalid(e.to_string()))?;
                if let Some(refresh) = domain_state.branch_refreshes.get(&self.pr_id(*pr)) {
                    return Err(failed(format!("no update of the branch of pull request {pr} is recorded"), format!("{} to {} ({})", refresh.from_head, refresh.to_head, refresh.state.as_str())));
                }
            }
            Expect::PrHead { pr, task, moved } => {
                let origin = self.origins.get(task).ok_or_else(|| ScenarioError::Invalid(format!("the repository of task {task} has no remote")))?;
                let git = |args: &[&str]| -> Result<(bool, String), ScenarioError> {
                    let output = std::process::Command::new("git").arg("-C").arg(origin).env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_NOSYSTEM", "1").env("GIT_AUTHOR_DATE", GIT_DATE).env("GIT_COMMITTER_DATE", GIT_DATE)
                        .args(args).output().map_err(|e| ScenarioError::Invalid(e.to_string()))?;
                    Ok((output.status.success(), String::from_utf8_lossy(&output.stdout).trim().to_owned()))
                };
                let remote = git(&["rev-parse", &format!("refs/heads/{}", self.github.head_ref_of(*pr))])?.1;
                let worktree = self.git_output(0, task, &["rev-parse", "HEAD"]).map(|head| head.trim().to_owned()).unwrap_or_default();
                let pushed = self.heads.get(pr).cloned().unwrap_or_default();
                let holds_main = git(&["merge-base", "--is-ancestor", "main", &remote])?.0;
                let actual = format!("remote {remote}, worktree {worktree}, pushed {pushed}, holds main {holds_main}");
                let wanted = remote == worktree && (remote != pushed) == *moved && (!*moved || holds_main);
                if !wanted {
                    let expected = if *moved { "a new head that holds main" } else { "the head the node pushed" };
                    return Err(failed(format!("PR {pr} and the worktree of {task} at {expected}"), actual));
                }
            }
            Expect::NodeTold { text, times } => {
                let edge = self.claude.as_ref().ok_or_else(|| ScenarioError::Invalid("a case with Codex or Antigravity nodes plays no Claude host".into()))?;
                let told = edge.prompts().iter().filter(|prompt| prompt.contains(text.as_str())).count();
                if told != *times {
                    return Err(failed(format!("Claude took {times} prompts that hold {text:?}"), format!("{told}: {:?}", edge.prompts())));
                }
            }
            Expect::NoCards { task } => {
                let state = self.daemon().domain.state().map_err(|e| ScenarioError::Invalid(e.to_string()))?;
                let task_id = alondra_domain_model::TaskId::from(task.as_str());
                let about: Vec<String> = state.interactions.values()
                    .filter(|card| state.open(card) && matches!(card.recipient, alondra_domain_model::Recipient::User))
                    .filter(|card| matches!(&card.scope, alondra_domain_model::Scope::Task { task_id: of } if *of == task_id)
                        || matches!(&card.subject, Some(alondra_domain_model::InteractionSubject::PullRequest { pr_id })
                            if state.pull_requests.get(pr_id).is_some_and(|pr| pr.task_id == task_id)))
                    .map(|card| card.id.0.clone()).collect();
                if !about.is_empty() {
                    return Err(failed(format!("no open card of the user about {task}"), format!("{about:?}")));
                }
            }
            Expect::NoUserCard => {
                let home = self.view("home", "ios", "en").await?;
                let queue = home["sections"].as_array().into_iter().flatten().find(|section| section["id"] == "queue");
                let cards = queue.and_then(|section| section["items"].as_array()).cloned().unwrap_or_default();
                if !cards.is_empty() {
                    return Err(failed("no card waits for the user".into(), checkpoint::render(&Value::Array(cards))));
                }
            }
            Expect::NoCardOpened { prefix } => {
                let state = self.daemon().domain.state().map_err(|e| ScenarioError::Invalid(e.to_string()))?;
                let opened: Vec<String> = state.interactions.keys().filter(|id| id.0.starts_with(prefix.as_str())).map(|id| id.0.clone()).collect();
                if !opened.is_empty() {
                    return Err(failed(format!("no card {prefix}…"), format!("{opened:?}")));
                }
            }
            Expect::StallCase { task, open: expected } => {
                use alondra_domain_model::{InteractionPayload, Recipient, Scope, SystemCard};
                let state = self.daemon().domain.state().map_err(|e| ScenarioError::Invalid(e.to_string()))?;
                let open = state.interactions.values().any(|card| {
                    card.system_card == Some(SystemCard::Stalled)
                        && card.recipient == Recipient::Orchestrator
                        && matches!(&card.scope, Scope::Task { task_id } if task_id.0 == *task)
                        && !card.withdrawn
                        && matches!(card.payload, InteractionPayload::Question { answer: None, .. })
                });
                if open != *expected {
                    let cards: Vec<String> = state.interactions.values().map(|card| format!("{} {:?} {:?}", card.id.0, card.system_card, card.recipient)).collect();
                    let wanted = if *expected { "an open case" } else { "no open case" };
                    return Err(failed(format!("{wanted} of {task} for the orchestrator"), format!("{cards:?}")));
                }
            }
            Expect::TaskState { task, state } => {
                let domain_state = self.daemon().domain.state().map_err(|e| ScenarioError::Invalid(e.to_string()))?;
                let actual = domain_state.tasks.get(&task.clone().into()).map(|task| task.state);
                if actual != Some(*state) {
                    return Err(failed(format!("task {task} {state:?}"), format!("{actual:?}")));
                }
            }
        }
        Ok(())
    }
}

/// The action `verb` of the card of `presentation`, as the view serves it: the action whose id
/// reads as that verb on that presentation.
fn find_action(view: &Value, presentation: &str, verb: &str) -> Option<Value> {
    fn walk<'a>(value: &'a Value, found: &mut Vec<&'a Value>) {
        match value {
            Value::Object(map) => {
                if map.get("id").and_then(Value::as_str).is_some() {
                    found.push(value);
                }
                map.values().for_each(|inner| walk(inner, found));
            }
            Value::Array(items) => items.iter().for_each(|inner| walk(inner, found)),
            _ => {}
        }
    }
    let mut candidates = Vec::new();
    walk(view, &mut candidates);
    candidates
        .into_iter()
        .find(|candidate| {
            candidate["id"]
                .as_str()
                .and_then(|id| ActionId::parse(id).ok())
                .is_some_and(|id| id.verb.as_str() == verb && id.subject == presentation)
        })
        .cloned()
}

/// The action of the card whose subject starts with `card` that carries the option `option`.
fn find_option(view: &Value, card: &str, option: &str) -> Option<Value> {
    fn walk<'a>(value: &'a Value, found: &mut Vec<&'a Value>) {
        match value {
            Value::Object(map) => {
                if map.get("id").and_then(Value::as_str).is_some() {
                    found.push(value);
                }
                map.values().for_each(|inner| walk(inner, found));
            }
            Value::Array(items) => items.iter().for_each(|inner| walk(inner, found)),
            _ => {}
        }
    }
    let mut candidates = Vec::new();
    walk(view, &mut candidates);
    candidates
        .into_iter()
        .find(|candidate| {
            candidate.get("option_id").and_then(Value::as_str) == Some(option)
                && candidate["id"].as_str().and_then(|id| ActionId::parse(id).ok()).is_some_and(|id| id.subject.starts_with(card))
        })
        .cloned()
}

/// The reply field of the card `card` of a view.
fn find_reply(view: &Value, card: &str) -> Option<Value> {
    match view {
        Value::Object(map) if map.get("id").and_then(Value::as_str) == Some(card) && map.contains_key("reply") => Some(map["reply"].clone()),
        Value::Object(map) => map.values().find_map(|inner| find_reply(inner, card)),
        Value::Array(items) => items.iter().find_map(|inner| find_reply(inner, card)),
        _ => None,
    }
}

/// An error the API answers with, as the SDK names it: only one of the SDK's own.
fn api_error(index: usize, error: &str, status: Option<u16>) -> Result<ApiError, ScenarioError> {
    if !crate::claude_host::assistant_errors().iter().any(|known| known == error) {
        return Err(Context::failed(index, format!("`{error}` is no error the SDK reports (sdk-errors.json)")));
    }
    Ok(ApiError { error: error.to_owned(), status, ..ApiError::default() })
}

fn typed_input(typed: Option<&str>) -> Value {
    typed.map_or_else(|| json!({}), |typed| json!({"text": typed}))
}

/// The composer of the task's screen: a message to the node that runs the task, or one kept on the
/// task when no node runs it.
fn find_message(view: &Value, task: &str) -> Option<Value> {
    fn walk<'a>(value: &'a Value, found: &mut Vec<&'a Value>) {
        match value {
            Value::Object(map) => {
                if map.get("id").and_then(Value::as_str).is_some() {
                    found.push(value);
                }
                map.values().for_each(|inner| walk(inner, found));
            }
            Value::Array(items) => items.iter().for_each(|inner| walk(inner, found)),
            _ => {}
        }
    }
    let mut candidates = Vec::new();
    walk(view, &mut candidates);
    candidates
        .into_iter()
        .find(|candidate| {
            candidate["id"].as_str().and_then(|id| ActionId::parse(id).ok()).is_some_and(|id| match id.verb {
                alondra_views::action_id::Verb::Msg => id.extra.as_deref() == Some(task),
                alondra_views::action_id::Verb::TaskMsg => id.subject == task,
                _ => false,
            })
        })
        .cloned()
}

/// A ledger entry as `main` writes it: `Task` keeps the fingerprints of the task and adds a line
/// of its own on top; `Own` changes every fingerprint into another one that only `main` holds.
fn recorded_on_main(kind: crate::format::MainLedger, entry: &str) -> String {
    if kind == crate::format::MainLedger::Task {
        return format!("# Recorded on main\n{entry}");
    }
    let mut written = String::new();
    let mut rest = entry;
    while let Some(at) = rest.find("sha256:") {
        let (before, from) = rest.split_at(at + "sha256:".len());
        let digits = from.chars().take_while(char::is_ascii_hexdigit).count();
        written.push_str(before);
        written.extend(from[..digits].chars().filter_map(|digit| digit.to_digit(16)).filter_map(|digit| char::from_digit((digit + 1) % 16, 16)));
        rest = &from[digits..];
    }
    written.push_str(rest);
    written
}

fn reads_probata(top: &Path) -> bool {
    let settings = std::fs::read_to_string(top.join("alondra.toml")).ok().and_then(|text| toml::from_str::<toml::Table>(&text).ok());
    settings.as_ref().and_then(|settings| settings.get("specs")?.get("engine")?.as_str()) == Some("probata")
}

/// The ledger entries, met, that the spec engine owes for the files under `top`, as
/// `spec_run` and `record_validation` write them.
/// Which of the entries the spec engine owes a worktree are written.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Owed {
    Everything,
    Suites,
}

fn owed_ledger(top: &Path, owed: Owed) -> Result<Vec<crate::format::ProposedFile>, String> {
    use alondra_domain_model::specs::engine;
    let tree = WorkingTree::of(top).map_err(|e| e.to_string())?;
    let project = engine::load(&tree).map_err(|problems| format!("{problems:?}"))?;
    let mut files = vec![];
    for item in project.report(None).items.iter().filter(|item| item.state != engine::State::Valid) {
        let entry = match item.kind {
            engine::Kind::Suite => project.suite_passed(&item.component, item.subject.rsplit('/').next().unwrap_or_default()),
            engine::Kind::Passes => continue,
            _ if owed == Owed::Suites => continue,
            kind => project.verdict(&item.subject, kind, engine::Verdict::Met, &evidence_of(&project, &tree, &item.subject, kind)),
        }.map_err(|problem| problem.message)?;
        files.push(crate::format::ProposedFile { path: entry.path, text: Some(String::from_utf8_lossy(&entry.bytes).into_owned()), source: None, png: None });
    }
    Ok(files)
}

/// The files of a worktree as a commit of the whole tree would hold them, without git's own folder.
struct WorkingTree(std::collections::BTreeMap<String, Vec<u8>>);

impl WorkingTree {
    fn of(top: &std::path::Path) -> std::io::Result<Self> {
        let mut files = std::collections::BTreeMap::new();
        let mut folders = vec![top.to_path_buf()];
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(&folder)? {
                let entry = entry?;
                let path = entry.path();
                if entry.file_name() == ".git" {
                    continue;
                }
                if entry.file_type()?.is_dir() {
                    folders.push(path);
                } else if let Ok(relative) = path.strip_prefix(top) {
                    files.insert(relative.to_string_lossy().replace('\\', "/"), std::fs::read(&path)?);
                }
            }
        }
        Ok(Self(files))
    }
}

impl alondra_domain_model::specs::Files for WorkingTree {
    fn paths(&self) -> Vec<String> {
        self.0.keys().cloned().collect()
    }

    fn read(&self, path: &str) -> Option<Vec<u8>> {
        self.0.get(path).cloned()
    }
}

/// The committed captures a capture judgment's `@evidence` names, as `record_validation` takes
/// them.
fn evidence_of(project: &alondra_domain_model::specs::engine::Project, tree: &dyn alondra_domain_model::specs::Files, subject: &str, kind: alondra_domain_model::specs::engine::Kind) -> Vec<alondra_domain_model::specs::engine::Evidence> {
    use alondra_domain_model::specs::engine;
    let pattern = project.specs().iter().flat_map(|loaded| loaded.spec.scenarios.iter().map(move |scenario| (format!("{}/{}", loaded.spec.id, scenario.id), scenario)))
        .find(|(id, _)| id == subject && kind == engine::Kind::Judged)
        .and_then(|(_, scenario)| scenario.judgment.as_ref()?.pattern.clone());
    pattern.into_iter().flat_map(|pattern| tree.paths().into_iter().filter(move |path| engine::matches(&pattern, path)))
        .filter_map(|path| tree.read(&path).map(|bytes| engine::Evidence { name: path, bytes }))
        .collect()
}

/// Moves the virtual clock forward by `by`, stopping at each deadline pending on it in turn, as the
/// real time would: what wakes at one deadline acts, and `woken` lets it settle, before the next
/// deadline comes, so a loop that waits again inside `by` wakes again inside it. `woken` runs after
/// each stretch in which a timed wait ended or a thread worked; the result says whether it ran.
pub async fn advance_by_deadlines<E>(by: Duration, mut woken: impl AsyncFnMut() -> Result<(), E>) -> Result<bool, E> {
    let end = alondra_core::clock::instant() + by;
    let mut any = false;
    loop {
        let left = end.saturating_duration_since(alondra_core::clock::instant());
        let next = alondra_core::clock::next_deadline_within(left);
        let step = next.unwrap_or(left);
        let wakes = alondra_core::clock::working() != 0 || alondra_core::clock::deadline_within(step);
        alondra_core::clock::advance(step).await;
        for _ in 0..16 {
            tokio::task::yield_now().await;
        }
        if wakes {
            any = true;
            woken().await?;
        }
        if next.is_none() {
            return Ok(any);
        }
    }
}

/// What git prints for `args` run at `dir`, trimmed, with the scenario's author and date and no
/// configuration of the Mac's.
fn git_output(dir: &Path, args: &[&str]) -> Result<String, String> {
    let output = std::process::Command::new("git").current_dir(dir).env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_AUTHOR_DATE", GIT_DATE).env("GIT_COMMITTER_DATE", GIT_DATE)
        .args(["-c", "user.name=Ana", "-c", "user.email=ana@example.com"]).args(args).output().map_err(|e| e.to_string())?;
    if !output.status.success() {
        return Err(format!("git {args:?}: {}", String::from_utf8_lossy(&output.stderr)));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}
