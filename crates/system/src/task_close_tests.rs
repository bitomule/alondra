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
