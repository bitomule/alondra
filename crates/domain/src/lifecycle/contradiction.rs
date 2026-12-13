//! A node is stuck when what its lifecycle expects and what its host or provider reported
//! disagree. Each disagreement is a typed fact the lifecycle checks against its own state, and
//! the recovery it takes is decided by how many came in a row with no progress between them,
//! never by time.
use super::*;

/// What the provider reported and the lifecycle could not apply.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Evidence {
    TurnEnd,
    /// The native process, or the connection to it, was lost.
    Transport,
    /// What the provider's normalizer could not read.
    Unreadable,
    /// The host marked its own storage uncertain: nothing it records can be trusted.
    StorageUncertain,
}

/// How far the host's native process got, by the host's own account.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Native {
    Unstarted,
    Running,
    /// The provider's stream ended; its process may still run.
    StreamEnded,
    Exited,
    /// The process never started.
    SpawnFailed,
}

/// The host's own account of its session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostState {
    pub turn_open: bool,
    pub native: Native,
    /// The inputs the host was handed and still holds.
    pub outstanding: BTreeSet<InputId>,
    /// The last inputs the host was handed at all.
    pub offered: BTreeSet<InputId>,
    pub open_decisions: BTreeSet<String>,
    pub idle: bool,
}

/// A disagreement between the lifecycle and its host or provider.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Contradiction {
    /// The provider ended a turn the lifecycle could not end, and its turn stays open.
    TurnEndUnapplied,
    /// The execution runs work and no host can be taken over for it.
    HostLost,
    /// The host's native process never opened the session: it failed to start, or exited or
    /// ended its stream before the provider said it was ready.
    NeverOpened,
    /// The host was handed the pending input and holds it no longer, with no turn running.
    InputVanished,
    /// The provider's stream ended while the lifecycle's turn runs.
    StreamEndedMidTurn,
    /// The native process exited while the execution runs, or holds an input it was handed.
    NativeGone,
    /// The host marked its own storage uncertain.
    HostUnreliable,
    /// The host runs no turn and holds no input while the lifecycle's turn runs.
    TurnClosedByHost,
    /// The owner of the execution ended, a panic included, while the execution runs work.
    OwnerEnded,
    /// The host did not take the forced stop the user asked for: no end of the host will follow.
    ForceUnapplied,
    /// The provider says it is idle while the work of the node's own that ended waits for a turn
    /// to take up its notice.
    WakeUntaken,
    /// The host no longer lists a decision the lifecycle waits for it to settle.
    DecisionGone,
}

/// What Alondra does about a contradiction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Recovery {
    /// The open turn ends as a turn that explains nothing, which hands the node back its turn.
    CloseTurn,
    /// The pending input goes again to the same host, with the same text, as a new input.
    HandAgain,
    /// A host that resumes the same session takes the place of the current one.
    ReplaceHost,
    /// A new owner takes the execution over: it adopts the host that still runs, or replaces it.
    TakeOver,
    /// The node is told at once that its own work ended.
    Wake,
    /// The decision ends without an answer reaching the provider, as one the provider cancelled.
    AbortDecision,
    /// The open turn ends and the orchestrator gets the case.
    OpenCase,
}

/// How many recoveries in a row, with no progress between them, come before the case.
pub const RECOVERIES: u8 = 2;

impl Contradiction {
    fn natural(self) -> Recovery {
        match self {
            Self::TurnEndUnapplied | Self::TurnClosedByHost => Recovery::CloseTurn,
            Self::InputVanished => Recovery::HandAgain,
            Self::OwnerEnded => Recovery::TakeOver,
            Self::WakeUntaken => Recovery::Wake,
            Self::DecisionGone => Recovery::AbortDecision,
            Self::ForceUnapplied
            | Self::HostLost | Self::NeverOpened | Self::StreamEndedMidTurn | Self::NativeGone | Self::HostUnreliable => Recovery::ReplaceHost,
        }
    }
    /// Whether the lifecycle holds a turn open when it disagrees this way.
    fn in_turn(self) -> bool {
        matches!(self, Self::TurnEndUnapplied | Self::TurnClosedByHost)
    }
}

impl Recovery {
    /// Whether the recovery ends the open turn itself, with the turn end recorded right after it.
    pub fn ends_turn(self) -> bool {
        matches!(self, Self::CloseTurn | Self::OpenCase)
    }
    /// Whether a record of its own comes right after the recovery: the end of the turn it ends,
    /// the input it hands again, the notice it tells, the decision it ends, or the pause on the
    /// orchestrator's case.
    pub(super) fn followed(self) -> bool {
        !matches!(self, Self::ReplaceHost | Self::TakeOver)
    }
    /// The one contradiction this recovery belongs to, for a recovery no other one takes.
    fn only_for(self) -> Option<Contradiction> {
        match self {
            Self::HandAgain => Some(Contradiction::InputVanished),
            Self::TakeOver => Some(Contradiction::OwnerEnded),
            Self::Wake => Some(Contradiction::WakeUntaken),
            Self::AbortDecision => Some(Contradiction::DecisionGone),
            Self::CloseTurn | Self::ReplaceHost | Self::OpenCase => None,
        }
    }
}

impl TaskLifecycle {
    /// How many contradictions came in a row with no progress between them.
    pub fn recoveries(&self) -> u8 {
        self.recoveries
    }

    /// Whether the last recovery asked for a host that resumes the session, and the current host
    /// has not ended since.
    pub fn replaces_host(&self) -> bool {
        self.replacing
    }

    /// The contradiction `evidence` shows against what the lifecycle expects, if any.
    pub fn contradiction(&self, evidence: Evidence) -> Option<Contradiction> {
        let execution = self.session()?;
        let turn_open = execution.resource == ResourceEvidence::Available && matches!(execution.activity, Activity::Turn { .. });
        (evidence == Evidence::TurnEnd && turn_open && !matches!(self.state, State::Finishing(_))).then_some(Contradiction::TurnEndUnapplied)
    }

    /// The contradiction the host's own account `state` shows against what the lifecycle expects,
    /// if any. A turn whose stop the lifecycle asked for expects the host to end, and a host being
    /// replaced is already on its way out.
    pub fn contradiction_of(&self, state: &HostState) -> Option<Contradiction> {
        let execution = self.session()?;
        if matches!(self.state, State::Finishing(_)) || execution.host_released || self.replacing {
            return None;
        }
        let gone = matches!(state.native, Native::Exited | Native::SpawnFailed);
        let ended = state.native == Native::StreamEnded;
        let running = state.native == Native::Running;
        if let Activity::Launching(_) = execution.activity {
            return (execution.resource == ResourceEvidence::Reserved && (gone || ended)).then_some(Contradiction::NeverOpened);
        }
        if execution.resource != ResourceEvidence::Available {
            return None;
        }
        let found = self.contradiction_of_activity(state, gone, ended, running);
        if found.is_some() || !running || !works(&execution.activity) {
            return found;
        }
        self.gone_decision(state).map(|_| Contradiction::DecisionGone)
    }

    fn contradiction_of_activity(&self, state: &HostState, gone: bool, ended: bool, running: bool) -> Option<Contradiction> {
        let execution = self.session()?;
        match &execution.activity {
            Activity::Turn { stop: TurnStop::Running, .. } if ended => Some(Contradiction::StreamEndedMidTurn),
            Activity::Turn { stop: TurnStop::Running, .. } if gone => Some(Contradiction::NativeGone),
            Activity::Turn { stop: TurnStop::Running, .. } => (running && !state.turn_open && state.outstanding.is_empty()).then_some(Contradiction::TurnClosedByHost),
            Activity::OwnWork { .. } | Activity::InputPending(_) if gone || ended => Some(Contradiction::NativeGone),
            Activity::InputPending(input) => (running && !state.turn_open && state.offered.contains(input) && !state.outstanding.contains(input))
                .then_some(Contradiction::InputVanished),
            _ => None,
        }
    }

    /// The epoch of the first decision the user answered that the host, by its own account, no
    /// longer waits on: the provider settled or cancelled it, and Alondra never heard.
    pub fn gone_decision(&self, state: &HostState) -> Option<u64> {
        let execution = self.session()?;
        let generation = self.execution()?.generation();
        execution.callbacks.iter().find_map(|callback| match callback {
            CallbackState::Answered(id) | CallbackState::Decided(id) => decision_epoch(generation, id)
                .filter(|epoch| !state.open_decisions.contains(&epoch.to_string())),
            CallbackState::AwaitingAnswer(_) => None,
        })
    }

    /// Whether the work of the node's own ended and its notice waits for a turn to take it up,
    /// with nothing else the node waits on.
    pub fn wake_untaken(&self) -> bool {
        let Some(execution) = self.session() else { return false };
        execution.resource == ResourceEvidence::Available
            && matches!(execution.activity, Activity::Continuation(_))
            && execution.inbox.is_empty()
            && self.cards().is_empty()
            && self.awaits().is_none()
    }

    /// The input the lifecycle waits for its host to read.
    pub fn handed_input(&self) -> Option<&InputId> {
        match &self.session()?.activity {
            Activity::InputPending(input) => Some(input),
            _ => None,
        }
    }

    /// The recovery the next `contradiction` takes: its own the first time, then a new host, then
    /// the orchestrator's case.
    pub fn recovery(&self, contradiction: Contradiction) -> Recovery {
        match self.recoveries {
            0 => contradiction.natural(),
            count if count < RECOVERIES => Recovery::ReplaceHost,
            _ => Recovery::OpenCase,
        }
    }

    /// Whether the lifecycle is in the state `contradiction` disagrees with.
    pub fn contradicts(&self, contradiction: Contradiction) -> bool {
        let live = !matches!(self.state, State::Finishing(_));
        let Some(execution) = self.session().filter(|_| live) else { return false };
        let turn = execution.resource == ResourceEvidence::Available && matches!(execution.activity, Activity::Turn { .. });
        match contradiction {
            Contradiction::TurnEndUnapplied | Contradiction::TurnClosedByHost => turn,
            Contradiction::HostLost | Contradiction::NativeGone => !execution.activity.rests(),
            Contradiction::StreamEndedMidTurn => turn,
            Contradiction::NeverOpened => matches!(execution.activity, Activity::Launching(_)),
            Contradiction::InputVanished => matches!(execution.activity, Activity::InputPending(_)),
            Contradiction::HostUnreliable => !execution.host_released,
            Contradiction::OwnerEnded => !execution.activity.rests() && !execution.host_released,
            Contradiction::ForceUnapplied => execution.resource == ResourceEvidence::Available
                && matches!(execution.activity, Activity::Turn { stop: TurnStop::ForceRequested, .. }),
            Contradiction::WakeUntaken => self.wake_untaken(),
            Contradiction::DecisionGone => execution.resource == ResourceEvidence::Available
                && works(&execution.activity)
                && execution.callbacks.iter().any(|callback| matches!(callback, CallbackState::Answered(_) | CallbackState::Decided(_))),
        }
    }

    pub(super) fn contradicted(&mut self, contradiction: Contradiction, recovery: Recovery) -> Result<(), Refusal> {
        if !self.contradicts(contradiction)
            || recovery == Recovery::CloseTurn && !contradiction.in_turn()
            || recovery.only_for().is_some_and(|only| only != contradiction) {
            return Err(Refusal::InvalidState);
        }
        if recovery != self.recovery(contradiction) {
            return Err(Refusal::CorrelationMismatch);
        }
        self.recoveries = self.recoveries.saturating_add(1);
        self.replacing = recovery == Recovery::ReplaceHost;
        Ok(())
    }

    pub(super) fn evidence_unapplied(&self) -> Result<(), Refusal> {
        self.session().map(drop).ok_or(Refusal::InvalidState)
    }
}

/// Whether `event` leaves the count of recoveries as it was: a contradiction and the turn end its
/// recovery records, and what neither the node's own result nor anyone told the task. A turn the
/// provider ended, a question, work of the node's own, an input, a card or a delivery is progress;
/// the notice a recovery tells the node is not.
pub(super) fn keeps_recoveries(event: &Event, ending: bool) -> bool {
    match event {
        Event::Contradicted { .. } | Event::EvidenceUnapplied { .. } => true,
        Event::ResendUntaken { .. } | Event::Pause { .. } | Event::Tell { .. } => ending,
        Event::Runtime { fact, .. } => match fact {
            RuntimeFact::TurnEnded { .. } => ending,
            RuntimeFact::Ask { .. }
            | RuntimeFact::WorkStarted { .. }
            | RuntimeFact::WorkEnded { .. }
            | RuntimeFact::ContinuationConsumed { .. }
            | RuntimeFact::CallbackSettled { .. }
            | RuntimeFact::AnsweredByPolicy { .. } => false,
            _ => true,
        },
        _ => matches!(event, Event::RequestControl { .. } | Event::DrainObserved { .. } | Event::AwaitEnded { .. } | Event::Unfinished { .. } | Event::HostReleased | Event::HostRetaken | Event::CommandsStopped { .. }),
    }
}

/// Whether a turn or the node's own work runs, the only activities an answered decision is
/// delivered to.
fn works(activity: &Activity) -> bool {
    matches!(activity, Activity::Turn { stop: TurnStop::Running, .. } | Activity::OwnWork { .. })
}
