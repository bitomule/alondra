//! What each session's node mod reports (`plugin/hooks/register.ts`) and what a node's host observes,
//! as the live view keeps it: the values `engine-live` records and the engine reads, and the port
//! `LiveReports` through which the engine asks `engine-live` for them. The domain never records
//! any of it.
use crate::node_work::End;
use crate::Runtime;
use alondra_view_model::RunOutcome;
use alondra_core::{BackgroundItem, BackgroundKind, Millis, ToolInFlight};
use alondra_core::accounts::Provider;
use alondra_domain_model::{AgentId, TaskId};
use alondra_foundation::changes::{Cursor, Delta};
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Deserialize, Debug, PartialEq)]
#[serde(tag = "event")]
pub enum Report {
    #[serde(rename = "session.start")]
    SessionStart { version: String, #[serde(default)] cwd: Option<String>, #[serde(default)] launch_key: Option<String> },
    #[serde(rename = "session.end")]
    SessionEnd,
    /// The model a request was sent with: the main thread's, or with `agent_id` a subagent's.
    #[serde(rename = "model")]
    Model { model: String, #[serde(default)] agent_id: Option<String> },
    #[serde(rename = "turn.start")]
    TurnStart,
    /// Who submitted the prompt, as Claude Code's `prompt.submit` names it (`origin.kind`).
    #[serde(rename = "prompt.submit")]
    PromptSubmit { origin: alondra_core::PromptOrigin },
    #[serde(rename = "turn.complete")]
    TurnComplete { answer: String, #[serde(default)] aborted: bool },
    #[serde(rename = "tool.start")]
    ToolStart { tool: String, #[serde(default)] tool_use_id: Option<String>, #[serde(default)] input: Value },
    #[serde(rename = "tool.end")]
    ToolEnd { #[serde(default)] tool_use_id: Option<String> },
    /// Every background task Claude Code lists as in flight at the end of a turn (`classic.Stop`'s
    /// `background_tasks`): the whole list, so a task that finished is no longer in it.
    #[serde(rename = "background")]
    Background { #[serde(default)] tasks: Vec<TaskIn> },
    #[serde(rename = "subagent.start")]
    SubagentStart {
        id: String,
        #[serde(default)]
        description: Option<String>,
        #[serde(rename = "type", default)]
        kind: Option<String>,
        #[serde(default)]
        model: Option<String>,
    },
    #[serde(rename = "subagent.end")]
    SubagentEnd { id: String },
    #[serde(rename = "shell.start")]
    ShellStart { id: String, command: String },
    #[serde(rename = "workflow.start")]
    WorkflowStart { id: String, name: String, #[serde(default)] transcript_dir: Option<PathBuf> },
    #[serde(rename = "step.create")]
    StepCreate(crate::node_work::StepIn),
    #[serde(rename = "step.update")]
    StepUpdate(crate::node_work::StepIn),
    /// The whole task list, as `TaskList` or `TodoWrite` gave it.
    #[serde(rename = "steps")]
    Steps { steps: Vec<crate::node_work::StepIn> },
}

#[derive(Deserialize, Debug, PartialEq)]
pub struct TaskIn {
    pub id: String,
    #[serde(rename = "type", default)]
    pub kind: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub command: Option<String>,
    #[serde(default)]
    pub agent_type: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
}

/// One report as `alondra node event` hands it over.
#[derive(Deserialize, Debug)]
pub struct Envelope {
    pub session_id: String,
    #[serde(flatten)]
    pub report: Report,
}

/// What `alondra node connect` says first: the same facts as the mod's `session.start`, so a
/// daemon that restarted while the session ran learns them again from the reconnection.
#[derive(Deserialize, Debug)]
pub struct Hello {
    pub session_id: String,
    pub version: String,
    #[serde(default)]
    pub cwd: Option<String>,
    #[serde(default)]
    pub launch_key: Option<String>,
    #[serde(default)]
    pub working: bool,
}

pub use crate::live_view::Answer;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reported {
    pub version: Option<String>,
    pub cwd: Option<String>,
    pub started_at: Option<Millis>,
    /// The current connection, by the number it was given; none while the session is unreachable.
    pub connection: Option<u64>,
    /// When the connection it held last closed, while it has none.
    pub disconnected_at: Option<Millis>,
    pub ended: bool,
    pub working_since: Option<Millis>,
    /// When the mod last reported anything or connected.
    pub last_event_at: Option<Millis>,
    /// The process of the mod's connection, whose parent is the session's own process.
    pub peer_pid: Option<u32>,
    /// Whether the session has a shell call running, as the last look at its processes saw;
    /// none while nothing is known.
    pub shell_alive: Option<bool>,
    /// When that look was taken: a shell started after it is not yet seen either way.
    pub shell_looked_at: Option<Millis>,
    /// How many looks in a row, taken after the running call started, found no shell call: two
    /// say a Bash call's shell is gone and the call will never end.
    pub call_shell_gone: u32,
    /// Whether the session's own process still runs, as the last look at its processes saw.
    pub session_alive: Option<bool>,
    /// Verified successful root provider results, excluding local hooks and child results.
    pub successful_turns: u64,
    /// What Claude Code's own job state says, when its file could be read.
    pub job: Option<crate::job_state::Job>,
    /// Where that file was found, so the folder is not searched for every look.
    pub job_dir: Option<PathBuf>,
    pub tool: Option<ToolInFlight>,
    pub answer: Option<Answer>,
    /// The model id the main thread last sent a request with.
    pub model: Option<String>,
    /// The subagents and background shells the node has running, by the id Claude Code gives them.
    pub background: Vec<(String, BackgroundItem)>,
    /// Whether `background` is Claude Code's whole list (a turn end gave it, or the session ended)
    /// rather than what this daemon heard of since it started.
    pub background_known: bool,
    pub work: crate::node_work::NodeWork,
    /// What only the Agent SDK host's events say, for a node that runs through it.
    pub sdk: Option<SdkReadings>,
    pub codex: Option<CodexReadings>,
    pub antigravity: Option<AntigravityReadings>,
}

const LABEL_LIMIT: usize = 80;

pub fn short_label(text: &str) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= LABEL_LIMIT {
        return flat;
    }
    let cut: String = flat.chars().take(LABEL_LIMIT - 1).collect();
    format!("{}…", cut.trim_end())
}

/// What a node does, as its mod's events and connection say it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Activity {
    /// Inside a turn, a call or background work runs, or Claude Code's job state says it works.
    Working,
    Idle,
}

/// The fact that stopped a turn under way: only these bring a `claude --bg` session back through
/// the Agent SDK, never how long it has been quiet. It is never a state the user sees: the node
/// still works until it is back. A call or a turn that runs for hours is still work until it, its
/// own timeout or Claude ends it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Halt {
    /// The Bash call it waits on has no shell left: two looks after it started found none.
    ShellGone,
    /// The session's own process is gone while its turn was under way.
    SessionGone,
}

impl Reported {
    pub fn last_message(&self) -> Option<(&str, Millis)> {
        self.sdk.as_ref().and_then(SdkReadings::last_message).into_iter()
            .chain(self.answer.as_ref().map(|answer| (answer.text.as_str(), answer.at)))
            .filter(|(text, _)| !text.trim().is_empty())
            .max_by_key(|(_, at)| *at)
    }

    /// What the screens read of the report.
    pub fn reading(&self) -> crate::live_view::SessionReading {
        crate::live_view::SessionReading {
            started_at: self.started_at,
            cwd: self.cwd.clone(),
            tool: self.tool.clone(),
            answer: self.answer.clone(),
            last_message: self.last_message().map(|(text, at)| (text.to_owned(), at)),
            failure: self.job.as_ref().filter(|job| job.phase == crate::job_state::Phase::Failed).map(|job| job.detail.clone()).filter(|detail| !detail.is_empty()),
            model: self.model.clone(),
            background: self.background.iter().map(|(id, item)| (id.clone(), item.clone(), self.shell_end(item))).collect(),
            agents: self.work.agents.clone(),
            workflows: self.work.workflows.clone(),
            ended_tasks: self.work.ended_tasks.clone(),
            steps: self.work.steps.clone(),
            cost_cents: self.sdk.as_ref().and_then(|readings| readings.cost_cents),
        }
    }

    pub fn activity(&self) -> Activity {
        match self.job.as_ref().map(|job| job.phase) {
            Some(crate::job_state::Phase::Failed) => Activity::Idle,
            Some(crate::job_state::Phase::Working) => Activity::Working,
            _ if self.working_since.is_some() || self.tool.is_some() || self.background.iter().any(|(_, item)| !self.shell_gone(item)) => Activity::Working,
            _ => Activity::Idle,
        }
    }

    fn in_turn(&self) -> bool {
        self.working_since.is_some() || self.tool.is_some()
            || self.job.as_ref().is_some_and(|job| job.phase == crate::job_state::Phase::Working)
    }

    /// What stopped the node's turn under way, if a fact says one did.
    pub fn halt(&self) -> Option<Halt> {
        if self.ended || !self.in_turn() || self.job.as_ref().is_some_and(|job| job.phase == crate::job_state::Phase::Failed) {
            return None;
        }
        if self.session_alive == Some(false) {
            return Some(Halt::SessionGone);
        }
        let waits_on_shell = self.tool.as_ref().is_some_and(|tool| tool.name == "Bash");
        (waits_on_shell && self.call_shell_gone >= 2).then_some(Halt::ShellGone)
    }

    /// A background command ended when a look taken after it started found its shell gone.
    pub fn shell_end(&self, item: &BackgroundItem) -> Option<End> {
        let gone = item.kind == BackgroundKind::Shell && self.shell_alive == Some(false);
        self.shell_looked_at.filter(|at| gone && *at > item.started_at).map(|at| End { at, outcome: RunOutcome::Finished })
    }

    fn shell_gone(&self, item: &BackgroundItem) -> bool {
        self.shell_end(item).is_some()
    }

    /// Moves the background tasks `gone` picks out of the running list into the ended ones: a
    /// shell already seen gone ended then, any other with `outcome` now.
    pub fn end_background(&mut self, gone: impl Fn(&str) -> bool, outcome: RunOutcome, now: Millis) {
        let (ended, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut self.background).into_iter().partition(|(id, _)| gone(id));
        self.background = kept;
        for (id, item) in ended {
            let end = self.shell_end(&item).unwrap_or(End { at: now, outcome });
            self.work.task_ended(&id, item, end);
        }
    }

    /// Everything the node left running is known to be over: Claude Code's whole list is empty, or
    /// holds only commands whose shells are gone.
    pub fn work_gone(&self) -> bool {
        self.background_known && self.background.iter().all(|(_, item)| self.shell_gone(item))
    }

    /// The mod loaded and its session has not ended, yet its connection is closed: what brings
    /// the node back (`node_revival`), never something the task shows as the node's state.
    pub fn connection_lost(&self) -> bool {
        self.started_at.is_some() && !self.ended && self.connection.is_none()
    }

}

pub struct LiveChanges(tokio::sync::watch::Sender<()>);

impl Default for LiveChanges {
    fn default() -> Self { Self(tokio::sync::watch::Sender::new(())) }
}

impl LiveChanges {
    pub fn publish(&self) { self.0.send_replace(()); }
    pub fn subscribe(&self) -> tokio::sync::watch::Receiver<()> { self.0.subscribe() }
}

/// What only the Agent SDK host's events say of a node that runs through it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SdkReadings {
    /// The main thread's calls whose result says what their input does not, by `tool_use_id`.
    pub calls: Vec<(String, String, Value)>,
    /// The subagent run each `Agent` call started, by the call's `tool_use_id`.
    pub runs: Vec<(String, String)>,
    /// The call each subagent runs now, by its run.
    pub tools: Vec<(String, ToolInFlight)>,
    /// The runs `background_tasks_changed` listed last.
    pub listed: Vec<String>,
    pub said: Option<String>,
    pub last_message: Option<(String, Millis)>,
    /// Between the main thread's first message of a turn and the turn's result.
    pub in_turn: bool,
    pub cost_cents: Option<u64>,
    /// Since when the main thread does what it does now.
    pub since: Option<Millis>,
    /// The model calls of the turn, its subagents' too, until the turn's result counts them.
    pub steps: alondra_core::metrics::steps::StepMeter,
}

impl SdkReadings {
    pub fn last_message(&self) -> Option<(&str, Millis)> {
        self.last_message.as_ref().map(|(text, at)| (text.as_str(), *at))
    }

    /// The subagent run the `Agent` call `call` started.
    pub fn run_of(&self, call: &str) -> Option<String> {
        self.runs.iter().find(|(known, _)| known == call).map(|(_, run)| run.clone())
    }
}

/// What the live view keeps of a node on Codex between the messages of its host.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CodexReadings {
    pub thread: Option<String>,
    pub turn: Option<String>,
    pub model: Option<String>,
    pub model_turn: Option<String>,
    pub rerouted_turn: Option<String>,
    pub answer: String,
    pub deltas: BTreeMap<String, String>,
    pub calls: BTreeMap<String, ToolInFlight>,
    pub since: Millis,
}

/// What the live view keeps of a node on Antigravity between the messages of its host.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AntigravityReadings {
    pub session: Option<String>,
    pub turn: Option<String>,
    pub answer: String,
    pub calls: BTreeMap<String, ToolInFlight>,
    pub since: Millis,
}

impl AntigravityReadings {
    /// The host ended, and agy with it: no call or turn of it goes on.
    pub fn end(&mut self) {
        self.calls.clear();
        self.turn = None;
    }
}

/// What the engine asks of the live view `engine-live` keeps: each node's reports and what its host
/// observed, and what each task measured of its conversation. `engine-live` gives it to the
/// registry in its `wire`.
pub trait LiveReports: Send + Sync {
    /// What `session`'s mod and host reported.
    fn session(&self, runtime: &dyn Runtime, session: &str) -> Option<Reported>;
    /// A node mod connected; the number of its connection.
    fn connect(&self, runtime: &dyn Runtime, hello: Hello, at: Millis) -> u64;
    /// A node mod's report.
    fn report(&self, runtime: &dyn Runtime, envelope: Envelope, at: Millis);
    /// The connection `number` of `session` closed; true when it was the current one.
    fn disconnect(&self, runtime: &dyn Runtime, session: &str, number: u64) -> bool;
    fn set_peer(&self, runtime: &dyn Runtime, session: &str, pid: u32);
    fn connected(&self, runtime: &dyn Runtime, session: &str) -> bool;
    /// Whether the session's mod said it loaded: only Alondra's launches carry the node mod.
    fn is_node(&self, runtime: &dyn Runtime, session: &str) -> bool;
    /// The session started with a launch key, which only Alondra's own launches carry.
    fn started_with_a_launch_key(&self, runtime: &dyn Runtime, session: &str) -> bool;
    /// Wakes on every report.
    fn changes(&self, runtime: &dyn Runtime) -> tokio::sync::watch::Receiver<()>;
    /// The sessions that reported since `cursor`.
    fn change_cursor(&self, runtime: &dyn Runtime) -> Cursor;
    fn changes_since(&self, runtime: &dyn Runtime, cursor: &Cursor) -> Delta<String>;
    /// A message of `agent`'s host of `provider`, as its adapter reads it for the live view.
    fn host_said(&self, runtime: &dyn Runtime, provider: Provider, agent: &AgentId, message: &Value);
    /// `agent`'s host is gone, and with it everything it ran.
    fn host_ended(&self, runtime: &dyn Runtime, agent: &AgentId);
    /// What the live view of `agent`, adopted from a checkpoint, follows.
    fn restore_scope(&self, runtime: &dyn Runtime, agent: &AgentId, scope: alondra_provider_contract::LiveScope);
    /// What `session`'s host says it does, by thread; none for a node no host reports.
    fn threads(&self, runtime: &dyn Runtime, session: &str) -> Option<Vec<alondra_core::activity::Activity>>;
    /// Where the Agent SDK node `instance` of `provider` reports what it waits for.
    fn wait_file(&self, runtime: &dyn Runtime, provider: Provider, instance: &str) -> Option<PathBuf>;
    fn context_launched(&self, runtime: &dyn Runtime, task: &TaskId, kind: crate::sdk::StartKind);
    fn context_handed(&self, runtime: &dyn Runtime, task: &TaskId, at: Millis);
    /// What a host said of the size of `task`'s conversation; the first answer of a new host says
    /// what starting it wrote to the cache.
    fn context_observed(&self, runtime: &dyn Runtime, task: &TaskId, event: alondra_provider_contract::ContextEvent, at: Millis) -> Option<crate::sdk::SessionStart>;
    fn forget_context(&self, runtime: &dyn Runtime, task: &TaskId);
    fn last_request(&self, runtime: &dyn Runtime, task: &TaskId) -> Option<crate::sdk::LastRequest>;
    fn context_used(&self, runtime: &dyn Runtime, task: &TaskId) -> Option<crate::live_view::Used>;
    /// How far the contexts the tasks used changed, counted.
    fn contexts_version(&self, runtime: &dyn Runtime) -> u64;
    /// The tasks whose context changed since `cursor`.
    fn contexts_cursor(&self, runtime: &dyn Runtime) -> Cursor;
    fn contexts_since(&self, runtime: &dyn Runtime, cursor: &Cursor) -> Delta<TaskId>;
}

/// The registry's live reports.
pub fn of(registry: &crate::Registry) -> Arc<dyn LiveReports> {
    registry.port::<dyn LiveReports>().expect("engine-live gives the registry the live reports")
}
