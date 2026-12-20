//! The system suite of the component `task-close`: the Mac's git lists, measures and removes the
//! worktrees of a task that ends as the doubles the other suites use do.
use super::*;

pub(super) fn git(dir: &std::path::Path, args: &[&str]) -> std::process::Output {
    std::process::Command::new("git").arg("-C").arg(dir).args(args).output().unwrap()
}

// spec: task-close/worktree-removal/squash-merged-branch-is-saved [unit]
// spec: task-close/worktree-removal/every-end-removes [unit]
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

/// A task's worktree made from the tip of its remote's default branch, in a repository under `root`.
pub(super) fn fresh_worktree(root: &std::path::Path, slug: &str) -> PathBuf {
    std::fs::create_dir_all(root).unwrap();
    let root = &root.canonicalize().unwrap();
    assert!(git(root, &["init", "-q", "--bare", "remote.git"]).status.success());
    assert!(git(root, &["init", "-q", "-b", "main", "repo"]).status.success());
    let repo = root.join("repo");
    for args in [&["config", "user.email", "test@example.invalid"][..], &["config", "user.name", "Test"], &["commit", "-q", "--allow-empty", "-m", "base"],
        &["remote", "add", "origin", root.join("remote.git").to_str().unwrap()], &["push", "-q", "origin", "main"], &["fetch", "-q", "origin"],
        &["remote", "set-head", "origin", "main"]] {
        assert!(git(&repo, args).status.success(), "git {args:?}");
    }
    let dir = repo.join(".claude/worktrees").join(slug);
    assert!(git(&repo, &["worktree", "add", "-q", "--no-track", "-b", &format!("worktree-{slug}"), dir.to_str().unwrap(), "origin/main"]).status.success());
    dir
}

// spec: task-close/idle-worktree-release/own-work-kept [unit]
// spec: task-close/idle-worktree-release/clean-released-when-back-in-queue [unit]
// spec: task-close/idle-worktree-release/relaunch-recreates-and-resumes [unit]
#[test]
fn the_macs_git_tells_work_of_its_own_and_brings_a_released_worktree_back_at_its_path() {
    alondra_engine_doubles::contract::idle_release(&GitWorktrees { claude_home: PathBuf::new }, &alondra_engine_doubles::contract::Idling {
        fresh_worktree: &fresh_worktree,
        commit: &|dir| {
            assert!(git(dir, &["add", "-A"]).status.success());
            assert!(git(dir, &["commit", "-q", "-m", "work"]).status.success());
        },
        push: &|dir| assert!(git(dir, &["push", "-q", "origin", "HEAD"]).status.success()),
        branch_exists: &|repo, branch| git(repo, &["rev-parse", "--verify", "--quiet", &format!("refs/heads/{branch}")]).status.success(),
    });
}

// spec: task-close/idle-worktree-release/published-commits-released [unit]
#[tokio::test]
async fn releasing_a_worktree_leaves_its_branch_at_the_commit_it_pushed() {
    use alondra_engine_ports::worktrees::Worktrees as _;
    let root = crate::test_support::Directory::new();
    let dir = fresh_worktree(&root, "t");
    let repo = root.join("repo");
    std::fs::write(dir.join("a.rs"), "fn a() {}\n").unwrap();
    for args in [&["add", "-A"][..], &["commit", "-q", "-m", "work"], &["push", "-q", "origin", "HEAD"]] {
        assert!(git(&dir, args).status.success(), "git {args:?}");
    }
    let tip = || String::from_utf8(git(&repo, &["rev-parse", "refs/heads/worktree-t"]).stdout).unwrap();
    let pushed = tip();
    assert!(GitWorktrees { claude_home: PathBuf::new }.remove_linked(&dir).await.is_ok());
    assert!(!dir.exists());
    assert_eq!(tip(), pushed);
}

// spec: task-close/idle-worktree-release/recreated-on-the-branch-it-had [unit]
// spec: task-close/idle-worktree-release/relaunch-recreates-and-resumes [unit]
// spec: task-close/idle-worktree-release/vanished-folder-recreated [unit]
#[tokio::test]
async fn a_folder_made_again_is_on_the_branch_it_had_at_the_commit_it_had() {
    use alondra_engine_ports::worktrees::Worktrees as _;
    let worktrees = GitWorktrees { claude_home: PathBuf::new };
    for other_branch in [None, Some("port-x")] {
        let root = crate::test_support::Directory::new();
        let dir = fresh_worktree(&root, "t");
        if let Some(branch) = other_branch {
            assert!(git(&dir, &["checkout", "-q", "-b", branch]).status.success());
        }
        std::fs::write(dir.join("a.rs"), "fn a() {}\n").unwrap();
        for args in [&["add", "-A"][..], &["commit", "-q", "-m", "work"], &["push", "-q", "origin", "HEAD"]] {
            assert!(git(&dir, args).status.success(), "git {args:?}");
        }
        let head = || String::from_utf8(git(&dir, &["rev-parse", "--abbrev-ref", "HEAD"]).stdout).unwrap()
            + &String::from_utf8(git(&dir, &["rev-parse", "HEAD"]).stdout).unwrap();
        let had = head();
        assert!(worktrees.remove_linked(&dir).await.is_ok());
        assert!(!dir.exists());
        assert!(worktrees.recreate(&dir, "t", other_branch).await.is_ok());
        assert_eq!(head(), had);
    }
}

// spec: task-close/idle-worktree-release/own-work-kept [unit]
#[tokio::test]
async fn the_macs_git_counts_a_detached_head_and_a_nested_worktree_with_work_as_work_of_its_own() {
    let root = crate::test_support::Directory::new();
    let dir = fresh_worktree(&root, "t");
    let repo = root.join("repo");
    std::fs::write(repo.join(".git/info/exclude"), ".scratch/\n").unwrap();
    let nested = dir.join(".scratch/p1");
    assert!(git(&repo, &["worktree", "add", "-q", "--no-track", "-b", "port", nested.to_str().unwrap(), "origin/main"]).status.success());
    assert!(crate::worktree::own_work(&dir).await.unwrap().nothing(), "a clean nested worktree loses nothing");
    std::fs::write(nested.join("x"), "x").unwrap();
    assert_eq!(crate::worktree::own_work(&dir).await.unwrap().files, 1);
    std::fs::remove_file(nested.join("x")).unwrap();
    assert!(git(&dir, &["checkout", "-q", "--detach"]).status.success());
    assert!(!crate::worktree::own_work(&dir).await.unwrap().nothing());
}
