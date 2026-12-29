// implements: spec-decisions
use super::*;

/// Specs exist only where the task's project turns them on.
pub const SPECS_OFF: &str = "This project does not use specs: its alondra.toml does not turn them on, so there is nothing to propose";

impl DomainState {
    /// Whether Alondra still owes the task's worktree approved spec files: no change of role
    /// starts until they are written.
    pub fn specs_due(&self, task_id: &TaskId) -> bool {
        self.tasks.get(task_id).is_some_and(|task| !task.specs.due().is_empty())
    }
    /// The card on the task's specs the user has still to decide on: a change of its approved
    /// specs, a decision proposed for them, or how to go on after its validation ran out.
    pub fn open_spec_decision(&self, task: &TaskId) -> Option<&InteractionId> {
        let t = self.tasks.get(task)?;
        let changes = t.specs.amendments.iter().filter(|a| a.state == crate::specs::AmendmentState::Proposed).filter_map(|a| a.card.as_ref());
        let decisions = t.specs.proposed_decisions.iter().map(|d| &d.card);
        changes.chain(decisions).chain(t.validation.exhausted.as_ref()).find(|card| self.interactions.get(*card)
            .is_some_and(|i| !i.withdrawn && matches!(i.payload, InteractionPayload::Question { answer: None, .. })))
    }
    /// What a call that needs the task's approved files is told while Alondra still owes them to
    /// its worktree: to end its turn, after which they are written and it is told to commit them.
    pub fn unwritten_specs(&self, task_id: &TaskId) -> Option<String> {
        let due = self.tasks.get(task_id)?.specs.due();
        (!due.is_empty()).then(|| format!(
            "The user approved spec changes Alondra has not written into your worktree yet: {}. End your turn now: Alondra writes them as soon as it ends and tells you to commit them.",
            due.keys().cloned().collect::<Vec<_>>().join(", ")))
    }
    /// The task's plan card the user has still to decide on.
    pub fn open_plan_card(&self, task: &TaskId) -> Option<&Interaction> {
        self.interactions.values().find(|i| self.holds.get(&i.id) == Some(&Hold::Plan) && !i.withdrawn
            && matches!(&i.scope, Scope::Task { task_id } if task_id == task)
            && matches!(i.payload, InteractionPayload::Question { answer: None, .. }))
    }
}
