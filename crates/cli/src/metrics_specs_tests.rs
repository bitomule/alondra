use super::*;
use alondra_core::metrics::sdd::{SddRecord, SpecsLevel, StageEntry, report};
use alondra_view_model::Lang;

const DAY_MS: i64 = 24 * 60 * 60 * 1_000;
const NOW: i64 = 100 * DAY_MS;

fn record(id: &str, specs: SpecsLevel) -> SddRecord {
    SddRecord {
        task_id: id.into(), outcome: "done".into(), specs, staged: true, created_at: NOW - 3 * DAY_MS, first_delivery_at: None, done_at: NOW - DAY_MS,
        minutes_to_delivery: None, minutes_to_done: 90, validation_rounds: 1, unmet_before_delivery: 0, amendments_requested: 0, amendments_approved: 0,
        delivery_rejections: 0, reviewer_changes: 0, reopened: 0, fixes: 0, cost_micros: Some(1_000_000), cost_by_model: vec![],
        stages: vec![StageEntry { role: "implementer".into(), model: Some("sonnet".into()), effort: None, provider: None, runs: 1, tokens: None, cost_micros: None, models: vec![] }],
        trial_arm: None,
    }
}

fn sample(records: &[SddRecord]) -> SddReport {
    report(records, Period::Month, NOW)
}

// spec: sdd-record/query/json-shape [unit]
#[test]
fn json_prints_the_period_the_tasks_and_both_comparisons() {
    assert_eq!(path("30d").unwrap(), "/metrics/specs?period=30d");
    let printed = output(&sample(&[record("a", SpecsLevel::NoSpecs), record("b", SpecsLevel::Full), record("c", SpecsLevel::Full)]), true).unwrap();
    let json: serde_json::Value = serde_json::from_str(&printed).unwrap();
    assert_eq!(json["period"], "30d");
    assert_eq!(json["tasks"].as_array().unwrap().len(), 3);
    assert!(json["comparison"]["by_specs"].is_array() && json["comparison"]["by_implementer_model"].is_array());
}

// spec: sdd-record/query/empty [unit]
#[test]
fn a_period_with_no_ended_tasks_prints_empty_lists_and_succeeds() {
    let report = report(&[], Period::Week, NOW);
    let json: serde_json::Value = serde_json::from_str(&output(&report, true).unwrap()).unwrap();
    assert_eq!(json["tasks"], serde_json::json!([]));
    assert_eq!(json["comparison"], serde_json::json!({"by_specs": [], "by_implementer_model": []}));
    crate::i18n::set_for_this_thread(Lang::En);
    assert!(output(&report, false).unwrap().contains("No task ended in this period."));
}

#[test]
fn a_period_that_is_not_one_is_refused_before_asking_the_daemon() {
    crate::i18n::set_for_this_thread(Lang::En);
    assert!(path("1y").unwrap_err().to_string().contains("1y is not a period"));
}

#[test]
fn the_text_reads_as_two_tables_and_says_when_a_group_is_too_small() {
    crate::i18n::set_for_this_thread(Lang::En);
    let text = render(&sample(&[record("a", SpecsLevel::Full), record("b", SpecsLevel::Light)]));
    for expected in ["By specs", "By implementer model", "Cost (median)", "Cost (average)", "Validation rounds (average)", "Rework (share of tasks)", "$1.00", "full: 1 task, fewer than 20: not enough to compare"] {
        assert!(text.contains(expected), "{expected} missing from\n{text}");
    }
    crate::i18n::set_for_this_thread(Lang::Es);
    assert!(render(&sample(&[record("a", SpecsLevel::Full)])).contains("Coste (mediana)"));
}
