//! How each figure of the metrics report and its change read.
use alondra_core::metrics::fold::{Outcome, validation_counts};
use alondra_core::metrics::report::{AnswerRow, Compare, DAY_MS, Figures, Group, Metric, MetricsInputs, Query, SessionSteps, Spend, Sums, TaskRow, Tokens, Unit, Value, WeekRow, change, report};
use alondra_domain_model::{RoundItem, RoundState, TaskValidation, ValidationKind, ValidationRound, ValidationState};

use crate::Lang;
use crate::metrics::{compared, estimate_notice, group_summary, label, shown};

fn value(metric: Metric, now: f64, before: f64) -> Value {
    Value { metric, value: Some(now), previous: Some(before), change: change(now, before), better: None }
}

// spec: metrics-report/figures/share-moves-in-points [unit]
#[test]
fn a_share_moves_by_the_difference_of_the_two_figures_as_shown_in_points() {
    let cases = [
        (89.0, 100.0, Lang::Es, "89 % · antes 100 % (-11 puntos)"),
        (89.0, 100.0, Lang::En, "89% · before 100% (-11 points)"),
        (51.0, 50.0, Lang::Es, "51 % · antes 50 % (+1 punto)"),
        (51.0, 50.0, Lang::En, "51% · before 50% (+1 point)"),
        (20.6, 10.4, Lang::En, "21% · before 10% (+11 points)"),
        (50.2, 49.8, Lang::Es, "50 % · antes 50 %"),
        (30.0, 0.0, Lang::En, "30% · before 0% (+30 points)"),
    ];
    for (now, before, lang, text) in cases {
        assert_eq!(compared(&value(Metric::Clean, now, before), &Compare::Previous, lang), text);
    }
}

// spec: metrics-report/figures/other-units-move-in-percent [unit]
#[test]
fn every_other_unit_moves_as_a_percentage_of_the_figure_before() {
    assert_eq!(compared(&value(Metric::CostPerTask, 2_000_000.0, 4_000_000.0), &Compare::Previous, Lang::Es), "2,00 $ · antes 4,00 $ (-50 %)");
}

// spec: metrics-report/figures/average-or-median [unit]
#[test]
fn a_spread_figure_says_whether_it_is_an_average_or_a_median() {
    use Metric::*;
    let cases = [
        (ChangeRounds, "Change rounds per task (average)", "Rondas de cambios por tarea (media)"),
        (Interventions, "Your interventions per task (average)", "Intervenciones tuyas por tarea (media)"),
        (CostPerTask, "Per task (average)", "Por tarea (media)"),
        (MedianCostPerTask, "Per task (median)", "Por tarea (mediana)"),
        (CostPerPr, "Per merged PR (average)", "Por PR fusionado (media)"),
        (CostPerLine, "Per changed line (average)", "Por línea cambiada (media)"),
        (CostPerSession, "Per session (average)", "Por sesión (media)"),
        (StepsPerTask, "Steps per task (average)", "Pasos por tarea (media)"),
        (MedianSteps, "Steps per task (median)", "Pasos por tarea (mediana)"),
        (TaskTime, "Time per task (median)", "Tiempo por tarea (mediana)"),
        (Working, "Working, per task (average)", "Trabajando, por tarea (media)"),
        (WaitingForYou, "Waiting for you, per task (average)", "Esperando por ti, por tarea (media)"),
        (Queued, "Queued, per task (average)", "En cola, por tarea (media)"),
        (Blocked, "Blocked, per task (average)", "Bloqueada, por tarea (media)"),
    ];
    for (metric, english, spanish) in cases {
        assert_eq!((label(metric, Lang::En), label(metric, Lang::Es)), (english, spanish));
    }
}

// spec: metrics-report/figures/group-row-says-average [unit]
#[test]
fn a_group_row_says_its_cost_per_task_is_an_average() {
    let sums = Sums { tasks: 3, done: 3, clean: 2, costed: 3, cost_micros: 1_260_000, ..Sums::default() };
    let group = Group { name: "sonnet".into(), effort: None, figures: Figures { sums, ..Figures::default() } };
    assert_eq!(group_summary(&group, Lang::Es), "3 tareas · 67 % sin retrabajo · 0,42 $ de media por tarea");
    assert_eq!(group_summary(&group, Lang::En), "3 tasks · 67% no rework · $0.42 per task on average");
}

// spec: metrics-report/figures/tokens-in-millions [unit]
#[test]
fn spanish_keeps_a_thousand_million_tokens_and_more_in_millions() {
    let cases = [
        (7_300_000.0, Lang::Es, "7,3 M"),
        (999_960_000.0, Lang::Es, "1000 M"),
        (1_000_000_000.0, Lang::Es, "1000 M"),
        (7_300_000_000.0, Lang::Es, "7300 M"),
        (12_300_000_000.0, Lang::Es, "12.300 M"),
        (1_234_000_000_000.0, Lang::Es, "1.234.000 M"),
        (7_300_000_000.0, Lang::En, "7.30 B"),
    ];
    for (tokens, lang, text) in cases {
        assert_eq!(shown(Unit::Tokens, tokens, lang), text);
    }
}

const NOW: i64 = 20_752 * DAY_MS;
const VALIDATION_FIGURES: [Metric; 3] = [Metric::ValidationSentBack, Metric::SentBackFailingSuite, Metric::ScenariosFailedTwice];

fn item(kind: ValidationKind, subject: &str) -> RoundItem {
    RoundItem { subject: subject.into(), kind, inputs: "fingerprint".into(), state: ValidationState::Unmet, reason: None, rejected: false }
}

fn round(number: u32, state: RoundState, items: Vec<RoundItem>) -> ValidationRound {
    ValidationRound { number, head: "head".into(), implemented: "head".into(), pr: None, items, scope: vec![], state, generation: None, findings: None, retried: false, returned: false }
}

/// A task that ended `days_ago` with the rounds of validation it went through, as its fold keeps them.
fn ended(days_ago: i64, rounds: Vec<ValidationRound>) -> TaskRow {
    let validation = TaskValidation { rounds, ..TaskValidation::default() };
    TaskRow {
        project: Some("alondra".into()), model: Some("sonnet".into()), version: None, effort: None, approach: None, provider: None, kind: None,
        outcome: Outcome::Done, started_at: None, finished_at: NOW - days_ago * DAY_MS, clean: true, change_rounds: 0, reviewer_rounds: 0,
        interventions: 0, reopened: false, relaunched: false, work_ms: 0, waiting_user_ms: 0, queued_ms: 0, blocked_ms: 0, sessions: 0,
        steps: 0, subagent_steps: 0, looks: 0, polls: 0, pr_merged: false, pr_lines: None, spend: None,
        validation: Some(validation_counts(&validation.round_facts())),
        validator_steps: None,
        session_steps: vec![],
    }
}

/// Each validation figure of the report as it reads: its label and its value.
fn read(tasks: Vec<TaskRow>, weeks: Vec<WeekRow>, query: &str, lang: Lang) -> Vec<(&'static str, String)> {
    let inputs = MetricsInputs { now: NOW, tasks, weeks, ..MetricsInputs::default() };
    let report = report(&inputs, &Query::parse(query).unwrap());
    VALIDATION_FIGURES.iter().map(|metric| (label(*metric, lang), compared(report.value(*metric).unwrap(), &report.query.compare, lang))).collect()
}

// spec: metrics-report/validation-rounds/sent-back-per-task [unit]
#[test]
fn rounds_sent_back_per_validated_task_read_as_an_average_in_each_language() {
    use RoundState::*;
    let failed = |number| round(number, Failed, vec![item(ValidationKind::Suite, "billing/unit")]);
    let tasks = || vec![
        ended(1, vec![round(1, Delivered, vec![])]),
        ended(2, vec![failed(1), round(2, Delivered, vec![])]),
        ended(3, vec![failed(1), failed(2), round(3, Blocked, vec![])]),
        ended(4, vec![failed(1), failed(2), round(3, Interrupted, vec![item(ValidationKind::Suite, "billing/unit")]), failed(4)]),
    ];
    assert_eq!(read(tasks(), vec![], "period=7d&compare=none", Lang::En)[0], ("Validation rounds sent back per validated task (average)", "1.5".into()));
    assert_eq!(read(tasks(), vec![], "period=7d&compare=none", Lang::Es)[0], ("Rondas de validación devueltas por tarea validada (media)", "1,5".into()));
}

// spec: metrics-report/validation-rounds/share-with-a-failing-suite [unit]
#[test]
fn the_share_sent_back_with_a_failing_suite_reads_as_a_percentage_in_each_language() {
    use RoundState::*;
    let tasks = || vec![
        ended(1, vec![
            round(1, Failed, vec![item(ValidationKind::Suite, "billing/unit")]),
            round(2, Failed, vec![item(ValidationKind::Adequate, "billing.refunds/full")]),
            round(3, Failed, vec![item(ValidationKind::Judged, "billing.partial/part")]),
        ]),
        ended(2, vec![
            round(1, Failed, vec![item(ValidationKind::Suite, "billing/unit"), item(ValidationKind::Adequate, "billing.refunds/full")]),
            round(2, Interrupted, vec![item(ValidationKind::Suite, "billing/unit")]),
            round(3, Failed, vec![]),
            round(4, Failed, vec![item(ValidationKind::Reference, "billing/overview")]),
        ]),
    ];
    assert_eq!(read(tasks(), vec![], "period=7d&compare=none", Lang::En)[1], ("Sent back with a failing suite", "33%".into()));
    assert_eq!(read(tasks(), vec![], "period=7d&compare=none", Lang::Es)[1], ("Devueltas con una suite fallando", "33 %".into()));
}

// spec: metrics-report/validation-rounds/scenarios-failed-twice [unit]
#[test]
fn scenarios_unmet_in_two_rounds_of_the_same_task_read_as_a_count_in_each_language() {
    use RoundState::*;
    let tasks = || vec![
        ended(1, vec![
            round(1, Failed, vec![item(ValidationKind::Adequate, "billing.refunds/full"), item(ValidationKind::Judged, "billing.partial/part")]),
            round(2, Failed, vec![item(ValidationKind::Adequate, "billing.refunds/full")]),
        ]),
        ended(2, vec![
            round(1, Failed, vec![item(ValidationKind::Judged, "billing.refunds/full")]),
            round(2, Failed, vec![item(ValidationKind::Adequate, "billing.refunds/full")]),
            round(3, Failed, vec![item(ValidationKind::Adequate, "billing.refunds/full"), item(ValidationKind::Judged, "billing.refunds/full")]),
        ]),
    ];
    assert_eq!(read(tasks(), vec![], "period=7d&compare=none", Lang::En)[2], ("Scenarios that failed twice", "2".into()));
    assert_eq!(read(tasks(), vec![], "period=7d&compare=none", Lang::Es)[2], ("Escenarios que fallaron dos veces", "2".into()));
}

// spec: metrics-report/validation-rounds/nothing-sent-back [unit]
#[test]
fn a_week_where_no_round_came_back_reads_zero_and_no_share() {
    let tasks = (1..=3).map(|days_ago| ended(days_ago, vec![round(1, RoundState::Delivered, vec![])])).collect();
    let figures = read(tasks, vec![], "period=7d&compare=none", Lang::En);
    assert_eq!(figures[..2], [
        ("Validation rounds sent back per validated task (average)", "0".to_owned()),
        ("Sent back with a failing suite", "—".to_owned()),
    ]);
}

// spec: metrics-report/validation-rounds/weeks-saved-before [unit]
#[test]
fn a_week_saved_before_these_figures_reads_unknown_and_this_week_shows_no_change() {
    let saved: WeekRow = serde_json::from_value(serde_json::json!({
        "week": NOW - 10 * DAY_MS, "project": "alondra", "model": "sonnet", "effort": "", "approach": "",
        "sums": {
            "tasks": 4, "done": 4, "clean": 2, "change_rounds": 3, "reviewer_rounds": 1, "interventions": 5, "reopened": 0, "relaunched": 0,
            "work_ms": 7_200_000, "waiting_user_ms": 600_000, "queued_ms": 60_000, "blocked_ms": 0, "measured": 4, "sessions": 6,
            "steps": 400, "subagent_steps": 40, "looks": 100, "polls": 10, "merged_prs": 3, "pr_lines": 600, "lined_prs": 3,
            "cost_micros": 8_000_000, "costed": 4, "merged_cost_micros": 6_000_000, "lined_cost_micros": 6_000_000,
            "tokens": {"input": 1_000, "output": 20_000, "cache_read": 3_000_000, "cache_write": 90_000}
        }
    })).unwrap();
    let saved_week = read(vec![], vec![saved.clone()], "period=30d&compare=none", Lang::En);
    assert_eq!(saved_week.iter().map(|(_, value)| value.as_str()).collect::<Vec<_>>(), ["—", "—", "—"]);
    let this_week = vec![
        ended(1, vec![round(1, RoundState::Failed, vec![]), round(2, RoundState::Delivered, vec![])]),
        ended(2, vec![round(1, RoundState::Failed, vec![]), round(2, RoundState::Failed, vec![]), round(3, RoundState::Delivered, vec![])]),
    ];
    let compared = read(this_week, vec![saved], "period=7d&compare=previous", Lang::En);
    assert_eq!(compared[0], ("Validation rounds sent back per validated task (average)", "1.5".into()));
}

/// A task that ended this week, `days_ago`, with what its fold kept of its spend and its turns.
fn spent(days_ago: i64, outcome: Outcome, pr_merged: bool, tokens: Option<Tokens>) -> TaskRow {
    TaskRow { outcome, pr_merged, spend: tokens.map(|tokens| Spend { cost_micros: None, estimated_micros: 0, tokens }), ..ended(days_ago, vec![]) }
}

fn millions(total: i64) -> Tokens {
    Tokens { input: total / 30, output: total / 30, cache_read: total * 2 / 3, cache_write: total * 4 / 15 }
}

/// The label and the reading of `metric` in this week's report, compared with nothing.
fn figure(tasks: Vec<TaskRow>, metric: Metric, lang: Lang) -> (&'static str, String) {
    let inputs = MetricsInputs { now: NOW, tasks, ..MetricsInputs::default() };
    let report = report(&inputs, &Query::parse("period=7d&compare=none").unwrap());
    (label(metric, lang), compared(report.value(metric).unwrap(), &report.query.compare, lang))
}

// spec: metrics-report/token-spend/tokens-per-merged-task [unit]
#[test]
fn tokens_per_merged_task_average_the_tasks_done_with_a_merged_pull_request() {
    let tasks = || vec![
        spent(1, Outcome::Done, true, Some(millions(30_000_000))),
        spent(2, Outcome::Done, true, Some(millions(60_000_000))),
        spent(3, Outcome::Done, true, Some(millions(90_000_000))),
        spent(4, Outcome::Cancelled, false, Some(millions(50_000_000))),
    ];
    assert_eq!(figure(tasks(), Metric::TokensPerMergedTask, Lang::En), ("Tokens per merged task (average)", "60.0M".into()));
    assert_eq!(figure(tasks(), Metric::TokensPerMergedTask, Lang::Es), ("Tokens por tarea fusionada (media)", "60,0 M".into()));
}

// spec: metrics-report/token-spend/turns-per-validation-round [unit]
#[test]
fn turns_per_validation_round_average_the_validators_turns_over_their_rounds() {
    use RoundState::*;
    let validated = |days_ago, rounds: Vec<ValidationRound>, validator_steps| TaskRow { validator_steps, ..ended(days_ago, rounds) };
    let tasks = || vec![
        validated(1, vec![round(1, Failed, vec![]), round(2, Delivered, vec![])], Some(20 + 30)),
        validated(2, vec![round(1, Failed, vec![]), round(2, Delivered, vec![])], Some(40 + 110)),
        validated(3, vec![round(1, Delivered, vec![]), round(2, Delivered, vec![]), round(3, Delivered, vec![])], None),
    ];
    assert_eq!(figure(tasks(), Metric::TurnsPerValidationRound, Lang::En), ("Turns per validation round (average)", "50".into()));
    assert_eq!(figure(tasks(), Metric::TurnsPerValidationRound, Lang::Es), ("Turnos por ronda de validación (media)", "50".into()));
}

// spec: metrics-report/token-spend/turns-per-session [unit]
#[test]
fn turns_per_session_are_the_median_of_the_sessions_that_ended_this_week_and_long_ones_go_over_300() {
    let session = |days_ago: i64, steps| SessionSteps { ended_at: NOW - days_ago * DAY_MS, steps };
    let tasks = || vec![
        TaskRow { session_steps: vec![session(20, 900), session(5, 40), session(4, 603)], ..ended(3, vec![]) },
        TaskRow { session_steps: vec![session(2, 80), session(2, 120), session(1, 350)], ..ended(1, vec![]) },
    ];
    for (lang, median, long) in [
        (Lang::En, "Turns per session (median)", "Sessions over 300 turns"),
        (Lang::Es, "Turnos por sesión (mediana)", "Sesiones de más de 300 turnos"),
    ] {
        assert_eq!(figure(tasks(), Metric::TurnsPerSession, lang), (median, "120".into()));
        assert_eq!(figure(tasks(), Metric::LongSessions, lang), (long, "2".into()));
    }
}

// spec: metrics-report/token-spend/nothing-to-count [unit]
#[test]
fn a_week_with_no_merged_task_and_no_validation_round_reads_a_dash() {
    let tasks = || vec![
        spent(1, Outcome::Cancelled, false, Some(millions(50_000_000))),
        spent(2, Outcome::Done, false, Some(millions(30_000_000))),
        TaskRow { validator_steps: Some(0), ..ended(3, vec![]) },
    ];
    assert_eq!(figure(tasks(), Metric::TokensPerMergedTask, Lang::En), ("Tokens per merged task (average)", "—".into()));
    assert_eq!(figure(tasks(), Metric::TurnsPerValidationRound, Lang::En), ("Turns per validation round (average)", "—".into()));
}

fn costing(cost: Option<i64>, estimated_micros: i64) -> TaskRow {
    TaskRow { spend: Some(Spend { cost_micros: cost, estimated_micros, tokens: Tokens::default() }), ..ended(1, vec![]) }
}

fn costs(tasks: Vec<TaskRow>) -> alondra_core::metrics::report::MetricsReport {
    let inputs = MetricsInputs { now: NOW, tasks, ..MetricsInputs::default() };
    report(&inputs, &Query::parse("period=7d&compare=none").unwrap())
}

fn read_of(report: &alondra_core::metrics::report::MetricsReport, metric: Metric, lang: Lang) -> String {
    compared(report.value(metric).unwrap(), &report.query.compare, lang)
}

// spec: metrics-report/estimated-costs/total-says-its-estimated-part [unit]
#[test]
fn the_total_counts_both_and_says_which_part_is_estimated() {
    let report = costs(vec![costing(Some(380_000_000), 0), costing(Some(120_000_000), 120_000_000)]);
    for (lang, total, notice) in [
        (Lang::En, "$500", "$120 of the cost is estimated by Alondra"),
        (Lang::Es, "500 $", "120 $ del coste los ha estimado Alondra"),
    ] {
        assert_eq!(read_of(&report, Metric::CostTotal, lang), total);
        assert!(estimate_notice(&report, lang).contains(notice), "{}", estimate_notice(&report, lang));
    }
}

// spec: metrics-report/estimated-costs/nothing-estimated [unit]
#[test]
fn with_nothing_estimated_the_notice_is_as_before() {
    let report = costs(vec![costing(Some(380_000_000), 0)]);
    assert_eq!(estimate_notice(&report, Lang::En), "Provider's estimate, not your bill · measured in 1 of 1 task");
}

// spec: metrics-report/estimated-costs/averages-include-them [unit]
#[test]
fn the_averages_include_estimated_costs_and_leave_out_tasks_with_no_price() {
    let report = costs(vec![costing(Some(2_000_000), 0), costing(Some(4_000_000), 4_000_000), costing(None, 0)]);
    assert_eq!(read_of(&report, Metric::CostPerTask, Lang::En), "$3.00");
}

// spec: metrics-report/estimated-costs/model-row-is-marked [unit]
#[test]
fn the_row_of_a_model_with_estimated_costs_says_so() {
    let sums = Sums { tasks: 3, done: 3, clean: 2, costed: 3, cost_micros: 1_260_000, estimated_cost_micros: 1_260_000, ..Sums::default() };
    let group = Group { name: "codex/gpt-6.1-sol".into(), effort: None, figures: Figures { sums, ..Figures::default() } };
    assert_eq!(group_summary(&group, Lang::En), "3 tasks · 67% no rework · $0.42 per task on average, estimated");
    assert_eq!(group_summary(&group, Lang::Es), "3 tareas · 67 % sin retrabajo · 0,42 $ de media por tarea, estimado");
}

/// An answer of this week whose task started its next turn `minutes` later, if it did, and whose
/// first request wrote and read `cache` tokens.
fn answer(minutes: Option<i64>, cache: Option<(i64, i64)>) -> AnswerRow {
    let answered_at = NOW - DAY_MS;
    AnswerRow { project: None, answered_at, started_at: minutes.map(|minutes| answered_at + minutes * 60_000),
        written: cache.map(|(written, _)| written), read: cache.map(|(_, read)| read) }
}

fn answered(answers: &[AnswerRow], metric: Metric, lang: Lang) -> (&'static str, String) {
    let inputs = MetricsInputs { now: NOW, answers: answers.to_vec(), ..MetricsInputs::default() };
    let report = report(&inputs, &Query::parse("period=7d&compare=none").unwrap());
    (label(metric, lang), compared(report.value(metric).unwrap(), &Compare::None, lang))
}

// spec: metrics-report/answered-turns/wait-after-an-answer [unit]
#[test]
fn answers_and_the_median_wait_after_them_read_in_each_language() {
    let answers = [answer(Some(1), None), answer(Some(4), None), answer(Some(30), None)];
    for (lang, count, wait) in [(Lang::En, "Answers", "Wait after an answer (median)"), (Lang::Es, "Respuestas", "Espera tras una respuesta (mediana)")] {
        assert_eq!(answered(&answers, Metric::Answers, lang), (count, "3".into()));
        assert_eq!(answered(&answers, Metric::AnswerWait, lang), (wait, "4 min".into()));
    }
}

// spec: metrics-report/answered-turns/cold-resumes-after-an-answer [unit]
#[test]
fn cold_resumes_after_an_answer_read_in_each_language() {
    let answers = [answer(None, Some((2_000, 150_000))), answer(None, Some((3_000, 140_000))), answer(None, Some((90_000, 0)))];
    for (lang, name) in [(Lang::En, "Cold resumes after an answer"), (Lang::Es, "Reanudaciones en frío tras una respuesta")] {
        assert_eq!(answered(&answers, Metric::ColdAnswerResumes, lang), (name, "1".into()));
    }
}

// spec: metrics-report/answered-turns/answer-without-a-turn-yet [unit]
#[test]
fn an_answer_without_a_turn_yet_counts_but_gives_no_wait() {
    let answers = [answer(Some(2), None), answer(None, None)];
    assert_eq!(answered(&answers, Metric::Answers, Lang::En).1, "2");
    assert_eq!(answered(&answers, Metric::AnswerWait, Lang::En).1, "2 min");
}

// spec: metrics-report/answered-turns/nothing-to-count [unit]
#[test]
fn a_week_with_no_answer_reads_a_dash() {
    assert_eq!(answered(&[], Metric::AnswerWait, Lang::En), ("Wait after an answer (median)", "—".into()));
    assert_eq!(answered(&[], Metric::ColdAnswerResumes, Lang::En), ("Cold resumes after an answer", "—".into()));
}
