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
    Usage,
    ProviderApi,
    Tasks,
    AlondraStep,
    /// The user paused it, or interrupted its turn.
    Paused,
}

impl RunningReason {
    pub const ALL: [Self; 10] = [Self::Working, Self::Commands, Self::Disk, Self::Memory, Self::Turn,
        Self::Usage, Self::ProviderApi, Self::Tasks, Self::AlondraStep, Self::Paused];
}

/// What the admission gate holds a turn that waits for, as its last look found it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TurnHold {
    Slot,
    Memory,
    Disk,
}

impl From<TurnHold> for RunningReason {
    fn from(hold: TurnHold) -> Self {
        match hold {
            TurnHold::Slot => Self::Turn,
            TurnHold::Memory => Self::Memory,
            TurnHold::Disk => Self::Disk,
        }
    }
}

impl DomainState {
    /// Why `task`, in progress, reads as running. Every state of its lifecycle gives one.
    pub fn running_reason(&self, task: &Task) -> RunningReason {
        if task.paused_in_queue.is_some() {
            return RunningReason::Paused;
        }
        let Ok(lifecycle) = self.lifecycle_of(&task.id) else { return RunningReason::AlondraStep };
        if self.paused_by_the_user(&lifecycle) {
            return task.turn_held.map_or(RunningReason::Paused, RunningReason::from);
        }
        if matches!(lifecycle.activity(), ActivityView::Working | ActivityView::OwnWork) && !lifecycle.host_released() {
            return RunningReason::Working;
        }
        if works_on_commands(task) {
            return RunningReason::Commands;
        }
        let held = |otherwise| task.turn_held.map_or(otherwise, RunningReason::from);
        if self.commands_wait_for_slot(task) && self.turn_passes_gate(&task.id) {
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
                _ if lifecycle.awaits() == Some(&Await::Machine) && self.held_pause(&task.id).is_none() && self.disk_short => RunningReason::Disk,
                _ => RunningReason::Memory,
            },
            Some(LiveState::WaitingCapacity(Capacity::Disk)) => RunningReason::Disk,
            Some(LiveState::WaitingCapacity(Capacity::Usage)) => RunningReason::Usage,
            Some(LiveState::WaitingCapacity(Capacity::ClaudeApi)) => RunningReason::ProviderApi,
            Some(LiveState::WaitingTask(_)) => RunningReason::Tasks,
            Some(LiveState::RunningCommands) => RunningReason::Commands,
        }
    }

    fn paused_by_the_user(&self, lifecycle: &TaskLifecycle) -> bool {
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
        for task in self.tasks.values() {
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
        self.lifecycle_of(task).is_ok_and(|lifecycle| lifecycle.waits_for_slot() || self.paused_by_the_user(&lifecycle)
            || matches!(lifecycle.live(), Some(LiveState::WaitingCapacity(Capacity::Gate | Capacity::Machine))))
            || self.tasks.get(task).is_some_and(|t| self.commands_wait_for_slot(t))
    }
}
