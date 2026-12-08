//! The summary that replaces the journal of a task ended more than 30 days ago: where its
//! lifecycle ended, the records rules read again after a reopening, and the last failure its crash
//! report explains. A summarized journal starts with its `Summarized` record and goes on with the
//! records written after it.
use crate::{DomainError, LifecycleRecord, ReportedFailure};
use alondra_domain::{EndedLifecycle, InputId, OperationId, TaskLifecycle};
use alondra_foundation::{InteractionId, TaskId};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// An ended lifecycle as a summary keeps it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SummarizedLifecycle {
    pub cancelled: bool,
    pub generation: u64,
    pub cancelled_through_generation: u64,
    pub plan_revision: u64,
    pub plan_reviews: BTreeMap<InteractionId, u64>,
    pub post_merge: Option<String>,
    pub doubts: BTreeMap<InteractionId, String>,
    pub settled: BTreeSet<String>,
    pub empty_turns: u8,
    pub woken: Option<String>,
    pub recoveries: u8,
    pub ending: bool,
    pub replacing: bool,
    pub owed_since: u64,
}

fn corrupt(task: &TaskId, detail: impl std::fmt::Display) -> DomainError {
    DomainError::new("lifecycle_journal", format!("The summary of task {task}'s journal cannot be read: {detail}"))
}

impl SummarizedLifecycle {
    pub fn of(ended: &EndedLifecycle) -> Self {
        Self {
            cancelled: ended.cancelled,
            generation: ended.generation,
            cancelled_through_generation: ended.cancelled_through_generation,
            plan_revision: ended.plan_revision,
            plan_reviews: ended.plan_reviews.clone(),
            post_merge: ended.post_merge.as_ref().map(|operation| operation.as_str().to_owned()),
            doubts: ended.doubts.iter().map(|(card, input)| (card.clone(), input.as_str().to_owned())).collect(),
            settled: ended.settled.iter().map(|input| input.as_str().to_owned()).collect(),
            empty_turns: ended.empty_turns,
            woken: ended.woken.as_ref().map(|input| input.as_str().to_owned()),
            recoveries: ended.recoveries,
            ending: ended.ending,
            replacing: ended.replacing,
            owed_since: ended.owed_since,
        }
    }

    /// The ended lifecycle of `task` at `revision` this summary keeps.
    pub fn ended(&self, task: &TaskId, revision: u64) -> Result<EndedLifecycle, DomainError> {
        let input = |value: &str| InputId::new(value).map_err(|error| corrupt(task, format!("input {value:?}: {error:?}")));
        Ok(EndedLifecycle {
            task: task.clone(),
            revision,
            cancelled: self.cancelled,
            generation: self.generation,
            cancelled_through_generation: self.cancelled_through_generation,
            plan_revision: self.plan_revision,
            plan_reviews: self.plan_reviews.clone(),
            post_merge: self.post_merge.as_deref().map(|operation| OperationId::new(operation).map_err(|error| corrupt(task, format!("operation {operation:?}: {error:?}")))).transpose()?,
            doubts: self.doubts.iter().map(|(card, doubt)| Ok((card.clone(), input(doubt)?))).collect::<Result<_, DomainError>>()?,
            settled: self.settled.iter().map(|settled| input(settled)).collect::<Result<_, DomainError>>()?,
            empty_turns: self.empty_turns,
            woken: self.woken.as_deref().map(input).transpose()?,
            recoveries: self.recoveries,
            ending: self.ending,
            replacing: self.replacing,
            owed_since: self.owed_since,
        })
    }

    pub(crate) fn rebuilt_at(&self, task: &TaskId, revision: u64) -> Result<TaskLifecycle, DomainError> {
        TaskLifecycle::from_ended(self.ended(task, revision)?).map_err(|refusal| corrupt(task, format!("{refusal:?}")))
    }
}

impl LifecycleRecord {
    /// The record that summarizes `lifecycle`, an ended one, keeping `kept` records after it.
    pub fn summarizing(lifecycle: &TaskLifecycle, kept: usize, failure: Option<ReportedFailure>) -> Result<Self, DomainError> {
        let ended = lifecycle.ended().ok_or_else(|| corrupt(lifecycle.task(), "only an ended task is summarized"))?;
        Ok(Self::Summarized { revision: ended.revision, lifecycle: SummarizedLifecycle::of(&ended), kept, failure: failure.map(|failure| failure.word().to_owned()) })
    }
}

/// Whether rules read `record` again once its task was reopened, so a summary keeps it: the
/// executions it was admitted on, the questions whose answer goes to the next execution, the
/// doubts already resent and how its work after the merge ended.
pub fn kept_by_summary(record: &LifecycleRecord) -> bool {
    matches!(record, LifecycleRecord::Admitted { .. } | LifecycleRecord::QuestionKept { .. } | LifecycleRecord::DoubtResent { .. } | LifecycleRecord::PostMergeEnded { .. })
}

/// The journal that summarizes `journal`, whose replay is `lifecycle`, an ended one: its summary
/// first, then the records it keeps, in order. A journal summarized before keeps what its summary
/// kept.
pub fn summarized(lifecycle: &TaskLifecycle, journal: &crate::Journal, failure: Option<ReportedFailure>) -> Result<Vec<LifecycleRecord>, DomainError> {
    let kept: Vec<LifecycleRecord> = journal.iter().filter(|record| kept_by_summary(record)).cloned().collect();
    let mut records = Vec::with_capacity(kept.len() + 1);
    records.push(LifecycleRecord::summarizing(lifecycle, kept.len(), failure)?);
    records.extend(kept);
    Ok(records)
}

/// The records a stored journal starts with: its planned record, or the summary and the records
/// it keeps as the store kept them (`kept`).
pub fn first_records(task: &TaskId, initial: &InputId, kept: Option<&str>) -> Result<Vec<LifecycleRecord>, DomainError> {
    let Some(kept) = kept else { return Ok(vec![LifecycleRecord::Planned { input: initial.as_str().into() }]) };
    let records: Vec<LifecycleRecord> = serde_json::from_str(kept).map_err(|error| corrupt(task, error))?;
    match records.first() {
        Some(LifecycleRecord::Summarized { kept, .. }) if records.len() == kept + 1 => Ok(records),
        _ => Err(corrupt(task, "it does not hold a summary and the records it keeps")),
    }
}
