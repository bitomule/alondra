// implements: task-flow
//! A model of the whole machine: the real domain under a daemon that does what Alondra's loops do
//! (the gate, the hosts' owners, the closer, the orchestrator), and the world around it (`world`).
//! A history mixes the user's commands, the provider's facts, hosts that die, daemon restarts,
//! capacity changes and time; after it the machine rests with nobody acting, and `tests` checks
//! where every task ends up.
//!
//! The daemon's loops are modelled at the level of the commands they record, so a history runs in
//! milliseconds and is deterministic. What is real is everything those commands go through: the
//! domain and its saved form (a restart reads it again from there and loses all the daemon kept in
//! memory), the one clock (`obligation_watch`), and what every screen and the gate read
//! (`ReadIndex`, `Situation`, `admission::working_tasks`). A rule the code does not apply yet would
//! be in `tests::KNOWN_GAPS`, and the model would apply it itself while it is listed.
//!
//! What no history drives, so no property covers it: interrupting a turn and forcing a node to stop,
//! reopening a task, a host released and retaken, an input the host drops or holds, a turn the
//! provider starts on its own, compaction, Codex (every host here is Claude's), a held plan review,
//! a hold of a task on its provider and an aborted decision. The gate's slots, the hosts and the in-flight starts are the
//! model's own bookkeeping around the real decisions (who owns a slot is the domain's), so a fault in the daemon's bookkeeping of
//! them is outside it too. Only the histories of `world::history_with_commands_and_waits`,
//! `world::history_with_slot_changes` and `world::history_with_checks_and_roles` hand Alondra commands
//! to run and declare waits for other tasks, and only the last finish the checks of a pull request,
//! send specs with a plan and change the agent of a task in stages. Only those of
//! `world::history_with_merges` declare work for after the merge.
use alondra_domain_rules::Apply as _;
mod tests;
mod world;

use alondra_engine_admission::machine_hooks::admission::{self, Carrier, Key, Permits, TurnPermit, Waiting};
use alondra_daemon_engine::machine_hooks::obligation_watch::{self, Watch};
use alondra_engine_sdk::machine_hooks::provider_transition::{self, MoveStart};
use alondra_daemon_engine::machine_hooks::problems;
use alondra_engine_sdk::machine_hooks::sdk_owner;
use alondra_engine_orchestrator::orchestrator_inbox;
use alondra_domain_model::obligation_policy;
use alondra_domain_model::{
    CleanupTurn, TurnHold, slot::{HostIncarnation, TaskSlot},
    Actor, AgentId, CardKind, CardSpec, ChecklistMark, Evidence, EvidenceKind, ContentKind, Command, CommandEnvelope, CommandOutcome, DecisionPrompt, DomainEffect, DeliveryTarget, DomainState, Hold,
    Instruction, InteractionId, InteractionPayload, LaunchPlan, LifecycleRecord, NODE_PAUSE_RESUME, NodeEnd, NodeEvent,
    PROTOCOL_VERSION, Pause, PauseCleanup, PauseReason, PlanReviewOutcome, QuestionOption, ReadIndex, Recipient, RuntimeObservation, STALL_ATTEMPTS, Scope,
    StallOutcome, TaskId, TaskPriority, is_stall_case, AuthorizationId, MergeAttemptState, MergeMethod, MergeVerdict, PrAddressVerdict, PrId, PrRead, PrState,
    ProviderLocator, ProviderPrKey, ChecksRun, ExecutionRole, SpecCheck, SpecFile, SpecLevel, SpecMode, TaskStages, ValidationItem, ValidationKind, ValidationVerdict, specs,
};
use alondra_core::accounts::{AccountBilling, AccountId, AccountKey, AccountState, AccountStatus, Provider};
use alondra_core::model_selection::{AccountModelCatalog, CatalogModel, ModelKey, ModelProfile, ModelSelection, MoveRefused, PendingTaskSelection, TaskSelection};
use alondra_domain::{Capacity, Owed, Party, ResourceEvidence, TaskPhase};
use alondra_foundation::{Millis, Revision};
use alondra_domain_model::command_runs::{CommandEnd, CommandToRun};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;
use world::{Action, Fact, History, Host, MINUTE, PASS, Running, TASKS, TURN_LASTS, Turn, UserAct, WORK_LASTS, Work, World};

/// The head of every pull request a node opens.
const PR_HEAD: &str = "1111111111111111111111111111111111111111";

/// The points of the plan a node that leaves work for after the merge has approved.
const PLAN_POINTS: usize = 3;

const SPEC_PATH: &str = "specs/billing/partial.feature";
const SPEC: &str = "Feature: Partial refunds\n\n  Scenario: Part of an order\n    Given a paid order of 30 EUR\n    When 10 EUR are refunded\n    Then the customer receives 10 EUR\n";

/// How long the machine rests after a history, at most.
const REST: Millis = 2 * 60 * MINUTE;
/// A rest ends early once nothing changed, nothing ran and Alondra owed nothing for this long.
const QUIET: Millis = 45 * MINUTE;

/// What the model saw go wrong while it ran, for the properties that judge a command or a pass.
#[derive(Default)]
struct Seen {
    /// A command the domain accepted that changed nothing.
    unchanged: Vec<String>,
    /// A close accepted that left the task running.
    close_left_running: Vec<String>,
    /// A card for the user that a pass of the clock opened.
    clock_cards: Vec<InteractionId>,
    /// The most wake inputs a task got in a row: between two turns that did something, or two
    /// words from the user or the orchestrator.
    most_wakes: u32,
    /// The most times a task owed the same step again as the one before it, with nobody acting in
    /// between: a step that re-arms in a loop.
    most_rearms: u32,
    /// The commands before the first wake or re-arm past its bound.
    excess: Option<String>,
    /// A task taken over while its node only closed.
    closing_taken: Vec<String>,
    /// A card a node opened for the user after its cleanup was confirmed.
    closing_cards: Vec<String>,
    /// A slot the gate gave a task that owns none with as many tasks at work as the limit.
    over_the_limit: Vec<String>,
    /// An answer given again to a card already answered that changed the state.
    stale_answers: Vec<String>,
    /// How many times the checks of each pull request finished, as the daemon recorded it.
    finishes: BTreeMap<PrId, usize>,
    /// Each move one command made in a machine whose inventory block declares its transitions.
    moves: BTreeSet<(String, String, String)>,
}

struct Machine {
    domain: Arc<DomainState>,
    world: World,
    watch: Watch,
    /// The permits of the turns the gate let go on, the daemon's own.
    permits: Permits,
    /// The tasks whose execution something holds, as a move of their worktree, a change of their
    /// session or account, or a card: no host starts for them meanwhile.
    held: BTreeSet<TaskId>,
    over: alondra_domain_model::OverTheLimit,
    /// What the gate knows of the tasks that came back with every slot taken: lost at a restart.
    returns: alondra_domain_model::Returns,
    /// The owners started so far: each host the model starts takes the next.
    owners: u64,
    wakes: BTreeMap<TaskId, u32>,
    /// How many times in a row each task was owed the same step again, with nobody acting.
    rearms: BTreeMap<TaskId, u32>,
    agents: u64,
    commands: u64,
    /// Commands refused at a revision: the same command at the same revision is refused again.
    refused: BTreeMap<(Revision, String), String>,
    /// The last fact the daemon took from each execution: saved, so it outlives a restart.
    cursors: BTreeMap<(TaskId, u64), u64>,
    /// What the domain asked to tell nodes and the delivery outbox has not told yet: saved.
    messages: Vec<Message>,
    /// Since when the clock has seen each task owe what it owes now.
    owing: BTreeMap<TaskId, (Revision, Owed, Millis)>,
    /// The tasks whose move to another account was deferred to their next start, and that account:
    /// saved, as the store keeps a deferred move.
    deferred: BTreeMap<TaskId, AccountKey>,
    /// The deferred moves whose start was refused: each waits for the user's answer on its card,
    /// and goes back to `deferred` when the user asks to try again. Saved, as the store keeps it.
    refused_starts: BTreeMap<TaskId, AccountKey>,
    /// The revision at which a task's admission was refused: it is tried again once something changed.
    unadmitted: BTreeMap<TaskId, Revision>,
    /// The tasks holding a slot at a revision: the domain changes only with its revision.
    slots: Option<(Revision, BTreeSet<TaskId>)>,
    /// The turns the orchestrator ended: it rests every ten minutes, answering or failing.
    rests: u64,
    last_rest: Millis,
    seen: Seen,
    trace: Vec<String>,
    /// The last card the user answered for each task, and the option they chose.
    answered: BTreeMap<TaskId, (InteractionId, String)>,
}

/// A message of the delivery outbox for a node.
struct Message {
    agent: AgentId,
    task: Option<TaskId>,
    card: Option<InteractionId>,
    text: String,
}

/// What the gate tells the clock: a turn waits for a slot until the gate gives it one, and the
/// usage limit holds the orchestrator.
struct Turns<'a> {
    state: &'a DomainState,
    permits: &'a Permits,
    usage_holds: bool,
    /// The tasks whose host process is alive: the model's hosts write nothing on their own.
    alive: BTreeSet<TaskId>,
}

impl obligation_watch::World for Turns<'_> {
    fn waits_for_slot(&self, task: &TaskId) -> bool {
        self.state.turn_kept_back(task) && self.state.task_merge_failure(task).is_none()
            || self.state.waits_for_turn(task) && !self.permits.carried(task)
    }

    fn last_output(&self, task: &TaskId) -> Option<Millis> {
        self.alive.contains(task).then_some(0)
    }
}

/// The two Claude accounts a task can move between.
const ACCOUNTS: [&str; 2] = ["default", "work"];

fn account(id: &str) -> AccountStatus {
    AccountStatus { antigravity: None,
        provider: Provider::Claude, id: AccountId::parse(id).expect("an account id"), name: id.into(), state: AccountState::SignedIn,
        native_identity: None, email: None, plan: None, billing: AccountBilling::default(), sign_ins: 0, profile: None,
    }
}

fn catalog(id: &str) -> AccountModelCatalog {
    AccountModelCatalog {
        account: AccountKey::new(Provider::Claude, AccountId::parse(id).expect("an account id")), revision: format!("{id}-opus"), measured_at: 1,
        native_default: Some("opus".into()),
        models: vec![CatalogModel {
            model: "opus".into(), display_name: "Opus".into(), reasoning_efforts: vec!["high".into()], default_reasoning_effort: Some("high".into()),
            context_window: Some(100_000), input_modalities: vec!["text".into()], is_default: true, hidden: false,
        }],
    }
}

fn yes_no() -> Vec<QuestionOption> {
    ["yes", "no"].into_iter().map(|id| QuestionOption { id: id.into(), label: id.into(), description: None }).collect()
}

fn text_targets() -> Vec<DeliveryTarget> {
    vec![DeliveryTarget::Text { text: "Done".into() }]
}

fn scope(task: &TaskId) -> Scope {
    Scope::Task { task_id: task.clone() }
}

impl Machine {
    fn new(history: &History) -> Self {
        let mut machine = Self {
            domain: Arc::new(DomainState::new("machine")), world: World::new(history.script.clone(), history.slots), watch: Watch::default(),
            permits: Permits::default(), held: BTreeSet::new(), owners: 0, over: Default::default(), returns: Default::default(), wakes: BTreeMap::new(), rearms: BTreeMap::new(), agents: 0, commands: 0, refused: BTreeMap::new(),
            cursors: BTreeMap::new(), messages: Vec::new(), owing: BTreeMap::new(),
            deferred: BTreeMap::new(), refused_starts: BTreeMap::new(), unadmitted: BTreeMap::new(), slots: None, rests: 0, last_rest: 0, seen: Seen::default(), trace: Vec::new(),
            answered: BTreeMap::new(),
        };
        let user = Actor::User { user_id: "u".into() };
        let orchestrator = Actor::Orchestrator { generation: 0 };
        machine.must(user.clone(), Command::CreateRequest { request_id: "r".into(), body: "Work".into(), auto_merge: false, maintenance: false, message: false });
        machine.must(orchestrator.clone(), Command::TitleRequest { request_id: "r".into(), title: "Work".into() });
        machine.must(Actor::System, Command::RecordAccounts {
            accounts: [ACCOUNTS[0], ACCOUNTS[1]].into_iter().map(account).collect(), reserve: alondra_core::usage::default_reserve(),
        });
        for id in ACCOUNTS {
            machine.must(Actor::System, Command::RecordModelCatalog { catalog: catalog(id) });
        }
        for (index, task) in TASKS.into_iter().enumerate() {
            let dependencies = history.depends.filter(|(_, dependent)| *dependent == index).map(|(dependency, _)| TaskId::from(TASKS[dependency])).into_iter().collect();
            machine.must(orchestrator.clone(), Command::CreateTask { priority: Default::default(),
                task_id: task.into(), request_id: "r".into(), title: format!("Task {task}"), agent_id: None, review_prs: false,
                dependencies, stack: None, launch: Some(LaunchPlan::new("node", "/tmp")), plan_items: None, continues: None,
            });
        }
        if history.script.contains(&Turn::NextStep) {
            machine.must(Actor::System, Command::RecordTaskStages { task_id: TASKS[0].into(), staged: true, reason: "Large".into(),
                selections: TaskStages::role_selections(&TaskSelection::automatic(ModelProfile::Implementation)) });
        }
        machine.settle();
        machine
    }

    fn state(&self) -> Arc<DomainState> {
        Arc::clone(&self.domain)
    }

    fn revision(&self) -> Revision {
        self.state().revision
    }

    fn must(&mut self, actor: Actor, command: Command) {
        let shown = format!("{command:?}");
        if let Err(error) = self.run(actor, command) {
            panic!("{shown} was refused: {error}");
        }
    }

    /// Runs `command` as the daemon's API would, and notes an acknowledgement that changed nothing.
    fn run(&mut self, actor: Actor, command: Command) -> Result<CommandOutcome, String> {
        let state = self.state();
        let key = (state.revision, format!("{actor:?} {command:?}"));
        if let Some(refusal) = self.refused.get(&key) {
            return Err(refusal.clone());
        }
        self.commands += 1;
        let name: String = format!("{command:?}").chars().take(160).collect();
        let envelope = CommandEnvelope {
            protocol_version: PROTOCOL_VERSION, data_epoch: state.data_epoch.clone(), command_id: format!("model-{}", self.commands).into(),
            expected_revision: state.revision, command,
        };
        drop(state);
        let closing: BTreeSet<TaskId> = self.state().tasks.values().filter(|task| self.state().node_closing(task)).map(|task| task.id.clone()).collect();
        let before = self.state();
        let result = Arc::make_mut(&mut self.domain).execute(&actor, &envelope).map_err(|error| error.code);
        self.seen.moves.extend(alondra_domain_model::transition_table::moves(&before, &self.state()));
        let state_revision = key.0;
        match &result {
            // A start looks at every task whatever it finds.
            Ok(_) if self.revision() == state_revision && matches!(envelope.command, Command::RecoverStoppedTasks { .. }) => {}
            Ok(_) if self.revision() == state_revision => self.seen.unchanged.push(name.clone()),
            Ok(outcome) => {
                for effect in &outcome.effects {
                    if let DomainEffect::NotifyUser { task_id: Some(task), interaction_id } = effect
                        && closing.contains(task)
                        && self.domain.interactions.get(interaction_id).is_some_and(|card| matches!(card.author, alondra_domain_model::Author::Agent { .. }))
                    {
                        self.seen.closing_cards.push(format!("{task}: {interaction_id} by {name}"));
                    }
                }
                for effect in &outcome.effects {
                    if let DomainEffect::NotifyAgent { agent_id, task_id, interaction_id, message } = effect {
                        self.messages.push(Message { agent: agent_id.clone(), task: task_id.clone(), card: interaction_id.clone(), text: message.clone() });
                    }
                }
            }
            Err(refusal) => {
                self.refused.insert(key, refusal.clone());
            }
        }
        self.trace.push(format!("{} {name} -> {}", self.world.now, result.as_ref().map_or_else(Clone::clone, |_| "ok".into())));
        if result.is_ok() && let Some(task) = sdk_owner::answered_without_the_gate(&self.state(), &envelope.command) {
            self.take_if_unowned(&task);
        }
        result
    }

    /// The node a new execution runs as: the SDK owner registers it before it admits the execution.
    fn new_agent(&mut self) -> AgentId {
        self.agents += 1;
        let agent = AgentId(format!("node-{}", self.agents));
        let _ = self.run(Actor::System, Command::RegisterAgent { agent_id: agent.clone(), name: agent.0.clone(), at: 0 });
        agent
    }

    fn agent(&self, task: &TaskId) -> Option<AgentId> {
        self.state().tasks.get(task)?.agent_id.clone()
    }

    fn generation(&self, task: &TaskId) -> Option<u64> {
        self.state().lifecycle_of(task).ok()?.execution().map(|stamp| stamp.generation())
    }

    fn open_user_cards(&self) -> BTreeSet<InteractionId> {
        let state = self.state();
        state.interactions.values().filter(|card| card.recipient == Recipient::User && state.open(card)).map(|card| card.id.clone()).collect()
    }

    /// The tasks the gate counts at work: those that use a slot, and the turns it gave one that have
    /// not started yet.
    fn at_work(&mut self, state: &DomainState) -> BTreeSet<TaskId> {
        let slots = match self.slots.take() {
            Some((revision, slots)) if revision == state.revision => slots,
            _ => tests::slot_tasks(state),
        };
        let working = slots.iter().chain(self.permits.tasks().filter(|task| state.waits_for_turn(task) && !state.goes_on_without_a_slot(task))).cloned().collect();
        self.slots = Some((state.revision, slots));
        working
    }

    fn waits_for_no_slot(state: &DomainState, task: &TaskId) -> bool {
        Self::owns_slot(state, task) || state.goes_on_without_a_slot(task)
    }

    fn owns_slot(state: &DomainState, task: &TaskId) -> bool {
        state.tasks.get(task).is_some_and(alondra_domain_model::Task::owns_slot)
    }

    /// The tasks seen at work over the limit give their slot back at their pause, as
    /// `Admission::return_slots` has them do.
    fn return_slots(&mut self) -> bool {
        let state = self.state();
        let working = self.at_work(&state);
        let over = state.over_the_limit(&working, working.len(), self.world.slots);
        let task_ids = state.slots_to_return(&self.over, &over, |task| self.permits.carried(task));
        self.over = over;
        self.returns = self.returns.seeing(&state, &working, working.len(), self.world.slots);
        !task_ids.is_empty() && self.run(Actor::System, Command::ReturnSlots { task_ids }).is_ok()
    }

    /// What the gate tells the screens and its log now.
    fn told(&self) -> admission::Told {
        let state = self.state();
        let working = tests::slot_tasks(&state).into_iter()
            .chain(self.permits.tasks().filter(|task| state.waits_for_turn(task) && !state.goes_on_without_a_slot(task)).cloned()).collect::<BTreeSet<_>>();
        let limit = self.world.slots as u32;
        let hold = if self.world.memory_tight {
            Some(admission::Hold::Memory { why: admission::NoRoom::Unmeasured, free: None })
        } else {
            admission::decide_pacing(working.len(), limit, false, None, 0, self.world.now).err()
        };
        admission::told(&state, self.gate_queue(&state), working, limit, &self.returns, hold)
    }

    /// Records since when each turn left waiting waits, the first time the gate sees it.
    fn stamp_waiting(&mut self) -> bool {
        let state = self.state();
        let task_ids: BTreeSet<TaskId> = admission::waiting_turns(&state).into_iter().filter(|task| !self.permits.carried(task) && state.tasks[task].slot.waits_since().is_none()).collect();
        !task_ids.is_empty() && self.run(Actor::System, Command::StampQueued { task_ids, at: self.world.now }).is_ok()
    }

    /// The turns of the tasks that own their slot go on ahead of everything, and wait only for the
    /// room a new host needs.
    fn carry_owners(&mut self) -> bool {
        let state = self.state();
        let no_room = self.world.memory_tight || self.world.disk_full;
        let carried: Vec<TaskId> = admission::waiting_turns(&state).into_iter()
            .filter(|task| !self.permits.carried(task) && !self.execution_held(&state, task) && Self::waits_for_no_slot(&state, task))
            .filter(|task| !no_room || !state.lifecycle_of(task).is_ok_and(|lifecycle| lifecycle.host_released())).collect();
        for task in &carried {
            self.give_turn(task);
        }
        !carried.is_empty()
    }

    fn note_given(&mut self, state: &DomainState, task: &TaskId, working: usize) {
        if !Self::owns_slot(state, task) && working >= self.world.slots {
            self.seen.over_the_limit.push(format!("{task} got a slot with {working} of {} at work", self.world.slots));
        }
    }

    /// Whether `change` changes `task`'s slot: a slot command the domain accepts with nothing
    /// changed is a fault of the model, so it is not sent.
    fn slot_changes(&self, task: &TaskId, change: impl FnOnce(&mut TaskSlot)) -> bool {
        let state = self.state();
        let Some(own) = state.tasks.get(task) else { return false };
        let mut slot = own.slot.clone();
        change(&mut slot);
        slot != own.slot
    }

    /// A new owner starts a host for `task`'s execution `generation` and records it in the task's
    /// slot, as `sdk_owner`'s `Driver::new` does.
    fn start_host(&mut self, task: &TaskId, generation: u64) -> Host {
        self.owners += 1;
        let host = Host::new(generation, self.owners);
        let incarnation = host.incarnation();
        if self.slot_changes(task, |slot| slot.host_started(incarnation)) {
            let _ = self.run(Actor::System, Command::RecordHostStarted { task_id: task.clone(), incarnation });
        }
        host
    }

    /// The owner of `host` ends and records its exit in the task's slot, as `sdk_owner`'s `end_hold` does.
    fn host_exited(&mut self, task: &TaskId, host: &Host) {
        let incarnation = host.incarnation();
        self.permits.withdraw(task);
        if self.slot_changes(task, |slot| slot.host_exited(incarnation)) {
            let _ = self.run(Actor::System, Command::RecordHostExited { task_id: task.clone(), incarnation });
        }
    }

    /// Puts a new host on `task` in place of the one it had, whose owner ends first.
    fn replace_host(&mut self, task: &TaskId, generation: u64) -> &mut Host {
        if let Some(old) = self.world.hosts.remove(task) {
            self.host_exited(task, &old);
            self.world.retired.push((task.clone(), old));
        }
        let host = self.start_host(task, generation);
        self.world.hosts.entry(task.clone()).or_insert(host)
    }

    /// How long the clock has seen `task` owe what it owes now.
    fn owed_for(&self, task: &TaskId) -> Millis {
        self.owing.get(task).map_or(0, |(_, _, since)| self.world.now - since)
    }

    /// Does one thing of the history.
    fn act(&mut self, action: &Action) {
        let task = |index: &usize| TaskId::from(TASKS[*index]);
        match action {
            Action::User(act, index) => self.user(*act, &task(index)),
            Action::TurnEnds(index) => self.end_turn(&task(index)),
            Action::WorkEnds { task: index, notifies } => self.end_work(&task(index), Some(*notifies)),
            Action::CommandEnds(index) => self.end_command(&task(index)),
            Action::IgnoresNextInput(index) => {
                if let Some(host) = self.world.host(&task(index)) { host.ignores = true; }
            }
            Action::HostDies(index) => {
                if let Some(host) = self.world.host(&task(index)) { host.alive = false; }
            }
            Action::StopsHost(index) => self.stop_host(&task(index)),
            Action::ConfirmsCleanup(index) => {
                if let Some(agent) = self.agent(&task(index)) {
                    let _ = self.run(Actor::Agent { agent_id: agent }, Command::ConfirmCleanup { task_id: task(index), discard: vec![], not_done: vec![] });
                }
            }
            Action::FactsLate(index) => {
                let until = self.world.now + MINUTE;
                if let Some(host) = self.world.host(&task(index)) { host.late_until = until; }
            }
            Action::FactsAgain(index) => {
                if let Some(host) = self.world.host(&task(index)) {
                    let sent = host.sent.clone();
                    host.outbox.extend(sent);
                }
            }
            Action::ChecksEnd { task: index, failed } => {
                if let Some(pr) = self.open_pr(&task(index)) { self.world.checks.insert(pr, *failed); }
            }
            Action::ChecksRun(index) => {
                if let Some(pr) = self.open_pr(&task(index)) { self.world.checks.remove(&pr); }
            }
            Action::SpecsFail(fail) => self.world.specs_fail = *fail,
            Action::Restart => self.restart(),
            Action::HoldsExecution(index) => { self.held.insert(task(index)); }
            Action::ReleasesExecution(index) => { self.held.remove(&task(index)); }
            Action::Rests(index) => self.release_host(&task(index)),
            Action::Slots(slots) => self.world.slots = *slots,
            Action::MemoryTight(tight) => self.world.memory_tight = *tight,
            Action::DiskFull(full) => self.world.disk_full = *full,
            Action::Usage(lasts) => self.world.usage_until = lasts.map(|lasts| self.world.now + lasts),
            Action::OrchestratorAnswers(answers) => self.world.orchestrator_answers = *answers,
            Action::Clock(lasts) => {
                let until = self.world.now + lasts;
                while self.world.now < until {
                    self.world.now += PASS;
                    self.pass();
                }
            }
        }
        self.settle();
    }

    /// One pass of the clock and of every loop after time moved.
    fn pass(&mut self) {
        self.settle();
        self.clock();
        self.settle();
    }

    /// The machine with nobody acting: the provider ends what it runs as documented, and Alondra's
    /// loops and its clock go on, for at most two hours. An input a session was handed and has not
    /// taken is still on its way: the rest goes on until the session takes it or Alondra finds the
    /// host silent, so it never cuts what the next minutes settle. `each` judges every pass.
    fn rest(&mut self, mut each: impl FnMut(&Machine)) {
        self.held.clear();
        let end = self.world.now + REST;
        let mut quiet_since = self.world.now;
        let mut revision = self.revision();
        while self.world.now < end || self.world.now < end + QUIET && self.world.hosts.values().any(|host| host.alive && host.offered.is_some()) {
            self.world.now += PASS;
            self.provider_goes_on();
            self.pass();
            each(self);
            let state = self.state();
            let alondra_owes = state.tasks.keys().any(|task| state.obligation_of(task)
                .is_some_and(|obligation| obligation.party == Party::Alondra));
            let busy = self.world.hosts.values().any(|host| host.runs() || host.offered.is_some() || !host.outbox.is_empty())
                || !self.world.retired.is_empty() || self.world.usage_holds() || alondra_owes;
            if busy || self.revision() != revision {
                quiet_since = self.world.now;
                revision = self.revision();
            } else if self.world.now - quiet_since >= QUIET {
                break;
            }
        }
    }

    /// What the provider does with nobody acting: a turn ends a minute after it started, and work
    /// left running ends after two, telling its session as the session said it would.
    fn provider_goes_on(&mut self) {
        let now = self.world.now;
        let tasks: Vec<TaskId> = self.world.hosts.keys().cloned().collect();
        for task in tasks {
            let Some(host) = self.world.hosts.get(&task).filter(|host| host.alive) else { continue };
            let turn_due = host.turn.as_ref().is_some_and(|turn| turn.decision.is_none() && now - turn.since >= TURN_LASTS);
            let work_due = host.work.first().is_some_and(|work| now - work.since >= WORK_LASTS);
            if turn_due {
                self.end_turn(&task);
            }
            if work_due {
                self.end_work(&task, None);
            }
        }
    }

    /// The daemon stops and starts again: everything it kept in memory is lost, the domain is read
    /// again from what it saved, and the hosts, which outlive it, send again what it had not taken.
    fn restart(&mut self) {
        let saved = serde_json::to_string(&*self.domain).expect("the domain saves");
        self.domain = Arc::new(serde_json::from_str(&saved).expect("the domain reads what it saved"));
        self.watch = Watch::default();
        self.owing.clear();
        self.refused.clear();
        self.unadmitted.clear();
        self.permits.clear();
        self.over = Default::default();
        self.returns = Default::default();
        for host in self.world.hosts.values_mut() {
            let unacknowledged: Vec<(u64, Fact)> = host.sent.drain(..).chain(host.outbox.drain(..)).collect();
            host.outbox.extend(unacknowledged);
        }
        self.reconcile_hosts();
        let _ = self.run(Actor::System, Command::RecoverStoppedTasks { release: "model".into() });
        let state = self.state();
        if !state.ended_waits().is_empty() || !state.merged_work_candidates().is_empty() || !state.unseen_merged_reviews().is_empty() {
            let _ = self.run(Actor::System, Command::ReviewWaits);
        }
    }

    /// Alondra started: the hosts that still run its tasks' executions are recorded in their slots, and
    /// every other one is recorded gone, as `sdk_owner::adopt_all` does.
    fn reconcile_hosts(&mut self) {
        let state = self.state();
        let alive: BTreeMap<TaskId, HostIncarnation> = self.world.hosts.iter()
            .filter(|(task, host)| host.alive && state.lifecycle_of(task).ok().and_then(|lifecycle| lifecycle.execution().map(|stamp| stamp.generation())) == Some(host.generation))
            .map(|(task, host)| (task.clone(), host.incarnation()))
            .collect();
        let changes = state.tasks.values().any(|task| {
            let mut slot = task.slot.clone();
            slot.reconcile(alive.get(&task.id).copied(), false);
            slot != task.slot
        });
        if changes {
            let _ = self.run(Actor::System, Command::ReconcileHosts { alive, unknown: Default::default() });
        }
    }

    /// Every loop of the daemon, until none has anything left to do.
    fn settle(&mut self) {
        for _ in 0..40 {
            let revision = self.revision();
            let mut moved = self.deliver_facts();
            moved |= self.deliver_messages();
            moved |= self.end_dead_hosts();
            moved |= self.hold_for_disk();
            moved |= self.start_moved();
            moved |= self.write_specs();
            moved |= self.change_roles();
            moved |= self.admit();
            moved |= self.start_commands();
            self.record_turn_holds();
            moved |= self.hand_inputs();
            moved |= self.hand_decisions();
            moved |= self.consume_inputs_in_turn();
            moved |= self.close_hosts_of_ended_nodes();
            moved |= self.read_pull_requests();
            moved |= self.read_checks();
            moved |= self.merge_authorized();
            moved |= self.close_ending();
            moved |= self.close_cleaned();
            moved |= self.orchestrate();
            if !moved && self.revision() == revision {
                return;
            }
        }
    }

    /// The daemon takes what each host observed, in order; a fact it already took, sent again, is
    /// dropped by its place in the order, as the store's cursor does.
    fn deliver_facts(&mut self) -> bool {
        let now = self.world.now;
        let mut batches: Vec<(TaskId, u64, Vec<Fact>)> = Vec::new();
        for (task, host) in self.world.hosts.iter_mut().chain(self.world.retired.iter_mut().map(|(task, host)| (&*task, host))) {
            if host.late_until > now || host.outbox.is_empty() {
                continue;
            }
            let observed: Vec<(u64, Fact)> = host.outbox.drain(..).collect();
            host.sent = observed.clone();
            let taken = self.cursors.entry((task.clone(), host.generation)).or_default();
            let mut facts = Vec::new();
            for (cursor, fact) in observed {
                if cursor > *taken {
                    *taken = cursor;
                    facts.push(fact);
                }
            }
            batches.push((task.clone(), host.generation, facts));
        }
        self.world.retired.retain(|(_, host)| !host.outbox.is_empty());
        let moved = !batches.is_empty();
        for (task, generation, facts) in batches {
            let mut runtime = Vec::new();
            for fact in facts {
                match fact {
                    Fact::Runtime(observation) => runtime.push(observation),
                    Fact::TurnEnded(turn) => {
                        self.record_facts(&task, generation, std::mem::take(&mut runtime));
                        self.record_turn_end(&task, generation, turn, None);
                    }
                    Fact::TurnFailed(turn) => {
                        self.record_facts(&task, generation, std::mem::take(&mut runtime));
                        self.record_turn_end(&task, generation, turn, Some("error_during_execution"));
                    }
                    Fact::Idle => {
                        self.record_facts(&task, generation, std::mem::take(&mut runtime));
                        if self.state().lifecycle_of(&task).is_ok_and(|lifecycle| lifecycle.contradicts(alondra_domain::Contradiction::WakeUntaken)) {
                            let _ = self.run(Actor::System, Command::RecordProviderIdle { task_id: task.clone(), generation });
                        }
                    }
                }
            }
            self.record_facts(&task, generation, runtime);
        }
        moved
    }

    /// What the domain owes a node (an answer to its card, a notice) reaches it as an input, as the
    /// delivery outbox does.
    fn deliver_messages(&mut self) -> bool {
        let messages: Vec<Message> = std::mem::take(&mut self.messages);
        let moved = !messages.is_empty();
        for message in messages {
            let state = self.state();
            let task = message.task.clone().or_else(|| state.tasks.values().find(|task| task.agent_id.as_ref() == Some(&message.agent) && !task.state.terminal()).map(|task| task.id.clone()));
            let Some(task) = task else { continue };
            let card = message.card.as_ref().and_then(|card| state.interactions.get(card));
            let answers = message.card.clone().filter(|card| state.answers_a_node_card(&task, card));
            let from_user = answers.is_some() && card.is_some_and(|card| card.recipient == Recipient::User);
            let text = if message.text.trim().is_empty() { "Alondra has news for you".to_owned() } else { message.text.clone() };
            match self.run(Actor::System, Command::TellNode { task_id: task.clone(), text, from_user, answers: answers.clone() }) {
                Ok(_) => {
                    self.take_if_unowned(&task);
                }
                Err(code) if answers.is_some() && code != "task_not_active" && self.state().tasks.get(&task).is_some_and(|task| !task.state.terminal()) => {
                    self.messages.push(message);
                }
                Err(_) => {}
            }
        }
        moved
    }

    /// Whether no host of this daemon runs the task's current execution: `sdk_owner::to_take`.
    fn unowned(&self, task: &TaskId) -> bool {
        let state = self.state();
        let Some(generation) = state.lifecycle_of(task).ok().and_then(|lifecycle| lifecycle.execution().map(|stamp| stamp.generation())) else { return false };
        sdk_owner::takeable(&state, task) && self.world.hosts.get(task).is_none_or(|host| !host.alive || host.generation != generation)
    }

    /// A host that resumes the task's session takes its execution over, as `sdk_owner::take_again` does.
    fn retake(&mut self, task: &TaskId) -> bool {
        let Some(generation) = self.generation(task) else { return false };
        let facts = |fact| Command::RecordRuntimeFacts { task_id: task.clone(), generation, facts: vec![fact] };
        let taken = match self.run(Actor::System, facts(RuntimeObservation::TakenOver)) {
            Err(code) if code == alondra_domain_model::REPEATED_TAKEOVER => {
                let _ = self.run(Actor::System, facts(RuntimeObservation::TakeoverUnanswered));
                self.run(Actor::System, facts(RuntimeObservation::TakenOver))
            }
            taken => taken,
        };
        if taken.is_err() {
            return false;
        }
        if self.state().lifecycle_of(task).is_ok_and(|lifecycle| lifecycle.host_released()) {
            let _ = self.run(Actor::System, Command::RecordHostRetaken { task_id: task.clone(), generation, end: None });
        }
        let cut = self.world.hosts.get(task).and_then(|old| old.turn.as_ref().filter(|turn| !old.alive && turn.decision.is_none())).map(|turn| turn.id.clone());
        let taking = self.replace_host(task, generation);
        if let Some(cut) = cut {
            taking.emit(Fact::TurnEnded(cut));
        }
        true
    }

    /// Something was told to a task no host of this daemon runs: one takes it over (`retake_told`),
    /// unless something holds its execution. False when it does.
    fn take_if_unowned(&mut self, task: &TaskId) -> bool {
        if self.execution_held(&self.state(), task) {
            return false;
        }
        if self.unowned(task) {
            self.retake(task);
        }
        true
    }

    /// Whether something keeps a host from starting for `task`, which has none: `sdk_owner::execution_hold`.
    fn execution_held(&self, state: &DomainState, task: &TaskId) -> bool {
        self.held.contains(task) && !self.world.hosts.contains_key(task)
            && state.lifecycle_of(task).is_ok_and(|lifecycle| lifecycle.host_released())
    }

    /// The turn of `task` goes on with the host that takes it, as `admission::go_on` does: with
    /// none it keeps no permit.
    fn give_turn(&mut self, task: &TaskId) {
        let by = if self.world.hosts.contains_key(task) { Carrier::Owner } else { Carrier::Takeover };
        self.permits.give(task, by, BTreeSet::new());
        if !self.take_if_unowned(task) {
            self.permits.withdraw(task);
        }
    }

    /// The closer stops the host of a node that confirmed its cleanup, or rested after the turn that
    /// was to do it, as `task_closer` does: it
    /// first takes the host from its owner, then waits for the host and its turn to end, and only
    /// then records the node's end. A look of the gate can fall between the two.
    fn close_cleaned(&mut self) -> bool {
        let state = self.state();
        let mut moved = false;
        for name in TASKS {
            let task = TaskId::from(name);
            let t = &state.tasks[&task];
            let left_it = t.wrap_up.cleanup_turn == Some(CleanupTurn::Rested) && state.in_cleanup(t);
            if t.state.terminal() || t.wrap_up.node.is_some() || !(state.node_closing(t) || left_it) {
                continue;
            }
            if let Some(stopping) = self.world.closing.remove(&task) {
                if self.generation(&task) == Some(stopping.generation) {
                    let _ = self.run(Actor::System, Command::RecordHostEnded { task_id: task.clone(), generation: stopping.generation, resumes: false, ended_work: vec![], by_alondra: true, end: None });
                }
                let agent = self.agent(&task);
                let _ = self.run(Actor::System, Command::RecordNodeEnd { task_id: task.clone(), end: NodeEnd::Closed, agent_id: agent });
                moved = true;
            } else if let Some(host) = self.world.hosts.remove(&task) {
                self.host_exited(&task, &host);
                self.world.closing.insert(task, host);
                moved = true;
            } else if left_it {
                let agent = self.agent(&task);
                moved |= self.run(Actor::System, Command::RecordNodeEnd { task_id: task.clone(), end: NodeEnd::Gone, agent_id: agent }).is_ok();
            }
        }
        moved
    }

    /// The gate closes every host still running for a node whose end is recorded
    /// (`sdk_owner::close_hosts_of_ended_nodes`).
    fn close_hosts_of_ended_nodes(&mut self) -> bool {
        let state = self.state();
        let ended: Vec<TaskId> = sdk_owner::ended_node_tasks(&state).into_iter().filter(|task| self.world.hosts.contains_key(task)).collect();
        for task in &ended {
            if let Some(host) = self.world.hosts.remove(task) {
                self.host_exited(task, &host);
            }
        }
        !ended.is_empty()
    }

    fn record_facts(&mut self, task: &TaskId, generation: u64, facts: Vec<RuntimeObservation>) {
        if !facts.is_empty() {
            let _ = self.run(Actor::System, Command::RecordRuntimeFacts { task_id: task.clone(), generation, facts });
        }
    }

    fn record_turn_end(&mut self, task: &TaskId, generation: u64, turn: String, failed: Option<&str>) {
        if self.run(Actor::System, Command::RecordTurnBoundary { task_id: task.clone(), generation, turn, failure: None, failed: failed.map(str::to_owned) }).is_err() {
            return;
        }
        let woken = self.state().lifecycle_journal.get(task).and_then(|journal| journal.last().cloned())
            .is_some_and(|record| matches!(record, LifecycleRecord::TurnEnded { wake: Some(_), .. }));
        if woken {
            let wakes = self.wakes.entry(task.clone()).or_default();
            *wakes += 1;
            self.seen.most_wakes = self.seen.most_wakes.max(*wakes);
            if *wakes > 3 && self.seen.excess.is_none() {
                let start = self.trace.len().saturating_sub(60);
                self.seen.excess = Some(format!("{task} woken {wakes} times:\n{}", self.trace[start..].join("\n")));
            }
        }
    }

    fn progress(&mut self, task: &TaskId) {
        self.wakes.remove(task);
        self.rearms.remove(task);
    }

    /// A host stopped on purpose: its end is recorded without a host that resumes its session.
    fn stop_host(&mut self, task: &TaskId) {
        let Some(host) = self.world.hosts.remove(task) else { return };
        if self.generation(task) == Some(host.generation) && self.state().lifecycle_of(task).is_ok_and(|lifecycle| lifecycle.resource() != Some(ResourceEvidence::Released)) {
            let _ = self.run(Actor::System, Command::RecordHostEnded { task_id: task.clone(), generation: host.generation, resumes: false, ended_work: vec![], by_alondra: true, end: None });
        }
        self.host_exited(task, &host);
        self.world.retired.push((task.clone(), host));
        self.owner_ended(task);
    }

    /// The owner of a host that ended records it while its task still reads as working, and one that
    /// resumes the session takes the task over, as `sdk_owner::owner_ended` does.
    fn owner_ended(&mut self, task: &TaskId) {
        let Some(generation) = self.generation(task) else { return };
        if !sdk_owner::reads_as_working(&self.state()).contains(task) || !self.unowned(task) {
            return;
        }
        let _ = self.run(Actor::System, Command::RecordOwnerEnded { task_id: task.clone(), generation, cause: alondra_domain_model::OwnerEndCause::Stopped });
        if sdk_owner::reads_as_working(&self.state()).contains(task) {
            self.retake(task);
        }
    }

    /// A host that died: its owner records the end, and while the task lives starts a host that
    /// resumes the same session, as `sdk_owner` does.
    fn end_dead_hosts(&mut self) -> bool {
        let dead: Vec<TaskId> = self.world.hosts.iter().filter(|(_, host)| !host.alive && host.outbox.is_empty()).map(|(task, _)| task.clone()).collect();
        let mut moved = false;
        for task in dead {
            let host = self.world.hosts.remove(&task).expect("a dead host");
            self.host_exited(&task, &host);
            let state = self.state();
            let Ok(lifecycle) = state.lifecycle_of(&task) else { continue };
            moved = true;
            if lifecycle.execution().map(|stamp| stamp.generation()) != Some(host.generation) || lifecycle.resource() == Some(ResourceEvidence::Released) {
                continue;
            }
            let live = !state.tasks[&task].over();
            let ended_work = host.work.iter().map(|work| work.id.clone()).collect();
            if self.run(Actor::System, Command::RecordHostEnded { task_id: task.clone(), generation: host.generation, resumes: live, ended_work, by_alondra: false, end: None }).is_ok() {
                self.progress(&task);
            }
            if let Some(input) = host.offered.as_ref().filter(|input| self.state().lifecycle_of(&task).is_ok_and(|lifecycle| lifecycle.pending_inputs().iter().any(|pending| pending.as_str() == input.as_str()))) {
                let _ = self.run(Actor::System, Command::RecordDoubtfulHandoff {
                    task_id: task.clone(), generation: host.generation, input: input.clone(), text: "Model input".into(), resumes: live, by_alondra: false,
                });
            }
            if live {
                let resuming = self.start_host(&task, host.generation);
                self.world.hosts.insert(task, resuming);
            }
        }
        moved
    }

    /// A host with nothing in it is closed, and its release recorded.
    fn release_host(&mut self, task: &TaskId) {
        let idle = self.world.hosts.get(task).is_some_and(|host| host.alive && host.turn.is_none() && host.outbox.is_empty());
        let state = self.state();
        let Ok(lifecycle) = state.lifecycle_of(task) else { return };
        let Some(generation) = self.generation(task).filter(|_| idle && lifecycle.can_release_host()) else { return };
        if self.run(Actor::System, Command::RecordHostReleased { task_id: task.clone(), generation }).is_ok()
            && let Some(host) = self.world.hosts.remove(task) {
            self.host_exited(task, &host);
        }
    }

    /// What the gate holds each turn it has given no slot, as it records it.
    fn record_turn_holds(&mut self) {
        let state = self.state();
        let hold = if self.world.disk_full {
            TurnHold::Disk
        } else if self.world.memory_tight {
            TurnHold::Memory
        } else {
            TurnHold::Slot
        };
        let room_held = hold != TurnHold::Slot;
        let turns = admission::waiting_turns(&state).into_iter().filter(|task| !self.permits.carried(task) && state.turn_may_be_held(task));
        let starts = state.tasks.values().filter(|task| room_held && state.starts_in_its_slot(task)).map(|task| task.id.clone());
        let holds: BTreeMap<TaskId, TurnHold> = turns.chain(starts).filter(|task| room_held || !Self::owns_slot(&state, task)).map(|task| (task, hold)).collect();
        let recorded: BTreeMap<TaskId, TurnHold> = state.tasks.values()
            .filter_map(|task| task.turn_held.map(|hold| (task.id.clone(), hold))).collect();
        if holds != recorded {
            let _ = self.run(Actor::System, Command::RecordTurnHolds { holds });
        }
    }

    /// The disk's floor pauses the nodes at work, and lets them go on once it has room, as the gate does.
    fn hold_for_disk(&mut self) -> bool {
        let state = self.state();
        let mut moved = false;
        let at = self.world.now;
        for name in TASKS {
            let task = TaskId::from(name);
            let Some(agent) = state.tasks.get(&task).filter(|task| !task.over()).and_then(|task| task.agent_id.clone()) else { continue };
            let pause = state.node_pause(&agent);
            if self.world.disk_full && pause.is_none() && state.lifecycle_of(&task).is_ok_and(|lifecycle| {
                matches!(lifecycle.activity(), alondra_domain::ActivityView::Working | alondra_domain::ActivityView::OwnWork)
            }) {
                let pause = Pause { reason: PauseReason::Disk, since: at, cut: None, turn_since: None, cleanup: PauseCleanup::Done, released: false };
                moved |= self.run(Actor::System, Command::MoveNode { agent_id: agent, event: NodeEvent::Paused { pause } }).is_ok();
            } else if !self.world.disk_full && pause.is_some_and(|pause| pause.reason == PauseReason::Disk) {
                let _ = self.run(Actor::System, Command::TellNode { task_id: task.clone(), text: "The disk has room again: carry on".into(), from_user: false, answers: None });
                moved |= self.run(Actor::System, Command::MoveNode { agent_id: agent, event: NodeEvent::Resumed }).is_ok();
            }
        }
        moved
    }

    /// What waits at the gate, in the order `admission::ordered` gives: the turns whose slot is
    /// queued, as `admission::waiting_turns` says, since the time their slot records, and the queued starts.
    fn gate_queue(&self, state: &DomainState) -> Vec<Waiting> {
        let since = |task: &TaskId| state.lifecycle_of(task).ok().and_then(|lifecycle| lifecycle.obligation()).map_or(0, |obligation| obligation.since as Millis);
        let turns = admission::waiting_turns(state).into_iter().filter(|task| !self.permits.carried(task) && !self.execution_held(state, task) && state.tasks[task].queued() && !Self::waits_for_no_slot(state, task))
            .map(|task| Waiting { priority: state.tasks[&task].priority, since: state.tasks[&task].slot.waits_since().unwrap_or(self.world.now), key: Key::Turn(task), resuming: false });
        let starts = state.tasks.values().filter(|task| !task.over() && task.state != alondra_domain_model::TaskState::WaitingDependency && !self.deferred.contains_key(&task.id))
            .filter(|task| task.stages.handover.is_none())
            .filter(|task| state.lifecycle_of(&task.id).ok().and_then(|lifecycle| lifecycle.obligation()).is_some_and(|obligation| obligation.owed == Owed::Room(Capacity::Gate))
                && !state.waits_for_turn(&task.id))
            .map(|task| Waiting { priority: task.priority, since: since(&task.id), key: Key::Task(task.id.clone()), resuming: false });
        let (mut queue, others): (Vec<Waiting>, Vec<Waiting>) = admission::ordered(turns.chain(starts).collect()).into_iter()
            .partition(|waiting| matches!(&waiting.key, Key::Task(task) if Self::owns_slot(state, task)));
        queue.extend(others);
        queue
    }

    /// The gate gives the free slots to the turns and starts that wait, by priority and then age,
    /// through the real choice (`turns_to_grant`, `decide_pacing`); the Mac and the usage limit hold
    /// the starts. Each grant is recorded in its task, after the time the gate first saw each
    /// queued turn, as `record_grants` does. A turn given a slot with no host of its own is taken
    /// over, as `admission::go_on` does.
    fn admit(&mut self) -> bool {
        let state = self.state();
        let waiting_turns = admission::waiting_turns(&state);
        self.permits.retain(|task, _| waiting_turns.contains(task)
            || state.lifecycle_of(task).is_ok_and(|lifecycle| lifecycle.resource() == Some(ResourceEvidence::Reserved)));
        drop(state);
        let mut moved = self.return_slots();
        moved |= self.carry_owners();
        moved |= self.stamp_waiting();
        let state = self.state();
        let queue = self.gate_queue(&state);
        let starts_held = self.world.memory_tight || self.world.disk_full || self.world.usage_holds();
        let working = self.at_work(&state);
        let free = self.world.slots.saturating_sub(working.len());
        let first_start = queue.iter().find(|waiting| matches!(&waiting.key, Key::Task(task) if !Self::owns_slot(&state, task) && self.unadmitted.get(task) != Some(&state.revision)));
        let turns = admission::turns_to_grant(&queue, free, !starts_held && first_start.is_some());
        let mut working = working;
        for task in &turns {
            if self.run(Actor::System, Command::GrantSlot { task_id: task.clone() }).is_err() {
                continue;
            }
            moved = true;
            self.note_given(&state, task, working.len());
            working.insert(task.clone());
            self.give_turn(task);
        }
        if starts_held {
            return moved;
        }
        for waiting in queue {
            let Key::Task(task) = waiting.key else { continue };
            let owner = Self::owns_slot(&state, &task);
            if !owner && admission::decide_pacing(working.len(), self.world.slots as u32, false, None, 0, self.world.now).is_err() {
                break;
            }
            if self.unadmitted.get(&task) == Some(&state.revision) {
                continue;
            }
            let agent = self.new_agent();
            let admitted = self.run(Actor::System, Command::AdmitExecution {
                provider: Provider::Claude, task_id: task.clone(), agent_id: agent,
                conversation: format!("conversation-{task}-{}", self.agents), instance: format!("instance-{task}-{}", self.agents),
                host: sdk_owner::HOST.into(), model: None, account: state.tasks[&task].account.clone(), leaves_limit: None,
            });
            if admitted.is_err() {
                self.unadmitted.insert(task, state.revision);
                continue;
            }
            moved = true;
            self.note_given(&state, &task, working.len());
            working.insert(task.clone());
            self.permits.give(&task, Carrier::Takeover, BTreeSet::new());
            let generation = self.generation(&task).expect("an admitted execution");
            self.replace_host(&task, generation).emit(Fact::Runtime(RuntimeObservation::ResourceAvailable));
        }
        moved
    }

    /// A task whose move was deferred starts on the account it moved to once it has something to go
    /// on with and the gate has room, as `provider_transition::start_moved` does: in progress and at
    /// work or queued, or delivered and sent back.
    fn start_moved(&mut self) -> bool {
        if self.world.memory_tight || self.world.disk_full || self.world.usage_holds() {
            return false;
        }
        let state = self.state();
        self.deferred.retain(|task, _| state.tasks.get(task).is_some_and(|held| !held.over()));
        self.refused_starts.retain(|task, _| state.tasks.get(task).is_some_and(|held| !held.over()));
        let retried: Vec<TaskId> = self.refused_starts.keys().filter(|task| state.open_start_problem(task).is_none()
            && state.last_start_problem(task).is_some_and(|card| matches!(&card.payload, InteractionPayload::Question { answer: Some(answer), .. } if answer.option_id == alondra_domain_model::START_RETRY)))
            .cloned().collect();
        for task in retried {
            let account = self.refused_starts.remove(&task).expect("listed above");
            self.deferred.insert(task, account);
        }
        let ready: Vec<(TaskId, AccountKey)> = self.deferred.iter().filter(|(task, _)| provider_transition::ready_in(&state, task).unwrap_or(false))
            .map(|(task, account)| (task.clone(), account.clone())).collect();
        let mut moved = false;
        for (task, account) in ready {
            let state = self.state();
            let working = self.at_work(&state).len();
            if working >= self.world.slots && !Self::owns_slot(&state, &task) {
                continue;
            }
            let agent = self.new_agent();
            let admitted = self.run(Actor::System, Command::AdmitExecution {
                provider: Provider::Claude, task_id: task.clone(), agent_id: agent,
                conversation: format!("conversation-{task}-{}", self.agents), instance: format!("instance-{task}-{}", self.agents),
                host: sdk_owner::HOST.into(), model: None, account: Some(account.account.clone()), leaves_limit: None,
            });
            if let Err(reason) = admitted {
                self.deferred.remove(&task);
                let selection = self.state().tasks[&task].selection.clone();
                let _ = self.run(Actor::System, Command::AbortTaskSelection { task_id: task.clone(), selection, refused: Some(MoveRefused { account: account.clone(), reason: reason.clone() }) });
                let _ = self.run(Actor::System, Command::RaiseStartProblem { task_id: task.clone(), problem: alondra_domain_model::StartProblem::MoveStartRefused { account: account.clone(), error: reason } });
                self.refused_starts.insert(task, account);
                continue;
            }
            self.deferred.remove(&task);
            self.note_given(&state, &task, working);
            self.permits.give(&task, Carrier::Takeover, BTreeSet::new());
            let generation = self.generation(&task).expect("an admitted execution");
            self.replace_host(&task, generation).emit(Fact::Runtime(RuntimeObservation::ResourceAvailable));
            moved = true;
        }
        moved
    }

    /// The engine's rule for a node's turn: one the gate does not hold goes at once, one it holds
    /// goes once the gate lets it, one it keeps back until the user answers does not go, and one that
    /// fixes a pull request the user accepted goes whatever the gate says.
    fn may_take_turn(&self, state: &DomainState, task: &alondra_domain_model::Task) -> bool {
        !state.waits_for_turn(&task.id) && !state.turn_kept_back(&task.id) || self.permits.carried(&task.id) || state.task_merge_failure(&task.id).is_some()
    }

    /// A pending input whose turn the gate gave a slot goes to the host, whose session takes it
    /// unless it ignores it.
    fn hand_inputs(&mut self) -> bool {
        let state = self.state();
        let mut waiting: Vec<(TaskPriority, Revision, TaskId)> = state.tasks.values()
            .filter(|task| state.lifecycle_of(&task.id).is_ok_and(|lifecycle| lifecycle.input_starts_turn()
                || (lifecycle.activity() == alondra_domain::ActivityView::Continuation && lifecycle.resource() == Some(ResourceEvidence::Available)
                    && !lifecycle.pending_inputs().is_empty())))
            .filter(|task| task.agent_id.as_ref().is_none_or(|agent| state.node_pause(agent).is_none()) && self.may_take_turn(&state, task))
            .filter_map(|task| Some((task.priority, state.lifecycle_of(&task.id).ok()?.obligation()?.since, task.id.clone())))
            .collect();
        waiting.sort();
        let mut moved = false;
        for (_, _, task) in waiting {
            let Ok(lifecycle) = state.lifecycle_of(&task) else { continue };
            let Some(input) = lifecycle.pending_inputs().first().map(|input| input.as_str().to_owned()) else { continue };
            let turn = self.world.id("turn");
            let now = self.world.now;
            let Some(host) = self.world.hosts.get_mut(&task).filter(|host| host.alive && host.turn.is_none() && host.offered.is_none()) else { continue };
            host.offered = Some(input.clone());
            if host.ignores {
                host.ignores = false;
                continue;
            }
            host.offered = None;
            host.turn = Some(Running { id: turn.clone(), since: now, decision: None });
            host.emit(Fact::Runtime(RuntimeObservation::TurnStarted { turn, input }));
            moved = true;
        }
        moved
    }

    /// An answer the user gave to a permission of a running turn reaches it once the gate has a
    /// slot for it, asked or not.
    fn hand_decisions(&mut self) -> bool {
        let state = self.state();
        let mut moved = false;
        for name in TASKS {
            let task = TaskId::from(name);
            let Ok(lifecycle) = state.lifecycle_of(&task) else { continue };
            if !lifecycle.answer_goes_on() || (state.waits_for_turn(&task) && !self.permits.carried(&task)) {
                continue;
            }
            let Some(generation) = lifecycle.execution().map(|stamp| stamp.generation()) else { continue };
            let Some(epoch) = self.world.hosts.get(&task).filter(|host| host.alive && host.generation == generation)
                .and_then(|host| host.turn.as_ref()?.decision) else { continue };
            if self.run(Actor::System, Command::RecordDecisionSettled { task_id: task.clone(), generation, epoch }).is_ok() {
                let now = self.world.now;
                if let Some(turn) = self.world.host(&task).and_then(|host| host.turn.as_mut()) {
                    turn.decision = None;
                    turn.since = now;
                }
                moved = true;
            }
        }
        moved
    }

    /// Claude reads what it is told while its turn runs.
    fn consume_inputs_in_turn(&mut self) -> bool {
        let state = self.state();
        let mut moved = false;
        for (task, host) in self.world.hosts.iter_mut().filter(|(_, host)| host.alive && host.turn.is_some()) {
            let Ok(lifecycle) = state.lifecycle_of(task) else { continue };
            if lifecycle.turn().is_none() || lifecycle.execution().map(|stamp| stamp.generation()) != Some(host.generation) {
                continue;
            }
            for input in lifecycle.pending_inputs().into_iter().map(|input| input.as_str().to_owned()) {
                if host.read.insert(input.clone()) {
                    host.emit(Fact::Runtime(RuntimeObservation::InputConsumed { input }));
                    moved = true;
                }
            }
        }
        moved
    }

    /// The closer stops what a closing task still runs and records that nothing of it is left.
    fn close_ending(&mut self) -> bool {
        let state = self.state();
        let mut moved = false;
        for name in TASKS {
            let task = TaskId::from(name);
            if state.tasks[&task].state.terminal() || state.lifecycle_of(&task).ok().and_then(|lifecycle| lifecycle.obligation()).is_none_or(|obligation| obligation.owed != Owed::Close) {
                continue;
            }
            if let Some(host) = self.world.hosts.remove(&task) {
                if host.alive && self.generation(&task) == Some(host.generation) {
                    let _ = self.run(Actor::System, Command::RecordHostEnded { task_id: task.clone(), generation: host.generation, resumes: false, ended_work: vec![], by_alondra: true, end: None });
                }
                self.host_exited(&task, &host);
            }
            let revision = self.revision();
            let agent = self.agent(&task);
            let _ = self.run(Actor::System, Command::RecordNodeEnd { task_id: task.clone(), end: NodeEnd::Closed, agent_id: agent });
            let _ = self.run(Actor::System, Command::RecordTaskCleanup { task_id: task.clone() });
            moved |= self.revision() != revision;
        }
        moved
    }

    /// The orchestrator, while it answers and the usage limit lets it, settles what it is asked.
    fn orchestrate(&mut self) -> bool {
        let mut moved = self.hand_replans();
        if !self.world.orchestrator_answers || self.world.usage_holds() {
            return moved;
        }
        moved |= self.replan();
        for (task, card) in self.orchestrator_cards() {
            moved |= self.answer_for_the_orchestrator(&task, &card, "Go on with your task.");
        }
        moved
    }

    /// What Alondra hands the orchestrator when it rests: what it still has to re-plan.
    fn hand_replans(&mut self) -> bool {
        let revision = self.revision();
        let state = self.state();
        for step in orchestrator_inbox::replans(&state, self.rests) {
            self.carry_out(&step);
        }
        self.revision() != revision
    }

    /// The orchestrator re-plans a task that waits for a cancelled one: the first and the last
    /// task are let start without it, the others cancelled, each with its reason.
    fn replan(&mut self) -> bool {
        let state = self.state();
        let waiting: Vec<TaskId> = state.tasks.keys()
            .filter(|task| state.obligation_of(task).is_some_and(|obligation| obligation.owed == Owed::Replan)).cloned().collect();
        let mut moved = false;
        for task in waiting {
            let orchestrator = Actor::Orchestrator { generation: 0 };
            let revision = self.revision();
            if TASKS.iter().position(|id| *id == task.0).is_some_and(|index| index % 2 == 0) {
                let _ = self.run(orchestrator, Command::SetDependencies { task_id: task.clone(), dependencies: BTreeSet::new(), stack: None, reason: None });
            } else {
                let _ = self.run(orchestrator, Command::CancelTask { task_id: task.clone(), reason: None });
            }
            moved |= self.revision() != revision;
        }
        moved
    }

    fn orchestrator_cards(&self) -> Vec<(TaskId, InteractionId)> {
        let state = self.state();
        state.interactions.values().filter(|card| card.recipient == Recipient::Orchestrator && state.open(card))
            .filter_map(|card| match &card.scope {
                Scope::Task { task_id } => Some((task_id.clone(), card.id.clone())),
                _ => None,
            })
            .collect()
    }

    fn answer_for_the_orchestrator(&mut self, task: &TaskId, card: &InteractionId, text: &str) -> bool {
        let state = self.state();
        let Some(interaction) = state.interactions.get(card) else { return false };
        let orchestrator = Actor::Orchestrator { generation: 0 };
        if is_stall_case(interaction) {
            if state.tasks.get(task).is_some_and(|task| task.stalls > STALL_ATTEMPTS) {
                return false;
            }
            let outcome = StallOutcome::Instruct { text: text.into() };
            let settled = self.run(orchestrator, Command::SettleStall { case_id: card.clone(), task_id: task.clone(), outcome });
            if settled.is_ok() {
                self.progress(task);
            }
            return settled.is_ok();
        }
        let option = match &interaction.payload {
            InteractionPayload::Question { options, .. } | InteractionPayload::ActionRequest { options, .. } => options.first().map(|option| option.id.clone()),
            _ => None,
        };
        let Some(option_id) = option else { return false };
        let inputs = BTreeMap::from([(alondra_domain_model::ANSWER_TEXT.to_owned(), alondra_domain_model::InputValue::Text(text.into()))]);
        let answered = self.run(orchestrator, Command::AnswerQuestion { attachments: vec![], interaction_id: card.clone(), option_id, inputs }).is_ok();
        if answered {
            self.progress(task);
        }
        answered
    }

    /// A close accepted leaves the task ending, ended, or delivered to the user.
    fn judge_close(&mut self, task: &TaskId, what: &str) {
        let state = self.state();
        let phase = state.lifecycle_of(task).map(|lifecycle| lifecycle.phase());
        if !state.tasks[task].over() && !matches!(phase, Ok(alondra_domain::TaskPhase::Delivered)) {
            self.seen.close_left_running.push(format!("{what} of {task} left it {phase:?}"));
        }
    }

    fn hand_a_command(&mut self, task: &TaskId, node: Actor) {
        let run = self.world.id("run");
        let commands = vec![CommandToRun { arguments: ["make", "test"].map(str::to_owned).to_vec(), time_limit_minutes: None }];
        let _ = self.run(node, Command::RunCommands { task_id: task.clone(), interaction_id: run, commands });
    }

    /// The commands that wait start once their task owns a slot or the gate gives it one, as
    /// `Admission::may_run_commands` says.
    fn start_commands(&mut self) -> bool {
        let state = self.state();
        let at_ms = i64::try_from(self.world.now).unwrap_or_default();
        let mut moved = false;
        for task in state.tasks.values().filter(|task| !task.over()) {
            let given = task.owns_slot() || self.permits.carried(&task.id) && !state.goes_on_without_a_slot(&task.id);
            if state.governed(task) && !given {
                continue;
            }
            for run in task.command_runs.iter().filter(|run| run.commands[0].waits_to_start()) {
                if self.run(Actor::System, Command::RecordCommandStarted { task_id: task.id.clone(), run: run.id.clone(), index: 0, boot: "boot-1".into(), at_ms }).is_ok() {
                    self.world.commands.entry(task.id.clone()).or_default().push_back(run.id.clone());
                    moved = true;
                }
            }
        }
        moved
    }

    /// The running turn does what the script says next and ends, unless it waits on a decision.
    fn end_turn(&mut self, task: &TaskId) {
        let Some(running) = self.world.hosts.get(task).filter(|host| host.alive).and_then(|host| host.turn.clone()) else { return };
        if running.decision.is_some() {
            return;
        }
        let Some(agent) = self.agent(task) else { return };
        let generation = self.world.hosts[task].generation;
        let node = Actor::Agent { agent_id: agent };
        let turn = self.world.next_turn(task);
        if !matches!(turn, Turn::Empty | Turn::Failed) {
            self.progress(task);
        }
        if matches!(turn, Turn::RunCommands | Turn::RunCommandsAndAsk) {
            self.hand_a_command(task, node.clone());
        }
        match turn {
            Turn::Deliver | Turn::DeliverPr => {
                let id = self.world.id("delivery");
                let targets = if turn == Turn::DeliverPr { self.pr_targets(task) } else { None }.unwrap_or_else(text_targets);
                let _ = self.run(node, Command::PresentResult {
                    attachments: vec![], task_id: task.clone(), interaction_id: id.into(), body: "Done".into(), is_final: true, nothing_to_review: false,
                    card: CardSpec::delivery("Review the result", &targets, true), targets, checklist: vec![],
                });
            }
            Turn::OpenPr => self.open_a_pr(task, node),
            Turn::DeliverLeavingWork => {
                self.approve_plan(task, &node);
                self.open_a_pr(task, node.clone());
                let _ = self.run(node.clone(), Command::DeclarePostMergeWork { task_id: task.clone(), reason: Some("Publish it".into()), waits_for: vec![] });
                if let Some(targets) = self.pr_targets(task) {
                    self.deliver_with_proof(task, node, targets, PLAN_POINTS - 1);
                }
            }
            Turn::FinishWork => {
                let targets = self.pr_targets(task).unwrap_or_else(text_targets);
                self.deliver_with_proof(task, node.clone(), targets, PLAN_POINTS);
                let _ = self.run(node, Command::DeclarePostMergeWork { task_id: task.clone(), reason: None, waits_for: vec![] });
            }
            Turn::AskUser | Turn::RunCommandsAndAsk | Turn::AskOrchestrator => {
                let recipient = if turn == Turn::AskOrchestrator { Recipient::Orchestrator } else { Recipient::User };
                let id = self.world.id("question");
                let _ = self.run(node, Command::AskQuestion {
                    attachments: vec![], interaction_id: id.into(), scope: scope(task), recipient, body: "Which way?".into(), blocking: true,
                    options: yes_no(), card: CardSpec::question("Which way?", &yes_no()),
                });
            }
            Turn::AskPermission => {
                let epoch = self.world.id("epoch").trim_start_matches("epoch-").parse().expect("a number");
                let body = "Run the build";
                let asked = self.run(Actor::System, Command::RecordDecisionRequest {
                    task_id: task.clone(), generation, epoch, hold: Hold::Permission, tool: Some("Bash".into()),
                    input: serde_json::json!({ "command": "make build" }), mcp_server: None,
                    prompt: DecisionPrompt::Card { body: body.into(), options: Hold::Permission.options_offering(true), card: CardSpec::new(CardKind::Authorize, body) },
                });
                if asked.is_ok() {
                    if let Some(turn) = self.world.host(task).and_then(|host| host.turn.as_mut()) { turn.decision = Some(epoch); }
                    return;
                }
            }
            Turn::Background => {
                let work = self.world.id("work");
                let now = self.world.now;
                let host = self.world.host(task).expect("the host");
                host.emit(Fact::Runtime(RuntimeObservation::WorkStarted { turn: running.id.clone(), work: work.clone() }));
                host.work.push(Work { id: work, since: now, notifies: true });
            }
            Turn::WaitForTasks => {
                let at = TASKS.iter().position(|id| *id == task.0).unwrap_or_default();
                let other = TaskId::from(TASKS[(at + 1) % TASKS.len()]);
                let _ = self.run(node, Command::WaitForTasks { task_id: task.clone(), tasks: BTreeSet::from([other]) });
            }
            Turn::NextStep => {
                if self.next_step(task, node, generation) {
                    return;
                }
            }
            Turn::Empty | Turn::Failed | Turn::RunCommands => {}
        }
        let host = self.world.host(task).expect("the host");
        host.turn = None;
        host.emit(if turn == Turn::Failed { Fact::TurnFailed(running.id) } else { Fact::TurnEnded(running.id) });
    }

    fn open_a_pr(&mut self, task: &TaskId, node: Actor) {
        if self.pr_targets(task).is_none() {
            let number = self.world.id("pr").trim_start_matches("pr-").parse().expect("a number");
            let _ = self.run(node, Command::RegisterPr {
                task_id: task.clone(), pr_id: format!("github.com/acme/app#{number}").into(), host: "github.com".into(), repository: "acme/app".into(), number,
                head: PR_HEAD.into(), base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None
            });
        }
    }

    /// The user approves the plan the node of `task` presents, once.
    fn approve_plan(&mut self, task: &TaskId, node: &Actor) {
        let Actor::Agent { agent_id } = node else { return };
        if self.state().checklists.contains_key(task) {
            return;
        }
        let id = InteractionId::from(self.world.id("plan"));
        let body = (1..=PLAN_POINTS).map(|point| format!("- [ ] Point {point}\n")).collect::<String>();
        let _ = self.run(Actor::System, Command::HoldHook {
            interaction_id: id.clone(), task_id: task.clone(), agent_id: agent_id.clone(), hold: Hold::Plan, options: Hold::Plan.options(),
            card: CardSpec::new(CardKind::Review, "The plan").content(ContentKind::Plan, body.clone()), body,
        });
        let _ = self.run(Actor::User { user_id: "u".into() }, Command::AnswerQuestion {
            attachments: vec![], interaction_id: id, option_id: Hold::APPROVE.into(), inputs: BTreeMap::new(),
        });
    }

    /// The node of `task` delivers `targets` with proof of the first `proved` points of its plan.
    fn deliver_with_proof(&mut self, task: &TaskId, node: Actor, targets: Vec<DeliveryTarget>, proved: usize) {
        let id = self.world.id("delivery");
        let points = self.state().checklists.get(task).map_or(0, |plan| plan.items.len().min(proved));
        let checklist = (1..=points).map(|point| ChecklistMark {
            item: point.to_string(), evidence: vec![Evidence { kind: EvidenceKind::Commit, value: PR_HEAD.into(), detail: None }],
        }).collect();
        let _ = self.run(node, Command::PresentResult {
            attachments: vec![], task_id: task.clone(), interaction_id: id.into(), body: "Done".into(), is_final: true, nothing_to_review: false,
            card: CardSpec::delivery("Review the result", &targets, true), targets, checklist,
        });
    }

    /// What the role of the node of `task` does next. True when its turn waits for the user on its plan.
    fn next_step(&mut self, task: &TaskId, node: Actor, generation: u64) -> bool {
        let state = self.state();
        let held = &state.tasks[task];
        let role = held.stages.role();
        if role == Some(ExecutionRole::Validator) {
            let round = held.validation.current().map(|round| round.items.clone()).unwrap_or_default();
            for item in round {
                let _ = self.run(node.clone(), Command::RecordValidation {
                    task_id: task.clone(), subject: item.subject, check: item.kind, verdict: ValidationVerdict::Met, reasoning: None, nearest_wrong: None,
                    output: Some("12 passed".into()), evidence: vec![], inputs: item.inputs, listed: None, head: None,
                });
            }
            let _ = self.run(node, Command::EndValidation { task_id: task.clone(), findings: "The amount is never checked".into() });
            return false;
        }
        if role != Some(ExecutionRole::Implementer) && held.specs.approved.is_none() {
            return self.plan_with_specs(task, node, generation);
        }
        if role == Some(ExecutionRole::Author) {
            return false;
        }
        if self.pr_targets(task).is_none() {
            self.open_a_pr(task, node);
        } else if role.is_some() {
            let inputs = self.world.id("inputs");
            let _ = self.run(node, Command::ReadyForValidation {
                pull_request: None, task_id: task.clone(), head: PR_HEAD.into(), items: vec![ValidationItem { subject: "billing/unit".into(), kind: ValidationKind::Suite, inputs }], scope: vec![], unpassed: vec![], own_decisions: None, language: None
            });
        }
        false
    }

    fn plan_with_specs(&mut self, task: &TaskId, node: Actor, generation: u64) -> bool {
        let files = vec![SpecFile::of(SPEC_PATH.into(), Some(SPEC.into()))];
        let _ = self.run(node, Command::ProposeSpecs { task_id: task.clone(), level: SpecLevel::Light, files, check: SpecCheck { mode: SpecMode::Committed, ..Default::default() }, summary: Some(alondra_domain_model::spec_summary::SpecSummary::plain("Refunds give back what is left")) });
        let epoch = self.world.id("epoch").trim_start_matches("epoch-").parse().expect("a number");
        let body = "# Plan\n\n- [ ] Refund part of an order";
        let asked = self.run(Actor::System, Command::RecordDecisionRequest {
            task_id: task.clone(), generation, epoch, hold: Hold::Plan, tool: Some("plan".into()), input: serde_json::json!({}), mcp_server: None,
            prompt: DecisionPrompt::Card { body: body.into(), options: Hold::Plan.options_offering(false), card: CardSpec::new(CardKind::Review, "Review the plan").content(ContentKind::Plan, body) },
        });
        if asked.is_ok()
            && let Some(turn) = self.world.host(task).and_then(|host| host.turn.as_mut()) {
            turn.decision = Some(epoch);
            return true;
        }
        false
    }

    /// The writer of approved specs writes what each task between turns is owed, or records why it
    /// could not, as `spec_writes::write_owed` does.
    fn write_specs(&mut self) -> bool {
        let state = self.state();
        let mut moved = false;
        for task in state.tasks.values().filter(|task| !task.over() && !task.specs.due().is_empty()) {
            let rests = state.lifecycle_of(&task.id).is_ok_and(|lifecycle| lifecycle.turn().is_none() && !matches!(lifecycle.activity(), alondra_domain::ActivityView::Working | alondra_domain::ActivityView::OwnWork));
            if !rests || self.world.hosts.get(&task.id).is_some_and(|host| host.turn.is_some()) {
                continue;
            }
            let command = if !self.world.specs_fail {
                let written = task.specs.due().iter().map(|(path, content)| (path.clone(), specs::fingerprint(content.as_ref()))).collect();
                Command::RecordSpecsWritten { task_id: task.id.clone(), written }
            } else if task.specs.write_failure.is_none() {
                Command::RecordSpecsUnwritten { task_id: task.id.clone(), reason: "No space left on device".into() }
            } else {
                continue;
            };
            moved |= self.run(Actor::System, command).is_ok();
        }
        moved
    }

    /// A task in stages changes its agent: the change begins once its specs are written, ends the
    /// host it leaves between turns, and starts the next role once the gate has room, as
    /// `provider_transition::pass` does.
    fn change_roles(&mut self) -> bool {
        let state = self.state();
        let mut moved = false;
        for (task, handover) in state.tasks.values().filter(|task| !task.over()).filter_map(|task| Some((task, task.stages.handover.as_ref()?))) {
            let id = &task.id;
            if handover.due() {
                let Some(expected_selection) = state.task_selection_stamp(id).filter(|_| !task.specs.being_written()) else { continue };
                let model = ModelSelection { model: ModelKey { provider: Provider::Claude, model: "opus".into() }, reasoning_effort: None, catalog_revision: format!("{}-opus", ACCOUNTS[0]) };
                let pending = PendingTaskSelection { account: task.account_key(), model, reason: "The next role takes the task over".into() };
                let transition = self.world.id("stage");
                moved |= self.run(Actor::System, Command::BeginStageHandover { task_id: id.clone(), expected_selection, transition, pending, trial_arm: None }).is_ok();
                continue;
            }
            if handover.transition.is_none() || self.world.hosts.get(id).is_some_and(|host| host.runs() || !host.outbox.is_empty()) {
                continue;
            }
            if let Some(host) = self.world.hosts.remove(id) {
                if self.state().lifecycle_of(id).is_ok_and(|lifecycle| lifecycle.resource() != Some(ResourceEvidence::Released)) {
                    let _ = self.run(Actor::System, Command::RecordHostEnded { task_id: id.clone(), generation: host.generation, resumes: false, ended_work: vec![], by_alondra: true, end: None });
                }
                self.host_exited(id, &host);
                moved = true;
            }
            let state = self.state();
            let working = self.at_work(&state).len();
            let no_room = working >= self.world.slots && !Self::owns_slot(&state, id);
            if no_room || self.world.memory_tight || self.world.disk_full || self.world.usage_holds() || self.unadmitted.get(id) == Some(&state.revision) {
                continue;
            }
            let agent = self.new_agent();
            let admitted = self.run(Actor::System, Command::AdmitExecution {
                provider: Provider::Claude, task_id: id.clone(), agent_id: agent,
                conversation: format!("conversation-{id}-{}", self.agents), instance: format!("instance-{id}-{}", self.agents),
                host: sdk_owner::HOST.into(), model: None, account: state.tasks[id].account.clone(), leaves_limit: None,
            });
            if admitted.is_err() {
                self.unadmitted.insert(id.clone(), self.revision());
                continue;
            }
            let selection = self.state().tasks[id].selection.clone();
            let _ = self.run(Actor::System, Command::AbortTaskSelection { task_id: id.clone(), selection, refused: None });
            self.note_given(&state, id, working);
            self.permits.give(&id, Carrier::Takeover, BTreeSet::new());
            let generation = self.generation(id).expect("an admitted execution");
            self.replace_host(id, generation).emit(Fact::Runtime(RuntimeObservation::ResourceAvailable));
            moved = true;
        }
        moved
    }

    /// The oldest command Alondra runs for `task` ends well.
    fn end_command(&mut self, task: &TaskId) {
        let Some(run) = self.world.commands.get_mut(task).and_then(VecDeque::pop_front) else { return };
        let end = CommandEnd::Exited { code: 0, millis: 60_000, tail: "ok".into(), output: String::new() };
        let _ = self.run(Actor::System, Command::RecordCommandEnded { task_id: task.clone(), run, index: 0, end });
    }

    /// Work the session left running ends; the session opens a turn to take it up when it says so.
    fn end_work(&mut self, task: &TaskId, notifies: Option<bool>) {
        let continuation = self.world.id("continuation");
        let turn = self.world.id("turn");
        let now = self.world.now;
        let Some(host) = self.world.host(task).filter(|host| host.alive && !host.work.is_empty()) else { return };
        let work = host.work.remove(0);
        host.emit(Fact::Runtime(RuntimeObservation::WorkEnded { work: work.id, continuation: continuation.clone() }));
        if !notifies.unwrap_or(work.notifies) {
            if host.turn.is_none() {
                host.emit(Fact::Idle);
            }
            return;
        }
        if host.turn.is_some() {
            host.emit(Fact::Runtime(RuntimeObservation::WorkContinued { continuation }));
        } else {
            host.emit(Fact::Runtime(RuntimeObservation::TurnResumed { turn: turn.clone(), continuation }));
            host.turn = Some(Running { id: turn, since: now, decision: None });
        }
    }

    fn user(&mut self, act: UserAct, task: &TaskId) {
        let user = Actor::User { user_id: "u".into() };
        self.progress(task);
        let at = self.world.now;
        match act {
            UserAct::Answer => {
                let Some((card, option_id)) = self.card_to_answer(task) else { return };
                if self.run(user, Command::AnswerQuestion { attachments: vec![], interaction_id: card.clone(), option_id: option_id.clone(), inputs: BTreeMap::new() }).is_ok() {
                    self.answered.insert(task.clone(), (card, option_id));
                }
            }
            UserAct::AnswerAgain => {
                let Some((card, chosen)) = self.answered.get(task).cloned() else { return };
                let options: Vec<String> = match self.state().interactions.get(&card).map(|card| &card.payload) {
                    Some(InteractionPayload::Question { options, .. } | InteractionPayload::ActionRequest { options, .. }) => options.iter().map(|option| option.id.clone()).collect(),
                    _ => return,
                };
                let option_id = options.into_iter().find(|option| *option != chosen).unwrap_or(chosen);
                let before = self.state();
                if self.run(user, Command::AnswerQuestion { attachments: vec![], interaction_id: card.clone(), option_id: option_id.clone(), inputs: BTreeMap::new() }).is_ok()
                    && *self.state() != *before
                {
                    self.seen.stale_answers.push(format!("{task}: {card} answered {option_id} after its answer"));
                }
            }
            UserAct::Tell => {
                if self.run(Actor::System, Command::TellNode { task_id: task.clone(), text: "Also check the docs".into(), from_user: true, answers: None }).is_ok() {
                    self.take_if_unowned(task);
                }
            }
            UserAct::Pause => {
                let Some(agent) = self.agent(task) else { return };
                let pause = Pause { reason: PauseReason::ByUser, since: at, cut: None, turn_since: None, cleanup: PauseCleanup::Done, released: false };
                if self.run(Actor::System, Command::MoveNode { agent_id: agent, event: NodeEvent::Paused { pause } }).is_ok()
                    && let Some(host) = self.world.host(task).filter(|host| host.alive)
                    && let Some(turn) = host.turn.take() {
                    host.emit(Fact::TurnEnded(turn.id));
                }
            }
            UserAct::Resume => {
                let state = self.state();
                let Some(card) = state.lifecycle_of(task).ok().and_then(|lifecycle| lifecycle.cards().into_iter()
                    .find(|(_, reason)| *reason == alondra_domain::WaitReason::Pause).map(|(card, _)| card.clone())) else { return };
                let _ = self.run(user, Command::AnswerQuestion { attachments: vec![], interaction_id: card, option_id: NODE_PAUSE_RESUME.into(), inputs: BTreeMap::new() });
            }
            UserAct::Cancel => {
                if self.run(user, Command::CancelTask { task_id: task.clone(), reason: None}).is_ok() {
                    self.judge_close(task, "the user's cancel");
                }
            }
            UserAct::Move => self.move_task(task),
            UserAct::Accept => {
                let Some((delivery, targets)) = self.delivery_of(task) else { return };
                let _ = self.run(user, Command::AcceptDelivery { presentation_id: delivery, targets });
            }
            UserAct::Prioritize => {
                let _ = self.run(user, Command::SetPriority { task_id: task.clone(), priority: TaskPriority::High });
            }
            UserAct::Return => {
                let Some((delivery, targets)) = self.delivery_of(task) else { return };
                let _ = self.run(user, Command::SubmitFeedback {
                    attachments: vec![], presentation_id: delivery, targets, body: "Do it again".into(),
                    instruction: Instruction::Changes, merge_failure: None,
                });
            }
        }
    }

    /// The user moves the task to the other account, and the move runs as `provider_transition`
    /// does: a task that ended aborts it; otherwise the end of the source's host is recorded, closed at rest or not, and the task starts
    /// on the new account if it has something to go on with, or the move is deferred to its next start.
    fn move_task(&mut self, task: &TaskId) {
        let state = self.state();
        let Some(held) = state.tasks.get(task) else { return };
        let target = ACCOUNTS.into_iter().map(|id| AccountKey::new(Provider::Claude, AccountId::parse(id).expect("an account id")))
            .find(|account| *account != held.account_key()).expect("another account");
        let Some(expected_selection) = state.task_selection_stamp(task) else { return };
        let user = Actor::User { user_id: "u".into() };
        if self.run(user, Command::MoveTask { task_id: task.clone(), expected_selection, account: target.clone() }).is_err() {
            return;
        }
        let state = self.state();
        let held = &state.tasks[task];
        if held.pending_selection.is_none() {
            return;
        }
        let Ok(lifecycle) = state.lifecycle_of(task) else { return };
        if matches!(lifecycle.phase(), TaskPhase::Finishing | TaskPhase::Completed | TaskPhase::Cancelled) {
            let refused = MoveRefused { account: target, reason: "The task ended".into() };
            let _ = self.run(Actor::System, Command::AbortTaskSelection { task_id: task.clone(), selection: held.selection.clone(), refused: Some(refused) });
            return;
        }
        let host = self.world.hosts.remove(task);
        let ends = self.generation(task).filter(|generation| host.as_ref().is_none_or(|host| host.generation == *generation))
            .filter(|_| self.state().lifecycle_of(task).is_ok_and(|lifecycle| lifecycle.resource() != Some(ResourceEvidence::Released)));
        if let Some(generation) = ends {
            let _ = self.run(Actor::System, Command::RecordHostEnded { task_id: task.clone(), generation, resumes: false, ended_work: vec![], by_alondra: true, end: None });
        }
        if let Some(host) = host {
            self.host_exited(task, &host);
            self.world.retired.push((task.clone(), host));
        }
        let start = provider_transition::move_start(&self.state(), task).ok();
        let moved = if start == Some(MoveStart::Start) {
            let agent = self.new_agent();
            self.run(Actor::System, Command::AdmitExecution {
                provider: Provider::Claude, task_id: task.clone(), agent_id: agent,
                conversation: format!("conversation-{task}-{}", self.agents), instance: format!("instance-{task}-{}", self.agents),
                host: sdk_owner::HOST.into(), model: None, account: Some(target.account.clone()), leaves_limit: None,
            })
        } else if start == Some(MoveStart::Defer) {
            self.run(Actor::System, Command::DeferTaskMove { task_id: task.clone(), account: target.clone() })
        } else {
            return;
        };
        match moved {
            Ok(_) if start == Some(MoveStart::Start) => {
                if let Some(selection) = self.state().tasks[task].selection.clone() {
                    let _ = self.run(Actor::System, Command::RecordTaskSelection { task_id: task.clone(), selection, pending: None });
                }
                let generation = self.generation(task).expect("an admitted execution");
                self.replace_host(task, generation).emit(Fact::Runtime(RuntimeObservation::ResourceAvailable));
            }
            Ok(_) => {
                self.deferred.insert(task.clone(), target);
            }
            Err(reason) => {
                let selection = self.state().tasks[task].selection.clone();
                let _ = self.run(Actor::System, Command::AbortTaskSelection { task_id: task.clone(), selection, refused: Some(MoveRefused { account: target, reason }) });
            }
        }
    }

    /// The delivery `task` presents, and the targets it delivers.
    fn delivery_of(&self, task: &TaskId) -> Option<(InteractionId, Vec<DeliveryTarget>)> {
        let state = self.state();
        let delivery = state.tasks[task].final_presentation.clone()?;
        match &state.interactions.get(&delivery)?.payload {
            InteractionPayload::Delivery { targets, .. } => Some((delivery, targets.clone())),
            _ => None,
        }
    }

    /// The pull request `task` opened, as a delivery target.
    fn pr_targets(&self, task: &TaskId) -> Option<Vec<DeliveryTarget>> {
        let state = self.state();
        let pr = state.pull_requests.values().find(|pr| pr.task_id == *task && pr.state == PrState::Open)?;
        Some(vec![DeliveryTarget::PullRequest { pr_id: pr.id.clone(), head: pr.head.clone() }])
    }

    fn open_pr(&self, task: &TaskId) -> Option<PrId> {
        self.state().pull_requests.values().find(|pr| pr.task_id == *task && pr.state == PrState::Open).map(|pr| pr.id.clone())
    }

    /// The daemon reads the checks of every open pull request and records what changed, as
    /// `domain_github::note_checks` does.
    fn read_checks(&mut self) -> bool {
        let state = self.state();
        let open: Vec<(PrId, String)> = state.pull_requests.values().filter(|pr| pr.is_tracked() && pr.state == PrState::Open).map(|pr| (pr.id.clone(), pr.head.clone())).collect();
        let mut moved = false;
        for (pr_id, head) in open {
            let run = match self.world.checks.get(&pr_id) {
                None => ChecksRun::Running,
                Some(failed) => ChecksRun::Finished { failed: failed.then(|| "lint".to_owned()).into_iter().collect(), optional: vec![] },
            };
            if state.pr_checks.get(&pr_id).is_some_and(|known| known.head == head && known.run == run) {
                continue;
            }
            let finished = run != ChecksRun::Running;
            if self.run(Actor::System, Command::ObservePrChecks { pr_id: pr_id.clone(), head, run }).is_ok() {
                *self.seen.finishes.entry(pr_id).or_default() += usize::from(finished);
                moved = true;
            }
        }
        moved
    }

    /// GitHub answers which pull request each new record is and that it can merge, as the daemon's
    /// first read of it records: until then Alondra refuses to accept or merge it.
    fn read_pull_requests(&mut self) -> bool {
        let state = self.state();
        let unread: Vec<(PrId, String, u64)> = state.pull_requests.values().filter(|pr| pr.is_tracked() && pr.identity.is_unverified())
            .map(|pr| (pr.id.clone(), pr.repository.clone(), pr.number)).collect();
        let mut moved = false;
        for (pr_id, repository, number) in unread {
            moved |= self.run(Actor::System, Command::ObservePrAddress {
                pr_id, read: PrRead::Address { repository: repository.clone() }, read_started_at: self.world.now,
                verdict: PrAddressVerdict::Confirmed {
                    key: ProviderPrKey(number.to_string()), locator: ProviderLocator(format!("PR_{number}")), current_repository: repository, branch: None,
                },
            }).is_ok();
        }
        let state = self.state();
        let unjudged: Vec<(PrId, String)> = state.pull_requests.values()
            .filter(|pr| pr.is_tracked() && pr.state == PrState::Open)
            .filter(|pr| state.merge_verdicts.get(&pr.id).is_none_or(|observed| observed.head != pr.head))
            .map(|pr| (pr.id.clone(), pr.head.clone())).collect();
        for (pr_id, head) in unjudged {
            moved |= self.run(Actor::System, Command::ObserveMergeVerdict { pr_id, head, verdict: MergeVerdict::mergeable() }).is_ok();
        }
        moved
    }

    /// GitHub merges what the user authorized: the merge is claimed, confirmed and observed.
    fn merge_authorized(&mut self) -> bool {
        let state = self.state();
        let due: Vec<(AuthorizationId, PrId, String)> = state.merge_authorizations.values()
            .filter(|authorization| authorization.valid && authorization.attempt == MergeAttemptState::Unclaimed)
            .filter(|authorization| state.pull_requests.get(&authorization.pr_id).is_some_and(|pr| pr.state == PrState::Open))
            .map(|authorization| (authorization.id.clone(), authorization.pr_id.clone(), authorization.head.clone())).collect();
        let mut moved = false;
        for (authorization, pr, head) in due {
            let claimed = self.run(Actor::System, Command::ClaimMergeAuthorization {
                authorization_id: authorization.clone(), remote_head: head.clone(), remote_base: "main".into(), base_verified: true,
            });
            if claimed.is_err() {
                continue;
            }
            let _ = self.run(Actor::System, Command::ObserveMergeAttempt { authorization_id: authorization, state: MergeAttemptState::Confirmed });
            let _ = self.run(Actor::System, Command::ObservePrState { pr_id: pr, head: head.clone(), base: "main".into(), state: PrState::Merged, merged_head: Some(head) });
            moved = true;
        }
        moved
    }

    /// The first card of `task` the inbox lists for the user to answer, and its first option.
    fn card_to_answer(&self, task: &TaskId) -> Option<(InteractionId, String)> {
        let state = self.state();
        let index = ReadIndex::build(&state);
        let reading = index.task(task)?;
        reading.waiting.iter().filter(|card| state.tasks[task].final_presentation.as_ref() != Some(*card)).find_map(|card| {
            match &state.interactions.get(card)?.payload {
                InteractionPayload::Question { options, answer: None } | InteractionPayload::ActionRequest { options, answer: None } => {
                    Some((card.clone(), options.first()?.id.clone()))
                }
                _ => None,
            }
        })
    }

    /// One pass of the clock: what is past its deadline and the real watch enforces.
    fn clock(&mut self) {
        let state = self.state();
        let now = self.world.now;
        if now - self.last_rest >= 10 * MINUTE {
            self.last_rest = now;
            self.rests += 1;
            if !self.world.usage_holds() {
                self.by_the_clock(|machine| machine.turn_ended());
            }
        }
        let obligations: BTreeMap<TaskId, (Revision, Owed)> = state.tasks.keys()
            .filter_map(|task| Some((task.clone(), state.obligation_of(task).map(|obligation| (obligation.since, obligation.owed))?)))
            .collect();
        let rearmed: Vec<TaskId> = self.owing.iter().filter(|(task, (since, owed, _))| {
            obligations.get(*task).is_some_and(|(now_since, now_owed)| now_since != since && now_owed == owed)
        }).map(|(task, _)| task.clone()).collect();
        self.owing.retain(|task, (since, owed, _)| obligations.get(task) == Some(&(*since, *owed)));
        for task in rearmed {
            let rearms = self.rearms.entry(task.clone()).or_default();
            *rearms += 1;
            let rearms = *rearms;
            self.seen.most_rearms = self.seen.most_rearms.max(rearms);
            if rearms > 3 && self.seen.excess.is_none() {
                let start = self.trace.len().saturating_sub(60);
                self.seen.excess = Some(format!("{task} re-armed {rearms} times:\n{}", self.trace[start..].join("\n")));
            }
        }
        for (task, (since, owed)) in obligations {
            self.owing.entry(task).or_insert((since, owed, now));
        }
        let late = self.watch.step(&state, &Turns { state: &state, permits: &self.permits, usage_holds: self.world.usage_holds(), alive: self.world.hosts.iter().filter(|(_, host)| host.alive).map(|(task, _)| task.clone()).collect() }, now);
        for (task, action) in self.watch.enforce(&late, now) {
            self.by_the_clock(|machine| machine.apply(&task, action));
        }
    }

    /// Runs what a pass of the clock does, noting every card for the user it opens.
    fn by_the_clock(&mut self, act: impl FnOnce(&mut Self)) {
        let before = self.open_user_cards();
        act(self);
        let state = self.state();
        let opened: Vec<InteractionId> = self.open_user_cards().difference(&before).filter(|card| state.interactions[*card].card.kind != CardKind::Review).cloned().collect();
        self.seen.clock_cards.extend(opened);
    }

    /// A turn of the orchestrator ended handled with nothing waiting for it: what it owes the nodes
    /// goes back to it once, then Alondra settles it (`orchestrator_inbox::owed`). The model's
    /// orchestrator rests every ten minutes of its clock; the rule itself reads no clock.
    fn turn_ended(&mut self) {
        let state = self.state();
        // The model's orchestrator reads every message of the turn that rests.
        for step in orchestrator_inbox::owed(&state, &|_| true) {
            self.carry_out(&step);
        }
    }

    /// What `obligation_watch::apply` does for `action`, through the commands `sdk_owner::untaken`
    /// stages and the owner's requeue.
    fn apply(&mut self, task: &TaskId, action: obligation_watch::Action) {
        let Some(generation) = self.generation(task) else { return };
        match action {
            obligation_watch::Action::Requeue => {
                let ended = self.run(Actor::System, Command::RecordHostEnded {
                    task_id: task.clone(), generation, resumes: true, ended_work: vec![], by_alondra: true, end: None
                });
                if ended.is_ok() {
                    self.progress(task);
                    self.replace_host(task, generation);
                }
            }
        }
    }

    /// What `orchestrator_inbox::carry_out` does with a step of what the orchestrator owes the
    /// nodes: the command `orchestrator_inbox::command_of` gives it.
    fn carry_out(&mut self, step: &orchestrator_inbox::Step) {
        use orchestrator_inbox::Step;
        if let Step::TellPlanReview { id, card, review, number } = step {
            if !self.state().interactions.contains_key(&InteractionId(id.clone())) {
                let text = format!("The plans of {review} are not reviewed yet (reminder {number})");
                let _ = self.run(Actor::System, problems::tell_command(id, Some(card.clone()), text));
            }
            return;
        }
        let Some(command) = orchestrator_inbox::command_of(step) else {
            if let Step::Close { .. } | Step::Raise { .. } = step {
                panic!("what the orchestrator owes a node ends in a card for the user or outside what it owes: {step:?}");
            }
            return;
        };
        if let Step::Tell { id, .. } | Step::Remind { id, .. } = step && self.state().interactions.contains_key(&InteractionId(id.clone())) {
            return;
        }
        let task = if let Step::SettleStall { task, .. } = step { Some(task.clone()) } else { None };
        if self.run(Actor::System, command).is_ok() && let Some(task) = task {
            self.progress(&task);
        }
    }
}
