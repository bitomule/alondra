// implements: task-flow
//! Whose the working slots are. A task that got one owns it until it ends or waits for another
//! task, and only `settle_slots` says so. Whether it uses its slot or lends it is never stored: it
//! is read from the task's situation, the one every screen reads.
use super::situation::{Delivery, Situation, WaitsFor};
use super::*;
use crate::running_reason::TurnHold;
use std::collections::{BTreeMap, BTreeSet};

impl Situation {
    fn waits_for_the_user(self) -> bool {
        matches!(self, Self::NeedsYou | Self::Delivered(Delivery::ForReview))
    }

    /// Nobody can move the task, or it waits for another one: it works in no slot meanwhile.
    fn stopped(self) -> bool {
        matches!(self, Self::Paused | Self::Waiting(WaitsFor::Usage | WaitsFor::ProviderApi | WaitsFor::Machine | WaitsFor::Disk | WaitsFor::Tasks))
    }
}

impl Task {
    pub fn owns_slot(&self) -> bool {
        self.slot_since.is_some()
    }

    /// Its delivery was accepted or it was cancelled, and what is left is Alondra ending it.
    pub fn closing(&self) -> bool {
        self.state.terminal() || self.state == TaskState::Closing || self.wrap_up.asked_at.is_some()
    }
}

/// The tasks of each node that have not ended, in id order, found in one pass: what tells whether
/// each node of a step is paused without looking through every task once per node.
pub(super) struct OpenNodeTasks<'a>(BTreeMap<&'a AgentId, Vec<&'a Task>>);

impl<'a> OpenNodeTasks<'a> {
    pub(super) fn new(state: &'a DomainState) -> Self {
        let mut open: BTreeMap<&AgentId, Vec<&Task>> = BTreeMap::new();
        for task in state.tasks.values().inspect(|_| crate::measure::task_read()).filter(|task| !task.state.terminal()) {
            if let Some(agent) = &task.agent_id {
                open.entry(agent).or_default().push(task);
            }
        }
        Self(open)
    }

    /// Whether the node of `task` is paused. A node with only ended tasks is not; one whose open
    /// tasks are all archived may have ended another later, so its tasks are all looked through.
    pub(super) fn paused(&self, state: &DomainState, task: &Task) -> bool {
        let Some((agent, open)) = task.agent_id.as_ref().and_then(|agent| self.0.get_key_value(agent)) else { return false };
        if open.iter().all(|task| task.archived) {
            return state.node_pause(agent).is_some();
        }
        state.node_pause_of(agent, crate::node_machine::current_of(open)).is_some()
    }
}

impl DomainState {
    /// The turns of `task`'s node take no slot: only ending it is left, or its pull requests merged
    /// and the node reads what the user wrote to it since. What it does after that turn takes one.
    pub fn node_closes(&self, task: &Task) -> bool {
        task.closing() || self.reads_the_user_after_the_merge(task)
    }

    /// What `task`'s node goes on with is what the user wrote after its pull requests merged, and the
    /// task owns no slot: the gate lets that turn go on without one, once its host has room.
    pub fn goes_on_without_a_slot(&self, task: &TaskId) -> bool {
        self.tasks.get(task).is_some_and(|task| !task.owns_slot() && !runs_commands(task) && self.reads_the_user_after_the_merge(task))
            && self.lifecycle_of(task).is_ok_and(|lifecycle| lifecycle.waits_for_slot())
    }

    fn reads_the_user_after_the_merge(&self, task: &Task) -> bool {
        let written = &task.pending_user_inputs;
        if written.is_empty() || self.open_prs(task).next().is_some()
            || !task.final_presentation.as_ref().and_then(|delivery| self.interactions.get(delivery)).is_some_and(|delivery| self.merged_delivery(delivery)) {
            return false;
        }
        self.lifecycle_of(&task.id).is_ok_and(|lifecycle| lifecycle.pending_inputs().iter().any(|input| written.contains(input.as_str()))
            || lifecycle.turn().is_some() && self.turn_took_one_of(&task.id, written))
    }

    fn turn_took_one_of(&self, task: &TaskId, inputs: &BTreeSet<String>) -> bool {
        for record in self.lifecycle_journal.get(task).into_iter().flat_map(|journal| journal.iter().rev()) {
            match record {
                LifecycleRecord::TurnStarted { input, .. } | LifecycleRecord::InputConsumed { input } if inputs.contains(input) => return true,
                LifecycleRecord::TurnStarted { .. } | LifecycleRecord::TurnResumed { .. } | LifecycleRecord::TurnUnprompted { .. } => return false,
                _ => {}
            }
        }
        false
    }

    /// Something of `task` runs that takes a slot by itself: a command it handed Alondra, or a start,
    /// a turn or work of its node that no longer waits for the gate.
    pub fn works_now(&self, task: &Task) -> bool {
        runs_commands(task) || self.node_works(task)
    }

    fn node_works(&self, task: &Task) -> bool {
        self.node_works_unless(task, self.node_is_paused(task))
    }

    fn node_works_unless(&self, task: &Task, paused: bool) -> bool {
        !paused
            && self.lifecycle_of(&task.id).is_ok_and(|lifecycle| lifecycle.holds_slot() && !lifecycle.waits_for_slot())
    }

    fn node_is_paused(&self, task: &Task) -> bool {
        task.agent_id.as_ref().is_some_and(|agent| self.node_pause(agent).is_some())
    }

    /// Whether the gate counts `task` as working, given the one situation its task reads. A command
    /// of its own that runs counts whatever stopped its node.
    pub(super) fn takes_slot(&self, task: &Task, situation: Situation, nodes: &OpenNodeTasks<'_>) -> bool {
        if task.over() || situation.waits_for_the_user() || !task.owns_slot() && self.node_closes(task) && !runs_commands(task) {
            return false;
        }
        let held = matches!(task.turn_held, Some(TurnHold::Disk | TurnHold::Memory));
        runs_commands(task)
            || !situation.stopped() && !held && !nodes.paused(self, task) && (task.owns_slot() || self.node_works_unless(task, false))
    }

    /// Settles which tasks own a slot after a step: one that works gets it, and only one that ended
    /// or waits for another task loses it.
    pub fn settle_slots(&mut self, revision: Revision) {
        let nodes = OpenNodeTasks::new(self);
        let settled: Vec<(TaskId, Option<Revision>)> = self.tasks.values()
            .filter(|task| task.owns_slot() || !self.node_closes(task) || runs_commands(task))
            .filter_map(|task| {
                let orchestrator = task.agent_id.is_some() && task.agent_id == self.orchestrator_session;
                let since = if task.over() || task.archived || orchestrator {
                    None
                } else if runs_commands(task) || self.node_works_unless(task, nodes.paused(self, task)) {
                    task.slot_since.or(Some(revision))
                } else {
                    task.slot_since.filter(|_| !self.waits_for_other_tasks(&task.id))
                };
                (since != task.slot_since).then(|| (task.id.clone(), since))
            })
            .collect();
        for (id, since) in settled {
            self.tasks.get_mut(&id).expect("listed above").slot_since = since;
        }
    }

    fn waits_for_other_tasks(&self, task: &TaskId) -> bool {
        self.obligation_of(task).is_some_and(|obligation| obligation.owed == alondra_domain::Owed::Tasks)
    }

    /// The turn of `task` ended and nothing of its own runs. One the user just answered is not at a
    /// pause: it goes on with that answer.
    pub fn at_a_pause(&self, task: &Task) -> bool {
        !self.works_now(task) && !self.delivers_an_answer(&task.id)
    }

    /// The tasks at work beyond the limit now: those of `working` that own a slot, but for the first
    /// `limit` of them to get theirs. One that lends its slot takes no place among those.
    pub fn over_the_limit(&self, working: &BTreeSet<TaskId>, count: usize, limit: usize) -> OverTheLimit {
        let mut owners: Vec<(Revision, &TaskId)> = working.iter().filter_map(|id| self.tasks.get(id))
            .filter_map(|task| Some((task.slot_since?, &task.id))).collect();
        owners.sort_unstable();
        let by = count.saturating_sub(limit);
        let newest = if by == 0 { vec![] } else { owners.into_iter().skip(limit).rev().map(|(_, id)| id.clone()).collect() };
        OverTheLimit { newest, by }
    }

    /// The tasks that give their slot back: of those seen at work over the limit, before and `now`,
    /// the ones at a pause, the newest first. What ended the turn does not matter: one that now waits
    /// for the user, or that a usage limit stopped, no longer works and still gives its slot back.
    /// `goes_on` leaves out those the gate already let go on.
    pub fn slots_to_return(&self, before: &OverTheLimit, now: &OverTheLimit, goes_on: impl Fn(&TaskId) -> bool) -> BTreeSet<TaskId> {
        let seen: BTreeSet<&TaskId> = before.newest.iter().chain(&now.newest).collect();
        let mut paused: Vec<(Revision, &TaskId)> = seen.into_iter()
            .filter_map(|id| self.tasks.get(id)).filter(|task| self.at_a_pause(task) && !goes_on(&task.id))
            .filter_map(|task| Some((task.slot_since?, &task.id))).collect();
        paused.sort_unstable();
        paused.into_iter().rev().map(|(_, id)| id.clone()).take(before.by.max(now.by)).collect()
    }
}

/// The tasks the gate saw at work over the limit, the newest owner first, and by how many. It is
/// what the last look saw, never stored: a restart looks again.
#[derive(Clone, Debug, Default)]
pub struct OverTheLimit {
    newest: Vec<TaskId>,
    by: usize,
}

impl OverTheLimit {
    pub fn is_empty(&self) -> bool {
        self.by == 0
    }
}
