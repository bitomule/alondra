// implements: merge-queue/lapsed-merge
//! What Alondra's own cards are, which hand-backs say a merge failed and why an accepted merge
//! stopped standing, as stored columns. A
//! database written before they existed gets them once, read from the ids and bodies Alondra wrote
//! then; nothing reads those again afterwards.
use alondra_domain_model::{MergeFailure, SystemCard};
use rusqlite::{Transaction, params};

/// Adds the columns a database lacks and fills them from what it already holds.
pub(super) fn upgrade(tx: &Transaction<'_>) -> anyhow::Result<()> {
    if add_column(tx, "interactions", "system_card")? {
        mark_system_cards(tx)?;
    }
    if add_column(tx, "delivery_feedback", "merge_failure")? {
        mark_merge_failures(tx)?;
    }
    add_column(tx, "delivery_feedback", "target")?;
    close_merge_states(tx)?;
    add_written_since_column(tx)?;
    let present = tx.query_row(
        "SELECT count(*) FROM pragma_table_info('delivery_feedback') WHERE name='reply_window_start'",
        [], |row| row.get::<_, i64>(0),
    )? == 1;
    if !present {
        tx.execute_batch("ALTER TABLE delivery_feedback ADD COLUMN reply_window_start INTEGER CHECK(reply_window_start IS NULL OR reply_window_start BETWEEN 0 AND 9007199254740991)")?;
    }
    Ok(())
}

/// A merge authorization stored as valid or not becomes one of its closed states. One an older
/// version took away reads as ended: nothing brings it back by itself.
fn close_merge_states(tx: &Transaction<'_>) -> rusqlite::Result<()> {
    let old = tx.query_row("SELECT count(*) FROM pragma_table_info('merge_authorizations') WHERE name='valid'", [], |row| row.get::<_, i64>(0))? == 1;
    if !old {
        return Ok(());
    }
    add_column(tx, "merge_authorizations", "lapse")?;
    tx.execute_batch(
        r#"ALTER TABLE merge_authorizations ADD COLUMN state TEXT NOT NULL DEFAULT '{"state":"ended"}' CHECK(json_valid(state));
           UPDATE merge_authorizations SET state=CASE
               WHEN valid=1 AND attempt='confirmed' THEN json_object('state','merged')
               WHEN valid=1 THEN json_object('state','stands')
               WHEN lapse IS NULL THEN json_object('state','ended')
               ELSE json_object('state','ended','lapse',json(lapse)) END;
           ALTER TABLE merge_authorizations DROP COLUMN valid;
           ALTER TABLE merge_authorizations DROP COLUMN lapse;"#,
    )
}

/// A merge accepted before this was kept had no message of the user's counted against it.
fn add_written_since_column(tx: &Transaction<'_>) -> rusqlite::Result<()> {
    let present = tx.query_row("SELECT count(*) FROM pragma_table_info('merge_authorizations') WHERE name='user_wrote_since'", [], |row| row.get::<_, i64>(0))? == 1;
    if !present {
        tx.execute_batch("ALTER TABLE merge_authorizations ADD COLUMN user_wrote_since INTEGER NOT NULL DEFAULT 0 CHECK(user_wrote_since IN(0,1))")?;
    }
    Ok(())
}

/// True when the column was missing and is added now.
fn add_column(tx: &Transaction<'_>, table: &str, column: &str) -> rusqlite::Result<bool> {
    let present = tx.query_row(&format!("SELECT count(*) FROM pragma_table_info('{table}') WHERE name=?1"), [column], |row| row.get::<_, i64>(0))? == 1;
    if !present {
        tx.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN {column} TEXT CHECK({column} IS NULL OR json_valid({column}))"))?;
    }
    Ok(!present)
}

fn mark_system_cards(tx: &Transaction<'_>) -> anyhow::Result<()> {
    let mut query = tx.prepare(
        "SELECT id,json_extract(card,'$.cause') FROM interactions WHERE author_kind='system' OR (author_kind='agent' AND id LIKE 'unheard-%')",
    )?;
    let cards: Vec<(String, Option<String>)> = query.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
    for (id, cause) in cards {
        if let Some(card) = SystemCard::of_stored(&id, cause.as_deref()) {
            tx.execute("UPDATE interactions SET system_card=?1 WHERE id=?2", params![serde_json::to_string(&card)?, id])?;
        }
    }
    Ok(())
}

fn mark_merge_failures(tx: &Transaction<'_>) -> anyhow::Result<()> {
    let mut query = tx.prepare(
        "SELECT interaction_id,ordinal,body FROM delivery_feedback WHERE user_id='alondra' AND instruction='conflicts'",
    )?;
    let rows: Vec<(String, i64, String)> = query.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?.collect::<rusqlite::Result<_>>()?;
    for (interaction, ordinal, body) in rows {
        if let Some(failure) = MergeFailure::of_stored_body(&body) {
            tx.execute(
                "UPDATE delivery_feedback SET merge_failure=?1 WHERE interaction_id=?2 AND ordinal=?3",
                params![serde_json::to_string(&failure)?, interaction, ordinal],
            )?;
        }
    }
    Ok(())
}
