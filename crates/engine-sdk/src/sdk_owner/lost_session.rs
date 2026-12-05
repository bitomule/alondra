//! Whether a task whose host ended resumes its session or goes on in a new one: the decision, from
//! what the provider answered about the saved conversation and what became of the new sessions
//! already tried for it. It starts nothing: asking the provider, starting a host and starting a new
//! session are its caller's work, so the same answers always give the same decision.

/// How long after a new session did not start the next one is tried.
pub(crate) const SECOND_START_AFTER_MS: i64 = 10_000;

/// How many new sessions in a row may not start before the task waits for the user.
pub(crate) const STARTS_BEFORE_CARD: u32 = 2;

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

/// What became of the card that said a new session did not start, for the last new session tried.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Card {
    /// None was raised for it.
    None,
    /// It waits for the user.
    Open,
    /// The user pressed «Try again» on it.
    TriedAgain,
}

/// The last new session tried for the lost conversation, which did not start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Failed {
    /// The change of session that tried it.
    pub transition: String,
    /// Which new session in a row it was, from 1.
    pub attempt: u32,
    /// When it was given up, when known.
    pub at: Option<i64>,
    pub reason: String,
    pub card: Card,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Next {
    /// The same session resumes, as before.
    Resume,
    /// A new session of the same provider, account and model goes on from the task's records:
    /// the `attempt`-th in a row.
    NewSession { attempt: u32 },
    /// Nothing starts before `at`, when the next new session is tried.
    WaitUntil { at: i64 },
    /// The task waits for the user on the card of a host that could not be resumed, saying why.
    Card { transition: String, reason: String },
}

/// What happens to a task whose host ended, now: `proof` is the provider's answer about the saved
/// conversation, and `failed` the last new session tried for it, when that one did not start and
/// none took the task's input since.
pub(crate) fn next(proof: Proof, failed: Option<&Failed>, now: i64) -> Next {
    if proof != Proof::Gone {
        return Next::Resume;
    }
    let Some(failed) = failed else { return Next::NewSession { attempt: 1 } };
    if failed.card == Card::TriedAgain {
        return Next::NewSession { attempt: 1 };
    }
    if failed.attempt >= STARTS_BEFORE_CARD {
        return Next::Card { transition: failed.transition.clone(), reason: failed.reason.clone() };
    }
    let at = failed.at.unwrap_or(now).saturating_add(SECOND_START_AFTER_MS);
    if now < at {
        return Next::WaitUntil { at };
    }
    Next::NewSession { attempt: failed.attempt + 1 }
}
