//! Thirty days after a task was last done or cancelled, its journal of lifecycle events gives way
//! to its summary: where its lifecycle ended, and the records rules read again once it is
//! reopened. Its history of states and times, its metrics and its lasting record live in other
//! tables and stay as they were.
use crate::owner::OwnerTransaction;
use crate::{DomainStore, StoreError};
use alondra_domain_model::journal_summary::summarized;
use alondra_foundation::TaskId;
use alondra_store::AuthorityScope;
use rusqlite::params;
use std::sync::Arc;

/// How long after a task last ended its journal is summarized.
pub const SUMMARY_AFTER_MS: i64 = 30 * 24 * 60 * 60 * 1000;
/// How many summarized events owe the store a rebuild that gives their pages back: rows deleted
/// across the whole table free few pages whole.
const EVENTS_PER_REBUILD: i64 = 20_000;

/// What one pass summarized.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Summarized {
    pub tasks: usize,
    pub events: usize,
}

impl OwnerTransaction<'_> {
    /// Replaces the journal of each of `tasks`, ended in the draft, with its summary. The draft's
    /// journals stay the ones a reload reads.
    pub(crate) fn summarize_journals(&mut self, tasks: &[TaskId]) -> Result<Summarized, StoreError> {
        let mut done = Summarized::default();
        for task in tasks {
            let state = &self.draft.state;
            if !state.tasks.get(task).is_some_and(|task| task.state.terminal()) {
                continue;
            }
            let lifecycle = state.lifecycle_of(task).map_err(StoreError::Domain)?;
            if lifecycle.ended().is_none() {
                continue;
            }
            let journal = state.lifecycle_journal.read(task).map_err(StoreError::Domain)?;
            let failure = state.with_details_of([task]).map_err(StoreError::Domain)?.task_failure(task);
            let records = summarized(&lifecycle, &journal, failure).map_err(StoreError::Domain)?;
            let kept = serde_json::to_string(&records).map_err(|error| StoreError::Storage(error.into()))?;
            done.events += self.journal.summarize(task, &kept)?;
            done.tasks += 1;
            if !state.lifecycle_journal.is_released(task) {
                Arc::make_mut(&mut self.draft.state).lifecycle_journal.insert(task.clone(), records);
            }
        }
        Ok(done)
    }
}

impl DomainStore {
    /// One pass of the summary of the journals of tasks that last ended `SUMMARY_AFTER_MS` before
    /// `now`: whole tasks, oldest first, until their events reach `limit` (at least one task).
    pub fn summarize_ended_journals(&mut self, now: i64, limit: usize) -> Result<Summarized, StoreError> {
        let tasks = self.journals_to_summarize(now, limit).map_err(StoreError::Storage)?;
        if tasks.is_empty() {
            return Ok(Summarized::default());
        }
        let scope = AuthorityScope::new(crate::epoch_of(&self.conn).map_err(StoreError::Storage)?)?;
        Ok(self.own(scope, |owner| {
            let summarized = owner.summarize_journals(&tasks)?;
            owe_rebuild_for(owner.conn, summarized.events).map_err(|error| StoreError::Storage(error.into()))?;
            Ok(summarized)
        })?
        .0)
    }

    fn journals_to_summarize(&self, now: i64, limit: usize) -> anyhow::Result<Vec<TaskId>> {
        let mut statement = self.conn.prepare(
            "WITH last AS(SELECT task_id,max(revision) revision FROM task_history GROUP BY task_id)
             SELECT t.id,j.revision-coalesce(s.revision,0) FROM tasks t
              JOIN last l ON l.task_id=t.id JOIN command_audit a ON a.revision=l.revision
              JOIN lifecycle_tasks j ON j.task_id=t.id LEFT JOIN lifecycle_summaries s ON s.task_id=t.id
             WHERE t.state IN('done','cancelled') AND a.at<=?1 AND j.revision>coalesce(s.revision,0)
             ORDER BY a.at,t.id",
        )?;
        let mut rows = statement.query(params![now - SUMMARY_AFTER_MS])?;
        let (mut tasks, mut events) = (vec![], 0usize);
        while let Some(row) = rows.next()? {
            if !tasks.is_empty() && events >= limit {
                break;
            }
            tasks.push(TaskId::from(row.get::<_, String>(0)?));
            events = events.saturating_add(usize::try_from(row.get::<_, i64>(1)?).unwrap_or(0));
        }
        Ok(tasks)
    }
}

/// Counts `events` toward the next rebuild, and owes it once they reach `EVENTS_PER_REBUILD`.
/// Written in the pass's own transaction: a write after it would make the next one load the whole
/// state again.
fn owe_rebuild_for(conn: &rusqlite::Connection, events: usize) -> rusqlite::Result<()> {
    if events == 0 {
        return Ok(());
    }
    let events = i64::try_from(events).unwrap_or(i64::MAX);
    conn.execute(
        "INSERT INTO retention_marks(policy,revision) VALUES('summarized_events',?1)
         ON CONFLICT(policy) DO UPDATE SET revision=revision+excluded.revision",
        [events],
    )?;
    let owed: i64 = conn.query_row("SELECT revision FROM retention_marks WHERE policy='summarized_events'", [], |row| row.get(0))?;
    if owed >= EVENTS_PER_REBUILD {
        conn.execute("INSERT OR IGNORE INTO retention_marks(policy,revision) VALUES('rebuild',0)", [])?;
        conn.execute("DELETE FROM retention_marks WHERE policy='summarized_events'", [])?;
    }
    Ok(())
}
