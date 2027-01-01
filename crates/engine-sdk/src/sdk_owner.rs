// implements: session-recovery
// implements: antigravity-sessions/sessions
// implements: task-close/cancelled-task
//! The owner of an SDK execution, on the domain's writer lane: it admits the execution with
//! `AdmitExecution`, launches the host, sends each dispatch the store issued for its task,
//! stages what the host observes and acknowledges it only once readers see the commit.
//! Every step commits through `Runtime::own`; nothing here writes the store itself.
use alondra_engine_kernel_api::sdk_backend::SdkOf as _;
use alondra_engine_kernel_api::domain_runtime::RuntimeRecords as _;
use alondra_daemon_engine_model::{LaunchOptionsFile as _, WrittenFailure as _};
use alondra_engine_ports::gate::GateOf as _;
use alondra_engine_ports::hosts::{Carrier, Claim, ExecutionHold};
use alondra_engine_ports::Runtime;
use crate::engine::EngineOf as _;
use alondra_engine_ports::sdk::{SessionStart, StartKind};
use crate::account_move::MovesOf as _;
use alondra_core::clock;
use alondra_core::clock::Instant;
use crate::locks::Poisonable as _;
pub use alondra_engine_kernel_api::sdk_backend as backend;
mod session_refresh;
mod session_recovery;
pub use alondra_engine_kernel_api::untaken;
pub(crate) use alondra_daemon_engine_model::NativeAccountIdentity;
use alondra_engine_ports::agent_workers::{AgentProvider, AgentWorker, Found, NativeLiveness, RecoveryRequest, Retained, WorkerConfiguration, WorkerProfile};
use alondra_core::accounts::{AccountKey, Provider};
pub use backend::SdkBackend;
use crate::launch_profile::{configuration, node_environment, worker_profile};
#[cfg(test)]
use crate::launch_profile::own_worktree_edits;
pub(crate) use crate::domain_runtime::seals::{self, Seals};

use crate::domain_store::{Attached, Preparer, StoreError};
use alondra_agent_application::InputMetadata;
use alondra_engine_ports::agent_host::{EndedHost, HostStop};
use alondra_domain_model::*;
use alondra_domain_model::slot::Liveness;
use alondra_domain::ActivityView;
use alondra_foundation::InputId;
use alondra_provider_contract::{AdapterError, Capability, DecisionResponse, Handoff, OrderedObservation, PreparedCommand, ProviderBinding, SessionRef};
use alondra_store::{AuthorityScope, Committed, ControlPermit, DispatchAttempt, DispatchPermit, DispatchReceipt};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

pub use alondra_engine_ports::hosts::{HOST, runs_through_sdk};
/// How long the owner waits for the host before it looks again on its own: what the store issues
/// for its execution, an input or a control, rings its bell and ends the wait at once.
const WAKE: Duration = Duration::from_millis(250);
/// How long a host asked to interrupt its turn and stop may stay open and silent before the owner
/// ends it by force. The turn's interrupted result and the host's exit come within it.
const INTERRUPT_GRACE: Duration = Duration::from_secs(10);
/// How long a host handed an input may take to open its native session before another takes its
/// place. Opening starts the native process, which a loaded Mac makes slow; it has nothing to do
/// with the I/O timeout, which bounds one frame on the host's socket.
const OPENING_TIMEOUT: Duration = Duration::from_secs(120);
/// How long the owner waits before each new host it puts in place of a replacement that ended
/// without taking its input: a technical end never asks the user, and past the last wait every
/// new host waits the last again, so a host that keeps failing is never relaunched in a loop.
const RELAUNCH_WAITS: [Duration; 5] = [Duration::from_secs(2), Duration::from_secs(10), Duration::from_secs(30), Duration::from_secs(120), Duration::from_secs(300)];
/// The wait before the new host of relaunch `earlier` + 1.
fn relaunch_wait(earlier: usize) -> Duration {
    RELAUNCH_WAITS[earlier.min(RELAUNCH_WAITS.len() - 1)]
}

/// Tests relaunch at once: what they check is that a relaunch happens, never how long it waits.
fn pause_before_relaunch(earlier: usize) -> Duration {
    if alondra_foundation::under_test() { Duration::ZERO } else { relaunch_wait(earlier) }
}

fn receipt(handoff: Handoff) -> DispatchReceipt {
    match handoff {
        Handoff::Offered => DispatchReceipt::Handed,
        Handoff::RefusedBeforeOffer => DispatchReceipt::Rejected,
        Handoff::Uncertain => DispatchReceipt::Uncertain,
    }
}

/// Why nothing starts on a daemon without an SDK backend, which only a broken install has.
pub use backend::NO_HOST;


/// What a launch through the SDK starts: the task, in its worktree, told `prompt`.
pub use alondra_engine_ports::hosts::Launch;

pub use alondra_daemon_engine_model::{Failed, LaunchOptions};
pub(crate) use alondra_daemon_engine_model::retain_selection_options;

fn failed(what: &str) -> impl Fn(StoreError) -> Failed + '_ {
    move |error| Failed {
        why: format!("{what}: {}", store_text(&error)),
        no_space: matches!(&error, StoreError::Storage(error) if alondra_engine_ports::journal::no_space(error)),
        refusal: match &error { StoreError::Domain(error) => Some(error.clone()), StoreError::Storage(_) => None },
        cause: None,
        stepped_aside: false,
    }
}
/// The command lines of the commands `host` of `agent` runs in process groups of their own.
fn commands_of(host: &HostStop, agent: &AgentId) -> Vec<String> {
    host.commands().unwrap_or_else(|error| {
        log!("could not list the commands the host of {agent} runs: {error}");
        vec![]
    })
}

/// Puts in the history of `task` the `commands` that ended `at` the time named: nothing is
/// recorded when none ran, and a record the store refused is only logged, for the commands ended.
fn record_commands_stopped(domain: &dyn Runtime, task: &TaskId, at: StoppedAtRecord, commands: Vec<String>) {
    if commands.is_empty() {
        return;
    }
    let envelope = CommandEnvelope {
        protocol_version: PROTOCOL_VERSION,
        data_epoch: domain.read().state().data_epoch.clone(),
        command_id: format!("commands-stopped-{task}-{}", alondra_foundation::random_hex(8)).into(),
        expected_revision: 0,
        command: Command::RecordCommandsStopped { task_id: task.clone(), at, commands },
    };
    if let Err(error) = domain.execute_as_system(envelope) {
        log!("could not record the commands stopped for {task}: {}", store_text(&error));
    }
}

fn store_text(error: &StoreError) -> String {
    match error {
        StoreError::Domain(error) => error.message.clone(),
        StoreError::Storage(error) => format!("{error:#}"),
    }
}
fn adapter(what: &str) -> impl Fn(AdapterError) -> Failed + '_ {
    move |error| Failed::new(format!("{what}: {error}"))
}

/// The worker of an execution and the provider that configured it, which reads its host's frames.
pub struct Worker {
    agent: Box<dyn AgentWorker>,
    rules: Arc<dyn AgentProvider>,
}

impl Worker {
    /// The worker the provider `binding` names configures, from the providers the root wired.
    fn configured(domain: &dyn Runtime, binding: ProviderBinding, configuration: WorkerConfiguration) -> Result<Self, Failed> {
        let rules = alondra_engine_ports::agent_workers::of_binding(domain.ports(), &binding).map_err(|error| Failed::new(format!("configuring the SDK worker: {error}")))?;
        let agent = rules.configured(binding, configuration).map_err(adapter("configuring the SDK worker"))?;
        Ok(Self { agent, rules })
    }
    pub fn provider(&self) -> Provider { self.rules.provider() }
    pub fn rules(&self) -> &dyn AgentProvider { &*self.rules }
    pub fn answered_control(&self, batch: &OrderedObservation) -> Option<alondra_foundation::CommandId> { self.rules.answered_control(batch) }
    pub fn native_exited(&self, batch: &OrderedObservation) -> bool { self.rules.native_exited(batch) }
    pub fn background_left(&self, checkpoint: &[u8]) -> Vec<String> { self.rules.background_left(checkpoint) }
    /// Whether the host's native process is gone, for a host whose provider runs as a process of its own.
    pub fn native_lost(&mut self) -> Result<bool, AdapterError> {
        Ok(matches!(self.agent.native_liveness()?, Some(NativeLiveness::Lost)))
    }
}

impl std::ops::Deref for Worker {
    type Target = dyn AgentWorker;
    fn deref(&self) -> &Self::Target { &*self.agent }
}

impl std::ops::DerefMut for Worker {
    fn deref_mut(&mut self) -> &mut Self::Target { &mut *self.agent }
}

impl Preparer for Worker {
    fn stage_input(&mut self, metadata: InputMetadata<'_, '_>) -> Result<(), AdapterError> {
        self.agent.stage_input(metadata)
    }
    fn prepare(&mut self, attempt: &DispatchAttempt, metadata: InputMetadata<'_, '_>) -> Result<PreparedCommand, AdapterError> {
        self.agent.prepare(attempt, metadata)
    }
}

/// The one takeover of a task's execution that runs now. A takeover reserves the next owner and may
/// start a host: a second one at once fences the first, which then finds the second's host live,
/// refuses it and loses the session. Another takeover of the task waits for this one to end.
pub(crate) struct TakeoverTurn<'a> {
    domain: &'a dyn Runtime,
    task: TaskId,
}

impl<'a> TakeoverTurn<'a> {
    pub(crate) fn wait(domain: &'a dyn Runtime, task: &TaskId) -> Self {
        let mut taking = domain.sdk_owners().taking_over.lock_or_recover("the takeovers under way");
        while taking.contains(task) {
            domain.takeover_waited();
            taking = domain.sdk_owners().takeover_done.wait(taking).unwrap_or_else(std::sync::PoisonError::into_inner);
        }
        taking.insert(task.clone());
        Self { domain, task: task.clone() }
    }
}

impl Drop for TakeoverTurn<'_> {
    fn drop(&mut self) {
        self.domain.sdk_owners().taking_over.lock_or_recover("the takeovers under way").remove(&self.task);
        self.domain.sdk_owners().takeover_done.notify_all();
    }
}

/// Whether an owner of this daemon holds the host of the task's node.
pub(crate) fn owned_now(domain: &dyn Runtime, task: &TaskId) -> bool {
    domain.state().tasks.get(task).and_then(|task| task.agent_id.clone()).is_some_and(|agent| domain.owns_sdk_host(&agent))
}

/// Takes over the execution of a task no owner of this daemon holds, once no other takeover of it
/// runs: one that ended meanwhile left an owner, and nothing more is taken.
pub(crate) fn take_over_unowned(domain: &Arc<dyn Runtime>, backend: &SdkBackend, task: &TaskId, plugin: Option<&std::path::Path>) -> Result<(), Failed> {
    let _turn = TakeoverTurn::wait(&**domain, task);
    if owned_now(&**domain, task) {
        return Ok(());
    }
    let driver = adopt(Arc::clone(domain), backend, task.clone(), plugin)?;
    domain.add_sdk_owner(Owner::spawn(driver));
    Ok(())
}

/// One execution's owner: its worker and the task whose dispatches and controls only it claims.
/// The task's SDK execution is in hand while this lives.
pub(crate) struct InHand {
    domain: Arc<dyn Runtime>,
    task: TaskId,
}

impl InHand {
    /// Waits while the task's worktree moves: whoever takes the execution then reads the new folder.
    fn new(domain: &Arc<dyn Runtime>, task: &TaskId) -> Self {
        let owners = domain.sdk_owners();
        let mut held = owners.in_hand.lock_or_recover("the executions in hand");
        while owners.worktree_moving.lock_or_recover("the tasks whose worktree moves").contains(task) {
            held = owners.worktree_moved.wait(held).unwrap_or_else(std::sync::PoisonError::into_inner);
        }
        *held.entry(task.clone()).or_default() += 1;
        Self { domain: Arc::clone(domain), task: task.clone() }
    }
}

/// Keeps every launch, takeover and host of a task out while its worktree moves.
pub(crate) struct WorktreeMoving {
    domain: Arc<dyn Runtime>,
    task: TaskId,
}

impl WorktreeMoving {
    /// `None` while the task's execution is in hand; whoever has it wakes the domain when it ends.
    pub(crate) fn begin(domain: &Arc<dyn Runtime>, task: &TaskId) -> Option<Self> {
        let owners = domain.sdk_owners();
        let held = owners.in_hand.lock_or_recover("the executions in hand");
        if held.contains_key(task) {
            owners.worktree_waits.lock_or_recover("the worktrees that wait to move").insert(task.clone());
            return None;
        }
        owners.worktree_moving.lock_or_recover("the tasks whose worktree moves").insert(task.clone());
        Some(Self { domain: Arc::clone(domain), task: task.clone() })
    }
}

impl Drop for WorktreeMoving {
    fn drop(&mut self) {
        let owners = self.domain.sdk_owners();
        let held = owners.in_hand.lock_or_recover("the executions in hand");
        owners.worktree_moving.lock_or_recover("the tasks whose worktree moves").remove(&self.task);
        drop(held);
        owners.worktree_moved.notify_all();
        self.domain.gate().poke();
        self.domain.wake_subscribers();
    }
}

impl Drop for InHand {
    fn drop(&mut self) {
        let mut held = self.domain.sdk_owners().in_hand.lock_or_recover("the executions in hand");
        if let Some(count) = held.get_mut(&self.task) {
            *count -= 1;
            if *count == 0 {
                held.remove(&self.task);
                drop(held);
                // One that ends with no host gives the turn it carried back to the wait.
                if !owned_now(&*self.domain, &self.task) && !being_retaken(&*self.domain, &self.task) {
                    self.domain.gate().owner_ended(&self.task, &|| {});
                }
                if self.domain.sdk_owners().worktree_waits.lock_or_recover("the worktrees that wait to move").remove(&self.task) {
                    self.domain.wake_subscribers();
                }
            }
        }
    }
}

struct PauseSubscription {
    snapshots: tokio::sync::watch::Receiver<u64>,
    paused: bool,
}

impl PauseSubscription {
    fn new(domain: &dyn Runtime, agent: &AgentId) -> Self {
        let mut snapshots = domain.subscribe_snapshots();
        // Mark before reading: a publication racing the read remains pending.
        drop(snapshots.borrow_and_update());
        let paused = domain.read().node_pause(agent).is_some_and(|pause| !pause.released);
        Self { snapshots, paused }
    }

    fn get(&mut self, domain: &dyn Runtime, agent: &AgentId) -> bool {
        if self.snapshots.has_changed().unwrap_or(false) {
            drop(self.snapshots.borrow_and_update());
            self.paused = domain.read().node_pause(agent).is_some_and(|pause| !pause.released);
        }
        self.paused
    }
}

pub struct Driver {
    pub in_hand: Option<InHand>,
    /// The capability its host was started or adopted with, which goes when the host ends.
    capability: Option<[u8; 32]>,
    domain: Arc<dyn Runtime>,
    pause: Mutex<PauseSubscription>,
    pub worker: Worker,
    scope: AuthorityScope,
    task: TaskId,
    agent: AgentId,
    permits: VecDeque<DispatchPermit>,
    controls: VecDeque<ControlPermit>,
    /// The input last handed to the host, until the task's lifecycle no longer waits for it.
    awaiting: Option<InputId>,
    /// The host was launched to replace one that ended and has been handed nothing yet: it runs no
    /// Claude, so it has nothing to say whatever the lifecycle still waits for.
    replacement: bool,
    /// Controls the host took whose answer is an event of its own, until that event is staged.
    results: Vec<alondra_foundation::CommandId>,
    /// The host closed its end while this daemon ran: the fact that ends this driver.
    pub host_closed: bool,
    /// A step of this owner failed: its host is stopped and replaced like one that closed.
    owner_failed: bool,
    native_account_refusal:Option<String>,
    /// That refusal is the account's sign-in or key.
    native_signed_out: bool,
    /// Why the Codex or Antigravity session of this host ended on its own, as its host said it.
    native_failure: Option<String>,
    /// The proof of the native account the host recorded is kept apart from its folder.
    identity_kept: bool,
    /// The Claude session the host last said it runs, so the log names each one once.
    native_session: Option<String>,
    /// The node rests on a host a daemon of another release launched: a host of this release that
    /// resumes the same session takes its place.
    moves_to_this_release: bool,
    /// The node rests with nothing in its host: the host closes and no other takes its place until
    /// the task has something to do.
    pub releases: bool,
    /// This host resumes a released session and has not been handed its work yet: since when.
    resuming_since: Option<Instant>,
    /// This host resumes a released session that has not started a turn: what it was handed may
    /// not have been read.
    resumes_released: bool,
    /// Where this host's Claude keeps the conversation of its session. Each input it is handed
    /// first decides whether a new session takes that conversation over (`session_refresh`).
    conversation: Option<session_refresh::Conversation>,
    /// This host's session started empty and has not been handed an input yet: nothing of it is
    /// cached to expire.
    new_session: bool,
    /// This replacement was handed an input and did not take it: its end is watched and its place
    /// taken by another host after `relaunch_wait`.
    untaken: bool,
    /// The obligation watch gave this owner's process up: a host that resumes the same session
    /// takes its place, as it does for a first host.
    requeued: bool,
    /// Earlier replacements in this recovery chain.
    relaunches: usize,
    /// Why this owner itself killed the host, when it did.
    killed_by_alondra: Option<&'static str>,
    /// The node plugin this host was taken over with, which the host that replaces it takes too.
    plugin: Option<PathBuf>,
    /// How long a host handed an input may take to open the Claude session.
    opening_timeout: Duration,
    /// Past this moment, a host handed an input whose session has not opened is stuck: another
    /// host takes its place and gets what is pending again, since a session that never opened read
    /// nothing.
    opening_deadline: Option<Instant>,
    /// Inputs that are themselves the resend of one this host refused before offering it.
    refused: BTreeSet<InputId>,
    pub refuse_offers: usize,
    pub(crate) fail_next_step: bool,
    /// The next request to close the host finds the node still settling: it is read and refused, as
    /// when something of the node arrives between the request and its answer.
    pub(crate) declines_next_release: bool,
    pub(crate) panic_next_step: bool,
    /// What this driver and whoever stops its owner agree on before a handoff to the host.
    handoffs: Arc<Handoffs>,
    /// Rung when the store issues something for this execution: a wait for the host ends at once.
    bell: Option<Arc<clock::Bell>>,
    /// How long a step waits for the host before it looks again on its own (`WAKE`).
    pub(crate) host_wait: Duration,
    /// How long `settle_interrupt` waits for a host that says nothing (`INTERRUPT_GRACE`).
    pub(crate) interrupt_grace: Duration,
    /// Set once `settle_interrupt` reads what a host asked to stop still says: that host may have
    /// ended, so an acknowledgement that cannot reach it no longer stops the reading.
    settling: bool,
    /// Runs once, in the step that goes on to wait for the host, just before it does.
    pub(crate) before_host_wait: Option<Box<dyn FnOnce() + Send>>,
    /// Runs once a dispatch has recorded its command, just before the command goes to the host.
    pub(crate) before_handoff: Option<Box<dyn FnOnce(&Handoffs) + Send>>,
    /// Runs once the owner reads as ended after it closed the host of a resting node, just before its driver is dropped.
    pub(crate) before_release_ends: Option<Box<dyn FnOnce() + Send>>,
    /// What the owner held ended (`end_hold`).
    hold_ended: bool,
    /// This start of the task's host, recorded in the task's slot: only its own exit frees it.
    incarnation: Option<alondra_domain_model::slot::HostIncarnation>,
}

/// What an owner's thread and whoever stops its host agree on. The thread hands an input or a
/// control to the host only while nobody stops it, and a stop asks the host to end only once the
/// handoff under way has its receipt. A host told to stop while the owner writes to it closes
/// without reading the command; that command's receipt stays uncertain, nothing can prove whether
/// Claude got it, and the task's execution cannot end.
#[derive(Default)]
pub struct Handoffs {
    /// A holder that panics leaves it whole, so it is recovered: flags set or read.
    state: Mutex<HandoffState>,
    changed: std::sync::Condvar,
}

#[derive(Default)]
struct HandoffState {
    stopping: bool,
    handing: bool,
    stop_waits: bool,
}

/// A handoff under way; it ends when dropped, a panic's unwinding included.
struct Handing<'a>(&'a Handoffs);

impl Drop for Handing<'_> {
    fn drop(&mut self) {
        self.0.state.lock_or_recover("the SDK handoffs").handing = false;
        self.0.changed.notify_all();
    }
}

impl Handoffs {
    /// Begins a handoff, unless the owner is being stopped.
    fn begin(&self) -> Option<Handing<'_>> {
        let mut state = self.state.lock_or_recover("the SDK handoffs");
        if state.stopping {
            return None;
        }
        state.handing = true;
        Some(Handing(self))
    }

    /// No handoff begins from now on, and the one under way ends first.
    fn stop(&self) {
        let mut state = self.state.lock_or_recover("the SDK handoffs");
        state.stopping = true;
        while state.handing {
            state.stop_waits = true;
            state = self.changed.wait(state).unwrap_or_else(std::sync::PoisonError::into_inner);
        }
        state.stop_waits = false;
    }

    /// Whether a stop waits for the handoff under way to end.
    pub(crate) fn stop_waits(&self) -> bool {
        self.state.lock_or_recover("the SDK handoffs").stop_waits
    }
}

/// Admits the execution, starts its host and hands it the launch: once this returns, the task
/// runs through the SDK, and any failure before it is the launch's own, never a `claude --bg`.
pub fn start(domain: Arc<dyn Runtime>, backend: &SdkBackend, launch: Launch) -> Result<Driver, Failed> {
    let offered = provider_capabilities(&*domain, launch.options.provider)?;
    start_bound(domain, backend, launch, offered, None, None)
}

/// Where the task's folder `directory` was before Alondra moved it.
fn earlier_directories(domain: &dyn Runtime, task: &TaskId, directory: &str) -> Result<Vec<PathBuf>, Failed> {
    let moves = domain.store().lock_or_exit("the domain store").worktree_moves(task).map_err(|error| Failed::new(format!("reading where the task's worktree was: {error:#}")))?;
    Ok(alondra_engine_ports::worktrees::earlier(directory, &moves))
}

struct NativeRecovery {
    admission: ExecutionIdentity,
    session: SessionRef,
    identity: Option<NativeAccountIdentity>,
}

enum NativeRecoveryStatus {
    Unstarted,
    Recoverable(NativeRecovery),
    Unavailable(Failed),
}

pub(crate) fn original_directory(domain: &dyn Runtime, task: &TaskId) -> Result<Option<String>, Failed> {
    let state = domain.state();
    let admission = state.lifecycle_journal.get(task).and_then(|records| records.iter().rev().find_map(|record| match record {
        LifecycleRecord::Admitted { execution: Some(execution), .. } if execution.host == HOST => Some(execution),
        _ => None,
    }));
    let Some(admission) = admission else { return Ok(None) };
    domain.store().lock_or_exit("the domain store").conversation_directory(task, &admission.conversation)
        .map_err(|error| Failed::new(format!("Reading the original native worktree: {error:#}")))
}

pub struct Reopening {
    task: TaskId,
    account: AccountKey,
    directory: PathBuf,
    input: String,
    recovery: Option<NativeRecovery>,
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn prepare_reopening(
    domain: &dyn Runtime, backend: &SdkBackend, task: &TaskId, provider: Provider,
    account: &alondra_core::accounts::AccountId, directory: &std::path::Path,
    input: String, recover_directory: bool,
) -> Result<Reopening, Failed> {
    if domain.state().pending_reopening(task) != Some(input.as_str()) {
        return Err(Failed::new("The task's reopening changed before its node could start".into()));
    }
    let recovery = if recover_directory {
        match native_recovery_status(domain, backend, task, provider, account, &directory.to_string_lossy(), true)? {
            NativeRecoveryStatus::Recoverable(recovery) => Some(recovery),
            NativeRecoveryStatus::Unstarted => None,
            NativeRecoveryStatus::Unavailable(why) => {
                log!("reopened task {task} starts a new native session: {why}");
                None
            }
        }
    } else {
        log!("reopened task {task} starts a new native session: its original native directory cannot be recovered");
        None
    };
    Ok(Reopening { task: task.clone(), account: AccountKey::new(provider, account.clone()), directory: directory.to_path_buf(), input, recovery })
}

pub fn require_recoverable_session(domain: &dyn Runtime, backend: &SdkBackend, task: &TaskId, provider: Provider, account: &alondra_core::accounts::AccountId, directory: &str) -> Result<(), Failed> {
    native_recovery(domain, backend, task, provider, account, directory).map(drop)
}

fn native_recovery(domain: &dyn Runtime, backend: &SdkBackend, task: &TaskId, provider: Provider, account: &alondra_core::accounts::AccountId, directory: &str) -> Result<Option<NativeRecovery>, Failed> {
    match native_recovery_status(domain, backend, task, provider, account, directory, false)? {
        NativeRecoveryStatus::Unstarted => Ok(None),
        NativeRecoveryStatus::Recoverable(recovery) => Ok(Some(recovery)),
        NativeRecoveryStatus::Unavailable(why) => Err(why),
    }
}

fn native_recovery_status(domain: &dyn Runtime, backend: &SdkBackend, task: &TaskId, provider: Provider, account: &alondra_core::accounts::AccountId, directory: &str, require_history: bool) -> Result<NativeRecoveryStatus, Failed> {
    let state = domain.state();
    let records = state.lifecycle_journal.get(task).cloned().unwrap_or_default();
    let unavailable = |why: String| Ok(NativeRecoveryStatus::Unavailable(Failed::new(why)));
    let Some((at, admission)) = records.iter().enumerate().rev().find_map(|(at, record)| match record {
        LifecycleRecord::Admitted { execution: Some(execution), .. } if execution.host == HOST => Some((at, execution.clone())),
        _ => None,
    }) else {
        if state.tasks.get(task).is_some_and(|task| task.started) || records.iter().any(|record| matches!(record, LifecycleRecord::Admitted { .. } | LifecycleRecord::ResourceAvailable)) {
            return unavailable("This task has legacy native history without a verified SDK continuation. Recover the original legacy session before replacing its node; no fresh session was started".into());
        }
        return Ok(NativeRecoveryStatus::Unstarted);
    };
    let unproven = "The original native session cannot be proven. Keep this node on its original account and recover its retained native history; create a new node to start a fresh session";
    if records.iter().skip(at + 1).any(|record| matches!(record, LifecycleRecord::Admitted { .. }))
        || !records.iter().skip(at + 1).any(|record| matches!(record, LifecycleRecord::ResourceAvailable)) {
        return unavailable(unproven.into());
    }
    let task_state = state.tasks.get(task).ok_or_else(|| Failed::new(unproven.into()))?;
    if task_state.account_key() != AccountKey::new(provider, account.clone()) {
        return unavailable("Choose account and provider when creating a node. Recovery must use the original native account".into());
    }
    let (metadata, original_directory) = {
        let store = domain.store().lock_or_exit("the domain store");
        (store.conversation_metadata(task, &admission.conversation).map_err(|error| Failed::new(format!("Reading the original native conversation: {error:#}")))?,
         store.conversation_directory(task, &admission.conversation).map_err(|error| Failed::new(format!("Reading the original native worktree: {error:#}")))?)
    };
    if original_directory.as_deref() != Some(directory) {
        return unavailable("Native session recovery must use the original task worktree".into());
    }
    let rules = alondra_engine_ports::agent_workers::of(domain.ports(), provider).map_err(|error| Failed::new(format!("Reading the original native session: {error}")))?;
    let Some(session) = metadata.as_deref().and_then(|metadata| rules.conversation_session(metadata))
        .and_then(|native| SessionRef::new(admission.conversation.clone(), native).ok()) else { return unavailable(unproven.into()); };
    let selected = backend.for_provider(provider, domain.home()).map_err(|error| Failed::new(format!("Locating the original native account: {error:#}")))?;
    let selected = on_account_provider(domain, &selected, provider, account)?;
    let identity = match NativeAccountIdentity::recover(&selected.state_root.join(&admission.instance), provider) {
        Ok(identity) => identity,
        Err(why) => return Ok(NativeRecoveryStatus::Unavailable(why)),
    };
    if let Some(change) = identity.as_ref().and_then(|identity| state.accounts.iter().find(|actual| actual.provider == provider && actual.id == *account).and_then(|actual| identity.change(actual))) {
        return unavailable(format!("The original native account {change} changed. Restore it before recovering this session"));
    }
    let native_executable = || alondra_engine_ports::agent_host::of(domain.ports()).map_err(anyhow::Error::from)
        .and_then(|hosts| selected.for_start(&*hosts)).map(|started| started.native).map_err(|error| format!("{error:#}"));
    let accounts = domain.ports().accounts();
    let earlier = earlier_directories(domain, task, directory)?;
    let request = RecoveryRequest {
        earlier_directories: &earlier,
        session: &session,
        account: account.as_str(),
        directory: std::path::Path::new(directory),
        state_root: &selected.state_root,
        native_environment: &selected.native_environment,
        managed_identity: identity.as_ref().is_some_and(NativeAccountIdentity::can_resume_managed),
        require_history,
        native_executable: &native_executable,
        accounts: &*accounts,
    };
    if let Err(why) = crate::blocking_work::blocking(|| rules.recovery_evidence(&request)) {
        return unavailable(why);
    }
    Ok(NativeRecoveryStatus::Recoverable(NativeRecovery { admission, session, identity }))
}

/// The existing Claude session an SDK execution continues instead of starting one.
pub enum Continuation {
    Native { session: String },
    /// The task's own, which its execution on another account takes past `card`, the usage limit
    /// of the account it leaves, as the task's move `number`.
    Moved { session: String, card: InteractionId, number: i64 },
    Transition { id: String },
}

impl Continuation {
    fn session(&self) -> Option<&str> {
        match self {
            Self::Native { session } => Some(session),
            Self::Moved { session, .. } => Some(session),
            Self::Transition { .. } => None,
        }
    }
}

/// Admits an SDK execution that continues the existing Claude session `continuation` names, in
/// the folder of the launch, and records the admission in the same transaction, in the journal
/// of the move it is part of. The launch's prompt is the first input: it opens that session with
/// `resume`.
pub(crate) fn continue_session(domain: Arc<dyn Runtime>, backend: &SdkBackend, launch: Launch, continuation: Continuation) -> Result<Driver, Failed> {
    let offered = provider_capabilities(&*domain, launch.options.provider)?;
    start_bound(domain, backend, launch, offered, Some(continuation), None)
}

pub fn start_bound(domain: Arc<dyn Runtime>, backend: &SdkBackend, launch: Launch, capabilities: BTreeSet<Capability>, continuation: Option<Continuation>, mut reopening: Option<Reopening>) -> Result<Driver, Failed> {
    let _in_hand = InHand::new(&domain, &launch.task);
    domain.engine().require_initial_check().map_err(|error| Failed::new(error.message))?;
    let provider = launch.options.provider;
    if let Some(refusal) = refused_effort(&*domain, &launch) {
        return Err(Failed::new(refusal));
    }
    if reopening.as_ref().is_some_and(|reopening| reopening.task != launch.task
        || reopening.account != AccountKey::new(provider, launch.account.clone())
        || reopening.directory != PathBuf::from(&launch.directory)) {
        return Err(Failed::new("The prepared reopening belongs to another node launch".into()));
    }
    let backend = &backend.for_provider(provider, domain.home()).map_err(|error| Failed::new(format!("{error:#}")))?;
    let backend = &alondra_engine_ports::agent_host::of(domain.ports()).map_err(anyhow::Error::from).and_then(|hosts| backend.for_start(&*hosts)).map_err(|error| Failed::new(format!("{error:#}")))?;
    let backend = &on_account_provider(&*domain, backend, provider, &launch.account)?;
    let suffix = alondra_foundation::random_hex(8);
    let agent = AgentId(format!("sdk-{suffix}"));
    let _preparing = alondra_engine_ports::agent_host::Preparing::hold(&backend.state_root.join(&agent.0));
    let state = domain.state();
    if reopening.as_ref().is_some_and(|reopening| state.pending_reopening(&launch.task) != Some(reopening.input.as_str())) {
        return Err(Failed::new("The task's reopening changed before admission; refresh the task".into()));
    }
    let scope = AuthorityScope::new(state.data_epoch.clone()).map_err(|error| Failed::new(format!("{error:?}")))?;
    if continuation.is_some() {
        session_recovery::keep_folder(&domain, &launch.task, std::path::Path::new(&launch.directory))?;
    } else {
        let checked = session_refresh::Conversation { native_environment: backend.native_environment.clone(), directory: launch.directory.clone() };
        session_recovery::before_launch(&domain, &launch.task, &backend.state_root.join(&agent.0), &checked, false, &scope, &mut || None)?;
    }
    let recovery = if let Some(reopening) = &mut reopening {
        reopening.recovery.take()
    } else if continuation.is_none() {
        native_recovery(&*domain, backend, &launch.task, provider, &launch.account, &launch.directory)?
    } else { None };
    let continuation=continuation.or_else(||recovery.as_ref().map(|recovery|Continuation::Native{session:recovery.session.native().to_owned()}));
    let envelope = |name: &str, command: Command| CommandEnvelope {
        protocol_version: PROTOCOL_VERSION,
        data_epoch: state.data_epoch.clone(),
        command_id: format!("sdk-{name}-{}-{suffix}", launch.task).into(),
        expected_revision: 0,
        command,
    };
    let binding = binding_for(&*rules_of(&*domain, provider)?, backend, capabilities, &launch.account, crate::domain_store::generation_provider(&state, &AccountKey { provider, account: launch.account.clone() }))?;
    let mut configuration = configuration(&*domain, backend, &binding, &launch.directory, &agent.0, true, Some(worker_profile(&launch.plugin, &launch.options, &launch.directory)?))?;
    let mut resumed = None;
    let mut handover = None;
    if let Some(Continuation::Transition { id }) = &continuation {
        let (prepared, conversation, session) = crate::provider_transition::retained_handoff(&*domain, &launch.task, id).map_err(|error|Failed::new(error.message))?;
        let profile = configuration.worker.as_mut().ok_or_else(||Failed::new("The transfer has no worker profile".into()))?;
        if session.is_none() { handover = Some(prepared.context); }
        if let Some(folder) = conversation.as_deref().and_then(std::path::Path::parent) {
            read_also(&mut profile.settings, folder);
        }
        resumed = session;
    }
    launch.options.save(&configuration.state_directory)?;
    domain
        .execute_as_system(envelope("register", Command::RegisterAgent {
            agent_id: agent.clone(),
            name: launch.name.clone(),
            at: alondra_core::now_millis(),
        }))
        .map_err(failed("registering the node"))?;
    let capability = domain.bind_agent(&agent.0).map_err(failed("issuing the node's capability"))?;
    let unadmitted = Unadmitted { domain: Some(Arc::clone(&domain)), agent: agent.clone() };
    configuration.native_environment.extend(node_environment(domain.home(), &agent, capability.expose_for_child_environment()));
    let mut worker = Worker::configured(&*domain, binding.clone(), configuration)?;
    if let Some(context) = handover {
        // With the first input, never in the host's startup data, which takes 256 KiB at most.
        worker.hand_over(context);
    }
    if let Some(session) = continuation.as_ref().and_then(Continuation::session).or(resumed.as_deref()) {
        worker.continue_session(session).map_err(adapter("continuing the node's session"))?;
    }
    let kind = if resumed.is_some() { StartKind::Resumed } else { start_kind(continuation.as_ref()) };
    let admit = envelope("admit", Command::AdmitExecution {
        task_id: launch.task.clone(),
        agent_id: agent.clone(),
        conversation: format!("sdk-conversation-{suffix}"),
        instance: agent.0.clone(),
        host: HOST.into(),
        provider,
        model: launch.model.clone(),
        account: Some(launch.account.clone()),
        leaves_limit: match &continuation {
            Some(Continuation::Moved { card, .. }) => Some(card.clone()),
            _ => None,
        },
    });
    let (first, _) = domain
        .own(scope.clone(), |owner| {
            if let Some(reopening) = &reopening
                && owner.state().pending_reopening(&launch.task) != Some(reopening.input.as_str()) {
                return Err(DomainError::new("conflict", "The task's reopening changed before admission; refresh the task").into());
            }
            let key=AccountKey::new(provider,launch.account.clone());
            let actual=owner.state().accounts.iter().find(|account|account.provider==provider && account.id==launch.account);
            if launch.options.selection.is_some() && actual.is_none_or(|account|account.state!=alondra_core::accounts::AccountState::SignedIn) {
                return Err(DomainError::new("account_unavailable","The selected provider account is no longer signed in; refresh the account before starting").into());
            }
            if actual.is_some_and(|account|matches!(account.billing,alondra_core::accounts::AccountBilling::PayPerUse)) && !launch.options.selection.as_ref().is_some_and(|selection|selection.account.as_ref()==Some(&key) && selection.paid_account_grant.as_ref()==Some(&key)) {
                return Err(DomainError::new("paid_authorization_required","This account is now paid per use; select it explicitly to authorize billable usage before starting").into());
            }
            if binding.credential_generation()!=crate::domain_store::generation_provider(owner.state(),&key) {
                return Err(DomainError::new("account_selection_changed","The selected account credentials changed before admission; refresh the selection").into());
            }
            if let Some(recovery)=&recovery{
                let latest=owner.state().lifecycle_journal.get(&launch.task).and_then(|records|records.iter().rev().find_map(|record|match record{LifecycleRecord::Admitted{execution:Some(execution),..}=>Some(execution),_=>None}));
                if latest!=Some(&recovery.admission){return Err(DomainError::new("native_session_changed","The original native session changed before recovery; refresh the task").into())}
                owner.require_native_identity(&binding,recovery.identity.as_ref().map(|identity| identity as &dyn crate::domain_store::KnownIdentity))?;
                if let Some(identity)=&recovery.identity{identity.retain(&backend.state_root.join(&agent.0)).map_err(|error|StoreError::Storage(anyhow::anyhow!("{error}")))?;}
            }else{NativeAccountIdentity::save(&backend.state_root.join(&agent.0),actual).map_err(|error|StoreError::Storage(anyhow::anyhow!("{error}")))?;}
            owner.stage_command(&Actor::System, &admit, Attached::None)?;
            if let Some(selection) = &launch.options.selection {
                let pending = match &continuation { Some(Continuation::Transition { id }) => owner.pending_transition_selection(id)?, _ => None };
                let mut selection=selection.clone();selection.native_tool_denials=Some(launch.options.disallowed_tools.clone());
                selection.effective=selection.effective.as_ref().map(|effective|owner.state().current_model(&key,effective)).transpose()?;
                owner.stage_command(&Actor::System, &envelope("selection", Command::RecordTaskSelection {
                    task_id: launch.task.clone(), selection, pending,
                }), Attached::None)?;
            }
            let text = if matches!(continuation,Some(Continuation::Transition { .. })) { owner.transition_launch_text(&launch.task,&launch.prompt)? } else { launch.prompt.clone() };
            let admitted = owner.launch(&launch.task, &text, &launch.directory, &binding, &mut worker)?;
            match &continuation {
                Some(Continuation::Moved { number, .. }) => owner.record_move_admitted(&launch.task, *number, &agent)?,
                Some(Continuation::Transition { id }) => owner.admit_provider_transition(id, &admitted)?,
                Some(Continuation::Native { .. }) | None => {}
            }
            let lifecycle = owner.lifecycle(&launch.task)?;
            Ok(lifecycle.pending_inputs().first().map(|input| (*input).clone()))
        })
        .map_err(failed("admitting the execution"))?;
    unadmitted.admitted();
    if match &continuation {
        Some(Continuation::Moved { .. }) => *domain.moves().crash_after.lock_or_recover("the account move's crash point") == Some(crate::domain_store::AccountMoveStep::Admitted),
        None => *domain.moves().crash_after.lock_or_recover("the account move's crash point") == Some(crate::domain_store::AccountMoveStep::Admitted),
        Some(Continuation::Transition { .. }) | Some(Continuation::Native { .. }) => false,
    } {
        return Err(Failed::new("the daemon died after the admission's commit".into()));
    }
    let mut driver = Driver::new(domain, worker, scope, launch.task, agent);
    driver.conversation = Some(session_refresh::Conversation { native_environment: backend.native_environment.clone(), directory: launch.directory.clone() });
    driver.new_session = kind != StartKind::Resumed;
    let mut sealed = driver.sealed();
    let grant = sealed.owners.pop().ok_or_else(|| Failed::new("the admission issued no owner grant".into()))?;
    let (state, _) = driver.domain.own(driver.scope.clone(), |owner| owner.adapter_state(&grant)).map_err(failed("reading the provider state"))?;
    driver.sealed();
    driver.worker.install_owner(grant, state).map_err(adapter("starting the SDK host"))?;
    driver.log_host("started");
    driver.domain.engine().context_launched(&driver.task, kind);
    let permit = driver.permits.pop_front().ok_or_else(|| Failed::new("the admission issued no launch permit".into()))?;
    if let Err(failed) = driver.dispatch(permit) {
        let (directory, runtime) = (driver.worker.state_directory().to_path_buf(), Arc::clone(&driver.domain));
        drop(driver);
        return Err(end_launched(&*runtime, &directory, failed));
    }
    driver.record_incarnation();
    driver.awaiting = first;
    Ok(driver)
}

/// Why the launch cannot run with the effort it asks for: the account's catalog says its model
/// offers efforts, and the provider finds none of them carries it.
fn refused_effort(domain: &dyn Runtime, launch: &Launch) -> Option<String> {
    let (effort, model) = (launch.options.effort.as_deref()?, launch.options.model.as_deref()?);
    let account = AccountKey::new(launch.options.provider, launch.account.clone());
    let state = domain.state();
    let offered = &state.model_catalogs.iter().find(|catalog| catalog.account == account)?
        .models.iter().find(|candidate| candidate.model == model)?.reasoning_efforts;
    if offered.is_empty() { return None }
    alondra_engine_ports::agent_workers::of(domain.ports(), launch.options.provider).ok()?.refused_effort(effort, offered)
}

/// Lets Claude read `folder` besides its worktree, without asking.
fn read_also(settings: &mut serde_json::Map<String, serde_json::Value>, folder: &std::path::Path) {
    let permissions = settings.entry("permissions").or_insert_with(|| serde_json::json!({}));
    if let Some(permissions) = permissions.as_object_mut() {
        permissions.insert("additionalDirectories".into(), serde_json::json!([folder]));
    }
}

/// How a host that starts for `continuation` runs its conversation.
fn start_kind(continuation: Option<&Continuation>) -> StartKind {
    match continuation {
        Some(Continuation::Transition { .. }) => StartKind::Handoff,
        Some(_) => StartKind::Resumed,
        None => StartKind::New,
    }
}

/// The capability a host was started or adopted with. One a host that resumes the node was
/// issued since stays.
struct EndedCapability { domain: Arc<dyn Runtime>, agent: AgentId, digest: Option<[u8; 32]> }
impl EndedCapability {
    fn revoke(self) {
        if let Some(digest) = self.digest
            && let Err(error) = self.domain.revoke_capability(&digest) {
            log!("the capability of {}, whose host ended, could not be revoked: {error:#}", self.agent);
        }
    }
}

/// A host that ended under this daemon takes its node's capability with it: the host that resumes
/// the node is issued a new one, and a node no host resumes keeps none.
fn host_ended(domain: &dyn Runtime, agent: &AgentId) {
    if let Err(error) = domain.revoke_agent(&agent.0) {
        log!("the capability of {agent}, whose host ended, could not be revoked: {error:#}");
    }
}

/// The capability of a node whose execution was not admitted: a launch that stops before its
/// admission commits revokes it, so a start refused again and again leaves none behind.
struct Unadmitted { domain: Option<Arc<dyn Runtime>>, agent: AgentId }
impl Unadmitted {
    fn admitted(mut self) {
        self.domain = None;
    }
}
impl Drop for Unadmitted {
    fn drop(&mut self) {
        if let Some(domain) = &self.domain
            && let Err(error) = domain.revoke_agent(&self.agent.0) {
            log!("the capability of {} could not be revoked: {error:#}", self.agent.0);
        }
    }
}

/// One binding per SDK configuration, account and generation of its credential, named by them:
/// the store keeps one active binding per provider instance, so a binding of each launch would
/// revoke every task after the first, and a configuration that changes (a new release's host, the
/// account's folder) or an account signed in again binds the next executions while the earlier
/// ones keep the binding they were admitted under. Its credential is the account; its driver and
/// the word its instance carries are the provider's.
fn binding_for(rules: &dyn AgentProvider, backend: &SdkBackend, capabilities: BTreeSet<Capability>, account: &alondra_core::accounts::AccountId, generation: u64) -> Result<ProviderBinding, Failed> {
    let configuration = backend.configuration_digest();
    let instance = match rules.instance_tag() {
        None => format!("{HOST}-{}-{account}-{generation}", &configuration[..16]),
        Some(tag) => format!("{HOST}-{tag}-{}-{account}-{generation}", &configuration[..16]),
    };
    let driver = rules.driver();
    ProviderBinding::new(
        format!("{driver}-{instance}"),
        driver.into(),
        instance,
        configuration,
        1,
        3,
        capabilities,
        account.to_string(),
        generation,
    )
    .map_err(|error| Failed::new(format!("the provider binding: {error:?}")))
}

fn on_account_provider(domain: &dyn Runtime, started: &SdkBackend, provider: Provider, account: &alondra_core::accounts::AccountId) -> Result<SdkBackend, Failed> {
    started.for_account_provider(domain.home(), provider, account, &alondra_engine_kernel_api::accounts_file::registered_provider(domain.home(), provider)).map_err(|error| Failed::new(format!("{error:#}")))
}

/// The adapter the root wired for `provider`.
fn rules_of(domain: &dyn Runtime, provider: Provider) -> Result<Arc<dyn AgentProvider>, Failed> {
    alondra_engine_ports::agent_workers::of(domain.ports(), provider).map_err(|error| Failed::new(format!("{error}")))
}

/// The provider whose adapter drives `binding`.
fn provider_of(domain: &dyn Runtime, binding: &ProviderBinding) -> Result<Provider, Failed> {
    alondra_engine_ports::agent_workers::of_binding(domain.ports(), binding).map(|rules| rules.provider()).map_err(|error| Failed::new(format!("{error}")))
}

/// What the provider's adapter declares its executions offer.
/// Whether the provider's sessions go on under another of its accounts.
pub(crate) fn resumes_on_other_account(domain: &dyn Runtime, provider: Provider) -> bool {
    provider_capabilities(domain, provider).is_ok_and(|offered| offered.contains(&Capability::ResumeOnOtherAccount))
}

fn provider_capabilities(domain: &dyn Runtime, provider: Provider) -> Result<BTreeSet<Capability>, Failed> {
    Ok(rules_of(domain, provider)?.capabilities())
}

/// The account an execution's binding runs it on.
pub(crate) fn account_of(binding: &ProviderBinding) -> alondra_core::accounts::AccountId {
    alondra_daemon_engine_model::account_of(binding.credential())
}

/// The launch of a daemon with an SDK backend: the task runs through the SDK or does not
/// start, with the reason. It never falls back to `claude --bg`.
pub async fn launch(domain: &dyn Runtime, launch: Launch) -> Result<serde_json::Value, DomainError> {
    launch_prepared(domain, launch, None).await
}

pub(crate) async fn launch_prepared(domain: &dyn Runtime, launch: Launch, reopening: Option<Reopening>) -> Result<serde_json::Value, DomainError> {
    let Some((backend, runtime)) = domain.sdk() else {
        return Err(DomainError::new("unavailable", NO_HOST));
    };
    let backend = backend.clone();
    let task = launch.task.clone();
    let driver = alondra_core::clock::spawn_blocking(move || {
        if let Some(reopening) = reopening {
            let offered = provider_capabilities(&*runtime, launch.options.provider)?;
            start_bound(runtime, &backend, launch, offered, None, Some(reopening))
        } else {
            start(runtime, &backend, launch)
        }
    })
        .await
        .map_err(|error| DomainError::new("launch_failed", format!("the SDK launch stopped: {error}")))?
        .map_err(|Failed { why, refusal, .. }| match refusal {
            Some(refusal) if refusal.code == alondra_domain_model::capability_capacity_card::CAPABILITY_CAPACITY_CODE => refusal,
            _ => DomainError::new("launch_failed", format!("the task did not start through the Agent SDK: {why}")),
        })?;
    let agent = driver.agent().clone();
    domain.add_sdk_owner(Owner::spawn(driver));
    Ok(serde_json::json!({"agent_id": agent, "short_id": agent.0.chars().take(8).collect::<String>(), "task": task}))
}

/// Takes over the execution of `task` a previous daemon left: it reserves the next owner
/// generation and finds the execution's host. A host that still runs is adopted with the same
/// session, and every dispatch a crash left unresolved is reconciled against the receipt it
/// retained. A host that ended (no process holds its lock, as after the Mac restarts) is replaced:
/// the evidence its journal kept is committed, each unresolved dispatch is resolved from it, and a
/// fresh host is launched that resumes the same native session on the next input. `plugin` is
/// Alondra's node plugin, which that fresh host's Claude loads.
/// A model change takes the host in its turn, like any other takeover of the task: one under way
/// finishes first, and an owner it left carries the change. Whether an owner of this daemon now
/// holds the host: none when the host ended and was not replaced.
pub(crate) fn adopt_for_transition(domain: Arc<dyn Runtime>, backend:&SdkBackend,task:TaskId,plugin:Option<&std::path::Path>)->Result<bool,Failed>{
    let _turn = TakeoverTurn::wait(&*domain, &task);
    if owned_now(&*domain, &task) {
        return Ok(true);
    }
    let Some(driver) = take_host(Arc::clone(&domain),backend,task,plugin,true,false,false)? else { return Ok(false) };
    domain.add_sdk_owner(Owner::spawn(driver));
    Ok(true)
}

pub fn adopt(domain: Arc<dyn Runtime>, backend: &SdkBackend, task: TaskId, plugin: Option<&std::path::Path>) -> Result<Driver, Failed> {
    adopt_of(domain, backend, task, plugin, None)
}

/// `adopt`, only of the execution the node `of` runs, when it is named.
fn adopt_of(domain: Arc<dyn Runtime>, backend: &SdkBackend, task: TaskId, plugin: Option<&std::path::Path>, of: Option<&AgentId>) -> Result<Driver, Failed> {
    let taken = take_host_into(domain, backend, task, plugin, true, true, false, &mut None, of)?;
    let mut driver = taken.ok_or_else(|| Failed::new("the ended host was not replaced".into()))?;
    driver.plugin = plugin.map(std::path::Path::to_path_buf);
    Ok(driver)
}

/// Launches the first host of the task's SDK execution, which a daemon that ended right after
/// admitting it never started (its folder holds no host): the launch it never sent goes now, with
/// a new owner generation.
pub(crate) fn launch_admitted(domain: Arc<dyn Runtime>, backend: &SdkBackend, task: TaskId, plugin: &std::path::Path) -> Result<Driver, Failed> {
    let _in_hand = InHand::new(&domain, &task);
    not_cancelled(&*domain, &task)?;
    crate::account_move::require_started_destination(&*domain,&task).map_err(Failed::new)?;
    let state = domain.state();
    let provider = state.tasks.get(&task).map(|task| task.provider).ok_or_else(|| Failed::new("the task is missing".into()))?;
    let backend = &alondra_engine_ports::agent_host::of(domain.ports()).map_err(anyhow::Error::from).and_then(|hosts| backend.for_provider(provider, domain.home())?.for_start(&*hosts)).map_err(|error| Failed::new(format!("{error:#}")))?;
    let agent = state.tasks.get(&task).and_then(|t| t.agent_id.clone()).ok_or_else(|| Failed::new("the task has no node".into()))?;
    let scope = AuthorityScope::new(state.data_epoch.clone()).map_err(|error| Failed::new(format!("{error:?}")))?;
    let (adoption, _) = domain
        .own(scope.clone(), |owner| {
            let adoption = owner.adopt(&task)?;
            owner.reissue_permit(&task)?;
            Ok(adoption)
        })
        .map_err(failed("reserving the next owner"))?;
    let mut sealed = domain.take_seals(&task, &agent);
    let grant = sealed.owners.pop().ok_or_else(|| Failed::new("the reservation issued no owner grant".into()))?;
    let permit = sealed.permits.pop().ok_or_else(|| Failed::new("the reservation issued no launch permit".into()))?;
    let instance = adoption.stamp.instance().as_str().to_owned();
    let mut options = LaunchOptions::load(&backend.state_root.join(&instance))?;
    options.provider = provider;
    let backend = &on_account_provider(&*domain, backend, provider_of(&*domain, grant.binding())?, &account_of(grant.binding()))?;
    let checked = session_refresh::Conversation { native_environment: backend.native_environment.clone(), directory: adoption.directory.clone() };
    session_recovery::before_launch(&domain, &task, &backend.state_root.join(&instance), &checked, false, &scope, &mut || None)?;
    let mut profile = worker_profile(plugin, &options, &adoption.directory)?;
    with_forgotten_session_handoff(&*domain, &task, grant.binding(), options.model.as_deref(), &adoption.directory, &mut profile);
    let mut configuration = configuration(&*domain, backend, grant.binding(), &adoption.directory, &instance, false, Some(profile))?;
    let capability = domain.bind_agent(&agent.0).map_err(failed("issuing the node's capability"))?;
    let unadmitted = Unadmitted { domain: Some(Arc::clone(&domain)), agent: agent.clone() };
    configuration.native_environment.extend(node_environment(domain.home(), &agent, capability.expose_for_child_environment()));
    let mut worker = Worker::configured(&*domain, grant.binding().clone(), configuration)?;
    let identity=NativeAccountIdentity::load(worker.state_directory())?;
    domain.own(scope.clone(),|owner|owner.require_native_identity(grant.binding(),identity.as_ref().map(|identity| identity as &dyn crate::domain_store::KnownIdentity))).map_err(failed("Alondra cannot resume this session"))?;
    let (adapter_state, _) = domain.own(scope.clone(), |owner| owner.adapter_state(&grant)).map_err(failed("reading the provider state"))?;
    domain.take_seals(&task, &agent);
    not_cancelled(&*domain, &task)?;
    if let Err(error) = worker.install_owner(grant, adapter_state) {
        return Err(match error {
            AdapterError::LaunchRefused(refusal) => session_recovery::launch_refused(&*domain, &task, &backend.state_root.join(&instance), refusal),
            error => adapter("starting the SDK host")(error),
        });
    }
    unadmitted.admitted();
    let mut driver = Driver::new(domain, worker, scope, task.clone(), agent);
    driver.conversation = Some(session_refresh::Conversation { native_environment: backend.native_environment.clone(), directory: adoption.directory.clone() });
    driver.new_session = true;
    driver.log_host("started, as its admission's first host");
    driver.domain.engine().context_launched(&driver.task, StartKind::New);
    if let Err(failed) = driver.dispatch(permit) {
        let (directory, runtime) = (driver.worker.state_directory().to_path_buf(), Arc::clone(&driver.domain));
        drop(driver);
        return Err(end_launched(&*runtime, &directory, failed));
    }
    let read = driver.domain.read();
    driver.awaiting = read.state().lifecycle_of(&task).ok()
        .and_then(|lifecycle| lifecycle.pending_inputs().first().map(|input| (*input).clone()));
    drop(read);
    Ok(driver)
}

/// Whether the host of the task's current SDK execution was ever started: its folder holds the
/// lock every host takes, which stays after it ends, or the folder of a host that ended was set
/// aside for one that did not start.
pub(crate) fn host_started(backend: &SdkBackend, domain: &dyn Runtime, task: &TaskId) -> bool {
    let read = domain.read();
    let instance = read.state().lifecycle_of(task).ok()
        .and_then(|lifecycle| lifecycle.execution().map(|stamp| stamp.instance().as_str().to_owned()));
    let provider = read.state().tasks.get(task).map(|task| task.provider).unwrap_or_default();
    let selected = backend.for_provider(provider, domain.home());
    instance.is_none_or(|instance| selected.as_ref().is_ok_and(|backend| backend.state_root.join(&instance).join("host.lock").exists()
        || crate::ended_hosts::last(&backend.state_root, &instance).is_ok_and(|ended| ended.is_some())))
}

/// Ends the task's host, which no owner of this daemon holds (its owner stopped it, or the daemon
/// that owned it is gone), and commits what became of it: the evidence its journal kept, each
/// dispatch resolved from it, and the host's end, which closes its open requests and their cards.
/// A host that still runs is ended by the lock it holds. No host takes its place and no Claude
/// session is resumed: the task's next execution, if any, is a new one.
pub(crate) fn end_unowned_host(domain: Arc<dyn Runtime>, backend: &SdkBackend, task: TaskId) -> Result<(), Failed> {
    take(domain, backend, task, None, false).map(drop)
}

/// What the closer found when it ended the host of a task no owner of this daemon held.
pub(crate) enum UnownedEnd {
    Ended,
    /// A takeover under way gave the task an owner: its host is that owner's to close.
    TakenOver,
}

/// `end_unowned_host`, once no takeover of the task runs. Ending the host reserves the next owner:
/// at once with a takeover, one fences the other, or the host the takeover started takes the
/// reservation that was to end it.
pub(crate) fn end_unless_taken_over(domain: Arc<dyn Runtime>, backend: &SdkBackend, task: TaskId) -> Result<UnownedEnd, Failed> {
    let _turn = TakeoverTurn::wait(&*domain, &task);
    if owned_now(&*domain, &task) {
        return Ok(UnownedEnd::TakenOver);
    }
    take(Arc::clone(&domain), backend, task.clone(), None, false).map(|_| UnownedEnd::Ended)
}

/// `end_unowned_host`, keeping the ended host's folder locked from the moment its end was read:
/// the proof that nothing of the host writes any more is never released and taken again.
pub(crate) fn end_and_claim_unowned_host(domain: Arc<dyn Runtime>, backend: &SdkBackend, task: TaskId) -> Result<Option<EndedHost>, Failed> {
    let mut claimed = None;
    take_host_into(domain, backend, task, None, false, true, false, &mut claimed, None)?;
    Ok(claimed)
}

fn take(domain: Arc<dyn Runtime>, backend: &SdkBackend, task: TaskId, plugin: Option<&std::path::Path>, relaunch: bool) -> Result<Option<Driver>, Failed> {
    take_host(domain, backend, task, plugin, relaunch, true,false)
}

/// A live host that refuses its adoption (its owner's socket is gone, it runs a release this one
/// cannot carry on with, its bootstrap no longer matches) can never be reached again: with
/// `end_refused`, it is ended by the lock it holds and the execution is taken again, now with a
/// host that ended. A live host of a release this one can carry on with is adopted as it runs.
fn take_host(domain: Arc<dyn Runtime>, backend: &SdkBackend, task: TaskId, plugin: Option<&std::path::Path>, relaunch: bool, end_refused: bool, explicit_account_retry:bool) -> Result<Option<Driver>, Failed> {
    take_host_into(domain, backend, task, plugin, relaunch, end_refused, explicit_account_retry, &mut None, None)
}

/// `take_host`, which without `relaunch` leaves in `claimed` the ended host's folder it claimed, still locked.
#[allow(clippy::too_many_arguments)]
///
/// `of` names the node whose own owner takes the host again: the task's execution is reserved only
/// while the task still runs on that node, never one a later node runs.
fn take_host_into(domain: Arc<dyn Runtime>, backend: &SdkBackend, task: TaskId, plugin: Option<&std::path::Path>, relaunch: bool, end_refused: bool, explicit_account_retry:bool, claimed: &mut Option<EndedHost>, of: Option<&AgentId>) -> Result<Option<Driver>, Failed> {
    let _in_hand = InHand::new(&domain, &task);
    let mut may_end = if end_refused { MayEnd::AnyHost } else { MayEnd::LostHost };
    loop {
        match look_at_host(Arc::clone(&domain), backend, task.clone(), plugin, relaunch, may_end, explicit_account_retry, claimed, of)? {
            Look::Taken(driver) => return Ok(driver.map(|driver| *driver)),
            Look::HostEnded => may_end = MayEnd::NoHost,
        }
    }
}

/// The live hosts a look at an execution may end, so that the next look takes it over from there. A
/// takeover ends one at most: a host found to end again is a takeover that failed, which is counted.
#[derive(Clone, Copy, PartialEq, Eq)]
enum MayEnd {
    AnyHost,
    /// Only one whose own process is lost.
    LostHost,
    NoHost,
}

/// What a look at the host of an execution did.
enum Look {
    /// It took the execution over, or with no host to put in place of the ended one, committed its end.
    Taken(Option<Box<Driver>>),
    /// The live host could not be taken over, and was ended.
    HostEnded,
}

/// One look of `take_host_into` at the host of the task's execution.
#[allow(clippy::too_many_arguments)]
fn look_at_host(domain: Arc<dyn Runtime>, backend: &SdkBackend, task: TaskId, plugin: Option<&std::path::Path>, relaunch: bool, may_end: MayEnd, explicit_account_retry:bool, claimed: &mut Option<EndedHost>, of: Option<&AgentId>) -> Result<Look, Failed> {
    let taken_at = clock::instant();
    if relaunch {
        not_cancelled(&*domain, &task)?;
        crate::account_move::require_started_destination(&*domain,&task).map_err(Failed::new)?;
    }
    let state = domain.state();
    let provider = state.tasks.get(&task).map(|task| task.provider).ok_or_else(|| Failed::new("the task is missing".into()))?;
    let backend = &alondra_engine_ports::agent_host::of(domain.ports()).map_err(anyhow::Error::from).and_then(|hosts| backend.for_provider(provider, domain.home())?.for_start(&*hosts)).map_err(|error| Failed::new(format!("{error:#}")))?;
    let agent = state.tasks.get(&task).and_then(|t| t.agent_id.clone()).ok_or_else(|| Failed::new("the task has no node to adopt".into()))?;
    let scope = AuthorityScope::new(state.data_epoch.clone()).map_err(|error| Failed::new(format!("{error:?}")))?;
    let (adoption, _) = domain
        .own(scope.clone(), |owner| {
            if let Some(node) = of && !runs_on(&owner.state(), &task, node) {
                return Err(DomainError::new("conflict", format!("Task {task} no longer runs on the node {node}")).into());
            }
            let adoption = owner.adopt(&task)?;
            if relaunch {
                owner.reissue_permit(&task)?;
            }
            Ok(adoption)
        })
        .map_err(failed("reserving the next owner"))?;
    domain.owner_reserved();
    let mut reserved = domain.take_seals(&task, &agent);
    domain.permits_reserved();
    let grant = reserved.owners.pop().ok_or_else(|| Failed::new("the reservation issued no owner grant".into()))?;
    let owner_generation = grant.generation();
    // Read before the account's credentials are, so a host is never taken for newer than its key.
    let launched_on = rules_of(&*domain, provider)?.reads_its_key_only_at_start().then(|| crate::domain_store::generation_provider(&domain.state(), &AccountKey::new(provider, account_of(grant.binding()))));
    let stamp = adoption.stamp;
    if crate::ended_hosts::undo_cut_replacement(&backend.state_root.join(stamp.instance().as_str()))
        .map_err(|error| Failed::new(format!("the folder of its ended host did not come back: {error}")))? {
        log!("the replacement of the ended host of {task} was cut before its new host started: it is made again from the ended one");
    }
    let mut options = LaunchOptions::load(&backend.state_root.join(stamp.instance().as_str()))?;
    options.provider = provider;
    if let Some(model) = state.last_model_asked(&task) {
        options.model = Some(model);
    }
    let mut profile = plugin.map(|plugin| worker_profile(plugin, &options, &adoption.directory)).transpose()?;
    if let Some(profile) = profile.as_mut() {
        with_forgotten_session_handoff(&*domain, &task, grant.binding(), options.model.as_deref(), &adoption.directory, profile);
    }
    let on_account = &on_account_provider(&*domain, backend, provider_of(&*domain, grant.binding())?, &account_of(grant.binding()))?;
    let mut configuration = configuration(&*domain, on_account, grant.binding(), &adoption.directory, stamp.instance().as_str(), false, profile)?;
    configuration.earlier_directories = earlier_directories(&*domain, &task, &adoption.directory)?;
    let mut worker = Worker::configured(&*domain, grant.binding().clone(), configuration)?;
    let (adapter_state, _) = domain.own(scope.clone(), |owner| owner.adapter_state(&grant)).map_err(failed("reading the provider state"))?;
    let arrived = domain.take_seals(&task, &agent);
    reserved.permits.extend(arrived.permits);
    reserved.control_permits.extend(arrived.control_permits);
    let commands: Vec<&[u8]> = adoption.receipt_candidates.iter().map(|candidate| candidate.command.as_slice()).collect();
    let retain = |proofs: Vec<alondra_provider_contract::HandoffProof>| -> Result<(), Failed> {
        if proofs.is_empty() { return Ok(()) }
        domain.own(scope.clone(), |owner| {
            for proof in &proofs {
                let candidate = adoption.receipt_candidates.iter().find(|candidate| candidate.command == proof.command())
                    .ok_or(alondra_store::Error::CommandConflict)?;
                owner.record_handoff_proof(&grant, candidate.intent_id, proof)?;
            }
            Ok(())
        }).map(drop).map_err(failed("retaining handoff receipts"))
    };
    retain(worker.archived_handoffs(&grant, &adapter_state, &commands).map_err(adapter("reading archived handoff receipts"))?)?;
    let stopped_by_alondra = worker.state_directory().join(STOPPED_BY_ALONDRA);
    let journal = match worker.find_host(&grant, &adapter_state).map_err(adapter("finding the SDK host"))? {
        Found::Live => None,
        Found::Ended(journal) => Some(journal),
    };
    if journal.is_some() {
        retain(worker.ended_handoffs(&grant, &adapter_state, &commands).map_err(adapter("reading the ended host's handoff receipts"))?)?;
    }
    let mark = std::fs::read(&stopped_by_alondra).ok();
    let by_alondra = mark.is_some();
    if journal.is_none() {
        remove_mark(&stopped_by_alondra);
        remove_mark(&worker.state_directory().join(END_COUNTED));
    }
    let Some(journal) = journal else {
        if !relaunch {
            if may_end != MayEnd::AnyHost {
                return Err(Failed::new("the host still runs".into()));
            }
            log!("the SDK host of {task} still runs with no owner: it is stopped without resuming its native session");
            drop(worker);
            mark_stopped_by_alondra(&backend.state_root.join(stamp.instance().as_str()));
            alondra_engine_ports::agent_host::of(domain.ports()).and_then(|hosts| hosts.end_holders(&backend.state_root.join(stamp.instance().as_str())))
                .map_err(|error| Failed::new(format!("its host did not stop: {error}")))?;
            return Ok(Look::HostEnded);
        }
        let checkpoint=adapter_state.checkpoint().map(|checkpoint|checkpoint.bytes().to_vec());
        if let Err(error) = worker.adopt_owner(grant, adapter_state) {
            if may_end != MayEnd::AnyHost {
                return Err(adapter("adopting the SDK host")(error));
            }
            log!("the live SDK host of {task} refused its adoption ({error:?}): it is stopped and a host that resumes the same native session takes its place");
            drop(worker);
            mark_stopped_by_alondra(&backend.state_root.join(stamp.instance().as_str()));
            alondra_engine_ports::agent_host::of(domain.ports()).and_then(|hosts| hosts.end_holders(&backend.state_root.join(stamp.instance().as_str())))
                .map_err(|error| Failed::new(format!("its host refused to be taken over and did not stop: {error}")))?;
            return Ok(Look::HostEnded);
        }
        if worker.native_lost().map_err(adapter("checking the adopted native process"))? {
            if may_end == MayEnd::NoHost {
                return Err(Failed::new("its host says its native process was lost, as the one Alondra had just ended did".into()));
            }
            log!("the SDK host of {task} says its native process was lost: it is stopped and a host that resumes the same native session takes its place");
            worker.stop().map_err(adapter("stopping the adopted host without its app-server"))?;
            drop(worker);
            return Ok(Look::HostEnded);
        }
        if adopted_without_process(worker.stopper()).map_err(|error| Failed::new(format!("checking the adopted host's process: {error}")))? {
            if may_end == MayEnd::NoHost {
                return Err(Failed::new("its host answers but its process is gone, as that of the one Alondra had just ended was".into()));
            }
            log!("the SDK host of {task} answered its adoption but its process is gone: its end is recorded");
            drop(worker);
            mark_stopped_by_alondra(&backend.state_root.join(stamp.instance().as_str()));
            alondra_engine_ports::agent_host::of(domain.ports()).and_then(|hosts| hosts.end_holders(&backend.state_root.join(stamp.instance().as_str())))
                .map_err(|error| Failed::new(format!("the leftovers of its host did not stop: {error}")))?;
            return Ok(Look::HostEnded);
        }
        if worker.runs_another_release() {
            log!("the live SDK host of {task} runs the release before: it goes on, and once the node rests a host of this release takes its place");
        }
        let mut driver = Driver::new(domain, worker, scope, task.clone(), agent);
        driver.conversation = Some(session_refresh::Conversation { native_environment: on_account.native_environment.clone(), directory: adoption.directory.clone() });
        if let Some(checkpoint)=checkpoint{driver.domain.engine().restore_live_scope(driver.worker.provider(),&driver.task,&driver.agent,&checkpoint);}
        driver.log_host("was adopted");
        driver.receive_permits(reserved.permits);
        driver.controls.extend(reserved.control_permits);
        for command in adoption.commands {
            let handoff = driver.worker.reconcile(&command.command).map_err(adapter("reconciling a dispatch"))?;
            let intent = command.intent_id;
            driver.domain.own(driver.scope.clone(), |owner| owner.resolve(&stamp, intent, owner_generation, receipt(handoff))).map_err(failed("resolving a dispatch"))?;
        }
        for control in adoption.controls {
            let handoff = driver.worker.reconcile(&control.command).map_err(adapter("reconciling a control"))?;
            driver.domain.own(driver.scope.clone(), |owner| owner.resolve_control(&stamp, control.id, owner_generation, receipt(handoff))).map_err(failed("resolving a control"))?;
            if handoff == Handoff::Offered {
                driver.results.extend(driver.worker.rules().answered_by_event(&control.command));
            }
        }
        driver.sealed();
        driver.check_storage()?;
        let read = driver.domain.read();
        driver.awaiting = read.state().lifecycle_of(&task).ok()
            .filter(|lifecycle| !lifecycle.held_by_pause())
            .and_then(|lifecycle| lifecycle.pending_inputs().first().map(|input| (*input).clone()));
        drop(read);
        if driver.awaiting.is_some() && driver.unopened()? {
            driver.opening_deadline = Some(clock::instant() + driver.opening_timeout);
        }
        return Ok(Look::Taken(Some(Box::new(driver))));
    };
    let relaunch = relaunch && !crate::provider_transition::holds_execution(&*domain,&task);
    if relaunch && plugin.is_none() {
        return Err(Failed::new("the host ended and Alondra's node plugin, which its replacement loads, was not found".into()));
    }
    let identity=NativeAccountIdentity::recover(worker.state_directory(),worker.provider())?;
    if let Some(identity)=&identity{identity.keep(worker.state_directory())?;}
    let observed = |event: &alondra_engine_ports::agent_workers::RetainedEvent| OrderedObservation { owner_generation, execution: stamp.clone(), cursor: event.cursor, evidence: event.payload.clone() };
    if let Some(said) = journal.events().iter().filter_map(|event| worker.rules().error_output(&observed(event))).next_back() {
        keep_error_output(worker.state_directory(), &task, &said);
    }
    for event in journal.events() {
        let batch = observed(&event);
        let binding = grant.binding().clone();
        let (normalizer, home) = (worker.normalizer(), domain.home());
        commit_observation(&*domain, &scope, &binding, owner_generation, &batch, normalizer, home,identity.as_ref())
            .map_err(failed(&format!("committing what the ended host observed at cursor {}", batch.cursor)))?;
        domain.forget_sealed_observations(&task);
        domain.engine().feed(worker.provider(), &agent, &batch);
    }
    let retained = |command: &[u8]| -> Result<DispatchReceipt, Failed> {
        Ok(match journal.retained(command).map_err(adapter("reading the ended host's receipt"))? {
            Retained::Offered => DispatchReceipt::Handed,
            Retained::Refused | Retained::Absent => DispatchReceipt::Rejected,
            Retained::AdmittedOnly => DispatchReceipt::Uncertain,
        })
    };
    for command in adoption.commands {
        let receipt = retained(&command.command)?;
        domain.own(scope.clone(), |owner| owner.resolve(&stamp, command.intent_id, owner_generation, receipt)).map_err(failed("resolving a dispatch"))?;
    }
    for control in adoption.controls {
        let receipt = retained(&control.command)?;
        domain.own(scope.clone(), |owner| owner.resolve_control(&stamp, control.id, owner_generation, receipt)).map_err(failed("resolving a control"))?;
    }
    let generation = stamp.generation();
    let retaken = {
        let read = domain.read();
        relaunch && read.state().moving_to(&task).is_none() && read.state().lifecycle_of(&task).is_ok_and(|lifecycle| lifecycle.host_released())
    };
    let questions_outlive = relaunch && !retaken && domain.read().state().moving_to(&task).is_none()
        && worker.rules().decision_response(alondra_provider_contract::DecisionKind::Question) == DecisionResponse::Message;
    let resumed = session_refresh::session_of(&*domain, &task, stamp.conversation().as_str()).ok();
    let directory = std::path::Path::new(&adoption.directory);
    let session_there = !directory.is_dir() || session_recovery::history_found(provider, &on_account.native_environment, resumed.as_deref(), directory, &earlier_directories(&*domain, &task, &adoption.directory)?);
    let end = HostEnd {
        outcome: match mark.as_deref() {
            Some(STOPPED_AS_FAILED) => HostOutcome::StoppedByAlondra,
            Some(_) => HostOutcome::AlondraRestarted,
            None if !session_there && domain.state().ran_a_turn(&task) => HostOutcome::SessionMissing,
            None => HostOutcome::EndedWithoutResult,
        },
        error: std::fs::read_to_string(worker.state_directory().join(LAST_ERRORS)).unwrap_or_default(),
        session: resumed,
        release: RELEASE.to_owned(),
        counted_before: worker.state_directory().join(END_COUNTED).exists(),
    };
    let ended_work = domain.own(scope.clone(), |owner| owner.adapter_state(&grant)).map_err(failed("reading the provider state"))?.0
        .checkpoint().map(|checkpoint| worker.background_left(checkpoint.bytes())).unwrap_or_default();
    domain.own(scope.clone(), |owner| {
        // A claim whose preparation failed has no command the ended host could have received.
        // Keep these claims untouched when adopting a live host, whose requests still matter.
        for id in adoption.unrecorded_controls {
            owner.resolve_control(&stamp, id, owner_generation, DispatchReceipt::Rejected)?;
        }
        for id in adoption.unrecorded_commands {
            owner.resolve(&stamp, id, owner_generation, DispatchReceipt::Rejected)?;
        }
        let envelope = |name: String, command: Command| CommandEnvelope {
            protocol_version: PROTOCOL_VERSION,
            data_epoch: state.data_epoch.clone(),
            command_id: format!("host-ended:{task}:{generation}:{owner_generation}:{name}").as_str().into(),
            expected_revision: 0,
            command,
        };
        if questions_outlive {
            let facts = vec![RuntimeObservation::QuestionsOutliveHost];
            owner.stage_command(&Actor::System, &envelope("questions".into(), Command::RecordRuntimeFacts { task_id: task.clone(), generation, facts }), Attached::None)?;
        }
        let ended = if retaken {
            // The host whose session rested left Alondra's mark; one that failed is the one that
            // resumed it and ended before the task heard from it.
            Command::RecordHostRetaken { task_id: task.clone(), generation, end: Some(end.clone()).filter(|end| end.outcome.is_failure()) }
        } else {
            Command::RecordHostEnded { task_id: task.clone(), generation, resumes: relaunch, ended_work: ended_work.clone(), by_alondra, end: Some(end.clone()) }
        };
        owner.stage_command(&Actor::System, &envelope("ended".into(), ended), Attached::None)?;
        let doubted: Vec<InputId> = owner.lifecycle(&task)?.doubts().into_iter().map(|(_, input)| input.clone()).collect();
        for (input, status) in owner.pending_handoffs(&task)? {
            let (id, text) = (input.id().as_str().to_owned(), input.text().to_owned());
            let command = match status.as_str() {
                "rejected" => Command::ResendUntakenInput { task_id: task.clone(), generation, input: id.clone(), text },
                _ if doubted.contains(input.id()) => continue,
                _ => Command::RecordDoubtfulHandoff { task_id: task.clone(), generation, input: id.clone(), text, resumes: relaunch, by_alondra },
            };
            owner.stage_command(&Actor::System, &envelope(id, command), Attached::None)?;
        }
        Ok(())
    })
    .map_err(failed("recording the end of the host"))?;
    mark_end_counted(worker.state_directory());
    if !relaunch{*claimed=worker.take_ended();return Ok(Look::Taken(None))}
    not_cancelled(&*domain, &task)?;
    if domain.read().state().cannot_start(&task) {
        return Err(Failed::stepped_aside("its hosts failed in a row in its session and in a new one: the orchestrator has its case".into()));
    }
    let (adapter_state, _) = domain.own(scope.clone(), |owner| owner.adapter_state(&grant)).map_err(failed("reading the provider state"))?;
    let rules = worker.rules();
    let refused=adapter_state.checkpoint().and_then(|checkpoint|rules.blocked_policy(checkpoint.bytes()))
        .or_else(||journal.events().iter().find_map(|event|rules.account_refusal(&OrderedObservation{owner_generation,execution:stamp.clone(),cursor:event.cursor,evidence:event.payload.clone()})).map(str::to_owned));
    if !explicit_account_retry && let Some(reason)=refused{return Err(Failed::new(reason))}
    let base = adapter_state.checkpoint().map(|checkpoint| checkpoint.cursor()).unwrap_or(0);
    let conversation = session_refresh::Conversation { native_environment: on_account.native_environment.clone(), directory: adoption.directory.clone() };
    let resumable = domain.read().state().lifecycle_of(&task).ok()
        .is_some_and(|lifecycle| lifecycle.resource() == Some(alondra_domain::ResourceEvidence::Available))
        || session_recovery::kept_by_claude(&*domain, &task, &conversation)?;
    let resume = match session_recovery::before_launch(&domain, &task, &backend.state_root.join(stamp.instance().as_str()), &conversation, resumable, &scope, &mut || worker.take_ended())? {
        session_recovery::Launch::Resumes => resumable,
        session_recovery::Launch::StartsAnew => false,
    };
    let capability = domain.bind_agent(&agent.0).map_err(failed("issuing the node's capability"))?;
    let unadmitted = Unadmitted { domain: Some(Arc::clone(&domain)), agent: agent.clone() };
    let environment = node_environment(domain.home(), &agent, capability.expose_for_child_environment());
    domain.own(scope.clone(),|owner|owner.require_native_identity(grant.binding(),identity.as_ref().map(|identity| identity as &dyn crate::domain_store::KnownIdentity))).map_err(failed("Alondra cannot resume this session"))?;
    not_cancelled(&*domain, &task)?;
    if !resume && let Some(context) = crate::provider_transition::execution_handover(&*domain, &task, generation).map_err(|error| Failed::new(error.message))? {
        worker.hand_over(context);
    }
    if let Err(error) = worker.relaunch(grant, adapter_state, base, resume, retaken, environment) {
        return Err(match error {
            AdapterError::LaunchRefused(refusal) => {
                // The ended host's folder was retired before the launch: the new session the
                // refusal asks for reads the launch's options from the folder it leaves.
                if let Err(failed) = options.save(worker.state_directory()) {
                    log!("the launch options of {task} were not kept for its new session: {failed}");
                }
                session_recovery::launch_refused(&*domain, &task, &backend.state_root.join(stamp.instance().as_str()), refusal)
            }
            error => Failed::new(format!("its new host could not start ({error})")),
        });
    }
    domain.engine().context_launched(&task, if resume { StartKind::Resumed } else { StartKind::New });
    if retaken && adoption.receipt_candidates.is_empty() && let Some(archive) = worker.retired_host() && let Err(error) = std::fs::remove_dir_all(&archive) {
        log!("could not remove the folder of the released host of {task} ({}): {error}", archive.display());
    }
    // Continued hosts open the native session lazily, on the first input after these files are synced.
    if let Err(failed)=options.save(worker.state_directory()).and_then(|()|identity.as_ref().map_or(Ok(()),|identity|identity.retain(worker.state_directory()))).and_then(|()|launched_on.map_or(Ok(()),|generation|NativeAccountIdentity::record_launch(worker.state_directory(),generation))){
        let directory=worker.state_directory().to_path_buf();
        drop(worker);
        return Err(end_launched(&*domain, &directory,failed));
    }
    unadmitted.admitted();
    let mut driver = Driver::new(domain, worker, scope, task, agent);
    driver.conversation = Some(session_refresh::Conversation { native_environment: on_account.native_environment.clone(), directory: adoption.directory.clone() });
    driver.new_session = !resume;
    driver.replacement = true;
    driver.resuming_since = retaken.then_some(taken_at);
    driver.resumes_released = retaken;
    driver.log_host(if resume { "started anew; its agent resumes the same session on its next input" } else { "started anew; its agent starts the session on its next input" });
    driver.sealed();
    Ok(Look::Taken(Some(Box::new(driver))))
}

/// At startup, takes over every task that was running through the SDK and is not terminal: a live
/// host is adopted with the same session, and one that ended or refuses its adoption is replaced by
/// a host that resumes it.
pub fn adopt_all(domain: &Arc<dyn Runtime>, backend: &SdkBackend) {
    end_hosts_of_ended_tasks(&**domain, backend);
    record_host(&**domain, Command::RecoverStoppedTasks { release: RELEASE.to_owned() });
    let taken = take_all(domain, backend);
    let alive = taken.iter().filter_map(|(task, taken)| taken.as_ref().ok()?.incarnation.map(|incarnation| (task.clone(), incarnation))).collect();
    let held = domain.state().tasks.values().filter(|task| task.slot.host().is_some() && host_still_runs(&**domain, backend, &task.id)).map(|task| task.id.clone()).collect();
    record_host(&**domain, Command::ReconcileHosts { alive, unknown: held });
    for (task, taken) in taken {
        match taken {
            Ok(driver) => {
                domain.add_sdk_owner(Owner::spawn(driver));
                domain.sdk_owners().host_losses_told.lock_or_recover("the tasks told of a lost host").remove(&task);
                close_host_lost_card(&**domain, &task);
                log!("the SDK execution of {task} was taken over: the same native session goes on");
            }
            Err(failed) => not_taken(&**domain, &task, failed),
        }
    }
}

/// Whether a process still holds the lock of the host of `task`'s current execution.
fn host_still_runs(domain: &dyn Runtime, backend: &SdkBackend, task: &TaskId) -> bool {
    let Some(directory) = host_directory(domain, backend, task) else { return false };
    match alondra_engine_ports::agent_host::of(domain.ports()).and_then(|hosts| hosts.claim(&directory)) {
        Ok(alondra_engine_ports::agent_host::Retained::Held) => true,
        Ok(_) => false,
        Err(error) => {
            log!("whether the host of {task} still runs could not be read: {error}");
            true
        }
    }
}

/// The folder of the host of `task`'s current execution.
fn host_directory(domain: &dyn Runtime, backend: &SdkBackend, task: &TaskId) -> Option<PathBuf> {
    let state = domain.state();
    let instance = state.lifecycle_of(task).ok()?.execution()?.instance().as_str().to_owned();
    let provider = state.tasks.get(task).map(|task| task.provider).unwrap_or_default();
    Some(backend.for_provider(provider, domain.home()).ok()?.state_root.join(instance))
}

/// A node's host that still runs in a folder no task that goes on claims (its task ended, or
/// moved to another node) has no owner, and no daemon would ever take it over: it is ended by the
/// lock it holds.
fn end_hosts_of_ended_tasks(domain: &dyn Runtime, backend: &SdkBackend) {
    let state = domain.state();
    let Ok(hosts) = alondra_engine_ports::agent_host::of(domain.ports()) else { return };
    let claimed: BTreeSet<&str> = state.tasks.iter()
        .filter(|(id, _)| !state.lifecycle_of(id).is_ok_and(|lifecycle| matches!(lifecycle.phase(), alondra_domain::TaskPhase::Completed | alondra_domain::TaskPhase::Cancelled)))
        .filter_map(|(_, task)| task.agent_id.as_ref().map(|agent| agent.0.as_str()))
        .collect();
    let roots: BTreeSet<PathBuf> = Provider::ALL.into_iter()
        .filter_map(|provider| backend.for_provider(provider, domain.home()).ok().map(|selected| selected.state_root.clone()))
        .collect();
    for root in roots {
        let Ok(entries) = std::fs::read_dir(&root) else { continue };
        for entry in entries.filter_map(Result::ok) {
            let name = entry.file_name();
            let Some(node) = name.to_str().filter(|name| name.starts_with("sdk-") && !name.contains('.')) else { continue };
            if claimed.contains(node) || domain.owns_sdk_host(&AgentId(node.to_owned())) { continue }
            let directory = entry.path();
            if !matches!(hosts.claim(&directory), Ok(alondra_engine_ports::agent_host::Retained::Held)) { continue }
            mark_stopped_by_alondra(&directory);
            match hosts.end_holders(&directory) {
                Ok(ended) => {
                    log!("the SDK host of {node}, a node no task goes on with, still ran with no owner: it was stopped");
                    drop(ended);
                    crate::host_folders::host_ended(domain, &directory, &|agent| domain.owns_sdk_host(agent));
                }
                Err(error) => log!("the SDK host of {node}, a node no task goes on with, still runs with no owner and did not stop: {error}"),
            }
        }
    }
}

/// The release of Alondra that runs the hosts.
const RELEASE: &str = env!("CARGO_PKG_VERSION");

/// An execution whose takeover found the disk full waits for space: nothing about the task
/// failed. Any other failure is lost, with its card.
fn not_taken(domain: &dyn Runtime, task: &TaskId, failed: Failed) {
    if not_taken_yet(domain, task, failed) {
        retake_if_unowned(domain, task);
    }
}

/// As `not_taken`, for the takeover that failed itself: whether it tries again.
fn not_taken_yet(domain: &dyn Runtime, task: &TaskId, failed: Failed) -> bool {
    if failed.stepped_aside {
        log!("{task} gets no host from this takeover: {failed}");
        return false;
    }
    if !failed.no_space {
        return record_lost(domain, task, &failed.why, false, None, failed.cause);
    }
    log!("the SDK execution of {task} waits for disk space to be taken over: {failed}");
    domain.sdk_owners().waiting_for_space.lock_or_recover("the tasks waiting for space").insert(task.clone());
    false
}

fn retake_if_unowned(domain: &dyn Runtime, task: &TaskId) {
    if unowned(domain, &domain.state(), task) {
        retake(domain, task.clone());
    }
}

/// The machine watch measured space on the disk: each execution whose takeover found it full is
/// taken over again, unless it ended or another owner took it meanwhile.
pub fn retake_waiting_for_space(domain: &dyn Runtime) {
    let waiting = std::mem::take(&mut *domain.sdk_owners().waiting_for_space.lock_or_recover("the tasks waiting for space"));
    if waiting.is_empty() {
        return;
    }
    let state = domain.state();
    for task in waiting.into_iter().filter(|task| unowned(domain, &state, task)) {
        log!("there is disk space again: the SDK execution of {task} is taken over");
        retake(domain, task);
    }
}

/// A host runs the task again, so the card of the outage that held it is answered as the user's
/// «Try again» would: the task goes on with its pending input instead of waiting for a click.
fn close_host_lost_card(domain: &dyn Runtime, task: &TaskId) {
    let state = domain.state();
    let open = state.interactions.values().find(|card| {
        !card.withdrawn && retakes(card)
            && matches!(&card.payload, InteractionPayload::Question { answer: None, .. })
            && card.scope == (Scope::Task { task_id: task.clone() })
    });
    let Some(card) = open else { return };
    let envelope = CommandEnvelope {
        protocol_version: PROTOCOL_VERSION,
        data_epoch: state.data_epoch.clone(),
        command_id: format!("host-found-{task}-{}", alondra_foundation::random_hex(8)).into(),
        expected_revision: 0,
        command: Command::AnswerQuestion { interaction_id: card.id.clone(), option_id: RETAKE.into(), inputs: BTreeMap::new(), attachments: vec![] },
    };
    if let Err(error) = domain.execute_as_system(envelope) {
        log!("the host-lost card of {task} stays open: {}", store_text(&error));
    }
}

/// The task's execution could not be taken over and no host runs it: a start that failed. It is
/// tried again at once, in a new session after `HOST_FAILURES_IN_A_ROW` failures, until the task
/// cannot start and the orchestrator has its case; the user gets no card. A task the gate holds
/// paused is left as it is: its resume takes it over (`take_if_unowned`).
pub fn lost(domain: &dyn Runtime, task: &TaskId, why: &str) {
    lost_on(domain, task, why, false)
}

/// As `lost`; `signed_out` says the provider refused the account for want of a sign-in or a key,
/// which the user fixes: its card asks for it. The user hears of an outage once: until a takeover
/// works, another failure leaves its card without a push.
pub fn lost_on(domain: &dyn Runtime, task: &TaskId, why: &str, signed_out: bool) {
    give_up(domain, task, why, signed_out, None, None)
}

/// A new session asked for because the task's session cannot open was cancelled before any host
/// started in it: the task has no host and nothing is left to try, so the orchestrator has its case.
pub(crate) fn new_session_cancelled(domain: &dyn Runtime, task: &TaskId, cause: &str) {
    give_up(domain, task, cause, false, None, Some(HostLostCause::NewSessionCancelled))
}

/// `lost_on`, as the owner of the node `of` says it when it is named: once the task runs on another
/// node, or on none, that owner's failure is not the task's, and nothing of it is touched.
fn give_up(domain: &dyn Runtime, task: &TaskId, why: &str, signed_out: bool, of: Option<&AgentId>, cause: Option<HostLostCause>) {
    if record_lost(domain, task, why, signed_out, of, cause) {
        retake_if_unowned(domain, task);
    }
}

/// Records that no host took `task` over, and says whether another one is tried at once: the
/// failure counted, and the task can still start.
fn record_lost(domain: &dyn Runtime, task: &TaskId, why: &str, signed_out: bool, of: Option<&AgentId>, cause: Option<HostLostCause>) -> bool {
    if let Some(node) = of && !runs_on(&domain.state(), task, node) {
        log!("the node {node} was not taken over, and {task} no longer runs on it: {why}");
        return false;
    }
    log!("the SDK execution of {task} was not taken over: {why}");
    end_dead_host_claims(domain, task, of);
    let state = domain.state();
    if let Some(agent) = of.or_else(|| state.tasks.get(task).and_then(|task| task.agent_id.as_ref()))
        && !domain.owns_sdk_host(agent) {
        host_ended(domain, agent);
    }
    if node_paused(&state, task) {
        log!("{task} is paused: a host that resumes its session takes it over when the pause ends");
        return false;
    }
    if matches!(cause, Some(HostLostCause::LaunchRefusedAnew { .. })) {
        give_up_new_session(domain, task, why);
    }
    let failures_of = |state: &DomainState, task: &TaskId| state.tasks.get(task).map_or(0, |task| task.host_failures.in_row);
    let failed_before = failures_of(&state, task);
    let quiet = !domain.sdk_owners().host_losses_told.lock_or_recover("the tasks told of a lost host").insert(task.clone());
    let envelope = CommandEnvelope {
        protocol_version: PROTOCOL_VERSION,
        data_epoch: state.data_epoch.clone(),
        command_id: format!("host-lost-{task}-{}", alondra_foundation::random_hex(8)).into(),
        expected_revision: 0,
        command: Command::RecordHostLost { task_id: task.clone(), reason: why.to_owned(), quiet, signed_out, node: of.cloned(), cause, release: RELEASE.to_owned() },
    };
    if let Err(error) = domain.execute_as_system(envelope) {
        if !quiet {
            domain.sdk_owners().host_losses_told.lock_or_recover("the tasks told of a lost host").remove(task);
        }
        log!("could not record that {task} was not taken over: {}", store_text(&error));
        return false;
    }
    let state = domain.state();
    let failures = failures_of(&state, task);
    let counted = failures > failed_before;
    if counted {
        log!("no host took {task} over, failure {failures} in a row: {why}");
    }
    if counted && let Some((backend, _)) = domain.sdk() && host_started(backend, domain, task)
        && let Some(directory) = host_directory(domain, backend, task) {
        mark_end_counted(&directory);
    }
    if state.cannot_start(task) {
        give_up_new_session(domain, task, why);
        return false;
    }
    counted && takeable(&state, task) && !state.lifecycle_of(task).is_ok_and(|lifecycle| lifecycle.held_by_pause())
}

/// The hosts of a new session of `task` failed too: the change that started it ends, so nothing
/// but the case of the task holds its execution.
fn give_up_new_session(domain: &dyn Runtime, task: &TaskId, why: &str) {
    if let Err(error) = crate::provider_transition::abort(domain, task, why, false, false) {
        log!("the new session of {task}, in which its hosts failed, could not be given up: {}", error.message);
    }
}

/// Whether the task's current execution still has something claimed for a host that never
/// answered for it.
pub(crate) fn claims_left(domain: &dyn Runtime, task: &TaskId) -> Result<bool, Failed> {
    let state = domain.state();
    let scope = AuthorityScope::new(state.data_epoch.clone()).map_err(|error| Failed::new(format!("{error:?}")))?;
    domain.own(scope, |owner| owner.claims_left(task)).map(|(left, _)| left).map_err(failed("reading the task's claims"))
}

/// A host given up as lost answers for nothing it claimed: its end is committed from its journal,
/// so what it never got goes back to the queue and what it may have got is resent or asked about,
/// and no claim is left holding the task's next execution.
fn end_dead_host_claims(domain: &dyn Runtime, task: &TaskId, of: Option<&AgentId>) {
    let Some((backend, runtime)) = domain.sdk() else { return };
    match claims_left(domain, task) {
        Ok(true) => {}
        Ok(false) => return,
        Err(failed) => return log!("could not read what the lost host of {task} claimed: {failed}"),
    }
    if !host_started(backend, domain, task) {
        return;
    }
    let backend = backend.clone();
    match take_host_into(runtime, &backend, task.clone(), None, false, true, false, &mut None, of).map(drop) {
        Ok(()) => log!("the lost host of {task} ended: what it claimed was settled from its journal"),
        Err(failed) => log!("the lost host of {task} left claims that could not be settled: {failed}"),
    }
}

fn runs_on(state: &DomainState, task: &TaskId, node: &AgentId) -> bool {
    state.tasks.get(task).is_some_and(|task| task.agent_id.as_ref() == Some(node))
}

fn node_paused(state: &DomainState, task: &TaskId) -> bool {
    state.lifecycle_of(task).ok().is_some_and(|lifecycle| lifecycle.cards().into_iter()
        .any(|(card, reason)| reason == alondra_domain::WaitReason::Pause && state.node_pause_card(card)))
}

/// The gate ended the pause of a task whose execution no owner of this daemon holds, as one whose
/// host was lost while it was paused: a host that resumes the same session takes it over and is
/// handed what the task goes on with.
pub fn take_if_unowned(domain: &dyn Runtime, task: &TaskId) -> Claim {
    if owned_now(domain, task) {
        return Claim::Taken(Carrier::Owner);
    }
    if being_retaken(domain, task) {
        return Claim::Taken(Carrier::Takeover);
    }
    if let Some(hold) = execution_hold(domain, task) {
        return Claim::Held(hold);
    }
    if execution_in_hand(domain, task) || crate::provider_transition::holds_execution(domain, task) {
        return Claim::Taken(Carrier::Takeover);
    }
    if !to_take(domain, &domain.state(), task) {
        return Claim::Held(ExecutionHold::NothingToTake);
    }
    if crate::provider_transition::resume_elsewhere(domain, task) {
        return Claim::Held(ExecutionHold::AccountChange);
    }
    log!("{task} was resumed with no SDK host of its own: one that resumes its session takes it over");
    retake(domain, task.clone());
    if being_retaken(domain, task) || owned_now(domain, task) {
        Claim::Taken(Carrier::Takeover)
    } else {
        Claim::Held(ExecutionHold::NothingToTake)
    }
}

/// What keeps a host from starting for `task`, which no owner runs. A change of role that waits for
/// the gate's word holds nothing back: it carries that turn itself.
// implements: turn-permit
pub(crate) fn execution_hold(domain: &dyn Runtime, task: &TaskId) -> Option<ExecutionHold> {
    if owned_now(domain, task) || being_retaken(domain, task) {
        return None;
    }
    let owners = domain.sdk_owners();
    if owners.worktree_moving.lock_or_recover("the tasks whose worktree moves").contains(task) {
        return Some(ExecutionHold::WorktreeMove);
    }
    // Whoever has the execution in hand carries its turn, and may be the one asking for it.
    if owners.in_hand.lock_or_recover("the executions in hand").contains_key(task) {
        return None;
    }
    if crate::account_move::holds_execution(domain, task) {
        return Some(ExecutionHold::AccountChange);
    }
    if crate::provider_transition::holds_execution(domain, task) && !crate::provider_transition::waits_for_the_gate(domain, task) {
        return Some(ExecutionHold::SessionChange);
    }
    if domain.state().lifecycle_of(task).is_ok_and(|lifecycle| lifecycle.host_released() && lifecycle.held_by_pause()) {
        return Some(ExecutionHold::Card);
    }
    if owners.waiting_for_space.lock_or_recover("the tasks waiting for space").contains(task) {
        return Some(ExecutionHold::DiskSpace);
    }
    if domain.sdk().is_none() && backend::still_starting(domain) {
        return Some(ExecutionHold::DaemonStart);
    }
    None
}

/// Records in the task's slot that one of its hosts started or ended.
fn record_host(domain: &dyn Runtime, command: Command) {
    if let Err(error) = record(domain, command) {
        log!("could not record a host in its task's slot: {}", store_text(&error));
    }
}

fn record(domain: &dyn Runtime, command: Command) -> Result<(), StoreError> {
    let state = domain.state();
    let envelope = CommandEnvelope {
        protocol_version: PROTOCOL_VERSION,
        data_epoch: state.data_epoch.clone(),
        command_id: format!("host-slot-{}", alondra_foundation::random_hex(8)).into(),
        expected_revision: 0,
        command,
    };
    drop(state);
    domain.execute_as_system(envelope).map(drop)
}

/// The owner of `task` ended, as `cause` says, and nobody holds its execution: a panic of its
/// thread, or a stop that recorded nothing of what became of the task. When the task still reads
/// as working, the lifecycle records it, and a new owner takes the execution over at once,
/// adopting the host that still runs or replacing it: no task reads as running with no node, and
/// nothing waits for a clock to notice. A task whose host was released is not taken over here: what
/// it was told waits for a slot, and the gate's look takes its session over (`still_working_unowned`).
pub(crate) fn owner_ended(domain: &dyn Runtime, task: &TaskId, cause: OwnerEndCause) {
    if crate::provider_transition::holds_execution(domain, task) || !still_working_unowned(domain, task) {
        return;
    }
    let state = domain.state();
    let Some(generation) = state.lifecycle_of(task).ok().and_then(|lifecycle| lifecycle.execution().map(|stamp| stamp.generation())) else { return };
    log!("the SDK owner of {task} ended ({cause:?}) while the task works, and nobody holds its execution: a new owner takes it over");
    let envelope = CommandEnvelope {
        protocol_version: PROTOCOL_VERSION,
        data_epoch: state.data_epoch.clone(),
        command_id: format!("owner-ended-{task}-{}", alondra_foundation::random_hex(8)).into(),
        expected_revision: 0,
        command: Command::RecordOwnerEnded { task_id: task.clone(), generation, cause },
    };
    if let Err(error) = domain.execute_as_system(envelope) {
        log!("could not record that the SDK owner of {task} ended: {}", store_text(&error));
    }
    if reads_as_working(&domain.state()).contains(task) {
        retake(domain, task.clone());
    }
}

/// Every host this daemon owns whose node Alondra already recorded as closed or gone is closed:
/// a closed task never keeps a host, whatever started it after its close. A node the user kept is
/// theirs and stays.
pub fn close_hosts_of_ended_nodes(domain: &dyn Runtime, state: &DomainState) {
    for (task, agent) in ended_nodes_with_hosts(domain, state) {
        let Some((_, runtime)) = domain.sdk() else { return };
        let mut retakes = domain.sdk_owners().retakes.lock_or_recover("the retakes");
        retakes.retain(|(_, retake)| !retake.is_finished());
        if retakes.iter().any(|(taking, _)| *taking == task) {
            continue;
        }
        log!("the node {agent} ended with its task, but its SDK host still runs: it is closed");
        retakes.push((task.clone(), Retake::spawn(runtime, task, move |runtime| {
            if let Err(failed) = runtime.close_sdk_host(&agent) {
                log!("the SDK host of the ended node {agent} did not close: {failed}");
            }
        })));
    }
}

/// The nodes whose host this daemon still owns although Alondra recorded them closed or gone.
fn ended_nodes_with_hosts(domain: &dyn Runtime, state: &DomainState) -> Vec<(TaskId, AgentId)> {
    ended_node_tasks(state).into_iter()
        .filter_map(|task| state.tasks[&task].agent_id.clone().map(|agent| (task, agent)))
        .filter(|(_, agent)| domain.owns_sdk_host(agent))
        .collect()
}

/// The tasks whose node Alondra recorded as closed or gone: no host of theirs may still run.
pub(crate) fn ended_node_tasks(state: &DomainState) -> Vec<TaskId> {
    state.tasks.values()
        .filter(|task| matches!(task.wrap_up.node, Some(NodeEnd::Closed | NodeEnd::Gone)))
        .map(|task| task.id.clone())
        .collect()
}

/// The open tasks that read as working, starting or woken, but for one a pause holds on the user,
/// or after a takeover: those a host of their own must run.
pub(crate) fn reads_as_working(state: &DomainState) -> Vec<TaskId> {
    state.tasks.values().filter(|task| !task.over() && !state.node_closing(task))
        .filter(|task| state.lifecycle_of(&task.id).is_ok_and(|lifecycle| matches!(lifecycle.activity(),
            ActivityView::Working | ActivityView::OwnWork | ActivityView::Starting | ActivityView::Continuation)
            && !lifecycle.cards().into_iter().any(|(card, reason)| reason == alondra_domain::WaitReason::Pause
                && (lifecycle.card_owner(card) == Some(alondra_domain::Owner::User) || lifecycle.takeover() != alondra_domain::Takeover::None))))
        .map(|task| task.id.clone()).collect()
}

/// Whether `task` reads as working with its execution in no owner's hand, judged now. The hand is
/// read first: an owner lets go only after it recorded what became of the task, such as the card
/// that holds it for the user, so a task let go of already reads as held. One whose owner released
/// its host is not: the owner's thread ends after that release is recorded, and what the task was
/// told meanwhile reads as starting, but it waits for a slot of the gate, which takes the session
/// over when it gives one.
fn still_working_unowned(domain: &dyn Runtime, task: &TaskId) -> bool {
    if domain.sdk_owners().in_hand.lock_or_recover("the executions in hand").contains_key(task) {
        return false;
    }
    let state = domain.state();
    reads_as_working(&state).contains(task) && !state.lifecycle_of(task).is_ok_and(|lifecycle| lifecycle.host_released())
}

/// Whether an adopted host's process is gone. A host whose process this daemon could not learn is
/// taken as running.
fn adopted_without_process(host: Option<HostStop>) -> std::io::Result<bool> {
    if ADOPTED_PROCESS_GONE.with(|gone| gone.replace(false)) {
        return Ok(true);
    }
    host.map_or(Ok(false), |host| host.gone())
}
thread_local! {
    /// The next host this thread adopts reads as having no process, as a host whose process died
    /// while its endpoint still answered.
    pub static ADOPTED_PROCESS_GONE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// A control reached a task whose host closed while its node rested: only a host can answer it.
pub(crate) fn wake_released(domain: &dyn Runtime, task: &TaskId) {
    let state = domain.state();
    let released = state.lifecycle_of(task).is_ok_and(|lifecycle| lifecycle.host_released());
    if released && unowned(domain, &state, task) {
        log!("a control reached {task}, whose host closed while it rested: one that resumes its session takes it over");
        retake(domain, task.clone());
    }
}

/// The user chose «Try again» on the card of a task whose execution was lost: it is taken over
/// again, on a thread of its own, as at the daemon's start; another failure puts a new card.
pub fn retake(domain:&dyn Runtime,task:TaskId){retake_with_policy(domain,task,Retaking::Told)}
pub(crate) fn retake_manually(domain:&dyn Runtime,task:TaskId){retake_with_policy(domain,task,Retaking::Manually)}

/// Why a takeover runs. One a look at the tasks asked for decided on the state it read, which may
/// predate what the task's owner recorded before it let go of the execution.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Retaking {
    Told,
    Manually,
}

fn retake_with_policy(domain: &dyn Runtime, task: TaskId, retaking: Retaking) {
    if crate::provider_transition::holds_execution(domain,&task){return}
    if domain.state().tasks.get(&task).is_none_or(|held| held.cancelled() || held.state.terminal()) {
        return log!("{task} ended, so it has no host to take over");
    }

    let Some((backend, runtime)) = domain.sdk() else {
        if !backend::still_starting(domain) {
            return lost(domain, &task, NO_HOST);
        }
        if retaking == Retaking::Manually {
            domain.sdk_owners().manual_before_start.lock_or_recover("the tasks to try again at the start").insert(task.clone());
        }
        return log!("{task} waits for this start of Alondra to take its hosts over");
    };
    let backend = backend.clone();
    let mut retakes = domain.sdk_owners().retakes.lock_or_recover("the retakes");
    if domain.sdk_owners().stopping_owners.load(Ordering::SeqCst) {
        return log!("{task} is not taken over: every SDK host of this daemon is stopping");
    }
    retakes.retain(|(_, retake)| !retake.is_finished());
    if retakes.iter().any(|(taking, _)| *taking == task) {
        return;
    }
    let refusal = crate::domain_store::carried_refusal();
    retakes.push((task.clone(), Retake::spawn(runtime, task.clone(), move |runtime| {
        refusal();
        while take_again(runtime, &backend, &task, retaking) {}
    })));
}

/// `adopt`, which tries again an account the ended host was refused when the user asked for it.
fn adopt_retaking(domain: Arc<dyn Runtime>, backend: &SdkBackend, task: TaskId, plugin: Option<&std::path::Path>, retaking: Retaking) -> Result<Driver, Failed> {
    match retaking {
        Retaking::Told => adopt(domain, backend, task, plugin),
        Retaking::Manually => take_host(domain, backend, task, plugin, true, true, true)?.ok_or_else(|| Failed::new("The ended host was not replaced".into())),
    }
}

/// Takes the execution of `task` over with a new host, and records it. A takeover whose host never
/// answered the last one changes nothing: the domain refuses it, the last takeover is recorded as
/// unanswered, and a fresh host takes the same input the execution waits for, any host still
/// running ended first. Whether another host is tried after this one.
fn take_again(runtime: &Arc<dyn Runtime>, backend: &SdkBackend, task: &TaskId, retaking: Retaking) -> bool {
    let _turn = TakeoverTurn::wait(&**runtime, task);
    if owned_now(&**runtime, task) || !takeable(&runtime.state(), task) {
        return false;
    }
    let record = |fact: RuntimeObservation| -> Result<(), StoreError> {
        let state = runtime.state();
        let generation = state.lifecycle_of(task).map_err(StoreError::Domain)?.execution().map(|stamp| stamp.generation())
            .ok_or_else(|| StoreError::Domain(DomainError::new("conflict", format!("Task {task} has no execution to take over"))))?;
        runtime.execute_as_system(CommandEnvelope {
            protocol_version: PROTOCOL_VERSION,
            data_epoch: state.data_epoch.clone(),
            command_id: format!("takeover-{task}-{}", alondra_foundation::random_hex(8)).into(),
            expected_revision: 0,
            command: Command::RecordRuntimeFacts { task_id: task.clone(), generation, facts: vec![fact] },
        }).map(drop)
    };
    let earlier = runtime.state().lifecycle_of(task).ok().map(|lifecycle| lifecycle.takeover());
    let fresh = match record(RuntimeObservation::TakenOver) {
        Ok(()) => earlier == Some(alondra_domain::Takeover::Unanswered),
        Err(StoreError::Domain(error)) if error.code == REPEATED_TAKEOVER => {
            log!("the host that last took {task} over showed nothing: a fresh host takes what it waits for");
            if let Err(error) = record(RuntimeObservation::TakeoverUnanswered).and_then(|()| record(RuntimeObservation::TakenOver)) {
                log!("could not record the unanswered takeover of {task}: {}", store_text(&error));
            }
            true
        }
        Err(StoreError::Domain(error)) if error.code == CLOSING => {
            log!("{task} is closing, so no host takes it over: {}", error.message);
            return false;
        }
        Err(error) => {
            log!("the takeover of {task} was not recorded: {}", store_text(&error));
            false
        }
    };
    if fresh && host_started(backend, &**runtime, task) {
        if let Some(directory) = host_directory(&**runtime, backend, task) {
            mark_stopped_as_failed(&directory);
            if let Err(error) = alondra_engine_ports::agent_host::of(runtime.ports()).and_then(|hosts| hosts.end_holders(&directory)) {
                return not_taken_yet(&**runtime, task, Failed::new(format!("its host, which never took what it was handed, did not stop: {error}")));
            }
        }
    }
    let plugin = runtime.ports().plugins().node(runtime.home());
    let taken = if host_started(backend, &**runtime, task) {
        adopt_retaking(Arc::clone(runtime), backend, task.clone(), plugin.as_deref(), retaking)
    } else {
        plugin.as_deref().ok_or_else(|| Failed::new("Alondra's node plugin, which its host loads, was not found".into()))
            .and_then(|plugin| launch_admitted(Arc::clone(runtime), backend, task.clone(), plugin))
    };
    match taken {
        Ok(driver) => {
            runtime.add_sdk_owner(Owner::spawn(driver));
            runtime.sdk_owners().host_losses_told.lock_or_recover("the tasks told of a lost host").remove(task);
            close_host_lost_card(&**runtime, task);
            log!("the SDK execution of {task} was taken over again: the same native session goes on");
            false
        }
        Err(failed) => not_taken_yet(&**runtime, task, failed),
    }
}

/// Stops, on a thread of its own, the host of the paused node `agent` and every process under it,
/// and puts in its place a host whose Claude opens only on its next input, which the pause holds:
/// with no Claude running nothing wakes a turn, and the end of the host settles what the task's
/// lifecycle waited for. A task an owner of this daemon does not hold has nothing to stop.
pub fn halt(domain: &dyn Runtime, task: TaskId, agent: AgentId) {
    if !domain.owns_sdk_host(&agent) || crate::provider_transition::holds_execution(domain, &task) || crate::account_move::holds_execution(domain, &task) {
        return;
    }
    let Some((backend, runtime)) = domain.sdk() else { return };
    let backend = backend.clone();
    let mut retakes = domain.sdk_owners().retakes.lock_or_recover("the retakes");
    retakes.retain(|(_, retake)| !retake.is_finished());
    if retakes.iter().any(|(taking, _)| *taking == task) {
        return;
    }
    retakes.push((task.clone(), Retake::spawn(runtime, task.clone(), move |runtime| {
        match runtime.halt_sdk_host(&agent) {
            None => return,
            Some(Ok(())) => log!("the SDK host of {task} and every process under it stopped for its pause"),
            Some(Err(failed)) => log!("the SDK host of {task} did not stop cleanly for its pause: {failed}"),
        }
        while take_again(runtime, &backend, &task, Retaking::Told) {}
        release_while_paused(&**runtime, &task, &agent);
    })));
}

/// The worktree of a node its pause stopped goes while it holds no work of its own: no agent runs in
/// it until the pause ends, and it comes back at the same path before its next input.
fn release_while_paused(runtime: &dyn Runtime, task: &TaskId, agent: &AgentId) {
    if !runtime.state().paused_nodes().contains_key(agent) {
        return;
    }
    let Ok(handle) = tokio::runtime::Handle::try_current() else {
        return log!("the worktree of paused {task} stays: no runtime to release it on");
    };
    match handle.block_on(runtime.engine().release_idle_worktrees(task)) {
        Ok((0, _)) => {}
        Ok((_, bytes)) => log!("released the worktree of paused {task} while it waits: {} freed",
            alondra_core::machine_incident::bytes_text(bytes, alondra_view_model::Lang::En)),
        Err(error) => log!("could not release the worktree of paused {task}: {error:#}"),
    }
}

/// Makes again the folder released while the task waited, or deleted or broken by anyone, before an input
/// reaches the host that opens Claude in it.
fn restore_released(domain: &Arc<dyn Runtime>, task: &TaskId, directory: &str) -> Result<(), Failed> {
    let directory = std::path::Path::new(directory);
    let (runtime, id) = (Arc::clone(domain), task.clone());
    session_recovery::blocking(async move { runtime.engine().restore_idle_worktrees(&id).await }).map_err(|error| session_recovery::not_restored(task, directory, error))?;
    if session_recovery::stands(domain, directory) { Ok(()) } else { session_recovery::keep_folder(domain, task, directory) }
}

fn block_recovery_allowed(state: &DomainState, task: &TaskId, agent: &AgentId) -> bool {
    runs_on(state, task, agent)
        && matches!(state.live_state(task), Some(alondra_domain::LiveState::Working(_)))
        && state.lifecycle_of(task).is_ok_and(|lifecycle| lifecycle.cards().is_empty())
}

fn block_recovery_unheld(state: &DomainState, task: &TaskId, agent: &AgentId) -> bool {
    runs_on(state, task, agent)
        && state.tasks.get(task).is_some_and(|task| !task.over())
        && state.lifecycle_of(task).is_ok_and(|lifecycle| lifecycle.cards().is_empty()
            && lifecycle.execution().is_some()
            && !matches!(lifecycle.live(), Some(alondra_domain::LiveState::WaitingUser(_)
                | alondra_domain::LiveState::WaitingTask(_) | alondra_domain::LiveState::WaitingCapacity(_))))
}

fn block_recovery_held(domain: &dyn Runtime, task: &TaskId, agent: &AgentId) -> bool {
    domain.gate().held_by_user(task) || domain.gate().paused(&agent.0).is_some()
        || crate::provider_transition::holds_execution(domain, task)
        || crate::account_move::holds_execution(domain, task)
}

/// The sample belongs to one host identity: a replacement is never stopped on its evidence.
pub fn recover_blocked(domain: &dyn Runtime, task: TaskId, agent: AgentId, expected: alondra_process_group::Member, message: &'static str) -> bool {
    recover_blocked_after(domain, task, agent, expected, message, |_| {})
}

fn recover_blocked_after(domain: &dyn Runtime, task: TaskId, agent: AgentId, expected: alondra_process_group::Member, message: &'static str, after_stop: impl FnOnce(&dyn Runtime) + Send + 'static) -> bool {
    if !block_recovery_allowed(&domain.state(), &task, &agent)
        || !domain.owns_sdk_host(&agent)
        || block_recovery_held(domain, &task, &agent)
    {
        return false;
    }
    let Some((backend, runtime)) = domain.sdk() else { return false };
    let backend = backend.clone();
    let mut retakes = domain.sdk_owners().retakes.lock_or_recover("the retakes");
    retakes.retain(|(_, retake)| !retake.is_finished());
    if retakes.iter().any(|(taking, _)| *taking == task) { return false; }
    retakes.push((task.clone(), Retake::spawn(runtime, task.clone(), move |runtime| {
        if !block_recovery_allowed(&runtime.state(), &task, &agent)
            || block_recovery_held(&**runtime, &task, &agent) { return; }
        let owner = {
            let mut owners = runtime.sdk_owners().held.lock_or_recover("the SDK owners");
            let Some(at) = owners.iter().position(|owner| owner.agent() == &agent
                && owner.host().is_some_and(|host| host.process().ok().flatten() == Some(expected))) else { return };
            owners.remove(at)
        };
        let mut owner = owner;
        if let Err(failed) = owner.halt() {
            return log!("the sampled SDK host of {task} did not stop cleanly: {failed}");
        }
        after_stop(&**runtime);
        if !block_recovery_unheld(&runtime.state(), &task, &agent)
            || block_recovery_held(&**runtime, &task, &agent) { return; }
        let command = format!("blocked-cli-{}", alondra_foundation::random_hex(16));
        if let Err(error) = runtime.engine().tell_node(&task, message, &command) {
            log!("could not tell {task} why its CLI was stopped: {error}");
        }
        while take_again(runtime, &backend, &task, Retaking::Told) {}
    })));
    true
}

/// A takeover, a halt or a close of a host, on a thread of its own. It reads as finished once its
/// work is done and before it wakes the waiters on the domain: one that looks again then never
/// finds it under way only because its thread has not returned yet, with nothing left to wake it.
pub struct Retake {
    done: Arc<AtomicBool>,
    thread: std::thread::JoinHandle<()>,
}

impl Retake {
    /// A takeover of `task` that ends with no owner gives the turn it carried back to the wait.
    fn spawn(runtime: Arc<dyn Runtime>, task: TaskId, work: impl FnOnce(&Arc<dyn Runtime>) + Send + 'static) -> Self {
        let done = Arc::new(AtomicBool::new(false));
        let finished = Arc::clone(&done);
        let thread = alondra_core::clock::spawn_thread(move || {
            work(&runtime);
            finished.store(true, Ordering::SeqCst);
            if !owned_now(&*runtime, &task) && !being_retaken(&*runtime, &task) {
                runtime.gate().owner_ended(&task, &|| {});
            }
            runtime.wake_subscribers();
            runtime.sdk_owners().retakes_held_after_waking.wait();
        });
        Self { done, thread }
    }

    pub fn is_finished(&self) -> bool {
        self.done.load(Ordering::SeqCst)
    }

    pub fn join(self) -> std::thread::Result<()> {
        self.thread.join()
    }
}

/// Whether a retake of `task`, or the halt that replaces its host for a pause, is under way.
pub(crate) fn being_retaken(domain: &dyn Runtime, task: &TaskId) -> bool {
    domain.sdk_owners().retakes.lock_or_recover("the retakes").iter().any(|(taking, retake)| taking == task && !retake.is_finished())
}

/// Whether the task runs through the SDK, has not ended, and no owner of this daemon, launch,
/// takeover or retake under way, or move to another account holds its execution.
fn to_take(domain: &dyn Runtime, state: &DomainState, task: &TaskId) -> bool {
    unowned(domain, state, task) && !closing_without_folder(domain, state, task) && !waits_to_start_again(domain, state, task) && state.lifecycle_of(task).ok().is_none_or(|lifecycle| !lifecycle.host_released()
        || !lifecycle.pending_inputs().is_empty() && !lifecycle.held_by_pause() && !domain.gate().waits_for_slot(state, task))
}

/// A task that could not start and tries once more waits for the gate's word before a host takes it.
fn waits_to_start_again(domain: &dyn Runtime, state: &DomainState, task: &TaskId) -> bool {
    state.next_host(task) == NextHost::CannotStart && domain.gate().waits_for_slot(state, task)
}

/// A task whose node is closing and whose folder is gone: no host can start there, so none is
/// given to it; the closer ends it.
pub(crate) fn closing_without_folder(domain: &dyn Runtime, state: &DomainState, task: &TaskId) -> bool {
    state.tasks.get(task).is_some_and(|task| (state.in_cleanup(task) || state.node_closing(task)) && !has_released_worktree(task))
        && domain.task_worktree(task).ok().flatten().is_some_and(|dir| !std::path::Path::new(&dir).exists())
}

/// The task's folder was released while it rested: it comes back, at the same path, before the next
/// input reaches its host, so its absence is no reason to give the task no host.
fn has_released_worktree(task: &Task) -> bool {
    task.worktrees.values().any(|worktree| worktree.end == Some(WorktreeEnd::ReleasedWhileIdle))
}

/// Whether a launch, a takeover or the driver of a host holds the task's execution: it ends in an
/// owner or in a card, and nothing starts a host for the task meanwhile.
pub(crate) fn execution_in_hand(domain: &dyn Runtime, task: &TaskId) -> bool {
    let owners = domain.sdk_owners();
    let held = owners.in_hand.lock_or_recover("the executions in hand");
    held.contains_key(task) || owners.worktree_moving.lock_or_recover("the tasks whose worktree moves").contains(task)
}

fn unowned(domain: &dyn Runtime, state: &DomainState, task: &TaskId) -> bool {
    state.tasks.get(task).and_then(|task| task.agent_id.as_ref()).is_some_and(|agent| !domain.owns_sdk_host(agent))
        && !execution_in_hand(domain, task)
        && !domain.sdk_owners().retakes.lock_or_recover("the retakes").iter().any(|(taking, retake)| taking == task && !retake.is_finished())
        && !crate::account_move::holds_execution(domain, task)
        && !crate::provider_transition::holds_execution(domain, task)
        && takeable(state, task)
}

/// The user can cancel a task while a takeover of it runs or a host of it is replaced: no host
/// starts for it then, and its closer ends the one it had.
fn not_cancelled(domain: &dyn Runtime, task: &TaskId) -> Result<(), Failed> {
    if domain.read().state().tasks.get(task).is_some_and(Task::cancelled) {
        return Err(Failed::stepped_aside("the task was cancelled, so its node only closes".into()));
    }
    Ok(())
}

/// Whether a host may take `task`'s execution over: it runs through the Agent SDK, is still open,
/// was not cancelled, its node does not only close now, and it is not a task that cannot start,
/// which only `try_start_again` gives another host.
pub(crate) fn takeable(state: &DomainState, task: &TaskId) -> bool {
    runs_on_sdk_host(state, task) && !state.cannot_start(task) && state.tasks.get(task).is_some_and(|task| !task.cancelled() && !state.node_closing(task))
}

/// Whether `task`'s current execution is one of the Agent SDK host and still open.
pub(crate) fn runs_on_sdk_host(state: &DomainState, task: &TaskId) -> bool {
    state.lifecycle_of(task).ok().is_some_and(|lifecycle| {
        lifecycle.execution().is_some_and(|stamp| stamp.host().as_str() == HOST)
            && !matches!(lifecycle.phase(), alondra_domain::TaskPhase::Completed | alondra_domain::TaskPhase::Cancelled)
    })
}

/// Takes each execution on a thread of its own, so a host that is slow to stop holds back only
/// its own task.
pub fn take_all(domain: &Arc<dyn Runtime>, backend: &SdkBackend) -> Vec<(TaskId, Result<Driver, Failed>)> {
    let state = domain.state();
    let tasks: Vec<TaskId> = state.tasks.keys().filter(|task| to_take(&**domain, &state, task)).cloned().collect();
    let plugin = domain.ports().plugins().node(domain.home());
    let manual = std::mem::take(&mut *domain.sdk_owners().manual_before_start.lock_or_recover("the tasks to try again at the start"));
    alondra_core::clock::scope(|scope| {
        let taking: Vec<_> = tasks
            .into_iter()
            .map(|task| {
                let plugin = plugin.as_deref();
                let taking = task.clone();
                let retaking = if manual.contains(&task) { Retaking::Manually } else { Retaking::Told };
                let thread = scope.spawn(move || {
                    if host_started(backend, &**domain, &taking) {
                        adopt_retaking(Arc::clone(domain), backend, taking, plugin, retaking)
                    } else {
                        plugin.ok_or_else(|| Failed::new("Alondra's node plugin, which its host loads, was not found".into()))
                            .and_then(|plugin| launch_admitted(Arc::clone(domain), backend, taking, plugin))
                    }
                });
                (task, thread)
            })
            .collect();
        taking.into_iter().map(|(task, thread)| (task, thread.join().unwrap_or_else(|_| Err(Failed::new("taking it over panicked".into()))))).collect()
    })
}

/// Gives the host of a provider that hands off a forgotten session the task's handoff, which it
/// puts before the next input only when the native no longer holds the node's session. The
/// handoff names the task's files, written for the node working in `directory`. A handoff the
/// task's records cannot make leaves the host without one.
fn with_forgotten_session_handoff(domain: &dyn Runtime, task: &TaskId, binding: &ProviderBinding, model: Option<&str>, directory: &str, profile: &mut WorkerProfile) {
    let Ok(rules) = alondra_engine_ports::agent_workers::of_binding(domain.ports(), binding) else { return };
    if !rules.hands_off_a_forgotten_session() { return }
    let account = AccountKey::new(rules.provider(), account_of(binding));
    match crate::provider_transition::forgotten_session_handoff(domain, task, &account, model, directory) {
        Ok(handoff) => profile.handoff_context = Some(handoff),
        Err(error) => log!("the host of {task} starts without the task's handoff: {}", error.message),
    }
}

impl Driver {
    /// Keeps what starting this host wrote to the prompt cache, by the task it works for.
    fn record_start(&self, start: &SessionStart) {
        let started = alondra_engine_ports::journal::metrics::SessionStarted {
            task_id: self.task.0.as_str(), session_id: &self.agent.0, kind: start.kind.as_str(), requested_at: start.requested_at,
            since_previous: start.since_previous, tokens: start.tokens, written_1h: start.written_1h, written_5m: start.written_5m, read: start.read,
        };
        log!("the {} host of {} wrote {} tokens to the prompt cache for an hour and {} for five minutes, and read {}, {}",
            start.kind.as_str(), self.task, start.written_1h, start.written_5m, start.read,
            start.since_previous.map_or_else(|| "with no earlier request timed".to_owned(), |since| format!("{} s after the request before it", since / 1000)));
        if let Err(error) = self.domain.record_session_start(&started) {
            log!("could not record what starting the host of {} wrote to the prompt cache: {error:#}", self.task);
        }
    }

    fn new(domain: Arc<dyn Runtime>, worker: Worker, scope: AuthorityScope, task: TaskId, agent: AgentId) -> Self {
        let mut driver = Self::built(domain, worker, scope, task, agent);
        driver.record_incarnation();
        driver
    }

    /// Records the host as the task's, once its worker has the owner that numbers it.
    fn record_incarnation(&mut self) {
        self.incarnation = self.worker.owner_generation().ok().and_then(|owner| {
            let generation = self.domain.state().lifecycle_of(&self.task).ok()?.execution()?.generation();
            Some(alondra_domain_model::slot::HostIncarnation { generation, owner })
        });
        if let Some(incarnation) = self.incarnation {
            record_host(&*self.domain, Command::RecordHostStarted { task_id: self.task.clone(), incarnation });
        }
    }

    fn built(domain: Arc<dyn Runtime>, worker: Worker, scope: AuthorityScope, task: TaskId, agent: AgentId) -> Self {
        let pause = Mutex::new(PauseSubscription::new(&*domain, &agent));
        let bell = match clock::Bell::new() {
            Ok(bell) => {
                let bell = Arc::new(bell);
                domain.ring_on_seals(&task, &agent, &bell);
                Some(bell)
            }
            Err(error) => {
                log!("the owner of {task} hears what the store issues only between its waits for the host: {error}");
                None
            }
        };
        Self { bell, host_wait: WAKE, interrupt_grace: INTERRUPT_GRACE, settling: false, pause, in_hand: Some(InHand::new(&domain, &task)), capability: domain.agent_capability(&agent.0), domain, worker, scope, task, agent, permits: VecDeque::new(), controls: VecDeque::new(), awaiting: None, replacement: false, results: vec![], host_closed: false, owner_failed: false, native_account_refusal:None, native_signed_out: false, native_failure: None, identity_kept: false, native_session: None, moves_to_this_release: false, releases: false, resuming_since: None, resumes_released: false, conversation: None, new_session: false, untaken: false, requeued: false, relaunches: 0, killed_by_alondra: None, plugin: None, opening_timeout: OPENING_TIMEOUT, opening_deadline: None, refused: BTreeSet::new(), refuse_offers: 0, fail_next_step: false, declines_next_release: false, panic_next_step: false, handoffs: Arc::default(), before_host_wait: None, before_handoff: None, before_release_ends: None, hold_ended: false, incarnation: None }
    }

    /// The runtime of the daemon that owns this host.
    pub fn domain(&self) -> &Arc<dyn Runtime> {
        &self.domain
    }

    /// Alondra's node plugin, which the host that replaces this one loads.
    pub fn replaced_with(&mut self, plugin: PathBuf) {
        self.plugin = Some(plugin);
    }

    pub fn agent(&self) -> &AgentId {
        &self.agent
    }

    /// The capability of the host that ended, revoked once the driver lets go of its execution, so
    /// a takeover of the task never waits on the revocation.
    fn ended_capability(&mut self) -> EndedCapability {
        EndedCapability { domain: Arc::clone(&self.domain), agent: self.agent.clone(), digest: self.capability.take() }
    }

    /// The driver no longer holds its execution, as one whose owner is gone though its value lives.
    pub fn let_go(&mut self) {
        self.in_hand = None;
    }

    /// Ends what the owner held: its context unless its node rests, the live view of its host, its
    /// host's folder and, last, its task's slot at the gate, where `ends` marks the owner ended
    /// holding the gate. Once the owner reads as ended the gate may grant the task's next turn and
    /// have its node taken over, so an owner that reads as ended before its driver drops ends all of
    /// it first: the drop ends nothing more, and so nothing of the next owner's.
    fn end_hold(&mut self, ends: &dyn Fn()) {
        if std::mem::replace(&mut self.hold_ended, true) {
            return;
        }
        if !self.releases {
            self.domain.engine().forget_context(&self.task);
        }
        self.domain.engine().host_ended(&self.agent);
        crate::host_folders::host_ended(&*self.domain, self.worker.state_directory(), &|agent| self.domain.owns_sdk_host(agent));
        if let Some(incarnation) = self.incarnation {
            record_host(&*self.domain, Command::RecordHostExited { task_id: self.task.clone(), incarnation });
        }
        self.domain.gate().owner_ended(&self.task, ends);
    }

    fn log_host(&self, what: &str) {
        let pid = self.worker.host_group().map_or_else(|| "no pid".to_owned(), |pid| format!("pid {pid}"));
        log!("the SDK host of {} {what} ({}, {pid})", self.task, self.agent);
    }

    /// The store issues a permit with every commit that touches the task, and claims only one of
    /// the task's current revision and next offer: the last one issued replaces every one before.
    fn receive_permits(&mut self, permits: Vec<DispatchPermit>) {
        if let Some(newest) = permits.into_iter().last() {
            self.permits.clear();
            self.permits.push_back(newest);
        }
    }

    /// What the store issued for this task since the last look; its permits wait their turn.
    fn sealed(&mut self) -> Committed {
        let mut sealed = self.domain.take_seals(&self.task, &self.agent);
        self.receive_permits(std::mem::take(&mut sealed.permits));
        self.controls.extend(std::mem::take(&mut sealed.control_permits));
        sealed
    }

    /// Claims the control, records its exact command under the owner, hands it to the host with
    /// no SQL held, and records how the host answered. An interrupt whose turn or work already
    /// ended is revoked by its claim and never sent.
    fn control(&mut self, permit: ControlPermit) -> Result<(), Failed> {
        let handoffs = Arc::clone(&self.handoffs);
        let Some(_handing) = handoffs.begin() else {
            self.controls.push_front(permit);
            return Ok(());
        };
        let directory=self.worker.state_directory();
        match self.domain.own(self.scope.clone(), |owner| owner.claim_control_for_identity(permit,directory)) {
            Ok((true, _)) => {}
            Ok((false, _)) => return Ok(()),
            Err(StoreError::Storage(error)) if stale(&error) => return Ok(()),
            Err(error) => return Err(failed("claiming the control")(error)),
        }
        let attempt = self.sealed().control_attempts.pop().ok_or_else(|| Failed::new("the claim issued no control attempt".into()))?;
        let generation = self.worker.owner_generation().map_err(adapter("reading the owner generation"))?;
        let worker = &mut self.worker;
        self.domain
            .own(self.scope.clone(), |owner| owner.record_control(attempt, generation, |attempt| worker.prepare_control(attempt)))
            .map_err(failed("recording the control"))?;
        let control = self.sealed().control_commands.pop().ok_or_else(|| Failed::new("the control left no seal".into()))?;
        let handoff = self.worker.submit_control(&control).unwrap_or(Handoff::Uncertain);
        let awaited = (handoff == Handoff::Offered).then(|| self.worker.rules().answered_by_event(control.bytes())).flatten();
        let accepted = match (handoff, control.attempt().operation()) {
            (Handoff::Offered, alondra_store::ControlOperation::Control(alondra_domain::Control::Interrupt { turn: Some(turn) })) => {
                Some((control.attempt().execution().clone(), control.attempt().control().clone(), turn.clone()))
            }
            _ => None,
        };
        let force_unapplied = (handoff != Handoff::Offered
            && matches!(control.attempt().operation(), alondra_store::ControlOperation::Control(alondra_domain::Control::ForceStop { .. })))
            .then(|| control.attempt().execution().clone());
        let epoch = self.scope.epoch().clone();
        let recorded = self.domain
            .own(self.scope.clone(), |owner| {
                owner.record_control_receipt(control, receipt(handoff))?;
                let Some((stamp, id, turn)) = accepted else { return Ok(()) };
                let lifecycle = owner.lifecycle(stamp.task())?;
                if lifecycle.turn() != Some(&turn) || lifecycle.turn_stop() != Some(alondra_domain::TurnStop::Running) {
                    return Ok(());
                }
                let envelope = CommandEnvelope {
                    protocol_version: PROTOCOL_VERSION,
                    data_epoch: epoch,
                    command_id: format!("interrupt-accepted:{}", id.as_str()).as_str().into(),
                    expected_revision: 0,
                    command: Command::RecordInterruptAccepted { task_id: stamp.task().clone(), generation: stamp.generation(), turn: turn.as_str().into() },
                };
                if let Some(refusal) = owner.refusal(&envelope) {
                    log!("the interrupt the agent accepted on {} is left out: {}", stamp.task(), refusal.message);
                    return Ok(());
                }
                owner.stage_command(&Actor::System, &envelope, Attached::None).map(drop)
            });
        match recorded {
            Ok(_) => {}
            Err(StoreError::Storage(error)) if stale(&error) => log!("the handoff of a control to the SDK host of {} is no longer the store's to record", self.task),
            Err(error) => return Err(failed("recording the control's handoff")(error)),
        }
        if let Some(stamp) = force_unapplied {
            self.record_force_unapplied(&stamp, handoff)?;
        }
        self.sealed();
        self.results.extend(awaited);
        Ok(())
    }

    /// The host did not take the forced stop of its turn: no end of the host follows it, which the
    /// lifecycle takes as a contradiction.
    fn record_force_unapplied(&mut self, stamp: &alondra_domain::ExecutionStamp, handoff: Handoff) -> Result<(), Failed> {
        log!("the SDK host of {} did not take the forced stop of its turn ({handoff:?})", self.task);
        let (task, generation, epoch) = (stamp.task().clone(), stamp.generation(), self.scope.epoch().clone());
        self.domain.own(self.scope.clone(), |owner| {
            let envelope = CommandEnvelope {
                protocol_version: PROTOCOL_VERSION,
                data_epoch: epoch,
                command_id: format!("force-unapplied:{task}:{generation}:{}", alondra_foundation::random_hex(8)).as_str().into(),
                expected_revision: 0,
                command: Command::RecordForceUnapplied { task_id: task.clone(), generation },
            };
            owner.stage_command(&Actor::System, &envelope, Attached::None).map(drop)
        }).map_err(failed("recording the forced stop its host did not take"))?;
        Ok(())
    }

    /// Claims the dispatch, records the exact command under the owner, hands it to the host
    /// with no SQL held, and records how the handoff went.
    fn dispatch(&mut self, permit: DispatchPermit) -> Result<(), Failed> {
        let handoffs = Arc::clone(&self.handoffs);
        let Some(_handing) = handoffs.begin() else {
            self.permits.push_front(permit);
            return Ok(());
        };
        let input = permit.input().clone();
        if let Some(conversation) = &self.conversation
            && let Err(failed) = restore_released(&self.domain, &self.task, &conversation.directory) {
            self.permits.push_front(permit);
            return Err(failed);
        }
        if !self.new_session && let Some(conversation) = &self.conversation
            && session_refresh::refresh(&*self.domain, &self.task, self.worker.provider(), self.worker.state_directory(), conversation, self.replacement) {
            log!("input {} of {} waits for the new session that takes its conversation over", input.as_str(), self.task);
        }
        let mut retained = Some(permit);
        let identity=NativeAccountIdentity::load(self.worker.state_directory())?;
        let binding=self.worker.binding().clone();
        match self.domain.own(self.scope.clone(), |owner| {
            owner.require_native_identity(&binding,identity.as_ref().map(|identity| identity as &dyn crate::domain_store::KnownIdentity))?;
            let execution=retained.as_ref().unwrap().execution().clone();
            if owner.provider_transition_blocks(&execution)? { return Ok(Some(owner.lifecycle(execution.task())?.execution()==Some(&execution))); }
            owner.claim(retained.take().unwrap())?; Ok(None)
        }) {
            Ok((None, _)) => {}
            Ok((Some(true), _)) => { self.permits.push_front(retained.unwrap()); return Ok(()); }
            Ok((Some(false), _)) => { log!("input {} of {} belongs to an execution that ended: it goes to the next one", input.as_str(), self.task); return Ok(()); }
            Err(StoreError::Storage(error)) if stale(&error) || out_of_turn(&error) => { log!("input {} of {} was not handed to its SDK host ({}): {error}", input.as_str(), self.task, self.agent); return Ok(()) }
            Err(error) => return Err(failed("claiming the dispatch")(error)),
        }
        let attempt = self.sealed().attempts.pop().ok_or_else(|| Failed::new("the claim issued no attempt".into()))?;
        let generation = self.worker.owner_generation().map_err(adapter("reading the owner generation"))?;
        let worker = &mut self.worker;
        let (intent, stamp) = (attempt.intent_id(), attempt.execution().clone());
        match self.domain.own(self.scope.clone(), |owner| owner.record_command(attempt, generation, worker)) {
            Ok(_) => {}
            Err(StoreError::Storage(error)) if stale(&error) => return self.claim_went_stale(intent, &stamp, generation, &input),
            Err(error) => return Err(failed("recording the command")(error)),
        }
        let command = self.sealed().commands.pop().ok_or_else(|| Failed::new("the command left no seal".into()))?;
        self.domain.engine().context_handed(&self.task, alondra_core::now_millis());
        if let Some(hook) = self.before_handoff.take() {
            hook(&handoffs);
        }
        let handoff = self.submit(&command);
        if handoff == Handoff::Uncertain && self.worker.host_exited() {
            self.host_closed = true;
        }
        match self.domain.own(self.scope.clone(), |owner| owner.record_receipt(command, receipt(handoff))) {
            Ok(_) => {}
            Err(StoreError::Storage(error)) if stale(&error) => log!("the handoff of an input to the SDK host of {} is no longer the store's to record", self.task),
            Err(error) => return Err(failed("recording the handoff")(error)),
        }
        log!("input {} of {} went to its SDK host ({}): {handoff:?}", input.as_str(), self.task, self.agent);
        self.sealed();
        if handoff != Handoff::RefusedBeforeOffer && self.unopened()? {
            self.opening_deadline.get_or_insert(clock::instant() + self.opening_timeout);
        }
        if handoff == Handoff::Offered {
            if let Some(since) = self.resuming_since.take() {
                log!("{} resumed its released session: its host took the input {} ms after the work arrived", self.task, alondra_core::clock::since(since).as_millis());
            }
            self.awaiting = Some(input.clone());
            self.new_session = false;
            self.replacement = false;
            self.relaunches = 0;
        } else if self.replacement {
            self.untaken = true;
        }
        if handoff == Handoff::RefusedBeforeOffer {
            return self.offer_refused(&input);
        }
        Ok(())
    }

    fn submit(&mut self, command: &alondra_store::CommittedCommand) -> Handoff {
        if self.refuse_offers > 0 {
            self.refuse_offers -= 1;
            self.worker.discard_prepared();
            return Handoff::RefusedBeforeOffer;
        }
        self.worker.submit(command).unwrap_or(Handoff::Uncertain)
    }

    /// Something else changed the task between the claim and the command's record, so no host was
    /// offered the input: the claim is rejected and the input goes again, as a refused one does.
    fn claim_went_stale(&mut self, intent: i64, stamp: &alondra_foundation::ExecutionStamp, generation: u64, input: &InputId) -> Result<(), Failed> {
        log!("input {} of {} was claimed, but the task changed before its command was recorded: it goes again", input.as_str(), self.task);
        let rejected = self.domain.own(self.scope.clone(), |owner| owner.resolve(stamp, intent, generation, DispatchReceipt::Rejected));
        match rejected {
            Ok(_) => {}
            Err(StoreError::Storage(error)) if stale(&error) => {
                let task = self.task.clone();
                let (open, _) = self.domain.own(self.scope.clone(), |owner| owner.claim_is_open(&task, intent)).map_err(failed("reading the stale claim"))?;
                if open {
                    return Err(Failed::new(format!("the claim of input {} could not be rejected and nothing resolved it", input.as_str())));
                }
                return Ok(());
            }
            Err(error) => return Err(failed("rejecting the stale claim")(error)),
        }
        self.sealed();
        let task = self.task.clone();
        self.domain.own(self.scope.clone(), |owner| untaken::resend_refused(owner, &task, input)).map_err(failed("sending the stale input again"))?;
        self.sealed();
        Ok(())
    }

    /// The host of an open session refused `input` before offering it, which leaves nothing for a
    /// provider event to end: the same text goes again at once. When the host refuses that one
    /// too, the owner fails: a host that resumes the same session takes this one's place, and the
    /// input waits for a slot of the gate. A session that never opened keeps the start it has.
    fn offer_refused(&mut self, input: &InputId) -> Result<(), Failed> {
        let task = self.task.clone();
        if self.unopened()? {
            return Ok(());
        }
        if self.refused.remove(input) {
            log!("the SDK host of {task} refused input {} again before offering it: the task gives up its slot and a host that resumes the same session gets the input when the gate gives it one", input.as_str());
            return Err(Failed::new("the host refused the same input twice before offering it".into()));
        }
        let (resent, _) = self.domain.own(self.scope.clone(), |owner| untaken::resend_refused(owner, &task, input)).map_err(failed("sending the refused input again"))?;
        if let Some(resent) = resent {
            log!("the SDK host of {task} refused input {} before offering it: it goes again as {}", input.as_str(), resent.as_str());
            self.refused.insert(resent);
        }
        Ok(())
    }

    fn journal_len(&self) -> usize {
        self.domain.read().state().lifecycle_journal.get(&self.task).map_or(0, |journal| journal.len())
    }

    /// The provider explicitly refused an input: the domain already sent the same text again as a
    /// new input, with no card. When the provider refuses that one too, the owner fails: a host
    /// that resumes the same session takes this one's place. An input the host lost and the
    /// lifecycle hands again itself was never refused.
    fn provider_refusals_since(&mut self, journaled: usize) -> Result<(), Failed> {
        let records: Vec<LifecycleRecord> = self.domain.read().state().lifecycle_journal.get(&self.task).into_iter().flat_map(|journal| journal.since(journaled)).cloned().collect();
        let resent: Vec<(String, String)> = records.iter().enumerate()
            .filter_map(|(at, record)| match record {
                LifecycleRecord::HandoffResent { .. } if at > 0 && matches!(records[at - 1], LifecycleRecord::Contradicted { recovery: RecoveryRecord::HandAgain, .. }) => None,
                LifecycleRecord::HandoffResent { input, resent, .. } => Some((input.clone(), resent.clone())),
                _ => None,
            })
            .collect();
        for (input, resent) in resent {
            let (Ok(input), Ok(resent)) = (InputId::new(input), InputId::new(resent)) else { continue };
            if self.refused.remove(&input) {
                log!("the provider of {} refused input {} again: the task gives up its slot and a host that resumes the same session gets it", self.task, input.as_str());
                return Err(Failed::new("the provider refused the same input twice".into()));
            }
            log!("the provider of {} refused input {}: it goes again as {}", self.task, input.as_str(), resent.as_str());
            self.refused.insert(resent);
        }
        Ok(())
    }

    /// Whether the task's Claude session has not opened yet: it has read nothing it was handed.
    fn unopened(&self) -> Result<bool, Failed> {
        let read = self.domain.read();
        let lifecycle = read.state().lifecycle_of(&self.task).map_err(|error| Failed::new(format!("{error:#}")))?;
        Ok(lifecycle.resource() == Some(alondra_domain::ResourceEvidence::Reserved)
            || self.resumes_released && lifecycle.activity() == ActivityView::Starting)
    }

    /// Whether the host was handed an input and its session has not opened by its deadline.
    fn opening_overdue(&mut self, now: Instant) -> Result<bool, Failed> {
        let Some(deadline) = self.opening_deadline else { return Ok(false) };
        if !self.unopened()? {
            self.opening_deadline = None;
            self.resumes_released = false;
            return Ok(false);
        }
        Ok(now >= deadline)
    }

    /// `observe`, once the host has written something, however long it stays silent first: the
    /// I/O timeout bounds the read of what the host wrote, never the time its Claude takes to
    /// answer on a loaded Mac. The owner's own steps read only a readable host the same way; a
    /// host that ends makes its connection readable, and the read then fails.
    pub fn observe_written(&mut self) -> Result<alondra_store::ObservationAcceptance, Failed> {
        self.until_written()?;
        self.observe()
    }

    /// Returns once the host has written something to read, however long it stays silent first.
    pub fn until_written(&mut self) -> Result<(), Failed> {
        while !self.worker.readable(WAKE).map_err(adapter("waiting for the SDK host"))? {}
        Ok(())
    }

    /// The next thing the host observed, committed with the domain's decision, and acknowledged
    /// only with the seal of a commit readers already see.
    pub fn observe(&mut self) -> Result<alondra_store::ObservationAcceptance, Failed> {
        let batch = match self.worker.poll() {
            Ok(Some(batch)) => batch,
            Ok(None) => {
                self.host_closed = true;
                return Err(Failed::new("the SDK host closed".into()));
            }
            Err(error) => {
                self.host_closed = true;
                return Err(Failed::new(format!("the connection to the SDK host failed: {error:?}")));
            }
        };
        if self.worker.native_exited(&batch) {
            self.host_closed = true;
            return Err(Failed::new("the SDK host's native process exited".into()));
        }
        let generation = self.worker.owner_generation().map_err(adapter("reading the owner generation"))?;
        let binding = self.worker.binding().clone();
        let identity=NativeAccountIdentity::load_observed(self.worker.state_directory(),self.worker.provider())?;
        if !self.identity_kept && let Some(identity)=identity.as_ref().filter(|identity|identity.has_proof()) {
            match identity.keep(self.worker.state_directory()) {
                Ok(()) => self.identity_kept = true,
                Err(error) => log!("could not keep the native account identity of {}: {error}", self.task),
            }
        }
        let (worker, home) = (&self.worker, self.domain.home());
        self.domain.engine().note_output(&self.task);
        let journaled = self.journal_len();
        let (acceptance, unrecorded) = commit_observation(&*self.domain, &self.scope, &binding, generation, &batch, worker.normalizer(), home,identity.as_ref())
            .map_err(failed(&format!("committing the observation at cursor {}", batch.cursor)))?;
        self.provider_refusals_since(journaled)?;
        if let Some(answered) = self.worker.answered_control(&batch) {
            self.results.retain(|awaited| *awaited != answered);
        }
        if let Some(start) = self.domain.engine().context_observed(&self.task, self.worker.provider(), &batch, alondra_core::now_millis()) {
            self.record_start(&start);
        }
        self.domain.engine().feed(self.worker.provider(), &self.agent, &batch);
        if let Some(line) = self.worker.rules().native_said(&batch, &mut self.native_session) {
            log!("{line} ({}, task {})", self.agent, self.task);
        }
        for observation in self.sealed().observations {
            self.domain.before_acknowledge();
            match self.worker.acknowledge(&observation) {
                Err(error) if !self.settling => {
                    if matches!(error, AdapterError::Disconnected | AdapterError::Unreachable(_)) {
                        self.host_closed = true;
                    }
                    return Err(adapter("acknowledging the observation")(error));
                }
                _ => {}
            }
        }
        let provider = self.worker.provider();
        if let Some(failure) = self.worker.rules().session_failure(&batch) {
            log!("the {} session of {} ended on its own: {failure}", provider.display_name(), self.task);
            self.native_failure=Some(failure);
        }
        if let Some(reason)=self.worker.rules().account_refusal(&batch){
            self.native_signed_out = self.worker.rules().signed_out(&batch);
            self.native_account_refusal=Some(reason.into());
            return Err(Failed::new(reason.into()))
        }
        if !unrecorded.is_empty() {
            log!("the SDK owner of {} keeps its host after an observation omitted lifecycle reactions: {}", self.task, unrecorded.join("; "));
        }
        self.ask_state_after_unapplied(journaled, generation, batch.cursor)?;
        Ok(acceptance)
    }

    /// What the provider reported and the lifecycle could not apply has the host asked for its own
    /// state: that report is the next fact to check.
    fn ask_state_after_unapplied(&mut self, journaled: usize, generation: u64, cursor: u64) -> Result<(), Failed> {
        let unapplied = self.domain.read().state().lifecycle_journal.get(&self.task).into_iter().flat_map(|journal| journal.since(journaled))
            .any(|record| matches!(record, LifecycleRecord::EvidenceUnapplied { .. } | LifecycleRecord::Contradicted { contradiction: ContradictionRecord::TurnEndUnapplied, .. }));
        if !unapplied {
            return Ok(());
        }
        match self.worker.request_state(&format!("report:{generation}:{cursor}")) {
            Ok(true) => log!("the lifecycle of {} could not apply what its provider reported: its host was asked for its state", self.task),
            Ok(false) => {}
            Err(error) => log!("the host of {} was not asked for its state: {error:?}", self.task),
        }
        Ok(())
    }

    /// The host this owner adopted marked its own storage uncertain: what it records can no
    /// longer be trusted, which the lifecycle takes as a contradiction.
    fn check_storage(&mut self) -> Result<(), Failed> {
        if !self.worker.state_directory().join("uncertain").try_exists().unwrap_or(false) {
            return Ok(());
        }
        let Some(generation) = self.domain.read().state().lifecycle_of(&self.task).ok().and_then(|lifecycle| lifecycle.execution().map(|stamp| stamp.generation())) else { return Ok(()) };
        log!("the adopted host of {} marked its storage uncertain", self.task);
        let task = self.task.clone();
        self.domain.own(self.scope.clone(), |owner| {
            let envelope = CommandEnvelope {
                protocol_version: alondra_domain_model::PROTOCOL_VERSION,
                data_epoch: owner.state().data_epoch.clone(),
                command_id: format!("uncertain:{task}:{generation}").as_str().into(),
                expected_revision: 0,
                command: Command::RecordUnappliedEvidence { task_id: task.clone(), generation, evidence: alondra_domain_model::UnappliedEvidence::StorageUncertain },
            };
            owner.stage_command(&Actor::System, &envelope, crate::domain_store::Attached::None).map(|_| ())
        }).map_err(failed("recording the uncertain storage of the adopted host"))?;
        Ok(())
    }

    /// A provider that opens no turn for its own work that ended has the node told at once. One
    /// that opens one by itself is told only when it did not, by the one clock (`obligation_watch`).
    fn wake_completed_background_work(&mut self) -> Result<(), Failed> {
        let capabilities = self.worker.rules().capabilities();
        if !capabilities.contains(&Capability::BackgroundWork) || capabilities.contains(&Capability::WakesAfterBackgroundWork) || self.paused() {
            return Ok(());
        }
        let (task, agent) = (self.task.clone(), self.agent.clone());
        self.domain.own(self.scope.clone(), |owner| untaken::wake(owner, &task, &agent)).map_err(failed("queuing the completed native work"))?;
        Ok(())
    }

    pub fn paused(&self) -> bool {
        self.pause.lock_or_recover("the SDK pause subscription").get(&*self.domain, &self.agent)
    }

    /// An input that starts a turn waits here for a slot of the gate, with no card: it stays the
    /// task's, and the gate wakes this owner when its turn comes.
    fn may_start_turn(&self) -> bool {
        let starts = {
            let read = self.domain.read();
            let state = read.state();
            state.turn_passes_gate(&self.task) && state.lifecycle_of(&self.task).is_ok_and(|lifecycle| lifecycle.input_starts_turn())
        };
        !starts || self.domain.gate().may_take_turn(&self.task, alondra_core::now_millis())
    }

    /// The user's answer to a decision lets a turn go on that held no slot while it waited on them.
    /// An answer Alondra's policy gives goes at once: its turn never stopped holding its slot.
    fn may_answer(&self) -> bool {
        let goes_on = {
            let read = self.domain.read();
            let state = read.state();
            state.turn_passes_gate(&self.task) && state.lifecycle_of(&self.task).is_ok_and(|lifecycle| lifecycle.answer_goes_on())
        };
        !goes_on || self.domain.gate().may_take_turn(&self.task, alondra_core::now_millis())
    }

    /// Whether the task's lifecycle waits for the host: an input it was handed and has not taken
    /// yet, a turn or work of its own still going, or the answer of a control it took. Facts
    /// decide it, never a clock.
    fn expects_host(&mut self) -> Result<bool, Failed> {
        if self.replacement {
            // A host that replaces another has nothing of the lifecycle's turn to say until it
            // takes an input. The answer of a control it took, such as the sign-in Connect asks a
            // resting node for, it gives at once: left unread, Connect waited for nothing and the
            // sign-in Claude opened reached the domain only when the host closed.
            return Ok(!self.results.is_empty());
        }
        let state = Arc::clone(self.domain.read().state());
        let lifecycle = state.lifecycle_of(&self.task).map_err(|error| Failed::new(format!("{error:#}")))?;
        if self.awaiting.as_ref().is_some_and(|input| !lifecycle.pending_inputs().contains(&input)) {
            self.awaiting = None;
        }
        Ok(self.awaiting.is_some()
            || !self.results.is_empty()
            || matches!(lifecycle.activity(), ActivityView::Starting | ActivityView::Working | ActivityView::OwnWork | ActivityView::Continuation))
    }

    fn legacy_plan_supersessions(&self) -> Result<BTreeSet<alondra_foundation::CallbackId>, Failed> {
        if !self.worker.rules().capabilities().contains(&Capability::PlanSupersession) || self.worker.supports_plan_supersession() {
            return Ok(BTreeSet::new());
        }
        let read = self.domain.read();
        let state = read.state();
        let lifecycle = state.lifecycle_of(&self.task).map_err(|error| Failed::new(format!("{error:#}")))?;
        Ok(state.lifecycle_journal.get(&self.task).into_iter().flatten().rev()
            .take_while(|record| !matches!(record, LifecycleRecord::Admitted { .. }))
            .filter_map(|record| match record {
                LifecycleRecord::Decided { epoch, decision: DecisionRecord::Superseded, .. } => Some(alondra_domain::decision_callback(lifecycle.generation(), *epoch)),
                _ => None,
            })
            .filter(|callback| lifecycle.callback(callback) == Some(alondra_domain::CallbackView::Answered))
            .collect())
    }

    /// Whether the user saved another key for the node's account since its host started, for a
    /// provider that reads it only then.
    fn runs_on_a_replaced_key(&self) -> Result<bool, Failed> {
        if !self.worker.rules().reads_its_key_only_at_start() {
            return Ok(false);
        }
        let binding = self.worker.binding();
        let key = AccountKey::new(self.worker.provider(), account_of(binding));
        let read = self.domain.read();
        let keeps_key = read.state().accounts.iter().any(|status| status.provider == key.provider && status.id == key.account
            && status.antigravity.as_ref().is_some_and(|antigravity| antigravity.key_set));
        let started = NativeAccountIdentity::launched_on(self.worker.state_directory())?.unwrap_or(binding.credential_generation());
        Ok(keeps_key && started != crate::domain_store::generation_provider(read.state(), &key))
    }

    /// A late observation can change whether an old host is idle. Read it before considering any
    /// unsent input, then reconsider the lifecycle on the next step. Once its observations are
    /// drained, move the idle host to this release before handing it another instruction.
    fn advance_idle_host_of_another_release(&mut self) -> Result<bool, Failed> {
        let deferred = self.legacy_plan_supersessions()?;
        let supersession_only = !deferred.is_empty() && self.awaiting.is_none() && self.results.is_empty()
            && self.domain.read().state().lifecycle_of(&self.task)
                .map_err(|error| Failed::new(format!("{error:#}")))?.quiescent_except_callbacks(&deferred);
        if !deferred.is_empty() {
            if !supersession_only { return Ok(false); }
        } else if !(self.worker.runs_another_release() || self.runs_on_a_replaced_key()? || self.domain.read().state().tools_start_again(&self.task)) || (self.expects_host()? && !self.only_unsent_input()?) {
            return Ok(false);
        }
        if self.worker.readable(Duration::ZERO).unwrap_or(true) {
            self.observe()?;
        } else if self.work_waits_for_the_merge() && self.may_release_host() {
            self.releases = true;
        } else {
            self.moves_to_this_release = true;
        }
        Ok(true)
    }

    /// `idle_release` asked to close this host. What the host said last can move the task on, so
    /// all of it is read first: `false` until nothing is left to read and the answer is known. A
    /// host whose connection broke says nothing more here; the host that resumes the session reads
    /// what it journaled.
    pub fn settle_release(&mut self) -> Result<bool, Failed> {
        self.sealed();
        if !self.host_closed && self.worker.readable(Duration::ZERO).unwrap_or(true) {
            match self.observe() {
                Ok(_) => return Ok(false),
                Err(_) if self.host_closed => {}
                Err(failed) => return Err(failed),
            }
        }
        if let Some(permit) = self.controls.pop_front() {
            self.control(permit)?;
            return Ok(false);
        }
        self.releases = self.may_release_host() && !std::mem::take(&mut self.declines_next_release);
        Ok(true)
    }

    /// Whether the node declared work after its merge and its delivery is still in review: that
    /// work has not started, so ending this host would read as a session cut mid-way and ask the
    /// user, where closing it lets the session wait for its next input.
    fn work_waits_for_the_merge(&self) -> bool {
        self.domain.read().state().lifecycle_of(&self.task).is_ok_and(|lifecycle| lifecycle.in_review() && lifecycle.post_merge().is_some())
    }

    /// Whether the task delivered its final result and its node still has work running or ended
    /// unheard, with no work declared for after the merge: its host closes with whatever it runs.
    fn delivered_with_work_left(&self) -> bool {
        self.domain.read().state().lifecycle_of(&self.task).is_ok_and(|lifecycle| lifecycle.leaves_work_running())
    }

    /// Whether nothing of the task is in this host or in the owner's hands: the host may close and
    /// its session wait for its next input.
    fn may_release_host(&self) -> bool {
        let held = crate::provider_transition::holds_execution(&*self.domain, &self.task) || crate::account_move::holds_execution(&*self.domain, &self.task);
        !held && self.awaiting.is_none() && self.results.is_empty() && self.permits.is_empty() && self.controls.is_empty()
            && self.domain.read().state().host_releasable(&self.task)
    }

    /// Ends the host and every process under it, as a pause does, and records that the session
    /// waits with no host. Refused because the task moved on meanwhile, the caller replaces it.
    pub fn release_host(&mut self) -> Result<(), Failed> {
        let host = self.worker.stopper();
        let tree = host.as_ref().map_or(Ok(vec![]), HostStop::tree)
            .map_err(|error| Failed::new(format!("listing the processes of the host: {error}")))?;
        let commands = host.as_ref().map_or_else(Vec::new, |host| commands_of(host, &self.agent));
        mark_stopped_by_alondra(self.worker.state_directory());
        self.stop()?;
        host.map_or(Ok(()), |host| host.end_tree(&tree, HALT_GRACE)).map_err(|error| Failed::new(format!("the processes of the host did not end: {error}")))?;
        if self.domain.read().state().lifecycle_of(&self.task).is_ok_and(|lifecycle| lifecycle.phase() == alondra_domain::TaskPhase::Delivered) {
            record_commands_stopped(&*self.domain, &self.task, StoppedAtRecord::FinalResult, commands);
        }
        let read = self.domain.read();
        let state = read.state();
        let generation = state.lifecycle_of(&self.task).ok().and_then(|lifecycle| lifecycle.execution().map(|stamp| stamp.generation()))
            .ok_or_else(|| Failed::new("the task has no execution".into()))?;
        let epoch = state.data_epoch.clone();
        drop(read);
        let envelope = CommandEnvelope {
            protocol_version: PROTOCOL_VERSION,
            data_epoch: epoch,
            command_id: format!("host-released-{}-{}", self.task, alondra_foundation::random_hex(8)).into(),
            expected_revision: 0,
            command: Command::RecordHostReleased { task_id: self.task.clone(), generation },
        };
        self.domain.execute_as_system(envelope).map(drop).map_err(|error| Failed::new(store_text(&error)))
    }

    /// Whether all the lifecycle waits for is an input this owner has not handed to its host.
    fn only_unsent_input(&self) -> Result<bool, Failed> {
        if self.awaiting.is_some() || !self.results.is_empty() {
            return Ok(false);
        }
        let read = self.domain.read();
        let lifecycle = read.state().lifecycle_of(&self.task).map_err(|error| Failed::new(format!("{error:#}")))?;
        Ok(lifecycle.activity() == ActivityView::Starting && !lifecycle.pending_inputs().is_empty())
    }

    /// One step: send a waiting control first, then a waiting dispatch unless a pause holds it,
    /// else read the host when the lifecycle waits for it or the host has something, else wait a
    /// moment for what the store issues for this task.
    pub fn step(&mut self, stopped: &dyn Fn() -> bool) -> Result<(), Failed> {
        self.step_at(stopped, clock::instant())
    }

    /// `step`, as at `now`.
    fn step_at(&mut self, stopped: &dyn Fn() -> bool, now: Instant) -> Result<(), Failed> {
        let stepped = self.step_once(stopped, now);
        if stepped.is_err() {
            self.owner_failed = true;
        }
        stepped
    }

    fn step_once(&mut self, stopped: &dyn Fn() -> bool, now: Instant) -> Result<(), Failed> {
        if std::mem::take(&mut self.fail_next_step) {
            return Err(Failed::new("a step of the owner failed".into()));
        }
        assert!(!std::mem::take(&mut self.panic_next_step), "a step of the owner panicked");
        if self.worker.native_lost().map_err(adapter("checking the native process"))? {
            self.host_closed = true;
            log!("the native process of {} was lost: {}", self.task, match self.killed_by_alondra {
                Some(why) => format!("Alondra killed the host because {why}"),
                None => "no kill of this owner preceded it; whoever ended it, Alondra cannot tell from here (the host's own exit is logged when it ends)".to_owned(),
            });
            return Err(Failed::new(format!("the {} host lost its native process", self.worker.provider().display_name())));
        }
        self.sealed();
        if self.opening_overdue(now)? {
            // What the host already wrote may be its Claude opening the session: an owner that
            // looks again only past the deadline reads it before it gives the host up.
            if self.worker.readable(Duration::ZERO).unwrap_or(false) {
                return self.observe().map(drop);
            }
            log!("the SDK host of {} did not open its native session within {} s of its input: another host takes its place", self.task, self.opening_timeout.as_secs());
            return Err(Failed::new("the host did not open its native session in time".into()));
        }
        if self.domain.sdk_owners().panics.lock_or_recover("the owners that panic").remove(&self.task) {
            panic!("the owner of {} panicked", self.task);
        }
        if self.domain.sdk_owners().requeues.lock_or_recover("the requeued tasks").remove(&self.task) {
            self.requeued = true;
            log!("the process of {} wrote nothing since it was handed an input and no event named it: it is stopped and a host that resumes the same session gets the input again, flagged as possibly received, when the gate gives it a slot", self.task);
            return Err(Failed::new("the process wrote nothing since it was handed an input".into()));
        }
        let replaces = self.domain.state().lifecycle_of(&self.task).ok().filter(|lifecycle| lifecycle.replaces_host())
            .map(|lifecycle| lifecycle.turn_stop() == Some(alondra_domain::TurnStop::ForceRequested));
        if !self.requeued && let Some(forced) = replaces {
            if forced && let Some(host) = self.worker.stopper() {
                log!("the host of {} refused the forced stop of its turn: its processes are killed", self.task);
                self.killed_by_alondra = Some("it refused the forced stop of its turn");
                if let Err(error) = host.kill() {
                    log!("could not kill the SDK host of {}: {error}", self.task);
                }
                self.host_closed = true;
            }
            self.requeued = true;
            log!("the lifecycle of {} contradicted what its host reported again: a host that resumes the same session takes its place", self.task);
            return Err(Failed::new("the task's lifecycle asked for a host that resumes its session".into()));
        }
        if self.advance_idle_host_of_another_release()? {
            return Ok(());
        }
        let deferred = self.legacy_plan_supersessions()?;
        let held_answers = self.controls.iter().any(ControlPermit::responds) && !self.may_answer();
        if let Some(index) = self.controls.iter().position(|permit| !(held_answers && permit.responds()) && !deferred.iter()
            .any(|callback| callback.as_str() == permit.control().as_str())) {
            let permit = self.controls.remove(index).expect("the control was just found");
            return self.control(permit);
        }
        self.wake_completed_background_work()?;
        self.sealed();
        let paused = self.paused() || crate::provider_transition::holds_source_inputs(&*self.domain,&self.task,&self.agent.0) || crate::spec_writes::holds_inputs(&*self.domain,&self.task);
        if !paused && !self.permits.is_empty() && self.may_start_turn() && let Some(permit) = self.permits.pop_front() {
            return self.dispatch(permit);
        }
        if self.expects_host()? {
            if let Some(hook) = self.before_host_wait.take() {
                hook();
            }
            let readable = match &self.bell {
                Some(bell) => self.worker.readable_unless_rung(self.host_wait, bell),
                None => self.worker.readable(self.host_wait),
            };
            if !readable.map_err(adapter("waiting for the SDK host"))? {
                return Ok(());
            }
            return self.observe().map(drop);
        }
        // Claude goes on by itself while the task rests, as when a subagent hands its report back
        // after the turn ended: what its host says is read as it comes.
        let reads = !self.replacement || self.untaken;
        if reads && self.worker.readable(Duration::ZERO).unwrap_or(true) {
            return self.observe().map(drop);
        }
        let ends = std::cell::Cell::new(false);
        let woken = || {
            ends.set(stopped() || self.pause.lock_or_recover("the SDK pause subscription").snapshots.has_changed().unwrap_or(false));
            ends.get()
        };
        // What the host says next can arrive at any time, so the wait is on its connection, with the
        // bell for what the store issues.
        let bell = self.bell.as_ref().filter(|_| reads);
        let sealed = self.domain.wait_for_seals(&self.task, &self.agent, if bell.is_some() { Duration::ZERO } else { WAKE }, &woken);
        if let Some(bell) = bell
            && seals::empty(&sealed)
            && !ends.get()
        {
            // A connection that broke is read by the next step, which says why.
            let _ = self.worker.readable_unless_rung(WAKE, bell);
        }
        self.receive_permits(sealed.permits);
        self.controls.extend(sealed.control_permits);
        Ok(())
    }

    pub(crate) fn rebind(&mut self, domain: Arc<dyn Runtime>) {
        self.pause = Mutex::new(PauseSubscription::new(&*domain, &self.agent));
        if let Some(bell) = &self.bell {
            domain.ring_on_seals(&self.task, &self.agent, bell);
        }
        self.domain = domain;
    }

    /// Claims and records the next waiting dispatch but does not send it: the crash state a daemon
    /// leaves when it dies after recording a command and before the host receives it.
    pub(crate) fn claim_and_record_without_sending(&mut self) -> bool {
        self.sealed();
        let Some(permit) = self.permits.pop_front() else {
            return false;
        };
        self.domain.own(self.scope.clone(), |owner| owner.claim(permit)).unwrap();
        let attempt = self.sealed().attempts.pop().expect("the claim issued an attempt");
        let generation = self.worker.owner_generation().unwrap();
        let worker = &mut self.worker;
        self.domain.own(self.scope.clone(), |owner| owner.record_command(attempt, generation, worker)).unwrap();
        self.sealed();
        true
    }

    /// Claims, records and sends the next waiting dispatch to the host, but does not record its
    /// receipt: the crash state a daemon leaves when it dies after the host offered the input.
    pub(crate) fn claim_record_and_offer_without_receipt(&mut self) -> bool {
        self.sealed();
        let Some(permit) = self.permits.pop_front() else {
            return false;
        };
        self.domain.own(self.scope.clone(), |owner| owner.claim(permit)).unwrap();
        let attempt = self.sealed().attempts.pop().expect("the claim issued an attempt");
        let generation = self.worker.owner_generation().unwrap();
        let worker = &mut self.worker;
        self.domain.own(self.scope.clone(), |owner| owner.record_command(attempt, generation, worker)).unwrap();
        let command = self.sealed().commands.pop().expect("the command left a seal");
        assert_eq!(self.worker.submit(&command).unwrap(), Handoff::Offered, "the host offered the input");
        true
    }

    /// Claims, records and sends the next waiting dispatch, and records its receipt as uncertain: an
    /// owner stopped while the host read the input never learns that the host took it.
    pub(crate) fn claim_record_and_offer_with_an_uncertain_receipt(&mut self) -> bool {
        self.sealed();
        let Some(permit) = self.permits.pop_front() else {
            return false;
        };
        self.domain.own(self.scope.clone(), |owner| owner.claim(permit)).unwrap();
        let attempt = self.sealed().attempts.pop().expect("the claim issued an attempt");
        let generation = self.worker.owner_generation().unwrap();
        let worker = &mut self.worker;
        self.domain.own(self.scope.clone(), |owner| owner.record_command(attempt, generation, worker)).unwrap();
        let command = self.sealed().commands.pop().expect("the command left a seal");
        assert_eq!(self.worker.submit(&command).unwrap(), Handoff::Offered, "the host offered the input");
        self.domain.own(self.scope.clone(), |owner| owner.record_receipt(command, receipt(Handoff::Uncertain))).unwrap();
        self.sealed();
        true
    }

    /// Claims and records the next waiting control but does not send it: the crash state a daemon
    /// leaves when it dies after recording a control and before the host receives it.
    pub(crate) fn claim_and_record_control_without_sending(&mut self) -> bool {
        self.sealed();
        let Some(permit) = self.controls.pop_front() else {
            return false;
        };
        assert!(self.domain.own(self.scope.clone(), |owner| owner.claim_control(permit)).unwrap().0, "the control was claimed");
        let attempt = self.sealed().control_attempts.pop().expect("the claim issued a control attempt");
        let generation = self.worker.owner_generation().unwrap();
        let worker = &mut self.worker;
        self.domain.own(self.scope.clone(), |owner| owner.record_control(attempt, generation, |attempt| worker.prepare_control(attempt))).unwrap();
        self.sealed();
        true
    }

    pub fn pending_controls(&mut self) -> usize {
        self.sealed();
        self.controls.len()
    }

    pub fn pending_permits(&mut self) -> usize {
        self.sealed();
        self.permits.len()
    }

    pub fn waits_for_host(&mut self) -> bool {
        self.expects_host().unwrap()
    }

    pub fn stop(&mut self) -> Result<(), Failed> {
        let stopped = self.worker.stop().map_err(adapter("stopping the SDK host"));
        if self.native_session.is_none() && let Some(exit) = self.worker.host_exit() {
            if let Err(error) = std::fs::write(self.worker.state_directory().join(LAST_ERRORS), &exit.errors) {
                log!("could not keep the last errors of the SDK host of {}: {error}", self.task);
            }
            log!("the SDK host of {} {} before its Claude said anything; {}; its last errors: {}", self.task, exit.how, self.who_ended_it(&exit), if exit.errors.is_empty() { "none" } else { &exit.errors });
        }
        stopped
    }

    /// Who ended the host, as far as Alondra can know: its own kill or stop is recorded, and a
    /// signal nothing of Alondra sent is named as undetermined, never guessed.
    fn who_ended_it(&self, exit: &alondra_engine_ports::agent_workers::HostExit) -> String {
        if let Some(why) = self.killed_by_alondra {
            return format!("Alondra killed it because {why}");
        }
        if self.worker.state_directory().join(STOPPED_BY_ALONDRA).exists() {
            return "Alondra stopped it".to_owned();
        }
        if exit.how.contains("signal") {
            return "no stop or kill of Alondra preceded it: another program or the system sent that signal, and which one cannot be determined".to_owned();
        }
        "no stop or kill of Alondra preceded it".to_owned()
    }

    /// Once its host was asked to interrupt its turn and stop, reads and commits what the host still
    /// says, the turn's interrupted result among it, until a read finds the host closed: a step that
    /// could not acknowledge an event took it for closed with more left to read. A host still open
    /// `interrupt_grace` after the request, by the clock or by the polls that found it silent, is
    /// killed: its turn then has no result to record, and ends with the host as the turn of any
    /// host that was lost.
    fn settle_interrupt(&mut self) {
        self.settling = true;
        let deadline = clock::instant() + self.interrupt_grace;
        let mut silent = Duration::ZERO;
        loop {
            if silent >= self.interrupt_grace || clock::instant() >= deadline {
                log!("the host of {} stayed open {}s after it was asked to interrupt its turn and stop: it is killed", self.task, self.interrupt_grace.as_secs_f64());
                self.killed_by_alondra = Some("it stayed open after it was asked to interrupt its turn and stop");
                if let Some(Err(error)) = self.worker.stopper().map(|host| host.kill()) {
                    log!("could not kill the SDK host of {}: {error}", self.task);
                }
                return;
            }
            match self.worker.readable(WAKE) {
                Ok(true) => {
                    if let Err(error) = self.observe() {
                        if !self.host_closed {
                            log!("could not read what the host of {} said while it interrupted its turn: {error}", self.task);
                        }
                        return;
                    }
                }
                Ok(false) => silent += WAKE,
                Err(_) => return,
            }
        }
    }

    /// The host this driver owns closed while the daemon runs, as a crash of Node or of the host
    /// does: what is left of its group ends, and a host that resumes the same Claude session takes
    /// its place, as a daemon that comes back does (`adopt`). The ended host's journal says what it
    /// took; the task asks the user how to go on, and what it is told next reaches that session.
    pub fn replace_ended_host(mut self, backend: &SdkBackend, plugin: Option<&std::path::Path>) -> Result<Driver, Failed> {
        if self.moves_to_this_release {
            mark_stopped_by_alondra(self.worker.state_directory());
        } else if self.owner_failed && !self.host_closed {
            mark_stopped_as_failed(self.worker.state_directory());
        }
        self.stop()?;
        let (domain, task, handoffs, node) = (Arc::clone(&self.domain), self.task.clone(), Arc::clone(&self.handoffs), self.agent.clone());
        drop(self);
        let mut next = adopt_of(domain, backend, task, plugin, Some(&node))?;
        next.handoffs = handoffs;
        Ok(next)
    }

    /// Whether the task runs on another node by now, or on none: this owner's host belongs to an
    /// execution that ended, and adopting or losing the task's host would take another node's.
    fn superseded(&self) -> bool {
        !runs_on(&self.domain.state(), &self.task, &self.agent)
    }

    /// Whether the owner should put a host that resumes the session in place of its own: its host
    /// closed or its connection to it failed, which a host that is dying shows before its exit, or
    /// a step of the owner itself failed. Each end counts among the task's failures in a row, which
    /// bound the replacements. The replacement stops what is left of the host and waits for its
    /// exit before it reads the host's lock, so whether the host ended is a fact, never a guess.
    pub fn host_to_replace(&self) -> bool {
        self.host_to_replace_unheld() && !crate::provider_transition::holds_execution(&*self.domain,&self.task)
    }

    /// Whether the owner would put a new host in place of its own if no change of the task's
    /// selection or role held its execution.
    fn host_to_replace_unheld(&self) -> bool {
        (self.host_closed || self.owner_failed || self.moves_to_this_release) && self.native_account_refusal.is_none()
    }
}

impl Drop for Driver {
    fn drop(&mut self) {
        self.end_hold(&|| {});
    }
}

/// Marks, in the host's folder, that Alondra itself ends the host: the daemon stops it, or its
/// owner failed. The daemon that takes the ended host over reads it, so the end does not count as
/// one of a session that keeps closing; the folder, and the mark with it, is archived when a new
/// host takes its place. A mark that cannot be written leaves the end counted as the session's.
const STOPPED_BY_ALONDRA: &str = "stopped-by-alondra";
const HALT_GRACE: Duration = Duration::from_secs(10);
/// The content of the mark of a host Alondra stopped for writing nothing or for a failure of its
/// owner: that end counts as a failure. Any other mark, an empty one of an earlier release
/// included, is a stop that says nothing of the session.
const STOPPED_AS_FAILED: &[u8] = b"failed";
/// What the host last wrote among its errors, kept in its folder for the one that takes it over.
const LAST_ERRORS: &str = "last-errors";
/// Adds what the native of an ended host said on its error output to the last errors of that host,
/// once however many takeovers read its journal: the host reports it after its native's exit, when
/// its owner no longer reads it.
fn keep_error_output(state_directory: &std::path::Path, task: &TaskId, said: &str) {
    let kept = std::fs::read_to_string(state_directory.join(LAST_ERRORS)).unwrap_or_default();
    if kept.contains(said) {
        return;
    }
    log!("before the SDK host of {task} ended, its agent said: {said}");
    let errors = if kept.is_empty() { said.to_owned() } else { format!("{kept}\n{said}") };
    if let Err(error) = std::fs::write(state_directory.join(LAST_ERRORS), errors) {
        log!("could not keep the last errors of the SDK host of {task}: {error}");
    }
}
/// In the folder of a host whose end the domain recorded, or whose start it counted as failed. The folder is archived when a new host
/// takes its place, so each host counts once however many takeovers read it.
const END_COUNTED: &str = "end-counted";
fn mark_end_counted(state_directory: &std::path::Path) {
    if let Err(error) = std::fs::write(state_directory.join(END_COUNTED), b"") {
        log!("could not mark that the end of the SDK host in {} was counted: {error}", state_directory.display());
    }
}
fn mark_stopped_by_alondra(state_directory: &std::path::Path) {
    mark_stopped(state_directory, b"");
}
fn mark_stopped_as_failed(state_directory: &std::path::Path) {
    mark_stopped(state_directory, STOPPED_AS_FAILED);
}
fn mark_stopped(state_directory: &std::path::Path, why: &[u8]) {
    if let Err(error) = std::fs::write(state_directory.join(STOPPED_BY_ALONDRA), why) {
        log!("could not mark the stop of the SDK host in {} as Alondra's own: {error}", state_directory.display());
    }
}
/// A host this daemon launched that no owner will hold, because what came after its launch
/// failed: it is ended by the lock it holds, so no host runs with no owner.
fn end_launched(domain: &dyn Runtime, directory: &std::path::Path, failed: Failed) -> Failed {
    mark_stopped_by_alondra(directory);
    match alondra_engine_ports::agent_host::of(domain.ports()).and_then(|hosts| hosts.end_holders(directory)) {
        Ok(_) => failed,
        Err(error) => Failed { why: format!("{}; its new host did not stop: {error}", failed.why), ..failed },
    }
}
/// A live host goes on: a mark left by a stop that did not end it, or by a takeover that could not
/// reach it, no longer applies.
fn remove_mark(mark: &std::path::Path) {
    if let Err(error) = std::fs::remove_file(mark)
        && error.kind() != std::io::ErrorKind::NotFound
    {
        log!("could not remove a mark of an SDK host that goes on ({}): {error}", mark.display());
    }
}

/// Commits what the host observed. What the domain refuses never stops the node: the observation
/// commits again without it, and the second value says what of the task's lifecycle it left out.
#[allow(clippy::too_many_arguments)]
pub(crate) fn commit_observation(domain: &dyn Runtime, scope: &AuthorityScope, binding: &ProviderBinding,
    generation: u64, batch: &OrderedObservation, normalizer: &dyn alondra_agent_application::ObservationNormalizer, home: &std::path::Path,identity:Option<&NativeAccountIdentity>) -> Result<(alondra_store::ObservationAcceptance, Vec<String>), StoreError> {
    let stage = |probe: bool| domain
        .own(scope.clone(), |owner| {
            let acceptance = owner.stage_observation_with_identity(binding, generation, batch, normalizer, home, probe,identity.map(|identity| identity as &dyn crate::domain_store::KnownIdentity))?;
            if probe && !owner.unrecorded().is_empty() && owner.work_is_over(batch.execution.task()) {
                return Err(StoreError::Domain(alondra_domain_model::DomainError::new("work_is_over", owner.unrecorded().join("; "))));
            }
            Ok((acceptance, owner.unrecorded().to_vec()))
        })
        .map(|(staged, _)| staged);
    let staged = match stage(false) {
        Err(StoreError::Domain(refusal)) => {
            log!("the domain refused part of what an SDK host observed ({}): it commits without it", refusal.message);
            stage(true)
        }
        staged => staged,
    };
    let error = match staged {
        Err(error) => error,
        staged => return staged,
    };
    let Some(reason) = crate::domain_store::DiscardReason::of(&error) else { return Err(error) };
    log!("observation {} of {} could not be settled ({}: {}): it is discarded and the task goes on", batch.cursor, batch.execution.task(), reason.code(), store_text(&error));
    domain
        .own(scope.clone(), |owner| Ok((owner.discard_observation(binding, generation, batch, normalizer, reason)?, Vec::new())))
        .map(|(staged, _)| staged)
}

/// Another input goes to the host first: the store issues this one's permit again once it may.
fn out_of_turn(error: &anyhow::Error) -> bool {
    matches!(error.downcast_ref::<alondra_store::Error>(), Some(alondra_store::Error::OfferOrder))
}

fn stale(error: &anyhow::Error) -> bool {
    matches!(
        error.downcast_ref::<alondra_store::Error>(),
        Some(alondra_store::Error::StalePermit)
    )
}

fn failed_step(driver: &Driver, error: &Failed) {
    log!("the SDK owner of {} stopped: {error}", driver.task);
    driver.domain.owner_failed(error.to_string());
}

/// Runs the owner on a thread of its own until it is told to stop or the host goes.
pub struct Owner {
    /// Set before its host is asked to stop: the end of the host that follows is the owner's own.
    stopped: Arc<AtomicBool>,
    /// The owner ended on its own, its host stopped: it owns nothing any more.
    ended: Arc<AtomicBool>,
    /// The stop it was told is a close: Claude's running turn ends as an interrupted turn first.
    interrupt: Arc<AtomicBool>,
    /// `idle_release` asks the owner to close its host, which it does between two steps.
    release: Arc<AtomicBool>,
    domain: Arc<dyn Runtime>,
    /// A holder that panics leaves it whole, so it is recovered: one assignment or a read.
    host: Arc<Mutex<Option<HostStop>>>,
    agent: AgentId,
    task: TaskId,
    /// The host's folder, where its stop is marked as Alondra's own.
    state_directory: std::path::PathBuf,
    thread: Option<std::thread::JoinHandle<Result<(), Failed>>>,
    /// The daemon went as a crash takes it, or the owner panicked: it lets go of its host without
    /// stopping it, for an owner that takes it over.
    crashed: Arc<AtomicBool>,
    /// Shared with the driver of each host the owner runs.
    handoffs: Arc<Handoffs>,
}

impl Owner {
    pub fn spawn(mut driver: Driver) -> Self {
        let stopped = Arc::new(AtomicBool::new(false));
        let interrupt = Arc::new(AtomicBool::new(false));
        let interrupting = Arc::clone(&interrupt);
        let release = Arc::new(AtomicBool::new(false));
        let releasing = Arc::clone(&release);
        let domain = Arc::clone(&driver.domain);
        let host = Arc::new(Mutex::new(driver.worker.stopper()));
        let current = Arc::clone(&host);
        let agent = driver.agent.clone();
        let task_of_owner = driver.task.clone();
        let state_directory = driver.worker.state_directory().to_path_buf();
        let flag = Arc::clone(&stopped);
        let domain_of_owner = Arc::clone(&domain);
        let ended = Arc::new(AtomicBool::new(false));
        let ending = Arc::clone(&ended);
        let finished = Arc::clone(&ended);
        let crashed = Arc::new(AtomicBool::new(false));
        let crashing = Arc::clone(&crashed);
        let handoffs = Arc::clone(&driver.handoffs);
        let thread = alondra_core::clock::spawn_named_thread(Some(format!("sdk-owner-{}", driver.task)), move || {
            let (owned, watched, gone, ended_by) = (driver.task.clone(), Arc::clone(&flag), Arc::clone(&crashing), Arc::clone(&domain_of_owner));
            let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
            let told = || flag.load(Ordering::SeqCst);
            let mut lost_because = None;
            loop {
                while !told() && !driver.moves_to_this_release && !driver.releases {
                    if releasing.load(Ordering::SeqCst) {
                        match driver.settle_release() {
                            Ok(settled) => if settled { releasing.store(false, Ordering::SeqCst) },
                            Err(error) => {
                                releasing.store(false, Ordering::SeqCst);
                                log!("could not read what the host of {} said before closing it: {error}", driver.task);
                            }
                        }
                    }
                    if driver.releases {
                        break;
                    }
                    // A request to close the host ends the owner's wait at once, as a stop does:
                    // the host closes at the instant `idle_release` asks, not on a later wake.
                    let woken = || told() || releasing.load(Ordering::SeqCst);
                    if let Err(error) = driver.step(&woken) {
                        // Told to stop, the owner ended its host itself: what the host's end
                        // breaks in the step it was reading is that end, not a failure.
                        if !told() {
                            failed_step(&driver, &error);
                        }
                        break;
                    }
                    if driver.delivered_with_work_left() {
                        driver.releases = driver.may_release_host();
                    }
                }
                if told() {
                    break;
                }
                if driver.releases {
                    match driver.release_host() {
                        Ok(()) => {
                            driver.let_go();
                            driver.end_hold(&|| ending.store(true, Ordering::SeqCst));
                            if let Some(hook) = driver.before_release_ends.take() {
                                hook();
                            }
                            log!("{} rests with nothing in its host: the host closed and its session waits for its next input", driver.task);
                            let capability = driver.ended_capability();
                            drop(driver);
                            capability.revoke();
                            return Ok(());
                        }
                        Err(error) => {
                            log!("the host of {} closed, but the node did not stay without one: {error}", driver.task);
                            driver.releases = false;
                            driver.replacement = false;
                            driver.host_closed = true;
                        }
                    }
                }
                if driver.superseded() {
                    log!("the SDK owner of {} ended: its node {} is no longer the one the task runs on", driver.task, driver.agent);
                    break;
                }
                let backend = driver.domain.sdk().map(|(backend, _)| backend.clone());
                if driver.host_to_replace_unheld() && crate::provider_transition::holds_execution(&*driver.domain, &driver.task) {
                    log!("the host of {} closed while a change of its selection or role holds its execution: its owner steps aside and the change goes on", driver.task);
                    break;
                }
                let Some(backend) = backend.filter(|_| driver.host_to_replace()) else {
                    lost_because = driver.native_account_refusal.clone()
                        .or_else(|| Some("its new host stopped before it could take the task's next message".to_owned()));
                    break;
                };
                let relaunches = if driver.replacement { driver.relaunches + 1 } else { 0 };
                let failed = driver.domain.state().tasks.get(&driver.task).map_or(0, |task| task.host_failures.in_row as usize);
                if driver.replacement {
                    driver.domain.pause_for_seals(pause_before_relaunch(driver.relaunches), &told);
                    if told() {
                        break;
                    }
                } else if failed > 0 {
                    driver.domain.pause_for_seals(pause_before_relaunch(failed - 1), &told);
                    if told() {
                        break;
                    }
                }
                let task = driver.task.clone();
                let plugin = driver.plugin.clone().or_else(|| driver.domain.ports().plugins().node(driver.domain.home()));
                let moved = driver.moves_to_this_release;
                let ended = driver.native_failure.take();
                let waited = relaunch_wait(driver.relaunches);
                let controls = std::mem::take(&mut driver.controls);
                let node = driver.agent.clone();
                driver.domain.replacement_starts();
                match driver.replace_ended_host(&backend, plugin.as_deref()) {
                    Ok(mut next) => {
                        *current.lock_or_recover("the SDK host stop") = next.worker.stopper();
                        next.relaunches = relaunches;
                        if relaunches > 0 {
                            let why = ended.map_or_else(|| "before taking its input".to_owned(), |failure| format!("before taking its input ({failure})"));
                            log!("the new SDK host of {task} ended {why}: after {}s a new host that resumes the same session took its place (relaunch {relaunches})", waited.as_secs());
                        } else if moved {
                            next.controls.extend(controls);
                            log!("{task} rested on the SDK host of the release before: a host of this release that resumes the same session took its place");
                        } else {
                            log!("the SDK host of {task} ended under this daemon: a host that resumes the same session took its place");
                        }
                        driver = next;
                    }
                    Err(failed) => {
                        ending.store(true, Ordering::SeqCst);
                        if failed.stepped_aside {
                            log!("the owner of {task} ended: {failed}");
                            if domain_of_owner.state().cannot_start(&task) {
                                give_up_new_session(&*domain_of_owner, &task, &failed.why);
                            }
                        } else if !failed.no_space {
                            give_up(&*domain_of_owner, &task, &failed.why, false, Some(&node), failed.cause);
                        } else if runs_on(&domain_of_owner.state(), &task, &node) {
                            end_dead_host_claims(&*domain_of_owner, &task, Some(&node));
                            not_taken(&*domain_of_owner, &task, failed);
                        } else {
                            log!("the node {node} was not taken over, and {task} no longer runs on it: {failed}");
                        }
                        return Ok(());
                    }
                }
            }
            if crashing.load(Ordering::SeqCst) {
                return Ok(());
            }
            // Told to stop, or ended by its own failure, the owner stops its host and waits for
            // it: no host is left running with no owner. Only a daemon that exits whole leaves
            // its hosts running, for the daemon that comes back to adopt.
            if interrupting.load(Ordering::SeqCst)
                && let Some(host) = driver.worker.stopper()
                && let Err(error) = host.request_after_interrupt()
            {
                log!("could not ask the SDK host of {} to interrupt its turn and stop: {error}", driver.task);
            }
            if interrupting.load(Ordering::SeqCst) {
                driver.settle_interrupt();
            }
            let stopped = driver.stop();
            if let Err(error) = &stopped {
                log!("the SDK host of {} did not stop cleanly: {error}", driver.task);
            }
            if let Some(why) = lost_because {
                driver.end_hold(&|| ending.store(true, Ordering::SeqCst));
                driver.domain.owner_gives_up();
                give_up(&*driver.domain, &driver.task, &why, driver.native_signed_out, Some(&driver.agent), None);
            }
            let capability = driver.ended_capability();
            drop(driver);
            capability.revoke();
            stopped
            }));
            let crashed = gone.load(Ordering::SeqCst);
            if ran.is_err() {
                gone.store(true, Ordering::SeqCst);
            }
            if !watched.load(Ordering::SeqCst) && !crashed {
                // The takeover this asks for may look before the thread returns: the owner reads as ended first.
                finished.store(true, Ordering::SeqCst);
                owner_ended(&*ended_by, &owned, if ran.is_err() { OwnerEndCause::Panicked } else { OwnerEndCause::Stopped });
                ended_by.owner_end_recorded();
            }
            ran.unwrap_or_else(|_| Err(Failed::new(format!("the SDK owner of {owned} panicked"))))
        })
        .expect("spawning the SDK owner");
        Self { stopped, ended, interrupt, release, domain, host, agent, task: task_of_owner, state_directory, thread: Some(thread), crashed, handoffs }
    }

    /// Asks the owner to close its host once its task rests with nothing in it.
    pub(crate) fn ask_to_release(&self) {
        self.release.store(true, Ordering::SeqCst);
        self.domain.wake_seals();
    }

    pub(crate) fn agent(&self) -> &AgentId {
        &self.agent
    }

    /// The owner goes as a daemon that crashes takes it: its connection to the host closes and
    /// nothing is recorded or stopped, so the host runs on for the daemon that comes back.
    fn crash(mut self) {
        self.crashed.store(true, Ordering::SeqCst);
        self.stopped.store(true, Ordering::SeqCst);
        self.domain.wake_seals();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }

    /// The owner ended on its own, or its thread is gone, a panic included: it owns nothing.
    pub(crate) fn ended(&self) -> bool {
        self.ended.load(Ordering::SeqCst) || self.thread.as_ref().is_some_and(std::thread::JoinHandle::is_finished)
    }

    /// The node's host, while the owner holds one.
    fn host(&self) -> Option<HostStop> {
        if self.ended() {
            return None;
        }
        self.host.lock_or_recover("the SDK host stop").clone()
    }

    /// Tells the owner to stop, lets an input or control it is handing to the host get its receipt,
    /// asks its host to stop so a read blocked on it returns, and waits until the owner has seen the
    /// host exit and its whole process group end. An error says the group did not empty, or the
    /// owner could not see it end.
    pub(crate) fn stop(&mut self) -> Result<(), Failed> {
        self.end()
    }

    /// Stops the host as `stop` does, once a turn Claude is running has ended as an interrupted
    /// turn: the close of a node whose task is over.
    pub(crate) fn close(&mut self) -> Result<(), Failed> {
        self.interrupt.store(true, Ordering::SeqCst);
        self.end()
    }

    /// Closes the host of a task that is over: `halt`, and the task's history lists the commands
    /// that ran in process groups of their own, which the end of the host's group alone leaves running.
    pub(crate) fn close_every_process(&mut self) -> Result<(), Failed> {
        let commands = self.host().map_or_else(Vec::new, |host| commands_of(&host, &self.agent));
        self.halt()?;
        record_commands_stopped(&*self.domain, &self.task, StoppedAtRecord::Close, commands);
        Ok(())
    }

    /// Stops the host as `close` does and ends every process under it. Each command Claude runs
    /// has a group of its own, so the end of the host's group leaves those running.
    pub fn halt(&mut self) -> Result<(), Failed> {
        let host = self.host();
        let tree = host.as_ref().map_or(Ok(vec![]), HostStop::tree);
        let closed = self.close();
        let ended = tree.and_then(|tree| host.map_or(Ok(()), |host| host.end_tree(&tree, HALT_GRACE)));
        closed?;
        ended.map_err(|error| Failed::new(format!("the processes of the SDK host of {} did not end: {error}", self.agent)))
    }

    fn end(&mut self) -> Result<(), Failed> {
        // Once the owner ended, the folder may already be that of the host that took its place.
        if !self.ended() {
            mark_stopped_by_alondra(&self.state_directory);
        }
        self.stopped.store(true, Ordering::SeqCst);
        self.domain.wake_seals();
        self.handoffs.stop();
        let interrupt = self.interrupt.load(Ordering::SeqCst);
        if let Some(host) = self.host.lock_or_recover("the SDK host stop").as_ref()
            && let Err(error) = if interrupt { host.request_after_interrupt() } else { host.request() }
        {
            log!("could not ask the SDK host of {} to stop: {error}", self.agent);
        }
        match self.thread.take().map(std::thread::JoinHandle::join) {
            None => Ok(()),
            Some(Ok(stopped)) => stopped,
            Some(Err(_)) => Err(Failed::new(format!("the SDK owner of {} panicked", self.agent))),
        }
    }
}

impl Drop for Owner {
    fn drop(&mut self) {
        if !self.crashed.load(Ordering::SeqCst) {
            let _ = self.stop();
        }
    }
}

#[cfg(test)]
#[cfg(feature = "whole-engine")]
pub use crate::engine_fixtures::owner as fixtures;
#[cfg(test)]
#[cfg(feature = "whole-engine")]
#[path = "sdk_owner/step_fixtures.rs"]
mod step_fixtures;
#[cfg(test)]
#[cfg(feature = "whole-engine")]
#[cfg(not(feature = "codex"))]
#[path = "sdk_owner/tests.rs"]
mod tests;
#[cfg(test)]
#[cfg(feature = "whole-engine")]
#[cfg(not(feature = "codex"))]
#[path = "sdk_owner/carry_on_tests.rs"]
mod carry_on_tests;
#[cfg(test)]
#[cfg(feature = "codex")]
#[path = "sdk_owner/codex_tests.rs"]
mod codex_tests;
#[cfg(test)]
#[cfg(not(feature = "whole-engine"))]
#[path = "sdk_owner/provider_names_tests.rs"]
mod provider_names_tests;
#[cfg(test)]
#[cfg(feature = "antigravity")]
#[path = "sdk_owner/antigravity_tests.rs"]
mod antigravity_tests;

/// A door the retake threads of a test wait at after waking the domain's waiters, closed only
/// while the test holds it.
#[derive(Default)]
pub struct HoldAfterWaking {
    held: Mutex<bool>,
    opened: std::sync::Condvar,
}

pub struct HeldAfterWaking<'a>(&'a HoldAfterWaking);

impl Drop for HeldAfterWaking<'_> {
    fn drop(&mut self) {
        *self.0.held.lock_or_recover("the retake hold") = false;
        self.0.opened.notify_all();
    }
}

impl HoldAfterWaking {
    /// Holds the door until what it returns is dropped, a failing test included.
    pub fn hold(&self) -> HeldAfterWaking<'_> {
        *self.held.lock_or_recover("the retake hold") = true;
        HeldAfterWaking(self)
    }

    fn wait(&self) {
        let mut held = self.held.lock_or_recover("the retake hold");
        while *held {
            held = self.opened.wait(held).unwrap_or_else(std::sync::PoisonError::into_inner);
        }
    }
}

/// What this daemon keeps about the SDK hosts it owns and the executions it takes over.
#[derive(Default)]
pub struct Owners {
    /// A holder that panics leaves it whole, so it is recovered: `add_sdk_owner` takes, partitions
    /// and puts back the list with only field and atomic reads in between; the hosts stop outside
    /// it.
    pub held: Mutex<Vec<Owner>>,
    /// The executions being taken over again, each with its task, while that runs.
    /// A holder that panics leaves it whole, so it is recovered: a retain and then one push of a
    /// thread already spawned.
    pub retakes: Mutex<Vec<(TaskId, Retake)>>,
    /// Set, under `retakes`, while every owner stops: a takeover asked for then, as when a host the
    /// stop ends leaves its task resumed with no owner, would start a host nothing stops.
    stopping_owners: AtomicBool,
    /// Holds each retake's thread after it woke the waiters on the domain, until the test lets it
    /// return: what reads a retake as under way must not need its thread to have returned.
    pub retakes_held_after_waking: HoldAfterWaking,
    /// The tasks whose SDK execution is in hand, with how many hold it: a launch or a takeover
    /// under way, or the driver of its host. Nothing takes over an execution in hand.
    /// A holder that panics leaves it whole, so it is recovered: one count up or down.
    pub in_hand: Mutex<BTreeMap<TaskId, usize>>,
    /// The tasks whose worktree moves, which nothing takes in hand meanwhile: read and changed under
    /// `in_hand`, and whoever waits does it on `worktree_moved`.
    /// A holder that panics leaves it whole, so it is recovered: one insert or one remove.
    worktree_moving: Mutex<BTreeSet<TaskId>>,
    worktree_moved: std::sync::Condvar,
    /// The tasks whose worktree could not move because their execution was in hand: its end wakes
    /// the domain.
    /// A holder that panics leaves it whole, so it is recovered: one insert or one remove.
    worktree_waits: Mutex<BTreeSet<TaskId>>,
    /// The tasks whose execution a takeover is taking now: another takeover of the same task waits
    /// for it on `takeover_done`, so two never reserve an owner and start a host at once.
    /// A holder that panics leaves it whole, so it is recovered: one insert or one remove.
    pub(crate) taking_over: Mutex<BTreeSet<TaskId>>,
    pub(crate) takeover_done: std::sync::Condvar,
    /// The executions whose takeover found the disk full: taken over again once the machine watch
    /// measures space, never given up for it.
    /// A holder that panics leaves it whole, so it is recovered: one insert or one take.
    pub waiting_for_space: Mutex<BTreeSet<TaskId>>,
    /// The tasks the user chose «Try again» for before this start took its hosts over.
    /// A holder that panics leaves it whole, so it is recovered: one insert or one take.
    manual_before_start: Mutex<BTreeSet<TaskId>>,
    /// One lock per task, taken while a launch checks that its session can open and recovers it,
    /// so two launches at once make one folder and one new session.
    recoveries: Mutex<BTreeMap<TaskId, Arc<Mutex<()>>>>,
    /// The tasks whose lost host the user already heard of, until a takeover works again.
    pub(crate) host_losses_told: Mutex<BTreeSet<TaskId>>,
    /// The tasks whose session took no turn on the input offered again: their owner puts a host
    /// that resumes the same session in place of its own, and the input waits for a slot.
    pub requeues: Mutex<BTreeSet<TaskId>>,
    /// The tasks whose owner panics the next time it steps, as a fault in the owner's own code does.
    panics: Mutex<BTreeSet<TaskId>>,
    after_owner_reserved: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    after_permits_reserved: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    after_owner_ended: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    before_giving_up: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    before_replacement: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    while_owners_stop: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    takeover_waits: Mutex<Option<Box<dyn FnMut() + Send>>>,
    owner_failures: Mutex<Option<Box<dyn Fn(String) + Send>>>,
    /// The nodes whose driver a test steps by hand, with no owner thread: they count as owned.
    pub driven_by_hand: Mutex<BTreeSet<AgentId>>,
}

impl Owners {
    /// The lock that serializes the recovery of `task`'s session.
    fn recovery_lock(&self, task: &TaskId) -> Arc<Mutex<()>> {
        Arc::clone(self.recoveries.lock_or_recover("the recovery locks").entry(task.clone()).or_default())
    }
}

alondra_engine_kernel_api::extension!(Owners);

pub trait SdkOwners {
    fn sdk_owners(&self) -> &Owners;

    /// Stops every SDK owner and waits for each host's exit; nothing of an SDK host outlives the
    /// daemon that owns it.
    fn stop_sdk_owners(&self);

    /// Waits until every execution being taken over again is taken, or has its card.
    fn join_retakes(&self);

    /// Whether this daemon owns the SDK host of `agent`: an owner of it runs and has not ended.
    fn owns_sdk_host(&self, agent: &AgentId) -> bool;

    /// The bytes the process group of every node host this daemon owns now holds, which is what a
    /// node costs. A group two owners name is measured once.
    fn node_footprints(&self) -> std::io::Result<BTreeMap<AgentId, u64>>;

    fn node_groups(&self) -> Vec<i32>;

    /// The process group of the host of each node this daemon owns.
    fn node_groups_by_agent(&self) -> BTreeMap<AgentId, i32>;

    /// Every owner goes as a crash of the daemon takes it, leaving its host running.
    fn crash_sdk_owners(&self);

    /// The owner of `task`'s host panics the next time it steps, leaving its host running.
    fn panic_sdk_owner(&self, task: &TaskId);

    /// Whether a takeover, retake or halt of an SDK execution is under way on a thread of its own.
    fn retaking(&self) -> bool;

    /// Keeps `owner` as the owner of its node's host, in place of any of that node that ended on
    /// its own. Those are joined once the list is released: their end may read it.
    fn add_sdk_owner(&self, owner: Owner);

    /// Asks the owner of `agent`'s host, if it holds one, to close it.
    fn ask_to_release_host(&self, agent: &AgentId);

    /// Stops the SDK host of `agent` and waits until it and its whole process group exited. `Ok`
    /// with nothing to stop when this daemon owns no host for it.
    fn stop_sdk_host(&self, agent: &AgentId) -> Result<(), Failed>;

    /// Stops the host of a node whose task is over, once the turn its Claude runs, if any, has
    /// ended as an interrupted turn.
    fn close_sdk_host(&self, agent: &AgentId) -> Result<(), Failed>;

    /// Stops the host of a paused node as `close_sdk_host` does, and every process under it. `None`
    /// when this daemon owns no host for it.
    fn halt_sdk_host(&self, agent: &AgentId) -> Option<Result<(), Failed>>;

    /// Runs `hook` once, as the next takeover has reserved its owner and not yet looked for the host.
    fn after_owner_reserved(&self, hook: impl FnOnce() + Send + 'static);

    /// Runs `hook` once, as the next owner has decided to replace its host and not yet begun.
    fn before_replacement(&self, hook: impl FnOnce() + Send + 'static);

    fn replacement_starts(&self);

    /// Runs `hook` once, as the next stop of every owner has joined the takeovers under way and
    /// not yet stopped the owners.
    fn while_owners_stop(&self, hook: impl FnOnce() + Send + 'static);

    /// Runs `hook` once, as the next takeover has taken the permits issued so far and not yet set up its owner.
    fn after_permits_reserved(&self, hook: impl FnOnce() + Send + 'static);

    fn permits_reserved(&self);

    /// Runs `hook` once, on the thread of the next owner that ends on its own, after it asked for
    /// its takeover and before the thread returns.
    fn after_owner_ended(&self, hook: impl FnOnce() + Send + 'static);

    fn owner_end_recorded(&self);

    /// Runs `hook` once, on the thread of the next owner that gives its task up, after it reads as
    /// ended and before it records why the task has no host.
    fn before_owner_gives_up(&self, hook: impl FnOnce() + Send + 'static);

    fn owner_gives_up(&self);

    fn owner_reserved(&self);

    /// Runs `hook` each time a takeover waits for another of the same task.
    fn on_takeover_wait(&self, hook: impl FnMut() + Send + 'static);

    fn takeover_waited(&self);

    /// Every failure an SDK owner reports from now on.
    fn owner_failures(&self) -> std::sync::mpsc::Receiver<String>;

    /// Calls `hook` with every failure an SDK owner reports from now on.
    fn on_owner_failure(&self, hook: impl Fn(String) + Send + 'static);

    fn owner_failed(&self, why: String);
}

impl<R: alondra_engine_ports::Runtime + ?Sized> SdkOwners for R {
    fn sdk_owners(&self) -> &Owners {
        alondra_engine_ports::extension(self.as_runtime())
    }

    fn stop_sdk_owners(&self) {
        let owners_of = self.sdk_owners();
        let retakes = {
            let mut retakes = owners_of.retakes.lock_or_recover("the retakes");
            owners_of.stopping_owners.store(true, Ordering::SeqCst);
            std::mem::take(&mut *retakes)
        };
        for (_, retake) in retakes {
            let _ = retake.join();
        }
        let hook = owners_of.while_owners_stop.lock_or_recover("the owners stop hook").take();
        if let Some(hook) = hook {
            hook();
        }
        let owners = std::mem::take(&mut *owners_of.held.lock_or_recover("the SDK owners"));
        log!("stopping {} SDK host(s)", owners.len());
        for mut owner in owners {
            match owner.stop() {
                Ok(()) => log!("the SDK host of {} and its process group exited", owner.agent()),
                Err(error) => log!("the SDK host of {} did not stop with the daemon: {error}", owner.agent()),
            }
        }
        owners_of.stopping_owners.store(false, Ordering::SeqCst);
    }

    fn join_retakes(&self) {
        let retakes = std::mem::take(&mut *self.sdk_owners().retakes.lock_or_recover("the retakes"));
        for (_, retake) in retakes {
            let _ = retake.join();
        }
    }

    fn owns_sdk_host(&self, agent: &AgentId) -> bool {
        if self.sdk_owners().driven_by_hand.lock_or_recover("the hosts driven by hand").contains(agent) {
            return true;
        }
        self.sdk_owners().held.lock_or_recover("the SDK owners").iter().any(|owner| owner.agent() == agent && !owner.ended())
    }

    fn node_footprints(&self) -> std::io::Result<BTreeMap<AgentId, u64>> {
        let hosts: Vec<(AgentId, HostStop)> = self.sdk_owners().held.lock_or_recover("the SDK owners").iter()
            .filter_map(|owner| owner.host().map(|host| (owner.agent().clone(), host))).collect();
        let mut seen = BTreeSet::new();
        let mut footprints = BTreeMap::new();
        for (agent, host) in hosts {
            if host.process_group().is_some_and(|group| seen.insert(group))
                && let Some(bytes) = host.footprint()?
            {
                footprints.insert(agent, bytes);
            }
        }
        Ok(footprints)
    }

    fn node_groups(&self) -> Vec<i32> {
        self.sdk_owners().held.lock_or_recover("the SDK owners").iter()
            .filter_map(|owner| owner.host().and_then(|host| host.process_group())).collect()
    }

    fn node_groups_by_agent(&self) -> BTreeMap<AgentId, i32> {
        self.sdk_owners().held.lock_or_recover("the SDK owners").iter()
            .filter_map(|owner| Some((owner.agent().clone(), owner.host()?.process_group()?))).collect()
    }

    fn retaking(&self) -> bool {
        self.sdk_owners().retakes.lock_or_recover("the retakes").iter().any(|(_, retake)| !retake.is_finished())
    }

    fn panic_sdk_owner(&self, task: &TaskId) {
        self.sdk_owners().panics.lock_or_recover("the owners that panic").insert(task.clone());
        self.wake_seals();
    }

    fn crash_sdk_owners(&self) {
        self.join_retakes();
        let owners = std::mem::take(&mut *self.sdk_owners().held.lock_or_recover("the SDK owners"));
        for owner in owners {
            owner.crash();
        }
    }

    fn add_sdk_owner(&self, owner: Owner) {
        let ended: Vec<Owner> = {
            let mut owners = self.sdk_owners().held.lock_or_recover("the SDK owners");
            let (ended, kept) = std::mem::take(&mut *owners).into_iter().partition(|held| held.agent() == owner.agent() && held.ended());
            *owners = kept;
            owners.push(owner);
            ended
        };
        drop(ended);
    }

    fn ask_to_release_host(&self, agent: &AgentId) {
        if let Some(owner) = self.sdk_owners().held.lock_or_recover("the SDK owners").iter().find(|owner| owner.agent() == agent && !owner.ended()) {
            owner.ask_to_release();
        }
    }

    fn stop_sdk_host(&self, agent: &AgentId) -> Result<(), Failed> {
        take_sdk_owner(self.as_runtime(), agent).map_or(Ok(()), |mut owner| owner.stop())
    }

    fn close_sdk_host(&self, agent: &AgentId) -> Result<(), Failed> {
        take_sdk_owner(self.as_runtime(), agent).map_or(Ok(()), |mut owner| owner.close_every_process())
    }

    fn halt_sdk_host(&self, agent: &AgentId) -> Option<Result<(), Failed>> {
        take_sdk_owner(self.as_runtime(), agent).map(|mut owner| owner.halt())
    }

    fn after_owner_reserved(&self, hook: impl FnOnce() + Send + 'static) {
        *self.sdk_owners().after_owner_reserved.lock_or_recover("the owner reserved hook") = Some(Box::new(hook));
    }

    fn before_replacement(&self, hook: impl FnOnce() + Send + 'static) {
        *self.sdk_owners().before_replacement.lock_or_recover("the replacement hook") = Some(Box::new(hook));
    }

    fn replacement_starts(&self) {
        let hook = self.sdk_owners().before_replacement.lock_or_recover("the replacement hook").take();
        if let Some(hook) = hook {
            hook();
        }
    }

    fn while_owners_stop(&self, hook: impl FnOnce() + Send + 'static) {
        *self.sdk_owners().while_owners_stop.lock_or_recover("the owners stop hook") = Some(Box::new(hook));
    }

    fn after_permits_reserved(&self, hook: impl FnOnce() + Send + 'static) {
        *self.sdk_owners().after_permits_reserved.lock_or_recover("the permits reserved hook") = Some(Box::new(hook));
    }

    fn permits_reserved(&self) {
        let hook = self.sdk_owners().after_permits_reserved.lock_or_recover("the permits reserved hook").take();
        if let Some(hook) = hook {
            hook();
        }
    }

    fn after_owner_ended(&self, hook: impl FnOnce() + Send + 'static) {
        *self.sdk_owners().after_owner_ended.lock_or_recover("the owner ended hook") = Some(Box::new(hook));
    }

    fn owner_end_recorded(&self) {
        let hook = self.sdk_owners().after_owner_ended.lock_or_recover("the owner ended hook").take();
        if let Some(hook) = hook {
            hook();
        }
    }

    fn before_owner_gives_up(&self, hook: impl FnOnce() + Send + 'static) {
        *self.sdk_owners().before_giving_up.lock_or_recover("the owner gives up hook") = Some(Box::new(hook));
    }

    fn owner_gives_up(&self) {
        let hook = self.sdk_owners().before_giving_up.lock_or_recover("the owner gives up hook").take();
        if let Some(hook) = hook {
            hook();
        }
    }

    fn owner_reserved(&self) {
        let hook = self.sdk_owners().after_owner_reserved.lock_or_recover("the owner reserved hook").take();
        if let Some(hook) = hook {
            hook();
        }
    }

    fn on_takeover_wait(&self, hook: impl FnMut() + Send + 'static) {
        *self.sdk_owners().takeover_waits.lock_or_recover("the takeover wait hook") = Some(Box::new(hook));
    }

    fn takeover_waited(&self) {
        if let Some(hook) = self.sdk_owners().takeover_waits.lock_or_recover("the takeover wait hook").as_mut() {
            hook();
        }
    }

    fn owner_failures(&self) -> std::sync::mpsc::Receiver<String> {
        let (sender, failures) = std::sync::mpsc::channel();
        self.on_owner_failure(move |why| drop(sender.send(why)));
        failures
    }

    fn on_owner_failure(&self, hook: impl Fn(String) + Send + 'static) {
        *self.sdk_owners().owner_failures.lock_or_recover("the owner failure hook") = Some(Box::new(hook));
    }

    fn owner_failed(&self, why: String) {
        if let Some(hook) = self.sdk_owners().owner_failures.lock_or_recover("the owner failure hook").as_ref() {
            hook(why);
        }
    }
}

fn take_sdk_owner(domain: &dyn Runtime, agent: &AgentId) -> Option<Owner> {
    let mut owners = domain.sdk_owners().held.lock_or_recover("the SDK owners");
    owners.iter().position(|owner| owner.agent() == agent && !owner.ended())
        .or_else(|| owners.iter().position(|owner| owner.agent() == agent))
        .map(|at| owners.remove(at))
}

/// Takes an SDK execution over again when a committed command asks for it.
pub struct Retakes;

impl crate::domain_runtime::CommitObserver for Retakes {
    fn committed(&self, domain: &dyn Runtime, command: &Command, state: &DomainState) {
        retake_lost(domain, command, state);
        retake_told(domain, command);
        move_after_card(domain, command, state);
    }
}

/// «Move to» an account, chosen on the card of a task whose new session Alondra could not launch
/// either or whose account does not start Alondra's tools, committed as its answer: the task goes on in a
/// new session on that account, with the records it already has.
fn move_after_card(domain: &dyn Runtime, command: &Command, state: &DomainState) {
    let Command::AnswerQuestion { interaction_id, option_id, .. } = command else { return };
    let Some(wanted) = option_id.strip_prefix(alondra_domain_model::MOVE_TO_PREFIX) else { return };
    let Some(card) = state.interactions.get(interaction_id).filter(|card| card.system_card.as_ref().is_some_and(SystemCard::moves_to_an_account)) else { return };
    let Scope::Task { task_id } = &card.scope else { return };
    let (Ok(account), Some(stamp), Some((_, runtime))) = (alondra_core::accounts::AccountKey::parse_wire(wanted), state.task_selection_stamp(task_id), domain.sdk()) else {
        return log!("the answer to the card of {task_id} names an account it cannot move to: {wanted}");
    };
    let task = task_id.clone();
    clock::spawn_thread(move || {
        if let Err(error) = crate::provider_transition::request_move(&*runtime, &Actor::System, &task, account, &stamp, || Ok(())) {
            log!("the move of {task} to the account its card offered failed: {}", error.message);
            lost(&*runtime, &task, &format!("its move to another account failed: {}", error.message));
        }
    });
}

/// «Try again», chosen on the card of a task whose SDK execution could not be taken over and
/// committed as its answer: the daemon takes the execution over again.
fn retake_lost(domain: &dyn Runtime, command: &Command, state: &DomainState) {
    let Command::AnswerQuestion { interaction_id, option_id, .. } = command else { return };
    if option_id != alondra_domain_model::RETAKE {
        return;
    }
    let Some(Scope::Task { task_id }) = state.interactions.get(interaction_id).map(|card| &card.scope) else { return };
    retake_manually(domain, task_id.clone());
}

/// Something was told to the node of an SDK task whose execution no owner of this daemon
/// holds: a host that resumes its session takes it over, so what it was told reaches it.
fn retake_told(domain: &dyn Runtime, command: &Command) {
    if let Command::TellNode { task_id, .. } = command
        && domain.state().tasks.get(task_id).is_none_or(|task| task.slot.liveness() != Liveness::Unknown) {
        take_if_unowned(domain, task_id);
    }
    if let Some(task) = answered_without_the_gate(&domain.state(), command) {
        take_if_unowned(domain, &task);
    }
    if let Command::SetModel { task_id, .. } | Command::SetPermissionMode { task_id, .. } | Command::ReadMcpStatus { task_id }
        | Command::ReconnectMcp { task_id, .. } | Command::StartMcpSignIn { task_id, .. } | Command::ClearMcpSignIn { task_id, .. } = command {
        wake_released(domain, task_id);
    }
}

/// The task whose card or case `command` answered, when its node goes on with no word of the gate:
/// the gate's look takes over the session of any other.
pub(crate) fn answered_without_the_gate(state: &DomainState, command: &Command) -> Option<TaskId> {
    let task = match command {
        Command::SettleStall { task_id, .. } => task_id,
        Command::AnswerQuestion { interaction_id, option_id, .. } if option_id != alondra_domain_model::RETAKE => match &state.interactions.get(interaction_id)?.scope {
            Scope::Task { task_id } => task_id,
            Scope::Orchestrator { .. } => return None,
        },
        _ => return None,
    };
    state.goes_on_without_the_gate(task).then(|| task.clone())
}

/// The SDK host of `agent` is one a test plays by hand, with no owner thread: it counts as owned.
pub fn drive_by_hand(domain: &dyn Runtime, agent: &AgentId) {
    domain.sdk_owners().driven_by_hand.lock_or_recover("the hosts driven by hand").insert(agent.clone());
}

/// What the rest of the engine asks of the owners of the SDK hosts.
pub struct Hosts;

impl alondra_engine_ports::hosts::SdkHosts for Hosts {
    fn owns(&self, runtime: &dyn Runtime, agent: &AgentId) -> bool {
        runtime.owns_sdk_host(agent)
    }

    fn node_footprints(&self, runtime: &dyn Runtime) -> std::io::Result<BTreeMap<AgentId, u64>> {
        runtime.node_footprints()
    }

    fn node_groups(&self, runtime: &dyn Runtime) -> BTreeMap<AgentId, i32> {
        runtime.node_groups_by_agent()
    }

    fn node_groups_by_agent(&self, runtime: &dyn Runtime) -> Vec<(AgentId, i32)> {
        runtime.sdk_owners().held.lock_or_recover("the SDK owners").iter()
            .filter_map(|owner| owner.host().and_then(|host| host.process_group()).map(|group| (owner.agent().clone(), group)))
            .collect()
    }

    fn recover_blocked(&self, runtime: &dyn Runtime, task: TaskId, agent: AgentId, host: alondra_process_group::Member, message: &'static str) -> bool {
        recover_blocked(runtime, task, agent, host, message)
    }

    fn stop(&self, runtime: &dyn Runtime, agent: &AgentId) -> Result<(), Failed> {
        runtime.stop_sdk_host(agent)
    }

    fn requeue(&self, runtime: &dyn Runtime, task: &TaskId) {
        runtime.sdk_owners().requeues.lock_or_recover("the requeued tasks").insert(task.clone());
        runtime.wake_seals();
    }

    fn halt(&self, runtime: &dyn Runtime, task: TaskId, agent: AgentId) {
        halt(runtime, task, agent);
    }

    fn take_if_unowned(&self, runtime: &dyn Runtime, task: &TaskId) -> Claim {
        take_if_unowned(runtime, task)
    }

    fn execution_hold(&self, runtime: &dyn Runtime, task: &TaskId) -> Option<ExecutionHold> {
        execution_hold(runtime, task)
    }

    fn close_hosts_of_ended_nodes(&self, runtime: &dyn Runtime, state: &DomainState) {
        close_hosts_of_ended_nodes(runtime, state);
    }

    fn retake_waiting_for_space(&self, runtime: &dyn Runtime) {
        retake_waiting_for_space(runtime);
    }

    fn original_directory(&self, runtime: &dyn Runtime, task: &TaskId) -> Result<Option<String>, Failed> {
        original_directory(runtime, task)
    }

    fn require_recoverable_session(&self, runtime: &dyn Runtime, task: &TaskId, provider: Provider, account: &alondra_core::accounts::AccountId, directory: &str) -> Result<(), Failed> {
        let (backend, _) = runtime.sdk().ok_or_else(|| Failed::new(crate::sdk_backend::NO_HOST.into()))?;
        require_recoverable_session(runtime, backend, task, provider, account, directory)
    }

    fn prepare_reopening(&self, runtime: &dyn Runtime, task: &TaskId, provider: Provider, account: &alondra_core::accounts::AccountId, directory: &std::path::Path, input: String, recover_directory: bool) -> Result<alondra_engine_ports::hosts::Reopening, Failed> {
        let (backend, _) = runtime.sdk().ok_or_else(|| Failed::new(crate::sdk_backend::NO_HOST.into()))?;
        prepare_reopening(runtime, backend, task, provider, account, directory, input, recover_directory).map(|reopening| alondra_engine_ports::hosts::Reopening(Box::new(reopening)))
    }

    fn end_unowned_host(&self, runtime: &dyn Runtime, task: TaskId) -> Result<(), Failed> {
        let (backend, domain) = runtime.sdk().ok_or_else(|| Failed::new(crate::sdk_backend::NO_HOST.into()))?;
        end_unowned_host(domain, backend, task)
    }

    fn launch<'a>(&'a self, runtime: &'a dyn Runtime, launch: Launch, reopening: Option<alondra_engine_ports::hosts::Reopening>) -> alondra_engine_ports::hosts::Launched<'a> {
        let reopening = reopening.map(|reopening| *reopening.0.downcast::<Reopening>().expect("a reopening the hosts' owner prepared"));
        Box::pin(launch_prepared(runtime, launch, reopening))
    }

    fn moving(&self, runtime: &dyn Runtime, task: &TaskId) -> bool {
        crate::provider_transition::moving(runtime, task)
    }
}

#[cfg(test)]
#[cfg(feature = "whole-engine")]
#[cfg(not(feature = "codex"))]
mod pause_tests;
