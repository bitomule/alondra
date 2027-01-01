// implements: task-flow
use alondra_domain::TaskLifecycle;
use alondra_domain_model::*;
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OptionalExtension, params, types::Value as SqlValue};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Map, Value, json};
use std::cell::Cell;
use std::collections::BTreeMap;
use std::path::Path;

thread_local! {
    static WRITES: Cell<u64> = const { Cell::new(0) };
    static SCANS: Cell<u64> = const { Cell::new(0) };
}
/// Writing statements and full-table scans issued on this thread so far. Tests
/// pin a command's cost with these instead of the wall clock.
pub fn statement_counts() -> (u64, u64) {
    (WRITES.with(Cell::get), SCANS.with(Cell::get))
}
pub(super) fn exec(c: &Connection, sql: &str, params: impl rusqlite::Params) -> Result<usize> {
    WRITES.with(|writes| writes.set(writes.get() + 1));
    Ok(c.prepare_cached(sql)?.execute(params)?)
}

fn value(v: &impl Serialize) -> Result<Value> {
    Ok(serde_json::to_value(v)?)
}
fn decode<T: DeserializeOwned>(v: Value) -> Result<T> {
    Ok(serde_json::from_value(v)?)
}
fn object(v: &impl Serialize) -> Result<Map<String, Value>> {
    Ok(value(v)?.as_object().context("expected object")?.clone())
}
fn strip(row: &mut Map<String, Value>, names: &[&str]) {
    for n in names {
        row.remove(*n);
    }
}
fn sql(v: &Value) -> Result<SqlValue> {
    Ok(match v {
        Value::Null => SqlValue::Null,
        Value::Bool(b) => SqlValue::Integer(i64::from(*b)),
        Value::Number(n) => SqlValue::Integer(n.as_i64().context("integer outside SQLite range")?),
        Value::String(s) => SqlValue::Text(s.clone()),
        _ => SqlValue::Text(serde_json::to_string(v)?),
    })
}
/// All table and column identifiers originate exclusively in this module.
fn upsert(c: &Connection, table: &str, keys: &[&str], row: Map<String, Value>) -> Result<()> {
    let columns: Vec<_> = row.keys().collect();
    let names = columns
        .iter()
        .map(|x| x.as_str())
        .collect::<Vec<_>>()
        .join(",");
    let marks = (1..=columns.len())
        .map(|i| format!("?{i}"))
        .collect::<Vec<_>>()
        .join(",");
    let changes = columns
        .iter()
        .filter(|s| !keys.contains(&s.as_str()))
        .map(|s| format!("{s}=excluded.{s}"))
        .collect::<Vec<_>>()
        .join(",");
    let action = if changes.is_empty() {
        "DO NOTHING".into()
    } else {
        format!("DO UPDATE SET {changes}")
    };
    let query = format!(
        "INSERT INTO {table}({names}) VALUES({marks}) ON CONFLICT({}) {action}",
        keys.join(",")
    );
    let values: Vec<_> = columns
        .iter()
        .map(|k| sql(&row[*k]))
        .collect::<Result<_>>()?;
    exec(c, &query, rusqlite::params_from_iter(values))?;
    Ok(())
}
fn put(c: &Connection, table: &str, keys: &[&str], v: Value) -> Result<()> {
    upsert(
        c,
        table,
        keys,
        v.as_object().context("expected row")?.clone(),
    )
}
fn rows(c: &Connection, table: &str, bools: &[&str], jsons: &[&str]) -> Result<Vec<Value>> {
    rows_where(c, table, bools, jsons, None, None)
}
const OF_TASK: &str = "interaction_id IN (SELECT id FROM interactions WHERE scope_kind='task' AND task_id=?1)";
const OF_REQUEST: &str = "interaction_id IN (SELECT id FROM interactions WHERE scope_kind='orchestrator' AND request_id=?1)";
fn rows_where(c: &Connection, table: &str, bools: &[&str], jsons: &[&str], condition: Option<&str>, parameter: Option<&str>) -> Result<Vec<Value>> {
    if condition.is_none() {
        SCANS.with(|scans| scans.set(scans.get() + 1));
    }
    let filter = condition.map(|condition| format!(" WHERE {condition}")).unwrap_or_default();
    let mut q = c.prepare(&format!("SELECT * FROM {table}{filter} ORDER BY rowid"))?;
    let names = q
        .column_names()
        .into_iter()
        .map(str::to_owned)
        .collect::<Vec<_>>();
    let mut query = match parameter {
        Some(parameter) => q.query([parameter])?,
        None => q.query([])?,
    };
    let mut result = vec![];
    while let Some(row) = query.next()? {
        let mut obj = Map::new();
        for (i, n) in names.iter().enumerate() {
            let v: SqlValue = row.get(i)?;
            let v = match v {
                SqlValue::Null => Value::Null,
                SqlValue::Integer(i) if bools.contains(&n.as_str()) => json!(i != 0),
                SqlValue::Integer(i) => json!(i),
                SqlValue::Text(s) if jsons.contains(&n.as_str()) => serde_json::from_str(&s)?,
                SqlValue::Text(s) => json!(s),
                _ => anyhow::bail!("unsupported domain column {table}.{n}"),
            };
            obj.insert(n.clone(), v);
        }
        result.push(Value::Object(obj));
    }
    Ok(result)
}
fn take(row: &mut Value, name: &str) -> Value {
    row.as_object_mut()
        .unwrap()
        .remove(name)
        .unwrap_or(Value::Null)
}
fn s(v: &Value) -> Result<&str> {
    v.as_str().context("missing relation ID")
}

fn schedule_row(schedule: &Schedule) -> Result<Map<String, Value>> {
    let mut row = object(schedule)?;
    strip(&mut row, &["paid_account_grant"]);
    Ok(row)
}

/// Save schedule definitions before their runs so the run FK and claim-revision
/// guard see the current definition. Callers own the transaction containing any
/// Request/Task rows linked by a newly sent run.
pub(super) fn save_schedule_state(c: &Connection, schedule: &ScheduleState) -> Result<()> {
    schedule.validate()?;
    for definition in schedule.schedules.values() {
        upsert(c, "schedules", &["id"], schedule_row(definition)?)?;
    }
    for run in schedule.runs.values() {
        upsert(c, "schedule_runs", &["id"], object(run)?)?;
        if let (Some(request_id), Some(snapshot)) = (&run.request_id, &run.definition_snapshot) {
            remember_schedule_request_tools(c, request_id, &snapshot.disallowed_tools)?;
        }
    }
    Ok(())
}

pub(super) fn load_schedule_state(c: &Connection) -> Result<ScheduleState> {
    let mut state = ScheduleState::default();
    for row in rows(
        c,
        "schedules",
        &["enabled"],
        &["options", "disallowed_tools"],
    )? {
        let definition: Schedule = decode(row)?;
        ensure!(
            state
                .schedules
                .insert(definition.id.clone(), definition)
                .is_none(),
            "duplicate schedule identity"
        );
    }
    for row in rows(c, "schedule_runs", &[], &["definition_snapshot", "launch"])? {
        let run: ScheduleRun = decode(row)?;
        ensure!(
            state.runs.insert(run.id.clone(), run).is_none(),
            "duplicate schedule run identity"
        );
    }
    state.validate()?;
    Ok(state)
}

/// Immutable launch-time policy belongs to the Request, even if the Schedule
/// definition is subsequently edited or tombstoned. An exact replay is safe.
pub(super) fn remember_schedule_request_tools(
    c: &Connection,
    request_id: &RequestId,
    patterns: &[String],
) -> Result<()> {
    let encoded = serde_json::to_string(patterns)?;
    let stored: Option<String> = c
        .query_row(
            "SELECT patterns FROM schedule_request_tools WHERE request_id=?1",
            [&request_id.0],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(stored) = stored {
        ensure!(
            serde_json::from_str::<Vec<String>>(&stored)? == patterns,
            "schedule Request tool policy is immutable"
        );
    } else {
        exec(
            c,
            "INSERT INTO schedule_request_tools(request_id,patterns) VALUES(?1,?2)",
            params![request_id.0, encoded],
        )?;
    }
    Ok(())
}

pub(super) fn load_schedule_request_tools(
    c: &Connection,
    request_id: &RequestId,
) -> Result<Option<Vec<String>>> {
    c.query_row(
        "SELECT patterns FROM schedule_request_tools WHERE request_id=?1",
        [&request_id.0],
        |r| r.get::<_, String>(0),
    )
    .optional()?
    .map(|patterns| serde_json::from_str(&patterns).map_err(Into::into))
    .transpose()
}

pub(super) fn remember_request_launch(c: &Connection, request_id: &RequestId, launch: &super::RequestLaunch) -> Result<()> {
    exec(
        c,
        "INSERT INTO request_launch(request_id,project,options,issue,issue_text,attachments) VALUES(?1,?2,?3,?4,?5,?6)",
        params![
            request_id.0,
            launch.project,
            serde_json::to_string(&launch.options)?,
            launch.issue,
            launch.issue_text,
            serde_json::to_string(&launch.attachments)?
        ],
    )?;
    Ok(())
}

pub(super) fn load_request_launch(c: &Connection, request_id: &RequestId) -> Result<Option<super::RequestLaunch>> {
    c.query_row(
        "SELECT project,options,issue,issue_text,attachments FROM request_launch WHERE request_id=?1",
        [&request_id.0],
        |r| Ok((r.get::<_, Option<String>>(0)?, r.get::<_, String>(1)?, r.get::<_, Option<String>>(2)?, r.get::<_, Option<String>>(3)?, r.get::<_, String>(4)?)),
    )
    .optional()?
    .map(|(project, options, issue, issue_text, attachments)| {
        Ok(super::RequestLaunch {
            project,
            options: serde_json::from_str(&options)?,
            issue,
            issue_text,
            attachments: serde_json::from_str(&attachments)?,
        })
    })
    .transpose()
}

pub(super) fn remember_schedule_failed_launch(
    c: &Connection,
    request_id: &RequestId,
) -> Result<()> {
    c.execute(
        "INSERT OR IGNORE INTO schedule_failed_launches(request_id) VALUES(?1)",
        [&request_id.0],
    )?;
    Ok(())
}

pub(super) fn was_schedule_launch_failed(c: &Connection, request_id: &RequestId) -> Result<bool> {
    Ok(c.query_row(
        "SELECT 1 FROM schedule_failed_launches WHERE request_id=?1",
        [&request_id.0],
        |_| Ok(()),
    )
    .optional()?
    .is_some())
}

#[cfg(test)]
#[path = "repository/schedule_tests.rs"]
mod schedule_tests;
#[path = "repository/pr_identity.rs"]
mod pr_identity;
pub(crate) use pr_identity::upgrade as upgrade_pr_identity;

fn save_attachments(
    c: &Connection,
    interaction: &InteractionId,
    kind: &str,
    feedback_ordinal: Option<i64>,
    attachments: &[AttachmentRef],
) -> Result<()> {
    for (ordinal, a) in attachments.iter().enumerate() {
        exec(c, "INSERT INTO interaction_attachments(interaction_id,kind,feedback_ordinal,ordinal,id,name,content_digest,content_reference,bytes) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)",
            params![interaction.0, kind, feedback_ordinal, ordinal as i64, a.id, a.name, a.content_digest, a.content_reference, a.bytes as i64])?;
    }
    Ok(())
}
/// A map of the domain, as the persistence of a command reads it.
trait Mapping<K, V> {
    fn pairs(&self) -> Box<dyn Iterator<Item = (&K, &V)> + '_>;
    fn find(&self, key: &K) -> Option<&V>;
    /// The entries that may differ from `before`'s: all of them unless the map knows better.
    fn candidates<'a>(&'a self, _before: &'a Self) -> Box<dyn Iterator<Item = (&'a K, &'a V)> + 'a>
    where
        K: 'a,
        V: 'a,
    {
        self.pairs()
    }
    /// The keys `before` held that may be gone: all of them unless the map knows better.
    fn maybe_removed<'a>(&'a self, before: &'a Self) -> Box<dyn Iterator<Item = &'a K> + 'a>
    where
        K: 'a,
        V: 'a,
    {
        Box::new(before.pairs().map(|(key, _)| key))
    }
}
impl<K: Ord, V> Mapping<K, V> for BTreeMap<K, V> {
    fn pairs(&self) -> Box<dyn Iterator<Item = (&K, &V)> + '_> {
        Box::new(self.iter())
    }
    fn find(&self, key: &K) -> Option<&V> {
        self.get(key)
    }
}
impl<K: Ord, V: PartialEq> Mapping<K, V> for alondra_domain_model::PersistentMap<K, V> {
    fn pairs(&self) -> Box<dyn Iterator<Item = (&K, &V)> + '_> {
        Box::new(self.iter())
    }
    fn find(&self, key: &K) -> Option<&V> {
        self.get(key)
    }
    fn candidates<'a>(&'a self, before: &'a Self) -> Box<dyn Iterator<Item = (&'a K, &'a V)> + 'a>
    where
        K: 'a,
        V: 'a,
    {
        Box::new(self.changes_from(before).changed.into_iter().map(|key| (key, &self[key])))
    }
    fn maybe_removed<'a>(&'a self, before: &'a Self) -> Box<dyn Iterator<Item = &'a K> + 'a>
    where
        K: 'a,
        V: 'a,
    {
        Box::new(self.changes_from(before).removed.into_iter())
    }
}
/// Entries of `after` that are new or differ from `before`, with their prior value.
fn changed<'a, K: 'a, V: PartialEq + 'a, M: Mapping<K, V>>(
    before: &'a M,
    after: &'a M,
) -> impl Iterator<Item = (&'a V, Option<&'a V>)> {
    after.candidates(before).filter_map(move |(key, value)| {
        let prior = before.find(key);
        (!prior.is_some_and(|prior| alondra_domain_model::same_entry(prior, value))).then_some((value, prior))
    })
}
fn task_row(t: &Task) -> Result<Map<String, Value>> {
    let mut row = object(t)?;
    row.remove("pending_user_inputs");
    strip(&mut row, &["ended_task_waits", "command_runs", "github_wait", "dependencies", "stack", "documents", "model", "wrap_up", "delivered_dependencies", "blocks", "verdict", "review_rounds", "later_prs", "opened_prs", "priority", "paused_in_queue", "slot", "host_failures", "ending", "stalls", "stall_closing", "open_pr", "released", "stages", "specs", "validation", "worktrees", "account", "provider", "selection", "pending_selection", "move_refused", "fresh_session", "action_runs", "cancelled_new_session", "native_retries", "node_tools", "allowed", "project", "continues", "created_revision"]);
    // The column's check predates the two states that split `in_review`; the state is derived
    // from the facts when the store is read, so either of them is kept as the old value.
    if matches!(t.state, TaskState::AwaitingBlocker | TaskState::ForYourReview) {
        row.insert("state".into(), json!("in_review"));
    }
    // The column's check predates the wait for GitHub, which its own table tells apart on reading.
    if t.running_reason == Some(RunningReason::Github) {
        row.insert("running_reason".into(), json!(RunningReason::ProviderApi));
    }
    Ok(row)
}
fn save_relations(c: &Connection, t: &Task) -> Result<()> {
    exec(
        c,
        "INSERT INTO task_relations(task_id,delivered_dependencies,blocks,verdict,review_rounds,later_prs,opened_prs) VALUES(?1,?2,?3,?4,?5,?6,?7) \
         ON CONFLICT(task_id) DO UPDATE SET delivered_dependencies=excluded.delivered_dependencies,blocks=excluded.blocks,\
         verdict=excluded.verdict,review_rounds=excluded.review_rounds,later_prs=excluded.later_prs,opened_prs=excluded.opened_prs",
        params![
            t.id.0,
            serde_json::to_string(&t.delivered_dependencies)?,
            serde_json::to_string(&t.blocks)?,
            t.verdict.as_ref().map(serde_json::to_string).transpose()?,
            t.review_rounds as i64,
            serde_json::to_string(&t.later_prs)?,
            serde_json::to_string(&t.opened_prs)?
        ],
    )?;
    Ok(())
}
fn save_review_findings(c: &Connection, reviewer: &Task, verdict: &Verdict, revision: Revision) -> Result<()> {
    let kind = match verdict {
        Verdict::Approved { .. } => "approved",
        Verdict::ChangesRequested { .. } => "changes_requested",
    };
    for reviewed in &reviewer.blocks {
        exec(
            c,
            "INSERT OR IGNORE INTO review_findings(task_id,reviewer_task_id,at_revision,kind,serious_findings) VALUES(?1,?2,?3,?4,?5)",
            params![reviewed.0, reviewer.id.0, revision as i64, kind, verdict.serious_findings()],
        )?;
    }
    Ok(())
}
fn save_wrap_up(c: &Connection, t: &Task) -> Result<()> {
    let w = &t.wrap_up;
    let node_end = match w.node {
        Some(end) => Some(serde_json::to_value(end)?.as_str().context("node end is a string")?.to_owned()),
        None => None,
    };
    exec(
        c,
        "INSERT INTO task_wrap_ups(task_id,asked_at,cleaned_at,close_cancelled,node_end) VALUES(?1,?2,?3,?4,?5) \
         ON CONFLICT(task_id) DO UPDATE SET asked_at=excluded.asked_at,cleaned_at=excluded.cleaned_at,\
         close_cancelled=excluded.close_cancelled,node_end=excluded.node_end",
        params![t.id.0, w.asked_at.map(|r| r as i64), w.cleaned_at.map(|r| r as i64), w.close_cancelled as i64, node_end],
    )?;
    exec(c, "DELETE FROM task_merged_ends WHERE task_id=?1", [&t.id.0])?;
    if !w.work_merged.is_empty() {
        exec(c, "INSERT INTO task_merged_ends(task_id,pull_requests) VALUES(?1,?2)", params![t.id.0, serde_json::to_string(&w.work_merged)?])?;
    }
    exec(c, "DELETE FROM task_undone_points WHERE task_id=?1", [&t.id.0])?;
    if !w.left_undone.is_empty() {
        exec(c, "INSERT INTO task_undone_points(task_id,points) VALUES(?1,?2)", params![t.id.0, serde_json::to_string(&w.left_undone)?])?;
    }
    exec(c, "DELETE FROM task_cleanup_turns WHERE task_id=?1", [&t.id.0])?;
    if let Some(turn) = w.cleanup_turn {
        let turn = serde_json::to_value(turn)?.as_str().context("cleanup turn is a string")?.to_owned();
        exec(c, "INSERT INTO task_cleanup_turns(task_id,turn) VALUES(?1,?2)", params![t.id.0, turn])?;
    }
    exec(c, "DELETE FROM task_post_merge_turns WHERE task_id=?1", [&t.id.0])?;
    match &w.post_merge_work {
        Some(work) => {
            exec(
                c,
                "INSERT INTO task_post_merge_work(task_id,reason,declared_at) VALUES(?1,?2,?3) \
                 ON CONFLICT(task_id) DO UPDATE SET reason=excluded.reason,declared_at=excluded.declared_at",
                params![t.id.0, work.reason, work.declared_at as i64],
            )?;
            if work.turn_since {
                exec(c, "INSERT INTO task_post_merge_turns(task_id) VALUES(?1)", [&t.id.0])?;
            }
        }
        None => {
            exec(c, "DELETE FROM task_post_merge_work WHERE task_id=?1", [&t.id.0])?;
        }
    }
    Ok(())
}
fn save_grants(c: &Connection, t: &Task) -> Result<()> {
    exec(c, "DELETE FROM task_permission_grants WHERE task_id=?1", [&t.id.0])?;
    for (card, grant) in &t.allowed {
        exec(
            c,
            "INSERT INTO task_permission_grants(task_id,card,allows,uses) VALUES(?1,?2,?3,?4)",
            params![t.id.0, card.0, serde_json::to_string(&grant.allows)?, grant.uses as i64],
        )?;
    }
    Ok(())
}
/// A recorded folder that is there but holds no git checkout, as a projects root recorded before
/// worktrees were checked: read as no worktree of the task, and its row and its files stay. The folder
/// Alondra named after an open task is its worktree even when its `.git` is lost: its next launch
/// makes it whole.
fn never_a_worktree(path: &Path, task: &Task) -> bool {
    let own = !task.state.terminal() && path.file_name().is_some_and(|name| name == alondra_engine_ports::worktrees::slug(&task.id.0).as_str());
    !own && path.is_dir() && std::fs::symlink_metadata(path.join(".git")).is_err()
}
fn save_worktrees(c: &Connection, t: &Task) -> Result<()> {
    for (path, w) in &t.worktrees {
        let text = |value: Value| value.as_str().map(str::to_owned).context("a worktree field is a string");
        exec(
            c,
            "INSERT INTO task_worktree_records(task_id,path,origin,branch,discard,end) VALUES(?1,?2,?3,?4,?5,?6) \
             ON CONFLICT(task_id,path) DO UPDATE SET origin=excluded.origin,branch=excluded.branch,discard=excluded.discard,end=excluded.end",
            params![
                t.id.0,
                path,
                text(serde_json::to_value(w.origin)?)?,
                w.branch,
                w.discard as i64,
                w.end.map(|end| serde_json::to_value(end).map_err(anyhow::Error::from).and_then(text)).transpose()?
            ],
        )?;
    }
    Ok(())
}
/// Dependencies and document links; stacks follow the interactions they reference.
fn save_task_links(c: &Connection, t: &Task, before: Option<&Task>) -> Result<()> {
    if before.is_none_or(|b| b.dependencies != t.dependencies) {
        exec(c, "DELETE FROM task_dependencies WHERE task_id=?1", [&t.id.0])?;
        for dep in &t.dependencies {
            put(
                c,
                "task_dependencies",
                &["task_id", "depends_on_id"],
                json!({"task_id":t.id,"depends_on_id":dep}),
            )?;
        }
    }
    for (doc, role) in &t.documents {
        if before.is_none_or(|b| b.documents.get(doc) != Some(role)) {
            put(
                c,
                "task_documents",
                &["task_id", "document_id"],
                json!({"task_id":t.id,"document_id":doc,"role":role}),
            )?;
        }
    }
    Ok(())
}
fn save_task_stack(c: &Connection, t: &Task, before: Option<&Task>) -> Result<()> {
    if before.is_some_and(|b| b.stack == t.stack) {
        return Ok(());
    }
    exec(c, "DELETE FROM task_stacks WHERE task_id=?1", [&t.id.0])?;
    if let Some(stack) = &t.stack {
        let mut row = object(stack)?;
        row.insert("task_id".into(), json!(t.id));
        upsert(c, "task_stacks", &["task_id"], row)?;
    }
    Ok(())
}
fn save_pull_request(c: &Connection, p: &PullRequest, before: Option<&PullRequest>) -> Result<()> {
    if before.is_some() {
        pr_identity::save_aliases(c, p, before)?;
    }
    upsert(c, "pull_requests", &["id"], pr_identity::row(p)?)?;
    if before.is_none() {
        pr_identity::save_aliases(c, p, before)?;
    }
    exec(c, "INSERT OR IGNORE INTO pull_request_tasks(task_id,pr_id) VALUES(?1,?2)", params![p.task_id.0, p.id.0])?;
    if p.review.is_some() && before.is_none_or(|b| b.review.is_none()) {
        put(c, "pull_request_reviews", &["pr_id"], json!({"pr_id":p.id}))?;
    }
    Ok(())
}
fn save_pr_decisions(c: &Connection, p: &PullRequest, before: Option<&PullRequest>) -> Result<()> {
    let Some(r) = &p.review else { return Ok(()) };
    let earlier = before.and_then(|b| b.review.as_ref());
    for (index, d) in r.decisions.iter().enumerate() {
        if earlier.is_some_and(|e| e.decisions.get(index) == Some(d)) {
            continue;
        }
        let mut row = object(d)?;
        row.extend(object(&json!({"pr_id":p.id,"task_id":p.task_id,"ordinal":index}))?);
        upsert(c, "pr_decisions", &["pr_id", "ordinal"], row)?;
    }
    if earlier.is_some_and(|e| e.decisions.len() > r.decisions.len()) {
        exec(c, "DELETE FROM pr_decisions WHERE pr_id=?1 AND ordinal>=?2", params![p.id.0, r.decisions.len() as i64])?;
    }
    Ok(())
}
fn interaction_row(i: &Interaction) -> Result<Map<String, Value>> {
    let mut row = object(i)?;
    row.remove("attachments");
    strip(
        &mut row,
        &[
            "scope",
            "author",
            "recipient",
            "subject",
            "payload",
            "order",
        ],
    );
    row.insert("ordering".into(), json!(i.order));
    row.insert("clarification".into(), json!(i.clarification));
    row.insert("snoozed_until".into(), json!(i.snoozed_until));
    row.insert("resurfaced_at_revision".into(), json!(i.resurfaced_at_revision));
    row.insert("system_card".into(), json!(i.system_card));
    let (scope, task, request) = match &i.scope {
        Scope::Task { task_id } => ("task", json!(task_id), Value::Null),
        Scope::Orchestrator { request_id } => ("orchestrator", Value::Null, json!(request_id)),
    };
    row.extend(object(
        &json!({"scope_kind":scope,"task_id":task,"request_id":request}),
    )?);
    let (kind, agent, generation) = match &i.author {
        Author::Agent { agent_id } => ("agent", json!(agent_id), Value::Null),
        Author::Orchestrator { generation } => ("orchestrator", Value::Null, json!(generation)),
        Author::System => ("system", Value::Null, Value::Null),
    };
    row.extend(object(
        &json!({"author_kind":kind,"author_agent_id":agent,"author_generation":generation}),
    )?);
    let (kind, agent) = match &i.recipient {
        Recipient::User => ("user", Value::Null),
        Recipient::Agent { agent_id } => ("agent", json!(agent_id)),
        Recipient::Orchestrator => ("orchestrator", Value::Null),
    };
    row.extend(object(&json!({"recipient_kind":kind,"recipient_agent_id":agent,"options":null,"answer":null,"is_final":null,"acceptance_user":null,"acceptance_revision":null,"acceptance_valid":null}))?);
    match &i.payload {
        InteractionPayload::Information { .. } => {
            row.insert("kind".into(), json!("information"));
        }
        InteractionPayload::Question { options, answer }
        | InteractionPayload::ActionRequest { options, answer } => {
            row.insert(
                "kind".into(),
                json!(
                    if matches!(&i.payload, InteractionPayload::Question { .. }) {
                        "question"
                    } else {
                        "action_request"
                    }
                ),
            );
            row.insert("options".into(), json!(options));
            let mut answer_row = json!(answer);
            if let Some(value) = answer_row.as_object_mut() {
                value.remove("attachments");
            }
            row.insert("answer".into(), answer_row);
        }
        InteractionPayload::Delivery {
            is_final,
            acceptance,
            ..
        } => {
            row.insert("kind".into(), json!("delivery"));
            row.insert("is_final".into(), json!(is_final));
            if let Some(a) = acceptance {
                row.extend(object(&json!({"acceptance_user":a.user_id,"acceptance_revision":a.at_revision,"acceptance_valid":a.valid}))?);
            }
        }
    }
    Ok(row)
}
/// Attachments, targets and history rows are append-only, so only what `before`
/// lacks is written. With no `before`, everything of the interaction is written.
fn save_interaction_relations(
    c: &Connection,
    i: &Interaction,
    before: Option<&Interaction>,
) -> Result<()> {
    if before.is_none() {
        save_attachments(c, &i.id, "interaction", None, &i.attachments)?;
    }
    let task = match &i.scope {
        Scope::Task { task_id } => Some(task_id),
        _ => None,
    };
    if let Some(subject) = &i.subject
        && before.is_none_or(|b| b.subject.as_ref() != Some(subject))
    {
        let mut row = object(
            &json!({"interaction_id":i.id,"task_id":task,"pr_id":null,"document_id":null,"revision_id":null}),
        )?;
        match subject {
            InteractionSubject::PullRequest { pr_id } => {
                row.insert("pr_id".into(), json!(pr_id));
            }
            InteractionSubject::DocumentReview {
                document_id,
                revision_id,
            } => {
                row.insert("document_id".into(), json!(document_id));
                row.insert("revision_id".into(), json!(revision_id));
            }
        }
        upsert(c, "interaction_subjects", &["interaction_id"], row)?;
    }
    match &i.payload {
        InteractionPayload::Question {
            answer: Some(answer),
            ..
        }
        | InteractionPayload::ActionRequest {
            answer: Some(answer),
            ..
        } => {
            let answered_before = before.is_some_and(|b| {
                matches!(
                    &b.payload,
                    InteractionPayload::Question { answer: Some(_), .. }
                        | InteractionPayload::ActionRequest { answer: Some(_), .. }
                )
            });
            if !answered_before {
                save_attachments(c, &i.id, "answer", None, &answer.attachments)?;
            }
        }
        InteractionPayload::Information { read_by } => {
            for user in read_by {
                let read_before = before.is_some_and(|b| {
                    matches!(&b.payload, InteractionPayload::Information { read_by } if read_by.contains(user))
                });
                if !read_before {
                    put(
                        c,
                        "interaction_reads",
                        &["interaction_id", "user_id"],
                        json!({"interaction_id":i.id,"user_id":user}),
                    )?;
                }
            }
        }
        InteractionPayload::Delivery {
            targets, feedback, ..
        } => {
            let moved = before.is_some_and(|b| matches!(&b.payload, InteractionPayload::Delivery { targets: earlier, .. } if earlier != targets));
            if moved {
                exec(c, "DELETE FROM delivery_targets WHERE interaction_id=?1", params![i.id.0])?;
            }
            if before.is_none() || moved {
                for (index, target) in targets.iter().enumerate() {
                    let mut row = object(
                        &json!({"interaction_id":i.id,"ordinal":index,"task_id":task,"text":null,"document_id":null,"revision_id":null,"pr_id":null,"head":null}),
                    )?;
                    row.extend(object(target)?);
                    upsert(c, "delivery_targets", &["interaction_id", "ordinal"], row)?;
                }
            }
            let earlier = before.and_then(|b| match &b.payload {
                InteractionPayload::Delivery { feedback, .. } => Some(feedback.as_slice()),
                _ => None,
            });
            for (index, f) in feedback.iter().enumerate() {
                if earlier.is_some_and(|e| e.get(index) == Some(f)) {
                    continue;
                }
                let mut row = object(f)?;
                row.remove("attachments");
                row.insert("merge_failure".into(), json!(f.merge_failure));
                row.insert("target".into(), json!(f.target));
                row.insert("reply_window_start".into(), json!(f.reply_window_start));
                row.extend(object(&json!({"interaction_id":i.id,"ordinal":index}))?);
                upsert(c, "delivery_feedback", &["interaction_id", "ordinal"], row)?;
                if earlier.is_none_or(|e| e.len() <= index) {
                    save_attachments(c, &i.id, "feedback", Some(index as i64), &f.attachments)?;
                }
            }
        }
        _ => (),
    }
    Ok(())
}
fn save_document_review(c: &Connection, r: &DocumentReview, before: Option<&DocumentReview>) -> Result<()> {
    if before.is_none() {
        put(
            c,
            "document_reviews",
            &["task_id", "document_id"],
            json!({"task_id":r.task_id,"document_id":r.document_id}),
        )?;
    }
    for (index, d) in r.decisions.iter().enumerate() {
        if before.is_some_and(|b| b.decisions.get(index) == Some(d)) {
            continue;
        }
        let mut row = object(d)?;
        row.extend(object(
            &json!({"task_id":r.task_id,"document_id":r.document_id,"ordinal":index}),
        )?);
        upsert(
            c,
            "document_decisions",
            &["task_id", "document_id", "ordinal"],
            row,
        )?;
    }
    Ok(())
}
fn save_schedule_changes(c: &Connection, before: &ScheduleState, after: &ScheduleState) -> Result<()> {
    for (definition, _) in changed(&before.schedules, &after.schedules) {
        upsert(c, "schedules", &["id"], schedule_row(definition)?)?;
    }
    for (run, prior) in changed(&before.runs, &after.runs) {
        upsert(c, "schedule_runs", &["id"], object(run)?)?;
        if let (Some(request_id), Some(snapshot)) = (&run.request_id, &run.definition_snapshot)
            && prior.is_none_or(|p| p.request_id.is_none() || p.definition_snapshot.is_none())
        {
            remember_schedule_request_tools(c, request_id, &snapshot.disallowed_tools)?;
        }
    }
    Ok(())
}
fn kept<K: std::fmt::Debug, V, M: Mapping<K, V>>(
    what: &str,
    before: &M,
    after: &M,
) -> Result<()> {
    if let Some(lost) = after.maybe_removed(before).find(|key| after.find(key).is_none()) {
        anyhow::bail!("domain persistence cannot remove {what} {lost:?}");
    }
    Ok(())
}
/// Only a continuation can remove its source's checklist; other removals would leave rows behind.
fn ensure_nothing_removed(before: &DomainState, after: &DomainState) -> Result<()> {
    ensure!(before.orchestrator_session.is_none() || after.orchestrator_session.is_some(),
        "domain persistence cannot forget the orchestrator's session");
    kept("request", &before.requests, &after.requests)?;
    kept("agent", &before.agents, &after.agents)?;
    kept("task", &before.tasks, &after.tasks)?;
    kept("task absorption", &before.task_absorptions, &after.task_absorptions)?;
    kept("document", &before.documents, &after.documents)?;
    kept("document revision", &before.document_revisions, &after.document_revisions)?;
    kept("pull request", &before.pull_requests, &after.pull_requests)?;
    kept("interaction", &before.interactions, &after.interactions)?;
    kept("merge authorization", &before.merge_authorizations, &after.merge_authorizations)?;
    kept("stack readiness", &before.stack_readiness, &after.stack_readiness)?;
    kept("merge verdict", &before.merge_verdicts, &after.merge_verdicts)?;
    kept("checks", &before.pr_checks, &after.pr_checks)?;
    kept("branch refresh", &before.branch_refreshes, &after.branch_refreshes)?;
    kept("hook hold", &before.holds, &after.holds)?;
    for (source, checklist) in before.checklists.iter().filter(|(id, _)| !after.checklists.contains_key(*id)) {
        let mut recipients = after.tasks.values().filter(|task|
            !before.tasks.contains_key(&task.id) && task.continues.as_ref() == Some(source));
        let recipient = recipients.next();
        ensure!(recipients.next().is_none() && recipient.is_some_and(|task|
            before.tasks.get(source).is_some_and(|original| original.request_id == task.request_id)
                && after.checklists.get(&task.id) == Some(checklist)),
            "domain persistence cannot remove task checklist {source:?} without one matching new continuation");
    }
    kept("delivery checklist", &before.checklist_marks, &after.checklist_marks)?;
    kept("node's last words", &before.last_words, &after.last_words)?;
    kept("approved plan request", &before.request_plans, &after.request_plans)?;
    kept("plan review", &before.plan_reviews, &after.plan_reviews)?;
    if let Some(lost) = before.lifecycle_journal.keys().find(|task| !after.lifecycle_journal.contains_key(task)) {
        anyhow::bail!("domain persistence cannot remove lifecycle journal {lost:?}");
    }
    for (task, journal) in &before.lifecycle_journal {
        ensure!(after.lifecycle_journal[task].len() >= journal.len(), "the lifecycle journal of task {task} is append-only");
    }
    kept("schedule", &before.schedule.schedules, &after.schedule.schedules)?;
    kept("schedule run", &before.schedule.runs, &after.schedule.runs)?;
    for id in after.tasks.changes_from(&before.tasks).changed.into_iter().filter(|id| before.tasks.contains_key(*id)) {
        kept("task document link", &before.tasks[id].documents, &after.tasks[id].documents)?;
    }
    for id in after.pull_requests.changes_from(&before.pull_requests).changed.into_iter().filter(|id| before.pull_requests.contains_key(*id)) {
        let pr = &before.pull_requests[id];
        let (Some(review), Some(next)) = (&pr.review, &after.pull_requests[id].review) else {
            ensure!(
                pr.review.is_none(),
                "domain persistence cannot remove a pull request review"
            );
            continue;
        };
        ensure!(
            next.decisions.len() >= review.decisions.len()
                || (pr.is_tracked() && pr_identity::handed_over(after, id, &review.decisions)),
            "domain persistence cannot remove pull request decisions"
        );
    }
    for review in &before.document_reviews {
        let Some(next) = after
            .document_reviews
            .iter()
            .find(|r| r.task_id == review.task_id && r.document_id == review.document_id)
        else {
            anyhow::bail!("domain persistence cannot remove a document review");
        };
        ensure!(
            next.decisions.len() >= review.decisions.len(),
            "domain persistence cannot remove document review decisions"
        );
    }
    Ok(())
}
/// Write only what changed between two validated states. Rows are never
/// removed except the per-Task dependency and stack sets, which are replaced.
pub(super) fn save_changes(
    c: &Connection,
    journal: &mut alondra_store::LifecycleTransaction<'_>,
    before: &DomainState,
    after: &DomainState,
) -> Result<()> {
    ensure_nothing_removed(before, after)?;
    if before.revision != after.revision
        || before.orchestrator_generation != after.orchestrator_generation
    {
        exec(
            c,
            "UPDATE domain_meta SET revision=?1,orchestrator_generation=?2 WHERE singleton=1",
            params![after.revision as i64, after.orchestrator_generation as i64],
        )?;
    }
    if before.orchestrator_session != after.orchestrator_session {
        if let Some(session) = &after.orchestrator_session {
            exec(c, "INSERT INTO orchestrator_session(singleton,session_id) VALUES(1,?1) ON CONFLICT(singleton) DO UPDATE SET session_id=excluded.session_id", params![session.0])?;
        }
    }
    if before.orchestrator_batch_base != after.orchestrator_batch_base
        && let Some(base) = after.orchestrator_batch_base
    {
        exec(c, "INSERT INTO orchestrator_batch(singleton,base) VALUES(1,?1) ON CONFLICT(singleton) DO UPDATE SET base=excluded.base", params![base as i64])?;
    }
    for (x, prior) in changed(&before.requests, &after.requests) {
        let mut row = object(x)?;
        strip(&mut row, &["maintenance", "message", "cleared", "origin", "folded_into", "reply_to"]);
        upsert(c, "requests", &["id"], row)?;
        if x.maintenance {
            exec(c, "INSERT OR IGNORE INTO maintenance_requests(request_id) VALUES(?1)", params![x.id.0])?;
        }
        if x.message {
            exec(c, "INSERT OR IGNORE INTO message_requests(request_id) VALUES(?1)", params![x.id.0])?;
        }
        if x.cleared {
            exec(c, "INSERT OR IGNORE INTO cleared_requests(request_id) VALUES(?1)", params![x.id.0])?;
        } else if prior.is_some_and(|prior| prior.cleared) {
            exec(c, "DELETE FROM cleared_requests WHERE request_id=?1", params![x.id.0])?;
        }
        if x.origin != RequestOrigin::User {
            exec(c, "INSERT INTO request_origins(request_id,origin) VALUES(?1,?2) ON CONFLICT(request_id) DO UPDATE SET origin=excluded.origin",
                params![x.id.0, serde_json::to_string(&x.origin)?])?;
        }
        if let Some(task) = &x.folded_into {
            exec(c, "INSERT INTO request_folds(request_id,task_id) VALUES(?1,?2) ON CONFLICT(request_id) DO UPDATE SET task_id=excluded.task_id", params![x.id.0, task.0])?;
        }
        if let Some(reference) = &x.reply_to {
            exec(c, "INSERT INTO request_card_replies(request_id,reference) VALUES(?1,?2) ON CONFLICT(request_id) DO UPDATE SET reference=excluded.reference",
                params![x.id.0, serde_json::to_string(reference)?])?;
        }
    }
    for (x, _) in changed(&before.agents, &after.agents) {
        upsert(c, "agents", &["id"], object(x)?)?;
    }
    let tasks: Vec<_> = changed(&before.tasks, &after.tasks).collect();
    for (x, prior) in &tasks {
        upsert(c, "tasks", &["id"], task_row(x)?)?;
        if let Some(model) = x.model.as_ref().filter(|_| prior.is_none_or(|p| p.model != x.model)) {
            let mut row = object(model)?;
            row.insert("task_id".into(), json!(x.id));
            upsert(c, "task_models", &["task_id"], row)?;
        }
        if let Some(project) = x.project.as_ref().filter(|_| prior.is_none_or(|p| p.project != x.project)) {
            exec(c, "INSERT INTO task_projects(task_id,project) VALUES(?1,?2) ON CONFLICT(task_id) DO UPDATE SET project=excluded.project", params![x.id.0, project])?;
        }
        if x.created_revision > 0 && prior.is_none_or(|p| p.created_revision != x.created_revision) {
            exec(c, "INSERT INTO task_creations(task_id,revision) VALUES(?1,?2) ON CONFLICT(task_id) DO UPDATE SET revision=excluded.revision", params![x.id.0, x.created_revision as i64])?;
        }
        if let Some(continues) = x.continues.as_ref().filter(|_| prior.is_none_or(|p| p.continues != x.continues)) {
            exec(c, "INSERT INTO task_continuations(task_id,continues) VALUES(?1,?2) ON CONFLICT(task_id) DO UPDATE SET continues=excluded.continues", params![x.id.0, continues.0])?;
        }
        if prior.map_or(x.account.is_some(), |p| p.account != x.account) {
            match &x.account {
                Some(account) => exec(c, "INSERT INTO task_accounts(task_id,account) VALUES(?1,?2) ON CONFLICT(task_id) DO UPDATE SET account=excluded.account", params![x.id.0, account.as_str()])?,
                None => exec(c, "DELETE FROM task_accounts WHERE task_id=?1", params![x.id.0])?,
            };
        }
        if prior.is_none_or(|p| p.wrap_up != x.wrap_up) {
            save_wrap_up(c, x)?;
        }
        if prior.map_or(!x.worktrees.is_empty(), |p| p.worktrees != x.worktrees) {
            save_worktrees(c, x)?;
        }
        if prior.map_or(!x.allowed.is_empty(), |p| p.allowed != x.allowed) {
            save_grants(c, x)?;
        }
        if prior.map_or(!x.ended_task_waits.is_empty(), |p| p.ended_task_waits != x.ended_task_waits) {
            exec(c, "INSERT INTO task_waits(task_id,targets,ended) VALUES(?1,?2,?3) \
                ON CONFLICT(task_id) DO UPDATE SET targets=excluded.targets,ended=excluded.ended",
                params![x.id.0, "[]", serde_json::to_string(&x.ended_task_waits)?])?;
        }
        if prior.map_or(!x.command_runs.is_empty(), |p| p.command_runs != x.command_runs) {
            exec(c, "INSERT INTO task_command_runs(task_id,runs) VALUES(?1,?2) ON CONFLICT(task_id) DO UPDATE SET runs=excluded.runs",
                params![x.id.0, serde_json::to_string(&x.command_runs)?])?;
        }
        if prior.map_or(x.github_wait.is_some(), |p| p.github_wait != x.github_wait) {
            match &x.github_wait {
                Some(wait) => exec(c, "INSERT INTO task_github_waits(task_id,wait) VALUES(?1,?2) ON CONFLICT(task_id) DO UPDATE SET wait=excluded.wait",
                    params![x.id.0, serde_json::to_string(wait)?])?,
                None => exec(c, "DELETE FROM task_github_waits WHERE task_id=?1", params![x.id.0])?,
            };
        }
        if prior.map_or(
            !x.delivered_dependencies.is_empty() || !x.blocks.is_empty() || x.verdict.is_some() || x.review_rounds != 0
                || !x.later_prs.is_empty() || !x.opened_prs.is_empty(),
            |p| (&p.delivered_dependencies, &p.blocks, &p.verdict, p.review_rounds, &p.later_prs, &p.opened_prs)
                != (&x.delivered_dependencies, &x.blocks, &x.verdict, x.review_rounds, &x.later_prs, &x.opened_prs),
        ) {
            save_relations(c, x)?;
        }
        if let Some(verdict) = x.verdict.as_ref().filter(|_| prior.is_none_or(|p| p.verdict != x.verdict)) {
            save_review_findings(c, x, verdict, after.revision)?;
        }
        if prior.map_or(!x.priority.is_normal(), |p| p.priority != x.priority) {
            exec(
                c,
                "INSERT INTO task_priorities(task_id,priority) VALUES(?1,?2) ON CONFLICT(task_id) DO UPDATE SET priority=excluded.priority",
                params![x.id.0, serde_json::to_value(x.priority)?.as_str().context("priority is a string")?],
            )?;
        }
        if prior.map_or(!x.slot.is_empty(), |p| p.slot != x.slot) {
            if x.slot.is_empty() {
                exec(c, "DELETE FROM task_slots WHERE task_id=?1", params![x.id.0])?;
            } else {
                exec(c, "INSERT INTO task_slots(task_id,slot) VALUES(?1,?2) ON CONFLICT(task_id) DO UPDATE SET slot=excluded.slot",
                    params![x.id.0, serde_json::to_string(&x.slot)?])?;
            }
        }
        if prior.map_or(!x.host_failures.is_empty(), |p| p.host_failures != x.host_failures) {
            if x.host_failures.is_empty() {
                exec(c, "DELETE FROM task_host_failures WHERE task_id=?1", params![x.id.0])?;
            } else {
                exec(c, "INSERT INTO task_host_failures(task_id,failures) VALUES(?1,?2) ON CONFLICT(task_id) DO UPDATE SET failures=excluded.failures",
                    params![x.id.0, serde_json::to_string(&x.host_failures)?])?;
            }
        }
        if prior.map_or(x.paused_in_queue.is_some(), |p| p.paused_in_queue != x.paused_in_queue) {
            match x.paused_in_queue {
                Some(since) => exec(c, "INSERT INTO task_queue_pauses(task_id,since) VALUES(?1,?2) ON CONFLICT(task_id) DO UPDATE SET since=excluded.since",
                    params![x.id.0, since])?,
                None => exec(c, "DELETE FROM task_queue_pauses WHERE task_id=?1", params![x.id.0])?,
            };
        }
        if prior.map_or(x.stalls != 0 || x.stall_closing.is_some(), |p| p.stalls != x.stalls || p.stall_closing != x.stall_closing) {
            exec(
                c,
                "INSERT INTO task_stalls(task_id,stalls,closing) VALUES(?1,?2,?3) ON CONFLICT(task_id) DO UPDATE SET stalls=excluded.stalls,closing=excluded.closing",
                params![x.id.0, x.stalls as i64, x.stall_closing.as_ref().map(serde_json::to_string).transpose()?],
            )?;
        }
        if prior.map_or(x.open_pr.is_some(), |p| p.open_pr != x.open_pr) {
            match &x.open_pr {
                Some(pending) => exec(
                    c,
                    "INSERT INTO task_open_prs(task_id,pending) VALUES(?1,?2) ON CONFLICT(task_id) DO UPDATE SET pending=excluded.pending",
                    params![x.id.0, serde_json::to_string(pending)?],
                )?,
                None => exec(c, "DELETE FROM task_open_prs WHERE task_id=?1", params![x.id.0])?,
            };
        }
        if prior.map_or(x.released.is_some(), |p| p.released != x.released) {
            match &x.released {
                Some(node) => exec(
                    c,
                    "INSERT INTO task_released_nodes(task_id,node) VALUES(?1,?2) ON CONFLICT(task_id) DO UPDATE SET node=excluded.node",
                    params![x.id.0, serde_json::to_string(node)?],
                )?,
                None => exec(c, "DELETE FROM task_released_nodes WHERE task_id=?1", params![x.id.0])?,
            };
        }
        if prior.map_or(!x.stages.is_default(), |p| p.stages != x.stages) {
            if x.stages.is_default() {
                exec(c, "DELETE FROM task_stages WHERE task_id=?1", params![x.id.0])?;
            } else {
                exec(
                    c,
                    "INSERT INTO task_stages(task_id,stages) VALUES(?1,?2) ON CONFLICT(task_id) DO UPDATE SET stages=excluded.stages",
                    params![x.id.0, serde_json::to_string(&x.stages)?],
                )?;
            }
        }
        if prior.map_or(!x.validation.is_default(), |p| p.validation != x.validation) {
            if x.validation.is_default() {
                exec(c, "DELETE FROM task_validations WHERE task_id=?1", params![x.id.0])?;
            } else {
                exec(
                    c,
                    "INSERT INTO task_validations(task_id,validation) VALUES(?1,?2) ON CONFLICT(task_id) DO UPDATE SET validation=excluded.validation",
                    params![x.id.0, serde_json::to_string(&x.validation)?],
                )?;
            }
        }
        if prior.map_or(!x.specs.is_default(), |p| p.specs != x.specs) {
            if x.specs.is_default() {
                exec(c, "DELETE FROM task_specs WHERE task_id=?1", params![x.id.0])?;
            } else {
                exec(
                    c,
                    "INSERT INTO task_specs(task_id,specs) VALUES(?1,?2) ON CONFLICT(task_id) DO UPDATE SET specs=excluded.specs",
                    params![x.id.0, serde_json::to_string(&x.specs)?],
                )?;
            }
        }
    }
    for (source, destination) in &after.task_absorptions {
        if before.task_absorptions.get(source) != Some(destination) {
            exec(c, "INSERT INTO task_absorptions(task_id,into_task) VALUES(?1,?2) ON CONFLICT(task_id) DO UPDATE SET into_task=excluded.into_task",
                params![source.0, destination.0])?;
        }
    }
    for (x, _) in changed(&before.documents, &after.documents) {
        upsert(c, "documents", &["id"], object(x)?)?;
    }
    for (x, _) in changed(&before.document_revisions, &after.document_revisions) {
        upsert(c, "document_revisions", &["id"], object(x)?)?;
    }
    for (t, prior) in &tasks {
        save_task_links(c, t, *prior)?;
        if prior.map_or(!t.pending_user_inputs.is_empty(), |before| before.pending_user_inputs != t.pending_user_inputs) {
            if t.pending_user_inputs.is_empty() {
                exec(c, "DELETE FROM task_user_inputs WHERE task_id=?1", [&t.id.0])?;
            } else {
                exec(c, "INSERT INTO task_user_inputs(task_id,inputs) VALUES(?1,?2) ON CONFLICT(task_id) DO UPDATE SET inputs=excluded.inputs",
                    params![t.id.0, serde_json::to_string(&t.pending_user_inputs)?])?;
            }
        }
    }
    let mut pull_requests: Vec<_> = changed(&before.pull_requests, &after.pull_requests).collect();
    pull_requests.sort_by_key(|(p, _)| pr_identity::holds_an_index(p));
    for (p, prior) in &pull_requests {
        save_pull_request(c, p, *prior)?;
    }
    pr_identity::refresh_projects(c, after, &pull_requests)?;
    // A card the lifecycle requires exists before the event that requires it, and is answered or
    // withdrawn only after the event that no longer requires it: new cards go before the journal,
    // changes to existing ones after it.
    let interactions: Vec<_> = changed(&before.interactions, &after.interactions).collect();
    for (i, prior) in interactions.iter().filter(|(_, prior)| prior.is_none()) {
        upsert(c, "interactions", &["id"], interaction_row(i)?)?;
        save_interaction_relations(c, i, *prior)?;
    }
    for r in &after.document_reviews {
        let prior = before
            .document_reviews
            .iter()
            .find(|b| b.task_id == r.task_id && b.document_id == r.document_id);
        if prior != Some(r) {
            save_document_review(c, r, prior)?;
        }
    }
    for (p, prior) in &pull_requests {
        save_pr_decisions(c, p, *prior)?;
    }
    for (a, _) in changed(&before.merge_authorizations, &after.merge_authorizations) {
        upsert(c, "merge_authorizations", &["id"], object(a)?)?;
    }
    for (pr, observed) in &after.merge_verdicts {
        if before.merge_verdicts.get(pr) != Some(observed) {
            exec(c, "INSERT INTO merge_verdicts(pr_id,head,verdict) VALUES(?1,?2,?3) ON CONFLICT(pr_id) DO UPDATE SET head=excluded.head, verdict=excluded.verdict",
                params![pr.0, observed.head, serde_json::to_string(&observed.verdict)?])?;
        }
    }
    for (pr, checks) in &after.pr_checks {
        if before.pr_checks.get(pr) != Some(checks) {
            exec(c, "INSERT INTO pr_checks(pr_id,head,checks) VALUES(?1,?2,?3) ON CONFLICT(pr_id) DO UPDATE SET head=excluded.head, checks=excluded.checks",
                params![pr.0, checks.head, serde_json::to_string(checks)?])?;
        }
    }
    for (pr, refresh) in &after.branch_refreshes {
        if before.branch_refreshes.get(pr) != Some(refresh) {
            exec(c, "INSERT INTO branch_refreshes(pr_id,from_head,to_head,state) VALUES(?1,?2,?3,?4) ON CONFLICT(pr_id) DO UPDATE SET from_head=excluded.from_head, to_head=excluded.to_head, state=excluded.state",
                params![pr.0, refresh.from_head, refresh.to_head, refresh.state.as_str()])?;
        }
    }
    for (t, prior) in &tasks {
        save_task_stack(c, t, *prior)?;
    }
    for (r, _) in changed(&before.stack_readiness, &after.stack_readiness) {
        upsert(c, "stack_readiness", &["task_id"], object(r)?)?;
    }
    for (id, hold) in &after.holds {
        if before.holds.get(id) != Some(hold) {
            let row = object(&json!({"interaction_id": id, "hold": hold}))?;
            upsert(c, "interaction_holds", &["interaction_id"], row)?;
        }
    }
    for task_id in before.checklists.keys().filter(|id| !after.checklists.contains_key(*id)) {
        exec(c, "DELETE FROM task_checklists WHERE task_id=?1", params![task_id.0])?;
    }
    for (task_id, checklist) in after.checklists.iter().filter(|(id, c)| before.checklists.get(*id) != Some(*c)) {
        let row = object(&json!({"task_id": task_id, "plan_interaction_id": checklist.plan, "items": checklist.items}))?;
        upsert(c, "task_checklists", &["task_id"], row)?;
    }
    for (id, marks) in after.checklist_marks.iter().filter(|(id, m)| before.checklist_marks.get(*id) != Some(*m)) {
        let row = object(&json!({"interaction_id": id, "marks": marks}))?;
        upsert(c, "delivery_checklists", &["interaction_id"], row)?;
    }
    for (request_id, approved) in after.request_plans.iter().filter(|(id, a)| before.request_plans.get(*id) != Some(*a)) {
        let row = object(&json!({"request_id": request_id, "task_id": approved.task_id, "presentation_id": approved.presentation_id}))?;
        upsert(c, "request_plans", &["request_id"], row)?;
    }
    for (id, review) in after.plan_reviews.iter().filter(|(id, r)| before.plan_reviews.get(*id) != Some(*r)) {
        upsert(c, "plan_reviews", &["interaction_id"], object(&json!({"interaction_id": id, "review": review}))?)?;
    }
    for (task, records) in before.lifecycle_journal.grown(&after.lifecycle_journal) {
        let known = before.lifecycle_journal.records(task);
        let lifecycle = if known == 0 { None } else { Some(before.lifecycle_of(task)?) };
        save_new_records(journal, task, lifecycle.as_deref(), records.since(known))?;
    }
    for (i, prior) in interactions.iter().filter(|(_, prior)| prior.is_some()) {
        upsert(c, "interactions", &["id"], interaction_row(i)?)?;
        save_interaction_relations(c, i, *prior)?;
    }
    for (agent_id, text) in after.last_words.iter().filter(|(id, text)| before.last_words.get(*id) != Some(*text)) {
        upsert(c, "node_last_words", &["agent_id"], object(&json!({"agent_id": agent_id, "text": text}))?)?;
    }
    if before.accounts != after.accounts || before.account_reserve != after.account_reserve {
        exec(c, "INSERT INTO accounts(singleton,accounts,reserve) VALUES(1,?1,?2) ON CONFLICT(singleton) DO UPDATE SET accounts=excluded.accounts,reserve=excluded.reserve",
            params![serde_json::to_string(&after.accounts)?, after.account_reserve.parts()])?;
    }
    if before.account_policy != after.account_policy || before.account_moves != after.account_moves {
        exec(c, "INSERT INTO account_distribution(singleton,policy,move_when_exhausted) VALUES(1,?1,?2) ON CONFLICT(singleton) DO UPDATE SET policy=excluded.policy,move_when_exhausted=excluded.move_when_exhausted",
            params![policy_name(after.account_policy), after.account_moves])?;
    }
    if before.merge_method != after.merge_method {
        exec(c, "INSERT INTO merge_method(singleton,method) VALUES(1,?1) ON CONFLICT(singleton) DO UPDATE SET method=excluded.method",
            params![after.merge_method.id()])?;
    }
    if before.branch_update != after.branch_update {
        exec(c, "INSERT INTO branch_update(singleton,method) VALUES(1,?1) ON CONFLICT(singleton) DO UPDATE SET method=excluded.method",
            params![after.branch_update.id()])?;
    }
    if before.disk_short != after.disk_short {
        exec(c, "INSERT INTO disk_room(singleton,short) VALUES(1,?1) ON CONFLICT(singleton) DO UPDATE SET short=excluded.short", params![after.disk_short])?;
    }
    crate::sdd_record::write_trial(c, before.implementer_trial.as_ref(), after.implementer_trial.as_ref())?;
    if before.account_usage != after.account_usage {
        let key = |usage: &alondra_core::usage::AccountUsage| (usage.provider.as_str(), usage.account.as_str().to_owned());
        for gone in before.account_usage.iter().filter(|old| !after.account_usage.iter().any(|new| key(new) == key(old))) {
            exec(c, "DELETE FROM account_usage WHERE provider=?1 AND account=?2", params![gone.provider.as_str(), gone.account.as_str()])?;
        }
        for usage in after.account_usage.iter().filter(|new| !before.account_usage.contains(new)) {
            exec(c, "INSERT INTO account_usage(provider,account,usage) VALUES(?1,?2,?3) ON CONFLICT(provider,account) DO UPDATE SET usage=excluded.usage",
                params![usage.provider.as_str(), usage.account.as_str(), serde_json::to_string(usage)?])?;
        }
    }
    super::provider_accounts::save(c, before, after)?;
    super::pr_adoption::save(c, before, after)?;
    save_schedule_changes(c, &before.schedule, &after.schedule)?;
    Ok(())
}
/// The task's new records, as the events the store keeps: only the store writes the journal, and
/// it replays the task and checks each event before keeping it. What a user tells an SDK
/// execution, and each decision Claude waits on, leaves with its dispatch or response prepared in
/// the same transaction, for its owner to claim.
pub(super) fn save_journal<'a>(
    journal: &mut alondra_store::LifecycleTransaction<'_>,
    task: &TaskId,
    records: impl IntoIterator<Item = &'a LifecycleRecord>,
    known: usize,
) -> Result<()> {
    save_writes(journal, task, journal_writes(task, records, known)?)
}

/// `save_journal` for the records a task's journal adds after the lifecycle `known` its earlier
/// records lead to: only the new records are replayed.
pub(super) fn save_new_records<'a>(
    journal: &mut alondra_store::LifecycleTransaction<'_>,
    task: &TaskId,
    known: Option<&alondra_domain::TaskLifecycle>,
    records: impl IntoIterator<Item = &'a LifecycleRecord>,
) -> Result<()> {
    save_writes(journal, task, journal_writes_after(task, known, records)?)
}

fn save_writes(journal: &mut alondra_store::LifecycleTransaction<'_>, task: &TaskId, writes: Vec<JournalWrite>) -> Result<()> {
    for write in writes {
        match write.event {
            None => journal.create_without_text(task, write.input.context("a new journal names its initial input")?)?,
            Some(event) => {
                let told = match (&write.input, write.text) {
                    (Some(input), Some(text)) => {
                        journal.put_input(task, alondra_store::InputPayload::new(input.clone(), text)?)?;
                        Some(input.clone())
                    }
                    (Some(input), None) => {
                        journal.put_input_without_text(task, input)?;
                        None
                    }
                    (None, _) => None,
                };
                let decided = match &event {
                    alondra_domain::Event::Decide { card, decision } => {
                        let aggregate = journal.load(task)?;
                        let callback = aggregate.card_callback(card).context("a decided card decides a callback")?;
                        Some((alondra_domain::decision_epoch(aggregate.generation(), callback).context("a decided card decides a request")?, decision.clone()))
                    }
                    alondra_domain::Event::Runtime { stamp, fact: alondra_domain::RuntimeFact::AnsweredByPolicy { callback, decision }, .. } => {
                        Some((alondra_domain::decision_epoch(stamp.generation(), callback).context("a policy decides a request")?, decision.clone()))
                    }
                    _ => None,
                };
                journal.apply(task, write.revision, &format!("lifecycle-{}", write.revision + 1), event.clone())?;
                if let Some((epoch, decision)) = decided {
                    journal.stage_response(task, epoch, &decision)?;
                }
                match (event, told) {
                    (alondra_domain::Event::RequestControl { control, kind }, _) => journal.stage_control(task, &control, &kind)?,
                    (alondra_domain::Event::Compact { input }, _) => journal.stage_compaction(task, &input)?,
                    (_, Some(input))
                        if journal.load(task)?.execution().is_some_and(|stamp| stamp.host().as_str() != alondra_domain::CLAUDE_BG_HOST) =>
                    {
                        journal.stage_input(task, &input)?
                    }
                    _ => {}
                }
            }
        }
    }
    Ok(())
}
/// The domain from its tables and its journal. Every task's lifecycle fields are checked against
/// its journal before anything else reads them: a column that disagrees fails the load, and
/// nothing repairs it.
pub(super) fn load(c: &Connection) -> Result<DomainState> {
    let mut state = load_rows_without_details(c)?;
    let source = crate::stored_journals::StoredJournals::of(c, &state.data_epoch);
    let read_back = source.is_some();
    let scope = alondra_store::AuthorityScope::new(state.data_epoch.clone())?;
    let project = |lifecycle: &TaskLifecycle, event: &alondra_domain::Event, texts: &BTreeMap<_, _>| anyhow::Ok(record_for(lifecycle, event, texts)?);
    let journal = alondra_store::read_journal(c, &scope, |task| !(read_back && state.tasks.get(task).is_some_and(|task| task.state.terminal())), project)?;
    let mut journals = Vec::with_capacity(journal.len());
    for (task, stored) in journal {
        ensure!(state.tasks.contains_key(&task), "the lifecycle journal of task {task} has no task");
        let mut records = alondra_domain_model::journal_summary::first_records(&task, &stored.initial, stored.summary.as_ref().map(|summary| summary.kept.as_str()))?;
        records.extend(stored.entries);
        journals.push((task, records, stored.lifecycle));
    }
    let lifecycles = state.load_journal(journals)?;
    let details = crate::stored_details::StoredDetails::of(c);
    load_details(c, &mut state, |task| details.is_none() || !DomainState::ended_for_good(task))?;
    state.derive_loaded_states();
    state.validate()?;
    state.validate_loaded(&lifecycles)?;
    if let Some(source) = source {
        state.lifecycle_journal.read_from(source);
        state.release_ended_journals();
    }
    if let Some(source) = details {
        state.ended_details.read_from(source);
        state.release_ended_details(None);
    }
    Ok(state)
}
/// Which cards to read: all of them, those of one task, or those the orchestrator sent about one
/// request.
#[derive(Clone, Copy)]
pub(super) enum CardsOf<'a> {
    All,
    Task(&'a str),
    Request(&'a str),
}
impl<'a> CardsOf<'a> {
    fn cards(self) -> Option<&'static str> {
        match self {
            Self::All => None,
            Self::Task(_) => Some("scope_kind='task' AND task_id=?1"),
            Self::Request(_) => Some("scope_kind='orchestrator' AND request_id=?1"),
        }
    }
    fn rows(self) -> Option<&'static str> {
        match self {
            Self::All => None,
            Self::Task(_) => Some(OF_TASK),
            Self::Request(_) => Some(OF_REQUEST),
        }
    }
    fn id(self) -> Option<&'a str> {
        match self {
            Self::All => None,
            Self::Task(id) | Self::Request(id) => Some(id),
        }
    }
}
/// The cards the store keeps, as `of` says.
pub(super) fn load_cards(c: &Connection, of: CardsOf<'_>) -> Result<PersistentMap<InteractionId, Interaction>> {
    let mut cards = PersistentMap::new();
    for mut row in rows_where(
        c,
        "interactions",
        &["blocking", "is_final", "acceptance_valid", "withdrawn", "shortened"],
        &["options", "answer", "card", "clarification", "system_card"],
        of.cards(),
        of.id(),
    )? {
        let kind = take(&mut row, "scope_kind");
        let task = take(&mut row, "task_id");
        let request = take(&mut row, "request_id");
        row["scope"] = if kind == "task" {
            json!({"kind":"task","task_id":task})
        } else {
            json!({"kind":"orchestrator","request_id":request})
        };
        let kind = take(&mut row, "author_kind");
        let agent = take(&mut row, "author_agent_id");
        let generation = take(&mut row, "author_generation");
        row["author"] = match kind.as_str() {
            Some("agent") => json!({"kind":"agent","agent_id":agent}),
            Some("orchestrator") => json!({"kind":"orchestrator","generation":generation}),
            _ => json!({"kind":"system"}),
        };
        let kind = take(&mut row, "recipient_kind");
        let agent = take(&mut row, "recipient_agent_id");
        row["recipient"] = if kind == "agent" {
            json!({"kind":"agent","agent_id":agent})
        } else {
            json!({"kind":kind})
        };
        let kind = take(&mut row, "kind");
        let options = take(&mut row, "options");
        let answer = take(&mut row, "answer");
        let is_final = take(&mut row, "is_final");
        let user = take(&mut row, "acceptance_user");
        let at = take(&mut row, "acceptance_revision");
        let valid = take(&mut row, "acceptance_valid");
        row["payload"] = match kind.as_str() {
            Some("information") => json!({"kind":"information","read_by":[]}),
            Some("question") | Some("action_request") => {
                json!({"kind":kind,"options":options,"answer":answer})
            }
            Some("delivery") => {
                json!({"kind":"delivery","targets":[],"is_final":is_final,"acceptance":if user.is_null(){Value::Null}else{json!({"user_id":user,"at_revision":at,"valid":valid})},"feedback":[]})
            }
            _ => anyhow::bail!("unknown interaction kind"),
        };
        let ordering = take(&mut row, "ordering");
        row["order"] = ordering;
        row["subject"] = Value::Null;
        let x: Interaction = decode(row)?;
        cards.insert(x.id.clone(), x);
    }
    for row in rows_where(c, "interaction_reads", &[], &[], of.rows(), of.id())? {
        let i = cards
            .get_mut(&InteractionId::from(s(&row["interaction_id"])?))
            .context("read interaction missing")?;
        if let InteractionPayload::Information { read_by } = &mut i.payload {
            read_by.insert(s(&row["user_id"])?.into());
        } else {
            anyhow::bail!("read on non-information");
        }
    }
    for row in rows_where(c, "interaction_subjects", &[], &[], of.rows(), of.id())? {
        let subject = if !row["pr_id"].is_null() {
            json!({"kind":"pull_request","pr_id":row["pr_id"]})
        } else {
            json!({"kind":"document_review","document_id":row["document_id"],"revision_id":row["revision_id"]})
        };
        cards
            .get_mut(&InteractionId::from(s(&row["interaction_id"])?))
            .context("subject interaction missing")?
            .subject = Some(decode(subject)?);
    }
    for mut row in rows_where(c, "delivery_targets", &[], &[], of.rows(), of.id())? {
        let id = take(&mut row, "interaction_id");
        let target: DeliveryTarget = decode(row)?;
        let i = cards
            .get_mut(&InteractionId::from(s(&id)?))
            .context("target interaction missing")?;
        if let InteractionPayload::Delivery { targets, .. } = &mut i.payload {
            targets.push(target);
        } else {
            anyhow::bail!("target on non-delivery");
        }
    }
    for mut row in rows_where(c, "delivery_feedback", &[], &["merge_failure", "target"], of.rows(), of.id())? {
        let id = take(&mut row, "interaction_id");
        if row.get("target").is_some_and(Value::is_null) {
            row.as_object_mut().context("feedback must be an object")?.remove("target");
        }
        let f: Feedback = decode(row)?;
        let i = cards
            .get_mut(&InteractionId::from(s(&id)?))
            .context("feedback interaction missing")?;
        if let InteractionPayload::Delivery { feedback, .. } = &mut i.payload {
            feedback.push(f);
        } else {
            anyhow::bail!("feedback on non-delivery");
        }
    }
    for row in rows_where(c, "interaction_attachments", &[], &[], of.rows(), of.id())? {
        let id = InteractionId::from(s(&row["interaction_id"])?);
        let attachment: AttachmentRef = decode(serde_json::json!({
            "id": row["id"], "name": row["name"], "content_digest": row["content_digest"],
            "content_reference": row["content_reference"], "bytes": row["bytes"]
        }))?;
        let i = cards
            .get_mut(&id)
            .context("attachment interaction missing")?;
        match s(&row["kind"])? {
            "interaction" => i.attachments.push(attachment),
            "answer" => match &mut i.payload {
                InteractionPayload::Question {
                    answer: Some(a), ..
                }
                | InteractionPayload::ActionRequest {
                    answer: Some(a), ..
                } => a.attachments.push(attachment),
                _ => anyhow::bail!("answer attachment lacks answer"),
            },
            "feedback" => match &mut i.payload {
                InteractionPayload::Delivery { feedback, .. } => {
                    let n: usize = row["feedback_ordinal"]
                        .as_u64()
                        .context("feedback ordinal missing")?
                        .try_into()?;
                    feedback
                        .get_mut(n)
                        .context("feedback attachment lacks feedback")?
                        .attachments
                        .push(attachment);
                }
                _ => anyhow::bail!("feedback attachment lacks delivery"),
            },
            _ => anyhow::bail!("unknown attachment kind"),
        }
    }
    Ok(cards)
}

/// The stages, specs and validation of the tasks `wanted` names: they are most of what the tables
/// hold, and nearly all of them belong to tasks that ended.
fn load_details(c: &Connection, state: &mut DomainState, wanted: impl Fn(&Task) -> bool) -> Result<()> {
    let wanted: Vec<TaskId> = state.tasks.values().filter(|task| wanted(task)).map(|task| task.id.clone()).collect();
    let mut stages = c.prepare("SELECT stages FROM task_stages WHERE task_id=?1")?;
    let mut specs = c.prepare("SELECT specs FROM task_specs WHERE task_id=?1")?;
    let mut validations = c.prepare("SELECT validation FROM task_validations WHERE task_id=?1")?;
    for id in wanted {
        let text = |statement: &mut rusqlite::Statement<'_>| statement.query_row([&id.0], |row| row.get::<_, String>(0)).optional();
        let (stages, specs, validation) = (text(&mut stages)?, text(&mut specs)?, text(&mut validations)?);
        if stages.is_none() && specs.is_none() && validation.is_none() {
            continue;
        }
        let task = state.tasks.get_mut(&id).context("task of its details missing")?;
        if let Some(stages) = stages { task.stages = serde_json::from_str(&stages)?; }
        if let Some(specs) = specs { task.specs = serde_json::from_str(&specs)?; }
        if let Some(validation) = validation { task.validation = serde_json::from_str(&validation)?; }
    }
    Ok(())
}

/// The domain's rows as its tables keep them, without the journal: what a migration reads to
/// write the journal of tasks that have none.
pub(super) fn load_rows(c: &Connection) -> Result<DomainState> {
    let mut state = load_rows_without_details(c)?;
    load_details(c, &mut state, |_| true)?;
    Ok(state)
}

fn load_rows_without_details(c: &Connection) -> Result<DomainState> {
    let (epoch, revision, generation): (String, i64, i64) = c.query_row(
        "SELECT data_epoch,revision,orchestrator_generation FROM domain_meta WHERE singleton=1",
        [],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    let mut state = DomainState::new(epoch);
    state.revision = revision.try_into().context("negative revision")?;
    state.orchestrator_generation = generation.try_into().context("negative generation")?;
    state.orchestrator_session = c.query_row("SELECT session_id FROM orchestrator_session WHERE singleton=1", [], |r| r.get::<_, String>(0))
        .optional()?.map(AgentId::from);
    state.orchestrator_batch_base = c.query_row("SELECT base FROM orchestrator_batch WHERE singleton=1", [], |r| r.get::<_, i64>(0))
        .optional()?.map(|base| base.try_into()).transpose().context("negative batch base")?;
    for row in rows(c, "requests", &["closed", "withdrawn", "auto_merge"], &[])? {
        let x: Request = decode(row)?;
        state.requests.insert(x.id.clone(), x);
    }
    let mut maintenance = c.prepare("SELECT request_id FROM maintenance_requests")?;
    let mut stored = maintenance.query([])?;
    while let Some(row) = stored.next()? {
        let id: String = row.get(0)?;
        state.requests.get_mut(&RequestId::from(id)).context("maintenance request missing")?.maintenance = true;
    }
    drop(stored);
    drop(maintenance);
    let mut messages = c.prepare("SELECT request_id FROM message_requests")?;
    let mut stored = messages.query([])?;
    while let Some(row) = stored.next()? {
        let id: String = row.get(0)?;
        state.requests.get_mut(&RequestId::from(id)).context("message request missing")?.message = true;
    }
    drop(stored);
    drop(messages);
    let mut cleared = c.prepare("SELECT request_id FROM cleared_requests")?;
    let mut stored = cleared.query([])?;
    while let Some(row) = stored.next()? {
        let id: String = row.get(0)?;
        state.requests.get_mut(&RequestId::from(id)).context("cleared request missing")?.cleared = true;
    }
    drop(stored);
    drop(cleared);
    let mut origins = c.prepare("SELECT request_id,origin FROM request_origins")?;
    let mut stored = origins.query([])?;
    while let Some(row) = stored.next()? {
        let (id, origin): (String, String) = (row.get(0)?, row.get(1)?);
        state.requests.get_mut(&RequestId::from(id)).context("request origin missing")?.origin = serde_json::from_str(&origin)?;
    }
    drop(stored);
    drop(origins);
    let mut folds = c.prepare("SELECT request_id,task_id FROM request_folds")?;
    let mut stored = folds.query([])?;
    while let Some(row) = stored.next()? {
        let id: String = row.get(0)?;
        state.requests.get_mut(&RequestId::from(id)).context("folded request missing")?.folded_into = Some(TaskId::from(row.get::<_, String>(1)?));
    }
    drop(stored);
    drop(folds);
    let mut replies = c.prepare("SELECT request_id,reference FROM request_card_replies")?;
    let mut stored = replies.query([])?;
    while let Some(row) = stored.next()? {
        let (id, reference): (String, String) = (row.get(0)?, row.get(1)?);
        state.requests.get_mut(&RequestId::from(id)).context("card reply request missing")?.reply_to = Some(serde_json::from_str(&reference)?);
    }
    drop(stored);
    drop(replies);
    for row in rows(c, "agents", &[], &["phase"])? {
        let x: Agent = decode(row)?;
        state.agents.insert(x.id.clone(), x);
    }
    for mut row in rows(c, "tasks", &["started", "review_prs", "archived"], &[])? {
        row["dependencies"] = json!([]);
        row["stack"] = Value::Null;
        row["documents"] = json!({});
        let x: Task = decode(row)?;
        state.tasks.insert(x.id.clone(), x);
    }
    let mut inputs = c.prepare("SELECT task_id,inputs FROM task_user_inputs")?;
    let mut stored = inputs.query([])?;
    while let Some(row) = stored.next()? {
        let id: String = row.get(0)?;
        let inputs: String = row.get(1)?;
        state.tasks.get_mut(&TaskId::from(id)).context("user input task missing")?.pending_user_inputs = serde_json::from_str(&inputs)?;
    }
    drop(stored);
    drop(inputs);
    for row in rows(c, "documents", &[], &[])? {
        let x: Document = decode(row)?;
        state.documents.insert(x.id.clone(), x);
    }
    for row in rows(c, "document_revisions", &[], &[])? {
        let x: DocumentRevision = decode(row)?;
        state.document_revisions.insert(x.id.clone(), x);
    }
    for row in rows(c, "task_dependencies", &[], &[])? {
        state
            .tasks
            .get_mut(&TaskId::from(s(&row["task_id"])?))
            .context("dependency task missing")?
            .dependencies
            .insert(decode(row["depends_on_id"].clone())?);
    }
    for row in rows(c, "task_documents", &[], &[])? {
        state
            .tasks
            .get_mut(&TaskId::from(s(&row["task_id"])?))
            .context("document task missing")?
            .documents
            .insert(decode(row["document_id"].clone())?, s(&row["role"])?.into());
    }
    let mut aliases = pr_identity::aliases(c)?;
    for mut row in rows(c, "pull_requests", &[], &["allowed_methods"])? {
        pr_identity::decode_row(&mut row, &mut aliases)?;
        row["review"] = Value::Null;
        let x: PullRequest = decode(row)?;
        state.pull_requests.insert(x.id.clone(), x);
    }
    for row in rows(c, "pull_request_reviews", &[], &[])? {
        state
            .pull_requests
            .get_mut(&PrId::from(s(&row["pr_id"])?))
            .context("review PR missing")?
            .review = Some(PullRequestReview { decisions: vec![] });
    }
    state.interactions = load_cards(c, CardsOf::All)?;
    for row in rows(c, "document_reviews", &[], &[])? {
        state.document_reviews.push(DocumentReview {
            task_id: decode(row["task_id"].clone())?,
            document_id: decode(row["document_id"].clone())?,
            decisions: vec![],
        });
    }
    for row in rows(c, "document_decisions", &["accepted"], &[])? {
        let task: TaskId = decode(row["task_id"].clone())?;
        let doc: DocumentId = decode(row["document_id"].clone())?;
        state
            .document_reviews
            .iter_mut()
            .find(|r| r.task_id == task && r.document_id == doc)
            .context("document review missing")?
            .decisions
            .push(decode(row)?);
    }
    for row in rows(c, "pr_decisions", &["accepted"], &[])? {
        state
            .pull_requests
            .get_mut(&PrId::from(s(&row["pr_id"])?))
            .context("decision PR missing")?
            .review
            .as_mut()
            .context("PR review missing")?
            .decisions
            .push(decode(row)?);
    }
    for row in rows(c, "merge_authorizations", &["valid", "despite_pending_message"], &["lapse"])? {
        let x: MergeAuthorization = decode(row)?;
        state.merge_authorizations.insert(x.id.clone(), x);
    }
    let mut verdicts = c.prepare("SELECT pr_id, head, verdict FROM merge_verdicts")?;
    let mut stored = verdicts.query([])?;
    while let Some(row) = stored.next()? {
        let pr: String = row.get(0)?;
        let verdict: String = row.get(2)?;
        state.merge_verdicts.insert(pr.into(), alondra_domain_model::ObservedVerdict { head: row.get(1)?, verdict: serde_json::from_str(&verdict)? });
    }
    drop(stored);
    drop(verdicts);
    let mut checks = c.prepare("SELECT pr_id, checks FROM pr_checks")?;
    let mut stored = checks.query([])?;
    while let Some(row) = stored.next()? {
        let (pr, checks): (String, String) = (row.get(0)?, row.get(1)?);
        state.pr_checks.insert(pr.into(), serde_json::from_str(&checks)?);
    }
    drop(stored);
    drop(checks);
    let mut refreshes = c.prepare("SELECT pr_id, from_head, to_head, state FROM branch_refreshes")?;
    let mut stored = refreshes.query([])?;
    while let Some(row) = stored.next()? {
        let (pr, text): (String, String) = (row.get(0)?, row.get(3)?);
        let refresh_state = alondra_domain_model::BranchRefreshState::parse(&text).ok_or_else(|| anyhow::anyhow!("branch refresh of {pr} is {text}"))?;
        state.branch_refreshes.insert(pr.clone().into(), alondra_domain_model::BranchRefresh { pr_id: pr.into(), from_head: row.get(1)?, to_head: row.get(2)?, state: refresh_state });
    }
    drop(stored);
    drop(refreshes);
    let mut models = c.prepare("SELECT task_id, model, chosen_by FROM task_models")?;
    let mut stored = models.query([])?;
    while let Some(row) = stored.next()? {
        let id: String = row.get(0)?;
        let model = json!({"model": row.get::<_, String>(1)?, "chosen_by": row.get::<_, String>(2)?});
        state.tasks.get_mut(&TaskId::from(id)).context("model task missing")?.model = Some(decode(model)?);
    }
    drop(stored);
    let mut projects = c.prepare("SELECT task_id, project FROM task_projects")?;
    let mut stored = projects.query([])?;
    while let Some(row) = stored.next()? {
        let id: String = row.get(0)?;
        state.tasks.get_mut(&TaskId::from(id)).context("project task missing")?.project = Some(row.get(1)?);
    }
    drop(stored);
    let mut creations = c.prepare("SELECT task_id, revision FROM task_creations")?;
    let mut stored = creations.query([])?;
    while let Some(row) = stored.next()? {
        let id: String = row.get(0)?;
        state.tasks.get_mut(&TaskId::from(id)).context("created task missing")?.created_revision = row.get::<_, i64>(1)?.try_into().context("negative creation revision")?;
    }
    drop(stored);
    drop(creations);
    let mut continuations = c.prepare("SELECT task_id, continues FROM task_continuations")?;
    let mut stored = continuations.query([])?;
    while let Some(row) = stored.next()? {
        let id: String = row.get(0)?;
        state.tasks.get_mut(&TaskId::from(id)).context("continuing task missing")?.continues = Some(TaskId::from(row.get::<_, String>(1)?));
    }
    drop(stored);
    let mut absorptions = c.prepare("SELECT task_id, into_task FROM task_absorptions")?;
    let mut stored = absorptions.query([])?;
    while let Some(row) = stored.next()? {
        state.task_absorptions.insert(TaskId::from(row.get::<_, String>(0)?), TaskId::from(row.get::<_, String>(1)?));
    }
    drop(stored);
    let mut accounts = c.prepare("SELECT task_id, account FROM task_accounts")?;
    let mut stored = accounts.query([])?;
    while let Some(row) = stored.next()? {
        let id: String = row.get(0)?;
        let account = alondra_core::accounts::AccountId::parse(&row.get::<_, String>(1)?).map_err(anyhow::Error::msg)?;
        state.tasks.get_mut(&TaskId::from(id)).context("account task missing")?.account = Some(account);
    }
    drop(stored);
    let mut wrap_ups = c.prepare("SELECT task_id, asked_at, cleaned_at, close_cancelled, node_end FROM task_wrap_ups")?;
    let mut stored = wrap_ups.query([])?;
    while let Some(row) = stored.next()? {
        let id: String = row.get(0)?;
        let node: Option<String> = row.get(4)?;
        let wrap_up = WrapUp {
            asked_at: row.get::<_, Option<i64>>(1)?.map(|r| r as u64),
            cleaned_at: row.get::<_, Option<i64>>(2)?.map(|r| r as u64),
            close_cancelled: row.get::<_, i64>(3)? != 0,
            node: node.map(|n| decode(Value::String(n))).transpose()?,
            post_merge_work: None,
            cleanup_turn: None,
            work_merged: vec![],
            left_undone: vec![],
        };
        state.tasks.get_mut(&TaskId::from(id)).context("wrap-up task missing")?.wrap_up = wrap_up;
    }
    drop(stored);
    let mut merged_ends = c.prepare("SELECT task_id, pull_requests FROM task_merged_ends")?;
    let mut stored = merged_ends.query([])?;
    while let Some(row) = stored.next()? {
        let id: String = row.get(0)?;
        let pull_requests = serde_json::from_str(&row.get::<_, String>(1)?)?;
        state.tasks.get_mut(&TaskId::from(id)).context("merged end task missing")?.wrap_up.work_merged = pull_requests;
    }
    drop(stored);
    let mut undone_points = c.prepare("SELECT task_id, points FROM task_undone_points")?;
    let mut stored = undone_points.query([])?;
    while let Some(row) = stored.next()? {
        let id: String = row.get(0)?;
        let points = serde_json::from_str(&row.get::<_, String>(1)?)?;
        state.tasks.get_mut(&TaskId::from(id)).context("undone points task missing")?.wrap_up.left_undone = points;
    }
    drop(stored);
    let mut cleanup_turns = c.prepare("SELECT task_id, turn FROM task_cleanup_turns")?;
    let mut stored = cleanup_turns.query([])?;
    while let Some(row) = stored.next()? {
        let id: String = row.get(0)?;
        let turn = decode(Value::String(row.get(1)?))?;
        state.tasks.get_mut(&TaskId::from(id)).context("cleanup turn task missing")?.wrap_up.cleanup_turn = Some(turn);
    }
    drop(stored);
    let mut worktrees = c.prepare("SELECT task_id, path, origin, branch, discard, end FROM task_worktree_records")?;
    let mut stored = worktrees.query([])?;
    while let Some(row) = stored.next()? {
        let id: String = row.get(0)?;
        let end: Option<String> = row.get(5)?;
        let mut worktree = TaskWorktree {
            origin: decode(Value::String(row.get(2)?))?,
            branch: row.get(3)?,
            discard: row.get::<_, i64>(4)? != 0,
            end: end.map(|end| decode(Value::String(end))).transpose()?,
        };
        let path: String = row.get(1)?;
        let task = state.tasks.get_mut(&TaskId::from(id)).context("worktree task missing")?;
        if worktree.end.is_none() && never_a_worktree(Path::new(&path), task) {
            continue;
        }
        if worktree.end.is_none() && task.state.terminal() && !Path::new(&path).exists() {
            worktree.end = Some(WorktreeEnd::Removed);
        }
        task.worktrees.insert(path, worktree);
    }
    drop(stored);
    let mut grants = c.prepare("SELECT task_id, card, allows, uses FROM task_permission_grants")?;
    let mut stored = grants.query([])?;
    while let Some(row) = stored.next()? {
        let id: String = row.get(0)?;
        let allows: String = row.get(2)?;
        let grant = TaskGrant { allows: serde_json::from_str(&allows)?, uses: u32::try_from(row.get::<_, i64>(3)?)? };
        state.tasks.get_mut(&TaskId::from(id)).context("grant task missing")?.allowed.insert(InteractionId(row.get(1)?), grant);
    }
    drop(stored);
    let mut post_merge = c.prepare(
        "SELECT w.task_id, w.reason, w.declared_at, t.task_id IS NOT NULL FROM task_post_merge_work w \
         LEFT JOIN task_post_merge_turns t ON t.task_id = w.task_id",
    )?;
    let mut stored = post_merge.query([])?;
    while let Some(row) = stored.next()? {
        let id: String = row.get(0)?;
        let work = PostMergeWork { reason: row.get(1)?, declared_at: row.get::<_, i64>(2)? as u64, turn_since: row.get(3)? };
        state.tasks.get_mut(&TaskId::from(id)).context("post-merge work task missing")?.wrap_up.post_merge_work = Some(work);
    }
    drop(stored);
    let mut priorities = c.prepare("SELECT task_id, priority FROM task_priorities")?;
    let mut stored = priorities.query([])?;
    while let Some(row) = stored.next()? {
        let id: String = row.get(0)?;
        state.tasks.get_mut(&TaskId::from(id)).context("priority task missing")?.priority = decode(Value::String(row.get(1)?))?;
    }
    drop(stored);
    let mut pauses = c.prepare("SELECT task_id, since FROM task_queue_pauses")?;
    let mut stored = pauses.query([])?;
    while let Some(row) = stored.next()? {
        let id: String = row.get(0)?;
        state.tasks.get_mut(&TaskId::from(id)).context("paused task missing")?.paused_in_queue = Some(row.get(1)?);
    }
    drop(stored);
    let mut slots = c.prepare("SELECT task_id, slot FROM task_slots")?;
    let mut stored = slots.query([])?;
    while let Some(row) = stored.next()? {
        let id: String = row.get(0)?;
        let slot: String = row.get(1)?;
        state.tasks.get_mut(&TaskId::from(id)).context("task of a slot missing")?.slot = serde_json::from_str(&slot)?;
    }
    drop(stored);
    let mut failures = c.prepare("SELECT task_id, failures FROM task_host_failures")?;
    let mut stored = failures.query([])?;
    while let Some(row) = stored.next()? {
        let id: String = row.get(0)?;
        let failed: String = row.get(1)?;
        state.tasks.get_mut(&TaskId::from(id)).context("task of failed hosts missing")?.host_failures = serde_json::from_str(&failed)?;
    }
    drop(stored);
    let mut stalls = c.prepare("SELECT task_id, stalls, closing FROM task_stalls")?;
    let mut stored = stalls.query([])?;
    while let Some(row) = stored.next()? {
        let id: String = row.get(0)?;
        let task = state.tasks.get_mut(&TaskId::from(id)).context("stalled task missing")?;
        task.stalls = row.get::<_, i64>(1)? as u32;
        task.stall_closing = row.get::<_, Option<String>>(2)?.as_deref().map(serde_json::from_str).transpose()?;
    }
    drop(stored);
    let mut open_prs = c.prepare("SELECT task_id, pending FROM task_open_prs")?;
    let mut stored = open_prs.query([])?;
    while let Some(row) = stored.next()? {
        let id: String = row.get(0)?;
        let task = state.tasks.get_mut(&TaskId::from(id)).context("task of an open PR missing")?;
        task.open_pr = Some(serde_json::from_str(&row.get::<_, String>(1)?)?);
    }
    drop(stored);
    let mut released = c.prepare("SELECT task_id, node FROM task_released_nodes")?;
    let mut stored = released.query([])?;
    while let Some(row) = stored.next()? {
        let id: String = row.get(0)?;
        let task = state.tasks.get_mut(&TaskId::from(id)).context("task of a released node missing")?;
        task.released = Some(serde_json::from_str(&row.get::<_, String>(1)?)?);
    }
    drop(stored);
    let mut waits = c.prepare("SELECT task_id,ended FROM task_waits")?;
    let mut stored = waits.query([])?;
    while let Some(row) = stored.next()? {
        let id: String = row.get(0)?;
        let task = state.tasks.get_mut(&TaskId::from(id)).context("waiting task missing")?;
        task.ended_task_waits = serde_json::from_str(&row.get::<_, String>(1)?)?;
    }
    drop(stored);
    let mut runs = c.prepare("SELECT task_id,runs FROM task_command_runs")?;
    let mut stored = runs.query([])?;
    while let Some(row) = stored.next()? {
        let id: String = row.get(0)?;
        let task = state.tasks.get_mut(&TaskId::from(id)).context("task of its commands missing")?;
        task.command_runs = serde_json::from_str(&row.get::<_, String>(1)?)?;
    }
    drop(stored);
    let mut waits = c.prepare("SELECT task_id,wait FROM task_github_waits")?;
    let mut stored = waits.query([])?;
    while let Some(row) = stored.next()? {
        let id: String = row.get(0)?;
        let task = state.tasks.get_mut(&TaskId::from(id)).context("task that waits for GitHub missing")?;
        task.github_wait = Some(serde_json::from_str(&row.get::<_, String>(1)?)?);
    }
    drop(stored);
    let mut relations = c.prepare("SELECT task_id, delivered_dependencies, blocks, verdict, review_rounds, later_prs, opened_prs FROM task_relations")?;
    let mut stored = relations.query([])?;
    while let Some(row) = stored.next()? {
        let id: String = row.get(0)?;
        let task = state.tasks.get_mut(&TaskId::from(id)).context("relations task missing")?;
        task.delivered_dependencies = serde_json::from_str(&row.get::<_, String>(1)?)?;
        task.blocks = serde_json::from_str(&row.get::<_, String>(2)?)?;
        task.verdict = row.get::<_, Option<String>>(3)?.map(|v| serde_json::from_str(&v)).transpose()?;
        task.review_rounds = row.get::<_, i64>(4)? as u8;
        task.later_prs = serde_json::from_str(&row.get::<_, String>(5)?)?;
        task.opened_prs = serde_json::from_str(&row.get::<_, String>(6)?)?;
    }
    drop(stored);
    for mut row in rows(c, "task_stacks", &[], &[])? {
        let id = take(&mut row, "task_id");
        state
            .tasks
            .get_mut(&TaskId::from(s(&id)?))
            .context("stack task missing")?
            .stack = Some(decode(row)?);
    }
    for row in rows(c, "stack_readiness", &["ready"], &[])? {
        let x: StackReadiness = decode(row)?;
        state.stack_readiness.insert(x.task_id.clone(), x);
    }
    for row in rows(c, "interaction_holds", &[], &[])? {
        state.holds.insert(InteractionId::from(s(&row["interaction_id"])?), decode(row["hold"].clone())?);
    }
    for row in rows(c, "task_checklists", &[], &["items"])? {
        let checklist = Checklist { plan: InteractionId::from(s(&row["plan_interaction_id"])?), items: decode(row["items"].clone())? };
        state.checklists.insert(TaskId::from(s(&row["task_id"])?), checklist);
    }
    for row in rows(c, "delivery_checklists", &[], &["marks"])? {
        state.checklist_marks.insert(InteractionId::from(s(&row["interaction_id"])?), decode(row["marks"].clone())?);
    }
    for row in rows(c, "request_plans", &[], &[])? {
        let approved = ApprovedPlan { task_id: TaskId::from(s(&row["task_id"])?), presentation_id: InteractionId::from(s(&row["presentation_id"])?) };
        state.request_plans.insert(RequestId::from(s(&row["request_id"])?), approved);
    }
    for row in rows(c, "plan_reviews", &[], &["review"])? {
        state.plan_reviews.insert(InteractionId::from(s(&row["interaction_id"])?), decode(row["review"].clone())?);
    }
    for row in rows(c, "node_last_words", &[], &[])? {
        state.last_words.insert(AgentId::from(s(&row["agent_id"])?), s(&row["text"])?.to_owned());
    }
    let accounts = c.query_row("SELECT accounts,reserve FROM accounts WHERE singleton=1", [], |r| Ok((r.get::<_, String>(0)?, r.get::<_, u16>(1)?))).optional()?;
    if let Some((accounts, reserve)) = accounts {
        state.accounts = serde_json::from_str(&accounts)?;
        state.account_reserve = alondra_core::usage::Share::from_parts(reserve).context("an account reserve above 10000")?;
    }
    if let Some((policy, moves)) = c.query_row("SELECT policy,move_when_exhausted FROM account_distribution WHERE singleton=1", [], |r| Ok((r.get::<_, String>(0)?, r.get::<_, bool>(1)?))).optional()? {
        state.account_policy = serde_json::from_value(serde_json::Value::String(policy))?;
        state.account_moves = moves;
    }
    let stored: bool = c.query_row("SELECT count(*) FROM sqlite_schema WHERE type='table' AND name='merge_method'", [], |r| r.get::<_, i64>(0))? == 1;
    if stored && let Some(method) = c.query_row("SELECT method FROM merge_method WHERE singleton=1", [], |r| r.get::<_, String>(0)).optional()? {
        state.merge_method = MergeMethod::parse(&method).with_context(|| format!("an unknown merge method {method:?}"))?;
    }
    let stored: bool = c.query_row("SELECT count(*) FROM sqlite_schema WHERE type='table' AND name='branch_update'", [], |r| r.get::<_, i64>(0))? == 1;
    if stored && let Some(method) = c.query_row("SELECT method FROM branch_update WHERE singleton=1", [], |r| r.get::<_, String>(0)).optional()? {
        state.branch_update = alondra_domain_model::BranchUpdate::parse(&method).with_context(|| format!("an unknown branch update {method:?}"))?;
    }
    let stored: bool = c.query_row("SELECT count(*) FROM sqlite_schema WHERE type='table' AND name='disk_room'", [], |r| r.get::<_, i64>(0))? == 1;
    if stored {
        state.disk_short = c.query_row("SELECT short FROM disk_room WHERE singleton=1", [], |r| r.get::<_, bool>(0)).optional()?.unwrap_or(false);
    }
    state.implementer_trial = crate::sdd_record::read_trial(c)?;
    let mut usage = c.prepare("SELECT usage FROM account_usage ORDER BY rowid")?;
    for row in usage.query_map([], |r| r.get::<_, String>(0))? {
        state.account_usage.push(serde_json::from_str(&row?)?);
    }
    drop(usage);
    super::provider_accounts::load(c, &mut state)?;
    super::pr_adoption::load(c, &mut state)?;
    state.schedule = load_schedule_state(c)?;
    Ok(state)
}

fn policy_name(policy: alondra_core::accounts::Policy) -> &'static str {
    match policy {
        alondra_core::accounts::Policy::Margin => "margin",
        alondra_core::accounts::Policy::Chain => "chain",
    }
}

/// Adds `interactions.shortened` and, that once, marks the final results an earlier compaction
/// cut: their body is the excerpt it wrote, `RESULT_LIMIT` characters and its closing marker.
/// Worktree records made before a worktree could end handed over to another task, released while its
/// task waited with no node, or left locked by another program, take those ends.
pub(super) fn allow_every_worktree_end(tx: &rusqlite::Transaction<'_>, schema: &str) -> rusqlite::Result<()> {
    let sql: String = tx.query_row("SELECT sql FROM sqlite_master WHERE type='table' AND name='task_worktree_records'", [], |row| row.get(0))?;
    if sql.contains("'left_locked'") {
        return Ok(());
    }
    tx.execute_batch("ALTER TABLE task_worktree_records RENAME TO task_worktree_records_old;")?;
    tx.execute_batch(schema)?;
    tx.execute_batch("INSERT INTO task_worktree_records(task_id,path,origin,branch,discard,end) \
        SELECT task_id,path,origin,branch,discard,end FROM task_worktree_records_old; DROP TABLE task_worktree_records_old;")
}
pub(super) fn add_task_pr_columns(tx: &rusqlite::Transaction<'_>) -> rusqlite::Result<()> {
    for column in ["later_prs", "opened_prs"] {
        let present = tx.query_row("SELECT count(*) FROM pragma_table_info('task_relations') WHERE name=?1", [column], |row| row.get::<_, i64>(0))? == 1;
        if !present {
            tx.execute_batch(&format!("ALTER TABLE task_relations ADD COLUMN {column} TEXT NOT NULL DEFAULT '[]' CHECK(json_valid({column}))"))?;
        }
    }
    Ok(())
}
/// Alondra once took every pull request address a `gh pr create` command printed as a PR its task
/// opened, so a fixture's address in a test run's output became a PR to read from GitHub, and one
/// GitHub could not read held every delivery of its task. Once, every PR noted for a task that is
/// not a registered PR of that task is dropped; the open PR of a task's branch is noted again from
/// GitHub at its next final delivery.
pub(super) fn drop_pr_notes_read_from_output(tx: &rusqlite::Transaction<'_>) -> rusqlite::Result<()> {
    let done = tx.query_row("SELECT count(*) FROM sqlite_schema WHERE type='table' AND name='pr_notes_from_github'", [], |row| row.get::<_, i64>(0))? == 1;
    if done {
        return Ok(());
    }
    tx.execute_batch(
        "UPDATE task_relations SET opened_prs=(SELECT json_group_array(json(noted.value)) FROM json_each(task_relations.opened_prs) noted
           WHERE EXISTS(SELECT 1 FROM pull_requests p WHERE p.task_id=task_relations.task_id AND p.host=json_extract(noted.value,'$.host')
             AND p.repository=json_extract(noted.value,'$.repository') AND p.number=json_extract(noted.value,'$.number')))
         WHERE opened_prs<>'[]';
         CREATE TABLE pr_notes_from_github(singleton INTEGER PRIMARY KEY CHECK(singleton=1));",
    )
}
/// A task may own several PRs. SQLite keeps a column's UNIQUE for good, so the table is made again
/// with its rows, its triggers and its indexes; the other tables' references to it wait for the
/// rows to be back, at the end of this transaction.
pub(super) fn allow_several_prs_per_task(tx: &rusqlite::Transaction<'_>) -> rusqlite::Result<()> {
    const ONE_PR: &str = "task_id TEXT NOT NULL UNIQUE REFERENCES tasks(id)";
    let table: String = tx.query_row("SELECT sql FROM sqlite_master WHERE type='table' AND name='pull_requests'", [], |row| row.get(0))?;
    if !table.contains(ONE_PR) {
        return Ok(());
    }
    let attached = tx.prepare("SELECT sql FROM sqlite_master WHERE tbl_name='pull_requests' AND type IN('trigger','index') AND sql IS NOT NULL")?
        .query_map([], |row| row.get::<_, String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
    tx.execute_batch("PRAGMA defer_foreign_keys=ON; CREATE TABLE pull_requests_copy AS SELECT * FROM pull_requests; DROP TABLE pull_requests;")?;
    tx.execute_batch(&table.replace(ONE_PR, "task_id TEXT NOT NULL REFERENCES tasks(id)"))?;
    tx.execute_batch("INSERT INTO pull_requests SELECT * FROM pull_requests_copy; DROP TABLE pull_requests_copy;")?;
    attached.iter().try_for_each(|sql| tx.execute_batch(sql))
}
/// Which ended run a user notice is about; the other user notices name none.
pub(super) fn add_ended_run_column(tx: &rusqlite::Transaction<'_>) -> rusqlite::Result<()> {
    let present = tx.query_row("SELECT count(*) FROM pragma_table_info('domain_message_user_targets') WHERE name='ended_run'", [], |row| row.get::<_, i64>(0))? == 1;
    if present {
        return Ok(());
    }
    tx.execute_batch("ALTER TABLE domain_message_user_targets ADD COLUMN ended_run TEXT")
}
pub(super) fn add_shortened_column(tx: &rusqlite::Transaction<'_>) -> rusqlite::Result<()> {
    let present = tx.query_row("SELECT count(*) FROM pragma_table_info('interactions') WHERE name='shortened'", [], |row| row.get::<_, i64>(0))? == 1;
    if present {
        return Ok(());
    }
    tx.execute_batch("ALTER TABLE interactions ADD COLUMN shortened INTEGER NOT NULL DEFAULT 0 CHECK(shortened IN(0,1))")?;
    const MARKER: &str = "\n[shortened]";
    tx.execute(
        "UPDATE interactions SET shortened=1 WHERE id IN(SELECT final_presentation FROM tasks WHERE final_presentation IS NOT NULL)
         AND length(body)=?1 AND substr(body,-?2)=?3",
        rusqlite::params![(alondra_domain_model::RESULT_LIMIT + MARKER.chars().count()) as i64, MARKER.chars().count() as i64, MARKER],
    )?;
    Ok(())
}
/// Why each running task reads as running, and what the gate holds a waiting turn for. Rows written
/// before it keep neither until they change, so a trigger asks for the reason on every new write
/// rather than a check the old rows would fail.
pub(super) fn add_running_reason_columns(tx: &rusqlite::Transaction<'_>) -> rusqlite::Result<()> {
    let present = tx.query_row("SELECT count(*) FROM pragma_table_info('tasks') WHERE name='running_reason'", [], |row| row.get::<_, i64>(0))? == 1;
    if present {
        return Ok(());
    }
    tx.execute_batch("ALTER TABLE tasks ADD COLUMN running_reason TEXT CHECK(running_reason IN('working','commands','disk','memory','turn','usage','provider_api','tasks','alondra_step','paused'));
        ALTER TABLE tasks ADD COLUMN turn_held TEXT CHECK(turn_held IN('slot','memory','disk'));")?;
    tx.execute_batch(RUNNING_REASON_TRIGGERS)
}
/// Widens the lists the columns of `add_running_reason_columns` accept with `update`: a column's
/// check cannot change, so each is replaced by one that holds the same values.
pub(super) fn allow_update_reason(tx: &rusqlite::Transaction<'_>) -> rusqlite::Result<()> {
    let table: String = tx.query_row("SELECT sql FROM sqlite_schema WHERE type='table' AND name='tasks'", [], |row| row.get(0))?;
    if table.contains("'update'") {
        return Ok(());
    }
    tx.execute_batch("DROP TRIGGER running_task_reason_insert;
        DROP TRIGGER running_task_reason_update;
        ALTER TABLE tasks RENAME COLUMN running_reason TO running_reason_previous;
        ALTER TABLE tasks ADD COLUMN running_reason TEXT CHECK(running_reason IN('working','commands','disk','memory','turn','update','usage','provider_api','tasks','alondra_step','paused'));
        UPDATE tasks SET running_reason=running_reason_previous;
        ALTER TABLE tasks DROP COLUMN running_reason_previous;
        ALTER TABLE tasks RENAME COLUMN turn_held TO turn_held_previous;
        ALTER TABLE tasks ADD COLUMN turn_held TEXT CHECK(turn_held IN('slot','memory','disk','update'));
        UPDATE tasks SET turn_held=turn_held_previous;
        ALTER TABLE tasks DROP COLUMN turn_held_previous;")?;
    tx.execute_batch(RUNNING_REASON_TRIGGERS)
}
const RUNNING_REASON_TRIGGERS: &str = "CREATE TRIGGER running_task_reason_insert BEFORE INSERT ON tasks WHEN NEW.state='running' AND NEW.running_reason IS NULL BEGIN SELECT RAISE(ABORT,'a running task has no reason'); END;
        CREATE TRIGGER running_task_reason_update BEFORE UPDATE OF state,running_reason ON tasks WHEN NEW.state='running' AND NEW.running_reason IS NULL BEGIN SELECT RAISE(ABORT,'a running task has no reason'); END;";
#[cfg(test)]
mod running_reason_column_tests {
    #[test]
    fn rows_stored_before_the_reason_stay_and_a_new_running_row_needs_one() {
        let mut conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch("CREATE TABLE tasks(id TEXT PRIMARY KEY, state TEXT NOT NULL); INSERT INTO tasks VALUES('old','running');").unwrap();
        for _again in 0..2 {
            let tx = conn.transaction().unwrap();
            super::add_running_reason_columns(&tx).unwrap();
            tx.commit().unwrap();
        }
        let insert = |id: &str, state: &str, reason: Option<&str>| conn.execute("INSERT INTO tasks(id,state,running_reason) VALUES(?1,?2,?3)", rusqlite::params![id, state, reason]);
        assert!(insert("new", "running", None).is_err());
        assert!(insert("odd", "running", Some("sleeping")).is_err());
        assert!(insert("new", "running", Some("disk")).is_ok());
        assert!(insert("waiting", "not_started", None).is_ok());
        assert!(conn.execute("UPDATE tasks SET running_reason=NULL WHERE id='new'", []).is_err());
    }

    #[test]
    fn a_stored_task_keeps_its_reason_and_may_then_wait_for_an_update() {
        let mut conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch("CREATE TABLE tasks(id TEXT PRIMARY KEY, state TEXT NOT NULL);").unwrap();
        let tx = conn.transaction().unwrap();
        super::add_running_reason_columns(&tx).unwrap();
        tx.execute("INSERT INTO tasks(id,state,running_reason,turn_held) VALUES('old','running','disk','disk')", []).unwrap();
        for _again in 0..2 {
            super::allow_update_reason(&tx).unwrap();
        }
        tx.commit().unwrap();
        let stored = |id: &str| conn.query_row("SELECT running_reason,turn_held FROM tasks WHERE id=?1", [id],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))).unwrap();
        assert_eq!(stored("old"), ("disk".into(), "disk".into()));
        conn.execute("UPDATE tasks SET running_reason='update', turn_held='update' WHERE id='old'", []).unwrap();
        assert_eq!(stored("old"), ("update".into(), "update".into()));
        assert!(conn.execute("INSERT INTO tasks(id,state) VALUES('new','running')", []).is_err());
    }
}

/// The revision each task got its working slot at. A task stored before the column owns none until
/// its next step settles it.
pub(super) fn add_slot_column(tx: &rusqlite::Transaction<'_>) -> rusqlite::Result<()> {
    let present = tx.query_row("SELECT count(*) FROM pragma_table_info('tasks') WHERE name='slot_since'", [], |row| row.get::<_, i64>(0))? == 1;
    if !present {
        tx.execute_batch("ALTER TABLE tasks ADD COLUMN slot_since INTEGER CHECK(slot_since IS NULL OR slot_since BETWEEN 0 AND 9007199254740991)")?;
    }
    Ok(())
}

/// Merges authorized before the user could merge over an unanswered message of theirs overrode none.
pub(super) fn add_merge_override_column(tx: &rusqlite::Transaction<'_>) -> rusqlite::Result<()> {
    let present = tx.query_row("SELECT count(*) FROM pragma_table_info('merge_authorizations') WHERE name='despite_pending_message'", [], |row| row.get::<_, i64>(0))? == 1;
    if !present {
        tx.execute_batch("ALTER TABLE merge_authorizations ADD COLUMN despite_pending_message INTEGER NOT NULL DEFAULT 0 CHECK(despite_pending_message IN(0,1))")?;
    }
    Ok(())
}
pub(super) fn add_snooze_columns(tx: &rusqlite::Transaction<'_>) -> rusqlite::Result<()> {
    for (column, definition) in [
        ("snoozed_until", "INTEGER"),
        ("resurfaced_at_revision", "INTEGER CHECK(resurfaced_at_revision IS NULL OR resurfaced_at_revision BETWEEN 0 AND 9007199254740991)"),
    ] {
        let present = tx.query_row("SELECT count(*) FROM pragma_table_info('interactions') WHERE name=?1", [column], |row| row.get::<_, i64>(0))? == 1;
        if !present {
            tx.execute_batch(&format!("ALTER TABLE interactions ADD COLUMN {column} {definition}"))?;
        }
    }
    Ok(())
}
