// implements: session-recovery
//! A daemon that stops leaves no host of the orchestrator behind, whatever moment of it it meets.
use super::testing::{Fixture, fixture};
use super::*;
use alondra_core::clock::spawn_blocking_unwatched;
use alondra_engine_ports::agent_host::{AdoptedEndpoint, AgentHost, HostFolder, HostLaunch, LaunchIdentity, LaunchedHost, ProbeOutput, ProbeRun, Retained};
use std::io;
use std::sync::{Mutex, mpsc};
use tokio::sync::oneshot;

/// Hosts whose launch tells the test its process exists, and returns once the test lets it.
struct SlowLaunch {
    hosts: Arc<dyn AgentHost>,
    born: Mutex<Option<oneshot::Sender<()>>>,
    go_on: Mutex<mpsc::Receiver<()>>,
}

impl AgentHost for SlowLaunch {
    fn launch(&self, launch: HostLaunch<'_>, build: &mut dyn FnMut(&LaunchIdentity) -> io::Result<Vec<u8>>) -> io::Result<Box<dyn LaunchedHost>> {
        let host = self.hosts.launch(launch, build)?;
        self.born.lock().unwrap().take().expect("one batch, one launch").send(()).unwrap();
        self.go_on.lock().unwrap().recv().unwrap();
        Ok(host)
    }
    fn adopt(&self, state_dir: &Path, inspect: &mut dyn FnMut(&HostFolder, &[u8]) -> io::Result<()>) -> io::Result<Box<dyn AdoptedEndpoint>> {
        self.hosts.adopt(state_dir, inspect)
    }
    fn claim(&self, state_dir: &Path) -> io::Result<Retained> {
        self.hosts.claim(state_dir)
    }
    fn end_holders(&self, state_dir: &Path) -> io::Result<Retained> {
        self.hosts.end_holders(state_dir)
    }
    fn run(&self, run: ProbeRun) -> io::Result<ProbeOutput> {
        self.hosts.run(run)
    }
}

fn ticking(f: &Fixture) -> tokio::task::JoinHandle<Result<()>> {
    let executor = Executor { domain: Arc::clone(&f.executor.domain), home: f.executor.home.clone(), claude_home: f.executor.claude_home.clone() };
    tokio::spawn(async move { executor.tick().await })
}

fn stopping(f: &Fixture) -> tokio::task::JoinHandle<()> {
    note_shutdown(f.domain(), &f.executor.home);
    let domain = Arc::clone(&f.executor.domain);
    tokio::spawn(async move { spawn_blocking_unwatched(move || stop_host(&*domain)).await.unwrap() })
}

/// The batch stays with the stopped daemon, and the next one offers its message again, silently.
async fn goes_on_after_the_restart(f: &Fixture) {
    let cut = load(&f.executor.home).unwrap().active_run.expect("the cut batch is still recorded as running");
    f.executor.tick().await.unwrap();
    assert_eq!(load(&f.executor.home).unwrap().active_run.map(|run| run.id), Some(cut.id), "a daemon that stops starts no other batch");
    let next = Executor { domain: Arc::new(crate::wiring::open(&f.executor.home).unwrap()), home: f.executor.home.clone(), claude_home: f.executor.claude_home.clone() };
    let runtime = next.startup_recovery().await.unwrap();
    assert!(runtime.active_run.is_none() && runtime.last_error.is_none() && runtime.failure.is_none(), "{runtime:?}");
    assert!(f.cards(PROBLEM_PREFIX).is_empty(), "no card for Alondra's own restart");
    let pending: Vec<i64> = next.pending().unwrap().iter().map(|message| message.id).collect();
    assert_eq!(pending, cut.message_ids, "the message goes to the next batch");
}

/// The daemon stops when the process of a batch's host exists and the batch does not hold it yet.
pub(crate) async fn stopped_while_its_host_starts(f: &Fixture) {
    let (born, is_born) = oneshot::channel();
    let (go_on, wait) = mpsc::channel();
    let hosts: Arc<dyn AgentHost> = f.hosts().clone();
    f.domain().ports().provide::<dyn AgentHost>(Arc::new(SlowLaunch { hosts, born: Mutex::new(Some(born)), go_on: Mutex::new(wait) }));
    f.tell("cut-at-launch", "Handle this once the daemon is back");
    let batch = ticking(f);
    is_born.await.unwrap();
    assert_eq!(f.hosts().live().len(), 1, "the host runs before the batch holds it");
    let stop = stopping(f);
    while !f.domain().orchestrator().host.stopping() && !stop.is_finished() {
        tokio::task::yield_now().await;
    }
    let left_early = stop.is_finished();
    go_on.send(()).unwrap();
    stop.await.unwrap();
    assert!(!left_early && f.hosts().live().is_empty(), "the daemon left with the host it was starting alive");
    batch.await.unwrap().unwrap();
    goes_on_after_the_restart(f).await;
}

#[tokio::test]
async fn a_daemon_that_stops_leaves_no_host_that_was_being_started() {
    let f = fixture();
    stopped_while_its_host_starts(&f).await;
    assert!(f.prompts().is_empty(), "the refused host was never given the batch");
}

#[tokio::test]
async fn a_daemon_that_stops_ends_the_host_of_the_running_batch() {
    let f = fixture();
    f.tell("cut-at-work", "Handle this once the daemon is back");
    f.mark_once("fixture:quiet-hold");
    let batch = ticking(&f);
    f.held().await;
    assert_eq!(f.hosts().live().len(), 1);
    stopping(&f).await.unwrap();
    assert!(f.hosts().live().is_empty(), "the daemon left with the host of its batch alive");
    batch.await.unwrap().unwrap();
    goes_on_after_the_restart(&f).await;
}
