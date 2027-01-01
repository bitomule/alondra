use super::*;
use std::{future::Future, sync::{atomic::{AtomicBool, Ordering}}, task::{Context as TaskContext, Waker}};
use tokio::sync::oneshot;

#[tokio::test]
async fn workers_receive_the_configured_admission_gate() {
    let home = crate::test_support::Directory::new();
    std::fs::create_dir_all(&home).unwrap();
    let domain = Arc::new(crate::engine::open(&home).unwrap());
    domain.admission().tune(admission::Tuning { spacing: 0, limit: Some(admission::Limit::Fixed(1)) });
    let mut config = Config::defaults();
    config.home = home.to_path_buf();
    config.fast_timing = true;
    let PreparedWorkers(ready) = prepare_workers(&config, domain.clone(), None).await;
    assert_eq!(ready.admission().snapshot(&*ready, 0).unwrap().limit, admission::UNPACED);
}

/// The daemon serves while the takeover of its hosts waits to be polled: what it is told by then must
/// find that it has a host, not that the installation lacks one.
#[tokio::test]
async fn the_host_is_announced_before_the_takeover_of_the_hosts_begins() {
    let home = crate::test_support::Directory::new();
    std::fs::create_dir_all(&home).unwrap();
    let domain = Arc::new(crate::engine::open(&home).unwrap());
    let mut config = Config::defaults();
    config.home = home.to_path_buf();
    config.sandbox = true;
    let backend: sdk_owner::backend::SdkBackend = serde_json::from_value(serde_json::json!({
        "node": home.join("node"), "node_sha256": "", "host": home.join("host"), "host_sha256": "", "native": home.join("claude"), "native_sha256": "",
        "host_environment": {}, "native_environment": {}, "state_root": home.join("hosts"), "io_timeout_seconds": 1,
    })).unwrap();
    assert!(!sdk_owner::backend::still_starting(&*domain), "a daemon with no host announces none");
    let recovery = prepare_workers(&config, domain.clone(), Some(backend));
    assert!(sdk_owner::backend::still_starting(&*domain), "the host is announced before anything polls the takeover");
    recovery.await;
    assert!(!sdk_owner::backend::still_starting(&*domain), "the hosts were taken over");
}

#[tokio::test]
async fn the_listener_is_supervised_while_release_maintenance_waits_for_the_writer() {
    let home = crate::test_support::Directory::new();
    std::fs::create_dir_all(&home).unwrap();
    let domain = Arc::new(crate::engine::open(&home).unwrap());
    let state = domain_bootstrap::DomainDaemon::over_shared(&home, domain.clone()).unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut server = std::pin::pin!(axum::serve(listener,
        domain_bootstrap::router(state).into_make_service_with_connect_info::<SocketAddr>()).into_future());
    let polled = AtomicBool::new(false);
    let serving = std::future::poll_fn(|context| {
        polled.store(true, Ordering::Relaxed);
        server.as_mut().poll(context)
    });
    let (finished, complete) = oneshot::channel();
    let (entered, entering) = std::sync::mpsc::channel();
    let (waiting, waits) = std::sync::mpsc::channel();
    domain.store.on_wait(move || { waiting.send(()).unwrap(); });
    let maintenance = domain.clone();
    let caller = std::thread::current().id();
    let pending = || tokio::spawn(std::future::pending::<Result<()>>());
    let workers = [pending(), pending(), pending()];
    let abort: Vec<_> = workers.iter().map(|worker| worker.abort_handle()).collect();
    let [outbox, scheduler, github] = workers;
    let mut supervised = std::pin::pin!(supervise_with_maintenance(serving, move || {
        let off_runtime = std::thread::current().id() != caller;
        entered.send(off_runtime).unwrap();
        if off_runtime { maintenance.record_release("test", 0).unwrap(); }
        finished.send(off_runtime).unwrap();
    }, outbox, scheduler, github, None, None, std::future::pending()));
    let served_while_locked = {
        let _writer = domain.store.lock().unwrap();
        assert!(supervised.as_mut().poll(&mut TaskContext::from_waker(Waker::noop())).is_pending());
        if entering.recv().unwrap() { waits.recv().unwrap(); }
        polled.load(Ordering::Relaxed)
    };
    let off_runtime = complete.await.unwrap();
    for worker in abort { worker.abort(); }
    assert!(off_runtime, "maintenance must not acquire the SQL writer on the runtime thread");
    assert!(served_while_locked, "waiting for release maintenance delayed polling the HTTP listener");
}

#[tokio::test]
async fn the_port_answers_while_hosts_are_still_being_taken_over() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let home = crate::test_support::Directory::new();
    std::fs::create_dir_all(&home).unwrap();
    let domain = Arc::new(crate::engine::open(&home).unwrap());
    let state = domain_bootstrap::DomainDaemon::over_shared(&home, domain.clone()).unwrap();
    let reserved = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = reserved.local_addr().unwrap().port();
    let mut config = Config::defaults();
    config.home = home.to_path_buf();
    config.listen = "127.0.0.1".parse().unwrap();
    config.port = port;
    let (_hold, held) = oneshot::channel::<()>();
    let recovering = domain.clone();
    let recovery = async move {
        let _ = held.await;
        PreparedWorkers(recovering)
    };
    let seams = assemble::Seams { listener: Some(reserved), ..assemble::Seams::over(offline_github()) };
    let daemon = tokio::spawn(async move { assemble::assemble_with(&config, state, domain, recovery, None, &seams).await.map(|_| ()) });
    let connecting = async {
        loop {
            match tokio::net::TcpStream::connect(("127.0.0.1", port)).await {
                Ok(stream) => break stream,
                Err(_) => tokio::time::sleep(std::time::Duration::from_millis(10)).await,
            }
        }
    };
    let mut stream = tokio::time::timeout(std::time::Duration::from_secs(60), connecting).await
        .expect("the port never opened while the hosts were being taken over");
    stream.write_all(b"GET /daemon HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n").await.unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).await.unwrap();
    assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
    assert!(!daemon.is_finished());
    daemon.abort();
}

/// A start is served once it is fully up, not when the port first answers: a daemon that answers
/// and then fails to take its hosts over must still count as a failed start, or launchd restarts it
/// every 10 seconds with nothing counting the loop.
#[tokio::test]
async fn an_answering_port_does_not_clear_the_start_record_while_the_hosts_are_taken_over() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let home = crate::test_support::Directory::new();
    std::fs::create_dir_all(&home).unwrap();
    let domain = Arc::new(crate::engine::open(&home).unwrap());
    let state = domain_bootstrap::DomainDaemon::over_shared(&home, domain.clone()).unwrap();
    let reserved = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = reserved.local_addr().unwrap().port();
    let mut config = Config::defaults();
    config.home = home.to_path_buf();
    config.listen = "127.0.0.1".parse().unwrap();
    config.port = port;
    start_guard::begin(home.to_path_buf(), true);
    assert!(alondra_host::startup::path(&home).exists(), "a start is recorded as it begins");
    let (_hold, held) = oneshot::channel::<()>();
    let recovering = domain.clone();
    let recovery = async move {
        let _ = held.await;
        PreparedWorkers(recovering)
    };
    let seams = assemble::Seams { listener: Some(reserved), ..assemble::Seams::over(offline_github()) };
    let daemon = tokio::spawn(async move { assemble::assemble_with(&config, state, domain, recovery, None, &seams).await.map(|_| ()) });
    let connecting = async {
        loop {
            match tokio::net::TcpStream::connect(("127.0.0.1", port)).await {
                Ok(stream) => break stream,
                Err(_) => tokio::time::sleep(std::time::Duration::from_millis(10)).await,
            }
        }
    };
    let mut stream = tokio::time::timeout(std::time::Duration::from_secs(60), connecting).await
        .expect("the port never opened while the hosts were being taken over");
    stream.write_all(b"GET /daemon HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n").await.unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).await.unwrap();
    assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
    assert!(!daemon.is_finished());
    assert!(alondra_host::startup::path(&home).exists(), "the port answered, but the start is not served yet");
    daemon.abort();
    start_guard::served();
    assert!(!alondra_host::startup::path(&home).exists());
}

/// Every port has its implementation once the root wired the daemon: the engine's pieces, the
/// orchestrator the server adds, the screens only the root sees and the GitHub of its seams.
#[test]
fn the_daemon_implements_every_port() {
    let home = crate::test_support::Directory::new();
    std::fs::create_dir_all(&home).unwrap();
    drop(crate::engine::open(&home).unwrap());
    alondra_engine_kernel::TEST_JOURNAL.get_or_init(|| &alondra_store_sqlite::Sqlite(&alondra_domain_rules::Rules));
    let runtime = domain_runtime::DomainRuntime::open_unwired_at(&home, &alondra_engine_ports::journal::active_path(&home)).unwrap();
    crate::wiring::wire_engine(runtime.ports());
    crate::wire(runtime.ports());
    offline_github().wire(runtime.ports());
    let daemon = domain_bootstrap::DomainDaemon::over(&home, runtime).unwrap();
    assert_eq!(daemon.domain().ports().missing(), Vec::<&str>::new(), "a port nothing implements");
}

/// Each piece's ports run on a runtime that is not the kernel's: none is written against the
/// concrete runtime, so none reaches for it.
#[test]
fn the_ports_run_on_a_runtime_that_is_not_the_kernels() {
    use alondra_engine_ports::admission::{AdmissionEngine, AdmissionGate};
    use alondra_engine_ports::hosts::SdkHosts;
    use alondra_engine_ports::node_reports::LiveReports;
    use alondra_engine_ports::orchestrator::OrchestratorEngine;
    use alondra_engine_ports::sdk::SdkEngine;
    let home = crate::test_support::Directory::new();
    std::fs::create_dir_all(&home).unwrap();
    drop(crate::engine::open(&home).unwrap());
    alondra_engine_kernel::TEST_JOURNAL.get_or_init(|| &alondra_store_sqlite::Sqlite(&alondra_domain_rules::Rules));
    let runtime = domain_runtime::DomainRuntime::open_unwired_at(&home, &alondra_engine_ports::journal::active_path(&home)).unwrap();
    crate::wiring::wire_engine(runtime.ports());
    crate::wire(runtime.ports());
    let daemon = domain_bootstrap::DomainDaemon::over(&home, runtime).unwrap();
    let domain = daemon.domain();
    let ports = domain.ports();
    let forwarded = alondra_engine_doubles::runtime::Forwarded(domain.clone());

    assert!(!ports.port::<dyn AdmissionGate>().unwrap().paused_by_user(&forwarded, "s"), "admission");
    assert!(!ports.port::<dyn SdkHosts>().unwrap().owns(&forwarded, &"a".into()), "sessions");
    let engine = ports.port::<dyn AdmissionEngine>().unwrap();
    assert!(!engine.is_launching(&forwarded, &"t".into()), "engine");
    assert!(!engine.usage_paused(&forwarded), "engine");
    assert!(!ports.port::<dyn SdkEngine>().unwrap().waits_for_session(&forwarded), "engine");
    assert!(ports.port::<dyn OrchestratorEngine>().unwrap().usage_pause(&forwarded).is_none(), "engine");
    assert!(!ports.port::<dyn LiveReports>().unwrap().is_node(&forwarded, "s"), "live reports");
}

/// The server's wiring, the root's and its seams' GitHub, on an empty registry, leave no port to
/// nothing.
#[test]
fn the_daemons_wiring_alone_implements_every_port() {
    let registry = alondra_engine_ports::Registry::default();
    crate::wiring::wire_engine(&registry);
    crate::wire(&registry);
    offline_github().wire(&registry);
    assert_eq!(registry.missing(), Vec::<&str>::new(), "a port the daemon's wiring leaves to nothing");
}

// Shared with other test crates, each of which uses a subset.
#[allow(dead_code)]
#[path = "../../engine-sdk/src/engine_assembly.rs"]
mod engine_assembly;

/// The tests of the crates below the root open the engine with a copy of the root's observers:
/// every subsystem hears of each commit there as in the daemon, in the same order.
#[test]
fn the_engines_tests_hear_of_commits_as_the_daemon_does() {
    let names = |observers: Vec<Box<dyn domain_runtime::CommitObserver>>| observers.iter().map(|observer| observer.name()).collect::<Vec<_>>();
    assert_eq!(names(engine_assembly::observers()), names(crate::wiring::observers()));
}

/// `alondrad` started by hand (or a diagnostic) next to the live daemon opened the domain database
/// and turned the push the daemon was sending into an uncertain delivery; the daemon's own finish
/// then failed and stopped it.
#[test]
fn a_second_daemon_is_refused_before_its_restart_recovery_touches_the_live_daemons_deliveries() {
    let home = crate::test_support::Directory::new();
    std::fs::create_dir_all(&home).unwrap();
    let (_writer, live) = open_as_writer(&home, crate::engine::open).unwrap();
    let epoch = live.state().unwrap().data_epoch.clone();
    live.execute_fixture(&alondra_domain_model::Actor::User { user_id: "u".into() }, alondra_domain_model::CommandEnvelope {
        protocol_version: alondra_domain_model::PROTOCOL_VERSION, data_epoch: epoch, command_id: "request".into(), expected_revision: 0,
        command: alondra_domain_model::Command::CreateRequest { request_id: "r".into(), body: "Fix the login".into(), auto_merge: false, maintenance: false, message: false },
    }).unwrap();
    let message = live.store.lock().unwrap().pending_messages().unwrap()[0].id;
    let claim = live.store.lock().unwrap().claim_message(message).unwrap().unwrap();
    let second = open_as_writer(&home, crate::engine::open);
    assert!(second.as_ref().is_err_and(|error| error.to_string().contains("another Alondra daemon")), "{:?}", second.err());
    assert!(live.store.lock().unwrap().finish_message(claim.attempt_id, claim.version, alondra_core::delivery::State::Handed, None).unwrap(),
        "the live daemon's delivery is still its own");
}

/// A scenario's disk step measures the peaks again, and its nodes start right after it. The disk is
/// read at once, so a node at work before the watch looks at a new sample of the Mac is still
/// measured from its start: it reserves its project's estimate, not the 1 GB of a start that went
/// unseen.
#[test]
fn a_node_started_right_after_the_peaks_are_measured_again_reserves_its_projects_estimate() {
    const GB: u64 = 1_000_000_000;
    let home = crate::test_support::Directory::new();
    std::fs::create_dir_all(&home).unwrap();
    let domain = crate::engine::open(&home).unwrap();
    let watch = domain.machine_watch();
    watch.ignore_peaks();
    assemble::measure_disk_peaks(&domain, "app", &[2 * GB, 5 * GB, 5 * GB], 19_500_000_000);
    let at_work = std::collections::BTreeMap::from([(alondra_domain_model::TaskId::from("t1"), Some("app".to_owned()))]);
    watch.measure_peaks(19_500_000_000, &at_work, alondra_core::now_millis());
    assert_eq!(watch.disk_reserved(&at_work), 4 * GB);
}

/// The seams' GitHub of a test: one that nothing reaches.
fn offline_github() -> assemble::GithubSeams {
    assemble::GithubSeams::of(Arc::new(alondra_engine_doubles::github::Offline))
}

// spec: node-veto/refusals/hosts-before-the-veto
#[test]
fn a_host_of_a_release_before_the_node_veto_is_not_adopted() {
    use alondra_provider_host::{HostSpec, NativeProvider};
    let decides = |HostSpec { sdk, .. }: HostSpec, last_without: &str, first_with: &str| {
        let refused = sdk.refuses_adoption(last_without, sdk.version).unwrap_or_else(|| panic!("the {} host of {last_without} has no veto", sdk.name));
        assert!(refused.contains(&format!("from {first_with} on")), "{refused}");
        assert_eq!(sdk.refuses_adoption(first_with, sdk.version), None, "{}", sdk.name);
    };
    decides(alondra_provider_claude::Claude::HOST, "0.3.89", "0.3.90");
    decides(alondra_provider_codex::Codex::HOST, "0.3.90", "0.3.91");
    decides(alondra_provider_antigravity::Antigravity::HOST, "0.3.104", "0.3.105");
}

/// Shorter than what Bazel gives the whole target, so a test that waits in vain says for what.
const PATIENCE: std::time::Duration = std::time::Duration::from_secs(20);

/// The assembled daemon on a home of its own whose nodes are never taken back while the test runs.
fn starting(home: &std::path::Path, service: &str) -> (Arc<crate::domain_runtime::DomainRuntime>, impl Future<Output = Result<()>> + use<>, oneshot::Sender<()>) {
    let written = std::fs::read_to_string(home.join("service.toml")).unwrap();
    std::fs::write(home.join("service.toml"), service.replace("{written}", &written)).unwrap();
    let domain = Arc::new(crate::engine::open(home).unwrap());
    let state = domain_bootstrap::DomainDaemon::over_shared(home, domain.clone()).unwrap();
    let mut config = Config::defaults();
    config.home = home.to_path_buf();
    config.sandbox = true;
    config.listen = "127.0.0.1".parse().unwrap();
    let (hold, held) = oneshot::channel::<()>();
    let taking_back = domain.clone();
    let recovery = async move {
        let _ = held.await;
        PreparedWorkers(taking_back)
    };
    let shared = domain.clone();
    let daemon = async move {
        let reserved = std::net::TcpListener::bind("127.0.0.1:0")?;
        config.port = reserved.local_addr()?.port();
        let seams = assemble::Seams { listener: Some(reserved), ..assemble::Seams::over(offline_github()) };
        let service = service::Service::open(&config.home, config.port, state.auth())?
            .map(|service| Arc::new(service.with_domain(state.domain()).with_client(state.client())));
        assemble::assemble_with(&config, state, shared, recovery, service, &seams).await.map(|_| ())
    };
    (domain, daemon, hold)
}

// spec: direct-connection/restart/the-mac-connects-to-the-relay-while-it-takes-its-nodes-back
#[tokio::test]
async fn the_relay_gets_the_connection_while_the_nodes_are_still_being_taken_back() {
    let home = crate::test_support::Directory::new();
    std::fs::create_dir_all(&home).unwrap();
    crate::scenario_phone::prepare(&home).unwrap();
    let relay = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let service = format!("relay_url = \"http://{}/\"\nowner_sub = \"owner\"\n{{written}}[direct]\nenabled = false\n[iroh]\nenabled = false\n",
        relay.local_addr().unwrap());
    let (_domain, daemon, _hold) = starting(&home, &service);
    let daemon = tokio::spawn(daemon);
    let connected = tokio::time::timeout(PATIENCE, relay.accept()).await;
    assert!(connected.is_ok(), "the relay waits for the last node to be taken back");
    assert!(!daemon.is_finished());
    daemon.abort();
}

// spec: direct-connection/restart/the-mac-connects-to-the-relay-while-it-opens-its-data
#[test]
fn the_mac_joins_its_relay_and_takes_a_phone_s_connection_while_it_opens_its_data() {
    use iroh::endpoint::{PortmapperConfig, presets};
    let home = crate::test_support::Directory::new();
    std::fs::create_dir_all(&home).unwrap();
    crate::scenario_phone::prepare(&home).unwrap();
    let phone = crate::scenario_phone::Phone::new("phone-1", [33; 32]).unwrap();
    phone.approve(&home).unwrap();
    let relay = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = std::net::UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    std::fs::write(home.join("iroh-relay.json"), format!("\"http://{}\"", relay.local_addr().unwrap())).unwrap();
    let written = std::fs::read_to_string(home.join("service.toml")).unwrap();
    std::fs::write(home.join("service.toml"), format!("relay_url = \"http://127.0.0.1:1/\"\nowner_sub = \"owner\"\n{written}\
        [direct]\nenabled = false\n[iroh]\nlisten = \"127.0.0.1\"\nport = {port}\nportmapper = false\n")).unwrap();
    let (joined, joining) = std::sync::mpsc::channel();
    std::thread::spawn(move || joined.send(relay.accept().is_ok()));
    let network = tokio::runtime::Runtime::new().unwrap();
    let mut asking = None;
    let (_writer, reachable, domain) = open_reachable(&home, |home| {
        assert_eq!(joining.recv_timeout(PATIENCE), Ok(true), "the relay waits for the data to be open");
        assert_eq!(alondra_foundation::thread_priority::current(), alondra_foundation::thread_priority::Priority::UserInitiated);
        let key = crate::iroh_endpoint::mac_endpoint(home)?;
        let (phone, own) = (crate::scenario_phone::Phone::new("phone-1", [33; 32])?, iroh::SecretKey::from_bytes(&[50; 32]));
        let (dialing, dialed) = std::sync::mpsc::channel();
        asking = Some(network.spawn(async move {
            let client = iroh::Endpoint::builder(presets::Minimal).secret_key(own).relay_mode(iroh::RelayMode::Disabled)
                .portmapper_config(PortmapperConfig::Disabled).clear_ip_transports().bind_addr((std::net::Ipv4Addr::LOCALHOST, 0))?.bind().await?;
            let mac = iroh::EndpointAddr::new(key).with_ip_addr(([127, 0, 0, 1], port).into());
            let connecting = client.connect(mac, b"alondra/1");
            dialing.send(())?;
            let connection = connecting.await?;
            let mut answer = Vec::new();
            let read = serde_json::json!({"method": "GET", "path": "/capabilities"});
            for message in [phone.hello(client.id().as_bytes(), key.as_bytes())?, phone.seal("first-read", &read)?] {
                let (mut send, mut recv) = connection.open_bi().await?;
                send.write_all(&message).await?;
                send.finish()?;
                answer = recv.read_to_end(1024 * 1024).await?;
            }
            let answer: serde_json::Value = serde_json::from_slice(&answer)?;
            phone.open(&serde_json::to_vec(&answer["response"])?)
        }));
        dialed.recv_timeout(PATIENCE).expect("the phone never dialed");
        crate::engine::open(home)
    }).unwrap();
    let daemon = {
        let _entered = network.enter();
        domain_bootstrap::DomainDaemon::over_shared(&home, Arc::new(domain)).unwrap()
    };
    let service = Arc::new(service::Service::open(&home, 0, daemon.auth()).unwrap().unwrap().with_domain(daemon.domain()).with_client(daemon.client()));
    let assemble::Reachable { apps, binding, times } = reachable;
    apps.handle().spawn(assemble::serve_over_iroh(service, binding, times));
    let answer = network.block_on(async { tokio::time::timeout(PATIENCE, asking.unwrap()).await }).expect("the phone gets no answer").unwrap().unwrap();
    assert_eq!(answer["status"], 200, "{answer}");
    network.shutdown_background();
}

// spec: app-serving/screens/the-threads-that-answer-the-apps-go-before-the-builds
#[test]
fn the_answers_leave_on_threads_that_go_before_the_builds() {
    use alondra_foundation::thread_priority::{Priority, current};
    let reachable = assemble::Reachable::threads().unwrap();
    let (told, telling) = std::sync::mpsc::channel();
    reachable.apps.handle().spawn(async move { told.send((std::thread::current().name().map(str::to_owned), current())) });
    assert_eq!(telling.recv_timeout(PATIENCE).unwrap(), (Some("alondra-apps".to_owned()), Priority::UserInitiated));
}

fn seed_a_card(domain: &crate::domain_runtime::DomainRuntime) {
    use alondra_domain_model::{Actor, CardKind, CardSpec, Command, CommandEnvelope, LaunchPlan, QuestionOption, Recipient, Scope};
    let node = Actor::Agent { agent_id: "node".into() };
    for (id, actor, command) in [
        ("node", Actor::System, Command::RegisterAgent { agent_id: "node".into(), name: "Node".into(), at: 0 }),
        ("work", Actor::User { user_id: "user".into() }, Command::CreateRequest {
            request_id: "work".into(), body: "Work".into(), auto_merge: false, maintenance: false, message: false }),
        ("task", Actor::Orchestrator { generation: 0 }, Command::CreateTask { priority: Default::default(), plan_items: None, continues: None,
            task_id: "task".into(), request_id: "work".into(), title: "Task".into(), agent_id: Some("node".into()), review_prs: false,
            dependencies: Default::default(), stack: None, launch: Some(LaunchPlan::new("node", "/tmp")) }),
        ("card", node, Command::AskQuestion { attachments: vec![], interaction_id: "card-1".into(), scope: Scope::Task { task_id: "task".into() },
            recipient: Recipient::User, body: "Choose".into(), blocking: true,
            options: ["yes", "no"].map(|id| QuestionOption { id: id.into(), label: id.into(), description: None }).into(),
            card: CardSpec::new(CardKind::Decide, "Pick the parser").why("The tests need one.") }),
    ] {
        let state = domain.state().unwrap();
        domain.execute_fixture(&actor, CommandEnvelope { protocol_version: 2, data_epoch: state.data_epoch.clone(),
            command_id: id.into(), expected_revision: state.revision, command }).unwrap();
    }
}

/// One HTTP exchange from a thread that is none of the daemon's; nothing while the port is closed.
fn exchange(port: u16, request: &[u8]) -> Option<Vec<u8>> {
    use std::io::{Read, Write};
    let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).ok()?;
    stream.set_read_timeout(Some(PATIENCE)).unwrap();
    stream.write_all(request).ok()?;
    let mut answer = Vec::new();
    stream.read_to_end(&mut answer).expect("the daemon answers");
    let body = answer.windows(4).position(|end| end == b"\r\n\r\n")? + 4;
    Some(answer.split_off(body))
}

// spec: app-serving/screens/a-screen-is-answered-while-other-work-goes-on
#[test]
fn a_screen_is_answered_while_the_mac_s_own_work_keeps_all_its_threads_busy() {
    const THREADS: usize = 2;
    let home = crate::test_support::Directory::new();
    std::fs::create_dir_all(&home).unwrap();
    crate::scenario_phone::prepare(&home).unwrap();
    let phone = crate::scenario_phone::Phone::new("phone-1", [33; 32]).unwrap();
    phone.approve(&home).unwrap();
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let service = format!("{{written}}[direct]\nlisten = \"127.0.0.1\"\nport = {port}\n[iroh]\nenabled = false\n");
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(THREADS).enable_all().build().unwrap();
    let (daemon, _hold) = {
        let _entered = runtime.enter();
        let (domain, daemon, hold) = starting(&home, &service);
        seed_a_card(&domain);
        (runtime.spawn(daemon), hold)
    };
    let opening = std::time::Instant::now();
    while exchange(port, b"GET /direct/hello HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n").is_none() {
        assert!(opening.elapsed() < PATIENCE, "the port of the apps never opened");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let releases: Vec<_> = (0..THREADS).map(|_| {
        let (release, held) = std::sync::mpsc::channel::<()>();
        let (started, busy) = std::sync::mpsc::channel();
        runtime.spawn(async move { started.send(()).unwrap(); let _ = held.recv(); });
        busy.recv().unwrap();
        release
    }).collect();
    for key in ["home", "tasks", "card:card-1"] {
        let path = format!("/views/{key}?protocol=1&client=ios&lang=en");
        let sealed = phone.seal(&format!("read-{}", key.replace(':', "-")), &serde_json::json!({"method": "GET", "path": path})).unwrap();
        let head = format!("POST /direct/request HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", sealed.len());
        let answer = exchange(port, &[head.as_bytes(), &sealed].concat()).expect("the port of the apps is open");
        let screen = phone.open(&answer).unwrap();
        assert_eq!(screen["status"], 200, "{key}: {screen}");
    }
    assert!(!daemon.is_finished());
    drop(releases);
    daemon.abort();
    runtime.shutdown_background();
}
