// implements: sdd-record
//! The lasting record of each ended task: what its specs, stages, models and cost were and how it
//! ended. It lives outside `retention.rs`, so no pruning reaches it.
use alondra_core::Millis;
use alondra_core::metrics::report::Tokens;
use alondra_core::metrics::sdd::{ModelCost, SddRecord, SpecsLevel, StageEntry};
use alondra_domain_model::{AmendmentState, ExecutionRole, Feedback, RoundState, TaskSpecs, TaskStages, TaskValidation, TrialState, ValidationState};
use rusqlite::{Connection, OptionalExtension, params};
use std::collections::BTreeMap;

pub(super) const SCHEMA: &str = include_str!("sdd_record.sql");
const SINGLE: &str = "single";

#[derive(Default)]
struct Usage {
    session: String,
    model: String,
    provider: String,
    cost_micros: Option<i64>,
    tokens: [i64; 4],
}

/// What one execution of the task is known by: its agent, its role and the model it was given.
struct Run {
    agent: String,
    role: String,
    model: Option<String>,
}

/// Everything the record is made from, as the store holds it.
#[derive(Default)]
pub(super) struct Facts {
    history: Vec<(Millis, String)>,
    revision: i64,
    changes_by_user: i64,
    changes_by_reviewer: i64,
    specs: Option<TaskSpecs>,
    stages: Option<TaskStages>,
    validation: Option<TaskValidation>,
    chosen: Vec<(String, Option<String>, Option<String>)>,
    usage: Vec<Usage>,
    folded_usage: Vec<(String, Option<i64>)>,
}

/// The family a model name stands for: `claude-sonnet-5-5` and `claude/sonnet` are both `sonnet`.
pub(super) fn family(name: &str) -> String {
    let last = name.rsplit('/').next().unwrap_or(name);
    match last.strip_prefix("claude-") {
        Some(rest) => rest.split('-').next().unwrap_or(rest).to_owned(),
        None => last.to_owned(),
    }
}

fn terminal(state: &str) -> bool {
    matches!(state, "done" | "cancelled")
}

/// The sum of `costs`; empty when there are none or any of them is unknown, never a partial sum.
fn sum_costs(costs: impl Iterator<Item = Option<i64>>) -> Option<i64> {
    let costs: Option<Vec<i64>> = costs.collect();
    costs.filter(|costs| !costs.is_empty()).map(|costs| costs.iter().sum())
}

fn cost_per_model(costs: impl Iterator<Item = (String, Option<i64>)>) -> Vec<ModelCost> {
    let mut by_model: BTreeMap<String, Vec<Option<i64>>> = BTreeMap::new();
    for (model, cost) in costs {
        by_model.entry(model).or_default().push(cost);
    }
    by_model.into_iter().map(|(model, costs)| ModelCost { model, cost_micros: sum_costs(costs.into_iter()) }).collect()
}

fn json<T: serde::de::DeserializeOwned>(c: &Connection, sql: &str, task: &str) -> rusqlite::Result<Option<T>> {
    let text: Option<String> = c.query_row(sql, [task], |row| row.get(0)).optional()?;
    Ok(text.and_then(|text| serde_json::from_str(&text).ok()))
}

fn facts(c: &Connection, task: &str) -> rusqlite::Result<Facts> {
    let mut facts = Facts::default();
    let mut statement = c.prepare("SELECT a.at,h.state,h.revision FROM task_history h JOIN command_audit a USING(revision) WHERE h.task_id=?1 ORDER BY h.revision")?;
    for row in statement.query_map([task], |row| Ok((row.get::<_, Millis>(0)?, row.get::<_, String>(1)?, row.get::<_, i64>(2)?)))? {
        let (at, state, revision) = row?;
        facts.history.push((at, state));
        facts.revision = revision;
    }
    let mut statement = c.prepare(
        "SELECT f.user_id=?2 FROM delivery_feedback f JOIN interactions i ON i.id=f.interaction_id WHERE i.task_id=?1 AND f.instruction='changes'",
    )?;
    for by_reviewer in statement.query_map(params![task, Feedback::ALONDRA], |row| row.get::<_, bool>(0))? {
        if by_reviewer? { facts.changes_by_reviewer += 1 } else { facts.changes_by_user += 1 }
    }
    facts.specs = json(c, "SELECT specs FROM task_specs WHERE task_id=?1", task)?;
    facts.stages = json(c, "SELECT stages FROM task_stages WHERE task_id=?1", task)?;
    facts.validation = json(c, "SELECT validation FROM task_validations WHERE task_id=?1", task)?;
    let mut statement = c.prepare("SELECT agent_id,model,effort FROM model_decisions WHERE task_id=?1 AND agent_id IS NOT NULL ORDER BY at,id")?;
    facts.chosen = statement.query_map([task], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?.collect::<rusqlite::Result<_>>()?;
    let mut statement = c.prepare("SELECT session_id,model,provider,cost_micros,input,output,cache_read,cache_write FROM usage_sessions WHERE task_id=?1 ORDER BY session_id,model")?;
    facts.usage = statement.query_map([task], |row| Ok(Usage {
        session: row.get(0)?, model: row.get(1)?, provider: row.get(2)?, cost_micros: row.get(3)?,
        tokens: [row.get(4)?, row.get(5)?, row.get(6)?, row.get(7)?],
    }))?.collect::<rusqlite::Result<_>>()?;
    let mut statement = c.prepare("SELECT model,cost_micros FROM task_model_usage WHERE task_id=?1 ORDER BY model")?;
    facts.folded_usage = statement.query_map([task], |row| Ok((row.get(0)?, row.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
    Ok(facts)
}

fn specs_level(specs: Option<&TaskSpecs>) -> SpecsLevel {
    use alondra_domain_model::SpecLevel;
    match specs.and_then(|specs| specs.approved.as_ref()).map(|approved| approved.level) {
        None => SpecsLevel::NoSpecs,
        Some(SpecLevel::None) => SpecsLevel::None,
        Some(SpecLevel::Light) => SpecsLevel::Light,
        Some(SpecLevel::Full) => SpecsLevel::Full,
    }
}

/// How many validations the rounds before the first delivery found unmet.
fn unmet_before_delivery(validation: &TaskValidation) -> i64 {
    let mut rounds: Vec<_> = validation.rounds.iter().collect();
    rounds.sort_by_key(|round| round.number);
    rounds.iter().take_while(|round| round.state != RoundState::Delivered)
        .flat_map(|round| &round.items).filter(|item| item.state == ValidationState::Unmet).count() as i64
}

fn runs_of(facts: &Facts) -> Vec<Run> {
    let model_of = |agent: &str, own: Option<String>| facts.chosen.iter().rev().find(|(chosen, model, _)| chosen == agent && model.is_some()).and_then(|(_, model, _)| model.clone()).or(own);
    let from_usage = |agent: &str| facts.usage.iter().filter(|usage| usage.session == agent).max_by_key(|usage| usage.cost_micros.unwrap_or(0)).map(|usage| usage.model.clone());
    let staged = facts.stages.as_ref().filter(|stages| stages.staged);
    let Some(stages) = staged else {
        let agents: Vec<String> = facts.usage.iter().map(|usage| usage.session.clone()).fold(vec![], |mut agents, session| { if !agents.contains(&session) { agents.push(session) } agents });
        return agents.into_iter().map(|agent| Run { model: model_of(&agent, None).or_else(|| from_usage(&agent)), agent, role: SINGLE.into() }).collect();
    };
    stages.runs.iter().map(|run| {
        let agent = run.agent.0.clone();
        let own = run.model.as_ref().map(|model| model.model.clone());
        Run { model: model_of(&agent, own).or_else(|| from_usage(&agent)), agent, role: run.role.map_or(SINGLE, ExecutionRole::as_str).into() }
    }).collect()
}

/// The entry of a task without stages whose per-session usage is gone: only the models it spent on are known.
fn unmeasured_single(facts: &Facts) -> StageEntry {
    let models: Vec<String> = facts.folded_usage.iter().map(|(model, _)| family(model)).collect::<std::collections::BTreeSet<_>>().into_iter().collect();
    let model = match models.len() {
        0 => None,
        1 => models.into_iter().next(),
        _ => Some(StageEntry::MIXED.to_owned()),
    };
    StageEntry { role: SINGLE.into(), model, effort: None, provider: None, runs: 0, tokens: None, cost_micros: None, models: vec![] }
}

fn stage_entries(facts: &Facts) -> Vec<StageEntry> {
    let runs = runs_of(facts);
    if runs.is_empty() {
        return vec![unmeasured_single(facts)];
    }
    let mut roles: Vec<&str> = ExecutionRole::ALL.iter().map(|role| role.as_str()).chain([SINGLE]).collect();
    roles.retain(|role| runs.iter().any(|run| run.role == *role));
    roles.into_iter().map(|role| {
        let members: Vec<&Run> = runs.iter().filter(|run| run.role == role).collect();
        let usage: Vec<&Usage> = facts.usage.iter().filter(|usage| members.iter().any(|run| run.agent == usage.session)).collect();
        let models = cost_per_model(members.iter().map(|run| (
            run.model.as_deref().map(family).unwrap_or_else(|| "unknown".into()),
            sum_costs(facts.usage.iter().filter(|usage| usage.session == run.agent).map(|usage| usage.cost_micros)),
        )));
        let model = match models.len() {
            1 => Some(models[0].model.clone()),
            _ => Some(StageEntry::MIXED.to_owned()),
        };
        let effort = members.iter().rev().find_map(|run| facts.chosen.iter().rev().find(|(agent, _, effort)| *agent == run.agent && effort.is_some()).and_then(|(_, _, effort)| effort.clone()));
        let tokens = (!usage.is_empty()).then(|| usage.iter().fold(Tokens::default(), |total, usage| Tokens {
            input: total.input + usage.tokens[0], output: total.output + usage.tokens[1],
            cache_read: total.cache_read + usage.tokens[2], cache_write: total.cache_write + usage.tokens[3],
        }));
        StageEntry {
            role: role.to_owned(), model, effort, provider: usage.first().map(|usage| usage.provider.clone()), runs: members.len() as i64,
            tokens, cost_micros: sum_costs(usage.iter().map(|usage| usage.cost_micros)),
            models,
        }
    }).collect()
}

/// The record of the task `facts` describe; none while its history does not end it.
pub(super) fn build(task: &str, facts: &Facts) -> Option<SddRecord> {
    let (done_at, outcome) = facts.history.last().filter(|(_, state)| terminal(state)).map(|(at, state)| (*at, state.clone()))?;
    let created_at = facts.history.first()?.0;
    let first_delivery_at = facts.history.iter().find(|(_, state)| state == "for_your_review").map(|(at, _)| *at);
    let (usage_costs, by_model): (Option<i64>, Vec<ModelCost>) = if facts.usage.is_empty() {
        (sum_costs(facts.folded_usage.iter().map(|(_, cost)| *cost)), cost_per_model(facts.folded_usage.iter().map(|(model, cost)| (family(model), *cost))))
    } else {
        (sum_costs(facts.usage.iter().map(|usage| usage.cost_micros)), cost_per_model(facts.usage.iter().map(|usage| (family(&usage.model), usage.cost_micros))))
    };
    let amendments = facts.specs.as_ref().map(|specs| &specs.amendments[..]).unwrap_or_default();
    Some(SddRecord {
        task_id: task.to_owned(),
        outcome,
        specs: specs_level(facts.specs.as_ref()),
        staged: facts.stages.as_ref().is_some_and(|stages| stages.staged),
        created_at,
        first_delivery_at,
        done_at,
        minutes_to_delivery: first_delivery_at.map(|at| SddRecord::minutes_between(created_at, at)),
        minutes_to_done: SddRecord::minutes_between(created_at, done_at),
        validation_rounds: facts.validation.as_ref().map_or(0, |validation| validation.rounds.len() as i64),
        unmet_before_delivery: facts.validation.as_ref().map_or(0, unmet_before_delivery),
        amendments_requested: amendments.len() as i64,
        amendments_approved: amendments.iter().filter(|amendment| amendment.state == AmendmentState::Approved).count() as i64,
        delivery_rejections: facts.changes_by_user,
        reviewer_changes: facts.changes_by_reviewer,
        reopened: facts.history.windows(2).filter(|pair| terminal(&pair[0].1) && !terminal(&pair[1].1)).count() as i64,
        fixes: 0,
        cost_micros: usage_costs,
        cost_by_model: by_model,
        stages: stage_entries(facts),
        trial_arm: facts.stages.as_ref().and_then(|stages| stages.trial_arm.as_ref()).map(|arm| arm.model.clone()),
    })
}

/// Keeps the domain's implementer trial when it changed.
pub(super) fn write_trial(c: &Connection, before: Option<&TrialState>, after: Option<&TrialState>) -> anyhow::Result<()> {
    if before == after {
        return Ok(());
    }
    match after {
        Some(trial) => c.execute("INSERT INTO implementer_trial(singleton,state) VALUES(1,?1) ON CONFLICT(singleton) DO UPDATE SET state=excluded.state",
            params![serde_json::to_string(trial)?])?,
        None => c.execute("DELETE FROM implementer_trial", [])?,
    };
    Ok(())
}

pub(super) fn read_trial(c: &Connection) -> anyhow::Result<Option<TrialState>> {
    let stored: bool = c.query_row("SELECT count(*) FROM sqlite_schema WHERE type='table' AND name='implementer_trial'", [], |r| r.get::<_, i64>(0))? == 1;
    if !stored {
        return Ok(None);
    }
    let state: Option<String> = c.query_row("SELECT state FROM implementer_trial WHERE singleton=1", [], |r| r.get(0)).optional()?;
    Ok(state.map(|state| serde_json::from_str(&state)).transpose()?)
}

/// What the record states about spend once sessions it was counted from are gone: the figures
/// that would be partial are left empty.
fn without_partial_spend(record: &mut SddRecord) {
    record.cost_micros = None;
    for model in &mut record.cost_by_model {
        model.cost_micros = None;
    }
    for stage in &mut record.stages {
        stage.cost_micros = None;
        stage.tokens = None;
        for model in &mut stage.models {
            model.cost_micros = None;
        }
    }
}

/// Writes the record of an ended task, or updates it when the task ended again. The costs a
/// record already holds stay when the usage they came from is gone; when only part of it is
/// gone, the costs are left empty rather than partial.
pub(super) fn write(c: &Connection, task: &str) -> rusqlite::Result<bool> {
    let facts = facts(c, task)?;
    let Some(mut record) = build(task, &facts) else { return Ok(false) };
    let previous: Option<(Vec<String>, bool)> = c.query_row("SELECT costed_sessions,stages<>'[]' FROM sdd_records WHERE task_id=?1", [task], |row| {
        Ok((serde_json::from_str(&row.get::<_, String>(0)?).unwrap_or_default(), row.get(1)?))
    }).optional()?;
    let mut sessions: Vec<String> = facts.usage.iter().map(|usage| usage.session.clone()).collect();
    sessions.dedup();
    let (previous_sessions, had_stages) = previous.unwrap_or_default();
    let kept_costs = facts.usage.is_empty() && had_stages;
    if kept_costs {
        sessions = previous_sessions;
    } else if !previous_sessions.iter().all(|session| sessions.contains(session)) {
        without_partial_spend(&mut record);
    }
    let (by_model, stages, sessions) = (serde_json::to_string(&record.cost_by_model), serde_json::to_string(&record.stages), serde_json::to_string(&sessions));
    let costs_sql = if kept_costs { "cost_micros=cost_micros,cost_by_model=cost_by_model,stages=stages,costed_sessions=costed_sessions" } else { "cost_micros=excluded.cost_micros,cost_by_model=excluded.cost_by_model,stages=excluded.stages,costed_sessions=excluded.costed_sessions" };
    c.execute(
        &format!(
            "INSERT INTO sdd_records(task_id,outcome,specs,staged,created_at,first_delivery_at,done_at,validation_rounds,unmet_before_delivery,
              amendments_requested,amendments_approved,delivery_rejections,reviewer_changes,reopened,cost_micros,cost_by_model,stages,folded_revision,costed_sessions,trial_arm)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20)
             ON CONFLICT(task_id) DO UPDATE SET outcome=excluded.outcome,trial_arm=excluded.trial_arm,specs=excluded.specs,staged=excluded.staged,created_at=excluded.created_at,
              first_delivery_at=excluded.first_delivery_at,done_at=excluded.done_at,validation_rounds=excluded.validation_rounds,
              unmet_before_delivery=excluded.unmet_before_delivery,amendments_requested=excluded.amendments_requested,
              amendments_approved=excluded.amendments_approved,delivery_rejections=excluded.delivery_rejections,
              reviewer_changes=excluded.reviewer_changes,reopened=excluded.reopened,folded_revision=excluded.folded_revision,{costs_sql}"
        ),
        params![
            task, record.outcome, record.specs.as_str(), record.staged, record.created_at, record.first_delivery_at, record.done_at,
            record.validation_rounds, record.unmet_before_delivery, record.amendments_requested, record.amendments_approved,
            record.delivery_rejections, record.reviewer_changes, record.reopened, record.cost_micros,
            by_model.unwrap_or_default(), stages.unwrap_or_default(), facts.revision, sessions.unwrap_or_default(), record.trial_arm,
        ],
    )?;
    Ok(true)
}

/// Writes the records of up to `limit` ended tasks that have none or whose history moved on since.
pub(super) fn write_pending(c: &Connection, limit: usize) -> rusqlite::Result<usize> {
    let tasks: Vec<String> = {
        let mut statement = c.prepare(
            "WITH last AS(SELECT task_id,max(revision) revision FROM task_history GROUP BY task_id)
             SELECT t.id FROM tasks t JOIN last l ON l.task_id=t.id LEFT JOIN sdd_records r ON r.task_id=t.id
             WHERE t.state IN('done','cancelled') AND (r.task_id IS NULL OR r.folded_revision<l.revision) ORDER BY t.id LIMIT ?1",
        )?;
        statement.query_map([limit as i64], |row| row.get(0))?.collect::<rusqlite::Result<_>>()?
    };
    let mut written = 0;
    for task in &tasks {
        written += usize::from(write(c, task)?);
    }
    Ok(written)
}

pub(super) fn read_all(c: &Connection) -> rusqlite::Result<Vec<SddRecord>> {
    let mut statement = c.prepare(
        "SELECT task_id,outcome,specs,staged,created_at,first_delivery_at,done_at,validation_rounds,unmet_before_delivery,amendments_requested,
          amendments_approved,delivery_rejections,reviewer_changes,reopened,fixes,cost_micros,cost_by_model,stages,trial_arm FROM sdd_records ORDER BY done_at,task_id",
    )?;
    let rows = statement.query_map([], |row| {
        let specs: String = row.get(2)?;
        let (created_at, first_delivery_at, done_at): (Millis, Option<Millis>, Millis) = (row.get(4)?, row.get(5)?, row.get(6)?);
        let (by_model, stages): (String, String) = (row.get(16)?, row.get(17)?);
        Ok(SddRecord {
            task_id: row.get(0)?,
            outcome: row.get(1)?,
            specs: SpecsLevel::ALL.into_iter().find(|level| level.as_str() == specs).unwrap_or(SpecsLevel::NoSpecs),
            staged: row.get(3)?,
            created_at,
            first_delivery_at,
            done_at,
            minutes_to_delivery: first_delivery_at.map(|at| SddRecord::minutes_between(created_at, at)),
            minutes_to_done: SddRecord::minutes_between(created_at, done_at),
            validation_rounds: row.get(7)?,
            unmet_before_delivery: row.get(8)?,
            amendments_requested: row.get(9)?,
            amendments_approved: row.get(10)?,
            delivery_rejections: row.get(11)?,
            reviewer_changes: row.get(12)?,
            reopened: row.get(13)?,
            fixes: row.get(14)?,
            cost_micros: row.get(15)?,
            cost_by_model: serde_json::from_str(&by_model).unwrap_or_default(),
            stages: serde_json::from_str(&stages).unwrap_or_default(),
            trial_arm: row.get(18)?,
        })
    })?;
    rows.collect()
}

impl super::DomainStore {
    /// The record of every ended task.
    pub fn sdd_records(&self) -> anyhow::Result<Vec<SddRecord>> {
        Ok(read_all(&self.conn)?)
    }
}

#[cfg(test)]
#[path = "sdd_record_tests.rs"]
mod tests;
