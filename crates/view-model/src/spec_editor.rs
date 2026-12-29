// implements: view-protocol
//! What the daemon and a client with the editor of Probata spec files say to each other besides
//! views: the texts of the spec files, sent in parts, and what a saved command asks to open.
use crate::{Link, LocalLink};
use serde::{Deserialize, Serialize};

/// The Probata a program of this version links.
pub const PROBATA_VERSION: &str = "0.11.0";

/// The key of the preview of the user's edit of the specs of `task`.
pub fn preview_key(task: &str) -> String {
    format!("task_specs:{task}:preview")
}

pub fn preview_task(key: &str) -> Option<&str> {
    key.strip_prefix("task_specs:")?.strip_suffix(":preview")
}

/// The key that serves the part `part`, counted from 0, of the spec files of `task`. The path of
/// the file asked for goes as its `focus` parameter.
pub fn files_key(task: &str, part: usize) -> String {
    format!("task_specs:{task}:files:{part}")
}

/// The task and the part a key of spec files names.
pub fn files_of_key(key: &str) -> Option<(&str, usize)> {
    let (task, part) = key.strip_prefix("task_specs:")?.split_once(":files:")?;
    Some((task, part.parse().ok()?))
}

/// Whether following `link` needs the editor.
pub fn is_editor_link(link: &Link) -> bool {
    match link {
        Link::Local { local: LocalLink::SpecEditor { .. } } => true,
        Link::View { key } => preview_task(key.split('?').next().unwrap_or(key)).is_some(),
        _ => false,
    }
}

/// One part of the spec files of a task as they are now, the file asked for in the first.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpecFilesPart {
    pub protocol: u32,
    pub data_epoch: String,
    pub task: String,
    pub part: usize,
    pub parts: usize,
    /// The version of the user's edit, `None` without one: what a save says it was made over.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edit_version: Option<u64>,
    pub probata: String,
    /// The folder of the specs, such as `specs`.
    pub specs_dir: String,
    /// The task has ended: its specs are only read.
    #[serde(default)]
    pub read_only: bool,
    pub files: Vec<SpecFileText>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpecFileText {
    pub path: String,
    /// The text of the user's edit, else the proposed one, else the commit's.
    pub text: String,
    /// The fingerprint of the text the edit started from, else of the text of the task's specs: a
    /// save sends it back as its `from`.
    pub from: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub edited: bool,
    /// The file of the task's specs changed since the edit began.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stale: bool,
    /// The edit takes the file out: `text` is empty.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub removed: bool,
}

/// What the client opens after a command of a map node changed the edit. The reply to the action
/// carries it as `open`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SpecOpen {
    Editor { path: String, line: u32 },
    /// The preview of the edit, on the node of that id.
    Preview { node: String },
}
