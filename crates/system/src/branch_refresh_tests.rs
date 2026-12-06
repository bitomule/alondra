use super::*;
use crate::test_support::Directory;
use std::path::PathBuf;
use std::process::Command;

const SETTINGS: &str = "format = 1\n\n[specs]\nenabled = true\n";
const UNIT: &str = "specs/ledger/billing/suites/unit.toml";
const PART: &str = "specs/ledger/billing/scenarios/billing.partial/part.toml";
const REFERENCE: &str = "specs/ledger/reference/billing.toml";
const LIB: &str = "crates/billing/src/lib.rs";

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

// spec: branch-update.derived-files/merge-takes-the-base-version
#[test]
fn with_the_merge_setting_the_branch_gets_one_merge_commit_holding_the_bases_ledger_entries() {
    let fixture = Fixture::new(&[(UNIT, Some("inputs = \"sha256:01\"\n")), (LIB, Some("fn refund() {}\n"))]);
    let old = fixture.on_task("Refund part of an order", &[(UNIT, Some("inputs = \"sha256:task\"\n")), (LIB, Some("fn refund() { part() }\n"))]);
    let main = fixture.on_main(&[(UNIT, Some("inputs = \"sha256:main\"\n"))]);

    let (_, planned) = fixture.refresh(BranchUpdate::Merge);

    let new = fixture.remote_head("task");
    assert_eq!(ready(&planned).new_head, new);
    assert_eq!(ready(&planned).taken, [UNIT]);
    assert_eq!(run(&fixture.remote, &["show", "-s", "--format=%P", &new]), format!("{old} {main}"));
    assert_eq!(fixture.text(&new, UNIT).as_deref(), Some("inputs = \"sha256:main\"\n"));
    assert_eq!(fixture.text(&new, LIB).as_deref(), Some("fn refund() { part() }\n"));
    assert_eq!(fixture.worktree_head(), new);
    assert!(fixture.worktree_clean());
}

// spec: branch-update.derived-files/rebase-replays-the-task-commits
#[test]
fn with_the_rebase_setting_the_task_commits_are_replayed_on_the_base_with_the_bases_ledger_entries() {
    let fixture = Fixture::new(&[(UNIT, Some("unit base\n")), (PART, Some("part base\n")), (LIB, Some("fn refund() {}\n"))]);
    fixture.on_task("Refund part of an order", &[(UNIT, Some("unit task\n")), (LIB, Some("fn refund() { part() }\n"))]);
    run(&fixture.task, &["config", "user.name", "Someone Else"]);
    fixture.on_task("Record the refund validation", &[(PART, Some("part task\n"))]);
    let main = fixture.on_main(&[(UNIT, Some("unit main\n")), (PART, Some("part main\n"))]);

    fixture.refresh(BranchUpdate::Rebase);

    let new = fixture.remote_head("task");
    let log = run(&fixture.remote, &["log", "--format=%s|%an", &format!("{main}..{new}")]);
    assert_eq!(log, "Refund part of an order|Ana");
    assert_eq!(run(&fixture.remote, &["rev-parse", &format!("{new}^")]), main);
    assert_eq!(fixture.text(&new, UNIT).as_deref(), Some("unit main\n"));
    assert_eq!(fixture.text(&new, PART).as_deref(), Some("part main\n"));
    assert_eq!(fixture.text(&new, LIB).as_deref(), Some("fn refund() { part() }\n"));
    assert_eq!(fixture.worktree_head(), new);
    assert!(fixture.worktree_clean());
}

// spec: branch-update.derived-files/deletions-and-additions-end-as-the-base
#[test]
fn a_ledger_entry_deleted_by_the_base_or_added_on_both_sides_ends_as_the_base_has_it() {
    let fixture = Fixture::new(&[(PART, Some("part base\n"))]);
    fixture.on_task("Record validations", &[(PART, Some("part task\n")), (REFERENCE, Some("reference task\n"))]);
    fixture.on_main(&[(PART, None), (REFERENCE, Some("reference main\n"))]);

    let (_, planned) = fixture.refresh(BranchUpdate::Merge);

    let new = fixture.remote_head("task");
    assert_eq!(ready(&planned).taken, [PART, REFERENCE]);
    assert_eq!(fixture.text(&new, PART), None);
    assert_eq!(fixture.text(&new, REFERENCE).as_deref(), Some("reference main\n"));
}

// spec: branch-update.derived-files/task-deletions-stay-deleted
#[test]
fn with_the_merge_setting_a_ledger_entry_the_tasks_own_commits_deleted_stays_deleted() {
    let fixture = Fixture::new(&[(UNIT, Some("unit base\n")), (PART, Some("part base\n"))]);
    fixture.on_task("Drop the unit record", &[(UNIT, None), (PART, Some("part task\n"))]);
    fixture.on_main(&[(UNIT, Some("unit main\n")), (PART, Some("part main\n"))]);

    let (_, planned) = fixture.refresh(BranchUpdate::Merge);

    let new = fixture.remote_head("task");
    assert_eq!(ready(&planned).taken, [PART, UNIT]);
    assert_eq!(fixture.text(&new, UNIT), None);
    assert_eq!(fixture.text(&new, PART).as_deref(), Some("part main\n"));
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

const RECORDED_AT_00: &str = "[[adequate]]\ninputs = \"sha256:00\"\nverdict = \"met\"\n";
const RECORDED_AT_11_ON_TASK: &str = "[[adequate]]\ninputs = \"sha256:11\"\nverdict = \"met\"\n\n[[adequate]]\ninputs = \"sha256:00\"\nverdict = \"met\"\n";
const RECORDED_AT_11_ON_MAIN: &str = "# Recorded on main\n[[adequate]]\ninputs = \"sha256:11\"\nverdict = \"met\"\n\n[[adequate]]\ninputs = \"sha256:00\"\nverdict = \"met\"\n";

// spec: branch-update.derived-files/merge-takes-the-base-version
#[test]
fn with_the_merge_setting_a_ledger_entry_git_would_join_line_by_line_ends_as_the_base_has_it() {
    let fixture = Fixture::new(&[(PART, Some(RECORDED_AT_00))]);
    fixture.on_task("Record the refund validation", &[(PART, Some(RECORDED_AT_11_ON_TASK))]);
    fixture.on_main(&[(PART, Some(RECORDED_AT_11_ON_MAIN))]);

    let (_, planned) = fixture.refresh(BranchUpdate::Merge);

    let new = fixture.remote_head("task");
    assert_eq!(ready(&planned).taken, [PART]);
    assert_eq!(fixture.text(&new, PART).as_deref(), Some(RECORDED_AT_11_ON_MAIN));
}

// spec: branch-update.derived-files/rebase-replays-the-task-commits
#[test]
fn with_the_rebase_setting_a_ledger_entry_git_would_join_line_by_line_ends_as_the_base_has_it() {
    let fixture = Fixture::new(&[(PART, Some(RECORDED_AT_00)), (LIB, Some("fn refund() {}\n"))]);
    fixture.on_task("Refund part of an order", &[(PART, Some(RECORDED_AT_11_ON_TASK)), (LIB, Some("fn refund() { part() }\n"))]);
    fixture.on_main(&[(PART, Some(RECORDED_AT_11_ON_MAIN))]);

    let (_, planned) = fixture.refresh(BranchUpdate::Rebase);

    let new = fixture.remote_head("task");
    assert_eq!(ready(&planned).taken, [PART]);
    assert_eq!(fixture.text(&new, PART).as_deref(), Some(RECORDED_AT_11_ON_MAIN));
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
    let fixture = Fixture::new(&[(UNIT, Some("unit base\n")), (LIB, Some("fn refund() {}\n"))]);
    fixture.on_task("Refund part of an order", &[(LIB, Some("fn refund() { task() }\n"))]);
    fixture.on_main(&[(LIB, Some("fn refund() { main() }\n"))]);
    merge_main_resolving(&fixture, LIB, "fn refund() { main(); task() }\n");
    fixture.on_task("Record the refund validation", &[(UNIT, Some("unit task\n"))]);
    let main = fixture.on_main(&[(UNIT, Some("unit main\n"))]);

    let (_, planned) = fixture.refresh(BranchUpdate::Rebase);

    let new = fixture.remote_head("task");
    assert_eq!(ready(&planned).new_head, new);
    assert_eq!(ready(&planned).taken, [UNIT]);
    assert_eq!(fixture.text(&new, UNIT).as_deref(), Some("unit main\n"));
    assert_eq!(fixture.text(&new, LIB).as_deref(), Some("fn refund() { main(); task() }\n"));
    assert_eq!(run(&fixture.remote, &["merge-base", &main, &new]), main);
}
