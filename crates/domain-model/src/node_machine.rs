// implements: task-flow
//! The one state of every node. A node is in exactly one `NodePhase`, and only `next` moves it:
//! what Claude Code reports, the hooks, the gate, the listing of real sessions and the domain's own
//! commands are events it accepts or refuses. The gate, Tasks, the header and the TUI read
//! the phase; none keeps a state of its own.
use super::*;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

type Result<T> = std::result::Result<T, DomainError>;
pub use alondra_core::model::Millis;

/// The cards that put the last words of a node whose turn ended with nothing for the user in front
/// of them.
pub const UNHEARD_PREFIX: &str = "unheard-";
/// The one option of such a card: the node carries on with its task.
pub const CARRY_ON: &str = "carry_on";
pub const CARRY_ON_LABEL: &str = "Carry on";
pub(super) const CARRY_ON_MEANS: &str = "It goes on with its task and asks you through a card when it needs you";
/// The cards of the pauses the gate holds a node of the Agent SDK in, which its task's lifecycle
/// keeps: who the pause waits for and since when are in the card's id, so the journal keeps them.
/// They stay out of Waiting for You: the task's row shows the pause and its Resume button.
pub const NODE_PAUSE_PREFIX: &str = "node-pause-";
/// The one option of such a card: the user resumes the node, as with the Resume of its task.
pub const NODE_PAUSE_RESUME: &str = "resume";

/// The card behind a pause of the gate of the node of `task`, which nobody sees.
pub fn node_pause_interaction(id: InteractionId, task: &TaskId, title: &str, system: SystemCard, revision: u64) -> Interaction {
    let need = fit_title(title, CardSpec::TITLED_NEED_MAX, |title| format!("Resume “{title}”"));
    Interaction {
        attachments: vec![],
        id,
        scope: Scope::Task { task_id: task.clone() },
        author: Author::System,
        recipient: Recipient::User,
        body: need.clone(),
        blocking: false,
        subject: None,
        payload: InteractionPayload::Question {
            options: vec![QuestionOption { id: NODE_PAUSE_RESUME.into(), label: "Resume".into(), description: None }],
            answer: None,
        },
        revision,
        order: revision,
        withdrawn: false,
        card: CardSpec::new(CardKind::Decide, need),
        clarification: None, snoozed_until: None, resurfaced_at_revision: None, system_card: Some(system), shortened: false,
    }
}

/// The card a pause of the gate takes in the lifecycle of a node of the Agent SDK, and who it
/// waits for. An API error of such a node is its lifecycle's own hold, never the gate's.
pub fn node_pause_card(task: &TaskId, pause: &Pause) -> Option<(InteractionId, alondra_domain::Owner, SystemCard)> {
    use alondra_domain::{Capacity, Owner};
    let (kind, owner, pause_kind) = match pause.reason {
        PauseReason::ByUser => ("user", Owner::User, NodePauseKind::User),
        PauseReason::Declared { .. } | PauseReason::Memory => ("machine", Owner::Capacity(Capacity::Machine), NodePauseKind::Machine),
        PauseReason::Usage => ("usage", Owner::Capacity(Capacity::Usage), NodePauseKind::Usage),
        PauseReason::Disk => ("disk", Owner::Capacity(Capacity::Disk), NodePauseKind::Disk),
        PauseReason::ApiError(_) => return None,
    };
    let system = SystemCard::NodePause { pause: pause_kind, since: pause.since };
    Some((InteractionId(format!("{NODE_PAUSE_PREFIX}{kind}-{}-{task}", pause.since)), owner, system))
}

/// Added to what a node is told when its host ended during a pause whose text says nothing of what
/// was cut.
const HOST_ENDED_IN_PAUSE: &str = "\n\nYour host ended during the pause: whatever you ran in the background ended with it and will not report back. Run again what you still need and wait for its result.";

/// What a node of the Agent SDK that rested through the gate's pause is told once it ends.
fn go_on_after(kind: NodePauseKind, host_ended: bool) -> String {
    let cut = host_ended && matches!(kind, NodePauseKind::Disk | NodePauseKind::Usage);
    go_on_text(kind).to_owned() + if cut { HOST_ENDED_IN_PAUSE } else { "" }
}

fn go_on_text(kind: NodePauseKind) -> &'static str {
    match kind {
        NodePauseKind::Disk => super::DISK_ROOM_AGAIN,
        NodePauseKind::Machine => "Alondra paused you while the Mac lacked room. The memory and the disks Alondra watches for your task have room again: carry on with your task and run again what was cut. If a write still fails because a disk is full, call wait_for_machine with resource disk and the path that could not be written.",
        NodePauseKind::Usage => "Your usage limit has reset. Carry on with what you were doing.",
        NodePauseKind::User => "You were resumed. Carry on with your task and run again what was cut.",
    }
}

/// The pause a card of `node_pause_card` stands for.
pub fn pause_of_card(card: &Interaction) -> Option<Pause> {
    let Some(SystemCard::NodePause { pause, since }) = &card.system_card else { return None };
    let reason = match pause {
        NodePauseKind::User => PauseReason::ByUser,
        NodePauseKind::Machine => PauseReason::Declared { reason: String::new() },
        NodePauseKind::Usage => PauseReason::Usage,
        NodePauseKind::Disk => PauseReason::Disk,
    };
    Some(Pause { reason, since: *since, cut: None, turn_since: None, cleanup: PauseCleanup::Done, released: false })
}

/// Whether `card` is the card of a pause of the gate.
pub fn is_node_pause(card: &Interaction) -> bool {
    matches!(card.system_card, Some(SystemCard::NodePause { .. }))
}

/// The longest last words a node's card carries.
pub const LAST_WORDS_MAX: usize = 20_000;

/// A node runs through the Agent SDK until its session ends: what it does is its task's lifecycle
/// (`DomainState::live_state`), and no event moves its phase but the end of its session. A phase an
/// older release stored for a node of `claude --bg` reads as `Closed`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum NodePhase {
    ThroughSdk,
    #[serde(other)]
    Closed,
}

impl NodePhase {
    pub fn live(&self) -> bool {
        !matches!(self, Self::Closed)
    }
    pub fn key(&self) -> &'static str {
        match self {
            Self::Closed => "closed",
            Self::ThroughSdk => "through_sdk",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pause {
    pub reason: PauseReason,
    pub since: Millis,
    /// The command its turn was running when it was stopped.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cut: Option<String>,
    /// When its interrupted turn started.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn_since: Option<Millis>,
    #[serde(default)]
    pub cleanup: PauseCleanup,
    /// The user released it ("I've fixed it"): it no longer waits out the grace of a declared wait.
    #[serde(default)]
    pub released: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PauseReason {
    Memory,
    /// The node said it waits for the machine.
    Declared { reason: String },
    Usage,
    ByUser,
    /// A Claude API error ended its turn: Alondra sends it back to its task at the retry's time.
    ApiError(ApiRetry),
    /// The disk fell under its floor while it built: its next turn waits for room.
    Disk,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PauseCleanup {
    #[default]
    Pending,
    Terminated,
    Done,
}

/// What the gate and the end of a session do to a node: a pause becomes a pause of its task's
/// lifecycle, a resume ends it, and the end of its session closes it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum NodeEvent {
    /// The user or Alondra closed the session for good.
    SessionClosed,
    Paused { pause: Pause },
    PauseCleanup { cleanup: PauseCleanup },
    PauseReleased,
    Resumed,
}

impl NodeEvent {
    pub fn key(&self) -> &'static str {
        match self {
            Self::SessionClosed => "session_closed",
            Self::Paused { .. } => "paused",
            Self::PauseCleanup { .. } => "pause_cleanup",
            Self::PauseReleased => "pause_released",
            Self::Resumed => "resumed",
        }
    }
}

/// The rank of a task of a node that is ended or archived: the last of them stands for the node
/// only when it has no other.
const ENDED: u8 = 2;

/// The parts of every node's `TaskFacts` that need a scan, by node and by task.
pub(crate) struct FactIndex<'a> {
    held: BTreeSet<&'a AgentId>,
    asked: BTreeSet<&'a AgentId>,
    carded: BTreeSet<&'a TaskId>,
    /// The open questions or requests by which the node of each task asked the user to answer
    /// before it goes on.
    blocked_on_user: BTreeMap<&'a TaskId, Vec<&'a InteractionId>>,
    /// The tasks with an open question or request in front of the user.
    asked_user: BTreeSet<&'a TaskId>,
    /// The task `node_task` picks, with its rank: open, closing, or any (the last one).
    tasks: BTreeMap<&'a AgentId, (u8, &'a Task)>,
    pub(super) nodes: super::slot::OpenNodeTasks<'a>,
}

/// What the domain knows of a node's task.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TaskFacts {
    /// It has an open task that still needs it.
    pub open: bool,
    /// Its task is over or cleaning up.
    pub closing: bool,
    /// A call of its turn is held on a card of the user.
    pub held: bool,
    /// A question or request of its task waits for the user.
    pub card: bool,
    /// Its final result is in front of the user or settled for review.
    pub delivered: bool,
    /// Its task waits for another task to be done.
    pub awaits: bool,
}

fn refuse<T>(code: &str, message: &str) -> Result<T> {
    Err(DomainError::new(code, message))
}

/// What an open task's node does for it: what every reader says of the task beside its lifecycle
/// state, so none says it works while its node is paused or waits. A task whose node runs through
/// the Agent SDK reads its lifecycle's `LiveState`; one whose node's session is closed reads that.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TaskActivity {
    Live(alondra_domain::LiveState),
    /// Its node's session is closed while the task is still open.
    NodeClosed,
}

impl TaskActivity {
    pub fn key(&self) -> &'static str {
        use alondra_domain::{Capacity, LiveState, Step, Worker};
        match self {
            Self::Live(LiveState::Working(Worker::Turn)) => "working",
            Self::Live(LiveState::Working(Worker::OwnWork)) => "own_work",
            Self::Live(LiveState::Working(Worker::AfterMerge)) => "after_merge",
            Self::Live(LiveState::Working(Worker::Alondra(Step::Starting))) => "starting",
            Self::Live(LiveState::Working(Worker::Alondra(Step::Delivering))) => "delivering",
            Self::Live(LiveState::Working(Worker::Alondra(Step::Waking))) => "waking",
            Self::Live(LiveState::Working(Worker::Alondra(Step::Answering))) => "answering",
            Self::Live(LiveState::Working(Worker::Alondra(Step::Merging))) => "merging",
            Self::Live(LiveState::Working(Worker::Alondra(Step::Finishing))) => "finishing",
            Self::Live(LiveState::WaitingUser(_)) => "waiting_user",
            Self::Live(LiveState::WaitingCapacity(Capacity::Gate | Capacity::Machine)) => "waiting_machine",
            Self::Live(LiveState::WaitingCapacity(Capacity::Disk)) => "waiting_disk",
            Self::Live(LiveState::WaitingCapacity(Capacity::Usage)) => "waiting_usage",
            Self::Live(LiveState::WaitingCapacity(Capacity::ClaudeApi)) => "waiting_claude_api",
            Self::Live(LiveState::WaitingCapacity(Capacity::Github)) => "waiting_github",
            Self::Live(LiveState::WaitingTask(_)) => "waiting_dependency",
            Self::Live(LiveState::RunningCommands) => "running_commands",
            Self::Live(LiveState::Paused) => "paused",
            Self::NodeClosed => "node_closed",
        }
    }
}

impl DomainState {
    /// What the node of an open task does for it; `None` for a task that ended, is closing, or has
    /// no node.
    pub fn task_activity(&self, task: &Task) -> Option<TaskActivity> {
        if task.state.terminal() || task.state == TaskState::Closing || task.archived {
            return None;
        }
        let agent = task.agent_id.as_ref()?;
        if super::read_index::admitted_through_sdk(self, &task.id, agent) || self.node_phase(agent) == Some(&NodePhase::ThroughSdk) {
            return self.live_state(&task.id).map(TaskActivity::Live);
        }
        Some(TaskActivity::NodeClosed)
    }

    /// The task a node works on: its open one, else the last it had.
    pub fn node_task(&self, agent: &AgentId) -> Option<&Task> {
        let mine: Vec<&Task> = self.tasks.values().inspect(|_| super::measure::task_read())
            .filter(|t| t.agent_id.as_ref() == Some(agent)).collect();
        current_of(&mine)
    }

    /// What `sdk_live` says of `agent`, whose task `node_task` already found.
    pub fn sdk_live_of(&self, agent: &AgentId, task: Option<&Task>) -> Option<alondra_domain::LiveState> {
        if self.node_phase(agent) != Some(&NodePhase::ThroughSdk) && !self.through_sdk(agent) {
            return None;
        }
        task.filter(|t| !t.over()).and_then(|t| self.live_state(&t.id))
    }

    pub fn task_facts(&self, agent: &AgentId) -> TaskFacts {
        self.facts_in(&self.fact_index(), agent)
    }

    fn facts_in(&self, index: &FactIndex<'_>, agent: &AgentId) -> TaskFacts {
        let held = index.held.contains(agent);
        let asked = index.asked.contains(agent);
        let Some(t) = index.tasks.get(agent).map(|(_, task)| *task) else {
            return TaskFacts { held, card: asked, ..TaskFacts::default() };
        };
        let closing = t.state.terminal() || t.state == TaskState::Closing || t.wrap_up.asked_at.is_some();
        let delivered = t.final_presentation.as_ref().and_then(|p| self.interactions.get(p))
            .is_some_and(|p| self.open(p) && self.handed_back(p).is_none())
            || matches!(t.state, TaskState::ForYourReview | TaskState::AwaitingBlocker);
        TaskFacts { open: !t.state.terminal() && !t.archived, closing, held, card: asked || index.carded.contains(&t.id), delivered,
            awaits: t.state == TaskState::WaitingDependency }
    }

    /// What `task_facts` reads, in one pass over tasks and cards: every command settles every
    /// node, so a pass per node made each command cost nodes × cards.
    pub(crate) fn fact_index(&self) -> FactIndex<'_> {
        self.fact_index_among(self.tasks.values())
    }

    /// `fact_index` for the nodes of `tasks`, which are every unsettled one: the task of a node is
    /// among them unless none of them is open, and only then is every task read.
    pub(crate) fn fact_index_of<'a>(&'a self, tasks: &[&'a Task]) -> FactIndex<'a> {
        let index = self.fact_index_among(tasks.iter().copied());
        if index.tasks.values().any(|(rank, _)| *rank == ENDED) { self.fact_index() } else { index }
    }

    fn fact_index_among<'a>(&'a self, tasks: impl Iterator<Item = &'a Task>) -> FactIndex<'a> {
        let held = self.holds.keys().filter_map(|id| self.interactions.get(id))
            .filter(|i| !i.withdrawn && matches!(i.payload, InteractionPayload::Question { answer: None, .. }))
            .filter_map(|i| match &i.author { Author::Agent { agent_id } => Some(agent_id), _ => None })
            .collect();
        let (mut asked, mut carded, mut blocked_on_user, mut asked_user) = (BTreeSet::new(), BTreeSet::new(), BTreeMap::<&TaskId, Vec<&InteractionId>>::new(), BTreeSet::new());
        for i in self.interactions.values().filter(|i| (i.recipient == Recipient::User || Self::asks_the_orchestrator(i))
            && matches!(i.payload, InteractionPayload::Question { .. } | InteractionPayload::ActionRequest { .. })
            && self.open(i) && !self.out_of_sight(i))
        {
            if let Author::Agent { agent_id } = &i.author {
                asked.insert(agent_id);
            }
            if let Scope::Task { task_id } = &i.scope {
                carded.insert(task_id);
                if i.recipient == Recipient::User {
                    asked_user.insert(task_id);
                }
                if i.recipient == Recipient::User && matches!(i.author, Author::Agent { .. }) {
                    if i.blocking && !Self::answered_question(i) {
                        blocked_on_user.entry(task_id).or_default().push(&i.id);
                    }
                }
            }
        }
        let mut of_node: BTreeMap<&AgentId, (u8, &Task)> = BTreeMap::new();
        let mut nodes = super::slot::OpenNodeTasks::default();
        for t in tasks {
            super::measure::task_read();
            nodes.add(t);
            let Some(agent) = &t.agent_id else { continue };
            let rank = match (!t.state.terminal() && !t.archived, t.state == TaskState::Closing) {
                (true, false) => 0,
                (true, true) => 1,
                (false, _) => ENDED,
            };
            if of_node.get(agent).is_none_or(|(kept, _)| rank < *kept || (rank, *kept) == (ENDED, ENDED)) {
                of_node.insert(agent, (rank, t));
            }
        }
        FactIndex { held, asked, carded, blocked_on_user, asked_user, tasks: of_node, nodes }
    }

    /// Whether `event` would move the node, and where: what an adapter checks before it records one.
    pub fn node_next(&self, agent: &AgentId, event: &NodeEvent) -> Result<Option<NodePhase>> {
        let a = self.agents.get(agent).ok_or_else(|| DomainError::new("not_found", "Agent missing"))?;
        if a.phase == NodePhase::ThroughSdk || self.through_sdk(agent) {
            let held = self.node_pause(agent);
            let takes_the_place_of_alondras = |pause: &Pause| pause.reason == PauseReason::ByUser
                && held.as_ref().is_some_and(|held| held.reason != PauseReason::ByUser);
            return Ok(match event {
                NodeEvent::Paused { pause } if held.is_none() || takes_the_place_of_alondras(pause) => Some(NodePhase::ThroughSdk),
                NodeEvent::Resumed if held.is_some() => Some(NodePhase::ThroughSdk),
                NodeEvent::SessionClosed if a.phase != NodePhase::Closed => Some(NodePhase::Closed),
                _ => None,
            });
        }
        match event {
            NodeEvent::SessionClosed => Ok(None),
            _ => refuse("node_closed", "The node's session is closed"),
        }
    }

    /// A delivery the user replied to comes back to them, the same one, once its node is done
    /// with the reply: it ended its turn without presenting again, or it cannot act on it.
    pub fn return_replied_delivery(&mut self, agent: &AgentId) {
        let delivery = self.tasks.values()
            .filter(|t| !t.state.terminal() && t.agent_id.as_ref() == Some(agent))
            .filter_map(|t| t.final_presentation.as_ref().and_then(|p| self.interactions.get(p)))
            .find(|p| self.open_reply(p))
            .map(|p| p.id.clone());
        if let Some(delivery) = delivery {
            self.decided(&delivery);
        }
    }

    /// A command `task` handed Alondra waits to start, and nothing of the task holds a slot it could
    /// start with: no command of it runs and its node is in no turn. It waits for a slot of the gate
    /// as a turn does.
    pub fn commands_wait_for_slot(&self, task: &Task) -> bool {
        task.command_runs.iter().any(|run| run.commands.iter().any(super::command_runs::RunCommand::waits_to_start))
            && !runs_commands(task)
            && !self.lifecycle_of(&task.id).is_ok_and(|lifecycle| lifecycle.holds_slot())
    }

    /// What `task` asks of the gate now. A task the user holds, or that a card of theirs waits on,
    /// asks nothing; an input or an answer that starts a turn waits for the gate's word, and so does
    /// a turn whose host is gone. The turns of a node that closes ask nothing, and its commands do.
    pub fn slot_demand(&self, task: &Task) -> super::slot::Demand {
        self.slot_demand_in(&self.fact_index(), task)
    }

    pub(crate) fn slot_demand_in(&self, index: &FactIndex<'_>, task: &Task) -> super::slot::Demand {
        use super::slot::Demand;
        use alondra_domain::{Capacity, LiveState, Step, Worker};
        let commands_wait = self.commands_wait_for_slot(task);
        if task.closing() && !commands_wait {
            return Demand::Nothing;
        }
        if self.cannot_start(&task.id) {
            return Demand::Nothing;
        }
        let Ok(lifecycle) = self.lifecycle_of(&task.id) else { return Demand::Nothing };
        let held_by_user = task.paused_in_queue.is_some() || self.paused_by_the_user(&lifecycle)
            || index.nodes.pause(self, task).is_some_and(|pause| !pause.released);
        if held_by_user {
            return Demand::Paused;
        }
        if !self.gate_governs_in(index, task) {
            return Demand::Nothing;
        }
        if self.closes_in(index, task) {
            return if commands_wait { Demand::Turn } else { Demand::Nothing };
        }
        if lifecycle.answer_goes_on() {
            return Demand::Turn;
        }
        let held_by_its_turn = lifecycle.cards();
        if index.blocked_on_user.get(&task.id).is_some_and(|cards| cards.iter().any(|card| held_by_its_turn.iter().all(|(held, _)| held != card))) {
            return Demand::Nothing;
        }
        if commands_wait || lifecycle.waits_for_slot() {
            return Demand::Turn;
        }
        if index.asked_user.contains(&task.id) || task.agent_id.as_ref().is_some_and(|agent| index.held.contains(agent)) {
            return Demand::Nothing;
        }
        match lifecycle.live() {
            Some(LiveState::WaitingCapacity(Capacity::Gate)) => Demand::Turn,
            Some(LiveState::Working(Worker::Turn | Worker::OwnWork | Worker::AfterMerge | Worker::Alondra(Step::Starting | Step::Delivering | Step::Waking)))
                if lifecycle.host_released() || task.slot.host_is_gone() => Demand::Turn,
            _ => Demand::Nothing,
        }
    }

    #[doc(hidden)]
    pub fn slots(&self) -> Vec<AgentId> {
        super::ReadIndex::build(self).slots().iter().cloned().collect()
    }


    /// What `task`'s node goes on with passes the gate first. A node that closes does not: cleaning
    /// up frees what the others wait for. Nor one a pause holds, which comes back through the gate,
    /// nor one held on the card that says its host was lost: only the user's answer takes it over.
    pub fn turn_passes_gate(&self, task: &TaskId) -> bool {
        self.tasks.get(task).is_some_and(|t| self.passes_gate_in(&self.fact_index(), t))
    }

    /// The gate keeps back what `task`'s node would go on with: its turn passes the gate and asks it
    /// for none, as while a question of the task waits for the user. Its host may still hold what it
    /// was given before the question.
    pub fn turn_kept_back(&self, task: &TaskId) -> bool {
        !self.waits_for_turn(task) && self.lifecycle_of(task).is_ok_and(|lifecycle| lifecycle.waits_for_slot()) && self.turn_passes_gate(task)
    }

    /// What `task`'s node goes on with waits for no word of the gate, as the work of a merged task:
    /// no slot given to it will have a host take its session, so whoever tells it must.
    pub fn goes_on_without_the_gate(&self, task: &TaskId) -> bool {
        !self.waits_for_turn(task) && !self.turn_passes_gate(task)
            && self.lifecycle_of(task).is_ok_and(|lifecycle| lifecycle.waits_for_slot() && !lifecycle.held_by_pause())
    }

    /// `task` waits for the user on the card that says Alondra could not resume its session.
    pub fn held_on_lost_host(&self, task: &TaskId) -> bool {
        self.lifecycle_of(task).is_ok_and(|lifecycle| lifecycle.cards().into_iter().any(|(card, reason)|
            reason == alondra_domain::WaitReason::Pause
                && lifecycle.card_owner(card) == Some(alondra_domain::Owner::User)
                && self.interactions.get(card).is_some_and(retakes)))
    }

    fn passes_gate_in(&self, index: &FactIndex<'_>, t: &Task) -> bool {
        self.gate_governs_in(index, t) && !self.closes_in(index, t)
    }

    fn closes_in(&self, index: &FactIndex<'_>, t: &Task) -> bool {
        t.agent_id.as_ref().is_some_and(|agent| self.facts_in(index, agent).closing)
    }

    fn gate_governs_in(&self, index: &FactIndex<'_>, t: &Task) -> bool {
        if t.over() || self.held_on_lost_host(&t.id) {
            return false;
        }
        let Some(agent) = t.agent_id.as_ref().filter(|agent| Some(*agent) != self.orchestrator_session.as_ref()) else { return false };
        let current = index.tasks.get(agent).map(|(_, task)| *task);
        current.is_some_and(|current| super::read_index::admitted_through_sdk(self, &current.id, agent))
            && self.node_pause_of(agent, current).is_none_or(|pause| pause.released)
    }

    /// Every task with a turn that waits for the gate's word: those in the queue for a slot, and
    /// those that go on in the slot they own.
    pub fn tasks_waiting_for_turn(&self) -> Vec<&Task> {
        self.tasks.values().filter(|t| t.slot.waits()).collect()
    }

    /// A turn of `task` waits for the gate's word.
    pub fn waits_for_turn(&self, task: &TaskId) -> bool {
        self.tasks.get(task).is_some_and(|t| t.slot.waits())
    }

    /// A node waits on the user: a card of its task is in front of them. Its task's lifecycle holds
    /// that card (a plan, a permission, a question inside its turn), or it asked one through
    /// Alondra; its delivery and a pause are no such wait.
    pub fn node_waits_on_user(&self, agent: &AgentId) -> bool {
        self.node_waits_on_user_in(&self.fact_index(), agent)
    }

    /// Every node that waits on the user, found with one look at the tasks and cards for all of
    /// them: asking `node_waits_on_user` of each node made the gate cost nodes × cards.
    pub fn agents_waiting_on_user(&self) -> BTreeSet<&AgentId> {
        let index = self.fact_index();
        self.agents.values().map(|agent| &agent.id).filter(|agent| self.node_waits_on_user_in(&index, agent)).collect()
    }

    fn node_waits_on_user_in(&self, index: &FactIndex<'_>, agent: &AgentId) -> bool {
        use alondra_domain::LiveState;
        if self.node_phase(agent) != Some(&NodePhase::ThroughSdk) {
            return false;
        }
        let facts = self.facts_in(index, agent);
        let task = index.tasks.get(agent).map(|(_, task)| *task);
        let delivery = task.and_then(|t| t.final_presentation.clone());
        facts.card || facts.held || matches!(self.sdk_live_of(agent, task), Some(LiveState::WaitingUser(cards))
            if cards.iter().any(|card| !self.node_pause_card(card) && Some(card) != delivery.as_ref()))
    }

    pub fn node_phase(&self, agent: &AgentId) -> Option<&NodePhase> {
        self.agents.get(agent).map(|a| &a.phase)
    }

    /// A node of the Agent SDK: its task's latest admission gave it an execution of its own.
    pub fn through_sdk(&self, agent: &AgentId) -> bool {
        self.node_task(agent).is_some_and(|t| super::read_index::admitted_through_sdk(self, &t.id, agent))
    }

    /// What the open task of a node does, from its lifecycle alone; `None` for a closed node that
    /// never ran through the Agent SDK, or one whose task is over.
    pub fn sdk_live(&self, agent: &AgentId) -> Option<alondra_domain::LiveState> {
        self.sdk_live_of(agent, self.node_task(agent))
    }

    /// Whether the session of a node of the Agent SDK runs: its task's execution has a host that
    /// was not released. A task back in the gate's queue, or whose host was lost, has none.
    pub fn sdk_session_runs(&self, agent: &AgentId) -> bool {
        self.node_task(agent).filter(|t| !t.over())
            .and_then(|t| self.lifecycle_of(&t.id).ok())
            .and_then(|lifecycle| lifecycle.resource())
            .is_some_and(|resource| resource != alondra_domain::ResourceEvidence::Released)
    }

    /// The pause the gate holds a node in, as its open task's lifecycle keeps it.
    pub fn node_pause(&self, agent: &AgentId) -> Option<Pause> {
        self.node_pause_of(agent, self.node_task(agent))
    }

    pub fn node_pause_of(&self, agent: &AgentId, current: Option<&Task>) -> Option<Pause> {
        if self.node_phase(agent) != Some(&NodePhase::ThroughSdk) {
            return None;
        }
        current.filter(|t| !t.over())
            .and_then(|t| self.held_pause(&t.id)).and_then(|card| pause_of_card(self.interactions.get(&card)?))
    }

    /// The card of the gate's pause the lifecycle of `task` holds.
    pub fn held_pause(&self, task: &TaskId) -> Option<InteractionId> {
        let lifecycle = self.lifecycle_of(task).ok()?;
        lifecycle.cards().into_iter()
            .find(|(card, reason)| *reason == alondra_domain::WaitReason::Pause && self.node_pause_card(card))
            .map(|(card, _)| card.clone())
    }

    /// The paused nodes, by agent.
    pub fn paused_nodes(&self) -> BTreeMap<AgentId, Pause> {
        let mut paused = BTreeMap::new();
        for t in self.tasks.values().filter(|t| !t.over()) {
            let Some(agent) = t.agent_id.as_ref().filter(|agent| self.node_phase(agent) == Some(&NodePhase::ThroughSdk)) else { continue };
            if let Some(pause) = self.held_pause(&t.id).and_then(|card| pause_of_card(self.interactions.get(&card)?)) {
                paused.insert(agent.clone(), pause);
            }
        }
        paused
    }




    /// How the gate's pause `card` of `task` ends: with nothing new when what the task goes on with
    /// already waits for its node, or, when its node rested through the pause with nothing left to
    /// do (its turn ended, or its host did), told to carry on in the same session. A delivery takes
    /// the end of a pause with nothing to go on with, so one its node still owes work on, sent back
    /// or left for after the merge, is told too.
    pub fn end_of_pause(&self, task: &TaskId, card: &InteractionId, lifecycles: &mut Lifecycles) -> Result<super::LifecycleRecord> {
        let lifecycle = self.lifecycle(lifecycles, task)?;
        let kind = match self.interactions.get(card).and_then(|card| card.system_card.as_ref()) {
            Some(SystemCard::NodePause { pause, .. }) => *pause,
            _ => NodePauseKind::User,
        };
        // The disk held its next turn and nothing else will wake it: it is told there is room.
        let held_by_disk_alone = kind == NodePauseKind::Disk && lifecycle.phase() == alondra_domain::TaskPhase::InProgress
            && lifecycle.activity() == alondra_domain::ActivityView::Resting && lifecycle.pending_inputs().is_empty()
            && matches!(lifecycle.awaits(), None | Some(alondra_domain::Await::Machine));
        if !held_by_disk_alone && lifecycle.advanced(lifecycle.revision(), alondra_domain::Event::EndPause { card: card.clone() }).is_ok_and(|ended| !self.stranded(task, &ended) && !self.rests_owing(task, &ended)) {
            return Ok(super::LifecycleRecord::PauseEnded { card: card.clone() });
        }
        Ok(super::LifecycleRecord::Resumed { card: card.clone(), input: self.next_input(task), text: Some(go_on_after(kind, self.host_ended_since_pause(task))) })
    }

    /// The task ends while a pause of Alondra's own that nobody answers holds it (the gate's, the
    /// wait for a usage limit, or the orchestrator's case of a task that cannot start): nothing is
    /// left to resume.
    pub fn end_unseen_pauses(&mut self, task: &TaskId, lifecycles: &mut Lifecycles) -> Result<()> {
        let unseen: Vec<InteractionId> = self.lifecycle(lifecycles, task)?.cards().into_iter()
            .filter(|(card, reason)| *reason == alondra_domain::WaitReason::Pause && self.interactions.get(*card).is_some_and(|card| self.out_of_sight(card)))
            .map(|(card, _)| card.clone())
            .chain(self.cannot_start_case(task))
            .collect();
        for card in unseen {
            self.decide(lifecycles, task, super::LifecycleRecord::PauseEnded { card: card.clone() })?;
            self.retire(&card);
        }
        Ok(())
    }


    /// A card nobody sees: the gate's pause of a node of the Agent SDK, and the wait for a usage
    /// limit, which resumes by itself when it resets and leaves the user nothing to do.
    pub fn out_of_sight(&self, card: &Interaction) -> bool {
        card.author == Author::System && (is_node_pause(card) || matches!(card.system_card, Some(SystemCard::ClaudeUsage { .. })))
    }

    /// The node of `task` was asked to clean up and never confirmed, and a pause of Alondra's own
    /// (the gate's or the usage limit's) keeps the request from it: nothing will reach it before
    /// that pause ends, so Alondra closes it as it closes one that rested after the request.
    pub fn cleanup_held_by_alondra(&self, task: &Task) -> bool {
        self.in_cleanup(task) && task.wrap_up.cleaned_at.is_none()
            && self.lifecycle_of(&task.id).is_ok_and(|lifecycle| lifecycle.cards().into_iter()
                .any(|(card, reason)| reason == alondra_domain::WaitReason::Pause && self.interactions.get(card).is_some_and(|card| self.out_of_sight(card))))
    }

    /// Whether the card named `card` is the card of a pause of the gate.
    pub fn node_pause_card(&self, card: &InteractionId) -> bool {
        self.interactions.get(card).is_some_and(is_node_pause)
    }
}

/// The task a node works on among `mine`, its tasks in id order: its open one, else the last.
pub(super) fn current_of<'a>(mine: &[&'a Task]) -> Option<&'a Task> {
    mine.iter().find(|t| !t.state.terminal() && !t.archived && t.state != TaskState::Closing)
        .or_else(|| mine.iter().find(|t| !t.state.terminal() && !t.archived))
        .or_else(|| mine.last())
        .copied()
}

/// Every node's tasks in id order, found in one pass over the tasks: what a screen that lists
/// every node reads instead of looking through all the tasks once per node.
pub struct NodeTasks<'a>(BTreeMap<&'a AgentId, Vec<&'a Task>>);

impl<'a> NodeTasks<'a> {
    pub fn new(state: &'a DomainState) -> Self {
        let mut tasks: BTreeMap<&AgentId, Vec<&Task>> = BTreeMap::new();
        for task in state.tasks.values() {
            super::measure::task_read();
            if let Some(agent) = &task.agent_id {
                tasks.entry(agent).or_default().push(task);
            }
        }
        Self(tasks)
    }

    pub fn of(&self, agent: &AgentId) -> &[&'a Task] {
        self.0.get(agent).map_or(&[], Vec::as_slice)
    }

    /// What `DomainState::node_task` answers for `agent`.
    pub fn current(&self, agent: &AgentId) -> Option<&'a Task> {
        current_of(self.of(agent))
    }
}

/// A command `task` handed Alondra runs: Alondra started it and it has not ended.
pub fn runs_commands(task: &Task) -> bool {
    task.command_runs.iter().any(|run| run.commands.iter().any(super::command_runs::RunCommand::started_and_running))
}
