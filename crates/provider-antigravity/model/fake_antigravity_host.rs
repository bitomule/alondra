// implements: fake-hosts/contract
// implements: antigravity
//! A model of the Antigravity host: the persistent host with its ACP session (`agent-host/
//! antigravity-session.ts`) and the fake agy of the host's own tests (`agent-host/fake-agy-acp.mjs`)
//! behind it, played in the test's own process. It speaks the daemon's wire with the real codec and
//! proofs (`host_transport`, shared with the Claude and Codex models) and journals what the
//! Antigravity host journals: the session's own `alondra/*` events, agy's `session/update`
//! notifications raw, and how agy exited. The host announces no `host_state`, as the real one.
//!
//! What agy was asked is kept for the test instead of a transcript: the session each host opened
//! (its instructions, MCP servers, model and thinking level), each start of agy, the prompts and
//! cancels agy got, and every byte the daemon sent each host. The session a host opens is kept beside
//! its state folder (`native-sessions/<conversation>`) as the real host keeps it, so a later host of
//! the same node resumes it.
//!
//! A turn is answered as the fake agy answers one by default, or held until it is cancelled
//! (`set_turns`). A test kills a host (`kill_process`) as SIGKILL kills it.
//!
//! Gaps it leaves: no decisions (agy asks none here), no Cloud project accounts, agy never dies by
//! itself, and a host whose session ended ends only once the daemon read that, never on the
//! deadline the real host keeps when its owner does not read.

use alondra_agent_protocol as protocol;
use alondra_engine_doubles::agent_host::{Serve, Served, Stop};
use host_transport::{Bootstrap, Doubled, HostState, Identity, Wire, lock};
use protocol::{Action, Command};
use serde_json::{Map, Value, json};
use sha2::Digest as _;
use std::collections::{BTreeSet, VecDeque};
use std::io;
use std::os::unix::fs::{DirBuilderExt as _, MetadataExt as _, OpenOptionsExt as _};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

#[path = "../../provider-host/model/host_transport.rs"]
mod host_transport;

/// What the Antigravity host announces in its hello (`ANTIGRAVITY_CAPABILITIES`).
pub const CAPABILITIES: &[&str] = &["streaming_input", "exact_decisions", "owner_attach", "commit_ack", "interrupt", "force_stop", "set_model", "set_permission_mode"];
/// The version of the host protocol the Antigravity host speaks, which its bootstrap names.
const VERSION: &str = "antigravity-acp-1";
const AGY_VERSION: &str = "1.5.14";
const MAX_QUEUED: usize = 64;
const MAX_PROMPT: usize = 900_000;
const MAX_KEY_FILE: u64 = 4096;
const MAX_KEY: usize = 512;
const REQUIRED_ROLE_ENVIRONMENT: &[&str] = &["ALONDRA_HOME", "ALONDRA_DOMAIN_CAPABILITY", "ALONDRA_DOMAIN_PROTOCOL", "ALONDRA_SESSION_ID", "ALONDRA_PROVIDER"];
/// The models the fake agy offers, each with the thinking levels it offers.
const MODELS: &[(&str, &[&str])] = &[
    ("gemini-4-carbon", &["low", "medium", "high"]),
    ("gemini-4-neon", &["low", "medium", "high", "xhigh"]),
    ("fixture-model-extra", &["low", "medium", "extra"]),
];
/// The session the fake agy opens when none is resumed.
pub const ACP_SESSION: &str = "fixture-acp-session-1";
/// What agy answers a turn with when its turns are answered.
pub const ANSWER: &str = "Hello from Antigravity";
/// What agy says before it holds a turn open.
pub const WORKING: &str = "Working on it";

pub type Host = host_transport::Host<Session>;
type State = HostState<Session>;

/// How agy answers each prompt.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Turns {
    /// The answer, and the end of the turn.
    #[default]
    Answered,
    /// A message, then the turn runs until it is cancelled.
    Held,
    /// Google refuses the account's key unless it is this one, and agy ends the turn without usage.
    KeyRefusedUnless(&'static str),
    /// The quota of the session's model runs out, and agy ends the turn without usage.
    QuotaSpent { resets_at: i64 },
}

/// The model itself, shared by whatever starts its hosts and the test that reads them.
#[derive(Clone)]
pub struct AntigravityModel(Arc<Shared>);

struct Shared {
    hosts: Mutex<Vec<Arc<Host>>>,
    turns: Mutex<Turns>,
    answer: Mutex<Option<Vec<String>>>,
    forgets_sessions: AtomicBool,
    lacks_system_prompt: AtomicBool,
    activity: AtomicU64,
    starting: Arc<AtomicU64>,
    trouble: Mutex<Option<String>>,
    clock: alondra_core::clock::Clock,
    runtime: Option<tokio::runtime::Handle>,
    closed: AtomicBool,
}

impl Default for AntigravityModel {
    fn default() -> Self {
        Self(Arc::new(Shared {
            hosts: Mutex::default(),
            turns: Mutex::default(),
            answer: Mutex::default(),
            forgets_sessions: AtomicBool::new(false),
            lacks_system_prompt: AtomicBool::new(false),
            activity: AtomicU64::new(0),
            starting: Arc::new(AtomicU64::new(0)),
            trouble: Mutex::default(),
            clock: alondra_core::clock::Clock::current(),
            runtime: tokio::runtime::Handle::try_current().ok(),
            closed: AtomicBool::new(false),
        }))
    }
}

/// Whether a host launched with `bootstrap` is an Antigravity host.
pub fn plays(bootstrap: &[u8]) -> bool {
    serde_json::from_slice::<Value>(bootstrap).is_ok_and(|bootstrap| bootstrap["manifest"]["sdk_version"] == VERSION)
}

impl AntigravityModel {
    pub fn activity(&self) -> u64 {
        self.0.activity.load(Ordering::SeqCst)
    }

    /// What went wrong, or what a host was asked that the model does not play.
    pub fn trouble(&self) -> Option<String> {
        lock(&self.0.trouble).clone()
    }

    /// How agy answers the prompts it gets from now on.
    pub fn set_turns(&self, turns: Turns) {
        *lock(&self.0.turns) = turns;
    }

    /// The text of the answers from now on, one message chunk per part, instead of the fake agy's own.
    pub fn set_answer(&self, parts: &[&str]) {
        *lock(&self.0.answer) = Some(parts.iter().map(|part| (*part).to_owned()).collect());
    }

    /// agy refuses to resume any session from now on, as it does for one it no longer holds.
    pub fn forget_sessions(&self) {
        self.0.forgets_sessions.store(true, Ordering::SeqCst);
    }

    /// agy appends no system prompt from now on, so a new session gets its instructions in its first prompt.
    pub fn lack_system_prompt(&self) {
        self.0.lacks_system_prompt.store(true, Ordering::SeqCst);
    }

    /// Every host started for `task`, in the order they started.
    pub fn hosts_of(&self, task: &str) -> Vec<Arc<Host>> {
        lock(&self.0.hosts).iter().filter(|host| host.task == task).cloned().collect()
    }

    /// Each start of agy, in order: its command line, the account it runs on and how it signs in,
    /// its folder, and the digest of the key it got.
    pub fn starts(&self) -> Vec<Value> {
        self.each(|session| session.started.clone())
    }

    /// Each session a host opened, in order: new or resumed, its instructions, MCP servers, model,
    /// thinking level and mode.
    pub fn sessions(&self) -> Vec<Value> {
        self.each(|session| session.opened.clone())
    }

    /// Every prompt agy got, in order, as the host sent it.
    pub fn prompts(&self) -> Vec<String> {
        self.collect(|session| session.prompts.clone())
    }

    /// How many times agy was told to cancel the prompt it runs.
    pub fn cancels(&self) -> usize {
        self.collect(|session| vec![(); session.cancels]).len()
    }

    /// Why each host's session ended on its own, in the order the hosts started: none for one that
    /// runs or was closed.
    pub fn failures(&self) -> Vec<Option<String>> {
        lock(&self.0.hosts).iter().map(|host| lock(&host.state).play.failure.clone()).collect()
    }

    /// Each interrupt a host was asked for.
    pub fn interrupts(&self) -> usize {
        self.collect(|session| vec![(); session.interrupts]).len()
    }

    /// Everything the daemon sent the hosts: each one's bootstrap, then its commands, as bytes.
    pub fn received(&self) -> Vec<Vec<u8>> {
        self.collect(|session| session.received.clone())
    }

    /// Whether the daemon is attached to every host that runs and has acknowledged what each said.
    pub fn committed(&self) -> bool {
        self.0.starting.load(Ordering::SeqCst) == 0 && lock(&self.0.hosts).iter().all(|host| host.settled())
    }

    /// Whether the host whose process goes by `process_id` still runs.
    pub fn runs(&self, process_id: u32) -> bool {
        self.host(process_id).is_some_and(|host| host.alive())
    }

    /// The host whose process goes by `process_id` dies, with its agy.
    pub fn kill_process(&self, process_id: u32) {
        if let Some(host) = self.host(process_id) {
            host.end(false);
        }
    }

    /// The agy of the host whose process goes by `process_id` is killed, as SIGKILL kills it, and
    /// its host lives on: the session fails and the host says how agy ended.
    pub fn kill_native(&self, process_id: u32) {
        let Some(host) = self.host(process_id) else { return };
        let mut state = lock(&host.state);
        let HostState { wire, play } = &mut *state;
        let mut out = Out { model: self, host: &host, wire };
        play.killed(&mut out);
    }

    /// Ends every host and starts no other: once it returns, no host of the model writes anything.
    pub fn close(&self) {
        let hosts = {
            let hosts = lock(&self.0.hosts);
            self.0.closed.store(true, Ordering::SeqCst);
            hosts.clone()
        };
        for host in hosts {
            host.end(false);
        }
    }

    fn each(&self, field: impl Fn(&Session) -> Option<Value>) -> Vec<Value> {
        self.collect(|session| field(session).into_iter().collect())
    }

    fn collect<T>(&self, field: impl Fn(&Session) -> Vec<T>) -> Vec<T> {
        lock(&self.0.hosts).iter().flat_map(|host| field(&lock(&host.state).play)).collect()
    }

    fn host(&self, process_id: u32) -> Option<Arc<Host>> {
        lock(&self.0.hosts).iter().find(|host| host.process_id == process_id).cloned()
    }

    fn tick(&self) {
        self.0.activity.fetch_add(1, Ordering::SeqCst);
    }

    fn troubled(&self, why: String) {
        lock(&self.0.trouble).get_or_insert(why);
    }

    fn spawn(&self, work: impl FnOnce() + Send + 'static) {
        let (clock, runtime) = (self.0.clock, self.0.runtime.clone());
        std::thread::spawn(move || {
            let _entered = alondra_core::clock::enter(clock, runtime.as_ref());
            work();
        });
    }

    fn start(&self, served: &Served) -> io::Result<Arc<Host>> {
        let (bootstrap, secret) = Bootstrap::read(served.bootstrap())?;
        let task = bootstrap.task().ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "Antigravity runs Alondra nodes only"))?;
        let identity = Identity {
            account: bootstrap.fence.account_id.clone(),
            capability: bootstrap.native.env.get("ALONDRA_DOMAIN_CAPABILITY").cloned().unwrap_or_default(),
            session: bootstrap.native.session_id.clone(),
            resumes: bootstrap.resumes(),
            process_id: served.process_id(),
            task,
        };
        let session = Session { process: Some(served.clone()), received: vec![served.bootstrap().to_vec()], ..Session::default() };
        let host = Arc::new(Host::new(identity, (bootstrap, secret), CAPABILITIES, Box::new(Doubled(served.clone())), self.0.starting.clone(), session));
        {
            let mut hosts = lock(&self.0.hosts);
            if self.0.closed.load(Ordering::SeqCst) {
                drop(hosts);
                host.end(false);
                return Err(io::Error::new(io::ErrorKind::ConnectionRefused, "the model starts no more hosts"));
            }
            hosts.push(host.clone());
        }
        self.tick();
        Ok(host)
    }

    /// The host was asked to stop with a signal: its session closes, after interrupting the turn it
    /// runs when the signal was SIGINT, and the host ends its whole group.
    fn stopped(&self, served: &Served, stop: Stop) {
        if let Some(host) = self.host(served.process_id()) {
            let mut state = lock(&host.state);
            let HostState { wire, play } = &mut *state;
            let mut out = Out { model: self, host: &host, wire };
            if stop == Stop::AfterInterrupt {
                play.interrupt(&mut out);
            }
            play.close(&mut out);
        }
        served.end(Stop::Kill.status());
    }
}

impl host_transport::Model for AntigravityModel {
    type Play = Session;

    fn tick(&self) {
        AntigravityModel::tick(self);
    }

    fn troubled(&self, why: String) {
        AntigravityModel::troubled(self, why);
    }

    fn command(&self, host: &Host, state: &mut State, command: Command) {
        let HostState { wire, play } = state;
        let mut out = Out { model: self, host, wire };
        play.command(&mut out, &command);
    }
}

/// The model plays every doubled Antigravity host: the first connection to one starts its host from
/// the bootstrap it was launched with, and each connection is served on a thread of its own.
impl Serve for AntigravityModel {
    fn connect(&self, served: &Served, stream: UnixStream) {
        let host = match self.host(served.process_id()) {
            Some(host) => host,
            None => match self.start(served) {
                Ok(host) => {
                    host_transport::ends_with(served, &host);
                    host
                }
                Err(error) => {
                    self.troubled(format!("a doubled Antigravity host's bootstrap: {error}"));
                    return served.hold(stream);
                }
            },
        };
        if !host.hold(&stream) {
            return;
        }
        let model = self.clone();
        self.spawn(move || host_transport::serve(&model, &host, stream));
    }

    fn stop(&self, served: &Served, stop: Stop) {
        match stop {
            Stop::Kill => served.end(stop.status()),
            Stop::Request | Stop::AfterInterrupt => self.stopped(served, stop),
        }
    }
}

/// Where what a host's session says goes: its wire, under the host's lock.
struct Out<'a> {
    model: &'a AntigravityModel,
    host: &'a Host,
    wire: &'a mut Wire,
}

impl<'a> Out<'a> {
    fn bootstrap(&self) -> &'a Bootstrap {
        &self.host.bootstrap
    }

    fn observe(&mut self, observation: Value) {
        match self.wire.event(&self.host.bootstrap, observation) {
            Ok(()) => self.model.tick(),
            Err(why) => self.model.troubled(why),
        }
    }

    fn receipt(&mut self, command: &Command, outcome: Value) {
        match self.wire.receipt(&self.host.bootstrap, command, outcome) {
            Ok(()) => self.model.tick(),
            Err(why) => self.model.troubled(why),
        }
    }

    fn troubled(&self, why: String) {
        self.model.troubled(format!("the Antigravity host of {}: {why}", self.host.task));
    }

    fn forgets_sessions(&self) -> bool {
        self.model.0.forgets_sessions.load(Ordering::SeqCst)
    }

    fn lacks_system_prompt(&self) -> bool {
        self.model.0.lacks_system_prompt.load(Ordering::SeqCst)
    }

    fn answer(&self) -> Vec<String> {
        lock(&self.model.0.answer).clone().unwrap_or_else(|| vec![ANSWER.to_owned()])
    }

    fn turns(&self) -> Turns {
        *lock(&self.model.0.turns)
    }
}

/// Why the session could not open, as the real session says it.
enum Refusal {
    /// The account cannot run a session: nothing reaches agy (`AccountRefused`).
    Account(String),
    /// Anything else before the session opened (`OpeningRefused`).
    Opening(String),
}

struct Queued {
    id: String,
    prompt: String,
}

struct Turn {
    id: String,
    input: String,
}

fn rejected(code: &str, message: &str) -> Value {
    json!({"status": "rejected", "code": code, "message": message})
}

fn applied() -> Value {
    json!({"status": "accepted", "phase": "applied"})
}

fn text(value: &Value) -> Option<String> {
    value.as_str().filter(|text| !text.is_empty()).map(str::to_owned)
}

fn levels(model: &str) -> &'static [&'static str] {
    MODELS.iter().find(|(name, _)| *name == model).map_or(&[], |(_, levels)| levels)
}

/// The thinking levels that stand for `effort`, in the order they are tried.
fn effort_levels(effort: &str) -> Vec<&str> {
    match effort {
        "xhigh" => vec!["xhigh", "extra"],
        other => vec![other],
    }
}

/// The key an account keeps in `path`, by the daemon's rule: a private regular file of the user's
/// with no other link, its text without the white space around it.
fn read_key(path: &Path) -> Result<String, Refusal> {
    let refused = || Refusal::Opening("native_initialization_failed".into());
    if !path.is_absolute() {
        return Err(refused());
    }
    let meta = match std::fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Err(Refusal::Account("authentication_required".into())),
        Err(_) => return Err(refused()),
    };
    if !meta.is_file() || meta.nlink() != 1 || meta.mode() & 0o077 != 0 || meta.len() > MAX_KEY_FILE {
        return Err(refused());
    }
    let bytes = std::fs::read(path).map_err(|_| refused())?;
    let text = String::from_utf8(bytes).map_err(|_| refused())?;
    let key = text.trim();
    if key.is_empty() {
        return Err(Refusal::Account("authentication_required".into()));
    }
    if key.len() > MAX_KEY || key.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(refused());
    }
    Ok(key.to_owned())
}

/// The ACP session of one host and the agy behind it, with the persistent host's own state of it.
#[derive(Default)]
pub struct Session {
    /// The doubled host, which says whether the agy it started runs.
    process: Option<Served>,
    /// The session exists: the host made it for its first input.
    made: bool,
    /// The session opened in agy and takes prompts.
    opened: Option<Value>,
    /// Why the session could not open, until an input hears it.
    refused: Option<Refusal>,
    started: Option<Value>,
    native: Option<String>,
    model: String,
    level: String,
    mode: String,
    preamble: Option<String>,
    /// A new session that still owes the node its preamble is kept for a later host once the prompt
    /// carrying it is sent.
    unsaved: Option<(String, String)>,
    queue: VecDeque<Queued>,
    inputs: BTreeSet<String>,
    turn: Option<Turn>,
    sequence: u64,
    closing: bool,
    closed: bool,
    failure: Option<String>,
    /// How a signal ended agy, when one did.
    native_signal: Option<&'static str>,
    /// The session ended: the host takes no command any more.
    unavailable: bool,
    prompts: Vec<String>,
    cancels: usize,
    interrupts: usize,
    received: Vec<Vec<u8>>,
}

impl Session {
    fn settings(bootstrap: &Bootstrap) -> Map<String, Value> {
        bootstrap.worker.as_ref().and_then(|worker| worker.settings.get("antigravity")?.as_object().cloned()).unwrap_or_default()
    }

    fn command(&mut self, out: &mut Out, command: &Command) {
        self.received.push(serde_json::to_vec(command).unwrap_or_default());
        if self.unavailable {
            return out.receipt(command, rejected("host_reconciliation_required", "Prior native work and effects need positive reconciliation"));
        }
        if let Some(required) = command.action.capability()
            && !CAPABILITIES.contains(&required)
        {
            let name = serde_json::to_value(&command.action).ok().and_then(|action| action["type"].as_str().map(str::to_owned)).unwrap_or_default();
            return out.receipt(command, rejected("unsupported", &format!("This host does not support {name}")));
        }
        let bootstrap = out.bootstrap();
        match command.action.clone() {
            Action::Start { cwd, input_id, prompt } => {
                if self.made || cwd != bootstrap.native.cwd.display().to_string() || bootstrap.journal_base.is_some() {
                    return out.troubled("the daemon started a session the host could not start".into());
                }
                if self.make(out) {
                    self.offered(out, command, input_id.to_string(), prompt);
                }
            }
            Action::Offer { input_id, prompt } => {
                if !self.made && bootstrap.journal_base.is_some() && !self.make(out) {
                    return;
                }
                if !self.made {
                    return out.troubled("the daemon offered an input to a host with no session".into());
                }
                self.offered(out, command, input_id.to_string(), prompt);
            }
            Action::Respond { .. } => out.receipt(command, rejected("stale_request", "Claude is not waiting for this request")),
            Action::Interrupt => {
                if !self.made {
                    return out.troubled("the daemon interrupted a host with no session".into());
                }
                self.interrupts += 1;
                out.receipt(command, applied());
                self.interrupt(out);
            }
            Action::ForceStop => {
                if !self.controlled(out, command) {
                    return;
                }
                self.cancel_turn(out);
                self.close(out);
                out.receipt(command, applied());
            }
            Action::Close => {
                if !self.made {
                    return out.troubled("the daemon closed a host with no session".into());
                }
                self.close(out);
                out.receipt(command, applied());
            }
            Action::SetModel { model } => {
                if !self.controlled(out, command) {
                    return;
                }
                if self.opened.is_none() || levels(&model).is_empty() {
                    return out.receipt(command, rejected("unsupported_model", "Claude does not offer this model"));
                }
                self.sequence += 1;
                self.choose_model(&model);
                self.apply_effort(bootstrap.worker.as_ref().and_then(|worker| worker.effort.clone()).as_deref());
                out.receipt(command, applied());
            }
            Action::SetPermissionMode { mode } => {
                if !self.controlled(out, command) {
                    return;
                }
                let target = match mode {
                    protocol::PermissionMode::Plan => "plan",
                    protocol::PermissionMode::Default | protocol::PermissionMode::DontAsk => "default",
                };
                if self.opened.is_some() && self.mode != target {
                    self.sequence += 1;
                    self.mode = target.into();
                }
                out.receipt(command, applied());
            }
            Action::McpStatus | Action::McpReconnect { .. } | Action::McpAuthenticate { .. } | Action::McpClearAuth { .. } | Action::Report => {
                out.troubled("the daemon sent a control the Antigravity host does not announce".into());
            }
        }
    }

    fn controlled(&mut self, out: &mut Out, command: &Command) -> bool {
        if !self.made && out.bootstrap().opens_on_control && !self.make(out) {
            return false;
        }
        if !self.made {
            out.receipt(command, rejected("session_absent", "No Claude session is running on this host"));
        }
        self.made
    }

    /// The host makes the session of its first input, which starts agy and opens the ACP session.
    /// With an incomplete role environment the session cannot be made: the host cuts the daemon's
    /// connection, leaving the command without an outcome, and says false.
    fn make(&mut self, out: &mut Out) -> bool {
        let bootstrap = out.bootstrap();
        let env = &bootstrap.native.env;
        let role_ok = REQUIRED_ROLE_ENVIRONMENT.iter().all(|key| env.get(*key).is_some_and(|value| !value.is_empty()))
            && env.get("ALONDRA_HOME").is_some_and(|home| Path::new(home).is_absolute())
            && env.get("ALONDRA_DOMAIN_PROTOCOL").map(String::as_str) == Some("2")
            && env.get("ALONDRA_PROVIDER").map(String::as_str) == Some("antigravity")
            && env.get("ALONDRA_ORCHESTRATOR").map(String::as_str) != Some("1");
        let conversation_ok = bootstrap.native.session_id.len() == 36 && bootstrap.native.session_id.chars().all(|c| c.is_ascii_hexdigit() || c == '-');
        if bootstrap.worker.is_none() || !role_ok || !conversation_ok {
            out.wire.cut();
            return false;
        }
        self.made = true;
        if let Err(refusal) = self.open(out) {
            self.refused = Some(refusal);
        }
        true
    }

    /// The session opens as the real one does, every request agy answers as the fake agy answers it.
    fn open(&mut self, out: &mut Out) -> Result<(), Refusal> {
        let bootstrap = out.bootstrap();
        let settings = Self::settings(bootstrap);
        let access = settings.get("access").and_then(Value::as_str).unwrap_or_default().to_owned();
        let folder = match settings.get("account_folder") {
            None => None,
            Some(Value::String(folder)) if Path::new(folder).is_absolute() => Some(folder.clone()),
            Some(_) => return Err(Refusal::Opening("native_initialization_failed".into())),
        };
        let key = match access.as_str() {
            "google" | "enterprise" => None,
            "api_key" => {
                let file = settings.get("key_file").and_then(Value::as_str).ok_or_else(|| Refusal::Account("authentication_required".into()))?;
                Some(read_key(Path::new(file))?)
            }
            "cloud_project" => {
                out.troubled("the model plays no Cloud project account".into());
                return Err(Refusal::Opening("native_initialization_failed".into()));
            }
            _ => return Err(Refusal::Opening("native_initialization_failed".into())),
        };
        let mcp = settings.get("mcp_servers").and_then(|servers| servers.get("alondra")).cloned().unwrap_or(Value::Null);
        if !mcp["command"].as_str().is_some_and(|command| Path::new(command).is_absolute()) {
            return Err(Refusal::Opening("alondra_mcp_missing".into()));
        }
        let argv = match &folder {
            Some(folder) => json!(["acp", "--gemini-dir", folder]),
            None => json!(["acp"]),
        };
        let key_sha256 = key.map(|key| sha2::Sha256::digest(key.as_bytes()).iter().map(|byte| format!("{byte:02x}")).collect::<String>());
        self.started = Some(json!({"argv": argv, "account": bootstrap.fence.account_id, "access": access, "gemini_home": folder, "gemini_key_sha256": key_sha256}));
        if let Some(process) = &self.process {
            process.set_native(true);
        }
        self.sequence += 1;
        if access == "api_key" {
            self.sequence += 1;
        }
        let instructions = settings.get("instructions").and_then(text);
        let account = bootstrap.fence.account_id.clone();
        let stored = Self::read_mapping(bootstrap).map_err(|()| Refusal::Opening("native_initialization_failed".into()))?;
        let tried_resume = stored.as_ref().is_some_and(|(_, stored_account, stored_access)| *stored_account == account && *stored_access == access);
        let resumed = tried_resume && !out.forgets_sessions();
        self.sequence += 1;
        self.model = "gemini-4-carbon".into();
        self.level = "medium".into();
        self.mode = "default".into();
        let native = if resumed {
            stored.as_ref().map(|(session, _, _)| session.clone()).unwrap_or_default()
        } else {
            let handoff = (stored.is_some() || bootstrap.resumes()).then(|| self.handoff()).flatten();
            let owed: Vec<String> = [instructions.clone().filter(|_| out.lacks_system_prompt()), handoff].into_iter().flatten().collect();
            self.preamble = (!owed.is_empty()).then(|| owed.join("\n\n"));
            ACP_SESSION.to_owned()
        };
        self.native = Some(native.clone());
        if self.preamble.is_some() {
            self.unsaved = Some((account.clone(), access.clone()));
        } else {
            Self::write_mapping(bootstrap, &native, &account, &access).map_err(|_| Refusal::Opening("native_initialization_failed".into()))?;
        }
        if let Some(model) = bootstrap.worker.as_ref().and_then(|worker| worker.model.clone())
            && model != self.model
            && !levels(&model).is_empty()
        {
            self.sequence += 1;
            self.choose_model(&model);
        }
        self.apply_effort(bootstrap.worker.as_ref().and_then(|worker| worker.effort.clone()).as_deref());
        if settings.get("initial_mode").and_then(Value::as_str) == Some("plan") {
            self.sequence += 1;
            self.mode = "plan".into();
        }
        let mcp_servers = json!([{"name": "alondra", "command": mcp["command"], "args": mcp["args"]}]);
        self.opened = Some(json!({
            "session": native, "resumed": resumed, "tried_resume": tried_resume, "account": account, "access": access, "account_folder": folder,
            "instructions": if resumed { Value::Null } else { json!(instructions) }, "mcp_servers": mcp_servers,
            "model": self.model, "thinking_level": self.level, "mode": self.mode, "process_generation": bootstrap.host_instance_id,
        }));
        let params = json!({
            "sessionId": native, "logicalConversationId": bootstrap.native.session_id, "cwd": bootstrap.native.cwd.display().to_string(), "model": self.model,
            "processGeneration": bootstrap.host_instance_id, "resumed": resumed, "agyVersion": AGY_VERSION,
        });
        Self::emit(out, "alondra/sessionReady", params, "initialized", None);
        Ok(())
    }

    /// The context the daemon hands a launch, which the typed bootstrap does not read.
    fn handoff(&self) -> Option<String> {
        let bootstrap: Value = serde_json::from_slice(self.received.first()?).ok()?;
        text(&bootstrap["worker"]["handoff_context"])
    }

    fn choose_model(&mut self, model: &str) {
        self.model = model.to_owned();
        if !levels(model).contains(&self.level.as_str()) {
            self.level = "medium".into();
        }
    }

    fn apply_effort(&mut self, effort: Option<&str>) {
        let Some(effort) = effort else { return };
        let offered = levels(&self.model);
        if let Some(chosen) = effort_levels(effort).into_iter().find(|level| offered.contains(level))
            && chosen != self.level
        {
            self.sequence += 1;
            self.level = chosen.to_owned();
        }
    }

    fn mapping(bootstrap: &Bootstrap) -> Option<PathBuf> {
        let parent = bootstrap.state_dir.parent()?;
        Some(parent.join("native-sessions").join(&bootstrap.native.session_id))
    }

    /// The session an earlier host of this node kept, with its account and access.
    fn read_mapping(bootstrap: &Bootstrap) -> Result<Option<(String, String, String)>, ()> {
        let Some(path) = Self::mapping(bootstrap) else { return Ok(None) };
        let folder = path.parent().ok_or(())?;
        std::fs::DirBuilder::new().recursive(true).mode(0o700).create(folder).map_err(|_| ())?;
        let meta = match std::fs::symlink_metadata(&path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(_) => return Err(()),
            Ok(meta) => meta,
        };
        if !meta.is_file() || meta.nlink() != 1 || meta.mode() & 0o777 != 0o600 || meta.len() > 4096 {
            return Err(());
        }
        let kept: Value = serde_json::from_slice(&std::fs::read(&path).map_err(|_| ())?).map_err(|_| ())?;
        let session = text(&kept["acpSessionId"]).ok_or(())?;
        Ok(Some((session, kept["account"].as_str().unwrap_or_default().to_owned(), kept["access"].as_str().unwrap_or_default().to_owned())))
    }

    fn write_mapping(bootstrap: &Bootstrap, session: &str, account: &str, access: &str) -> io::Result<()> {
        let Some(path) = Self::mapping(bootstrap) else { return Ok(()) };
        let next = path.with_extension("next");
        let _ = std::fs::remove_file(&next);
        let bytes = serde_json::to_vec(&json!({"acpSessionId": session, "account": account, "access": access, "agyVersion": AGY_VERSION}))?;
        let mut file = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&next)?;
        io::Write::write_all(&mut file, &bytes)?;
        std::fs::rename(next, path)
    }

    fn emit(out: &mut Out, method: &str, params: Value, kind: &str, turn: Option<&str>) {
        let native = turn.map_or_else(|| json!({}), |turn| json!({"turn_id": turn}));
        out.observe(json!({"type": "sdk", "kind": kind, "native": native, "payload": {"method": method, "params": params}, "failures": []}));
    }

    fn update(&self, out: &mut Out, update: Value) {
        let turn = self.turn.as_ref().map(|turn| turn.id.clone());
        let payload = json!({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": self.native, "update": update}});
        let native = turn.map_or_else(|| json!({}), |turn| json!({"turn_id": turn}));
        out.observe(json!({"type": "sdk", "kind": "message", "native": native, "payload": payload, "failures": []}));
    }

    /// The host offers an input: the receipt says it was offered once the session opened, or why it
    /// was refused before reaching agy.
    fn offered(&mut self, out: &mut Out, command: &Command, input: String, prompt: String) {
        if self.closed || self.closing {
            let code = self.failure.clone().unwrap_or_else(|| "native_session_ended".into());
            return out.receipt(command, rejected(&code, "The native session refused this input before submission"));
        }
        if self.inputs.contains(&input) || self.queue.len() >= MAX_QUEUED || prompt.len() > MAX_PROMPT {
            return out.troubled("the session refused an input without saying why".into());
        }
        self.inputs.insert(input.clone());
        self.queue.push_back(Queued { id: input.clone(), prompt });
        if self.turn.is_some() {
            let params = json!({"sessionId": self.native, "inputId": input});
            Self::emit(out, "alondra/inputQueued", params, "message", None);
        }
        if let Some(refusal) = self.refused.take() {
            self.refuse(out, refusal);
            let code = self.failure.clone().unwrap_or_else(|| "native_initialization_failed".into());
            out.receipt(command, rejected(&code, "The native session refused this input before submission"));
            return self.exited(out);
        }
        out.receipt(command, json!({"status": "accepted", "phase": "offered"}));
        self.pump(out);
    }

    /// The session could not open: the inputs it holds are refused, the account blocked when it
    /// cannot run a session, and the session ends.
    fn refuse(&mut self, out: &mut Out, refusal: Refusal) {
        let code = match &refusal {
            Refusal::Account(code) | Refusal::Opening(code) => code.clone(),
        };
        if matches!(refusal, Refusal::Account(_)) {
            self.refuse_queued(out, &code);
            Self::emit(out, "alondra/accountBlocked", json!({"sessionId": null, "code": code}), "diagnostic", None);
        }
        self.failure = Some(code);
        self.closing = true;
    }

    fn refuse_queued(&mut self, out: &mut Out, code: &str) {
        for input in std::mem::take(&mut self.queue) {
            let params = json!({"sessionId": self.native, "inputId": input.id, "nativeSubmitted": false, "code": code});
            Self::emit(out, "alondra/inputRefused", params, "diagnostic", None);
        }
    }

    /// One prompt at a time: an input offered during a turn waits until agy answers the prompt.
    fn pump(&mut self, out: &mut Out) {
        if self.closed || self.closing || self.turn.is_some() || self.opened.is_none() {
            return;
        }
        let Some(input) = self.queue.pop_front() else { return };
        let prompt = match self.preamble.take() {
            Some(preamble) => format!("{preamble}\n\n{}", input.prompt),
            None => input.prompt,
        };
        self.sequence += 1;
        let id = format!("alondra:{}", self.sequence);
        self.turn = Some(Turn { id: id.clone(), input: input.id.clone() });
        self.prompts.push(prompt);
        if let Some((account, access)) = self.unsaved.take()
            && Self::write_mapping(out.bootstrap(), self.native.as_deref().unwrap_or_default(), &account, &access).is_err()
        {
            return self.fail(out, "native_session_not_durable");
        }
        let params = json!({"sessionId": self.native, "inputId": input.id, "turnId": id});
        Self::emit(out, "alondra/promptSent", params, "message", Some(&id));
        match out.turns() {
            Turns::Answered => {
                for part in out.answer() {
                    self.update(out, json!({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": part}}));
                }
                self.prompt_ended(out, "end_turn");
            }
            Turns::Held => self.update(out, json!({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": WORKING}})),
            Turns::KeyRefusedUnless(key) => {
                let digest: String = sha2::Sha256::digest(key.as_bytes()).iter().map(|byte| format!("{byte:02x}")).collect();
                if self.started.as_ref().is_some_and(|started| started["gemini_key_sha256"] == digest.as_str()) {
                    self.prompt_ended(out, "end_turn");
                } else {
                    self.prompt_refused(out, json!({"keyRefused": true}));
                }
            }
            Turns::QuotaSpent { resets_at } => self.prompt_refused(out, json!({"quotaExhausted": true, "quotaResetsAt": resets_at})),
        }
    }

    /// agy ends the prompt Google refused: no usage, and what its log says of the refusal.
    fn prompt_refused(&mut self, out: &mut Out, refusal: Value) {
        let Some(turn) = self.turn.take() else { return };
        let mut params = json!({"sessionId": self.native, "inputId": turn.input, "turnId": turn.id, "stopReason": "end_turn", "modelUsed": false});
        if let (Some(params), Value::Object(refusal)) = (params.as_object_mut(), refusal) {
            params.extend(refusal);
        }
        Self::emit(out, "alondra/promptEnded", params, "message", Some(&turn.id));
        self.pump(out);
    }

    /// agy answers the prompt it runs, after reporting its usage.
    fn prompt_ended(&mut self, out: &mut Out, stop_reason: &str) {
        let Some(turn) = self.turn.take() else { return };
        let native = self.native.clone();
        let payload = json!({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": native, "update": {"sessionUpdate": "usage_update", "used": 162, "size": 1_048_576}}});
        out.observe(json!({"type": "sdk", "kind": "message", "native": {"turn_id": turn.id}, "payload": payload, "failures": []}));
        let params = json!({"sessionId": native, "inputId": turn.input, "turnId": turn.id, "stopReason": stop_reason});
        Self::emit(out, "alondra/promptEnded", params, "message", Some(&turn.id));
        self.pump(out);
    }

    /// agy is told to cancel the prompt it runs, and ends it `cancelled`.
    fn cancel_turn(&mut self, out: &mut Out) {
        if self.turn.is_none() || self.closing || self.closed {
            return;
        }
        self.cancels += 1;
        self.prompt_ended(out, "cancelled");
    }

    fn interrupt(&mut self, out: &mut Out) {
        self.cancel_turn(out);
    }

    fn fail(&mut self, out: &mut Out, code: &str) {
        if self.closed || self.closing {
            return;
        }
        self.failure = Some(code.into());
        self.closing = true;
        self.exited(out);
    }

    /// agy was killed: the session fails.
    fn killed(&mut self, out: &mut Out) {
        self.native_signal = Some("SIGKILL");
        self.fail(out, "native_process_exited");
    }

    /// The session closes: agy's session is closed and agy ended with SIGTERM.
    fn close(&mut self, out: &mut Out) {
        if self.closed {
            return;
        }
        self.closing = true;
        self.exited(out);
    }

    /// agy exited, or never started: the inputs left are refused, a failure is said, the host says
    /// how agy ended, and ends once the daemon read that.
    fn exited(&mut self, out: &mut Out) {
        if self.closed {
            return;
        }
        self.closed = true;
        self.turn = None;
        let code = self.failure.clone().unwrap_or_else(|| "native_session_ended".into());
        self.refuse_queued(out, &code);
        if let Some(failure) = self.failure.clone() {
            Self::emit(out, "alondra/transportFailed", json!({"code": failure}), "diagnostic", None);
        }
        let signal = self.native_signal.or_else(|| self.started.as_ref().map(|_| "SIGTERM"));
        out.observe(json!({"type": "process_exited", "exit_code": null, "signal": signal}));
        if let Some(process) = &self.process {
            process.set_native(false);
        }
        self.unavailable = true;
        out.wire.closing = true;
    }
}
