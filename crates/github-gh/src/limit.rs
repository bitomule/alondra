//! GitHub's API limits as each host last reported them: until a spent one resets, no call of its
//! API to that host leaves the Mac, and each answers at once with the limit and when it resets.
use alondra_engine_ports::github::{GhFailure, HttpAnswer, now_secs, utc_minute};
use std::collections::BTreeMap;
use std::sync::Mutex;

/// The two limits GitHub keeps for an account: GraphQL points, and REST requests apart from them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Api {
    GraphQl,
    Rest,
}

impl Api {
    fn name(self) -> &'static str {
        match self {
            Self::GraphQl => "GraphQL",
            Self::Rest => "REST",
        }
    }
}

/// How long a limit GitHub reports spent without saying when it resets stays spent.
const UNTIMED_WAIT_SECS: u64 = 60;

/// When each limit of each host resets, while that host reports it spent: an account signed in
/// to two hosts has two limits of each API.
#[derive(Debug, Default)]
pub struct Limits(Mutex<BTreeMap<(String, Api), u64>>);

impl Limits {
    /// When `host`'s spent limit of `api` resets, while it has not.
    pub fn spent(&self, host: &str, api: Api) -> Option<u64> {
        let mut spent = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let key = (alondra_domain_model::normalize_pr_host(host), api);
        match spent.get(&key) {
            Some(reset) if now_secs() < *reset => Some(*reset),
            _ => {
                spent.remove(&key);
                None
            }
        }
    }

    /// The failure a call of `api` to `host` answers with while its limit is spent.
    pub fn refusal(&self, host: &str, api: Api) -> Option<GhFailure> {
        self.spent(host, api).map(|reset| refused(api, reset))
    }

    /// What `host`'s answer to a call of `api` says of its limit: refused for it, or the last call
    /// left (`X-Ratelimit-Remaining: 0`). Either keeps further calls until the reset GitHub gives.
    pub fn note(&self, host: &str, api: Api, answer: &HttpAnswer) {
        if answer.limited() || answer.exhausted() {
            let now = now_secs();
            self.spend(host, api, answer.resets_at(now).unwrap_or(now + UNTIMED_WAIT_SECS));
        }
    }

    /// A call of `api` to `host` failed for its spent limit.
    pub fn note_failure(&self, host: &str, api: Api, failure: &GhFailure) {
        if failure.rate_limited() {
            self.spend(host, api, failure.resets_at().unwrap_or_else(|| now_secs() + UNTIMED_WAIT_SECS));
        }
    }

    fn spend(&self, host: &str, api: Api, reset: u64) {
        let mut spent = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let slot = spent.entry((alondra_domain_model::normalize_pr_host(host), api)).or_insert(reset);
        *slot = (*slot).max(reset);
    }
}

/// The GitHub host a `gh` call goes to, from the arguments Alondra gives it: its `--hostname`, or
/// the address of the pull request or repository it names. `None` for a call in a checkout, which
/// goes to that checkout's host.
pub fn host_of(args: &[&str]) -> Option<String> {
    if let Some(at) = args.iter().position(|arg| *arg == "--hostname") {
        return args.get(at + 1).map(|host| alondra_domain_model::normalize_pr_host(host));
    }
    args.iter().find_map(|arg| arg.strip_prefix("https://").or_else(|| arg.strip_prefix("http://")))
        .and_then(|rest| rest.split('/').next()).filter(|host| !host.is_empty())
        .map(alondra_domain_model::normalize_pr_host)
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
