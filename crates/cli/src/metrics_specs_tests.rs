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

// spec: sdd-record/query/json-shape
#[test]
fn json_prints_the_period_the_tasks_and_both_comparisons() {
    assert_eq!(path("30d").unwrap(), "/metrics/specs?period=30d");
    let printed = output(&sample(&[record("a", SpecsLevel::NoSpecs), record("b", SpecsLevel::Full), record("c", SpecsLevel::Full)]), true).unwrap();
    let json: serde_json::Value = serde_json::from_str(&printed).unwrap();
    assert_eq!(json["period"], "30d");
    assert_eq!(json["tasks"].as_array().unwrap().len(), 3);
    assert!(json["comparison"]["by_specs"].is_array() && json["comparison"]["by_implementer_model"].is_array());
}

// spec: sdd-record/query/empty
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

fn implemented_by(model: &str, id: String) -> SddRecord {
    let mut record = record(&id, SpecsLevel::Full);
    record.stages[0].model = Some(model.into());
    record
}

/// The lines of the table under `title`: its header, and each row with the lines under it.
fn table_under<'a>(text: &'a str, title: &str) -> Vec<&'a str> {
    text.lines().skip_while(|line| !line.starts_with(title)).skip(1).take_while(|line| !line.is_empty()).collect()
}

// spec: sdd-record/query/readable-text
#[test]
fn the_text_reads_as_two_tables_and_says_only_of_the_small_group_that_it_is_too_small() {
    let mut records: Vec<SddRecord> = (0..19).map(|at| implemented_by("opus", format!("few-{at}"))).chain((0..20).map(|at| implemented_by("sonnet", format!("enough-{at}")))).collect();
    for record in &mut records[..19] {
        record.specs = SpecsLevel::Light;
    }
    for (lang, titles, named, too_few) in [
        (Lang::En, ["By specs", "By implementer model"], ["(median", "(average)"], "19 tasks, fewer than 20: not enough to compare"),
        (Lang::Es, ["Por specs", "Por modelo del implementador"], ["(mediana", "(media)"], "19 tareas, menos de 20: no bastan para comparar"),
    ] {
        crate::i18n::set_for_this_thread(lang);
        let text = render(&sample(&records));
        for (title, small, large) in [(titles[0], "light", "full"), (titles[1], "opus", "sonnet")] {
            let lines = table_under(&text, title);
            assert_eq!(lines.len(), 4, "a header, two rows and one line under the small one:\n{text}");
            for word in named {
                assert!(lines[0].contains(word), "{word} missing from {}", lines[0]);
            }
            let columns = |line: &str| line.trim().split("  ").filter(|cell| !cell.trim().is_empty()).map(|cell| cell.trim().to_owned()).collect::<Vec<_>>();
            assert_eq!(columns(lines[0]).len(), 11, "{}", lines[0]);
            for (group, tasks) in [(small, "19"), (large, "20")] {
                let rows: Vec<_> = lines[1..].iter().map(|line| columns(line)).filter(|row| row.len() > 1 && row[0] == group).collect();
                assert_eq!(rows.len(), 1, "one row for {group}:\n{text}");
                assert_eq!((rows[0].len(), rows[0][1].as_str(), rows[0][2].as_str()), (11, tasks, "$1.00"));
            }
            let row = lines.iter().position(|line| line.trim_start().starts_with(&format!("{small} "))).expect("the small group's row");
            assert_eq!(lines[row + 1].trim(), format!("{small}: {too_few}"));
        }
        assert_eq!(text.matches(too_few).count(), 2, "one line for each comparison:\n{text}");
    }
}
