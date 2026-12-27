// implements: finished-work/usage
//! How much the search of finished work is used, by day and by who used it, without what was
//! searched. It is kept with the domain, so it outlives the index.
use crate::DomainStore;
use alondra_engine_ports::finished_work::{Reader, Use, UseReport, Uses};
use anyhow::Result;
use rusqlite::params;

pub(crate) const SCHEMA: &str = "CREATE TABLE IF NOT EXISTS finished_work_uses(
  day INTEGER NOT NULL, reader TEXT NOT NULL CHECK(reader IN('orchestrator','agent')),
  searches INTEGER NOT NULL DEFAULT 0, found INTEGER NOT NULL DEFAULT 0, opened INTEGER NOT NULL DEFAULT 0, PRIMARY KEY(day, reader));
CREATE INDEX IF NOT EXISTS interactions_of_request ON interactions(request_id) WHERE request_id IS NOT NULL;";

const DAY_MS: i64 = 86_400_000;

fn name(reader: Reader) -> &'static str {
    match reader {
        Reader::Orchestrator => "orchestrator",
        Reader::Agent => "agent",
    }
}

impl DomainStore {
    pub(crate) fn count_finished_work_use(&mut self, reader: Reader, used: Use, now: i64) -> Result<()> {
        let (searches, found, opened) = match used {
            Use::Search { found } => (1, i64::from(found), 0),
            Use::Opening => (0, 0, 1),
        };
        self.conn.execute(
            "INSERT INTO finished_work_uses(day,reader,searches,found,opened) VALUES(?1,?2,?3,?4,?5)
             ON CONFLICT(day,reader) DO UPDATE SET searches=searches+excluded.searches,found=found+excluded.found,opened=opened+excluded.opened",
            params![now.div_euclid(DAY_MS), name(reader), searches, found, opened])?;
        self.note_side_write();
        Ok(())
    }

    /// The uses since `since`, the whole day of it included; all of them without it.
    pub(crate) fn finished_work_uses(&self, since: Option<i64>) -> Result<UseReport> {
        let uses = |reader: Reader| {
            self.conn.query_row(
                "SELECT coalesce(sum(searches),0),coalesce(sum(found),0),coalesce(sum(opened),0) FROM finished_work_uses WHERE reader=?1 AND (?2 IS NULL OR day>=?2)",
                params![name(reader), since.map(|since| since.div_euclid(DAY_MS))],
                |row| Ok(Uses { searches: row.get::<_, i64>(0)? as u64, found: row.get::<_, i64>(1)? as u64, opened: row.get::<_, i64>(2)? as u64 }))
        };
        Ok(UseReport { orchestrator: uses(Reader::Orchestrator)?, agents: uses(Reader::Agent)? })
    }
}
