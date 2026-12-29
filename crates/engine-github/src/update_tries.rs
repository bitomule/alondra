// implements: merge-queue
//! The tries of bringing accepted pull requests up to date that failed. The next one starts when
//! something happened that can change its answer, never because time passed: the base gained a
//! commit, the checks ended, GitHub answered again after a request it did not answer, or the user
//! authorized the merge again. A daemon that starts remembers none, so it tries at once.
use alondra_domain_model::{AuthorizationId, PrId};
use alondra_engine_ports::github::{Checks, Status};
use std::collections::BTreeMap;

/// What a look at a pull request found of the things that start another try.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Seen {
    authorization: Option<AuthorizationId>,
    base_head: Option<String>,
    /// `None` when the reading was a short one, which does not tell the checks.
    checks_ended: Option<bool>,
    answered_again: u64,
}

impl Seen {
    pub fn of(authorization: Option<&AuthorizationId>, status: &Status, answered_again: u64) -> Self {
        let ended = !matches!(status.checks, Checks::None | Checks::Pending);
        Self { authorization: authorization.cloned(), base_head: status.base_head.clone(), checks_ended: status.base_head.as_ref().map(|_| ended), answered_again }
    }

    fn starts_a_try_after(&self, failed: &Self) -> bool {
        let authorized = self.authorization.is_some() && self.authorization != failed.authorization;
        let base_moved = matches!((&failed.base_head, &self.base_head), (Some(before), Some(now)) if before != now);
        let checks_ended = failed.checks_ended == Some(false) && self.checks_ended == Some(true);
        authorized || base_moved || checks_ended || self.answered_again != failed.answered_again
    }

    fn fill_from(&mut self, now: &Self) {
        self.base_head = self.base_head.take().or_else(|| now.base_head.clone());
        self.checks_ended = now.checks_ended.or(self.checks_ended);
    }
}

struct FailedTry {
    failures: u32,
    seen: Seen,
}

#[derive(Default)]
pub(crate) struct UpdateTries(BTreeMap<PrId, FailedTry>);

impl UpdateTries {
    /// Whether the last try for `pr` failed and nothing has happened since that starts another.
    pub fn wait(&mut self, pr: &PrId, now: &Seen) -> bool {
        let Some(failed) = self.0.get_mut(pr) else { return false };
        if now.starts_a_try_after(&failed.seen) {
            return false;
        }
        failed.seen.fill_from(now);
        true
    }

    /// Counts a try that failed with `seen` in front, and says how many failed in a row.
    pub fn failed(&mut self, pr: &PrId, seen: Seen) -> u32 {
        let failures = self.0.get(pr).map_or(0, |failed| failed.failures) + 1;
        self.0.insert(pr.clone(), FailedTry { failures, seen });
        failures
    }

    pub fn forget(&mut self, pr: &PrId) {
        self.0.remove(pr);
    }

    pub fn pr_ids(&self) -> impl Iterator<Item = &PrId> {
        self.0.keys()
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }
}
