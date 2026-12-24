//! The records of a journal the domain let go of in memory, read back from the events the store
//! keeps. Each read opens its own connection: what it reads was committed before the journal was
//! released, and it never waits for the writer.
use alondra_domain_model::{record_for, DomainError, JournalSource, LifecycleRecord};
use alondra_foundation::{DataEpoch, TaskId};
use rusqlite::{Connection, OpenFlags};
use std::path::PathBuf;
use std::sync::Arc;

pub(crate) struct StoredJournals {
    path: PathBuf,
    epoch: DataEpoch,
}

impl StoredJournals {
    /// The source of the database `connection` is open on; none for one that lives only in memory,
    /// whose journals then stay where they are.
    pub(crate) fn of(connection: &Connection, epoch: &DataEpoch) -> Option<Arc<dyn JournalSource>> {
        let path = connection.path().filter(|path| !path.is_empty())?;
        Some(Arc::new(Self { path: path.into(), epoch: epoch.clone() }))
    }
}

impl JournalSource for StoredJournals {
    fn read(&self, task: &TaskId) -> Result<Vec<LifecycleRecord>, DomainError> {
        let fail = |detail: String| DomainError::new("lifecycle_journal", format!("The journal of task {task} cannot be read back: {detail}"));
        let connection = Connection::open_with_flags(&self.path, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NOFOLLOW).map_err(|error| fail(error.to_string()))?;
        connection.busy_timeout(std::time::Duration::from_secs(5)).map_err(|error| fail(error.to_string()))?;
        let scope = alondra_store::AuthorityScope::new(self.epoch.clone()).map_err(|error| fail(error.to_string()))?;
        let stored = alondra_store::read_task_journal::<_, anyhow::Error>(&connection, &scope, task, |lifecycle, event, texts| Ok(record_for(lifecycle, event, texts)?))
            .map_err(|error| fail(format!("{error:#}")))?
            .ok_or_else(|| fail("it has no events".into()))?;
        let mut records = alondra_domain_model::journal_summary::first_records(task, &stored.initial, stored.summary.as_ref().map(|summary| summary.kept.as_str()))?;
        records.extend(stored.entries);
        Ok(records)
    }
}
