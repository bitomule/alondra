// implements: task-flow
//! Whose the working slots are, and which tasks wait for one. A task that got a slot owns it until
//! it ends or waits for another task, and only the task's state machine says so (`settle_slots`,
//! `GrantSlot`, `ReturnSlots`). Whether it uses its slot or lends it is never stored: it is read
//! from the task's situation, the one every screen reads. The host of a task is a fact apart: its
//! end takes no slot away.
use super::situation::{Delivery, Situation, WaitsFor};
use super::*;
use crate::running_reason::TurnHold;
use alondra_core::model::Millis;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// One start of a task's host: the execution it runs and the owner that started it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct HostIncarnation {
    pub generation: u64,
    pub owner: u64,
}

/// What Alondra knows of the host a task records: only a proved death lets another one start.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Liveness {
    Alive,
    Dead,
    /// Its owner is gone and neither a new one nor the end of its process has settled it.
    Unknown,
}

/// What a task asks of the gate in its current state, read from its lifecycle, its commands and
/// its cards. Never stored: every step derives it again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Demand {
    Nothing,
    /// The user holds it: it asks nothing, and keeps the time it started waiting for its turn.
    Paused,
    /// Something it goes on with waits for the gate's word.
    Turn,
}

/// A turn that waits for the gate's word; `since` is when it started waiting, once the gate saw it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct TurnWait {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    since: Option<Millis>,
}

/// What a task keeps beside since when its slot is its own: its host, and the turn it waits for.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskSlot {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    host: Option<HostIncarnation>,
    /// What was last proved of its last host, when that is not that it runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    proved: Option<Liveness>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    waits: Option<TurnWait>,
    /// When it started waiting for the turn a pause interrupted: it goes back to the queue there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    kept_since: Option<Millis>,
}

impl TaskSlot {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    pub fn host(&self) -> Option<HostIncarnation> {
        self.host
    }

    /// A turn waits for the gate's word, or keeps the place in the queue a pause took it from.
    pub(crate) fn holds_a_wait(&self) -> bool {
        self.waits.is_some() || self.kept_since.is_some()
    }

    /// A turn of the task waits for the gate's word, whether or not it owns a slot.
    pub fn waits(&self) -> bool {
        self.waits.is_some()
    }

    pub fn waits_since(&self) -> Option<Millis> {
        self.waits.and_then(|wait| wait.since)
    }

    /// Brings what waits to what the task asks of the gate now.
    pub fn settle(&mut self, demand: Demand) {
        match demand {
            Demand::Nothing => (self.waits, self.kept_since) = (None, None),
            Demand::Paused => {
                self.kept_since = self.waits_since().or(self.kept_since);
                self.waits = None;
            }
            Demand::Turn => {
                let kept = self.kept_since.take();
                self.waits.get_or_insert(TurnWait { since: kept });
            }
        }
    }

    /// The gate saw it waiting at `at`.
    pub fn stamp(&mut self, at: Millis) {
        if let Some(TurnWait { since: since @ None }) = &mut self.waits {
            *since = Some(at);
        }
    }

    /// The time it started waiting, as an older gate recorded it: the earlier of the two wins.
    pub fn import(&mut self, since: Millis) {
        if let Some(wait) = &mut self.waits {
            wait.since = Some(wait.since.map_or(since, |current| current.min(since)));
        }
    }

    pub fn host_started(&mut self, incarnation: HostIncarnation) {
        self.host = Some(incarnation);
        self.proved = None;
    }

    /// A host of the task exited: only the current one is the task's, and the exit of one it
    /// replaced changes nothing.
    pub fn host_exited(&mut self, incarnation: HostIncarnation) {
        if self.host == Some(incarnation) {
            self.host_gone();
        }
    }

    pub fn liveness(&self) -> Liveness {
        match self.host {
            Some(_) if self.proved == Some(Liveness::Unknown) => Liveness::Unknown,
            Some(_) => Liveness::Alive,
            None => Liveness::Dead,
        }
    }

    /// Its last host ended and no other started since: a turn left open runs nowhere.
    pub fn host_is_gone(&self) -> bool {
        self.host.is_none() && self.proved == Some(Liveness::Dead)
    }

    /// Alondra started and no owner has attached to the host yet.
    pub fn owner_lost(&mut self) {
        if self.host.is_some() {
            self.proved = Some(Liveness::Unknown);
        }
    }

    /// No host could take the task. The one recorded, if any, was not seen to end.
    pub fn start_failed(&mut self) {
        match self.host {
            Some(_) => self.owner_lost(),
            None => self.host_gone(),
        }
    }

    /// A new execution of the task was admitted: how the host of the one before ended is past.
    pub fn execution_admitted(&mut self) {
        if self.host.is_none() {
            self.proved = None;
        }
    }

    fn host_gone(&mut self) {
        self.host = None;
        self.proved = Some(Liveness::Dead);
    }

    /// Alondra started: `alive` is the host an owner attached to, if any. A host whose process still
    /// exists with no owner attached (`unknown`) stays until a fact settles it.
    pub fn reconcile(&mut self, alive: Option<HostIncarnation>, unknown: bool) {
        match alive {
            Some(incarnation) => self.host_started(incarnation),
            None if unknown => self.owner_lost(),
            None if self.host.is_some() => self.host_gone(),
            None => {}
        }
    }
}

impl Situation {
    fn waits_for_the_user(self) -> bool {
        matches!(self, Self::NeedsYou | Self::Delivered(Delivery::ForReview))
    }

    /// Nobody can move the task, or it waits for another one: it works in no slot meanwhile.
    fn stopped(self) -> bool {
        matches!(self, Self::Paused | Self::Waiting(WaitsFor::Usage | WaitsFor::ProviderApi | WaitsFor::Github | WaitsFor::Machine | WaitsFor::Disk | WaitsFor::Update | WaitsFor::Tasks | WaitsFor::CannotStart))
    }
}

impl Task {
    pub fn owns_slot(&self) -> bool {
        self.slot_since.is_some()
    }

    /// It waits in the queue for a slot: a turn is owed to it and it owns none.
    pub fn queued(&self) -> bool {
        !self.owns_slot() && self.slot.waits()
    }

    /// Its delivery was accepted or it was cancelled, and what is left is Alondra ending it.
    pub fn closing(&self) -> bool {
        self.state.terminal() || self.state == TaskState::Closing || self.wrap_up.asked_at.is_some()
    }
}

/// The tasks of each node that have not ended, in id order, found in one pass: what tells whether
/// each node of a step is paused without looking through every task once per node.
#[derive(Default)]
pub(super) struct OpenNodeTasks<'a>(BTreeMap<&'a AgentId, Vec<&'a Task>>);

impl<'a> OpenNodeTasks<'a> {
    pub(super) fn new(state: &'a DomainState) -> Self {
        let mut open = Self::default();
        for task in state.unsettled_tasks().inspect(|_| crate::measure::task_read()) {
            open.add(task);
        }
        open
    }

    /// Counts `task`, given in id order, among those of its node.
    pub(super) fn add(&mut self, task: &'a Task) {
        if let Some(agent) = task.agent_id.as_ref().filter(|_| !task.state.terminal()) {
            self.0.entry(agent).or_default().push(task);
        }
    }

    pub(super) fn paused(&self, state: &DomainState, task: &Task) -> bool {
        self.pause(state, task).is_some()
    }

    /// The pause of the node of `task`. A node with only ended tasks has none; one whose open tasks
    /// are all archived may have ended another later, so its tasks are all looked through.
    pub(super) fn pause(&self, state: &DomainState, task: &Task) -> Option<Pause> {
        let (agent, open) = self.0.get_key_value(task.agent_id.as_ref()?)?;
        if open.iter().all(|task| task.archived) {
            return state.node_pause(agent);
        }
        state.node_pause_of(agent, crate::node_machine::current_of(open))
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
        runs_commands(task)
            || !situation.stopped() && !self.waits_for_room(task) && !nodes.paused(self, task) && (task.owns_slot() || self.node_works_unless(task, false))
    }

    /// The Mac has no room for the host its turn needs, or its program is being updated.
    fn waits_for_room(&self, task: &Task) -> bool {
        matches!(task.turn_held, Some(TurnHold::Disk | TurnHold::Memory | TurnHold::Update))
    }

    /// `task` owns a slot and no node runs it: what starts one passes the gate, which holds it only for
    /// the room it needs on the Mac.
    pub fn starts_in_its_slot(&self, task: &Task) -> bool {
        use alondra_domain::{Capacity, Owed};
        task.owns_slot() && !task.closing() && self.lifecycle_of(&task.id).is_ok_and(|lifecycle| lifecycle.execution().is_none()
            && lifecycle.obligation().is_some_and(|obligation| matches!(obligation.owed, Owed::Start | Owed::Room(Capacity::Gate))))
    }

    /// The gate governs the node of `task`: a node of the Agent SDK that is not the orchestrator. Only
    /// these count as working in a slot.
    pub fn governed(&self, task: &Task) -> bool {
        task.agent_id.as_ref().is_some_and(|agent| Some(agent) != self.orchestrator_session.as_ref()
            && super::read_index::admitted_through_sdk(self, &task.id, agent))
    }

    /// `task` owns a slot, the gate governs its node and nothing stops it: what Alondra does before its
    /// turn runs is its work.
    pub(crate) fn goes_on_in_its_slot(&self, task: &Task) -> bool {
        task.owns_slot() && !task.closing() && !self.waits_for_room(task) && self.governed(task) && !self.node_is_paused(task)
    }

    /// Settles which tasks own a slot after a step, and which wait for a turn: one that works gets
    /// a slot, and only one that ended or waits for another task loses it.
    pub fn settle_slots(&mut self, revision: Revision) {
        let tasks: Vec<&Task> = self.unsettled_tasks().collect();
        let index = self.fact_index_of(&tasks);
        let settled: Vec<(TaskId, Option<Revision>, TaskSlot, Option<TurnHold>)> = tasks.into_iter()
            .filter(|task| task.owns_slot() || !task.slot.is_empty() || !task.closing() || !task.command_runs.is_empty())
            .filter_map(|task| {
                let orchestrator = task.agent_id.is_some() && task.agent_id == self.orchestrator_session;
                let since = if task.over() || task.archived || orchestrator {
                    None
                } else if runs_commands(task)
                    || (task.owns_slot() || !self.node_closes(task)) && self.node_works_unless(task, index.nodes.paused(self, task)) {
                    task.slot_since.or(Some(revision))
                } else {
                    task.slot_since.filter(|_| !self.waits_for_other_tasks(&task.id))
                };
                let demand = self.slot_demand_in(&index, task);
                let let_go = demand == Demand::Paused && task.slot.waits() && task.turn_held == Some(TurnHold::Slot);
                let turn_held = task.turn_held.filter(|_| !let_go);
                let mut slot = task.slot.clone();
                slot.settle(demand);
                (since != task.slot_since || slot != task.slot || turn_held != task.turn_held).then(|| (task.id.clone(), since, slot, turn_held))
            })
            .collect();
        drop(index);
        for (id, since, slot, turn_held) in settled {
            let task = self.tasks.get_mut(&id).expect("listed above");
            task.slot_since = since;
            task.slot = slot;
            task.turn_held = turn_held;
        }
    }

    /// Whether settling the slots would change nothing in the tasks `unsettled_tasks` leaves out.
    #[doc(hidden)]
    pub fn settled_tasks_stay_so(&self) -> bool {
        let unsettled: BTreeSet<&TaskId> = self.unsettled_tasks().map(|task| &task.id).collect();
        let index = self.fact_index();
        self.tasks.values().filter(|task| !unsettled.contains(&task.id))
            .all(|task| self.slot_demand_in(&index, task) == Demand::Nothing && !runs_commands(task))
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

/// What a task that lent its slot came back from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CameBack {
    /// The user answered it, or sent its delivery back.
    Answer,
    /// A pause ended: the user's, or one for the Mac, its account's usage or its provider.
    Pause,
}

/// Which tasks came back to their slot with every other one taken, and from what, as far as the gate
/// saw it. Never stored: after a restart nobody knows why more tasks than the limit work.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Returns {
    /// What the tasks that lend their slot wait for the end of.
    lent: BTreeMap<TaskId, CameBack>,
    /// The tasks at work that came back when no slot was free.
    back: BTreeMap<TaskId, CameBack>,
}

impl Returns {
    /// What the gate knows once it sees `working`, the tasks behind a count of `count`, with `limit` slots.
    #[must_use]
    pub fn seeing(&self, state: &DomainState, working: &BTreeSet<TaskId>, count: usize, limit: usize) -> Self {
        let known = |task: &TaskId| self.back.get(task).or_else(|| self.lent.get(task)).copied();
        let lent = state.tasks.values().filter(|task| task.owns_slot() && !working.contains(&task.id))
            .filter_map(|task| Some((task.id.clone(), state.lends_for(task).or_else(|| known(&task.id))?))).collect();
        let back = if count > limit { working.iter().filter_map(|task| Some((task.clone(), known(task)?))).collect() } else { BTreeMap::new() };
        Self { lent, back }
    }

    /// What every task beyond the limit came back from: none while nobody knows it of all of them, or
    /// they came back from different things.
    pub fn cause(&self, count: usize, limit: usize) -> Option<CameBack> {
        let over = count.checked_sub(limit).filter(|over| *over > 0)?;
        let mut causes = self.back.values().copied();
        let first = causes.next()?;
        (self.back.len() >= over && causes.all(|cause| cause == first)).then_some(first)
    }
}

impl DomainState {
    /// What the task that lends its slot waits for the end of, when that is a pause or the user.
    fn lends_for(&self, task: &Task) -> Option<CameBack> {
        if self.node_is_paused(task) {
            return Some(CameBack::Pause);
        }
        self.obligation_of(&task.id).is_some_and(|obligation| obligation.party == alondra_domain::Party::User).then_some(CameBack::Answer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ONE: HostIncarnation = HostIncarnation { generation: 1, owner: 1 };
    const TWO: HostIncarnation = HostIncarnation { generation: 1, owner: 2 };

    fn waiting_since(since: Millis) -> TaskSlot {
        let mut slot = TaskSlot::default();
        slot.settle(Demand::Turn);
        slot.stamp(since);
        slot
    }

    #[test]
    fn a_host_that_exits_before_its_turn_leaves_the_turn_waiting_where_it_was() {
        let mut slot = waiting_since(10);
        slot.host_started(ONE);
        slot.host_exited(ONE);
        slot.settle(Demand::Turn);
        assert_eq!((slot.host(), slot.waits_since()), (None, Some(10)));
    }

    #[test]
    fn the_exit_of_a_replaced_host_changes_nothing() {
        let mut slot = TaskSlot::default();
        slot.host_started(ONE);
        slot.host_started(TWO);
        slot.host_exited(ONE);
        assert_eq!(slot.host(), Some(TWO));
    }

    #[test]
    fn a_turn_the_gate_already_saw_keeps_its_time_and_a_new_one_has_none() {
        let mut slot = waiting_since(10);
        slot.stamp(20);
        assert_eq!(slot.waits_since(), Some(10));
        slot.settle(Demand::Nothing);
        assert!(slot.is_empty());
        slot.settle(Demand::Turn);
        assert_eq!((slot.waits(), slot.waits_since()), (true, None));
    }

    #[test]
    fn a_pause_keeps_the_place_in_the_queue() {
        let mut slot = waiting_since(10);
        slot.settle(Demand::Paused);
        assert!(!slot.waits());
        slot.settle(Demand::Turn);
        assert_eq!(slot.waits_since(), Some(10));
    }

    #[test]
    fn an_older_queue_time_is_read_once() {
        let mut slot = waiting_since(20);
        slot.import(15);
        assert_eq!(slot.waits_since(), Some(15));
        let mut idle = TaskSlot::default();
        idle.import(15);
        assert!(idle.is_empty(), "a task that waits for no turn takes no time from the file");
    }

    #[test]
    fn a_start_of_alondra_keeps_the_host_that_lives_or_may_live_and_no_other() {
        let mut slot = TaskSlot::default();
        slot.host_started(ONE);
        slot.reconcile(Some(ONE), false);
        assert_eq!((slot.host(), slot.liveness()), (Some(ONE), Liveness::Alive));
        slot.reconcile(None, true);
        assert_eq!((slot.host(), slot.liveness()), (Some(ONE), Liveness::Unknown));
        slot.reconcile(None, false);
        assert_eq!((slot.host(), slot.liveness(), slot.host_is_gone()), (None, Liveness::Dead, true));
        slot.execution_admitted();
        assert!(!slot.host_is_gone(), "what is starting is not a turn whose host ended");
    }

    fn came_back(back: &[(&str, CameBack)]) -> Returns {
        Returns { lent: BTreeMap::new(), back: back.iter().map(|(task, cause)| (TaskId::from(*task), *cause)).collect() }
    }

    #[test]
    fn the_cause_is_told_only_when_every_task_beyond_the_limit_has_the_same() {
        use CameBack::{Answer, Pause};
        for (back, count, cause) in [
            (vec![], 6, None),
            (vec![("t-a", Answer)], 5, None),
            (vec![("t-a", Answer)], 6, Some(Answer)),
            (vec![("t-a", Pause), ("t-b", Pause)], 7, Some(Pause)),
            (vec![("t-a", Answer)], 7, None),
            (vec![("t-a", Answer), ("t-b", Pause)], 7, None),
        ] {
            assert_eq!(came_back(&back).cause(count, 5), cause, "{back:?} with {count} at work");
        }
    }
}
