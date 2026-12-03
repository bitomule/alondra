//! GitHub's API limits as GitHub last reported them: until a spent one resets, no call of its API
//! leaves the Mac, and each answers at once with the limit and when it resets.
use alondra_engine_ports::github::{GhFailure, HttpAnswer, now_secs, utc_minute};
use std::sync::Mutex;

/// The two limits GitHub keeps for an account: GraphQL points, and REST requests apart from them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Api {
    GraphQl,
    Rest,
}

impl Api {
    fn index(self) -> usize {
        match self {
            Self::GraphQl => 0,
            Self::Rest => 1,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::GraphQl => "GraphQL",
            Self::Rest => "REST",
        }
    }
}

/// How long a limit GitHub reports spent without saying when it resets stays spent.
const UNTIMED_WAIT_SECS: u64 = 60;

/// When each limit resets, while GitHub reports it spent.
#[derive(Debug, Default)]
pub struct Limits(Mutex<[Option<u64>; 2]>);

impl Limits {
    /// When `api`'s spent limit resets, while it has not.
    pub fn spent(&self, api: Api) -> Option<u64> {
        let mut spent = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let slot = &mut spent[api.index()];
        match *slot {
            Some(reset) if now_secs() < reset => Some(reset),
            _ => {
                *slot = None;
                None
            }
        }
    }

    /// The failure a call of `api` answers with while its limit is spent.
    pub fn refusal(&self, api: Api) -> Option<GhFailure> {
        self.spent(api).map(|reset| refused(api, reset))
    }

    /// What GitHub's answer to a call of `api` says of its limit: refused for it, or the last call
    /// left (`X-Ratelimit-Remaining: 0`). Either keeps further calls until the reset GitHub gives.
    pub fn note(&self, api: Api, answer: &HttpAnswer) {
        if answer.limited() || answer.exhausted() {
            let now = now_secs();
            self.spend(api, answer.resets_at(now).unwrap_or(now + UNTIMED_WAIT_SECS));
        }
    }

    /// A call of `api` failed for its spent limit.
    pub fn note_failure(&self, api: Api, failure: &GhFailure) {
        if failure.rate_limited() {
            self.spend(api, failure.resets_at().unwrap_or_else(|| now_secs() + UNTIMED_WAIT_SECS));
        }
    }

    fn spend(&self, api: Api, reset: u64) {
        let mut spent = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let slot = &mut spent[api.index()];
        *slot = Some(slot.map_or(reset, |known| known.max(reset)));
    }
}

/// GitHub's spent limit of `api`, which resets at `reset`.
pub fn refused(api: Api, reset: u64) -> GhFailure {
    GhFailure::RateLimited(format!("GitHub's {} API limit is spent until {}", api.name(), utc_minute(reset)), Some(reset))
}

/// The limit that resets first of two failures for a spent limit, so a wait ends as soon as either
/// API answers again.
pub fn sooner(first: GhFailure, second: GhFailure) -> GhFailure {
    match (first.resets_at(), second.resets_at()) {
        (Some(a), Some(b)) if b < a => second,
        (None, Some(_)) => second,
        _ => first,
    }
}

#[cfg(test)]
#[path = "limit_tests.rs"]
mod tests;
