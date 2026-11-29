//! What each session's node mod reports (`plugin/hooks/register.ts`): that it loaded, its turns
//! and the tool it runs. Kept in
//! memory beside the hooks' live view; the domain never records it. The open connection the mod
//! holds (`alondra node connect`) is the node's liveness: a newer connection from the same
//! session replaces the older one, and only the current one closing makes the node unreachable.
//! A session binds to its launch by the key of the settings file the launch gave it
//! (`ALONDRA_DOMAIN_SETTINGS`), which its mod reports in `session.start`.
use crate::locks::Poisonable as _;
use crate::node_work::End;
use alondra_view_model::RunOutcome;
use alondra_core::{BackgroundItem, BackgroundKind, Millis, ToolInFlight};
use alondra_foundation::changes::{Changes, Cursor, Delta};
use serde::Deserialize;
use serde_json::Value;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;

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

pub use alondra_engine_ports::live_view::Answer;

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
    pub sdk: Option<crate::sdk_live::Readings>,
    pub codex: Option<crate::codex_live::Readings>,
    pub antigravity: Option<crate::antigravity_readings::Readings>,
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
        self.sdk.as_ref().and_then(crate::sdk_live::Readings::last_message).into_iter()
            .chain(self.answer.as_ref().map(|answer| (answer.text.as_str(), answer.at)))
            .filter(|(text, _)| !text.trim().is_empty())
            .max_by_key(|(_, at)| *at)
    }

    /// What the screens read of the report.
    pub fn reading(&self) -> alondra_engine_ports::live_view::SessionReading {
        alondra_engine_ports::live_view::SessionReading {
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

    /// What one report says of the session, but its start, which only `Reports` records.
    pub fn record(&mut self, report: Report, now: Millis) {
        match report {
            Report::SessionStart { .. } | Report::PromptSubmit { .. } => {}
            Report::SessionEnd => {
                self.ended = true;
                self.connection = None;
                self.tool = None;
                self.working_since = None;
                self.end_background(|_| true, RunOutcome::Stopped, now);
                self.background_known = true;
                self.work.ended(now);
            }
            Report::Model { model, agent_id: None } => self.model = Some(model),
            Report::Model { model, agent_id: Some(agent) } => self.work.agent_model(&agent, model),
            Report::TurnStart => self.working_since = Some(now),
            Report::TurnComplete { answer, aborted } => {
                self.working_since = None;
                self.tool = None;
                self.answer = Some(Answer { text: answer, at: now, aborted });
            }
            Report::ToolStart { tool, tool_use_id, input } => {
                let summary = crate::hook_text::tool_summary(Some(&tool), Some(&input));
                self.tool = Some(ToolInFlight { tool_use_id, name: tool, summary, since: now });
                self.call_shell_gone = 0;
            }
            Report::Background { tasks } => {
                let listed: Vec<_> = tasks.iter().map(|task| crate::node_work::Listed {
                    id: &task.id,
                    kind: &task.kind,
                    description: &task.description,
                    agent_type: task.agent_type.as_deref(),
                    name: task.name.as_deref(),
                }).collect();
                self.work.listed(&listed, now);
                self.background_known = true;
                self.end_background(|id| !tasks.iter().any(|task| task.id == id), RunOutcome::Finished, now);
                let known = std::mem::take(&mut self.background);
                self.background = tasks.into_iter().map(|task| {
                    let started_at = known.iter().find(|(id, _)| *id == task.id).map_or(now, |(_, item)| item.started_at);
                    let (kind, label) = match task.kind.as_str() {
                        "subagent" => (BackgroundKind::Agent, task.description),
                        "shell" => (BackgroundKind::Shell, task.command.unwrap_or(task.description)),
                        "workflow" => (BackgroundKind::Other, task.name.filter(|name| !name.is_empty()).unwrap_or(task.description)),
                        _ => (BackgroundKind::Other, task.description),
                    };
                    (task.id, BackgroundItem { kind, label: short_label(&label), started_at })
                }).collect();
            }
            Report::SubagentStart { id, description, kind, model } => {
                if !self.background.iter().any(|(known, _)| *known == id) {
                    let label = short_label(description.as_deref().unwrap_or("subagent"));
                    self.background.push((id.clone(), BackgroundItem { kind: BackgroundKind::Agent, label, started_at: now }));
                }
                self.work.agent_started(id, description, kind, model, now);
            }
            Report::SubagentEnd { id } => {
                self.background.retain(|(known, _)| *known != id);
                self.work.agent_finished(&id, RunOutcome::Finished, now);
            }
            Report::WorkflowStart { id, name, transcript_dir } => {
                if !self.background.iter().any(|(known, _)| *known == id) {
                    self.background.push((id.clone(), BackgroundItem { kind: BackgroundKind::Other, label: short_label(&name), started_at: now }));
                }
                self.work.workflow_started(id, name, transcript_dir, now);
            }
            Report::StepCreate(step) => self.work.step_created(step),
            Report::StepUpdate(step) => self.work.step_updated(step),
            Report::Steps { steps } => self.work.steps_listed(steps),
            Report::ShellStart { id, command } => {
                if !self.background.iter().any(|(known, _)| *known == id) {
                    self.background.push((id, BackgroundItem { kind: BackgroundKind::Shell, label: short_label(&command), started_at: now }));
                }
            }
            Report::ToolEnd { tool_use_id } => {
                if self.tool.as_ref().is_some_and(|tool| tool.tool_use_id == tool_use_id) {
                    self.tool = None;
                }
            }
        }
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

#[derive(Default)]
pub struct Reports {
    /// A holder that panics can leave it half-changed, so the daemon exits: `sdk_live::observe`
    /// takes a session's SDK readings out and puts them back only at the end, and `connect` sets
    /// many fields in a row.
    sessions: Mutex<HashMap<String, Reported>>,
    /// A holder that panics leaves it whole, so it is recovered: one insert or lookup.
    launches: Mutex<HashMap<String, String>>,
    connections: std::sync::atomic::AtomicU64,
    started: tokio::sync::Notify,
    pub changed: LiveChanges,
    changes: Changes<String>,
}

impl Reports {
    pub fn change_cursor(&self) -> Cursor {
        let _sessions = self.sessions.lock_or_exit("the node reports");
        self.changes.cursor()
    }

    pub fn changes_since(&self, cursor: &Cursor) -> Delta<String> {
        let _sessions = self.sessions.lock_or_exit("the node reports");
        self.changes.since(cursor)
    }

    pub fn apply(&self, envelope: Envelope, now: Millis) {
        self.apply_on(envelope, now);
        self.changed.publish();
    }

    fn apply_on(&self, Envelope { session_id, report }: Envelope, now: Millis) {
        let id = session_id.clone();
        let mut sessions = self.sessions.lock_or_exit("the node reports");
        let session = sessions.entry(session_id).or_default();
        session.last_event_at = Some(now);
        if let Report::SessionStart { version, cwd, launch_key } = report {
            if let Some(key) = launch_key {
                self.launches.lock_or_recover("the launch keys").insert(key, id.clone());
            }
            session.version = Some(version);
            session.cwd = cwd;
            session.started_at = Some(now);
            session.ended = false;
            self.changes.record(id);
            drop(sessions);
            self.started.notify_waiters();
            return;
        }
        session.record(report, now);
        self.changes.record(id);
    }

    /// What a node's Agent SDK host observed, as the SDK gave it, and the steps of the turn it
    /// ends. It never makes the node connected: only a mod's connection does.
    pub fn apply_sdk(&self, session_id: &str, message: &Value, now: Millis) -> Option<alondra_core::metrics::steps::StepCounts> {
        let mut sessions = self.sessions.lock_or_exit("the node reports");
        let session = sessions.entry(session_id.to_owned()).or_default();
        session.last_event_at = Some(now);
        let steps = crate::sdk_live::observe(session, message, now);
        self.changes.record(session_id.to_owned());
        drop(sessions);
        self.changed.publish();
        steps
    }

    pub fn apply_codex(&self, session_id: &str, message: &Value, now: Millis) {
        let mut sessions = self.sessions.lock_or_exit("the node reports");
        let session = sessions.entry(session_id.to_owned()).or_default();
        session.last_event_at = Some(now);
        crate::codex_live::observe(session, message, now);
        self.changes.record(session_id.to_owned());
        drop(sessions);
        self.changed.publish();
    }

    /// `observe` reads a host's message into the node's session, as `antigravity_live` does.
    pub fn apply_with(&self, session_id: &str, now: Millis, observe: impl FnOnce(&mut Reported, Millis)) {
        let mut sessions = self.sessions.lock_or_exit("the node reports");
        let session = sessions.entry(session_id.to_owned()).or_default();
        session.last_event_at = Some(now);
        observe(session, now);
        self.changes.record(session_id.to_owned());
        drop(sessions);
        self.changed.publish();
    }

    pub fn restore_codex_scope(&self,session_id:&str,scope:alondra_provider_contract::LiveScope,now:Millis){
        let mut sessions=self.sessions.lock_or_exit("the node reports");
        crate::codex_live::restore_scope(sessions.entry(session_id.to_owned()).or_default(),scope,now);
        self.changes.record(session_id.to_owned());
        drop(sessions);self.changed.publish();
    }

    /// The node's Agent SDK host is gone, and with it everything it ran.
    pub fn sdk_ended(&self, session_id: &str, now: Millis) {
        if let Some(session) = self.sessions.lock_or_exit("the node reports").get_mut(session_id) {
            crate::sdk_live::ended(session, now);
            crate::codex_live::ended(session, now);
            if let Some(readings) = session.antigravity.as_mut() {
                readings.end();
                session.working_since = None;
            }
            self.changes.record(session_id.to_owned());
        }
        self.changed.publish();
    }

    pub fn connect(&self, hello: Hello, now: Millis) -> u64 {
        let number = self.connections.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
        let mut sessions = self.sessions.lock_or_exit("the node reports");
        if let Some(key) = hello.launch_key {
            self.launches.lock_or_recover("the launch keys").insert(key, hello.session_id.clone());
        }
        let session = sessions.entry(hello.session_id.clone()).or_default();
        session.connection = Some(number);
        session.disconnected_at = None;
        session.ended = false;
        session.working_since = hello.working.then_some(now);
        session.last_event_at = Some(now);
        session.version = Some(hello.version);
        session.cwd = hello.cwd.or(session.cwd.take());
        session.started_at.get_or_insert(now);
        self.changes.record(hello.session_id);
        drop(sessions);
        self.started.notify_waiters();
        self.changed.publish();
        number
    }

    /// Only the connection the session holds now can lose it: one it replaced closing later
    /// changes nothing. True when this was the current connection.
    pub fn disconnect(&self, session_id: &str, number: u64) -> bool {
        let mut sessions = self.sessions.lock_or_exit("the node reports");
        match sessions.get_mut(session_id) {
            Some(session) if session.connection == Some(number) => {
                session.connection = None;
                session.disconnected_at = Some(alondra_core::now_millis());
                self.changes.record(session_id.to_owned());
                self.changed.publish();
                true
            }
            _ => false,
        }
    }

    pub fn set_peer(&self, session_id: &str, pid: u32) {
        let mut sessions = self.sessions.lock_or_exit("the node reports");
        let session = sessions.entry(session_id.to_owned()).or_default();
        if session.peer_pid != Some(pid) {
            session.peer_pid = Some(pid);
            self.changes.record(session_id.to_owned());
        }
    }

    pub fn set_shell_alive(&self, session_id: &str, alive: Option<bool>, now: Millis) {
        let changed = match self.sessions.lock_or_exit("the node reports").get_mut(session_id) {
            Some(session) => {
                let halted = session.halt();
                let after_call = session.tool.as_ref().is_some_and(|tool| now > tool.since);
                session.call_shell_gone = if alive == Some(false) && after_call { session.call_shell_gone.saturating_add(1) } else { 0 };
                let changed = session.shell_alive != alive || session.halt() != halted;
                session.shell_alive = alive;
                session.shell_looked_at = Some(now);
                self.changes.record(session_id.to_owned());
                changed
            }
            None => false,
        };
        if changed { self.changed.publish(); }
    }

    pub fn connected(&self, session_id: &str) -> bool {
        self.sessions.lock_or_exit("the node reports").get(session_id).is_some_and(|session| session.connection.is_some())
    }

    /// What a session whose mod loaded reports first, for tests that launch through a fake Claude.
    pub fn loaded_in(&self, session_id: &str) {
        self.loaded_for(session_id, None);
    }

    /// A fake Claude's launch whose mod loads: the session reports the key of the settings file
    /// the launch passed with `--settings`, as the real mod reports `ALONDRA_DOMAIN_SETTINGS`.
    pub fn loaded_by(&self, session_id: &str, launch_args: &[String]) {
        let settings = launch_args.windows(2).find(|pair| pair[0] == "--settings").expect("a launch passes --settings");
        let key = std::path::Path::new(&settings[1]).file_stem().and_then(|stem| stem.to_str()).expect("a settings file name");
        self.loaded_for(session_id, Some(key));
    }

    pub fn loaded_for(&self, session_id: &str, launch_key: Option<&str>) {
        let report = Report::SessionStart { version: "2.1.287".into(), cwd: None, launch_key: launch_key.map(str::to_owned) };
        self.apply(Envelope { session_id: session_id.into(), report }, alondra_core::now_millis());
    }

    /// The session started with a launch key, which only Alondra's own launches carry.
    pub fn started_with_a_launch_key(&self, session_id: &str) -> bool {
        self.launches.lock_or_recover("the launch keys").values().any(|session| session == session_id)
    }

    pub fn session(&self, session_id: &str) -> Option<Reported> {
        self.sessions.lock_or_exit("the node reports").get(session_id).cloned()
    }

    /// Whether the session's mod said it loaded: only Alondra's launches carry the node mod.
    pub fn is_node(&self, session_id: &str) -> bool {
        self.sessions.lock_or_exit("the node reports").get(session_id).is_some_and(|session| session.started_at.is_some())
    }

}


#[cfg(test)]
mod tests {
    use super::*;
    use alondra_foundation::changes::Changed;
    use serde_json::json;

    #[test]
    #[ignore = "run by a_read_after_a_panic_holding_the_node_reports_exits_the_daemon"]
    fn sessions_child() {
        if crate::locks::child_home().is_none() { return; }
        let reports = Reports::default();
        crate::locks::poison(&reports.sessions);
        let _ = reports.connected("s");
        unreachable!("the node reports were read while poisoned");
    }

    #[test]
    fn a_read_after_a_panic_holding_the_node_reports_exits_the_daemon() {
        let home = crate::test_support::Directory::new();
        crate::locks::assert_exited_for(&crate::locks::in_child("node_reports::tests::sessions_child", &home), "the node reports");
    }

    fn report(value: Value) -> Envelope {
        serde_json::from_value(value).unwrap()
    }

    fn hello(session: &str) -> Hello {
        serde_json::from_value(json!({"session_id": session, "version": "2.1.287", "cwd": "/work"})).unwrap()
    }

    fn changed(reports: &Reports, from: &Cursor, expected: &[&str]) -> Cursor {
        let delta = reports.changes_since(from);
        let Changed::Keys(keys) = delta.changed else { panic!("retained report changes must be incremental"); };
        assert_eq!(keys, expected.iter().map(|id| (*id).to_owned()).collect());
        delta.through
    }

    #[test]
    fn report_changes_survive_coalesced_notifications_for_independent_readers() {
        let reports = Reports::default();
        let slow = reports.change_cursor();
        let mut notification = reports.changed.subscribe();
        reports.connect(hello("a"), 1);
        let fast = changed(&reports, &slow, &["a"]);
        reports.connect(hello("b"), 2);
        reports.apply(report(json!({"session_id": "a", "event": "turn.start"})), 3);
        reports.apply(report(json!({"session_id": "b", "event": "session.end"})), 4);
        assert!(notification.has_changed().unwrap());
        notification.borrow_and_update();
        assert!(!notification.has_changed().unwrap(), "the existing watch coalesces the notifications");
        let fast = changed(&reports, &fast, &["a", "b"]);
        changed(&reports, &slow, &["a", "b"]);
        changed(&reports, &fast, &[]);
        assert_eq!(reports.session("a").unwrap().working_since, Some(3));
        assert!(reports.session("b").unwrap().ended);
    }

    #[test]
    fn every_report_source_records_its_session_before_publishing() {
        let reports = Reports::default();
        let mut cursor = reports.change_cursor();
        reports.apply(report(json!({"session_id": "mod", "event": "session.start", "version": "test"})), 1);
        cursor = changed(&reports, &cursor, &["mod"]);
        reports.apply_sdk("sdk", &json!({"type": "system", "subtype": "init", "model": "model"}), 2);
        cursor = changed(&reports, &cursor, &["sdk"]);
        reports.apply_codex("codex", &json!({"method": "alondra/threadReady", "params": {"threadId": "thread", "model": "model"}}), 3);
        cursor = changed(&reports, &cursor, &["codex"]);
        reports.restore_codex_scope("restored", alondra_provider_contract::LiveScope {
            thread: "thread".into(), turn: Some("turn".into()), model: Some("model".into()),
            model_turn: None, rerouted_turn: None, cwd: None,
        }, 4);
        cursor = changed(&reports, &cursor, &["restored"]);
        reports.sdk_ended("sdk", 5);
        cursor = changed(&reports, &cursor, &["sdk"]);
        reports.sdk_ended("absent", 6);
        cursor = changed(&reports, &cursor, &[]);
        reports.set_peer("peer", 42);
        cursor = changed(&reports, &cursor, &["peer"]);
        reports.set_peer("peer", 42);
        cursor = changed(&reports, &cursor, &[]);
        reports.set_shell_alive("peer", Some(false), 7);
        cursor = changed(&reports, &cursor, &["peer"]);
        reports.set_shell_alive("peer", Some(false), 8);
        cursor = changed(&reports, &cursor, &["peer"]);
        assert_eq!(reports.session("peer").unwrap().shell_looked_at, Some(8), "even an unchanged liveness answer has a new observation time");
        reports.set_shell_alive("absent", Some(false), 9);
        changed(&reports, &cursor, &[]);
    }

    #[test]
    fn a_replaced_connections_late_disconnect_has_no_change_or_notification() {
        let reports = Reports::default();
        let first = reports.connect(hello("session"), 1);
        let second = reports.connect(hello("session"), 2);
        let cursor = reports.change_cursor();
        let notification = reports.changed.subscribe();
        assert!(!reports.disconnect("session", first));
        changed(&reports, &cursor, &[]);
        assert!(!notification.has_changed().unwrap());
        assert!(reports.disconnect("session", second));
        changed(&reports, &cursor, &["session"]);
        assert!(notification.has_changed().unwrap());
        assert_eq!(reports.session("session").unwrap().connection, None);
    }

    #[test]
    fn a_report_replacement_between_selection_and_validation_is_not_missed() {
        let reports = Reports::default();
        reports.connect(hello("session"), 1);
        let cursor = reports.change_cursor();
        let selected = reports.session("session").unwrap();
        std::thread::scope(|scope| {
            let (write, begin) = std::sync::mpsc::channel();
            let (done, written) = std::sync::mpsc::channel();
            let reports = &reports;
            let writer = scope.spawn(move || {
                begin.recv().unwrap();
                reports.connect(hello("session"), 2);
                done.send(()).unwrap();
            });
            write.send(()).unwrap();
            written.recv().unwrap();
            let through = changed(reports, &cursor, &["session"]);
            assert_ne!(reports.session("session").unwrap().connection, selected.connection);
            changed(reports, &through, &[]);
            writer.join().unwrap();
        });
    }

    #[test]
    fn a_newer_connection_replaces_the_older_one_and_only_the_current_one_closing_counts() {
        let reports = Reports::default();
        let first = reports.connect(hello("s"), 1);
        let second = reports.connect(hello("s"), 2);
        assert_ne!(first, second);
        reports.disconnect("s", first);
        assert_eq!(reports.session("s").unwrap().connection, Some(second), "the replaced connection closing late changes nothing");
        assert!(!reports.session("s").unwrap().connection_lost());
        reports.disconnect("s", second);
        assert!(reports.session("s").unwrap().connection_lost(), "the current connection closed: the node is unreachable");
        reports.connect(hello("s"), 3);
        assert!(!reports.session("s").unwrap().connection_lost());
        reports.apply(report(json!({"session_id": "s", "event": "session.end"})), 4);
        assert!(!reports.session("s").unwrap().connection_lost(), "an ended session is not unreachable, it is gone");
    }

    #[test]
    fn turns_and_tools_become_what_the_node_does_and_said_last() {
        let reports = Reports::default();
        reports.apply(report(json!({"session_id": "s", "event": "session.start", "version": "2.1.287", "cwd": "/w"})), 1);
        reports.apply(report(json!({"session_id": "s", "event": "turn.start", "turn_id": "t"})), 2);
        reports.apply(report(json!({"session_id": "s", "event": "tool.start", "tool": "Bash", "tool_use_id": "u1",
            "input": {"command": "cargo test"}})), 3);
        let session = reports.session("s").unwrap();
        assert_eq!((session.version.as_deref(), session.working_since), (Some("2.1.287"), Some(2)));
        let tool = session.tool.unwrap();
        assert_eq!((tool.name.as_str(), tool.summary.as_deref(), tool.since), ("Bash", Some("cargo test"), 3));
        reports.apply(report(json!({"session_id": "s", "event": "tool.end", "tool_use_id": "other"})), 4);
        assert!(reports.session("s").unwrap().tool.is_some(), "another call ending leaves this one running");
        reports.apply(report(json!({"session_id": "s", "event": "tool.end", "tool_use_id": "u1"})), 5);
        assert!(reports.session("s").unwrap().tool.is_none());
        reports.apply(report(json!({"session_id": "s", "event": "turn.complete", "turn_id": "t", "answer": "Stopped.", "aborted": true})), 6);
        let session = reports.session("s").unwrap();
        assert_eq!(session.answer, Some(Answer { text: "Stopped.".into(), at: 6, aborted: true }));
        assert_eq!(session.working_since, None);
    }

    #[test]
    fn the_model_a_session_reports_is_the_one_it_keeps() {
        let reports = Reports::default();
        reports.apply_on(report(json!({"session_id": "s", "event": "model", "model": "claude-opus-5-5"})), 1);
        reports.apply_on(report(json!({"session_id": "s", "event": "model", "model": "claude-sonnet-5-5"})), 2);
        assert_eq!(reports.session("s").unwrap().model.as_deref(), Some("claude-sonnet-5-5"));
    }

    #[test]
    fn subagents_workflows_and_the_task_list_reported_by_the_mod_become_the_nodes_work() {
        use crate::node_work::StepStatus;
        let reports = Reports::default();
        let apply = |value: Value, at| reports.apply_on(report(value), at);
        apply(json!({"session_id": "s", "event": "model", "model": "claude-opus-5-5"}), 1);
        apply(json!({"session_id": "s", "event": "subagent.start", "id": "a1", "description": "Fix the parser",
            "type": "general-purpose", "model": "claude-sonnet-5"}), 2);
        apply(json!({"session_id": "s", "event": "model", "model": "claude-haiku-5", "agent_id": "a1"}), 3);
        apply(json!({"session_id": "s", "event": "workflow.start", "id": "w1", "name": "review-loop", "transcript_dir": "/tmp/w1"}), 4);
        apply(json!({"session_id": "s", "event": "step.create", "id": "1", "subject": "Read", "active_form": "Reading"}), 5);
        apply(json!({"session_id": "s", "event": "step.create", "id": "2", "subject": "Fix"}), 6);
        apply(json!({"session_id": "s", "event": "step.update", "id": "1", "status": "in_progress"}), 7);
        apply(json!({"session_id": "s", "event": "step.update", "id": "2", "status": "blocked_on_review"}), 8);
        let session = reports.session("s").unwrap();
        assert_eq!(session.model.as_deref(), Some("claude-opus-5-5"), "a subagent's model is not the main thread's");
        assert_eq!(session.work.agents[0].model.as_deref(), Some("claude-haiku-5"));
        assert_eq!(session.work.agents[0].kind.as_deref(), Some("general-purpose"));
        assert_eq!(session.work.workflows[0].name, "review-loop");
        assert_eq!(session.work.steps.iter().map(|step| step.status).collect::<Vec<_>>(), [StepStatus::InProgress, StepStatus::Pending]);
        assert_eq!(session.background.len(), 2, "a running workflow keeps the node busy like a subagent");

        apply(json!({"session_id": "s", "event": "subagent.end", "id": "a1"}), 9);
        apply(json!({"session_id": "s", "event": "steps", "steps": [
            {"id": "1", "subject": "Read", "status": "completed"}, {"id": "2", "subject": "Fix", "status": "completed"}]}), 10);
        apply(json!({"session_id": "s", "event": "background", "tasks": [
            {"id": "w1", "type": "workflow", "description": "Review", "name": "review-loop"}]}), 11);
        let session = reports.session("s").unwrap();
        assert_eq!(session.work.agents[0].end.map(|end| end.at), Some(9));
        assert_eq!(session.work.workflows[0].end.map(|end| end.at), None);
        assert_eq!(session.background[0].1.label, "review-loop");
        assert!(session.work.steps.iter().all(|step| step.status == StepStatus::Completed));

        apply(json!({"session_id": "s", "event": "background", "tasks": []}), 12);
        assert_eq!(reports.session("s").unwrap().work.workflows[0].end.map(|end| end.at), Some(12));
    }

    #[test]
    fn a_session_whose_mod_reports_a_launch_key_at_start_or_at_reconnection_is_alondras() {
        let reports = Reports::default();
        reports.apply(report(json!({"session_id": "other", "event": "session.start", "version": "2.1.287"})), 1);
        reports.apply(report(json!({"session_id": "real-session-id", "event": "session.start", "version": "2.1.287", "launch_key": "launch-1"})), 2);
        assert!(reports.started_with_a_launch_key("real-session-id") && !reports.started_with_a_launch_key("other"));
        let mut reconnected = hello("after-a-restart");
        reconnected.launch_key = Some("launch-3".into());
        reports.connect(reconnected, 3);
        assert!(reports.started_with_a_launch_key("after-a-restart"), "a connection carries the key too");
        assert!(reports.is_node("after-a-restart") && !reports.is_node("stranger"));
    }

    #[test]
    fn a_reconnection_says_whether_the_session_is_inside_a_turn() {
        let reports = Reports::default();
        let mut busy = hello("s");
        busy.working = true;
        reports.connect(busy, 5);
        assert_eq!(reports.session("s").unwrap().working_since, Some(5), "a daemon that restarted mid-turn learns it from the reconnection");
        reports.apply(report(json!({"session_id": "s", "event": "turn.complete", "turn_id": "t", "answer": "Done."})), 6);
        reports.connect(hello("s"), 7);
        assert_eq!(reports.session("s").unwrap().working_since, None);
    }

    const HOUR: Millis = 60 * 60 * 1000;

    #[test]
    fn a_quiet_turn_or_a_quiet_call_works_for_two_days() {
        let reports = Reports::default();
        reports.connect(hello("s"), 0);
        reports.apply(report(json!({"session_id": "s", "event": "turn.start", "turn_id": "t"})), 1);
        let session = || reports.session("s").unwrap();
        assert_eq!((session().activity(), session().halt()), (Activity::Working, None), "a turn with nothing reported for two days still runs");
        reports.apply(report(json!({"session_id": "s", "event": "tool.start", "tool": "mcp__x__deploy", "tool_use_id": "u"})), 2);
        assert_eq!(session().activity(), Activity::Working, "a call runs until it, its timeout or Claude ends it");
        reports.apply(report(json!({"session_id": "s", "event": "tool.end", "tool_use_id": "u"})), 48 * HOUR);
        reports.apply(report(json!({"session_id": "s", "event": "turn.complete", "turn_id": "t", "answer": "Done."})), 48 * HOUR + 1);
        assert_eq!(session().activity(), Activity::Idle);
    }

    /// A closed connection is not a halt: `node_revival` brings the node back, and the node
    /// keeps its last factual state meanwhile.
    #[test]
    fn the_connection_closing_mid_turn_stops_nothing_by_itself() {
        let reports = Reports::default();
        let first = reports.connect(hello("s"), 0);
        reports.apply(report(json!({"session_id": "s", "event": "turn.start", "turn_id": "t"})), 1);
        reports.disconnect("s", first);
        let session = reports.session("s").unwrap();
        assert!(session.connection_lost());
        assert_eq!((session.activity(), session.halt()), (Activity::Working, None));
    }

    #[test]
    fn a_foreground_build_works_and_halts_only_once_two_looks_find_its_shell_gone() {
        let reports = Reports::default();
        reports.connect(hello("s"), 0);
        reports.apply(report(json!({"session_id": "s", "event": "turn.start", "turn_id": "t"})), 1);
        reports.apply(report(json!({"session_id": "s", "event": "tool.start", "tool": "Bash", "tool_use_id": "u", "input": {"command": "bazel test //..."}})), 2);
        let session = || reports.session("s").unwrap();
        reports.set_shell_alive("s", Some(true), 3);
        assert_eq!(session().activity(), Activity::Working, "its shell is alive");
        reports.set_shell_alive("s", Some(false), 4);
        assert_eq!(session().activity(), Activity::Working, "one look may race the call's own end");
        reports.set_shell_alive("s", None, 5);
        reports.set_shell_alive("s", Some(false), 6);
        assert_eq!(session().activity(), Activity::Working, "the looks in a row start again after one that saw nothing");
        reports.set_shell_alive("s", Some(false), 7);
        assert_eq!((session().activity(), session().halt()), (Activity::Working, Some(Halt::ShellGone)), "the call never ends: its shell is gone");
        reports.apply(report(json!({"session_id": "s", "event": "tool.start", "tool": "Bash", "tool_use_id": "v"})), 8);
        assert_eq!(session().halt(), None, "a new call starts its own looks");
        reports.apply(report(json!({"session_id": "s", "event": "tool.start", "tool": "Read", "tool_use_id": "w"})), 9);
        reports.set_shell_alive("s", Some(false), 10);
        reports.set_shell_alive("s", Some(false), 11);
        assert_eq!(session().halt(), None, "only a Bash call waits on a shell");
    }

    #[test]
    fn a_live_background_shell_is_working_and_a_dead_one_ends_without_stalling_anything() {
        let reports = Reports::default();
        reports.connect(hello("s"), 0);
        reports.apply(report(json!({"session_id": "s", "event": "shell.start", "id": "b", "command": "musts run bazel-test-root"})), 1);
        let session = || reports.session("s").unwrap();
        reports.set_shell_alive("s", Some(true), 3);
        assert_eq!(session().activity(), Activity::Working, "a wait on a live shell is work");
        reports.set_shell_alive("s", Some(false), 4);
        reports.set_shell_alive("s", Some(false), 5);
        assert_eq!(session().activity(), Activity::Idle, "its shell is gone and no turn runs");
        assert!(session().background.iter().all(|(_, item)| session().shell_end(item) == Some(End { at: 5, outcome: RunOutcome::Finished })),
            "a look after it started found its shell gone: it ended then");
    }

    /// The user's rule, 15 October: what a node does (working or idle), what stopped
    /// it, and whether its own work is over follow from what the mod reported, its connection and
    /// what the looks at its processes saw, in their order, never from how long any of
    /// it has run. The same 256 generated histories on a clock that moves a millisecond a fact and
    /// on one that moves up to two days give the same answers.
    #[test]
    fn the_same_facts_on_any_clock_give_the_same_states() {
        let mut seed: u64 = 0x9E37_79B9_7F4A_7C15;
        let mut next = move |below: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % below
        };
        let ids = ["b1", "b2", "sub", "w1", "m1"];
        let kind = |id: &str| match id {
            "b1" | "b2" => ("shell", "command"),
            "sub" => ("subagent", "description"),
            "w1" => ("workflow", "name"),
            _ => ("monitor", "description"),
        };
        for run in 0..256 {
            let facts: Vec<Value> = (0..1 + next(40)).map(|_| {
                let id = ids[next(ids.len() as u64) as usize];
                match next(16) {
                    0 => {
                        let listed: Vec<Value> = ids.iter().filter(|_| next(2) == 0).map(|id| {
                            let (kind, field) = kind(id);
                            json!({"id": id, "type": kind, field: format!("{id} work")})
                        }).collect();
                        json!({"event": "background", "tasks": listed})
                    }
                    1 => json!({"event": "shell.start", "id": id, "command": "sleep 99999"}),
                    2 => json!({"event": "subagent.start", "id": id, "description": "explore"}),
                    3 => json!({"event": "subagent.end", "id": id}),
                    4 => json!({"event": "workflow.start", "id": id, "name": "review"}),
                    5 => json!({"event": "session.end"}),
                    6 => json!({"event": "turn.start"}),
                    7 => json!({"event": "turn.complete", "answer": "Done."}),
                    8 => {
                        let tool = ["Bash", "Read"][next(2) as usize];
                        json!({"event": "tool.start", "tool": tool, "tool_use_id": id})
                    }
                    9 => json!({"event": "tool.end", "tool_use_id": id}),
                    10 => json!({"connect": next(2) == 0}),
                    11 => json!({"disconnect": true}),
                    _ => {
                        let alive = [Some(true), Some(false), None][next(3) as usize];
                        json!({"look": alive})
                    }
                }
            }).collect();
            let gaps: Vec<Millis> = (0..facts.len()).map(|_| 1 + next(48 * HOUR as u64) as Millis).collect();
            let (fast, slow) = (Reports::default(), Reports::default());
            let (mut fast_now, mut slow_now) = (0, 0);
            let mut connections = [fast.connect(hello("s"), fast_now), slow.connect(hello("s"), slow_now)];
            for (fact, gap) in facts.iter().zip(&gaps) {
                fast_now += 1;
                slow_now += gap;
                for (index, (reports, now)) in [(&fast, fast_now), (&slow, slow_now)].into_iter().enumerate() {
                    if let Some(alive) = fact.get("look") {
                        reports.set_shell_alive("s", alive.as_bool(), now);
                    } else if let Some(working) = fact.get("connect") {
                        let mut again = hello("s");
                        again.working = working.as_bool().unwrap();
                        connections[index] = reports.connect(again, now);
                    } else if fact.get("disconnect").is_some() {
                        reports.disconnect("s", connections[index]);
                    } else {
                        let mut fact = fact.clone();
                        fact["session_id"] = json!("s");
                        reports.apply(report(fact), now);
                    }
                }
                let said = |reports: &Reports| {
                    let session = reports.session("s").unwrap();
                    let items: Vec<(String, BackgroundKind, Option<RunOutcome>)> = session.background.iter()
                        .map(|(id, item)| (id.clone(), item.kind, session.shell_end(item).map(|end| end.outcome))).collect();
                    let ended: Vec<(String, RunOutcome)> = session.work.ended_tasks.iter().map(|task| (task.item.label.clone(), task.end.outcome)).collect();
                    (session.activity(), session.halt(), session.work_gone(), items, ended)
                };
                assert_eq!(said(&fast), said(&slow), "run {run}, after {fact}");
            }
        }
    }
}
