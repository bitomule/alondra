use alondra_spec_engine::{Files, Kind, Verdict};
use alondra_spec_format_1_reader::read_entry;

use crate::support::{billing, in_format, project, record_everything, rich};

const FULL: &str = "billing.refunds/full";
const SUITE_ENTRY: &str = "specs/ledger/billing/suites/unit.toml";
const FULL_ENTRY: &str = "specs/ledger/billing/scenarios/billing.refunds/full.toml";
const AUDITED: &str = "billing.refunds/audited";
const AUDITED_ENTRY: &str = "specs/ledger/billing/scenarios/billing.refunds/audited.toml";
const OVERVIEW_ENTRY: &str = "specs/ledger/reference/billing.overview.toml";

fn text(bytes: &[u8]) -> String {
    String::from_utf8(bytes.to_vec()).unwrap()
}

fn fingerprint(value: &str) -> String {
    format!("sha256:{}", value.repeat(64 / value.len()))
}

// spec: spec-engine/ledger-format/format-1-suite [unit]
#[test]
fn a_suite_recorded_in_a_project_of_format_1_is_one_fingerprint() {
    let loaded = project(&billing());
    let b = loaded.fingerprint("billing/unit", Kind::Suite).unwrap();

    let entry = loaded.suite_passed("billing", "unit").unwrap();

    assert_eq!(entry.path, SUITE_ENTRY);
    assert_eq!(text(&entry.bytes), format!("inputs = \"{b}\"\n"));
}

// spec: spec-engine/ledger-format/format-1-scenario [unit]
#[test]
fn a_scenario_recorded_in_a_project_of_format_1_is_one_table_per_kind() {
    let loaded = project(&billing());
    let adequacy = loaded.fingerprint(FULL, Kind::Adequate).unwrap();

    let entry = loaded.verdict(FULL, Kind::Adequate, Verdict::Met, &[]).unwrap();

    assert_eq!(entry.path, FULL_ENTRY);
    assert_eq!(text(&entry.bytes), format!("[adequate]\ninputs = \"{adequacy}\"\nverdict = \"met\"\n"));
}

// spec: spec-engine/ledger-format/format-1-rewrites-a-longer-entry [unit]
#[test]
fn recording_in_a_project_of_format_1_onto_an_entry_of_format_2_keeps_one_fingerprint() {
    let tree = billing().with(SUITE_ENTRY, &format!("inputs = [\"{}\", \"{}\"]\n", fingerprint("b"), fingerprint("a")));
    let loaded = project(&tree);
    let c = loaded.fingerprint("billing/unit", Kind::Suite).unwrap();

    let entry = loaded.suite_passed("billing", "unit").unwrap();

    assert_eq!(text(&entry.bytes), format!("inputs = \"{c}\"\n"));
}

// spec: spec-engine/ledger-format/format-2-project-writes-lists [unit]
#[test]
fn a_suite_recorded_in_a_project_of_format_2_is_a_list() {
    let loaded = project(&in_format(billing(), 2));
    let b = loaded.fingerprint("billing/unit", Kind::Suite).unwrap();

    let entry = loaded.suite_passed("billing", "unit").unwrap();

    assert_eq!(text(&entry.bytes), format!("inputs = [\"{b}\"]\n"));
}

// spec: spec-engine/ledger-format/format-1-reader-reads-what-is-written [unit]
#[test]
fn the_reader_of_format_1_reads_every_entry_a_project_of_format_1_writes() {
    let mut tree = rich();
    record_everything(&mut tree);
    let loaded = project(&tree);
    let ledger: Vec<String> = tree.paths().into_iter().filter(|path| path.starts_with("specs/ledger/")).collect();

    let read = |path: &str| read_entry("specs", path, &tree.read(path).unwrap()).expect("a ledger path").unwrap_or_else(|problem| panic!("{path}: {problem:?}"));

    for path in &ledger {
        read(path);
    }
    let suite = read(SUITE_ENTRY).suite.unwrap();
    assert_eq!((suite.inputs, suite.verdict), (loaded.fingerprint("billing/unit", Kind::Suite).unwrap(), None));
    let adequate = read(FULL_ENTRY).adequate.unwrap();
    assert_eq!((adequate.inputs, adequate.verdict), (loaded.fingerprint(FULL, Kind::Adequate).unwrap(), Some(Verdict::Met)));
    let judged = read(AUDITED_ENTRY).judged.unwrap();
    assert_eq!((judged.inputs, judged.verdict), (loaded.fingerprint(AUDITED, Kind::Judged).unwrap(), Some(Verdict::Met)));
    assert_eq!(judged.evidence.len(), 1);
    let reference = read(OVERVIEW_ENTRY).reference.unwrap();
    assert_eq!((reference.inputs, reference.verdict), (loaded.fingerprint("billing.overview", Kind::Reference).unwrap(), Some(Verdict::Met)));
}
