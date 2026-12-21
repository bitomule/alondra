//! The runner says why it ended: a case that panics, and a process that dies before its summary.

use std::path::PathBuf;
use std::process::Command;

use crate::test_support;
use alondra_scenarios::{ScenarioError, report};

const PLAYS: &str = "SCENARIO_REPORT_PLAYS";

#[test]
fn a_case_that_panics_fails_and_the_ones_after_it_still_run() {
    let cases = ["first", "second"].map(|name| (name.to_owned(), PathBuf::from(name)));
    let mut out = Vec::new();
    let failed = report::run_each(
        &cases,
        |case| {
            assert!(!case.ends_with("first"), "a fault of the runner");
            Err(ScenarioError::Invalid("not this one".into()))
        },
        &mut out,
    )
    .unwrap();
    let out = String::from_utf8(out).unwrap();
    assert_eq!(failed, ["first", "second"], "{out}");
    assert!(out.contains("the runner panicked: a fault of the runner"), "{out}");
    assert!(out.ends_with("\nfailed: first, second\n"), "{out}");
}

/// The runner the test below watches: this test binary, ending as the variable says.
#[test]
fn plays_a_runner() {
    match std::env::var(PLAYS).as_deref() {
        Ok("abort") => std::process::abort(),
        Ok("exit") => std::process::exit(0),
        Ok("finish") => report::finished(),
        _ => {}
    }
}

#[test]
fn a_runner_that_dies_before_its_summary_is_reported() {
    let directory = test_support::Directory::new();
    std::fs::create_dir_all(&*directory).unwrap();
    let watched = |plays: &str| {
        let mut runner = Command::new(std::env::current_exe().unwrap());
        runner.args(["--exact", "report::plays_a_runner"]).env(PLAYS, plays);
        let mut out = Vec::new();
        let status = report::supervise(runner, &directory.join("finished"), &mut out).unwrap();
        (status, String::from_utf8(out).unwrap())
    };
    let (status, said) = watched("abort");
    assert!(status != 0 && said.contains("ended by signal 6 (SIGABRT"), "{status} {said}");
    let (status, said) = watched("exit");
    assert!(status != 0 && said.contains("exited with status 0 before its summary"), "{status} {said}");
    assert_eq!(watched("finish"), (0, String::new()));
}
