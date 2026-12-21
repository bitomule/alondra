//! The system suite of the open-task lock of the component `task-close`: the Mac's git keeps the
//! worktree of an open task locked, refuses to remove it, and unlocks it when the task lets it go.
use super::*;

fn git(dir: &std::path::Path, args: &[&str]) -> std::process::Output {
    std::process::Command::new("git").arg("-C").arg(dir).args(args).output().unwrap()
}

fn listing(repository: &std::path::Path) -> String {
    String::from_utf8(git(repository, &["worktree", "list", "--porcelain"]).stdout).unwrap()
}

fn repository_of(worktree: &std::path::Path) -> std::path::PathBuf {
    worktree.ancestors().nth(3).unwrap().to_path_buf()
}

fn shows_lock(repository: &std::path::Path, task: &str) -> bool {
    listing(repository).lines().any(|line| line == format!("locked Alondra task {task} is open"))
}

async fn locked_task_worktree(task: &str) -> (tempfile::TempDir, std::path::PathBuf) {
    let root = tempfile::tempdir().unwrap();
    let worktree = worktree::testing::task_worktree(root.path(), task);
    worktree::lock(&worktree, task).await;
    (root, worktree)
}

// spec: task-close/open-task-lock/new-worktree-locked [unit]
#[tokio::test]
async fn the_macs_git_lists_the_worktree_of_an_open_task_locked_with_its_reason() {
    let (_root, worktree) = locked_task_worktree("t-a").await;
    assert!(shows_lock(&repository_of(&worktree), "t-a"), "{}", listing(&repository_of(&worktree)));
}

// spec: task-close/open-task-lock/new-worktree-locked [unit]
#[tokio::test]
async fn a_worktree_made_for_a_task_is_locked_by_the_command_that_makes_it() {
    let root = tempfile::tempdir().unwrap();
    let worktree = worktree::testing::remoteless_task_worktree(root.path(), "t-a");
    let repository = repository_of(&worktree);
    assert!(git(&repository, &["worktree", "remove", "--force", worktree.to_str().unwrap()]).status.success());
    assert!(git(&repository, &["worktree", "prune"]).status.success());
    let made = launch_worktree::isolate_in(&repository, "t-a", None, None, None).await.expect("a worktree for the task");
    assert!(shows_lock(&repository, "t-a"), "{}", listing(&repository));
    assert!(made.dir().join(".git").is_file());
}

// spec: task-close/open-task-lock/new-worktree-locked [unit]
#[tokio::test]
async fn a_worktree_made_for_a_task_with_no_branch_yet_is_locked_with_its_reason() {
    let root = tempfile::tempdir().unwrap();
    let repository = repository_of(&worktree::testing::remoteless_task_worktree(root.path(), "t-earlier"));
    assert!(!git(&repository, &["show-ref", "--verify", "--quiet", "refs/heads/worktree-t-a"]).status.success());
    let made = launch_worktree::isolate_in(&repository, "t-a", None, None, None).await.expect("a worktree for the task");
    assert!(shows_lock(&repository, "t-a"), "{}", listing(&repository));
    assert!(made.dir().join(".git").is_file());
}

// spec: task-close/open-task-lock/lock-refuses-forced-remove [unit]
#[tokio::test]
async fn a_locked_worktree_refuses_a_forced_removal_and_stays_on_disk() {
    let (_root, worktree) = locked_task_worktree("t-a").await;
    let repository = repository_of(&worktree);
    let removal = git(&repository, &["worktree", "remove", "--force", worktree.to_str().unwrap()]);
    assert!(!removal.status.success(), "git removed a locked worktree");
    assert!(worktree.is_dir());
    assert!(shows_lock(&repository, "t-a"));
}

// spec: task-close/open-task-lock/lock-refuses-forced-remove [unit]
#[tokio::test]
async fn pruning_keeps_the_record_of_a_locked_worktree_whose_folder_is_gone() {
    let (_root, worktree) = locked_task_worktree("t-a").await;
    let repository = repository_of(&worktree);
    std::fs::remove_dir_all(&worktree).unwrap();
    assert!(git(&repository, &["worktree", "prune"]).status.success());
    assert!(listing(&repository).contains("t-a"), "{}", listing(&repository));
}

// spec: task-close/open-task-lock/existing-worktrees-locked [unit]
#[tokio::test]
async fn locking_a_worktree_the_previous_version_made_locks_it_once_and_leaves_another_lock_alone() {
    let root = tempfile::tempdir().unwrap();
    let worktree = worktree::testing::task_worktree(root.path(), "t-a");
    let repository = repository_of(&worktree);
    assert!(!listing(&repository).contains("locked"));
    worktree::lock(&worktree, "t-a").await;
    worktree::lock(&worktree, "t-a").await;
    assert!(shows_lock(&repository, "t-a"));
    let other = root.path().join("other");
    assert!(git(&repository, &["worktree", "add", "-q", "-b", "mine", other.to_str().unwrap()]).status.success());
    assert!(git(&other, &["worktree", "lock", "--reason", "my own reason", "."]).status.success());
    worktree::lock(&other, "t-b").await;
    worktree::unlock(&other).await;
    assert!(listing(&repository).lines().any(|line| line == "locked my own reason"), "{}", listing(&repository));
}

// spec: task-close/open-task-lock/recreated-worktree-locked [unit]
#[tokio::test]
async fn a_worktree_made_again_after_its_folder_was_deleted_is_locked_even_when_git_kept_the_old_locked_record() {
    let (_root, worktree) = locked_task_worktree("t-a").await;
    let worktree = worktree.canonicalize().unwrap();
    let repository = repository_of(&worktree);
    std::fs::remove_dir_all(&worktree).unwrap();
    let made = launch_worktree::recreate(&worktree, "t-a", None).await.expect("the folder made again");
    assert_eq!(made, alondra_engine_ports::worktrees::Recreated::FromBranch);
    assert!(worktree.join(".git").is_file());
    assert!(shows_lock(&repository, "t-a"), "{}", listing(&repository));
    assert_eq!(listing(&repository).matches("worktree ").count(), 2, "{}", listing(&repository));
}

// spec: task-close/open-task-lock/end-unlocks-and-removes [unit]
#[tokio::test]
async fn unlocking_a_locked_worktree_lets_git_remove_it() {
    let (_root, worktree) = locked_task_worktree("t-a").await;
    let repository = repository_of(&worktree);
    worktree::unlock(&worktree).await;
    assert!(!listing(&repository).contains("locked"), "{}", listing(&repository));
    assert!(worktree::remove_linked(&worktree).await.is_ok());
    assert!(!worktree.exists());
    assert!(!listing(&repository).contains("t-a"));
}

fn gone_for_good(repository: &std::path::Path, worktree: &std::path::Path) {
    assert!(!worktree.exists(), "the folder is still on disk");
    assert!(!listing(repository).contains("t-a"), "{}", listing(repository));
    assert!(!repository.join(".git/worktrees/t-a").exists(), "git kept the record of the worktree");
}

// spec: task-close/open-task-lock/end-unlocks-and-removes [unit]
#[tokio::test]
async fn alondra_removes_a_locked_worktree_it_found_through_the_lock() {
    let (_root, worktree) = locked_task_worktree("t-a").await;
    let repository = repository_of(&worktree);
    assert!(shows_lock(&repository, "t-a"));
    assert!(worktree::remove_linked(&worktree).await.is_ok());
    gone_for_good(&repository, &worktree);
}

// spec: task-close/open-task-lock/end-unlocks-and-removes [unit]
#[tokio::test]
async fn cancelling_a_task_removes_its_locked_worktree_and_git_forgets_it() {
    let (_root, worktree) = locked_task_worktree("t-a").await;
    let repository = repository_of(&worktree);
    assert!(shows_lock(&repository, "t-a"));
    let discarded = worktree::discard_worktree(&worktree, false).await.expect("the worktree is discarded");
    assert!(matches!(discarded, alondra_engine_ports::worktrees::TaskWorktree::Removed { .. }), "{discarded:?}");
    gone_for_good(&repository, &worktree);
}

// spec: task-close/open-task-lock/end-unlocks-and-removes [unit]
#[tokio::test]
async fn accepting_a_merged_delivery_removes_the_locked_worktree_the_task_made() {
    let (_root, worktree) = locked_task_worktree("t-a").await;
    let repository = repository_of(&worktree);
    assert!(shows_lock(&repository, "t-a"));
    let released = worktree::release_finished_worktree(&worktree, Some("t-a"), true, true).await.expect("the worktree is released");
    assert!(matches!(released, alondra_engine_ports::worktrees::TaskWorktree::Removed { .. }), "{released:?}");
    gone_for_good(&repository, &worktree);
}

// spec: task-close/open-task-lock/end-unlocks-and-removes [unit]
#[tokio::test]
async fn a_task_that_ends_because_its_work_is_merged_removes_the_locked_worktree_it_recorded() {
    let (_root, worktree) = locked_task_worktree("t-a").await;
    let repository = repository_of(&worktree);
    assert!(shows_lock(&repository, "t-a"));
    let released = worktree::release_finished_worktree(&worktree, None, false, true).await.expect("the worktree is released");
    assert!(matches!(released, alondra_engine_ports::worktrees::TaskWorktree::Removed { .. }), "{released:?}");
    gone_for_good(&repository, &worktree);
}

// spec: task-close/open-task-lock/kept-worktree-unlocked [unit]
#[tokio::test]
async fn unlocking_a_worktree_the_user_keeps_leaves_it_on_disk_without_a_lock() {
    let (_root, worktree) = locked_task_worktree("t-a").await;
    let repository = repository_of(&worktree);
    std::fs::write(worktree.join("unsaved.txt"), "work\n").unwrap();
    worktree::unlock(&worktree).await;
    assert!(worktree.join("unsaved.txt").is_file());
    assert!(!listing(&repository).contains("locked"), "{}", listing(&repository));
}
