use alondra_spec_engine::{Code, Format, Kind, State, join_entries};

use crate::support::{billing, project, state};

const SUITE_ENTRY: &str = "specs/ledger/billing/suites/unit.toml";
const FULL_ENTRY: &str = "specs/ledger/billing/scenarios/billing.refunds/full.toml";

fn fingerprint(value: &str) -> String {
    format!("sha256:{}", value.repeat(64 / value.len()))
}

fn suite_line(fingerprints: &[String]) -> String {
    let quoted: Vec<String> = fingerprints.iter().map(|value| format!("\"{value}\"")).collect();
    format!("inputs = [{}]\n", quoted.join(", "))
}

fn record(kind: &str, inputs: &str, verdict: &str) -> String {
    format!("[[{kind}]]\ninputs = \"{inputs}\"\nverdict = \"{verdict}\"\n")
}

fn joined(path: &str, ours: &str, theirs: &str) -> String {
    joined_in(Format::Two, path, ours, theirs)
}

fn joined_in(format: Format, path: &str, ours: &str, theirs: &str) -> String {
    String::from_utf8(join_entries(path, format, ours.as_bytes(), theirs.as_bytes()).unwrap()).unwrap()
}

fn table(kind: &str, inputs: &str, verdict: &str) -> String {
    format!("[{kind}]\ninputs = \"{inputs}\"\nverdict = \"{verdict}\"\n")
}

fn many(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| fingerprint(value)).collect()
}

// spec: spec-engine-ledger-merge/ledger-merge/suites-keep-both-sides [unit]
#[test]
fn two_suite_entries_keep_the_fingerprints_of_both_sides() {
    let ours = suite_line(&many(&["b", "a"]));
    let theirs = suite_line(&many(&["c", "a"]));

    assert_eq!(joined(SUITE_ENTRY, &ours, &theirs), suite_line(&many(&["b", "c", "a"])));
}

// spec: spec-engine-ledger-merge/ledger-merge/newest-of-each-side-survives [unit]
#[test]
fn with_more_than_8_fingerprints_the_newest_of_each_side_are_kept() {
    let ours = many(&["01", "02", "03", "04", "05", "06", "07", "08"]);
    let theirs = many(&["f1", "f2", "f3", "f4", "f5", "f6", "f7", "f8"]);

    let bytes = joined(SUITE_ENTRY, &suite_line(&ours), &suite_line(&theirs));

    assert_eq!(bytes, suite_line(&many(&["01", "f1", "02", "f2", "03", "f3", "04", "f4"])));
}

// spec: spec-engine-ledger-merge/ledger-merge/scenario-records-keep-both-sides [unit]
#[test]
fn two_scenario_entries_keep_the_records_of_both_sides_kind_by_kind() {
    let (a, b, j, evidence) = (fingerprint("a"), fingerprint("b"), fingerprint("1"), fingerprint("e"));
    let ours = record("adequate", &a, "met");
    let judged = format!("[[judged]]\ninputs = \"{j}\"\nverdict = \"met\"\nevidence = [\"{evidence}\"]\n");
    let theirs = format!("{}\n{judged}", record("adequate", &b, "met"));

    let bytes = joined(FULL_ENTRY, &ours, &theirs);

    assert_eq!(bytes, format!("{}\n{}\n{judged}", record("adequate", &a, "met"), record("adequate", &b, "met")));
}

// spec: spec-engine-ledger-merge/ledger-merge/unmet-wins-at-the-same-fingerprint [unit]
#[test]
fn where_both_sides_judged_the_same_fingerprint_unmet_wins() {
    let a = fingerprint("a");
    for (ours, theirs, expected) in [("met", "met", "met"), ("met", "unmet", "unmet"), ("unmet", "met", "unmet")] {
        let bytes = joined(FULL_ENTRY, &record("adequate", &a, ours), &record("adequate", &a, theirs));

        assert_eq!(bytes, record("adequate", &a, expected), "{ours} and {theirs}");
    }
}

// spec: spec-engine-ledger-merge/ledger-merge/format-1-keeps-both-suite-fingerprints [unit]
#[test]
fn two_suite_entries_of_format_1_keep_both_fingerprints() {
    let one = |value: &str| format!("inputs = \"{}\"\n", fingerprint(value));

    assert_eq!(joined_in(Format::One, SUITE_ENTRY, &one("b"), &one("c")), suite_line(&many(&["b", "c"])));
}

// spec: spec-engine-ledger-merge/ledger-merge/format-1-keeps-every-record [unit]
#[test]
fn scenario_entries_of_format_1_keep_every_record_of_both_sides() {
    let judged = |digit: &str| {
        format!("{}evidence = [\"{}\"]\n", record("judged", &fingerprint(digit), "met"), fingerprint("e"))
    };
    let ours_judged: Vec<String> = ["1", "2", "3", "4", "5", "6", "7"].into_iter().map(judged).collect();
    let ours = format!("{}\n{}", record("adequate", &fingerprint("a"), "met"), ours_judged.join("\n"));
    let their_judged = format!("[judged]\ninputs = \"{}\"\nverdict = \"unmet\"\n", fingerprint("f"));
    let theirs = format!("{}\n{their_judged}", table("adequate", &fingerprint("b"), "met"));

    let bytes = joined_in(Format::One, FULL_ENTRY, &ours, &theirs);

    let mut expected = vec![record("adequate", &fingerprint("a"), "met"), record("adequate", &fingerprint("b"), "met")];
    expected.push(judged("1"));
    expected.push(record("judged", &fingerprint("f"), "unmet"));
    expected.extend(ours_judged[1..].iter().cloned());
    assert_eq!(bytes, expected.join("\n"));
    let tree = billing().with("alondra.toml", "format = 1\n\n[specs]\nenabled = true\n").with(FULL_ENTRY, &bytes);
    project(&tree);
}

// spec: spec-engine-ledger-merge/ledger-merge/format-1-one-fingerprint-stays-single [unit]
#[test]
fn sides_of_format_1_that_validated_the_same_fingerprint_join_into_one_table() {
    let a = fingerprint("a");

    let bytes = joined_in(Format::One, FULL_ENTRY, &table("adequate", &a, "met"), &table("adequate", &a, "unmet"));

    assert_eq!(bytes, table("adequate", &a, "unmet"));
}

// spec: spec-engine-ledger-merge/ledger-merge/format-1-sides-join [unit]
#[test]
fn a_side_written_by_format_1_joins_like_any_other() {
    let ours = include_str!("../fixtures/ledger/format-1/suite.toml");
    let theirs = suite_line(&many(&["b"]));

    assert_eq!(joined(SUITE_ENTRY, ours, &theirs), suite_line(&many(&["0123456789abcdef", "b"])));
}

// spec: spec-engine-ledger-merge/ledger-merge/joining-is-stable [unit]
#[test]
fn joining_an_entry_with_itself_changes_nothing() {
    let entry = include_str!("../fixtures/ledger/format-2/suite.toml");

    assert_eq!(joined(SUITE_ENTRY, entry, entry), entry);
    let scenario = include_str!("../fixtures/ledger/format-2/scenario.toml");
    assert_eq!(joined(FULL_ENTRY, scenario, scenario), scenario);
}

// spec: spec-engine-ledger-merge/ledger-merge/unreadable-side-is-not-joined [unit]
#[test]
fn a_side_the_engine_cannot_read_is_not_joined() {
    let ours = suite_line(&many(&["a"]));

    let refused = join_entries(SUITE_ENTRY, Format::Two, ours.as_bytes(), b"inputs = [\n").unwrap_err();

    assert_eq!(refused.code, Code::InvalidLedger);
    assert_eq!(refused.path, SUITE_ENTRY);
    assert!(refused.message.starts_with("their version: "), "{}", refused.message);
}

// spec: spec-engine-ledger-merge/ledger-merge/joined-entry-is-still-checked [unit]
#[test]
fn joining_does_not_make_the_merged_tree_valid() {
    let tree = billing();
    let merged = project(&tree).fingerprint("billing/unit", Kind::Suite).unwrap();
    let (b, c) = (fingerprint("b"), fingerprint("c"));
    assert!(merged != b && merged != c);

    let entry = joined(SUITE_ENTRY, &suite_line(&[b]), &suite_line(&[c]));
    let report = project(&tree.with(SUITE_ENTRY, &entry)).report(None);

    assert_eq!(state(&report, "billing/unit", Kind::Suite), State::Stale);
}
