// implements: merge-queue
use super::*;
use crate::probata_reading::tests::{commit, git, record, write, Project};
use alondra_engine_ports::probata_reading::ProbataState;

const CHECK: &str = "billing/refund-what-is-left [unit]";
const LEDGER: &str = "refs/probata/ledger";

/// A runner of the methods protocol that writes down, outside the worktree, the checks it is asked
/// to run, and ends each run as `RUN` says.
const RUNNER: &str = r#"#!/usr/bin/python3
import json, sys, time
request = json.loads(sys.stdin.readline())
ids = [check["id"] for check in request["checks"]]
if request["request"] != "run":
    print(json.dumps({"protocol": "probata.methods/1", "tasks": [{"id": "all", "satisfies": ids, "inputs": [], "payload": {}}]}))
    sys.exit()
with open("../ran.log", "a") as log:
    log.write(",".join(ids) + "\n")
RUN
print(json.dumps({"protocol": "probata.methods/1", "results": [{"id": i, "passed": passed, "detail": detail} for i in ids]}))
"#;

fn project(run: &str) -> Project {
    Project::with_runner(&RUNNER.replace("RUN", run))
}

fn passing() -> Project {
    project("passed, detail = True, 'passed'")
}

fn run(project: &Project) -> Ran {
    ProbataRuns.run(&RunRequest { worktree: project.root.clone(), head: project.head() })
}

fn asked(project: &Project) -> Vec<String> {
    std::fs::read_to_string(project.dir.join("ran.log")).map(|text| text.lines().map(str::to_owned).collect()).unwrap_or_default()
}

fn failed(ran: Ran) -> FailedTest {
    match ran {
        Ran::Tested(failed) if failed.len() == 1 => failed[0].clone(),
        other => panic!("one test did not pass, yet {other:?}"),
    }
}

fn state(project: &Project) -> (ProbataState, Option<bool>) {
    let reading = crate::probata_reading::read(&project.root, &project.head(), None).expect("the commit is read");
    let check = reading.checks.iter().find(|check| check.subject == CHECK).expect("the check is listed");
    (check.state.clone(), check.shared)
}

fn origin(project: &Project, pattern: &str) -> String {
    git(&project.root, &["ls-remote", "origin", pattern])
}

// spec: merge-queue/expired-suites/expired-suite-runs-without-the-node
// spec: merge-queue/boundary/runs-only-in-the-task-worktree
#[test]
fn a_pending_test_runs_in_the_worktree_and_its_pass_reaches_origin_with_nothing_to_commit() {
    let project = passing();
    let (head, branches) = (project.head(), origin(&project, "refs/heads/*"));

    assert_eq!(run(&project), Ran::Tested(vec![]));

    assert_eq!(asked(&project).len(), 1, "the runner ran in the task's worktree, beside which it wrote");
    assert_eq!(state(&project), (ProbataState::Valid, Some(true)));
    assert!(origin(&project, LEDGER).contains(LEDGER));
    assert_eq!(origin(&project, "refs/heads/*"), branches, "no branch is pushed");
    assert_eq!(project.head(), head);
    assert_eq!(git(&project.root, &["status", "--porcelain"]), "");
}

// spec: merge-queue/expired-suites/only-expired-suites-run
#[test]
fn every_test_runs_together_once_and_a_content_with_a_green_run_runs_nothing() {
    let project = passing();
    let mark = format!("// {}shipping/label-carries-address\nfn labels() {{}}\n", "spec: ");
    record(&project.root);
    git(&project.root, &["push", "-q", "origin", &format!("{LEDGER}:{LEDGER}")]);
    write(&project.root, "specs/shipping/shipping.feature", "Feature: Shipping\n\n  @unit\n  Scenario: Label carries address\n    When a parcel leaves\n    Then its label carries the address\n");
    write(&project.root, "tests/label_test.rs", &mark);
    commit(&project.root, "Another component");

    assert_eq!(run(&project), Ran::Tested(vec![]));
    assert_eq!(asked(&project), ["billing/refund-what-is-left[unit],shipping/label-carries-address[unit]"], "the pass of the earlier content proves nothing here");

    assert_eq!(run(&project), Ran::Tested(vec![]));
    assert_eq!(asked(&project).len(), 1, "the green run of this content is in the ledger");
}

// spec: merge-queue/expired-suites/failed-suite-goes-back
#[test]
fn a_test_that_fails_is_named_with_what_its_runner_said() {
    let project = project("passed, detail = False, 'refunds::partial failed'");
    assert_eq!(failed(run(&project)), FailedTest { check: CHECK.into(), why: Unmet::Failed, detail: "refunds::partial failed".into() });
}

// spec: merge-queue/expired-suites/timed-out-suite-goes-back
#[test]
fn a_runner_still_running_after_its_time_limit_is_stopped() {
    let project = project("time.sleep(60)");
    let methods = std::fs::read_to_string(project.root.join("specs/probata.toml")).unwrap();
    write(&project.root, "specs/probata.toml", &format!("{methods}timeout = \"2s\"\n"));
    commit(&project.root, "A time limit");

    let failed = failed(run(&project));

    assert!(failed.check.starts_with("unit") && failed.why == Unmet::TimedOut && failed.detail.starts_with("no answer within 2s"), "{failed:?}");
}

// spec: merge-queue/expired-suites/tests-the-repository-s-bazel-runner-stops-at-their-time-limit-go-back-at-once
#[test]
fn tests_the_bazel_runner_stops_at_their_limit_ran_out_of_time() {
    let line = "the tests ran more than {limit}s after Bazel started (queue wait not counted): cut, nothing recorded";
    assert!(include_str!("../../../extensions/bazel/probata-bazel").contains(line), "the runner of this repository says it with other words");
    assert_eq!(ends_with_error(&line.replace("{limit}", "1800")), Unmet::TimedOut);
}

// spec: merge-queue/expired-suites/a-run-cut-without-a-result-is-run-again-and-the-pull-request-merges
#[test]
fn a_bazel_cut_while_it_closes_leaves_no_result() {
    assert_eq!(ends_with_error("Bazel reported its end but did not exit within 60s: cut, nothing recorded"), Unmet::NotRun);
}

// spec: merge-queue/expired-suites/a-run-cut-without-a-result-is-run-again-and-the-pull-request-merges
#[test]
fn a_task_named_after_its_check_is_no_result_of_that_check() {
    let runner = RUNNER.replace(r#""id": "all""#, r#""id": ids[0]"#).replace("RUN", "print(json.dumps({'protocol': 'probata.methods/1', 'error': 'cut'})); sys.exit(1)");
    let failed = failed(run(&Project::with_runner(&runner)));
    assert!(failed.why == Unmet::NotRun && failed.check.starts_with("unit/billing/"), "{failed:?}");
}

// spec: merge-queue/expired-suites/a-failing-test-no-rule-cites-goes-back
#[test]
fn a_test_no_rule_cites_that_failed_in_the_complete_run_is_a_failure() {
    let failed = failed_test("//crates/billing:billing_test", "FAILED".into());

    assert_eq!(failed, FailedTest { check: "//crates/billing:billing_test".into(), why: Unmet::Failed, detail: "FAILED".into() });
}

/// Why no test passed when the runner answers with `error`, as the Bazel runner does.
fn ends_with_error(error: &str) -> Unmet {
    let project = project(&format!("print(json.dumps({{'protocol': 'probata.methods/1', 'error': '{error}'}})); sys.exit(1)"));
    let failed = failed(run(&project));
    assert!(failed.detail.contains(error), "{failed:?}");
    failed.why
}

// spec: merge-queue/expired-suites/unstartable-suite-goes-back
#[test]
fn a_runner_whose_program_is_not_there_is_named() {
    let project = passing();
    std::fs::remove_file(project.root.join("tools/runner.sh")).unwrap();
    commit(&project.root, "No runner");

    let ran = run(&project);

    let said = match ran {
        Ran::Tested(ref failed) => format!("{failed:?}"),
        Ran::Unavailable(ref why) => why.clone(),
        Ran::Shared(_) => panic!("{ran:?}"),
    };
    assert!(said.contains("runner.sh"), "{said}");
}

// spec: merge-queue/expired-suites/results-reach-origin-later
#[test]
fn results_origin_refused_are_shared_later_without_running_anything() {
    let project = passing();
    let remote = git(&project.root, &["remote", "get-url", "origin"]);
    let hook = std::path::Path::new(&remote).join("hooks/pre-receive");
    write(std::path::Path::new(&remote), "hooks/pre-receive", "#!/bin/sh\necho 'permission denied' >&2\nexit 1\n");
    std::fs::set_permissions(&hook, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    assert_eq!(run(&project), Ran::Tested(vec![]));
    assert_eq!(state(&project), (ProbataState::Valid, Some(false)));
    let request = RunRequest { worktree: project.root.clone(), head: project.head() };
    assert!(matches!(ProbataRuns.share(&request), Ran::Shared(Some(why)) if !why.is_empty()));

    std::fs::remove_file(hook).unwrap();
    ProbataRuns.share(&request);

    assert_eq!(state(&project), (ProbataState::Valid, Some(true)));
    assert_eq!(asked(&project).len(), 1);
}
