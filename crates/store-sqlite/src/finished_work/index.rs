// implements: finished-work/index
//! The index of finished work: a file of its own, made from the domain database, that each search
//! brings up to date and that can be thrown away.
use super::{Origin, Work, entries, finished, kind_name, project_key};
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, ErrorCode, OpenFlags, OptionalExtension, TransactionBehavior, params};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

/// Another shape of the index, or another choice of what goes in it, takes another number.
const FORMAT: i64 = 1;

const SCHEMA: &str = "
CREATE TABLE made_from(singleton INTEGER PRIMARY KEY CHECK(singleton=1), epoch TEXT NOT NULL, revision INTEGER NOT NULL, command TEXT NOT NULL);
CREATE TABLE works(origin TEXT NOT NULL, work TEXT NOT NULL, stamp BLOB NOT NULL, PRIMARY KEY(origin, work)) WITHOUT ROWID;
CREATE TABLE entries(id INTEGER PRIMARY KEY, origin TEXT NOT NULL, work TEXT NOT NULL, kind TEXT NOT NULL, reference TEXT NOT NULL,
  project TEXT, project_key TEXT, at INTEGER NOT NULL, answered_by TEXT, answer TEXT);
CREATE INDEX entries_of_work ON entries(origin, work);
CREATE VIRTUAL TABLE words USING fts5(heading, body, tokenize='unicode61 remove_diacritics 2');
";

/// The last command of the data the index was made from.
#[derive(Debug, PartialEq, Eq)]
struct MadeFrom {
    epoch: String,
    revision: i64,
    command: String,
}

/// SQLite lends the pages of one connection to another and never takes them back while a long query
/// is open, so the index gives back its own after this many works.
const WORKS_BETWEEN_RELEASES: usize = 20;

fn command_at(domain: &Connection, revision: i64) -> Result<String> {
    Ok(domain.query_row("SELECT command_id FROM command_audit WHERE revision=?1", [revision], |row| row.get(0)).optional()?.unwrap_or_default())
}

fn current(domain: &Connection) -> Result<MadeFrom> {
    let (epoch, revision) = domain.query_row("SELECT data_epoch,revision FROM domain_meta WHERE singleton=1", [], |row| Ok((row.get(0)?, row.get(1)?)))?;
    Ok(MadeFrom { epoch, revision, command: command_at(domain, revision)? })
}

fn open(path: &Path) -> Result<Connection> {
    std::fs::OpenOptions::new().write(true).create(true).truncate(false).mode(0o600).custom_flags(libc::O_NOFOLLOW).open(path).context("opening the index file")?;
    let connection = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NOFOLLOW)?;
    connection.pragma_update_and_check(None, "journal_mode", "DELETE", |_| Ok(()))?;
    connection.pragma_update(None, "synchronous", "OFF")?;
    Ok(connection)
}

fn remove(path: &Path) -> Result<()> {
    for path in [path.to_path_buf(), path.with_extension("sqlite-journal")] {
        match std::fs::remove_file(&path) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error).context("removing the index file"),
            _ => {}
        }
    }
    Ok(())
}

/// The index was made by another version or from other data.
#[derive(Debug)]
struct Outdated;

impl std::fmt::Display for Outdated {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the index was made by another version or from other data")
    }
}

impl std::error::Error for Outdated {}

fn unusable(error: &anyhow::Error) -> bool {
    if error.is::<Outdated>() {
        return true;
    }
    match error.downcast_ref::<rusqlite::Error>() {
        Some(rusqlite::Error::SqliteFailure(failure, _)) => matches!(failure.code, ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase | ErrorCode::Unknown),
        Some(rusqlite::Error::SqlInputError { .. } | rusqlite::Error::InvalidColumnType(..)) => true,
        _ => false,
    }
}

fn usable(index: &Connection, domain: &Connection, now: &MadeFrom) -> Result<bool> {
    if index.pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))? != FORMAT {
        return Ok(false);
    }
    let made = made_from(index)?;
    Ok(made.epoch == now.epoch && made.revision <= now.revision && made.command == command_at(domain, made.revision)?)
}

fn made_from(index: &Connection) -> Result<MadeFrom> {
    Ok(index.query_row("SELECT epoch,revision,command FROM made_from", [], |row| Ok(MadeFrom { epoch: row.get(0)?, revision: row.get(1)?, command: row.get(2)? }))?)
}

fn stamp(work: &Work) -> Vec<u8> {
    let mut digest = Sha256::new();
    for text in [&work.stamp, &work.title, &work.text, work.project.as_deref().unwrap_or_default(), work.answer.as_deref().unwrap_or_default(), &work.at.to_string()] {
        digest.update(text.len().to_le_bytes());
        digest.update(text.as_bytes());
    }
    digest.finalize()[..16].to_vec()
}

fn forget(index: &Connection, origin: &str, work: &str) -> Result<()> {
    index.prepare_cached("DELETE FROM words WHERE rowid IN(SELECT id FROM entries WHERE origin=?1 AND work=?2)")?.execute([origin, work])?;
    index.prepare_cached("DELETE FROM entries WHERE origin=?1 AND work=?2")?.execute([origin, work])?;
    index.prepare_cached("DELETE FROM works WHERE origin=?1 AND work=?2")?.execute([origin, work])?;
    Ok(())
}

fn keep(index: &Connection, domain: &Connection, work: &Work, stamp: &[u8]) -> Result<()> {
    let origin = work.origin.name();
    forget(index, origin, &work.id)?;
    index.prepare_cached("INSERT INTO works(origin,work,stamp) VALUES(?1,?2,?3)")?.execute(params![origin, work.id, stamp])?;
    let project_key = work.project.as_deref().map(project_key);
    for entry in entries(domain, work)? {
        index.prepare_cached("INSERT INTO entries(origin,work,kind,reference,project,project_key,at,answered_by,answer) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)")?
            .execute(params![origin, work.id, kind_name(entry.kind), entry.reference, work.project, project_key, entry.at, entry.answered_by, entry.answer])?;
        index.prepare_cached("INSERT INTO words(rowid,heading,body) VALUES(?1,?2,?3)")?.execute(params![index.last_insert_rowid(), entry.heading, entry.body])?;
    }
    Ok(())
}

/// Indexes what ended, changed or opened again since the index was last brought up to date.
fn update(index: &mut Connection, domain: &Connection, now: &MadeFrom, anew: bool) -> Result<()> {
    if !anew && made_from(index)? == *now {
        return Ok(());
    }
    let tx = index.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if anew {
        tx.execute_batch(SCHEMA)?;
        tx.pragma_update(None, "user_version", FORMAT)?;
    }
    for origin in [Origin::Request, Origin::Task] {
        let mut known: HashMap<String, Vec<u8>> = tx.prepare("SELECT work,stamp FROM works WHERE origin=?1")?.query_map([origin.name()], |row| Ok((row.get(0)?, row.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
        let mut kept = 0;
        finished(domain, origin, None, &mut |work| {
            let stamp = stamp(&work);
            if known.remove(&work.id).is_none_or(|known| known != stamp) {
                keep(&tx, domain, &work, &stamp)?;
                kept += 1;
                if kept % WORKS_BETWEEN_RELEASES == 0 {
                    tx.execute_batch("PRAGMA shrink_memory")?;
                }
            }
            Ok(())
        })?;
        for work in known.keys() {
            forget(&tx, origin.name(), work)?;
        }
    }
    tx.execute("INSERT INTO made_from(singleton,epoch,revision,command) VALUES(1,?1,?2,?3) ON CONFLICT(singleton) DO UPDATE SET epoch=excluded.epoch,revision=excluded.revision,command=excluded.command",
        params![now.epoch, now.revision, now.command])?;
    tx.commit()?;
    Ok(())
}

fn read<T>(path: &Path, domain: &Connection, anew: bool, work: &mut impl FnMut(&Connection) -> Result<T>) -> Result<T> {
    let now = current(domain)?;
    let mut index = open(path)?;
    if !anew && !usable(&index, domain, &now)? {
        return Err(Outdated.into());
    }
    update(&mut index, domain, &now, anew)?;
    let answer = work(&index)?;
    ensure!(index.close().is_ok(), "the index file did not close");
    Ok(answer)
}

/// Runs `work` on the index at `path`, brought up to date with `domain`; one that is missing,
/// damaged, of another version or of other data is made again from nothing.
pub(super) fn reading<T>(path: &Path, domain: &Connection, mut work: impl FnMut(&Connection) -> Result<T>) -> Result<T> {
    if path.exists() {
        match read(path, domain, false, &mut work) {
            Err(error) if unusable(&error) => {}
            answer => return answer,
        }
    }
    remove(path)?;
    read(path, domain, true, &mut work)
}
