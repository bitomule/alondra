// implements: merge-queue/standing-acceptance
//! The user's go-ahead to merge a pull request is of what it changes, not of one commit: it waits
//! while the pull request is back with its node, stands again when it is delivered with nothing
//! changed, and otherwise ends.
use crate::{DomainState, Feedback, MergeAuthorization, MergeLapse, PrId};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum AcceptanceState {
    Stands,
    Returned { lapse: MergeLapse },
    Merged,
    Ended {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        lapse: Option<MergeLapse>,
        /// It ended because a delivery changed what was accepted, so the next card still compares
        /// against it until the user decides.
        #[serde(default)]
        changed: bool,
    },
}

impl AcceptanceState {
    pub const ENDED: Self = Self::Ended { lapse: None, changed: false };
}

impl MergeAuthorization {
    /// It authorizes the merge of its head, or did before the merge.
    pub fn holds(&self) -> bool {
        matches!(self.state, AcceptanceState::Stands | AcceptanceState::Merged)
    }

    pub fn stands(&self) -> bool {
        self.state == AcceptanceState::Stands
    }

    pub fn can_stand_again(&self) -> bool {
        matches!(self.state, AcceptanceState::Stands | AcceptanceState::Returned { .. })
    }

    /// Whether a new delivery is compared with what was accepted.
    pub fn is_compared(&self) -> bool {
        self.can_stand_again() || matches!(self.state, AcceptanceState::Ended { changed: true, .. })
    }

    pub fn lapse(&self) -> Option<&MergeLapse> {
        match &self.state {
            AcceptanceState::Returned { lapse } => Some(lapse),
            AcceptanceState::Ended { lapse, .. } => lapse.as_ref(),
            AcceptanceState::Stands | AcceptanceState::Merged => None,
        }
    }

    /// The user takes it back, or its base changes: nothing brings it up again.
    pub fn take_back(&mut self, why: Option<MergeLapse>) {
        if self.state != AcceptanceState::Merged {
            let lapse = why.or_else(|| self.lapse().cloned());
            self.state = AcceptanceState::Ended { lapse, changed: false };
        }
    }
}

impl DomainState {
    /// The last merge of `pr_id` the user accepted.
    pub fn accepted_merge(&self, pr_id: &PrId) -> Option<&MergeAuthorization> {
        self.merge_authorizations.values()
            .filter(|authorization| &authorization.pr_id == pr_id && authorization.user_id != Feedback::ALONDRA)
            .max_by_key(|authorization| authorization.at_revision)
    }
}

/// What the agent says changed in a pull request the user had accepted.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChangedNote {
    pub pull_request: String,
    pub what: String,
}

pub const CHANGED_NOTE_MAX: usize = 200;

/// What git says changed since the user accepted a pull request.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Difference {
    pub files: Vec<String>,
    /// How many of `files` are of the specs.
    pub specs: u32,
    /// The files whose conflict with the base branch was resolved.
    pub conflicts: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Compared {
    Unchanged,
    Changed(Difference),
    Unreadable,
}

/// The comparison of one pull request of a delivery with what the user had accepted. The daemon
/// reads it; a card keeps the ones that changed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SinceAccepted {
    pub pr_id: PrId,
    pub accepted_head: String,
    pub head: String,
    pub compared: Compared,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub what: Option<String>,
}
