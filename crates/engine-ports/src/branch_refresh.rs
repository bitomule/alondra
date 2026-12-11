//! Bringing a task's branch up to date with its base when every file in conflict is derived: a
//! record such as the spec ledger, which takes the base's version and is validated again where it
//! no longer holds. Building the update changes no reference; publishing pushes it with a lease on
//! the head that was read and then moves the task's clean worktree to it.
use alondra_domain_model::BranchUpdate;
use std::path::{Path, PathBuf};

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
    /// A git command or the fetch of the base failed, which may work at the next attempt; nothing
    /// was changed.
    Failed(String),
}

/// What the spec engine reads at a commit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Listing {
    /// The project uses no specs there.
    Off,
    /// What it lists as not validated there.
    Owed(Vec<String>),
    /// The specs do not load there: each problem, located.
    Unloadable(Vec<String>),
}

/// A pull request's head combined with the tip of its base, as git would merge them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Combination {
    /// The project uses no specs at the head: nothing was combined.
    Off,
    /// Git cannot combine them without a conflict.
    Conflicted,
    /// What the spec engine reads on the combination, and on the tip alone.
    Read { combined: Listing, tip: Listing },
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
    /// What the spec engine lists as not validated at `commit`, read in `worktree`: for a branch that
    /// was delivered with nothing owed, the entries the base's derived files made expire.
    fn expired(&self, worktree: &Path, commit: &str) -> Result<Vec<String>, String>;
    /// Fetches `base` from the remote into `worktree`, moving only its remote-tracking reference,
    /// and answers the full sha of its tip.
    fn fetch_base(&self, worktree: &Path, base: &str) -> Result<String, String>;
    /// Whether `head` already holds `tip`.
    fn holds(&self, worktree: &Path, head: &str, tip: &str) -> Result<bool, String>;
    /// Combines `head` with `tip` in git's objects alone, moving no reference and no file, and
    /// reads the combination and the tip with the spec engine.
    fn combine(&self, worktree: &Path, head: &str, tip: &str) -> Result<Combination, String>;
    /// The full sha the remote's `branch` is at, read from `worktree`; `None` when it has no such branch.
    fn branch_head(&self, worktree: &Path, branch: &str) -> Result<Option<String>, String>;
}

/// What bringing a pull request that is already delivered up to date came to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Nothing was changed: the conflict, if there is one, goes back as it always did.
    Declined(String),
    /// A step that may work at the next look failed (planning, fetching or pushing), and nothing
    /// is left to settle: the pull request waits, and its conflict, if there is one, goes back as
    /// it always did.
    Failed(String),
    /// Nothing is settled yet: the update may be pushed and GitHub does not report its head yet,
    /// another update of the same pull request is being made, the delivery changed while it was
    /// planned, or GitHub's spent API limit kept it from starting. The pull request waits for the
    /// next look.
    Pending,
    /// The branch is at `head` and nothing expired there.
    Current { head: String },
    /// The branch is at `head`, `what` no longer holds there, and the delivery went back to its
    /// node with it in the same step that settled the update.
    Expired { head: String, what: String },
}

pub type Updating<'a> = std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<Outcome>> + Send + 'a>>;

/// Bringing a pull request already in the user's hands up to date with its base when only derived
/// files conflict, and finishing an update Alondra already made (machine M-GH-14).
pub trait DeliveredUpdates: Send + Sync {
    /// Brings `pr` up to date, or finishes the update it already has, as GitHub reports it in
    /// `status` in this same round.
    fn bring_up_to_date<'a>(&'a self, domain: &'a dyn crate::Runtime, pr: &'a alondra_domain_model::PullRequest, status: &'a crate::github::Status) -> Updating<'a>;
}
