// implements: session-recovery
//! How a host of a task ended, how many failed in a row, and what follows: the session is resumed,
//! a new one takes the task over, or the task cannot start and the orchestrator has its case.
use super::*;
use super::checks::stall_case;
use alondra_core::model_selection::{AccountModelCatalog, ModelCandidate, ModelSelection};
use serde::{Deserialize, Serialize};

type Result<T> = std::result::Result<T, DomainError>;

/// How a host ended with its task still owing a turn.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HostOutcome {
    /// It ended before the result of its turn, whatever its exit code.
    EndedWithoutResult,
    /// It was told to resume a session whose history is not there.
    SessionMissing,
    /// Its process never ran.
    StartFailed,
    /// Alondra stopped it: it wrote nothing for what it was handed, or its owner failed.
    StoppedByAlondra,
    /// It ended with the daemon that owned it, which says nothing of the session.
    AlondraRestarted,
}

impl HostOutcome {
    pub fn is_failure(self) -> bool {
        self != Self::AlondraRestarted
    }

    fn text(self) -> &'static str {
        match self {
            Self::EndedWithoutResult => "ended without a result",
            Self::SessionMissing => "the session it resumed is not there",
            Self::StartFailed => "could not start",
            Self::StoppedByAlondra => "Alondra stopped it: it wrote nothing for what it was handed",
            Self::AlondraRestarted => "ended with a restart of Alondra",
        }
    }
}

/// One end of a host, as the orchestrator's case tells it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostEnd {
    pub outcome: HostOutcome,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub error: String,
    /// The native session it resumed or ran, when it had one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    /// The release of Alondra that ran it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub release: String,
    /// An earlier takeover recorded this same end, and no host started since: it counts once.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub counted_before: bool,
}

/// Failures in a row of one session before the task goes on in a new one, and of that new one
/// before the task cannot start.
pub const HOST_FAILURES_IN_A_ROW: u32 = 3;
const ENDS_KEPT: usize = 2 * HOST_FAILURES_IN_A_ROW as usize;
const END_ERROR_MAX: usize = 600;

/// The hosts of a task that failed since one of them last gave the result of a turn.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostFailures {
    #[serde(default)]
    pub in_row: u32,
    /// The last ends, oldest first, those of the session before included.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ends: Vec<HostEnd>,
    /// A session started because an earlier one could not go on, and it gave no result yet.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub anew: bool,
    /// The session a host found missing: none resumes it again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub missing: Option<String>,
    /// The task is in the state `cannot_start`: the orchestrator's case that holds it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cannot_start: Option<InteractionId>,
}

impl HostFailures {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    fn record(&mut self, mut end: HostEnd) {
        end.error = clip(end.error.trim(), END_ERROR_MAX);
        if end.outcome == HostOutcome::SessionMissing {
            self.missing.clone_from(&end.session);
        }
        if end.outcome.is_failure() {
            self.in_row += 1;
        }
        self.ends.push(end);
        let extra = self.ends.len().saturating_sub(ENDS_KEPT);
        self.ends.drain(..extra);
    }

    /// A new session took the place of one that could not go on: its hosts are counted on their own.
    pub fn starts_anew(&mut self) {
        self.in_row = 0;
        self.anew = true;
    }
}

/// What the next host of a task does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NextHost {
    ResumesSession,
    StartsAnew,
    CannotStart,
}

/// What the node of a task that could not start is told when it is tried again.
pub const START_AGAIN_INSTRUCTION: &str = "Alondra could not start your session for a while and tries again now. Check where you were and go on with your task.";

impl DomainState {
    /// What follows the failures `task` has in a row. A task none of whose turns ran has nothing to
    /// hand over to a new session.
    pub fn next_host(&self, task: &TaskId) -> NextHost {
        let Some(t) = self.tasks.get(task) else { return NextHost::ResumesSession };
        let failures = &t.host_failures;
        if failures.in_row < HOST_FAILURES_IN_A_ROW {
            NextHost::ResumesSession
        } else if !failures.anew && failures.in_row < 2 * HOST_FAILURES_IN_A_ROW && self.ran_a_turn(task) {
            NextHost::StartsAnew
        } else {
            NextHost::CannotStart
        }
    }

    /// Whether the current execution of `task` started a turn.
    pub fn ran_a_turn(&self, task: &TaskId) -> bool {
        self.lifecycle_journal.get(task).is_some_and(|journal| journal.iter().rev()
            .take_while(|record| !matches!(record, LifecycleRecord::Admitted { .. }))
            .any(|record| matches!(record, LifecycleRecord::TurnStarted { .. })))
    }

    /// A host of `task` ended as `end` says: the failure is counted, and past the last way on the
    /// task cannot start.
    pub fn record_host_failure(&mut self, task: &TaskId, end: HostEnd, effects: &mut Vec<DomainEffect>, lifecycles: &mut Lifecycles) -> Result<()> {
        if end.counted_before {
            return Ok(());
        }
        let failure = end.outcome.is_failure();
        let Some(t) = self.tasks.get_mut(task) else { return Ok(()) };
        t.host_failures.record(end);
        if failure && self.next_host(task) == NextHost::CannotStart {
            self.enter_cannot_start(task, effects, lifecycles)?;
        }
        Ok(())
    }

    /// A host of `task` gave the result of a turn.
    pub(crate) fn host_gave_a_result(&mut self, task: &TaskId) {
        if let Some(t) = self.tasks.get_mut(task) {
            t.host_failures = HostFailures::default();
        }
    }

    /// Whether `task` is in the state `cannot_start`, held by the orchestrator's case.
    pub fn cannot_start(&self, task: &TaskId) -> bool {
        self.cannot_start_case(task).is_some()
    }

    pub(crate) fn cannot_start_case(&self, task: &TaskId) -> Option<InteractionId> {
        let case = self.tasks.get(task)?.host_failures.cannot_start.as_ref()?;
        self.lifecycle_of(task).ok()?.cards().iter().any(|(held, _)| *held == case).then(|| case.clone())
    }

    /// `task` goes to the state `cannot_start`: it lends the slot it owns, and the orchestrator has a case
    /// with how each of its last hosts ended. The user gets no card.
    pub fn enter_cannot_start(&mut self, task: &TaskId, effects: &mut Vec<DomainEffect>, lifecycles: &mut Lifecycles) -> Result<()> {
        let lifecycle = self.lifecycle(lifecycles, task)?;
        if lifecycle.cards().into_iter().any(|(card, _)| self.interactions.get(card).is_some_and(|card| is_stall_case(card) || retakes(card))) {
            return Ok(());
        }
        let case = stalled_card_id(task, lifecycle.generation(), &format!("cannot-start-{}", self.revision + 1));
        self.decide(lifecycles, task, LifecycleRecord::Paused { card: case.clone(), owner: Some(PauseOwner::Orchestrator) })?;
        let t = self.tasks.get_mut(task).expect("a task whose lifecycle paused exists");
        t.host_failures.in_row = t.host_failures.in_row.max(2 * HOST_FAILURES_IN_A_ROW);
        t.host_failures.cannot_start = Some(case.clone());
        let (title, ends) = (t.title.clone(), t.host_failures.ends.clone());
        let mut tried = String::new();
        for (index, end) in ends.iter().enumerate() {
            let error = if end.error.is_empty() { "no error" } else { &end.error };
            tried.push_str(&format!("\n{}. {}: {error}", index + 1, end.outcome.text()));
        }
        let body = format!("The node of Task “{title}” ({task}) cannot start: its last hosts failed in a row, in its session and in a new one.{tried}\n\n\
            This is never a question for the user. Alondra tries it once more after an update, when its account changes, when its account offers its model again or when the user writes to it. \
            Find why it fails and, once it can start, have it try again with settle_stall(case_id: \"{case}\", task_id: \"{task}\", outcome) and one instruction for the node.");
        let need = fit_title(&title, CardSpec::TITLED_NEED_MAX, |title| format!("“{title}” cannot start: find why and have it try again"));
        self.insert_system_card(stall_case(case, task, &need, body, self.revision + 1))?;
        let case = self.tasks[task].host_failures.cannot_start.clone();
        effects.push(DomainEffect::NotifyOrchestrator { interaction_id: case, request_id: None });
        Ok(())
    }

    /// Something that may have changed why `task` cannot start happened: one more host tries, told
    /// `written` when the user wrote it. False when the task can start.
    pub fn try_start_again(&mut self, task: &TaskId, written: Option<&str>, lifecycles: &mut Lifecycles) -> Result<bool> {
        let Some(case) = self.cannot_start_case(task) else { return Ok(false) };
        let owed = !self.lifecycle(lifecycles, task)?.pending_inputs().is_empty();
        let text = match written.map(str::trim).filter(|written| !written.is_empty()) {
            Some(written) => Some(written.to_owned()),
            None => (!owed).then(|| START_AGAIN_INSTRUCTION.to_owned()),
        };
        let record = match text {
            Some(text) => LifecycleRecord::Resumed { card: case.clone(), input: self.next_input(task), text: Some(text) },
            None => LifecycleRecord::PauseEnded { card: case.clone() },
        };
        self.decide(lifecycles, task, record)?;
        self.retire(&case);
        self.tasks.get_mut(task).expect("a held task exists").host_failures.cannot_start = None;
        Ok(true)
    }

    /// `read` replaces `known` as the models of an account: each task there that could not start and
    /// whose model is offered again tries once more.
    pub fn retry_offered_again(&mut self, known: &AccountModelCatalog, read: &AccountModelCatalog, lifecycles: &mut Lifecycles) -> Result<()> {
        let offers = |catalog: &AccountModelCatalog, model: &ModelSelection| catalog.resolve(&ModelCandidate { model: model.model.model.clone(), reasoning_effort: model.reasoning_effort.clone() }).is_ok();
        let back: Vec<TaskId> = self.tasks.values()
            .filter(|task| !task.over() && task.account_key() == read.account)
            .filter(|task| task.selection.as_ref().and_then(|selection| selection.effective.as_ref()).is_some_and(|model| !offers(known, model) && offers(read, model)))
            .map(|task| task.id.clone())
            .collect();
        for task in back {
            self.try_start_again(&task, None, lifecycles)?;
        }
        Ok(())
    }

    /// Alondra started as `release`: each task that another release could not start tries once more,
    /// and the cards that release left about a host it lost close with their tasks going on.
    pub fn recover_stopped_tasks(&mut self, release: &str, lifecycles: &mut Lifecycles) -> Result<()> {
        let tasks: Vec<TaskId> = self.tasks.values().filter(|task| !task.over()).map(|task| task.id.clone()).collect();
        for task in tasks {
            if self.tasks[&task].host_failures.ends.last().is_some_and(|end| end.release != release) && self.try_start_again(&task, None, lifecycles)? {
                continue;
            }
            let Some(card) = self.old_stop_card(&task) else { continue };
            if self.settle_host_lost(&card, RETAKE, None, lifecycles)? {
                self.retire(&card);
            }
        }
        Ok(())
    }

    /// The card a release that still showed them left on `task` about a host it lost. That of an
    /// account that is not signed in stays: the user signs it in.
    fn old_stop_card(&self, task: &TaskId) -> Option<InteractionId> {
        let lifecycle = self.lifecycle_of(task).ok()?;
        lifecycle.cards().into_iter().map(|(card, _)| card).find(|card| self.interactions.get(*card).is_some_and(|i| self.open(i) && matches!(i.system_card,
            Some(SystemCard::HostLost { signed_out: false } | SystemCard::SessionNeverStarts { .. } | SystemCard::WorktreeUnrecoverable | SystemCard::NewSessionCancelled)))).cloned()
    }
}
