use super::*;

const NOW: Millis = 100 * DAY_MS;

fn record(id: &str, specs: SpecsLevel, cost: Option<i64>) -> SddRecord {
    SddRecord {
        task_id: id.into(), outcome: "done".into(), specs, staged: true, created_at: NOW - 3 * DAY_MS, first_delivery_at: Some(NOW - 2 * DAY_MS),
        done_at: NOW - DAY_MS, minutes_to_delivery: Some(60), minutes_to_done: 120, validation_rounds: 1, unmet_before_delivery: 0,
        amendments_requested: 0, amendments_approved: 0, delivery_rejections: 0, reviewer_changes: 0, reopened: 0, fixes: 0,
        cost_micros: cost, cost_by_model: vec![], stages: vec![stage("implementer", "sonnet")], trial_arm: None,
    }
}

fn stage(role: &str, model: &str) -> StageEntry {
    StageEntry { role: role.into(), model: Some(model.into()), effort: None, provider: None, runs: 1, tokens: None, cost_micros: None, models: vec![] }
}

fn group_of<'a>(groups: &'a [Group], name: &str) -> &'a Group {
    groups.iter().find(|group| group.group == name).unwrap()
}

// spec: sdd-record/query/json-shape [unit]
#[test]
fn the_report_has_the_period_the_tasks_and_both_comparisons() {
    let records = [record("a", SpecsLevel::NoSpecs, None), record("b", SpecsLevel::Full, Some(1_000_000)), record("c", SpecsLevel::Full, Some(2_000_000))];
    let json = serde_json::to_value(report(&records, Period::Month, NOW)).unwrap();
    assert_eq!(json["period"], "30d");
    assert_eq!(json["tasks"].as_array().unwrap().len(), 3);
    assert!(json["comparison"]["by_specs"].is_array());
    assert!(json["comparison"]["by_implementer_model"].is_array());
}

// spec: sdd-record/query/group-figures [unit]
#[test]
fn every_group_carries_the_same_figures() {
    let json = serde_json::to_value(report(&[record("a", SpecsLevel::Light, Some(1_000_000))], Period::All, NOW)).unwrap();
    for comparison in ["by_specs", "by_implementer_model"] {
        let group = &json["comparison"][comparison][0];
        for key in ["group", "tasks", "enough", "cost_usd_median", "cost_usd_average", "tasks_with_cost", "minutes_to_delivery_median",
            "validation_rounds_average", "unmet_before_delivery_average", "amendments_requested_average", "delivery_rejections_average", "rework_share", "clean_share"] {
            assert!(group.get(key).is_some(), "{key} missing from {group}");
        }
    }
}

// spec: sdd-record/query/shares [unit]
#[test]
fn rework_and_clean_shares_count_tasks_not_events() {
    let mut reopened = record("a", SpecsLevel::Full, None);
    reopened.reopened = 2;
    let mut fixed = record("b", SpecsLevel::Full, None);
    fixed.fixes = 1;
    let mut sent_back = record("c", SpecsLevel::Full, None);
    sent_back.delivery_rejections = 1;
    let report = report(&[reopened, fixed, sent_back, record("d", SpecsLevel::Full, None)], Period::All, NOW);
    let full = group_of(&report.comparison.by_specs, "full");
    assert_eq!((full.rework_share, full.clean_share), (0.5, 0.25));
}

// spec: sdd-record/query/unknown-cost-left-out [unit]
#[test]
fn a_task_with_unknown_cost_is_left_out_of_the_cost_figures_only() {
    let report = report(&[record("a", SpecsLevel::Light, Some(3_000_000)), record("b", SpecsLevel::Light, None)], Period::All, NOW);
    let light = group_of(&report.comparison.by_specs, "light");
    assert_eq!((light.tasks, light.tasks_with_cost, light.cost_usd_median), (2, 1, Some(3.0)));
}

// spec: sdd-record/query/by-implementer-model [unit]
#[test]
fn tasks_with_approved_specs_are_compared_by_their_implementers_model() {
    let mut opus = record("c", SpecsLevel::Full, None);
    opus.stages = vec![stage("author", "opus"), stage("implementer", "opus")];
    let mut free = record("d", SpecsLevel::NoSpecs, None);
    free.stages = vec![stage("single", "haiku")];
    let report = report(&[record("a", SpecsLevel::Light, None), record("b", SpecsLevel::Light, None), opus, free], Period::All, NOW);
    let models = &report.comparison.by_implementer_model;
    assert_eq!(models.iter().map(|group| (group.group.as_str(), group.tasks)).collect::<Vec<_>>(), [("opus", 1), ("sonnet", 2)]);
}

// spec: sdd-record/query/enough [unit]
#[test]
fn a_group_is_enough_to_compare_from_twenty_tasks() {
    for (count, enough) in [(19, false), (20, true)] {
        let records: Vec<SddRecord> = (0..count).map(|n| record(&format!("t{n}"), SpecsLevel::Full, None)).collect();
        assert_eq!(report(&records, Period::All, NOW).comparison.by_specs[0].enough, enough, "{count} tasks");
    }
}

// spec: sdd-record/query/empty [unit]
#[test]
fn a_period_without_ended_tasks_answers_with_empty_lists() {
    let mut old = record("old", SpecsLevel::Full, None);
    old.done_at = NOW - 20 * DAY_MS;
    let report = report(&[old], Period::Week, NOW);
    assert!(report.tasks.is_empty() && report.comparison.by_specs.is_empty() && report.comparison.by_implementer_model.is_empty());
}

#[test]
fn dollars_travel_as_dollars_and_come_back_as_micros() {
    let mut task = record("a", SpecsLevel::Full, Some(2_000_000));
    task.stages[0].cost_micros = None;
    let back: SddRecord = serde_json::from_value(serde_json::to_value(&task).unwrap()).unwrap();
    assert_eq!(back, task);
    assert_eq!(serde_json::to_value(&task).unwrap()["cost_usd"], 2.0);
}
