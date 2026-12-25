// implements: sdd-record
//! The implementer trial the user configured, as the domain keeps it: its arms, how many tasks it
//! takes and how many it has taken, and which arm a task passing to its implementer is due.
use alondra_core::model_selection::{ImplementerTrial, TrialArm};
use serde::{Deserialize, Serialize};

use crate::{DomainState, ExecutionRole, SpecLevel, Task};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct TrialState {
    pub trial: ImplementerTrial,
    pub taken: u32,
    /// False once the options no longer configure it: it keeps its count, and takes no task.
    pub configured: bool,
}

impl TrialState {
    /// The arm the next task that enters the trial takes, while it has room.
    pub fn next_arm(&self) -> Option<&TrialArm> {
        if !self.configured || self.taken >= self.trial.tasks {
            return None;
        }
        self.trial.arms.get(self.taken as usize % self.trial.arms.len())
    }

    /// The trial after the options configure `trial`: the same arms keep the count, other arms
    /// start a new trial, and none ends it.
    pub fn configure(current: Option<&TrialState>, trial: Option<&ImplementerTrial>) -> Option<TrialState> {
        match (current, trial) {
            (None, None) => None,
            (Some(current), None) => Some(TrialState { configured: false, ..current.clone() }),
            (Some(current), Some(trial)) if current.trial.arms == trial.arms => Some(TrialState { trial: trial.clone(), taken: current.taken, configured: true }),
            (_, Some(trial)) => Some(TrialState { trial: trial.clone(), taken: 0, configured: true }),
        }
    }

    /// What the options say of it: the trial while they configure one.
    pub fn configured_trial(state: Option<&TrialState>) -> Option<&ImplementerTrial> {
        state.filter(|state| state.configured).map(|state| &state.trial)
    }
}

/// Whether the task can take an arm when it passes to its implementer: it goes in stages, its plan
/// was approved with light or full specs and the user did not choose its implementer's model.
fn enters(task: &Task) -> bool {
    let stages = &task.stages;
    stages.staged
        && stages.handover.as_ref().is_some_and(|handover| handover.to == ExecutionRole::Implementer)
        && task.specs.approved.as_ref().is_some_and(|approved| matches!(approved.level, SpecLevel::Light | SpecLevel::Full))
        && stages.selections.get(&ExecutionRole::Implementer).is_some_and(|selection| !selection.model_chosen_by_hand())
}

impl DomainState {
    /// The arm the task's implementer runs on now: the one it already took, else the trial's next
    /// one, when the task can enter the trial and runs on that arm's provider.
    pub fn trial_arm_due(&self, task: &Task) -> Option<TrialArm> {
        if !enters(task) {
            return None;
        }
        task.stages.trial_arm.clone()
            .or_else(|| self.implementer_trial.as_ref().and_then(TrialState::next_arm).cloned())
            .filter(|arm| arm.provider == task.provider)
    }
}
