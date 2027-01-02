// implements: branch-update
//! Bringing a task's branch up to date with its base when every file in conflict is derived: a
//! record such as the spec ledger, which takes the base's version and is validated again where it
//! no longer holds. Building the update changes no reference; publishing pushes it with a lease on
//! the head that was read, and the task's clean worktree moves to it.
use crate::node_reports::LiveChanges;
use crate::probata_reading::ProbataUnread;
use alondra_domain_model::{BranchUpdate, Compared, DomainState, PrId, TaskId, UpdateObstacle};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The attribute a repository's `.gitattributes` on its base sets on a path that is derived.
pub const DERIVED_ATTRIBUTE: &str = "alondra-derived";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RefreshRequest {
    /// The task's own worktree. Unless the branch is restacked it is checked out at `head`.
    pub worktree: PathBuf,
    /// `worktree` is the project's repository instead, because the task's folder is released: an
    /// update can be planned from it, to tell what it would bring, and never published.
    pub released: bool,
    /// The branch the pull request merges into, as named on the remote.
    pub base: String,
    /// The pull request's branch on the remote.
    pub head_ref: String,
    /// The full sha the pull request's branch is at.
    pub head: String,
    pub method: BranchUpdate,
    /// The heads of the merged pull requests below this one. With any, only the commits they do not
    /// hold are replayed onto `base`, and planning and publishing neither read nor move the worktree:
    /// it follows with [`BranchRefresher::follow`].
    pub merged_below: Vec<String>,
    /// The worktree is on the branch of the pull request, so one that is clean at a commit `head`
    /// holds, or at `replaced`, has nothing of its own and is moved to the update.
    pub catches_up: bool,
    /// The commit Alondra replaced with `head`, when it did.
    pub replaced: Option<String>,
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
    /// The branch already holds the base: there is nothing to bring in.
    UpToDate,
    /// Files in conflict that are not derived; nothing was changed.
    NotDerived { conflicted: Vec<String> },
    /// The branch carries nothing of the merged pull requests below it.
    NotStacked,
    /// The worktree holds work the pull request does not have, as this says; nothing was changed.
    OwnWork(String),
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
    /// The commit `head_ref` is at on the remote of `worktree`, as git says, or `None` without it.
    fn remote_head(&self, worktree: &Path, head_ref: &str) -> Result<Option<String>, String>;
    /// Whether `head` holds the files git gives by merging `accepted` with the commit of `base` that
    /// `head` holds, leaving derived files out. It changes no worktree.
    fn since_accepted(&self, _worktree: &Path, _base: &str, _accepted: &str, _head: &str) -> Compared {
        Compared::Unreadable
    }
    /// The main checkout on this Mac of `repository` (`owner/repo`): of a worktree `task` has or had,
    /// or else of one of any other task.
    fn main_checkout_of(&self, _state: &DomainState, _task: &TaskId, _repository: &str) -> Option<PathBuf> {
        None
    }
    /// Moves the worktree, and the branch checked out there, to `to`, the head an update left the
    /// pull request at, when it is clean at `from`, the head the update replaced. It succeeds when it
    /// is at `to` already; otherwise nothing moves, and what is returned says which
    /// files are in no commit or where the worktree is.
    fn follow(&self, worktree: &Path, from: &str, to: &str) -> Result<(), ProbataUnread>;
    /// What the spec engine lists as not validated at `commit`, read in `worktree`: for a branch that
    /// was delivered with nothing owed, the entries the base's derived files made expire.
    fn expired(&self, worktree: &Path, commit: &str) -> Result<Owed, String>;
}

/// What bringing an accepted pull request up to date with its base came to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Alondra does not bring this pull request up to date, and this is why: it stays at the head the
    /// node pushed.
    AsPushed(String),
    /// It could not be brought up to date this time; trying again may work.
    Unavailable(UpdateObstacle),
    /// The task's worktree holds work the pull request does not have, which only the node can settle.
    OwnWork(String),
    /// These files conflict and are not derived: nothing was changed.
    Conflicts(Vec<String>),
    /// The update may be pushed, and GitHub does not report its head yet.
    Pending,
    /// The branch holds the base at `head`, which is the head the node pushed or the one Alondra's
    /// update made, and `owed` is what the ledger lacks there.
    Settled { head: String, updated: bool, owed: Owed },
    /// Alondra updated the branch to `head` and could not read its ledger there: `what` says so.
    Unreadable { head: String, what: String },
}

/// The last try to bring an accepted pull request up to date with `base`, which failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FailedUpdate {
    pub base: String,
    /// How many tries failed in a row, of the `of` there are before it goes back to its node.
    pub tries: u32,
    pub of: u32,
    pub why: UpdateObstacle,
}

/// The accepted pull requests whose last try to be brought up to date failed, for the screens. The
/// daemon tries again when it starts, so nothing of this outlives it.
#[derive(Default)]
pub struct FailedUpdates {
    failed: std::sync::Mutex<BTreeMap<PrId, FailedUpdate>>,
    changed: LiveChanges,
}

impl FailedUpdates {
    pub fn record(&self, pr: &PrId, failed: FailedUpdate) {
        self.failed.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(pr.clone(), failed);
        self.changed.publish();
    }

    pub fn clear(&self, pr: &PrId) {
        if self.failed.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(pr).is_some() {
            self.changed.publish();
        }
    }

    pub fn all(&self) -> BTreeMap<PrId, FailedUpdate> {
        self.failed.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }

    pub fn subscribe(&self) -> tokio::sync::watch::Receiver<()> {
        self.changed.subscribe()
    }
}

/// What the spec engine lists as not validated at a commit, split by what Alondra can do about it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Owed {
    /// Tests of a Probata project, which Alondra runs itself.
    pub tests: Vec<String>,
    /// What only the node can settle, as the engine names it.
    pub judgments: Vec<String>,
    /// Checks with a result here that the remote's ledger does not hold.
    pub unshared: Vec<String>,
}

impl Owed {
    pub fn is_empty(&self) -> bool {
        self.tests.is_empty() && self.judgments.is_empty() && self.unshared.is_empty()
    }
}

/// A record of an update that one caller planned is another's to drop while it is being pushed,
/// so each pull request is updated by whoever claimed it. The jobs of the merge queue that run in the
/// task's worktree are counted here too, as the worktree stays for both.
#[derive(Default)]
pub struct Claims {
    told: std::sync::Mutex<std::collections::BTreeMap<alondra_domain_model::PrId, (Analyzed, bool)>>,
    updating: std::sync::Mutex<std::collections::BTreeSet<alondra_domain_model::PrId>>,
    jobs: std::sync::Arc<Jobs>,
}

/// The commits and the method a reading of the conflicts of a pull request was made from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Analyzed {
    pub head: String,
    pub base_tip: String,
    pub method: BranchUpdate,
    pub merged_below: Vec<String>,
}

type Jobs = std::sync::Mutex<std::collections::BTreeMap<alondra_domain_model::PrId, usize>>;

impl Claims {
    pub fn claim(&self, pr: &alondra_domain_model::PrId) -> Option<Claim<'_>> {
        let free = self.updating.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(pr.clone());
        free.then(|| Claim { claims: self, pr: pr.clone() })
    }

    /// Whether the conflicts of `pr` are only in derived files, as last told from these commits.
    pub fn told(&self, pr: &alondra_domain_model::PrId, of: &Analyzed) -> Option<bool> {
        let told = self.told.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        told.get(pr).filter(|(known, _)| known == of).map(|(_, derived)| *derived)
    }

    pub fn remember(&self, pr: &alondra_domain_model::PrId, of: Analyzed, derived: bool) {
        self.told.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(pr.clone(), (of, derived));
    }

    /// Counts a job that runs for `pr` in its task's worktree until what it returns is dropped.
    pub fn job(&self, pr: &alondra_domain_model::PrId) -> Job {
        *self.jobs.lock().unwrap_or_else(std::sync::PoisonError::into_inner).entry(pr.clone()).or_default() += 1;
        Job { jobs: self.jobs.clone(), pr: pr.clone() }
    }

    /// Whether Alondra works on a pull request of `task` in its worktree: it is building or pushing an
    /// update, one is recorded that has not ended, also after a restart, or a job runs there.
    pub fn use_worktree(&self, state: &alondra_domain_model::DomainState, task: &alondra_domain_model::TaskId) -> bool {
        state.pull_requests.values().filter(|pr| pr.task_id == *task).any(|pr| {
            state.live_refresh(&pr.id).is_some()
                || self.updating.lock().unwrap_or_else(std::sync::PoisonError::into_inner).contains(&pr.id)
                || self.jobs.lock().unwrap_or_else(std::sync::PoisonError::into_inner).contains_key(&pr.id)
        })
    }
}

pub struct Job {
    jobs: std::sync::Arc<Jobs>,
    pr: alondra_domain_model::PrId,
}

impl Drop for Job {
    fn drop(&mut self) {
        let mut jobs = self.jobs.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(count) = jobs.get_mut(&self.pr) {
            *count -= 1;
            if *count == 0 {
                jobs.remove(&self.pr);
            }
        }
    }
}

pub struct Claim<'a> {
    claims: &'a Claims,
    pr: alondra_domain_model::PrId,
}

impl Drop for Claim<'_> {
    fn drop(&mut self) {
        self.claims.updating.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(&self.pr);
    }
}
