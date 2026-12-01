//! `alondra spec` and `alondra-spec` are the same commands: for the same repository they print the
//! same report and end with the same exit code.

#[path = "../../test_support.rs"]
mod test_support;

use std::path::Path;
use std::process::{Command, Output};

const SETTINGS: &str = "format = 1\n\n[specs]\nenabled = true\n";

const REFUNDS: &str = "@spec:billing.refunds
Feature: Refunds return the money

  @id:full
  Scenario: Full refund
    Given a paid order of 30 EUR
    When the order is refunded
    Then the customer receives 30 EUR

  @id:alone @boundary:dependencies
  Scenario: Billing uses no other component
    Given the billing crate
    When its dependencies are listed
    Then none is another component
";

const BOUNDARY: &str = "id = \"billing\"
owns = [\"crates/billing/**\"]

[[suite]]
id = \"unit\"
run = [\"/usr/bin/true\"]
tests = [\"crates/billing/tests/*.rs\"]
";

fn binary(variable: &str) -> String {
    let path = std::env::var(variable).unwrap_or_else(|_| panic!("{variable} names the binary under test"));
    std::fs::canonicalize(&path).unwrap_or_else(|error| panic!("{path}: {error}")).display().to_string()
}

fn repository(boundary: &str) -> test_support::Directory {
    let root = test_support::Directory::new();
    let files = [
        ("alondra.toml", SETTINGS),
        ("specs/billing/boundary.toml", boundary),
        ("specs/billing/refunds.feature", REFUNDS),
        ("crates/billing/src/lib.rs", "pub fn refund() {}\n"),
        ("crates/billing/tests/full.rs", "// spec: billing.refunds/full\n#[test]\nfn refunds_in_full() {}\n\n// spec: billing.refunds/alone\n#[test]\nfn alone() {}\n"),
    ];
    for (path, content) in files {
        let file = root.join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, content).unwrap();
    }
    let init = Command::new("git").args(["init", "-q"]).arg(&*root).output().unwrap();
    assert!(init.status.success(), "{init:?}");
    root
}

fn run(program: &str, arguments: &[&str], root: &Path) -> Output {
    Command::new(program).args(arguments).current_dir(root).env_clear().env("PATH", "/usr/bin:/bin").env("HOME", root).env("ALONDRA_LANG", "en").output().unwrap()
}

fn both_validate(root: &Path) -> (Output, Output) {
    (run(&binary("ALONDRA_SPEC_BIN"), &["validate"], root), run(&binary("ALONDRA_BIN"), &["spec", "validate"], root))
}

fn assert_same(root: &Path, code: i32) {
    let (alone, inside) = both_validate(root);
    assert_eq!(alone.status.code(), Some(code), "{}", String::from_utf8_lossy(&alone.stdout));
    assert_eq!(inside.status.code(), Some(code), "{}", String::from_utf8_lossy(&inside.stdout));
    assert_eq!(String::from_utf8_lossy(&alone.stdout), String::from_utf8_lossy(&inside.stdout));
    assert_eq!(alone.stderr, inside.stderr);
}

// spec: spec-cli.same-commands/validate-gives-the-same-report
#[test]
fn both_commands_print_the_same_report_and_end_with_the_same_code_when_everything_is_valid() {
    let root = repository(BOUNDARY);
    let recorded = run(&binary("ALONDRA_SPEC_BIN"), &["run", "billing"], &root);
    assert!(recorded.status.success(), "{}", String::from_utf8_lossy(&recorded.stdout));
    for scenario in ["billing.refunds/full", "billing.refunds/alone"] {
        let adequate = run(&binary("ALONDRA_SPEC_BIN"), &["record", scenario, "--kind", "adequate", "--verdict", "met"], &root);
        assert!(adequate.status.success(), "{}", String::from_utf8_lossy(&adequate.stdout));
    }

    assert_same(&root, 0);
}

// spec: spec-cli.same-commands/validate-gives-the-same-report
#[test]
fn both_commands_print_the_same_report_and_end_with_the_same_code_when_a_suite_is_not_recorded() {
    let root = repository(BOUNDARY);

    assert_same(&root, 1);
}

// spec: spec-cli.same-commands/validate-gives-the-same-report
#[test]
fn both_commands_print_the_same_report_and_end_with_the_same_code_when_a_boundary_has_an_unknown_key() {
    let root = repository(&format!("{BOUNDARY}surprise = true\n"));

    assert_same(&root, 2);
}
