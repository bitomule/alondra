//! The summary that replaces the events of a task ended more than 30 days ago: the lifecycle its
//! events rebuilt, at the revision they reached, and what its reader keeps of them (`kept`, which
//! the store keeps as it is given). A task's replay starts from its summary and applies only the
//! events after it; the store deletes an event only once a summary covers its revision.
use crate::{Error, LifecycleTransaction, Result};
use alondra_domain::{EndedLifecycle, InputId, OperationId, TaskLifecycle};
use alondra_foundation::{InteractionId, Revision, TaskId};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub(crate) const SCHEMA: &str = include_str!("history_summary.sql");

/// A task's summary as the store keeps it: the revision it covers and what its reader kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredSummary {
    pub revision: Revision,
    pub kept: String,
}

#[derive(Serialize, Deserialize)]
struct Encoded {
    cancelled: bool,
    generation: u64,
    cancelled_through_generation: u64,
    plan_revision: u64,
    plan_reviews: BTreeMap<String, u64>,
    post_merge: Option<String>,
    doubts: BTreeMap<String, String>,
    settled: BTreeSet<String>,
    empty_turns: u8,
    woken: Option<String>,
    recoveries: u8,
    ending: bool,
    replacing: bool,
    owed_since: u64,
}

fn encode(ended: &EndedLifecycle) -> Result<String> {
    serde_json::to_string(&Encoded {
        cancelled: ended.cancelled,
        generation: ended.generation,
        cancelled_through_generation: ended.cancelled_through_generation,
        plan_revision: ended.plan_revision,
        plan_reviews: ended.plan_reviews.iter().map(|(review, revision)| (review.0.clone(), *revision)).collect(),
        post_merge: ended.post_merge.as_ref().map(|operation| operation.as_str().to_owned()),
        doubts: ended.doubts.iter().map(|(card, input)| (card.0.clone(), input.as_str().to_owned())).collect(),
        settled: ended.settled.iter().map(|input| input.as_str().to_owned()).collect(),
        empty_turns: ended.empty_turns,
        woken: ended.woken.as_ref().map(|input| input.as_str().to_owned()),
        recoveries: ended.recoveries,
        ending: ended.ending,
        replacing: ended.replacing,
        owed_since: ended.owed_since,
    })
    .map_err(|_| Error::InvalidInput)
}

fn decode(task: &TaskId, revision: Revision, text: &str) -> Result<TaskLifecycle> {
    let broken = || Error::journal(task, revision, None, "SummaryDecode", None);
    let encoded: Encoded = serde_json::from_str(text).map_err(|_| broken())?;
    let input = |value: String| InputId::new(value).map_err(|_| broken());
    let ended = EndedLifecycle {
        task: task.clone(),
        revision,
        cancelled: encoded.cancelled,
        generation: encoded.generation,
        cancelled_through_generation: encoded.cancelled_through_generation,
        plan_revision: encoded.plan_revision,
        plan_reviews: encoded.plan_reviews.into_iter().map(|(review, revision)| (InteractionId(review), revision)).collect(),
        post_merge: encoded.post_merge.map(|operation| OperationId::new(operation).map_err(|_| broken())).transpose()?,
        doubts: encoded.doubts.into_iter().map(|(card, doubt)| Ok((InteractionId(card), input(doubt)?))).collect::<Result<_>>()?,
        settled: encoded.settled.into_iter().map(input).collect::<Result<_>>()?,
        empty_turns: encoded.empty_turns,
        woken: encoded.woken.map(input).transpose()?,
        recoveries: encoded.recoveries,
        ending: encoded.ending,
        replacing: encoded.replacing,
        owed_since: encoded.owed_since,
    };
    TaskLifecycle::from_ended(ended).map_err(|refusal| Error::journal(task, revision, None, "SummaryDecode", Some(refusal)))
}

/// The lifecycle `task`'s replay starts from, with what its summary kept, when it has one.
pub(crate) fn base(connection: &Connection, task: &TaskId) -> Result<Option<(TaskLifecycle, StoredSummary)>> {
    let row: Option<(Revision, String, String)> = connection
        .prepare_cached("SELECT revision,lifecycle,kept FROM lifecycle_summaries WHERE task_id=?1")?
        .query_row(params![task.0], |row| Ok((crate::read_number(row, 0)?, row.get(1)?, row.get(2)?)))
        .optional()?;
    row.map(|(revision, lifecycle, kept)| Ok((decode(task, revision, &lifecycle)?, StoredSummary { revision, kept }))).transpose()
}

/// Every summary, by task, as `base` reads each one.
pub(crate) fn every_base(connection: &Connection) -> Result<BTreeMap<String, (TaskLifecycle, StoredSummary)>> {
    let mut statement = connection.prepare("SELECT task_id,revision,lifecycle,kept FROM lifecycle_summaries")?;
    let mut rows = statement.query([])?;
    let mut bases = BTreeMap::new();
    while let Some(row) = rows.next()? {
        let (task, revision): (String, Revision) = (row.get(0)?, crate::read_number(row, 1)?);
        let (lifecycle, kept): (String, String) = (row.get(2)?, row.get(3)?);
        let id = TaskId::from(task.as_str());
        bases.insert(task, (decode(&id, revision, &lifecycle)?, StoredSummary { revision, kept }));
    }
    Ok(bases)
}

/// Installs the summaries' table and guards on a journal that has none, and checks them.
pub(crate) fn install(connection: &Connection, install: bool) -> Result<()> {
    let present: bool = connection.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='lifecycle_summaries')", [], |row| row.get(0))?;
    if !present && install {
        connection.execute_batch(SCHEMA)?;
    }
    Ok(())
}

impl LifecycleTransaction<'_> {
    /// Replaces the events of `task`, which ended, with its summary: the lifecycle they rebuild and
    /// `kept`, what its reader keeps of them. How many events it deleted.
    pub fn summarize(&mut self, task: &TaskId, kept: &str) -> Result<usize> {
        staging!(self, {
            let aggregate = self.aggregate(task)?;
            let ended = aggregate.ended().ok_or(Error::Domain(alondra_domain::Refusal::InvalidState))?;
            let lifecycle = encode(&ended)?;
            let revision = crate::sql_number(ended.revision)?;
            self.transaction.execute(
                "INSERT INTO lifecycle_summaries(task_id,revision,lifecycle,kept) VALUES(?1,?2,?3,?4)
                 ON CONFLICT(task_id) DO UPDATE SET revision=excluded.revision,lifecycle=excluded.lifecycle,kept=excluded.kept",
                params![task.0, revision, lifecycle, kept],
            )?;
            Ok(self.transaction.execute("DELETE FROM lifecycle_events WHERE task_id=?1 AND revision<=?2", params![task.0, revision])?)
        })
    }
}
