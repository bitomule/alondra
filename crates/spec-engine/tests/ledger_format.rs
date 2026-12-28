use alondra_spec_engine::{Code, Evidence, Files, Kind, Verdict};
use alondra_spec_format_1_reader::read_entry;

use crate::support::{Tree, billing, in_format, problem, project, record_everything, rich};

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

// spec: spec-engine-ledger/ledger-format/format-1-suite [unit]
#[test]
fn a_suite_recorded_in_a_project_of_format_1_is_one_fingerprint() {
    let loaded = project(&billing());
    let b = loaded.fingerprint("billing/unit", Kind::Suite).unwrap();

    let entry = loaded.suite_passed("billing", "unit").unwrap();

    assert_eq!(entry.path, SUITE_ENTRY);
    assert_eq!(text(&entry.bytes), format!("inputs = \"{b}\"\n"));
}

// spec: spec-engine-ledger/ledger-format/format-1-scenario [unit]
#[test]
fn a_scenario_recorded_in_a_project_of_format_1_is_one_table_per_kind() {
    let loaded = project(&billing());
    let adequacy = loaded.fingerprint(FULL, Kind::Adequate).unwrap();

    let entry = loaded.verdict(FULL, Kind::Adequate, Verdict::Met, &[]).unwrap();

    assert_eq!(entry.path, FULL_ENTRY);
    assert_eq!(text(&entry.bytes), format!("[adequate]\ninputs = \"{adequacy}\"\nverdict = \"met\"\n"));
}

// spec: spec-engine-ledger/ledger-format/format-1-rewrites-a-longer-entry [unit]
#[test]
fn recording_in_a_project_of_format_1_onto_an_entry_of_format_2_keeps_one_fingerprint() {
    let tree = billing().with(SUITE_ENTRY, &format!("inputs = [\"{}\", \"{}\"]\n", fingerprint("b"), fingerprint("a")));
    let loaded = project(&tree);
    let c = loaded.fingerprint("billing/unit", Kind::Suite).unwrap();

    let entry = loaded.suite_passed("billing", "unit").unwrap();

    assert_eq!(text(&entry.bytes), format!("inputs = \"{c}\"\n"));
}

// spec: spec-engine-ledger/ledger-format/format-2-project-writes-lists [unit]
#[test]
fn a_suite_recorded_in_a_project_of_format_2_is_a_list() {
    let loaded = project(&in_format(billing(), 2));
    let b = loaded.fingerprint("billing/unit", Kind::Suite).unwrap();

    let entry = loaded.suite_passed("billing", "unit").unwrap();

    assert_eq!(text(&entry.bytes), format!("inputs = [\"{b}\"]\n"));
}

/// `rich()` with a test that declares the judged scenario, so its adequacy can be recorded too.
fn audited_with_a_test() -> Tree {
    rich().with("crates/billing/tests/audited.rs", "// spec: billing.refunds/audited\n#[test]\nfn shows_the_refund() {}\n")
}

fn held_record(table: &str, kind: &str, digit: &str) -> String {
    let evidence = if kind == "judged" { format!("evidence = [\"{}\"]\n", fingerprint("e")) } else { String::new() };
    format!("{table}\ninputs = \"{}\"\nverdict = \"met\"\n{evidence}", fingerprint(digit))
}

fn held_list(kind: &str, digits: &[&str]) -> String {
    digits.iter().map(|digit| held_record(&format!("[[{kind}]]"), kind, digit)).collect::<Vec<_>>().join("\n")
}

// spec: spec-engine-ledger/ledger-format/recording-keeps-the-other-kind [unit]
#[test]
fn recording_one_kind_keeps_every_record_of_the_other() {
    let capture = Evidence { name: "refund.png".to_string(), bytes: b"refund capture".to_vec() };
    for (format, recorded, other) in
        [(1, Kind::Adequate, "judged"), (1, Kind::Judged, "adequate"), (2, Kind::Adequate, "judged"), (2, Kind::Judged, "adequate")]
    {
        let held = held_list(other, &["a", "b", "c"]);
        let mut tree = in_format(audited_with_a_test(), format).with(AUDITED_ENTRY, &held);
        let evidence = if recorded == Kind::Judged { vec![capture.clone()] } else { Vec::new() };

        let entry = project(&tree).verdict(AUDITED, recorded, Verdict::Met, &evidence).unwrap();

        let written = text(&entry.bytes);
        let kept = if recorded == Kind::Adequate { written.ends_with(&held) } else { written.starts_with(&held) };
        assert!(kept, "format {format}, recording {recorded:?}:\n{written}");
        tree.apply(&entry);
        let other_kind = if recorded == Kind::Adequate { Kind::Judged } else { Kind::Adequate };
        assert_eq!(project(&tree).records(AUDITED, other_kind).len(), 3);
        assert_eq!(project(&tree).records(AUDITED, recorded).len(), 1);
    }
}

// spec: spec-engine-ledger/ledger-format/format-1-single-record-is-one-table [unit]
#[test]
fn a_list_of_one_record_that_is_not_recorded_goes_back_to_a_table_in_format_1() {
    let loaded = project(&audited_with_a_test().with(AUDITED_ENTRY, &held_list("judged", &["a"])));
    let adequacy = loaded.fingerprint(AUDITED, Kind::Adequate).unwrap();

    let entry = loaded.verdict(AUDITED, Kind::Adequate, Verdict::Met, &[]).unwrap();

    let adequate = format!("[adequate]\ninputs = \"{adequacy}\"\nverdict = \"met\"\n");
    assert_eq!(text(&entry.bytes), format!("{adequate}\n{}", held_record("[judged]", "judged", "a")));
}

// spec: spec-engine-ledger/ledger-format/repeated-table-says-how-to-repair [unit]
#[test]
fn a_file_that_repeats_a_table_says_how_to_repair_it_without_losing_a_record() {
    for (kind, path, subject, checked) in [
        ("adequate", AUDITED_ENTRY, AUDITED, Kind::Adequate),
        ("judged", AUDITED_ENTRY, AUDITED, Kind::Judged),
        ("reference", OVERVIEW_ENTRY, "billing.overview", Kind::Reference),
    ] {
        let header = format!("[{kind}]");
        let broken = [held_record(&header, kind, "a"), held_record(&header, kind, "b")].join("\n");
        let second = broken.lines().enumerate().filter(|(_, line)| *line == header).nth(1).unwrap().0 + 1;

        let found = problem(&audited_with_a_test().with(path, &broken));

        assert_eq!((found.code, found.path.as_str(), found.line), (Code::InvalidLedger, path, second));
        assert_eq!(found.message, format!("the table {header} is repeated: write each {header} header of this file as [{header}], which keeps every record"));
        let repaired = broken.replace(&header, &format!("[{header}]"));
        assert_eq!(project(&audited_with_a_test().with(path, &repaired)).records(subject, checked).len(), 2);
    }
}

// spec: spec-engine-ledger/ledger-format/format-1-reader-reads-what-is-written [unit]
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
