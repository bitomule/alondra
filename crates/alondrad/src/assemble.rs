// implements: github-reads
// implements: app-serving/screens
// implements: direct-connection/restart
//! The daemon is put together here from its edges: everything outside the process (GitHub, the
//! push relay, the Mac, the SDK host's process, the network) comes in through [`Seams`], and
//! everything inside is the production code. The daemon in production assembles with
//! `alondrad_production`'s seams, the only ones that reach the real GitHub; a scenario assembles
//! the same daemon with edges it controls.
use super::*;
use alondra_agent_runtime::owned_host::Launcher;
use alondra_engine_github::domain_github::PrObserver;
use alondra_engine_github::domain_merges::PrMerger;
use alondra_engine_ports::machine::MachineProbe;
use alondra_engine_github::pr_images::GitHubImages;
use alondra_engine_ports::github::GitHub;
pub use crate::client_routes::PrView;
pub use crate::push_transport::{DevicePush, PushTransport, Pushes};
use std::future::Future;
use std::pin::Pin;
use std::sync::Mutex;

/// What GitHub answers to the daemon: merging, observing, reading a PR and the images of its description.
#[derive(Clone)]
pub struct GithubSeams {
    pub merger: Arc<dyn PrMerger>,
    pub observer: Arc<dyn PrObserver>,
    pub view: Arc<dyn PrView>,
    pub images: Arc<dyn GitHubImages>,
    pub reads: Arc<dyn alondra_engine_ports::github::Gh>,
    /// How GitHub says a repository's pull requests changed, when it can.
    pub changes: Option<Arc<dyn alondra_engine_ports::github_reads::ReadChanges>>,
}

impl GithubSeams {
    /// One object that stands for the whole of GitHub.
    pub fn of<W>(world: Arc<W>) -> Self
    where
        W: PrMerger + PrObserver + alondra_engine_ports::github::Gh + GitHubImages,
    {
        let github = GitHub::of(world.clone());
        Self { merger: github.merger, observer: github.observer, view: Arc::new(client_routes::ViaGh(world)), images: github.images, reads: github.reads, changes: None }
    }

    /// [`GithubSeams::of`] for a GitHub that also says when a repository's pull requests changed.
    pub fn following<W>(world: Arc<W>) -> Self
    where
        W: PrMerger + PrObserver + alondra_engine_ports::github::Gh + GitHubImages + alondra_engine_ports::github_reads::ReadChanges,
    {
        Self { changes: Some(world.clone()), ..Self::of(world) }
    }

    /// GitHub as the engine's port sees it.
    pub fn port(&self) -> GitHub {
        GitHub { observer: self.observer.clone(), merger: self.merger.clone(), images: self.images.clone(), reads: self.reads.clone() }
    }

    /// Gives the registry this GitHub, as the daemon does before it serves.
    pub fn wire(&self, registry: &alondra_engine_ports::Registry) {
        registry.provide(Arc::new(self.port()));
    }
}

/// Where the SDK backend comes from.
pub enum Backend {
    /// The host the installed release brought, or the home's own configuration.
    Resolve,
    /// This backend, or none.
    Given(Option<sdk_owner::backend::SdkBackend>),
}

/// Whether the daemon touches what is outside its home: the user's Claude installation, the
/// network, the updater and the reports it sends.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum World {
    Real,
    Isolated,
}

pub struct Seams {
    pub github: GithubSeams,
    pub push: Pushes,
    /// The Mac's gauges in place of the real ones, which `wire_machine` registers.
    pub machine: Option<Arc<dyn MachineProbe>>,
    /// Observes a completed publication of the machine gauges.
    pub machine_published: Option<Arc<dyn Fn() + Send + Sync>>,
    pub launcher: Launcher,
    pub backend: Backend,
    pub world: World,
    /// The `alondra` CLI the daemon runs for the user's answers about held crash reports.
    pub own_cli: Option<std::path::PathBuf>,
    /// The home of the user whose projects the daemon sweeps for open pull requests.
    pub user_home: std::path::PathBuf,
    /// The folder of Claude's own the orchestrator reads its plugins from, when the daemon runs it
    /// without waking anything else by itself.
    pub orchestrator: Option<std::path::PathBuf>,
    /// The socket the daemon serves on, bound by whoever picked the port: nothing else can take
    /// the port between picking it and serving on it. The daemon serves on a clone of it.
    pub listener: Option<std::net::TcpListener>,
    /// What already reaches the devices since before the data was open. Without it, the daemon
    /// starts its own.
    pub reachable: Mutex<Option<Reachable>>,
}

impl Seams {
    /// The edges of the daemon on the user's Mac, with `github` as GitHub.
    pub fn over(github: GithubSeams) -> Self {
        Self {
            github,
            push: Pushes::default(),
            machine: None,
            machine_published: None,
            launcher: Launcher::default(),
            backend: Backend::Resolve,
            world: World::Real,
            own_cli: alondra_host::brew::own_cli(),
            user_home: options::user_home(),
            orchestrator: None,
            listener: None,
            reachable: Mutex::default(),
        }
    }
}

/// Every task the daemon started, so that a daemon torn down leaves nothing running.
#[derive(Clone, Default)]
pub struct Tasks(Arc<Mutex<Vec<tokio::task::AbortHandle>>>);

/// The threads that answer the apps, which no other work of the daemon keeps busy.
pub(crate) struct AppThreads(Option<tokio::runtime::Runtime>);

impl AppThreads {
    fn start() -> Result<Self> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("alondra-apps")
            .on_thread_start(alondra_foundation::thread_priority::serve_a_person)
            .enable_all()
            .build()
            .context("cannot start the threads that answer the apps")?;
        Ok(Self(Some(runtime)))
    }

    pub(crate) fn handle(&self) -> &tokio::runtime::Handle {
        self.0.as_ref().expect("the runtime is only taken when dropped").handle()
    }
}

/// The part of the daemon the devices reach while the rest of it still opens: the threads that
/// answer the apps, with the iroh endpoint bound on them and joining its relay.
pub struct Reachable {
    pub(crate) apps: AppThreads,
    pub(crate) binding: Binding,
    pub(crate) times: Arc<start_times::StartTimes>,
}

type Binding = Option<tokio::task::JoinHandle<Option<iroh_endpoint::Bound>>>;

impl Reachable {
    /// For the one daemon of `home`: two endpoints with its key take the devices from each other.
    pub fn start(home: &std::path::Path) -> Result<Self> {
        let Self { apps, times, .. } = Self::threads()?;
        let binding = apps.handle().spawn(iroh_endpoint::bind_early(home.to_path_buf(), times.clone()));
        Ok(Self { apps, binding: Some(binding), times })
    }

    pub(crate) fn threads() -> Result<Self> {
        Ok(Self { apps: AppThreads::start()?, binding: None, times: Arc::new(start_times::StartTimes::begin()) })
    }

    pub fn data_opened(&self) { self.times.data_opened(); }
}

/// Serves the devices on the endpoint bound while the data was being opened, or on one of its own.
pub(crate) async fn serve_over_iroh(service: Arc<service::Service>, binding: Binding, times: Arc<start_times::StartTimes>) {
    let bound = match binding {
        Some(binding) => binding.await.ok().flatten(),
        None => None,
    };
    iroh_endpoint::run(service, bound, times).await;
}

impl Drop for AppThreads {
    fn drop(&mut self) {
        if let Some(runtime) = self.0.take() {
            runtime.shutdown_background();
        }
    }
}

impl Tasks {
    /// `spawn` on the threads of the apps.
    fn spawn_for_apps<T: Send + 'static>(&self, apps: &AppThreads, task: impl Future<Output = T> + Send + 'static) -> tokio::task::JoinHandle<T> {
        let _entered = apps.handle().enter();
        self.spawn(task)
    }

    pub fn spawn<T: Send + 'static>(&self, task: impl Future<Output = T> + Send + 'static) -> tokio::task::JoinHandle<T> {
        let handle = tokio::spawn(task);
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(handle.abort_handle());
        handle
    }

    pub fn abort(&self) {
        for task in self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).drain(..) {
            task.abort();
        }
    }
}

type Serving = Pin<Box<dyn Future<Output = std::io::Result<()>> + Send>>;

/// A daemon that is serving, with the loops the supervisor watches.
pub struct Assembled {
    client: Arc<client_routes::Client>,
    gauges: alondra_engine_ports::machine::Gauges,
    pub addr: SocketAddr,
    pub domain: Arc<domain_runtime::DomainRuntime>,
    pub auth: Arc<auth::Auth>,
    pub tasks: Tasks,
    pub(crate) server: Serving,
    pub(crate) outbox: tokio::task::JoinHandle<Result<()>>,
    pub(crate) scheduler: tokio::task::JoinHandle<Result<()>>,
    pub(crate) github: tokio::task::JoinHandle<Result<()>>,
    pub(crate) orchestrator: Option<tokio::task::JoinHandle<Result<()>>>,
    pub(crate) connector: Option<tokio::task::JoinHandle<()>>,
    pub(crate) machine_watch: tokio::task::JoinHandle<()>,
    pub(crate) gate: tokio::task::JoinHandle<()>,
    service: Option<Arc<service::Service>>,
    _apps: AppThreads,
}

impl Assembled {
    pub fn clear_scenario_gauges(&self) {
        self.client.clear_scenario_gauges();
    }

    /// The gauges as the daemon holds its accounts now, for a scenario that settled: the latest
    /// sample takes the accounts again and the gauges the views kept are dropped, so the next view
    /// builds them from that.
    pub fn settle_scenario_gauges(&self) {
        machine::resample(&self.gauges, &*self.domain);
        self.client.clear_scenario_gauges();
    }
    pub async fn shared_tui_feed_work_for_test(&self, secret: &[u8; 32], device: &str, first_timestamp: i64) -> std::result::Result<(u64, usize), String> {
        self.client.shared_tui_feed_work_for_test(&self.auth, secret, device, first_timestamp).await
    }

    /// The phone registers `binding` as where its pushes go, as the app does it.
    pub async fn register_phone_push(&self, phone: &crate::scenario_phone::Phone, binding: &str) -> Result<()> {
        let service = self.service.as_ref().context("the home has no service: call scenario_phone::prepare before starting")?;
        service.register_phone_push(phone, binding).await
    }

    /// The gate reserves the disk for the nodes from now on, the nodes of `project` took `peaks`
    /// at their peak and the disk has `usable` bytes: a scenario's daemon reserves nothing until it
    /// says so.
    pub fn measure_disk_peaks(&self, project: &str, peaks: &[u64], usable: u64) {
        measure_disk_peaks(&*self.domain, project, peaks, usable);
    }

    /// The most nodes that work at once, fixed from now on as the user sets it in Settings.
    pub fn limit_nodes(&self, count: u32) {
        self.domain.admission().tune(admission::Tuning { spacing: 1_000, limit: Some(admission::Limit::Fixed(count)) });
        self.domain.admission().poke();
    }
}

/// Measures the peaks again from a reading of the disk taken at once. The watch reads the disk only
/// from a sample it has not seen, and the sampler and the watch wake at the same instant in either
/// order: left to them, the first reading could come after a node started, which then counts as
/// one whose start went unseen and reserves 1 GB instead of its project's estimate.
pub(crate) fn measure_disk_peaks(domain: &dyn alondra_engine_ports::Runtime, project: &str, peaks: &[u64], usable: u64) {
    let watch = domain.machine_watch();
    watch.measure_peaks_again();
    watch.seed_peaks(project, peaks);
    watch.measure_peaks(usable, &admission::working_projects(domain, &domain.state()), alondra_core::now_millis());
    domain.admission().poke();
}

/// Opens the domain at `config.home` and assembles the daemon over it: what a scenario starts.
pub async fn start(config: &Config, seams: Seams) -> Result<Assembled> {
    start_over(config, crate::wiring::open(&config.home, &alondra_store_sqlite::Sqlite(&alondra_domain_rules::Rules))?, seams).await
}

/// `start` over a domain the caller opened at `config.home`, so it can prepare the domain before
/// the daemon takes the SDK hosts over: how a scenario's restart keeps the hosts it plays.
pub async fn start_over(config: &Config, domain: domain_runtime::DomainRuntime, seams: Seams) -> Result<Assembled> {
    crate::wire_machine(domain.ports());
    let state = domain_bootstrap::DomainDaemon::over(&config.home, domain)?;
    assemble(config, state, seams).await
}

/// Opens the service, takes the SDK hosts over and starts the daemon on `config`'s port, with
/// `seams` as its edges.
pub async fn assemble(config: &Config, state: Arc<domain_bootstrap::DomainDaemon>, mut seams: Seams) -> Result<Assembled> {
    let auth = state.auth();
    let real = seams.world == World::Real;
    let service = service::Service::open(&config.home, config.port, auth.clone())?.map(|service| {
        Arc::new(
            service
                .with_domain(state.domain())
                .with_client(state.client())
                .with_push_transport(seams.push.clone()),
        )
    });
    if let Some(service) = &service {
        service.recover_interrupted()?;
        state.attach_service(service.clone());
    }
    let actions = views::action_results::recover_interrupted(&config.home)?;
    if actions > 0 {
        log!("the previous daemon stopped in the middle of {actions} local action(s); they are marked interrupted");
    }
    let domain = domain_runtime::DomainRuntime::shared(state.domain());
    // The user folders the daemon was put together with: what a task's worktree can never be, and
    // where its projects are listed. A sandbox never lists the user's own projects, whose
    // worktrees an ending task of its invented world could otherwise delete.
    let default_root = if config.sandbox { config.home.join("Projects") } else { seams.user_home.join("Projects") };
    let projects_root = alondra_engine_ports::options::options_at(&config.home).ok()
        .filter(|options| options.projects_root.is_some())
        .map_or(default_root, |options| options.projects_root(&seams.user_home));
    {
        use alondra_daemon_server::locks::Poisonable as _;
        let mut store = domain.store.lock_or_exit("the domain store");
        let rules = store.protected().protecting(alondra_engine_ports::worktrees::Protected { home: seams.user_home.clone(), projects_root });
        store.protect(rules);
    }
    if real {
        // Before any SDK execution is taken over: a host that replaces one that ended loads this plugin.
        match alondra_system::plugins::node_source(&watcher::claude_home()).zip(alondra_host::brew::own_cli()) {
            Some((source, cli)) => match alondra_system::plugins::install_node(&config.home, &source, &cli) {
                Ok(dir) => log!("node plugin {} brought up to date from {}", dir.display(), source.display()),
                Err(error) => log!("could not bring the node plugin up to date from {}: {error:#}", source.display()),
            },
            None => log!("Alondra's node plugin was not found: run `alondra doctor --fix`"),
        }
        match alondra_system::plugins::orchestrator_source(&watcher::claude_home()).zip(alondra_host::brew::own_cli()) {
            Some((source, cli)) => {
                if let Err(error) = alondra_system::plugins::install_orchestrator(&config.home, &source, &cli) {
                    log!("Could not update Alondra's orchestrator integration assets: {error:#}");
                }
            }
            None => log!("Alondra's orchestrator assets are missing; run alondra doctor --fix"),
        }
    }
    let backend = match std::mem::replace(&mut seams.backend, Backend::Given(None)) {
        Backend::Given(backend) => backend,
        Backend::Resolve => {
            let environment: std::collections::BTreeMap<String, String> = std::env::vars().collect();
            let daemon = std::env::current_exe().unwrap_or_else(|_| std::path::PathBuf::from("alondrad"));
            match sdk_owner::backend::resolve(&config.home, config.sandbox, &options::user_home(), &daemon, &environment) {
                Ok(mut backend) => {
                    backend.native_environment.insert("ALONDRA_PORT".into(), config.port.to_string());
                    log!("the Agent SDK host is {} (configuration {})", backend.host.display(), backend.configuration_digest());
                    Some(backend)
                }
                Err(error) => {
                    log!("no task or orchestrator batch starts: {error:#}");
                    None
                }
            }
        }
    };
    alondra_agent_runtime::wire(domain.ports(), seams.launcher.clone());
    accounts::begin_initial_check(&*domain);
    let recovery = prepare_workers(config, domain.clone(), backend);
    assemble_with(config, state, domain, recovery, service, &seams).await
}

/// `assemble` once the service and the recovery of the hosts are in hand.
pub(crate) async fn assemble_with(
    config: &Config,
    state: Arc<domain_bootstrap::DomainDaemon>,
    domain: Arc<domain_runtime::DomainRuntime>,
    recovery: impl Future<Output = PreparedWorkers>,
    service: Option<Arc<service::Service>>,
    seams: &Seams,
) -> Result<Assembled> {
    crate::wire(domain.ports());
    let tasks = Tasks::default();
    let early = seams.reachable.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
    let Reachable { apps, binding: endpoint, times } = match early {
        Some(reachable) => reachable,
        None => Reachable::threads()?,
    };
    seams.github.wire(domain.ports());
    if let Some(machine) = seams.machine.clone() {
        domain.ports().provide::<dyn MachineProbe>(machine);
    }
    let auth = state.auth();
    let state_domain = domain.clone();
    let state_auth = auth.clone();
    let gauges = state.gauges();
    let client = state.client();
    let client_models = client.models();
    if let Err(error) = state.domain().fix_estimates() {
        log!("cannot estimate the cost of ended tasks: {error:#}");
    }
    let push = Arc::new(push::Push::open(&config.home)?);
    let addr = SocketAddr::new(config.listen, config.port);
    let listener = match &seams.listener {
        Some(bound) => {
            let clone = bound.try_clone().with_context(|| format!("cannot share the listener on {addr}"))?;
            clone.set_nonblocking(true)?;
            tokio::net::TcpListener::from_std(clone)?
        }
        None => tokio::net::TcpListener::bind(addr).await.with_context(|| format!("cannot listen on {addr}"))?,
    };
    let real = seams.world == World::Real;
    if let Some(service) = service.clone().filter(|service| real && service.direct_config().enabled) {
        let direct = Arc::new(direct::Direct::new(
            service.clone(),
            Arc::new(direct::pairing::PairingBook::new(&config.home)),
            config.name.clone(),
            direct_approval(config.home.clone(), auth.clone(), service),
        ));
        state.attach_direct(direct.clone());
        tasks.spawn_for_apps(&apps, direct::run(direct, config.sandbox));
    }
    if let Some(service) = service.clone().filter(|service| real && service.iroh_config().enabled) {
        tasks.spawn_for_apps(&apps, serve_over_iroh(service, endpoint, times));
        tasks.spawn(local_network::watch(alondra_system::local_network::probe));
        tasks.spawn(local_network_card::run(domain.clone()));
    }
    let connector = service
        .clone()
        .filter(|service| real && service.has_relay())
        .map(|service| tasks.spawn_for_apps(&apps, async move { service.run().await }));
    tasks.spawn(device_expiry::run(state.clone(), config.home.clone(), config.device_expiry_days));
    let app = domain_bootstrap::router(state)
        .layer(axum::middleware::from_fn_with_state(auth, auth::guard))
        .layer(axum::middleware::from_fn(views::stamp_version));
    log!(
        "domain listener on http://{addr}, data in {}",
        config.home.display()
    );
    let server = axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .into_future();
    let serving = tasks.spawn(server);
    let server = async move { serving.await.unwrap_or_else(|error| Err(std::io::Error::other(error))) };
    let PreparedWorkers(domain) = recovery.await;
    accounts::end_abandoned_sign_ins(&*domain);
    tasks.spawn(usage_pause::run(
        domain.clone(),
        push_alerts::PushAlerts { domain: domain.clone(), push: push.clone(), service: service.clone(), client: client.clone() },
    ));
    tasks.spawn(provider_access::run(domain.clone()));
    tasks.spawn(accounts::run(domain.clone(), config.home.clone()));
    tasks.spawn(alondra_daemon_engine::sign_in_records::follow(domain.clone(), config.home.clone()));
    tasks.spawn(usage_probe::run(domain.clone(), config.home.clone()));
    tasks.spawn(mcp_waits::run(domain.clone()));
    tasks.spawn(alondra_command_runs::run(domain.clone()));
    tasks.spawn(alondra_daemon_server::validation_checks::keep_missing_evidence(domain.clone()));
    tasks.spawn(alondra_daemon_server::person_ledger::write_answered(domain.clone()));
    let machine_watch = tasks.spawn(machine_watch::run(
        domain.clone(),
        gauges.clone(),
        push_alerts::PushAlerts { domain: domain.clone(), push: push.clone(), service: service.clone(), client: client.clone() },
    ));
    let outbox = tasks.spawn(domain_delivery::run(
        domain.clone(),
        config.home.clone(),
        push,
        service.clone(),
        client.clone(),
    ));
    if let Some(service) = &service {
        tasks.spawn(push_retract::run(domain.clone(), service.clone()));
        tasks.spawn(activity_push::run(domain.clone(), service.clone(), client.clone()));
    }
    let scheduler = tasks.spawn(domain_schedule_runner::run(
        domain.clone(),
        config.home.clone(),
        config.wake,
    ));
    tasks.spawn(snooze_clock::run(domain.clone()));
    if config.wake {
        tasks.spawn(auto_launch::run(domain.clone(), config.home.clone()));
    }
    let handed = domain.clone();
    alondra_core::clock::spawn_blocking_unwatched(move || domain_orchestrator::read_handed_notices_in_background(&*handed));
    tasks.spawn(retention::run(domain.clone()));
    let gate = tasks.spawn(admission::run(domain.clone(), config.home.clone()));
    alondra_daemon_engine::domain_holds::release_orphans(&*domain)?;
    if real {
        let programs = program_updates::Programs::open(config.home.clone(), Arc::new(alondra_host::program_update::ProcessHost { environment: None }),
            Arc::new(program_updates::Web), Arc::new(crate::program_machinery::Engine { domain: domain.clone(), client: Arc::downgrade(&client) }),
            Box::new(alondra_core::model_catalog::current));
        client.use_programs(programs.clone());
        tasks.spawn(programs.clone().run(domain.subscribe()));
        if accounts::config(&config.home).is_ok_and(|accounts| accounts.connected_providers().contains(&alondra_core::accounts::Provider::Claude)) {
            tasks.spawn(claude_check::run(alondra_system::plugins::node(), config.home.clone(), programs));
        }
    }
    tasks.spawn(account_move::run(state_domain.clone()));
    tasks.spawn(provider_transition::run(state_domain.clone()));
    tasks.spawn(obligation_watch::run(state_domain.clone()));
    tasks.spawn(alondra_daemon_engine::report_held_card::run(domain.clone(), config.home.clone(), seams.own_cli.clone(), config.fast_timing));
    let release = if config.fast_timing { &idle_release::Timing::SANDBOX } else { &idle_release::Timing::LIVE };
    tasks.spawn(idle_release::run(state_domain.clone(), release));
    tasks.spawn(worktree_moves::run(state_domain.clone()));
    let closer = if config.fast_timing { task_closer::Timing::sandbox(config.close_free_nodes_after) } else { task_closer::Timing::new(config.close_free_nodes_after) };
    tasks.spawn(task_closer::run(state_domain.clone(), client.sessions(), closer));
    let merges_domain = domain.clone();
    let (merger, pr_poll) = if config.fast_timing {
        (domain_merges::Merger::with(std::time::Duration::from_secs(2), std::time::Duration::from_secs(15 * 60)), std::time::Duration::from_secs(2))
    } else {
        (domain_merges::Merger::default(), alondra_engine_ports::github::PR_POLL)
    };
    tasks.spawn(alondra_engine_github::domain_verdicts::run(merges_domain.clone(), Arc::new(seams.github.merger.clone()), pr_poll));
    tasks.spawn(domain_merges::run(merges_domain, Arc::new(seams.github.merger.clone()), merger));
    tasks.spawn(alondra_engine_github::open_pr_sweep::run(domain.clone(), config.home.clone(), seams.user_home.clone()));
    tasks.spawn(alondra_engine_github::github_calls::run(domain.clone(), alondra_engine_ports::github_limit::daemon_calls()));
    tasks.spawn(crate::memory_line::run());
    if let Some(changes) = seams.github.changes.clone() {
        tasks.spawn(alondra_engine_github::pr_snapshots::run(domain.clone(), changes, seams.github.observer.clone()));
    }
    let github = tasks.spawn(domain_github::run(
        domain,
        Arc::new(seams.github.observer.clone()),
        pr_poll,
    ));
    let machine_gauges = gauges.clone();
    let sampled = state_domain.clone();
    let seam = seams.machine_published.clone();
    let published: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
        sampled.machine_watch().sample_published();
        if let Some(seam) = &seam {
            seam();
        }
    });
    tasks.spawn(machine::run(gauges, state_domain.clone(), Some(published)));
    let owners = state_domain.clone();
    client.use_pr_view(seams.github.view.clone());
    client.use_pr_images(seams.github.images.clone());
    client.use_pr_merger(seams.github.merger.clone());
    let observed_client = client.clone();
    tasks.spawn(client.run(seams.github.view.clone()));
    let orchestrator = seams.orchestrator.clone().or_else(|| config.wake.then(watcher::claude_home)).map(|claude_home| {
        tasks.spawn(domain_orchestrator::run(
            state_domain,
            config.home.clone(),
            claude_home,
        ))
    });
    if real {
        tasks.spawn(updates::updater(config).run());
        tasks.spawn(client_models.run());
        tasks.spawn(reports::retry_pending(config.home.clone(), alondra_host::brew::own_cli(), config.fast_timing));
    }
    Ok(Assembled {
        client: observed_client,
        gauges: machine_gauges,
        addr,
        domain: owners,
        auth: state_auth,
        tasks,
        server: Box::pin(server),
        outbox,
        scheduler,
        github,
        orchestrator,
        connector,
        machine_watch,
        gate,
        service,
        _apps: apps,
    })
}
