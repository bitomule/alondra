//! Every task ends at work, or in the user's hands, whatever the provider, the user, the hosts,
//! the daemon's restarts, the Mac and the clock did before the machine rested.
use super::world::{self, History, Host, MINUTE, history, history_with_a_dependency};
use super::*;
use alondra_domain_model::{AlondraStep, Delivery, Doing, Situation, Tally, WaitsFor};
use alondra_domain::Party;
use proptest::prelude::*;

/// A rule the code does not apply yet. While its row is listed, the model applies it itself; the
/// PR that makes the code apply it removes the row and drives the real code from the model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Gap {}

pub(super) const KNOWN_GAPS: &[Gap] = &[];

#[test]
fn known_gaps_is_empty() {
    assert!(KNOWN_GAPS.is_empty());
}

/// The delivery deadline is no gap: the model runs the real watch, which enforces it.
#[test]
fn the_hand_input_deadline_is_enforced_by_the_real_policy() {
    assert!(alondra_domain_model::obligation_policy::enforced(&Owed::HandInput));
    assert!(!alondra_domain_model::obligation_policy::enforced(&Owed::ReadInput));
}

/// How many times a step may be owed again as the one before it, with nobody acting in between: a
/// node woken on each empty turn is owed its input three times, and a host that ends starts the count again.
const MOST_REARMS: u32 = 6;

/// The open tasks whose node holds a slot, as the gate reads them.
pub(super) fn slot_tasks(state: &DomainState) -> BTreeSet<TaskId> {
    admission::slot_tasks(state, &ReadIndex::build(state))
}

fn situation(index: &ReadIndex, task: &TaskId) -> Situation {
    index.task(task).expect("every task has a reading").situation
}

fn open_tasks(state: &DomainState) -> Vec<TaskId> {
    state.tasks.values().filter(|task| !task.state.terminal()).map(|task| task.id.clone()).collect()
}

/// The world has no room for another task: every slot taken, or the Mac or the usage limit holds starts.
fn room_is_scarce(machine: &Machine, state: &DomainState) -> bool {
    let world = &machine.world;
    slot_tasks(state).len() >= world.slots || world.memory_tight || world.disk_full || world.usage_holds()
}

/// The host has given the daemon everything it observed of `task`.
fn delivered(machine: &Machine, task: &TaskId) -> bool {
    machine.world.hosts.get(task).is_none_or(|host| host.outbox.is_empty())
        && machine.world.retired.iter().all(|(of, host)| of != task || host.outbox.is_empty())
}

/// The gate gave `task` a slot and its host process is alive, whether or not it took its input yet.
fn granted_to_a_live_host(machine: &Machine, state: &DomainState, task: &TaskId) -> bool {
    state.tasks[task].owns_slot() && machine.world.hosts.get(task).is_some_and(|host| host.alive)
}

fn runs(machine: &Machine, task: &TaskId) -> bool {
    machine.world.hosts.get(task).is_some_and(Host::runs)
}

/// A step Alondra owes `task` that started so recently that its deadlines have not all passed yet:
/// a world that never goes quiet (a node that asks again as soon as it is answered) ends the two
/// hours with one under way.
/// What the orchestrator owes has no deadline: it is reminded at the first rest after it and
/// settled at the next, and the model's orchestrator rests every ten minutes of its clock.
fn within_its_deadlines(machine: &Machine, state: &DomainState, task: &TaskId) -> bool {
    let Some(owed) = state.obligation_of(task).map(|obligation| obligation.owed) else { return false };
    let bound = match owed {
        Owed::Answer => 2 * 10 * MINUTE + 2 * world::PASS,
        owed => alondra_domain_model::obligation_policy::deadline(&owed).unwrap_or(MINUTE) * 2 + world::PASS,
    };
    machine.owed_for(task) < bound
}

/// The task waits for the orchestrator to re-plan it.
fn replanned(state: &DomainState, task: &TaskId) -> bool {
    state.obligation_of(task).is_some_and(|obligation| obligation.owed == Owed::Replan)
}

/// The task waits for another that is not cancelled: it is judged by where that one ends, and a
/// cancelled one is the orchestrator's to re-plan.
fn waits_for_a_task_still_open(state: &DomainState, task: &TaskId) -> bool {
    state.tasks.get(task).and_then(|task| state.pending_dependency(task)).is_some_and(|dependency| state.tasks.get(&dependency).is_some_and(|dependency| !dependency.cancelled()))
}

/// Where `task` may end once the machine rested: at work with the provider running it, with a card
/// of the user's, paused by them, delivered to them, or waiting for room the world really lacks.
fn ends_well(machine: &Machine, state: &DomainState, index: &ReadIndex, task: &TaskId) -> bool {
    let world = &machine.world;
    match situation(index, task) {
        Situation::Working(Doing::Commands) => false,
        Situation::Working(_) => runs(machine, task),
        Situation::NeedsYou | Situation::Paused | Situation::Delivered(Delivery::ForReview) => true,
        Situation::Waiting(WaitsFor::Tasks) if waits_for_a_task_still_open(state, task) => true,
        Situation::Waiting(WaitsFor::Slot) => room_is_scarce(machine, state),
        Situation::Waiting(WaitsFor::Step(AlondraStep::Starting)) if machine.deferred.contains_key(task)
            && state.lifecycle_of(task).is_ok_and(|lifecycle| lifecycle.execution().is_none())
            && provider_transition::ready_in(state, task).unwrap_or(false) => room_is_scarce(machine, state),
        Situation::Waiting(WaitsFor::Step(AlondraStep::Delivering)) if state.waits_for_turn(task) => {
            room_is_scarce(machine, state)
        }
        Situation::Waiting(WaitsFor::Machine) => world.memory_tight,
        Situation::Waiting(WaitsFor::Disk) => world.disk_full,
        Situation::Waiting(WaitsFor::Usage) => world.usage_holds(),
        Situation::Waiting(WaitsFor::CannotStart) => true,
        Situation::Waiting(WaitsFor::Step(AlondraStep::Answering) | WaitsFor::PlanReview) if world.usage_holds() => true,
        Situation::Waiting(WaitsFor::Step(AlondraStep::Answering)) if replanned(state, task) => !world.orchestrator_answers,
        Situation::Waiting(WaitsFor::Step(_) | WaitsFor::PlanReview) if within_its_deadlines(machine, state, task) => true,
        _ => false,
    }
}

/// The open tasks whose delivered pull requests are all merged and that neither go on nor close:
/// a review of what is already merged asks nothing of the user.
fn merged_and_still(machine: &Machine, state: &DomainState, index: &ReadIndex) -> Vec<TaskId> {
    open_tasks(state).into_iter()
        .filter(|task| state.tasks[task].final_presentation.as_ref().and_then(|card| state.interactions.get(card)).is_some_and(|card| state.merged_delivery(card)))
        .filter(|task| situation(index, task) == Situation::Delivered(Delivery::ForReview) || !ends_well(machine, state, index, task))
        .collect()
}

/// What one run of a history showed, one verdict per property: `None` when it holds.
#[derive(Default)]
struct Verdicts {
    ends: Option<String>,
    working: Option<String>,
    counts: Option<String>,
    unchanged: Option<String>,
    close: Option<String>,
    wakes: Option<String>,
    moves: Option<String>,
    clock_cards: Option<String>,
    answers: Option<String>,
    unlisted: Option<String>,
    owed_answers: Option<String>,
    rearms: Option<String>,
    closing: Option<String>,
    unhanded: Option<String>,
    invariants: Option<String>,
    reasons: Option<String>,
    waits: Option<String>,
    slots: Option<String>,
    stale_answers: Option<String>,
    carry_on_only: Option<String>,
    one_state: Option<String>,
    nobody: Option<String>,
    merged: Option<String>,
    /// Only the histories that move slots every way pay for rendering the list at each step.
    judges_screens: bool,
    transitions: BTreeSet<(String, String, String)>,
}

fn with_trace(machine: &Machine, why: String) -> String {
    let start = machine.trace.len().saturating_sub(80);
    format!("{why}\nlast commands:\n{}", machine.trace[start..].join("\n"))
}

fn working_without_a_run(machine: &Machine, state: &DomainState, index: &ReadIndex) -> Option<String> {
    open_tasks(state).into_iter().filter(|task| delivered(machine, task)).find_map(|task| match situation(index, &task) {
        Situation::Working(doing) if doing != Doing::Commands && !runs(machine, &task) && !granted_to_a_live_host(machine, state, &task) => Some(format!("{task} reads working ({doing:?}) with nothing running for it")),
        _ => None,
    })
}

/// The header, the Live Activity and the Tasks list count as working the tasks the gate does, and
/// none of them waits for the user.
fn counts_differ(state: &DomainState, index: &ReadIndex) -> Option<String> {
    let tally = |task: &TaskId| index.task(task).expect("every task has a reading").tally();
    let working: BTreeSet<TaskId> = state.tasks.keys().filter(|task| tally(task) == Some(Tally::Working)).cloned().collect();
    let header = index.activity().working as usize;
    if header != working.len() {
        return Some(format!("the header counts {header} working, the tasks that count as working are {working:?}"));
    }
    let shown: BTreeSet<TaskId> = working.into_iter()
        .filter(|task| state.tasks[task].agent_id.as_ref().is_some_and(|agent| state.through_sdk(agent))).collect();
    let gate = admission::slot_tasks(state, index);
    if gate != shown {
        return Some(format!("the gate counts {gate:?} on a slot, the tasks every screen counts as working are {shown:?}"));
    }
    let waits = |task: &TaskId| matches!(situation(index, task), Situation::NeedsYou | Situation::Delivered(Delivery::ForReview));
    gate.into_iter().find(waits)
        .map(|task| format!("{task} waits for the user and counts as working"))
}

/// A task that ended, or waits for another with nothing of its own running, owns no slot.
fn kept_for_nothing(state: &DomainState) -> Option<String> {
    state.tasks.values().filter(|task| task.owns_slot()).find_map(|task| {
        let waits = state.obligation_of(&task.id).is_some_and(|obligation| obligation.owed == Owed::Tasks) && !state.works_now(task);
        (task.over() || waits).then(|| format!("{} owns a slot and {}", task.id, if waits { "waits for another task" } else { "ended" }))
    })
}

fn unlisted_wait(state: &DomainState, index: &ReadIndex) -> Option<String> {
    open_tasks(state).into_iter().find_map(|task| {
        let card = index.task(&task).expect("a reading").unlisted.clone()?;
        Some(format!("{task} waits on card {card}, which the inbox does not list"))
    })
}

/// A task whose turn waits on a card the user answered has that answer still owed to its node by
/// the delivery outbox: nothing else ever tells the node, so without it the task waits for good.
fn unowed_answer(machine: &Machine, state: &DomainState) -> Option<String> {
    open_tasks(state).into_iter().find_map(|task| {
        let lifecycle = state.lifecycle_of(&task).ok()?;
        let Some(alondra_domain::Await::User(card)) = lifecycle.awaits() else { return None };
        let answered = state.interactions.get(card).is_some_and(|i| !i.withdrawn && DomainState::answered_question(i));
        let owed = machine.messages.iter().any(|message| message.card.as_ref() == Some(card));
        (answered && !owed).then(|| format!("{task} waits on card {card}, answered, and nothing owes its node the answer"))
    })
}

/// The step of Alondra under way for `task`, and only while what takes it is alive. The first that
/// applies carries the ones after it: a change of agent hands the inputs that wait to the next one.
fn step_under_way(machine: &Machine, state: &DomainState, task: &alondra_domain_model::Task) -> Option<&'static str> {
    let lifecycle = state.lifecycle_of(&task.id).ok()?;
    let has_a_host = machine.world.hosts.get(&task.id).is_some_and(|host| host.alive) || machine.world.closing.contains_key(&task.id);
    let merges = state.merge_authorizations.values().any(|authorization| authorization.valid
        && state.pull_requests.get(&authorization.pr_id).is_some_and(|pr| pr.task_id == task.id && pr.state == alondra_domain_model::PrState::Open));
    let orchestrator_owes = state.interactions.values().any(|card| card.recipient == alondra_domain_model::Recipient::Orchestrator && state.open(card)
        && matches!(&card.scope, alondra_domain_model::Scope::Task { task_id } if *task_id == task.id));
    let steps = [
        (state.node_closing(task) || state.in_cleanup(task) || task.ending.is_some(), "the close"),
        (merges, "the merge"),
        (task.stages.handover.is_some() || task.pending_selection.is_some() || machine.deferred.contains_key(&task.id), "the change of agent"),
        (task.specs.being_written(), "the writing of the specs"),
        (orchestrator_owes, "the answer of the orchestrator"),
        (has_a_host && (!lifecycle.pending_inputs().is_empty() || lifecycle.resource() == Some(alondra_domain::ResourceEvidence::Reserved) || lifecycle.answer_goes_on()), "the host that takes its input"),
    ];
    steps.into_iter().find(|(under_way, _)| *under_way).map(|(_, step)| step)
}

fn waits_for_something(state: &DomainState, task: &alondra_domain_model::Task) -> bool {
    waits_beyond_its_stop(state, task) || state.lifecycle_of(&task.id).is_ok_and(|lifecycle| lifecycle.cards().into_iter()
        .any(|(card, _)| state.interactions.get(card).is_some_and(|card| state.open(card))))
}

/// What `task` waits for, the case of a stop of its node aside: any news settles that one.
fn waits_beyond_its_stop(state: &DomainState, task: &alondra_domain_model::Task) -> bool {
    let lifecycle = state.lifecycle_of(&task.id);
    task.queued() || task.turn_held.is_some() || task.paused_in_queue.is_some()
        || task.state == alondra_domain_model::TaskState::WaitingDependency || state.open_user_card(&task.id).is_some()
        || task.agent_id.as_ref().is_some_and(|agent| state.node_pause(agent).is_some())
        || task.final_presentation.is_some() && state.task_handed_back(&task.id).is_none()
        || lifecycle.is_ok_and(|lifecycle| lifecycle.cards().iter().any(|(_, reason)| *reason != alondra_domain::WaitReason::Unheard) || lifecycle.awaits().is_some())
}

/// Whether the node of `task` stopped, or was left alone, with nothing that keeps news from it.
fn could_hear(machine: &Machine, state: &DomainState, task: &alondra_domain_model::Task) -> bool {
    use alondra_domain_model::{ExecutionRole, RoundState};
    let validated = task.stages.next_role() == Some(ExecutionRole::Validator)
        || task.validation.current().is_some_and(|round| matches!(round.state, RoundState::Requested | RoundState::Validating));
    let stopped = state.lifecycle_of(&task.id).is_ok_and(|lifecycle| lifecycle.cards().iter().any(|(_, reason)| *reason == alondra_domain::WaitReason::Unheard));
    let step = step_under_way(machine, state, task).filter(|step| !(stopped && *step == "the answer of the orchestrator"));
    !task.over() && !runs(machine, &task.id) && !validated && step.is_none() && !waits_beyond_its_stop(state, task)
}

/// A task that reads that Alondra takes a step, counts as working or has an open pull request, with
/// nobody moving it and nothing it waits for.
fn stands_still(machine: &Machine, state: &DomainState, index: &ReadIndex) -> Option<String> {
    let counted = admission::slot_tasks(state, index);
    state.tasks.values().filter(|task| !task.over() && delivered(machine, &task.id)).find_map(|task| {
        let runs = runs(machine, &task.id) || task.command_runs.iter().any(|run| run.running() > 0);
        let step = step_under_way(machine, state, task);
        let said = || format!("({:?}, {:?}, {:?})", task.state, task.running_reason, state.lifecycle_of(&task.id).map(|lifecycle| lifecycle.live()));
        if task.running_reason == Some(alondra_domain_model::RunningReason::AlondraStep) && step.is_none() {
            return Some(format!("{} reads that Alondra takes a step and nobody takes one {}", task.id, said()));
        }
        if counted.contains(&task.id) && !runs && step.is_none() {
            return Some(format!("{} counts as working with nothing running and no step under way {}", task.id, said()));
        }
        let has_a_pr = state.open_prs(task).any(|pr| pr.is_tracked());
        (has_a_pr && !runs && step.is_none() && !waits_for_something(state, task))
            .then(|| format!("{} has a pull request open and stands still with nobody on it {}", task.id, said()))
    })
}

/// News of the checks still owed after a step to a node whose session rests, with the orchestrator
/// answering or not: only a turn, an input on its way or something the task has in hand keeps it.
fn news_kept_from_a_resting_node(machine: &Machine, state: &DomainState) -> Option<String> {
    state.pr_checks.iter().filter(|(_, checks)| checks.news == alondra_domain_model::ChecksNews::Owed).find_map(|(pr_id, _)| {
        let task = &state.tasks[&state.pull_requests[pr_id].task_id];
        let lifecycle = state.lifecycle_of(&task.id).ok()?;
        let rests = lifecycle.activity() == alondra_domain::ActivityView::Resting && lifecycle.resource() == Some(alondra_domain::ResourceEvidence::Available)
            && lifecycle.pending_inputs().is_empty();
        (rests && delivered(machine, &task.id) && !task.spec_change_open() && could_hear(machine, state, task))
            .then(|| format!("the node of {} rests and was not told that the checks of {pr_id} finished", task.id))
    })
}

/// Once the machine rested: news of the checks still owed to a node whose task waits for nothing, an
/// end of the checks told more than once, or an input a node took twice.
fn unheard(machine: &Machine, state: &DomainState) -> Option<String> {
    for (pr_id, checks) in &state.pr_checks {
        let pr = &state.pull_requests[pr_id];
        let task = &state.tasks[&pr.task_id];
        if could_hear(machine, state, task) && checks.news == alondra_domain_model::ChecksNews::Owed {
            return Some(format!("the node of {} never heard that the checks of {pr_id} finished", task.id));
        }
        let named = format!("The checks of your pull request {}#{} ", pr.repository, pr.number);
        let told: usize = state.lifecycle_journal[&task.id].iter()
            .filter_map(|record| Some(serde_json::to_value(record).ok()?.get("text")?.as_str()?.matches(&named).count())).sum();
        let finishes = machine.seen.finishes.get(pr_id).copied().unwrap_or_default();
        if told > finishes {
            return Some(format!("the checks of {pr_id} finished {finishes} times and its node was told {told}"));
        }
    }
    state.lifecycle_journal.iter().find_map(|(task, journal)| {
        let mut taken = BTreeSet::new();
        journal.iter().filter_map(|record| match record {
            LifecycleRecord::TurnStarted { input, .. } | LifecycleRecord::InputConsumed { input } => Some(input.clone()),
            _ => None,
        }).find(|input| !taken.insert(input.clone())).map(|input| format!("the node of {task} took {input} twice"))
    })
}

/// A task in progress reads as running with the reason its state gives, and never as working with
/// its host closed.
fn running_without_a_reason(state: &DomainState) -> Option<String> {
    state.tasks.values().filter(|task| task.state == alondra_domain_model::TaskState::Running).find_map(|task| {
        let Some(reason) = task.running_reason else { return Some(format!("{} reads as running with no reason", task.id)) };
        let due = state.running_reason(task);
        if reason != due {
            return Some(format!("{} reads as running for {reason:?} where its state gives {due:?}", task.id));
        }
        let closed = state.lifecycle_of(&task.id).is_ok_and(|lifecycle| lifecycle.host_released());
        (closed && reason == alondra_domain_model::RunningReason::Working).then(|| format!("{} works with its host closed", task.id))
    })
}

/// A task waits for something over, or for something its dependencies and stack base do not show.
fn unseen_or_finished_wait(state: &DomainState) -> Option<String> {
    state.tasks.values().filter(|task| !task.state.terminal()).find_map(|task| {
        let unmet = state.unmet_dependency_ids(task);
        let seen = |id: &TaskId| task.dependencies.contains(id) || task.delivered_dependencies.contains(id)
            || task.stack.as_ref().is_some_and(|stack| stack.upstream_task == *id);
        if let Some(id) = unmet.iter().find(|id| !seen(id)) {
            return Some(format!("{} waits for {id}, which its state does not show", task.id));
        }
        let cancelled = task.dependencies.iter().find(|id| state.tasks.get(*id).is_some_and(|other| other.cancelled()));
        if task.started && let Some(id) = cancelled {
            return Some(format!("{} still waits for the cancelled {id}", task.id));
        }
        let waiting = task.state == alondra_domain_model::TaskState::WaitingDependency && task.ending.is_none()
            && task.final_presentation.is_none() && state.stack_ready(task).is_ok();
        (waiting && unmet.is_empty()).then(|| format!("{} waits with nothing left to wait for", task.id))
    })
}

/// The node of `task` asked the user a blocking question still open: it goes on only with the answer.
fn waits_for_the_user(state: &DomainState, task: &TaskId) -> bool {
    use alondra_domain_model::{Author, InteractionPayload, Recipient, Scope};
    state.interactions.values().any(|i| i.recipient == Recipient::User && i.blocking && matches!(i.author, Author::Agent { .. })
        && matches!(&i.scope, Scope::Task { task_id } if task_id == task)
        && matches!(i.payload, InteractionPayload::Question { .. } | InteractionPayload::ActionRequest { .. })
        && state.open(i))
}

/// Each task's slot agrees with the world (`counts_differ` compares the gate, the header and the
/// list): one counted as working owns a slot and has a host whose end the daemon has not learned of,
/// a running command or a step Alondra owes it; one that waits for its turn is in the queue and owns
/// none (a paused node that comes back waits in the gate's queue of resumes); and one that waits for
/// the user is neither counted nor in the queue.
fn slot_disagrees(machine: &Machine, state: &DomainState, index: &ReadIndex) -> Option<String> {
    let counted = admission::slot_tasks(state, index);
    state.tasks.values().filter(|task| !task.state.terminal()).find_map(|task| {
        let counts = counted.contains(&task.id);
        let commands = task.command_runs.iter().any(|run| run.running() > 0);
        let host = machine.world.hosts.contains_key(&task.id);
        let owed = state.obligation_of(&task.id).is_some_and(|obligation| obligation.party == Party::Alondra);
        if counts && !task.owns_slot() {
            return Some(format!("{} counts as working and owns no slot", task.id));
        }
        if counts && !host && !commands && !owed {
            return Some(format!("{} counts as working with no host, no command and nothing owed", task.id));
        }
        let resumes = task.agent_id.as_ref().is_some_and(|agent| state.node_pause(agent).is_some());
        if task.running_reason == Some(alondra_domain_model::RunningReason::Turn) && !task.queued() && !resumes {
            return Some(format!("{} reads that it waits for its turn and is not in the queue ({:?}, slot since {:?})", task.id, task.slot, task.slot_since));
        }
        (waits_for_the_user(state, &task.id) && !commands && (counts || task.queued()))
            .then(|| format!("{} waits for the user and {}", task.id, if counts { "counts as working" } else { "is in the queue" }))
    })
}

/// Every number before `between` in `text`, with the one after it: «5 of 5 working» gives (5, 5).
fn counts_in(text: &str, between: &str, after: &str) -> Vec<(usize, usize)> {
    let words: Vec<&str> = text.split_whitespace().collect();
    words.windows(4).filter(|words| words[1] == between && words[3].starts_with(after))
        .filter_map(|words| Some((words[0].parse().ok()?, words[2].parse().ok()?))).collect()
}

/// The task ids the log names in the group that opens after `label` and `start`, up to `end`.
fn named_after(line: &str, label: &str, start: char, end: char) -> BTreeSet<String> {
    line.split_once(label).and_then(|(_, rest)| rest.split_once(start)).map(|(_, rest)| rest.split(end).next().unwrap_or(rest)).into_iter()
        .flat_map(|names| names.split(", ")).filter(|name| name.starts_with("t-")).map(str::to_owned).collect()
}

/// The screens and the gate's log say the same of one reading of the gate: every task in the queue has
/// one place, from 1 to their number, and shows it; the first is the one the log names next; they are
/// listed in that order ahead of the other waits; a task the user paused has none; the log names no task
/// in two groups; and nothing reads more slots taken than there are.
fn screens_disagree(machine: &Machine, state: &DomainState, index: &ReadIndex) -> Option<String> {
    let told = machine.told();
    let queue: Vec<String> = told.pacing.queued.iter().map(|queued| queued.task_id.clone()).collect();
    let places: Vec<(usize, usize)> = told.pacing.queued.iter().map(|queued| (queued.position, queued.of)).collect();
    if places != (1..=queue.len()).map(|place| (place, queue.len())).collect::<Vec<_>>() || queue.iter().collect::<BTreeSet<_>>().len() != queue.len() {
        return Some(format!("the places of the queue are {places:?} for {queue:?}"));
    }
    for task in state.tasks.values() {
        let paused = task.paused_in_queue.is_some() || task.agent_id.as_ref().and_then(|agent| state.node_pause(agent)).is_some_and(|pause| pause.reason == PauseReason::ByUser);
        if paused && queue.contains(&task.id.0) {
            return Some(format!("{} is paused by the user and has a place in the queue", task.id));
        }
    }
    if let Some(line) = &told.line {
        let next = line.split_once("(next ").and_then(|(_, rest)| rest.split([' ', ',', ')']).next());
        if next != queue.first().map(String::as_str) || !line.contains(&format!("holds {} waiting", queue.len())) {
            return Some(format!("the queue is {queue:?} and the log says: {line}"));
        }
        let (working, on_user) = (named_after(line, " working", '(', ')'), named_after(line, "not counted", ' ', ';'));
        if working.intersection(&on_user).next().is_some() || queue.iter().any(|task| working.contains(task)) {
            return Some(format!("the log names a task in two groups: {line}"));
        }
        if counts_in(line, "of", "working").iter().any(|(taken, limit)| taken > limit) {
            return Some(format!("the log reads more slots taken than there are: {line}"));
        }
    }
    let live = alondra_views::LiveSnapshot { pacing: Some(told.pacing), ..Default::default() };
    let view = alondra_views::build("tasks", alondra_views::RenderContext {
        domain: state, index, live: &live, client: alondra_views::Client::Tui, lang: alondra_views::Lang::Es,
        transport: alondra_views::Transport::Loopback, cursor: "", rendered_at: "",
    }).expect("the task list renders");
    let blocks: Vec<&alondra_views::Row> = view.sections.iter().filter(|section| section.id == "active").flat_map(|section| &section.items)
        .filter_map(|item| if let alondra_views::Item::Row(row) = item { Some(row) } else { None }).collect();
    let mut rows = Vec::new();
    for block in &blocks {
        listed(block, &block.id, &mut rows);
    }
    let in_block = |block: &str| rows.iter().filter(|(of, _)| *of == block).map(|(_, row)| row.id.clone()).collect::<Vec<_>>();
    let working = in_block("block:working").len();
    if working != index.activity().working as usize {
        return Some(format!("the header counts {} working and the list shows {working}", index.activity().working));
    }
    let waiting = in_block("block:queued");
    let expected: Vec<String> = queue.iter().filter(|task| waiting.contains(task)).cloned().collect();
    if waiting[..expected.len()] != expected {
        return Some(format!("the queue is {queue:?} and the tasks that wait are listed as {waiting:?}"));
    }
    for (at, task) in queue.iter().enumerate() {
        let said = rows.iter().find(|(_, row)| row.id == *task).and_then(|(_, row)| row.subtitle.clone()).unwrap_or_default();
        if !said.contains(&format!("{}.º de {}", at + 1, queue.len())) {
            return Some(format!("{task} is in place {} of {} and its row says: {said}", at + 1, queue.len()));
        }
        if counts_in(&said, "de", "huecos").iter().any(|(taken, limit)| taken > limit) {
            return Some(format!("the row of {task} reads more slots taken than there are: {said}"));
        }
    }
    None
}

/// The rows of tasks under `row`, each with the block it is listed in.
fn listed<'a>(row: &'a alondra_views::Row, block: &'a str, rows: &mut Vec<(&'a str, &'a alondra_views::Row)>) {
    for child in &row.children {
        if child.id.starts_with("t-") {
            rows.push((block, child));
        }
        listed(child, block, rows);
    }
}

/// Judges every property that holds at each step: the first failure of each is kept.
fn each_step(machine: &Machine, verdicts: &mut Verdicts, when: &str) {
    let state = machine.state();
    let index = ReadIndex::build(&state);
    let keep = |verdict: &mut Option<String>, why: Option<String>| {
        if verdict.is_none() && let Some(why) = why {
            *verdict = Some(with_trace(machine, format!("{why} {when}")));
        }
    };
    keep(&mut verdicts.working, working_without_a_run(machine, &state, &index));
    keep(&mut verdicts.counts, counts_differ(&state, &index));
    keep(&mut verdicts.unlisted, unlisted_wait(&state, &index));
    keep(&mut verdicts.owed_answers, unowed_answer(machine, &state));
    keep(&mut verdicts.reasons, running_without_a_reason(&state));
    keep(&mut verdicts.waits, unseen_or_finished_wait(&state));
    keep(&mut verdicts.slots, kept_for_nothing(&state));
    keep(&mut verdicts.one_state, slot_disagrees(machine, &state, &index));
    keep(&mut verdicts.nobody, stands_still(machine, &state, &index));
    keep(&mut verdicts.nobody, news_kept_from_a_resting_node(machine, &state));
    if verdicts.judges_screens {
        keep(&mut verdicts.one_state, screens_disagree(machine, &state, &index));
    }
    keep(&mut verdicts.invariants, Some(alondra_domain_model::invariants::violations(&state).join("; ")).filter(|broken| !broken.is_empty()));
    keep(&mut verdicts.carry_on_only, carry_on_only_card(&state));
}

/// The options of a card that end or close its task rather than move it forward.
const ENDING_OPTIONS: [&str; 2] = [alondra_domain_model::CANCEL_TASK, alondra_domain_model::CLOSE_TASK];

/// An open card for the user whose only option that moves its task forward is to carry on.
fn carry_on_only_card(state: &DomainState) -> Option<String> {
    state.interactions.values()
        .filter(|card| card.recipient == Recipient::User && !card.withdrawn && !DomainState::answered_question(card))
        .find(|card| matches!(&card.payload, InteractionPayload::Question { options, .. }
            if options.iter().any(|option| option.id == alondra_domain_model::CARRY_ON)
                && options.iter().all(|option| option.id == alondra_domain_model::CARRY_ON || ENDING_OPTIONS.contains(&option.id.as_str()))))
        .map(|card| format!("card {} asks the user only to carry on: {}", card.id, card.card.effective_title()))
}

/// Runs `history` once, through its rest, and judges it by every property.
fn judge(history: &History) -> Verdicts {
    let mut verdicts = Verdicts { judges_screens: history.moves_slots, ..Verdicts::default() };
    let mut machine = Machine::new(history);
    for action in &history.actions {
        machine.act(action);
        each_step(&machine, &mut verdicts, &format!("after {action:?}"));
    }
    machine.rest(|machine| each_step(machine, &mut verdicts, "while resting"));
    let state = machine.state();
    let index = ReadIndex::build(&state);
    let failed = |why: String| Some(with_trace(&machine, why));
    let stuck: Vec<String> = open_tasks(&state).into_iter().filter(|task| !ends_well(&machine, &state, &index, task))
        .map(|task| format!("{task} ends {:?} ({:?})", situation(&index, &task), state.lifecycle_of(&task).ok().and_then(|lifecycle| lifecycle.obligation())))
        .collect();
    if !stuck.is_empty() {
        verdicts.ends = failed(stuck.join("; "));
    }
    let merged: Vec<String> = merged_and_still(&machine, &state, &index).into_iter()
        .map(|task| format!("every pull request {task} delivered is merged, and it neither goes on nor closes: {:?}, last {:?}",
            situation(&index, &task), state.lifecycle_journal[&task].last())).collect();
    if !merged.is_empty() {
        verdicts.merged = failed(merged.join("; "));
    }
    let unhanded: Vec<TaskId> = open_tasks(&state).into_iter().filter(|task| replanned(&state, task))
        .filter(|task| !state.interactions.values().any(|i| matches!(&i.system_card, Some(alondra_domain_model::SystemCard::Inbox { subject, .. }) if subject.contains(&task.0))))
        .collect();
    if !unhanded.is_empty() {
        verdicts.unhanded = failed(format!("{unhanded:?} wait for the orchestrator to re-plan them and it was never handed them"));
    }
    if verdicts.nobody.is_none() {
        verdicts.nobody = unheard(&machine, &state).and_then(failed);
    }
    let seen = &machine.seen;
    verdicts.transitions = seen.moves.clone();
    if !seen.unchanged.is_empty() {
        verdicts.unchanged = failed(format!("acknowledged with nothing changed: {:?}", seen.unchanged));
    }
    if verdicts.slots.is_none() && !seen.over_the_limit.is_empty() {
        verdicts.slots = failed(seen.over_the_limit.join("; "));
    }
    if !seen.stale_answers.is_empty() {
        verdicts.stale_answers = failed(seen.stale_answers.join("; "));
    }
    if !seen.close_left_running.is_empty() {
        verdicts.close = failed(seen.close_left_running.join("; "));
    }
    if seen.most_wakes > 3 {
        verdicts.wakes = failed(format!("a node was woken {} times with no progress between\n{}", seen.most_wakes, seen.excess.clone().unwrap_or_default()));
    }
    if seen.most_rearms > MOST_REARMS {
        verdicts.rearms = failed(format!("a step was owed again {} times with nobody acting: it re-arms in a loop\n{}", seen.most_rearms, seen.excess.clone().unwrap_or_default()));
    }
    let zombies: Vec<TaskId> = sdk_owner::ended_node_tasks(&state).into_iter().filter(|task| machine.world.hosts.contains_key(task)).collect();
    let closing: Vec<String> = seen.closing_taken.iter().chain(&seen.closing_cards).cloned()
        .chain(zombies.iter().map(|task| format!("a host still runs for {task}, whose node ended"))).collect();
    if !closing.is_empty() {
        verdicts.closing = failed(closing.join("; "));
    }
    let pending: Vec<&TaskId> = state.tasks.values().filter(|task| task.pending_selection.is_some()).map(|task| &task.id).collect();
    if !pending.is_empty() {
        verdicts.moves = failed(format!("a move is still pending for {pending:?}"));
    }
    if !seen.clock_cards.is_empty() {
        verdicts.clock_cards = failed(format!("a pass of the clock opened cards for the user: {:?}", seen.clock_cards));
    }
    let undelivered: Vec<TaskId> = open_tasks(&state).into_iter()
        .filter(|task| state.lifecycle_of(task).ok().and_then(|lifecycle| lifecycle.obligation()).is_some_and(|obligation| obligation.owed == Owed::HandDecision)
            || state.waits_for_turn(task))
        .collect();
    let others_fill_the_slots = |task: &TaskId| slot_tasks(&state).into_iter().filter(|other| other != task).count() >= machine.world.slots;
    let no_room = machine.world.disk_full || machine.world.memory_tight;
    let held_by_the_mac = |task: &TaskId| no_room && matches!(state.tasks[task].turn_held, Some(TurnHold::Disk | TurnHold::Memory));
    let undelivered: Vec<TaskId> = undelivered.into_iter().filter(|task| !others_fill_the_slots(task) && !held_by_the_mac(task)).collect();
    if !undelivered.is_empty() {
        verdicts.answers = failed(format!("an answer or an input never reached the turn of {undelivered:?}, with a slot free"));
    }
    verdicts
}

/// The ten properties generate the same histories from the same seed: each history runs once, and
/// every property reads its own verdict of that run.
fn verdicts(history: &History) -> std::sync::Arc<Verdicts> {
    let cell = RUNS.lock().unwrap_or_else(std::sync::PoisonError::into_inner).entry(format!("{history:?}")).or_default().clone();
    cell.get_or_init(|| std::sync::Arc::new(judge(history))).clone()
}

type Run = std::sync::Arc<std::sync::OnceLock<std::sync::Arc<Verdicts>>>;
static RUNS: std::sync::LazyLock<std::sync::Mutex<std::collections::HashMap<String, Run>>> = std::sync::LazyLock::new(Default::default);

fn already_judged(history: &History) -> bool {
    RUNS.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(&format!("{history:?}")).is_some_and(|run| run.get().is_some())
}

/// The histories the properties generate. The properties of one kind run the same histories from the
/// same seed, and each waited for another to judge every history it reached second, so they ran
/// nearly one at a time. The first to start generates them all through proptest's own runner and
/// judges them on every core; each property then only reads its verdicts.
#[derive(Clone, Copy)]
enum Histories {
    Plain,
    WithCleanups,
    WithADependency,
    WithAnswersAgain,
    WithCommandsAndWaits,
    WithFailedTurns,
    WithSlotChanges,
    WithChecksAndRoles,
    WithMerges,
}

impl Histories {
    fn config(self) -> ProptestConfig {
        let (cases, seed) = match self {
            Self::Plain | Self::WithCleanups | Self::WithAnswersAgain | Self::WithFailedTurns => (256, 14),
            Self::WithADependency => (128, 15),
            Self::WithCommandsAndWaits => (256, 16),
            Self::WithSlotChanges => (256, 17),
            Self::WithChecksAndRoles => (256, 18),
            Self::WithMerges => (256, 19),
        };
        ProptestConfig { cases, failure_persistence: None, rng_seed: proptest::test_runner::RngSeed::Fixed(seed), ..ProptestConfig::default() }
    }

    fn judged_beforehand(self) {
        static JUDGED: [std::sync::Once; 9] = [const { std::sync::Once::new() }; 9];
        JUDGED[self as usize].call_once(|| match self {
            Self::Plain => judge_all(history(), self.config()),
            Self::WithCleanups => judge_all(world::history_with_cleanups(), self.config()),
            Self::WithADependency => judge_all(history_with_a_dependency(), self.config()),
            Self::WithAnswersAgain => judge_all(world::history_with_answers_again(), self.config()),
            Self::WithCommandsAndWaits => judge_all(world::history_with_commands_and_waits(), self.config()),
            Self::WithFailedTurns => judge_all(world::history_with_failed_turns(), self.config()),
            Self::WithSlotChanges => judge_all(world::history_with_slot_changes(), self.config()),
            Self::WithChecksAndRoles => judge_all(world::history_with_checks_and_roles(), self.config()),
            Self::WithMerges => judge_all(world::history_with_merges(), self.config()),
        });
    }
}

fn judge_all(strategy: impl Strategy<Value = History>, config: ProptestConfig) {
    let generated = std::sync::Mutex::new(Vec::new());
    proptest::test_runner::TestRunner::new(config)
        .run(&strategy, |history| {
            generated.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(history);
            Ok(())
        })
        .expect("the strategy generates its histories");
    let histories = generated.into_inner().unwrap_or_else(std::sync::PoisonError::into_inner);
    let next = std::sync::atomic::AtomicUsize::new(0);
    let workers = std::thread::available_parallelism().map_or(1, std::num::NonZero::get);
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                while let Some(history) = histories.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
                    verdicts(history);
                }
            });
        }
    });
}

fn holds(history: &History, verdict: impl Fn(&Verdicts) -> &Option<String>) -> Result<(), TestCaseError> {
    match verdict(&verdicts(history)) {
        None => Ok(()),
        Some(why) => Err(TestCaseError::fail(format!("{why}\nin {history:#?}"))),
    }
}

/// A host stopped on purpose while the node worked on what the user sent back leaves nothing that
/// starts a turn: the task still ends at work, never delivered with the user's request unheard.
#[test]
fn a_host_stopped_on_purpose_while_the_node_worked_on_what_the_user_sent_back_ends_at_work() {
    let history = History {
        script: vec![world::Turn::Deliver, world::Turn::Background],
        slots: 3,
        depends: None, moves_slots: false,
        actions: vec![world::Action::TurnEnds(0), world::Action::User(world::UserAct::Return, 0), world::Action::Clock(world::PASS * 2), world::Action::StopsHost(0)],
    };
    if let Err(failure) = holds(&history, |verdicts| &verdicts.ends) {
        panic!("{failure}");
    }
}

/// A host stopped mid-turn whose facts arrive late leaves nothing running: the work they report
/// ended with it, so the task never reads as at work with no host.
#[test]
fn a_host_stopped_with_late_facts_about_its_work_leaves_no_task_at_work_without_a_host() {
    use world::{Action, Turn, UserAct};
    let history = History {
        script: vec![Turn::Background], slots: 1, depends: Some((0, 2)), moves_slots: false,
        actions: vec![Action::User(UserAct::Cancel, 0), Action::FactsLate(1), Action::Usage(Some(world::MINUTE)), Action::TurnEnds(1), Action::StopsHost(1)],
    };
    if let Err(failure) = holds(&history, |verdicts| &verdicts.ends) {
        panic!("{failure}");
    }
}

/// A host that dies with its late facts still unread leaves the turn it cut: the host that takes
/// the task over tells how it ended, so the task never reads as running with nothing running it.
#[test]
fn a_host_that_dies_with_late_facts_leaves_a_task_taken_over_that_reports_the_turn_it_cut() {
    let history = History {
        script: vec![world::Turn::Deliver],
        slots: 2,
        depends: None, moves_slots: false,
        actions: vec![world::Action::User(world::UserAct::Cancel, 0), world::Action::FactsLate(2), world::Action::FactsAgain(2), world::Action::HostDies(2)],
    };
    if let Err(failure) = holds(&history, |verdicts| &verdicts.ends) {
        panic!("{failure}");
    }
}

/// A node sent back by the user that opens a pull request and ends its turn without delivering
/// again leaves the task owed to nobody's card: it must end at work or in front of a card, never
/// owed to the user with nothing open.
#[test]
fn a_node_sent_back_that_opens_a_pull_request_without_delivering_never_ends_owed_to_the_user_without_a_card() {
    let history = History {
        script: vec![world::Turn::DeliverPr, world::Turn::OpenPr, world::Turn::Deliver],
        slots: 1,
        depends: None, moves_slots: false,
        actions: vec![world::Action::TurnEnds(0), world::Action::User(world::UserAct::Return, 0)],
    };
    if let Err(failure) = holds(&history, |verdicts| &verdicts.ends) {
        panic!("{failure}");
    }
}

/// Every move the real domain made in every generated history is one the inventory declares for its
/// machine: a new transition, or a new way to start, fails until its block names it.
#[test]
fn the_states_move_only_as_the_inventory_declares() {
    for histories in [Histories::Plain, Histories::WithCleanups, Histories::WithADependency] {
        histories.judged_beforehand();
    }
    let declared = alondra_domain_model::transition_table::declared(include_str!("../../../docs/architecture/state-machines.md"));
    let runs: Vec<Run> = RUNS.lock().unwrap_or_else(std::sync::PoisonError::into_inner).values().cloned().collect();
    let made: BTreeSet<(String, String, String)> = runs.iter().filter_map(|run| run.get())
        .flat_map(|verdicts| verdicts.transitions.iter().cloned())
        .collect();
    let undeclared: Vec<String> = made.difference(&declared).map(|(machine, from, to)| format!("{machine}: {from} -> {to}")).collect();
    assert!(undeclared.is_empty(), "the domain made moves docs/architecture/state-machines.md does not declare:\n{}", undeclared.join("\n"));
}

proptest! {
    #![proptest_config(Histories::Plain.config())]

    #[test]
    fn every_task_ends_live_or_in_the_users_hands(history in history()) {
        Histories::Plain.judged_beforehand();
        holds(&history, |verdicts| &verdicts.ends)?;
    }

    #[test]
    fn nothing_reads_as_working_without_a_live_session_or_process(history in history()) {
        Histories::Plain.judged_beforehand();
        holds(&history, |verdicts| &verdicts.working)?;
    }

    // spec: kept-slot/kept-slot/same-count-everywhere [unit]
    #[test]
    fn the_counts_agree_at_every_step(history in history()) {
        Histories::Plain.judged_beforehand();
        holds(&history, |verdicts| &verdicts.counts)?;
    }

    // spec: kept-slot/kept-slot/over-the-limit-only-by-a-return [unit]
    #[test]
    fn no_slot_goes_over_the_limit_to_a_task_that_owns_none(history in history()) {
        Histories::Plain.judged_beforehand();
        holds(&history, |verdicts| &verdicts.slots)?;
    }

    #[test]
    fn an_acknowledged_command_changed_the_state_or_was_a_repeat(history in history()) {
        Histories::Plain.judged_beforehand();
        holds(&history, |verdicts| &verdicts.unchanged)?;
    }

    // spec: running-reason/declared-wait/never-running-without-a-reason [unit]
    #[test]
    fn no_history_leaves_a_running_task_without_a_reason(history in history()) {
        Histories::Plain.judged_beforehand();
        holds(&history, |verdicts| &verdicts.reasons)?;
    }

    #[test]
    fn every_step_keeps_the_domain_invariants(history in history()) {
        Histories::Plain.judged_beforehand();
        holds(&history, |verdicts| &verdicts.invariants)?;
    }

    #[test]
    fn every_step_keeps_the_domain_invariants_when_answers_come_again(history in world::history_with_answers_again()) {
        Histories::WithAnswersAgain.judged_beforehand();
        holds(&history, |verdicts| &verdicts.invariants)?;
    }

    #[test]
    fn an_answer_given_again_never_changes_the_state(history in world::history_with_answers_again()) {
        Histories::WithAnswersAgain.judged_beforehand();
        holds(&history, |verdicts| &verdicts.stale_answers)?;
    }

    #[test]
    fn a_close_always_leaves_running(history in history()) {
        Histories::Plain.judged_beforehand();
        holds(&history, |verdicts| &verdicts.close)?;
    }

    #[test]
    fn a_step_never_re_arms_in_a_loop(history in history()) {
        Histories::Plain.judged_beforehand();
        holds(&history, |verdicts| &verdicts.rearms)?;
    }

    #[test]
    fn no_node_is_woken_more_than_three_times_without_progress(history in history()) {
        Histories::Plain.judged_beforehand();
        holds(&history, |verdicts| &verdicts.wakes)?;
    }

    #[test]
    fn a_move_ends_moved_or_refused(history in history()) {
        Histories::Plain.judged_beforehand();
        holds(&history, |verdicts| &verdicts.moves)?;
    }

    #[test]
    fn no_deadline_ends_in_a_card_for_the_user(history in history()) {
        Histories::Plain.judged_beforehand();
        holds(&history, |verdicts| &verdicts.clock_cards)?;
    }

    #[test]
    fn an_answer_always_reaches_its_turn(history in history()) {
        Histories::Plain.judged_beforehand();
        holds(&history, |verdicts| &verdicts.answers)?;
    }

    #[test]
    fn an_answered_card_a_task_waits_on_always_has_its_answer_owed_to_the_node(history in history()) {
        Histories::Plain.judged_beforehand();
        holds(&history, |verdicts| &verdicts.owed_answers)?;
    }

    #[test]
    fn a_task_waits_for_the_user_only_on_a_card_the_inbox_lists(history in history()) {
        Histories::Plain.judged_beforehand();
        holds(&history, |verdicts| &verdicts.unlisted)?;
    }

    #[test]
    fn a_closing_node_is_never_taken_over_asks_nothing_and_keeps_no_host(history in world::history_with_cleanups()) {
        Histories::WithCleanups.judged_beforehand();
        holds(&history, |verdicts| &verdicts.closing)?;
    }

    // spec: node-stall/no-carry-on-cards/no-history-asks-only-to-go-on [unit]
    #[test]
    fn no_card_asks_the_user_only_to_carry_on(history in world::history_with_failed_turns()) {
        Histories::WithFailedTurns.judged_beforehand();
        holds(&history, |verdicts| &verdicts.carry_on_only)?;
    }

    #[test]
    fn a_task_the_orchestrator_has_to_re_plan_was_always_handed_to_it(history in history()) {
        Histories::Plain.judged_beforehand();
        holds(&history, |verdicts| &verdicts.unhanded)?;
    }
}

/// The close of 12 November: a node confirmed its cleanup with its turn still open, the closer took
/// its host from the owner, and a look of the gate found the task working with no host. The task
/// must read as closing, nobody takes it over, nothing it asks reaches the user, and no host is
/// left once its node ended.
#[test]
fn a_node_that_confirms_its_cleanup_in_an_open_turn_closes_with_its_host() {
    use super::world::{Action, Turn, UserAct};
    let history = History {
        script: vec![Turn::Deliver, Turn::AskPermission], slots: 3, depends: None, moves_slots: false,
        actions: vec![Action::TurnEnds(0), Action::User(UserAct::Accept, 0), Action::ConfirmsCleanup(0), Action::TurnEnds(0)],
    };
    let mut machine = Machine::new(&history);
    for action in &history.actions {
        machine.act(action);
    }
    machine.rest(|_| {});
    let trace = machine.trace.join("\n");
    assert!(trace.contains("ConfirmCleanup") && trace.contains("RecordNodeEnd"), "the node cleaned up and closed:\n{trace}");
    holds(&history, |verdicts| &verdicts.closing).unwrap();
    holds(&history, |verdicts| &verdicts.working).unwrap();
}

proptest! {
    #![proptest_config(Histories::WithADependency.config())]

    /// The histories judged beforehand are the ones the properties run: otherwise each property
    /// judges its own again, one at a time, and the run is as slow as before.
    #[test]
    fn the_histories_judged_beforehand_are_the_ones_the_properties_run(history in history_with_a_dependency()) {
        Histories::WithADependency.judged_beforehand();
        prop_assert!(already_judged(&history), "not judged beforehand: {history:#?}");
    }
}

proptest! {
    #![proptest_config(Histories::WithADependency.config())]

    // spec: task-waits/wait-is-a-dependency/no-unseen-or-finished-wait [unit]
    #[test]
    fn no_history_leaves_a_task_waiting_for_what_is_over_or_unseen(history in history_with_a_dependency()) {
        Histories::WithADependency.judged_beforehand();
        holds(&history, |verdicts| &verdicts.waits)?;
    }

    #[test]
    fn a_task_waiting_for_another_ends_live_or_in_the_users_hands_with_no_card_by_the_clock(history in history_with_a_dependency()) {
        Histories::WithADependency.judged_beforehand();
        holds(&history, |verdicts| &verdicts.ends)?;
        holds(&history, |verdicts| &verdicts.clock_cards)?;
        holds(&history, |verdicts| &verdicts.unlisted)?;
        holds(&history, |verdicts| &verdicts.unhanded)?;
    }
}

proptest! {
    #![proptest_config(Histories::WithCommandsAndWaits.config())]

    // spec: running-reason/declared-wait/never-running-without-a-reason [unit]
    #[test]
    fn no_task_handing_commands_or_waiting_for_others_runs_without_a_reason(history in world::history_with_commands_and_waits()) {
        Histories::WithCommandsAndWaits.judged_beforehand();
        holds(&history, |verdicts| &verdicts.reasons)?;
    }

    // spec: kept-slot/kept-slot/same-count-everywhere [unit]
    #[test]
    fn the_counts_agree_with_commands_and_waits(history in world::history_with_commands_and_waits()) {
        Histories::WithCommandsAndWaits.judged_beforehand();
        holds(&history, |verdicts| &verdicts.counts)?;
    }

    // spec: kept-slot/kept-slot/over-the-limit-only-by-a-return [unit]
    #[test]
    fn no_slot_goes_over_the_limit_with_commands_and_waits(history in world::history_with_commands_and_waits()) {
        Histories::WithCommandsAndWaits.judged_beforehand();
        holds(&history, |verdicts| &verdicts.slots)?;
    }
}

proptest! {
    #![proptest_config(Histories::WithSlotChanges.config())]

    // spec: task-slot/slot/one-state-everywhere [unit]
    #[test]
    fn every_history_keeps_the_gate_the_reasons_and_the_screens_in_agreement(history in world::history_with_slot_changes()) {
        Histories::WithSlotChanges.judged_beforehand();
        holds(&history, |verdicts| &verdicts.one_state)?;
    }
}

proptest! {
    #![proptest_config(Histories::WithChecksAndRoles.config())]

    // spec: finished-checks/alondra-step/nobody-on-it-is-impossible [unit]
    #[test]
    fn no_history_leaves_a_task_standing_still_with_nobody_on_it(history in world::history_with_checks_and_roles()) {
        Histories::WithChecksAndRoles.judged_beforehand();
        holds(&history, |verdicts| &verdicts.nobody)?;
    }
}

/// The generated histories do reach what their property is about: without these, it would hold of
/// histories where nothing finished, changed agent or was written.
#[test]
fn the_histories_with_checks_and_roles_reach_every_step_the_property_judges() {
    use super::world::{Action, Turn, UserAct};
    let failed = History {
        script: vec![Turn::NextStep], slots: 3, depends: None, moves_slots: false,
        actions: vec![
            Action::SpecsFail(true), Action::TurnEnds(0), Action::User(UserAct::Answer, 0), Action::TurnEnds(0), Action::SpecsFail(false),
            Action::HostDies(0), Action::TurnEnds(0), Action::ChecksEnd { task: 0, failed: true }, Action::TurnEnds(0), Action::TurnEnds(0),
            Action::TurnEnds(0),
        ],
    };
    let mut machine = Machine::new(&failed);
    for action in &failed.actions {
        machine.act(action);
    }
    let ran = |command: &str| machine.trace.iter().any(|line| line.contains(command) && line.ends_with("-> ok"));
    for command in ["RecordSpecsUnwritten", "RecordSpecsWritten", "BeginStageHandover", "ObservePrChecks", "ReadyForValidation", "EndValidation"] {
        assert!(ran(command), "{}", with_trace(&machine, format!("{command} never ran")));
    }
    assert_eq!(judge(&failed).nobody, None);
}

proptest! {
    #![proptest_config(Histories::WithMerges.config())]

    // spec: merged-delivery/merged-delivery/merged-delivery-has-a-way-out [unit]
    #[test]
    fn a_task_whose_pull_requests_merged_goes_on_or_closes(history in world::history_with_merges()) {
        Histories::WithMerges.judged_beforehand();
        holds(&history, |verdicts| &verdicts.merged)?;
        holds(&history, |verdicts| &verdicts.invariants)?;
        holds(&history, |verdicts| &verdicts.one_state)?;
    }
}

/// The turn that runs the work left for after the merge ends while the user has its node paused:
/// resuming the node tells it to go on with that work.
// spec: merged-delivery/merged-delivery/merged-delivery-has-a-way-out [unit]
#[test]
fn a_node_paused_during_its_work_after_the_merge_goes_on_when_resumed() {
    use super::world::{Action, Turn, UserAct};
    let history = History {
        script: vec![Turn::DeliverLeavingWork, Turn::DeliverLeavingWork], slots: 3, depends: None, moves_slots: false,
        actions: vec![Action::TurnEnds(0), Action::User(UserAct::Accept, 0), Action::User(UserAct::Pause, 0), Action::User(UserAct::Resume, 0)],
    };
    assert_eq!(judge(&history).merged, None);
}

/// The host of a node at its work after the merge is stopped, and the orchestrator tells it to go
/// on: a new host takes its session, since no slot of the gate brings it one.
// spec: merged-delivery/merged-delivery/merged-delivery-has-a-way-out [unit]
#[test]
fn a_node_whose_host_stopped_during_its_work_after_the_merge_goes_on_when_told() {
    use super::world::{Action, Turn, UserAct};
    let history = History {
        script: vec![Turn::DeliverLeavingWork], slots: 3, depends: None, moves_slots: false,
        actions: vec![Action::TurnEnds(0), Action::User(UserAct::Accept, 0), Action::StopsHost(0)],
    };
    assert_eq!(judge(&history).merged, None);
}

/// The histories with merges do reach the work left for after a merge, the pull request opened
/// during it and the end of that work.
#[test]
fn the_histories_with_merges_reach_every_step_the_property_judges() {
    use super::world::{Action, Turn, UserAct};
    let history = History {
        script: vec![Turn::DeliverLeavingWork, Turn::OpenPr, Turn::DeliverLeavingWork, Turn::FinishWork], slots: 3, depends: None, moves_slots: false,
        actions: vec![
            Action::TurnEnds(0), Action::User(UserAct::Accept, 0), Action::TurnEnds(0), Action::TurnEnds(0), Action::User(UserAct::Accept, 0),
            Action::TurnEnds(0),
        ],
    };
    let mut machine = Machine::new(&history);
    let mut merged = Vec::new();
    for action in &history.actions {
        machine.act(action);
        let state = machine.state();
        let mine = || state.pull_requests.values().filter(|pr| pr.task_id.0 == "t-a");
        merged.push((mine().filter(|pr| pr.state == PrState::Merged).count(), mine().count(), state.post_merge_owed(&state.tasks[&TaskId::from("t-a")])));
    }
    assert_eq!(merged, [(0, 1, true), (1, 1, true), (1, 2, true), (1, 2, true), (2, 2, true), (2, 2, false)], "{}", with_trace(&machine, String::new()));
    assert_eq!(judge(&history).merged, None);
}

/// The node opens a pull request and stops with nothing to say while the orchestrator answers
/// nothing: the checks that finish then reach it, and settle the case of its stop.
// spec: finished-checks/alondra-step/nobody-on-it-is-impossible [unit]
#[test]
fn a_node_that_stopped_hears_of_its_checks_while_the_orchestrator_answers_nothing() {
    use super::world::{Action, Turn};
    let history = History { script: std::iter::once(Turn::OpenPr).chain(vec![Turn::Empty; 12]).collect(), slots: 3, depends: None, moves_slots: false, actions: vec![] };
    let mut machine = Machine::new(&history);
    let first = TaskId::from(TASKS[0]);
    let stopped = |machine: &Machine| machine.state().lifecycle_of(&first).unwrap().cards().iter().any(|(_, reason)| *reason == alondra_domain::WaitReason::Unheard);
    machine.act(&Action::OrchestratorAnswers(false));
    for _ in 0..12 {
        if stopped(&machine) {
            break;
        }
        machine.act(&Action::TurnEnds(0));
    }
    assert!(stopped(&machine), "{}", with_trace(&machine, "its node never stopped".into()));
    machine.act(&Action::ChecksEnd { task: 0, failed: true });
    let state = machine.state();
    assert_eq!(state.pr_checks.values().map(|checks| checks.news.clone()).collect::<Vec<_>>(), [alondra_domain_model::ChecksNews::Told], "{}", with_trace(&machine, "its node was not told".into()));
    assert!(!stopped(&machine), "the news settles the case of the stop");
}

/// The user cancels the task another one waits for while the orchestrator fails: the task is handed
/// to it at its rests, up to the last reminder, never gets a card for the user and is never cancelled by Alondra; once the
/// orchestrator answers again it decides.
#[test]
fn a_task_waiting_for_a_cancelled_one_waits_for_the_orchestrator_and_is_handed_to_it_at_every_rest() {
    use super::world::{Action, Turn, UserAct};
    let history = History {
        script: vec![Turn::Deliver], slots: 3, depends: Some((0, 1)), moves_slots: false,
        actions: vec![Action::OrchestratorAnswers(false), Action::User(UserAct::Cancel, 0)],
    };
    let mut machine = Machine::new(&history);
    for action in &history.actions {
        machine.act(action);
    }
    let waiting = TaskId::from("t-b");
    let owed = machine.state().obligation_of(&waiting).expect("owed");
    assert_eq!((owed.party, owed.owed), (Party::Alondra, Owed::Replan), "the lifecycle alone says nobody owes it");
    machine.rest(|_| {});
    let state = machine.state();
    let notices = state.interactions.values().filter(|i| i.id.0.starts_with(alondra_domain_model::orchestrator_cards::DEPENDENCY_CANCELLED_NOTICE_PREFIX)).count();
    assert_eq!(notices, alondra_engine_orchestrator::orchestrator_inbox::REPLAN_REMINDERS, "one at each rest, up to the last reminder, however long it rests: {notices}");
    assert!(state.open_start_problem(&waiting).is_none() && machine.seen.clock_cards.is_empty(), "no card for the user");
    assert!(!state.tasks[&waiting].cancelled(), "Alondra never cancels it");
    assert!(matches!(situation(&ReadIndex::build(&state), &waiting), Situation::Waiting(WaitsFor::Step(AlondraStep::Answering))));

    machine.act(&Action::OrchestratorAnswers(true));
    assert!(machine.state().tasks[&waiting].cancelled(), "once it answers, the orchestrator decides");
}

/// The histories the model found for a task the user sent back: it ends well whether its node asks
/// the orchestrator, which then owes the answer, or its move is deferred.
#[test]
fn a_task_sent_back_ends_well_whether_its_node_asks_or_its_move_is_deferred() {
    use super::world::{Action, Turn, UserAct};
    let asking = History {
        script: vec![Turn::Deliver, Turn::AskOrchestrator], slots: 1, depends: None, moves_slots: false,
        actions: vec![Action::Slots(3), Action::OrchestratorAnswers(false), Action::TurnEnds(2), Action::User(UserAct::Return, 2)],
    };
    let moved = History {
        script: vec![Turn::Deliver], slots: 3, depends: None, moves_slots: false,
        actions: vec![Action::TurnEnds(2), Action::User(UserAct::Move, 2), Action::User(UserAct::Return, 2)],
    };
    for history in [asking, moved] {
        holds(&history, |verdicts| &verdicts.ends).unwrap();
    }
}

#[test]
fn a_deferred_delivery_starts_once_memory_returns() {
    use super::world::{Action, Turn, UserAct};
    let history = History {
        script: vec![Turn::Deliver], slots: 3, depends: None, moves_slots: false,
        actions: vec![Action::TurnEnds(2), Action::User(UserAct::Move, 2), Action::MemoryTight(true), Action::User(UserAct::Return, 2)],
    };
    holds(&history, |verdicts| &verdicts.ends).unwrap();
    let mut machine = Machine::new(&history);
    for action in &history.actions { machine.act(action); }
    let task = TaskId::from("t-c");
    machine.rest(|_| {});
    let state = machine.state();
    assert!(machine.deferred.contains_key(&task));
    assert!(state.lifecycle_of(&task).unwrap().execution().is_none());
    assert_eq!(state.obligation_of(&task).map(|o| (o.party, o.owed)), Some((Party::Alondra, Owed::Start)));
    assert!(provider_transition::ready_in(&state, &task).unwrap());
    machine.act(&Action::MemoryTight(false));
    machine.rest(|_| {});
    assert!(!machine.deferred.contains_key(&task));
    let state = machine.state();
    assert_eq!(state.lifecycle_journal[&task].iter().filter(|r| matches!(r, LifecycleRecord::Admitted { .. })).count(), 2);
}

/// The shape behind the 11 November permission answered at 00:21 that reached its turn at 03:25: a
/// permission the user answers while the gate holds the slots of other tasks must reach its turn
/// once one frees.
#[test]
fn a_permission_answered_while_the_gate_is_full_reaches_its_turn() {
    use super::world::{Action, Turn, UserAct};
    let history = History {
        script: vec![Turn::AskPermission], slots: 1, depends: None, moves_slots: false,
        actions: vec![Action::TurnEnds(0), Action::User(UserAct::Answer, 0), Action::Slots(2), Action::Slots(3)],
    };
    let mut machine = Machine::new(&history);
    for action in &history.actions {
        machine.act(action);
    }
    assert!(machine.trace.iter().any(|line| line.contains("AnswerQuestion") && line.ends_with("-> ok")), "the user's answer was never accepted:\n{}", machine.trace.join("\n"));
    machine.rest(|_| {});
    let state = machine.state();
    let task = TaskId::from("t-a");
    assert!(!state.lifecycle_of(&task).unwrap().answer_goes_on(), "the answer never reached its turn");
}

/// A node that opened a pull request and then stops with nothing to show is closed by the
/// orchestrator once it stopped too often: the close delivers the pull request to the user in the
/// same command, and never leaves the task running.
#[test]
fn closing_a_stalled_task_with_its_pull_request_open_delivers_it() {
    use super::world::{Action, Turn};
    let history = History { script: vec![Turn::OpenPr], slots: 3, depends: None, moves_slots: false, actions: vec![Action::TurnEnds(0)] };
    holds(&history, |verdicts| &verdicts.close).unwrap();
}

/// A delivery the user sent back whose node keeps ending its turns without presenting it again is
/// not waiting for their review: past the limit of cases the task waits for them on a card.
#[test]
fn a_delivery_sent_back_whose_node_keeps_stopping_waits_for_the_user() {
    use super::world::{Action, Turn, UserAct};
    let history = History {
        script: vec![Turn::Deliver, Turn::OpenPr, Turn::Deliver],
        slots: 2,
        depends: Some((0, 1)), moves_slots: false,
        actions: vec![Action::TurnEnds(2), Action::User(UserAct::Return, 2)],
    };
    assert_eq!(judge(&history).ends, None);
}

/// A result the user accepts whose node opens a pull request in its cleanup turn is not over: the
/// pull request is the user's to review, and accepting it again ends the task.
#[test]
fn a_pull_request_opened_while_the_node_cleans_up_never_leaves_the_task_closing_for_good() {
    use super::world::{Action, Turn, UserAct};
    let history = History {
        script: vec![Turn::Deliver, Turn::OpenPr], slots: 1, depends: None, moves_slots: false,
        actions: vec![Action::TurnEnds(0), Action::TurnEnds(1), Action::User(UserAct::Accept, 1), Action::TurnEnds(1), Action::User(UserAct::Accept, 1)],
    };
    holds(&history, |verdicts| &verdicts.ends).unwrap();
}

/// Two tasks of three stop for good with one slot, so the third gets its turn just as the two hours of the
/// rest end, on a session that leaves its input untaken: the rest goes on until Alondra finds that host
/// silent and the next one takes the input.
#[test]
fn an_input_the_session_ignored_reaches_its_turn_while_the_host_of_another_task_dies() {
    use super::world::{Action, Turn, UserAct};
    let history = History {
        script: vec![Turn::Empty], slots: 1, depends: None, moves_slots: false,
        actions: vec![Action::OrchestratorAnswers(false), Action::Slots(3), Action::Slots(1), Action::User(UserAct::Answer, 0),
            Action::IgnoresNextInput(2), Action::Clock(300_000), Action::HostDies(0)],
    };
    holds(&history, |verdicts| &verdicts.answers).unwrap();
}

/// The same once the first pull request merged: the one its node opens as it cleans up is
/// reviewed too.
#[test]
fn a_pull_request_opened_while_the_node_cleans_up_after_a_merge_never_leaves_the_task_closing_for_good() {
    use super::world::{Action, Turn, UserAct};
    let history = History {
        script: vec![Turn::OpenPr, Turn::DeliverPr, Turn::OpenPr], slots: 3, depends: None, moves_slots: false,
        actions: vec![Action::TurnEnds(0), Action::TurnEnds(0), Action::User(UserAct::Accept, 0), Action::TurnEnds(0)],
    };
    let mut machine = Machine::new(&history);
    for action in &history.actions {
        machine.act(action);
    }
    let state = machine.state();
    let prs: Vec<_> = state.pull_requests.values().filter(|pr| pr.task_id.0 == "t-a").map(|pr| pr.state).collect();
    assert_eq!(prs.len(), 2, "{}", with_trace(&machine, format!("{prs:?}")));
    holds(&history, |verdicts| &verdicts.ends).unwrap();
}
