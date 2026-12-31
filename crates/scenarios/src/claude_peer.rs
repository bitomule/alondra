// implements: outside-world
//! The Claude host of a scenario: it stands where the SDK host stands, on the host's socket, and
//! speaks the daemon's wire protocol with the real codec and the real proofs. Nothing of the
//! daemon's side of the protocol is replaced: the normalizer, the correlation of commands and the
//! adoption of hosts read what this peer writes as they read the real host's.
//!
//! What the peer says comes from a transcript: after each frame the daemon is expected to send,
//! the frames the host answers with. A frame the daemon sends that the transcript did not expect
//! is a mismatch, reported with both frames.

use alondra_agent_protocol::{
    Attach, Attached, Body, Challenge, Command, Execution, Fence, Frame, FramedReader, FramedWriter, Hello, PROTOCOL_VERSION,
    command_digest, host_proof, verify_owner_proof,
};
use alondra_agent_runtime::owned_host::{HostLauncher, HostSpawn};
use crate::error::ScenarioError;
use alondra_scenarios_transcript::frames::FrameComparator;
use alondra_scenarios_transcript::{Line, Transcript};
use serde::Deserialize;
use serde_json::Value;
use std::collections::VecDeque;
use std::io::Read;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command as Process, Stdio};
use std::sync::{Arc, Mutex};

/// The capabilities the peer announces: every action the protocol carries.
const CAPABILITIES: &[&str] = &[
    "streaming_input", "exact_decisions", "interrupt", "force_stop", "set_model", "set_permission_mode", "mcp_status",
    "mcp_reconnect", "mcp_sign_in", "mcp_clear_auth", "plan_supersession",
];

/// What the daemon wrote into the host's bootstrap file, as far as the peer needs it.
#[derive(Deserialize)]
struct Bootstrap {
    socket_path: PathBuf,
    host_instance_id: String,
    control_secret: String,
    fence: Fence,
    execution: Execution,
    manifest: Manifest,
    /// Where the events of a host that replaces another continue: after the last the daemon kept.
    #[serde(default)]
    journal_base: u64,
    /// The native session a Claude host runs; a Codex host's bootstrap names none.
    #[serde(default)]
    native: Native,
    #[serde(default)]
    worker: Option<Worker>,
}

/// The part of a task host's profile a case checks.
#[derive(Deserialize)]
struct Worker {
    /// The task's context the daemon handed the host, which it opens a new session with.
    #[serde(default)]
    handoff_context: Option<String>,
}

#[derive(Default, Deserialize)]
struct Native {
    #[serde(default)]
    session_id: Option<String>,
    #[serde(default)]
    cwd: PathBuf,
    #[serde(default)]
    env: std::collections::BTreeMap<String, String>,
}

impl Native {
    /// Keeps the session's history where the native Claude does: under the profile its environment
    /// names, in the folder named after its working directory, so a host that replaces this one
    /// finds the session to resume: a record of what the user said, which is what makes Claude keep a session.
    fn keep_history(&self) -> std::io::Result<()> {
        let Some(session) = &self.session_id else { return Ok(()) };
        let profile = ["CLAUDE_CONFIG_DIR", "CLAUDE_HOME"].iter().find_map(|key| self.env.get(*key).filter(|value| !value.trim().is_empty()).map(PathBuf::from))
            .or_else(|| self.env.get("HOME").map(|home| Path::new(home).join(".claude")));
        let Some(profile) = profile else { return Ok(()) };
        let cwd = std::fs::canonicalize(&self.cwd).unwrap_or_else(|_| self.cwd.clone());
        let project: String = cwd.to_string_lossy().chars().map(|character| if character.is_ascii_alphanumeric() { character } else { '-' }).collect();
        let folder = profile.join("projects").join(project);
        std::fs::create_dir_all(&folder)?;
        use std::io::Write as _;
        let mut file = std::fs::OpenOptions::new().create(true).append(true).open(folder.join(format!("{session}.jsonl")))?;
        writeln!(file, "{}", serde_json::json!({"type": "user", "sessionId": session, "cwd": cwd, "message": {"role": "user", "content": "the scripted session"}}))
    }
}

#[derive(Deserialize)]
struct Manifest {
    host_release: String,
    host_sha256: String,
    executable_sha256: String,
    sdk_version: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum PeerError {
    /// The daemon sent a frame the transcript did not expect next.
    Mismatch { expected: Option<Value>, received: Value },
    Protocol(String),
    /// The daemon closed its end of the connection, as it does with a host it replaces.
    Closed,
}

fn wire(error: alondra_agent_protocol::Error) -> PeerError {
    match error {
        alondra_agent_protocol::Error::Io(_) => PeerError::Closed,
        other => PeerError::Protocol(other.to_string()),
    }
}

impl std::fmt::Display for PeerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Mismatch { expected, received } => write!(f, "expected {expected:?}, the daemon sent {received}"),
            Self::Protocol(why) => write!(f, "protocol: {why}"),
            Self::Closed => f.write_str("the daemon closed the connection"),
        }
    }
}

/// What a peer saw and answered, shared with the runner.
#[derive(Default)]
pub struct Seen {
    /// The commands the daemon sent, as JSON.
    pub commands: Vec<Value>,
    pub acknowledged: Vec<u64>,
    /// The first thing that went wrong, if anything did.
    pub failure: Option<PeerError>,
    /// What each host started so far still has to play of its transcript, by the order it started in.
    pub remaining: Vec<usize>,
    /// The events each host sent that the daemon has not acknowledged yet.
    pub unacknowledged: Vec<u64>,
    /// The step each host waits for, at the point of its transcript where that step acts first.
    pub waiting: Vec<Option<String>>,
    /// The hosts whose awaited step already ran: they wait for the daemon again.
    pub released: Vec<bool>,
    /// How many waits for a step each host has gone past: a host that went past one while a step
    /// ran and waits again waits for a later step.
    pub passed: Vec<u64>,
    /// The native session each host was started on, and the process group the daemon supervises
    /// as that host.
    pub hosts: Vec<(Option<String>, i32)>,
    /// The task's context the daemon handed each host in its bootstrap, by the order it started in.
    pub handoffs: Vec<Option<String>>,
}

impl Seen {
    /// The hosts whose process still runs.
    pub fn running(&self) -> usize {
        self.hosts.iter().filter(|(_, group)| unsafe { libc::killpg(*group, 0) } == 0).count()
    }

    /// The native sessions the hosts were started on, a host started on none counting as its own.
    pub fn sessions(&self) -> usize {
        let named: std::collections::BTreeSet<&str> = self.hosts.iter().filter_map(|(session, _)| session.as_deref()).collect();
        named.len() + self.hosts.iter().filter(|(session, _)| session.is_none()).count()
    }
}

impl Seen {
    pub fn unplayed(&self) -> usize {
        self.remaining.iter().sum()
    }

    /// Every host of `hosts` started, played its transcript to its end, and had what it said
    /// committed by the daemon.
    pub fn played(&self, hosts: usize) -> bool {
        self.remaining.len() == hosts && self.unplayed() == 0 && self.unacknowledged.iter().all(|left| *left == 0)
    }

    /// Some host started so far waits for something only a later step of the scenario makes the
    /// daemon do, every other one played its transcript to its end, and the daemon committed what
    /// each said.
    pub fn waiting_for_a_step(&self) -> bool {
        self.waiting.iter().any(Option::is_some)
            && self.waiting.iter().zip(&self.remaining).all(|(waiting, left)| waiting.is_some() || *left == 0)
            && self.unacknowledged.iter().all(|left| *left == 0)
    }

    /// The hosts that wait for the step `name` now, each with how many waits it has gone past.
    pub fn waiting_for(&self, name: &str) -> Vec<(usize, u64)> {
        self.waiting.iter().enumerate().filter(|(_, waiting)| waiting.as_deref() == Some(name)).map(|(host, _)| (host, self.passed[host])).collect()
    }

    /// The step `name` ran: the hosts that waited for it before it ran, and still wait at the same
    /// point, wait for the daemon again.
    pub fn step_ran(&mut self, name: &str, waited: &[(usize, u64)]) {
        for &(host, passed) in waited {
            if self.passed[host] == passed && self.waiting[host].as_deref() == Some(name) {
                self.waiting[host] = None;
                self.released[host] = true;
            }
        }
    }
}

/// Each exchange of frames between the peers and the daemon: the runner waits on it for the peers
/// to reach the state it needs, without polling.
#[derive(Clone, Default)]
pub struct Activity(Arc<(Mutex<u64>, std::sync::Condvar)>);

impl Activity {
    pub fn count(&self) -> u64 {
        *self.0.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub fn tick(&self) {
        *self.0.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner) += 1;
        self.0.1.notify_all();
    }

    /// Blocks until `reached` holds, looking again after each exchange. `false` when `watchdog`
    /// passes first: the peers stopped short of it, which a run reports instead of hanging.
    pub fn wait_until(&self, reached: impl Fn() -> bool, watchdog: std::time::Duration) -> bool {
        let (lock, exchanged) = &*self.0;
        let mut count = lock.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        loop {
            if reached() {
                return true;
            }
            let (next, waited) = exchanged.wait_timeout(count, watchdog).unwrap_or_else(std::sync::PoisonError::into_inner);
            if waited.timed_out() {
                return reached();
            }
            count = next;
        }
    }

    /// Blocks until one moment at which `reached` holds and no thread of the daemon works
    /// (`clock::until_idle`). The two are looked at one after the other, so an exchange in between
    /// starts both again: a host the daemon started after the first look, whose answer the daemon's
    /// thread has not woken up to read, leaves every thread at rest with its events still to commit.
    pub fn until_calm(&self, reached: impl Fn() -> bool, watchdog: std::time::Duration, patience: std::time::Duration) -> Calm {
        loop {
            let exchanges = self.count();
            if !reached() {
                if !self.wait_until(&reached, watchdog) {
                    return Calm::HostsStalled;
                }
                continue;
            }
            if !alondra_core::clock::until_idle(patience, || true) {
                return Calm::StillWorking;
            }
            if self.count() == exchanges {
                return Calm::Reached;
            }
        }
    }
}

/// How a wait for the hosts and the daemon's threads to be calm at once ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Calm {
    Reached,
    /// The hosts stopped short of what was awaited.
    HostsStalled,
    /// Threads of the daemon never came to rest.
    StillWorking,
}

enum Step {
    Expect(Value),
    Emit(Value),
    Exit,
    WaitForStep(String),
}

fn steps(transcript: &Transcript) -> VecDeque<Step> {
    transcript
        .lines
        .iter()
        .filter_map(|line| match line {
            Line::ExpectOutbound { frame } => Some(Step::Expect(frame.clone())),
            Line::EmitInbound { frame } => Some(Step::Emit(frame.clone())),
            Line::RuntimeExit { .. } => Some(Step::Exit),
            Line::WaitForStep { step } => Some(Step::WaitForStep(step.clone())),
            Line::TranscriptStart(_) => None,
        })
        .collect()
}

/// Whether the frame the daemon sent is the one the transcript expected. The prompt of an offer is
/// the mission the daemon wrote around the task, so the transcript names the part of it that
/// matters and the offer has to contain it.
pub fn is_expected(ids: &mut FrameComparator, expected: &Value, received: &Value) -> bool {
    let prompt = |frame: &Value| frame.pointer("/body/action/prompt").and_then(Value::as_str).map(str::to_owned);
    let (mut expected, mut received) = (expected.clone(), received.clone());
    if let (Some(wanted), Some(sent)) = (prompt(&expected), prompt(&received)) {
        if !sent.contains(&wanted) {
            return false;
        }
        for frame in [&mut expected, &mut received] {
            if let Some(action) = frame.pointer_mut("/body/action").and_then(Value::as_object_mut) {
                action.remove("prompt");
            }
        }
    }
    ids.matches(&expected, &received)
}

struct Session {
    /// The last cursor the daemon acknowledged, and the cursor the host ends after: it ends once
    /// the daemon has committed what the host said before it.
    acknowledged: u64,
    ends_after: Option<u64>,
    app_server: bool,
    capabilities: Vec<String>,
    host: usize,
    activity: Activity,
    /// The process group of the process the daemon supervises as the host.
    group: i32,
    bootstrap: Bootstrap,
    secret: [u8; 32],
    cursor: u64,
    /// How many times an owner attached to the host.
    attaches: u32,
    last: Option<Command>,
    /// The ids the daemon assigned to the recorded ones, shared by every host of the scenario.
    ids: Arc<Mutex<FrameComparator>>,
    /// The daemon's clock, which counts each frame written to a Claude host as work until the host
    /// says it handled it.
    clock: alondra_core::clock::Clock,
}

impl Session {
    /// The host's process, or only its app-server, ends. Whether the connection goes on.
    fn end(&mut self) -> bool {
        self.activity.tick();
        if self.app_server {
            // Only the app-server dies: its host lives on, and cannot say so.
            let _ = Process::new("/usr/bin/pkill").args(["-KILL", "-P", &self.group.to_string()]).status();
            true
        } else {
            unsafe { libc::killpg(self.group, libc::SIGKILL) };
            self.clock.host_gone(&self.bootstrap.host_instance_id);
            false
        }
    }

    /// The frame of the transcript with what the host knows filled in: its fence and execution, the
    /// command a receipt answers and the next cursor of an event.
    fn fill(&mut self, frame: &Value) -> Result<Frame, PeerError> {
        let protocol = |why: String| PeerError::Protocol(why);
        let mut frame = frame.clone();
        let body = frame.get_mut("body").and_then(Value::as_object_mut).ok_or_else(|| protocol("an inbound frame has no body".into()))?;
        body.insert("fence".into(), serde_json::to_value(&self.bootstrap.fence).map_err(|e| protocol(e.to_string()))?);
        body.insert("execution".into(), serde_json::to_value(&self.bootstrap.execution).map_err(|e| protocol(e.to_string()))?);
        match body.get("type").and_then(Value::as_str) {
            Some("receipt") => {
                let command = self.last.as_ref().ok_or_else(|| protocol("a receipt before any command".into()))?;
                body.insert("command_id".into(), Value::String(command.command_id.to_string()));
                body.insert("command_sha256".into(), Value::String(command_digest(command).map_err(|e| protocol(e.to_string()))?));
            }
            Some("event") => {
                self.cursor += 1;
                body.insert("cursor".into(), self.cursor.into());
                // The result of a control answers the command the daemon sent last.
                if let (Some(payload), Some(command)) = (body.get_mut("observation").and_then(|observation| observation.pointer_mut("/payload"))
                    .filter(|payload| payload.get("control").is_some()).and_then(Value::as_object_mut), self.last.as_ref())
                {
                    payload.insert("command_id".into(), Value::String(command.command_id.to_string()));
                }
                if let Some(observation) = body.get_mut("observation") {
                    self.ids.lock().unwrap_or_else(std::sync::PoisonError::into_inner).assign(observation);
                    if let Some(session) = self.bootstrap.native.session_id.clone().map(Value::String) {
                        name_assigned(observation, "«session»", &session);
                    }
                }
            }
            _ => {}
        }
        serde_json::from_value(frame).map_err(|e| protocol(format!("an inbound frame of the transcript is not a frame: {e}")))
    }
}

/// The Claude session a host runs never travels in a frame the daemon sends, so a transcript names
/// it `«session»` and the session of the host's bootstrap takes its place.
fn name_assigned(value: &mut Value, name: &str, id: &Value) {
    match value {
        Value::String(text) if text == name => *value = id.clone(),
        Value::Object(map) => map.values_mut().for_each(|inner| name_assigned(inner, name, id)),
        Value::Array(items) => items.iter_mut().for_each(|inner| name_assigned(inner, name, id)),
        _ => {}
    }
}

fn handshake(
    reader: &mut FramedReader<UnixStream>,
    writer: &mut FramedWriter<UnixStream>,
    session: &Session,
) -> Result<(), PeerError> {
    let protocol = |why: String| PeerError::Protocol(why);
    let b = &session.bootstrap;
    writer
        .write(&Frame::new(Body::Hello(Hello {
            protocol_versions: vec![PROTOCOL_VERSION],
            capabilities: session.capabilities.clone(),
            fence: b.fence.clone(),
            host_release: b.manifest.host_release.clone(),
            host_sha256: b.manifest.host_sha256.clone(),
            sdk_version: b.manifest.sdk_version.clone(),
        })))
        .map_err(wire)?;
    writer
        .write(&Frame::new(Body::Challenge(Challenge {
            fence: b.fence.clone(),
            execution: b.execution.clone(),
            host_instance_id: b.host_instance_id.clone(),
            nonce: "a".repeat(64),
            executable_sha256: b.manifest.executable_sha256.clone(),
        })))
        .map_err(wire)?;
    let attach: Attach = match reader.read().map_err(wire)?.map(|frame| frame.body) {
        Some(Body::Attach(attach)) => attach,
        other => return Err(protocol(format!("expected the daemon's attach, found {other:?}"))),
    };
    verify_owner_proof(&session.secret, &attach).map_err(|e| protocol(format!("the daemon's proof: {e}")))?;
    let proof = host_proof(&session.secret, &attach).map_err(|e| protocol(e.to_string()))?;
    writer
        .write(&Frame::new(Body::Attached(Attached {
            fence: attach.fence,
            execution: attach.execution,
            host_instance_id: attach.host_instance_id,
            owner_generation: attach.owner_generation,
            proof,
        })))
        .map_err(wire)
}

pub fn decode_secret(hex: &str) -> Option<[u8; 32]> {
    if hex.len() != 64 {
        return None;
    }
    let mut secret = [0u8; 32];
    for (index, byte) in secret.iter_mut().enumerate() {
        *byte = u8::from_str_radix(hex.get(index * 2..index * 2 + 2)?, 16).ok()?;
    }
    Some(secret)
}

/// Sends the frames the transcript has next, until it expects something from the daemon again.
/// `false` when the host ends: the connection closes.
fn emit(queue: &mut VecDeque<Step>, session: &mut Session, writer: &mut FramedWriter<UnixStream>) -> Result<bool, PeerError> {
    while let Some(Step::Emit(_) | Step::Exit) = queue.front() {
        match queue.pop_front() {
            Some(Step::Emit(frame)) => {
                let frame = session.fill(&frame)?;
                writer.write(&frame).map_err(wire)?;
                session.activity.tick();
            }
            _ if session.acknowledged < session.cursor => {
                session.ends_after = Some(session.cursor);
                return Ok(true);
            }
            _ => return Ok(session.end()),
        }
    }
    Ok(true)
}

fn note(seen: &Mutex<Seen>, session: &Session, queue: &VecDeque<Step>) {
    let mut seen = seen.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    seen.remaining[session.host] = queue.iter().filter(|step| !matches!(step, Step::WaitForStep(_))).count();
    seen.waiting[session.host] = match queue.front() {
        Some(Step::WaitForStep(step)) if !seen.released[session.host] => Some(step.clone()),
        _ => None,
    };
    seen.unacknowledged[session.host] = session.cursor.saturating_sub(session.acknowledged);
    drop(seen);
    session.activity.tick();
}

fn serve(stream: UnixStream, queue: &mut VecDeque<Step>, session: &mut Session, seen: &Mutex<Seen>) -> Result<(), PeerError> {
    let protocol = |why: String| PeerError::Protocol(why);
    let mut writer = FramedWriter::new(stream.try_clone().map_err(|e| protocol(e.to_string()))?);
    let mut reader = FramedReader::new(stream);
    handshake(&mut reader, &mut writer, session)?;
    session.clock.frame_handled(&session.bootstrap.host_instance_id);
    session.attaches += 1;
    if session.attaches > 1 {
        // A daemon that restarted attached to the host again: an adopted host says what it has to
        // say on attach, whatever step it waited for.
        let mut passed = 0;
        while matches!(queue.front(), Some(Step::WaitForStep(_))) {
            queue.pop_front();
            passed += 1;
        }
        let mut held = seen.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        held.released[session.host] = false;
        held.passed[session.host] += passed;
    }
    let mut reading = Reading { clock: session.clock, host: session.bootstrap.host_instance_id.clone(), to_the_end: false };
    let alive = emit(queue, session, &mut writer)?;
    note(seen, session, queue);
    if !alive {
        return Ok(());
    }
    while let Some((frame, _)) = reader.read_with_digest().map_err(wire)? {
        let _handled = Handled { clock: session.clock, host: session.bootstrap.host_instance_id.clone() };
        session.activity.tick();
        match frame.body {
            Body::Acknowledge(acknowledge) => {
                seen.lock().unwrap_or_else(std::sync::PoisonError::into_inner).acknowledged.push(acknowledge.cursor);
                session.acknowledged = session.acknowledged.max(acknowledge.cursor);
                note(seen, session, queue);
                if session.ends_after.is_some_and(|cursor| session.acknowledged >= cursor) {
                    session.ends_after = None;
                    if !session.end() {
                        return Ok(());
                    }
                }
            }
            Body::Command(command) => {
                let received = serde_json::to_value(Frame::new(Body::Command(command.clone()))).map_err(|e| protocol(e.to_string()))?;
                seen.lock().unwrap_or_else(std::sync::PoisonError::into_inner).commands.push(received.clone());
                while matches!(queue.front(), Some(Step::WaitForStep(_))) {
                    queue.pop_front();
                    let mut held = seen.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    held.released[session.host] = false;
                    held.passed[session.host] += 1;
                }
                let expected = match queue.front() {
                    Some(Step::Expect(expected)) => Some(expected.clone()),
                    _ => None,
                };
                let matched = expected.as_ref().is_some_and(|expected| is_expected(&mut session.ids.lock().unwrap_or_else(std::sync::PoisonError::into_inner), expected, &received));
                if !matched {
                    let mismatch = PeerError::Mismatch { expected, received };
                    seen.lock().unwrap_or_else(std::sync::PoisonError::into_inner).failure.get_or_insert(mismatch.clone());
                    return Err(mismatch);
                }
                queue.pop_front();
                session.last = Some(command);
                let alive = emit(queue, session, &mut writer)?;
                note(seen, session, queue);
                if !alive {
                    return Ok(());
                }
            }
            _ => {}
        }
    }
    reading.to_the_end = true;
    Ok(())
}

/// A frame the daemon wrote to the host, read: handled once what it says is done.
struct Handled {
    clock: alondra_core::clock::Clock,
    host: String,
}

impl Drop for Handled {
    fn drop(&mut self) {
        self.clock.frame_handled(&self.host);
    }
}

/// One connection the host serves: when it stops reading before the daemon closed it, what the
/// daemon wrote after is never handled.
struct Reading {
    clock: alondra_core::clock::Clock,
    host: String,
    to_the_end: bool,
}

impl Drop for Reading {
    fn drop(&mut self) {
        if !self.to_the_end {
            self.clock.frames_dropped(&self.host);
        }
    }
}

/// Starts a stand-in for the provider's host wherever the daemon would start one: a host that
/// speaks the protocol on the host's socket as the transcript says, in a thread of this process.
/// Each host the daemon starts plays the next transcript: a host that ended and the one that
/// replaces it are two.
pub struct PeerLauncher {
    /// Where each host's agent says it started Alondra's tools, in order, for a provider whose
    /// nodes tell it: none for one that never starts them.
    notices: Mutex<VecDeque<Option<std::net::SocketAddr>>>,
    app_server: bool,
    capabilities: &'static [&'static str],
    transcripts: Mutex<VecDeque<Transcript>>,
    ids: Arc<Mutex<FrameComparator>>,
    pub seen: Arc<Mutex<Seen>>,
    pub activity: Activity,
    pub hosts: Hosts,
    /// How long, in real time, the provider's command line takes to answer nothing.
    pub probe_takes: std::time::Duration,
}

/// The processes of every host a peer started, to end when the run that started them ends.
#[derive(Clone, Default)]
pub struct Hosts(Arc<Mutex<Vec<alondra_process_group::Member>>>);

impl Hosts {
    pub fn members(&self) -> Vec<alondra_process_group::Member> {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }

    /// Writes down the processes of `child`'s group, or ends the group when they cannot be read:
    /// a process the run cannot name is one it could not end.
    pub(crate) fn started(&self, child: &mut std::process::Child) -> std::io::Result<()> {
        let group = child.id() as i32;
        match alondra_process_group::members(group) {
            Ok(members) => {
                self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).extend(members);
                Ok(())
            }
            Err(error) => {
                unsafe { libc::killpg(group, libc::SIGKILL) };
                let _ = child.wait();
                Err(error)
            }
        }
    }

    /// Ends every process the hosts started that still runs; a PID another process took by now
    /// is left alone.
    pub fn end(&self) -> std::io::Result<()> {
        alondra_process_group::end_tree(&self.members(), std::time::Duration::from_secs(5))
    }
}

impl PeerLauncher {
    pub fn new(transcript: Transcript) -> Self {
        Self::sequence(vec![transcript])
    }

    pub fn sequence(transcripts: Vec<Transcript>) -> Self {
        Self::declaring(CAPABILITIES, transcripts)
    }

    /// Each host's process has one direct child, standing where the Codex app-server stands: the
    /// daemon takes the host for lost when that child is gone.
    pub fn with_app_server(mut self) -> Self {
        self.app_server = true;
        self
    }

    /// The agent of each host starts Alondra's MCP server, which tells the daemon at the address given.
    pub fn telling(mut self, notices: Vec<Option<std::net::SocketAddr>>) -> Self {
        self.notices = Mutex::new(notices.into());
        self
    }

    /// A peer whose hosts announce `capabilities` in their hello: what the provider's real host announces.
    pub fn declaring(capabilities: &'static [&'static str], transcripts: Vec<Transcript>) -> Self {
        Self { notices: Mutex::default(), app_server: false, capabilities, transcripts: Mutex::new(transcripts.into()), ids: Arc::default(), seen: Arc::default(), activity: Activity::default(), hosts: Hosts::default(), probe_takes: std::time::Duration::ZERO }
    }
}

/// A host a restarted daemon adopted is no child of the daemon that stops it: whatever the
/// scenario left running ends with the scenario.
impl Drop for PeerLauncher {
    fn drop(&mut self) {
        let seen = self.seen.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        for (_, group) in &seen.hosts {
            // Only a leader still running as this process's child is the host it started.
            if unsafe { libc::waitpid(*group, std::ptr::null_mut(), libc::WNOHANG) } == 0 {
                unsafe { libc::killpg(*group, libc::SIGKILL) };
                unsafe { libc::waitpid(*group, std::ptr::null_mut(), 0) };
            }
        }
    }
}

impl HostLauncher for PeerLauncher {
    /// The provider's command line is a file that only stands where it would be: it runs nothing and
    /// answers no probe, as a file that cannot be executed fails to.
    fn run(&self, run: alondra_agent_runtime::owned_host::ProbeRun) -> std::io::Result<alondra_agent_runtime::owned_host::ProbeOutput> {
        std::thread::sleep(self.probe_takes);
        Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, format!("{} cannot be executed", run.command.get_program().to_string_lossy())))
    }

    fn spawn(&self, mut spawn: HostSpawn<'_>) -> std::io::Result<Child> {
        let invalid = |why: &str| std::io::Error::new(std::io::ErrorKind::InvalidData, why.to_owned());
        let mut text = String::new();
        spawn.stdin.read_to_string(&mut text)?;
        let bootstrap: Bootstrap = serde_json::from_str(&text).map_err(|e| invalid(&e.to_string()))?;
        let secret = decode_secret(&bootstrap.control_secret).ok_or_else(|| invalid("the control secret is not 32 bytes of hex"))?;
        bootstrap.native.keep_history()?;
        let transcript = self
            .transcripts
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .pop_front()
            .ok_or_else(|| invalid("the daemon started a host the scenario has no transcript for"))?;
        let listener = UnixListener::bind(&bootstrap.socket_path)?;
        std::fs::set_permissions(&bootstrap.socket_path, std::fs::Permissions::from_mode(0o600))?;
        // The process the daemon supervises: it does nothing but exist until it is stopped, holding
        // the host's lock as the real host does, so a daemon that restarts finds it live.
        let mut process = if self.app_server {
            let mut shell = Process::new("/bin/sh");
            shell.args(["-c", "/bin/sleep 86400 & echo started; wait"]);
            shell
        } else {
            let mut sleep = Process::new("/bin/sleep");
            sleep.arg("86400");
            sleep
        };
        let mut child = process.stdin(Stdio::from(spawn.stdin)).stdout(Stdio::piped()).stderr(Stdio::piped()).process_group(0).spawn()?;
        if self.app_server {
            // The host is not up until its app-server is: the daemon looks for that child at once.
            let mut stdout = std::io::BufReader::new(child.stdout.take().ok_or_else(|| invalid("the host has no output"))?);
            std::io::BufRead::read_line(&mut stdout, &mut String::new())?;
            child.stdout = Some(stdout.into_inner());
        }
        self.hosts.started(&mut child)?;
        let seen = self.seen.clone();
        let mut queue = steps(&transcript);
        let capabilities = self.capabilities.iter().map(|c| (*c).to_owned()).chain(transcript.header.reports_state.then(|| "host_state".to_owned())).collect();
        let host = {
            let mut seen = seen.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            seen.remaining.push(queue.iter().filter(|step| !matches!(step, Step::WaitForStep(_))).count());
            seen.unacknowledged.push(0);
            seen.waiting.push(match queue.front() {
                Some(Step::WaitForStep(step)) => Some(step.clone()),
                _ => None,
            });
            seen.released.push(false);
            seen.passed.push(0);
            seen.hosts.push((bootstrap.native.session_id.clone(), child.id() as i32));
            seen.handoffs.push(bootstrap.worker.as_ref().and_then(|worker| worker.handoff_context.clone()));
            seen.remaining.len() - 1
        };
        self.activity.tick();
        let notice = self.notices.lock().unwrap_or_else(std::sync::PoisonError::into_inner).pop_front().flatten()
            .and_then(|daemon| Some((daemon, bootstrap.native.env.get("ALONDRA_DOMAIN_CAPABILITY")?.clone())));
        let mut session = Session { acknowledged: bootstrap.journal_base, ends_after: None, app_server: self.app_server, capabilities, host, activity: self.activity.clone(), group: child.id() as i32, cursor: bootstrap.journal_base, attaches: 0, bootstrap, secret, last: None, ids: self.ids.clone(), clock: alondra_core::clock::Clock::current() };
        std::thread::spawn(move || {
            if let Some((daemon, capability)) = notice && let Err(why) = crate::http::tell_tools_started(daemon, &capability) {
                seen.lock().unwrap_or_else(std::sync::PoisonError::into_inner).failure.get_or_insert(PeerError::Protocol(format!("the notice of Alondra's tools: {why}")));
            }
            for stream in listener.incoming().flatten() {
                let served = serve(stream, &mut queue, &mut session, &seen);
                let mut seen = seen.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                seen.unacknowledged[session.host] = 0;
                let failed = match served {
                    Err(PeerError::Closed) | Ok(()) => false,
                    Err(error) => {
                        seen.failure.get_or_insert(error);
                        true
                    }
                };
                drop(seen);
                session.activity.tick();
                if failed {
                    break;
                }
            }
        });
        Ok(child)
    }
}

/// What Claude's host announces in its hello (`HOST_CAPABILITIES` of `agent-host/frame.ts`): what a
/// task's owner requires of it, and every action it carries. `host_state` only when the transcript
/// says its host reports its state: one recorded before hosts did never answers a `report`.
const CLAUDE_HOST: &[&str] = &[
    "streaming_input", "exact_decisions", "owner_attach", "commit_ack", "interrupt", "force_stop", "set_model",
    "set_permission_mode", "mcp_status", "mcp_reconnect", "mcp_sign_in", "mcp_clear_auth",
];

/// The transcripts `names` of the case, each of the host of `provider`.
pub fn transcripts(case: &Path, names: &[String], provider: &str) -> Result<Vec<Transcript>, ScenarioError> {
    let mut transcripts = Vec::new();
    for name in names {
        let path = case.join("transcripts").join(name);
        let text = std::fs::read_to_string(&path).map_err(|error| ScenarioError::Invalid(format!("{}: {error}", path.display())))?;
        let transcript = Transcript::parse(&text).map_err(|error| ScenarioError::Invalid(format!("{}: {error}", path.display())))?;
        if transcript.header.provider != provider {
            return Err(ScenarioError::Invalid(format!(
                "{}: a transcript of a {provider} node names provider `{provider}`, not `{}`",
                path.display(),
                transcript.header.provider
            )));
        }
        transcripts.push(transcript);
    }
    Ok(transcripts)
}

/// The hosts of a Claude node: one transcript per host the daemon starts.
pub fn launcher(case: &Path, names: &[String]) -> Result<PeerLauncher, ScenarioError> {
    Ok(PeerLauncher::declaring(CLAUDE_HOST, transcripts(case, names, "claude")?))
}

