// implements: worktree-volume
//! Where each worktree Alondra moved was and is. The move changes, in the transaction that records
//! it, every stored folder a later launch starts from; what a conversation or a host kept of the old
//! one is read through these moves.
use crate::{DomainStore, repository::exec};
use alondra_domain_model::TaskId;
use alondra_engine_ports::worktrees::{Repository, WorktreeMove};
use anyhow::Result;
use rusqlite::{Connection, params};

pub(crate) const SCHEMA: &str = "CREATE TABLE IF NOT EXISTS worktree_moves(\
 id INTEGER PRIMARY KEY,\
 task_id TEXT NOT NULL REFERENCES tasks(id),\
 path TEXT NOT NULL CHECK(substr(path,1,1)='/'),\
 moved_to TEXT NOT NULL CHECK(substr(moved_to,1,1)='/'),\
 at INTEGER NOT NULL,\
 original_deleted INTEGER NOT NULL DEFAULT 0 CHECK(original_deleted IN(0,1)));";

/// Each stored folder that is the moved one or inside it, as the table, what is set and how it is read.
const FOLDERS: [(&str, &str, &str); 4] = [
    ("task_worktrees", "dir", "dir"),
    ("inherited_worktrees", "dir", "dir"),
    ("task_launch_plans", "plan", "json_extract(plan,'$.cwd')"),
    ("launch_queue", "body", "json_extract(body,'$.body.cwd')"),
];

pub(crate) fn record(conn: &Connection, task: &TaskId, path: &str, to: &str, storage: Option<&Repository>) -> Result<()> {
    exec(conn, "INSERT INTO worktree_moves(task_id,path,moved_to,at) VALUES(?1,?2,?3,?4)", params![task.0, path, to, alondra_core::now_millis()])?;
    if let Some(storage) = storage {
        exec(conn, "INSERT INTO worktree_storage(path,storage) VALUES(?1,?2) ON CONFLICT(path) DO UPDATE SET storage=excluded.storage",
            params![to, serde_json::to_string(storage)?])?;
    }
    for (table, column, folder) in FOLDERS {
        let moved = format!("?2||substr({folder},length(?1)+1)");
        let value = match folder.split_once("'$.").and_then(|(_, rest)| rest.split_once('\'')) {
            Some((field, _)) => format!("json_set({column},'$.{field}',{moved})"),
            None => moved,
        };
        exec(conn, &format!("UPDATE {table} SET {column}={value} WHERE {folder}=?1 OR substr({folder},1,length(?1)+1)=?1||'/'"), params![path, to])?;
    }
    Ok(())
}

impl DomainStore {
    pub fn worktree_moves(&self, task: &TaskId) -> Result<Vec<WorktreeMove>> {
        self.moves("task_id=?1", params![task.0])
    }

    pub fn worktree_moves_with_original(&self) -> Result<Vec<WorktreeMove>> {
        self.moves("original_deleted=0", params![])
    }

    fn moves(&self, which: &str, values: impl rusqlite::Params) -> Result<Vec<WorktreeMove>> {
        let mut query = self.conn.prepare(&format!("SELECT path,moved_to FROM worktree_moves WHERE {which} ORDER BY id"))?;
        let rows = query.query_map(values, |row| Ok(WorktreeMove { path: row.get(0)?, moved_to: row.get(1)? }))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn worktree_original_deleted(&mut self, step: &WorktreeMove) -> Result<()> {
        self.conn.execute("UPDATE worktree_moves SET original_deleted=1 WHERE path=?1 AND moved_to=?2", params![step.path, step.moved_to])?;
        self.note_side_write();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Fixture, seeded};
    use alondra_domain_model::LaunchPlan;
    use alondra_engine_ports::worktrees::{earlier, moved};

    #[test]
    fn a_move_changes_every_stored_folder_and_what_kept_the_old_one_finds_the_new() {
        let fixture = Fixture::new();
        let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
        seeded(&mut store);
        let task = TaskId::from("task-1");
        store.set_task_worktree(&task, "/repo/w%_/t/src", 1).unwrap();
        store.set_inherited_worktree("agent-1", "/repo/w%_/t", "agent-0", 1).unwrap();
        store.set_inherited_worktree("agent-2", "/repo/w%_/t-2", "agent-0", 1).unwrap();
        store.set_launch_plan(&task, &LaunchPlan::new("node", "/repo/w%_/t"), 1).unwrap();
        record(&store.conn, &task, "/repo/w%_/t", "/volume/repo/t", None).unwrap();
        assert_eq!(store.task_worktree(&task).unwrap().as_deref(), Some("/volume/repo/t/src"));
        assert_eq!(store.inherited_worktree("agent-1").unwrap().as_deref(), Some("/volume/repo/t"));
        assert_eq!(store.inherited_worktree("agent-2").unwrap().as_deref(), Some("/repo/w%_/t-2"), "another folder with a longer name stays");
        assert_eq!(store.launch_plan(&task).unwrap().unwrap().cwd, "/volume/repo/t");
        record(&store.conn, &task, "/volume/repo/t", "/other/repo/t", None).unwrap();
        let moves = store.worktree_moves(&task).unwrap();
        assert_eq!(moved("/repo/w%_/t/src", &moves), "/other/repo/t/src");
        assert_eq!(moved("/repo/elsewhere", &moves), "/repo/elsewhere");
        assert_eq!(earlier("/other/repo/t/src", &moves), [std::path::PathBuf::from("/volume/repo/t/src"), "/repo/w%_/t/src".into()]);
        assert_eq!(store.worktree_moves_with_original().unwrap(), moves);
        store.worktree_original_deleted(&moves[0]).unwrap();
        assert_eq!(store.worktree_moves_with_original().unwrap(), moves[1..]);
    }
}
