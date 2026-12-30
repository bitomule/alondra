//! The turns of what the apps ask the Mac to change.
// implements: app-serving/actions
use super::LocalRequest;
use crate::locks::Poisonable as _;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, Weak};
use tokio::sync::OwnedMutexGuard;

/// What a request changes: two on the same subject are done in the order they arrived, and two on
/// different ones do not wait for each other.
#[derive(Clone, Debug, Hash, PartialEq, Eq)]
pub(super) enum Subject {
    /// The card, task or node an action is pressed on.
    Action(String),
    /// Everything that is not an action keeps one order among itself.
    Rest,
}

impl Subject {
    pub(super) fn of(request: &LocalRequest) -> Self {
        crate::views::actions::approved_path(&request.method, &request.path)
            .then(|| request.body.as_ref()?["action_id"].as_str())
            .flatten()
            .and_then(|id| alondra_view_model::action_id::ActionId::parse(id).ok())
            .map_or(Self::Rest, |action| Self::Action(action.subject))
    }
}

/// Recovered after a panic: each holder only drops ended turns and adds one.
#[derive(Default)]
pub(super) struct Turns(Mutex<HashMap<Subject, Weak<tokio::sync::Mutex<()>>>>);

impl Turns {
    pub(super) async fn take(&self, subject: Subject) -> OwnedMutexGuard<()> {
        let turn = {
            let mut turns = self.0.lock_or_recover("the turns of the apps' changes");
            turns.retain(|_, turn| turn.strong_count() > 0);
            match turns.get(&subject).and_then(Weak::upgrade) {
                Some(turn) => turn,
                None => {
                    let turn = Arc::new(tokio::sync::Mutex::new(()));
                    turns.insert(subject, Arc::downgrade(&turn));
                    turn
                }
            }
        };
        turn.lock_owned().await
    }
}
