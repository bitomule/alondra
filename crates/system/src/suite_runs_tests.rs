use super::*;
use crate::branch_refresh::GitBranchRefresher;
use crate::test_support::Directory;
use alondra_engine_ports::branch_refresh::{BranchRefresher as _, Refresh, RefreshRequest, BRANCH_MOVED};
use std::path::PathBuf;
use std::time::Instant;

const SETTINGS: &str = "format = 2\n\n[specs]\nenabled = true\n";

fn in_repo(dir: &Path, args: &[&str]) -> String {
    let output = Command::new("git").current_dir(dir).args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_NOSYSTEM", "1")
        .output().expect("git runs");
    assert!(output.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&output.stderr));
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

/// A task's worktree whose specs have the components given, each with its suites and the script
/// every suite runs, which appends to a log outside the worktree.
struct Worktree {
    _dir: Directory,
    root: PathBuf,
    log: PathBuf,
}

fn files(id: &str, suites: &[(&str, &str)]) -> Vec<(String, String)> {
    let runs: Vec<String> = suites.iter()
        .map(|(suite, script)| format!("\n[[suite]]\nid = \"{suite}\"\nrun = [\"sh\", \"-c\", '{script}']\ntests = [\"crates/{id}/tests/*.rs\"]\n"))
        .collect();
    vec![
        (format!("specs/{id}/boundary.toml"), format!("id = \"{id}\"\nowns = [\"crates/{id}/**\"]\n{}", runs.concat())),
        (format!("specs/{id}/partial.feature"), format!("@spec:{id}.partial\nFeature: Partial refunds\n  Any amount up to what is left of the order comes back.\n\n  @id:part\n  Scenario: Part of an order\n    Given a paid order of 30 EUR\n    When 10 EUR are refunded\n    Then the customer receives 10 EUR\n\n  @id:alone @boundary:dependencies\n  Scenario: The component uses no other\n    Given the crate\n    When its dependencies are listed\n    Then none is another component\n")),
        (format!("crates/{id}/tests/refunds.rs"), format!("// spec: {id}.partial/part\n#[test]\nfn part() {{}}\n\n// spec: {id}.partial/alone\n#[test]\nfn alone() {{}}\n")),
    ]
}

impl Worktree {
    fn new(components: &[(&str, &[(&str, &str)])]) -> Self {
        let dir = Directory::new();
        std::fs::create_dir_all(&*dir).unwrap();
        let (root, log) = (dir.join("task"), dir.join("ran.log"));
        std::fs::create_dir_all(&root).unwrap();
        in_repo(&root, &["init", "--quiet", "-b", "main"]);
        in_repo(&root, &["config", "user.name", "Ana"]);
        in_repo(&root, &["config", "user.email", "ana@example.com"]);
        std::fs::write(root.join("alondra.toml"), SETTINGS).unwrap();
        let worktree = Self { _dir: dir, root, log };
        for (id, suites) in components {
            for (path, text) in files(id, suites) {
                worktree.write(&path, &text.replace("{log}", &worktree.log.display().to_string()));
            }
        }
        worktree.commit("Specs");
        worktree
    }

    fn write(&self, path: &str, text: &str) {
        let file = self.root.join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    }

    fn commit(&self, message: &str) -> String {
        in_repo(&self.root, &["add", "-A"]);
        in_repo(&self.root, &["commit", "--quiet", "-m", message]);
        self.head()
    }

    fn head(&self) -> String {
        in_repo(&self.root, &["rev-parse", "HEAD"])
    }

    fn logged(&self) -> Vec<String> {
        std::fs::read_to_string(&self.log).map(|text| text.lines().map(str::to_owned).collect()).unwrap_or_default()
    }

    fn run(&self, head: &str) -> Ran {
        GitSuiteRuns.run(&RunRequest { worktree: self.root.clone(), head: head.to_owned() })
    }

    /// Runs the suites at `head` with every minute of a suite's limit lasting `minute`.
    fn run_in_minutes_of(&self, head: &str, minute: Duration) -> Ran {
        run(&RunRequest { worktree: self.root.clone(), head: head.to_owned() }, minute).expect("the run is read")
    }

    fn changed_by(&self, from: &str, to: &str) -> Vec<String> {
        in_repo(&self.root, &["diff-tree", "--no-commit-id", "--name-only", "-r", from, to]).lines().map(str::to_owned).collect()
    }
}

fn built(ran: Ran) -> (String, Vec<String>) {
    match ran {
        Ran::Built { new_head, suites } => (new_head, suites.into_iter().map(|item| item.subject).collect()),
        other => panic!("every suite passed, yet {other:?}"),
    }
}

// spec: merge-queue.expired-suites/expired-suite-runs-without-the-node
#[test]
fn an_expired_suite_that_passes_is_run_once_and_recorded_in_a_commit_that_changes_only_its_ledger_entry() {
    let worktree = Worktree::new(&[("billing", &[("unit", "echo billing >> {log}")])]);
    let head = worktree.head();

    let (new_head, suites) = built(worktree.run(&head));

    assert_eq!(suites, ["billing/unit"]);
    assert_eq!(worktree.logged(), ["billing"]);
    assert_eq!(in_repo(&worktree.root, &["rev-parse", &format!("{new_head}^")]), head);
    assert_eq!(worktree.changed_by(&head, &new_head), ["specs/ledger/billing/suites/unit.toml"]);
    assert_eq!(worktree.head(), head, "no reference moved");
    in_repo(&worktree.root, &["checkout", "--quiet", &new_head]);
    assert_eq!(worktree.run(&new_head), Ran::NothingToRun, "the entry holds the suite's fingerprint at the head it ran at");
    assert_eq!(worktree.logged(), ["billing"], "nothing ran again");
}

// spec: merge-queue.expired-suites/expired-suite-runs-without-the-node
#[test]
fn the_entry_the_queue_records_holds_the_new_fingerprint_before_the_older_versions() {
    let worktree = Worktree::new(&[("billing", &[("unit", "echo billing >> {log}")])]);
    let entry = "specs/ledger/billing/suites/unit.toml";
    let (older, _) = built(worktree.run(&worktree.head()));
    in_repo(&worktree.root, &["checkout", "--quiet", &older]);
    let before = fingerprints(&in_repo(&worktree.root, &["show", &format!("{older}:{entry}")]));
    worktree.write("crates/billing/tests/refunds.rs", "// spec: billing.partial/part\n#[test]\nfn part() { assert!(true); }\n\n// spec: billing.partial/alone\n#[test]\nfn alone() {}\n");
    let head = worktree.commit("Billing changes");

    let (new_head, _) = built(worktree.run(&head));

    let after = fingerprints(&in_repo(&worktree.root, &["show", &format!("{new_head}:{entry}")]));
    assert_eq!(before.len(), 1);
    assert_eq!(after.len(), 2, "{after:?}");
    assert_ne!(after[0], before[0], "the fingerprint at the new head comes first");
    assert_eq!(after[1], before[0], "the older version follows it");
}

fn fingerprints(entry: &str) -> Vec<String> {
    entry.split('"').filter(|part| part.starts_with("sha256:")).map(str::to_owned).collect()
}

// spec: merge-queue.expired-suites/only-expired-suites-run
#[test]
fn only_the_suite_whose_inputs_changed_is_run_again() {
    let worktree = Worktree::new(&[("billing", &[("unit", "echo billing >> {log}")]), ("shipping", &[("unit", "echo shipping >> {log}")])]);
    let (recorded, suites) = built(worktree.run(&worktree.head()));
    assert_eq!(suites, ["billing/unit", "shipping/unit"]);
    in_repo(&worktree.root, &["checkout", "--quiet", &recorded]);
    std::fs::remove_file(&worktree.log).unwrap();
    worktree.write("crates/billing/tests/refunds.rs", "// spec: billing.partial/part\n#[test]\nfn part() { assert!(true); }\n\n// spec: billing.partial/alone\n#[test]\nfn alone() {}\n");
    let head = worktree.commit("Billing changes");

    let (_, suites) = built(worktree.run(&head));

    assert_eq!(suites, ["billing/unit"]);
    assert_eq!(worktree.logged(), ["billing"]);
}

// spec: merge-queue.expired-suites/shared-command-runs-once
#[test]
fn two_expired_suites_with_the_same_command_run_it_once_and_both_entries_are_recorded() {
    let worktree = Worktree::new(&[("billing", &[("unit", "echo billing >> {log}"), ("api", "echo billing >> {log}")])]);
    let head = worktree.head();

    let (new_head, suites) = built(worktree.run(&head));

    assert_eq!(worktree.logged(), ["billing"]);
    let mut recorded = suites;
    recorded.sort();
    assert_eq!(recorded, ["billing/api", "billing/unit"]);
    assert_eq!(worktree.changed_by(&head, &new_head), ["specs/ledger/billing/suites/api.toml", "specs/ledger/billing/suites/unit.toml"]);
}

// spec: merge-queue.expired-suites/failed-suite-goes-back
#[test]
fn a_failing_suite_ends_the_run_with_the_end_of_its_output_and_records_nothing() {
    let worktree = Worktree::new(&[("billing", &[("unit", "echo test refunds::partial failed; exit 1")])]);
    let head = worktree.head();

    let ran = worktree.run(&head);

    assert_eq!(ran, Ran::Failed { suite: "billing/unit".into(), output: "test refunds::partial failed".into() });
    assert_eq!(worktree.head(), head);
    assert!(in_repo(&worktree.root, &["status", "--porcelain"]).is_empty());
}

// spec: merge-queue.expired-suites/failed-suite-goes-back
#[test]
fn a_failing_command_that_printed_more_than_a_node_is_told_keeps_the_end_of_its_output_and_drops_the_start() {
    let worktree = Worktree::new(&[]);
    let script = "i=0; while [ $i -lt 2000 ]; do echo \"early line $i of the output\"; i=$((i+1)); done; echo test refunds::partial failed; exit 1";
    let arguments = ["sh", "-c", script].map(String::from);

    let Executed::Failed(output) = execute(&worktree.root, &arguments, Duration::from_secs(60)) else { panic!("the command failed") };

    assert!(output.ends_with("test refunds::partial failed"), "the end of the output is kept: {output:?}");
    assert!(!output.contains("early line 0 "), "the start of the output is dropped");
    assert!(output.len() <= OUTPUT_TAIL_BYTES, "no more than {OUTPUT_TAIL_BYTES} bytes: {}", output.len());
    assert!(output.len() > OUTPUT_TAIL_BYTES / 2, "the tail fills what a node is told: {}", output.len());
    assert!(output.lines().next().is_some_and(|first| first.starts_with("early line ")), "it starts at a whole line: {:?}", output.lines().next());
}

// spec: merge-queue.expired-suites/failed-suite-goes-back
#[test]
fn the_tail_of_what_a_command_printed_is_its_end_in_whole_lines() {
    assert_eq!(tail(b"one\ntwo\n"), "one\ntwo");
    let long = format!("{}\nlast line\n", "x".repeat(OUTPUT_TAIL_BYTES * 2));
    assert_eq!(tail(long.as_bytes()), "last line");
    let accented = format!("{}\nend\n", "é".repeat(OUTPUT_TAIL_BYTES));
    assert_eq!(tail(accented.as_bytes()), "end");
}

// spec: merge-queue.expired-suites/timed-out-suite-goes-back
#[test]
fn a_suite_that_outlives_the_limit_of_its_own_boundary_is_stopped_and_ends_the_run_naming_that_limit() {
    let worktree = Worktree::new(&[]);
    worktree.write("specs/billing/boundary.toml", "id = \"billing\"\nowns = [\"crates/billing/**\"]\n\n[[suite]]\nid = \"unit\"\nrun = [\"sh\", \"-c\", \"while :; do :; done\"]\ntests = [\"crates/billing/tests/*.rs\"]\ntimeout_minutes = 30\n");
    for (path, text) in files("billing", &[]).into_iter().skip(1) {
        worktree.write(&path, &text);
    }
    let head = worktree.commit("Billing");
    let started = Instant::now();

    let ran = worktree.run_in_minutes_of(&head, Duration::from_millis(10));

    assert_eq!(ran, Ran::TimedOut { suite: "billing/unit".into(), minutes: 30 });
    let stopped_after = started.elapsed();
    assert!(stopped_after >= Duration::from_millis(300), "not stopped before the 30 minutes of its boundary: {stopped_after:?}");
    assert!(stopped_after < Duration::from_secs(20), "stopped at the 30 minutes of its boundary, not when it would have ended");
    assert_eq!(worktree.head(), head);
}

// spec: merge-queue.expired-suites/timed-out-suite-goes-back
#[test]
fn a_command_that_outlives_its_limit_is_stopped_with_everything_it_started() {
    let worktree = Worktree::new(&[]);
    let started = Instant::now();
    let arguments = ["sh", "-c", "(while :; do :; done) & while :; do :; done"].map(String::from);

    let executed = execute(&worktree.root, &arguments, Duration::from_millis(300));

    let stopped_after = started.elapsed();
    assert!(matches!(executed, Executed::TimedOut));
    assert!(stopped_after >= Duration::from_millis(300), "not stopped before its limit: {stopped_after:?}");
    assert!(stopped_after < Duration::from_secs(20), "stopped at its limit, not when it would have ended");
}

// spec: merge-queue.expired-suites/unstartable-suite-goes-back
#[test]
fn a_command_whose_program_is_missing_ends_the_run_naming_it() {
    let worktree = Worktree::new(&[]);
    worktree.write("specs/billing/boundary.toml", "id = \"billing\"\nowns = [\"crates/billing/**\"]\n\n[[suite]]\nid = \"unit\"\nrun = [\"bazelisk-that-is-not-installed\", \"test\"]\ntests = [\"crates/billing/tests/*.rs\"]\n");
    for (path, text) in files("billing", &[]).into_iter().skip(1) {
        worktree.write(&path, &text);
    }
    let head = worktree.commit("Billing");

    let ran = worktree.run(&head);

    assert_eq!(ran, Ran::NotStartable { suite: "billing/unit".into(), program: "bazelisk-that-is-not-installed".into() });
}

// spec: merge-queue.expired-suites/moved-branch-is-not-overwritten
#[test]
fn a_branch_that_moved_while_the_suite_ran_keeps_the_commit_someone_else_pushed() {
    let worktree = Worktree::new(&[("billing", &[("unit", "true")])]);
    let (remote, other) = (worktree._dir.join("remote.git"), worktree._dir.join("other"));
    std::fs::create_dir_all(&remote).unwrap();
    in_repo(&remote, &["init", "--quiet", "--bare", "-b", "main"]);
    in_repo(&worktree.root, &["remote", "add", "origin", remote.to_str().unwrap()]);
    in_repo(&worktree.root, &["checkout", "--quiet", "-b", "refunds"]);
    in_repo(&worktree.root, &["push", "--quiet", "origin", "refunds"]);
    let head = worktree.head();
    let (new_head, _) = built(worktree.run(&head));
    in_repo(&worktree._dir, &["clone", "--quiet", "-b", "refunds", remote.to_str().unwrap(), other.to_str().unwrap()]);
    in_repo(&other, &["config", "user.name", "Other"]);
    in_repo(&other, &["config", "user.email", "other@example.com"]);
    std::fs::write(other.join("README.md"), "pushed while the suite ran\n").unwrap();
    in_repo(&other, &["add", "-A"]);
    in_repo(&other, &["commit", "--quiet", "-m", "Pushed meanwhile"]);
    in_repo(&other, &["push", "--quiet", "origin", "refunds"]);
    let meanwhile = in_repo(&other, &["rev-parse", "HEAD"]);
    let request = RefreshRequest { worktree: worktree.root.clone(), base: "main".into(), head_ref: "refunds".into(), head, method: alondra_domain_model::BranchUpdate::Merge };
    let refresh = Refresh { new_head, base_tip: "f".repeat(40), taken: vec![] };

    let published = GitBranchRefresher.publish(&request, &refresh);

    assert_eq!(published, Err(BRANCH_MOVED.to_owned()));
    assert_eq!(in_repo(&remote, &["rev-parse", "refs/heads/refunds"]), meanwhile);
    assert_eq!(worktree.head(), request.head);
}

// spec: merge-queue.boundary/runs-only-in-the-task-worktree
#[test]
fn a_suite_runs_with_the_task_worktree_as_its_directory_and_no_reference_moves() {
    let worktree = Worktree::new(&[("billing", &[("unit", "pwd >> {log}")])]);
    let head = worktree.head();
    let references = in_repo(&worktree.root, &["for-each-ref"]);

    built(worktree.run(&head));

    let printed = worktree.logged();
    assert_eq!(printed.len(), 1);
    assert_eq!(std::fs::canonicalize(&printed[0]).unwrap(), std::fs::canonicalize(&worktree.root).unwrap());
    assert_eq!(in_repo(&worktree.root, &["for-each-ref"]), references);
}

const SOURCE: &str = include_str!("suite_runs.rs");
const BOUNDARY: &str = include_str!("../../../specs/merge-queue/boundary.toml");

/// The files the suite runner reaches that another component owns, and which component owns them.
const REACHED: [(&str, &str); 4] = [
    ("crate::branch_refresh", "branch-update"),
    ("crate::spec_worktree", "spec-reading"),
    ("alondra_domain_model::specs", "task-flow"),
    ("ValidationItem", "task-flow"),
];

// spec: merge-queue.boundary/depends-on-branch-update-and-spec-engine
#[test]
fn every_file_of_another_component_the_suite_runner_reaches_belongs_to_a_declared_dependency() {
    let listed = BOUNDARY.lines().find_map(|line| line.strip_prefix("depends_on")).expect("the boundary lists what it depends on");
    let declared: Vec<&str> = listed.split('"').skip(1).step_by(2).collect();
    for (reached, owner) in REACHED {
        assert!(!SOURCE.contains(reached) || declared.contains(&owner), "{reached} belongs to {owner}, which the boundary does not declare");
    }
    let modules: std::collections::BTreeSet<&str> = SOURCE.split("crate::").skip(1).filter_map(|rest| rest.split(|c: char| !(c.is_alphanumeric() || c == '_')).next()).collect();
    for module in modules {
        assert!(REACHED.iter().any(|(reached, _)| reached.ends_with(&format!("::{module}"))), "crate::{module} is reached and no component is recorded as owning it");
    }
}
