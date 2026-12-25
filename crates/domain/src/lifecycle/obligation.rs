use super::*;

/// Who owes a live task its next step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Party {
    User,
    Capacity(Capacity),
    /// Another task, or the merge of a PR, has to land first.
    Tasks,
    Provider,
    Alondra,
}

/// The next step a live task waits for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owed {
    /// The node's session starts.
    Start,
    /// An input reaches the node.
    HandInput,
    /// The provider reads an input it holds: its own evidence ends this, never a deadline.
    ReadInput,
    /// An answer to a permission or a question reaches the turn that asked it.
    HandDecision,
    /// The node hears that work it waited on ended.
    Wake,
    Turn,
    OwnWork,
    /// The orchestrator settles a stall, answers a node or reviews a plan.
    Answer,
    /// The orchestrator re-plans a task that waits for a cancelled task or whose launch plan was
    /// refused: cancel it, re-point it, or let it start without the dependency. Alondra hands it
    /// the open item each time the orchestrator rests, and never decides it for the orchestrator.
    Replan,
    Merge,
    Close,
    Room(Capacity),
    Tasks,
    /// The commands Alondra runs for the node end.
    Commands,
    User,
}

/// The next step of a live task, who owes it, and the revision since which it is owed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Obligation {
    pub party: Party,
    pub owed: Owed,
    pub since: Revision,
}

impl TaskLifecycle {
    /// Who owes the next step of the task. `None` only once it completed or was cancelled.
    pub fn obligation(&self) -> Option<Obligation> {
        self.owes().map(|(party, owed)| Obligation { party, owed, since: self.owed_since })
    }

    pub(super) fn owes(&self) -> Option<(Party, Owed)> {
        match &self.state {
            State::Completed | State::Cancelled => None,
            State::Finishing(_) => Some((Party::Alondra, Owed::Close)),
            State::Unstarted { .. } | State::InProgress(Progress::Queued { .. }) => Some(if self.plan_reviews.is_empty() {
                room(Capacity::Gate)
            } else {
                (Party::Alondra, Owed::Answer)
            }),
            State::AwaitingTasks { .. } => Some(if self.plan_reviews.is_empty() {
                (Party::Tasks, Owed::Tasks)
            } else {
                (Party::Alondra, Owed::Answer)
            }),
            State::InProgress(Progress::Executing { execution, .. }) => {
                Some(answer_on_its_way(&execution.0).unwrap_or_else(|| by_activity(&execution.0)))
            }
            State::InProgress(Progress::Waiting { cards, session, .. }) => {
                cards_owe(cards.iter()).or_else(|| session.execution().and_then(answer_on_its_way))
            }
            State::InProgress(Progress::Dependency { decisions, session, .. }) => Some(
                cards_owe(decisions.values())
                    .or_else(|| session.execution().and_then(answer_on_its_way))
                    .unwrap_or((Party::Tasks, Owed::Tasks)),
            ),
            State::Delivered(delivered) => Some(delivered_owes(delivered, self.post_merge().is_some())),
        }
    }
}

/// The next step of a delivered task. Work of the node's own that ended after its final result
/// wakes the node only while work after the merge needs it to hear that: otherwise the delivery
/// stays with whoever owes it, and the node takes no turn to repeat its report.
fn delivered_owes(delivered: &Delivered, works_after_merge: bool) -> (Party, Owed) {
    let execution = delivered.session.execution().filter(|execution| execution.resource != ResourceEvidence::Released);
    let session = || {
        execution.and_then(answer_on_its_way).or_else(|| {
            execution
                .filter(|execution| match &execution.activity {
                    Activity::Continuation(_) => works_after_merge || !execution.inbox.is_empty(),
                    activity => matches!(activity, Activity::Launching(_) | Activity::InputPending(_) | Activity::Turn { .. } | Activity::Awaiting(Await::Tasks(_))),
                })
                .map(|execution| {
                    if matches!(execution.activity, Activity::Awaiting(Await::Tasks(_))) {
                        cards_owe(delivered.decisions.values()).unwrap_or_else(|| by_activity(execution))
                    } else {
                        by_activity(execution)
                    }
                })
        })
    };
    let gate = || match &delivered.gate {
        DeliveryGate::Review => (Party::User, Owed::User),
        DeliveryGate::Blocked(_) => (Party::Tasks, Owed::Tasks),
        DeliveryGate::AwaitingMerge(_) => (Party::Alondra, Owed::Merge),
        DeliveryGate::Accepted => (Party::Alondra, Owed::Close),
    };
    let sent_back = || waits_for_an_execution(delivered).then_some((Party::Alondra, Owed::Start));
    match delivered.gate {
        DeliveryGate::Review => {
            let pauses = delivered.decisions.values().filter(|card| matches!(card.owner, Owner::Capacity(_)));
            cards_owe(pauses).or_else(session).or_else(sent_back).unwrap_or_else(gate)
        }
        _ => cards_owe(delivered.decisions.values()).or_else(session).unwrap_or_else(gate),
    }
}

/// What the user told a delivery under review waits for an execution to take it, the user's own
/// cards aside: no session runs, or the one there ended, and inputs are pending.
fn waits_for_an_execution(delivered: &Delivered) -> bool {
    let pending = match &delivered.session {
        Session::Absent(pending) => !pending.is_empty(),
        Session::Present(execution) => execution.resource == ResourceEvidence::Released && !execution_pending(execution).is_empty(),
    };
    pending && !delivered.decisions.values().any(|card| card.owner == Owner::User)
}

/// An answer the user or a policy gave that has not reached the turn yet owes its handing over,
/// whatever the execution is doing.
fn answer_on_its_way(execution: &Execution) -> Option<(Party, Owed)> {
    execution
        .callbacks
        .iter()
        .any(|state| matches!(state, CallbackState::Decided(_) | CallbackState::Answered(_)))
        .then_some((Party::Alondra, Owed::HandDecision))
}

/// The cards in the order `waits_on` reads them: the user's, then the narrowest capacity a pause
/// waits on, then the orchestrator's.
fn cards_owe<'a>(cards: impl Iterator<Item = &'a Card>) -> Option<(Party, Owed)> {
    match waits_on(cards)? {
        LiveState::WaitingUser(_) => Some((Party::User, Owed::User)),
        LiveState::WaitingCapacity(capacity) => Some(room(capacity)),
        _ => Some((Party::Alondra, Owed::Answer)),
    }
}

/// What the execution owes by what it does. Ended work of its own whose node was handed an input
/// meanwhile owes that input, which the turn the work ending opens would also take up.
fn by_activity(execution: &Execution) -> (Party, Owed) {
    match &execution.activity {
        Activity::Continuation(_) if !execution.inbox.is_empty() => (Party::Alondra, Owed::HandInput),
        Activity::Launching(_) => (Party::Alondra, Owed::Start),
        Activity::InputPending(input) if execution.held.contains(input) => (Party::Provider, Owed::ReadInput),
        Activity::InputPending(_) => (Party::Alondra, Owed::HandInput),
        Activity::Turn { .. } => (Party::Provider, Owed::Turn),
        Activity::OwnWork { .. } => (Party::Provider, Owed::OwnWork),
        Activity::Continuation(_) => (Party::Alondra, Owed::Wake),
        Activity::Awaiting(Await::Orchestrator(_)) => (Party::Alondra, Owed::Answer),
        Activity::Awaiting(Await::Machine) => room(Capacity::Machine),
        Activity::Awaiting(Await::Tasks(_)) => (Party::Tasks, Owed::Tasks),
        Activity::Awaiting(Await::Commands) => (Party::Alondra, Owed::Commands),
        Activity::Awaiting(Await::Github) => room(Capacity::Github),
        Activity::Awaiting(Await::User(_) | Await::Instruction) | Activity::Resting => (Party::User, Owed::User),
    }
}

fn room(capacity: Capacity) -> (Party, Owed) {
    (Party::Capacity(capacity), Owed::Room(capacity))
}
