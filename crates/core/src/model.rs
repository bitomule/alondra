// implements: disk-gate
use serde::{Deserialize, Serialize};

pub use alondra_foundation::Millis;

pub const ORCHESTRATOR_PROJECT: &str = "orchestrator";
pub const OTHERS_PROJECT: &str = "others";

#[derive(Serialize, Clone, Copy, PartialEq, Eq, Debug, Hash, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum NodeState {
    WaitingAnswer,
    YourTurn,
    /// A PR or an artifact of the node waits for the user's review. Still `waiting_merge` on the wire,
    /// so the apps already installed keep reading it.
    WaitingMerge,
    /// Nothing runs and nothing waits on anyone.
    Idle,
    Delivered,
    WaitingMachine,
    Working,
    Done,
}

impl NodeState {
    fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "working" | "stalled" | "background_suspect" => NodeState::Working,
            "waiting_answer" => NodeState::WaitingAnswer,
            "your_turn" => NodeState::YourTurn,
            "waiting_merge" => NodeState::WaitingMerge,
            "delivered" => NodeState::Delivered,
            "waiting_machine" => NodeState::WaitingMachine,
            "done" => NodeState::Done,
            "idle" | "unclear" => NodeState::Idle,
            _ => return None,
        })
    }
}

/// What earlier builds deduced from hooks reads as a valid state: `unclear` is `idle`, and a node
/// they said `stalled` or `background_suspect` still had its turn or its own work under way. A
/// state no build ever sent is an error reading it, never a node that shows "unknown".
impl<'de> Deserialize<'de> for NodeState {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let value = String::deserialize(d)?;
        NodeState::parse(&value).ok_or_else(|| serde::de::Error::custom(format!("unknown node state `{value}`")))
    }
}

/// What the orchestrator is doing. It is not a node like the others, so it has its own states
/// and its own place among the nodes; `state` still carries the closest node state for older clients.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Hash)]
#[serde(rename_all = "snake_case")]
pub enum OrchestratorState {
    OnDuty,
    Handling,
    WaitingForYou,
    Offline,
    #[serde(other)]
    Unknown,
}

impl OrchestratorState {
    pub fn node_state(self) -> NodeState {
        match self {
            OrchestratorState::Handling => NodeState::Working,
            OrchestratorState::WaitingForYou => NodeState::WaitingAnswer,
            OrchestratorState::OnDuty | OrchestratorState::Offline | OrchestratorState::Unknown => NodeState::Delivered,
        }
    }
}

/// The fact that put a node in its state.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Hash)]
#[serde(rename_all = "snake_case")]
pub enum Signal {
    OpenQuestion,
    PermissionPrompt,
    ActionRequested,
    ToolInFlight,
    Hook,
    MessageHanded,
    DaemonActive,
    BackgroundTask,
    UsageLimit,
    DeclaredWait,
    PrAwaitingUser,
    ReviewAwaitingUser,
    FinalReport,
    Report,
    NoProcess,
    #[serde(other)]
    Nothing,
}

/// The evidence behind a node's state: which row of the table fired, on what signal, and when
/// that signal was last confirmed.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Evidence {
    pub row: String,
    pub signal: Signal,
    pub at: Millis,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum StateSource {
    Hooks,
    Daemon,
    Classifier,
    Watcher,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum TurnSignal {
    Asked,
    Delivered,
    Finished,
    WaitingMachine,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ToolInFlight {
    pub tool_use_id: Option<String>,
    pub name: String,
    pub summary: Option<String>,
    pub since: Millis,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Hash)]
#[serde(rename_all = "snake_case")]
pub enum BackgroundKind {
    Agent,
    Shell,
    #[serde(other)]
    Other,
}

/// A subagent or background shell the node left running, as the Claude daemon's job state
/// lists it.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct BackgroundItem {
    pub kind: BackgroundKind,
    pub label: String,
    pub started_at: Millis,
}

/// What the node itself is doing, whatever its tasks wait on: working, stopped for the machine,
/// or free. Everything else a node used to show is a state of its tasks.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "snake_case")]
pub enum NodeStatus {
    #[default]
    Free,
    Busy,
    WaitingMachine,
}

/// One line of work in a node: its main conversation (`agent_id` none) or a subagent running now.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Thread {
    #[serde(default)]
    pub agent_id: Option<String>,
    #[serde(default)]
    pub agent_type: Option<String>,
    #[serde(default)]
    pub tool: Option<ToolInFlight>,
    /// When it last changed what it does: started, or began or ended a tool.
    pub since: Millis,
}

/// Who does what in a node, from its hooks.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Ledger {
    /// The main thread first, then the subagents in the order they started.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub threads: Vec<Thread>,
    /// The task each subagent bound itself to with its first Alondra call naming one, by agent
    /// id. Kept after a subagent stops: `SendMessage` continues it under the same id. An entry
    /// without an id, left by older daemons for a main thread, binds nothing.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bound: Vec<(Option<String>, String)>,
    /// The task the node said it works on now, with `focus`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub focus: Option<Focus>,
}

impl Ledger {
    pub fn is_empty(&self) -> bool {
        self.threads.is_empty() && self.bound.is_empty() && self.focus.is_none()
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Focus {
    pub task: String,
    pub until: Millis,
}

/// alondrad's last attempt to restart the node's process.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ResumeAttempt {
    pub at: Millis,
    /// The exit it answered: one attempt per exit.
    #[serde(default)]
    pub exit: Option<Millis>,
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// The task left open when it was restarted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<String>,
    /// Restarts in a row for that task with no turn completed in between.
    #[serde(default)]
    pub streak: u32,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Node {
    pub session_id: String,
    pub short_id: String,
    pub name: Option<String>,
    pub cwd: Option<String>,
    pub pid: Option<i32>,
    /// Internal: whether the daemon can attach a session right now. Not a node state: alondrad
    /// strips it from what clients receive (`http::client_node`), but the store keeps it, so a
    /// restart does not lose which nodes are alive.
    #[serde(default)]
    pub alive: bool,
    #[serde(default)]
    pub in_daemon: bool,
    pub is_orchestrator: bool,
    pub has_plugin: bool,
    /// When the node first appeared. Fixed for the node's lifetime: the node lists sort by
    /// this, not by state, so a node keeps its place as its state changes. Snapshots taken
    /// before this field existed default it to 0; the hub backfills those from `state_since`
    /// on load.
    #[serde(default)]
    pub created_at: Millis,
    /// What today's clients show: read from the node's tasks and its `status`.
    pub state: NodeState,
    pub state_since: Millis,
    pub state_source: StateSource,
    #[serde(default)]
    pub status: NodeStatus,
    pub busy: bool,
    pub tool: Option<ToolInFlight>,
    pub waiting_permission: bool,
    pub last_message: Option<String>,
    pub last_message_at: Option<Millis>,
    #[serde(default)]
    pub last_prompt: Option<String>,
    #[serde(default)]
    pub last_prompt_at: Option<Millis>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_prompt_origin: Option<PromptOrigin>,
    /// When the user last typed a prompt into the node's terminal or through Remote Control.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_prompt_at: Option<Millis>,
    #[serde(default)]
    pub attached: bool,
    #[serde(default)]
    pub menu_waiting: Option<String>,
    #[serde(default)]
    pub mission: Option<String>,
    pub daemon_detail: Option<String>,
    pub daemon_needs: Option<String>,
    pub daemon_updated_at: Option<Millis>,
    pub turn: u64,
    pub turn_signal: Option<TurnSignal>,
    pub classified: Option<Classification>,
    pub usage_limited: bool,
    pub last_seen: Millis,
    #[serde(default)]
    pub last_work_at: Option<Millis>,
    #[serde(default)]
    pub last_stop_at: Option<Millis>,
    #[serde(default)]
    pub handed_at: Option<Millis>,
    #[serde(default)]
    pub daemon_state: Option<String>,
    #[serde(default)]
    pub daemon_tempo: Option<String>,
    #[serde(default)]
    pub daemon_seen_at: Option<Millis>,
    #[serde(default)]
    pub daemon_tasks: u32,
    /// When `daemon_tasks` last changed. A count the daemon keeps reporting with no task listed
    /// ages from here, not from the last poll.
    #[serde(default)]
    pub daemon_tasks_since: Option<Millis>,
    #[serde(default)]
    pub background: Vec<BackgroundItem>,
    #[serde(default)]
    pub usage_limited_at: Option<Millis>,
    #[serde(default)]
    pub signal_at: Option<Millis>,
    /// The task the node's declaration named: it says nothing about its other tasks. None covers
    /// every task of the node.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signal_task: Option<String>,
    #[serde(default)]
    pub episode_since: Millis,
    /// When the node last became done: what Alondra queued for it before then is void.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub done_at: Option<Millis>,
    /// When the node's current turn began: its last `UserPromptSubmit`, or the daemon seeing a
    /// node without the plugin wake up.
    #[serde(default)]
    pub turn_since: Millis,
    #[serde(default, deserialize_with = "lenient")]
    pub evidence: Option<Evidence>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub orchestrator_state: Option<OrchestratorState>,
    /// Internal: clients get it as `activity` (`View::activity`).
    #[serde(default, skip_serializing_if = "Ledger::is_empty")]
    pub ledger: Ledger,
    /// When its process last ended.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exited_at: Option<Millis>,
    /// A terminal exit was observed. Late hooks and same-PID daemon sightings cannot revive it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ended: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resumed: Option<ResumeAttempt>,
    /// How full its context window was at its last model call, as its status line saw it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<ContextUse>,
    /// A `/compact` Alondra runs before typing the node its next task: what is queued for it
    /// waits until the compaction ends.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compaction: Option<Compaction>,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct ContextUse {
    pub percent: f64,
    pub window: u64,
    pub at: Millis,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Compaction {
    pub requested_at: Millis,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub typed_at: Option<Millis>,
}

fn lenient<'de, D: serde::Deserializer<'de>, T: serde::de::DeserializeOwned>(d: D) -> Result<Option<T>, D::Error> {
    let value = serde_json::Value::deserialize(d)?;
    Ok(serde_json::from_value(value).ok())
}

impl Node {
    pub fn new(session_id: &str, at: Millis) -> Self {
        Node {
            session_id: session_id.to_string(),
            short_id: session_id.chars().take(8).collect(),
            name: None,
            cwd: None,
            pid: None,
            alive: true,
            in_daemon: false,
            is_orchestrator: false,
            has_plugin: false,
            created_at: at,
            state: NodeState::Working,
            state_since: at,
            state_source: StateSource::Watcher,
            status: NodeStatus::Busy,
            busy: false,
            tool: None,
            waiting_permission: false,
            last_message: None,
            last_message_at: None,
            last_prompt: None,
            last_prompt_at: None,
            last_prompt_origin: None,
            user_prompt_at: None,
            attached: false,
            menu_waiting: None,
            mission: None,
            daemon_detail: None,
            daemon_needs: None,
            daemon_updated_at: None,
            turn: 0,
            turn_signal: None,
            classified: None,
            usage_limited: false,
            last_seen: at,
            last_work_at: None,
            last_stop_at: None,
            handed_at: None,
            daemon_state: None,
            daemon_tempo: None,
            daemon_seen_at: None,
            daemon_tasks: 0,
            daemon_tasks_since: None,
            background: vec![],
            usage_limited_at: None,
            signal_at: None,
            signal_task: None,
            episode_since: 0,
            done_at: None,
            turn_since: 0,
            evidence: None,
            orchestrator_state: None,
            ledger: Ledger::default(),
            exited_at: None,
            ended: false,
            resumed: None,
            context: None,
            compaction: None,
        }
    }

    /// Something from the user or the orchestrator reached the node: what it declared before
    /// no longer explains what it does next.
    pub fn begin_episode(&mut self, at: Millis) {
        self.episode_since = at;
        self.turn_signal = None;
        self.signal_at = None;
        self.signal_task = None;
    }

    /// Background nodes the sentinel looks after: the Claude daemon runs them and nobody is
    /// sitting at their terminal.
    pub fn watched(&self) -> bool {
        self.in_daemon && !self.is_orchestrator
    }

    pub fn project(&self) -> String {
        if self.is_orchestrator {
            return ORCHESTRATOR_PROJECT.to_string();
        }
        if let Some(cwd) = &self.cwd
            && let Some(rest) = cwd.split("/Projects/").nth(1)
            && let Some(first) = rest.split('/').next()
            && !first.is_empty()
        {
            return first.to_string();
        }
        self.name
            .as_deref()
            .and_then(|n| n.split('/').next())
            .filter(|p| !p.is_empty())
            .unwrap_or(OTHERS_PROJECT)
            .to_string()
    }

    pub fn display_name(&self) -> &str {
        self.name.as_deref().unwrap_or(&self.short_id)
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Classification {
    pub turn: u64,
    pub state: NodeState,
    pub confidence: Option<f64>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct QuestionOption {
    pub label: String,
    #[serde(default)]
    pub description: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Link {
    pub url: String,
    #[serde(default)]
    pub title: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Attachment {
    pub name: String,
    pub source_path: String,
    #[serde(default)]
    pub stored_path: Option<String>,
    #[serde(default)]
    pub bytes: Option<u64>,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum QuestionOrigin {
    Ask,
    AskUserQuestion,
    Permission,
    Plan,
    Classifier,
    Elicitation,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum QuestionStatus {
    Open,
    Answered,
    Delivered,
    Withdrawn,
    Orphaned,
    AnsweredInTerminal,
}

impl QuestionStatus {
    pub fn is_open(self) -> bool {
        matches!(self, QuestionStatus::Open)
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Answer {
    pub text: String,
    #[serde(default)]
    pub option: Option<String>,
    #[serde(default)]
    pub by: Option<String>,
    #[serde(default)]
    pub device: Option<String>,
    pub at: Millis,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Question {
    pub id: u64,
    pub session_id: String,
    pub node_name: Option<String>,
    pub title: String,
    #[serde(default)]
    pub detail: Option<String>,
    #[serde(default)]
    pub options: Vec<QuestionOption>,
    #[serde(default)]
    pub links: Vec<Link>,
    #[serde(default)]
    pub attachments: Vec<Attachment>,
    pub blocking: bool,
    pub origin: QuestionOrigin,
    #[serde(default)]
    pub tool_use_id: Option<String>,
    #[serde(default)]
    pub to_orchestrator: bool,
    #[serde(default)]
    pub node_context: Option<String>,
    pub status: QuestionStatus,
    #[serde(default)]
    pub answer: Option<Answer>,
    pub asked_at: Millis,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub action: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<String>,
    /// The node's mission, on cards Alondra built from its terminal, so they say what it was doing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mission: Option<String>,
    /// The task it belongs to; cards recorded before tasks named one belong to their session's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<String>,
    /// The question of the node it replaces, withdrawn once this one is recorded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replaces: Option<u64>,
    /// The number of the PR of its task under review that the node said it is about: the
    /// question shows in that PR's card and goes when the PR is merged or closed. A link to a PR
    /// is only context and never does either (t-47328, question #254).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub about_pr: Option<u64>,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum ReportKind {
    #[serde(alias = "delivery", alias = "finding", alias = "aviso")]
    Notice,
    #[serde(alias = "documento")]
    Document,
    Progress,
    #[serde(alias = "terminado")]
    Final,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Report {
    pub id: u64,
    pub session_id: String,
    pub node_name: Option<String>,
    pub title: String,
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default)]
    pub links: Vec<Link>,
    #[serde(default)]
    pub attachments: Vec<Attachment>,
    pub kind: ReportKind,
    pub created_at: Millis,
    #[serde(default)]
    pub read: bool,
    /// A handoff for the orchestrator, not a decision for the user: excluded from the user's
    /// inbox, delivered through the orchestrator's digest instead.
    #[serde(default)]
    pub to_orchestrator: bool,
    /// The node's mission, on cards Alondra built from its terminal, so they say what it was doing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mission: Option<String>,
    /// The report gate thinks it asks the user for something that should have been a question.
    #[serde(default)]
    pub looks_like_question: bool,
    /// The task it belongs to; cards recorded before tasks named one belong to their session's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<String>,
}

/// Claude Code's `prompt.submit` `origin.kind`: `composer` is the user pressing Enter in the
/// terminal, `bridge` the user through Remote Control. Every other kind (a plugin, a task
/// notification, another session…) is `Other`.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "kebab-case")]
pub enum PromptOrigin {
    Composer,
    Bridge,
    #[serde(other)]
    Other,
}

impl PromptOrigin {
    pub fn is_user(self) -> bool {
        matches!(self, Self::Composer | Self::Bridge)
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum MessageFrom {
    #[serde(rename = "david", alias = "user")]
    User,
    Orchestrator,
    Alondra,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Message {
    pub id: u64,
    pub session_id: String,
    pub from: MessageFrom,
    pub text: String,
    #[serde(default)]
    pub answers_question: Option<u64>,
    pub created_at: Millis,
    #[serde(default)]
    pub handed_at: Option<Millis>,
    #[serde(default)]
    pub delivered_at: Option<Millis>,
    #[serde(default)]
    pub attachments: Vec<Attachment>,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "lenient")]
    pub about: Option<MessageAbout>,
}

/// What a message stands for, when the state machine has to know.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MessageAbout {
    /// A PR was merged: the node's own, or, with `task`, one that task of the node depends on.
    PrMerged {
        pr_id: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        task: Option<String>,
    },
    /// The user's verdict on an artifact the node sent for review: its comments to read, or approval.
    ArtifactReview { report_id: u64 },
    /// The orchestrator wrote to the node about one of its tasks, or handed it a new one.
    Task { task: String },
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct Machine {
    pub at: Millis,
    pub memory_total: u64,
    pub memory_available: u64,
    pub memory_free_percent: Option<u32>,
    /// The pressure level macOS itself reports, which follows the compressor and swap rather than
    /// the free percentage: memory can be under pressure with a third of it free.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_pressure: Option<MemoryPressure>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compressor: Option<MemoryCompressor>,
    pub load: [f64; 3],
    pub cpus: usize,
    pub cpu_usage: f32,
    pub disk_total: u64,
    pub disk_available: u64,
    /// Space macOS can free by itself (Time Machine snapshots, caches) on top of `disk_available`.
    #[serde(default)]
    pub disk_purgeable: u64,
    pub unreliable: bool,
    /// Who holds the memory, read for the card that asks the user to free it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_holders: Option<MemoryHolders>,
}

/// What the system keeps wired and the largest programs outside Alondra, by bytes.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Default)]
pub struct MemoryHolders {
    pub wired: u64,
    pub others: Vec<(String, u64)>,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum MemoryPressure {
    Normal,
    Warning,
    Critical,
}

impl MemoryPressure {
    /// The values of `kern.memorystatus_vm_pressure_level`, the `DISPATCH_MEMORYPRESSURE_*` masks.
    pub fn from_kernel_level(level: i32) -> Option<Self> {
        match level {
            1 => Some(Self::Normal),
            2 => Some(Self::Warning),
            4 => Some(Self::Critical),
            _ => None,
        }
    }
}

/// The kernel's own accounting of memory, where macOS reports it. macOS warns of memory pressure
/// when the compressor occupies more pages than all uncompressed memory.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct MemoryCompressor {
    pub page_size: u64,
    /// Active, inactive, free and speculative pages.
    pub uncompressed_pages: u64,
    /// Pages the compressor occupies in memory.
    pub compressor_pages: u64,
    /// Pages kept compressed, in memory or swapped out.
    pub stored_pages: u64,
    pub swap_used: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub swap_total: Option<u64>,
    pub swapins: u64,
    pub swapouts: u64,
}

impl MemoryCompressor {
    /// The compressor's share of the memory macOS weighs: warning above 0.5, normal again below 0.4.
    pub fn share(&self) -> f64 {
        let weighed = self.uncompressed_pages + self.compressor_pages;
        if weighed == 0 { 0.0 } else { self.compressor_pages as f64 / weighed as f64 }
    }

    /// How many bytes stand between the Mac and macOS's warning; negative past it.
    pub fn margin(&self) -> i64 {
        (self.uncompressed_pages as i64 - self.compressor_pages as i64) * self.page_size as i64
    }
}

/// Option labels the server writes on held questions and matches when they come back.
pub mod answer_option {
    pub const APPROVE: &str = "Approve";
    pub const REQUEST_CHANGES: &str = "Request changes";
    pub const ALLOW: &str = "Allow";
    pub const DENY: &str = "Deny";
    pub const ACCEPT: &str = "Accept";
    pub const DECLINE: &str = "Decline";
    pub const MORE_CONTEXT: &str = "I need more context";
    pub const DONE: &str = "Done";
    pub const CANNOT: &str = "I can't / explain";
    pub const WRITE_THE_REASON: &str = "Write the reason";
}

/// The form values an accepted MCP elicitation answers with: shared by the cards of a hook and the
/// providers' elicitation callbacks.
pub mod elicitation {
    use serde_json::{Map, Value};

    /// The one text field a form asks for, by name and title: only then do the user's own words fill it.
    pub fn only_text_field(schema: &Value) -> Option<(String, String)> {
        let properties = schema.get("properties")?.as_object()?;
        let mut fields = properties.iter();
        let (Some((name, field)), None) = (fields.next(), fields.next()) else { return None };
        let text = field.get("type").and_then(Value::as_str) == Some("string") && ["enum", "oneOf", "anyOf"].iter().all(|key| field.get(key).is_none());
        let title = field.get("title").and_then(Value::as_str).unwrap_or(name);
        text.then(|| (name.clone(), title.to_owned()))
    }

    /// The values for an accepted elicitation: those the user filled in its form, as they are; for a
    /// form of one text field, the words they wrote; otherwise none.
    pub fn elicitation_content(schema: &Value, said: &str, filled: Option<&Map<String, Value>>) -> Map<String, Value> {
        if let Some(filled) = filled {
            return filled.clone();
        }
        match only_text_field(schema) {
            Some((name, _)) if !said.is_empty() => Map::from_iter([(name, Value::String(said.to_owned()))]),
            _ => Map::new(),
        }
    }
}
