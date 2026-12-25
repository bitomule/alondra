//! Who an open task waits for. Every open task is in exactly one of these hands: its node works on
//! it, the gate holds it until there is room (capacity, memory, disk, usage, or a retry Alondra
//! scheduled), another open task holds it, the orchestrator re-plans it (a task it waited for was
//! cancelled, or its plan was refused), the user holds it (a card, a review, their pause), or it is closing. A task in nobody's hands is a bug: `holder` names it, and `react` and
//! `after_failure` are the decisions that keep every task in someone's.
use super::*;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Holder {
    Node,
    Gate(GateCause),
    Task(TaskId),
    /// It waits for a task that was cancelled, or its launch plan was refused: the orchestrator,
    /// which planned it, re-plans it.
    Orchestrator,
    User(UserCause),
    Closing,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GateCause {
    /// It waits for room: the node limit, memory, disk or usage.
    Room,
    /// Its last start failed and Alondra tries again at this time.
    Retry { at: i64 },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UserCause {
    Card(InteractionId),
    Review,
    Paused,
}

/// An open task nobody will move: what it lacks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ownerless {
    pub task: TaskId,
    pub why: &'static str,
}

/// What the daemon knows of how a task gets going, beside the domain state.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StartFacts {
    pub planned: bool,
    pub start: Start,
    pub node: NodeFact,
    /// The user paused it.
    pub held: bool,
    /// The user closed its node; a relaunch starts in that node's folder.
    pub closed: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Start {
    /// Not started yet: the gate starts it when there is room.
    #[default]
    Ready,
    /// A node is being started for it.
    Launching,
    /// Its last start failed; Alondra tries again at `at`.
    Retry { attempt: u8, at: i64 },
    /// Its start failed for good or needs the user: a start problem card says why.
    Blocked,
    /// A node was started for it.
    Launched,
    /// Its move to another account is done and owns its start there: the move starts it when the
    /// gate has room.
    Moving,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NodeFact {
    #[default]
    Alive,
    /// Its session is gone and nothing brings it back.
    Gone,
    /// It ended its turn with nothing running that will wake it, neither a result nor a question;
    /// `sent_back` while Alondra still sends it back to its task, before its cap tells the user.
    Stopped { sent_back: bool },
}

/// Why a task cannot start by itself, as the card that puts it in front of the user says.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum StartProblem {
    LaunchFailed { error: String },
    /// The launch refused the task's own plan or choices: the same start gets the same refusal, so
    /// it is never tried again by itself, and the orchestrator that wrote the plan fixes it.
    PlanRefused { error: String },
    Untrusted {
        folder: String,
        /// Why Alondra could not trust it when the user asked it to.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
    NodeClosed,
    DependencyCancelled { dependency: TaskId },
    /// Claude API errors keep ending its node's turns and Alondra no longer sends it back by itself.
    ApiFailed {
        error: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        detail: Option<String>,
        /// Its turns the error ended in a row.
        attempts: u8,
    },
    /// The task moved to `account` and its start there is refused for a reason trying again by
    /// itself does not change: it is never tried again until the user says so.
    MoveStartRefused { account: alondra_core::accounts::AccountKey, error: String },
    /// The staged task's next role could not start, for a reason trying again by itself does not
    /// change or after every try Alondra makes: it waits for the user.
    StageStartRefused { role: crate::ExecutionRole, error: String },
}

pub const START_PROBLEM_PREFIX: &str = "start-problem-";
pub const START_RETRY: &str = "retry";
pub const START_CANCEL: &str = "cancel";
pub const START_WITHOUT: &str = "start_without";

/// The card that asks the user whether to close a node that says it still runs work after its PR
/// merged and does not answer whether it still does. Choosing `POST_MERGE_CLOSE` ends that work.
pub const POST_MERGE_PROBLEM_PREFIX: &str = "problem-post-merge-";
pub const POST_MERGE_CLOSE: &str = "close";
pub const POST_MERGE_LEAVE: &str = "leave";

/// How many times Alondra starts a failed task again by itself, and the wait before each.
pub const START_RETRIES: [i64; 3] = [60_000, 5 * 60_000, 15 * 60_000];

/// Whether `i` is Alondra's card handing the orchestrator a launch plan the launch refused.
pub fn is_plan_refusal(i: &Interaction) -> bool {
    i.system_card == Some(SystemCard::StartProblem) && i.author == Author::System && i.recipient == Recipient::Orchestrator
        && matches!(serde_json::from_str::<StartProblem>(&i.body), Ok(StartProblem::PlanRefused { .. }))
}

/// What follows a failed start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AfterFailure {
    Retry { attempt: u8, at: i64 },
    Ask(StartProblem),
}

/// A start that failed is tried again by itself a few times, then put in front of the user. A
/// folder Claude Code does not trust, or a plan the launch refuses, goes to the user at once: trying
/// again changes neither.
pub fn after_failure(attempts: u8, problem: StartProblem, now: i64) -> AfterFailure {
    match (&problem, START_RETRIES.get(usize::from(attempts))) {
        (StartProblem::LaunchFailed { .. }, Some(wait)) => AfterFailure::Retry { attempt: attempts + 1, at: now + wait },
        _ => AfterFailure::Ask(problem),
    }
}

/// What the daemon does next so no task is left in nobody's hands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reaction {
    Ask(TaskId, StartProblem),
    /// The user answered "try again" on its start problem: the start goes back to the gate.
    Retry(TaskId),
}

/// Start-problem history for a single immutable domain snapshot, indexed once for a batch of tasks.
pub struct StartProblems<'a> {
    state: &'a DomainState,
    open: BTreeMap<&'a TaskId, &'a Interaction>,
    last: BTreeMap<&'a TaskId, &'a Interaction>,
}

impl<'a> StartProblems<'a> {
    pub fn new(state: &'a DomainState) -> Self {
        let mut index = Self { state, open: BTreeMap::new(), last: BTreeMap::new() };
        for card in state.interactions.values().inspect(|_| crate::measure::card_read()) {
            if card.system_card != Some(SystemCard::StartProblem) { continue; }
            let Scope::Task { task_id } = &card.scope else { continue };
            if state.open(card) { index.open.entry(task_id).or_insert(card); }
            let last = index.last.entry(task_id).or_insert(card);
            if card.order >= last.order { *last = card; }
        }
        index
    }

    pub fn open(&self, task: &TaskId) -> Option<&'a Interaction> { self.open.get(task).copied() }

    pub fn last(&self, task: &TaskId) -> Option<&'a Interaction> { self.last.get(task).copied() }

    pub fn plan_refusal(&self, task: &TaskId) -> Option<&'a Interaction> {
        self.open(task).filter(|card| is_plan_refusal(card))
    }

    pub fn replanned_for(&self, task: &Task) -> Option<TaskId> {
        let dependency = self.state.cancelled_dependency(task)?;
        unasked_dependency(self.open(&task.id), dependency)
    }

    pub fn obligation_of(&self, task: &TaskId) -> Option<alondra_domain::Obligation> {
        self.state.obligation_with(task, |t| self.replanned_for(t).is_some() || self.plan_refusal(&t.id).is_some())
    }

    pub fn situation(&self, task: &Task, listing: &Listing<'_>) -> Reckoned {
        self.state.situation_with(task, listing, || self.obligation_of(&task.id))
    }
}

fn unasked_dependency(card: Option<&Interaction>, dependency: TaskId) -> Option<TaskId> {
    let asked = card.and_then(|card| crate::start_problem::from_body(&card.body));
    (asked != Some(StartProblem::DependencyCancelled { dependency: dependency.clone() })).then_some(dependency)
}

fn answered_retry(card: Option<&Interaction>, task: &Task, since: bool) -> bool {
    card.is_some_and(|i| !i.withdrawn && matches!(&i.payload,
        InteractionPayload::Question { answer: Some(answer), .. } if answer.option_id == START_RETRY && (!since || answer.at_revision >= task.revision)))
}

impl DomainState {
    /// The start problem card of the task the user has not answered yet.
    pub fn open_start_problem(&self, task: &TaskId) -> Option<&Interaction> {
        self.start_problems(task).find(|i| self.open(i))
    }

    /// The task's last start problem, whatever became of it.
    pub fn last_start_problem(&self, task: &TaskId) -> Option<&Interaction> {
        self.start_problems(task).max_by_key(|i| i.order)
    }

    /// A question or request of the task, from anyone, still waiting for the user.
    pub fn open_user_card(&self, task: &TaskId) -> Option<&Interaction> {
        self.interactions.values().find(|i| {
            i.recipient == Recipient::User && self.open(i) && !self.out_of_sight(i) && matches!(&i.scope, Scope::Task { task_id } if task_id == task)
                && matches!(i.payload, InteractionPayload::Question { .. } | InteractionPayload::ActionRequest { .. })
        })
    }

    /// The open card that hands the orchestrator the plan the launch refused.
    pub fn open_plan_refusal(&self, task: &TaskId) -> Option<&Interaction> {
        self.open_start_problem(task).filter(|i| is_plan_refusal(i))
    }

    fn start_problems(&self, task: &TaskId) -> impl Iterator<Item = &Interaction> + '_ {
        let task = task.clone();
        self.interactions.values().inspect(|_| crate::measure::card_read()).filter(move |i| {
            i.system_card == Some(SystemCard::StartProblem) && matches!(&i.scope, Scope::Task { task_id } if *task_id == task)
        })
    }

    /// Who the open task waits for.
    pub fn holder(&self, t: &Task, facts: &StartFacts) -> Result<Holder, Ownerless> {
        let ownerless = |why| Err(Ownerless { task: t.id.clone(), why });
        if t.state.terminal() || t.state == TaskState::Closing {
            return Ok(Holder::Closing);
        }
        if let Some(card) = self.open_user_card(&t.id) {
            return Ok(Holder::User(UserCause::Card(card.id.clone())));
        }
        if t.state == TaskState::WaitingDependency && self.works_after_merge(t) {
            return self.waiting_after_merge(t).map_or_else(|| ownerless("waits after its merge on nothing"), |dependency| Ok(Holder::Task(dependency)));
        }
        if t.final_presentation.is_some() {
            match self.attention(t) {
                Attention::Act(_) => return Ok(Holder::User(UserCause::Review)),
                Attention::Wait(WaitReason::BlockedBy { task }) => return Ok(Holder::Task(task)),
                Attention::Wait(WaitReason::Answer { .. }) => return ownerless("waits for an answer to a card that is not open"),
                Attention::Wait(WaitReason::Merging { .. } | WaitReason::Closing) => return Ok(Holder::Closing),
                Attention::Wait(WaitReason::NodeFixing { .. }) | Attention::Idle => {}
            }
            if t.state == TaskState::AwaitingBlocker {
                return self.open_blockers(&t.id).into_iter().next().map_or_else(|| ownerless("awaits a blocker that is over"), |b| Ok(Holder::Task(b)));
            }
            if t.state == TaskState::WaitingDependency {
                return Ok(Holder::Closing);
            }
        }
        if t.state == TaskState::WaitingDependency {
            return match self.pending_dependency(t) {
                Some(dependency) if self.tasks.get(&dependency).is_some_and(Task::cancelled) => Ok(Holder::Orchestrator),
                Some(dependency) => Ok(Holder::Task(dependency)),
                None => ownerless("waits on nothing"),
            };
        }
        if t.agent_id.is_some() {
            return match facts.node {
                NodeFact::Alive => Ok(Holder::Node),
                NodeFact::Gone => ownerless("its node is gone and nothing brings it back"),
                NodeFact::Stopped { sent_back: true } => Ok(Holder::Node),
                NodeFact::Stopped { sent_back: false } => ownerless("its node stopped without a result or a question and nobody was told"),
            };
        }
        if t.started {
            return ownerless("started, with no node");
        }
        if !facts.planned {
            return ownerless("has no launch plan");
        }
        if facts.held {
            return Ok(Holder::User(UserCause::Paused));
        }
        if self.open_plan_refusal(&t.id).is_some() {
            return Ok(Holder::Orchestrator);
        }
        match facts.start {
            Start::Ready | Start::Launching | Start::Moving => Ok(Holder::Gate(GateCause::Room)),
            Start::Retry { at, .. } => Ok(Holder::Gate(GateCause::Retry { at })),
            Start::Blocked if answered_retry(self.last_start_problem(&t.id), t, false) => Ok(Holder::Gate(GateCause::Room)),
            Start::Launched if answered_retry(self.last_start_problem(&t.id), t, true) => Ok(Holder::Gate(GateCause::Room)),
            Start::Blocked => ownerless("its start failed and nobody was asked"),
            Start::Launched => ownerless("its node is gone and nobody was asked"),
        }
    }

    /// The first task it waits for that is not done: a dependency, a delivered dependency or the
    /// task it is stacked on.
    pub fn pending_dependency(&self, t: &Task) -> Option<TaskId> {
        let stacked = t.stack.as_ref().map(|stack| &stack.upstream_task);
        t.dependencies.iter().filter(|d| self.tasks.get(*d).is_some_and(|d| !self.landed(d)))
            .chain(t.delivered_dependencies.iter().filter(|d| self.tasks.get(*d).is_some_and(|d| d.cancelled() || d.final_presentation.is_none())))
            .chain(stacked.filter(|_| self.stack_ready(t).is_err()))
            .next()
            .cloned()
    }

    /// The cancelled task an open task still waits for, before it got its final delivery: it never
    /// starts while it does.
    pub fn cancelled_dependency(&self, t: &Task) -> Option<TaskId> {
        if t.state != TaskState::WaitingDependency || t.final_presentation.is_some() {
            return None;
        }
        self.pending_dependency(t).filter(|d| self.tasks.get(d).is_some_and(Task::cancelled))
    }

    /// The cancelled task `t` waits for, unless a card from before already asks the user about it:
    /// what the orchestrator has to decide for `t`.
    pub fn replanned_for(&self, t: &Task) -> Option<TaskId> {
        let dependency = self.cancelled_dependency(t)?;
        unasked_dependency(self.open_start_problem(&t.id), dependency)
    }

    /// What the task's lifecycle says it is owed, except that a task the orchestrator has to
    /// re-plan (it waits for a cancelled task, or its launch plan was refused) owes the
    /// orchestrator's decision: the lifecycle knows neither, and without it the task would read
    /// as waiting for those tasks or for a slot.
    pub fn obligation_of(&self, task: &TaskId) -> Option<alondra_domain::Obligation> {
        self.obligation_with(task, |t| self.replanned_for(t).is_some() || self.open_plan_refusal(&t.id).is_some())
    }

    /// Whether the input `task`'s steps say Alondra hands its node waits for the user's answer to a
    /// blocking card, so the task owes the user instead. Whether its host already has that input,
    /// given before the question, only the daemon knows.
    pub fn held_for_the_user(&self, task: &TaskId) -> bool {
        self.lifecycle_of(task).ok().and_then(|lifecycle| lifecycle.obligation())
            .is_some_and(|obligation| (obligation.party, obligation.owed) == (alondra_domain::Party::Alondra, alondra_domain::Owed::HandInput))
            && self.input_waits_for_the_user(task)
    }

    fn obligation_with(&self, task: &TaskId, needs_replan: impl FnOnce(&Task) -> bool) -> Option<alondra_domain::Obligation> {
        let lifecycle = self.lifecycle_of(task).ok()?;
        let obligation = lifecycle.obligation()?;
        let asks_the_orchestrator = lifecycle.phase() == alondra_domain::TaskPhase::Delivered
            && matches!(lifecycle.awaits(), Some(alondra_domain::Await::Orchestrator(_)))
            && (obligation.party, obligation.owed) == (alondra_domain::Party::User, alondra_domain::Owed::User)
            && self.task_handed_back(task).is_some();
        if asks_the_orchestrator {
            return Some(alondra_domain::Obligation { party: alondra_domain::Party::Alondra, owed: alondra_domain::Owed::Answer, ..obligation });
        }
        let works_on_what_was_sent_back = lifecycle.phase() == alondra_domain::TaskPhase::Delivered
            && (obligation.party, obligation.owed) == (alondra_domain::Party::User, alondra_domain::Owed::User)
            && self.task_handed_back(task).is_some()
            && lifecycle.working_on_reply() == Some(alondra_domain::Worker::OwnWork);
        if works_on_what_was_sent_back {
            return Some(alondra_domain::Obligation { party: alondra_domain::Party::Provider, owed: alondra_domain::Owed::OwnWork, ..obligation });
        }
        if self.held_for_the_user(task) {
            return Some(alondra_domain::Obligation { party: alondra_domain::Party::User, owed: alondra_domain::Owed::User, ..obligation });
        }
        let replans = self.tasks.get(task).is_some_and(|t| !t.over() && !t.archived && !t.started && t.agent_id.is_none()
            && matches!(t.state, TaskState::NotStarted | TaskState::WaitingDependency) && needs_replan(t));
        Some(if replans { alondra_domain::Obligation { party: alondra_domain::Party::Alondra, owed: alondra_domain::Owed::Replan, ..obligation } } else { obligation })
    }

    /// What must happen now so that every open task stays in someone's hands.
    pub fn react(&self, facts: &BTreeMap<TaskId, StartFacts>) -> Vec<Reaction> {
        let none = StartFacts::default();
        let mut out = vec![];
        let mut problems = None;
        for t in self.tasks.values().filter(|t| !t.state.terminal() && !t.archived) {
            let f = facts.get(&t.id).unwrap_or(&none);
            let unstarted = t.state == TaskState::NotStarted && t.agent_id.is_none() && !t.started;
            if !unstarted || f.held {
                continue;
            }
            let problems = problems.get_or_insert_with(|| StartProblems::new(self));
            if problems.open(&t.id).is_some() { continue; }
            let relaunch = answered_retry(problems.last(&t.id), t, true);
            if (f.start == Start::Blocked && answered_retry(problems.last(&t.id), t, false)) || (f.start == Start::Launched && relaunch) {
                out.push(Reaction::Retry(t.id.clone()));
            } else if (!relaunch && f.closed && matches!(f.start, Start::Launched | Start::Ready))
                || (f.start == Start::Launched && self.holder(t, f).is_err())
            {
                out.push(Reaction::Ask(t.id.clone(), StartProblem::NodeClosed));
            }
        }
        out
    }
}
