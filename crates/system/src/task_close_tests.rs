//! The system suite of the component `task-close`: the Mac's git lists, measures and removes the
//! worktrees of a task that ends as the doubles the other suites use do.
use super::*;

fn git(dir: &std::path::Path, args: &[&str]) -> std::process::Output {
    std::process::Command::new("git").arg("-C").arg(dir).args(args).output().unwrap()
}

// spec: task-close.worktree-removal/squash-merged-branch-is-saved
// spec: task-close.worktree-removal/every-end-removes
#[test]
fn the_macs_git_counts_a_commit_a_merged_head_names_as_saved_and_stops_listing_a_removed_worktree() {
    alondra_engine_doubles::contract::squash_merged_and_removed(&GitWorktrees { claude_home: PathBuf::new }, &alondra_engine_doubles::contract::Squashing {
        task_worktree: &worktree::testing::task_worktree,
        local_commit: &|dir| {
            assert!(git(dir, &["commit", "-q", "--allow-empty", "-m", "fix"]).status.success());
            String::from_utf8(git(dir, &["rev-parse", "HEAD"]).stdout).unwrap().trim().to_owned()
        },
    });
}

fn cite(sha: &str) -> Vec<alondra_domain_model::ChecklistMark> {
    vec![alondra_domain_model::ChecklistMark {
        item: "1".into(),
        evidence: vec![alondra_domain_model::Evidence { kind: alondra_domain_model::EvidenceKind::Commit, value: sha.into(), detail: None }],
    }]
}

fn head(dir: &std::path::Path) -> String {
    String::from_utf8(git(dir, &["rev-parse", "HEAD"]).stdout).unwrap().trim().to_owned()
}

fn commit_file(dir: &std::path::Path, path: &str, text: &str) -> String {
    std::fs::create_dir_all(dir.join(path).parent().unwrap()).unwrap();
    std::fs::write(dir.join(path), text).unwrap();
    assert!(git(dir, &["add", "--", path]).status.success());
    assert!(git(dir, &["commit", "-q", "-m", path]).status.success());
    head(dir)
}

// spec: task-close.rebased-evidence/same-change-under-another-hash-counts
// spec: task-close.rebased-evidence/commit-in-the-branch-counts
#[tokio::test]
async fn a_cited_commit_counts_when_the_branch_holds_it_or_a_replay_of_its_change() {
    let root = crate::test_support::Directory::new();
    let dir = worktree::testing::task_worktree(&root, "t-rebased");
    let cited = commit_file(&dir, "src/refunds.rs", "pub fn refund() {}\n");
    assert_eq!(worktree::evidence_refusal_in(&dir, &cite(&cited)).await, None, "the branch holds the commit");

    let repo = root.join("repo");
    let main = String::from_utf8(git(&repo, &["rev-parse", "--abbrev-ref", "HEAD"]).stdout).unwrap().trim().to_owned();
    commit_file(&repo, "src/shipping.rs", "pub fn ship() {}\n");
    assert!(git(&dir, &["rebase", "-q", &main]).status.success());
    assert_ne!(head(&dir), cited, "the rebase gave the commit another hash");
    assert!(git(&dir, &["merge-base", "--is-ancestor", &cited, "HEAD"]).status.code() != Some(0), "the branch no longer holds the cited commit");
    assert_eq!(worktree::evidence_refusal_in(&dir, &cite(&cited)).await, None, "the branch holds a commit with its change");
    assert_eq!(worktree::evidence_refusal_in(&dir, &cite(&cited[..9])).await, None, "an abbreviated sha too");
}

// spec: task-close.rebased-evidence/change-not-in-the-branch-is-refused
// spec: task-close.rebased-evidence/unknown-commit-is-refused
#[tokio::test]
async fn a_cited_commit_whose_change_the_branch_does_not_hold_is_refused() {
    let root = crate::test_support::Directory::new();
    let dir = worktree::testing::task_worktree(&root, "t-foreign");
    commit_file(&dir, "src/refunds.rs", "pub fn refund() {}\n");
    assert!(git(&dir, &["checkout", "-q", "-b", "elsewhere"]).status.success());
    let foreign = commit_file(&dir, "src/invoices.rs", "pub fn invoice() {}\n");
    assert!(git(&dir, &["checkout", "-q", "-"]).status.success());

    let refused = worktree::evidence_refusal_in(&dir, &cite(&foreign)).await.expect("a change the branch does not hold is refused");
    assert_eq!(refused.code, "evidence_commit_not_in_work");
    assert!(refused.message.contains(&foreign) && refused.message.contains("point 1"), "{}", refused.message);

    let unknown = "0000000000000000000000000000000000000001";
    let refused = worktree::evidence_refusal_in(&dir, &cite(unknown)).await.expect("an unknown commit is refused");
    assert_eq!(refused.code, "evidence_commit_not_in_work");
    assert!(refused.message.contains(unknown) && refused.message.contains("point 1"), "{}", refused.message);
}

fn state_of_the_task_working_in(dir: &std::path::Path) -> DomainState {
    let mut task: alondra_domain_model::Task = serde_json::from_value(serde_json::json!({
        "id": "t1", "request_id": "r", "agent_id": "c", "title": "Refunds", "state": "running", "revision": 1,
        "started": true, "review_prs": false, "created_revision": 0, "pending_user_inputs": [], "final_presentation": null, "pr_id": null,
        "dependencies": [], "stack": null, "documents": {}, "archived": false, "model": null,
    })).unwrap();
    task.worktrees.insert(dir.to_str().unwrap().into(), alondra_domain_model::TaskWorktree {
        origin: alondra_domain_model::WorktreeOrigin::Task, branch: None, discard: false, end: None,
    });
    let mut state = DomainState::new("epoch");
    state.tasks.insert("t1".into(), task);
    state
}

// spec: task-close.rebased-evidence/same-change-under-another-hash-counts
// spec: task-close.rebased-evidence/change-not-in-the-branch-is-refused
// spec: task-close.rebased-evidence/unknown-commit-is-refused
#[tokio::test]
async fn the_port_the_final_result_goes_through_refuses_a_cited_commit_whose_change_the_branch_lacks_and_takes_a_replayed_one() {
    let root = crate::test_support::Directory::new();
    let dir = worktree::testing::task_worktree(&root, "t-delivery");
    let cited = commit_file(&dir, "src/refunds.rs", "pub fn refund() {}\n");
    let state = state_of_the_task_working_in(&dir);
    let task = TaskId::from("t1");
    let worktrees = GitWorktrees { claude_home: PathBuf::new };
    let delivered = |sha: &str| {
        let checklist = cite(sha);
        let (worktrees, state, task) = (&worktrees, &state, &task);
        async move { worktrees.evidence_refusal(state, "no-session", task, &checklist, Duration::from_secs(60)).await }
    };

    assert_eq!(delivered(&cited).await, None, "the branch holds the commit");
    let repo = root.join("repo");
    let main = String::from_utf8(git(&repo, &["rev-parse", "--abbrev-ref", "HEAD"]).stdout).unwrap().trim().to_owned();
    commit_file(&repo, "src/shipping.rs", "pub fn ship() {}\n");
    assert!(git(&dir, &["rebase", "-q", &main]).status.success());
    assert_ne!(head(&dir), cited);
    assert_eq!(delivered(&cited).await, None, "the branch holds a commit with its change");

    assert!(git(&dir, &["checkout", "-q", "-b", "elsewhere"]).status.success());
    let foreign = commit_file(&dir, "src/invoices.rs", "pub fn invoice() {}\n");
    assert!(git(&dir, &["checkout", "-q", "-"]).status.success());
    let refused = delivered(&foreign).await.expect("a change the branch lacks refuses the final result");
    assert_eq!(refused.code, "evidence_commit_not_in_work");
    assert!(refused.message.contains(&foreign) && refused.message.contains("point 1"), "{}", refused.message);
    let unknown = "0000000000000000000000000000000000000001";
    let refused = delivered(unknown).await.expect("an unknown commit refuses the final result");
    assert_eq!(refused.code, "evidence_commit_not_in_work");
    assert!(refused.message.contains(unknown) && refused.message.contains("point 1"), "{}", refused.message);
}
