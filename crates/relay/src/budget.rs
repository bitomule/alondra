// implements: relay
//! What each account may ask of the work every account shares. In memory: it starts full with the
//! relay.

use std::collections::HashMap;
use std::sync::Mutex;

pub(crate) const BURST: u64 = 120;
pub(crate) const REFILL_MS: u64 = 1_000;

/// A token bucket per account, kept as the instant each one is full again.
#[derive(Default)]
pub(crate) struct Budget {
    full_at_ms: Mutex<HashMap<String, u64>>,
}

impl Budget {
    /// Spends one, or says the account has none left.
    pub fn take(&self, owner: &str, now_ms: u64) -> bool {
        let mut accounts = self.full_at_ms.lock().unwrap();
        let full_at = accounts.get(owner).copied().unwrap_or(0).max(now_ms);
        if full_at + REFILL_MS > now_ms + BURST * REFILL_MS {
            return false;
        }
        accounts.insert(owner.to_owned(), full_at + REFILL_MS);
        true
    }

    /// Counts what already happened, even past an empty bucket.
    pub fn spend(&self, owner: &str, now_ms: u64, count: u64) {
        let mut accounts = self.full_at_ms.lock().unwrap();
        let full_at = accounts.entry(owner.to_owned()).or_default();
        *full_at = (*full_at).max(now_ms) + count * REFILL_MS;
    }

    pub fn refund(&self, owner: &str) {
        if let Some(full_at) = self.full_at_ms.lock().unwrap().get_mut(owner) {
            *full_at = full_at.saturating_sub(REFILL_MS);
        }
    }
}

#[derive(Default)]
pub(crate) struct Budgets {
    /// Requests that rewrite stored state.
    pub changes: Budget,
    /// Pushes sent to APNs.
    pub pushes: Budget,
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: relay/account-limits/change-budget [unit]
    #[test]
    fn a_bucket_empties_after_its_burst_and_refills_for_one_account_only() {
        let budget = Budget::default();
        assert!((0..BURST).all(|_| budget.take("ana", 1_000)));
        assert!(!budget.take("ana", 1_000));
        assert!(budget.take("bea", 1_000));
        assert!(budget.take("ana", 1_000 + REFILL_MS));
        assert!(!budget.take("ana", 1_000 + REFILL_MS));
        budget.refund("ana");
        assert!(budget.take("ana", 1_000 + REFILL_MS));
    }
}
