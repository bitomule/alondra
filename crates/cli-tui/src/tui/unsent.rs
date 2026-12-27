//! Messages to an agent or the orchestrator that their Mac has not confirmed. A message that never
//! left is sent again on its own, a growing wait apart, while it is recent; any other failure
//! brings it back to the user as a draft, with the whole error, to edit and send again or discard.
use std::collections::HashMap;

use std::path::Path;

use serde::{Deserialize, Serialize};

use super::Key;
use super::dropped::Chip;
use super::outbox::{self, Outbox};
use crate::ops;

/// How long a message that never left is sent again on its own before the user sees it.
pub const SILENT_MS: i64 = super::optimistic::CONFIRMATION_MS;

/// Why a message came back to the user, kept with it across a restart.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Failure {
    /// The Mac may have taken it: it is never sent again on its own.
    pub unanswered: bool,
    pub error: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Draft {
    /// Names the message on disk; a message sent again after a restart keeps it.
    pub id: String,
    pub key: Option<Key>,
    pub message: ops::Message,
    pub name: String,
    pub title: String,
    pub chips: Vec<Chip>,
    pub ok: String,
    began: i64,
    pub failed: Option<Failure>,
    #[serde(skip)]
    failures: usize,
    #[serde(skip)]
    retry_at: Option<i64>,
    #[serde(skip)]
    parked: bool,
    #[serde(skip)]
    shown: bool,
}

impl Draft {
    pub fn new(key: Option<Key>, message: ops::Message, name: String, title: String, chips: Vec<Chip>, ok: String, now: i64) -> Self {
        Draft { id: outbox::new_id(), key, message, name, title, chips, ok, began: now, failed: None, failures: 0, retry_at: None, parked: false, shown: false }
    }
}

#[derive(Default)]
pub struct Unsent {
    next: u64,
    drafts: HashMap<u64, Draft>,
    outbox: Option<Outbox>,
}

impl Unsent {
    /// Reads what an earlier run left for this Mac: what never left is sent again on its own,
    /// with the id it had, and what came back as a draft stays one.
    pub fn open(&mut self, home: &Path, mac: Option<String>, now: i64) {
        let outbox = Outbox::new(home, mac);
        for mut draft in outbox.load() {
            if draft.failed.is_none() {
                draft.began = now;
                draft.retry_at = Some(now);
            }
            self.next += 1;
            self.drafts.insert(self.next, draft);
        }
        self.outbox = Some(outbox);
    }

    fn save(&self) {
        if let Some(outbox) = &self.outbox {
            let mut drafts: Vec<(&u64, &Draft)> = self.drafts.iter().collect();
            drafts.sort_by_key(|(id, _)| **id);
            let _ = outbox.save(drafts.into_iter().map(|(_, draft)| draft));
        }
    }

    pub fn keep(&mut self, draft: Draft) -> u64 {
        self.next += 1;
        self.drafts.insert(self.next, draft);
        self.save();
        self.next
    }

    /// The message came back to the user: it waits on disk as a draft until they decide.
    pub fn fail(&mut self, id: u64, failure: Failure) {
        let Some(draft) = self.drafts.get_mut(&id) else { return };
        draft.failed = Some(failure);
        draft.shown = true;
        self.save();
    }

    /// A message that came back as a draft and was not shown to the user yet.
    pub fn unseen(&mut self) -> Option<u64> {
        let id = self.drafts.iter().filter(|(_, draft)| draft.failed.is_some() && !draft.shown).map(|(id, _)| *id).min()?;
        self.drafts.get_mut(&id)?.shown = true;
        Some(id)
    }

    pub fn get(&self, id: u64) -> Option<&Draft> {
        self.drafts.get(&id)
    }

    pub fn take(&mut self, id: u64) -> Option<Draft> {
        let draft = self.drafts.remove(&id);
        self.save();
        draft
    }

    /// A send that did not leave this machine: true when it goes out again on its own.
    pub fn not_sent(&mut self, id: u64, now: i64) -> bool {
        let Some(draft) = self.drafts.get_mut(&id) else { return false };
        if now - draft.began >= SILENT_MS {
            return false;
        }
        draft.parked = true;
        draft.failures += 1;
        true
    }

    /// The Mac answered: every message that waited for it goes out again now.
    pub fn wake(&mut self, now: i64) {
        for draft in self.drafts.values_mut().filter(|draft| draft.parked) {
            draft.parked = false;
            draft.retry_at = Some(now);
        }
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
