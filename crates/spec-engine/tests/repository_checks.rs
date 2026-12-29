use alondra_spec_engine::{Kind, Verdict};

use crate::repository_check::failures;
use crate::support::{OVERVIEW_PATH, Tree, billing, project, rich, test_file};

const SUITE_ENTRY: &str = "specs/ledger/billing/suites/unit.toml";

fn with_suite_passed(mut tree: Tree) -> Tree {
    let entry = project(&tree).suite_passed("billing", "unit").unwrap();
    tree.apply(&entry);
    tree
}

// spec: spec-engine-ledger-merge/repository-check/missing-judgment-passes [unit]
#[test]
fn judgments_not_recorded_yet_do_not_fail_the_check() {
    let tree = with_suite_passed(rich());
    let report = project(&tree).report(None);
    assert!(report.items.iter().any(|item| item.subject == "billing.refunds/full" && item.kind == Kind::Adequate && item.state.as_str() == "missing"));
    assert!(report.items.iter().any(|item| item.subject == "billing.overview" && item.kind == Kind::Reference && item.state.as_str() == "missing"));

    assert_eq!(failures(&tree, &[]), Vec::<String>::new());
}

// spec: spec-engine-ledger-merge/repository-check/missing-judgment-passes [unit]
#[test]
fn judgments_recorded_at_an_older_fingerprint_do_not_fail_the_check() {
    let mut tree = with_suite_passed(rich());
    for (subject, kind) in [("billing.refunds/full", Kind::Adequate), ("billing.overview", Kind::Reference)] {
        let entry = project(&tree).verdict(subject, kind, Verdict::Met, &[]).unwrap();
        tree.apply(&entry);
    }
    tree.edit("crates/billing/tests/full.rs", "{}", "{ assert!(true) }");
    tree.edit(OVERVIEW_PATH, "paid.", "paid, in full or in part.");
    let tree = with_suite_passed(tree);

    let report = project(&tree).report(None);
    let state = |subject: &str, kind: Kind| report.items.iter().find(|item| item.subject == subject && item.kind == kind).map(|item| item.state.as_str());
    assert_eq!(state("billing.refunds/full", Kind::Adequate), Some("stale"));
    assert_eq!(state("billing.overview", Kind::Reference), Some("stale"));

    assert_eq!(failures(&tree, &[]), Vec::<String>::new());
}

// spec: spec-engine-ledger-merge/repository-check/stale-suite-fails [unit]
#[test]
fn a_suite_without_a_pass_fails_the_check() {
    let found = failures(&billing(), &[]);

    assert!(found.iter().any(|line| line == "missing suite billing/unit"), "{found:#?}");
}

// spec: spec-engine-ledger-merge/repository-check/stale-suite-fails [unit]
#[test]
fn a_suite_whose_pass_is_at_an_older_fingerprint_fails_the_check() {
    let mut tree = with_suite_passed(billing());
    assert!(!failures(&tree, &[]).iter().any(|line| line.ends_with("suite billing/unit")));

    tree.put("crates/billing/src/lib.rs", "pub fn refund() { todo!() }\n");
    let found = failures(&tree, &[]);

    assert!(found.iter().any(|line| line == "stale suite billing/unit"), "{found:#?}");
}

// spec: spec-engine-ledger-merge/repository-check/unmet-judgment-fails [unit]
#[test]
fn a_judgment_recorded_unmet_fails_the_check() {
    let mut tree = with_suite_passed(billing());
    let entry = project(&tree).verdict("billing.refunds/full", Kind::Adequate, Verdict::Unmet, &[]).unwrap();
    tree.apply(&entry);

    assert_eq!(failures(&tree, &[]), ["unmet adequate billing.refunds/full"]);
}

// spec: spec-engine-ledger-merge/repository-check/unreadable-ledger-fails [unit]
#[test]
fn a_ledger_the_branch_cannot_read_fails_the_check() {
    let tree = with_suite_passed(billing()).with(SUITE_ENTRY, "inputs = [\n");

    let found = failures(&tree, &[]);

    assert_eq!(found.len(), 1, "{found:#?}");
    assert!(found[0].starts_with(&format!("the specs do not load: invalid_ledger {SUITE_ENTRY}: ")), "{found:#?}");
}

// spec: spec-engine-ledger-merge/repository-check/leftover-fails [unit]
#[test]
fn a_ledger_file_of_nothing_fails_the_check() {
    let gone = "specs/ledger/billing/scenarios/billing.refunds/gone.toml";
    let tree = with_suite_passed(billing()).with(gone, "[adequate]\ninputs = \"sha256:5f2b9c0e7a14d3368b1e4f0a9c7d2e5b8a3f6c1d0e9b8a7f6e5d4c3b2a190807\"\nverdict = \"met\"\n");

    assert_eq!(failures(&tree, &[]), [format!("a ledger file of nothing: {gone}")]);
}

// spec: spec-engine-ledger-merge/repository-check/line-reference-fails [unit]
#[test]
fn a_document_that_cites_a_line_fails_the_check_even_for_a_component_left_out() {
    let mut tree = billing();
    tree.edit("specs/billing/boundary.toml", "owns = [\"crates/billing/**\"]", "owns = [\"crates/billing/**\", \"docs/billing.md\"]");
    tree.put("docs/billing.md", "# Billing\nSee src/refunds.rs:42\n");
    let tree = with_suite_passed(tree);
    let cited = ["a line citation: docs/billing.md:2: src/refunds.rs:42".to_owned()];

    assert_eq!(failures(&tree, &[]), cited);
    assert_eq!(failures(&tree, &["billing"]), cited);
}

// spec: spec-engine-ledger-merge/repository-check/untested-scenario-fails [unit]
#[test]
fn a_scenario_no_test_declares_fails_the_check() {
    let tree = with_suite_passed(billing().with("crates/billing/tests/full.rs", "#[test]\nfn refunds_in_full() {}\n"));

    let failed = failures(&tree, &[]);

    assert!(failed.len() == 1 && failed[0].contains("billing.refunds/full"), "{failed:?}");
}

// spec: spec-engine-ledger-merge/repository-check/test-outside-its-suite-fails [unit]
#[test]
fn a_scenario_whose_test_no_suite_runs_fails_the_check() {
    let mut tree = billing();
    tree.remove("crates/billing/tests/full.rs");
    tree.put("crates/billing/outside/full.rs", &test_file("billing.refunds/full", "refunds_in_full"));
    let tree = with_suite_passed(tree);

    let failed = failures(&tree, &[]);

    assert!(failed.len() == 1 && failed[0].contains("billing.refunds/full"), "{failed:?}");
}
