// implements: task-flow
//! The one state a task shows: seven situations every screen, count and the gate read, decided
//! once from its lifecycle, who owes its next step and the cards the inbox lists.
use super::*;
use alondra_domain::{Await, Capacity, FinishIntent, Owed, Owner, Party, TaskPhase, WaitReason};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Situation {
    Working(Doing),
    Waiting(WaitsFor),
    /// A card of the task that the inbox lists asks the user to answer or act.
    NeedsYou,
    /// The user paused it, or interrupted its turn.
    Paused,
    Delivered(Delivery),
    Finished,
    Cancelled,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Doing {
    Turn,
    OwnWork,
    /// The work its node said comes after its PR merged.
    AfterMerge,
    /// The commands its node handed Alondra with `run_command`: they run, so the task works.
    Commands,
    /// It holds a slot of the gate, and Alondra takes this step before its turn runs.
    Step(AlondraStep),
}

/// What a waiting task goes on with by itself once it arrives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WaitsFor {
    Slot,
    Machine,
    Disk,
    Usage,
    ProviderApi,
    Tasks,
    PlanReview,
    /// Its hosts failed in a row: the orchestrator finds out why it cannot start.
    CannotStart,
    Step(AlondraStep),
}

/// A short step Alondra itself owes the task.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AlondraStep {
    Starting,
    Delivering,
    Waking,
    Answering,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Delivery {
    ForReview,
    Blocked,
    /// Accepted: its PR merges or the task cleans up before closing.
    Closing,
}

/// What an open task counts as in the status header, the Live Activity and the Tasks list. The categories are
/// disjoint, so they add up to the open tasks, and they are declared in the order the list shows them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Tally {
    NeedsYou,
    Working,
    /// It waits for the room to start: a slot, the machine, the disk, a usage limit or the provider's API.
    Queued,
    Paused,
    /// It waits for something else: other tasks, a plan review, a step Alondra owes it, or its delivery.
    Waiting,
}

impl Situation {
    /// The category of a task that is not waiting for the user to look at its delivery; none once it ended.
    pub fn tally(self) -> Option<Tally> {
        Some(match self {
            Self::NeedsYou => Tally::NeedsYou,
            Self::Working(_) => Tally::Working,
            Self::Waiting(WaitsFor::Slot | WaitsFor::Machine | WaitsFor::Disk | WaitsFor::Usage | WaitsFor::ProviderApi) => Tally::Queued,
            Self::Paused => Tally::Paused,
            Self::Waiting(WaitsFor::Tasks | WaitsFor::PlanReview | WaitsFor::CannotStart | WaitsFor::Step(_)) | Self::Delivered(_) => Tally::Waiting,
            Self::Finished | Self::Cancelled => return None,
        })
    }
}

/// What the inbox lists of a task: whether a card of it other than its delivery asks the user to
/// answer or act, and whether a given card, or the one it is grouped under, is listed.
pub struct Listing<'a> {
    pub needs_you: bool,
    pub listed: &'a dyn Fn(&InteractionId) -> bool,
}

/// A task's situation, and the card its lifecycle waits on the user for that the inbox does not
/// list: a fault to show, never a «needs you» nobody can act on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reckoned {
    pub situation: Situation,
    pub unlisted: Option<InteractionId>,
}

impl From<Situation> for Reckoned {
    fn from(situation: Situation) -> Self {
        Self { situation, unlisted: None }
    }
}

impl Situation {
    /// A paused task whose next start already waits in the gate's queue waits for a slot, not for the user:
    /// the gate is the only thing that holds it. The queue is the daemon's, so it is told here, once.
    #[must_use]
    pub fn queued_at_gate(self, queued: bool) -> Self {
        match self {
            Self::Paused if queued => Self::Waiting(WaitsFor::Slot),
            other => other,
        }
    }
}

impl DomainState {
    /// A card the task's turn waits on that the user already answered: the answer is Alondra's to
    /// hand to the node, between the answer and the delivery outbox telling it.
    fn answered_wait(&self, card: &InteractionId) -> bool {
        self.interactions.get(card).is_some_and(|i| !i.withdrawn && Self::answered_question(i))
    }

    /// Whether what `task` waits for is the user's answer to one of its cards reaching its node:
    /// an answer the turn still waits on, a decision to hand over, or an input that answers a card.
    pub fn delivers_an_answer(&self, task: &TaskId) -> bool {
        let Ok(lifecycle) = self.lifecycle_of(task) else { return false };
        if lifecycle.obligation().is_some_and(|obligation| obligation.owed == Owed::HandDecision) {
            return true;
        }
        if let Some(Await::User(card)) = lifecycle.awaits() && self.answered_wait(card) {
            return true;
        }
        let pending = lifecycle.pending_inputs();
        self.lifecycle_journal.get(task).into_iter().flatten().any(|record| matches!(record,
            LifecycleRecord::Told { input, answers: Some(_), .. } if pending.iter().any(|pending| pending.as_str() == input.as_str())))
    }

    /// The user accepted its final delivery: what is left is Alondra's to do, not theirs.
    fn delivery_accepted(&self, task: &Task) -> bool {
        task.final_presentation.as_ref().and_then(|delivery| self.interactions.get(delivery)).is_some_and(|delivery| self.accepted(delivery))
    }

    /// The one state `task` shows, given what the inbox lists of it.
    pub fn situation(&self, task: &Task, listing: &Listing<'_>) -> Reckoned {
        self.situation_with(task, listing, || self.obligation_of(&task.id))
    }

    pub(crate) fn situation_with(&self, task: &Task, listing: &Listing<'_>, obligation: impl FnOnce() -> Option<alondra_domain::Obligation>) -> Reckoned {
        match task.state {
            TaskState::Done => return Situation::Finished.into(),
            TaskState::Cancelled => return Situation::Cancelled.into(),
            _ => {}
        }
        if runs_commands(task) && !task.closing() {
            return Situation::Working(Doing::Commands).into();
        }
        if listing.needs_you {
            return Situation::NeedsYou.into();
        }
        if self.task_activity(task) == Some(TaskActivity::NodeClosed) {
            return Situation::Waiting(WaitsFor::Slot).into();
        }
        let Ok(lifecycle) = self.lifecycle_of(&task.id) else { return without_lifecycle(task).into() };
        if lifecycle.phase() == TaskPhase::Delivered && self.node_closing(task) {
            return Situation::Delivered(Delivery::Closing).into();
        }
        if self.cannot_start(&task.id) {
            return Situation::Waiting(WaitsFor::CannotStart).into();
        }
        let Some(obligation) = obligation() else {
            return if lifecycle.phase() == TaskPhase::Cancelled { Situation::Cancelled } else { Situation::Finished }.into();
        };
        if task.queued() && !task.closing() {
            let hands = matches!(obligation.owed, Owed::HandInput | Owed::ReadInput | Owed::HandDecision) || self.task_handed_back(&task.id).is_some();
            return Situation::Waiting(if hands { WaitsFor::Step(AlondraStep::Delivering) } else { WaitsFor::Slot }).into();
        }
        match obligation.owed {
            Owed::Turn if self.work_after_merge(&task.id, &lifecycle).is_some() => return Situation::Working(Doing::AfterMerge).into(),
            Owed::Turn => return Situation::Working(Doing::Turn).into(),
            Owed::OwnWork => return Situation::Working(Doing::OwnWork).into(),
            _ => {}
        }
        let user_paused = lifecycle.cards().iter()
            .any(|(card, reason)| *reason == WaitReason::Pause && lifecycle.card_owner(card) == Some(Owner::User) && self.node_pause_card(card));
        if user_paused || lifecycle.awaits() == Some(&Await::Instruction) {
            return Situation::Paused.into();
        }
        if obligation.party == Party::User {
            let waited: Vec<InteractionId> = lifecycle.cards().into_iter()
                .filter(|(card, _)| lifecycle.card_owner(card) == Some(Owner::User))
                .map(|(card, _)| card.clone())
                .chain(match lifecycle.awaits() {
                    Some(Await::User(card)) => Some(card.clone()),
                    _ => None,
                })
                .collect();
            if waited.iter().any(|card| self.answered_wait(card)) {
                return Situation::Waiting(WaitsFor::Step(AlondraStep::Delivering)).into();
            }
            if let Some(card) = waited.iter().find(|card| !(listing.listed)(card)).cloned() {
                return Reckoned { situation: Situation::Waiting(WaitsFor::Step(AlondraStep::Answering)), unlisted: Some(card) };
            }
            if !waited.is_empty() && lifecycle.phase() != TaskPhase::Delivered {
                return Situation::NeedsYou.into();
            }
        }
        if lifecycle.phase() == TaskPhase::Delivered {
            match obligation.owed {
                Owed::User if self.task_handed_back(&task.id).is_some() => return Situation::Waiting(WaitsFor::Step(AlondraStep::Delivering)).into(),
                Owed::User if self.delivery_accepted(task) => return Situation::Delivered(Delivery::Closing).into(),
                Owed::User => return Situation::Delivered(Delivery::ForReview).into(),
                Owed::Tasks => return Situation::Waiting(WaitsFor::Tasks).into(),
                Owed::Merge | Owed::Close => return Situation::Delivered(Delivery::Closing).into(),
                _ => {}
            }
        }
        if lifecycle.finishing_intent() == Some(FinishIntent::Cancel) {
            return Situation::Cancelled.into();
        }
        if task.owns_slot() && matches!(obligation.owed, Owed::Start | Owed::Room(Capacity::Gate)) {
            return match task.turn_held {
                Some(crate::running_reason::TurnHold::Memory) => Situation::Waiting(WaitsFor::Machine),
                Some(crate::running_reason::TurnHold::Disk) => Situation::Waiting(WaitsFor::Disk),
                _ if self.goes_on_in_its_slot(task) => Situation::Working(Doing::Step(AlondraStep::Starting)),
                _ => Situation::Waiting(WaitsFor::Step(AlondraStep::Starting)),
            }.into();
        }
        let step = match obligation.owed {
            Owed::Start => Some(AlondraStep::Starting),
            Owed::HandInput | Owed::ReadInput | Owed::HandDecision => Some(AlondraStep::Delivering),
            Owed::Wake => Some(AlondraStep::Waking),
            _ => None,
        };
        if let Some(step) = step {
            return if self.goes_on_in_its_slot(task) { Situation::Working(Doing::Step(step)) } else { Situation::Waiting(WaitsFor::Step(step)) }.into();
        }
        Situation::Waiting(match obligation.owed {
            Owed::Room(Capacity::Gate) => WaitsFor::Slot,
            Owed::Room(Capacity::Machine) => WaitsFor::Machine,
            Owed::Room(Capacity::Disk) => WaitsFor::Disk,
            Owed::Room(Capacity::Usage) => WaitsFor::Usage,
            Owed::Room(Capacity::ClaudeApi) => WaitsFor::ProviderApi,
            Owed::Tasks => WaitsFor::Tasks,
            Owed::Answer if !lifecycle.plan_reviews().is_empty() => WaitsFor::PlanReview,
            Owed::Commands => return Situation::Working(Doing::Commands).into(),
            Owed::Merge | Owed::Close => return Situation::Delivered(Delivery::Closing).into(),
            Owed::Answer | Owed::Replan | Owed::User | Owed::Turn | Owed::OwnWork | Owed::Start | Owed::HandInput | Owed::ReadInput | Owed::HandDecision | Owed::Wake => WaitsFor::Step(AlondraStep::Answering),
        }).into()
    }
}

fn without_lifecycle(task: &Task) -> Situation {
    match task.state {
        TaskState::NotStarted => Situation::Waiting(WaitsFor::Slot),
        TaskState::Running => Situation::Waiting(WaitsFor::Step(AlondraStep::Starting)),
        TaskState::NeedsYou => Situation::Waiting(WaitsFor::Step(AlondraStep::Answering)),
        TaskState::AwaitingBlocker => Situation::Waiting(WaitsFor::Tasks),
        TaskState::ForYourReview => Situation::Delivered(Delivery::ForReview),
        TaskState::WaitingDependency => Situation::Waiting(WaitsFor::Tasks),
        TaskState::Closing if task.cancelled() => Situation::Cancelled,
        TaskState::Closing => Situation::Delivered(Delivery::Closing),
        TaskState::Done => Situation::Finished,
        TaskState::Cancelled => Situation::Cancelled,
    }
}

impl Situation {
    /// The situation a task in `live` reads, so a screen test reaches every state without building its history.
    pub(crate) fn of_live(live: &alondra_domain::LiveState) -> Self {
        use alondra_domain::{LiveState, Step, Worker};
        match live {
            LiveState::Working(Worker::Turn) => Self::Working(Doing::Turn),
            LiveState::Working(Worker::OwnWork) => Self::Working(Doing::OwnWork),
            LiveState::Working(Worker::AfterMerge) => Self::Working(Doing::AfterMerge),
            LiveState::Working(Worker::Alondra(Step::Starting)) => Self::Waiting(WaitsFor::Step(AlondraStep::Starting)),
            LiveState::Working(Worker::Alondra(Step::Delivering)) => Self::Waiting(WaitsFor::Step(AlondraStep::Delivering)),
            LiveState::Working(Worker::Alondra(Step::Waking)) => Self::Waiting(WaitsFor::Step(AlondraStep::Waking)),
            LiveState::Working(Worker::Alondra(Step::Answering)) => Self::Waiting(WaitsFor::Step(AlondraStep::Answering)),
            LiveState::Working(Worker::Alondra(Step::Merging | Step::Finishing)) => Self::Delivered(Delivery::Closing),
            LiveState::WaitingUser(cards) if cards.iter().all(|card| card.0.starts_with("delivery")) => Self::Delivered(Delivery::ForReview),
            LiveState::WaitingUser(cards) if cards.iter().all(|card| card.0.starts_with(crate::NODE_PAUSE_PREFIX)) => Self::Paused,
            LiveState::WaitingUser(_) => Self::NeedsYou,
            LiveState::WaitingCapacity(Capacity::Gate) => Self::Waiting(WaitsFor::Slot),
            LiveState::WaitingCapacity(Capacity::Machine) => Self::Waiting(WaitsFor::Machine),
            LiveState::WaitingCapacity(Capacity::Disk) => Self::Waiting(WaitsFor::Disk),
            LiveState::WaitingCapacity(Capacity::Usage) => Self::Waiting(WaitsFor::Usage),
            LiveState::WaitingCapacity(Capacity::ClaudeApi) => Self::Waiting(WaitsFor::ProviderApi),
            LiveState::WaitingTask(_) => Self::Waiting(WaitsFor::Tasks),
            LiveState::RunningCommands => Self::Working(Doing::Commands),
            LiveState::Paused => Self::Paused,
        }
    }
}
