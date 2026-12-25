// implements: metrics-report
//! What the Metrics screen and `/metrics` sum: every ended task's own row, the weeks older ones
//! were added into, what sessions without a task spent by day, and the daemon's releases.
use super::DomainStore;
use alondra_core::Millis;
use alondra_core::metrics::fold::{Outcome, ValidationCounts};
use alondra_core::metrics::report::{AnswerRow, DayRow, MetricsInputs, Release, SessionSteps, Spend, Sums, TaskRow, Tokens, WeekRow, day_millis};
use anyhow::Result;
use rusqlite::{OptionalExtension, Row};

const TASKS: &str = "SELECT m.project,m.model,m.effort,m.approach,m.outcome,m.started_at,m.finished_at,m.clean,m.change_rounds,
  m.reviewer_rounds,m.interventions,m.reopened,m.relaunched,m.work_ms,m.waiting_user_ms,m.queued_ms,m.blocked_ms,m.sessions,m.steps,
  m.subagent_steps,m.looks,m.polls,m.pr_merged,m.pr_lines,m.measured,u.cost,u.costed,u.input,u.output,u.cache_read,u.cache_write,m.provider,m.kind,
  m.validation_rounds,m.sent_back,m.sent_back_failing_suite,m.scenarios_failed_twice,m.validator_steps,m.session_steps,{MAIN_MODEL},u.estimated
 FROM task_metrics m LEFT JOIN (SELECT task_id,sum(coalesce(cost_micros+ifnull(estimate_micros,0),estimate_micros)) cost,
  count(coalesce(cost_micros,estimate_micros)) costed,sum(estimate_micros) estimated,sum(input) input,sum(output) output,
  sum(cache_read) cache_read,sum(cache_write) cache_write FROM task_model_usage GROUP BY task_id) u ON u.task_id=m.task_id
 ORDER BY m.finished_at";

const WEEKS: &str = "SELECT week,project,model,effort,approach,tasks,done,clean,change_rounds,reviewer_rounds,interventions,reopened,
  relaunched,work_ms,waiting_user_ms,queued_ms,blocked_ms,measured,sessions,steps,subagent_steps,looks,polls,merged_prs,pr_lines,
  lined_prs,cost_micros+estimated_micros,costed+estimated_costed,merged_cost_micros+estimated_merged_micros,lined_cost_micros+estimated_lined_micros,input,output,cache_read,cache_write,validation_known,validated,sent_back,
  sent_back_failing_suite,scenarios_failed_twice,merged_measured,merged_tokens,validator_steps,stepped_rounds,stepped_sessions,long_sessions,estimated_micros
 FROM metric_weeks ORDER BY week";

/// The days of sessions without a task: the tasks' own spend in `usage_days` is already in their
/// weeks.
const DAYS: &str = "SELECT day,model,sum(cost_micros+ifnull(estimate_micros,0)),
  sum(CASE WHEN costed=0 AND estimate_micros IS NOT NULL THEN max(sessions,1) ELSE costed END),
  sum(sessions),sum(input),sum(output),sum(cache_read),sum(cache_write),sum(ifnull(estimate_micros,0))
 FROM usage_days WHERE role IN('orchestrator','unattributed') GROUP BY day,model ORDER BY day,model";

fn task(r: &Row<'_>) -> rusqlite::Result<TaskRow> {
    let measured: bool = r.get(24)?;
    let costed: Option<i64> = r.get(26)?;
    let spend = measured.then(|| -> rusqlite::Result<Spend> {
        Ok(Spend {
            cost_micros: if costed.unwrap_or(0) > 0 { r.get(25)? } else { None },
            estimated_micros: r.get::<_, Option<i64>>(40)?.unwrap_or(0),
            tokens: Tokens {
                input: r.get::<_, Option<i64>>(27)?.unwrap_or(0),
                output: r.get::<_, Option<i64>>(28)?.unwrap_or(0),
                cache_read: r.get::<_, Option<i64>>(29)?.unwrap_or(0),
                cache_write: r.get::<_, Option<i64>>(30)?.unwrap_or(0),
            },
        })
    }).transpose()?;
    let counted = |index: usize| r.get::<_, Option<i64>>(index).map(Option::unwrap_or_default);
    let validation = r.get::<_, Option<i64>>(33)?.map(|rounds| -> rusqlite::Result<ValidationCounts> {
        Ok(ValidationCounts { rounds, sent_back: counted(34)?, sent_back_failing_suite: counted(35)?, scenarios_failed_twice: counted(36)? })
    }).transpose()?;
    let session_steps = r.get::<_, Option<String>>(38)?
        .and_then(|text| serde_json::from_str::<Vec<(Millis, i64)>>(&text).ok())
        .unwrap_or_default().into_iter().map(|(ended_at, steps)| SessionSteps { ended_at, steps }).collect();
    Ok(TaskRow {
        project: r.get(0)?,
        model: r.get(1)?,
        version: r.get(39)?,
        effort: r.get(2)?,
        approach: r.get(3)?,
        provider: r.get(31)?,
        kind: r.get(32)?,
        outcome: if r.get::<_, String>(4)? == "done" { Outcome::Done } else { Outcome::Cancelled },
        started_at: r.get(5)?,
        finished_at: r.get(6)?,
        clean: r.get(7)?,
        change_rounds: r.get(8)?,
        reviewer_rounds: r.get(9)?,
        interventions: r.get(10)?,
        reopened: r.get(11)?,
        relaunched: r.get(12)?,
        work_ms: r.get(13)?,
        waiting_user_ms: r.get(14)?,
        queued_ms: r.get(15)?,
        blocked_ms: r.get(16)?,
        sessions: r.get(17)?,
        steps: r.get(18)?,
        subagent_steps: r.get(19)?,
        looks: r.get(20)?,
        polls: r.get(21)?,
        pr_merged: r.get(22)?,
        pr_lines: r.get(23)?,
        spend,
        validation,
        validator_steps: r.get(37)?,
        session_steps,
    })
}

fn week(r: &Row<'_>) -> rusqlite::Result<Option<WeekRow>> {
    let sums = Sums {
        tasks: r.get(5)?,
        done: r.get(6)?,
        clean: r.get(7)?,
        change_rounds: r.get(8)?,
        reviewer_rounds: r.get(9)?,
        interventions: r.get(10)?,
        reopened: r.get(11)?,
        relaunched: r.get(12)?,
        work_ms: r.get(13)?,
        waiting_user_ms: r.get(14)?,
        queued_ms: r.get(15)?,
        blocked_ms: r.get(16)?,
        measured: r.get(17)?,
        sessions: r.get(18)?,
        steps: r.get(19)?,
        subagent_steps: r.get(20)?,
        looks: r.get(21)?,
        polls: r.get(22)?,
        merged_prs: r.get(23)?,
        pr_lines: r.get(24)?,
        lined_prs: r.get(25)?,
        cost_micros: r.get(26)?,
        costed: r.get(27)?,
        merged_cost_micros: r.get(28)?,
        lined_cost_micros: r.get(29)?,
        tokens: Tokens { input: r.get(30)?, output: r.get(31)?, cache_read: r.get(32)?, cache_write: r.get(33)? },
        validation_known: r.get(34)?,
        validated: r.get(35)?,
        sent_back: r.get(36)?,
        sent_back_failing_suite: r.get(37)?,
        scenarios_failed_twice: r.get(38)?,
        merged_measured: r.get(39)?,
        merged_tokens: r.get(40)?,
        validator_steps: r.get(41)?,
        stepped_rounds: r.get(42)?,
        stepped_sessions: r.get(43)?,
        long_sessions: r.get(44)?,
        estimated_cost_micros: r.get(45)?,
    };
    let (project, model, effort, approach) = (r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?);
    Ok(day_millis(&r.get::<_, String>(0)?).map(|week| WeekRow { week, project, model, effort, approach, sums }))
}

fn day(r: &Row<'_>) -> rusqlite::Result<Option<DayRow>> {
    Ok(day_millis(&r.get::<_, String>(0)?).map(|day| -> rusqlite::Result<DayRow> {
        Ok(DayRow {
            day,
            model: r.get(1)?,
            cost_micros: r.get(2)?,
            estimated_micros: r.get(9)?,
            costed: r.get(3)?,
            sessions: r.get(4)?,
            tokens: Tokens { input: r.get(5)?, output: r.get(6)?, cache_read: r.get(7)?, cache_write: r.get(8)? },
        })
    }).transpose()?)
}

impl DomainStore {
    /// Everything a metrics report sums, as the store holds it now. Tasks that ended since the last
    /// fold are not in it yet: fold them first.
    pub fn metrics_inputs(&self, now: Millis) -> Result<MetricsInputs> {
        let tasks = self.conn.prepare(&TASKS.replace("{MAIN_MODEL}", super::metrics_fold::MAIN_MODEL))?.query_map([], task)?.collect::<rusqlite::Result<_>>()?;
        let weeks = self.conn.prepare(WEEKS)?.query_map([], week)?.filter_map(Result::transpose).collect::<rusqlite::Result<_>>()?;
        let days = self.conn.prepare(DAYS)?.query_map([], day)?.filter_map(Result::transpose).collect::<rusqlite::Result<_>>()?;
        let releases = self.conn.prepare("SELECT version,first_seen_at FROM daemon_releases ORDER BY first_seen_at,version")?
            .query_map([], |r| Ok(Release { version: r.get(0)?, first_seen_at: r.get(1)? }))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(MetricsInputs { now, tasks, weeks, days, releases, sdd_records: self.sdd_records()?, answers: self.answers()? })
    }

    fn answers(&self) -> Result<Vec<AnswerRow>> {
        let rows: Vec<(String, AnswerRow)> = self.conn.prepare("SELECT task_id,answered_at,started_at,written,read FROM task_answers ORDER BY answered_at,card_id")?
            .query_map([], |r| Ok((r.get(0)?, AnswerRow { project: None, answered_at: r.get(1)?, started_at: r.get(2)?, written: r.get(3)?, read: r.get(4)? })))?
            .collect::<rusqlite::Result<_>>()?;
        rows.into_iter().map(|(task, row)| {
            let project = super::metrics_fold::project(&self.conn, &task).optional()?.flatten();
            Ok(AnswerRow { project, ..row })
        }).collect()
    }
}
