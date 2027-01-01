// implements: merge-queue
//! Running, in a task's own worktree, the tests that bringing its accepted pull request up to date
//! left without a result, as `alondra spec run` does: only what the ledger lacks at the commit, each
//! runner within the time limit `specs/probata.toml` gives it. The results are kept outside the
//! branches, so nothing is committed and no branch is pushed.
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunRequest {
    /// The task's own worktree, clean and checked out at `head`.
    pub worktree: PathBuf,
    /// The full sha of the commit whose pending tests are run.
    pub head: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ran {
    /// The pending tests ran; these did not pass. What passed is recorded and shared.
    Tested(Vec<FailedTest>),
    /// The results the clone kept were shared again; why they may still not be there.
    Shared(Option<String>),
    /// Why nothing could be run.
    Unavailable(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unmet {
    TimedOut,
    Failed,
    /// The runner ended without a result for its checks: it could not start, or was cut.
    NotRun,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FailedTest {
    /// `component/rule [method]`, or `method` or `method/task` when its runner ran no check.
    pub check: String,
    pub why: Unmet,
    /// What the runner said.
    pub detail: String,
}

/// Both calls block until they end, so the caller makes them away from its own thread.
pub trait SuiteRuns: Send + Sync {
    /// Runs what the ledger lacks at `request.head`.
    fn run(&self, request: &RunRequest) -> Ran;
    /// Shares with the remote the results the clone holds, running nothing.
    fn share(&self, request: &RunRequest) -> Ran;
}
