// implements: failure-review/window
//! Where a period of setbacks starts and ends, and the earlier reviews of the schedule it belongs
//! to, both worked out from the runs Alondra already keeps.
use super::*;
use alondra_engine_ports::finished_work::Review;

const FIRST_PERIOD_MS: i64 = 30 * 24 * 60 * 60 * 1000;
const MAX_REVIEWS: usize = 20;

pub(super) struct Window {
    pub(super) from: i64,
    pub(super) to: i64,
    /// Only for a period worked out from a schedule.
    pub(super) reviews: Option<Vec<Review>>,
}

/// The run of a schedule that made a task.
struct Run {
    schedule: String,
    started: i64,
    project: Option<String>,
}

struct Earlier {
    task: String,
    title: String,
    started: i64,
    state: String,
    unsent: bool,
}

fn moment(domain: &Connection, written: &str) -> Result<i64, DomainError> {
    let read: Result<Option<i64>> = domain.query_row(
        "SELECT CASE WHEN strftime('%Y-%m-%dT%H:%M:%SZ',?1)=?1 THEN cast(strftime('%s',?1) AS INTEGER)*1000 END", [written], |row| row.get(0)).map_err(Into::into);
    read.map_err(|error| unavailable(&error))?.ok_or_else(|| invalid("Write since and until as 2026-12-07T09:00:00Z"))
}

fn run_of(domain: &Connection, task: &str) -> Result<Option<Run>> {
    Ok(domain.query_row(
        "SELECT schedule_id,claimed_at,json_extract(definition_snapshot,'$.project') FROM schedule_runs WHERE task_id=?1 AND claimed_at IS NOT NULL",
        [task], |row| Ok(Run { schedule: row.get(0)?, started: row.get(1)?, project: row.get(2)? })).optional()?)
}

/// The runs of the same schedule and project before `run` that made a task, the newest first.
fn earlier(domain: &Connection, run: &Run) -> Result<Vec<Earlier>> {
    let mut query = domain.prepare(
        "SELECT t.id,t.title,u.claimed_at,t.state,u.state IN('failed','interrupted'),json_extract(u.definition_snapshot,'$.project')
         FROM schedule_runs u JOIN tasks t ON t.id=u.task_id
         WHERE u.schedule_id=?1 AND u.claimed_at<?2 ORDER BY u.claimed_at DESC,u.id")?;
    let rows = query.query_map(params![run.schedule, run.started], |row| {
        let earlier = Earlier { task: row.get(0)?, title: row.get(1)?, started: row.get(2)?, state: row.get(3)?, unsent: row.get(4)? };
        Ok((earlier, row.get::<_, Option<String>>(5)?))
    })?.collect::<rusqlite::Result<Vec<_>>>()?;
    let project = run.project.as_deref().map(project_key);
    Ok(rows.into_iter().filter(|(_, of)| of.as_deref().map(project_key) == project).map(|(earlier, _)| earlier).collect())
}

fn review(domain: &Connection, earlier: Earlier) -> Result<Review> {
    let ended = matches!(earlier.state.as_str(), "done" | "cancelled");
    let mut reference = None;
    if ended {
        let delivery = load_cards(domain, CardsOf::Task(&earlier.task))?.into_iter().map(|(_, card)| card)
            .filter(|card| !card.withdrawn && card.system_card.is_none() && matches!(card.payload, InteractionPayload::Delivery { .. }))
            .max_by_key(|card| card.order);
        reference = delivery.map(|card| format!("delivery:{}", card.id));
    }
    Ok(Review {
        date: utc(domain, earlier.started)?,
        state: if ended { earlier.state } else { "open".into() },
        pull_requests: pull_requests(domain, Origin::Task, &earlier.task)?,
        task: Named { id: earlier.task, title: earlier.title },
        reference,
    })
}

fn scheduled(domain: &Connection, task: &str, within_reach: &Reach) -> Result<Option<(Run, i64, Vec<Review>)>> {
    let Some(run) = run_of(domain, task)?.filter(|run| within(within_reach, run.project.as_deref())) else { return Ok(None) };
    let earlier = earlier(domain, &run)?;
    let from = earlier.iter().find(|earlier| !earlier.unsent && earlier.state != "cancelled").map_or(run.started - FIRST_PERIOD_MS, |earlier| earlier.started);
    let reviews = earlier.into_iter().take(MAX_REVIEWS).map(|earlier| review(domain, earlier)).collect::<Result<_>>()?;
    Ok(Some((run, from, reviews)))
}

pub(super) fn of(domain: &Connection, search: &SetbackSearch) -> Result<Window, DomainError> {
    let since = search.since.as_deref().map(|since| moment(domain, since)).transpose()?;
    let until = search.until.as_deref().map(|until| moment(domain, until)).transpose()?;
    let (from, to, reviews) = match since {
        Some(since) => (since, until.unwrap_or(search.now), None),
        None => {
            let found = match &search.task {
                Some(task) => scheduled(domain, task, &search.reach).map_err(|error| unavailable(&error))?,
                None => None,
            };
            let (run, from, reviews) = found.ok_or_else(|| invalid("Say since when, as 2026-12-07T09:00:00Z"))?;
            (from, until.unwrap_or(run.started), Some(reviews))
        }
    };
    if from >= to {
        return Err(invalid("since must be earlier than until"));
    }
    Ok(Window { from, to, reviews })
}
