use crate::provider::HostSpec;
use alondra_agent_protocol::{
    SdkRelease, Attach, Body, Command, CommandRegistry, CommandStatus, Execution, Fence, Frame, FramedReader,
    HostExpectation, ReceiptOutcome, ReceiptPhase, ReceivedFrame,
    encode, owner_proof, verify_host_proof,
};
use alondra_engine_ports::agent_host::VerifiedArtifact;
use alondra_provider_contract::{AdapterError, Handoff, PreparedCommand};
use alondra_foundation::DataEpoch;
use alondra_store::OwnerGrant;
use std::collections::VecDeque;
use std::io::{Cursor, Read, Write};
use std::os::unix::net::UnixStream;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// What the host may hold without acknowledgement: events that arrive while a command waits for its receipt.
const MAX_QUEUED_EVENTS: usize = 16_384;
const MAX_QUEUED_BYTES: usize = 64 * 1024 * 1024;

/// How long a command waits for its receipt.
pub(super) enum ReceiptWait {
    /// The write and the receipt, both by this deadline.
    Within(Instant),
    /// As long as the host lives, for a receipt the host gives only once its native process has
    /// done its part. The I/O timeout bounds the write, and the read of each frame once the host
    /// began writing it; a host that ends closes its end, which answers the wait at once.
    WhileTheHostLives(Duration),
}
impl ReceiptWait {
    /// When the next frame must have arrived, once the host may be read.
    fn next_frame(&self, probe: &UnixStream) -> Result<Instant, AdapterError> {
        match self {
            Self::Within(deadline) => Ok(*deadline),
            Self::WhileTheHostLives(io) => {
                while !alondra_foundation::readable(probe, *io).map_err(disconnected)? {}
                alondra_foundation::clock::instant().into_std().checked_add(*io).ok_or(AdapterError::Disconnected)
            }
        }
    }
}

/// Who may command an owned host: what its fence and execution name, and the owner's generation.
/// The store's `OwnerGrant` owns a task's host; an orchestrator batch's claim owns its own.
pub trait HostOwner {
    fn owner_generation(&self) -> u64;
    fn epoch(&self) -> &DataEpoch;
    fn host(&self) -> &str;
    fn wire_execution(&self) -> Execution;
}
impl HostOwner for OwnerGrant {
    fn owner_generation(&self) -> u64 {
        self.generation()
    }
    fn epoch(&self) -> &DataEpoch {
        self.scope().epoch()
    }
    fn host(&self) -> &str {
        self.execution().host().as_str()
    }
    fn wire_execution(&self) -> Execution {
        let stamp = self.execution();
        Execution::Task(alondra_agent_protocol::TaskExecution {
            task_id: stamp.task().clone(),
            agent_id: stamp.node().clone(),
            conversation_id: stamp.conversation().as_str().into(),
            process_instance_id: stamp.instance().as_str().into(),
            generation: stamp.generation(),
        })
    }
}

/// What a host must declare before an owner attaches: a task's native session asks for decisions
/// that only a host which can carry them may hold; an orchestrator batch asks for none.
fn required_capabilities(spec: &HostSpec, execution: &Execution) -> Option<&'static [&'static str]> {
    match execution {
        Execution::Task(_) => Some(spec.task_capabilities),
        Execution::Orchestrator(_) => spec.orchestrator_capabilities,
    }
}

/// The host as it was launched, by the manifest it runs with: this daemon's artifact, or for a host
/// a daemon of another release left running, the one that daemon recorded. Its files may be gone:
/// Homebrew removes a release once the next is installed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct LaunchedAs {
    pub host_sha256: String,
    pub executable_sha256: String,
    pub sdk_version: String,
}
impl LaunchedAs {
    pub fn this_release(artifact: &VerifiedArtifact, sdk: &SdkRelease) -> Self {
        Self { host_sha256: artifact.artifact_sha256().into(), executable_sha256: artifact.executable_sha256().into(), sdk_version: sdk.version.into() }
    }
}

pub(super) struct ControlIdentity {
    pub profile_id: String,
    pub account_id: String,
    pub host_instance_id: String,
    pub secret: [u8; 32],
    pub host_release: String,
}

/// Owned by the host adapter, never returned by the public controller.
pub(super) struct Connection {
    reader: FramedReader<DeadlineReader>,
    read_deadline: Arc<Mutex<Instant>>,
    writer: UnixStream,
    probe: UnixStream,
    pending_attach: Attach,
    capabilities: Vec<String>,
    /// The host whose handled frames the virtual clock waits for, when it reports them.
    frames_host: Option<String>,
    commands: CommandRegistry,
    queued: VecDeque<ReceivedFrame>,
    queued_bytes: usize,
    cursor: LaneCursor,
    failed: bool,
    /// An acknowledgement could not be written, as to a host that ended: nothing more is sent to
    /// it, and what it wrote before is still read.
    unwritable: bool,
}
impl Connection {
    pub fn attach(
        stream: UnixStream,
        owner: &impl HostOwner,
        spec: &HostSpec,
        launched: &LaunchedAs,
        control: &ControlIdentity,
        committed_cursor: u64,
        deadline: Instant,
    ) -> Result<Self, AdapterError> {
        if committed_cursor > alondra_agent_protocol::MAX_SAFE_INTEGER {
            return Err(invalid("persisted host cursor bound"));
        }
        let fence = fence(owner, control);
        let execution = execution(owner);
        let required = required_capabilities(spec, &execution).ok_or_else(|| invalid("this provider runs no orchestrator"))?;
        fence.validate().map_err(protocol)?;
        execution.validate().map_err(protocol)?;
        let mut writer = stream.try_clone().map_err(disconnected)?;
        let probe = stream.try_clone().map_err(disconnected)?;
        let read_deadline = Arc::new(Mutex::new(deadline));
        let mut reader = FramedReader::new(DeadlineReader {
            stream,
            deadline: read_deadline.clone(),
        });
        let hello = receive(&mut reader, &read_deadline, deadline)?;
        let Body::Hello(hello) = hello.frame().body.clone() else {
            return Err(invalid("expected host hello"));
        };
        hello
            .negotiate(&HostExpectation {
                fence: &fence,
                host_release: &control.host_release,
                host_sha256: &launched.host_sha256,
                sdk_version: &launched.sdk_version,
                adoptable_sdk_versions: spec.sdk.adoptable,
                required_capabilities: required,
            })
            .map_err(protocol)?;
        let challenge = receive(&mut reader, &read_deadline, deadline)?;
        let Body::Challenge(challenge) = challenge.frame().body.clone() else {
            return Err(invalid("expected host challenge"));
        };
        if challenge.fence != fence
            || challenge.execution != execution
            || challenge.host_instance_id != control.host_instance_id
            || challenge.executable_sha256 != launched.executable_sha256
        {
            return Err(invalid("host challenge identity mismatch"));
        }
        let mut pending_attach = Attach {
            fence: fence.clone(),
            execution: execution.clone(),
            host_instance_id: control.host_instance_id.clone(),
            nonce: challenge.nonce,
            owner_generation: owner.owner_generation(),
            host_release: control.host_release.clone(),
            host_sha256: launched.host_sha256.clone(),
            executable_sha256: launched.executable_sha256.clone(),
            sdk_version: launched.sdk_version.clone(),
            proof: String::new(),
        };
        pending_attach.proof = owner_proof(&control.secret, &pending_attach).map_err(protocol)?;
        let frames_host = spec.reports_handled_frames.then(|| control.host_instance_id.clone());
        write(
            frames_host.as_deref(),
            &mut writer,
            &encode(&Frame::new(Body::Attach(pending_attach.clone()))).map_err(protocol)?,
            deadline,
        )?;
        let attached = receive(&mut reader, &read_deadline, deadline)?;
        let Body::Attached(attached) = &attached.frame().body else {
            return Err(invalid("expected authenticated host response"));
        };
        verify_host_proof(&control.secret, &pending_attach, attached).map_err(protocol)?;
        Ok(Self {
            reader,
            read_deadline,
            writer,
            probe,
            pending_attach,
            capabilities: hello.capabilities,
            frames_host,
            commands: CommandRegistry::new(fence, execution).map_err(protocol)?,
            queued: VecDeque::new(),
            queued_bytes: 0,
            cursor: LaneCursor {
                committed: committed_cursor,
                delivered: None,
            },
            failed: false,
            unwritable: false,
        })
    }

    /// The caller is the private adapter's submit path, after the controller has
    /// persisted exact command bytes and rechecked its real DispatchAttempt.
    pub fn submit(
        &mut self,
        owner: &impl HostOwner,
        prepared: &PreparedCommand,
        wait: ReceiptWait,
    ) -> Result<Handoff, AdapterError> {
        self.check_writer(owner)?;
        let result = self.submit_inner(prepared, wait);
        if result.is_err() {
            self.failed = true;
        }
        result
    }
    fn submit_inner(
        &mut self,
        prepared: &PreparedCommand,
        wait: ReceiptWait,
    ) -> Result<Handoff, AdapterError> {
        let mut input = FramedReader::new(Cursor::new(prepared.bytes()));
        let received = input
            .read_received()
            .map_err(protocol)?
            .ok_or_else(|| invalid("missing command"))?;
        if input.read_received().map_err(protocol)?.is_some() {
            return Err(invalid("multiple prepared commands"));
        }
        let Body::Command(command) = &received.frame().body else {
            return Err(invalid("prepared value is not a command"));
        };
        if encode(received.frame()).map_err(protocol)? != prepared.bytes() {
            return Err(invalid("prepared command encoding changed"));
        }
        if !self.carries(&command.action) {
            return Ok(Handoff::RefusedBeforeOffer);
        }
        if self.commands.record(command).map_err(protocol)? == CommandStatus::Duplicate {
            return Err(invalid("command replay requires positive reconciliation"));
        }
        let written = match wait {
            ReceiptWait::Within(deadline) => deadline,
            ReceiptWait::WhileTheHostLives(io) => alondra_foundation::clock::instant().into_std().checked_add(io).ok_or(AdapterError::Disconnected)?,
        };
        write(self.frames_host.as_deref(), &mut self.writer, prepared.bytes(), written)?;
        let expected_command = command.command_id.clone();
        loop {
            let deadline = wait.next_frame(&self.probe)?;
            let received = receive(&mut self.reader, &self.read_deadline, deadline)?;
            match &received.frame().body {
                Body::Receipt(receipt) => {
                    match self.commands.receipt(receipt) {
                        Ok(_) | Err(alondra_agent_protocol::Error::UnknownCommand) => {}
                        Err(error) => return Err(protocol(error)),
                    }
                    if receipt.command_id == expected_command {
                        match &receipt.outcome {
                            ReceiptOutcome::Rejected { .. } => {
                                return Ok(Handoff::RefusedBeforeOffer);
                            }
                            ReceiptOutcome::Accepted {
                                phase: ReceiptPhase::Offered | ReceiptPhase::Applied,
                            } => return Ok(Handoff::Offered),
                            ReceiptOutcome::Accepted {
                                phase: ReceiptPhase::Admitted,
                            } => {}
                        }
                    }
                }
                Body::Event(_) => self.queue(received)?,
                _ => return Err(invalid("unexpected host response after attach")),
            }
        }
    }
    /// Reconciles a dispatch whose receipt a crash lost by re-sending its exact recorded bytes and
    /// reading the host's definitive answer. A command the host never had is admitted and acted on
    /// now (its final receipt arrives); one the host already had returns its retained receipt, which
    /// may be admitted-only when the action ran but its outcome is unknown. The first receipt for
    /// the command is final: offered/applied is a handoff, rejected a pre-offer refusal, and an
    /// admitted-only answer is uncertainty, never permission to offer again.
    pub fn reconcile(
        &mut self,
        owner: &OwnerGrant,
        prepared: &PreparedCommand,
        deadline: Instant,
    ) -> Result<Handoff, AdapterError> {
        self.check_writer(owner)?;
        let result = self.reconcile_inner(prepared, deadline);
        if result.is_err() {
            self.failed = true;
        }
        result
    }
    fn reconcile_inner(
        &mut self,
        prepared: &PreparedCommand,
        deadline: Instant,
    ) -> Result<Handoff, AdapterError> {
        let mut input = FramedReader::new(Cursor::new(prepared.bytes()));
        let received = input.read_received().map_err(protocol)?.ok_or_else(|| invalid("missing command"))?;
        if input.read_received().map_err(protocol)?.is_some() {
            return Err(invalid("multiple prepared commands"));
        }
        let Body::Command(command) = &received.frame().body else {
            return Err(invalid("prepared value is not a command"));
        };
        if encode(received.frame()).map_err(protocol)? != prepared.bytes() {
            return Err(invalid("prepared command encoding changed"));
        }
        if !self.carries(&command.action) {
            return Ok(Handoff::RefusedBeforeOffer);
        }
        // A re-send is a deliberate replay, so a duplicate is expected, not a conflict.
        self.commands.record(command).map_err(protocol)?;
        write(self.frames_host.as_deref(), &mut self.writer, prepared.bytes(), deadline)?;
        let expected_command = command.command_id.clone();
        loop {
            let received = receive(&mut self.reader, &self.read_deadline, deadline)?;
            match &received.frame().body {
                Body::Receipt(receipt) => {
                    if receipt.command_id == expected_command {
                        return Ok(match &receipt.outcome {
                            ReceiptOutcome::Rejected { .. } => Handoff::RefusedBeforeOffer,
                            ReceiptOutcome::Accepted { phase: ReceiptPhase::Offered | ReceiptPhase::Applied } => Handoff::Offered,
                            ReceiptOutcome::Accepted { phase: ReceiptPhase::Admitted } => Handoff::Uncertain,
                        });
                    }
                }
                Body::Event(_) => self.queue(received)?,
                _ => return Err(invalid("unexpected host response after attach")),
            }
        }
    }
    pub(super) fn reports_state(&self) -> bool {
        self.capabilities.iter().any(|capability| capability == alondra_agent_protocol::HOST_STATE)
    }
    pub(super) fn capabilities(&self) -> &[String] {
        &self.capabilities
    }
    pub(super) fn supports_plan_supersession(&self) -> bool {
        self.capabilities.iter().any(|capability| capability == "plan_supersession")
    }
    /// Whether the host announced the capability that carries `action`. One that did not is never
    /// sent it, as its release may not even read it: the action is refused before any offer.
    fn carries(&self, action: &alondra_agent_protocol::Action) -> bool {
        action.capability().is_none_or(|capability| self.capabilities.iter().any(|announced| announced == capability))
    }
    pub fn prepare(
        &self,
        owner: &impl HostOwner,
        command: Command,
    ) -> Result<PreparedCommand, AdapterError> {
        self.check_owner(owner)?;
        if command.fence != self.pending_attach.fence
            || command.execution != self.pending_attach.execution
        {
            return Err(invalid("command owner identity mismatch"));
        }
        PreparedCommand::new(encode(&Frame::new(Body::Command(command))).map_err(protocol)?)
    }
    pub fn next(
        &mut self,
        owner: &impl HostOwner,
        deadline: Instant,
    ) -> Result<ReceivedFrame, AdapterError> {
        self.check_owner(owner)?;
        let result = self.next_inner(deadline);
        if result.is_err() {
            self.failed = true;
        }
        result
    }
    fn next_inner(&mut self, deadline: Instant) -> Result<ReceivedFrame, AdapterError> {
        loop {
            let received = if let Some(frame) = self.queued.pop_front() {
                self.queued_bytes -= frame.payload().len();
                frame
            } else {
                receive(&mut self.reader, &self.read_deadline, deadline)?
            };
            match &received.frame().body {
                Body::Receipt(receipt) => {
                    // After adoption the host re-sends receipts for commands this fresh registry
                    // never issued; those are reconciled separately, so an unknown one is ignored.
                    match self.commands.receipt(receipt) {
                        Ok(_) | Err(alondra_agent_protocol::Error::UnknownCommand) => {}
                        Err(error) => return Err(protocol(error)),
                    }
                }
                Body::Event(event) => {
                    self.check_event(&received)?;
                    self.cursor.deliver(event.cursor)?;
                    return Ok(received);
                }
                _ => return Err(invalid("unexpected host observation")),
            }
        }
    }
    fn check_event(&self, frame: &ReceivedFrame) -> Result<(), AdapterError> {
        let Body::Event(event) = &frame.frame().body else {
            return Err(invalid("not a host event"));
        };
        if event.fence != self.pending_attach.fence
            || event.execution != self.pending_attach.execution
        {
            return Err(invalid("host event identity mismatch"));
        }
        Ok(())
    }
    fn queue(&mut self, frame: ReceivedFrame) -> Result<(), AdapterError> {
        self.check_event(&frame)?;
        self.queued_bytes = queued_size(self.queued.len(), self.queued_bytes, frame.payload().len())?;
        self.queued.push_back(frame);
        Ok(())
    }
    /// Only WorkerController invokes this after evidence, checkpoint and facts commit.
    pub fn acknowledge(
        &mut self,
        owner: &impl HostOwner,
        cursor: u64,
        deadline: Instant,
    ) -> Result<(), AdapterError> {
        self.check_writer(owner)?;
        if self.cursor.delivered != Some(cursor) {
            return Err(invalid("ACK exceeds delivered evidence"));
        }
        let frame = Frame::new(Body::Acknowledge(alondra_agent_protocol::Acknowledge {
            fence: self.pending_attach.fence.clone(),
            execution: self.pending_attach.execution.clone(),
            host_instance_id: self.pending_attach.host_instance_id.clone(),
            owner_generation: self.pending_attach.owner_generation,
            cursor,
        }));
        let result = write(
            self.frames_host.as_deref(),
            &mut self.writer,
            &encode(&frame).map_err(protocol)?,
            deadline,
        );
        if result.is_err() {
            self.unwritable = true;
        } else {
            self.cursor.committed = self.cursor.committed.max(cursor);
        }
        result
    }
    /// Whether a host event is waiting to be read, without consuming it: one already queued, or
    /// bytes on the socket within `timeout`. A frame is never split by this wait.
    pub fn readable(&self, timeout: std::time::Duration) -> Result<bool, AdapterError> {
        if !self.queued.is_empty() {
            return Ok(true);
        }
        if self.failed {
            return Err(AdapterError::Disconnected);
        }
        alondra_foundation::readable(&self.probe, timeout).map_err(disconnected)
    }
    /// `readable`, ended early, with false, when `bell` rings first.
    pub fn readable_unless_rung(&self, timeout: std::time::Duration, bell: &alondra_foundation::clock::Bell) -> Result<bool, AdapterError> {
        if !self.queued.is_empty() {
            return Ok(true);
        }
        if self.failed {
            return Err(AdapterError::Disconnected);
        }
        alondra_foundation::readable_unless_rung(&self.probe, bell, timeout).map_err(disconnected)
    }
    fn check_writer(&self, owner: &impl HostOwner) -> Result<(), AdapterError> {
        if self.unwritable {
            return Err(AdapterError::Disconnected);
        }
        self.check_owner(owner)
    }
    fn check_owner(&self, owner: &impl HostOwner) -> Result<(), AdapterError> {
        if self.failed {
            return Err(AdapterError::Disconnected);
        }
        if owner.owner_generation() != self.pending_attach.owner_generation
            || owner.epoch() != &self.pending_attach.fence.data_epoch
            || execution(owner) != self.pending_attach.execution
            || owner.host() != self.pending_attach.fence.host_id
        {
            return Err(invalid("stale host owner"));
        }
        Ok(())
    }
}
/// The queue's bytes once one more event of `size` joins its `count` events and `bytes`.
fn queued_size(count: usize, bytes: usize, size: usize) -> Result<usize, AdapterError> {
    if count >= MAX_QUEUED_EVENTS {
        return Err(invalid("host event count capacity"));
    }
    bytes
        .checked_add(size)
        .filter(|size| *size <= MAX_QUEUED_BYTES)
        .ok_or_else(|| invalid("host event byte capacity"))
}
struct LaneCursor {
    committed: u64,
    delivered: Option<u64>,
}
impl LaneCursor {
    fn deliver(&mut self, cursor: u64) -> Result<(), AdapterError> {
        let valid = cursor > 0
            && match self.delivered {
                Some(previous) => previous.checked_add(1) == Some(cursor),
                None => cursor <= self.committed.saturating_add(1),
            };
        if !valid {
            return Err(invalid("host event cursor gap"));
        }
        self.delivered = Some(cursor);
        Ok(())
    }
}
struct DeadlineReader {
    stream: UnixStream,
    deadline: Arc<Mutex<Instant>>,
}
impl Read for DeadlineReader {
    fn read(&mut self, bytes: &mut [u8]) -> std::io::Result<usize> {
        let deadline = *self
            .deadline
            .lock()
            .map_err(|_| std::io::Error::other("deadline lock"))?;
        read_bounded(&mut self.stream, bytes, deadline, || alondra_foundation::clock::instant().into_std())
    }
}
fn receive(
    reader: &mut FramedReader<DeadlineReader>,
    shared_deadline: &Arc<Mutex<Instant>>,
    deadline: Instant,
) -> Result<ReceivedFrame, AdapterError> {
    *shared_deadline
        .lock()
        .map_err(|_| AdapterError::Disconnected)? = deadline;
    reader
        .read_received()
        .map_err(protocol)?
        .ok_or(AdapterError::Disconnected)
}
fn write(host: Option<&str>, writer: &mut UnixStream, bytes: &[u8], deadline: Instant) -> Result<(), AdapterError> {
    if let Some(host) = host {
        alondra_foundation::clock::frame_sent(host);
    }
    let written = write_bounded(writer, bytes, deadline, || alondra_foundation::clock::instant().into_std()).map_err(disconnected);
    if let (Some(host), Err(_)) = (host, &written) {
        alondra_foundation::clock::frame_handled(host);
    }
    written
}
fn write_bounded<W: Write + TimeoutWriter>(
    writer: &mut W,
    mut bytes: &[u8],
    deadline: Instant,
    mut now: impl FnMut() -> Instant,
) -> std::io::Result<()> {
    while !bytes.is_empty() {
        writer.timeout(budget(deadline, now())?)?;
        match writer.write(bytes) {
            Ok(0) => return Err(std::io::Error::from(std::io::ErrorKind::WriteZero)),
            Ok(count) => bytes = &bytes[count..],
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted || timed_out(&error) => continue,
            Err(error) => return Err(error),
        }
    }
    writer.timeout(budget(deadline, now())?)?;
    writer.flush()
}
trait TimeoutWriter {
    fn timeout(&self, duration: std::time::Duration) -> std::io::Result<()>;
}
impl TimeoutWriter for UnixStream {
    fn timeout(&self, duration: std::time::Duration) -> std::io::Result<()> {
        match self.set_write_timeout(Some(duration)) {
            // macOS answers EINVAL once the host closed its end: the bytes already written reached
            // it, and a write of more fails with the error that says why.
            Err(error) if error.kind() == std::io::ErrorKind::InvalidInput && error.raw_os_error().is_some() => Ok(()),
            set => set,
        }
    }
}
fn budget(deadline: Instant, now: Instant) -> std::io::Result<std::time::Duration> {
    deadline
        .checked_duration_since(now)
        .filter(|duration| !duration.is_zero())
        .ok_or_else(|| std::io::Error::from(std::io::ErrorKind::TimedOut))
}
fn disconnected(error: std::io::Error) -> AdapterError {
    AdapterError::Unreachable(error.to_string())
}
fn invalid(message: &str) -> AdapterError {
    AdapterError::Protocol(message.into())
}
fn protocol(error: alondra_agent_protocol::Error) -> AdapterError {
    AdapterError::Protocol(error.to_string())
}
pub(super) fn fence(owner: &impl HostOwner, control: &ControlIdentity) -> Fence {
    Fence {
        profile_id: control.profile_id.clone(),
        account_id: control.account_id.clone(),
        data_epoch: owner.epoch().clone(),
        host_id: owner.host().into(),
    }
}
pub(super) fn execution(owner: &impl HostOwner) -> Execution {
    owner.wire_execution()
}

trait TimeoutReader {
    fn timeout(&self, duration: std::time::Duration) -> std::io::Result<()>;
}
impl TimeoutReader for UnixStream {
    fn timeout(&self, duration: std::time::Duration) -> std::io::Result<()> {
        match self.set_read_timeout(Some(duration)) {
            // macOS answers EINVAL once the host closed its end: no read can block any more, and
            // what the host wrote before is still there to read.
            Err(error) if error.kind() == std::io::ErrorKind::InvalidInput && error.raw_os_error().is_some() => Ok(()),
            set => set,
        }
    }
}
fn read_bounded<R: Read + TimeoutReader>(
    reader: &mut R,
    bytes: &mut [u8],
    deadline: Instant,
    mut now: impl FnMut() -> Instant,
) -> std::io::Result<usize> {
    loop {
        reader.timeout(budget(deadline, now())?)?;
        match reader.read(bytes) {
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted || timed_out(&error) => continue,
            read => return read,
        }
    }
}
/// A socket timeout ran out in real time. The deadline is on the daemon's clock, which a virtual
/// clock holds while the daemon works: the caller reads the clock again before it gives up.
fn timed_out(error: &std::io::Error) -> bool {
    matches!(error.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut)
}
#[cfg(test)]
mod tests {
    use super::*;
    // spec: antigravity-turns/turns/event-cursors-are-contiguous [unit]
    #[test]
    fn lane_replay_precedes_durable_commit_without_skipping_wire_evidence() {
        let mut cursor = LaneCursor {
            committed: 12,
            delivered: None,
        };
        cursor.deliver(11).unwrap();
        assert_eq!(cursor.delivered, Some(11));
        cursor.deliver(12).unwrap();
        assert!(cursor.deliver(14).is_err());
        assert_eq!(cursor.delivered, Some(12));
        cursor.deliver(13).unwrap();
        assert!(cursor.deliver(13).is_err());
        let mut fresh = LaneCursor {
            committed: 0,
            delivered: None,
        };
        assert!(fresh.deliver(0).is_err());
        assert!(fresh.deliver(2).is_err());
        assert_eq!(fresh.delivered, None);
        fresh.deliver(1).unwrap();
    }
    // While a command waits for its receipt, two large tool results and many small events
    // arriving meanwhile are queued, up to what the host itself holds without acknowledgement.
    // spec: antigravity-turns/turns/events-queued-behind-a-receipt [unit]
    #[test]
    fn events_queued_behind_a_receipt_hold_two_large_results() {
        let large = 900_000;
        let one = queued_size(0, 0, large).unwrap();
        assert_eq!(queued_size(1, one, large).unwrap(), 2 * large);
        assert!(queued_size(1_000, 2 * large, 1).is_ok());
        assert!(queued_size(16_383, 0, 1).is_ok());
        assert!(queued_size(16_384, 0, 1).is_err(), "an event past 16,384 queued is refused");
        let mib64 = 64 * 1024 * 1024;
        assert_eq!(queued_size(1, mib64 - 1, 1).unwrap(), mib64);
        assert!(queued_size(1, mib64 - 1, 2).is_err(), "an event that takes the queue past 64 MiB is refused");
    }
    /// A host that answers the owner's input only after `before` events of its own: the first two
    /// carry 900,000-byte tool results, the rest are small.
    fn events_then_receipt(owner: &FixtureOwner, before: u64) -> (Connection, std::thread::JoinHandle<()>) {
        attached_host(owner, move |mut reader, mut writer| {
            let received = reader.read_received().unwrap().expect("the owner sends its input");
            let Body::Command(command) = &received.frame().body else { panic!("the owner sends its input") };
            let event = |cursor: u64| {
                let content = if cursor <= 2 { "x".repeat(900_000) } else { format!("event {cursor}") };
                Frame::new(Body::Event(alondra_agent_protocol::Event {
                    fence: command.fence.clone(), execution: command.execution.clone(), cursor,
                    observation: alondra_agent_protocol::Observation::Sdk {
                        kind: alondra_agent_protocol::SdkEventKind::Status, native: alondra_agent_protocol::NativeCorrelation::default(),
                        payload: serde_json::json!({"type": "tool_result", "content": content}), failures: vec![],
                    },
                }))
            };
            for cursor in 1..=before {
                if writer.write(&event(cursor)).is_err() { return; }
            }
            let _ = writer.write(&Frame::new(Body::Receipt(alondra_agent_protocol::Receipt {
                fence: command.fence.clone(), execution: command.execution.clone(), command_id: command.command_id.clone(),
                command_sha256: received.digest().into(), outcome: ReceiptOutcome::Accepted { phase: ReceiptPhase::Offered },
            })));
        })
    }
    // spec: antigravity-turns/turns/events-queued-behind-a-receipt [unit]
    #[test]
    fn events_that_arrive_while_an_input_waits_for_its_receipt_are_kept_and_handed_out_in_order() {
        let owner = FixtureOwner("epoch-test".into());
        let (mut connection, host) = events_then_receipt(&owner, 1_002);
        let start = first_input(&connection, &owner);
        assert_eq!(connection.submit(&owner, &start, ReceiptWait::Within(Instant::now() + Duration::from_secs(30))).unwrap(), Handoff::Offered);
        host.join().unwrap();
        let deadline = Instant::now() + Duration::from_secs(30);
        let handed: Vec<(u64, usize)> = (0..1_002).map(|_| {
            let frame = connection.next(&owner, deadline).unwrap();
            let Body::Event(event) = &frame.frame().body else { panic!("only events were queued") };
            (event.cursor, frame.payload().len())
        }).collect();
        assert_eq!(handed.iter().map(|(cursor, _)| *cursor).collect::<Vec<_>>(), (1..=1_002).collect::<Vec<_>>(), "every event behind the receipt is handed out, in order");
        assert!(handed[..2].iter().all(|(_, size)| *size > 900_000), "both large tool results are kept whole");
    }
    // spec: antigravity-turns/turns/events-queued-behind-a-receipt [unit]
    #[test]
    fn an_event_past_the_host_queue_limit_fails_the_wait_for_a_receipt() {
        let owner = FixtureOwner("epoch-test".into());
        let (mut connection, host) = events_then_receipt(&owner, 16_385);
        let start = first_input(&connection, &owner);
        let answer = connection.submit(&owner, &start, ReceiptWait::Within(Instant::now() + Duration::from_secs(60)));
        assert!(answer.is_err(), "the 16,385th queued event is refused: {answer:?}");
        drop(connection);
        host.join().unwrap();
    }
    struct Fragmented {
        bytes: Cursor<Vec<u8>>,
        deadline: Instant,
        clock: std::vec::IntoIter<Instant>,
    }
    impl TimeoutReader for Cursor<Vec<u8>> {
        fn timeout(&self, _: Duration) -> std::io::Result<()> {
            Ok(())
        }
    }
    impl Read for Fragmented {
        fn read(&mut self, bytes: &mut [u8]) -> std::io::Result<usize> {
            let count = bytes.len().min(1);
            let (clock, deadline) = (&mut self.clock, self.deadline);
            read_bounded(&mut self.bytes, &mut bytes[..count], deadline, || clock.next().unwrap_or(deadline))
        }
    }
    struct FixtureOwner(DataEpoch);
    impl HostOwner for FixtureOwner {
        fn owner_generation(&self) -> u64 {
            1
        }
        fn epoch(&self) -> &DataEpoch {
            &self.0
        }
        fn host(&self) -> &str {
            "host-test"
        }
        fn wire_execution(&self) -> Execution {
            Execution::Task(alondra_agent_protocol::TaskExecution {
                task_id: "task-test".into(),
                agent_id: "agent-test".into(),
                conversation_id: "conversation-test".into(),
                process_instance_id: "process-test".into(),
                generation: 7,
            })
        }
    }
    /// A host on the other end of a pair, past its hello, challenge and the owner's attach: it hands
    /// its reader and writer to `then` and returns what that returns.
    fn attached_host<T: Send + 'static>(
        owner: &FixtureOwner,
        then: impl FnOnce(FramedReader<UnixStream>, alondra_agent_protocol::FramedWriter<UnixStream>) -> T + Send + 'static,
    ) -> (Connection, std::thread::JoinHandle<T>) {
        let control = ControlIdentity { profile_id: "default".into(), account_id: "account-test".into(), host_instance_id: "instance-test".into(), secret: [7; 32], host_release: "0.3.5".into() };
        let launched = LaunchedAs { host_sha256: "b".repeat(64), executable_sha256: "c".repeat(64), sdk_version: crate::provider::TEST_HOST.sdk.version.into() };
        let (daemon, host) = UnixStream::pair().unwrap();
        let (fence, execution) = (fence(owner, &control), execution(owner));
        let hello = Frame::new(Body::Hello(alondra_agent_protocol::Hello {
            protocol_versions: vec![alondra_agent_protocol::PROTOCOL_VERSION],
            capabilities: ["streaming_input", "owner_attach", "commit_ack", "exact_decisions", "native_account_policy", "causal_child_continuations"].map(String::from).to_vec(),
            fence: fence.clone(),
            host_release: control.host_release.clone(),
            host_sha256: launched.host_sha256.clone(),
            sdk_version: launched.sdk_version.clone(),
        }));
        let challenge = Frame::new(Body::Challenge(alondra_agent_protocol::Challenge {
            fence,
            execution,
            host_instance_id: control.host_instance_id.clone(),
            nonce: "d".repeat(64),
            executable_sha256: launched.executable_sha256.clone(),
        }));
        let secret = control.secret;
        let host = std::thread::spawn(move || {
            let mut writer = alondra_agent_protocol::FramedWriter::new(host.try_clone().unwrap());
            let mut reader = FramedReader::new(host);
            writer.write(&hello).unwrap();
            writer.write(&challenge).unwrap();
            let Some(Frame { body: Body::Attach(attach), .. }) = reader.read().unwrap() else { panic!("the owner attaches") };
            let proof = alondra_agent_protocol::host_proof(&secret, &attach).unwrap();
            writer.write(&Frame::new(Body::Attached(alondra_agent_protocol::Attached {
                fence: attach.fence.clone(),
                execution: attach.execution.clone(),
                host_instance_id: attach.host_instance_id.clone(),
                owner_generation: attach.owner_generation,
                proof,
            }))).unwrap();
            then(reader, writer)
        });
        let connection = Connection::attach(daemon, owner, &crate::provider::TEST_HOST, &launched, &control, 0, Instant::now() + Duration::from_secs(30)).unwrap();
        (connection, host)
    }
    fn command(connection: &Connection, owner: &FixtureOwner, action: alondra_agent_protocol::Action) -> PreparedCommand {
        connection.prepare(owner, Command {
            fence: connection.pending_attach.fence.clone(),
            execution: connection.pending_attach.execution.clone(),
            command_id: "command-test".into(),
            deadline_ms: 123_456_789,
            action,
        }).unwrap()
    }
    fn first_input(connection: &Connection, owner: &FixtureOwner) -> PreparedCommand {
        command(connection, owner, alondra_agent_protocol::Action::Start {
            cwd: "/Users/ana/work".into(),
            input_id: alondra_foundation::MessageUuid::new("00000000-0000-4000-8000-000000000001").unwrap(),
            prompt: "Write the release notes".into(),
        })
    }
    // A host of an earlier release announces the capabilities it was built with. An action it did
    // not announce is refused before any offer, and not a byte of it reaches the host, which might
    // not even read it.
    // spec: antigravity-turns/turns/host-lane-refuses-what-the-host-did-not-announce [unit]
    #[test]
    fn an_action_the_host_did_not_announce_is_refused_without_reaching_it() {
        let owner = FixtureOwner("epoch-test".into());
        let (mut connection, host) = attached_host(&owner, |mut reader, _| std::iter::from_fn(|| reader.read().ok().flatten()).count());
        let clear = command(&connection, &owner, alondra_agent_protocol::Action::McpClearAuth { server: "linear".into() });
        assert_eq!(connection.submit(&owner, &clear, ReceiptWait::Within(Instant::now() + Duration::from_secs(30))).unwrap(), Handoff::RefusedBeforeOffer);
        drop(connection);
        assert_eq!(host.join().unwrap(), 0, "the host got nothing after the attach");
    }
    // An input waits for its receipt as long as the host lives, and the host that ends answers
    // that wait at once: the input is in doubt, and nothing waited on a clock to know it.
    // spec: antigravity-turns/turns/host-that-ends-before-its-receipt [unit]
    #[test]
    fn a_host_that_ends_before_its_receipt_ends_the_wait_for_it() {
        let owner = FixtureOwner("epoch-test".into());
        let (mut connection, host) = attached_host(&owner, |mut reader, _| {
            let Some(Frame { body: Body::Command(_), .. }) = reader.read().unwrap() else { panic!("the owner sends its input") };
        });
        let start = first_input(&connection, &owner);
        let wait = ReceiptWait::WhileTheHostLives(Duration::from_secs(24 * 60 * 60));
        let answer = connection.submit(&owner, &start, wait);
        assert!(answer.is_err(), "{answer:?}");
        host.join().unwrap();
    }
    // spec: antigravity-turns/turns/task-host-needs-decisions-and-no-orchestrator-host [unit]
    #[test]
    fn a_provider_that_runs_no_orchestrator_refuses_its_hosts_whatever_they_declare() {
        let orchestrator = Execution::Orchestrator(alondra_agent_protocol::OrchestratorExecution {
            lane: alondra_agent_protocol::OrchestratorLane::Orchestrator,
            run_id: "run".into(),
            conversation_id: "conversation".into(),
            generation: 1,
        });
        let without = HostSpec { orchestrator_capabilities: None, ..crate::provider::TEST_HOST };
        assert_eq!(required_capabilities(&without, &orchestrator), None);
        assert!(required_capabilities(&crate::provider::TEST_HOST, &orchestrator).is_some());
    }
    // spec: antigravity-turns/turns/task-host-needs-decisions-and-no-orchestrator-host [unit]
    #[test]
    fn a_task_host_that_does_not_announce_decisions_is_not_attached() {
        let owner = FixtureOwner("epoch-test".into());
        let control = ControlIdentity { profile_id: "default".into(), account_id: "account-test".into(), host_instance_id: "instance-test".into(), secret: [7; 32], host_release: "0.3.5".into() };
        let launched = LaunchedAs { host_sha256: "b".repeat(64), executable_sha256: "c".repeat(64), sdk_version: crate::provider::TEST_HOST.sdk.version.into() };
        let (daemon, host) = UnixStream::pair().unwrap();
        let hello = Frame::new(Body::Hello(alondra_agent_protocol::Hello {
            protocol_versions: vec![alondra_agent_protocol::PROTOCOL_VERSION],
            capabilities: ["streaming_input", "owner_attach", "commit_ack"].map(String::from).to_vec(),
            fence: fence(&owner, &control),
            host_release: control.host_release.clone(),
            host_sha256: launched.host_sha256.clone(),
            sdk_version: launched.sdk_version.clone(),
        }));
        let host = std::thread::spawn(move || {
            alondra_agent_protocol::FramedWriter::new(host.try_clone().unwrap()).write(&hello).unwrap();
            let mut reader = FramedReader::new(host);
            std::iter::from_fn(|| reader.read().ok().flatten()).count()
        });
        let attached = Connection::attach(daemon, &owner, &crate::provider::TEST_HOST, &launched, &control, 0, Instant::now() + Duration::from_secs(30));
        let missing = alondra_agent_protocol::Error::MissingCapability.to_string();
        assert!(matches!(&attached, Err(AdapterError::Protocol(error)) if *error == missing));
        drop(attached);
        assert_eq!(host.join().unwrap(), 0, "no attach reached the host");
    }
    struct OrchestratorOwner(DataEpoch);
    impl HostOwner for OrchestratorOwner {
        fn owner_generation(&self) -> u64 {
            1
        }
        fn epoch(&self) -> &DataEpoch {
            &self.0
        }
        fn host(&self) -> &str {
            "host-test"
        }
        fn wire_execution(&self) -> Execution {
            Execution::Orchestrator(alondra_agent_protocol::OrchestratorExecution {
                lane: alondra_agent_protocol::OrchestratorLane::Orchestrator,
                run_id: "run-test".into(),
                conversation_id: "conversation-test".into(),
                generation: 1,
            })
        }
    }
    // spec: antigravity-turns/turns/task-host-needs-decisions-and-no-orchestrator-host [unit]
    #[test]
    fn an_orchestrator_is_never_attached_to_a_host_of_a_provider_that_runs_none() {
        let owner = OrchestratorOwner("epoch-test".into());
        let control = ControlIdentity { profile_id: "default".into(), account_id: "account-test".into(), host_instance_id: "instance-test".into(), secret: [7; 32], host_release: "0.3.5".into() };
        let launched = LaunchedAs { host_sha256: "b".repeat(64), executable_sha256: "c".repeat(64), sdk_version: crate::provider::TEST_HOST.sdk.version.into() };
        let (daemon, host) = UnixStream::pair().unwrap();
        let hello = Frame::new(Body::Hello(alondra_agent_protocol::Hello {
            protocol_versions: vec![alondra_agent_protocol::PROTOCOL_VERSION],
            capabilities: ["streaming_input", "owner_attach", "commit_ack", "exact_decisions", "native_account_policy", "causal_child_continuations"].map(String::from).to_vec(),
            fence: fence(&owner, &control),
            host_release: control.host_release.clone(),
            host_sha256: launched.host_sha256.clone(),
            sdk_version: launched.sdk_version.clone(),
        }));
        let host = std::thread::spawn(move || {
            let _ = alondra_agent_protocol::FramedWriter::new(host.try_clone().unwrap()).write(&hello);
            let mut reader = FramedReader::new(host);
            std::iter::from_fn(|| reader.read().ok().flatten()).count()
        });
        let runs_none = HostSpec { orchestrator_capabilities: None, ..crate::provider::TEST_HOST };
        let attached = Connection::attach(daemon, &owner, &runs_none, &launched, &control, 0, Instant::now() + Duration::from_secs(30));
        assert!(matches!(&attached, Err(AdapterError::Protocol(error)) if error == "this provider runs no orchestrator"), "{:?}", attached.as_ref().err());
        drop(attached);
        assert_eq!(host.join().unwrap(), 0, "nothing reached the host");
    }
    #[test]
    fn a_task_host_that_cannot_carry_decisions_is_refused_and_an_orchestrator_host_needs_none() {
        let Body::Hello(mut hello) = serde_json::from_slice::<Frame>(include_bytes!("../../agent-protocol/fixtures/hello.json")).unwrap().body else { unreachable!() };
        hello.sdk_version = crate::provider::TEST_HOST.sdk.version.into();
        hello.capabilities = ["streaming_input", "owner_attach", "commit_ack", "native_account_policy", "causal_child_continuations"].map(String::from).to_vec();
        let task = Execution::Task(alondra_agent_protocol::TaskExecution {
            task_id: "task".into(),
            agent_id: "node".into(),
            conversation_id: "conversation".into(),
            process_instance_id: "process".into(),
            generation: 1,
        });
        let orchestrator = Execution::Orchestrator(alondra_agent_protocol::OrchestratorExecution {
            lane: alondra_agent_protocol::OrchestratorLane::Orchestrator,
            run_id: "run".into(),
            conversation_id: "conversation".into(),
            generation: 1,
        });
        let expect = |hello: &alondra_agent_protocol::Hello, execution: &Execution| hello.negotiate(&HostExpectation {
            fence: &hello.fence,
            host_release: &hello.host_release,
            host_sha256: &hello.host_sha256,
            sdk_version: &hello.sdk_version,
            adoptable_sdk_versions: crate::provider::TEST_HOST.sdk.adoptable,
            required_capabilities: required_capabilities(&crate::provider::TEST_HOST, execution).unwrap(),
        });
        assert!(matches!(expect(&hello, &task), Err(alondra_agent_protocol::Error::MissingCapability)));
        assert!(expect(&hello, &orchestrator).is_ok());
        hello.capabilities.push("exact_decisions".into());
        assert!(expect(&hello, &task).is_ok());
    }
    // A host that ends right after its last frames, such as the interrupted result of a close, leaves
    // them in the socket for a daemon that reads them later.
    // spec: antigravity-turns/turns/host-output-before-close-is-read [unit]
    #[test]
    fn what_a_host_wrote_before_it_closed_its_end_is_still_read() {
        let (mut daemon, mut host) = UnixStream::pair().unwrap();
        std::io::Write::write_all(&mut host, b"result").unwrap();
        drop(host);
        let mut bytes = [0; 16];
        let deadline = Instant::now() + std::time::Duration::from_secs(30);
        assert_eq!(read_bounded(&mut daemon, &mut bytes, deadline, Instant::now).unwrap(), 6);
        assert_eq!(read_bounded(&mut daemon, &mut bytes, deadline, Instant::now).unwrap(), 0, "then the end of the host");
    }
    // spec: antigravity-turns/turns/deadlines-are-absolute [unit]
    #[test]
    fn fragmented_frame_progress_cannot_reset_absolute_deadline() {
        let now = Instant::now();
        let deadline = now + Duration::from_secs(1);
        let bytes = include_bytes!("../../agent-protocol/fixtures/hello.json");
        let mut framed = (bytes.len() as u32).to_be_bytes().to_vec();
        framed.extend_from_slice(bytes);
        let reader = Fragmented {
            bytes: Cursor::new(framed),
            deadline,
            clock: vec![now, now, deadline].into_iter(),
        };
        let mut reader = FramedReader::new(reader);
        let error = reader
            .read_received()
            .err()
            .expect("fragmented frame must time out");
        assert!(
            matches!(error, alondra_agent_protocol::Error::Io(ref error) if error.kind() == std::io::ErrorKind::TimedOut)
        );
        assert!(matches!(
            reader.read_received(),
            Err(alondra_agent_protocol::Error::Poisoned)
        ));
    }
    struct PartialWriter(Vec<u8>);
    impl TimeoutWriter for PartialWriter {
        fn timeout(&self, _: Duration) -> std::io::Result<()> {
            Ok(())
        }
    }
    impl Write for PartialWriter {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.push(bytes[0]);
            Ok(1)
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    struct LateSocket {
        timeouts_left: usize,
        bytes: Cursor<Vec<u8>>,
    }
    impl TimeoutReader for LateSocket {
        fn timeout(&self, _: Duration) -> std::io::Result<()> {
            Ok(())
        }
    }
    impl Read for LateSocket {
        fn read(&mut self, bytes: &mut [u8]) -> std::io::Result<usize> {
            if self.timeouts_left > 0 {
                self.timeouts_left -= 1;
                return Err(std::io::Error::from(std::io::ErrorKind::WouldBlock));
            }
            self.bytes.read(bytes)
        }
    }
    // spec: antigravity-turns/turns/deadlines-are-absolute [unit]
    #[test]
    fn a_socket_timeout_in_real_time_waits_while_the_daemon_clock_allows() {
        let now = Instant::now();
        let deadline = now + Duration::from_secs(1);
        let mut socket = LateSocket { timeouts_left: 2, bytes: Cursor::new(b"frame".to_vec()) };
        let mut bytes = [0; 5];
        assert_eq!(read_bounded(&mut socket, &mut bytes, deadline, || now).unwrap(), 5);
        assert_eq!(&bytes, b"frame");
        let mut clock = vec![now, deadline].into_iter();
        let mut socket = LateSocket { timeouts_left: 1, bytes: Cursor::new(b"frame".to_vec()) };
        let error = read_bounded(&mut socket, &mut bytes, deadline, || clock.next().unwrap_or(deadline)).unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::TimedOut);
    }
    struct TimedOutWriter {
        timeouts_left: usize,
        written: Vec<u8>,
    }
    impl TimeoutWriter for TimedOutWriter {
        fn timeout(&self, _: Duration) -> std::io::Result<()> {
            Ok(())
        }
    }
    impl Write for TimedOutWriter {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            if self.timeouts_left > 0 {
                self.timeouts_left -= 1;
                return Err(std::io::Error::from(std::io::ErrorKind::TimedOut));
            }
            self.written.extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    // spec: antigravity-turns/turns/deadlines-are-absolute [unit]
    #[test]
    fn a_write_timeout_in_real_time_waits_while_the_daemon_clock_allows() {
        let now = Instant::now();
        let deadline = now + Duration::from_secs(1);
        let mut writer = TimedOutWriter { timeouts_left: 2, written: Vec::new() };
        write_bounded(&mut writer, b"command", deadline, || now).unwrap();
        assert_eq!(writer.written, b"command");
    }
    // spec: antigravity-turns/turns/deadlines-are-absolute [unit]
    #[test]
    fn fragmented_command_write_cannot_reset_absolute_deadline() {
        let now = Instant::now();
        let deadline = now + Duration::from_secs(1);
        let mut clock = vec![now, deadline].into_iter();
        let mut writer = PartialWriter(Vec::new());
        let error = write_bounded(&mut writer, b"command", deadline, || {
            clock.next().unwrap_or(deadline)
        })
        .unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::TimedOut);
        assert_eq!(writer.0, b"c");
    }

    /// The host reads a whole command and closes its end before the write's last step, as a host
    /// does that refuses its launch: the command was written, and what the host did with it is for
    /// the read that follows to say.
    #[test]
    fn a_command_the_host_read_before_closing_its_end_was_written() {
        use std::io::Read as _;
        let (mut daemon, host) = UnixStream::pair().unwrap();
        let mut host = Some(host);
        let now = Instant::now();
        let mut readings = 0;
        write_bounded(&mut daemon, b"command", now + Duration::from_secs(60), || {
            readings += 1;
            if readings == 2 {
                let mut host = host.take().expect("the host reads once");
                let mut read = [0; 7];
                host.read_exact(&mut read).unwrap();
                assert_eq!(&read, b"command");
            }
            now
        })
        .unwrap();
        assert_eq!(readings, 2);
    }
}
