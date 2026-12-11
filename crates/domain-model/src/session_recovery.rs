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
    /// Claude did not start in the hosts that resumed the session: recorded by an earlier version,
    /// which counted them, and read back as it was written.
    ResumedSessionNeverStarted,
    /// The task's provider answered that it no longer holds the saved conversation of the session.
    ConversationGone,
    /// The provider refused to resume the session, with `cause`.
    SessionRefused { cause: StartupCause },
    /// The host that resumed the session ended before it opened without a cause from its provider:
    /// `cause` is its exit status or signal.
    ResumedSessionEndedWithoutCause { cause: StartupCause },
}

/// What a host that ended before its session opened ended with: what its provider said, or when it
/// said nothing, how its process ended.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum StartupCause {
    /// The startup failure reason Claude's SDK gave.
    ProviderReason { reason: String },
    /// The JSON-RPC error code the provider answered the resume with.
    ProviderError { code: i64 },
    /// The host's process exited with `code`.
    ExitStatus { code: i32 },
    /// The host's process was ended by `signal`.
    Signal { signal: i32 },
}

impl StartupCause {
    /// Whether the provider said nothing of why: only the process's end is known.
    pub fn without_provider_cause(&self) -> bool {
        matches!(self, Self::ExitStatus { .. } | Self::Signal { .. })
    }
}

/// What follows a host that ended before its session opened, decided on its cause alone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StartupPath {
    /// The provider refused to resume the session: a new session with the handover, without a card.
    SessionRefused,
    /// The work folder is unavailable: the launch check runs again and recreates it.
    WorkFolder,
    /// The user fixes the cause outside Alondra: a card that names it and offers "Try again".
    OutsideAlondra,
    /// The provider gave no cause: a resumed session goes on in a new one, a new session stops on a
    /// card with the process's end and another way out.
    WithoutCause,
}

/// Claude's startup failure reasons for a session Claude will not resume, whatever is tried.
pub const SESSION_REFUSED_REASONS: [&str; 3] = ["session_held_by_background", "worktree_resume_refused", "worktree_unverified"];

/// Claude's startup failure reason for a work folder it cannot use.
pub const WORK_FOLDER_REASON: &str = "cwd_unavailable";

impl StartupCause {
    pub fn path(&self) -> StartupPath {
        match self {
            Self::ProviderReason { reason } if SESSION_REFUSED_REASONS.contains(&reason.as_str()) => StartupPath::SessionRefused,
            Self::ProviderReason { reason } if reason == WORK_FOLDER_REASON => StartupPath::WorkFolder,
            Self::ProviderReason { .. } => StartupPath::OutsideAlondra,
            Self::ProviderError { .. } => StartupPath::SessionRefused,
            Self::ExitStatus { .. } | Self::Signal { .. } => StartupPath::WithoutCause,
        }
    }
}

impl std::fmt::Display for StartupCause {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ProviderReason { reason } => write!(f, "provider reason {reason}"),
            Self::ProviderError { code } => write!(f, "provider error {code}"),
            Self::ExitStatus { code } => write!(f, "exit status {code}"),
            Self::Signal { signal } => write!(f, "signal {signal}"),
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
            Self::ConversationGone => "conversation_gone",
            Self::SessionRefused { .. } => "session_refused",
            Self::ResumedSessionEndedWithoutCause { .. } => "resumed_session_ended_without_cause",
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
    /// The task's provider answered that it no longer holds the saved conversation of the session.
    pub conversation_gone: bool,
    /// The cause of a new session asked for in place of this session and cancelled before it started.
    pub cancelled: Option<FreshSessionCause>,
}

impl LaunchFacts {
    pub fn decision(&self) -> LaunchDecision {
        if let Some(cause) = &self.recreated {
            return LaunchDecision::Fresh(cause.clone());
        }
        if let (true, Some(cause)) = (self.has_session, &self.cancelled) {
            return LaunchDecision::Fresh(cause.clone());
        }
        if self.has_session && self.conversation_gone {
            return LaunchDecision::Fresh(FreshSessionCause::ConversationGone);
        }
        if self.has_session && !self.transcript_found {
            return LaunchDecision::Fresh(FreshSessionCause::TranscriptDeleted);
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
    /// A new session's host ended before the session opened without a cause from its provider, on
    /// the account named `account`: `cause` is its exit status or signal.
    NewSessionEndedWithoutCause { account: String, cause: StartupCause },
    /// The provider does not start for `reason`, which the user fixes outside Alondra.
    DoesNotStart { reason: String },
}

/// Hosts in a row an earlier version let end before Claude said anything, in each of two sessions,
/// before its card «Claude does not start even in a new session», whose text still names them. No
/// host is counted any more: the cause a host ends with decides.
pub const SILENT_HOSTS_IN_A_ROW: usize = 4;

/// The option of the card of a new session that does not open that moves the task to the account the
/// rest of the id names.
pub const MOVE_TO_PREFIX: &str = "move_to:";
