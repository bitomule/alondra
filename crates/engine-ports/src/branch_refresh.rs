//! Bringing a task's branch up to date with its base when every file in conflict is derived: a
//! record such as the spec ledger, which takes the base's version and is validated again where it
//! no longer holds. Building the update changes no reference; publishing pushes it with a lease on
//! the head that was read and then moves the task's clean worktree to it.
use alondra_domain_model::BranchUpdate;
use std::path::PathBuf;

/// The attribute a repository's `.gitattributes` on its base sets on a path that is derived.
pub const DERIVED_ATTRIBUTE: &str = "alondra-derived";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RefreshRequest {
    /// The task's own worktree, checked out at `head`.
    pub worktree: PathBuf,
    /// The branch the pull request merges into, as named on the remote.
    pub base: String,
    /// The pull request's branch on the remote.
    pub head_ref: String,
    /// The full sha the pull request's branch is at.
    pub head: String,
    pub method: BranchUpdate,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refresh {
    /// The full sha of the updated branch, written to git's objects but not to any reference yet.
    pub new_head: String,
    /// The full sha of the base the update brought in.
    pub base_tip: String,
    /// The derived files that conflicted and now hold the base's version, or are gone with it.
    pub taken: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Planned {
    Ready(Refresh),
    /// Files in conflict that are not derived; nothing was changed.
    NotDerived { conflicted: Vec<String> },
    /// Why nothing could be built; nothing was changed.
    Unavailable(String),
}

pub const DIRTY_WORKTREE: &str = "the worktree has uncommitted changes";
pub const WORKTREE_ELSEWHERE: &str = "the worktree is not at the pull request's head";
pub const BRANCH_MOVED: &str = "the branch moved on the remote";

pub trait BranchRefresher: Send + Sync {
    /// Builds the update of `request.head_ref` with `request.base` from the remote, without moving
    /// any reference or touching the worktree's files.
    fn plan(&self, request: &RefreshRequest) -> Planned;
    /// Pushes `refresh` to the remote branch only while it is still at `request.head`, then moves
    /// the worktree to it. On an error the remote and the worktree are as they were.
    fn publish(&self, request: &RefreshRequest, refresh: &Refresh) -> Result<(), String>;
}
