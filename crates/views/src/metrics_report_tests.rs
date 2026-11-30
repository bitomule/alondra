//! How each figure of the metrics report and its change read.
use alondra_core::metrics::report::{Figures, Group, Metric, Sums, Unit, Value, change};

use crate::Lang;
use crate::metrics::{compared, group_summary, label, shown};

fn value(metric: Metric, now: f64, before: f64) -> Value {
    Value { metric, value: Some(now), previous: Some(before), change: change(now, before), better: None }
}

// spec: metrics-report.figures/share-moves-in-points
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
        assert_eq!(compared(&value(Metric::Clean, now, before), lang), text);
    }
}

// spec: metrics-report.figures/other-units-move-in-percent
#[test]
fn every_other_unit_moves_as_a_percentage_of_the_figure_before() {
    assert_eq!(compared(&value(Metric::CostPerTask, 2_000_000.0, 4_000_000.0), Lang::Es), "2,00 $ · antes 4,00 $ (-50 %)");
}

// spec: metrics-report.figures/average-or-median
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

// spec: metrics-report.figures/group-row-says-average
#[test]
fn a_group_row_says_its_cost_per_task_is_an_average() {
    let sums = Sums { tasks: 3, done: 3, clean: 2, costed: 3, cost_micros: 1_260_000, ..Sums::default() };
    let group = Group { name: "sonnet".into(), effort: None, figures: Figures { sums, ..Figures::default() } };
    assert_eq!(group_summary(&group, Lang::Es), "3 tareas · 67 % sin retrabajo · 0,42 $ de media por tarea");
    assert_eq!(group_summary(&group, Lang::En), "3 tasks · 67% no rework · $0.42 per task on average");
}

// spec: metrics-report.figures/tokens-in-millions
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

const METRICS_REPORT_BOUNDARY: &str = include_str!("../../../specs/metrics-report/boundary.toml");

// spec: metrics-report.boundary/depends-on-no-component
#[test]
fn the_metrics_report_depends_on_no_other_component() {
    let listed: Vec<&str> = METRICS_REPORT_BOUNDARY.lines().filter_map(|line| line.strip_prefix("depends_on")).map(|rest| rest.trim_start().trim_start_matches('=').trim()).collect();
    assert_eq!(listed, ["[]"], "the metrics report");
}
