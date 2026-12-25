//! The programs of the user's that Alondra runs and can update, and how each one can be installed.
// implements: program-updates
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Program {
    #[serde(rename = "claude")]
    ClaudeCode,
    #[serde(rename = "codex")]
    Codex,
    #[serde(rename = "antigravity")]
    Antigravity,
}

impl Program {
    pub const ALL: [Program; 3] = [Program::ClaudeCode, Program::Codex, Program::Antigravity];

    /// The name on the wire, on disk and in the catalog.
    pub fn id(self) -> &'static str {
        match self {
            Self::ClaudeCode => "claude",
            Self::Codex => "codex",
            Self::Antigravity => "antigravity",
        }
    }

    pub fn parse(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|program| program.id() == id)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::ClaudeCode => "Claude Code",
            Self::Codex => "Codex",
            Self::Antigravity => "Antigravity",
        }
    }

    /// The command looked for on the PATH.
    pub fn command(self) -> &'static str {
        match self {
            Self::ClaudeCode => "claude",
            Self::Codex => "codex",
            Self::Antigravity => "agy",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Install {
    /// The maker's own installer.
    Own,
    Npm,
    Cask { name: String, brew: PathBuf },
    /// A launcher of the user's own, or an install Alondra does not know.
    Unknown,
}

impl Install {
    /// Whether updating overwrites the program in use instead of putting the new version beside it.
    pub fn replaces_in_use(&self, program: Program) -> bool {
        match self {
            Self::Own => program == Program::Antigravity,
            Self::Npm | Self::Cask { .. } => true,
            Self::Unknown => false,
        }
    }
}

/// The release channel of Claude Code; the other programs only have `Latest`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Channel {
    #[default]
    Latest,
    Stable,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arch {
    AppleSilicon,
    Intel,
}

/// How a run of an updater ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ran {
    Succeeded,
    /// With what it printed.
    Failed(String),
    TimedOut,
}
