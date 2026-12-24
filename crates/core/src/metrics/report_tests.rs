use super::*;
use crate::metrics::fold::{RoundFacts, TaskFacts, fold_task};

const NOW: Millis = 1_000 * DAY_MS;

fn task(days_ago: i64, model: &str, cost: Option<i64>) -> TaskRow {
    let finished_at = NOW - days_ago * DAY_MS;
    TaskRow {
        project: Some("alondra".into()),
        model: Some(model.into()), version: None,
        effort: Some("medium".into()),
        approach: Some("solo".into()),
        provider: None,
        kind: None,
        outcome: Outcome::Done,
        started_at: Some(finished_at - 3_600_000),
        finished_at,
        clean: true,
        change_rounds: 0,
        reviewer_rounds: 0,
        interventions: 1,
        reopened: false,
        relaunched: false,
        work_ms: 1_800_000,
        waiting_user_ms: 600_000,
        queued_ms: 60_000,
        blocked_ms: 0,
        sessions: 2,
        steps: 100,
        subagent_steps: 20,
        looks: 40,
        polls: 5,
        pr_merged: true,
        pr_lines: Some(200),
        spend: Some(Spend { cost_micros: cost, estimated_micros: 0, tokens: Tokens { input: 10, output: 1_000, cache_read: 1_000_000, cache_write: 50_000 } }),
        validation: None,
        validator_steps: None,
        session_steps: vec![],
    }
}

fn week(days_ago: i64, tasks: i64, cost_micros: i64) -> WeekRow {
    WeekRow {
        week: NOW - days_ago * DAY_MS,
        project: "alondra".into(),
        model: "opus".into(),
        effort: String::new(),
        approach: String::new(),
        sums: Sums { tasks, done: tasks, clean: tasks / 2, measured: tasks, costed: tasks, cost_micros, sessions: tasks, ..Sums::default() },
    }
}

fn inputs(tasks: Vec<TaskRow>, weeks: Vec<WeekRow>) -> MetricsInputs {
    MetricsInputs { now: NOW, tasks, weeks, days: vec![], releases: vec![], sdd_records: vec![], answers: vec![] }
}

fn query(text: &str) -> Query {
    Query::parse(text).expect("a valid query")
}

#[test]
fn an_empty_period_counts_no_task_and_knows_no_cost() {
    let report = report(&inputs(vec![task(20, "sonnet", Some(1))], vec![]), &query("period=7d"));
    assert_eq!(report.value(Metric::Tasks).unwrap().value, Some(0.0));
    for metric in [Metric::Clean, Metric::CostTotal, Metric::CostPerTask, Metric::CostPerPr, Metric::InputTokens, Metric::TaskTime, Metric::StepsPerTask] {
        assert_eq!(report.value(metric).unwrap().value, None, "{metric:?}");
    }
    assert!(report.by_model.is_empty() && report.by_project.is_empty());
}

#[test]
fn a_period_of_only_old_weeks_sums_them_without_medians() {
    let report = report(&inputs(vec![], vec![week(120, 10, 5_000_000), week(200, 4, 3_000_000)]), &query("period=all"));
    assert_eq!(report.figures.sums.tasks, 14);
    assert_eq!(report.value(Metric::Clean).unwrap().value, Some(50.0));
    assert_eq!(report.value(Metric::CostPerTask).unwrap().value, Some(8_000_000.0 / 14.0));
    assert_eq!(report.figures.medians, Medians::default(), "weeks keep no medians");
    assert_eq!(report.by_model.iter().map(|g| (g.name.as_str(), g.effort.as_deref(), g.figures.sums.tasks)).collect::<Vec<_>>(), [("opus", None, 14)]);
    assert_eq!(super::report(&inputs(vec![], vec![week(120, 10, 1)]), &query("period=90d")).figures.sums.tasks, 0);
}

#[test]
fn tasks_and_weeks_add_up_and_split_by_model_approach_and_project() {
    let mut other = task(3, "opus", Some(4_000_000));
    other.project = Some("quill".into());
    other.approach = None;
    let rows = vec![task(1, "sonnet", Some(1_000_000)), task(2, "sonnet", Some(3_000_000)), other];
    let inputs = inputs(rows, vec![week(150, 6, 6_000_000)]);
    let report = report(&inputs, &query("period=all&compare=none"));
    assert_eq!((report.figures.sums.tasks, report.figures.sums.cost_micros), (9, 14_000_000));
    assert_eq!(report.previous, None);
    let names = |groups: &[Group]| groups.iter().map(|g| (g.name.clone(), g.figures.sums.tasks)).collect::<Vec<_>>();
    assert_eq!(names(&report.by_model), [("opus".to_owned(), 6), ("sonnet".to_owned(), 2), ("opus".to_owned(), 1)]);
    assert_eq!(report.by_model[1].effort.as_deref(), Some("medium"));
    assert_eq!(names(&report.by_project), [("alondra".to_owned(), 8), ("quill".to_owned(), 1)]);
    assert_eq!(names(&report.by_approach), [(String::new(), 7), ("solo".to_owned(), 2)]);
    assert_eq!(report.figures.medians.cost_micros, Some(3_000_000), "medians come from the tasks' own rows");
    let quill = super::report(&inputs, &query("period=all&project=quill"));
    assert_eq!(quill.figures.sums.tasks, 1);
    let sonnet = super::report(&inputs, &query("period=all&model=sonnet&effort=medium"));
    assert_eq!(sonnet.figures.sums.tasks, 2);
}

#[test]
fn tasks_split_by_provider_and_by_kind_and_older_rows_still_count() {
    let mut docs = task(1, "codex/gpt-6.1-sol", Some(1_000_000));
    docs.kind = Some("docs".into());
    let mut fix = task(2, "gpt-6.1-sol", Some(2_000_000));
    fix.provider = Some("codex".into());
    fix.kind = Some("fix".into());
    let mut claude_docs = task(3, "sonnet", Some(3_000_000));
    claude_docs.provider = Some("claude".into());
    claude_docs.kind = Some("docs".into());
    let mut unknown = task(4, "opus", None);
    unknown.model = None;
    let rows = vec![docs, fix, claude_docs, task(5, "opus", Some(4_000_000)), unknown];
    let report = report(&inputs(rows, vec![week(150, 6, 6_000_000)]), &query("period=all&compare=none"));
    let names = |groups: &[Group]| groups.iter().map(|g| (g.name.clone(), g.figures.sums.tasks)).collect::<Vec<_>>();
    assert_eq!(names(&report.by_provider), [("claude".to_owned(), 8), ("codex".to_owned(), 2), (String::new(), 1)],
        "a bare model of an older row was Claude's; a row without a model is unknown");
    assert_eq!(names(&report.by_kind), [(String::new(), 8), ("docs".to_owned(), 2), ("fix".to_owned(), 1)]);
    let docs = report.by_kind.iter().find(|g| g.name == "docs").unwrap();
    assert_eq!(docs.figures.sums.cost_micros, 4_000_000);
    assert!(report.by_kind.iter().all(|g| g.effort.is_none()));
    let mut older = serde_json::to_value(&report).unwrap();
    older.as_object_mut().unwrap().remove("by_provider");
    older.as_object_mut().unwrap().remove("by_kind");
    let back: MetricsReport = serde_json::from_value(older).unwrap();
    assert!(back.by_provider.is_empty() && back.by_kind.is_empty(), "a report from an older daemon still reads");
}

#[test]
fn a_task_no_provider_priced_stays_out_of_the_cost_averages() {
    let report = report(&inputs(vec![task(1, "sonnet", Some(2_000_000)), task(2, "codex", None)], vec![]), &query("period=7d"));
    let sums = report.figures.sums;
    assert_eq!((sums.tasks, sums.measured, sums.costed), (2, 2, 1));
    assert_eq!(report.value(Metric::CostPerTask).unwrap().value, Some(2_000_000.0));
    assert_eq!(report.value(Metric::MedianCostPerTask).unwrap().value, Some(2_000_000.0));
    assert_eq!(report.value(Metric::CostTotal).unwrap().value, Some(2_000_000.0));
    let unpriced = super::report(&inputs(vec![task(2, "codex", None)], vec![]), &query("period=7d"));
    assert_eq!(unpriced.value(Metric::CostTotal).unwrap().value, None, "an unknown cost is not 0");
    assert_eq!(unpriced.value(Metric::InputTokens).unwrap().value, Some(10.0), "its tokens still count");
}

#[test]
fn a_figure_that_was_zero_before_moves_without_a_percentage() {
    let mut reworked = task(2, "sonnet", Some(1_000_000));
    reworked.change_rounds = 2;
    reworked.clean = false;
    let report = report(&inputs(vec![reworked, task(9, "sonnet", Some(1_000_000))], vec![]), &query("period=7d&compare=previous"));
    let rounds = report.value(Metric::ChangeRounds).unwrap();
    assert_eq!((rounds.value, rounds.previous, rounds.change, rounds.better), (Some(2.0), Some(0.0), None, Some(false)));
    let clean = report.value(Metric::Clean).unwrap();
    assert_eq!((clean.value, clean.previous, clean.change, clean.better), (Some(0.0), Some(100.0), Some(-100.0), Some(false)));
    let tasks = report.value(Metric::Tasks).unwrap();
    assert_eq!((tasks.change, tasks.better), (Some(0.0), None), "the same count moved neither way");
}

#[test]
fn a_release_splits_the_time_since_it_started_from_as_long_before() {
    let mut inputs = inputs(vec![task(1, "sonnet", Some(1)), task(3, "sonnet", Some(1)), task(5, "sonnet", Some(1))], vec![]);
    inputs.releases = vec![Release { version: "0.3.4".into(), first_seen_at: NOW - 10 * DAY_MS }, Release { version: "0.3.5".into(), first_seen_at: NOW - 2 * DAY_MS }];
    let report = report(&inputs, &query("period=30d&compare=release:0.3.5"));
    assert_eq!(report.window, Window { from: Some(NOW - 2 * DAY_MS), until: NOW + 1 });
    assert_eq!(report.previous_window, Some(Window { from: Some(NOW - 4 * DAY_MS), until: NOW - 2 * DAY_MS }));
    assert_eq!((report.figures.sums.tasks, report.previous.unwrap().sums.tasks), (1, 1));
    assert_eq!(report.releases.iter().map(|r| r.version.as_str()).collect::<Vec<_>>(), ["0.3.5", "0.3.4"]);
}

#[test]
fn spend_without_a_task_counts_in_the_totals_but_not_per_task_or_per_project() {
    let mut inputs = inputs(vec![task(1, "sonnet", Some(1_000_000))], vec![]);
    inputs.days = vec![DayRow { day: NOW - DAY_MS, model: "opus".into(), cost_micros: 500_000, estimated_micros: 0, costed: 1, sessions: 3,
        tokens: Tokens { input: 1, output: 2, cache_read: 3, cache_write: 4 } }];
    let all = report(&inputs, &query("period=7d"));
    assert_eq!(all.value(Metric::CostTotal).unwrap().value, Some(1_500_000.0));
    assert_eq!(all.value(Metric::CostPerTask).unwrap().value, Some(1_000_000.0));
    assert_eq!(all.value(Metric::CostPerSession).unwrap().value, Some(300_000.0));
    let project = super::report(&inputs, &query("period=7d&project=alondra"));
    assert_eq!(project.value(Metric::CostTotal).unwrap().value, Some(1_000_000.0));
}

#[test]
fn a_query_reads_back_from_its_key_and_refuses_what_it_does_not_know() {
    let query = query("period=30d&compare=release:0.3.5&project=My%20App&model=sonnet&effort=high");
    assert_eq!(query.key(), "metrics?period=30d&compare=release:0.3.5&project=My%20App&model=sonnet&effort=high");
    assert_eq!(Query::of_key(&query.key()), Some(query));
    assert_eq!(Query::of_key("metrics"), Some(Query::default()));
    assert_eq!(Query::of_key("metrics?compare=date:2026-10-19").unwrap().compare, Compare::Date("2026-10-19".into()));
    for refused in ["metrics?period=1y", "metrics?compare=later", "metrics?colour=red", "metrics?compare=date:2026-13-01", "metricsx"] {
        assert_eq!(Query::of_key(refused), None, "{refused}");
    }
}

#[test]
fn a_day_is_its_midnight_utc() {
    assert_eq!(day_millis("1970-01-01"), Some(0));
    assert_eq!(day_millis("2026-10-26"), Some(20_752 * DAY_MS));
    assert_eq!(day_millis("2024-03-01").unwrap() - day_millis("2024-02-28").unwrap(), 2 * DAY_MS, "2024 is a leap year");
}

#[test]
fn a_task_finished_at_the_report_time_keeps_its_model_and_review_rounds() {
    let mut reviewed = task(0, "sonnet", Some(1));
    reviewed.change_rounds = 2;
    reviewed.reviewer_rounds = 2;
    reviewed.clean = false;
    let mut future = task(0, "future", Some(1));
    future.finished_at = NOW + 1;
    let mut inputs = inputs(vec![reviewed, future], vec![]);
    inputs.releases = vec![Release { version: "0.3.5".into(), first_seen_at: NOW - 2 * DAY_MS }];
    for text in [
        "period=all&compare=none",
        "period=7d&compare=none",
        "period=7d&compare=previous",
        "period=7d&compare=release:0.3.5",
        "period=7d&compare=date:1972-09-25",
    ] {
        let report = report(&inputs, &query(text));
        let sums = &report.figures.sums;
        assert_eq!((sums.tasks, sums.change_rounds, sums.reviewer_rounds, sums.clean), (1, 2, 2, 0), "{text}");
        assert_eq!(report.by_model.iter().map(|group| (group.name.as_str(), group.effort.as_deref(), group.figures.sums.tasks)).collect::<Vec<_>>(),
            [("sonnet", Some("medium"), 1)], "{text}");
    }
}

#[test]
fn comparisons_keep_their_boundaries_when_the_current_millisecond_is_included() {
    for (text, split) in [
        ("period=7d&compare=previous", NOW - 7 * DAY_MS),
        ("period=7d&compare=release:0.3.5", NOW - 2 * DAY_MS),
        ("period=7d&compare=date:1972-09-25", NOW - 2 * DAY_MS),
    ] {
        let previous_from = split - (NOW - split);
        let tasks = [
            (previous_from - 1, "too-old"), (previous_from, "previous"), (split - 1, "previous"),
            (split, "current"), (NOW, "current"), (NOW + 1, "future"),
        ].into_iter().map(|(at, model)| {
            let mut task = task(0, model, Some(1));
            task.started_at = Some(at - 3_600_000);
            task.finished_at = at;
            task
        }).collect();
        let mut inputs = inputs(tasks, vec![]);
        inputs.releases = vec![Release { version: "0.3.5".into(), first_seen_at: NOW - 2 * DAY_MS }];
        let report = report(&inputs, &query(text));
        assert_eq!(report.window, Window { from: Some(split), until: NOW + 1 }, "{text}");
        assert_eq!(report.previous_window, Some(Window { from: Some(previous_from), until: split }), "{text}");
        assert_eq!((report.figures.sums.tasks, report.previous.unwrap().sums.tasks), (2, 2), "{text}");
        assert_eq!(report.by_model.iter().map(|group| (group.name.as_str(), group.figures.sums.tasks)).collect::<Vec<_>>(),
            [("current", 2)], "{text}");
    }
}

const VALIDATION_FIGURES: [Metric; 3] = [Metric::ValidationSentBack, Metric::SentBackFailingSuite, Metric::ScenariosFailedTwice];

fn round(sent_back: bool, failing_suite: bool, unmet_scenarios: &[&str]) -> RoundFacts {
    RoundFacts { sent_back, failing_suite, unmet_scenarios: unmet_scenarios.iter().map(|scenario| (*scenario).to_owned()).collect() }
}

/// A task that ended `days_ago` after going through `rounds` of validation.
fn validated(days_ago: i64, rounds: Vec<RoundFacts>) -> TaskRow {
    let facts = TaskFacts { history: vec![(0, "running".into()), (10, "done".into())], validation: Some(rounds), ..TaskFacts::default() };
    TaskRow { validation: fold_task(&facts).unwrap().validation, ..task(days_ago, "sonnet", Some(1)) }
}

fn figure(report: &MetricsReport, metric: Metric) -> Option<f64> {
    report.value(metric).unwrap().value
}

// spec: metrics-report/validation-rounds/sent-back-per-task [unit]
#[test]
fn rounds_sent_back_are_averaged_over_the_tasks_that_went_through_validation() {
    let (failed, blocked, interrupted) = (round(true, false, &[]), round(false, false, &[]), round(false, false, &[]));
    let tasks = vec![
        validated(1, vec![round(false, false, &[])]),
        validated(2, vec![failed.clone(), round(false, false, &[])]),
        validated(3, vec![failed.clone(), failed.clone(), blocked]),
        validated(4, vec![failed.clone(), failed.clone(), interrupted, failed]),
        validated(5, vec![]),
        task(6, "sonnet", Some(1)),
    ];
    let report = report(&inputs(tasks, vec![]), &query("period=7d&compare=none"));
    assert_eq!(report.figures.sums.tasks, 6);
    assert_eq!(figure(&report, Metric::ValidationSentBack), Some(1.5), "6 rounds over 4 validated tasks; one never validated and one folded before are not counted");
}

// spec: metrics-report/validation-rounds/share-with-a-failing-suite [unit]
#[test]
fn the_share_of_rounds_sent_back_with_a_failing_suite_is_of_the_rounds_sent_back() {
    let tasks = vec![
        validated(1, vec![round(true, true, &[]), round(true, false, &[]), round(true, false, &[]), round(false, true, &[])]),
        validated(2, vec![round(true, false, &[]), round(true, true, &[]), round(true, false, &[])]),
    ];
    let report = report(&inputs(tasks, vec![]), &query("period=7d&compare=none"));
    assert_eq!((report.figures.sums.sent_back, report.figures.sums.sent_back_failing_suite), (6, 2));
    assert_eq!(figure(&report, Metric::SentBackFailingSuite), Some(2.0 / 6.0 * 100.0));
    assert_eq!(Metric::SentBackFailingSuite.unit(), Unit::Percent);
}

// spec: metrics-report/validation-rounds/scenarios-failed-twice [unit]
#[test]
fn scenarios_that_failed_twice_add_up_over_the_tasks() {
    let tasks = vec![
        validated(1, vec![round(true, false, &["billing.refunds/full", "billing.partial/part"]), round(true, false, &["billing.refunds/full"])]),
        validated(2, vec![round(true, false, &["billing.refunds/full"]), round(true, false, &["billing.refunds/full"]), round(true, false, &["billing.refunds/full"])]),
    ];
    let report = report(&inputs(tasks, vec![]), &query("period=7d&compare=none"));
    assert_eq!(figure(&report, Metric::ScenariosFailedTwice), Some(2.0));
}

// spec: metrics-report/validation-rounds/nothing-sent-back [unit]
#[test]
fn a_week_where_no_round_came_back_sends_back_none_and_has_no_share() {
    let tasks = (1..=3).map(|days_ago| validated(days_ago, vec![round(false, false, &[])])).collect();
    let report = report(&inputs(tasks, vec![]), &query("period=7d&compare=none"));
    assert_eq!(figure(&report, Metric::ValidationSentBack), Some(0.0));
    assert_eq!(figure(&report, Metric::SentBackFailingSuite), None, "no round to take a share of");
    assert_eq!(figure(&report, Metric::ScenariosFailedTwice), Some(0.0));
    assert!(VALIDATION_FIGURES.iter().all(|metric| metric.better() == Better::Lower));
}

// spec: metrics-report/validation-rounds/weeks-saved-before [unit]
#[test]
fn a_week_saved_before_the_validation_figures_knows_none_of_them_and_moves_nothing() {
    let mut saved = serde_json::to_value(week(10, 4, 1_000_000)).unwrap();
    let sums = saved["sums"].as_object_mut().unwrap();
    for field in ["validation_known", "validated", "sent_back", "sent_back_failing_suite", "scenarios_failed_twice"] {
        assert!(sums.remove(field).is_some(), "{field}");
    }
    let saved: WeekRow = serde_json::from_value(saved).unwrap();
    let tasks = vec![
        validated(1, vec![round(true, false, &[]), round(false, false, &[])]),
        validated(2, vec![round(true, false, &[]), round(true, false, &[]), round(false, false, &[])]),
    ];
    let report = report(&inputs(tasks, vec![saved]), &query("period=7d&compare=previous"));
    let before = report.previous.unwrap();
    assert_eq!(before.sums.tasks, 4, "the saved week is the period before");
    for metric in VALIDATION_FIGURES {
        assert_eq!(before.value(metric), None, "{metric:?}");
        assert_eq!(report.value(metric).unwrap().previous, None, "{metric:?}");
    }
    let rounds = report.value(Metric::ValidationSentBack).unwrap();
    assert_eq!((rounds.value, rounds.change, rounds.better), (Some(1.5), None, None));
}

#[test]
fn the_validation_figures_come_right_after_the_change_rounds() {
    let at = Metric::ALL.iter().position(|metric| *metric == Metric::ChangeRounds).unwrap();
    assert_eq!(Metric::ALL[at + 1..at + 4], VALIDATION_FIGURES);
}
