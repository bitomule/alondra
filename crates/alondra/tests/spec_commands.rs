//! `alondra spec` and `alondra-spec` are the same commands: for the same repository their entry
//! points print the same report and end with the same exit code.

#[path = "../../test_support.rs"]
mod test_support;

use std::path::Path;

use alondra_cli::args::{Cmd, parse};
use alondra_spec_cli::{run_in, standalone_in};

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

/// A component whose only suite is this test binary asked for its list of tests: a command that
/// ends well and touches nothing.
fn boundary(extra: &str) -> String {
    let program = std::env::current_exe().unwrap().display().to_string();
    format!("id = \"billing\"\nowns = [\"crates/billing/**\"]\n{extra}\n[[suite]]\nid = \"unit\"\nrun = [{program:?}, \"--list\"]\ntests = [\"crates/billing/tests/*.rs\"]\n")
}

fn repository(boundary_toml: &str) -> test_support::Directory {
    let root = test_support::Directory::new();
    let files = [
        ("alondra.toml", SETTINGS),
        ("specs/billing/boundary.toml", boundary_toml),
        ("specs/billing/refunds.feature", REFUNDS),
        ("crates/billing/src/lib.rs", "pub fn refund() {}\n"),
        ("crates/billing/tests/full.rs", "// spec: billing.refunds/full\n#[test]\nfn refunds_in_full() {}\n\n// spec: billing.refunds/alone\n#[test]\nfn alone() {}\n"),
    ];
    for (path, content) in files {
        let file = root.join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, content).unwrap();
    }
    root
}

const PATHS: [&str; 5] = [
    "alondra.toml",
    "specs/billing/boundary.toml",
    "specs/billing/refunds.feature",
    "crates/billing/src/lib.rs",
    "crates/billing/tests/full.rs",
];

fn paths(root: &Path) -> Vec<String> {
    let mut paths: Vec<String> = PATHS.iter().map(|path| (*path).to_owned()).collect();
    for ledger in ["specs/ledger"] {
        let mut folders = vec![root.join(ledger)];
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
                match entry.path() {
                    path if path.is_dir() => folders.push(path),
                    path => paths.push(path.strip_prefix(root).unwrap().display().to_string()),
                }
            }
        }
    }
    paths
}

fn arguments(words: &[&str]) -> Vec<std::ffi::OsString> {
    words.iter().map(std::ffi::OsString::from).collect()
}

/// What `alondra-spec <words>` prints and its exit code.
fn alone(root: &Path, words: &[&str]) -> (i32, String) {
    let mut out = vec![];
    let mut args = vec!["alondra-spec"];
    args.extend(words);
    let code = standalone_in(arguments(&args), root, paths(root), &mut out).unwrap();
    (code, String::from_utf8(out).unwrap())
}

/// What `alondra spec <words>` prints and its exit code.
fn inside(root: &Path, words: &[&str]) -> (i32, String) {
    let mut out = vec![];
    let mut args = vec!["alondra", "spec"];
    args.extend(words);
    let cli = parse(arguments(&args));
    let Some(Cmd::Spec { command }) = cli.command else { panic!("`alondra spec` is not a spec command") };
    let code = run_in(root, paths(root), command, cli.json, &mut out).unwrap();
    (code, String::from_utf8(out).unwrap())
}

fn assert_same(root: &Path, code: i32) {
    let (alone, inside) = (alone(root, &["validate"]), inside(root, &["validate"]));
    assert_eq!(alone.0, code, "{}", alone.1);
    assert_eq!(inside.0, code, "{}", inside.1);
    assert_eq!(alone.1, inside.1);
}

// spec: spec-cli.same-commands/validate-gives-the-same-report
#[test]
fn both_commands_print_the_same_report_and_end_with_the_same_code_when_everything_is_valid() {
    let root = repository(&boundary(""));
    assert_eq!(alone(&root, &["run", "billing"]).0, 0);
    for scenario in ["billing.refunds/full", "billing.refunds/alone"] {
        assert_eq!(alone(&root, &["record", scenario, "--kind", "adequate", "--verdict", "met"]).0, 0);
    }

    assert_same(&root, 0);
}

// spec: spec-cli.same-commands/validate-gives-the-same-report
#[test]
fn both_commands_print_the_same_report_and_end_with_the_same_code_when_a_suite_is_not_recorded() {
    let root = repository(&boundary(""));

    assert_same(&root, 1);
}

// spec: spec-cli.same-commands/validate-gives-the-same-report
#[test]
fn both_commands_print_the_same_report_and_end_with_the_same_code_when_a_boundary_has_an_unknown_key() {
    let root = repository(&boundary("surprise = true\n"));

    assert_same(&root, 2);
}
