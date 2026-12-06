//! What the engine knows of the Claude API from its nodes' turns, and the text that sends a node
//! back to work after an API error cut its turn.
use crate::admission::{Paused, Reason};
use alondra_core::{Millis, accounts::Provider};
use alondra_domain_model::{ApiHealth, OUTAGE_PROBE};
use std::collections::BTreeMap;
use std::sync::Mutex;

/// Failures of several nodes this close together, with no answer since, mean the API is down.
const OUTAGE_WINDOW: Millis = 10 * 60_000;

/// A runtime's explicit transport evidence. Model fixtures provide it without making network
/// requests; an unsupported provider returns `None`, never a guessed authority.
pub trait ApiConnectivity: Send + Sync {
    fn reachable(&self, provider: Provider) -> Option<bool>;
}


/// When the model last answered each node, and when an API error last cut each one's turn.
#[derive(Default)]
pub struct ApiWatch {
    /// A holder that panics leaves it whole, so it is recovered: health hints, each change an
    /// insert and a remove that the next answer or failure writes again.
    inner: Mutex<Watch>,
}

#[derive(Default)]
struct Watch {
    answered: BTreeMap<String, Millis>,
    failed: BTreeMap<String, Millis>,
    probed: Option<Millis>,
    network: BTreeMap<Provider, (u64, NetworkRecovery)>,
    network_generation: u64,
}

/// A continuation reserved from one provider outage; failed delivery can refund only that outage.
#[must_use]
pub struct NetworkReservation { provider: Provider, generation: u64 }

struct NetworkRecovery { since: Millis, attempts: u8 }

impl NetworkRecovery {
    fn exhausted(&self, now: Millis) -> bool {
        self.attempts >= 5 || now.saturating_sub(self.since) >= 6 * 60 * 60_000
    }
}

impl Watch {
    fn recovery(&mut self, provider: Provider, now: Millis) -> &mut (u64, NetworkRecovery) {
        if !self.network.contains_key(&provider) {
            self.network_generation = self.network_generation.wrapping_add(1);
            self.network.insert(provider, (self.network_generation, NetworkRecovery { since: now, attempts: 0 }));
        }
        self.network.get_mut(&provider).expect("inserted recovery")
    }
}

impl ApiWatch {
    pub fn network_available(&self, provider: Provider, now: Millis) -> bool {
        !self.lock().network.get(&provider).is_some_and(|(_, recovery)| recovery.exhausted(now))
    }

    pub fn network_failed(&self, provider: Provider, now: Millis) {
        self.lock().recovery(provider, now);
    }

    /// Reserves one of five automatic continuations within six hours of an outage.
    pub fn resume_network(&self, provider: Provider, now: Millis) -> Option<NetworkReservation> {
        let mut watch = self.lock();
        let (generation, recovery) = watch.recovery(provider, now);
        if recovery.exhausted(now) { return None; }
        recovery.attempts += 1;
        Some(NetworkReservation { provider, generation: *generation })
    }

    pub fn refund_network(&self, reservation: NetworkReservation) {
        if let Some((generation, recovery)) = self.lock().network.get_mut(&reservation.provider)
            && *generation == reservation.generation {
                recovery.attempts = recovery.attempts.saturating_sub(1);
            }
    }

    /// Only a verified successful root API turn resets automatic recovery.
    pub fn network_answered(&self, provider: Provider) {
        self.lock().network.remove(&provider);
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Watch> {
        self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub fn answered(&self, session: &str, at: Millis) {
        let mut watch = self.lock();
        watch.answered.insert(session.to_owned(), at);
        watch.failed.remove(session);
    }

    /// A node waiting for the API was sent back to try it.
    pub fn probed(&self, at: Millis) {
        self.lock().probed = Some(at);
    }

    /// The model answered some node after `at`.
    pub fn answered_since(&self, at: Millis) -> bool {
        self.lock().answered.values().any(|answered| *answered > at)
    }

    /// What is known of the API for `session`, failing since `first_at`.
    pub fn health(&self, session: &str, first_at: Millis, now: Millis) -> ApiHealth {
        let watch = self.lock();
        if watch.answered.iter().any(|(other, at)| other != session && *at > first_at) {
            return ApiHealth::Proven;
        }
        let recent: Vec<Millis> = watch.failed.values().copied().filter(|at| now - at <= OUTAGE_WINDOW).collect();
        let earliest = recent.iter().min().copied().unwrap_or(now);
        match recent.len() >= 2 && !watch.answered.values().any(|at| *at > earliest) {
            true => ApiHealth::Down,
            false => ApiHealth::Unknown,
        }
    }

    pub fn down(&self, now: Millis) -> bool {
        self.health("", now, now) == ApiHealth::Down
    }
}

/// While the API looks down, the one node waiting for it that tries it next: the first whose
/// probe is due. The others wait for an answer.
pub fn outage_probe(paused: &BTreeMap<String, Paused>, watch: &ApiWatch, now: Millis) -> Option<String> {
    if watch.lock().probed.is_some_and(|at| now - at < OUTAGE_PROBE) {
        return None;
    }
    paused.iter()
        .filter_map(|(session, paused)| match &paused.reason {
            Reason::ApiError(retry) if retry.outage && now >= retry.at && !watch.answered_since(paused.since) => Some((retry.at, session)),
            _ => None,
        })
        .min()
        .map(|(_, session)| session.clone())
}

pub fn resume_text(error: &str, detail: Option<&str>) -> String {
    let what = detail.map(str::trim).filter(|detail| !detail.is_empty()).unwrap_or(error);
    format!("Your previous turn was cut by a Claude API error ({what}), not by anything you did. Carry on where you left off: check the state of your branch and of the work in progress, then continue your task.")
}

#[cfg(test)]
mod network_tests {
    use super::*;

    #[test]
    fn recovery_paths_share_a_budget_and_failed_delivery_refunds_it() {
        let watch = ApiWatch::default();
        watch.network_failed(Provider::Claude, 0);
        for _ in 0..10 {
            let reservation = watch.resume_network(Provider::Claude, 1).unwrap();
            watch.refund_network(reservation);
        }
        for _ in 0..5 { assert!(watch.resume_network(Provider::Claude, 2).is_some()); }
        assert!(!watch.network_available(Provider::Claude, 3));
        assert!(watch.resume_network(Provider::Claude, 3).is_none());
        watch.answered("local-child", 3);
        assert!(watch.resume_network(Provider::Claude, 3).is_none(), "local completion does not reset network recovery");
        assert!(watch.resume_network(Provider::Codex, 3).is_some(), "each provider has its own outage");
        watch.network_answered(Provider::Claude);
        let old = watch.resume_network(Provider::Claude, 4).unwrap();
        watch.network_answered(Provider::Claude);
        for _ in 0..5 { assert!(watch.resume_network(Provider::Claude, 4).is_some()); }
        watch.refund_network(old);
        assert!(watch.resume_network(Provider::Claude, 5).is_none(), "an old refund cannot replenish a new outage");
        assert!(!watch.network_available(Provider::Codex, 6 * 60 * 60_000 + 3));
    }

    #[test]
    fn six_hours_limit_an_outage_even_without_a_continuation() {
        let watch = ApiWatch::default();
        watch.network_failed(Provider::Claude, 100);
        assert!(watch.network_available(Provider::Claude, 100 + 6 * 60 * 60_000 - 1));
        assert!(!watch.network_available(Provider::Claude, 100 + 6 * 60 * 60_000));
        assert!(watch.resume_network(Provider::Claude, 100 + 6 * 60 * 60_000).is_none());
        watch.network_answered(Provider::Claude);
        assert!(watch.resume_network(Provider::Claude, 100 + 6 * 60 * 60_000).is_some());
    }
}

