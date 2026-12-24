// implements: session-recovery
use crate::provider::{HostNormalizer, HostScope, NativeProvider};
use crate::records::{InputRecord, SessionRecord};
use crate::wire::{Connection, ControlIdentity, LaunchedAs, ReceiptWait, execution, fence};
use alondra_agent_application::{DurableAdapter, InputMetadata, invocation};
use alondra_agent_protocol::{
    Action, Body, Command, ControlResult, DecisionKind as WireKind, FramedReader,
    Observation as WireObservation, PermissionMode as WireMode, SdkEventKind,
};
use alondra_engine_ports::agent_host::{AdoptedHost, EndedHost, HostLaunch, HostStop, LaunchIdentity, OwnedHost, Retained as RetainedHost};
use crate::ended::EndedJournal;
use alondra_engine_ports::agent_workers::{WorkerConfiguration, NativeLiveness};
use alondra_foundation::{CommandId, ExecutionStamp, MessageUuid, RequestId};
use alondra_provider_contract::{
    Adapter, AdapterError, Handoff, Invocation, Operation, OrderedObservation, Placement,
    PreparedCommand, ProviderBinding,
};
use alondra_store::{
    AdapterState, CommittedCommand, CommittedControl, CommittedObservation, Control, ControlAttempt, ControlOperation,
    Decision, DecisionKind, DecisionRequest, DispatchAttempt, OwnerGrant, PermissionMode,
};
use std::collections::BTreeMap;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Opaque technical worker. The application owns SQL, policy and publication.
/// Configuration alone creates no host, SDK query or native process.
pub struct HostWorker<P: NativeProvider> {
    adapter: HostAdapter<P>,
    prepared: Option<PreparedDispatch>,
    prepared_control: Option<PreparedControl>,
    pending: Option<OrderedObservation>,
}
struct PreparedControl {
    command: PreparedCommand,
    id: i64,
    revision: u64,
    execution: ExecutionStamp,
    binding: ProviderBinding,
    owner_generation: u64,
    control: alondra_foundation::OperationId,
    operation: ControlOperation,
}
impl PreparedControl {
    fn validate(&self, committed: &CommittedControl) -> Result<(), AdapterError> {
        let attempt = committed.attempt();
        if committed.bytes() != self.command.bytes()
            || committed.owner_generation() != self.owner_generation
            || attempt.id() != self.id
            || attempt.revision() != self.revision
            || attempt.execution() != &self.execution
            || attempt.binding() != &self.binding
            || attempt.control() != &self.control
            || attempt.operation() != &self.operation
        {
            return Err(AdapterError::InvalidObservation);
        }
        Ok(())
    }
}
/// What the host is told to do for a control of the domain.
fn control_action<P: NativeProvider>(operation: &ControlOperation) -> Result<Action, AdapterError> {
    let kind = match operation {
        ControlOperation::Control(kind) => kind,
        ControlOperation::Respond(response) => return respond_action::<P>(response.epoch(), response.request(), response.decision()),
    };
    Ok(match kind {
        Control::Interrupt { .. } => Action::Interrupt,
        Control::ForceStop { .. } => Action::ForceStop,
        Control::SetModel { model } => Action::SetModel { model: model.clone() },
        Control::SetPermissionMode { mode } => Action::SetPermissionMode {
            mode: match mode {
                PermissionMode::Default => WireMode::Default,
                PermissionMode::Plan => WireMode::Plan,
                PermissionMode::DontAsk => WireMode::DontAsk,
            },
        },
        Control::ReadMcpStatus | Control::ReconnectMcp { .. } | Control::StartMcpSignIn { .. } | Control::ClearMcpSignIn { .. } if !P::HOST.mcp_controls => {
            return Err(AdapterError::Unsupported);
        }
        Control::ReadMcpStatus => Action::McpStatus,
        Control::ReconnectMcp { server } => Action::McpReconnect { server: server.clone() },
        Control::StartMcpSignIn { server } => Action::McpAuthenticate { server: server.clone() },
        Control::ClearMcpSignIn { server } => Action::McpClearAuth { server: server.clone() },
    })
}
/// The answer the native session gets for the request the host persisted at the response's epoch,
/// as its provider builds it from that request.
pub fn respond_action<P: NativeProvider>(epoch: u64, request: &DecisionRequest, decision: &Decision) -> Result<Action, AdapterError> {
    let payload: serde_json::Value = serde_json::from_slice(request.payload()).map_err(|_| AdapterError::InvalidObservation)?;
    let kind = request.kind();
    let decision = P::answer(kind, &payload, decision)?;
    Ok(Action::Respond {
        request_id: RequestId(request.request_id().to_owned()),
        epoch,
        kind: match kind {
            DecisionKind::Permission => WireKind::Permission,
            DecisionKind::Question => WireKind::Question,
            DecisionKind::Plan => WireKind::Plan,
            DecisionKind::Elicitation => WireKind::Elicitation,
        },
        tool_use_id: request.tool_use_id().map(str::to_owned),
        decision,
        asked: payload.as_object().cloned().ok_or(AdapterError::InvalidObservation)?,
    })
}
fn decoded(bytes: &[u8]) -> Option<alondra_agent_protocol::Frame> {
    let mut reader = FramedReader::new(std::io::Cursor::new(bytes));
    let frame = reader.read().ok()??;
    reader.read().ok()?.is_none().then_some(frame)
}
/// The command id of a recorded control the host answers with an event of its own: a read of the
/// MCP servers' status, a reconnection or a sign-in. The owner reads the host until that event is
/// staged.
pub fn answered_by_event(command: &[u8]) -> Option<CommandId> {
    match decoded(command)?.body {
        Body::Command(Command { command_id, action: Action::McpStatus | Action::McpReconnect { .. } | Action::McpAuthenticate { .. } | Action::McpClearAuth { .. }, .. }) => Some(command_id),
        _ => None,
    }
}
/// The host event an observation's evidence holds.
pub fn host_event(observation: &OrderedObservation) -> Option<alondra_agent_protocol::Event> {
    let mut framed = u32::try_from(observation.evidence.len()).ok()?.to_be_bytes().to_vec();
    framed.extend_from_slice(&observation.evidence);
    match decoded(&framed)?.body {
        Body::Event(event) => Some(event),
        _ => None,
    }
}
/// The control a host event answers, when it is the result of one.
pub fn answered_control(observation: &OrderedObservation) -> Option<CommandId> {
    match host_event(observation)?.observation {
        WireObservation::Sdk { kind: SdkEventKind::ControlResult, payload, .. } => {
            let result: ControlResult = serde_json::from_value(payload).ok()?;
            Some(result.command_id().clone())
        }
        _ => None,
    }
}
/// Whether the host observed the end of its native session, as its provider tells it. The host
/// outlives it with no session left to run, so its owner ends the host as one that ended with it.
pub fn native_exited<P: NativeProvider>(observation: &OrderedObservation) -> bool {
    host_event(observation).is_some_and(|event| P::ends_native(&event.observation))
}

struct PreparedDispatch {
    command: PreparedCommand,
    intent: i64,
    revision: u64,
    execution: ExecutionStamp,
    binding: ProviderBinding,
    owner_generation: u64,
    input: alondra_foundation::InputId,
    text: String,
    kind: alondra_store::DispatchKind,
    placement: Option<Placement>,
}
impl PreparedDispatch {
    fn new(attempt: &DispatchAttempt, owner_generation: u64, command: PreparedCommand) -> Self {
        Self {
            command,
            intent: attempt.intent_id(),
            revision: attempt.revision(),
            execution: attempt.execution().clone(),
            binding: attempt.binding().clone(),
            owner_generation,
            input: attempt.input().id().clone(),
            text: attempt.input().text().into(),
            kind: attempt.kind(),
            placement: attempt.placement().cloned(),
        }
    }
    fn validate(&self, committed: &CommittedCommand) -> Result<(), AdapterError> {
        let attempt = committed.attempt();
        if committed.bytes() != self.command.bytes()
            || committed.owner_generation() != self.owner_generation
            || attempt.intent_id() != self.intent
            || attempt.revision() != self.revision
            || attempt.execution() != &self.execution
            || attempt.binding() != &self.binding
            || attempt.input().id() != &self.input
            || attempt.input().text() != self.text
            || attempt.kind() != self.kind
            || attempt.placement() != self.placement.as_ref()
        {
            return Err(AdapterError::InvalidObservation);
        }
        Ok(())
    }
}
impl<P: NativeProvider> HostWorker<P> {
    pub fn configured(
        binding: ProviderBinding,
        configuration: WorkerConfiguration,
    ) -> Result<Self, AdapterError> {
        Ok(Self {
            adapter: HostAdapter::new(binding, configuration)?,
            prepared: None,
            prepared_control: None,
            pending: None,
        })
    }
    pub fn binding(&self) -> &ProviderBinding {
        self.adapter.binding()
    }
    /// The durable adapter this worker drives, for tests that look at its host.
    #[doc(hidden)]
    pub fn adapter(&self) -> &HostAdapter<P> {
        &self.adapter
    }
    #[doc(hidden)]
    pub fn adapter_mut(&mut self) -> &mut HostAdapter<P> {
        &mut self.adapter
    }
    /// Whether an observation was read and waits for its committed acknowledgement.
    #[doc(hidden)]
    pub fn holds_observation(&self) -> bool {
        self.pending.is_some()
    }
    /// Whether a dispatch was prepared and waits for its committed evidence.
    #[doc(hidden)]
    pub fn holds_preparation(&self) -> bool {
        self.prepared.is_some()
    }
    pub fn owner_generation(&self) -> Result<u64, AdapterError> {
        self.adapter.owner_generation()
    }
    pub fn install_owner(
        &mut self,
        grant: OwnerGrant,
        state: AdapterState,
    ) -> Result<(), AdapterError> {
        self.adapter.install_owner(grant, state)
    }
    /// Adopts the host a previous daemon left running, with this new owner generation, rather than
    /// launching a fresh one: the same native session goes on.
    pub fn adopt_owner(
        &mut self,
        grant: OwnerGrant,
        state: AdapterState,
    ) -> Result<(), AdapterError> {
        self.adapter.adopt_owner(grant, state)?;
        if P::HOST.watches_native_child {
            self.native_liveness()?;
        }
        Ok(())
    }
    /// Whether a host of this execution still runs (adopt it) or ended (what its journal proves).
    pub fn find_host(&mut self, grant: &OwnerGrant, state: &AdapterState) -> Result<Found, AdapterError> {
        self.adapter.find_host(grant, state)
    }
    /// Reads definitive receipts from completed archives without sending or touching a host lock.
    pub fn archived_handoffs(&self, grant: &OwnerGrant, state: &AdapterState, commands: &[&[u8]]) -> Result<Vec<alondra_provider_contract::HandoffProof>, AdapterError> {
        self.handoffs(grant, state, commands, false)
    }
    /// Reads definitive receipts from the folder of the host that ended there, which `find_host`
    /// holds claimed: a host a move ends is never archived.
    pub fn ended_handoffs(&self, grant: &OwnerGrant, state: &AdapterState, commands: &[&[u8]]) -> Result<Vec<alondra_provider_contract::HandoffProof>, AdapterError> {
        self.handoffs(grant, state, commands, true)
    }
    fn handoffs(&self, grant: &OwnerGrant, state: &AdapterState, commands: &[&[u8]], ended: bool) -> Result<Vec<alondra_provider_contract::HandoffProof>, AdapterError> {
        if grant.binding() != &self.adapter.binding || state.validate_owner(grant).is_err() {
            return Err(AdapterError::InvalidObservation);
        }
        if commands.is_empty() { return Ok(Vec::new()); }
        let stored: SessionRecord = serde_json::from_slice(state.conversation()).map_err(|_| AdapterError::InvalidObservation)?;
        let validate = |bytes: &[u8]| self.adapter.retained(grant, bytes, &stored, true).map(|retained| retained.control.host_instance_id)
            .map_err(|_| alondra_agent_protocol::Error::Invalid("archive bootstrap scope"));
        let (directory, fence, execution) = (&self.adapter.configuration.state_directory, fence(grant, &self.adapter.control), execution(grant));
        let proofs = if ended { alondra_agent_protocol::ended_receipts(directory, &fence, &execution, commands, validate) }
            else { alondra_agent_protocol::archived_receipts(directory, &fence, &execution, commands, validate) }
            .map_err(|_| AdapterError::InvalidObservation)?;
        proofs.into_iter().map(|proof| {
            let handoff = match proof.outcome {
                alondra_agent_protocol::ReceiptOutcome::Accepted { .. } => Handoff::Offered,
                alondra_agent_protocol::ReceiptOutcome::Rejected { .. } => Handoff::RefusedBeforeOffer,
            };
            alondra_provider_contract::HandoffProof::new(proof.command, handoff, proof.receipt)
        }).collect()
    }
    /// The ended host `find_host` claimed, still locked: a claim released and taken again can find
    /// the lock held by a child forked meanwhile that has not yet exec'd.
    pub fn take_ended(&mut self) -> Option<EndedHost> {
        self.adapter.ended.take().map(|(ended, _)| ended)
    }
    /// Launches a fresh host for the same execution once the evidence of the ended one is
    /// committed; its first input resumes the stored native session when `resume`.
    pub fn relaunch(&mut self, grant: OwnerGrant, state: AdapterState, base: u64, resume: bool, opens_on_control: bool, environment: BTreeMap<String, String>) -> Result<(), AdapterError> {
        self.adapter.configuration.native_environment.extend(environment);
        self.adapter.relaunch(grant, state, base, resume, opens_on_control)
    }
    /// Re-sends the exact recorded bytes of a dispatch whose receipt a crash lost, and returns the
    /// host's definitive answer.
    pub fn reconcile(&mut self, command: &[u8]) -> Result<Handoff, AdapterError> {
        let frame = decoded(command).ok_or(AdapterError::InvalidObservation)?;
        if matches!(frame.body, Body::Command(Command { action: Action::Start { .. } | Action::Offer { .. }, .. })) {
            self.adapter.native_expected = true;
        }
        self.adapter.reconcile(command)
    }
    /// The conversation this worker stages next continues the existing native session `session`
    /// (a CLI node's): its first host resumes it, in the same working directory.
    pub fn continue_session(&mut self, session: &str) -> Result<(), AdapterError> {
        if !P::HOST.continues_native_sessions {
            return Err(AdapterError::Unsupported);
        }
        self.adapter.continuing = Some(MessageUuid::new(session).map_err(|_| AdapterError::InvalidObservation)?);
        Ok(())
    }
    /// The first input of the host launched next goes after `context`: the session it opens takes
    /// over from an earlier one.
    pub fn hand_over(&mut self, context: String) {
        self.adapter.handover = Some(context);
    }
    pub fn stage_input(&mut self, metadata: InputMetadata<'_, '_>) -> Result<(), AdapterError> {
        if metadata.binding().map_err(storage)? != *self.binding() {
            return Err(AdapterError::InvalidObservation);
        }
        self.adapter.stage_input(metadata)
    }
    pub fn prepare(
        &mut self,
        attempt: &DispatchAttempt,
        metadata: InputMetadata<'_, '_>,
    ) -> Result<PreparedCommand, AdapterError> {
        if self.prepared.is_some()
            || metadata.scope() != attempt.scope()
            || metadata.binding().map_err(storage)? != *attempt.binding()
            || metadata.execution() != attempt.execution()
            || metadata.input_id() != attempt.input().id()
        {
            return Err(AdapterError::InvalidObservation);
        }
        let owner = self.adapter.host()?.owner();
        if attempt.scope() != owner.scope()
            || attempt.binding() != owner.binding()
            || attempt.execution() != owner.execution()
        {
            return Err(AdapterError::InvalidObservation);
        }
        let owner_generation = owner.generation();
        let native = self.adapter.load_input(metadata)?;
        let command = self.adapter.prepare(invocation(attempt), native)?;
        let output = PreparedCommand::new(command.bytes().to_vec())?;
        self.prepared = Some(PreparedDispatch::new(attempt, owner_generation, command));
        Ok(output)
    }
    /// Drops the preparation without sending it, as a host that refuses the command before
    /// offering it leaves nothing pending.
    pub fn discard_prepared(&mut self) {
        self.prepared = None;
    }

    /// Requires the exact preparation persisted under this sealed attempt and owner.
    /// The application must recheck its current SQL fence before calling; this is not a lease.
    pub fn submit(&mut self, committed: &CommittedCommand) -> Result<Handoff, AdapterError> {
        let prepared = self
            .prepared
            .as_ref()
            .ok_or(AdapterError::InvalidObservation)?;
        prepared.validate(committed)?;
        let owner = self.adapter.host()?.owner();
        if committed.owner_generation() != owner.generation()
            || committed.attempt().scope() != owner.scope()
        {
            return Err(AdapterError::InvalidObservation);
        }
        // Consume the local preparation before any possible physical write; failure cannot re-offer it.
        let prepared = self
            .prepared
            .take()
            .ok_or(AdapterError::InvalidObservation)?;
        self.adapter.native_expected = true;
        let handed = self.adapter
            .submit(invocation(committed.attempt()), &prepared.command)?;
        if handed != Handoff::RefusedBeforeOffer {
            self.adapter.handover = None;
        }
        Ok(handed)
    }
    /// Where the last relaunch kept the folder of the host it replaced, once.
    pub fn retired_host(&mut self) -> Option<std::path::PathBuf> {
        self.adapter.retired.take()
    }
    /// Asks this worker's host to stop from another thread; `None` before it has a host.
    pub fn stopper(&self) -> Option<HostStop> {
        self.adapter.host.as_ref().map(Host::stopper)
    }
    /// The process group the host leads, named by the host's PID: for an adopted host, the live
    /// process this daemon reached at its endpoint.
    pub fn host_group(&self) -> Option<i32> {
        match self.adapter.host.as_ref()? {
            Host::Launched(host) => Some(host.process_group()),
            Host::Adopted(host, _) => host.stopper().process_group(),
        }
    }
    /// Whether this worker's host was launched by a daemon of another release, which left it
    /// running when it upgraded: it is put in place with one of this release once its node rests.
    pub fn runs_another_release(&self) -> bool {
        matches!(&self.adapter.host, Some(Host::Adopted(_, launched)) if *launched != LaunchedAs::this_release(&self.adapter.configuration.artifact, &P::HOST.sdk))
    }
    /// Asks the host to report its session's state, which it records as an event before its
    /// receipt; `request` names the command, once. Whether the host was asked: one that does not
    /// report its state never is.
    pub fn request_state(&mut self, request: &str) -> Result<bool, AdapterError> {
        if !self.adapter.connection.as_ref().is_some_and(Connection::reports_state) {
            return Ok(false);
        }
        let stamp = self.adapter.host()?.owner().execution().clone();
        let command = self.adapter.command(request.into(), Action::Report)?;
        self.adapter.send(&stamp, &command)?;
        Ok(true)
    }
    /// A live host can cancel an obsolete local plan without starting another native turn.
    pub fn supports_plan_supersession(&self) -> bool {
        !P::HOST.plan_supersession_announced || self.adapter.connection.as_ref().is_some_and(Connection::supports_plan_supersession)
    }
    /// Whether the host this worker launched has exited; an adopted host is not this daemon's child.
    pub fn host_exited(&mut self) -> bool {
        match self.adapter.host.as_mut() {
            Some(Host::Launched(host)) => host.observed_exit().ok().flatten().is_some(),
            _ => false,
        }
    }
    /// How the host this worker stopped ended, with the last it wrote on its error output.
    pub fn host_exit(&self) -> Option<alondra_engine_ports::agent_workers::HostExit> {
        self.adapter.exit.clone()
    }
    /// The host owns exactly one direct child, its native process. Other native work is descended
    /// from that process. Keep its birth identity so another child cannot replace it as evidence of
    /// life after it exits; adopted hosts use their authenticated endpoint identity.
    pub fn native_liveness(&mut self) -> Result<NativeLiveness, AdapterError> {
        if self.adapter.native_lost { return Ok(NativeLiveness::Lost); }
        let stopper = self.adapter.host()?.stopper();
        if stopper.process().map_err(|_| AdapterError::Disconnected)?.is_none() {
            return Ok(NativeLiveness::Lost);
        }
        if let Some(native) = self.adapter.native_process {
            return stopper.alive(&native).map(|alive| if alive { NativeLiveness::Alive(native) } else { NativeLiveness::Lost }).map_err(|_| AdapterError::Disconnected);
        }
        if let Some(member) = stopper.native().map_err(|_| AdapterError::Disconnected)? {
            self.adapter.native_process = Some(member);
            return Ok(NativeLiveness::Alive(member));
        }
        Ok(if self.adapter.native_expected { NativeLiveness::Lost } else { NativeLiveness::NotStarted })
    }
    /// The exact command of a claimed control, under the current owner. One at a time, like
    /// dispatches: it is sent only once its committed evidence matches it.
    pub fn state_directory(&self)->&std::path::Path{&self.adapter.configuration.state_directory}
    pub fn prepare_control(&mut self, attempt: &ControlAttempt) -> Result<PreparedCommand, AdapterError> {
        if self.prepared_control.is_some() {
            return Err(AdapterError::InvalidObservation);
        }
        let owner = self.adapter.host()?.owner();
        if attempt.scope() != owner.scope()
            || attempt.binding() != owner.binding()
            || attempt.binding() != self.binding()
            || attempt.execution() != owner.execution()
        {
            return Err(AdapterError::InvalidObservation);
        }
        let owner_generation = owner.generation();
        let command = self.adapter.command(attempt.command_id(), control_action::<P>(attempt.operation())?)?;
        let output = PreparedCommand::new(command.bytes().to_vec())?;
        self.prepared_control = Some(PreparedControl {
            command,
            id: attempt.id(),
            revision: attempt.revision(),
            execution: attempt.execution().clone(),
            binding: attempt.binding().clone(),
            owner_generation,
            control: attempt.control().clone(),
            operation: attempt.operation().clone(),
        });
        Ok(output)
    }
    /// Sends the exact control its committed evidence names. The application must recheck its
    /// current SQL fence before calling; this is not a lease.
    pub fn submit_control(&mut self, committed: &CommittedControl) -> Result<Handoff, AdapterError> {
        self.prepared_control
            .as_ref()
            .ok_or(AdapterError::InvalidObservation)?
            .validate(committed)?;
        let owner = self.adapter.host()?.owner();
        if committed.owner_generation() != owner.generation()
            || committed.attempt().scope() != owner.scope()
        {
            return Err(AdapterError::InvalidObservation);
        }
        let prepared = self
            .prepared_control
            .take()
            .ok_or(AdapterError::InvalidObservation)?;
        self.adapter.send(committed.attempt().execution(), &prepared.command)
    }
    /// Asks the host to stop and waits until it has exited: a launched host with its whole group,
    /// an adopted one by its own exit. A worker without a host has none. A host whose watched
    /// native child is lost is stopped before another host may resume the session.
    pub fn stop(&mut self) -> Result<(), AdapterError> {
        self.adapter.connection = None;
        if self.adapter.host.is_none() { return Ok(()); }
        let lost = P::HOST.watches_native_child && self.native_liveness()? == NativeLiveness::Lost;
        let native = self.adapter.native_process;
        let Some(host) = self.adapter.host.as_mut() else {
            return Ok(());
        };
        let exit = host.stop(native, lost).map_err(|_| AdapterError::Disconnected)?;
        if exit.is_some() { self.adapter.exit = exit; }
        Ok(())
    }
    pub fn poll(&mut self) -> Result<Option<OrderedObservation>, AdapterError> {
        if let Some(pending) = &self.pending {
            return Ok(Some(pending.clone()));
        }
        let received = self.adapter.next()?;
        if received.as_ref().is_some_and(native_exited::<P>) { self.adapter.native_lost = true; }
        self.pending = received.clone();
        Ok(received)
    }
    /// Whether a host event waits to be read, within `timeout`, without consuming it.
    pub fn readable(&self, timeout: Duration) -> Result<bool, AdapterError> {
        if self.pending.is_some() {
            return Ok(true);
        }
        self.adapter.connection.as_ref().ok_or(AdapterError::Disconnected)?.readable(timeout)
    }
    /// `readable`, ended early, with false, when `bell` rings first.
    pub fn readable_unless_rung(&self, timeout: Duration, bell: &alondra_foundation::clock::Bell) -> Result<bool, AdapterError> {
        if self.pending.is_some() {
            return Ok(true);
        }
        self.adapter.connection.as_ref().ok_or(AdapterError::Disconnected)?.readable_unless_rung(timeout, bell)
    }
    pub fn normalizer(&self) -> &HostNormalizer<P> {
        self.adapter.normalizer()
    }
    /// SQL evidence only; only the owning daemon decides when its real operation is published.
    pub fn acknowledge(&mut self, committed: &CommittedObservation) -> Result<(), AdapterError> {
        let pending = self
            .pending
            .as_ref()
            .ok_or(AdapterError::InvalidObservation)?;
        validate_ack(self.adapter.host()?.owner(), pending, committed)?;
        self.pending = None;
        self.adapter
            .acknowledge(committed.execution(), committed.cursor())
    }
}
fn validate_ack(
    owner: &OwnerGrant,
    pending: &OrderedObservation,
    committed: &CommittedObservation,
) -> Result<(), AdapterError> {
    if committed.scope() != owner.scope()
        || committed.execution() != owner.execution()
        || committed.binding() != owner.binding()
        || committed.owner_generation() != owner.generation()
        || pending.execution != *committed.execution()
        || pending.owner_generation != committed.owner_generation()
        || pending.cursor != committed.cursor()
        || !committed.matches_evidence(&pending.evidence)
    {
        return Err(AdapterError::InvalidObservation);
    }
    Ok(())
}

/// The transport's host: one this daemon launched, or one a previous daemon left running that
/// this one adopted. An adopted host is stopped by the process at its endpoint, never reaped here.
enum Host {
    Launched(OwnedHost<OwnerGrant>),
    Adopted(AdoptedHost<OwnerGrant>, LaunchedAs),
}
impl Host {
    fn owner(&self) -> &OwnerGrant {
        match self {
            Host::Launched(host) => host.owner(),
            Host::Adopted(host, _) => host.owner(),
        }
    }
    fn launched_as(&self, sdk: &alondra_agent_protocol::SdkRelease) -> LaunchedAs {
        match self {
            Host::Launched(host) => LaunchedAs::this_release(host.identity().artifact(), sdk),
            Host::Adopted(_, launched) => launched.clone(),
        }
    }
    fn connect(&mut self, deadline: Instant) -> std::io::Result<std::os::unix::net::UnixStream> {
        match self {
            Host::Launched(host) => host.wait_for_socket(deadline),
            Host::Adopted(host, _) => host.connect(deadline),
        }
    }
    fn request_stop(&mut self) -> std::io::Result<()> {
        match self {
            Host::Launched(host) => host.request_stop(),
            Host::Adopted(..) => Ok(()),
        }
    }
    fn wait(&mut self) -> std::io::Result<std::process::ExitStatus> {
        match self {
            Host::Launched(host) => host.wait(),
            Host::Adopted(..) => Err(std::io::Error::other("an adopted host is not ours to reap")),
        }
    }
    fn stopper(&self) -> HostStop {
        match self {
            Host::Launched(host) => host.stopper(),
            Host::Adopted(host, _) => host.stopper(),
        }
    }
    fn stop(&mut self, native: Option<alondra_process_group::Member>, lost: bool) -> std::io::Result<Option<alondra_engine_ports::agent_workers::HostExit>> {
        match self {
            Host::Launched(host) => {
                if lost && !host.stopper().request_graceful_stop(Duration::from_secs(5))? { host.stopper().kill()?; }
                host.request_stop()?;
                let status = host.wait()?;
                Ok(Some(alondra_engine_ports::agent_workers::HostExit::of(status, &host.error_tail())))
            }
            Host::Adopted(host, _) => host.stop_with_anchor(native, lost).map(|()| None),
        }
    }
}

/// The durable adapter of one provider's host, the application's port to it.
pub struct HostAdapter<P: NativeProvider> {
    binding: ProviderBinding,
    configuration: WorkerConfiguration,
    control: ControlIdentity,
    host: Option<Host>,
    connection: Option<Connection>,
    normalizer: HostNormalizer<P>,
    ended: Option<(EndedHost, String)>,
    /// Where the folder of the host the last relaunch replaced was kept.
    retired: Option<std::path::PathBuf>,
    /// The existing native session the conversation this worker stages continues.
    continuing: Option<MessageUuid>,
    /// The folder the ended host of this execution worked in, when Alondra moved it since: the next
    /// input the native session takes says so.
    moved_from: Option<std::path::PathBuf>,
    /// What the first input of a relaunched host goes after, until the host took one.
    handover: Option<String>,
    native_expected: bool,
    native_process: Option<alondra_process_group::Member>,
    native_lost: bool,
    exit: Option<alondra_engine_ports::agent_workers::HostExit>,
}
/// Checks the configuration and makes the private control material of one host.
pub(super) fn control_of(configuration: &WorkerConfiguration) -> Result<ControlIdentity, AdapterError> {
    if configuration.io_timeout.is_zero()
        || configuration.io_timeout > Duration::from_secs(300)
        || !configuration.native_executable.is_absolute()
        || !configuration.native_directory.is_absolute()
        || configuration.profile_id.trim().is_empty()
        || configuration.account_id.trim().is_empty()
        || configuration.host_release.trim().is_empty()
    {
        return Err(AdapterError::InvalidObservation);
    }
    let mut secret = [0; 32];
    getrandom::fill(&mut secret).map_err(|_| AdapterError::Disconnected)?;
    Ok(ControlIdentity {
        profile_id: configuration.profile_id.clone(),
        account_id: configuration.account_id.clone(),
        host_instance_id: random_uuid()?.as_str().into(),
        secret,
        host_release: configuration.host_release.clone(),
    })
}

impl<P: NativeProvider> HostAdapter<P> {
    pub fn new(
        binding: ProviderBinding,
        configuration: WorkerConfiguration,
    ) -> Result<Self, AdapterError> {
        let control = control_of(&configuration)?;
        Ok(Self {
            binding,
            configuration,
            control,
            host: None,
            connection: None,
            normalizer: HostNormalizer::new(HostScope::default()),
            ended: None,
            retired: None,
            continuing: None, moved_from: None,
            handover: None,
            native_expected: false,
            native_process: None,
            native_lost: false,
            exit: None,
        })
    }
    pub fn configuration(&self) -> &WorkerConfiguration {
        &self.configuration
    }
    /// Whether this adapter holds a host, launched or adopted.
    pub fn has_host(&self) -> bool {
        self.host.is_some()
    }
    /// Asks the host this adapter launched to stop; `None` without a launched host.
    #[doc(hidden)]
    pub fn request_host_stop(&mut self) -> Option<std::io::Result<()>> {
        self.host.as_mut().map(Host::request_stop)
    }
    /// Waits for the host this adapter launched to exit; `None` without a host.
    #[doc(hidden)]
    pub fn wait_host(&mut self) -> Option<std::io::Result<std::process::ExitStatus>> {
        self.host.as_mut().map(Host::wait)
    }
    fn deadline(&self) -> Result<Instant, AdapterError> {
        alondra_foundation::clock::instant().into_std()
            .checked_add(self.configuration.io_timeout)
            .ok_or(AdapterError::Disconnected)
    }
    fn host(&self) -> Result<&Host, AdapterError> {
        self.host.as_ref().ok_or(AdapterError::Disconnected)
    }
    /// The exact command the host is told under this owner's fence, with its deadline.
    fn command(&self, command_id: CommandId, action: Action) -> Result<PreparedCommand, AdapterError> {
        let owner = self.host()?.owner();
        let deadline_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| AdapterError::Disconnected)?
            .checked_add(self.configuration.io_timeout)
            .and_then(|duration| u64::try_from(duration.as_millis()).ok())
            .ok_or(AdapterError::Disconnected)?;
        self.connection
            .as_ref()
            .ok_or(AdapterError::Disconnected)?
            .prepare(
                owner,
                Command {
                    fence: fence(owner, &self.control),
                    execution: execution(owner),
                    command_id,
                    deadline_ms,
                    action,
                },
            )
    }
    fn send(&mut self, stamp: &ExecutionStamp, command: &PreparedCommand) -> Result<Handoff, AdapterError> {
        let deadline = self.deadline()?;
        self.send_waiting(stamp, command, ReceiptWait::Within(deadline))
    }
    fn send_waiting(&mut self, stamp: &ExecutionStamp, command: &PreparedCommand, wait: ReceiptWait) -> Result<Handoff, AdapterError> {
        let host = self.host.as_ref().ok_or(AdapterError::Disconnected)?;
        if stamp != host.owner().execution() {
            return Err(AdapterError::InvalidObservation);
        }
        self.connection
            .as_mut()
            .ok_or(AdapterError::Disconnected)?
            .submit(host.owner(), command, wait)
    }
    /// Re-sends the exact recorded command bytes of an unresolved dispatch and reads the host's
    /// definitive answer. The owner is rechecked; the lane is the adopted one.
    fn reconcile(&mut self, command: &[u8]) -> Result<Handoff, AdapterError> {
        let deadline = self.deadline()?;
        let host = self.host.as_ref().ok_or(AdapterError::Disconnected)?;
        let prepared = PreparedCommand::new(command.to_vec())?;
        self.connection.as_mut().ok_or(AdapterError::Disconnected)?.reconcile(host.owner(), &prepared, deadline)
    }
    /// Opens the owner lane to the current host, from the cursor already committed in SQL.
    fn connect(&mut self, committed_cursor: u64) -> Result<(), AdapterError> {
        let deadline = self.deadline()?;
        let host = self.host.as_mut().ok_or(AdapterError::Disconnected)?;
        let stream = host.connect(deadline).map_err(|error| AdapterError::Unreachable(format!("connecting to the host: {error}")))?;
        self.connection = Some(Connection::attach(stream, host.owner(), &P::HOST, &host.launched_as(&P::HOST.sdk), &self.control, committed_cursor, deadline)?);
        Ok(())
    }
    /// The retained bootstrap of a host of this execution, checked against this grant and
    /// configuration and against the stored conversation. The host may have been launched by a
    /// daemon of another release, before an upgrade: its manifest says what it runs. One that
    /// `ended` may have worked where its folder was before Alondra moved it.
    fn retained(&self, grant: &OwnerGrant, bytes: &[u8], stored: &SessionRecord, ended: bool) -> std::io::Result<Retained> {
        let retained: RetainedBootstrap = serde_json::from_slice(bytes).map_err(std::io::Error::other)?;
        let refuse = |why: &str| std::io::Error::other(format!("retained host bootstrap {why}"));
        let control = |secret| ControlIdentity {
            profile_id: self.configuration.profile_id.clone(),
            account_id: self.configuration.account_id.clone(),
            host_instance_id: retained.host_instance_id.clone(),
            secret,
            host_release: retained.manifest.host_release.clone(),
        };
        if retained.execution != execution(grant) || retained.fence != fence(grant, &control([0; 32])) {
            return Err(refuse("fence or execution differs"));
        }
        let directory = std::path::PathBuf::from(&retained.native.cwd);
        if directory != self.configuration.native_directory && !(ended && self.configuration.earlier_directories.contains(&directory)) {
            return Err(refuse("native working directory differs"));
        }
        let session = SessionRecord { session_id: MessageUuid::new(&retained.native.session_id).map_err(|_| refuse("native session id"))?, continued: stored.continued };
        if session.session_id != stored.session_id {
            return Err(refuse("native session differs from the stored conversation"));
        }
        let secret = decode_secret(&retained.control_secret).ok_or_else(|| refuse("control secret"))?;
        let launched = LaunchedAs { host_sha256: retained.manifest.host_sha256, executable_sha256: retained.manifest.executable_sha256, sdk_version: retained.manifest.sdk_version };
        Ok(Retained { directory, control: control(secret), session, journal_base: retained.journal_base, launched })
    }
    /// Adopts the host a previous daemon left running: it reads the retained bootstrap, verifies it
    /// against this grant and configuration, rebuilds the control identity and session from it, and
    /// attaches with the new owner generation from the committed checkpoint. It launches nothing
    /// and spawns no native process; a missing or changed endpoint is a dead host (`Disconnected`). A host of
    /// another release is adopted as it was launched, while it is one this release can carry on
    /// with; one it cannot is refused with why (`Protocol`).
    fn adopt_owner(&mut self, owner: OwnerGrant, state: AdapterState) -> Result<(), AdapterError> {
        if owner.binding() != &self.binding || state.validate_owner(&owner).is_err() || self.host.is_some() {
            return Err(AdapterError::InvalidObservation);
        }
        let stored: SessionRecord = serde_json::from_slice(state.conversation()).map_err(|_| AdapterError::InvalidObservation)?;
        let expected = fence(&owner, &self.control);
        let (host, retained) = AdoptedHost::adopt(&*self.configuration.hosts, owner, &self.configuration.state_directory, |grant, _, bytes| self.retained(grant, bytes, &stored, false))
            .map_err(|_| AdapterError::Disconnected)?;
        if let Some(why) = P::HOST.sdk.refuses_adoption(&retained.control.host_release, &retained.launched.sdk_version) {
            return Err(AdapterError::Protocol(why));
        }
        let committed = state.checkpoint().map(|checkpoint| checkpoint.cursor()).unwrap_or(0);
        let base = retained.journal_base.unwrap_or(0);
        self.control = retained.control;
        self.native_expected = committed > base;
        self.host = Some(Host::Adopted(host, retained.launched));
        self.normalizer.scope.session = Some(retained.session);
        self.normalizer.scope.fence = Some(expected.clone());
        self.normalizer.scope.first_cursor = retained.journal_base.map(|base| base + 1);
        self.connect(committed)?;
        if P::HOST.watches_native_child && !self.native_expected {
            self.native_expected = EndedJournal::read(
                &self.configuration.state_directory, &expected, &execution(self.host()?.owner()),
                &self.control.host_instance_id, committed,
            )?.admitted_native_input();
        }
        Ok(())
    }
    /// Whether a host of this execution still runs. When none does, the evidence its journal kept
    /// beyond `state`'s checkpoint; the ended host's folder stays locked until `relaunch`.
    fn find_host(&mut self, owner: &OwnerGrant, state: &AdapterState) -> Result<Found, AdapterError> {
        if owner.binding() != &self.binding || state.validate_owner(owner).is_err() || self.host.is_some() || self.ended.is_some() {
            return Err(AdapterError::InvalidObservation);
        }
        let stored: SessionRecord = serde_json::from_slice(state.conversation()).map_err(|_| AdapterError::InvalidObservation)?;
        let committed = state.checkpoint().map(|checkpoint| checkpoint.cursor()).unwrap_or(0);
        let wire_fence = fence(owner, &self.control);
        let journal = match self.configuration.hosts.claim(&self.configuration.state_directory).map_err(|_| AdapterError::Disconnected)? {
            RetainedHost::Held => return Ok(Found::Live),
            RetainedHost::Absent => EndedJournal::without_evidence(committed),
            RetainedHost::Ended(ended) => {
                let retained = self.retained(owner, ended.bootstrap(), &stored, true).map_err(|_| AdapterError::InvalidObservation)?;
                self.moved_from = Some(retained.directory).filter(|directory| *directory != self.configuration.native_directory);
                let journal = EndedJournal::read(ended.state_dir(), &wire_fence, &execution(owner), &retained.control.host_instance_id, committed)?;
                self.ended = Some((ended, retained.control.host_instance_id));
                journal
            }
        };
        self.normalizer.scope.session = Some(stored);
        self.normalizer.scope.fence = Some(wire_fence);
        self.normalizer.scope.host_ended = true;
        Ok(Found::Ended(journal))
    }
    /// Launches a fresh host for the same execution after its host ended: the ended host's folder
    /// is kept as evidence, the new host's journal continues from `base`, and its first input
    /// resumes the stored native session when `resume`, or starts it with the same id.
    fn relaunch(&mut self, owner: OwnerGrant, state: AdapterState, base: u64, resume: bool, opens_on_control: bool) -> Result<(), AdapterError> {
        if owner.binding() != &self.binding || state.validate_owner(&owner).is_err() || self.host.is_some() || !self.normalizer.scope.host_ended {
            return Err(AdapterError::InvalidObservation);
        }
        if state.checkpoint().map(|checkpoint| checkpoint.cursor()).unwrap_or(0) != base {
            return Err(AdapterError::InvalidObservation);
        }
        let session: SessionRecord = serde_json::from_slice(state.conversation()).map_err(|_| AdapterError::InvalidObservation)?;
        let directory = self.configuration.state_directory.clone();
        if let Some((ended, instance)) = self.ended.take() {
            let mut archive = directory.clone().into_os_string();
            archive.push(format!(".ended-{instance}"));
            let archive = std::path::PathBuf::from(archive);
            ended.retire(&archive).map_err(|_| AdapterError::Disconnected)?;
            self.retired = Some(archive);
        }
        if !directory.try_exists().map_err(|_| AdapterError::Disconnected)? {
            use std::os::unix::fs::DirBuilderExt;
            std::fs::DirBuilder::new().mode(0o700).create(&directory).map_err(|_| AdapterError::Disconnected)?;
        }
        let expected = fence(&owner, &self.control);
        let continued = Continued { journal_base: base, resume, opens_on_control };
        let host = OwnedHost::launch(
            &*self.configuration.hosts,
            owner,
            HostLaunch { artifact: self.configuration.artifact.clone(), state_dir: &directory, environment: &self.configuration.host_environment, confinement: self.configuration.confinement.as_deref() },
            |grant, identity| bootstrap(grant, identity, &self.control, &self.configuration, &P::HOST.sdk, &session, None, Some(continued)),
        )
        .map_err(launch_failed)?;
        self.host = Some(Host::Launched(host));
        self.normalizer.scope.session = Some(session);
        self.normalizer.scope.fence = Some(expected);
        self.normalizer.scope.first_cursor = Some(base + 1);
        self.normalizer.scope.host_ended = false;
        self.connect(base)
    }
}

fn after_handover(context: Option<&str>, text: &str) -> String {
    context.map_or_else(|| text.to_owned(), |context| format!("{context}\n\nCurrent input:\n{text}"))
}

/// What a daemon that takes an execution over finds of its host.
pub enum Found {
    /// A host still runs: adopt it.
    Live,
    /// No host runs any more: what its journal proves, for a relaunch.
    Ended(EndedJournal),
}
struct Retained {
    directory: std::path::PathBuf,
    control: ControlIdentity,
    session: SessionRecord,
    journal_base: Option<u64>,
    launched: LaunchedAs,
}
/// A host launched for an execution whose previous host ended.
#[derive(Clone, Copy)]
pub(super) struct Continued {
    journal_base: u64,
    resume: bool,
    /// The host resumes a released session, which a control opens too: nothing else will.
    opens_on_control: bool,
}

#[derive(serde::Deserialize)]
struct RetainedBootstrap {
    host_instance_id: String,
    control_secret: String,
    fence: alondra_agent_protocol::Fence,
    execution: alondra_agent_protocol::Execution,
    manifest: RetainedManifest,
    native: RetainedNative,
    #[serde(default)]
    journal_base: Option<u64>,
}
#[derive(serde::Deserialize)]
struct RetainedManifest {
    host_release: String,
    host_sha256: String,
    executable_sha256: String,
    #[serde(default)]
    sdk_version: String,
}
#[derive(serde::Deserialize)]
struct RetainedNative {
    session_id: String,
    cwd: String,
}
fn decode_secret(hex: &str) -> Option<[u8; 32]> {
    if hex.len() != 64 {
        return None;
    }
    let mut secret = [0; 32];
    for (index, byte) in secret.iter_mut().enumerate() {
        *byte = u8::from_str_radix(hex.get(index * 2..index * 2 + 2)?, 16).ok()?;
    }
    Some(secret)
}
/// The input of a session whose folder moved: what it remembers names the old one, and a file it wrote
/// there would be in no worktree.
fn moved_folder(from: &std::path::Path, to: &std::path::Path, text: &str) -> String {
    format!("[Alondra moved your work folder, with everything in it and your uncommitted changes, from {} to {}. The old folder no longer exists: use the new one in every path and command, and never write to the old one.]\n\n{text}", from.display(), to.display())
}
impl<P: NativeProvider> Adapter for HostAdapter<P> {
    type NativeInput = InputRecord;
    fn binding(&self) -> &ProviderBinding {
        &self.binding
    }
    fn prepare(
        &mut self,
        invocation: Invocation<'_>,
        native: InputRecord,
    ) -> Result<PreparedCommand, AdapterError> {
        let owner = self.host()?.owner();
        if invocation.binding != &self.binding || invocation.execution != owner.execution() {
            return Err(AdapterError::InvalidObservation);
        }
        let text = match &self.moved_from {
            Some(from) => moved_folder(from, &self.configuration.native_directory, invocation.text),
            None => invocation.text.to_owned(),
        };
        let action = match invocation.operation {
            Operation::Launch => {
                let Some(Placement::LocalDirectory(directory)) = invocation.placement else {
                    return Err(AdapterError::Unsupported);
                };
                if std::path::Path::new(directory) != self.configuration.native_directory {
                    return Err(AdapterError::Unsupported);
                }
                Action::Start {
                    cwd: directory.clone(),
                    input_id: native.message_id,
                    prompt: after_handover(self.handover.as_deref().or_else(|| self.configuration.worker.as_ref().and_then(|profile| profile.handoff_context.as_deref())), &text),
                }
            }
            Operation::Input => Action::Offer {
                input_id: native.message_id,
                prompt: after_handover(self.handover.as_deref(), &text),
            },
        };
        self.command(invocation.command, action)
    }
    fn submit(
        &mut self,
        invocation: Invocation<'_>,
        command: &PreparedCommand,
    ) -> Result<Handoff, AdapterError> {
        if invocation.binding != &self.binding {
            return Err(AdapterError::InvalidObservation);
        }
        // What opening the native thread takes is the provider's, as is the time a turn takes, and
        // the host says how it went, or ends.
        let handoff = if P::HOST.receipt_after_native_opens {
            self.send_waiting(invocation.execution, command, ReceiptWait::WhileTheHostLives(self.configuration.io_timeout))
        } else {
            self.send(invocation.execution, command)
        }?;
        if handoff == Handoff::Offered {
            self.moved_from = None;
        }
        Ok(handoff)
    }
    fn next(&mut self) -> Result<Option<OrderedObservation>, AdapterError> {
        let deadline = self.deadline()?;
        let host = self.host.as_ref().ok_or(AdapterError::Disconnected)?;
        let received = self
            .connection
            .as_mut()
            .ok_or(AdapterError::Disconnected)?
            .next(host.owner(), deadline)?;
        let Body::Event(event) = &received.frame().body else {
            return Err(AdapterError::InvalidObservation);
        };
        Ok(Some(OrderedObservation {
            owner_generation: host.owner().generation(),
            execution: host.owner().execution().clone(),
            cursor: event.cursor,
            evidence: received.payload().to_vec(),
        }))
    }
    fn acknowledge(&mut self, stamp: &ExecutionStamp, cursor: u64) -> Result<(), AdapterError> {
        let deadline = self.deadline()?;
        let host = self.host.as_ref().ok_or(AdapterError::Disconnected)?;
        if stamp != host.owner().execution() {
            return Err(AdapterError::InvalidObservation);
        }
        self.connection
            .as_mut()
            .ok_or(AdapterError::Disconnected)?
            .acknowledge(host.owner(), cursor, deadline)
    }
}
impl<P: NativeProvider> DurableAdapter for HostAdapter<P> {
    type Normalizer = HostNormalizer<P>;
    fn normalizer(&self) -> &HostNormalizer<P> {
        &self.normalizer
    }
    fn owner_generation(&self) -> Result<u64, AdapterError> {
        Ok(self.host()?.owner().generation())
    }
    fn stage_input(&mut self, mut metadata: InputMetadata<'_, '_>) -> Result<(), AdapterError> {
        match metadata.conversation() {
            Ok(Some(bytes)) => {
                let _: SessionRecord =
                    serde_json::from_slice(&bytes).map_err(|_| AdapterError::InvalidObservation)?;
            }
            Ok(None) => metadata
                .put_conversation(
                    serde_json::to_vec(&match &self.continuing {
                        Some(session) => SessionRecord { session_id: session.clone(), continued: true },
                        None => SessionRecord { session_id: random_uuid()?, continued: false },
                    })
                    .map_err(|_| AdapterError::InvalidObservation)?,
                )
                .map_err(storage)?,
            Err(error) => return Err(storage(error)),
        }
        match metadata.input() {
            Ok(Some(bytes)) => {
                let _: InputRecord =
                    serde_json::from_slice(&bytes).map_err(|_| AdapterError::InvalidObservation)?;
            }
            Ok(None) => metadata
                .put_input(
                    serde_json::to_vec(&InputRecord {
                        message_id: random_uuid()?,
                    })
                    .map_err(|_| AdapterError::InvalidObservation)?,
                )
                .map_err(storage)?,
            Err(error) => return Err(storage(error)),
        }
        Ok(())
    }
    fn load_input(&mut self, metadata: InputMetadata<'_, '_>) -> Result<InputRecord, AdapterError> {
        let bytes = metadata.input().map_err(storage)?.ok_or(AdapterError::InvalidObservation)?;
        serde_json::from_slice(&bytes).map_err(|_| AdapterError::InvalidObservation)
    }
    fn install_owner(
        &mut self,
        owner: OwnerGrant,
        state: AdapterState,
    ) -> Result<(), AdapterError> {
        if owner.binding() != &self.binding || state.validate_owner(&owner).is_err() {
            return Err(AdapterError::InvalidObservation);
        }
        // Historical command receipts need durable exact-byte reconstruction before reattach.
        // Never replace an uncertain live host with a fresh process or a new secret.
        if self.host.is_some()
            || state.checkpoint().is_some()
            || self
                .configuration
                .state_directory
                .join("host.lock")
                .try_exists()
                .map_err(|_| AdapterError::Disconnected)?
        {
            return Err(AdapterError::Unsupported);
        }
        let session: SessionRecord = serde_json::from_slice(state.conversation())
            .map_err(|_| AdapterError::InvalidObservation)?;
        let expected = fence(&owner, &self.control);
        let host = OwnedHost::launch(
            &*self.configuration.hosts,
            owner,
            HostLaunch { artifact: self.configuration.artifact.clone(), state_dir: &self.configuration.state_directory, environment: &self.configuration.host_environment, confinement: self.configuration.confinement.as_deref() },
            |grant, identity| {
                bootstrap(
                    grant,
                    identity,
                    &self.control,
                    &self.configuration,
                    &P::HOST.sdk,
                    &session,
                    None,
                    None,
                )
            },
        )
        .map_err(launch_failed)?;
        self.host = Some(Host::Launched(host));
        self.normalizer.scope.session = Some(session);
        self.normalizer.scope.fence = Some(expected);
        self.connect(0)
    }
}
/// Why a host did not launch, as the owner decides on it: a refusal of its startup data is typed,
/// since it repeats on every launch with the same session; anything else is a host not reached.
pub(crate) fn launch_failed(error: std::io::Error) -> AdapterError {
    match alondra_engine_ports::agent_host::LaunchRefusal::of(&error) {
        Some(refusal) => AdapterError::LaunchRefused(refusal),
        None => AdapterError::Unreachable(format!("launching the host: {error}")),
    }
}
pub(super) fn bootstrap(
    owner: &impl crate::wire::HostOwner,
    identity: &LaunchIdentity,
    control: &ControlIdentity,
    configuration: &WorkerConfiguration,
    sdk: &alondra_agent_protocol::SdkRelease,
    session: &SessionRecord,
    orchestrator: Option<&crate::batch::OrchestratorProfile>,
    continued: Option<Continued>,
) -> std::io::Result<Vec<u8>> {
    let secret = control
        .secret
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    if configuration
        .native_environment
        .values()
        .any(|value| value.contains(&secret))
    {
        return Err(std::io::Error::other(
            "private control material in native environment",
        ));
    }
    let frame =
        alondra_agent_protocol::Frame::new(Body::Challenge(alondra_agent_protocol::Challenge {
            fence: fence(owner, control),
            execution: execution(owner),
            host_instance_id: control.host_instance_id.clone(),
            nonce: "0".repeat(64),
            executable_sha256: identity.artifact().executable_sha256().into(),
        }));
    alondra_agent_protocol::encode(&frame).map_err(std::io::Error::other)?;
    let mut bootstrap = serde_json::json!({
        "state_dir": identity.state_dir(), "ownership_path": identity.ownership_path(), "socket_path": identity.socket_path(), "host_instance_id": control.host_instance_id, "control_secret": secret,
        "fence": fence(owner, control), "execution": execution(owner),
        "manifest": { "mode": "node_bundle", "artifact_path": identity.artifact().artifact(), "host_release": control.host_release, "host_sha256": identity.artifact().artifact_sha256(), "executable_sha256": identity.artifact().executable_sha256(), "sdk_version": sdk.version },
        "native": { "session_id": session.session_id, "executable": configuration.native_executable, "cwd": configuration.native_directory, "env": configuration.native_environment }
    });
    if let Some(continued) = continued {
        bootstrap["journal_base"] = continued.journal_base.into();
        if continued.opens_on_control {
            bootstrap["opens_on_control"] = true.into();
        }
        bootstrap["native"]["resume"] = continued.resume.into();
    }
    if session.continued {
        bootstrap["native"]["resume"] = true.into();
    }
    match (orchestrator, &configuration.worker) {
        (Some(_), Some(_)) => return Err(std::io::Error::other("a host runs the orchestrator or a task, never both")),
        (Some(profile), None) => bootstrap["orchestrator"] = serde_json::to_value(profile).map_err(std::io::Error::other)?,
        (None, Some(profile)) => bootstrap["worker"] = serde_json::to_value(profile).map_err(std::io::Error::other)?,
        (None, None) => {}
    }
    serde_json::to_vec(&bootstrap).map_err(std::io::Error::other)
}
pub(super) fn random_uuid() -> Result<MessageUuid, AdapterError> {
    let mut bytes = [0; 16];
    getrandom::fill(&mut bytes).map_err(|_| AdapterError::Disconnected)?;
    bytes[6] = (bytes[6] & 15) | 64;
    bytes[8] = (bytes[8] & 63) | 128;
    let hex = bytes
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    MessageUuid::new(format!(
        "{}-{}-{}-{}-{}",
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..]
    ))
    .map_err(|_| AdapterError::InvalidObservation)
}
fn storage(error: alondra_store::Error) -> AdapterError {
    AdapterError::Storage(error.to_string())
}

#[cfg(test)]
#[path = "facade_tests.rs"]
mod facade_tests;

#[cfg(test)]
mod launch_failed_tests {
    use super::*;
    use alondra_engine_ports::agent_host::LaunchRefusal;

    // A launch refused for its startup data reaches the owner as that refusal, whatever its words;
    // any other failure of the launch is a host that could not be reached.
    #[test]
    fn a_refused_startup_data_is_a_typed_refusal_and_any_other_launch_failure_an_unreached_host() {
        for refusal in [LaunchRefusal::StartupDataEmpty, LaunchRefusal::StartupDataTooLarge] {
            assert!(matches!(launch_failed(refusal.error()), AdapterError::LaunchRefused(cause) if cause == refusal));
        }
        let worded_alike = std::io::Error::new(std::io::ErrorKind::PermissionDenied, "private bootstrap capacity");
        assert!(matches!(launch_failed(worded_alike), AdapterError::Unreachable(_)), "an error that only reads like the refusal is not one");
    }
}

#[cfg(test)]
mod spec_tests {
    use super::*;
    use crate::provider::{HostSpec, TEST_HOST, TestProvider};
    use alondra_agent_application::{Normalization, ObservationMetadata};
    use alondra_provider_contract::OrderedObservation;

    /// A provider whose host reads no MCP server, as an ACP host.
    struct WithoutMcp;
    impl NativeProvider for WithoutMcp {
        const PROVIDER: alondra_engine_ports::agent_workers::Provider = alondra_engine_ports::agent_workers::Provider::Antigravity;
        const HOST: HostSpec = HostSpec { mcp_controls: false, ..TEST_HOST };
        fn normalize(_: &HostScope, _: &OrderedObservation, _: &ObservationMetadata<'_, '_>) -> Result<Normalization, AdapterError> {
            Err(AdapterError::Unsupported)
        }
        fn skip(_: &HostScope, _: &OrderedObservation, _: &ObservationMetadata<'_, '_>) -> Result<Normalization, AdapterError> {
            Err(AdapterError::Unsupported)
        }
        fn answer(_: DecisionKind, _: &serde_json::Value, _: &Decision) -> Result<alondra_agent_protocol::Decision, AdapterError> {
            Err(AdapterError::Unsupported)
        }
    }

    #[test]
    fn an_mcp_control_reaches_only_a_host_that_reads_mcp_servers() {
        let controls = [
            Control::ReadMcpStatus,
            Control::ReconnectMcp { server: "linear".into() },
            Control::StartMcpSignIn { server: "linear".into() },
            Control::ClearMcpSignIn { server: "linear".into() },
        ];
        for control in controls {
            let operation = ControlOperation::Control(control);
            assert!(control_action::<TestProvider>(&operation).is_ok(), "{operation:?}");
            assert!(matches!(control_action::<WithoutMcp>(&operation), Err(AdapterError::Unsupported)), "{operation:?}");
        }
        let interrupt = ControlOperation::Control(Control::Interrupt { turn: None });
        assert!(matches!(control_action::<WithoutMcp>(&interrupt), Ok(Action::Interrupt)));
    }
}
