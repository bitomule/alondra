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
            Self::HostLost | Self::NeverOpened | Self::StreamEndedMidTurn | Self::NativeGone | Self::HostUnreliable => Recovery::ReplaceHost,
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
    /// the input it hands again, or the pause on the orchestrator's case.
    pub(super) fn followed(self) -> bool {
        self != Self::ReplaceHost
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
        }
    }

    pub(super) fn contradicted(&mut self, contradiction: Contradiction, recovery: Recovery) -> Result<(), Refusal> {
        if !self.contradicts(contradiction)
            || recovery == Recovery::CloseTurn && !contradiction.in_turn()
            || recovery == Recovery::HandAgain && contradiction != Contradiction::InputVanished {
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
/// provider ended, a question, work of the node's own, an input, a card or a delivery is progress.
pub(super) fn keeps_recoveries(event: &Event, ending: bool) -> bool {
    match event {
        Event::Contradicted { .. } | Event::EvidenceUnapplied { .. } => true,
        Event::ResendUntaken { .. } | Event::Pause { .. } => ending,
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
        _ => matches!(event, Event::RequestControl { .. } | Event::DrainObserved { .. } | Event::AwaitEnded { .. } | Event::Unfinished { .. } | Event::HostReleased | Event::HostRetaken),
    }
}
