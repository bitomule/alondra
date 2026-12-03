//! Messages to an agent or the orchestrator that their Mac has not confirmed. A message that never
//! left is sent again on its own, a growing wait apart, while it is recent; any other failure
//! brings it back to the user as a draft, with the whole error, to edit and send again or discard.
use std::collections::HashMap;

use super::Key;
use super::dropped::Chip;
use crate::ops;

/// How long a message that never left is sent again on its own before the user sees it.
pub const SILENT_MS: i64 = super::optimistic::CONFIRMATION_MS;
/// The waits between attempts; the last one repeats.
const RETRY_MS: [i64; 4] = [1_000, 2_000, 4_000, 8_000];

#[derive(Clone, Debug)]
pub struct Draft {
    pub key: Option<Key>,
    pub message: ops::Message,
    pub name: String,
    pub title: String,
    pub chips: Vec<Chip>,
    pub ok: String,
    began: i64,
    failures: usize,
    retry_at: Option<i64>,
}

impl Draft {
    pub fn new(key: Option<Key>, message: ops::Message, name: String, title: String, chips: Vec<Chip>, ok: String, now: i64) -> Self {
        Draft { key, message, name, title, chips, ok, began: now, failures: 0, retry_at: None }
    }
}

#[derive(Default)]
pub struct Unsent {
    next: u64,
    drafts: HashMap<u64, Draft>,
}

impl Unsent {
    pub fn keep(&mut self, draft: Draft) -> u64 {
        self.next += 1;
        self.drafts.insert(self.next, draft);
        self.next
    }

    pub fn get(&self, id: u64) -> Option<&Draft> {
        self.drafts.get(&id)
    }

    pub fn take(&mut self, id: u64) -> Option<Draft> {
        self.drafts.remove(&id)
    }

    /// A send that did not leave this machine: true when it goes out again on its own.
    pub fn not_sent(&mut self, id: u64, now: i64) -> bool {
        let Some(draft) = self.drafts.get_mut(&id) else { return false };
        if now - draft.began >= SILENT_MS {
            return false;
        }
        draft.retry_at = Some(now + RETRY_MS[draft.failures.min(RETRY_MS.len() - 1)]);
        draft.failures += 1;
        true
    }

    /// The messages whose wait to go out again is over.
    pub fn due(&mut self, now: i64) -> Vec<u64> {
        let mut due: Vec<u64> = self
            .drafts
            .iter_mut()
            .filter(|(_, draft)| draft.retry_at.is_some_and(|at| at <= now))
            .map(|(id, draft)| {
                draft.retry_at = None;
                *id
            })
            .collect();
        due.sort_unstable();
        due
    }
}
