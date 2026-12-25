// implements: task-close
mod commands;
mod contradiction;
mod obligation;
mod observations;

pub use contradiction::{Contradiction, Evidence, HostState, Native, RECOVERIES, Recovery};
pub use obligation::{Obligation, Owed, Party};

use alondra_foundation::{AgentId, InteractionId, MAX_REVISION, Revision, TaskId};
pub use alondra_foundation::{
    CallbackId, ContinuationId, ConversationId, ExecutionStamp, HostId, IdentityError, InputId,
    InstanceId, OperationId, TurnId, WorkId,
};
use rpds::RedBlackTreeMapSync;
use std::collections::{BTreeMap, BTreeSet};

/// The host of every execution of the `claude --bg` backend: Alondra delivers its inputs itself,
/// so nothing dispatches to it through the SDK.
pub const CLAUDE_BG_HOST: &str = "claude-bg";

fn valid_id(value: &str) -> Result<(), Refusal> {
    if value.trim().is_empty() {
        Err(Refusal::EmptyIdentity)
    } else {
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct NonEmpty<T: Ord> {
    first: T,
    rest: BTreeSet<T>,
}
impl<T: Ord> NonEmpty<T> {
    fn new(values: impl IntoIterator<Item = T>) -> Result<Self, Refusal> {
        let mut values = values.into_iter().collect::<BTreeSet<_>>();
        let first = values.pop_first().ok_or(Refusal::EmptyObligation)?;
        Ok(Self {
            first,
            rest: values,
        })
    }
    fn iter(&self) -> impl Iterator<Item = &T> {
        std::iter::once(&self.first).chain(&self.rest)
    }
    fn contains(&self, value: &T) -> bool {
        &self.first == value || self.rest.contains(value)
    }
}
impl<T: Ord + Clone> NonEmpty<T> {
    fn values(&self) -> BTreeSet<T> {
        self.iter().cloned().collect()
    }
}

/// Inputs in the order they wait. Every copy of the aggregate shares their storage, so `apply`
/// copies a long queue for nothing, and each change or lookup costs the logarithm of its length.
#[derive(Clone)]
struct Inputs {
    order: RedBlackTreeMapSync<i64, InputId>,
    members: RedBlackTreeMapSync<InputId, usize>,
}
impl Inputs {
    fn new() -> Self {
        Self {
            order: RedBlackTreeMapSync::new_sync(),
            members: RedBlackTreeMapSync::new_sync(),
        }
    }
    fn one(input: InputId) -> Self {
        let mut inputs = Self::new();
        inputs.push_back(input);
        inputs
    }
    fn push_back(&mut self, input: InputId) {
        let next = self.order.last().map_or(0, |(position, _)| position + 1);
        self.enter(next, input);
    }
    fn push_front(&mut self, input: InputId) {
        let next = self.order.first().map_or(0, |(position, _)| position - 1);
        self.enter(next, input);
    }
    fn enter(&mut self, position: i64, input: InputId) {
        let count = self.members.get(&input).copied().unwrap_or(0);
        self.members.insert_mut(input.clone(), count + 1);
        self.order.insert_mut(position, input);
    }
    fn pop_front(&mut self) -> Option<InputId> {
        let (position, input) = self.order.first().map(|(position, input)| (*position, input.clone()))?;
        self.leave(position, &input);
        Some(input)
    }
    /// Puts `with` in the place of the first `input`, or takes `input` out without it: false if
    /// `input` does not wait here.
    fn replace(&mut self, input: &InputId, with: Option<InputId>) -> bool {
        if !self.contains(input) {
            return false;
        }
        let Some(position) = self.order.iter().find(|(_, held)| *held == input).map(|(position, _)| *position) else {
            return false;
        };
        self.leave(position, input);
        if let Some(with) = with {
            self.enter(position, with);
        }
        true
    }
    fn leave(&mut self, position: i64, input: &InputId) {
        self.order.remove_mut(&position);
        match self.members.get(input).copied() {
            Some(1) => {
                self.members.remove_mut(input);
            }
            Some(count) => self.members.insert_mut(input.clone(), count - 1),
            None => {}
        }
    }
    fn front(&self) -> Option<&InputId> {
        self.order.first().map(|(_, input)| input)
    }
    fn contains(&self, input: &InputId) -> bool {
        self.members.contains_key(input)
    }
    fn iter(&self) -> impl Iterator<Item = &InputId> {
        self.order.values()
    }
    fn is_empty(&self) -> bool {
        self.order.is_empty()
    }
}
impl FromIterator<InputId> for Inputs {
    fn from_iter<I: IntoIterator<Item = InputId>>(inputs: I) -> Self {
        let mut queue = Self::new();
        for input in inputs {
            queue.push_back(input);
        }
        queue
    }
}
impl PartialEq for Inputs {
    fn eq(&self, other: &Self) -> bool {
        self.order.size() == other.order.size() && self.iter().eq(other.iter())
    }
}
impl Eq for Inputs {}
impl std::fmt::Debug for Inputs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.iter()).finish()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkStage {
    Plan,
    Implement,
    ChangesRequested,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WaitReason {
    Question,
    Permission,
    Pause,
    Recovery,
    Unheard,
    /// An input was handed to a host that ended before it showed the input was read: only the
    /// user settles it, by sending it again or taking it as received.
    Doubt,
    /// Claude will never read an input it was handed: the user sends it again or lets it go.
    Dropped,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FinishIntent {
    Complete,
    Cancel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TaskPhase {
    Unstarted,
    InProgress,
    Delivered,
    Finishing,
    Completed,
    Cancelled,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActivityView {
    None,
    Starting,
    Working,
    OwnWork,
    Continuation,
    Resting,
}

/// Card ids of the holds recorded before a pause named who it waits on. Only a hold on Claude's
/// API or on its usage limit waits on capacity; every other card waits on the user.
/// How many turns in a row that end empty hand the node back its turn before the next one waits on
/// the orchestrator's case.
pub const EMPTY_TURN_WAKES: u8 = 3;

pub const CLAUDE_OUTAGE_CARD_PREFIX: &str = "claude-outage-";
pub const CLAUDE_USAGE_CARD_PREFIX: &str = "claude-usage-limit-";

/// Who a card waits on. Every card but a pause and a stall waits on the user.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Owner {
    User,
    Capacity(Capacity),
    /// A node that stopped with nothing explaining its next step: the orchestrator settles it,
    /// never the user.
    Orchestrator,
}
impl Owner {
    /// Who a pause recorded before pauses named it waits on, read from the card it was recorded with.
    pub fn of_unnamed_pause(card: &InteractionId) -> Self {
        if card.0.starts_with(CLAUDE_OUTAGE_CARD_PREFIX) {
            Self::Capacity(Capacity::ClaudeApi)
        } else if card.0.starts_with(CLAUDE_USAGE_CARD_PREFIX) {
            Self::Capacity(Capacity::Usage)
        } else {
            Self::User
        }
    }
}

/// What Alondra holds a task back for until there is room: a place in the gate, room on the Mac
/// its node said it waits for, room on the disk for one more build, the subscription's usage,
/// Claude's API answering again, or GitHub answering again after its rate limit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Capacity {
    Gate,
    Machine,
    Disk,
    Usage,
    ClaudeApi,
    Github,
}

/// Who does the work of a task that is working.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Worker {
    /// The node's turn runs.
    Turn,
    /// Work the node started in the background runs, outside a turn.
    OwnWork,
    /// The node runs the work it declared for after its PR merged.
    AfterMerge,
    Alondra(Step),
}

/// What Alondra itself is doing for a task.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Starting,
    /// Handing the node an input it has yet to read.
    Delivering,
    /// Waking the node because work it waited on ended.
    Waking,
    /// The orchestrator answers what the node asked it, or settles a node that stopped.
    Answering,
    Merging,
    Finishing,
}

/// A set that holds at least one value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Several<T: Ord>(NonEmpty<T>);
impl<T: Ord> Several<T> {
    pub fn new(values: impl IntoIterator<Item = T>) -> Option<Self> {
        NonEmpty::new(values).ok().map(Self)
    }
    pub fn iter(&self) -> impl Iterator<Item = &T> {
        self.0.iter()
    }
    pub fn first(&self) -> &T {
        &self.0.first
    }
}

/// What a node's turn ended waiting for, as Alondra recorded it: the turn delivered nothing, but
/// it is not empty, and the fact that ends the wait reaches the node as an input.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Await {
    /// The turn was interrupted; a new message resumes it without a decision card.
    Instruction,
    /// The user answers the node's question `0`.
    User(InteractionId),
    /// The orchestrator answers what the node asked it with `0`.
    Orchestrator(InteractionId),
    /// The machine has room again (`wait_for_machine`).
    Machine,
    /// The tasks its task depends on are done.
    Tasks(Several<TaskId>),
    /// The commands it handed Alondra with `run_command` end.
    Commands,
    /// GitHub answers again after its rate limit held back the delivery its node presented.
    Github,
}

/// What a live task is doing, and who it waits on when it waits. Every live task is in exactly
/// one of these; none says that nobody owns its next step.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LiveState {
    Paused,
    Working(Worker),
    WaitingUser(Several<InteractionId>),
    WaitingCapacity(Capacity),
    WaitingTask(Several<TaskId>),
    /// Alondra runs commands its node handed it, and tells the node once they end.
    RunningCommands,
}

/// How far stopping the root turn went. Only a turn that stays open after Claude accepted its
/// interrupt can be force-stopped, once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TurnStop {
    Running,
    InterruptAccepted,
    ForceRequested,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResourceEvidence {
    Reserved,
    Available,
    ObservationPending,
    Released,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    EmptyIdentity,
    EmptyObligation,
    InvalidState,
    StaleRevision,
    RevisionExhausted,
    GenerationExhausted,
    StaleExecution,
    CursorGap,
    DuplicateFact,
    CorrelationMismatch,
    DuplicateObligation,
    UnknownObligation,
    SelfDependency,
    /// A decision of the user holds the task until the orchestrator reviews its plan.
    PlanReviewPending,
    /// Work after the merge ends only with the fact that ended it, never as a bare drain.
    DrainWithoutFact,
    /// A model name that is empty, blank, longer than 128 bytes or carries control characters.
    InvalidModel,
    /// A decision that answers nothing: no answers, a denial without its message, or one that
    /// does not answer what its card asks.
    InvalidDecision,
    /// An MCP server name that is empty, blank, longer than 256 bytes or carries control characters.
    InvalidMcpServer,
    /// A takeover of an execution whose last takeover its host never answered: it would change
    /// nothing, so what the execution waits for goes to a fresh host instead.
    RepeatedTakeover,
    /// No execution is admitted while the tasks the task waits for have not landed.
    AwaitsTasks,
}

impl From<IdentityError> for Refusal {
    fn from(error: IdentityError) -> Self {
        match error {
            IdentityError::EmptyIdentity => Self::EmptyIdentity,
            IdentityError::InvalidGeneration => Self::InvalidState,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Trigger {
    Input(InputId),
    OwnedContinuation(ContinuationId),
    /// Claude started the turn by itself, with nothing the task gave it or knows of: a message a
    /// subagent handed back after the last turn ended.
    Unprompted,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum DrainObligation {
    Execution(InstanceId),
    Work(WorkId),
    Callback(CallbackId),
    Merge(OperationId),
    Cleanup(OperationId),
    ExternalEffect(OperationId),
    PostMerge(OperationId),
}

/// What ended the work a node declared it runs after its PR merged. Time is not one of them: a
/// clock may schedule a question, never end the work.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PostMergeFact {
    /// The node said the work ended.
    NodeDeclaredEnd,
    /// The node confirmed its cleanup.
    Cleanup,
    /// The user chose to close the node on the card that asks about the work.
    UserDecision,
    /// The node's session is over, so nothing it ran is left.
    SessionOver,
    /// After the merge, a turn the node began after declaring the work ended with nothing of its
    /// own running, and the node did not declare the work again in it.
    TurnEnded,
}

/// How the plan review of a held task was settled. `Cancelled` only releases the hold: the
/// cancellation itself is the `Finish` that follows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlanReviewOutcome {
    Unchanged,
    PlanChanged,
    Cancelled,
    KeptByUser,
}

/// The permission modes an execution can be set to. None grants a permission by default.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum PermissionMode {
    Default,
    Plan,
    DontAsk,
}

/// An operation on the running execution itself. `Interrupt` names the root turn it interrupts,
/// or none when only the execution's own work runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Control {
    Interrupt { turn: Option<TurnId> },
    /// Claude's process is ended: only for a root turn that stayed open after Claude accepted its
    /// interrupt.
    ForceStop { turn: TurnId },
    SetModel { model: String },
    SetPermissionMode { mode: PermissionMode },
    ReadMcpStatus,
    /// Claude connects the MCP server again, reading its stored sign-in anew.
    ReconnectMcp { server: String },
    /// Claude opens a sign-in to the MCP server; the user finishes it in a browser.
    StartMcpSignIn { server: String },
    /// Claude forgets its stored sign-in to the MCP server, which it revokes.
    ClearMcpSignIn { server: String },
}

/// What an SDK decision of the execution is answered with. Nothing is granted by default: a
/// request goes on only with `Allow`, `Answers` or `Accept`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Decision {
    Allow,
    /// Claude's questions answered, one answer for each, in the order it asked them.
    Answers { answers: Vec<String> },
    Deny { message: String },
    /// An MCP server's request for input accepted: the values the user filled in its form, each
    /// of its field's type, or only the words they wrote when the form had no values.
    Accept { text: String, content: Option<serde_json::Map<String, serde_json::Value>> },
    Decline,
    /// A newer plan of the same execution replaced this plan before anyone answered it.
    Superseded,
    /// The user approved the plan and a new execution implements it: this one ends its turn.
    HandedOver,
}

/// What the session whose plan the user approved is told when a new execution implements it.
pub const HANDED_OVER_PLAN: &str = "The user approved this plan, and a new Alondra agent implements it. End your turn now without changing anything else.";

fn valid_decision(decision: &Decision) -> Result<(), Refusal> {
    match decision {
        Decision::Answers { answers } if answers.is_empty() => Err(Refusal::InvalidDecision),
        Decision::Deny { message } if message.trim().is_empty() => Err(Refusal::InvalidDecision),
        _ => Ok(()),
    }
}

/// Whether `decision` answers a card that waits for `reason`: a permission or a plan is allowed
/// or denied; a question or an MCP server's request is answered, accepted, declined or denied.
fn decides(reason: WaitReason, decision: &Decision) -> bool {
    match decision {
        Decision::Allow | Decision::Superseded | Decision::HandedOver => reason == WaitReason::Permission,
        Decision::Answers { .. } | Decision::Accept { .. } | Decision::Decline => reason == WaitReason::Question,
        Decision::Deny { .. } => matches!(reason, WaitReason::Permission | WaitReason::Question),
    }
}

/// The callback of the SDK decision its host persisted at `epoch`, in the execution of `generation`.
pub fn decision_callback(generation: u64, epoch: u64) -> CallbackId {
    CallbackId::new(format!("decision-{generation}-{epoch}")).expect("a decision callback is never empty")
}
/// The continuation the turn of `generation` resumes with once the decision at `epoch` settled.
pub fn decision_continuation(generation: u64, epoch: u64) -> ContinuationId {
    ContinuationId::new(format!("decision-{generation}-{epoch}")).expect("a decision continuation is never empty")
}
/// The epoch of a decision callback of the execution of `generation`.
pub fn decision_epoch(generation: u64, callback: &CallbackId) -> Option<u64> {
    let epoch = callback.as_str().strip_prefix(&format!("decision-{generation}-"))?;
    let parsed = epoch.parse::<u64>().ok()?;
    (parsed.to_string() == epoch).then_some(parsed)
}

/// Where a callback of the current execution stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallbackView {
    AwaitingAnswer,
    Answered,
}

fn valid_mcp_server(server: &str) -> Result<(), Refusal> {
    if server.trim().is_empty() || server.len() > 256 || server.chars().any(char::is_control) {
        Err(Refusal::InvalidMcpServer)
    } else {
        Ok(())
    }
}

fn valid_model(model: &str) -> Result<(), Refusal> {
    if model.trim().is_empty() || model.len() > 128 || model.chars().any(char::is_control) {
        Err(Refusal::InvalidModel)
    } else {
        Ok(())
    }
}

/// When the commands a node left running were ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StoppedAt {
    /// The node presented its final result and declared no work for after the merge.
    FinalResult,
    /// The session of the node closed.
    Close,
}

/// Requests and observations are validated by the aggregate, not assigned as state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Admit {
        node: AgentId,
        conversation: ConversationId,
        instance: InstanceId,
        host: HostId,
    },
    Runtime {
        stamp: ExecutionStamp,
        cursor: u64,
        fact: RuntimeFact,
    },
    Ask {
        card: InteractionId,
    },
    /// The user answered a card that waits for no callback: the task goes on with `input`.
    Answer {
        card: InteractionId,
        input: InputId,
    },
    /// The user decided the card of a callback the execution waits on. Nothing is queued: the
    /// execution resumes once its callback settles.
    Decide {
        card: InteractionId,
        decision: Decision,
    },
    /// The user answered `from`, the card a callback still awaiting its answer is held by, while
    /// the decision needs more: `to` holds the callback instead, for the same reason.
    MoveCard {
        from: InteractionId,
        to: InteractionId,
    },
    /// The question `card`, which a callback of the execution waits on, stays with the task when
    /// that execution ends: answering it then tells the task's next execution, as `Answer` does.
    KeepQuestion {
        card: InteractionId,
    },
    PlanApproved,
    /// The resting execution's host and native process closed. The session stays, and nothing else
    /// of the task changes: a host that resumes it takes over when the task has something to do.
    HostReleased,
    /// A host that resumes the released session takes over.
    HostRetaken,
    /// The commands the node's host ran in process groups of their own were ended `at` the time
    /// named: nothing of the task changes but the record of them.
    CommandsStopped {
        at: StoppedAt,
        commands: Vec<String>,
    },
    BlockDelivery {
        delivery: InteractionId,
        dependencies: Vec<TaskId>,
    },
    DeliveryUnblocked {
        delivery: InteractionId,
    },
    Present {
        delivery: InteractionId,
    },
    Accept {
        delivery: InteractionId,
        merge: Option<OperationId>,
    },
    MergeObserved {
        operation: OperationId,
    },
    HandBack {
        delivery: InteractionId,
        input: InputId,
    },
    WaitForDependencies {
        dependencies: Vec<TaskId>,
    },
    /// Someone tells the task's node something outside a card: the input reaches its execution
    /// as it is, inside the turn that runs or as a turn of its own, and waits for the host that
    /// resumes the session when the execution has none, or for the first execution of a task
    /// no node started yet. `answers` names the node's own card
    /// the input answers, when it is one.
    Tell {
        input: InputId,
        answers: Option<InteractionId>,
    },
    DependenciesResolved {
        input: InputId,
    },
    /// The tasks a task no execution runs waited for landed, or it no longer waits for them: it
    /// may start as it would have without them.
    DependenciesLanded,
    Pause {
        card: InteractionId,
        owner: Owner,
    },
    Resume {
        card: InteractionId,
        input: InputId,
    },
    /// The pause `card` ends with nothing new to tell: what the task goes on with already waits
    /// for its node.
    EndPause {
        card: InteractionId,
    },
    RecoveryEnded { card: InteractionId },
    Finish {
        intent: FinishIntent,
        cleanup: OperationId,
        post_merge: Option<OperationId>,
    },
    /// Every pull request of the task is merged or closed, one at least merged, and no turn of
    /// its execution runs: the task ends as delivered, presented or not.
    WorkMerged {
        cleanup: OperationId,
        pull_requests: Vec<String>,
    },
    DrainObserved {
        obligation: DrainObligation,
    },
    /// The node said it runs work after its PR merges, under `operation`.
    PostMergeDeclared {
        operation: OperationId,
    },
    /// The work after the merge under `operation` ended, with the fact that ended it.
    PostMergeEnded {
        operation: OperationId,
        fact: PostMergeFact,
    },
    RetireReleasedExecution {
        problem_card: InteractionId,
        input: InputId,
    },
    /// The execution is gone and left nothing behind, and no card tells the user: the task waits
    /// for its next execution with `input`, or with what it had not consumed. The silent form of
    /// `RetireReleasedExecution`, for a scheduler that queues the task again on its own; an execution
    /// that still owns work, callbacks or accepted effects cannot be released this way.
    ExecutionReleased {
        input: InputId,
    },
    /// The execution of a delivery the user reviews is gone and the delivery rests with the user:
    /// unlike `ExecutionReleased`, nothing is queued for a next execution, which starts only once
    /// something is told. What the execution had not consumed still waits for it.
    ExecutionLeftForReview,
    Reopen {
        input: InputId,
    },
    /// The user answered `review`, a decision on a task this one waits for, before it started.
    HoldForPlanReview {
        review: InteractionId,
    },
    /// The review of the plan at `plan_revision` the hold `review` asked for.
    PlanReviewSettled {
        review: InteractionId,
        plan_revision: u64,
        outcome: PlanReviewOutcome,
    },
    /// `input` is pending, but it was handed to a host that ended before showing it was read:
    /// the task waits on `card` for the user to settle it.
    DoubtHandoff {
        card: InteractionId,
        input: InputId,
    },
    /// `input` provably never reached the ended host (it never took its command, or refused it
    /// before offering it): `resend`, with the same text, takes its place for the next host.
    ResendUntaken {
        input: InputId,
        resend: InputId,
    },
    /// `input` was handed to a host that ended before it showed the input was read, and a host that
    /// resumes the same session took its place: `resend` takes its place without asking anyone, and
    /// `input` is settled.
    ResendDoubtful {
        input: InputId,
        resend: InputId,
    },
    /// The user settled the doubtful input of `card`: `resend` takes its place, or it is taken as
    /// received and leaves the queue without being consumed. When nothing is left to explain the
    /// task's next step, it waits on `unheard_card`.
    SettleHandoff {
        card: InteractionId,
        resend: Option<InputId>,
        unheard_card: InteractionId,
    },
    /// The user let go of the input the `Dropped` card asked about. When nothing is left to explain
    /// the task's next step, it waits on `unheard_card`, the orchestrator's when `stalled`.
    Discard {
        card: InteractionId,
        unheard_card: InteractionId,
        stalled: bool,
    },
    /// What the execution's last turn ended waiting for no longer holds, and nothing reached the
    /// node for it: the turn is empty after all, so it wakes the node with `wake` or, once
    /// `EMPTY_TURN_WAKES` wakes in a row happened with nothing new since, waits on `unheard_card`,
    /// the orchestrator's when `stalled`.
    AwaitEnded {
        unheard_card: InteractionId,
        wake: Option<InputId>,
        stalled: bool,
    },
    /// A delivery whose node rests still owes a step the node never took after it (the answer to
    /// its own card, its work after the merge): it wakes the node with `wake` or, once
    /// `EMPTY_TURN_WAKES` wakes in a row happened with nothing new since, waits on `unheard_card`,
    /// the orchestrator's when `stalled`.
    Unfinished {
        unheard_card: InteractionId,
        wake: Option<InputId>,
        stalled: bool,
    },
    /// The intent to run `kind` on the current execution, recorded before anything reaches it.
    RequestControl {
        control: OperationId,
        kind: Control,
    },
    /// A resting execution waiting for the user is asked to compact its conversation with `input`;
    /// the cards it waits on stay.
    Compact {
        input: InputId,
    },
    /// The provider reported `evidence` that the lifecycle could not apply: nothing changes but
    /// the record of it.
    EvidenceUnapplied {
        evidence: Evidence,
    },
    /// The lifecycle disagrees with its host or provider and takes `recovery`, which must be the
    /// one `recovery()` gives. A recovery that ends the turn is followed by that turn's end.
    Contradicted {
        contradiction: Contradiction,
        recovery: Recovery,
    },
}

impl Event {
    /// The inputs the event names: an input only becomes pending through an event that names it.
    pub fn inputs(&self) -> Vec<&InputId> {
        match self {
            Self::Answer { input, .. }
            | Self::HandBack { input, .. }
            | Self::Tell { input, .. }
            | Self::DependenciesResolved { input }
            | Self::Resume { input, .. }
            | Self::RetireReleasedExecution { input, .. }
            | Self::ExecutionReleased { input }
            | Self::Reopen { input }
            | Self::DoubtHandoff { input, .. }
            | Self::Compact { input }
            | Self::AwaitEnded { wake: Some(input), .. }
            | Self::Unfinished { wake: Some(input), .. }
            | Self::Runtime {
                fact: RuntimeFact::TurnStarted { trigger: Trigger::Input(input), .. }
                    | RuntimeFact::InputConsumed { input }
                    | RuntimeFact::InputHeld { input }
                    | RuntimeFact::InputDropped { input, .. }
                    | RuntimeFact::HostEnded { resume: Some(input), .. }
                    | RuntimeFact::TurnEnded { wake: Some(input), .. },
                ..
            } => vec![input],
            Self::ResendUntaken { input, resend } | Self::ResendDoubtful { input, resend } => vec![input, resend],
            Self::SettleHandoff { resend, .. } => resend.iter().collect(),
            Self::Admit { .. }
            | Self::Runtime { .. }
            | Self::Ask { .. }
            | Self::Decide { .. }
            | Self::MoveCard { .. }
            | Self::KeepQuestion { .. }
            | Self::PlanApproved
            | Self::HostReleased
            | Self::HostRetaken
            | Self::CommandsStopped { .. }
            | Self::BlockDelivery { .. }
            | Self::DeliveryUnblocked { .. }
            | Self::Present { .. }
            | Self::Accept { .. }
            | Self::MergeObserved { .. }
            | Self::WaitForDependencies { .. }
            | Self::DependenciesLanded
            | Self::Pause { .. }
            | Self::EndPause { .. }
            | Self::RecoveryEnded { .. }
            | Self::Finish { .. }
            | Self::WorkMerged { .. }
            | Self::DrainObserved { .. }
            | Self::PostMergeDeclared { .. }
            | Self::PostMergeEnded { .. }
            | Self::EvidenceUnapplied { .. }
            | Self::Contradicted { .. }
            | Self::HoldForPlanReview { .. }
            | Self::PlanReviewSettled { .. }
            | Self::Discard { .. }
            | Self::AwaitEnded { wake: None, .. }
            | Self::Unfinished { wake: None, .. }
            | Self::ExecutionLeftForReview
            | Self::RequestControl { .. } => vec![],
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RuntimeFact {
    Ask {
        card: InteractionId,
        callback: CallbackId,
        reason: WaitReason,
    },
    ResourceAvailable,
    TurnStarted {
        turn: TurnId,
        trigger: Trigger,
    },
    InputConsumed {
        input: InputId,
    },
    /// The provider holds `input`, handed to it and named by its own evidence: what it owes next
    /// is reading it, which no deadline of Alondra's ends.
    InputHeld {
        input: InputId,
    },
    /// Claude will never read `input`, still pending: it leaves the queue and `card` asks the user
    /// whether to send it again.
    InputDropped {
        input: InputId,
        card: InteractionId,
    },
    WorkStarted {
        turn: TurnId,
        work: WorkId,
    },
    WorkEnded {
        work: WorkId,
        continuation: ContinuationId,
    },
    ContinuationConsumed {
        continuation: ContinuationId,
    },
    /// The root `turn` ended. When it leaves nothing that explains the task's next step, the turn
    /// is empty unless it `awaits` something Alondra recorded: the first empty turn wakes the node
    /// with `wake`, and the next one, with no new fact between them, waits on `unheard_card`. A
    /// turn without `wake` waits on `unheard_card` at once. A `stalled` turn ended with nothing
    /// for the user to decide: its card is the orchestrator's.
    TurnEnded {
        turn: TurnId,
        unheard_card: InteractionId,
        wake: Option<InputId>,
        awaits: Option<Await>,
        stalled: bool,
    },
    ConnectionLost {
        problem_card: InteractionId,
    },
    ResourceReleased {
        problem_card: InteractionId,
    },
    CallbackSettled {
        callback: CallbackId,
        continuation: ContinuationId,
    },
    CallbackAborted {
        callback: CallbackId,
        unheard_card: InteractionId,
    },
    /// A callback Alondra's own rules decided as it was asked: it opens already answered, with no
    /// card for the user.
    AnsweredByPolicy {
        callback: CallbackId,
        decision: Decision,
    },
    EffectAccepted {
        operation: OperationId,
    },
    /// Claude accepted the interrupt of the root `turn`, which is still open.
    InterruptAccepted {
        turn: TurnId,
    },
    EffectObserved {
        operation: OperationId,
    },
    Notification,
    /// A host explicitly stopped by the user: its work ends and it waits for new instructions.
    HostStopped { unheard_card: InteractionId },
    /// The execution's host ended (no process holds its lock any more), and its native Claude
    /// with it: the turn, the work and the questions it had open ended too. When that leaves
    /// nothing to explain the task's next step, a host that resumes the same session goes on with
    /// `resume` when there is one, and the task waits on `unheard_card` otherwise: the
    /// orchestrator's when the end `stalled`, with nothing for the user to decide.
    HostEnded {
        unheard_card: InteractionId,
        resume: Option<InputId>,
        stalled: bool,
        /// Alondra ended the host (a restart of the daemon, an error of its own), not the session.
        by_alondra: bool,
    },
    /// The execution had no host of its own and Alondra took it over with a new one. Until that
    /// host shows a fact, another takeover is refused: it would change nothing.
    TakenOver,
    /// The host of the last takeover showed nothing: what the execution waits for, the same input
    /// included, goes to a fresh host, which the next takeover starts.
    TakeoverUnanswered,
}

/// Where the execution stands with Alondra taking it over when no host of its own holds it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Takeover {
    #[default]
    None,
    /// Taken over: its host has shown no fact since.
    Pending,
    /// The takeover's host showed nothing: the next takeover starts a fresh host.
    Unanswered,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Card {
    id: InteractionId,
    reason: WaitReason,
    owner: Owner,
    callback: Option<CallbackId>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Decisions {
    first: Card,
    others: BTreeMap<InteractionId, Card>,
}
impl Decisions {
    fn one(card: Card) -> Self {
        Self {
            first: card,
            others: BTreeMap::new(),
        }
    }
    fn new(mut cards: BTreeMap<InteractionId, Card>) -> Result<Self, Refusal> {
        let (_, first) = cards.pop_first().ok_or(Refusal::EmptyObligation)?;
        Ok(Self {
            first,
            others: cards,
        })
    }
    fn iter(&self) -> impl Iterator<Item = &Card> {
        std::iter::once(&self.first).chain(self.others.values())
    }
    fn map(&self) -> BTreeMap<InteractionId, Card> {
        self.iter()
            .map(|card| (card.id.clone(), card.clone()))
            .collect()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum CallbackState {
    AwaitingAnswer(CallbackId),
    Answered(CallbackId),
    /// The user answered it: the turn that waited on them goes on once it has a slot of the gate.
    Decided(CallbackId),
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Wake {
    Owned(ContinuationId),
    Callback(CallbackId),
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Activity {
    Launching(InputId),
    InputPending(InputId),
    Turn {
        id: TurnId,
        work: BTreeSet<WorkId>,
        continuations: BTreeSet<Wake>,
        /// Owned continuations waiting when the turn started: the turn read them, and a provider
        /// that reports reading one explicitly is told it was already taken.
        taken: BTreeSet<Wake>,
        stop: TurnStop,
    },
    OwnWork {
        work: NonEmpty<WorkId>,
        continuations: BTreeSet<Wake>,
    },
    Continuation(NonEmpty<Wake>),
    /// Nothing runs, and what the turn ended waiting for moves it on.
    Awaiting(Await),
    Resting,
}
impl Activity {
    fn view(&self) -> ActivityView {
        match self {
            Self::Launching(_) | Self::InputPending(_) => ActivityView::Starting,
            Self::Turn { .. } => ActivityView::Working,
            Self::OwnWork { .. } => ActivityView::OwnWork,
            Self::Continuation(_) => ActivityView::Continuation,
            Self::Awaiting(_) | Self::Resting => ActivityView::Resting,
        }
    }
    /// Nothing runs: the execution takes the next input as a turn of its own.
    fn rests(&self) -> bool {
        matches!(self, Self::Awaiting(_) | Self::Resting)
    }
    fn owns_work(&self) -> bool {
        self.waits_for_own_work() || self.turn_runs_work()
    }
    fn waits_for_own_work(&self) -> bool {
        matches!(self, Self::OwnWork { .. })
    }
    fn turn_runs_work(&self) -> bool {
        matches!(self, Self::Turn { work, .. } if !work.is_empty())
    }
    fn work(&self) -> BTreeSet<WorkId> {
        match self {
            Self::Turn { work, .. } => work.clone(),
            Self::OwnWork { work, .. } => work.values(),
            _ => BTreeSet::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Execution {
    stamp: ExecutionStamp,
    cursor: u64,
    resource: ResourceEvidence,
    activity: Activity,
    callbacks: Vec<CallbackState>,
    effects: BTreeSet<OperationId>,
    inbox: Inputs,
    /// The inputs the provider named as held, whose reading it owes.
    held: BTreeSet<InputId>,
    takeover: Takeover,
    /// No host runs this execution: its session waits to be resumed.
    host_released: bool,
    /// The turn the last host was running when it ended with no host to resume it.
    cut_turn: Option<TurnId>,
}
impl Execution {
    /// A node whose turn ended on work of its own keeps its process and its memory while that
    /// work runs, and goes on without passing the gate, so it keeps its slot. A turn whose answer
    /// has not reached it yet does not work: it waits for a slot instead of holding one.
    fn holds_slot(&self) -> bool {
        !self.host_released && !self.answer_waits()
            && (matches!(self.resource, ResourceEvidence::Reserved | ResourceEvidence::ObservationPending)
                || self.activity.turn_runs_work()
                || (self.resource == ResourceEvidence::Available && !self.activity.rests()))
    }
}

// Startup has a reservation; subsequent activity requires an observed running execution.
impl Execution {
    fn answer_waits(&self) -> bool {
        self.callbacks.iter().any(|state| matches!(state, CallbackState::Decided(_)))
    }
    /// Who works for an execution that is not resting.
    fn worker(&self) -> Option<Worker> {
        match &self.activity {
            Activity::Launching(_) => Some(Worker::Alondra(Step::Starting)),
            Activity::InputPending(_) => Some(Worker::Alondra(Step::Delivering)),
            Activity::Turn { .. } => Some(Worker::Turn),
            Activity::OwnWork { .. } => Some(Worker::OwnWork),
            Activity::Continuation(_) => Some(Worker::Alondra(Step::Waking)),
            Activity::Awaiting(Await::Orchestrator(_)) => Some(Worker::Alondra(Step::Answering)),
            Activity::Awaiting(_) | Activity::Resting => None,
        }
    }
    /// What an execution the task runs is doing, or who it waits on.
    fn live(&self) -> Option<LiveState> {
        match &self.activity {
            Activity::Awaiting(Await::Instruction) => Some(LiveState::Paused),
            Activity::Awaiting(Await::User(card)) => Several::new([card.clone()]).map(LiveState::WaitingUser),
            Activity::Awaiting(Await::Machine) => Some(LiveState::WaitingCapacity(Capacity::Machine)),
            Activity::Awaiting(Await::Tasks(tasks)) => Some(LiveState::WaitingTask(tasks.clone())),
            Activity::Awaiting(Await::Commands) => Some(LiveState::RunningCommands),
            Activity::Awaiting(Await::Github) => Some(LiveState::WaitingCapacity(Capacity::Github)),
            _ => self.worker().map(LiveState::Working),
        }
    }
}

/// The user, when a card waits on them; else the capacity a pause waits on; else the orchestrator,
/// settling a node that stopped.
fn waits_on<'a>(cards: impl Iterator<Item = &'a Card>) -> Option<LiveState> {
    let mut capacity = None;
    let mut users = vec![];
    let mut orchestrator = false;
    for card in cards {
        match card.owner {
            Owner::User => users.push(card.id.clone()),
            Owner::Capacity(held) => capacity = Some(capacity.map_or(held, |kept: Capacity| kept.min(held))),
            Owner::Orchestrator => orchestrator = true,
        }
    }
    Several::new(users).map(LiveState::WaitingUser)
        .or(capacity.map(LiveState::WaitingCapacity))
        .or(orchestrator.then_some(LiveState::Working(Worker::Alondra(Step::Answering))))
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ActiveExecution(Execution);
impl ActiveExecution {
    fn new(execution: Execution) -> Result<Self, Refusal> {
        let reserved = execution.resource == ResourceEvidence::Reserved
            && matches!(execution.activity, Activity::Launching(_));
        if !reserved
            && (execution.resource != ResourceEvidence::Available
                || execution.activity == Activity::Resting)
        {
            return Err(Refusal::InvalidState);
        }
        Ok(Self(execution))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Session {
    Absent(Inputs),
    Present(Execution),
}
impl Session {
    fn execution(&self) -> Option<&Execution> {
        match self {
            Self::Absent(_) => None,
            Self::Present(execution) => Some(execution),
        }
    }
    fn execution_mut(&mut self) -> Option<&mut Execution> {
        match self {
            Self::Absent(_) => None,
            Self::Present(execution) => Some(execution),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Progress {
    Queued {
        stage: WorkStage,
        input: InputId,
        remaining: Inputs,
    },
    Executing {
        stage: WorkStage,
        execution: ActiveExecution,
    },
    Waiting {
        stage: WorkStage,
        cards: Decisions,
        session: Session,
    },
    Dependency {
        stage: WorkStage,
        tasks: NonEmpty<TaskId>,
        decisions: BTreeMap<InteractionId, Card>,
        session: Session,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum DeliveryGate {
    Review,
    Blocked(NonEmpty<TaskId>),
    AwaitingMerge(OperationId),
    Accepted,
}
#[derive(Clone, Debug, PartialEq, Eq)]
struct Delivered {
    delivery: InteractionId,
    gate: DeliveryGate,
    decisions: BTreeMap<InteractionId, Card>,
    session: Session,
    /// A turn started since the final result was presented: the node works on what it was told
    /// after delivering, and what it runs is for that.
    worked_since: bool,
}
#[derive(Clone, Debug, PartialEq, Eq)]
struct Finishing {
    intent: FinishIntent,
    remaining: NonEmpty<DrainObligation>,
    session: Session,
}
/// How a task that no execution runs starts once nothing holds it: for the first time, or again
/// at `stage` after it was reopened or its execution was released.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Start {
    First { input: InputId, remaining: Inputs },
    Again { stage: WorkStage, input: InputId, remaining: Inputs },
}

impl Start {
    fn of(state: &State) -> Option<Self> {
        match state {
            State::Unstarted { input, remaining } => Some(Self::First { input: input.clone(), remaining: remaining.clone() }),
            State::InProgress(Progress::Queued { stage, input, remaining }) => {
                Some(Self::Again { stage: *stage, input: input.clone(), remaining: remaining.clone() })
            }
            _ => None,
        }
    }
    fn into_state(self) -> State {
        match self {
            Self::First { input, remaining } => State::Unstarted { input, remaining },
            Self::Again { stage, input, remaining } => State::InProgress(Progress::Queued { stage, input, remaining }),
        }
    }
    fn stage(&self) -> WorkStage {
        match self {
            Self::First { .. } => WorkStage::Plan,
            Self::Again { stage, .. } => *stage,
        }
    }
    fn input(&self) -> &InputId {
        match self {
            Self::First { input, .. } | Self::Again { input, .. } => input,
        }
    }
    fn remaining(&self) -> &Inputs {
        match self {
            Self::First { remaining, .. } | Self::Again { remaining, .. } => remaining,
        }
    }
    fn remaining_mut(&mut self) -> &mut Inputs {
        match self {
            Self::First { remaining, .. } | Self::Again { remaining, .. } => remaining,
        }
    }
    fn pending(&self) -> Inputs {
        let mut pending = self.remaining().clone();
        pending.push_front(self.input().clone());
        pending
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum State {
    /// No node started the task: `input` starts it, and what it was told meanwhile follows.
    Unstarted { input: InputId, remaining: Inputs },
    /// No execution runs the task and none may be admitted until `tasks` land; it then starts as
    /// `start` says.
    AwaitingTasks { tasks: NonEmpty<TaskId>, start: Start },
    InProgress(Progress),
    Delivered(Delivered),
    Finishing(Finishing),
    Completed,
    Cancelled,
}

/// The aggregate cannot be deserialized, cloned, or independently edited as task/node phases.
/// Cross-record card ownership and commit/dispatch fencing are responsibilities of the store port.
#[derive(Debug, PartialEq, Eq)]
/// ```compile_fail,E0616
/// use alondra_domain::TaskLifecycle;
/// use alondra_foundation::TaskId;
/// use alondra_domain::InputId;
/// let mut task = TaskLifecycle::planned(TaskId::from("task"), InputId::new("initial").unwrap()).unwrap();
/// task.revision = 0;
/// ```
///
/// ```compile_fail,E0277
/// use alondra_domain::TaskLifecycle;
/// fn duplicate<T: Clone>() {}
/// duplicate::<TaskLifecycle>();
/// ```
pub struct TaskLifecycle {
    task: TaskId,
    revision: Revision,
    generation: u64,
    /// Replayed from completed cancellations; reopening never makes their uncertain sends live.
    cancelled_through_generation: u64,
    state: State,
    /// Which launch plan the task would start with; a reviewed new plan moves it on.
    plan_revision: u64,
    /// Decisions holding the task, each with the plan revision it held. Kept apart from `state`,
    /// so no phase change, dependency or reopening releases one: only its settlement does.
    plan_reviews: BTreeMap<InteractionId, u64>,
    /// Work the node declared it runs after the merge, until its fact ends it. Kept apart from
    /// `state` until the task finishes, when it becomes one of the obligations the ending owes.
    post_merge: Option<OperationId>,
    /// The doubtful inputs, by the card that holds each one until the user settles it.
    doubts: BTreeMap<InteractionId, InputId>,
    /// Inputs the user settled (sent again, taken as received, or dropped with the task), whose
    /// uncertain handoff no longer holds the task.
    settled: BTreeSet<InputId>,
    /// How many turns in a row ended empty and woke the node, with no new fact since, and the
    /// input of the last wake: once `EMPTY_TURN_WAKES` did, the next empty turn waits on a case.
    empty_turns: u8,
    woken: Option<InputId>,
    /// How many contradictions came in a row with no progress between them, and whether the last
    /// one ends the open turn, whose end comes next.
    recoveries: u8,
    ending: bool,
    /// The last recovery asked for a host that resumes the session; the host's end settles it.
    replacing: bool,
    /// The revision since which the task owes its current `obligation()`.
    owed_since: Revision,
}

/// Where a done or cancelled task's lifecycle ended, as a summary of its journal keeps it: every
/// field the lifecycle holds once it ended. Only an ended lifecycle gives one, and only an ended
/// lifecycle is built from one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EndedLifecycle {
    pub task: TaskId,
    pub revision: Revision,
    pub cancelled: bool,
    pub generation: u64,
    pub cancelled_through_generation: u64,
    pub plan_revision: u64,
    pub plan_reviews: BTreeMap<InteractionId, u64>,
    pub post_merge: Option<OperationId>,
    pub doubts: BTreeMap<InteractionId, InputId>,
    pub settled: BTreeSet<InputId>,
    pub empty_turns: u8,
    pub woken: Option<InputId>,
    pub recoveries: u8,
    pub ending: bool,
    pub replacing: bool,
    pub owed_since: Revision,
}

impl TaskLifecycle {
    pub fn planned(task: TaskId, input: InputId) -> Result<Self, Refusal> {
        valid_id(&task.0)?;
        Ok(Self {
            task,
            revision: 0,
            generation: 0,
            cancelled_through_generation: 0,
            state: State::Unstarted { input, remaining: Inputs::new() },
            plan_revision: 0,
            plan_reviews: BTreeMap::new(),
            post_merge: None,
            doubts: BTreeMap::new(),
            settled: BTreeSet::new(),
            empty_turns: 0,
            woken: None,
            recoveries: 0,
            ending: false,
            replacing: false,
            owed_since: 0,
        })
    }
    pub fn task(&self) -> &TaskId {
        &self.task
    }
    /// The summary of this lifecycle once it ended; none while the task may still move.
    pub fn ended(&self) -> Option<EndedLifecycle> {
        let cancelled = match self.state {
            State::Completed => false,
            State::Cancelled => true,
            _ => return None,
        };
        Some(EndedLifecycle {
            task: self.task.clone(),
            revision: self.revision,
            cancelled,
            generation: self.generation,
            cancelled_through_generation: self.cancelled_through_generation,
            plan_revision: self.plan_revision,
            plan_reviews: self.plan_reviews.clone(),
            post_merge: self.post_merge.clone(),
            doubts: self.doubts.clone(),
            settled: self.settled.clone(),
            empty_turns: self.empty_turns,
            woken: self.woken.clone(),
            recoveries: self.recoveries,
            ending: self.ending,
            replacing: self.replacing,
            owed_since: self.owed_since,
        })
    }
    /// The ended lifecycle `ended` summarizes, as the replay of the journal it summarizes left it.
    pub fn from_ended(ended: EndedLifecycle) -> Result<Self, Refusal> {
        valid_id(&ended.task.0)?;
        if ended.revision == 0 || ended.revision > MAX_REVISION || ended.owed_since > ended.revision
            || ended.cancelled_through_generation > ended.generation
            || ended.plan_reviews.keys().any(|review| review.0.trim().is_empty())
            || ended.doubts.keys().any(|card| card.0.trim().is_empty())
        {
            return Err(Refusal::InvalidState);
        }
        Ok(Self {
            task: ended.task,
            revision: ended.revision,
            generation: ended.generation,
            cancelled_through_generation: ended.cancelled_through_generation,
            state: if ended.cancelled { State::Cancelled } else { State::Completed },
            plan_revision: ended.plan_revision,
            plan_reviews: ended.plan_reviews,
            post_merge: ended.post_merge,
            doubts: ended.doubts,
            settled: ended.settled,
            empty_turns: ended.empty_turns,
            woken: ended.woken,
            recoveries: ended.recoveries,
            ending: ended.ending,
            replacing: ended.replacing,
            owed_since: ended.owed_since,
        })
    }
    /// How many turns in a row ended empty and woke the node, with no new fact since.
    pub fn empty_turns(&self) -> u8 {
        self.empty_turns
    }
    /// Whether the next turn that ends empty hands the node back its turn.
    fn may_wake(&self) -> bool {
        self.empty_turns < EMPTY_TURN_WAKES
    }
    /// Whether the end of the running turn, with nothing explaining what follows, hands the node
    /// back its turn: the task runs, the turn leaves no work and no notification behind, nothing
    /// already waits to reach the node, and its empty turns in a row are under `EMPTY_TURN_WAKES`.
    pub fn hands_back_an_empty_turn(&self) -> bool {
        self.may_wake() && self.turn_leaves_nothing()
    }
    /// Whether nothing follows the running turn by itself: the task runs, the turn leaves no work
    /// and no notification behind, and nothing already waits to reach the node.
    pub fn turn_leaves_nothing(&self) -> bool {
        let State::InProgress(Progress::Executing { execution, .. }) = &self.state else {
            return false;
        };
        let execution = &execution.0;
        execution.inbox.is_empty()
            && match &execution.activity {
                Activity::Turn { work, continuations, taken, .. } => work.is_empty() && continuations.is_subset(taken),
                Activity::Awaiting(_) | Activity::Resting => true,
                Activity::Launching(_) | Activity::InputPending(_) | Activity::OwnWork { .. } | Activity::Continuation(_) => false,
            }
    }
    fn wake_with(&mut self, input: InputId) {
        self.empty_turns += 1;
        self.woken = Some(input);
    }
    fn rest_wakes(&mut self) {
        self.empty_turns = 0;
        self.woken = None;
    }
    pub fn revision(&self) -> Revision {
        self.revision
    }
    /// How many executions the task has had: the next one is admitted with the one after.
    pub fn generation(&self) -> u64 {
        self.generation
    }
    /// Uncertain sends through this execution belong to a cancellation already drained.
    pub fn cancelled_through_generation(&self) -> u64 {
        self.cancelled_through_generation
    }
    pub fn plan_revision(&self) -> u64 {
        self.plan_revision
    }
    /// The decisions holding the task, with the plan revision each held.
    pub fn plan_reviews(&self) -> Vec<(&InteractionId, u64)> {
        self.plan_reviews.iter().map(|(review, revision)| (review, *revision)).collect()
    }
    pub fn phase(&self) -> TaskPhase {
        match self.state {
            State::Unstarted { .. } | State::AwaitingTasks { start: Start::First { .. }, .. } => TaskPhase::Unstarted,
            State::InProgress(_) | State::AwaitingTasks { start: Start::Again { .. }, .. } => TaskPhase::InProgress,
            State::Delivered(_) => TaskPhase::Delivered,
            State::Finishing(_) => TaskPhase::Finishing,
            State::Completed => TaskPhase::Completed,
            State::Cancelled => TaskPhase::Cancelled,
        }
    }
    fn session(&self) -> Option<&Execution> {
        match &self.state {
            State::InProgress(Progress::Executing { execution, .. }) => Some(&execution.0),
            State::InProgress(
                Progress::Waiting { session, .. } | Progress::Dependency { session, .. },
            ) => session.execution(),
            State::Delivered(delivered) => delivered.session.execution(),
            State::Finishing(finishing) => finishing.session.execution(),
            State::Unstarted { .. }
            | State::AwaitingTasks { .. }
            | State::InProgress(Progress::Queued { .. })
            | State::Completed
            | State::Cancelled => None,
        }
    }
    fn session_mut(&mut self) -> Option<&mut Execution> {
        match &mut self.state {
            State::InProgress(Progress::Executing { execution, .. }) => Some(&mut execution.0),
            State::InProgress(
                Progress::Waiting { session, .. } | Progress::Dependency { session, .. },
            ) => session.execution_mut(),
            State::Delivered(delivered) => delivered.session.execution_mut(),
            State::Finishing(finishing) => finishing.session.execution_mut(),
            State::Unstarted { .. }
            | State::AwaitingTasks { .. }
            | State::InProgress(Progress::Queued { .. })
            | State::Completed
            | State::Cancelled => None,
        }
    }
    pub fn execution(&self) -> Option<&ExecutionStamp> {
        self.session().map(|execution| &execution.stamp)
    }
    pub fn takeover(&self) -> Takeover {
        self.session().map_or(Takeover::None, |execution| execution.takeover)
    }
    pub fn activity(&self) -> ActivityView {
        self.session().map_or(ActivityView::None, |execution| {
            if execution.resource == ResourceEvidence::Released {
                if execution.activity.owns_work() {
                    ActivityView::OwnWork
                } else {
                    ActivityView::Resting
                }
            } else {
                execution.activity.view()
            }
        })
    }
    /// The root turn the execution is running, if it is in one.
    pub fn turn(&self) -> Option<&TurnId> {
        match &self.session()?.activity {
            Activity::Turn { id, .. } => Some(id),
            _ => None,
        }
    }
    /// The work the execution holds as running, in its root turn or as work of its own.
    pub fn running_work(&self) -> Vec<&WorkId> {
        match self.session().map(|execution| &execution.activity) {
            Some(Activity::Turn { work, .. }) => work.iter().collect(),
            Some(Activity::OwnWork { work, .. }) => work.iter().collect(),
            _ => vec![],
        }
    }
    /// What the execution's last turn ended waiting for, while nothing has moved it on since.
    pub fn awaits(&self) -> Option<&Await> {
        match &self.session()?.activity {
            Activity::Awaiting(awaits) => Some(awaits),
            _ => None,
        }
    }
    /// The notifications of work that ended which the running root turn found waiting when it
    /// started, and so read, that its end has not yet said what became of.
    pub fn notifications_read(&self) -> Vec<&ContinuationId> {
        match self.session().map(|execution| &execution.activity) {
            Some(Activity::Turn { continuations, taken, .. }) => continuations.intersection(taken)
                .filter_map(|wake| match wake {
                    Wake::Owned(continuation) => Some(continuation),
                    Wake::Callback(_) => None,
                })
                .collect(),
            _ => vec![],
        }
    }
    /// How far stopping the root turn the execution runs went, if it is in one.
    pub fn turn_stop(&self) -> Option<TurnStop> {
        match &self.session()?.activity {
            Activity::Turn { stop, .. } => Some(*stop),
            _ => None,
        }
    }
    /// Where the callback `id` of the current execution stands, if it waits on it.
    pub fn callback(&self, id: &CallbackId) -> Option<CallbackView> {
        self.session()?.callbacks.iter().find_map(|state| match state {
            CallbackState::AwaitingAnswer(callback) if callback == id => Some(CallbackView::AwaitingAnswer),
            CallbackState::Answered(callback) | CallbackState::Decided(callback) if callback == id => Some(CallbackView::Answered),
            _ => None,
        })
    }
    /// No native turn, owned work, input, effect or other callback remains before a host move.
    /// The allowed callbacks have answers that this host cannot consume without starting work.
    pub fn quiescent_except_callbacks(&self, allowed: &BTreeSet<CallbackId>) -> bool {
        let Some(execution) = self.session() else { return false };
        !allowed.is_empty()
            && execution.resource == ResourceEvidence::Available
            && execution.inbox.is_empty()
            && execution.effects.is_empty()
            && execution.callbacks.iter().all(|state| matches!(state,
                CallbackState::Answered(callback) | CallbackState::Decided(callback) if allowed.contains(callback)))
            && matches!(&execution.activity, Activity::Continuation(pending)
                if pending.iter().all(|wake| matches!(wake, Wake::Callback(callback) if allowed.contains(callback))))
    }
    /// Nothing of the execution lives in its host: no turn, work, callback, effect or input, and no
    /// work after the merge that only the running session can report: a delivery still in review
    /// has not started it, and the session that resumes goes on with it once the merge lands. The
    /// inputs a pause holds
    /// wait for the pause's end, not for the host, unless the host said it holds one.
    pub fn can_release_host(&self) -> bool {
        let Some(execution) = self.session() else { return false };
        let unheld = || execution_pending(execution).iter().all(|input| !execution.held.contains(input));
        let waits = if self.held_by_pause() {
            matches!(execution.activity, Activity::InputPending(_)) || execution.activity.rests()
        } else {
            (execution.activity.rests() || self.leaves_work_running_after_delivery(execution)) && !self.has_pending()
        };
        matches!(self.state, State::InProgress(_) | State::Delivered(_))
            && execution.resource == ResourceEvidence::Available
            && waits
            && unheld()
            && !execution.host_released
            && execution.callbacks.is_empty()
            && execution.effects.is_empty()
            && (self.post_merge().is_none() || self.in_review())
    }
    /// Whether the node of the task delivered its final result and still has work running, or ended
    /// unheard, with no work declared for after the merge.
    pub fn leaves_work_running(&self) -> bool {
        self.session().is_some_and(|execution| self.leaves_work_running_after_delivery(execution))
    }
    /// Whether the node's own work still runs, or ended unheard, after the task's final result,
    /// with no work declared for after the merge: nothing the node left running has a use any more.
    fn leaves_work_running_after_delivery(&self, execution: &Execution) -> bool {
        matches!(self.state, State::Delivered(Delivered { worked_since: false, .. }))
            && self.post_merge().is_none()
            && matches!(execution.activity, Activity::OwnWork { .. } | Activity::Continuation(_))
    }
    /// Whether no host runs the execution and its session waits to be resumed.
    pub fn host_released(&self) -> bool {
        self.session().is_some_and(|execution| execution.host_released)
    }
    /// The callback a card the task holds decides, if it decides one.
    pub fn card_callback(&self, card: &InteractionId) -> Option<&CallbackId> {
        let held = match &self.state {
            State::InProgress(Progress::Waiting { cards, .. }) => cards.iter().find(|held| &held.id == card),
            State::InProgress(Progress::Dependency { decisions, .. }) => decisions.get(card),
            State::Delivered(delivered) => delivered.decisions.get(card),
            _ => None,
        };
        held?.callback.as_ref()
    }
    pub fn cursor(&self) -> Option<u64> {
        self.session().map(|execution| execution.cursor)
    }
    pub fn resource(&self) -> Option<ResourceEvidence> {
        self.session().map(|execution| execution.resource)
    }
    pub fn holds_slot(&self) -> bool {
        if let State::Finishing(finishing) = &self.state {
            return finishing.remaining.iter().any(|obligation| {
                matches!(
                    obligation,
                    DrainObligation::Execution(_)
                        | DrainObligation::Work(_)
                        | DrainObligation::PostMerge(_)
                )
            });
        }
        self.session().is_some_and(Execution::holds_slot)
    }
    /// An input waits to start a turn of a session that was resting: it needs a slot of the gate.
    pub fn input_starts_turn(&self) -> bool {
        self.session().is_some_and(|execution| execution.resource == ResourceEvidence::Available && matches!(execution.activity, Activity::InputPending(_)))
    }
    /// The user answered a decision a turn held open, which took no slot while it waited on them.
    /// A task that finishes drains its execution with the slot it holds, without the gate.
    pub fn answer_goes_on(&self) -> bool {
        !matches!(self.state, State::Finishing(_)) && self.session().is_some_and(Execution::answer_waits)
    }
    /// What the node goes on with waits for a slot of the gate.
    pub fn waits_for_slot(&self) -> bool {
        self.input_starts_turn() || self.answer_goes_on()
    }
    /// What waits for a slot of the gate, by id: the input that starts a turn and the answers that
    /// have not reached theirs. A slot given for these does not cover what waits after them.
    pub fn slot_waiters(&self) -> BTreeSet<String> {
        let Some(execution) = self.session() else { return BTreeSet::new() };
        let input = match &execution.activity {
            Activity::InputPending(input) if self.input_starts_turn() => Some(format!("input:{}", input.as_str())),
            _ => None,
        };
        let answers = execution.callbacks.iter().filter(|_| self.answer_goes_on()).filter_map(|state| match state {
            CallbackState::Decided(callback) => Some(format!("answer:{}", callback.as_str())),
            _ => None,
        });
        input.into_iter().chain(answers).collect()
    }
    /// Whether a pause card holds the task: another pause is refused while it does.
    pub fn held_by_pause(&self) -> bool {
        self.cards().iter().any(|(_, reason)| *reason == WaitReason::Pause)
    }
    pub fn cards(&self) -> Vec<(&InteractionId, WaitReason)> {
        match &self.state {
            State::InProgress(Progress::Waiting { cards, .. }) => {
                cards.iter().map(|card| (&card.id, card.reason)).collect()
            }
            State::Delivered(delivered) => delivered
                .decisions
                .values()
                .map(|card| (&card.id, card.reason))
                .collect(),
            State::InProgress(Progress::Dependency { decisions, .. }) => decisions
                .values()
                .map(|card| (&card.id, card.reason))
                .collect(),
            _ => vec![],
        }
    }
    /// Who settles the card `id` the task waits on, if it waits on it.
    pub fn card_owner(&self, id: &InteractionId) -> Option<Owner> {
        match &self.state {
            State::InProgress(Progress::Waiting { cards, .. }) => cards.iter().find(|card| card.id == *id).map(|card| card.owner),
            State::Delivered(Delivered { decisions, .. }) | State::InProgress(Progress::Dependency { decisions, .. }) => decisions.get(id).map(|card| card.owner),
            _ => None,
        }
    }
    /// What the task is doing, or who it waits on. `None` only before it starts and once it ended.
    pub fn live(&self) -> Option<LiveState> {
        match &self.state {
            State::Unstarted { .. } | State::Completed | State::Cancelled => None,
            State::InProgress(Progress::Queued { .. }) => Some(LiveState::WaitingCapacity(Capacity::Gate)),
            State::AwaitingTasks { start: Start::First { .. }, .. } => None,
            State::AwaitingTasks { tasks, start: Start::Again { .. } } => Several::new(tasks.iter().cloned()).map(LiveState::WaitingTask),
            State::InProgress(Progress::Executing { execution, .. }) => execution.0.live(),
            State::InProgress(Progress::Waiting { cards, .. }) => waits_on(cards.iter()),
            State::InProgress(Progress::Dependency { tasks, decisions, .. }) => {
                waits_on(decisions.values()).or_else(|| Several::new(tasks.iter().cloned()).map(LiveState::WaitingTask))
            }
            State::Delivered(delivered) => match &delivered.gate {
                DeliveryGate::Review => {
                    let users = delivered.decisions.values().filter(|card| card.owner == Owner::User).map(|card| card.id.clone());
                    Several::new(std::iter::once(delivered.delivery.clone()).chain(users)).map(LiveState::WaitingUser)
                }
                gate => waits_on(delivered.decisions.values()).or_else(|| match gate {
                    DeliveryGate::Blocked(tasks) => Several::new(tasks.iter().cloned()).map(LiveState::WaitingTask),
                    DeliveryGate::AwaitingMerge(_) => Some(LiveState::Working(Worker::Alondra(Step::Merging))),
                    DeliveryGate::Accepted | DeliveryGate::Review => Some(LiveState::Working(Worker::Alondra(Step::Finishing))),
                }),
            },
            State::Finishing(finishing) => Some(LiveState::Working(
                if finishing.session.execution().is_some_and(|execution| matches!(execution.activity, Activity::Turn { .. })) {
                    Worker::Turn
                } else if finishing.remaining.iter().any(|obligation| matches!(obligation, DrainObligation::PostMerge(_))) {
                    Worker::AfterMerge
                } else if finishing.remaining.iter().any(|obligation| matches!(obligation, DrainObligation::Work(_))) {
                    Worker::OwnWork
                } else {
                    Worker::Alondra(Step::Finishing)
                },
            )),
        }
    }
    pub fn stage(&self) -> Option<WorkStage> {
        match &self.state {
            State::Unstarted { .. } => Some(WorkStage::Plan),
            State::AwaitingTasks { start, .. } => Some(start.stage()),
            State::InProgress(
                Progress::Queued { stage, .. }
                | Progress::Executing { stage, .. }
                | Progress::Waiting { stage, .. }
                | Progress::Dependency { stage, .. },
            ) => Some(*stage),
            _ => None,
        }
    }
    /// Whether no execution runs the task: the next one would be its admission.
    pub fn unadmitted(&self) -> bool {
        matches!(
            self.state,
            State::Unstarted { .. }
                | State::AwaitingTasks { .. }
                | State::InProgress(Progress::Queued { .. } | Progress::Dependency { session: Session::Absent(_), .. })
        )
    }
    pub fn dependencies(&self) -> Vec<&TaskId> {
        match &self.state {
            State::InProgress(Progress::Dependency { tasks, .. }) | State::AwaitingTasks { tasks, .. } => tasks.iter().collect(),
            State::Delivered(Delivered {
                gate: DeliveryGate::Blocked(tasks),
                ..
            }) => tasks.iter().collect(),
            _ => vec![],
        }
    }
    pub fn pending_inputs(&self) -> Vec<&InputId> {
        let (first, queue) = self.waiting();
        first.into_iter().chain(queue.into_iter().flat_map(Inputs::iter)).collect()
    }
    /// Whether `input` is one of `pending_inputs`, without listing them.
    pub fn is_pending(&self, input: &InputId) -> bool {
        let (first, queue) = self.waiting();
        first == Some(input) || queue.is_some_and(|queue| queue.contains(input))
    }
    fn has_pending(&self) -> bool {
        let (first, queue) = self.waiting();
        first.is_some() || queue.is_some_and(|queue| !queue.is_empty())
    }
    /// The pending inputs: the one the task starts or resumes with, then the queue behind it.
    fn waiting(&self) -> (Option<&InputId>, Option<&Inputs>) {
        let session = match &self.state {
            State::Unstarted { input, remaining } => return (Some(input), Some(remaining)),
            State::AwaitingTasks { start, .. } => return (Some(start.input()), Some(start.remaining())),
            State::InProgress(Progress::Queued {
                input, remaining, ..
            }) => return (Some(input), Some(remaining)),
            State::InProgress(
                Progress::Waiting { session, .. } | Progress::Dependency { session, .. },
            ) => session,
            State::Delivered(delivered) => &delivered.session,
            State::Finishing(finishing) => &finishing.session,
            State::InProgress(Progress::Executing { execution, .. }) => {
                return execution_waiting(&execution.0);
            }
            State::Completed | State::Cancelled => return (None, None),
        };
        match session {
            Session::Absent(pending) => (None, Some(pending)),
            Session::Present(execution) => execution_waiting(execution),
        }
    }
    /// Who works while the delivery waits for the user's review: the input the session takes up,
    /// a turn (the one that presented it too) or the wake that starts one. Nobody works while the
    /// node is paused, and work it left running after its turn is not a turn.
    pub fn working_on_delivery(&self) -> Option<Worker> {
        let State::Delivered(delivered) = &self.state else { return None };
        if delivered.gate != DeliveryGate::Review || delivered.decisions.values().any(|card| card.reason == WaitReason::Pause) {
            return None;
        }
        let execution = delivered.session.execution()?;
        match &execution.activity {
            Activity::Launching(_) | Activity::InputPending(_) | Activity::Turn { .. } | Activity::Continuation(_) => execution.worker(),
            Activity::OwnWork { .. } | Activity::Awaiting(_) | Activity::Resting => None,
        }
    }
    /// Who works, while the delivery waits for the user's review, on what the user replied to it:
    /// an input still on its way, a turn, or work of its own that outlived its turn and the turn
    /// its end wakes. Nobody works once the session rests or waits on the user, or while the node
    /// is paused.
    pub fn working_on_reply(&self) -> Option<Worker> {
        let State::Delivered(delivered) = &self.state else { return None };
        if delivered.gate != DeliveryGate::Review || delivered.decisions.values().any(|card| card.reason == WaitReason::Pause) {
            return None;
        }
        delivered.session.execution().and_then(Execution::worker)
            .or_else(|| self.has_pending().then_some(Worker::Alondra(Step::Delivering)))
    }
    /// Its delivery stands for the user's review: not held behind another task, not accepted.
    pub fn in_review(&self) -> bool {
        matches!(&self.state, State::Delivered(Delivered { gate: DeliveryGate::Review, .. }))
    }
    pub fn delivery(&self) -> Option<&InteractionId> {
        match &self.state {
            State::Delivered(delivered) => Some(&delivered.delivery),
            _ => None,
        }
    }
    /// The user accepted the standing delivery and nothing of it waits for a merge.
    pub fn accepted(&self) -> bool {
        matches!(&self.state, State::Delivered(delivered) if delivered.gate == DeliveryGate::Accepted)
    }
    /// What a finishing task ends as, once what it owes is drained.
    pub fn finishing_intent(&self) -> Option<FinishIntent> {
        match &self.state {
            State::Finishing(finishing) => Some(finishing.intent),
            _ => None,
        }
    }
    /// The work after the merge that still holds the task, declared or owed by its ending.
    pub fn post_merge(&self) -> Option<&OperationId> {
        self.post_merge.as_ref().or_else(|| {
            self.drain().find_map(|obligation| match obligation {
                DrainObligation::PostMerge(operation) => Some(operation),
                _ => None,
            })
        })
    }
    /// The doubtful inputs, each with the card that holds it.
    pub fn doubts(&self) -> Vec<(&InteractionId, &InputId)> {
        self.doubts.iter().collect()
    }
    /// Whether the user settled `input`, so an uncertain handoff of it no longer holds the task.
    pub fn settled(&self, input: &InputId) -> bool {
        self.settled.contains(input)
    }
    pub fn drain(&self) -> impl Iterator<Item = &DrainObligation> {
        let obligations = match &self.state {
            State::Finishing(finishing) => Some(&finishing.remaining),
            _ => None,
        };
        obligations.into_iter().flat_map(NonEmpty::iter)
    }

    /// Rejection leaves the entire aggregate, including the runtime cursor, unchanged.
    pub fn apply(&mut self, expected_revision: Revision, event: Event) -> Result<(), Refusal> {
        *self = self.advanced(expected_revision, event)?;
        Ok(())
    }

    /// The aggregate `event` leads to, leaving this one as it was for whoever still reads it.
    pub fn advanced(&self, expected_revision: Revision, event: Event) -> Result<Self, Refusal> {
        if expected_revision != self.revision {
            return Err(Refusal::StaleRevision);
        }
        crate::measure::event_applied();
        if self.revision >= MAX_REVISION {
            return Err(Refusal::RevisionExhausted);
        }
        let mut candidate = Self {
            task: self.task.clone(),
            revision: self.revision,
            generation: self.generation,
            cancelled_through_generation: self.cancelled_through_generation,
            state: self.state.clone(),
            plan_revision: self.plan_revision,
            plan_reviews: self.plan_reviews.clone(),
            post_merge: self.post_merge.clone(),
            doubts: self.doubts.clone(),
            settled: self.settled.clone(),
            empty_turns: self.empty_turns,
            woken: self.woken.clone(),
            recoveries: self.recoveries,
            ending: false,
            replacing: self.replacing && !matches!(&event, Event::Admit { .. } | Event::Runtime { fact: RuntimeFact::HostEnded { .. } | RuntimeFact::HostStopped { .. }, .. }),
            owed_since: self.owed_since,
        };
        let keeps_wake = keeps_wake(&event, self.woken.as_ref());
        let keeps_recoveries = contradiction::keeps_recoveries(&event, self.ending);
        if let Event::Contradicted { recovery, .. } = &event {
            candidate.ending = recovery.followed();
        }
        candidate.transition(event)?;
        if !keeps_wake {
            candidate.rest_wakes();
        }
        if !keeps_recoveries {
            candidate.recoveries = 0;
        }
        candidate.revision += 1;
        if candidate.owes() != self.owes() {
            candidate.owed_since = candidate.revision;
        }
        Ok(candidate)
    }
}

/// Whether `event` leaves the count of empty turns as it was: only the wake itself starting its
/// turn, the turn's end (which counts it), and what neither the node nor anyone told the task.
/// Any card, delivery, work of the node's own, input or new execution starts the count again.
fn keeps_wake(event: &Event, woken: Option<&InputId>) -> bool {
    let Event::Runtime { fact, .. } = event else {
        return matches!(event, Event::RequestControl { .. } | Event::DrainObserved { .. } | Event::AwaitEnded { .. } | Event::Unfinished { .. } | Event::HostReleased | Event::HostRetaken | Event::CommandsStopped { .. }
            | Event::Contradicted { .. } | Event::EvidenceUnapplied { .. });
    };
    match fact {
        RuntimeFact::TurnStarted { trigger: Trigger::Input(input), .. } | RuntimeFact::InputConsumed { input } => Some(input) == woken,
        RuntimeFact::TurnEnded { .. }
        | RuntimeFact::ResourceAvailable
        | RuntimeFact::EffectAccepted { .. }
        | RuntimeFact::EffectObserved { .. }
        | RuntimeFact::InterruptAccepted { .. }
        | RuntimeFact::Notification
        | RuntimeFact::InputHeld { .. }
        | RuntimeFact::TakenOver
        | RuntimeFact::TakeoverUnanswered => true,
        RuntimeFact::Ask { .. }
        | RuntimeFact::TurnStarted { .. }
        | RuntimeFact::InputDropped { .. }
        | RuntimeFact::WorkStarted { .. }
        | RuntimeFact::WorkEnded { .. }
        | RuntimeFact::ContinuationConsumed { .. }
        | RuntimeFact::ConnectionLost { .. }
        | RuntimeFact::ResourceReleased { .. }
        | RuntimeFact::CallbackSettled { .. }
        | RuntimeFact::CallbackAborted { .. }
        | RuntimeFact::AnsweredByPolicy { .. }
        | RuntimeFact::HostEnded { .. } | RuntimeFact::HostStopped { .. } => false,
    }
}

fn callback_id(state: &CallbackState) -> &CallbackId {
    match state {
        CallbackState::AwaitingAnswer(id) | CallbackState::Answered(id) | CallbackState::Decided(id) => id,
    }
}

/// The task goes on with `input` while `decisions` still wait: the input reaches the session, or
/// waits in its inbox behind a pause, and the task waits on the cards.
fn waiting_with_input(
    mut session: Session,
    stage: WorkStage,
    decisions: BTreeMap<InteractionId, Card>,
    input: InputId,
) -> Result<State, Refusal> {
    match &mut session {
        Session::Absent(pending) => {
            if pending.contains(&input) {
                return Err(Refusal::DuplicateObligation);
            }
            pending.push_back(input);
        }
        Session::Present(execution) => {
            if execution.resource != ResourceEvidence::Available {
                return Err(Refusal::InvalidState);
            }
            if decisions.values().any(|card| card.reason == WaitReason::Pause) {
                if execution.inbox.contains(&input) {
                    return Err(Refusal::DuplicateObligation);
                }
                execution.inbox.push_back(input);
            } else {
                queue_input(execution, input)?;
            }
        }
    }
    Ok(State::InProgress(Progress::Waiting { stage, cards: Decisions::new(decisions)?, session }))
}

fn progress_with_input(
    mut session: Session,
    stage: WorkStage,
    input: InputId,
) -> Result<State, Refusal> {
    match &mut session {
        Session::Absent(pending) => {
            if pending.contains(&input) {
                return Err(Refusal::DuplicateObligation);
            }
            pending.push_back(input);
            let first = pending.pop_front().ok_or(Refusal::EmptyObligation)?;
            Ok(State::InProgress(Progress::Queued {
                stage,
                input: first,
                remaining: pending.clone(),
            }))
        }
        Session::Present(execution) => {
            if execution.resource != ResourceEvidence::Available {
                return Err(Refusal::InvalidState);
            }
            queue_input(execution, input)?;
            Ok(State::InProgress(Progress::Executing {
                stage,
                execution: ActiveExecution::new(execution.clone())?,
            }))
        }
    }
}

fn tell(session: &mut Session, input: InputId) -> Result<(), Refusal> {
    match session {
        Session::Present(execution) => queue_input(execution, input),
        Session::Absent(pending) => {
            pending.push_back(input);
            Ok(())
        }
    }
}

fn queue_input(execution: &mut Execution, input: InputId) -> Result<(), Refusal> {
    if execution.inbox.contains(&input)
        || matches!(&execution.activity, Activity::Launching(id) | Activity::InputPending(id) if id == &input)
    {
        return Err(Refusal::DuplicateObligation);
    }
    execution.inbox.push_back(input);
    if execution.activity.rests() {
        let first = execution
            .inbox
            .pop_front()
            .ok_or(Refusal::EmptyObligation)?;
        execution.activity = Activity::InputPending(first);
    }
    Ok(())
}

fn add_callback_wake(activity: &mut Activity, callback: CallbackId) -> Result<(), Refusal> {
    let wake = Wake::Callback(callback);
    match activity {
        Activity::Turn { continuations, .. } | Activity::OwnWork { continuations, .. } => {
            if !continuations.insert(wake) {
                return Err(Refusal::DuplicateObligation);
            }
        }
        Activity::Continuation(pending) => {
            let mut values = pending.values();
            if !values.insert(wake) {
                return Err(Refusal::DuplicateObligation);
            }
            *pending = NonEmpty::new(values)?;
        }
        Activity::Awaiting(_) | Activity::Resting => *activity = Activity::Continuation(NonEmpty::new([wake])?),
        // Claude asks from a turn the task did not see start, before it reads the pending input:
        // it goes on inside that turn, so nothing has to wake it.
        Activity::InputPending(_) => {}
        Activity::Launching(_) => return Err(Refusal::InvalidState),
    }
    Ok(())
}

fn remove_callback_wake(activity: &mut Activity, callback: &CallbackId) -> Result<(), Refusal> {
    let wake = Wake::Callback(callback.clone());
    match activity {
        Activity::Turn { continuations, .. } | Activity::OwnWork { continuations, .. } => {
            continuations.remove(&wake);
        }
        Activity::Continuation(pending) => {
            let mut values = pending.values();
            values.remove(&wake);
            *activity = if values.is_empty() {
                Activity::Resting
            } else {
                Activity::Continuation(NonEmpty::new(values)?)
            };
        }
        _ => {}
    }
    Ok(())
}

fn execution_waiting(execution: &Execution) -> (Option<&InputId>, Option<&Inputs>) {
    let first = match &execution.activity {
        Activity::Launching(input) | Activity::InputPending(input) => Some(input),
        _ => None,
    };
    (first, Some(&execution.inbox))
}

/// What the execution has not consumed, in the order it waits.
fn execution_pending(execution: &Execution) -> Inputs {
    let mut pending = execution.inbox.clone();
    if let Activity::Launching(input) | Activity::InputPending(input) = &execution.activity {
        pending.push_front(input.clone());
    }
    pending
}
