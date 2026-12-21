// implements: merge-queue
//! Running, in a task's own worktree, the suites that bringing its accepted pull request up to date
//! expired. The suites are the ones the spec engine lists as not passed at the commit; each distinct
//! command runs once, one after the other, with the time limit its suite declares. When every
//! command passes, the ledger entries of its suites are written into a commit of their own on top of
//! the commit that was read. Nothing is pushed here and no reference moves: the caller records the
//! update and publishes it with the branch refresher.
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunRequest {
    /// The task's own worktree, clean and checked out at `head`.
    pub worktree: PathBuf,
    /// The full sha of the commit whose expired suites are run.
    pub head: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ran {
    /// Every expired suite passed, each at the fingerprint its ledger entry holds; `new_head` holds
    /// only their ledger entries on top of `head`.
    Built { new_head: String, suites: Vec<alondra_domain_model::ValidationItem> },
    /// No suite expired at `head`.
    NothingToRun,
    /// The command of `suite` failed; `output` is the end of what it printed.
    Failed { suite: String, output: String },
    /// The command of `suite` was stopped after its time limit of `minutes`.
    TimedOut { suite: String, minutes: u32 },
    /// The program of the command of `suite` could not be started.
    NotStartable { suite: String, program: String },
    /// Why nothing could be run.
    Unavailable(String),
}

pub trait SuiteRuns: Send + Sync {
    /// Runs what expired at `request.head`. It blocks until the last command ends, so the caller runs
    /// it away from its own thread.
    fn run(&self, request: &RunRequest) -> Ran;
}
