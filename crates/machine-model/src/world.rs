// implements: task-flow
//! The world around Alondra: each task's host, the provider session in it and the work that session
//! left running, the facts the host still owes the daemon, and the Mac's slots, memory and disk, the
//! usage limit, the orchestrator and the clock. It only assumes what the providers document: a
//! session that runs ends with its result or its process dies where Alondra sees it, and a fact the
//! daemon did not take is sent again.
use alondra_domain_model::slot::HostIncarnation;
use alondra_domain_model::{PrId, RuntimeObservation, TaskId};
use alondra_foundation::Millis;
use proptest::prelude::*;
use std::collections::{BTreeMap, VecDeque};

pub(super) const TASKS: [&str; 3] = ["t-a", "t-b", "t-c"];
pub(super) const PASS: Millis = 15_000;
pub(super) const MINUTE: Millis = 60_000;
/// How long a turn of the provider runs on its own before it ends, once nobody acts.
pub(super) const TURN_LASTS: Millis = MINUTE;
/// How long work a session left running lasts on its own.
pub(super) const WORK_LASTS: Millis = 2 * MINUTE;

/// What a turn of the node does before it ends, in the order the session's script gives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Turn {
    Deliver,
    AskUser,
    AskPermission,
    AskOrchestrator,
    Background,
    /// The node opens a pull request and ends its turn.
    OpenPr,
    /// The node delivers its pull request if it has one, its result otherwise.
    DeliverPr,
    /// The node delivers a pull request, opening it if it has none, with a point of its approved
    /// plan left for the work it declares for after the merge.
    DeliverLeavingWork,
    /// The node proves every point of its plan and ends the work it declared for after the merge.
    FinishWork,
    Empty,
    /// Claude Code ends the turn as failed.
    Failed,
    /// The node hands Alondra a command to run with run_command and ends its turn.
    RunCommands,
    /// The node does what its role does next: whoever plans sends its specs with its plan, whoever
    /// implements opens the pull request and hands it over, and the validator sends the work back.
    NextStep,
    /// The same, and it asks the user something it waits for: its command runs with a card open.
    RunCommandsAndAsk,
    /// The node declares it waits for the next task and ends its turn.
    WaitForTasks,
}

#[derive(Clone, Copy, Debug)]
pub(super) enum UserAct {
    Answer,
    /// The user answers again, with another option, the last card of the task they answered: a
    /// second tap, or an answer that arrives late from another device.
    AnswerAgain,
    Tell,
    Pause,
    Resume,
    Cancel,
    Move,
    Accept,
    Return,
    /// The user puts the task first in the queue.
    Prioritize,
}

#[derive(Clone, Debug)]
pub(super) enum Action {
    User(UserAct, usize),
    /// The running turn of the task does what its script says next, and ends.
    TurnEnds(usize),
    /// Work the session left running ends; `notifies`: the session opens a turn to take it up.
    WorkEnds { task: usize, notifies: bool },
    /// The oldest command Alondra runs for the task ends.
    CommandEnds(usize),
    /// The checks of the task's open pull request finish, with a failure or without one.
    ChecksEnd { task: usize, failed: bool },
    /// The checks of the task's open pull request run again.
    ChecksRun(usize),
    /// Whether writing approved specs in a task's folder fails.
    SpecsFail(bool),
    /// The session leaves the next input it is offered untaken.
    IgnoresNextInput(usize),
    HostDies(usize),
    /// The host of a node with nothing to do is closed, as `idle_release` does.
    Rests(usize),
    /// The host is stopped on purpose: no new one takes its place on its own.
    StopsHost(usize),
    /// The task's node says its cleanup is done (`cleanup_done`), whatever its session is doing.
    ConfirmsCleanup(usize),
    /// What the host observed reaches the daemon only a minute later.
    FactsLate(usize),
    /// The host sends what it last sent again.
    FactsAgain(usize),
    Restart,
    /// Something starts to hold the task's execution: its worktree moves, its session or account
    /// changes, or a card waits for the user.
    HoldsExecution(usize),
    /// That ends, done or given up.
    ReleasesExecution(usize),
    Slots(usize),
    MemoryTight(bool),
    DiskFull(bool),
    /// The usage limit holds new work and the orchestrator for this long, or ends.
    Usage(Option<Millis>),
    OrchestratorAnswers(bool),
    Clock(Millis),
}

#[derive(Clone, Debug)]
pub(super) enum Fact {
    Runtime(RuntimeObservation),
    TurnEnded(String),
    TurnFailed(String),
    /// The provider says it is idle.
    Idle,
}

#[derive(Clone, Debug)]
pub(super) struct Running {
    pub id: String,
    pub since: Millis,
    /// The permission request the turn waits on for its decision.
    pub decision: Option<u64>,
}

#[derive(Clone, Debug)]
pub(super) struct Work {
    pub id: String,
    pub since: Millis,
    pub notifies: bool,
}

#[derive(Clone, Debug)]
pub(super) struct Host {
    pub generation: u64,
    /// Which start of an owner runs it: with the generation, the incarnation its task's slot records.
    pub owner: u64,
    pub alive: bool,
    pub turn: Option<Running>,
    pub work: Vec<Work>,
    pub offered: Option<String>,
    /// The inputs the session read inside a turn.
    pub read: std::collections::BTreeSet<String>,
    pub ignores: bool,
    /// What the host observed and the daemon has not taken, each with its place in the order.
    pub outbox: VecDeque<(u64, Fact)>,
    pub sent: Vec<(u64, Fact)>,
    pub late_until: Millis,
}

impl Host {
    pub fn new(generation: u64, owner: u64) -> Self {
        Self { generation, owner, alive: true, turn: None, work: Vec::new(), offered: None, read: Default::default(), ignores: false, outbox: VecDeque::new(), sent: Vec::new(), late_until: 0 }
    }

    pub fn incarnation(&self) -> HostIncarnation {
        HostIncarnation { generation: self.generation, owner: self.owner }
    }

    /// Notes `fact` for the daemon after everything the host observed before it.
    pub fn emit(&mut self, fact: Fact) {
        static CURSOR: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        self.outbox.push_back((CURSOR.fetch_add(1, std::sync::atomic::Ordering::Relaxed), fact));
    }

    /// The provider still runs something for the task: a turn or work of its own.
    pub fn runs(&self) -> bool {
        self.alive && (self.turn.is_some() || !self.work.is_empty())
    }
}

pub(super) struct World {
    pub hosts: BTreeMap<TaskId, Host>,
    /// Hosts the closer took from their owner and is stopping: no owner holds them while they end.
    pub closing: BTreeMap<TaskId, Host>,
    /// Hosts of executions that ended, whose facts may still arrive late.
    pub retired: Vec<(TaskId, Host)>,
    pub slots: usize,
    pub memory_tight: bool,
    pub disk_full: bool,
    pub usage_until: Option<Millis>,
    pub orchestrator_answers: bool,
    pub now: Millis,
    pub script: Vec<Turn>,
    pub turns_ended: BTreeMap<TaskId, usize>,
    /// The calls of run_command whose command Alondra runs, by task, oldest first.
    pub commands: BTreeMap<TaskId, VecDeque<String>>,
    /// How the checks of each pull request finished, with a failure or not; one not here runs its checks.
    pub checks: BTreeMap<PrId, bool>,
    pub specs_fail: bool,
    seq: u64,
}

impl World {
    pub fn new(script: Vec<Turn>, slots: usize) -> Self {
        Self {
            hosts: BTreeMap::new(), closing: BTreeMap::new(), retired: Vec::new(), slots, memory_tight: false, disk_full: false, usage_until: None,
            orchestrator_answers: true, now: 1_800_000_000_000, script, turns_ended: BTreeMap::new(), commands: BTreeMap::new(), checks: BTreeMap::new(), specs_fail: false, seq: 0,
        }
    }

    pub fn id(&mut self, kind: &str) -> String {
        self.seq += 1;
        format!("{kind}-{}", self.seq)
    }

    pub fn usage_holds(&self) -> bool {
        self.usage_until.is_some_and(|until| self.now < until)
    }

    /// What the next turn of `task` to end does.
    pub fn next_turn(&mut self, task: &TaskId) -> Turn {
        let ended = self.turns_ended.entry(task.clone()).or_default();
        let turn = self.script[*ended % self.script.len()];
        *ended += 1;
        turn
    }

    pub fn host(&mut self, task: &TaskId) -> Option<&mut Host> {
        self.hosts.get_mut(task)
    }
}

fn task() -> impl Strategy<Value = usize> {
    0..TASKS.len()
}

fn user_act() -> impl Strategy<Value = UserAct> {
    prop_oneof![
        3 => Just(UserAct::Answer),
        1 => Just(UserAct::Tell),
        1 => Just(UserAct::Pause),
        1 => Just(UserAct::Resume),
        1 => Just(UserAct::Cancel),
        1 => Just(UserAct::Move),
        2 => Just(UserAct::Accept),
        1 => Just(UserAct::Return),
        1 => Just(UserAct::Prioritize),
    ]
}

pub(super) fn action() -> impl Strategy<Value = Action> {
    prop_oneof![
        6 => (user_act(), task()).prop_map(|(act, task)| Action::User(act, task)),
        8 => task().prop_map(Action::TurnEnds),
        2 => (task(), any::<bool>()).prop_map(|(task, notifies)| Action::WorkEnds { task, notifies }),
        1 => task().prop_map(Action::IgnoresNextInput),
        2 => task().prop_map(Action::HostDies),
        3 => task().prop_map(Action::Rests),
        2 => task().prop_map(Action::StopsHost),
        1 => task().prop_map(Action::FactsLate),
        1 => task().prop_map(Action::FactsAgain),
        1 => Just(Action::Restart),
        1 => (1..=3usize).prop_map(Action::Slots),
        1 => any::<bool>().prop_map(Action::MemoryTight),
        1 => any::<bool>().prop_map(Action::DiskFull),
        1 => prop::option::of((1..=60 as Millis).prop_map(|minutes| minutes * MINUTE)).prop_map(Action::Usage),
        1 => any::<bool>().prop_map(Action::OrchestratorAnswers),
        3 => (1..=25 as Millis).prop_map(|minutes| Action::Clock(minutes * MINUTE)),
    ]
}

/// Histories whose tasks rest and are written to while something holds their execution, then stops.
pub(super) fn history_with_execution_holds() -> impl Strategy<Value = History> {
    let action = prop_oneof![
        4 => action(),
        3 => task().prop_map(Action::HoldsExecution),
        2 => task().prop_map(Action::ReleasesExecution),
        3 => task().prop_map(Action::Rests),
        3 => task().prop_map(|task| Action::User(UserAct::Tell, task)),
        1 => Just(Action::Restart),
    ];
    (script(), 1..=3usize, prop::collection::vec(action, 1..40)).prop_map(|(script, slots, actions)| History { script, slots, depends: None, moves_slots: false, actions })
}

/// Histories whose nodes also hand Alondra commands to run and declare that they wait for other
/// tasks, and whose commands end.
pub(super) fn history_with_commands_and_waits() -> impl Strategy<Value = History> {
    let turn = prop_oneof![
        3 => Just(Turn::RunCommands),
        3 => Just(Turn::WaitForTasks),
        1 => Just(Turn::Deliver),
        1 => Just(Turn::Background),
        1 => Just(Turn::Empty),
    ];
    let script = prop::collection::vec(turn, 1..6);
    let action = prop_oneof![5 => action(), 2 => task().prop_map(Action::CommandEnds)];
    (script, 1..=3usize, prop::collection::vec(action, 1..40)).prop_map(|(script, slots, actions)| History { script, slots, depends: None, moves_slots: false, actions })
}

/// Histories that move slots every way: hosts that end before taking their input, hosts replaced
/// by restarts, messages to tasks that wait for the user, awaited tasks that are cancelled, commands
/// that run while their node rests or a card waits for the user, answers and pauses that end with
/// every slot taken, limits that change, and accepted deliveries whose node cleans up.
pub(super) fn history_with_slot_changes() -> impl Strategy<Value = History> {
    let turn = prop_oneof![
        2 => Just(Turn::RunCommands),
        2 => Just(Turn::WaitForTasks),
        2 => Just(Turn::AskUser),
        1 => Just(Turn::RunCommandsAndAsk),
        2 => Just(Turn::Deliver),
        1 => Just(Turn::Background),
        1 => Just(Turn::Empty),
    ];
    let script = prop::collection::vec(turn, 1..6);
    let action = prop_oneof![
        6 => action(),
        2 => task().prop_map(Action::CommandEnds),
        1 => task().prop_map(Action::IgnoresNextInput),
        1 => task().prop_map(Action::HostDies),
        1 => task().prop_map(|task| Action::User(UserAct::Tell, task)),
        1 => task().prop_map(|task| Action::User(UserAct::Cancel, task)),
        1 => task().prop_map(Action::Rests),
        1 => Just(Action::Restart),
        2 => task().prop_map(|task| Action::User(UserAct::Answer, task)),
        1 => task().prop_map(|task| Action::User(UserAct::Pause, task)),
        1 => task().prop_map(|task| Action::User(UserAct::Resume, task)),
        1 => task().prop_map(|task| Action::User(UserAct::Accept, task)),
        1 => task().prop_map(Action::ConfirmsCleanup),
        1 => (1..=3usize).prop_map(Action::Slots),
    ];
    let any = (script, 1..=3usize, prop::collection::vec(action, 1..40)).prop_map(|(script, slots, actions)| History { script, slots, depends: None, moves_slots: true, actions });
    prop_oneof![3 => any.clone(), 1 => any.prop_map(cleans_up_in_the_queue)]
}

/// Histories whose first task goes in stages and whose nodes send specs with their plans, open pull
/// requests whose checks finish, are validated and sent back, while the writing of the approved specs
/// fails, hosts die, and the user answers and pauses.
pub(super) fn history_with_checks_and_roles() -> impl Strategy<Value = History> {
    let turn = prop_oneof![
        5 => Just(Turn::NextStep),
        2 => Just(Turn::OpenPr),
        1 => Just(Turn::DeliverPr),
        1 => Just(Turn::RunCommands),
        1 => Just(Turn::WaitForTasks),
        1 => Just(Turn::AskUser),
        2 => Just(Turn::Empty),
    ];
    let script = prop::collection::vec(turn, 0..6).prop_map(|rest| std::iter::once(Turn::NextStep).chain(rest).collect::<Vec<_>>());
    let action = prop_oneof![
        5 => action(),
        5 => task().prop_map(Action::TurnEnds),
        4 => task().prop_map(|task| Action::User(UserAct::Answer, task)),
        3 => (task(), any::<bool>()).prop_map(|(task, failed)| Action::ChecksEnd { task, failed }),
        1 => task().prop_map(Action::ChecksRun),
        1 => any::<bool>().prop_map(Action::SpecsFail),
        2 => task().prop_map(Action::HostDies),
        1 => task().prop_map(Action::CommandEnds),
        1 => task().prop_map(|task| Action::User(UserAct::Pause, task)),
        1 => task().prop_map(|task| Action::User(UserAct::Resume, task)),
        1 => Just(Action::Restart),
    ];
    (script, 1..=3usize, prop::collection::vec(action, 1..50)).prop_map(|(script, slots, actions)| History { script, slots, depends: None, moves_slots: false, actions })
}

/// Histories whose nodes deliver pull requests that merge, with work left for after the merge or
/// without it, open another one later, and stop, ask or finish that work.
pub(super) fn history_with_merges() -> impl Strategy<Value = History> {
    let turn = prop_oneof![
        3 => Just(Turn::DeliverLeavingWork),
        2 => Just(Turn::DeliverPr),
        2 => Just(Turn::OpenPr),
        2 => Just(Turn::Empty),
        1 => Just(Turn::FinishWork),
        1 => Just(Turn::AskUser),
        1 => Just(Turn::Background),
    ];
    let script = prop::collection::vec(turn, 1..6);
    let action = prop_oneof![
        4 => action(),
        3 => task().prop_map(Action::TurnEnds),
        3 => task().prop_map(|task| Action::User(UserAct::Accept, task)),
        1 => task().prop_map(|task| Action::User(UserAct::Tell, task)),
        1 => Just(Action::Restart),
    ];
    (script, 1..=3usize, prop::collection::vec(action, 1..40)).prop_map(|(script, slots, actions)| History { script, slots, depends: None, moves_slots: false, actions })
}

/// The same history after the user accepted the delivery of the second task over a lowered limit, and
/// its node handed over a command to clean up: the command waits in the queue beside the third task,
/// that has not started.
fn cleans_up_in_the_queue(mut history: History) -> History {
    history.slots = 2;
    history.script.splice(0..0, [Turn::Deliver, Turn::RunCommands]);
    history.actions.splice(0..0, [Action::Slots(1), Action::TurnEnds(1), Action::User(UserAct::Accept, 1), Action::TurnEnds(1)]);
    history
}

fn turn() -> impl Strategy<Value = Turn> {
    prop_oneof![
        Just(Turn::Deliver),
        Just(Turn::AskUser),
        Just(Turn::AskPermission),
        Just(Turn::AskOrchestrator),
        Just(Turn::Background),
        Just(Turn::OpenPr),
        Just(Turn::DeliverPr),
        Just(Turn::Empty),
    ]
}

pub(super) fn script() -> impl Strategy<Value = Vec<Turn>> {
    prop::collection::vec(turn(), 1..6)
}

/// A history: the script every session follows, the slots the gate starts with, and what happens.
#[derive(Clone, Debug)]
pub(super) struct History {
    pub script: Vec<Turn>,
    pub slots: usize,
    /// A task (by index) that waits for an earlier one: the user cancelling the earlier one leaves
    /// it waiting for a cancelled task.
    pub depends: Option<(usize, usize)>,
    /// It moves slots every way, so the screens and the gate's log are read at each step too.
    pub moves_slots: bool,
    pub actions: Vec<Action>,
}

pub(super) fn history() -> impl Strategy<Value = History> {
    (script(), 1..=3usize, prop::collection::vec(action(), 1..40)).prop_map(|(script, slots, actions)| History { script, slots, depends: None, moves_slots: false, actions })
}

/// Histories whose turns also end as failed.
pub(super) fn history_with_failed_turns() -> impl Strategy<Value = History> {
    let script = prop::collection::vec(prop_oneof![8 => turn(), 1 => Just(Turn::Failed)], 1..6);
    (script, 1..=3usize, prop::collection::vec(action(), 1..40)).prop_map(|(script, slots, actions)| History { script, slots, depends: None, moves_slots: false, actions })
}

/// A history where one task waits for an earlier one.
pub(super) fn history_with_a_dependency() -> impl Strategy<Value = History> {
    let depends = prop_oneof![Just((0, 1)), Just((0, 2)), Just((1, 2))];
    (history(), depends).prop_map(|(history, depends)| History { depends: Some(depends), ..history })
}

/// Histories where the user also answers again a card they already answered.
pub(super) fn history_with_answers_again() -> impl Strategy<Value = History> {
    let action = prop_oneof![4 => action(), 1 => task().prop_map(|task| Action::User(UserAct::AnswerAgain, task))];
    (script(), 1..=3usize, prop::collection::vec(action, 1..40)).prop_map(|(script, slots, actions)| History { script, slots, depends: None, moves_slots: false, actions })
}

/// Histories whose nodes also confirm their cleanup, whatever their session is doing.
pub(super) fn history_with_cleanups() -> impl Strategy<Value = History> {
    let action = prop_oneof![4 => action(), 1 => task().prop_map(Action::ConfirmsCleanup)];
    (script(), 1..=3usize, prop::collection::vec(action, 1..40)).prop_map(|(script, slots, actions)| History { script, slots, depends: None, moves_slots: false, actions })
}
