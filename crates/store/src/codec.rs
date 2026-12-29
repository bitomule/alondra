use crate::{Error, Result};
use alondra_domain::*;
use alondra_foundation::{AgentId, InteractionId, TaskId};
use serde::{Deserialize, Serialize};

/// The decision `events` recorded for `callback`: the decision of the card asked with it, or the
/// one its own rules took.
pub(super) fn decided(events: Vec<String>, callback: &CallbackId) -> Result<Option<Decision>> {
    let mut cards = std::collections::BTreeSet::new();
    let mut found = None;
    for event in events {
        match serde_json::from_str::<EventRecord>(&event).map_err(|_| Error::CorruptJournal)? {
            EventRecord::Runtime { fact: FactRecord::Ask { card, callback: asked, .. }, .. } if asked == callback.as_str() => {
                cards.insert(card);
            }
            EventRecord::Runtime { fact: FactRecord::AnsweredByPolicy { callback: answered, decision }, .. } if answered == callback.as_str() => {
                found = Some(decision.into());
            }
            EventRecord::MoveCard { from, to } if cards.contains(&from) => {
                cards.insert(to);
            }
            EventRecord::KeepQuestion { card } => {
                cards.remove(&card);
            }
            EventRecord::Decide { card, decision } if cards.contains(&card) => found = Some(decision.into()),
            _ => {}
        }
    }
    Ok(found)
}

pub(super) fn encode(event: &Event) -> Result<String> {
    struct Bounded(Vec<u8>);
    impl std::io::Write for Bounded {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            if bytes.len() > crate::MAX_PAYLOAD - self.0.len() {
                return Err(std::io::Error::other("journal event capacity"));
            }
            self.0.extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut writer = Bounded(vec![]);
    serde_json::to_writer(&mut writer, &EventRecord::from(event))
        .map_err(|_| Error::InvalidInput)?;
    String::from_utf8(writer.0).map_err(|_| Error::InvalidInput)
}

#[derive(Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "data",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub(super) enum WaitRecord {
    Question,
    Permission,
    Pause,
    Recovery,
    Unheard,
    Doubt,
    Dropped,
}
impl From<&WaitReason> for WaitRecord {
    fn from(event: &WaitReason) -> Self {
        match event {
            WaitReason::Question => Self::Question,
            WaitReason::Permission => Self::Permission,
            WaitReason::Pause => Self::Pause,
            WaitReason::Recovery => Self::Recovery,
            WaitReason::Unheard => Self::Unheard,
            WaitReason::Doubt => Self::Doubt,
            WaitReason::Dropped => Self::Dropped,
        }
    }
}
impl From<WaitRecord> for WaitReason {
    fn from(event: WaitRecord) -> Self {
        match event {
            WaitRecord::Question => Self::Question,
            WaitRecord::Permission => Self::Permission,
            WaitRecord::Pause => Self::Pause,
            WaitRecord::Recovery => Self::Recovery,
            WaitRecord::Unheard => Self::Unheard,
            WaitRecord::Doubt => Self::Doubt,
            WaitRecord::Dropped => Self::Dropped,
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "data",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub(super) enum PlanReviewOutcomeRecord {
    Unchanged,
    PlanChanged,
    Cancelled,
    KeptByUser,
}
impl From<PlanReviewOutcome> for PlanReviewOutcomeRecord {
    fn from(outcome: PlanReviewOutcome) -> Self {
        match outcome {
            PlanReviewOutcome::Unchanged => Self::Unchanged,
            PlanReviewOutcome::PlanChanged => Self::PlanChanged,
            PlanReviewOutcome::Cancelled => Self::Cancelled,
            PlanReviewOutcome::KeptByUser => Self::KeptByUser,
        }
    }
}
impl From<PlanReviewOutcomeRecord> for PlanReviewOutcome {
    fn from(record: PlanReviewOutcomeRecord) -> Self {
        match record {
            PlanReviewOutcomeRecord::Unchanged => Self::Unchanged,
            PlanReviewOutcomeRecord::PlanChanged => Self::PlanChanged,
            PlanReviewOutcomeRecord::Cancelled => Self::Cancelled,
            PlanReviewOutcomeRecord::KeptByUser => Self::KeptByUser,
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "data",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub(super) enum PostMergeFactRecord {
    NodeDeclaredEnd,
    Cleanup,
    UserDecision,
    SessionOver,
    TurnEnded,
}
impl From<&PostMergeFact> for PostMergeFactRecord {
    fn from(fact: &PostMergeFact) -> Self {
        match fact {
            PostMergeFact::NodeDeclaredEnd => Self::NodeDeclaredEnd,
            PostMergeFact::Cleanup => Self::Cleanup,
            PostMergeFact::UserDecision => Self::UserDecision,
            PostMergeFact::SessionOver => Self::SessionOver,
            PostMergeFact::TurnEnded => Self::TurnEnded,
        }
    }
}
impl From<PostMergeFactRecord> for PostMergeFact {
    fn from(fact: PostMergeFactRecord) -> Self {
        match fact {
            PostMergeFactRecord::NodeDeclaredEnd => Self::NodeDeclaredEnd,
            PostMergeFactRecord::Cleanup => Self::Cleanup,
            PostMergeFactRecord::UserDecision => Self::UserDecision,
            PostMergeFactRecord::SessionOver => Self::SessionOver,
            PostMergeFactRecord::TurnEnded => Self::TurnEnded,
        }
    }
}

fn of_the_orchestrator() -> bool {
    true
}

fn is_of_the_orchestrator(stalled: &bool) -> bool {
    *stalled
}

fn is_false(value: &bool) -> bool {
    !value
}

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum OwnerRecord {
    User,
    Gate,
    Machine,
    Disk,
    Usage,
    ClaudeApi,
    Github,
    Orchestrator,
}
impl From<Owner> for OwnerRecord {
    fn from(owner: Owner) -> Self {
        match owner {
            Owner::User => Self::User,
            Owner::Capacity(Capacity::Gate) => Self::Gate,
            Owner::Capacity(Capacity::Machine) => Self::Machine,
            Owner::Capacity(Capacity::Disk) => Self::Disk,
            Owner::Capacity(Capacity::Usage) => Self::Usage,
            Owner::Capacity(Capacity::ClaudeApi) => Self::ClaudeApi,
            Owner::Capacity(Capacity::Github) => Self::Github,
            Owner::Orchestrator => Self::Orchestrator,
        }
    }
}
impl From<OwnerRecord> for Owner {
    fn from(record: OwnerRecord) -> Self {
        match record {
            OwnerRecord::User => Self::User,
            OwnerRecord::Gate => Self::Capacity(Capacity::Gate),
            OwnerRecord::Machine => Self::Capacity(Capacity::Machine),
            OwnerRecord::Disk => Self::Capacity(Capacity::Disk),
            OwnerRecord::Usage => Self::Capacity(Capacity::Usage),
            OwnerRecord::ClaudeApi => Self::Capacity(Capacity::ClaudeApi),
            OwnerRecord::Github => Self::Capacity(Capacity::Github),
            OwnerRecord::Orchestrator => Self::Orchestrator,
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "data",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub(super) enum PermissionModeRecord {
    Default,
    Plan,
    DontAsk,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "data",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub(super) enum DecisionRecord {
    Allow,
    Answers { answers: Vec<String> },
    Deny { message: String },
    Accept {
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        content: Option<serde_json::Map<String, serde_json::Value>>,
    },
    Decline,
    Superseded,
    HandedOver,
}
impl From<&Decision> for DecisionRecord {
    fn from(decision: &Decision) -> Self {
        match decision {
            Decision::Allow => Self::Allow,
            Decision::Answers { answers } => Self::Answers {
                answers: answers.clone(),
            },
            Decision::Deny { message } => Self::Deny {
                message: message.clone(),
            },
            Decision::Accept { text, content } => Self::Accept {
                text: text.clone(),
                content: content.clone(),
            },
            Decision::Decline => Self::Decline,
            Decision::Superseded => Self::Superseded,
            Decision::HandedOver => Self::HandedOver,
        }
    }
}
impl From<DecisionRecord> for Decision {
    fn from(record: DecisionRecord) -> Self {
        match record {
            DecisionRecord::Allow => Self::Allow,
            DecisionRecord::Answers { answers } => Self::Answers { answers },
            DecisionRecord::Deny { message } => Self::Deny { message },
            DecisionRecord::Accept { text, content } => Self::Accept { text, content },
            DecisionRecord::Decline => Self::Decline,
            DecisionRecord::Superseded => Self::Superseded,
            DecisionRecord::HandedOver => Self::HandedOver,
        }
    }
}
#[derive(Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "data",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub(super) enum ControlRecord {
    Interrupt { turn: Option<String> },
    ForceStop { turn: String },
    SetModel { model: String },
    SetPermissionMode { mode: PermissionModeRecord },
    ReadMcpStatus,
    ReconnectMcp { server: String },
    StartMcpSignIn { server: String },
    ClearMcpSignIn { server: String },
}
impl From<&Control> for ControlRecord {
    fn from(control: &Control) -> Self {
        match control {
            Control::Interrupt { turn } => Self::Interrupt {
                turn: turn.as_ref().map(|turn| turn.as_str().to_owned()),
            },
            Control::ForceStop { turn } => Self::ForceStop {
                turn: turn.as_str().to_owned(),
            },
            Control::SetModel { model } => Self::SetModel {
                model: model.clone(),
            },
            Control::SetPermissionMode { mode } => Self::SetPermissionMode {
                mode: match mode {
                    PermissionMode::Default => PermissionModeRecord::Default,
                    PermissionMode::Plan => PermissionModeRecord::Plan,
                    PermissionMode::DontAsk => PermissionModeRecord::DontAsk,
                },
            },
            Control::ReadMcpStatus => Self::ReadMcpStatus,
            Control::ReconnectMcp { server } => Self::ReconnectMcp { server: server.clone() },
            Control::StartMcpSignIn { server } => Self::StartMcpSignIn { server: server.clone() },
            Control::ClearMcpSignIn { server } => Self::ClearMcpSignIn { server: server.clone() },
        }
    }
}
impl ControlRecord {
    fn decode(self) -> Result<Control> {
        Ok(match self {
            ControlRecord::Interrupt { turn } => Control::Interrupt {
                turn: turn
                    .map(|turn| TurnId::new(turn).map_err(Error::from))
                    .transpose()?,
            },
            ControlRecord::ForceStop { turn } => Control::ForceStop {
                turn: TurnId::new(turn).map_err(Error::from)?,
            },
            ControlRecord::SetModel { model } => Control::SetModel { model },
            ControlRecord::SetPermissionMode { mode } => Control::SetPermissionMode {
                mode: match mode {
                    PermissionModeRecord::Default => PermissionMode::Default,
                    PermissionModeRecord::Plan => PermissionMode::Plan,
                    PermissionModeRecord::DontAsk => PermissionMode::DontAsk,
                },
            },
            ControlRecord::ReadMcpStatus => Control::ReadMcpStatus,
            ControlRecord::ReconnectMcp { server } => Control::ReconnectMcp { server },
            ControlRecord::StartMcpSignIn { server } => Control::StartMcpSignIn { server },
            ControlRecord::ClearMcpSignIn { server } => Control::ClearMcpSignIn { server },
        })
    }
}

#[derive(Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "data",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub(super) enum FinishRecord {
    Complete,
    Cancel,
}
impl From<&FinishIntent> for FinishRecord {
    fn from(event: &FinishIntent) -> Self {
        match event {
            FinishIntent::Complete => Self::Complete,
            FinishIntent::Cancel => Self::Cancel,
        }
    }
}
impl From<FinishRecord> for FinishIntent {
    fn from(event: FinishRecord) -> Self {
        match event {
            FinishRecord::Complete => Self::Complete,
            FinishRecord::Cancel => Self::Cancel,
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "data",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub(super) enum DrainRecord {
    Execution(String),
    Work(String),
    Callback(String),
    Merge(String),
    Cleanup(String),
    ExternalEffect(String),
    PostMerge(String),
}
impl From<&DrainObligation> for DrainRecord {
    fn from(event: &DrainObligation) -> Self {
        match event {
            DrainObligation::Execution(value) => Self::Execution(value.as_str().to_owned()),
            DrainObligation::Work(value) => Self::Work(value.as_str().to_owned()),
            DrainObligation::Callback(value) => Self::Callback(value.as_str().to_owned()),
            DrainObligation::Merge(value) => Self::Merge(value.as_str().to_owned()),
            DrainObligation::Cleanup(value) => Self::Cleanup(value.as_str().to_owned()),
            DrainObligation::ExternalEffect(value) => {
                Self::ExternalEffect(value.as_str().to_owned())
            }
            DrainObligation::PostMerge(value) => Self::PostMerge(value.as_str().to_owned()),
        }
    }
}
impl DrainRecord {
    fn decode(self) -> Result<DrainObligation> {
        Ok(match self {
            DrainRecord::Execution(value) => {
                DrainObligation::Execution(InstanceId::new(value).map_err(Error::from)?)
            }
            DrainRecord::Work(value) => {
                DrainObligation::Work(WorkId::new(value).map_err(Error::from)?)
            }
            DrainRecord::Callback(value) => {
                DrainObligation::Callback(CallbackId::new(value).map_err(Error::from)?)
            }
            DrainRecord::Merge(value) => {
                DrainObligation::Merge(OperationId::new(value).map_err(Error::from)?)
            }
            DrainRecord::Cleanup(value) => {
                DrainObligation::Cleanup(OperationId::new(value).map_err(Error::from)?)
            }
            DrainRecord::ExternalEffect(value) => {
                DrainObligation::ExternalEffect(OperationId::new(value).map_err(Error::from)?)
            }
            DrainRecord::PostMerge(value) => {
                DrainObligation::PostMerge(OperationId::new(value).map_err(Error::from)?)
            }
        })
    }
}

#[derive(Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "data",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub(super) enum AwaitRecord {
    Instruction,
    User(String),
    Orchestrator(String),
    Machine,
    Tasks(Vec<String>),
    Commands,
    Github,
}
impl From<&Await> for AwaitRecord {
    fn from(event: &Await) -> Self {
        match event {
            Await::Instruction => Self::Instruction,
            Await::User(card) => Self::User(card.0.clone()),
            Await::Orchestrator(card) => Self::Orchestrator(card.0.clone()),
            Await::Machine => Self::Machine,
            Await::Tasks(tasks) => Self::Tasks(tasks.iter().map(|task| task.0.clone()).collect()),
            Await::Commands => Self::Commands,
            Await::Github => Self::Github,
        }
    }
}
impl AwaitRecord {
    fn decode(self) -> Result<Await> {
        Ok(match self {
            AwaitRecord::Instruction => Await::Instruction,
            AwaitRecord::User(card) => Await::User(InteractionId(card)),
            AwaitRecord::Orchestrator(card) => Await::Orchestrator(InteractionId(card)),
            AwaitRecord::Machine => Await::Machine,
            AwaitRecord::Tasks(tasks) => {
                Await::Tasks(Several::new(tasks.into_iter().map(TaskId)).ok_or(Error::CorruptJournal)?)
            }
            AwaitRecord::Commands => Await::Commands,
            AwaitRecord::Github => Await::Github,
        })
    }
}

#[derive(Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "data",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub(super) enum TriggerRecord {
    Input(String),
    OwnedContinuation(String),
    Unprompted,
}
impl From<&Trigger> for TriggerRecord {
    fn from(event: &Trigger) -> Self {
        match event {
            Trigger::Input(value) => Self::Input(value.as_str().to_owned()),
            Trigger::OwnedContinuation(value) => Self::OwnedContinuation(value.as_str().to_owned()),
            Trigger::Unprompted => Self::Unprompted,
        }
    }
}
impl TriggerRecord {
    fn decode(self) -> Result<Trigger> {
        Ok(match self {
            TriggerRecord::Input(value) => {
                Trigger::Input(InputId::new(value).map_err(Error::from)?)
            }
            TriggerRecord::OwnedContinuation(value) => {
                Trigger::OwnedContinuation(ContinuationId::new(value).map_err(Error::from)?)
            }
            TriggerRecord::Unprompted => Trigger::Unprompted,
        })
    }
}

#[derive(Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "data",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub(super) enum FactRecord {
    Ask {
        card: String,
        callback: String,
        reason: WaitRecord,
    },
    ResourceAvailable,
    TurnStarted {
        turn: String,
        trigger: TriggerRecord,
    },
    InputConsumed {
        input: String,
    },
    InputHeld {
        input: String,
    },
    InputDropped {
        input: String,
        card: String,
    },
    WorkStarted {
        turn: String,
        work: String,
    },
    WorkEnded {
        work: String,
        continuation: String,
    },
    ContinuationConsumed {
        continuation: String,
    },
    TurnEnded {
        turn: String,
        unheard_card: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        wake: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        awaits: Option<AwaitRecord>,
        #[serde(default, skip_serializing_if = "is_false")]
        stalled: bool,
    },
    ConnectionLost {
        problem_card: String,
    },
    ResourceReleased {
        problem_card: String,
    },
    CallbackSettled {
        callback: String,
        continuation: String,
    },
    CallbackAborted {
        callback: String,
        unheard_card: String,
    },
    AnsweredByPolicy {
        callback: String,
        decision: DecisionRecord,
    },
    EffectAccepted {
        operation: String,
    },
    EffectObserved {
        operation: String,
    },
    InterruptAccepted {
        turn: String,
    },
    Notification,
    HostStopped { unheard_card: String },
    HostEnded {
        unheard_card: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        resume: Option<String>,
        #[serde(default, skip_serializing_if = "is_false")]
        stalled: bool,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        by_alondra: bool,
    },
    TakenOver,
    TakeoverUnanswered,
}
impl From<&RuntimeFact> for FactRecord {
    fn from(event: &RuntimeFact) -> Self {
        match event {
            RuntimeFact::Ask {
                card,
                callback,
                reason,
            } => Self::Ask {
                card: card.0.clone(),
                callback: callback.as_str().to_owned(),
                reason: WaitRecord::from(reason),
            },
            RuntimeFact::ResourceAvailable => Self::ResourceAvailable,
            RuntimeFact::TurnStarted { turn, trigger } => Self::TurnStarted {
                turn: turn.as_str().to_owned(),
                trigger: TriggerRecord::from(trigger),
            },
            RuntimeFact::InputConsumed { input } => Self::InputConsumed {
                input: input.as_str().to_owned(),
            },
            RuntimeFact::InputHeld { input } => Self::InputHeld {
                input: input.as_str().to_owned(),
            },
            RuntimeFact::InputDropped { input, card } => Self::InputDropped {
                input: input.as_str().to_owned(),
                card: card.0.clone(),
            },
            RuntimeFact::WorkStarted { turn, work } => Self::WorkStarted {
                turn: turn.as_str().to_owned(),
                work: work.as_str().to_owned(),
            },
            RuntimeFact::WorkEnded { work, continuation } => Self::WorkEnded {
                work: work.as_str().to_owned(),
                continuation: continuation.as_str().to_owned(),
            },
            RuntimeFact::ContinuationConsumed { continuation } => Self::ContinuationConsumed {
                continuation: continuation.as_str().to_owned(),
            },
            RuntimeFact::TurnEnded { turn, unheard_card, wake, awaits, stalled } => Self::TurnEnded {
                turn: turn.as_str().to_owned(),
                unheard_card: unheard_card.0.clone(),
                wake: wake.as_ref().map(|input| input.as_str().to_owned()),
                awaits: awaits.as_ref().map(AwaitRecord::from),
                stalled: *stalled,
            },
            RuntimeFact::ConnectionLost { problem_card } => Self::ConnectionLost {
                problem_card: problem_card.0.clone(),
            },
            RuntimeFact::ResourceReleased { problem_card } => Self::ResourceReleased {
                problem_card: problem_card.0.clone(),
            },
            RuntimeFact::CallbackSettled {
                callback,
                continuation,
            } => Self::CallbackSettled {
                callback: callback.as_str().to_owned(),
                continuation: continuation.as_str().to_owned(),
            },
            RuntimeFact::CallbackAborted {
                callback,
                unheard_card,
            } => Self::CallbackAborted {
                callback: callback.as_str().to_owned(),
                unheard_card: unheard_card.0.clone(),
            },
            RuntimeFact::AnsweredByPolicy { callback, decision } => Self::AnsweredByPolicy {
                callback: callback.as_str().to_owned(),
                decision: DecisionRecord::from(decision),
            },
            RuntimeFact::EffectAccepted { operation } => Self::EffectAccepted {
                operation: operation.as_str().to_owned(),
            },
            RuntimeFact::EffectObserved { operation } => Self::EffectObserved {
                operation: operation.as_str().to_owned(),
            },
            RuntimeFact::InterruptAccepted { turn } => Self::InterruptAccepted {
                turn: turn.as_str().to_owned(),
            },
            RuntimeFact::Notification => Self::Notification,
            RuntimeFact::HostStopped { unheard_card } => Self::HostStopped { unheard_card: unheard_card.0.clone() },
            RuntimeFact::HostEnded { unheard_card, resume, stalled, by_alondra } => Self::HostEnded {
                unheard_card: unheard_card.0.clone(),
                resume: resume.as_ref().map(|input| input.as_str().to_owned()),
                stalled: *stalled,
                by_alondra: *by_alondra,
            },
            RuntimeFact::TakenOver => Self::TakenOver,
            RuntimeFact::TakeoverUnanswered => Self::TakeoverUnanswered,
        }
    }
}
impl FactRecord {
    pub(super) fn event_name(&self) -> &'static str {
        match self {
            Self::Ask { .. } => "Runtime::Ask",
            Self::ResourceAvailable => "Runtime::ResourceAvailable",
            Self::TurnStarted { .. } => "Runtime::TurnStarted",
            Self::InputConsumed { .. } => "Runtime::InputConsumed",
            Self::InputHeld { .. } => "Runtime::InputHeld",
            Self::InputDropped { .. } => "Runtime::InputDropped",
            Self::WorkStarted { .. } => "Runtime::WorkStarted",
            Self::WorkEnded { .. } => "Runtime::WorkEnded",
            Self::ContinuationConsumed { .. } => "Runtime::ContinuationConsumed",
            Self::TurnEnded { .. } => "Runtime::TurnEnded",
            Self::ConnectionLost { .. } => "Runtime::ConnectionLost",
            Self::ResourceReleased { .. } => "Runtime::ResourceReleased",
            Self::CallbackSettled { .. } => "Runtime::CallbackSettled",
            Self::CallbackAborted { .. } => "Runtime::CallbackAborted",
            Self::AnsweredByPolicy { .. } => "Runtime::AnsweredByPolicy",
            Self::EffectAccepted { .. } => "Runtime::EffectAccepted",
            Self::EffectObserved { .. } => "Runtime::EffectObserved",
            Self::InterruptAccepted { .. } => "Runtime::InterruptAccepted",
            Self::Notification => "Runtime::Notification",
            Self::HostEnded { .. } => "Runtime::HostEnded",
            Self::HostStopped { .. } => "Runtime::HostStopped",
            Self::TakenOver => "Runtime::TakenOver",
            Self::TakeoverUnanswered => "Runtime::TakeoverUnanswered",
        }
    }

    fn decode(self) -> Result<RuntimeFact> {
        Ok(match self {
            FactRecord::Ask {
                card,
                callback,
                reason,
            } => RuntimeFact::Ask {
                card: InteractionId(card),
                callback: CallbackId::new(callback).map_err(Error::from)?,
                reason: reason.into(),
            },
            FactRecord::ResourceAvailable => RuntimeFact::ResourceAvailable,
            FactRecord::TurnStarted { turn, trigger } => RuntimeFact::TurnStarted {
                turn: TurnId::new(turn).map_err(Error::from)?,
                trigger: trigger.decode()?,
            },
            FactRecord::InputConsumed { input } => RuntimeFact::InputConsumed {
                input: InputId::new(input).map_err(Error::from)?,
            },
            FactRecord::InputHeld { input } => RuntimeFact::InputHeld {
                input: InputId::new(input).map_err(Error::from)?,
            },
            FactRecord::InputDropped { input, card } => RuntimeFact::InputDropped {
                input: InputId::new(input).map_err(Error::from)?,
                card: InteractionId(card),
            },
            FactRecord::WorkStarted { turn, work } => RuntimeFact::WorkStarted {
                turn: TurnId::new(turn).map_err(Error::from)?,
                work: WorkId::new(work).map_err(Error::from)?,
            },
            FactRecord::WorkEnded { work, continuation } => RuntimeFact::WorkEnded {
                work: WorkId::new(work).map_err(Error::from)?,
                continuation: ContinuationId::new(continuation).map_err(Error::from)?,
            },
            FactRecord::ContinuationConsumed { continuation } => {
                RuntimeFact::ContinuationConsumed {
                    continuation: ContinuationId::new(continuation).map_err(Error::from)?,
                }
            }
            FactRecord::TurnEnded { turn, unheard_card, wake, awaits, stalled } => RuntimeFact::TurnEnded {
                turn: TurnId::new(turn).map_err(Error::from)?,
                unheard_card: InteractionId(unheard_card),
                wake: wake.map(|input| InputId::new(input).map_err(Error::from)).transpose()?,
                awaits: awaits.map(AwaitRecord::decode).transpose()?,
                stalled,
            },
            FactRecord::ConnectionLost { problem_card } => RuntimeFact::ConnectionLost {
                problem_card: InteractionId(problem_card),
            },
            FactRecord::ResourceReleased { problem_card } => RuntimeFact::ResourceReleased {
                problem_card: InteractionId(problem_card),
            },
            FactRecord::CallbackSettled {
                callback,
                continuation,
            } => RuntimeFact::CallbackSettled {
                callback: CallbackId::new(callback).map_err(Error::from)?,
                continuation: ContinuationId::new(continuation).map_err(Error::from)?,
            },
            FactRecord::CallbackAborted {
                callback,
                unheard_card,
            } => RuntimeFact::CallbackAborted {
                callback: CallbackId::new(callback).map_err(Error::from)?,
                unheard_card: InteractionId(unheard_card),
            },
            FactRecord::AnsweredByPolicy { callback, decision } => RuntimeFact::AnsweredByPolicy {
                callback: CallbackId::new(callback).map_err(Error::from)?,
                decision: decision.into(),
            },
            FactRecord::EffectAccepted { operation } => RuntimeFact::EffectAccepted {
                operation: OperationId::new(operation).map_err(Error::from)?,
            },
            FactRecord::EffectObserved { operation } => RuntimeFact::EffectObserved {
                operation: OperationId::new(operation).map_err(Error::from)?,
            },
            FactRecord::InterruptAccepted { turn } => RuntimeFact::InterruptAccepted {
                turn: TurnId::new(turn).map_err(Error::from)?,
            },
            FactRecord::Notification => RuntimeFact::Notification,
            FactRecord::HostStopped { unheard_card } => RuntimeFact::HostStopped { unheard_card: InteractionId(unheard_card) },
            FactRecord::HostEnded { unheard_card, resume, stalled, by_alondra } => RuntimeFact::HostEnded {
                unheard_card: InteractionId(unheard_card),
                resume: resume.map(|input| InputId::new(input).map_err(Error::from)).transpose()?,
                stalled,
                by_alondra,
            },
            FactRecord::TakenOver => RuntimeFact::TakenOver,
            FactRecord::TakeoverUnanswered => RuntimeFact::TakeoverUnanswered,
        })
    }
}

#[derive(Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "data",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub(super) enum EventRecord {
    Admit {
        node: String,
        conversation: String,
        instance: String,
        host: String,
    },
    Runtime {
        stamp: StampRecord,
        cursor: u64,
        fact: FactRecord,
    },
    Ask {
        card: String,
    },
    Answer {
        card: String,
        input: String,
    },
    Decide {
        card: String,
        decision: DecisionRecord,
    },
    MoveCard {
        from: String,
        to: String,
    },
    KeepQuestion {
        card: String,
    },
    PlanApproved,
    HostReleased,
    HostRetaken,
    CommandsStopped {
        at: StoppedAtRecord,
        commands: Vec<String>,
    },
    BlockDelivery {
        delivery: String,
        dependencies: Vec<String>,
    },
    DeliveryUnblocked {
        delivery: String,
    },
    Present {
        delivery: String,
    },
    Accept {
        delivery: String,
        merge: Option<String>,
    },
    MergeObserved {
        operation: String,
    },
    HandBack {
        delivery: String,
        input: String,
    },
    WaitForDependencies {
        dependencies: Vec<String>,
    },
    DependenciesResolved {
        input: String,
    },
    DependenciesLanded,
    Tell {
        input: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        answers: Option<String>,
    },
    Pause {
        card: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        owner: Option<OwnerRecord>,
    },
    Resume {
        card: String,
        input: String,
    },
    EndPause {
        card: String,
    },
    RecoveryEnded { card: String },
    Finish {
        intent: FinishRecord,
        cleanup: String,
        post_merge: Option<String>,
    },
    WorkMerged {
        cleanup: String,
        pull_requests: Vec<String>,
    },
    DrainObserved {
        obligation: DrainRecord,
    },
    PostMergeDeclared {
        operation: String,
    },
    PostMergeEnded {
        operation: String,
        fact: PostMergeFactRecord,
    },
    RetireReleasedExecution {
        problem_card: String,
        input: String,
    },
    ExecutionReleased {
        input: String,
    },
    ExecutionLeftForReview,
    Reopen {
        input: String,
    },
    HoldForPlanReview {
        review: String,
    },
    PlanReviewSettled {
        review: String,
        plan_revision: u64,
        outcome: PlanReviewOutcomeRecord,
    },
    DoubtHandoff {
        card: String,
        input: String,
    },
    SettleHandoff {
        card: String,
        resend: Option<String>,
        unheard_card: String,
    },
    ResendUntaken {
        input: String,
        resend: String,
    },
    ResendDoubtful {
        input: String,
        resend: String,
    },
    Discard {
        card: String,
        unheard_card: String,
        #[serde(default, skip_serializing_if = "is_false")]
        stalled: bool,
    },
    AwaitEnded {
        unheard_card: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        wake: Option<String>,
        #[serde(default, skip_serializing_if = "is_false")]
        stalled: bool,
    },
    Unfinished {
        unheard_card: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        wake: Option<String>,
        #[serde(default = "of_the_orchestrator", skip_serializing_if = "is_of_the_orchestrator")]
        stalled: bool,
    },
    RequestControl {
        control: String,
        kind: ControlRecord,
    },
    Compact {
        input: String,
    },
    EvidenceUnapplied {
        evidence: EvidenceRecord,
    },
    Contradicted {
        contradiction: ContradictionRecord,
        recovery: RecoveryRecord,
    },
}

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum StoppedAtRecord {
    FinalResult,
    Close,
}
impl From<StoppedAt> for StoppedAtRecord {
    fn from(at: StoppedAt) -> Self {
        match at {
            StoppedAt::FinalResult => Self::FinalResult,
            StoppedAt::Close => Self::Close,
        }
    }
}
impl From<StoppedAtRecord> for StoppedAt {
    fn from(at: StoppedAtRecord) -> Self {
        match at {
            StoppedAtRecord::FinalResult => Self::FinalResult,
            StoppedAtRecord::Close => Self::Close,
        }
    }
}

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum EvidenceRecord {
    TurnEnd,
    Transport,
    Unreadable,
    StorageUncertain,
}
impl From<Evidence> for EvidenceRecord {
    fn from(evidence: Evidence) -> Self {
        match evidence {
            Evidence::TurnEnd => Self::TurnEnd,
            Evidence::Transport => Self::Transport,
            Evidence::Unreadable => Self::Unreadable,
            Evidence::StorageUncertain => Self::StorageUncertain,
        }
    }
}
impl From<EvidenceRecord> for Evidence {
    fn from(evidence: EvidenceRecord) -> Self {
        match evidence {
            EvidenceRecord::TurnEnd => Self::TurnEnd,
            EvidenceRecord::Transport => Self::Transport,
            EvidenceRecord::Unreadable => Self::Unreadable,
            EvidenceRecord::StorageUncertain => Self::StorageUncertain,
        }
    }
}

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum ContradictionRecord {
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
impl From<ContradictionRecord> for Contradiction {
    fn from(contradiction: ContradictionRecord) -> Self {
        match contradiction {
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

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum RecoveryRecord {
    CloseTurn,
    ReplaceHost,
    OpenCase,
    HandAgain,
    TakeOver,
    Wake,
    AbortDecision,
}
impl From<Recovery> for RecoveryRecord {
    fn from(recovery: Recovery) -> Self {
        match recovery {
            Recovery::CloseTurn => Self::CloseTurn,
            Recovery::ReplaceHost => Self::ReplaceHost,
            Recovery::OpenCase => Self::OpenCase,
            Recovery::HandAgain => Self::HandAgain,
            Recovery::TakeOver => Self::TakeOver,
            Recovery::Wake => Self::Wake,
            Recovery::AbortDecision => Self::AbortDecision,
        }
    }
}
impl From<RecoveryRecord> for Recovery {
    fn from(recovery: RecoveryRecord) -> Self {
        match recovery {
            RecoveryRecord::CloseTurn => Self::CloseTurn,
            RecoveryRecord::ReplaceHost => Self::ReplaceHost,
            RecoveryRecord::OpenCase => Self::OpenCase,
            RecoveryRecord::HandAgain => Self::HandAgain,
            RecoveryRecord::TakeOver => Self::TakeOver,
            RecoveryRecord::Wake => Self::Wake,
            RecoveryRecord::AbortDecision => Self::AbortDecision,
        }
    }
}
impl From<&Event> for EventRecord {
    fn from(event: &Event) -> Self {
        match event {
            Event::Admit {
                node,
                conversation,
                instance,
                host,
            } => Self::Admit {
                node: node.0.clone(),
                conversation: conversation.as_str().to_owned(),
                instance: instance.as_str().to_owned(),
                host: host.as_str().to_owned(),
            },
            Event::Runtime {
                stamp,
                cursor,
                fact,
            } => Self::Runtime {
                stamp: StampRecord::from(stamp),
                cursor: *cursor,
                fact: FactRecord::from(fact),
            },
            Event::Ask { card } => Self::Ask {
                card: card.0.clone(),
            },
            Event::Answer { card, input } => Self::Answer {
                card: card.0.clone(),
                input: input.as_str().to_owned(),
            },
            Event::Decide { card, decision } => Self::Decide {
                card: card.0.clone(),
                decision: DecisionRecord::from(decision),
            },
            Event::MoveCard { from, to } => Self::MoveCard {
                from: from.0.clone(),
                to: to.0.clone(),
            },
            Event::KeepQuestion { card } => Self::KeepQuestion { card: card.0.clone() },
            Event::PlanApproved => Self::PlanApproved,
            Event::HostReleased => Self::HostReleased,
            Event::HostRetaken => Self::HostRetaken,
            Event::CommandsStopped { at, commands } => Self::CommandsStopped { at: (*at).into(), commands: commands.clone() },
            Event::BlockDelivery {
                delivery,
                dependencies,
            } => Self::BlockDelivery {
                delivery: delivery.0.clone(),
                dependencies: dependencies.iter().map(|value| value.0.clone()).collect(),
            },
            Event::DeliveryUnblocked { delivery } => Self::DeliveryUnblocked {
                delivery: delivery.0.clone(),
            },
            Event::Present { delivery } => Self::Present {
                delivery: delivery.0.clone(),
            },
            Event::Accept { delivery, merge } => Self::Accept {
                delivery: delivery.0.clone(),
                merge: merge.as_ref().map(|value| value.as_str().to_owned()),
            },
            Event::MergeObserved { operation } => Self::MergeObserved {
                operation: operation.as_str().to_owned(),
            },
            Event::HandBack { delivery, input } => Self::HandBack {
                delivery: delivery.0.clone(),
                input: input.as_str().to_owned(),
            },
            Event::WaitForDependencies { dependencies } => Self::WaitForDependencies {
                dependencies: dependencies.iter().map(|value| value.0.clone()).collect(),
            },
            Event::DependenciesResolved { input } => Self::DependenciesResolved {
                input: input.as_str().to_owned(),
            },
            Event::DependenciesLanded => Self::DependenciesLanded,
            Event::Tell { input, answers } => Self::Tell {
                input: input.as_str().to_owned(),
                answers: answers.as_ref().map(|card| card.0.clone()),
            },
            Event::Pause { card, owner } => Self::Pause {
                card: card.0.clone(),
                owner: Some((*owner).into()),
            },
            Event::Resume { card, input } => Self::Resume {
                card: card.0.clone(),
                input: input.as_str().to_owned(),
            },
            Event::EndPause { card } => Self::EndPause { card: card.0.clone() },
            Event::RecoveryEnded { card } => Self::RecoveryEnded { card: card.0.clone() },
            Event::Finish {
                intent,
                cleanup,
                post_merge,
            } => Self::Finish {
                intent: FinishRecord::from(intent),
                cleanup: cleanup.as_str().to_owned(),
                post_merge: post_merge.as_ref().map(|value| value.as_str().to_owned()),
            },
            Event::WorkMerged { cleanup, pull_requests } => Self::WorkMerged {
                cleanup: cleanup.as_str().to_owned(),
                pull_requests: pull_requests.clone(),
            },
            Event::DrainObserved { obligation } => Self::DrainObserved {
                obligation: DrainRecord::from(obligation),
            },
            Event::PostMergeDeclared { operation } => Self::PostMergeDeclared {
                operation: operation.as_str().to_owned(),
            },
            Event::PostMergeEnded { operation, fact } => Self::PostMergeEnded {
                operation: operation.as_str().to_owned(),
                fact: fact.into(),
            },
            Event::RetireReleasedExecution {
                problem_card,
                input,
            } => Self::RetireReleasedExecution {
                problem_card: problem_card.0.clone(),
                input: input.as_str().to_owned(),
            },
            Event::ExecutionReleased { input } => Self::ExecutionReleased {
                input: input.as_str().to_owned(),
            },
            Event::ExecutionLeftForReview => Self::ExecutionLeftForReview,
            Event::Reopen { input } => Self::Reopen {
                input: input.as_str().to_owned(),
            },
            Event::HoldForPlanReview { review } => Self::HoldForPlanReview {
                review: review.0.clone(),
            },
            Event::PlanReviewSettled {
                review,
                plan_revision,
                outcome,
            } => Self::PlanReviewSettled {
                review: review.0.clone(),
                plan_revision: *plan_revision,
                outcome: (*outcome).into(),
            },
            Event::DoubtHandoff { card, input } => Self::DoubtHandoff {
                card: card.0.clone(),
                input: input.as_str().to_owned(),
            },
            Event::SettleHandoff {
                card,
                resend,
                unheard_card,
            } => Self::SettleHandoff {
                card: card.0.clone(),
                resend: resend.as_ref().map(|value| value.as_str().to_owned()),
                unheard_card: unheard_card.0.clone(),
            },
            Event::Discard { card, unheard_card, stalled } => Self::Discard {
                card: card.0.clone(),
                unheard_card: unheard_card.0.clone(),
                stalled: *stalled,
            },
            Event::AwaitEnded { unheard_card, wake, stalled } => Self::AwaitEnded {
                unheard_card: unheard_card.0.clone(),
                wake: wake.as_ref().map(|input| input.as_str().to_owned()),
                stalled: *stalled,
            },
            Event::Unfinished { unheard_card, wake, stalled } => Self::Unfinished {
                stalled: *stalled,
                unheard_card: unheard_card.0.clone(),
                wake: wake.as_ref().map(|input| input.as_str().to_owned()),
            },
            Event::ResendUntaken { input, resend } => Self::ResendUntaken {
                input: input.as_str().to_owned(),
                resend: resend.as_str().to_owned(),
            },
            Event::ResendDoubtful { input, resend } => Self::ResendDoubtful {
                input: input.as_str().to_owned(),
                resend: resend.as_str().to_owned(),
            },
            Event::RequestControl { control, kind } => Self::RequestControl {
                control: control.as_str().to_owned(),
                kind: ControlRecord::from(kind),
            },
            Event::Compact { input } => Self::Compact {
                input: input.as_str().to_owned(),
            },
            Event::EvidenceUnapplied { evidence } => Self::EvidenceUnapplied { evidence: (*evidence).into() },
            Event::Contradicted { contradiction, recovery } => Self::Contradicted {
                contradiction: (*contradiction).into(),
                recovery: (*recovery).into(),
            },
        }
    }
}
impl EventRecord {
    pub(super) fn event_name(&self) -> &'static str {
        match self {
            Self::Admit { .. } => "Admit",
            Self::Runtime { fact, .. } => fact.event_name(),
            Self::Ask { .. } => "Ask",
            Self::Answer { .. } => "Answer",
            Self::Decide { .. } => "Decide",
            Self::MoveCard { .. } => "MoveCard",
            Self::KeepQuestion { .. } => "KeepQuestion",
            Self::PlanApproved => "PlanApproved",
            Self::HostReleased => "HostReleased",
            Self::HostRetaken => "HostRetaken",
            Self::CommandsStopped { .. } => "CommandsStopped",
            Self::BlockDelivery { .. } => "BlockDelivery",
            Self::DeliveryUnblocked { .. } => "DeliveryUnblocked",
            Self::Present { .. } => "Present",
            Self::Accept { .. } => "Accept",
            Self::MergeObserved { .. } => "MergeObserved",
            Self::HandBack { .. } => "HandBack",
            Self::WaitForDependencies { .. } => "WaitForDependencies",
            Self::DependenciesResolved { .. } => "DependenciesResolved",
            Self::DependenciesLanded => "DependenciesLanded",
            Self::Tell { .. } => "Tell",
            Self::Pause { .. } => "Pause",
            Self::Resume { .. } => "Resume",
            Self::EndPause { .. } => "EndPause",
            Self::RecoveryEnded { .. } => "RecoveryEnded",
            Self::Finish { .. } => "Finish",
            Self::WorkMerged { .. } => "WorkMerged",
            Self::DrainObserved { .. } => "DrainObserved",
            Self::PostMergeDeclared { .. } => "PostMergeDeclared",
            Self::PostMergeEnded { .. } => "PostMergeEnded",
            Self::RetireReleasedExecution { .. } => "RetireReleasedExecution",
            Self::ExecutionReleased { .. } => "ExecutionReleased",
            Self::ExecutionLeftForReview => "ExecutionLeftForReview",
            Self::Reopen { .. } => "Reopen",
            Self::HoldForPlanReview { .. } => "HoldForPlanReview",
            Self::PlanReviewSettled { .. } => "PlanReviewSettled",
            Self::DoubtHandoff { .. } => "DoubtHandoff",
            Self::SettleHandoff { .. } => "SettleHandoff",
            Self::ResendUntaken { .. } => "ResendUntaken",
            Self::ResendDoubtful { .. } => "ResendDoubtful",
            Self::Discard { .. } => "Discard",
            Self::AwaitEnded { .. } => "AwaitEnded",
            Self::Unfinished { .. } => "Unfinished",
            Self::RequestControl { .. } => "RequestControl",
            Self::Compact { .. } => "Compact",
            Self::EvidenceUnapplied { .. } => "EvidenceUnapplied",
            Self::Contradicted { .. } => "Contradicted",
        }
    }

    pub(super) fn decode(self, current: &TaskLifecycle) -> Result<Event> {
        Ok(match self {
            EventRecord::Admit {
                node,
                conversation,
                instance,
                host,
            } => Event::Admit {
                node: AgentId(node),
                conversation: ConversationId::new(conversation).map_err(Error::from)?,
                instance: InstanceId::new(instance).map_err(Error::from)?,
                host: HostId::new(host).map_err(Error::from)?,
            },
            EventRecord::Runtime {
                stamp,
                cursor,
                fact,
            } => Event::Runtime {
                stamp: stamp.resolve(current)?,
                cursor,
                fact: fact.decode()?,
            },
            EventRecord::Ask { card } => Event::Ask {
                card: InteractionId(card),
            },
            EventRecord::Answer { card, input } => Event::Answer {
                card: InteractionId(card),
                input: InputId::new(input).map_err(Error::from)?,
            },
            EventRecord::Decide { card, decision } => Event::Decide {
                card: InteractionId(card),
                decision: decision.into(),
            },
            EventRecord::MoveCard { from, to } => Event::MoveCard {
                from: InteractionId(from),
                to: InteractionId(to),
            },
            EventRecord::KeepQuestion { card } => Event::KeepQuestion { card: InteractionId(card) },
            EventRecord::PlanApproved => Event::PlanApproved,
            EventRecord::HostReleased => Event::HostReleased,
            EventRecord::HostRetaken => Event::HostRetaken,
            EventRecord::CommandsStopped { at, commands } => Event::CommandsStopped { at: at.into(), commands },
            EventRecord::BlockDelivery {
                delivery,
                dependencies,
            } => Event::BlockDelivery {
                delivery: InteractionId(delivery),
                dependencies: dependencies.into_iter().map(TaskId).collect(),
            },
            EventRecord::DeliveryUnblocked { delivery } => Event::DeliveryUnblocked {
                delivery: InteractionId(delivery),
            },
            EventRecord::Present { delivery } => Event::Present {
                delivery: InteractionId(delivery),
            },
            EventRecord::Accept { delivery, merge } => Event::Accept {
                delivery: InteractionId(delivery),
                merge: merge
                    .map(|value| OperationId::new(value).map_err(Error::from))
                    .transpose()?,
            },
            EventRecord::MergeObserved { operation } => Event::MergeObserved {
                operation: OperationId::new(operation).map_err(Error::from)?,
            },
            EventRecord::HandBack { delivery, input } => Event::HandBack {
                delivery: InteractionId(delivery),
                input: InputId::new(input).map_err(Error::from)?,
            },
            EventRecord::WaitForDependencies { dependencies } => Event::WaitForDependencies {
                dependencies: dependencies.into_iter().map(TaskId).collect(),
            },
            EventRecord::DependenciesResolved { input } => Event::DependenciesResolved {
                input: InputId::new(input).map_err(Error::from)?,
            },
            EventRecord::DependenciesLanded => Event::DependenciesLanded,
            EventRecord::Tell { input, answers } => Event::Tell {
                input: InputId::new(input).map_err(Error::from)?,
                answers: answers.map(InteractionId),
            },
            EventRecord::Pause { card, owner } => {
                let card = InteractionId(card);
                Event::Pause {
                    owner: owner.map_or_else(|| Owner::of_unnamed_pause(&card), Owner::from),
                    card,
                }
            }
            EventRecord::Resume { card, input } => Event::Resume {
                card: InteractionId(card),
                input: InputId::new(input).map_err(Error::from)?,
            },
            EventRecord::EndPause { card } => Event::EndPause { card: InteractionId(card) },
            EventRecord::RecoveryEnded { card } => Event::RecoveryEnded { card: InteractionId(card) },
            EventRecord::Finish {
                intent,
                cleanup,
                post_merge,
            } => Event::Finish {
                intent: intent.into(),
                cleanup: OperationId::new(cleanup).map_err(Error::from)?,
                post_merge: post_merge
                    .map(|value| OperationId::new(value).map_err(Error::from))
                    .transpose()?,
            },
            EventRecord::WorkMerged { cleanup, pull_requests } => Event::WorkMerged {
                cleanup: OperationId::new(cleanup).map_err(Error::from)?,
                pull_requests,
            },
            EventRecord::DrainObserved { obligation } => Event::DrainObserved {
                obligation: obligation.decode()?,
            },
            EventRecord::PostMergeDeclared { operation } => Event::PostMergeDeclared {
                operation: OperationId::new(operation).map_err(Error::from)?,
            },
            EventRecord::PostMergeEnded { operation, fact } => Event::PostMergeEnded {
                operation: OperationId::new(operation).map_err(Error::from)?,
                fact: fact.into(),
            },
            EventRecord::RetireReleasedExecution {
                problem_card,
                input,
            } => Event::RetireReleasedExecution {
                problem_card: InteractionId(problem_card),
                input: InputId::new(input).map_err(Error::from)?,
            },
            EventRecord::ExecutionReleased { input } => Event::ExecutionReleased {
                input: InputId::new(input).map_err(Error::from)?,
            },
            EventRecord::ExecutionLeftForReview => Event::ExecutionLeftForReview,
            EventRecord::Reopen { input } => Event::Reopen {
                input: InputId::new(input).map_err(Error::from)?,
            },
            EventRecord::HoldForPlanReview { review } => Event::HoldForPlanReview {
                review: InteractionId(review),
            },
            EventRecord::PlanReviewSettled {
                review,
                plan_revision,
                outcome,
            } => Event::PlanReviewSettled {
                review: InteractionId(review),
                plan_revision,
                outcome: outcome.into(),
            },
            EventRecord::DoubtHandoff { card, input } => Event::DoubtHandoff {
                card: InteractionId(card),
                input: InputId::new(input).map_err(Error::from)?,
            },
            EventRecord::SettleHandoff {
                card,
                resend,
                unheard_card,
            } => Event::SettleHandoff {
                card: InteractionId(card),
                resend: resend
                    .map(|value| InputId::new(value).map_err(Error::from))
                    .transpose()?,
                unheard_card: InteractionId(unheard_card),
            },
            EventRecord::Discard { card, unheard_card, stalled } => Event::Discard {
                card: InteractionId(card),
                unheard_card: InteractionId(unheard_card),
                stalled,
            },
            EventRecord::AwaitEnded { unheard_card, wake, stalled } => Event::AwaitEnded {
                unheard_card: InteractionId(unheard_card),
                wake: wake.map(|input| InputId::new(input).map_err(Error::from)).transpose()?,
                stalled,
            },
            EventRecord::Unfinished { unheard_card, wake, stalled } => Event::Unfinished {
                stalled,
                unheard_card: InteractionId(unheard_card),
                wake: wake.map(|input| InputId::new(input).map_err(Error::from)).transpose()?,
            },
            EventRecord::ResendUntaken { input, resend } => Event::ResendUntaken {
                input: InputId::new(input).map_err(Error::from)?,
                resend: InputId::new(resend).map_err(Error::from)?,
            },
            EventRecord::ResendDoubtful { input, resend } => Event::ResendDoubtful {
                input: InputId::new(input).map_err(Error::from)?,
                resend: InputId::new(resend).map_err(Error::from)?,
            },
            EventRecord::RequestControl { control, kind } => Event::RequestControl {
                control: OperationId::new(control).map_err(Error::from)?,
                kind: kind.decode()?,
            },
            EventRecord::Compact { input } => Event::Compact {
                input: InputId::new(input).map_err(Error::from)?,
            },
            EventRecord::EvidenceUnapplied { evidence } => Event::EvidenceUnapplied { evidence: evidence.into() },
            EventRecord::Contradicted { contradiction, recovery } => Event::Contradicted {
                contradiction: contradiction.into(),
                recovery: recovery.into(),
            },
        })
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct StampRecord {
    task: String,
    node: String,
    conversation: String,
    instance: String,
    host: String,
    generation: u64,
}
impl From<&ExecutionStamp> for StampRecord {
    fn from(stamp: &ExecutionStamp) -> Self {
        Self {
            task: stamp.task().0.clone(),
            node: stamp.node().0.clone(),
            conversation: stamp.conversation().as_str().to_owned(),
            instance: stamp.instance().as_str().to_owned(),
            host: stamp.host().as_str().to_owned(),
            generation: stamp.generation(),
        }
    }
}
impl StampRecord {
    fn resolve(self, current: &TaskLifecycle) -> Result<ExecutionStamp> {
        let stamp = current.execution().ok_or(Error::CorruptJournal)?;
        if self.task != stamp.task().0
            || self.node != stamp.node().0
            || self.conversation != stamp.conversation().as_str()
            || self.instance != stamp.instance().as_str()
            || self.host != stamp.host().as_str()
            || self.generation != stamp.generation()
        {
            return Err(Error::CorruptJournal);
        }
        Ok(stamp.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn aggregate() -> TaskLifecycle {
        let mut aggregate =
            TaskLifecycle::planned(TaskId::from("task"), InputId::new("initial").unwrap()).unwrap();
        aggregate
            .apply(
                0,
                Event::Admit {
                    node: "node".into(),
                    conversation: ConversationId::new("conversation").unwrap(),
                    instance: InstanceId::new("instance").unwrap(),
                    host: HostId::new("host").unwrap(),
                },
            )
            .unwrap();
        aggregate
    }
    #[test]
    fn a_pause_journaled_before_pauses_named_their_owner_reads_it_from_its_card() {
        let decode = |card: &str| {
            let record: EventRecord = serde_json::from_str(&format!(r#"{{"kind":"pause","data":{{"card":"{card}"}}}}"#)).unwrap();
            record.decode(&aggregate()).unwrap()
        };
        let pause = |card: &str, owner| Event::Pause { card: card.into(), owner };
        assert_eq!(decode("claude-usage-limit-t-1"), pause("claude-usage-limit-t-1", Owner::Capacity(Capacity::Usage)));
        assert_eq!(decode("claude-outage-t-1"), pause("claude-outage-t-1", Owner::Capacity(Capacity::ClaudeApi)));
        assert_eq!(decode("host-lost-t-1"), pause("host-lost-t-1", Owner::User));
    }
    #[test]
    fn an_accepted_form_journaled_before_its_values_were_kept_reads_without_them() {
        let old: DecisionRecord = serde_json::from_str(r#"{"kind":"accept","data":{"text":"ghp_123"}}"#).unwrap();
        assert_eq!(Decision::from(old), Decision::Accept { text: "ghp_123".into(), content: None });
        let filled = Decision::Accept {
            text: String::new(),
            content: serde_json::json!({"remember": true}).as_object().cloned(),
        };
        let encoded = serde_json::to_string(&DecisionRecord::from(&filled)).unwrap();
        assert_eq!(Decision::from(serde_json::from_str::<DecisionRecord>(&encoded).unwrap()), filled);
    }
    #[test]
    fn an_old_tell_row_reads_with_no_answer() {
        let old = r#"{"kind":"tell","data":{"input":"input"}}"#;
        let record: EventRecord = serde_json::from_str(old).unwrap();
        assert_eq!(record.decode(&aggregate()).unwrap(), Event::Tell { input: InputId::new("input").unwrap(), answers: None });
        let unlinked = Event::Tell { input: InputId::new("input").unwrap(), answers: None };
        assert_eq!(serde_json::to_string(&EventRecord::from(&unlinked)).unwrap(), old, "a tell with no answer is written as before");
    }
    #[test]
    fn an_unfinished_delivery_is_stored_with_its_wake_only_when_it_has_one() {
        let case = Event::Unfinished { unheard_card: "case".into(), wake: None, stalled: true };
        assert_eq!(serde_json::to_string(&EventRecord::from(&case)).unwrap(), r#"{"kind":"unfinished","data":{"unheard_card":"case"}}"#);
        let woken = r#"{"kind":"unfinished","data":{"unheard_card":"case","wake":"wake"}}"#;
        let record: EventRecord = serde_json::from_str(woken).unwrap();
        assert_eq!(record.decode(&aggregate()).unwrap(), Event::Unfinished { unheard_card: "case".into(), wake: Some(InputId::new("wake").unwrap()), stalled: true });
    }
    fn roundtrip(current: &TaskLifecycle, event: Event) {
        let encoded = serde_json::to_vec(&EventRecord::from(&event)).unwrap();
        let decoded: EventRecord = serde_json::from_slice(&encoded).unwrap();
        assert_eq!(decoded.decode(current).unwrap(), event);
    }
    // spec: node-contradiction/contradiction/records-read-back [unit]
    // spec: host-state/host-state/records-read-back [unit]
    // spec: lost-signal/lost-signal/records-read-back [unit]
    #[test]
    fn contradiction_events_read_back_from_the_journal_as_written() {
        let current = aggregate();
        for evidence in [Evidence::TurnEnd, Evidence::Transport, Evidence::Unreadable, Evidence::StorageUncertain] {
            roundtrip(&current, Event::EvidenceUnapplied { evidence });
        }
        let contradictions = [
            Contradiction::TurnEndUnapplied, Contradiction::HostLost, Contradiction::NeverOpened, Contradiction::InputVanished,
            Contradiction::StreamEndedMidTurn, Contradiction::NativeGone, Contradiction::HostUnreliable, Contradiction::TurnClosedByHost,
            Contradiction::OwnerEnded, Contradiction::ForceUnapplied, Contradiction::WakeUntaken, Contradiction::DecisionGone,
        ];
        for contradiction in contradictions {
            for recovery in [Recovery::CloseTurn, Recovery::ReplaceHost, Recovery::OpenCase, Recovery::HandAgain, Recovery::TakeOver, Recovery::Wake, Recovery::AbortDecision] {
                roundtrip(&current, Event::Contradicted { contradiction, recovery });
            }
        }
    }
    #[test]
    fn every_event_fact_trigger_and_drain_variant_roundtrips() {
        let current = aggregate();
        roundtrip(
            &current,
            Event::Admit {
                node: "node".into(),
                conversation: ConversationId::new("conversation").unwrap(),
                instance: InstanceId::new("instance").unwrap(),
                host: HostId::new("host").unwrap(),
            },
        );
        roundtrip(
            &current,
            Event::Runtime {
                stamp: current.execution().unwrap().clone(),
                cursor: 3,
                fact: RuntimeFact::Notification,
            },
        );
        roundtrip(
            &current,
            Event::Ask {
                card: "card".into(),
            },
        );
        roundtrip(
            &current,
            Event::Answer {
                card: "card".into(),
                input: InputId::new("input").unwrap(),
            },
        );
        roundtrip(&current, Event::PlanApproved);
        roundtrip(&current, Event::HostReleased);
        roundtrip(&current, Event::HostRetaken);
        roundtrip(&current, Event::CommandsStopped { at: StoppedAt::Close, commands: vec!["sleep 600".into()] });
        roundtrip(
            &current,
            Event::BlockDelivery {
                delivery: "delivery".into(),
                dependencies: vec!["dependencies-first".into(), "dependencies-second".into()],
            },
        );
        roundtrip(
            &current,
            Event::DeliveryUnblocked {
                delivery: "delivery".into(),
            },
        );
        roundtrip(
            &current,
            Event::Present {
                delivery: "delivery".into(),
            },
        );
        roundtrip(
            &current,
            Event::Accept {
                delivery: "delivery".into(),
                merge: Some(OperationId::new("merge").unwrap()),
            },
        );
        roundtrip(
            &current,
            Event::MergeObserved {
                operation: OperationId::new("operation").unwrap(),
            },
        );
        roundtrip(
            &current,
            Event::HandBack {
                delivery: "delivery".into(),
                input: InputId::new("input").unwrap(),
            },
        );
        roundtrip(
            &current,
            Event::WaitForDependencies {
                dependencies: vec!["dependencies-first".into(), "dependencies-second".into()],
            },
        );
        roundtrip(
            &current,
            Event::DependenciesResolved {
                input: InputId::new("input").unwrap(),
            },
        );
        roundtrip(&current, Event::DependenciesLanded);
        roundtrip(
            &current,
            Event::Tell {
                input: InputId::new("input").unwrap(),
                answers: None,
            },
        );
        roundtrip(
            &current,
            Event::Tell {
                input: InputId::new("input").unwrap(),
                answers: Some("card".into()),
            },
        );
        roundtrip(
            &current,
            Event::Pause {
                card: "card".into(),
                owner: Owner::Capacity(Capacity::Usage),
            },
        );
        roundtrip(
            &current,
            Event::Resume {
                card: "card".into(),
                input: InputId::new("input").unwrap(),
            },
        );
        roundtrip(
            &current,
            Event::Pause {
                card: "card".into(),
                owner: Owner::Capacity(Capacity::Machine),
            },
        );
        roundtrip(&current, Event::EndPause { card: "card".into() });
        roundtrip(&current, Event::RecoveryEnded { card: "card".into() });
        roundtrip(
            &current,
            Event::Finish {
                intent: FinishIntent::Complete,
                cleanup: OperationId::new("cleanup").unwrap(),
                post_merge: Some(OperationId::new("post_merge").unwrap()),
            },
        );
        roundtrip(
            &current,
            Event::WorkMerged {
                cleanup: OperationId::new("cleanup").unwrap(),
                pull_requests: vec!["example/repo#7".into()],
            },
        );
        roundtrip(
            &current,
            Event::DrainObserved {
                obligation: DrainObligation::Cleanup(OperationId::new("cleanup").unwrap()),
            },
        );
        roundtrip(
            &current,
            Event::PostMergeDeclared {
                operation: OperationId::new("post_merge").unwrap(),
            },
        );
        for fact in [
            PostMergeFact::NodeDeclaredEnd,
            PostMergeFact::Cleanup,
            PostMergeFact::UserDecision,
            PostMergeFact::SessionOver,
            PostMergeFact::TurnEnded,
        ] {
            roundtrip(
                &current,
                Event::PostMergeEnded {
                    operation: OperationId::new("post_merge").unwrap(),
                    fact,
                },
            );
        }
        roundtrip(
            &current,
            Event::RetireReleasedExecution {
                problem_card: "problem_card".into(),
                input: InputId::new("input").unwrap(),
            },
        );
        roundtrip(
            &current,
            Event::ExecutionReleased {
                input: InputId::new("input").unwrap(),
            },
        );
        roundtrip(&current, Event::ExecutionLeftForReview);
        roundtrip(
            &current,
            Event::Reopen {
                input: InputId::new("input").unwrap(),
            },
        );
        roundtrip(
            &current,
            Event::HoldForPlanReview {
                review: "decision".into(),
            },
        );
        roundtrip(
            &current,
            Event::DoubtHandoff {
                card: "doubt".into(),
                input: InputId::new("input").unwrap(),
            },
        );
        for resend in [None, Some(InputId::new("again").unwrap())] {
            roundtrip(
                &current,
                Event::SettleHandoff {
                    card: "doubt".into(),
                    resend,
                    unheard_card: "unheard".into(),
                },
            );
        }
        roundtrip(
            &current,
            Event::ResendUntaken {
                input: InputId::new("input").unwrap(),
                resend: InputId::new("again").unwrap(),
            },
        );
        roundtrip(
            &current,
            Event::ResendDoubtful {
                input: InputId::new("input").unwrap(),
                resend: InputId::new("again").unwrap(),
            },
        );
        for (resume, stalled, by_alondra) in [(None, false, false), (Some(InputId::new("resume").unwrap()), false, false), (None, false, true), (None, true, false)] {
            roundtrip(
                &current,
                Event::Runtime {
                    stamp: current.execution().unwrap().clone(),
                    cursor: 2,
                    fact: RuntimeFact::HostEnded {
                        unheard_card: "session-ended".into(),
                        resume,
                        stalled,
                        by_alondra,
                    },
                },
            );
        }
        roundtrip(&current, Event::Runtime {
            stamp: current.execution().unwrap().clone(), cursor: 2,
            fact: RuntimeFact::HostStopped { unheard_card: "session-stopped".into() },
        });
        for kind in [
            Control::Interrupt {
                turn: Some(TurnId::new("turn").unwrap()),
            },
            Control::Interrupt { turn: None },
            Control::SetModel {
                model: "claude-opus".into(),
            },
            Control::SetPermissionMode {
                mode: PermissionMode::Default,
            },
            Control::SetPermissionMode {
                mode: PermissionMode::Plan,
            },
            Control::SetPermissionMode {
                mode: PermissionMode::DontAsk,
            },
            Control::ReadMcpStatus,
        ] {
            roundtrip(
                &current,
                Event::RequestControl {
                    control: OperationId::new("control").unwrap(),
                    kind,
                },
            );
        }
        roundtrip(
            &current,
            Event::Compact {
                input: InputId::new("compact").unwrap(),
            },
        );
        for outcome in [
            PlanReviewOutcome::Unchanged,
            PlanReviewOutcome::PlanChanged,
            PlanReviewOutcome::Cancelled,
            PlanReviewOutcome::KeptByUser,
        ] {
            roundtrip(
                &current,
                Event::PlanReviewSettled {
                    review: "decision".into(),
                    plan_revision: 3,
                    outcome,
                },
            );
        }
        roundtrip(
            &current,
            Event::Runtime {
                stamp: current.execution().unwrap().clone(),
                cursor: 1,
                fact: RuntimeFact::Ask {
                    card: "card".into(),
                    callback: CallbackId::new("callback").unwrap(),
                    reason: WaitReason::Permission,
                },
            },
        );
        roundtrip(
            &current,
            Event::Runtime {
                stamp: current.execution().unwrap().clone(),
                cursor: 1,
                fact: RuntimeFact::ResourceAvailable,
            },
        );
        roundtrip(
            &current,
            Event::Runtime {
                stamp: current.execution().unwrap().clone(),
                cursor: 1,
                fact: RuntimeFact::TurnStarted {
                    turn: TurnId::new("turn").unwrap(),
                    trigger: Trigger::Input(InputId::new("trigger-input").unwrap()),
                },
            },
        );
        roundtrip(
            &current,
            Event::Runtime {
                stamp: current.execution().unwrap().clone(),
                cursor: 1,
                fact: RuntimeFact::InputConsumed {
                    input: InputId::new("input").unwrap(),
                },
            },
        );
        roundtrip(
            &current,
            Event::Runtime {
                stamp: current.execution().unwrap().clone(),
                cursor: 1,
                fact: RuntimeFact::WorkStarted {
                    turn: TurnId::new("turn").unwrap(),
                    work: WorkId::new("work").unwrap(),
                },
            },
        );
        roundtrip(
            &current,
            Event::Runtime {
                stamp: current.execution().unwrap().clone(),
                cursor: 1,
                fact: RuntimeFact::WorkEnded {
                    work: WorkId::new("work").unwrap(),
                    continuation: ContinuationId::new("continuation").unwrap(),
                },
            },
        );
        roundtrip(
            &current,
            Event::Runtime {
                stamp: current.execution().unwrap().clone(),
                cursor: 1,
                fact: RuntimeFact::ContinuationConsumed {
                    continuation: ContinuationId::new("continuation").unwrap(),
                },
            },
        );
        roundtrip(
            &current,
            Event::Runtime {
                stamp: current.execution().unwrap().clone(),
                cursor: 1,
                fact: RuntimeFact::TurnEnded {
                    turn: TurnId::new("turn").unwrap(),
                    unheard_card: "unheard_card".into(),
                    wake: None,
                    awaits: None,
                    stalled: false,
                },
            },
        );
        roundtrip(&current, Event::AwaitEnded { unheard_card: "unheard".into(), wake: Some(InputId::new("wake").unwrap()), stalled: false });
        roundtrip(&current, Event::AwaitEnded { unheard_card: "unheard".into(), wake: None, stalled: false });
        roundtrip(&current, Event::Unfinished { unheard_card: "unheard".into(), wake: Some(InputId::new("wake").unwrap()), stalled: true });
        roundtrip(&current, Event::Unfinished { unheard_card: "unheard".into(), wake: None, stalled: false });
        for (wake, awaits) in [
            (Some(InputId::new("wake").unwrap()), None),
            (None, Some(Await::User("question".into()))),
            (None, Some(Await::Orchestrator("message".into()))),
            (None, Some(Await::Machine)),
            (None, Some(Await::Github)),
            (None, Some(Await::Instruction)),
            (None, Some(Await::Tasks(Several::new([TaskId::from("dependency")]).unwrap()))),
        ] {
            roundtrip(
                &current,
                Event::Runtime {
                    stamp: current.execution().unwrap().clone(),
                    cursor: 1,
                    fact: RuntimeFact::TurnEnded { turn: TurnId::new("turn").unwrap(), unheard_card: "unheard_card".into(), wake, awaits, stalled: false },
                },
            );
        }
        roundtrip(
            &current,
            Event::Runtime {
                stamp: current.execution().unwrap().clone(),
                cursor: 1,
                fact: RuntimeFact::ConnectionLost {
                    problem_card: "problem_card".into(),
                },
            },
        );
        roundtrip(
            &current,
            Event::Runtime {
                stamp: current.execution().unwrap().clone(),
                cursor: 1,
                fact: RuntimeFact::ResourceReleased {
                    problem_card: "problem_card".into(),
                },
            },
        );
        roundtrip(
            &current,
            Event::Runtime {
                stamp: current.execution().unwrap().clone(),
                cursor: 1,
                fact: RuntimeFact::CallbackSettled {
                    callback: CallbackId::new("callback").unwrap(),
                    continuation: ContinuationId::new("continuation").unwrap(),
                },
            },
        );
        roundtrip(
            &current,
            Event::Runtime {
                stamp: current.execution().unwrap().clone(),
                cursor: 1,
                fact: RuntimeFact::CallbackAborted {
                    callback: CallbackId::new("callback").unwrap(),
                    unheard_card: "unheard_card".into(),
                },
            },
        );
        roundtrip(
            &current,
            Event::Runtime {
                stamp: current.execution().unwrap().clone(),
                cursor: 1,
                fact: RuntimeFact::EffectAccepted {
                    operation: OperationId::new("operation").unwrap(),
                },
            },
        );
        roundtrip(
            &current,
            Event::Runtime {
                stamp: current.execution().unwrap().clone(),
                cursor: 1,
                fact: RuntimeFact::EffectObserved {
                    operation: OperationId::new("operation").unwrap(),
                },
            },
        );
        roundtrip(
            &current,
            Event::Runtime {
                stamp: current.execution().unwrap().clone(),
                cursor: 1,
                fact: RuntimeFact::Notification,
            },
        );
        roundtrip(
            &current,
            Event::DrainObserved {
                obligation: DrainObligation::Execution(InstanceId::new("tuple-value").unwrap()),
            },
        );
        roundtrip(
            &current,
            Event::DrainObserved {
                obligation: DrainObligation::Work(WorkId::new("tuple-value").unwrap()),
            },
        );
        roundtrip(
            &current,
            Event::DrainObserved {
                obligation: DrainObligation::Callback(CallbackId::new("tuple-value").unwrap()),
            },
        );
        roundtrip(
            &current,
            Event::DrainObserved {
                obligation: DrainObligation::Merge(OperationId::new("tuple-value").unwrap()),
            },
        );
        roundtrip(
            &current,
            Event::DrainObserved {
                obligation: DrainObligation::Cleanup(OperationId::new("tuple-value").unwrap()),
            },
        );
        roundtrip(
            &current,
            Event::DrainObserved {
                obligation: DrainObligation::ExternalEffect(
                    OperationId::new("tuple-value").unwrap(),
                ),
            },
        );
        roundtrip(
            &current,
            Event::DrainObserved {
                obligation: DrainObligation::PostMerge(OperationId::new("tuple-value").unwrap()),
            },
        );
        roundtrip(
            &current,
            Event::Runtime {
                stamp: current.execution().unwrap().clone(),
                cursor: 1,
                fact: RuntimeFact::TurnStarted {
                    turn: TurnId::new("turn").unwrap(),
                    trigger: Trigger::Input(InputId::new("tuple-value").unwrap()),
                },
            },
        );
        roundtrip(
            &current,
            Event::Runtime {
                stamp: current.execution().unwrap().clone(),
                cursor: 1,
                fact: RuntimeFact::TurnStarted {
                    turn: TurnId::new("turn").unwrap(),
                    trigger: Trigger::OwnedContinuation(
                        ContinuationId::new("tuple-value").unwrap(),
                    ),
                },
            },
        );
        roundtrip(
            &current,
            Event::Runtime {
                stamp: current.execution().unwrap().clone(),
                cursor: 1,
                fact: RuntimeFact::Ask {
                    card: "card".into(),
                    callback: CallbackId::new("callback").unwrap(),
                    reason: WaitReason::Question,
                },
            },
        );
        roundtrip(
            &current,
            Event::Runtime {
                stamp: current.execution().unwrap().clone(),
                cursor: 1,
                fact: RuntimeFact::Ask {
                    card: "card".into(),
                    callback: CallbackId::new("callback").unwrap(),
                    reason: WaitReason::Permission,
                },
            },
        );
        roundtrip(
            &current,
            Event::Runtime {
                stamp: current.execution().unwrap().clone(),
                cursor: 1,
                fact: RuntimeFact::Ask {
                    card: "card".into(),
                    callback: CallbackId::new("callback").unwrap(),
                    reason: WaitReason::Pause,
                },
            },
        );
        roundtrip(
            &current,
            Event::Runtime {
                stamp: current.execution().unwrap().clone(),
                cursor: 1,
                fact: RuntimeFact::Ask {
                    card: "card".into(),
                    callback: CallbackId::new("callback").unwrap(),
                    reason: WaitReason::Recovery,
                },
            },
        );
        roundtrip(
            &current,
            Event::Runtime {
                stamp: current.execution().unwrap().clone(),
                cursor: 1,
                fact: RuntimeFact::Ask {
                    card: "card".into(),
                    callback: CallbackId::new("callback").unwrap(),
                    reason: WaitReason::Unheard,
                },
            },
        );
        roundtrip(
            &current,
            Event::Finish {
                intent: FinishIntent::Complete,
                cleanup: OperationId::new("cleanup").unwrap(),
                post_merge: None,
            },
        );
        roundtrip(
            &current,
            Event::Finish {
                intent: FinishIntent::Cancel,
                cleanup: OperationId::new("cleanup").unwrap(),
                post_merge: None,
            },
        );
    }
    #[test]
    fn corrupted_runtime_correlations_and_unknown_record_fields_fail_closed() {
        let current = aggregate();
        let event = Event::Runtime {
            stamp: current.execution().unwrap().clone(),
            cursor: 1,
            fact: RuntimeFact::Notification,
        };
        for field in [
            "task",
            "node",
            "conversation",
            "instance",
            "host",
            "generation",
        ] {
            let mut value = serde_json::to_value(EventRecord::from(&event)).unwrap();
            value["data"]["stamp"][field] = if field == "generation" {
                serde_json::json!(2)
            } else {
                serde_json::json!("other")
            };
            let record: EventRecord = serde_json::from_value(value).unwrap();
            assert!(matches!(
                record.decode(&current),
                Err(Error::CorruptJournal)
            ));
        }
        let mut value = serde_json::to_value(EventRecord::from(&event)).unwrap();
        value["data"]["stamp"]["unrecognized"] = serde_json::json!(true);
        assert!(serde_json::from_value::<EventRecord>(value).is_err());
    }
    #[test]
    fn journal_event_capacity_rejects_large_valid_events_and_accepts_small_control() {
        for count in [1, 6_000] {
            let event = Event::BlockDelivery {
                delivery: "delivery".into(),
                dependencies: (0..count)
                    .map(|index| TaskId::from(format!("dependency-{index:08}-{}", "x".repeat(180))))
                    .collect(),
            };
            let mut current = aggregate();
            current
                .apply(
                    1,
                    Event::Present {
                        delivery: "delivery".into(),
                    },
                )
                .unwrap();
            current.apply(2, event.clone()).unwrap();
            let expected = serde_json::to_vec(&EventRecord::from(&event)).unwrap();
            assert_eq!(expected.len() > crate::MAX_PAYLOAD, count > 1);
            if count == 1 {
                assert_eq!(encode(&event).unwrap().as_bytes(), expected);
            } else {
                assert!(matches!(encode(&event), Err(Error::InvalidInput)));
            }
        }
    }
    #[test]
    fn identity_decode_keeps_all_nine_errors_in_the_domain_category() {
        let current = aggregate();
        let runtime = |fact| EventRecord::Runtime {
            stamp: StampRecord::from(current.execution().unwrap()),
            cursor: 1,
            fact,
        };
        let admit = |conversation: &str, instance: &str, host: &str| EventRecord::Admit {
            node: "node".into(),
            conversation: conversation.into(),
            instance: instance.into(),
            host: host.into(),
        };
        for value in [" \t\n", "remote:value"] {
            let records = [
                ("conversation", admit(value, "instance", "host")),
                ("instance", admit("conversation", value, "host")),
                ("host", admit("conversation", "instance", value)),
                (
                    "input",
                    EventRecord::Answer {
                        card: "question".into(),
                        input: value.into(),
                    },
                ),
                (
                    "turn",
                    runtime(FactRecord::TurnStarted {
                        turn: value.into(),
                        trigger: TriggerRecord::Input("initial".into()),
                    }),
                ),
                (
                    "work",
                    runtime(FactRecord::WorkStarted {
                        turn: "turn".into(),
                        work: value.into(),
                    }),
                ),
                (
                    "continuation",
                    runtime(FactRecord::ContinuationConsumed {
                        continuation: value.into(),
                    }),
                ),
                (
                    "callback",
                    runtime(FactRecord::Ask {
                        card: "question".into(),
                        callback: value.into(),
                        reason: WaitRecord::Permission,
                    }),
                ),
                (
                    "operation",
                    runtime(FactRecord::EffectAccepted {
                        operation: value.into(),
                    }),
                ),
            ];
            for (name, record) in records {
                let decoded = record.decode(&current);
                if value.trim().is_empty() {
                    assert!(
                        matches!(decoded, Err(Error::Domain(Refusal::EmptyIdentity))),
                        "{name}: {decoded:?}"
                    );
                } else {
                    assert!(decoded.is_ok(), "{name}: {decoded:?}");
                }
            }
        }
        assert!(matches!(
            Error::from(alondra_foundation::IdentityError::InvalidGeneration),
            Error::Domain(Refusal::InvalidState)
        ));
    }
    #[test]
    fn legacy_process_tags_are_rejected_instead_of_reinterpreted_as_resource_facts() {
        for encoded in [r#"{"kind":"initialized"}"#,
            r#"{"kind":"process_exited","data":{"problem_card":"recovery"}}"#] {
            assert!(serde_json::from_str::<FactRecord>(encoded).is_err(),"{encoded}");
        }
        assert!(serde_json::from_str::<FactRecord>(r#"{"kind":"resource_available"}"#).is_ok());
        assert!(serde_json::from_str::<FactRecord>(r#"{"kind":"resource_released","data":{"problem_card":"recovery"}}"#).is_ok());
        assert!(serde_json::from_str::<DrainRecord>(r#"{"kind":"process","data":"instance"}"#).is_err());
        assert!(serde_json::from_str::<DrainRecord>(r#"{"kind":"execution","data":"instance"}"#).is_ok());
        assert!(serde_json::from_str::<EventRecord>(r#"{"kind":"retire_exited_execution","data":{"problem_card":"recovery","input":"initial"}}"#).is_err());
    }
    #[test]
    fn only_the_modes_that_grant_nothing_by_default_can_be_journaled() {
        let mode = |mode: &str| format!(r#"{{"kind":"request_control","data":{{"control":"control","kind":{{"kind":"set_permission_mode","data":{{"mode":{{"kind":"{mode}"}}}}}}}}}}"#);
        for kept in ["default", "plan", "dont_ask"] {
            assert!(serde_json::from_str::<EventRecord>(&mode(kept)).is_ok(), "{kept}");
        }
        for refused in ["accept_edits", "acceptEdits", "auto", "bypass_permissions", "bypassPermissions", "dontAsk"] {
            assert!(serde_json::from_str::<EventRecord>(&mode(refused)).is_err(), "{refused}");
        }
    }

}
