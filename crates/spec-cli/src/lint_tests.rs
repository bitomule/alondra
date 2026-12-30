use std::path::Path;

use alondra_spec_engine::LintLimits;
use serde_json::Value;

use super::{CITES_LINES, CLEAN, SpecCmd, UNREADABLE, run_in};
use crate::i18n::{Lang, set_for_this_thread};
use crate::test_support::Directory;

const SETTINGS: &str = "format = 1\n\n[specs]\nenabled = true\n";
const BOUNDARY: &str = "id = \"billing\"\nowns = [\"crates/billing/**\"]\n\n[[suite]]\nid = \"unit\"\nrun = [\"true\"]\ntests = [\"crates/billing/tests/*.rs\"]\n";
const REFUNDS: &str = "@spec:billing.refunds
Feature: Refunds return the money

  @id:looks-right @judged
  Scenario: The receipt reads well
    Given a refunded order
    Then its receipt reads well

  @id:full @boundary:dependencies
  Scenario: Full refund
    Given a paid order of 30 EUR
    When the order is refunded
    Then the customer receives 30 EUR
";

fn checkout(boundary: &str) -> (Directory, Vec<String>) {
    let root = Directory::new();
    let files = [
        ("alondra.toml", SETTINGS),
        ("specs/billing/boundary.toml", boundary),
        ("specs/billing/refunds.feature", REFUNDS),
        ("crates/billing/src/lib.rs", "pub fn refund() {}\n"),
        ("crates/billing/tests/full.rs", "fn refunds_in_full() {}\n"),
    ];
    for (path, text) in files {
        let file = root.join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    }
    (root, files.iter().map(|(path, _)| (*path).to_owned()).collect())
}

fn linted(root: &Path, paths: Vec<String>, owned_files: usize, json: bool) -> (i32, String) {
    set_for_this_thread(Lang::En);
    let limits = LintLimits::default();
    let command = SpecCmd::Lint { max_owned_files: owned_files, max_document_lines: limits.document_lines, max_shared_inputs: limits.shared_inputs };
    let mut out = vec![];
    let code = run_in(root, paths, command, json, &mut out).unwrap();
    (code, String::from_utf8(out).unwrap())
}

// spec: spec-cli/lint/warnings-with-their-place
#[test]
fn lint_prints_each_warning_at_its_file_and_line_and_ends_well() {
    let (root, paths) = checkout(BOUNDARY);

    let (code, out) = linted(&root, paths, 1, false);

    assert_eq!(code, CLEAN);
    assert!(out.contains("specs/billing/boundary.toml:5: catch_all_suite: billing/unit: the suite rests on all 2 files its component owns, more than 1,"), "{out}");
    assert!(out.contains("specs/billing/refunds.feature:5: whole_component_judgment: billing.refunds/looks-right: "), "{out}");
    assert!(out.ends_with("2 warnings\n"), "{out}");
}

// spec: spec-cli/lint/warnings-with-their-place
#[test]
fn lint_takes_its_limits_from_the_command() {
    let (root, paths) = checkout(BOUNDARY);

    let (_, out) = linted(&root, paths, 2, false);

    assert!(!out.contains("catch_all_suite"), "{out}");
    assert!(out.ends_with("1 warnings\n"), "{out}");
}

// spec: spec-cli/lint/warnings-as-json
#[test]
fn lint_as_json_lists_the_limits_and_each_finding() {
    let (root, paths) = checkout(BOUNDARY);

    let (code, out) = linted(&root, paths, 1, true);

    assert_eq!(code, CLEAN);
    let report: Value = serde_json::from_str(&out).unwrap();
    let defaults = LintLimits::default();
    assert_eq!(report["limits"]["owned_files"], 1);
    assert_eq!(report["limits"]["document_lines"], defaults.document_lines);
    assert_eq!(report["limits"]["shared_inputs"], defaults.shared_inputs);
    let findings = report["findings"].as_array().unwrap();
    assert_eq!(findings.len(), 2, "{out}");
    assert_eq!(findings[0]["rule"], "catch_all_suite");
    assert_eq!(findings[0]["path"], "specs/billing/boundary.toml");
    assert_eq!(findings[0]["line"], 5);
    assert_eq!(findings[0]["subject"], "billing/unit");
    assert!(findings[0]["message"].as_str().unwrap().starts_with("the suite rests on all 2 files its component owns, more than 1,"), "{out}");
    assert_eq!(findings[1]["rule"], "whole_component_judgment");
    assert_eq!(findings[1]["path"], "specs/billing/refunds.feature");
    assert_eq!(findings[1]["line"], 5);
    assert_eq!(findings[1]["subject"], "billing.refunds/looks-right");
    assert!(findings[1]["message"].as_str().unwrap().starts_with("a judgment with no @evidence pattern rests on the whole component billing"), "{out}");
}

// spec: spec-cli/lint/unreadable-specs
#[test]
fn lint_of_specs_it_cannot_read_ends_with_two() {
    let (root, paths) = checkout("id = \"billing\"\nowns = [\n");

    let (code, out) = linted(&root, paths, 1, false);

    assert_eq!(code, UNREADABLE);
    assert!(out.contains("specs/billing/boundary.toml:"), "{out}");
    assert!(out.contains("The specs cannot be read."), "{out}");
    assert!(!out.contains("warnings"), "{out}");
}

// spec: spec-cli/lint/line-reference-ends-with-1
#[test]
fn lint_of_a_cited_line_ends_with_one_until_it_cites_the_symbol() {
    let boundary = BOUNDARY.replacen("\n\n[[suite]]", "\ninputs = [\"docs/billing.md\"]\n\n[[suite]]", 1);
    let (root, mut paths) = checkout(&boundary);
    paths.push("docs/billing.md".to_owned());
    std::fs::create_dir_all(root.join("docs")).unwrap();
    std::fs::write(root.join("docs/billing.md"), "See src/refunds.rs:42\n").unwrap();

    let (cited, out) = linted(&root, paths.clone(), 2, false);
    std::fs::write(root.join("docs/billing.md"), "See src/refunds.rs::refund\n").unwrap();
    let (fixed, _) = linted(&root, paths, 2, false);

    assert_eq!(cited, CITES_LINES);
    assert!(out.contains("docs/billing.md:1: line_reference: src/refunds.rs:42: "), "{out}");
    assert_eq!(fixed, CLEAN);
}

/// A checkout whose document has 4 lines and is an input of 3 components.
fn checkout_with_a_shared_document() -> (Directory, Vec<String>) {
    let (root, mut paths) = checkout(&BOUNDARY.replacen("\n\n[[suite]]", "\ninputs = [\"docs/billing.md\"]\n\n[[suite]]", 1));
    let mut files = vec![("docs/billing.md".to_owned(), "One\nTwo\nThree\nFour\n".to_owned())];
    for id in ["orders", "shop"] {
        files.push((format!("specs/{id}/boundary.toml"), format!("id = \"{id}\"\nowns = [\"crates/{id}/**\"]\ninputs = [\"docs/billing.md\"]\n")));
        files.push((format!("specs/{id}/alone.feature"), REFUNDS.replace("@spec:billing.refunds", &format!("@spec:{id}.alone"))));
    }
    for (path, text) in files {
        std::fs::create_dir_all(root.join(&path).parent().unwrap()).unwrap();
        std::fs::write(root.join(&path), text).unwrap();
        paths.push(path);
    }
    (root, paths)
}

// spec: spec-cli/lint/limits-of-documents-and-inputs
#[test]
fn the_limits_of_document_lines_and_of_shared_inputs_are_set_apart() {
    #[derive(clap::Parser)]
    struct Line {
        #[command(subcommand)]
        command: SpecCmd,
    }
    let defaults = LintLimits::default();
    let examples = [("--max-document-lines", "document_lines", "whole_document"), ("--max-shared-inputs", "shared_inputs", "undeclared_global_input")];
    for (option, limit, rule) in examples {
        let (root, paths) = checkout_with_a_shared_document();
        let bytes = || paths.iter().map(|path| std::fs::read(root.join(path)).unwrap()).collect::<Vec<_>>();
        let before = bytes();
        for (value, found) in [(3, true), (4, false)] {
            let line = <Line as clap::Parser>::try_parse_from(["spec", "lint", option, &value.to_string()]).unwrap();
            let mut out = vec![];
            run_in(&root, paths.clone(), line.command, true, &mut out).unwrap();
            let report: Value = serde_json::from_slice(&out).unwrap();

            for (name, default) in [("owned_files", defaults.owned_files), ("document_lines", defaults.document_lines), ("shared_inputs", defaults.shared_inputs)] {
                assert_eq!(report["limits"][name], if name == limit { value } else { default }, "{option} {value}: {report}");
            }
            let warned = report["findings"].as_array().unwrap().iter().any(|finding| finding["rule"] == rule && finding.to_string().contains("docs/billing.md"));
            assert_eq!(warned, found, "{option} {value}: {report}");
        }
        assert_eq!(bytes(), before, "{option}");
    }
}
