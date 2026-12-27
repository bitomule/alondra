//! The estimated cost of what a provider only counts in tokens, kept beside those tokens: what was
//! worked out stays, and only tokens not yet priced are priced, with the price of that moment.
// implements: model-catalog/estimated-cost
use alondra_core::accounts::Provider;
use alondra_core::metrics::report::Tokens;
use alondra_core::model_prices::{Estimate, Price};
use rusqlite::{Connection, ToSql, params_from_iter, types::Value};
use std::collections::BTreeMap;

pub type Pricer<'a> = &'a dyn Fn(Provider, &str) -> Option<Price>;

pub fn current_price(provider: Provider, model: &str) -> Option<Price> {
    alondra_core::model_prices::book()
        .price(&alondra_core::model_catalog::current(), provider, model)
        .map(|(price, _)| price)
}

const ADDED: [&str; 5] = [
    "estimate_micros INTEGER",
    "priced_input INTEGER NOT NULL DEFAULT 0",
    "priced_output INTEGER NOT NULL DEFAULT 0",
    "priced_cache_read INTEGER NOT NULL DEFAULT 0",
    "priced_cache_write INTEGER NOT NULL DEFAULT 0",
];
const WEEK_ADDED: [&str; 4] = [
    "estimated_micros INTEGER NOT NULL DEFAULT 0",
    "estimated_costed INTEGER NOT NULL DEFAULT 0",
    "estimated_merged_micros INTEGER NOT NULL DEFAULT 0",
    "estimated_lined_micros INTEGER NOT NULL DEFAULT 0",
];

pub(super) fn add_estimate_columns(conn: &Connection) -> rusqlite::Result<()> {
    for (table, columns) in [("usage_sessions", &ADDED[..]), ("task_model_usage", &ADDED), ("usage_days", &ADDED), ("metric_weeks", &WEEK_ADDED)] {
        for column in columns {
            let name = column.split(' ').next().unwrap_or(column);
            let present: i64 = conn.query_row("SELECT count(*) FROM pragma_table_info(?1) WHERE name=?2", [table, name], |row| row.get(0))?;
            if present == 0 {
                conn.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN {column}"))?;
            }
        }
    }
    Ok(())
}

const UNPRICED: &str = "(input>priced_input OR output>priced_output OR cache_read>priced_cache_read OR cache_write>priced_cache_write)";

/// The rows of a table whose tokens no cost covers, fully or in part.
struct Table {
    name: &'static str,
    keys: &'static [&'static str],
    uncovered: &'static str,
}

const SESSIONS: Table = Table { name: "usage_sessions", keys: &["session_id", "model"], uncovered: "cost_micros IS NULL AND task_id IS NOT NULL" };
/// A model of a task may hold sessions whose cost was given and others it was not.
const TASKS: Table = Table {
    name: "task_model_usage",
    keys: &["task_id", "model"],
    uncovered: "(cost_micros IS NULL OR estimate_micros IS NOT NULL OR priced_input+priced_output+priced_cache_read+priced_cache_write>0)",
};
const DAYS: Table = Table { name: "usage_days", keys: &["day", "provider", "model", "role"], uncovered: "costed=0 AND role IN('orchestrator','unattributed')" };

struct Row {
    keys: Vec<Value>,
    provider: String,
    model: String,
    estimate: Option<i64>,
    tokens: Tokens,
    unpriced: Tokens,
}

fn rows(conn: &Connection, table: &Table, filter: &str, values: &[&dyn ToSql]) -> rusqlite::Result<Vec<Row>> {
    let keys = table.keys.join(",");
    let mut statement = conn.prepare(&format!(
        "SELECT {keys},provider,model,estimate_micros,input,output,cache_read,cache_write,
          max(input-priced_input,0),max(output-priced_output,0),max(cache_read-priced_cache_read,0),max(cache_write-priced_cache_write,0)
         FROM {} WHERE {} AND {filter}",
        table.name, table.uncovered,
    ))?;
    let width = table.keys.len();
    let rows = statement.query_map(values, |row| {
        let tokens = |from: usize| -> rusqlite::Result<Tokens> {
            Ok(Tokens { input: row.get(from)?, output: row.get(from + 1)?, cache_read: row.get(from + 2)?, cache_write: row.get(from + 3)? })
        };
        Ok(Row {
            keys: (0..width).map(|index| row.get(index)).collect::<rusqlite::Result<_>>()?,
            provider: row.get(width)?,
            model: row.get(width + 1)?,
            estimate: row.get(width + 2)?,
            tokens: tokens(width + 3)?,
            unpriced: tokens(width + 7)?,
        })
    })?;
    rows.collect()
}

fn price_of(row: &Row, price: Pricer<'_>) -> Option<Price> {
    let provider = Provider::parse(&row.provider).ok()?;
    let model = row.model.strip_prefix(&row.provider).and_then(|rest| rest.strip_prefix('/')).unwrap_or(&row.model);
    price(provider, model)
}

fn fix_table(conn: &Connection, table: &Table, filter: &str, values: &[&dyn ToSql], price: Pricer<'_>) -> rusqlite::Result<usize> {
    let mut fixed = 0;
    for row in rows(conn, table, &format!("{UNPRICED} AND {filter}"), values)? {
        let Some(found) = price_of(&row, price) else { continue };
        let condition: Vec<String> = table.keys.iter().enumerate().map(|(index, key)| format!("{key}=?{}", index + 6)).collect();
        let mut bound = vec![
            Value::Integer(row.estimate.unwrap_or(0) + found.cost_micros(row.unpriced)),
            Value::Integer(row.tokens.input),
            Value::Integer(row.tokens.output),
            Value::Integer(row.tokens.cache_read),
            Value::Integer(row.tokens.cache_write),
        ];
        bound.extend(row.keys.iter().cloned());
        fixed += conn.execute(
            &format!(
                "UPDATE {} SET estimate_micros=?1,priced_input=?2,priced_output=?3,priced_cache_read=?4,priced_cache_write=?5 WHERE {}",
                table.name, condition.join(" AND "),
            ),
            params_from_iter(bound),
        )?;
    }
    Ok(fixed)
}

/// Prices what ended tasks, one of them or all, and the sessions without a task have spent since
/// they were last priced, and says how many rows gained a cost.
pub(super) fn fix(conn: &Connection, task: Option<&str>, price: Pricer<'_>) -> rusqlite::Result<usize> {
    const ENDED: &str = "NOT EXISTS(SELECT 1 FROM tasks t WHERE t.id=task_id AND t.state NOT IN('done','cancelled'))";
    match task {
        Some(task) => {
            let filter = format!("task_id=?1 AND {ENDED}");
            Ok(fix_table(conn, &SESSIONS, &filter, &[&task], price)? + fix_table(conn, &TASKS, &filter, &[&task], price)?)
        }
        None => Ok(fix_table(conn, &SESSIONS, ENDED, &[], price)?
            + fix_table(conn, &TASKS, ENDED, &[], price)?
            + fix_table(conn, &DAYS, "1", &[], price)?),
    }
}

/// The estimate of each session of a task and of the task as a whole: what is fixed plus what the
/// price of now gives the rest.
pub(super) fn of_task(conn: &Connection, task: &str, price: Pricer<'_>) -> rusqlite::Result<(BTreeMap<String, Estimate>, Estimate)> {
    let estimated = |row: &Row| {
        let unpriced = row.unpriced.total();
        match price_of(row, price) {
            Some(found) if unpriced > 0 => (Some(row.estimate.unwrap_or(0) + found.cost_micros(row.unpriced)), 0),
            _ => (row.estimate, unpriced),
        }
    };
    let mut sessions: BTreeMap<String, Estimate> = BTreeMap::new();
    let mut sampled = Estimate::default();
    for row in rows(conn, &SESSIONS, "task_id=?1", &[&task])? {
        let (micros, unpriced) = estimated(&row);
        if let Some(Value::Text(session)) = row.keys.first() {
            sessions.entry(session.clone()).or_default().add(micros, unpriced);
        }
        sampled.add(micros, unpriced);
    }
    let mut folded = Estimate::default();
    for row in rows(conn, &TASKS, "task_id=?1", &[&task])? {
        let (micros, unpriced) = estimated(&row);
        folded.add(micros, unpriced);
    }
    let has_samples: bool = conn.query_row("SELECT EXISTS(SELECT 1 FROM usage_sessions WHERE task_id=?1)", [task], |row| row.get(0))?;
    Ok((sessions, if has_samples { sampled } else { folded }.largest(sampled)))
}

impl super::DomainStore {
    /// Prices what ended since the last pass, and what a first price now allows.
    pub fn fix_estimates(&mut self, price: Pricer<'_>) -> anyhow::Result<usize> {
        let tx = self.conn.transaction()?;
        let fixed = fix(&tx, None, price)?;
        tx.commit()?;
        if fixed > 0 {
            self.note_side_write();
        }
        Ok(fixed)
    }

    /// The models the stored tasks of the last 90 days used.
    pub fn used_models(&self) -> anyhow::Result<std::collections::BTreeSet<(Provider, String)>> {
        let mut statement = self.conn.prepare_cached(
            "SELECT provider,model FROM task_model_usage UNION SELECT provider,model FROM usage_sessions WHERE task_id IS NOT NULL")?;
        let rows = statement.query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows.into_iter().filter_map(|(provider, model)| {
            let bare = model.strip_prefix(&provider).and_then(|rest| rest.strip_prefix('/')).unwrap_or(&model);
            Some((Provider::parse(&provider).ok()?, alondra_core::model_prices::model_id(bare, false).to_owned()))
        }).collect())
    }

    pub fn task_estimates_at(&self, task: &str, price: Pricer<'_>) -> anyhow::Result<(BTreeMap<String, Estimate>, Estimate)> {
        Ok(of_task(&self.conn, task, price)?)
    }
}

#[cfg(test)]
#[path = "estimates_tests.rs"]
mod tests;
