use super::*;
use alondra_engine_ports::branch_refresh::Owed;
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
        RefreshRequest { worktree: self.task.clone(), released: false, base: "main".into(), head_ref: "task".into(), head: self.remote_head("task"), method, merged_below: vec![], catches_up: false, replaced: None }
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

// spec: branch-update/derived-files/merge-joins-the-ledger
// spec: branch-update/delivered-pr/accepted-joined-entry-merges-without-the-node
#[test]
fn with_the_merge_setting_the_branch_gets_one_merge_commit_holding_the_joined_ledger_entry() {
    let fixture = Fixture::new(&[(UNIT, Some(&suite_entry(&["b2"]))), (LIB, Some("fn refund() {}\n"))]);
    let old = fixture.on_task("Refund part of an order", &[(UNIT, Some(&suite_entry(&["c3", "b2"]))), (LIB, Some("fn refund() { part() }\n"))]);
    let main = fixture.on_main(&[(UNIT, Some(&suite_entry(&["a1", "b2"])))]);

    let before = GitBranchRefresher.remote_head(&fixture.task, "task");
    let (_, planned) = fixture.refresh(BranchUpdate::Merge);

    let new = fixture.remote_head("task");
    assert_eq!((before, GitBranchRefresher.remote_head(&fixture.task, "task")), (Ok(Some(old.clone())), Ok(Some(new.clone()))));
    assert_eq!(GitBranchRefresher.remote_head(&fixture.task, "gone"), Ok(None));
    assert_eq!(ready(&planned).new_head, new);
    assert_eq!(ready(&planned).taken, [UNIT]);
    assert_eq!(run(&fixture.remote, &["show", "-s", "--format=%P", &new]), format!("{old} {main}"));
    assert_eq!(fixture.text(&new, UNIT), Some(suite_entry(&["c3", "a1", "b2"])));
    assert_eq!(fixture.text(&new, LIB).as_deref(), Some("fn refund() { part() }\n"));
    assert_eq!(fixture.worktree_head(), new);
    assert!(fixture.worktree_clean());
}

// spec: branch-update/derived-files/format-1-takes-the-base-version
#[test]
fn in_a_project_of_format_1_a_ledger_entry_both_sides_changed_takes_the_bases_version() {
    let single = |value: &str| format!("inputs = \"{}\"\n", fingerprint(value));
    let fixture = Fixture::new(&[("alondra.toml", Some("format = 1\n\n[specs]\nenabled = true\n")), (UNIT, Some(&single("b2"))), (LIB, Some("fn refund() {}\n"))]);
    let old = fixture.on_task("Refund part of an order", &[(UNIT, Some(&single("c3"))), (LIB, Some("fn refund() { part() }\n"))]);
    let main = fixture.on_main(&[(UNIT, Some(&single("a1")))]);

    let (_, planned) = fixture.refresh(BranchUpdate::Merge);

    let new = fixture.remote_head("task");
    assert_eq!(ready(&planned).new_head, new);
    assert_eq!(run(&fixture.remote, &["show", "-s", "--format=%P", &new]), format!("{old} {main}"));
    assert_eq!(fixture.text(&new, UNIT), Some(single("a1")));
    assert_eq!(fixture.text(&new, LIB).as_deref(), Some("fn refund() { part() }\n"));
    assert_eq!(fixture.worktree_head(), new);
    assert!(fixture.worktree_clean());
}

// spec: branch-update/derived-files/merge-takes-the-base-version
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
    assert_eq!(fixture.worktree_head(), new);
    assert!(fixture.worktree_clean());
}

// spec: branch-update/derived-files/rebase-replays-the-task-commits
#[test]
fn with_the_rebase_setting_the_task_commits_are_replayed_on_the_base_with_the_joined_ledger_entries() {
    let fixture = Fixture::new(&[(UNIT, Some(&suite_entry(&["b2"]))), (PART, Some(&records("adequate", &[("b2", "met")]))), (LIB, Some("fn refund() {}\n"))]);
    fixture.on_task("Refund part of an order", &[(UNIT, Some(&suite_entry(&["c3", "b2"]))), (LIB, Some("fn refund() { part() }\n"))]);
    run(&fixture.task, &["config", "user.name", "Someone Else"]);
    fixture.on_task("Record the refund validation", &[(PART, Some(&records("adequate", &[("c3", "met"), ("b2", "met")])))]);
    let main = fixture.on_main(&[(UNIT, Some(&suite_entry(&["a1", "b2"]))), (PART, Some(&records("adequate", &[("a1", "met"), ("b2", "met")])))]);

    fixture.refresh(BranchUpdate::Rebase);

    let new = fixture.remote_head("task");
    let log = run(&fixture.remote, &["log", "--format=%s|%an", &format!("{main}..{new}")]);
    assert_eq!(log, "Record the refund validation|Someone Else\nRefund part of an order|Ana");
    assert_eq!(fixture.text(&new, UNIT), Some(suite_entry(&["c3", "a1", "b2"])));
    assert_eq!(fixture.text(&new, PART), Some(records("adequate", &[("c3", "met"), ("a1", "met"), ("b2", "met")])));
    assert_eq!(fixture.text(&new, LIB).as_deref(), Some("fn refund() { part() }\n"));
    assert_eq!(fixture.worktree_head(), new);
    assert!(fixture.worktree_clean());
}

// spec: branch-update/derived-files/deletions-and-additions-end-as-the-base
#[test]
fn a_ledger_entry_deleted_by_the_base_or_a_derived_file_outside_the_ledger_added_on_both_sides_ends_as_the_base_has_it() {
    let fixture = Fixture::new(&[(".gitattributes", Some(".checks/records/** alondra-derived\n")), (PART, Some(&records("adequate", &[("b2", "met")])))]);
    fixture.on_task("Record validations", &[(PART, Some(&records("adequate", &[("c3", "met"), ("b2", "met")]))), (LINT, Some("lint task\n"))]);
    fixture.on_main(&[(PART, None), (LINT, Some("lint main\n"))]);

    let (_, planned) = fixture.refresh(BranchUpdate::Merge);

    let new = fixture.remote_head("task");
    assert_eq!(ready(&planned).taken, [LINT, PART]);
    assert_eq!(fixture.text(&new, PART), None);
    assert_eq!(fixture.text(&new, LINT).as_deref(), Some("lint main\n"));
}

// spec: branch-update/derived-files/additions-on-both-sides-join
#[test]
fn a_ledger_entry_added_on_both_sides_is_joined() {
    let fixture = Fixture::new(&[]);
    fixture.on_task("Record the reference", &[(REFERENCE, Some(&records("reference", &[("c3", "met")])))]);
    fixture.on_main(&[(REFERENCE, Some(&records("reference", &[("a1", "met")])))]);

    let (_, planned) = fixture.refresh(BranchUpdate::Merge);

    assert_eq!(ready(&planned).taken, [REFERENCE]);
    assert_eq!(fixture.text(&fixture.remote_head("task"), REFERENCE), Some(records("reference", &[("c3", "met"), ("a1", "met")])));
}

// spec: branch-update/derived-files/unreadable-entry-takes-the-base-version
#[test]
fn a_ledger_entry_the_engine_cannot_read_on_one_side_takes_the_bases_version() {
    let fixture = Fixture::new(&[(UNIT, Some(&suite_entry(&["b2"])))]);
    let old = fixture.on_task("Record validations", &[(UNIT, Some("inputs = [\n"))]);
    let main = fixture.on_main(&[(UNIT, Some(&suite_entry(&["a1"])))]);

    let (_, planned) = fixture.refresh(BranchUpdate::Merge);

    let new = fixture.remote_head("task");
    assert_eq!(run(&fixture.remote, &["show", "-s", "--format=%P", &new]), format!("{old} {main}"));
    assert_eq!(fixture.text(&new, UNIT), Some(suite_entry(&["a1"])));
    assert_eq!(ready(&planned).taken, [UNIT]);
}

// spec: branch-update/derived-files/task-deletions-stay-deleted
#[test]
fn with_the_merge_setting_a_ledger_entry_the_tasks_own_commits_deleted_stays_deleted() {
    let fixture = Fixture::new(&[(UNIT, Some(&suite_entry(&["b2"]))), (PART, Some(&records("adequate", &[("b2", "met")])))]);
    fixture.on_task("Drop the unit record", &[(UNIT, None), (PART, Some(&records("adequate", &[("c3", "met"), ("b2", "met")])))]);
    fixture.on_main(&[(UNIT, Some(&suite_entry(&["a1", "b2"]))), (PART, Some(&records("adequate", &[("a1", "met"), ("b2", "met")])))]);

    let (_, planned) = fixture.refresh(BranchUpdate::Merge);

    let new = fixture.remote_head("task");
    assert_eq!(ready(&planned).taken, [PART, UNIT]);
    assert_eq!(fixture.text(&new, UNIT), None);
    assert_eq!(fixture.text(&new, PART), Some(records("adequate", &[("c3", "met"), ("a1", "met"), ("b2", "met")])));
}

// spec: branch-update/derived-files/task-deletions-stay-deleted-on-rebase
#[test]
fn with_the_rebase_setting_a_ledger_entry_a_replayed_commit_deleted_stays_deleted() {
    let fixture = Fixture::new(&[(UNIT, Some("unit base\n"))]);
    let old = fixture.on_task("Drop the unit record", &[(UNIT, None), (LIB, Some("fn refund() {}\n"))]);
    let main = fixture.on_main(&[(UNIT, Some("unit main\n"))]);

    let (_, planned) = fixture.refresh(BranchUpdate::Rebase);

    let new = fixture.remote_head("task");
    assert_eq!(ready(&planned).new_head, new);
    assert_ne!(new, old, "an update was built and pushed");
    run(&fixture.remote, &["merge-base", "--is-ancestor", &main, &new]);
    assert_eq!(fixture.worktree_head(), new);
    assert_eq!(fixture.text(&new, UNIT), None);
    assert_eq!(fixture.text(&new, LIB).as_deref(), Some("fn refund() {}\n"));
}

// spec: branch-update/derived-files/declared-in-gitattributes
#[test]
fn a_path_the_base_marks_as_derived_in_its_gitattributes_is_taken_from_the_base_too() {
    let fixture = Fixture::new(&[(".gitattributes", Some(".checks/records/** alondra-derived\n")), (".checks/records/build", Some("base\n"))]);
    fixture.on_task("Check the build", &[(".checks/records/build", Some("task\n"))]);
    fixture.on_main(&[(".checks/records/build", Some("main\n"))]);

    fixture.refresh(BranchUpdate::Rebase);

    assert_eq!(fixture.text(&fixture.remote_head("task"), ".checks/records/build").as_deref(), Some("main\n"));
}

// spec: branch-update/derived-files/branch-cannot-declare-itself
#[test]
fn a_declaration_made_only_on_the_task_branch_does_not_count() {
    let fixture = Fixture::new(&[(LIB, Some("fn refund() {}\n"))]);
    let old = fixture.on_task("Refund part of an order", &[(".gitattributes", Some("crates/** alondra-derived\n")), (LIB, Some("fn refund() { task() }\n"))]);
    fixture.on_main(&[(LIB, Some("fn refund() { main() }\n"))]);

    let (_, planned) = fixture.refresh(BranchUpdate::Merge);

    assert_eq!(planned, Planned::NotDerived { conflicted: vec![LIB.to_owned()] });
    fixture.untouched(&old);
}

// spec: branch-update/derived-files/real-conflict-changes-nothing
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

// spec: branch-update/derived-files/dirty-worktree-changes-nothing
// spec: merge-queue/queue/an-accepted-pull-request-whose-worktree-holds-work-it-does-not-have-goes-back-to-the-node
#[test]
fn a_worktree_with_uncommitted_changes_is_left_alone() {
    let fixture = Fixture::new(&[(UNIT, Some("unit base\n"))]);
    let old = fixture.on_task("Record validations", &[(UNIT, Some("unit task\n"))]);
    fixture.on_main(&[(UNIT, Some("unit main\n"))]);
    change(&fixture.task, &[("README.md", Some("Billing, in progress\n"))]);

    let (_, planned) = fixture.refresh(BranchUpdate::Merge);

    assert_eq!(planned, Planned::OwnWork("the worktree has uncommitted changes".to_owned()));
    assert_eq!(fixture.remote_head("task"), old);
    assert_eq!(std::fs::read_to_string(fixture.task.join("README.md")).unwrap(), "Billing, in progress\n");
}

// spec: branch-update/derived-files/worktree-elsewhere-changes-nothing
// spec: merge-queue/queue/an-accepted-pull-request-whose-worktree-holds-work-it-does-not-have-goes-back-to-the-node
#[test]
fn a_worktree_at_another_commit_than_the_pull_requests_head_is_left_alone() {
    let fixture = Fixture::new(&[(UNIT, Some("unit base\n"))]);
    let old = fixture.on_task("Record validations", &[(UNIT, Some("unit task\n"))]);
    fixture.on_main(&[(UNIT, Some("unit main\n"))]);
    change(&fixture.task, &[("README.md", Some("Billing, unpushed\n"))]);
    run(&fixture.task, &["commit", "--quiet", "-am", "Not pushed"]);
    let local = fixture.worktree_head();

    for catches_up in [false, true] {
        let request = RefreshRequest { head: old.clone(), catches_up, ..fixture.request(BranchUpdate::Merge) };
        let planned = GitBranchRefresher.plan(&request);

        assert_eq!(planned, Planned::OwnWork("the worktree is not at the pull request's head".to_owned()));
    }
    assert_eq!(fixture.remote_head("task"), old);
    assert_eq!(fixture.worktree_head(), local);
}

// spec: merge-queue/queue/a-clean-worktree-with-nothing-of-its-own-is-moved-to-the-head-of-the-pull-request
#[test]
fn a_clean_worktree_at_a_commit_the_pull_request_holds_or_replaced_is_moved_to_the_update() {
    for replaced in [false, true] {
        let fixture = Fixture::new(&[("README.md", Some("Billing\n"))]);
        let earlier = fixture.on_task("Refund", &[(LIB, Some("fn refund() {}\n"))]);
        let head = match replaced {
            false => fixture.on_task("Refund in part", &[(LIB, Some("fn refund() { part() }\n"))]),
            true => {
                run(&fixture.task, &["commit", "--quiet", "--amend", "-m", "Refund, replayed"]);
                run(&fixture.task, &["push", "--quiet", "--force", "origin", "task"]);
                fixture.worktree_head()
            }
        };
        run(&fixture.task, &["reset", "--quiet", "--keep", &earlier]);
        let main = fixture.on_main(&[("README.md", Some("Billing and refunds\n"))]);
        let request = RefreshRequest { catches_up: true, replaced: replaced.then(|| earlier.clone()), ..fixture.request(BranchUpdate::Rebase) };
        assert_eq!(request.head, head);

        let unasked = GitBranchRefresher.plan(&RefreshRequest { catches_up: false, ..request.clone() });
        assert_eq!(unasked, Planned::OwnWork("the worktree is not at the pull request's head".to_owned()));
        let planned = GitBranchRefresher.plan(&request);
        assert_eq!(fixture.worktree_head(), earlier, "planning moves nothing");
        GitBranchRefresher.publish(&request, ready(&planned)).unwrap();

        fixture.untouched(&ready(&planned).new_head);
        assert!(fixture.worktree_clean());
        run(&fixture.task, &["merge-base", "--is-ancestor", &main, "HEAD"]);
    }
}

// spec: merge-queue/queue/up-to-date-is-merged-as-is
#[test]
fn a_branch_that_holds_its_base_is_up_to_date_whatever_its_worktree_holds() {
    let fixture = Fixture::new(&[("README.md", Some("Billing\n"))]);
    fixture.on_task("Refund", &[(LIB, Some("fn refund() {}\n"))]);
    change(&fixture.task, &[("README.md", Some("Billing, in progress\n"))]);

    assert_eq!(fixture.refresh(BranchUpdate::Rebase).1, Planned::UpToDate);
}

// spec: merge-queue/queue/a-conflict-that-only-appears-when-the-commits-are-replayed-goes-back-to-the-node
#[test]
fn commits_that_conflict_one_by_one_and_not_as_a_whole_are_not_updated() {
    let fixture = Fixture::new(&[(LIB, Some("base\n"))]);
    fixture.on_task("Try", &[(LIB, Some("tried\n"))]);
    let head = fixture.on_task("Undo", &[(LIB, Some("base\n")), ("README.md", Some("Refunds\n"))]);
    fixture.on_main(&[(LIB, Some("main\n"))]);

    assert!(matches!(GitBranchRefresher.plan(&fixture.request(BranchUpdate::Merge)), Planned::Ready(_)), "the whole change does not conflict");
    assert_eq!(GitBranchRefresher.plan(&fixture.request(BranchUpdate::Rebase)), Planned::NotDerived { conflicted: vec![LIB.to_owned()] });
    fixture.untouched(&head);
}

// spec: branch-update/delivered-pr/derived-conflict-can-be-accepted
#[test]
fn what_an_update_would_bring_is_told_from_the_repository_while_the_tasks_folder_is_released() {
    let fixture = Fixture::new(&[(UNIT, Some("unit base\n")), (LIB, Some("fn refund() {}\n"))]);
    let old = fixture.on_task("Record validations", &[(UNIT, Some("unit task\n")), (LIB, Some("fn refund() { task() }\n"))]);
    fixture.on_main(&[(UNIT, Some("unit main\n"))]);
    let request = RefreshRequest { worktree: fixture.main.clone(), released: true, ..fixture.request(BranchUpdate::Merge) };

    assert!(matches!(GitBranchRefresher.plan(&request), Planned::Ready(_)));
    fixture.on_main(&[(LIB, Some("fn refund() { main() }\n"))]);
    assert_eq!(GitBranchRefresher.plan(&request), Planned::NotDerived { conflicted: vec![LIB.to_owned()] });
    fixture.untouched(&old);
}

#[test]
fn a_branch_whose_first_fetch_fails_is_fetched_again() {
    use std::os::unix::fs::PermissionsExt as _;
    let fixture = Fixture::new(&[(UNIT, Some(&suite_entry(&["b2"])))]);
    fixture.on_task("Validate the refund", &[(UNIT, Some(&suite_entry(&["c3", "b2"])))]);
    fixture.on_main(&[(UNIT, Some(&suite_entry(&["a1", "b2"])))]);
    let (remote, failed) = (fixture.remote.with_file_name("upload-pack"), fixture.remote.with_file_name("failed"));
    std::fs::write(&remote, format!("#!/bin/sh\n[ -e '{0}' ] || {{ : > '{0}'; echo 'the connection was closed' >&2; exit 1; }}\nexec git-upload-pack \"$@\"\n", failed.display())).unwrap();
    std::fs::set_permissions(&remote, std::fs::Permissions::from_mode(0o755)).unwrap();
    let request = fixture.request(BranchUpdate::Merge);
    run(&fixture.task, &["config", "remote.origin.uploadpack", remote.to_str().unwrap()]);

    let planned = GitBranchRefresher.plan(&request);

    assert!(failed.exists(), "the first fetch failed");
    assert_eq!(ready(&planned).taken, [UNIT]);
}

#[test]
fn updates_of_one_worktree_built_at_the_same_time_do_not_get_in_each_others_way() {
    let fixture = Fixture::new(&[(UNIT, Some("unit base\n"))]);
    fixture.on_task("Record validations", &[(UNIT, Some("unit task\n"))]);
    let request = fixture.request(BranchUpdate::Merge);
    for round in 0..5 {
        fixture.on_main(&[(UNIT, Some(&format!("unit main {round}\n")))]);
        let together = std::sync::Barrier::new(3);
        let plans: Vec<Planned> = std::thread::scope(|scope| {
            let running: Vec<_> = (0..3).map(|_| scope.spawn(|| { together.wait(); GitBranchRefresher.plan(&request) })).collect();
            running.into_iter().map(|plan| plan.join().unwrap()).collect()
        });
        assert!(plans.iter().all(|plan| matches!(plan, Planned::Ready(_))), "{plans:?}");
    }
}

// spec: merge-queue/queue/what-keeps-failing-to-bring-an-accepted-pull-request-up-to-date-sends-it-back-after-6-tries
#[test]
fn a_push_the_remote_refuses_leaves_the_branch_and_the_worktree_as_they_were() {
    use std::os::unix::fs::PermissionsExt as _;
    let fixture = Fixture::new(&[(UNIT, Some("unit base\n"))]);
    let old = fixture.on_task("Record validations", &[(UNIT, Some("unit task\n"))]);
    fixture.on_main(&[(UNIT, Some("unit main\n"))]);
    let hook = fixture.remote.join("hooks/pre-receive");
    std::fs::create_dir_all(hook.parent().unwrap()).unwrap();
    std::fs::write(&hook, "#!/bin/sh\nexit 1\n").unwrap();
    std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    let request = fixture.request(BranchUpdate::Merge);
    let planned = GitBranchRefresher.plan(&request);

    let published = GitBranchRefresher.publish(&request, ready(&planned));

    assert!(published.is_err(), "{published:?}");
    fixture.untouched(&old);
    assert!(fixture.worktree_clean());
}

// spec: branch-update/derived-files/moved-branch-is-never-overwritten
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

    assert_eq!(published, Err("the branch moved on the remote".to_owned()));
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
    assert!(listed.judgments.contains(&"billing/unit".to_owned()), "{listed:?}");
    let off = Fixture::new(&[]);
    change(&off.task, &[("alondra.toml", Some("format = 1\n"))]);
    let head = off.on_task("Specs off", &[]);
    assert_eq!(GitBranchRefresher.expired(&off.task, &head), Ok(Owed::default()));
}

const EVIDENCE: &str = "[[judged]]\ninputs = \"sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\"\nverdict = \"met\"\nevidence = [\"sha256:eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee\"]\n";

// spec: branch-update/derived-files/entries-git-merged-are-joined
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

// spec: branch-update/derived-files/rebase-replays-the-task-commits
#[test]
fn with_the_rebase_setting_a_ledger_entry_git_would_join_line_by_line_is_joined_by_the_engine() {
    let fixture = Fixture::new(&[(PART, Some(&records("adequate", &[("b2", "met")]))), (LIB, Some("fn refund() {}\n"))]);
    fixture.on_task("Refund part of an order", &[(PART, Some(&records("adequate", &[("c3", "met"), ("b2", "met")]))), (LIB, Some("fn refund() { part() }\n"))]);
    fixture.on_main(&[(PART, Some(&format!("# Recorded on main\n{}", records("adequate", &[("a1", "met"), ("b2", "met")]))))]);

    let (_, planned) = fixture.refresh(BranchUpdate::Rebase);

    let new = fixture.remote_head("task");
    assert_eq!(ready(&planned).taken, [PART]);
    assert_eq!(fixture.text(&new, PART), Some(records("adequate", &[("c3", "met"), ("a1", "met"), ("b2", "met")])));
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

// spec: branch-update/derived-files/rebase-after-merged-base-takes-a-merge-commit
#[test]
fn with_the_rebase_setting_a_branch_that_merged_the_base_by_hand_is_brought_up_to_date_when_only_ledgers_conflict() {
    let fixture = Fixture::new(&[(UNIT, Some(&suite_entry(&["b2"]))), (LIB, Some("fn refund() {}\n"))]);
    fixture.on_task("Refund part of an order", &[(LIB, Some("fn refund() { task() }\n"))]);
    fixture.on_main(&[(LIB, Some("fn refund() { main() }\n"))]);
    merge_main_resolving(&fixture, LIB, "fn refund() { main(); task() }\n");
    fixture.on_task("Record the refund validation", &[(UNIT, Some(&suite_entry(&["c3", "b2"])))]);
    let main = fixture.on_main(&[(UNIT, Some(&suite_entry(&["a1", "b2"])))]);

    let (_, planned) = fixture.refresh(BranchUpdate::Rebase);

    let new = fixture.remote_head("task");
    assert_eq!(ready(&planned).new_head, new);
    assert_eq!(ready(&planned).taken, [UNIT]);
    assert_eq!(fixture.text(&new, UNIT), Some(suite_entry(&["c3", "a1", "b2"])));
    assert_eq!(fixture.text(&new, LIB).as_deref(), Some("fn refund() { main(); task() }\n"));
    assert_eq!(run(&fixture.remote, &["merge-base", &main, &new]), main);
}

/// `task` holds a lower pull request and the one stacked on it, the lower one squash-merged into
/// `main`: the head it was merged at, and the head of the stacked one.
fn squashed_below(fixture: &Fixture) -> (String, String) {
    let below = fixture.on_task("Refund part of an order", &[(LIB, Some("fn refund() { part() }\n"))]);
    let above = fixture.on_task("Refund in two currencies", &[(LIB, Some("fn refund() { part(currency()) }\n"))]);
    fixture.on_main(&[(LIB, Some("fn refund() { part() }\n"))]);
    (below, above)
}

impl Fixture {
    fn stacked_request(&self, below: &str) -> RefreshRequest {
        RefreshRequest { merged_below: vec![below.to_owned()], ..self.request(BranchUpdate::Rebase) }
    }
}

// spec: branch-update/stacked-pr/restacked-and-merged
#[test]
fn a_branch_above_a_squash_merged_one_is_replayed_with_only_its_own_commits_and_no_worktree_moves() {
    let fixture = Fixture::new(&[(LIB, Some("fn refund() {}\n"))]);
    let (below, above) = squashed_below(&fixture);
    let main = fixture.remote_head("main");
    change(&fixture.task, &[("README.md", Some("Billing, in progress\n"))]);
    let request = fixture.stacked_request(&below);

    let planned = GitBranchRefresher.plan(&request);
    GitBranchRefresher.publish(&request, ready(&planned)).expect("pushed with a lease");

    let new = fixture.remote_head("task");
    assert_eq!(run(&fixture.remote, &["rev-list", &format!("{main}..{new}")]), new, "one commit, its own");
    assert_eq!(run(&fixture.remote, &["show", "-s", "--format=%s", &new]), "Refund in two currencies");
    assert_eq!(fixture.text(&new, LIB).as_deref(), Some("fn refund() { part(currency()) }\n"));
    assert_eq!(fixture.worktree_head(), above);
    assert_eq!(run(&fixture.task, &["rev-list", "--count", "HEAD", "--not", "--remotes"]), "0", "nothing reads as unpushed work");
    assert_eq!(std::fs::read_to_string(fixture.task.join("README.md")).unwrap(), "Billing, in progress\n");
}

// spec: branch-update/stacked-pr/restacked-and-merged
#[test]
fn the_published_commits_are_kept_before_the_replay_is_pushed() {
    use std::os::unix::fs::PermissionsExt as _;
    let fixture = Fixture::new(&[(LIB, Some("fn refund() {}\n"))]);
    let (below, above) = squashed_below(&fixture);
    let hook = fixture.remote.join("hooks/pre-receive");
    std::fs::create_dir_all(hook.parent().unwrap()).unwrap();
    let script = format!("#!/bin/sh\nunset GIT_DIR GIT_QUARANTINE_PATH\nexec git -C '{}' rev-parse --verify --quiet refs/remotes/alondra-replaced/{above}\n", fixture.task.display());
    std::fs::write(&hook, script).unwrap();
    std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    let request = fixture.stacked_request(&below);

    let planned = GitBranchRefresher.plan(&request);

    GitBranchRefresher.publish(&request, ready(&planned)).expect("the remote finds the commits kept");
}

// spec: branch-update/stacked-pr/restacked-and-merged
#[test]
fn a_replayed_branch_is_not_replayed_again_when_the_default_branch_moves() {
    let fixture = Fixture::new(&[(LIB, Some("fn refund() {}\n"))]);
    let (below, _) = squashed_below(&fixture);
    let request = fixture.stacked_request(&below);
    let planned = GitBranchRefresher.plan(&request);
    GitBranchRefresher.publish(&request, ready(&planned)).expect("pushed");
    fixture.on_main(&[("README.md", Some("Billing, moved on\n"))]);

    assert_eq!(GitBranchRefresher.plan(&fixture.stacked_request(&below)), Planned::NotStacked);
}

// spec: branch-update/stacked-pr/real-conflict-goes-back
#[test]
fn a_replayed_commit_that_conflicts_outside_derived_files_changes_nothing() {
    let fixture = Fixture::new(&[(LIB, Some("fn refund() {}\n"))]);
    let (below, above) = squashed_below(&fixture);
    fixture.on_main(&[(LIB, Some("fn refund() { all() }\n"))]);

    let planned = GitBranchRefresher.plan(&fixture.stacked_request(&below));

    assert_eq!(planned, Planned::NotDerived { conflicted: vec![LIB.to_owned()] });
    assert_eq!(fixture.remote_head("task"), above);
}

#[test]
fn a_branch_that_merged_its_base_is_replayed_as_one_commit_with_the_same_change() {
    let fixture = Fixture::new(&[(LIB, Some("fn refund() {}\n"))]);
    let (below, _) = squashed_below(&fixture);
    fixture.on_main(&[("README.md", Some("Billing, moved on\n"))]);
    run(&fixture.task, &["fetch", "--quiet", "origin", "main"]);
    run(&fixture.task, &["merge", "--quiet", "-s", "ort", "-X", "ours", "-m", "Merge main", "origin/main"]);
    run(&fixture.task, &["push", "--quiet", "origin", "task"]);
    fixture.on_main(&[("NOTES.md", Some("Later\n"))]);
    let main = fixture.remote_head("main");
    let request = fixture.stacked_request(&below);

    let planned = GitBranchRefresher.plan(&request);
    GitBranchRefresher.publish(&request, ready(&planned)).expect("pushed");

    let new = fixture.remote_head("task");
    assert_eq!(run(&fixture.remote, &["show", "-s", "--format=%P", &new]), main);
    assert_eq!(fixture.text(&new, LIB).as_deref(), Some("fn refund() { part(currency()) }\n"));
}

const PROBATA_SETTINGS: &str = "format = 2\n\n[specs]\nenabled = true\nengine = 'probata'\n";
const PROBATA_METHODS: &str = "[runner.unit]\npath = \"tools/runner.sh\"\n";
const PROBATA_BILLING: &str = "Feature: Billing\n\n  @unit\n  Scenario: Refund what is left\n    Given a paid order of 30 EUR\n    When 10 EUR are refunded\n    Then the customer receives 10 EUR\n";
const PROBATA_TEST: &str = concat!("// ", "spec: billing/refund-what-is-left\nfn refunds() {}\n");
const PROBATA_CODE: &str = concat!("// ", "implements: billing\nfn refund() {}\n");
/// The run of every test, which Probata 0.14 asks for again at every content it has not passed at.
const PROBATA_COMPLETE: &str = "complete";
/// A runner of the methods protocol whose one check reads `src/refund.rs` and passes.
const PROBATA_RUNNER: &str = r#"#!/bin/sh
read -r request
case "$request" in
  *'"request":"run"'*) echo '{"protocol":"probata.methods/1","results":[{"id":"billing/refund-what-is-left[unit]","passed":true,"detail":"passed"}]}' ;;
  *) echo '{"protocol":"probata.methods/1","tasks":[{"id":"all","satisfies":["billing/refund-what-is-left[unit]"],"inputs":["src/refund.rs"],"payload":{}}]}' ;;
esac
"#;

fn complete_run_owed() -> Result<Owed, String> {
    Ok(Owed { tests: vec![PROBATA_COMPLETE.to_owned()], ..Default::default() })
}

/// A Probata project whose task branch passed its one test.
fn probata_task_validated() -> Fixture {
    use std::os::unix::fs::PermissionsExt;
    let fixture = Fixture::new(&[
        ("alondra.toml", Some(PROBATA_SETTINGS)), ("specs/probata.toml", Some(PROBATA_METHODS)), ("specs/billing/billing.feature", Some(PROBATA_BILLING)),
        ("tests/refund_test.rs", Some(PROBATA_TEST)), ("src/refund.rs", Some(PROBATA_CODE)), ("state/rates.txt", Some("1.0\n")), ("tools/runner.sh", Some(PROBATA_RUNNER)),
    ]);
    std::fs::set_permissions(fixture.task.join("tools/runner.sh"), std::fs::Permissions::from_mode(0o755)).unwrap();
    let old = fixture.on_task("Refund what is left", &[("tests/refund_test.rs", Some(&format!("{PROBATA_TEST}fn more() {{}}\n")))]);
    let workspace = probata::read(&probata::Source::Folder, &[fixture.task.join("specs")], &fixture.task).unwrap();
    let validated = workspace.validate(&fixture.task, probata::Validation::Run { all: false, component: None, report: None }).unwrap();
    assert!(validated.runs.iter().all(|run| run.passed), "{:?}", validated.runs.iter().map(|run| &run.detail).collect::<Vec<_>>());
    probata::ledger::store::close(&fixture.task);
    assert_eq!(GitBranchRefresher.expired(&fixture.task, &old), Ok(Owed::default()), "the branch's own test passed");
    fixture
}

// spec: probata-delivery/probata-delivery/an-update-that-reopens-checks
#[test]
fn bringing_in_a_base_that_changed_what_a_probata_test_reads_gives_back_that_check() {
    let fixture = probata_task_validated();
    fixture.on_main(&[("src/refund.rs", Some(&format!("{PROBATA_CODE}fn rates() {{}}\n")))]);

    let (_, planned) = fixture.refresh(BranchUpdate::Merge);

    let new = ready(&planned).new_head.clone();
    assert_eq!(fixture.worktree_head(), new);
    assert_eq!(GitBranchRefresher.expired(&fixture.task, &new), complete_run_owed());
}

// spec: merge-queue/queue/a-worktree-released-before-the-updated-head-was-read-is-made-again-to-read-it
#[test]
fn a_probata_commit_is_read_in_the_checkout_that_holds_it_and_in_no_other() {
    let fixture = probata_task_validated();
    fixture.on_main(&[("NOTES.md", Some("Later\n"))]);
    let (_, planned) = fixture.refresh(BranchUpdate::Merge);
    let new = ready(&planned).new_head.clone();
    run(&fixture.main, &["fetch", "--quiet", "origin", "task"]);

    assert_eq!(GitBranchRefresher.expired(&fixture.task, &new), complete_run_owed());
    let elsewhere = run(&fixture.main, &["rev-parse", "HEAD"]);
    let unread = GitBranchRefresher.expired(&fixture.main, &new).expect_err("the other checkout is at another commit");
    assert!(unread.contains(&elsewhere[..7]), "{unread}");
}

/// The task's branch above a squash-merged one, in a Probata project, replayed and pushed: the head
/// its folder stays at, and the new one.
fn probata_task_restacked(fixture: &Fixture) -> (String, String) {
    let below = fixture.remote_head("task");
    let above = fixture.on_task("Say how refunds round", &[("NOTES.md", Some("Refunds round down\n"))]);
    fixture.on_main(&[("tests/refund_test.rs", Some(&format!("{PROBATA_TEST}fn more() {{}}\n")))]);
    let request = fixture.stacked_request(&below);
    let planned = GitBranchRefresher.plan(&request);
    GitBranchRefresher.publish(&request, ready(&planned)).expect("pushed with a lease");
    (above, ready(&planned).new_head.clone())
}

// spec: branch-update/stacked-pr/a-rebased-pull-request-that-probata-reads-is-read-in-its-own-worktree-moved-to-the-rebased-head
#[test]
fn a_replayed_probata_branch_is_read_in_its_worktree_moved_to_the_new_head() {
    let fixture = probata_task_validated();
    let other = fixture.task.with_file_name("other");
    run(&fixture.task, &["worktree", "add", "--quiet", "-b", "other", other.to_str().unwrap()]);
    let elsewhere = [&fixture.main, &other].map(|folder| run(folder, &["rev-parse", "HEAD"]));
    let (above, new) = probata_task_restacked(&fixture);
    let main = fixture.remote_head("main");

    GitBranchRefresher.follow(&fixture.task, &above, &new).expect("the worktree is clean at the replaced head");

    assert_eq!(GitBranchRefresher.expired(&fixture.task, &new), complete_run_owed());
    assert_eq!(fixture.worktree_head(), new);
    assert!(fixture.worktree_clean());
    assert_eq!(run(&fixture.task, &["symbolic-ref", "--short", "HEAD"]), "task");
    assert_eq!(run(&fixture.task, &["rev-parse", &format!("refs/remotes/alondra-replaced/{above}")]), above, "what it left is kept");
    assert_eq!([run(&fixture.main, &["rev-parse", "HEAD"]), run(&other, &["rev-parse", "HEAD"])], [main, elsewhere[1].clone()]);
    GitBranchRefresher.follow(&fixture.task, &above, &new).expect("it is there already");
}

// spec: branch-update/stacked-pr/a-worktree-with-uncommitted-changes-keeps-them-when-its-pull-request-is-rebased
#[test]
fn a_worktree_with_uncommitted_changes_keeps_them_and_does_not_follow() {
    let fixture = probata_task_validated();
    let (above, new) = probata_task_restacked(&fixture);
    change(&fixture.task, &[("README.md", Some("Billing, in progress\n"))]);

    assert_eq!(GitBranchRefresher.follow(&fixture.task, &above, &new), Err(ProbataUnread::NotClean(vec!["README.md".into()])));

    assert_eq!(fixture.worktree_head(), above);
    assert_eq!(std::fs::read_to_string(fixture.task.join("README.md")).unwrap(), "Billing, in progress\n");
}

// spec: branch-update/stacked-pr/a-worktree-with-commits-after-the-pull-request-s-head-stays-at-them-when-it-is-rebased
#[test]
fn a_worktree_with_commits_after_the_replaced_head_does_not_follow() {
    let fixture = probata_task_validated();
    let (above, new) = probata_task_restacked(&fixture);
    change(&fixture.task, &[("README.md", Some("Billing, later\n"))]);
    run(&fixture.task, &["commit", "--quiet", "-am", "Later"]);
    let later = fixture.worktree_head();

    assert_eq!(GitBranchRefresher.follow(&fixture.task, &above, &new), Err(ProbataUnread::NotCheckedOut { head: later.clone() }));

    assert_eq!(fixture.worktree_head(), later);
    assert_eq!(run(&fixture.task, &["rev-parse", "refs/heads/task"]), later);
}

fn accepted_then(fixture: &Fixture) -> String {
    fixture.on_task("Refunds", &[(LIB, Some("fn refund() {}\n"))])
}

fn compared(fixture: &Fixture, accepted: &str, head: &str) -> Compared {
    GitBranchRefresher.since_accepted(&fixture.task, "main", accepted, head)
}

fn differs(files: &[&str], specs: u32, conflicts: &[&str]) -> Compared {
    let owned = |list: &[&str]| list.iter().map(|path| (*path).to_owned()).collect();
    Compared::Changed(Difference { files: owned(files), specs, conflicts: owned(conflicts) })
}

// spec: merge-queue/standing-acceptance/what-counts-as-a-change-when-the-head-is-another
#[test]
fn what_only_main_changed_and_derived_files_are_no_change() {
    for rebased in [false, true] {
        let fixture = Fixture::new(&[(LIB, Some("\n"))]);
        let accepted = accepted_then(&fixture);
        fixture.on_main(&[("README.md", Some("Billing, again\n"))]);
        run(&fixture.task, &["fetch", "--quiet", "origin"]);
        if rebased {
            run(&fixture.task, &["rebase", "--quiet", "origin/main"]);
            run(&fixture.task, &["push", "--quiet", "--force", "origin", "task"]);
        } else {
            run(&fixture.task, &["merge", "--quiet", "--no-edit", "origin/main"]);
        }
        let head = run(&fixture.task, &["rev-parse", "HEAD"]);
        assert_eq!(compared(&fixture, &accepted, &head), Compared::Unchanged, "rebased: {rebased}");
        let judged = fixture.on_task("Judge", &[(PART, Some("verdict = \"met\"\n"))]);
        assert_eq!(compared(&fixture, &accepted, &judged), Compared::Unchanged, "only the ledger changed");
    }
}

// spec: merge-queue/standing-acceptance/what-counts-as-a-change-when-the-head-is-another
#[test]
fn the_agents_own_edits_are_changes_down_to_the_spaces() {
    for (path, text, specs) in [
        (LIB, "fn refund() {}\nfn more() {}\n", 0),
        (LIB, "fn refund()  {}\n", 0),
        ("specs/billing/refunds.feature", "Feature: Refunds\n", 1),
    ] {
        let fixture = Fixture::new(&[(LIB, Some("\n"))]);
        let accepted = accepted_then(&fixture);
        let head = fixture.on_task("More", &[(path, Some(text))]);
        assert_eq!(compared(&fixture, &accepted, &head), differs(&[path], specs, &[]));
    }
}

// spec: merge-queue/standing-acceptance/what-counts-as-a-change-when-the-head-is-another
#[test]
fn a_resolved_conflict_counts_as_a_change_even_in_a_lock_file() {
    const LOCK: &str = "MODULE.bazel.lock";
    let fixture = Fixture::new(&[(LOCK, Some("one\n"))]);
    let accepted = fixture.on_task("Lock", &[(LOCK, Some("task\n"))]);
    fixture.on_main(&[(LOCK, Some("main\n"))]);
    run(&fixture.task, &["fetch", "--quiet", "origin"]);
    run(&fixture.task, &["merge", "--quiet", "--no-edit", "-X", "ours", "origin/main"]);
    let head = run(&fixture.task, &["rev-parse", "HEAD"]);
    assert_eq!(compared(&fixture, &accepted, &head), differs(&[LOCK], 0, &[LOCK]));
    assert!(fixture.worktree_clean(), "comparing writes nothing");
}

// spec: merge-queue/standing-acceptance/a-comparison-that-cannot-be-read-shows-the-card
#[test]
fn a_commit_git_no_longer_has_cannot_be_compared() {
    let fixture = Fixture::new(&[]);
    let head = accepted_then(&fixture);
    assert_eq!(compared(&fixture, &"9".repeat(40), &head), Compared::Unreadable);
}
