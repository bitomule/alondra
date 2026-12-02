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
    /// The task's plan card the user has still to decide on.
    pub fn open_plan_card(&self, task: &TaskId) -> Option<&Interaction> {
        self.interactions.values().find(|i| self.holds.get(&i.id) == Some(&Hold::Plan) && !i.withdrawn
            && matches!(&i.scope, Scope::Task { task_id } if task_id == task)
            && matches!(i.payload, InteractionPayload::Question { answer: None, .. }))
    }















}

