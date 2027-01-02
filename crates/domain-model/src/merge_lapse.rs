// implements: merge-queue/lapsed-merge
//! Why a merge the user accepted stopped standing before it was made.
use crate::{DomainState, MergeAuthorization, PrId};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MergeLapse {
    HandedBack { reason: String },
    NewCommits,
    NewBase,
    DeliveredAgain,
    BackToWork,
}

impl DomainState {
    /// Why the last merge of `pr_id` the user accepted was not made, while no later one stands.
    pub fn lapsed_merge(&self, pr_id: &PrId) -> Option<&MergeLapse> {
        self.accepted_merge(pr_id)?.lapse()
    }

    // implements: merge-queue/standing-acceptance
    /// The accepted merges that moved to a new delivery because nothing changed.
    pub fn merges_standing_again_since<'a>(&'a self, before: &'a DomainState) -> impl Iterator<Item = &'a MergeAuthorization> {
        self.merge_authorizations.changes_from(&before.merge_authorizations).changed.into_iter()
            .map(move |id| &self.merge_authorizations[id])
            .filter(move |authorization| authorization.stands()
                && before.merge_authorizations.get(&authorization.id).is_some_and(|earlier| earlier.presentation_id != authorization.presentation_id))
    }

    pub fn merges_lapsed_since<'a>(&'a self, before: &'a DomainState) -> impl Iterator<Item = (&'a MergeAuthorization, &'a MergeLapse)> {
        self.merge_authorizations.changes_from(&before.merge_authorizations).changed.into_iter()
            .map(move |id| &self.merge_authorizations[id])
            .filter(move |authorization| before.merge_authorizations.get(&authorization.id).is_none_or(|earlier| earlier.lapse().is_none()))
            .filter_map(|authorization| Some((authorization, authorization.lapse()?)))
    }
}
