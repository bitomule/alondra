use super::*;
use crate::domain_store::metrics_fold::tests::{done_task, insert_task, spend, steps, usage};
use crate::domain_store::testing::Fixture;
use alondra_core::metrics::Role;
use alondra_core::metrics::report::{Metric, Query, report};

const DAY_MS: Millis = 24 * 60 * 60 * 1_000;

#[test]
fn reading_the_metrics_folds_the_tasks_that_ended_since_the_last_fold() {
    let fixture = Fixture::new();
    drop(done_task(&fixture));
    let runtime = crate::domain_runtime::DomainRuntime::open_unwired_at(&fixture.0, &fixture.path()).unwrap();
    let inputs = runtime.metrics_inputs(10 * DAY_MS).unwrap();
    assert_eq!(inputs.tasks.len(), 1, "task-1 ended and was never folded");
    let task = &inputs.tasks[0];
    assert_eq!((task.model.as_deref(), task.effort.as_deref(), task.change_rounds, task.clean), (Some("sonnet"), Some("medium"), 1, false));
    let spend = task.spend.unwrap();
    assert_eq!(spend.cost_micros, Some(2_100_000), "both models its session spent on");
    assert_eq!(spend.tokens.input, 1_200);
}

#[test]
fn the_inputs_hold_tasks_weeks_spend_without_a_task_and_releases() {
    let fixture = Fixture::new();
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    let now = 20_752 * DAY_MS;
    insert_task(&store, "t-recent", now - DAY_MS, "opus", true, Some(300), Some(5_000_000));
    insert_task(&store, "t-unpriced", now - 2 * DAY_MS, "codex", false, None, None);
    insert_task(&store, "t-old", now - 100 * DAY_MS, "opus", true, Some(100), Some(1_000_000));
    let tx = store.conn.transaction().unwrap();
    crate::domain_store::metrics_fold::tasks_into_weeks(&tx, now, 10).unwrap();
    tx.commit().unwrap();
    spend(&mut store, "orchestrator-1", None, Role::Orchestrator, &[usage("claude-opus-5-5", Some(700_000), 1_000)], steps(3, 1), now - DAY_MS);
    store.record_release("0.3.5", now - 3 * DAY_MS).unwrap();
    let inputs = store.metrics_inputs(now).unwrap();
    assert_eq!(inputs.tasks.iter().map(|t| (t.model.as_deref(), t.spend.and_then(|s| s.cost_micros))).collect::<Vec<_>>(),
        [(Some("codex"), None), (Some("opus"), Some(5_000_000))], "an unpriced task's cost stays unknown");
    assert_eq!(inputs.weeks.len(), 1);
    assert_eq!((inputs.weeks[0].model.as_str(), inputs.weeks[0].sums.tasks, inputs.weeks[0].sums.cost_micros), ("claude-opus-5-5", 1, 1_000_000));
    assert_eq!(inputs.days.iter().map(|d| (d.model.as_str(), d.cost_micros, d.sessions)).collect::<Vec<_>>(),
        [("claude-opus-5-5", 700_000, 1)], "the old task's spend by day is already in its week");
    assert_eq!(inputs.releases.iter().map(|r| r.version.as_str()).collect::<Vec<_>>(), ["0.3.5"]);
    let all = report(&inputs, &Query::parse("period=all").unwrap());
    assert_eq!(all.value(Metric::CostTotal).unwrap().value, Some(6_700_000.0));
    assert_eq!(all.value(Metric::Tasks).unwrap().value, Some(3.0));
}

/// An ended task launched as `launched` whose sessions spent `usage`: model, output tokens and cost.
fn insert_launched(store: &DomainStore, task: &str, finished_at: Millis, launched: &str, usage: &[(&str, i64, i64)]) {
    insert_task(store, task, finished_at, launched, true, None, None);
    store.conn.execute("DELETE FROM task_model_usage WHERE task_id=?1", [task]).unwrap();
    for (model, output, cost) in usage {
        store.conn.execute(
            "INSERT INTO task_model_usage(task_id,model,provider,cost_micros,input,output,cache_read,cache_write) VALUES(?1,?2,'claude',?3,0,?4,0,0)",
            rusqlite::params![task, model, cost, output],
        ).unwrap();
    }
}

fn model_rows(report: &alondra_core::metrics::report::MetricsReport) -> Vec<(&str, i64, i64)> {
    let mut rows: Vec<_> = report.by_model.iter().map(|group| (group.name.as_str(), group.figures.sums.tasks, group.figures.sums.cost_micros)).collect();
    rows.sort_unstable();
    rows
}

// spec: metrics-report/model-versions/grouped-by-exact-version [unit]
#[test]
fn tasks_launched_with_the_same_name_count_under_the_version_that_wrote_most_of_their_output() {
    let fixture = Fixture::new();
    let store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    let now = 20_752 * DAY_MS;
    insert_launched(&store, "t-a", now - DAY_MS, "opus", &[("claude-opus-5-6", 900_000, 3_000_000), ("claude-haiku-5-5", 20_000, 500_000)]);
    insert_launched(&store, "t-b", now - DAY_MS, "claude/opus", &[("claude-opus-5-5", 500_000, 2_000_000)]);
    let week = report(&store.metrics_inputs(now).unwrap(), &Query::default());
    assert_eq!(model_rows(&week), [("claude-opus-5-5", 1, 2_000_000), ("claude-opus-5-6", 1, 3_500_000)]);
}

// spec: metrics-report/model-versions/version-outlives-the-task-row [unit]
#[test]
fn a_task_added_into_its_week_keeps_its_version_and_an_earlier_week_says_it_was_not_recorded() {
    let fixture = Fixture::new();
    let mut store = DomainStore::open(&fixture.path(), &alondra_domain_rules::Rules).unwrap();
    let now = 20_752 * DAY_MS;
    insert_task(&store, "t-earlier", now - 92 * DAY_MS, "opus", true, None, None);
    store.conn.execute("DELETE FROM task_model_usage WHERE task_id='t-earlier'", []).unwrap();
    insert_launched(&store, "t-new", now - 91 * DAY_MS, "opus", &[("claude-opus-5-6", 900, 1)]);
    let tx = store.conn.transaction().unwrap();
    crate::domain_store::metrics_fold::tasks_into_weeks(&tx, now, 10).unwrap();
    tx.commit().unwrap();
    let inputs = store.metrics_inputs(now).unwrap();
    assert!(inputs.tasks.is_empty());
    let all = report(&inputs, &Query::parse("period=all").unwrap());
    assert_eq!(model_rows(&all), [("claude-opus-5-6", 1, 1), ("opus", 1, 0)]);
}
