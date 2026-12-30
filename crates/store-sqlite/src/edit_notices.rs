// implements: edit-notice/record
//! Which notices of specs and of clashes each task got, and what each session's checkouts held at the last look.
//! The notices are pruned with the other figures of their task (`metrics_fold`).
use crate::DomainStore;
use alondra_engine_ports::clashes::Clashed;
use anyhow::Result;
use rusqlite::{OptionalExtension, params};

pub(super) const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS edit_notices(
  id INTEGER PRIMARY KEY, task_id TEXT NOT NULL, session_id TEXT NOT NULL, agent TEXT NOT NULL,
  component TEXT NOT NULL, at INTEGER NOT NULL, forgotten INTEGER NOT NULL DEFAULT 0);
CREATE UNIQUE INDEX IF NOT EXISTS edit_notices_told ON edit_notices(session_id, agent, component) WHERE forgotten=0;
CREATE INDEX IF NOT EXISTS edit_notices_task ON edit_notices(task_id);
CREATE TABLE IF NOT EXISTS clash_notices(
  id INTEGER PRIMARY KEY, task_id TEXT NOT NULL, session_id TEXT NOT NULL, agent TEXT NOT NULL,
  other_task TEXT NOT NULL, file TEXT NOT NULL, at INTEGER NOT NULL, forgotten INTEGER NOT NULL DEFAULT 0);
CREATE UNIQUE INDEX IF NOT EXISTS clash_notices_told ON clash_notices(session_id, agent, other_task, file) WHERE forgotten=0;
CREATE INDEX IF NOT EXISTS clash_notices_task ON clash_notices(task_id);
CREATE TABLE IF NOT EXISTS edit_notice_checkouts(
  session_id TEXT NOT NULL, root TEXT NOT NULL, state TEXT NOT NULL, at INTEGER NOT NULL,
  PRIMARY KEY(session_id, root));
";

impl DomainStore {
    pub(super) fn edit_notices_known(&self, session: &str, agent: &str) -> Result<Vec<String>> {
        let mut query = self.conn.prepare("SELECT component FROM edit_notices WHERE session_id=?1 AND agent=?2 AND forgotten=0")?;
        Ok(query.query_map(params![session, agent], |row| row.get(0))?.collect::<rusqlite::Result<_>>()?)
    }

    pub(super) fn claim_edit_notices(&mut self, task: &str, session: &str, agent: &str, components: &[String], now: i64) -> Result<Vec<String>> {
        self.beside_the_domain(|conn| Self::claim_in(conn, task, session, agent, components, now))
    }

    fn claim_in(conn: &rusqlite::Connection, task: &str, session: &str, agent: &str, components: &[String], now: i64) -> Result<Vec<String>> {
        let tx = conn.unchecked_transaction()?;
        let mut claimed = Vec::new();
        for component in components {
            let added = tx.execute("INSERT OR IGNORE INTO edit_notices(task_id, session_id, agent, component, at) VALUES(?1,?2,?3,?4,?5)", params![task, session, agent, component, now])?;
            if added > 0 {
                claimed.push(component.clone());
            }
        }
        tx.commit()?;
        Ok(claimed)
    }

    pub(super) fn forget_edit_notices(&mut self, session: &str, agent: &str) -> Result<()> {
        self.beside_the_domain(|conn| {
            let tx = conn.unchecked_transaction()?;
            tx.execute("UPDATE edit_notices SET forgotten=1 WHERE session_id=?1 AND agent=?2", params![session, agent])?;
            tx.execute("UPDATE clash_notices SET forgotten=1 WHERE session_id=?1 AND agent=?2", params![session, agent])?;
            tx.commit()
        })?;
        Ok(())
    }

    pub(super) fn clash_notices_known(&self, session: &str, agent: &str) -> Result<Vec<Clashed>> {
        let mut query = self.conn.prepare("SELECT other_task, file FROM clash_notices WHERE session_id=?1 AND agent=?2 AND forgotten=0")?;
        Ok(query.query_map(params![session, agent], |row| Ok(Clashed { task: row.get(0)?, file: row.get(1)? }))?.collect::<rusqlite::Result<_>>()?)
    }

    pub(super) fn claim_clash_notices(&mut self, task: &str, session: &str, agent: &str, clashes: &[Clashed], now: i64) -> Result<Vec<Clashed>> {
        self.beside_the_domain(|conn| Self::claim_clashes_in(conn, task, session, agent, clashes, now))
    }

    fn claim_clashes_in(conn: &rusqlite::Connection, task: &str, session: &str, agent: &str, clashes: &[Clashed], now: i64) -> Result<Vec<Clashed>> {
        let tx = conn.unchecked_transaction()?;
        let mut claimed = Vec::new();
        for clash in clashes {
            let added = tx.execute("INSERT OR IGNORE INTO clash_notices(task_id, session_id, agent, other_task, file, at) VALUES(?1,?2,?3,?4,?5,?6)", params![task, session, agent, clash.task, clash.file, now])?;
            if added > 0 {
                claimed.push(clash.clone());
            }
        }
        tx.commit()?;
        Ok(claimed)
    }

    pub(super) fn edit_notice_checkout(&self, session: &str, root: &str) -> Result<Option<String>> {
        Ok(self.conn.query_row("SELECT state FROM edit_notice_checkouts WHERE session_id=?1 AND root=?2", params![session, root], |row| row.get(0)).optional()?)
    }

    pub(super) fn save_edit_notice_checkout(&mut self, session: &str, root: &str, state: &str, now: i64) -> Result<()> {
        self.beside_the_domain(|conn| conn.execute("INSERT INTO edit_notice_checkouts(session_id, root, state, at) VALUES(?1,?2,?3,?4)
            ON CONFLICT(session_id, root) DO UPDATE SET state=excluded.state, at=excluded.at", params![session, root, state, now]))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: i64 = 86_400_000;

    fn claim(store: &mut DomainStore, agent: &str, component: &str, at: i64) -> usize {
        store.claim_edit_notices("t", "s", agent, &[component.to_owned()], at).unwrap().len()
    }

    // spec: edit-notice/record/kept-per-task
    #[test]
    fn every_notice_given_is_recorded_once_in_its_task() {
        let fixture = crate::testing::Fixture::new();
        let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
        assert_eq!(claim(&mut store, "", "refunds", 10), 1);
        assert_eq!(claim(&mut store, "", "invoices", 11), 1);
        assert_eq!(claim(&mut store, "a", "refunds", 12), 1);
        assert_eq!(claim(&mut store, "a", "refunds", 13), 0);
        let mut query = store.conn.prepare("SELECT component, agent, at FROM edit_notices WHERE task_id='t' ORDER BY at").unwrap();
        let records: Vec<(String, String, i64)> = query.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?))).unwrap().collect::<rusqlite::Result<_>>().unwrap();
        assert_eq!(records, [("refunds".to_owned(), String::new(), 10), ("invoices".to_owned(), String::new(), 11), ("refunds".to_owned(), "a".to_owned(), 12)]);
        drop(query);
        store.forget_edit_notices("s", "a").unwrap();
        assert_eq!(store.edit_notices_known("s", "a").unwrap(), Vec::<String>::new());
        assert_eq!(claim(&mut store, "a", "refunds", 14), 1);
    }

    // spec: clash-notice/never-holds/each-clash-told-is-recorded-once-in-its-task
    #[test]
    fn every_clash_told_is_recorded_once_in_its_task() {
        let fixture = crate::testing::Fixture::new();
        let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
        let clash = |file: &str| Clashed { task: "t1".into(), file: file.into() };
        let told = [clash("a.rs"), clash("b.rs")];
        assert_eq!(store.claim_clash_notices("t2", "s", "", &told, 10).unwrap(), told);
        assert!(store.claim_clash_notices("t2", "s", "", &told, 11).unwrap().is_empty());
        let mut query = store.conn.prepare("SELECT other_task, file, agent, at FROM clash_notices WHERE task_id='t2' ORDER BY file").unwrap();
        let records: Vec<(String, String, String, i64)> = query.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))).unwrap().collect::<rusqlite::Result<_>>().unwrap();
        assert_eq!(records, [("t1".to_owned(), "a.rs".to_owned(), String::new(), 10), ("t1".to_owned(), "b.rs".to_owned(), String::new(), 10)]);
        drop(query);
        assert_eq!(store.clash_notices_known("s", "").unwrap().len(), 2);
        store.forget_edit_notices("s", "").unwrap();
        assert!(store.clash_notices_known("s", "").unwrap().is_empty());
        assert_eq!(store.claim_clash_notices("t2", "s", "", &told, 12).unwrap().len(), 2);
    }

    fn done(store: &DomainStore, finished_at: i64) {
        store.conn.execute(
            "INSERT INTO task_metrics(task_id,project,outcome,finished_at,clean,change_rounds,reviewer_rounds,interventions,reopened,relaunched,work_ms,waiting_user_ms,queued_ms,blocked_ms,measured,sessions,steps,subagent_steps,looks,polls,pr_merged,folded_revision)
             VALUES('t','p','done',?1,1,0,0,0,0,0,0,0,0,0,1,1,40,0,15,0,0,1)",
            params![finished_at],
        ).unwrap();
        store.conn.execute("INSERT INTO task_model_usage(task_id,model,provider,cost_micros,input,output,cache_read,cache_write) VALUES('t','opus','claude',9000000,1,1,0,0)", []).unwrap();
    }

    fn count(store: &DomainStore) -> i64 {
        store.conn.query_row("SELECT count(*) FROM edit_notices", [], |row| row.get(0)).unwrap()
    }

    // spec: edit-notice/record/outlives-the-session
    #[test]
    fn the_record_stays_as_long_as_the_other_figures_of_its_task() {
        let fixture = crate::testing::Fixture::new();
        let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
        claim(&mut store, "", "refunds", DAY);
        done(&store, DAY);
        let fold = |store: &mut DomainStore, now: i64| {
            let tx = store.conn.transaction().unwrap();
            crate::metrics_fold::tasks_into_weeks(&tx, now, 100).unwrap();
            tx.commit().unwrap();
        };
        fold(&mut store, 61 * DAY);
        let figures: (i64, i64, i64) = store.conn.query_row(
            "SELECT (SELECT sum(cost_micros) FROM task_model_usage WHERE task_id=m.task_id), steps, looks FROM task_metrics m WHERE task_id='t'",
            [], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        ).unwrap();
        assert_eq!((figures, count(&store)), ((9_000_000, 40, 15), 1));
        fold(&mut store, 200 * DAY);
        assert_eq!(count(&store), 0);
    }
}
