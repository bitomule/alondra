use alondra_spec_engine::{Code, Coverage, read_settings};

use crate::support::{BOUNDARY, BOUNDARY_PATH, REFUNDS_PATH, SETTINGS, Tree, billing, codes, line_of, project};

fn settings_with(ignore: &str) -> String {
    format!("{SETTINGS}\n")
        .replace("[specs]\nenabled = true\n", &format!("[specs]\nenabled = true\nignore = {ignore}\n"))
}

fn covered_by(component: &str) -> Coverage {
    Coverage::Covered { component: Some(component.to_string()) }
}

fn with_boundary(extra: &str) -> Tree {
    let mut tree = billing();
    for promise in ["data", "surface"].into_iter().filter(|promise| extra.starts_with(*promise)) {
        let refunds = tree.text(REFUNDS_PATH);
        let scenario = format!("\n  @id:{promise}-promise @boundary:{promise}\n  Scenario: Billing keeps its {promise}\n    Given the billing crate\n    When its {promise} is read\n    Then it holds what it promises\n");
        tree.put(REFUNDS_PATH, &format!("{refunds}{scenario}"));
        tree.put(&format!("crates/billing/tests/{promise}.rs"), &format!("// spec: billing.refunds/{promise}-promise\n#[test]\nfn {promise}() {{}}\n"));
    }
    tree.put("specs/billing/surface.txt", "fn refund()\n");
    tree.put(BOUNDARY_PATH, &BOUNDARY.replacen("owns =", &format!("{extra}\nowns ="), 1));
    tree
}

// spec: spec-engine-coverage/coverage/owned-file-is-covered [unit]
#[test]
fn a_file_a_component_owns_is_covered_by_it() {
    let loaded = project(&billing());

    assert_eq!(loaded.classify("crates/billing/src/lib.rs"), covered_by("billing"));
}

// spec: spec-engine-coverage/coverage/boundary-paths-cover [unit]
#[test]
fn every_path_a_boundary_names_is_covered() {
    let cases = [
        ("inputs = [\"tools/rates.py\"]", "tools/rates.py"),
        ("data = [\"data/billing/**\"]", "data/billing/2026.json"),
        ("fixtures = [\"fixtures/billing/**\"]", "fixtures/billing/order.json"),
        ("surface = \"specs/billing/surface.txt\"", "specs/billing/surface.txt"),
    ];
    for (declaration, path) in cases {
        let loaded = project(&with_boundary(declaration));
        assert_eq!(loaded.classify(path), covered_by("billing"), "{declaration}");
    }
    let mut tree = billing();
    tree.edit(BOUNDARY_PATH, "crates/billing/tests/**/*.rs", "tests/billing_test.rs");
    assert_eq!(project(&tree).classify("tests/billing_test.rs"), covered_by("billing"));
}

// spec: spec-engine-coverage/coverage/spec-folders-are-covered [unit]
#[test]
fn the_files_of_the_specs_themselves_are_covered_by_no_component() {
    let loaded = project(&billing());

    for path in ["specs/billing/refunds.feature", "docs/decisions/refunds.md", "docs/reference/billing.md", "alondra.toml"] {
        assert_eq!(loaded.classify(path), Coverage::Covered { component: None }, "{path}");
    }
}

// spec: spec-engine-coverage/coverage/ignored-by-pattern [unit]
#[test]
fn a_file_an_ignore_pattern_matches_is_ignored() {
    let mut tree = billing();
    tree.put("alondra.toml", &settings_with("[\".musts/**\", \"Cargo.lock\"]"));
    let loaded = project(&tree);

    assert_eq!(loaded.classify(".musts/ledger/a1.json"), Coverage::Ignored);
    assert_eq!(loaded.classify("Cargo.lock"), Coverage::Ignored);
    assert_eq!(loaded.classify("crates/billing/Cargo.lock"), covered_by("billing"));
    assert_eq!(loaded.classify("crates/other/Cargo.lock"), Coverage::Uncovered);
}

// spec: spec-engine-coverage/coverage/owned-beats-ignored [unit]
#[test]
fn a_boundary_wins_over_the_ignore_list() {
    let mut tree = billing();
    tree.put("alondra.toml", &settings_with("[\"crates/**/generated.rs\"]"));

    assert_eq!(project(&tree).classify("crates/billing/src/generated.rs"), covered_by("billing"));
}

// spec: spec-engine-coverage/coverage/uncovered-file [unit]
#[test]
fn a_file_nothing_names_is_uncovered() {
    let mut tree = billing();
    tree.put("alondra.toml", &settings_with("[\".musts/**\"]"));

    assert_eq!(project(&tree).classify("tools/report.py"), Coverage::Uncovered);
}

// spec: spec-engine-coverage/coverage/no-ignore-key [unit]
#[test]
fn settings_without_an_ignore_list_ignore_nothing() {
    let text = "format = 1\n\n[specs]\nenabled = true\n";
    assert!(read_settings(Some(text.as_bytes())).unwrap().specs.ignore.is_empty());

    assert_eq!(project(&billing()).classify(".musts/ledger/a1.json"), Coverage::Uncovered);
}

// spec: spec-engine-coverage/coverage/ignore-pattern-outside-repository [unit]
#[test]
fn an_ignore_pattern_that_is_not_a_path_of_the_repository_is_refused_at_its_line() {
    for (value, code) in [
        ("[\"../shared\"]", Code::PathOutsideRepository),
        ("[\"/etc/**\"]", Code::PathOutsideRepository),
        ("\".musts/**\"", Code::InvalidSettings),
    ] {
        let text = settings_with(value);
        let problems = read_settings(Some(text.as_bytes())).expect_err(value);

        assert_eq!(codes(&problems), [code], "{value}: {problems:#?}");
        assert_eq!(problems[0].path, "alondra.toml", "{value}");
        assert_eq!(problems[0].line, line_of(&text, "ignore ="), "{value}");
    }
}

// spec: spec-engine-coverage/coverage/classifying-reads-no-file [unit]
#[test]
fn classifying_many_paths_asks_the_caller_for_no_file() {
    let tree = billing();
    let loaded = project(&tree);
    tree.forget_reads();

    for number in 0..5000 {
        loaded.classify(&format!("tools/generated/{number}.json"));
    }

    assert!(tree.reads().is_empty(), "{:?}", tree.reads());
}
