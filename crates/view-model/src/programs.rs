//! What the "Programs" screen of Settings is built from.
// implements: settings-screen
use alondra_core::program_updates::Program;
use serde::{Deserialize, Serialize};

pub const PROGRAMS_KEY: &str = "programs";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProgramAction {
    Update,
    Cancel,
    Retry,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProgramRow {
    pub program: Program,
    /// Already in the reader's language, as are the notes.
    pub text: String,
    pub notes: Vec<String>,
    pub action: Option<ProgramAction>,
    /// The versions `text` does not name.
    #[serde(default)]
    pub versions: Option<String>,
    #[serde(default)]
    pub finished_minutes_ago: Option<i64>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ProgramsSnapshot {
    pub automatic: bool,
    pub checking: bool,
    pub checked_minutes_ago: Option<i64>,
    /// The installed ones only.
    pub programs: Vec<ProgramRow>,
}
