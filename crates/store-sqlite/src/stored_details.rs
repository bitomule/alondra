// implements: daemon-memory
//! The cards, validation, specs and stages an ended task let go of in memory, read back from the
//! rows the store keeps. Each read opens its own connection: what it reads was committed before
//! the task released them, and it never waits for the writer.
use alondra_domain_model::{DetailsSource, DomainError, TaskDetails};
use alondra_foundation::{InteractionId, TaskId};
use rusqlite::{Connection, OpenFlags, OptionalExtension};
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;

pub(crate) struct StoredDetails {
    path: PathBuf,
}

impl StoredDetails {
    /// The source of the database `connection` is open on; none for one that lives only in memory,
    /// whose ended tasks then keep their details where they are.
    pub(crate) fn of(connection: &Connection) -> Option<Arc<dyn DetailsSource>> {
        let path = connection.path().filter(|path| !path.is_empty())?;
        Some(Arc::new(Self { path: path.into() }))
    }

    fn open(&self) -> rusqlite::Result<Connection> {
        let connection = Connection::open_with_flags(&self.path, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NOFOLLOW)?;
        connection.busy_timeout(std::time::Duration::from_secs(5))?;
        Ok(connection)
    }
}

fn stored<T: serde::de::DeserializeOwned + Default>(connection: &Connection, table: &str, column: &str, task: &TaskId) -> anyhow::Result<T> {
    let text: Option<String> = connection.query_row(&format!("SELECT {column} FROM {table} WHERE task_id=?1"), [&task.0], |row| row.get(0)).optional()?;
    Ok(text.map(|text| serde_json::from_str(&text)).transpose()?.unwrap_or_default())
}

impl DetailsSource for StoredDetails {
    fn read(&self, task: &TaskId) -> Result<TaskDetails, DomainError> {
        let read = || -> anyhow::Result<TaskDetails> {
            let connection = self.open()?;
            Ok(TaskDetails {
                cards: crate::repository::load_cards(&connection, crate::repository::CardsOf::Task(&task.0))?.into_iter().map(|(_, card)| card).collect(),
                stages: stored(&connection, "task_stages", "stages", task)?,
                specs: stored(&connection, "task_specs", "specs", task)?,
                validation: stored(&connection, "task_validations", "validation", task)?,
            })
        };
        read().map_err(|error| DomainError::new("task_details", format!("The details of task {task} cannot be read back: {error:#}")))
    }

    fn tasks_of_cards(&self, cards: &[InteractionId]) -> Result<BTreeSet<TaskId>, DomainError> {
        let read = || -> anyhow::Result<BTreeSet<TaskId>> {
            let connection = self.open()?;
            let mut query = connection.prepare("SELECT task_id FROM interactions WHERE id=?1 AND scope_kind='task'")?;
            let mut tasks = BTreeSet::new();
            for card in cards {
                if let Some(Some(task)) = query.query_row([&card.0], |row| row.get::<_, Option<String>>(0)).optional()? {
                    tasks.insert(TaskId::from(task));
                }
            }
            Ok(tasks)
        };
        read().map_err(|error| DomainError::new("task_details", format!("The tasks of cards {cards:?} cannot be read: {error:#}")))
    }
}
