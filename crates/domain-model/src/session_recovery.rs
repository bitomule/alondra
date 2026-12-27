// implements: session-recovery
//! Why a task goes on in a new session instead of resuming the one it had, and how a launch
//! decides it. The decision and its causes are records; reading the disk and running git is the
//! caller's.
use alondra_core::claude_account::MissingHistory;
use serde::{Deserialize, Serialize};

/// Why a new session took a task over. The first four are the causes stored before this type
/// existed, and read back as they were written.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FreshSessionCause {
    /// The profile's folder does not exist.
    ProfileFolderMissing,
    /// The profile's folder was created after the session's execution last changed.
    ProfileRecreated,
    /// The account keeps its sessions in a folder of its own instead of the shared one.
    ProfileNotShared,
    /// Claude Code's transcript of the session is not where Claude looks for it.
    TranscriptDeleted,
    /// The task's work folder was deleted and Alondra made it again from the task's branch.
    WorktreeRecreatedFromBranch,
    /// The task's work folder and its branch were deleted and Alondra made it again from `base`.
    WorktreeRecreatedFromBase { base: String },
    /// Claude did not start in the hosts that resumed the session.
    ResumedSessionNeverStarted,
    /// Alondra refused to launch a host that resumed the session, for `cause`.
    HostLaunchRefused { cause: RefusedLaunchCause },
    /// The account no longer offers the model the session ran, and another was chosen for the task.
    ModelReplaced,
}

/// Why Alondra refused to start a host before its process ran: the startup data it would hand
/// the host fails a check every launch with the same session fails again.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RefusedLaunchCause {
    /// The startup data exceeds 64 KiB.
    StartupDataTooLarge,
    StartupDataEmpty,
}

impl RefusedLaunchCause {
    pub fn key(self) -> &'static str {
        match self {
            Self::StartupDataTooLarge => "startup_data_too_large",
            Self::StartupDataEmpty => "startup_data_empty",
        }
    }
}

impl From<MissingHistory> for FreshSessionCause {
    fn from(cause: MissingHistory) -> Self {
        match cause {
            MissingHistory::ProfileFolderMissing => Self::ProfileFolderMissing,
            MissingHistory::ProfileRecreated => Self::ProfileRecreated,
            MissingHistory::ProfileNotShared => Self::ProfileNotShared,
            MissingHistory::TranscriptDeleted => Self::TranscriptDeleted,
        }
    }
}

impl FreshSessionCause {
    pub fn key(&self) -> &'static str {
        match self {
            Self::ProfileFolderMissing => "profile_folder_missing",
            Self::ProfileRecreated => "profile_recreated",
            Self::ProfileNotShared => "profile_not_shared",
            Self::TranscriptDeleted => "transcript_deleted",
            Self::WorktreeRecreatedFromBranch => "worktree_recreated_from_branch",
            Self::WorktreeRecreatedFromBase { .. } => "worktree_recreated_from_base",
            Self::ResumedSessionNeverStarted => "resumed_session_never_started",
            Self::HostLaunchRefused { .. } => "host_launch_refused",
            Self::ModelReplaced => "model_replaced",
        }
    }

    /// Whether the cause is the loss of the task's work folder, which a launch recreated.
    pub fn recreated_the_folder(&self) -> bool {
        matches!(self, Self::WorktreeRecreatedFromBranch | Self::WorktreeRecreatedFromBase { .. })
    }
}

/// A new session asked for in place of the session of `conversation`, because that session cannot
/// open, and cancelled before any host started in it: the session still cannot open, so a later
/// launch asks again for a new one with the same cause, whatever the disk shows by then.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CancelledNewSession {
    pub conversation: String,
    pub cause: FreshSessionCause,
}

/// What a launch does with the session of a task, decided from facts it read before any host
/// started.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LaunchDecision {
    /// The folder and the transcript are there: the host resumes the session.
    Resume,
    /// The session cannot open: a new one takes the task over, with the handover.
    Fresh(FreshSessionCause),
}

/// The facts a launch reads before it decides.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LaunchFacts {
    /// The task has a session that a host would resume.
    pub has_session: bool,
    /// What recreating the task's folder did, when it was missing.
    pub recreated: Option<FreshSessionCause>,
    /// Claude Code's transcript of the session is where Claude looks for it.
    pub transcript_found: bool,
    /// The cause of a new session asked for in place of this session and cancelled before it started.
    pub cancelled: Option<FreshSessionCause>,
    /// The hosts that resumed this session failed in a row, and a new one is due.
    pub never_started: bool,
}

impl LaunchFacts {
    pub fn decision(&self) -> LaunchDecision {
        if let Some(cause) = &self.recreated {
            return LaunchDecision::Fresh(cause.clone());
        }
        if let (true, Some(cause)) = (self.has_session, &self.cancelled) {
            return LaunchDecision::Fresh(cause.clone());
        }
        if self.has_session && !self.transcript_found {
            return LaunchDecision::Fresh(FreshSessionCause::TranscriptDeleted);
        }
        if self.has_session && self.never_started {
            return LaunchDecision::Fresh(FreshSessionCause::ResumedSessionNeverStarted);
        }
        LaunchDecision::Resume
    }
}

/// Why a task has no host and cannot be given one by trying the same thing again.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HostLostCause {
    /// Claude did not start in the hosts of a new session either, on the account named `account`.
    SessionNeverStarts { account: String },
    /// Git could not make the task's work folder again; `git` is what it said.
    WorktreeUnrecoverable { git: String },
    /// The new session asked for because the task's session cannot open was cancelled before any host started.
    NewSessionCancelled,
    /// Alondra refused to launch the host of the new session too, for `cause`, as it refused the
    /// host of the session that new one replaced.
    LaunchRefusedAnew { cause: RefusedLaunchCause },
    /// The account no longer offers the model or effort of the task, so no new session can be
    /// prepared until its catalog, the task's account or its model changes.
    ModelUnavailable,
    /// As many new sessions in a row as Alondra starts could not go on, so it starts no other.
    NewSessionsRanOut,
}

/// The option of the card of a session that never starts that moves the task to the account the
/// rest of the id names.
pub const MOVE_TO_PREFIX: &str = "move_to:";
