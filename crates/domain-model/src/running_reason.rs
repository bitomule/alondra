// implements: running-reason/declared-wait
//! Why a task in progress reads as running: exactly one reason from a closed list, derived from
//! its lifecycle and what the admission gate holds its turn for, and stored with the task.
use super::*;
use serde::{Deserialize, Serialize};
use alondra_domain::{ActivityView, Await, Capacity, LiveState, Owner, TaskLifecycle, TaskPhase, WaitReason, Worker, Step};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunningReason {
    Working,
    Commands,
    Disk,
    Memory,
    /// A slot of the admission gate.
    Turn,
    /// Its program is being updated.
    Update,
    Usage,
    ProviderApi,
    /// GitHub answering again after its rate limit held back the task's delivery.
    Github,
    Tasks,
    AlondraStep,
    /// The user paused it, or interrupted its turn.
    Paused,
}

impl RunningReason {
    pub const ALL: [Self; 12] = [Self::Working, Self::Commands, Self::Disk, Self::Memory, Self::Turn, Self::Update,
        Self::Usage, Self::ProviderApi, Self::Github, Self::Tasks, Self::AlondraStep, Self::Paused];
}

/// What the admission gate holds a turn that waits for, as its last look found it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TurnHold {
    Slot,
    Memory,
    Disk,
    Update,
}

impl From<TurnHold> for RunningReason {
    fn from(hold: TurnHold) -> Self {
        match hold {
            TurnHold::Slot => Self::Turn,
            TurnHold::Memory => Self::Memory,
            TurnHold::Disk => Self::Disk,
            TurnHold::Update => Self::Update,
        }
    }
}

impl DomainState {
    /// Why `task`, in progress, reads as running. Every state of its lifecycle gives one.
    pub fn running_reason(&self, task: &Task) -> RunningReason {
        if task.paused_in_queue.is_some() {
            return RunningReason::Paused;
        }
        if super::runs_commands(task) {
            return RunningReason::Commands;
        }
        if task.queued() {
            return task.turn_held.map_or(RunningReason::Turn, RunningReason::from);
        }
        match self.unslotted_reason(task) {
            RunningReason::Turn if self.lifecycle_of(&task.id).is_ok_and(|lifecycle| self.paused_by_the_user(&lifecycle)) => RunningReason::Turn,
            RunningReason::Turn | RunningReason::AlondraStep if self.starts_its_turn(task) => RunningReason::Working,
            RunningReason::Turn => RunningReason::AlondraStep,
            reason => reason,
        }
    }

    /// A task at work in its own slot whose host is up and whose turn Alondra is about to run: it hands it
    /// an input or wakes it.
    fn starts_its_turn(&self, task: &Task) -> bool {
        self.goes_on_in_its_slot(task) && !self.lifecycle_of(&task.id).is_ok_and(|lifecycle| lifecycle.host_released()) && (task.slot.waits() || matches!(self.live_state(&task.id),
            Some(LiveState::Working(Worker::Alondra(Step::Starting | Step::Delivering | Step::Waking)))))
    }

    /// The reason of a task that is not in the queue: what its lifecycle says. A node the user paused and
    /// resumed waits for its turn in the gate's queue of resumes, which is not the tasks' queue.
    fn unslotted_reason(&self, task: &Task) -> RunningReason {
        let Ok(lifecycle) = self.lifecycle_of(&task.id) else { return RunningReason::AlondraStep };
        if self.paused_by_the_user(&lifecycle) {
            return task.turn_held.map_or(RunningReason::Paused, RunningReason::from);
        }
        if matches!(lifecycle.activity(), ActivityView::Working | ActivityView::OwnWork) && !lifecycle.host_released() {
            return RunningReason::Working;
        }
        let held = |otherwise| task.turn_held.map_or(otherwise, RunningReason::from);
        if self.commands_wait_for_slot(task) && self.waits_for_turn(&task.id) {
            return held(RunningReason::Turn);
        }
        match self.live_state(&task.id) {
            None => RunningReason::AlondraStep,
            Some(LiveState::Paused) => RunningReason::Paused,
            // A turn or work whose host is closed goes on only once the gate gives it a host.
            Some(LiveState::Working(Worker::Turn | Worker::OwnWork | Worker::AfterMerge)) if lifecycle.host_released() => held(RunningReason::Turn),
            Some(LiveState::Working(Worker::Turn | Worker::OwnWork | Worker::AfterMerge)) => RunningReason::Working,
            Some(LiveState::Working(Worker::Alondra(Step::Starting | Step::Delivering | Step::Waking))) =>
                held(if lifecycle.host_released() { RunningReason::Turn } else { RunningReason::AlondraStep }),
            Some(LiveState::Working(Worker::Alondra(Step::Answering | Step::Merging | Step::Finishing))) => RunningReason::AlondraStep,
            Some(LiveState::WaitingUser(_)) => RunningReason::AlondraStep,
            Some(LiveState::WaitingCapacity(Capacity::Gate)) => held(RunningReason::Turn),
            Some(LiveState::WaitingCapacity(Capacity::Machine)) => match task.turn_held {
                Some(TurnHold::Disk) => RunningReason::Disk,
                Some(TurnHold::Memory) => RunningReason::Memory,
                Some(TurnHold::Update) => RunningReason::Update,
                _ => RunningReason::Memory,
            },
            Some(LiveState::WaitingCapacity(Capacity::Disk)) => RunningReason::Disk,
            Some(LiveState::WaitingCapacity(Capacity::Usage)) => RunningReason::Usage,
            Some(LiveState::WaitingCapacity(Capacity::ClaudeApi)) => RunningReason::ProviderApi,
            Some(LiveState::WaitingCapacity(Capacity::Github)) => RunningReason::Github,
            Some(LiveState::WaitingTask(_)) => RunningReason::Tasks,
            Some(LiveState::RunningCommands) => RunningReason::Commands,
        }
    }

    pub(crate) fn paused_by_the_user(&self, lifecycle: &TaskLifecycle) -> bool {
        lifecycle.awaits() == Some(&Await::Instruction) || lifecycle.cards().into_iter().any(|(card, reason)|
            reason == WaitReason::Pause && lifecycle.card_owner(card) == Some(Owner::User) && self.node_pause_card(card))
    }

    /// A task in progress, whether its list badge says it runs or that it waits for other tasks.
    fn in_progress(&self, task: &Task) -> bool {
        task.state == TaskState::Running || task.state == TaskState::WaitingDependency && task.started
            && self.lifecycle_of(&task.id).is_ok_and(|lifecycle| lifecycle.phase() == TaskPhase::InProgress)
    }

    /// Writes the reason of every task that reads as running, and drops it from the others, with
    /// what the gate held of a turn that no longer waits.
    pub fn record_running_reasons(&mut self) {
        let mut updates = vec![];
        for task in self.unsettled_tasks() {
            let turn_held = task.turn_held.filter(|_| !task.state.terminal() && self.turn_may_be_held(&task.id));
            let reason = self.in_progress(task).then(|| {
                let reason = if turn_held == task.turn_held {
                    self.running_reason(task)
                } else {
                    self.running_reason(&Task { turn_held, ..task.clone() })
                };
                if task.state == TaskState::WaitingDependency && reason == RunningReason::AlondraStep {
                    RunningReason::Tasks
                } else {
                    reason
                }
            });
            if reason != task.running_reason || turn_held != task.turn_held {
                updates.push((task.id.clone(), reason, turn_held));
            }
        }
        for (id, reason, turn_held) in updates {
            let task = self.tasks.get_mut(&id).unwrap();
            task.running_reason = reason;
            task.turn_held = turn_held;
        }
    }

    /// Whether something of `task` still waits for a turn the gate gives.
    pub fn turn_may_be_held(&self, task: &TaskId) -> bool {
        self.tasks.get(task).is_some_and(|t| t.slot.waits() || self.starts_in_its_slot(t))
            || self.lifecycle_of(task).is_ok_and(|lifecycle| self.paused_by_the_user(&lifecycle)
                || matches!(lifecycle.live(), Some(LiveState::WaitingCapacity(Capacity::Machine))))
    }
}
