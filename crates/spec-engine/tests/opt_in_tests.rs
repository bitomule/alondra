use alondra_spec_engine::{Code, read_settings};

use crate::repository_check::failures;
use crate::support::{SETTINGS, Tree, billing, codes, line_of, problems, project};

const LIST: &str = "tools/tests/manual_tests.txt";
const OPT_IN_SETTINGS: &str = "format = 1\n\n[specs]\nenabled = true\nopt_in_tests = 'tools/tests/manual_tests.txt'\n\n[decisions]\nenabled = true\n\n[reference]\nenabled = true\n";

fn listing(list: &str) -> Tree {
    billing().with("alondra.toml", OPT_IN_SETTINGS).with(LIST, list)
}

fn opt_in_problems(tree: &Tree) -> Vec<(usize, String)> {
    problems(tree)
        .into_iter()
        .filter(|problem| problem.code == Code::OptInTestInNoSuite)
        .inspect(|problem| assert_eq!(problem.path, LIST))
        .map(|problem| (problem.line, problem.message))
        .collect()
}

// spec: spec-engine.opt-in-tests/reads-the-list-setting
#[test]
fn the_setting_names_the_list() {
    let settings = read_settings(Some(OPT_IN_SETTINGS.as_bytes())).unwrap();

    assert_eq!(settings.specs.opt_in_tests.as_deref(), Some(LIST));
}

// spec: spec-engine.opt-in-tests/no-setting-no-check
#[test]
fn a_project_without_the_setting_reports_nothing_about_tests_left_out() {
    let mut tree = billing().with(LIST, "//tools:example_test\n");
    tree.put("alondra.toml", SETTINGS);

    assert!(read_settings(Some(SETTINGS.as_bytes())).unwrap().specs.opt_in_tests.is_none());
    project(&tree);
}

// spec: spec-engine.opt-in-tests/listed-test-in-a-suite-is-clean
#[test]
fn every_listed_test_a_suite_runs_is_clean() {
    project(&listing("//crates/billing:test\n# a comment\n\n"));
}

// spec: spec-engine.opt-in-tests/listed-test-in-no-suite-is-a-problem
#[test]
fn a_listed_test_no_suite_runs_is_a_problem_at_its_line() {
    let tree = listing("# tests the default run leaves out\n\n//crates/billing:test\n//tools:example_test\n");

    assert_eq!(
        opt_in_problems(&tree),
        [(4, "//tools:example_test is left out of the default run and no suite runs it".to_string())]
    );
}

// spec: spec-engine.opt-in-tests/a-pattern-does-not-count
#[test]
fn a_suite_argument_that_only_contains_the_name_does_not_count() {
    let mut tree = listing("//crates/billing:test\n");
    tree.edit("specs/billing/boundary.toml", "//crates/billing:test", "//crates/billing:test_extra");

    assert_eq!(
        opt_in_problems(&tree),
        [(1, "//crates/billing:test is left out of the default run and no suite runs it".to_string())]
    );
}

// spec: spec-engine.opt-in-tests/every-missing-test-is-named
#[test]
fn every_listed_test_no_suite_runs_is_named_in_order() {
    let tree = listing("//a:one_test\n//b:two_test\n");

    assert_eq!(
        opt_in_problems(&tree),
        [
            (1, "//a:one_test is left out of the default run and no suite runs it".to_string()),
            (2, "//b:two_test is left out of the default run and no suite runs it".to_string()),
        ]
    );
}

// spec: spec-engine.opt-in-tests/missing-list-is-a-problem
#[test]
fn a_list_that_does_not_exist_is_unreadable() {
    let mut tree = listing("");
    tree.remove(LIST);

    let found = problems(&tree);

    assert_eq!(codes(&found), [Code::UnreadableFile]);
    assert_eq!(found[0].path, LIST);
}

// spec: spec-engine.opt-in-tests/list-outside-repository-is-a-problem
#[test]
fn a_list_outside_the_repository_is_refused_at_its_line() {
    let text = OPT_IN_SETTINGS.replace("tools/tests/manual_tests.txt", "../manual_tests.txt");

    let found = read_settings(Some(text.as_bytes())).expect_err("the list is outside the repository");

    assert_eq!(codes(&found), [Code::PathOutsideRepository]);
    assert_eq!(found[0].path, "alondra.toml");
    assert_eq!(found[0].line, line_of(&text, "opt_in_tests"));
}

// spec: spec-engine.opt-in-tests/repository-check-fails
#[test]
fn the_repository_check_fails_naming_the_test_no_suite_runs() {
    let tree = listing("//tools:example_test\n");

    let found = failures(&tree, &[]);

    assert_eq!(found.len(), 1, "{found:#?}");
    assert!(found[0].contains("opt_in_test_in_no_suite") && found[0].contains("//tools:example_test"), "{found:#?}");
}
