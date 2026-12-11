//! What the provider of a task answered, before a host resumes its session, about the saved
//! conversation of that session: Codex about the thread's rollout, agy about the sessions it keeps.
//! Claude's transcript is the launch check's own fact (`session_recovery`). Asking the provider is
//! its caller's work, so the same answer always gives the same decision.

/// What the provider answered about the saved conversation of the session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Proof {
    /// It proved the conversation is there.
    Kept,
    /// Its own store answered that the conversation is no longer there.
    Gone,
    /// Asking it failed, so nothing is known of the conversation.
    Unknown,
}

impl Proof {
    /// Whether no host may resume the session: only an answer that it is gone says so. A provider
    /// that cannot tell leaves the session to resume as before.
    pub(crate) fn gone(self) -> bool {
        self == Self::Gone
    }
}
