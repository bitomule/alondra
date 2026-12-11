use super::*;
use crate::test_support::Directory;
use std::path::PathBuf;
use std::process::Command;

const SETTINGS: &str = "format = 2\n\n[specs]\nenabled = true\n";
const UNIT: &str = "specs/ledger/billing/suites/unit.toml";
const PART: &str = "specs/ledger/billing/scenarios/billing.partial/part.toml";
const REFERENCE: &str = "specs/ledger/reference/billing.toml";
const RECORD: &str = ".checks/records/build";
const LINT: &str = ".checks/records/lint";
const LIB: &str = "crates/billing/src/lib.rs";

fn fingerprint(value: &str) -> String {
    format!("sha256:{}", value.repeat(64 / value.len()))
}

fn suite_entry(values: &[&str]) -> String {
    let quoted: Vec<String> = values.iter().map(|value| format!("\"{}\"", fingerprint(value))).collect();
    format!("inputs = [{}]\n", quoted.join(", "))
}

fn records(kind: &str, values: &[(&str, &str)]) -> String {
    let each: Vec<String> = values.iter().map(|(value, verdict)| format!("[[{kind}]]\ninputs = \"{}\"\nverdict = \"{verdict}\"\n", fingerprint(value))).collect();
    each.join("\n")
}

fn run(dir: &Path, args: &[&str]) -> String {
    let output = Command::new("git").current_dir(dir).args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_NOSYSTEM", "1")
        .output().expect("git runs");
    assert!(output.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&output.stderr));
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

fn identify(dir: &Path, name: &str) {
    run(dir, &["config", "user.name", name]);
    run(dir, &["config", "user.email", &format!("{}@example.com", name.to_lowercase())]);
}

fn change(dir: &Path, files: &[(&str, Option<&str>)]) {
    for (path, text) in files {
        let file = dir.join(path);
        match text {
            Some(text) => {
                std::fs::create_dir_all(file.parent().unwrap()).unwrap();
                std::fs::write(&file, text).unwrap();
            }
            None => std::fs::remove_file(&file).unwrap(),
        }
    }
}

/// A remote with `main`, a clone where `main` moves on, and the task's worktree on `task`.
struct Fixture {
    _dir: Directory,
    remote: PathBuf,
    main: PathBuf,
    task: PathBuf,
}

impl Fixture {
    fn new(base: &[(&str, Option<&str>)]) -> Self {
        let dir = Directory::new();
        std::fs::create_dir_all(&*dir).unwrap();
        let (remote, main, task) = (dir.join("remote.git"), dir.join("main"), dir.join("task"));
        std::fs::create_dir_all(&remote).unwrap();
        run(&remote, &["init", "--quiet", "--bare", "-b", "main"]);
        std::fs::create_dir_all(&main).unwrap();
        run(&main, &["init", "--quiet", "-b", "main"]);
        identify(&main, "Main");
        run(&main, &["remote", "add", "origin", remote.to_str().unwrap()]);
        change(&main, &[("alondra.toml", Some(SETTINGS)), ("README.md", Some("Billing\n"))]);
        change(&main, base);
        run(&main, &["add", "-A"]);
        run(&main, &["commit", "--quiet", "-m", "Base"]);
        run(&main, &["push", "--quiet", "origin", "main"]);
        run(&dir, &["clone", "--quiet", remote.to_str().unwrap(), task.to_str().unwrap()]);
        identify(&task, "Ana");
        run(&task, &["checkout", "--quiet", "-b", "task"]);
        run(&task, &["push", "--quiet", "origin", "task"]);
        Self { _dir: dir, remote, main, task }
    }

    fn on_task(&self, message: &str, files: &[(&str, Option<&str>)]) -> String {
        change(&self.task, files);
        run(&self.task, &["add", "-A"]);
        run(&self.task, &["commit", "--quiet", "-m", message]);
        run(&self.task, &["push", "--quiet", "origin", "task"]);
        run(&self.task, &["rev-parse", "HEAD"])
    }

    fn on_main(&self, files: &[(&str, Option<&str>)]) -> String {
        change(&self.main, files);
        run(&self.main, &["add", "-A"]);
        run(&self.main, &["commit", "--quiet", "-m", "Main moves on"]);
        run(&self.main, &["push", "--quiet", "origin", "main"]);
        run(&self.main, &["rev-parse", "HEAD"])
    }

    fn request(&self, method: BranchUpdate) -> RefreshRequest {
        RefreshRequest { worktree: self.task.clone(), base: "main".into(), head_ref: "task".into(), head: self.remote_head("task"), method }
    }

    fn remote_head(&self, branch: &str) -> String {
        run(&self.remote, &["rev-parse", &format!("refs/heads/{branch}")])
    }

    fn worktree_head(&self) -> String {
        run(&self.task, &["rev-parse", "HEAD"])
    }

    fn worktree_clean(&self) -> bool {
        run(&self.task, &["status", "--porcelain"]).is_empty()
    }

    fn text(&self, revision: &str, path: &str) -> Option<String> {
        let output = Command::new("git").current_dir(&self.remote).args(["show", &format!("{revision}:{path}")])
            .env("GIT_CONFIG_GLOBAL", "/dev/null").output().unwrap();
        output.status.success().then(|| String::from_utf8_lossy(&output.stdout).into_owned())
    }

    fn refresh(&self, method: BranchUpdate) -> (RefreshRequest, Planned) {
        let request = self.request(method);
        let planned = GitBranchRefresher.plan(&request);
        if let Planned::Ready(refresh) = &planned {
            GitBranchRefresher.publish(&request, refresh).expect("the update is pushed");
        }
        (request, planned)
    }

    fn untouched(&self, head: &str) {
        assert_eq!(self.remote_head("task"), head);
        assert_eq!(self.worktree_head(), head);
        assert_eq!(run(&self.task, &["rev-parse", "refs/heads/task"]), head);
    }
}

fn ready(planned: &Planned) -> &Refresh {
    match planned {
        Planned::Ready(refresh) => refresh,
        other => panic!("the update is not built: {other:?}"),
    }
}

// spec: branch-update.derived-files/merge-joins-the-ledger
#[test]
fn with_the_merge_setting_the_branch_gets_one_merge_commit_holding_the_joined_ledger_entry() {
    let fixture = Fixture::new(&[(UNIT, Some(&suite_entry(&["f1"]))), (LIB, Some("fn refund() {}\n"))]);
    let old = fixture.on_task("Refund part of an order", &[(UNIT, Some(&suite_entry(&["a1", "f1"]))), (LIB, Some("fn refund() { part() }\n"))]);
    let main = fixture.on_main(&[(UNIT, Some(&suite_entry(&["b2", "f1"])))]);

    let (_, planned) = fixture.refresh(BranchUpdate::Merge);

    let new = fixture.remote_head("task");
    assert_eq!(ready(&planned).new_head, new);
    assert_eq!(ready(&planned).taken, [UNIT]);
    assert_eq!(run(&fixture.remote, &["show", "-s", "--format=%P", &new]), format!("{old} {main}"));
    assert_eq!(fixture.text(&new, UNIT), Some(suite_entry(&["a1", "b2", "f1"])));
    assert_eq!(fixture.text(&new, LIB).as_deref(), Some("fn refund() { part() }\n"));
    assert_eq!(fixture.worktree_head(), new);
    assert!(fixture.worktree_clean());
}

// spec: branch-update.derived-files/format-1-takes-the-base-version
#[test]
fn in_a_project_of_format_1_a_ledger_entry_both_sides_changed_takes_the_bases_version() {
    let single = |value: &str| format!("inputs = \"{}\"\n", fingerprint(value));
    let fixture = Fixture::new(&[("alondra.toml", Some("format = 1\n\n[specs]\nenabled = true\n")), (UNIT, Some(&single("f1"))), (LIB, Some("fn refund() {}\n"))]);
    let old = fixture.on_task("Refund part of an order", &[(UNIT, Some(&single("a1"))), (LIB, Some("fn refund() { part() }\n"))]);
    let main = fixture.on_main(&[(UNIT, Some(&single("b2")))]);

    let (_, planned) = fixture.refresh(BranchUpdate::Merge);

    let new = fixture.remote_head("task");
    assert_eq!(ready(&planned).new_head, new);
    assert_eq!(run(&fixture.remote, &["show", "-s", "--format=%P", &new]), format!("{old} {main}"));
    assert_eq!(fixture.text(&new, UNIT), Some(single("b2")));
    assert_eq!(fixture.text(&new, LIB).as_deref(), Some("fn refund() { part() }\n"));
    assert_eq!(fixture.worktree_head(), new);
    assert!(fixture.worktree_clean());
}

// spec: branch-update.derived-files/merge-takes-the-base-version
#[test]
fn with_the_merge_setting_a_derived_file_outside_the_ledger_takes_the_bases_version() {
    let fixture = Fixture::new(&[(".gitattributes", Some(".checks/records/** alondra-derived\n")), (RECORD, Some("base\n")), (LIB, Some("fn refund() {}\n"))]);
    let old = fixture.on_task("Refund part of an order", &[(RECORD, Some("task\n")), (LIB, Some("fn refund() { part() }\n"))]);
    let main = fixture.on_main(&[(RECORD, Some("main\n"))]);

    let (_, planned) = fixture.refresh(BranchUpdate::Merge);

    let new = fixture.remote_head("task");
    assert_eq!(ready(&planned).taken, [RECORD]);
    assert_eq!(run(&fixture.remote, &["show", "-s", "--format=%P", &new]), format!("{old} {main}"));
    assert_eq!(fixture.text(&new, RECORD).as_deref(), Some("main\n"));
    assert_eq!(fixture.text(&new, LIB).as_deref(), Some("fn refund() { part() }\n"));
    assert!(fixture.worktree_clean());
}

// spec: branch-update.derived-files/rebase-replays-the-task-commits
#[test]
fn with_the_rebase_setting_the_task_commits_are_replayed_on_the_base_with_the_joined_ledger_entries() {
    let fixture = Fixture::new(&[(UNIT, Some(&suite_entry(&["f1"]))), (PART, Some(&records("adequate", &[("f1", "met")]))), (LIB, Some("fn refund() {}\n"))]);
    fixture.on_task("Refund part of an order", &[(UNIT, Some(&suite_entry(&["a1", "f1"]))), (LIB, Some("fn refund() { part() }\n"))]);
    run(&fixture.task, &["config", "user.name", "Someone Else"]);
    fixture.on_task("Record the refund validation", &[(PART, Some(&records("adequate", &[("a1", "met"), ("f1", "met")])))]);
    let main = fixture.on_main(&[(UNIT, Some(&suite_entry(&["b2", "f1"]))), (PART, Some(&records("adequate", &[("b2", "met"), ("f1", "met")])))]);

    fixture.refresh(BranchUpdate::Rebase);

    let new = fixture.remote_head("task");
    let log = run(&fixture.remote, &["log", "--format=%s|%an", &format!("{main}..{new}")]);
    assert_eq!(log, "Record the refund validation|Someone Else\nRefund part of an order|Ana");
    assert_eq!(fixture.text(&new, UNIT), Some(suite_entry(&["a1", "b2", "f1"])));
    assert_eq!(fixture.text(&new, PART), Some(records("adequate", &[("a1", "met"), ("b2", "met"), ("f1", "met")])));
    assert_eq!(fixture.text(&new, LIB).as_deref(), Some("fn refund() { part() }\n"));
    assert_eq!(fixture.worktree_head(), new);
    assert!(fixture.worktree_clean());
}

// spec: branch-update.derived-files/deletions-and-additions-end-as-the-base
#[test]
fn a_ledger_entry_deleted_by_the_base_or_a_derived_file_outside_the_ledger_added_on_both_sides_ends_as_the_base_has_it() {
    let fixture = Fixture::new(&[(".gitattributes", Some(".checks/records/** alondra-derived\n")), (PART, Some(&records("adequate", &[("f1", "met")])))]);
    fixture.on_task("Record validations", &[(PART, Some(&records("adequate", &[("a1", "met"), ("f1", "met")]))), (LINT, Some("lint task\n"))]);
    fixture.on_main(&[(PART, None), (LINT, Some("lint main\n"))]);

    let (_, planned) = fixture.refresh(BranchUpdate::Merge);

    let new = fixture.remote_head("task");
    assert_eq!(ready(&planned).taken, [LINT, PART]);
    assert_eq!(fixture.text(&new, PART), None);
    assert_eq!(fixture.text(&new, LINT).as_deref(), Some("lint main\n"));
}

// spec: branch-update.derived-files/additions-on-both-sides-join
#[test]
fn a_ledger_entry_added_on_both_sides_is_joined() {
    let fixture = Fixture::new(&[]);
    fixture.on_task("Record the reference", &[(REFERENCE, Some(&records("reference", &[("a1", "met")])))]);
    fixture.on_main(&[(REFERENCE, Some(&records("reference", &[("b2", "met")])))]);

    let (_, planned) = fixture.refresh(BranchUpdate::Merge);

    assert_eq!(ready(&planned).taken, [REFERENCE]);
    assert_eq!(fixture.text(&fixture.remote_head("task"), REFERENCE), Some(records("reference", &[("a1", "met"), ("b2", "met")])));
}

// spec: branch-update.derived-files/unreadable-entry-takes-the-base-version
#[test]
fn a_ledger_entry_the_engine_cannot_read_on_one_side_takes_the_bases_version() {
    let fixture = Fixture::new(&[(UNIT, Some(&suite_entry(&["f1"])))]);
    let old = fixture.on_task("Record validations", &[(UNIT, Some("inputs = [\n"))]);
    let main = fixture.on_main(&[(UNIT, Some(&suite_entry(&["b2"])))]);

    let (_, planned) = fixture.refresh(BranchUpdate::Merge);

    let new = fixture.remote_head("task");
    assert_eq!(run(&fixture.remote, &["show", "-s", "--format=%P", &new]), format!("{old} {main}"));
    assert_eq!(fixture.text(&new, UNIT), Some(suite_entry(&["b2"])));
    assert_eq!(ready(&planned).taken, [UNIT]);
}

// spec: branch-update.derived-files/task-deletions-stay-deleted
#[test]
fn with_the_merge_setting_a_ledger_entry_the_tasks_own_commits_deleted_stays_deleted() {
    let fixture = Fixture::new(&[(UNIT, Some(&suite_entry(&["f1"]))), (PART, Some(&records("adequate", &[("f1", "met")])))]);
    fixture.on_task("Drop the unit record", &[(UNIT, None), (PART, Some(&records("adequate", &[("a1", "met"), ("f1", "met")])))]);
    fixture.on_main(&[(UNIT, Some(&suite_entry(&["b2", "f1"]))), (PART, Some(&records("adequate", &[("b2", "met"), ("f1", "met")])))]);

    let (_, planned) = fixture.refresh(BranchUpdate::Merge);

    let new = fixture.remote_head("task");
    assert_eq!(ready(&planned).taken, [PART, UNIT]);
    assert_eq!(fixture.text(&new, UNIT), None);
    assert_eq!(fixture.text(&new, PART), Some(records("adequate", &[("a1", "met"), ("b2", "met"), ("f1", "met")])));
}

// spec: branch-update.derived-files/task-deletions-stay-deleted-on-rebase
#[test]
fn with_the_rebase_setting_a_ledger_entry_a_replayed_commit_deleted_stays_deleted() {
    let fixture = Fixture::new(&[(UNIT, Some("unit base\n"))]);
    fixture.on_task("Drop the unit record", &[(UNIT, None), (LIB, Some("fn refund() {}\n"))]);
    fixture.on_main(&[(UNIT, Some("unit main\n"))]);

    fixture.refresh(BranchUpdate::Rebase);

    let new = fixture.remote_head("task");
    assert_eq!(fixture.text(&new, UNIT), None);
    assert_eq!(fixture.text(&new, LIB).as_deref(), Some("fn refund() {}\n"));
}

// spec: branch-update.derived-files/declared-in-gitattributes
#[test]
fn a_path_the_base_marks_as_derived_in_its_gitattributes_is_taken_from_the_base_too() {
    let fixture = Fixture::new(&[(".gitattributes", Some(".checks/records/** alondra-derived\n")), (".checks/records/build", Some("base\n"))]);
    fixture.on_task("Check the build", &[(".checks/records/build", Some("task\n"))]);
    fixture.on_main(&[(".checks/records/build", Some("main\n"))]);

    fixture.refresh(BranchUpdate::Rebase);

    assert_eq!(fixture.text(&fixture.remote_head("task"), ".checks/records/build").as_deref(), Some("main\n"));
}

// spec: branch-update.derived-files/branch-cannot-declare-itself
#[test]
fn a_declaration_made_only_on_the_task_branch_does_not_count() {
    let fixture = Fixture::new(&[(LIB, Some("fn refund() {}\n"))]);
    let old = fixture.on_task("Refund part of an order", &[(".gitattributes", Some("crates/** alondra-derived\n")), (LIB, Some("fn refund() { task() }\n"))]);
    fixture.on_main(&[(LIB, Some("fn refund() { main() }\n"))]);

    let (_, planned) = fixture.refresh(BranchUpdate::Merge);

    assert_eq!(planned, Planned::NotDerived { conflicted: vec![LIB.to_owned()] });
    fixture.untouched(&old);
}

// spec: branch-update.derived-files/real-conflict-changes-nothing
#[test]
fn a_conflict_outside_derived_files_leaves_the_branch_as_it_was() {
    let fixture = Fixture::new(&[(UNIT, Some("unit base\n")), (LIB, Some("fn refund() {}\n"))]);
    let old = fixture.on_task("Refund part of an order", &[(UNIT, Some("unit task\n")), (LIB, Some("fn refund() { task() }\n"))]);
    fixture.on_main(&[(UNIT, Some("unit main\n")), (LIB, Some("fn refund() { main() }\n"))]);

    for method in BranchUpdate::ALL {
        let (_, planned) = fixture.refresh(method);

        assert_eq!(planned, Planned::NotDerived { conflicted: vec![LIB.to_owned()] }, "{method:?}");
        fixture.untouched(&old);
        assert!(fixture.worktree_clean());
        assert_eq!(run(&fixture.task, &["ls-files", "--unmerged"]), "");
    }
}

// spec: branch-update.derived-files/dirty-worktree-changes-nothing
#[test]
fn a_worktree_with_uncommitted_changes_is_left_alone() {
    let fixture = Fixture::new(&[(UNIT, Some("unit base\n"))]);
    let old = fixture.on_task("Record validations", &[(UNIT, Some("unit task\n"))]);
    fixture.on_main(&[(UNIT, Some("unit main\n"))]);
    change(&fixture.task, &[("README.md", Some("Billing, in progress\n"))]);

    let (_, planned) = fixture.refresh(BranchUpdate::Merge);

    assert_eq!(planned, Planned::Unavailable(DIRTY_WORKTREE.to_owned()));
    assert_eq!(fixture.remote_head("task"), old);
    assert_eq!(std::fs::read_to_string(fixture.task.join("README.md")).unwrap(), "Billing, in progress\n");
}

// spec: branch-update.combined-read/failing-update-counts-toward-the-card
#[test]
fn a_base_that_cannot_be_fetched_is_a_failed_plan_that_changes_nothing() {
    let fixture = Fixture::new(&[(UNIT, Some("unit base\n"))]);
    let old = fixture.on_task("Record validations", &[(UNIT, Some("unit task\n"))]);
    fixture.on_main(&[(UNIT, Some("unit main\n"))]);
    let request = fixture.request(BranchUpdate::Merge);
    run(&fixture.task, &["remote", "set-url", "origin", fixture.task.join("gone.git").to_str().unwrap()]);

    let planned = GitBranchRefresher.plan(&request);

    assert!(matches!(&planned, Planned::Failed(reason) if !reason.is_empty()), "a fetch that fails may work at the next look: {planned:?}");
    assert_eq!(fixture.remote_head("task"), old);
    assert_eq!(fixture.worktree_head(), old);
    assert!(fixture.worktree_clean());
}

// spec: branch-update.derived-files/worktree-elsewhere-changes-nothing
#[test]
fn a_worktree_at_another_commit_than_the_pull_requests_head_is_left_alone() {
    let fixture = Fixture::new(&[(UNIT, Some("unit base\n"))]);
    let old = fixture.on_task("Record validations", &[(UNIT, Some("unit task\n"))]);
    fixture.on_main(&[(UNIT, Some("unit main\n"))]);
    change(&fixture.task, &[("README.md", Some("Billing, unpushed\n"))]);
    run(&fixture.task, &["commit", "--quiet", "-am", "Not pushed"]);
    let local = fixture.worktree_head();

    let request = RefreshRequest { head: old.clone(), ..fixture.request(BranchUpdate::Merge) };
    let planned = GitBranchRefresher.plan(&request);

    assert_eq!(planned, Planned::Unavailable(WORKTREE_ELSEWHERE.to_owned()));
    assert_eq!(fixture.remote_head("task"), old);
    assert_eq!(fixture.worktree_head(), local);
}

// spec: branch-update.derived-files/moved-branch-is-never-overwritten
#[test]
fn a_remote_branch_that_moved_meanwhile_is_never_overwritten() {
    let fixture = Fixture::new(&[(UNIT, Some("unit base\n"))]);
    let old = fixture.on_task("Record validations", &[(UNIT, Some("unit task\n"))]);
    fixture.on_main(&[(UNIT, Some("unit main\n"))]);
    let request = fixture.request(BranchUpdate::Merge);
    let planned = GitBranchRefresher.plan(&request);
    let other = fixture._dir.join("other");
    run(&fixture._dir, &["clone", "--quiet", "-b", "task", fixture.remote.to_str().unwrap(), other.to_str().unwrap()]);
    identify(&other, "Other");
    change(&other, &[("README.md", Some("Billing, pushed meanwhile\n"))]);
    run(&other, &["commit", "--quiet", "-am", "Pushed meanwhile"]);
    run(&other, &["push", "--quiet", "origin", "task"]);
    let meanwhile = run(&other, &["rev-parse", "HEAD"]);

    let published = GitBranchRefresher.publish(&request, ready(&planned));

    assert_eq!(published, Err(BRANCH_MOVED.to_owned()));
    assert_eq!(fixture.remote_head("task"), meanwhile);
    assert_eq!(fixture.worktree_head(), old);
}

// spec: branch-update.delivered-pr/pushed-head-github-does-not-show-yet
#[test]
fn the_remote_branch_reads_at_the_head_an_update_pushed_and_a_missing_branch_reads_as_none() {
    let fixture = Fixture::new(&[(UNIT, Some("unit base\n"))]);
    let old = fixture.on_task("Record validations", &[(UNIT, Some("unit task\n"))]);
    fixture.on_main(&[(UNIT, Some("unit main\n"))]);
    assert_eq!(GitBranchRefresher.branch_head(&fixture.task, "task"), Ok(Some(old)));

    let (_, planned) = fixture.refresh(BranchUpdate::Merge);

    assert_eq!(GitBranchRefresher.branch_head(&fixture.task, "task"), Ok(Some(ready(&planned).new_head.clone())));
    assert_eq!(GitBranchRefresher.branch_head(&fixture.task, "gone"), Ok(None));
}

// spec: branch-update.combined-read/failing-reading-raises-one-card
#[test]
fn specs_git_stopped_reading_are_an_error_and_not_specs_that_do_not_load() {
    // Contents no other test reads, so that no file of this commit is already kept from another read.
    let boundary = "id = \"cut\"\nowns = [\"crates/cut/**\"]\n\n[[suite]]\nid = \"unit\"\nrun = [\"true\"]\ntests = [\"crates/cut/tests/*.rs\"]\n";
    let feature = "@spec:cut.short\nFeature: A read cut short\n  Git stops answering halfway.\n\n  @id:read @boundary:dependencies\n  Scenario: Nothing is read\n    Given a commit\n    When git stops answering\n    Then nothing is read\n";
    let fixture = Fixture::new(&[("specs/cut/boundary.toml", Some(boundary)), ("specs/cut/short.feature", Some(feature))]);
    let head = fixture.worktree_head();
    let files = crate::spec_worktree::Commit::of(&fixture.task, &head).expect("the commit is listed");
    std::fs::rename(&fixture.task, fixture._dir.join("task-gone")).unwrap();

    let listed = crate::branch_refresh::listing_of(&files, &head);

    assert!(files.cut_short(), "git could not answer for the commit's files");
    assert_eq!(listed, Err(format!("reading the specs at {head} did not finish")));
}

const BOUNDARY_TOML: &str = "id = \"billing\"\nowns = [\"crates/billing/**\"]\n\n[[suite]]\nid = \"unit\"\nrun = [\"true\"]\ntests = [\"crates/billing/tests/*.rs\"]\n";
const FEATURE: &str = "@spec:billing.partial\nFeature: Partial refunds\n  Any amount up to what is left of the order comes back.\n\n  @id:part\n  Scenario: Part of an order\n    Given a paid order of 30 EUR\n    When 10 EUR are refunded\n    Then the customer receives 10 EUR\n\n  @id:alone @boundary:dependencies\n  Scenario: Billing uses no other component\n    Given the billing crate\n    When its dependencies are listed\n    Then none is another component\n";
const TESTS: &str = "// spec: billing.partial/part\n#[test]\nfn part() {}\n\n// spec: billing.partial/alone\n#[test]\nfn alone() {}\n";

#[test]
fn what_the_spec_engine_lists_at_a_commit_is_what_expired_there() {
    let fixture = Fixture::new(&[("specs/billing/boundary.toml", Some(BOUNDARY_TOML)), ("specs/billing/partial.feature", Some(FEATURE)), ("crates/billing/tests/refunds.rs", Some(TESTS))]);
    let head = fixture.worktree_head();
    let listed = GitBranchRefresher.expired(&fixture.task, &head).expect("the commit is read");
    assert!(listed.contains(&"billing/unit".to_owned()), "{listed:?}");
    let off = Fixture::new(&[]);
    change(&off.task, &[("alondra.toml", Some("format = 1\n"))]);
    let head = off.on_task("Specs off", &[]);
    assert_eq!(GitBranchRefresher.expired(&off.task, &head), Ok(vec![]));
}

const BOUNDARY: &str = include_str!("../../../specs/branch-update/boundary.toml");

// spec: branch-update.boundary/depends-only-on-spec-engine
#[test]
fn the_only_component_bringing_a_branch_up_to_date_depends_on_is_the_spec_engine() {
    let listed: Vec<&str> = BOUNDARY.lines().filter_map(|line| line.strip_prefix("depends_on")).map(|rest| rest.trim_start().trim_start_matches('=').trim()).collect();
    assert_eq!(listed, ["[\"spec-engine\"]"]);
}

const EVIDENCE: &str = "[[judged]]\ninputs = \"sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\"\nverdict = \"met\"\nevidence = [\"sha256:eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee\"]\n";

// spec: branch-update.derived-files/entries-git-merged-are-joined
#[test]
fn with_the_merge_setting_a_ledger_entry_git_would_join_line_by_line_is_joined_by_the_engine() {
    const SPACED: &str = "# Billing\n\n\n\n\n# End\n";
    let fixture = Fixture::new(&[(PART, Some(SPACED))]);
    fixture.on_task("Record the judgement", &[(PART, Some(&format!("{SPACED}{EVIDENCE}")))]);
    fixture.on_main(&[(PART, Some(&SPACED.replacen("\n", &format!("\n{}", records("adequate", &[("11", "met")])), 1)))]);
    run(&fixture.task, &["fetch", "--quiet", "origin", "main"]);
    run(&fixture.task, &["merge-tree", "--write-tree", "HEAD", "FETCH_HEAD"]);

    let (_, planned) = fixture.refresh(BranchUpdate::Merge);

    let new = fixture.remote_head("task");
    assert_eq!(ready(&planned).taken, [PART]);
    assert_eq!(fixture.text(&new, PART), Some(format!("{}\n{EVIDENCE}", records("adequate", &[("11", "met")]))));
}

// spec: branch-update.derived-files/rebase-replays-the-task-commits
#[test]
fn with_the_rebase_setting_a_ledger_entry_git_would_join_line_by_line_is_joined_by_the_engine() {
    let fixture = Fixture::new(&[(PART, Some(&records("adequate", &[("f1", "met")]))), (LIB, Some("fn refund() {}\n"))]);
    fixture.on_task("Refund part of an order", &[(PART, Some(&records("adequate", &[("a1", "met"), ("f1", "met")]))), (LIB, Some("fn refund() { part() }\n"))]);
    fixture.on_main(&[(PART, Some(&format!("# Recorded on main\n{}", records("adequate", &[("b2", "met"), ("f1", "met")]))))]);

    let (_, planned) = fixture.refresh(BranchUpdate::Rebase);

    let new = fixture.remote_head("task");
    assert_eq!(ready(&planned).taken, [PART]);
    assert_eq!(fixture.text(&new, PART), Some(records("adequate", &[("a1", "met"), ("b2", "met"), ("f1", "met")])));
    assert_eq!(fixture.text(&new, LIB).as_deref(), Some("fn refund() { part() }\n"));
}

/// The task merges `main` and settles the conflict in `path` by hand, as a node does.
fn merge_main_resolving(fixture: &Fixture, path: &str, text: &str) {
    run(&fixture.task, &["fetch", "--quiet", "origin", "main"]);
    let merged = Command::new("git").current_dir(&fixture.task).args(["merge", "--no-edit", "origin/main"])
        .env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_NOSYSTEM", "1").output().unwrap();
    assert!(!merged.status.success(), "the merge conflicts");
    change(&fixture.task, &[(path, Some(text))]);
    run(&fixture.task, &["add", "-A"]);
    run(&fixture.task, &["commit", "--quiet", "--no-edit"]);
    run(&fixture.task, &["push", "--quiet", "origin", "task"]);
}

// spec: branch-update.derived-files/rebase-after-merged-base-takes-a-merge-commit
#[test]
fn with_the_rebase_setting_a_branch_that_merged_the_base_by_hand_is_brought_up_to_date_when_only_ledgers_conflict() {
    let fixture = Fixture::new(&[(UNIT, Some(&suite_entry(&["f1"]))), (LIB, Some("fn refund() {}\n"))]);
    fixture.on_task("Refund part of an order", &[(LIB, Some("fn refund() { task() }\n"))]);
    fixture.on_main(&[(LIB, Some("fn refund() { main() }\n"))]);
    merge_main_resolving(&fixture, LIB, "fn refund() { main(); task() }\n");
    fixture.on_task("Record the refund validation", &[(UNIT, Some(&suite_entry(&["a1", "f1"])))]);
    let main = fixture.on_main(&[(UNIT, Some(&suite_entry(&["b2", "f1"])))]);

    let (_, planned) = fixture.refresh(BranchUpdate::Rebase);

    let new = fixture.remote_head("task");
    assert_eq!(ready(&planned).new_head, new);
    assert_eq!(ready(&planned).taken, [UNIT]);
    assert_eq!(fixture.text(&new, UNIT), Some(suite_entry(&["a1", "b2", "f1"])));
    assert_eq!(fixture.text(&new, LIB).as_deref(), Some("fn refund() { main(); task() }\n"));
    assert_eq!(run(&fixture.remote, &["merge-base", &main, &new]), main);
}

const DECIDED: &str = "format = 2\n\n[specs]\nenabled = true\n\n[decisions]\nenabled = true\ndir = \"docs/decisions\"\n";
const DECISION: &str = "+++\nid = \"refund-what-is-left\"\ntitle = \"Refund what is left of the order\"\nstatus = \"accepted\"\ndate = \"2026-12-09\"\nsupersedes = []\nsuperseded_by = \"\"\n+++\n\n## Context\n\nOrders are refunded in parts.\n\n## Decision\n\nA refund never exceeds what is left.\n\n## Consequences\n\nA second refund may be smaller than asked.\n\n## Confirmation\n\nThe billing tests check it.\n";
const LATE: &str = "@spec:billing.late\n@decision:refund-what-is-left\nFeature: Late refunds\n  A refund asked after delivery comes back too.\n\n  @id:late\n  Scenario: A refund after delivery\n    Given a delivered order of 30 EUR\n    When 10 EUR are refunded\n    Then the customer receives 10 EUR\n";

fn references(fixture: &Fixture) -> String {
    run(&fixture.task, &["for-each-ref", "--format=%(refname) %(objectname)", "refs/heads", "refs/tags"])
}

// spec: branch-update.combined-read/combination-breaks-a-rule-goes-back
#[test]
fn a_combination_where_the_base_deleted_a_decision_the_head_cites_does_not_load_and_moves_nothing() {
    let fixture = Fixture::new(&[("alondra.toml", Some(DECIDED)), ("specs/billing/boundary.toml", Some(BOUNDARY_TOML)), ("specs/billing/partial.feature", Some(FEATURE)),
        ("crates/billing/tests/refunds.rs", Some(TESTS)), ("docs/decisions/refund-what-is-left.md", Some(DECISION))]);
    let head = fixture.on_task("Refund late orders", &[("specs/billing/late.feature", Some(LATE))]);
    let tip = fixture.on_main(&[("docs/decisions/refund-what-is-left.md", None)]);
    let before = references(&fixture);
    assert_eq!(GitBranchRefresher.fetch_base(&fixture.task, "main"), Ok(tip.clone()));
    assert_eq!(GitBranchRefresher.holds(&fixture.task, &head, &tip), Ok(false));
    let Ok(Combination::Read { combined: Listing::Unloadable(problems), tip: at_tip }) = GitBranchRefresher.combine(&fixture.task, &head, &tip) else {
        panic!("the combination does not load")
    };
    assert!(problems.iter().any(|p| p.contains("specs/billing/late.feature") && p.contains("refund-what-is-left")), "{problems:?}");
    assert!(!matches!(at_tip, Listing::Unloadable(_)), "the tip alone loads: {at_tip:?}");
    assert!(matches!(GitBranchRefresher.combine(&fixture.task, &head, &head), Ok(Combination::Read { combined: Listing::Owed(_), .. })), "the head alone loads");
    assert_eq!(references(&fixture), before, "no branch moved");
    assert_eq!(fixture.worktree_head(), head);
    assert_eq!(fixture.remote_head("task"), head);
    assert_eq!(fixture.remote_head("main"), tip);
    assert!(run(&fixture.task, &["status", "--porcelain"]).is_empty(), "no file of the worktree changed");
}

// spec: branch-update.combined-read/base-debt-does-not-hold-back
#[test]
fn a_combination_of_unrelated_changes_lists_what_its_two_sides_list() {
    let fixture = Fixture::new(&[("specs/billing/boundary.toml", Some(BOUNDARY_TOML)), ("specs/billing/partial.feature", Some(FEATURE)), ("crates/billing/tests/refunds.rs", Some(TESTS))]);
    let head = fixture.on_task("Billing", &[(LIB, Some("pub fn refund() {}\n"))]);
    let tip = fixture.on_main(&[("crates/shipping/src/lib.rs", Some("pub fn ship() {}\n"))]);
    GitBranchRefresher.fetch_base(&fixture.task, "main").expect("main is fetched");
    let Ok(Combination::Read { combined: Listing::Owed(combined), tip: Listing::Owed(at_tip) }) = GitBranchRefresher.combine(&fixture.task, &head, &tip) else {
        panic!("both sides load")
    };
    let at_head = GitBranchRefresher.expired(&fixture.task, &head).expect("the head is read");
    let mut both: Vec<String> = at_head.into_iter().chain(at_tip).collect();
    both.sort();
    both.dedup();
    let mut combined = combined;
    combined.sort();
    assert_eq!(combined, both);
}

// spec: branch-update.combined-read/head-holds-the-base-is-not-read
#[test]
fn a_head_that_merged_the_tip_of_its_base_holds_it() {
    let fixture = Fixture::new(&[]);
    let tip = fixture.on_main(&[("crates/shipping/src/lib.rs", Some("pub fn ship() {}\n"))]);
    GitBranchRefresher.fetch_base(&fixture.task, "main").expect("main is fetched");
    run(&fixture.task, &["merge", "--quiet", "--no-edit", "origin/main"]);
    let head = fixture.worktree_head();
    assert_eq!(GitBranchRefresher.holds(&fixture.task, &head, &tip), Ok(true));
}

// spec: branch-update.combined-read/repository-without-specs-merges-as-before
#[test]
fn a_head_without_specs_is_not_combined() {
    let fixture = Fixture::new(&[]);
    let head = fixture.on_task("Specs off", &[("alondra.toml", None)]);
    let tip = fixture.on_main(&[("crates/billing/src/lib.rs", Some("fn a() {}\n"))]);
    GitBranchRefresher.fetch_base(&fixture.task, "main").expect("main is fetched");
    assert_eq!(GitBranchRefresher.combine(&fixture.task, &head, &tip), Ok(Combination::Off));
}

// spec: branch-update.combined-read/unfetchable-base-is-not-merged
#[test]
fn a_base_that_cannot_be_fetched_is_an_error_and_moves_nothing() {
    let fixture = Fixture::new(&[]);
    let before = references(&fixture);
    assert!(GitBranchRefresher.fetch_base(&fixture.task, "nowhere").is_err());
    assert_eq!(references(&fixture), before);
}

// spec: branch-update.combined-read/combination-breaks-a-rule-goes-back
#[test]
fn a_commit_whose_specs_do_not_load_is_read_as_an_error_naming_what_breaks() {
    let fixture = Fixture::new(&[("alondra.toml", Some(DECIDED)), ("specs/billing/boundary.toml", Some(BOUNDARY_TOML)), ("specs/billing/partial.feature", Some(FEATURE)),
        ("crates/billing/tests/refunds.rs", Some(TESTS))]);
    let head = fixture.on_task("Refund late orders", &[("specs/billing/late.feature", Some(LATE))]);
    let error = GitBranchRefresher.expired(&fixture.task, &head).expect_err("the specs do not load");
    assert!(error.contains("specs/billing/late.feature") && error.contains("refund-what-is-left"), "{error}");
}

// spec: branch-update.combined-read/unfetchable-base-is-not-merged
#[test]
fn a_base_fetched_before_that_cannot_be_fetched_now_is_an_error_not_its_old_tip() {
    let fixture = Fixture::new(&[]);
    GitBranchRefresher.fetch_base(&fixture.task, "main").expect("main is fetched");
    fixture.on_main(&[("crates/shipping/src/lib.rs", Some("pub fn ship() {}\n"))]);
    run(&fixture.task, &["remote", "set-url", "origin", fixture.task.join("gone.git").to_str().unwrap()]);
    assert!(GitBranchRefresher.fetch_base(&fixture.task, "main").is_err());
}

// spec: branch-update.combined-read/conflicted-combination-goes-to-github
#[test]
fn a_combination_git_cannot_make_without_a_conflict_is_reported_conflicted_and_moves_nothing() {
    let fixture = Fixture::new(&[(LIB, Some("pub fn refund() -> u8 { 0 }\n"))]);
    let head = fixture.on_task("Refund one", &[(LIB, Some("pub fn refund() -> u8 { 1 }\n"))]);
    let tip = fixture.on_main(&[(LIB, Some("pub fn refund() -> u8 { 2 }\n"))]);
    let before = references(&fixture);
    GitBranchRefresher.fetch_base(&fixture.task, "main").expect("main is fetched");
    assert_eq!(GitBranchRefresher.holds(&fixture.task, &head, &tip), Ok(false));
    assert_eq!(GitBranchRefresher.combine(&fixture.task, &head, &tip), Ok(Combination::Conflicted));
    assert_eq!(references(&fixture), before, "no branch moved");
    assert_eq!(fixture.worktree_head(), head);
    assert_eq!(fixture.remote_head("task"), head);
    assert!(run(&fixture.task, &["status", "--porcelain"]).is_empty(), "no file of the worktree changed");
}
