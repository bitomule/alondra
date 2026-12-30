// implements: edit-notice
//! The notice of the rules of what an agent changed, and what is kept to say it once.
use crate::clashes::Clashed;
use anyhow::Result;
use serde::Deserialize;
use serde_json::Value;
use std::path::{Path, PathBuf};

/// What a host says about one of its sessions.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum NoticeEvent {
    /// The session opened in `cwd`: what is changed there already is not its agent's.
    Started,
    /// The edit tool changed these files.
    Edited { files: Vec<PathBuf> },
    /// A shell command ended in `cwd`.
    Ran,
    /// The agent's conversation was summed up: it may have lost what it was told.
    Compacted,
    /// The notice of what was held for later.
    Collect,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Asked {
    #[serde(flatten)]
    pub event: NoticeEvent,
    /// The subagent the event is of; none for the session's main agent.
    #[serde(default)]
    pub agent: Option<String>,
    pub cwd: PathBuf,
    /// The provider takes no text now: the changes are kept until it collects.
    #[serde(default)]
    pub later: bool,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Answer {
    pub notice: Option<String>,
    /// One line for the log when no notice could be made.
    pub problem: Option<String>,
}

/// Whose notices a call is about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Session {
    pub session: String,
    pub task: String,
}

/// What Alondra keeps between calls, so that a restart repeats nothing.
pub trait NoticeLog: Send + Sync {
    /// The parts `agent` was told and still remembers.
    fn known(&self, session: &str, agent: &str) -> Result<Vec<String>>;
    /// Records `components` as told to `agent`, and answers the ones no earlier call recorded.
    fn claim(&self, session: &Session, agent: &str, components: &[String]) -> Result<Vec<String>>;
    /// Forgets the parts and the clashes `agent` was told.
    fn forget(&self, session: &str, agent: &str) -> Result<()>;
    /// The clashes `agent` was told and still remembers.
    fn clashes_known(&self, session: &str, agent: &str) -> Result<Vec<Clashed>>;
    /// Records `clashes` as told to `agent`, and answers the ones no earlier call recorded.
    fn claim_clashes(&self, session: &Session, agent: &str, clashes: &[Clashed]) -> Result<Vec<Clashed>>;
    fn checkout(&self, session: &str, root: &str) -> Result<Option<String>>;
    fn save_checkout(&self, session: &str, root: &str, state: &str) -> Result<()>;
}

/// What an agent asks to read in full.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DetailQuery {
    #[serde(default)]
    pub file: Option<String>,
    #[serde(default)]
    pub rule: Option<String>,
    #[serde(default)]
    pub next: Option<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct DetailRefused {
    pub code: &'static str,
    pub message: String,
}

pub trait EditNotices: Send + Sync {
    /// Waits at most a few seconds: an agent is never held back by its notice.
    fn notice(&self, session: &Session, asked: Asked, log: std::sync::Arc<dyn NoticeLog>) -> Answer;
    /// The detail of a file or a rule of the specs of the worktrees of a task; `own` is its main one.
    fn detail(&self, own: &Path, worktrees: &[PathBuf], query: &DetailQuery) -> Result<Value, DetailRefused>;
}
