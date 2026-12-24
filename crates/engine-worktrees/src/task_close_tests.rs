//! The worktrees suite of the component `task-close`: which of the worktrees git lists are a
//! task's.
use super::*;

fn listed(path: &str, branch: &str, main: bool) -> Listed {
    Listed { path: path.into(), branch: Some(branch.into()), main, locked: false }
}

fn names(folders: &[&str], branches: &[&str]) -> Names {
    Names { folders: folders.iter().map(|name| (*name).into()).collect(), branches: branches.iter().map(|name| (*name).into()).collect() }
}

// spec: task-close/unrecorded-worktrees/found-by-folder-name [unit]
#[test]
fn a_folder_named_exactly_after_the_task_is_its_own_wherever_it_is() {
    let listing = [listed("/other/.claude/worktrees/t-a", "anything", false), listed("/other/.claude/worktrees/t-a-2", "x", false)];
    assert_eq!(mine(&listing, &names(&["t-a"], &[]), &Names::default()), ["/other/.claude/worktrees/t-a"]);
}

// spec: task-close/unrecorded-worktrees/found-by-pull-request-branch [unit]
#[test]
fn a_worktree_on_the_branch_of_a_pull_request_of_the_task_is_its_own() {
    let listing = [listed("/other/scratch/fix", "fix/output-base", false)];
    assert_eq!(mine(&listing, &names(&["t-a"], &["fix/output-base"]), &Names::default()), ["/other/scratch/fix"]);
}

// spec: task-close/unrecorded-worktrees/never-another-tasks [unit]
#[test]
fn another_live_tasks_worktree_and_a_main_checkout_are_never_the_tasks() {
    let listing = [
        listed("/other/.claude/worktrees/t-ab", "worktree-t-ab", false),
        listed("/other/scratch/b", "feature-b", false),
        listed("/other", "fix/output-base", true),
    ];
    let own = names(&["t-a"], &["fix/output-base", "feature-b"]);
    assert!(mine(&listing, &own, &names(&["t-ab", "t-b"], &["feature-b"])).is_empty());
}
