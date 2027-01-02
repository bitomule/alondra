// implements: branch-update
//! Bringing a branch up to date in a test: each plan answers the next scripted outcome, and every
//! request and publication is kept for the test to read. No git runs.
use alondra_domain_model::{Compared, DomainState, TaskId};
use alondra_engine_ports::branch_refresh::{BranchRefresher, Owed, Planned, Refresh, RefreshRequest};
use alondra_engine_ports::probata_reading::ProbataUnread;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

#[derive(Default)]
pub struct ScriptedRefresher {
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    planned: VecDeque<Planned>,
    published: VecDeque<Result<(), String>>,
    pushed: Option<String>,
    tips: std::collections::BTreeMap<String, String>,
    remote_silent: bool,
    expired: Option<Result<Owed, String>>,
    after_publish: Option<std::sync::Arc<dyn Fn(&Refresh) + Send + Sync>>,
    plans: Vec<RefreshRequest>,
    publications: Vec<(RefreshRequest, Refresh)>,
    visits: Vec<Visit>,
    stays: Option<ProbataUnread>,
    since_accepted: Option<Compared>,
}

/// What was done in a worktree once the branch was pushed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Visit {
    Followed { worktree: PathBuf, from: String, to: String },
    Read { worktree: PathBuf, commit: String },
}

impl ScriptedRefresher {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The outcome of the next plan; with none left a plan is unavailable.
    pub fn plans(&self, planned: Planned) {
        self.state().planned.push_back(planned);
    }

    /// The outcome of the next publication; with none left it succeeds.
    pub fn publishes(&self, published: Result<(), String>) {
        self.state().published.push_back(published);
    }

    /// What happens to the world once a publication succeeded: the remote branch moves.
    pub fn after_publishing(&self, effect: impl Fn(&Refresh) + Send + Sync + 'static) {
        self.state().after_publish = Some(std::sync::Arc::new(effect));
    }

    /// What every reading of a commit lists as expired; with nothing scripted, nothing expired.
    pub fn expires(&self, expired: Result<Owed, String>) {
        self.state().expired = Some(expired);
    }

    /// The commit the remote has `branch` at from now on.
    pub fn has_at(&self, branch: &str, commit: &str) {
        self.state().tips.insert(branch.into(), commit.into());
    }

    /// The remote answers no question about where a branch is.
    pub fn silences_the_remote(&self) {
        self.state().remote_silent = true;
    }

    /// What every comparison with an accepted head answers; with nothing scripted, it cannot be read.
    pub fn compares(&self, compared: Compared) {
        self.state().since_accepted = Some(compared);
    }

    pub fn planned_requests(&self) -> Vec<RefreshRequest> {
        self.state().plans.clone()
    }

    /// No worktree follows an update, for the reason given.
    pub fn stays(&self, why: ProbataUnread) {
        self.state().stays = Some(why);
    }

    /// Every worktree that followed an update or where a commit was read, in order.
    pub fn visits(&self) -> Vec<Visit> {
        self.state().visits.clone()
    }

    pub fn publications(&self) -> Vec<(RefreshRequest, Refresh)> {
        self.state().publications.clone()
    }
}

impl BranchRefresher for ScriptedRefresher {
    fn plan(&self, request: &RefreshRequest) -> Planned {
        let mut state = self.state();
        state.plans.push(request.clone());
        state.planned.pop_front().unwrap_or_else(|| Planned::Unavailable("no outcome was scripted".into()))
    }

    fn publish(&self, request: &RefreshRequest, refresh: &Refresh) -> Result<(), String> {
        let mut state = self.state();
        state.publications.push((request.clone(), refresh.clone()));
        let published = state.published.pop_front().unwrap_or(Ok(()));
        if published.is_ok() {
            state.pushed = Some(refresh.new_head.clone());
            let effect = state.after_publish.clone();
            drop(state);
            if let Some(effect) = effect { effect(refresh); }
        }
        published
    }

    /// Where a branch was said to be, or else where the last publication that succeeded left one.
    fn remote_head(&self, _: &Path, branch: &str) -> Result<Option<String>, String> {
        let state = self.state();
        if state.remote_silent { Err("the remote does not answer".into()) } else { Ok(state.tips.get(branch).or(state.pushed.as_ref()).cloned()) }
    }

    fn since_accepted(&self, _: &Path, _: &str, _: &str, _: &str) -> Compared {
        self.state().since_accepted.clone().unwrap_or(Compared::Unreadable)
    }

    fn main_checkout_of(&self, _: &DomainState, _: &TaskId, _: &str) -> Option<PathBuf> {
        self.state().since_accepted.is_some().then(|| "/scripted".into())
    }

    fn follow(&self, worktree: &Path, from: &str, to: &str) -> Result<(), ProbataUnread> {
        let mut state = self.state();
        state.visits.push(Visit::Followed { worktree: worktree.into(), from: from.into(), to: to.into() });
        state.stays.clone().map_or(Ok(()), Err)
    }

    fn expired(&self, worktree: &Path, commit: &str) -> Result<Owed, String> {
        self.state().visits.push(Visit::Read { worktree: worktree.into(), commit: commit.into() });
        self.state().expired.clone().unwrap_or(Ok(Owed::default()))
    }
}
