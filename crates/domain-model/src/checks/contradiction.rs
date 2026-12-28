// implements: node-contradiction
//! What the provider reported and Alondra could not apply is a fact of the task's lifecycle, never
//! a line in a log. When it disagrees with what the lifecycle expects, the lifecycle takes the
//! recovery its count of contradictions in a row gives: it ends the open turn and wakes the node,
//! then a host that resumes the session takes over, then the orchestrator gets the case. Nothing
//! here measures time and nothing reaches the user.
use super::*;
use alondra_domain::{Contradiction, Evidence, HostState, Native, Recovery};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UnappliedEvidence {
    TurnEnd,
    Transport,
    Unreadable,
    StorageUncertain,
}

/// Why the owner of an execution ended with nobody holding it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OwnerEndCause {
    Panicked,
    Stopped,
}

/// How far a host's native process got, as its report says.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NativeRecord {
    #[default]
    Unstarted,
    Running,
    StreamEnded,
    Exited,
    SpawnFailed,
}

/// A host's own account of its session, as the daemon received it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HostReport {
    pub turn_open: bool,
    pub native: NativeRecord,
    pub outstanding_inputs: BTreeSet<String>,
    pub offered_inputs: BTreeSet<String>,
    pub open_decisions: BTreeSet<String>,
    pub idle: bool,
}
impl HostReport {
    /// The report as the lifecycle reads it; an input id the domain cannot hold is left out.
    pub fn state(&self) -> HostState {
        let inputs = |ids: &BTreeSet<String>| ids.iter().filter_map(|id| alondra_foundation::InputId::new(id.as_str()).ok()).collect();
        HostState {
            turn_open: self.turn_open,
            native: match self.native {
                NativeRecord::Unstarted => Native::Unstarted,
                NativeRecord::Running => Native::Running,
                NativeRecord::StreamEnded => Native::StreamEnded,
                NativeRecord::Exited => Native::Exited,
                NativeRecord::SpawnFailed => Native::SpawnFailed,
            },
            outstanding: inputs(&self.outstanding_inputs),
            offered: inputs(&self.offered_inputs),
            open_decisions: self.open_decisions.clone(),
            idle: self.idle,
        }
    }
}
impl From<UnappliedEvidence> for Evidence {
    fn from(evidence: UnappliedEvidence) -> Self {
        match evidence {
            UnappliedEvidence::TurnEnd => Self::TurnEnd,
            UnappliedEvidence::Transport => Self::Transport,
            UnappliedEvidence::Unreadable => Self::Unreadable,
            UnappliedEvidence::StorageUncertain => Self::StorageUncertain,
        }
    }
}
impl From<Evidence> for UnappliedEvidence {
    fn from(evidence: Evidence) -> Self {
        match evidence {
            Evidence::TurnEnd => Self::TurnEnd,
            Evidence::Transport => Self::Transport,
            Evidence::Unreadable => Self::Unreadable,
            Evidence::StorageUncertain => Self::StorageUncertain,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContradictionRecord {
    TurnEndUnapplied,
    HostLost,
    NeverOpened,
    InputVanished,
    StreamEndedMidTurn,
    NativeGone,
    HostUnreliable,
    TurnClosedByHost,
    OwnerEnded,
    ForceUnapplied,
    WakeUntaken,
    DecisionGone,
}
impl From<ContradictionRecord> for Contradiction {
    fn from(record: ContradictionRecord) -> Self {
        match record {
            ContradictionRecord::TurnEndUnapplied => Self::TurnEndUnapplied,
            ContradictionRecord::HostLost => Self::HostLost,
            ContradictionRecord::NeverOpened => Self::NeverOpened,
            ContradictionRecord::InputVanished => Self::InputVanished,
            ContradictionRecord::StreamEndedMidTurn => Self::StreamEndedMidTurn,
            ContradictionRecord::NativeGone => Self::NativeGone,
            ContradictionRecord::HostUnreliable => Self::HostUnreliable,
            ContradictionRecord::TurnClosedByHost => Self::TurnClosedByHost,
            ContradictionRecord::OwnerEnded => Self::OwnerEnded,
            ContradictionRecord::ForceUnapplied => Self::ForceUnapplied,
            ContradictionRecord::WakeUntaken => Self::WakeUntaken,
            ContradictionRecord::DecisionGone => Self::DecisionGone,
        }
    }
}
impl From<Contradiction> for ContradictionRecord {
    fn from(contradiction: Contradiction) -> Self {
        match contradiction {
            Contradiction::TurnEndUnapplied => Self::TurnEndUnapplied,
            Contradiction::HostLost => Self::HostLost,
            Contradiction::NeverOpened => Self::NeverOpened,
            Contradiction::InputVanished => Self::InputVanished,
            Contradiction::StreamEndedMidTurn => Self::StreamEndedMidTurn,
            Contradiction::NativeGone => Self::NativeGone,
            Contradiction::HostUnreliable => Self::HostUnreliable,
            Contradiction::TurnClosedByHost => Self::TurnClosedByHost,
            Contradiction::OwnerEnded => Self::OwnerEnded,
            Contradiction::ForceUnapplied => Self::ForceUnapplied,
            Contradiction::WakeUntaken => Self::WakeUntaken,
            Contradiction::DecisionGone => Self::DecisionGone,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecoveryRecord {
    CloseTurn,
    HandAgain,
    ReplaceHost,
    OpenCase,
    TakeOver,
    Wake,
    AbortDecision,
}
impl From<RecoveryRecord> for Recovery {
    fn from(record: RecoveryRecord) -> Self {
        match record {
            RecoveryRecord::CloseTurn => Self::CloseTurn,
            RecoveryRecord::HandAgain => Self::HandAgain,
            RecoveryRecord::TakeOver => Self::TakeOver,
            RecoveryRecord::Wake => Self::Wake,
            RecoveryRecord::AbortDecision => Self::AbortDecision,
            RecoveryRecord::ReplaceHost => Self::ReplaceHost,
            RecoveryRecord::OpenCase => Self::OpenCase,
        }
    }
}
impl From<Recovery> for RecoveryRecord {
    fn from(recovery: Recovery) -> Self {
        match recovery {
            Recovery::CloseTurn => Self::CloseTurn,
            Recovery::HandAgain => Self::HandAgain,
            Recovery::TakeOver => Self::TakeOver,
            Recovery::Wake => Self::Wake,
            Recovery::AbortDecision => Self::AbortDecision,
            Recovery::ReplaceHost => Self::ReplaceHost,
            Recovery::OpenCase => Self::OpenCase,
        }
    }
}

impl DomainState {
    /// The provider of `task`'s execution `generation` reported `evidence` that Alondra could not
    /// apply: the lifecycle records it, and takes its recovery when it contradicts what it expects.
    pub fn record_unapplied_evidence(&mut self, task: &TaskId, generation: u64, evidence: UnappliedEvidence,
        effects: &mut Vec<DomainEffect>, lifecycles: &mut Lifecycles) -> Result<()> {
        self.sdk_execution(task, generation, lifecycles)?;
        let lifecycle = self.lifecycle(lifecycles, task)?;
        let contradiction = match evidence {
            UnappliedEvidence::StorageUncertain => lifecycle.contradicts(Contradiction::HostUnreliable).then_some(Contradiction::HostUnreliable),
            _ => lifecycle.contradiction(evidence.into()),
        };
        match contradiction {
            Some(contradiction) => self.contradicted(task, generation, contradiction, None, None, effects, lifecycles),
            None => self.decide(lifecycles, task, LifecycleRecord::EvidenceUnapplied { evidence }),
        }
    }

    /// The host of `task`'s execution `generation` reported its own state: when it contradicts what
    /// the lifecycle expects, the lifecycle takes its recovery; otherwise nothing is recorded.
    /// `handed` is the text of the input the lifecycle waits for that host to read.
    pub fn record_host_state(&mut self, task: &TaskId, generation: u64, report: &HostReport, handed: Option<&str>,
        effects: &mut Vec<DomainEffect>, lifecycles: &mut Lifecycles) -> Result<()> {
        self.sdk_execution(task, generation, lifecycles)?;
        let lifecycle = self.lifecycle(lifecycles, task)?;
        let state = report.state();
        let gone = lifecycle.gone_decision(&state);
        match lifecycle.contradiction_of(&state) {
            Some(contradiction) => self.contradicted(task, generation, contradiction, handed, gone, effects, lifecycles),
            None => Ok(()),
        }
    }

    /// The owner of `task`'s execution `generation` ended, as `cause` says, with nobody holding the
    /// execution: when it still runs work, a new owner takes it over.
    pub fn record_owner_ended(&mut self, task: &TaskId, generation: u64, effects: &mut Vec<DomainEffect>, lifecycles: &mut Lifecycles) -> Result<()> {
        self.sdk_execution(task, generation, lifecycles)?;
        self.contradicted_if(task, generation, Contradiction::OwnerEnded, effects, lifecycles)
    }

    /// The host of `task`'s execution `generation` did not take the forced stop of its turn, so no
    /// end of that host will follow it.
    pub fn record_force_unapplied(&mut self, task: &TaskId, generation: u64, effects: &mut Vec<DomainEffect>, lifecycles: &mut Lifecycles) -> Result<()> {
        self.sdk_execution(task, generation, lifecycles)?;
        self.contradicted_if(task, generation, Contradiction::ForceUnapplied, effects, lifecycles)
    }

    /// The provider of `task`'s execution `generation` said it is idle: work of the node's own
    /// that ended with no turn taking up its notice has the node told now.
    pub fn record_provider_idle(&mut self, task: &TaskId, generation: u64, effects: &mut Vec<DomainEffect>, lifecycles: &mut Lifecycles) -> Result<()> {
        self.sdk_execution(task, generation, lifecycles)?;
        let paused = self.tasks.get(task).and_then(|task| task.agent_id.as_ref()).is_some_and(|agent| self.node_pause(agent).is_some_and(|pause| !pause.released));
        if paused {
            return Ok(());
        }
        self.contradicted_if(task, generation, Contradiction::WakeUntaken, effects, lifecycles)
    }

    fn contradicted_if(&mut self, task: &TaskId, generation: u64, contradiction: Contradiction, effects: &mut Vec<DomainEffect>, lifecycles: &mut Lifecycles) -> Result<()> {
        if !self.lifecycle(lifecycles, task)?.contradicts(contradiction) {
            return Ok(());
        }
        self.contradicted(task, generation, contradiction, None, None, effects, lifecycles)
    }

    /// The lifecycle of `task` disagrees with its host or provider as `contradiction` says, and
    /// takes the recovery its count of contradictions in a row gives. `handed` is the text of the
    /// pending input a recovery hands again, and `gone` the epoch of the decision one ends.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn contradicted(&mut self, task: &TaskId, generation: u64, contradiction: Contradiction, handed: Option<&str>, gone: Option<u64>,
        effects: &mut Vec<DomainEffect>, lifecycles: &mut Lifecycles) -> Result<()> {
        let lifecycle = self.lifecycle(lifecycles, task)?;
        let recovery = lifecycle.recovery(contradiction);
        let turn = lifecycle.turn().map(|turn| turn.as_str().to_owned());
        let input = lifecycle.handed_input().cloned();
        let text = handed.map(str::to_owned);
        if recovery == Recovery::HandAgain && (input.is_none() || text.is_none()) {
            return Err(DomainError::new("conflict", format!("Task {task} has no handed input whose text Alondra knows to hand again")));
        }
        let case = stalled_card_id(task, generation, &format!("contradiction-{}", self.lifecycle_journal.get(task).map_or(0, |journal| journal.len())));
        self.decide(lifecycles, task, LifecycleRecord::Contradicted { contradiction: contradiction.into(), recovery: recovery.into() })?;
        let cause = EmptyTurn::Contradicted(contradiction);
        match (recovery, turn, input) {
            (Recovery::ReplaceHost | Recovery::TakeOver, _, _) => Ok(()),
            (Recovery::Wake, _, _) => {
                let record = LifecycleRecord::Told { input: self.next_input(task), text: Some(WORK_ENDED.to_owned()), answers: None };
                self.decide(lifecycles, task, record)
            }
            (Recovery::AbortDecision, _, _) => {
                let epoch = gone.ok_or_else(|| DomainError::new("conflict", format!("Task {task} waits on no decision its host stopped listing")))?;
                let (records, unheard) = self.decision_end_guard(&Actor::System, task, generation, epoch, false)?;
                if unheard.is_some() {
                    return Err(DomainError::new("conflict", format!("The decision at {epoch} of task {task} would end with nothing explaining its next step")));
                }
                records.into_iter().try_for_each(|record| self.decide(lifecycles, task, record))
            }
            (Recovery::HandAgain, _, Some(input)) => {
                let record = LifecycleRecord::HandoffResent { input: input.as_str().into(), resent: self.next_input(task), text };
                self.decide(lifecycles, task, record)
            }
            (Recovery::CloseTurn | Recovery::OpenCase, Some(turn), _) => {
                self.finish_observed_turn(task, generation, &turn, None, None, true, Some(cause), recovery == Recovery::CloseTurn, effects, lifecycles)
            }
            _ => {
                let owner = if self.stops_for_the_user(task) { PauseOwner::User } else { PauseOwner::Orchestrator };
                self.decide(lifecycles, task, LifecycleRecord::Paused { card: case.clone(), owner: Some(owner) })?;
                self.open_stall_on(task, case, cause, effects)
            }
        }
    }
}
