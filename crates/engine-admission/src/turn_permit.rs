// implements: turn-permit
//! The permit of each turn the gate lets go on. One exists only with the carrier that takes what
//! waits to the node, so a turn let go on with nobody carrying it cannot be stored. It is not
//! saved: after a restart every pending turn waits and the gate decides again.
use alondra_domain_model::TaskId;
use alondra_engine_ports::hosts::Carrier;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TurnPermit {
    Waiting,
    Carried { by: Carrier },
}

#[derive(Clone, Debug)]
struct Carried {
    by: Carrier,
    /// What waited when it was given: what waits after it is not covered.
    waiters: BTreeSet<String>,
}

#[derive(Clone, Debug, Default)]
pub struct Permits(BTreeMap<TaskId, Carried>);

impl Permits {
    pub fn give(&mut self, task: &TaskId, by: Carrier, waiters: BTreeSet<String>) {
        self.0.insert(task.clone(), Carried { by, waiters });
    }

    /// The turn waits again: its carrier ended, or answered that it carries nothing.
    pub fn withdraw(&mut self, task: &TaskId) {
        self.0.remove(task);
    }

    pub fn of(&self, task: &TaskId) -> TurnPermit {
        self.0.get(task).map_or(TurnPermit::Waiting, |permit| TurnPermit::Carried { by: permit.by })
    }

    pub fn carried(&self, task: &TaskId) -> bool {
        self.0.contains_key(task)
    }

    /// Whether the permit of `task` covers everything in `waiters`.
    pub fn covers(&self, task: &TaskId, waiters: &BTreeSet<String>) -> bool {
        self.0.get(task).is_some_and(|permit| waiters.is_subset(&permit.waiters))
    }

    pub fn tasks(&self) -> impl Iterator<Item = &TaskId> {
        self.0.keys()
    }

    /// Drops the permits of the turns `goes_on` no longer lets go on, given what each covered.
    pub fn retain(&mut self, mut goes_on: impl FnMut(&TaskId, &BTreeSet<String>) -> bool) {
        self.0.retain(|task, permit| goes_on(task, &permit.waiters));
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }
}
