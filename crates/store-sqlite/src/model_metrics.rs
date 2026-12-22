//! The model decisions `model_metrics.sql` keeps: the model, effort and approach each ended task
//! is folded with.
pub use alondra_engine_ports::journal::metrics::{Decision, DecisionKind};
use super::DomainStore;
use alondra_domain_model::ModelChooser;
use alondra_core::options::Approach;
use alondra_core::task_tags::TaskTags;
use anyhow::Result;
use rusqlite::{Transaction, params};







const ROUTING_COLUMNS: [(&str, &str, &str); 6] = [
    ("model_decisions", "provider", "TEXT"),
    ("model_decisions", "task_kind", "TEXT"),
    ("model_decisions", "areas", "TEXT CHECK(areas IS NULL OR json_valid(areas))"),
    ("model_decisions", "risks", "TEXT CHECK(risks IS NULL OR json_valid(risks))"),
    ("task_metrics", "provider", "TEXT"),
    ("task_metrics", "kind", "TEXT"),
];

const VALIDATION_COLUMNS: [(&str, &str, &str); 9] = [
    ("task_metrics", "validation_rounds", "INTEGER"),
    ("task_metrics", "sent_back", "INTEGER"),
    ("task_metrics", "sent_back_failing_suite", "INTEGER"),
    ("task_metrics", "scenarios_failed_twice", "INTEGER"),
    ("metric_weeks", "validation_known", "INTEGER NOT NULL DEFAULT 0"),
    ("metric_weeks", "validated", "INTEGER NOT NULL DEFAULT 0"),
    ("metric_weeks", "sent_back", "INTEGER NOT NULL DEFAULT 0"),
    ("metric_weeks", "sent_back_failing_suite", "INTEGER NOT NULL DEFAULT 0"),
    ("metric_weeks", "scenarios_failed_twice", "INTEGER NOT NULL DEFAULT 0"),
];

const TURN_COLUMNS: [(&str, &str, &str); 8] = [
    ("task_metrics", "validator_steps", "INTEGER"),
    ("task_metrics", "session_steps", "TEXT CHECK(session_steps IS NULL OR json_valid(session_steps))"),
    ("metric_weeks", "merged_measured", "INTEGER NOT NULL DEFAULT 0"),
    ("metric_weeks", "merged_tokens", "INTEGER NOT NULL DEFAULT 0"),
    ("metric_weeks", "validator_steps", "INTEGER NOT NULL DEFAULT 0"),
    ("metric_weeks", "stepped_rounds", "INTEGER NOT NULL DEFAULT 0"),
    ("metric_weeks", "stepped_sessions", "INTEGER NOT NULL DEFAULT 0"),
    ("metric_weeks", "long_sessions", "INTEGER NOT NULL DEFAULT 0"),
];

/// Gives a store made before decisions kept their provider and tags those columns, empty for the
/// rows it already has.
pub(super) fn add_routing_columns(tx: &Transaction<'_>) -> rusqlite::Result<()> {
    add_columns(tx, &ROUTING_COLUMNS)
}

/// Gives a store made before ended tasks counted their rounds of validation those columns: its
/// folded tasks and its weeks read as not knowing them.
pub(super) fn add_validation_columns(tx: &Transaction<'_>) -> rusqlite::Result<()> {
    add_columns(tx, &VALIDATION_COLUMNS)
}

/// Gives a store made before ended tasks kept their sessions' turns and their tokens when merged
/// those columns: its folded tasks know no turns, and its weeks none of the new sums.
pub(super) fn add_turn_columns(tx: &Transaction<'_>) -> rusqlite::Result<()> {
    add_columns(tx, &TURN_COLUMNS)
}

fn add_columns(tx: &Transaction<'_>, columns: &[(&str, &str, &str)]) -> rusqlite::Result<()> {
    for &(table, column, kind) in columns {
        let present: bool = tx.query_row("SELECT count(*) FROM pragma_table_info(?1) WHERE name=?2", [table, column], |r| r.get::<_, i64>(0))? == 1;
        if !present {
            tx.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN {column} {kind}"))?;
        }
    }
    Ok(())
}

fn approach_text(approach: Approach) -> &'static str {
    match approach {
        Approach::Solo => "solo",
        Approach::Subagents => "subagents",
        Approach::Workflow => "workflow",
    }
}

/// (task, kind, model, effort, approach, reason).
pub type DecisionRow = (String, String, Option<String>, Option<String>, Option<String>, Option<String>);
/// (provider, task kind, areas, risks).
pub type RoutingRow = (Option<String>, Option<String>, Option<String>, Option<String>);

impl DomainStore {
    pub fn record_model_decision(&mut self, d: &Decision) -> Result<()> {
        let chosen_by = match d.chosen_by {
            ModelChooser::Orchestrator => "orchestrator",
            ModelChooser::User => "user",
        };
        self.conn.execute(
            "INSERT INTO model_decisions(task_id,request_id,agent_id,at,kind,model,effort,approach,chosen_by,reason,title,provider,task_kind,areas,risks)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15)",
            params![d.task_id, d.request_id, d.agent_id, d.at, d.kind.as_str(), d.model, d.effort, d.approach.map(approach_text), chosen_by, d.reason, d.title,
                d.provider.map(|provider| provider.as_str()), d.tags.as_ref().map(|tags| tags.kind.as_str()),
                d.tags.as_ref().and_then(TaskTags::areas_json), d.tags.as_ref().and_then(TaskTags::risks_json)],
        )?;
        self.note_side_write();
        Ok(())
    }

    pub fn model_decision_rows(&self) -> Result<Vec<DecisionRow>> {
        let mut statement = self.conn.prepare("SELECT task_id,kind,model,effort,approach,reason FROM model_decisions ORDER BY id")?;
        let rows = statement.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)))?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    pub fn model_decision_routing(&self) -> Result<Vec<RoutingRow>> {
        let mut statement = self.conn.prepare("SELECT provider,task_kind,areas,risks FROM model_decisions ORDER BY id")?;
        let rows = statement.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    pub fn model_decision_meta(&self) -> Result<Vec<(String, String, String)>> {
        let mut statement = self.conn.prepare("SELECT agent_id,chosen_by,title FROM model_decisions ORDER BY id")?;
        let rows = statement.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }
}

#[cfg(test)]
mod tests;
