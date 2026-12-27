// implements: branch-update
//! Bringing a branch up to date in a test: each plan answers the next scripted outcome, and every
//! request and publication is kept for the test to read. No git runs.
use alondra_engine_ports::branch_refresh::{BranchRefresher, Owed, Planned, Refresh, RefreshRequest};
use std::collections::VecDeque;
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
    remote_silent: bool,
    expired: Option<Result<Owed, String>>,
    after_publish: Option<std::sync::Arc<dyn Fn(&Refresh) + Send + Sync>>,
    plans: Vec<RefreshRequest>,
    publications: Vec<(RefreshRequest, Refresh)>,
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

    /// The remote answers no question about where a branch is.
    pub fn silences_the_remote(&self) {
        self.state().remote_silent = true;
    }

    pub fn planned_requests(&self) -> Vec<RefreshRequest> {
        self.state().plans.clone()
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

    /// Where the last publication that succeeded left the branch.
    fn remote_head(&self, _: &std::path::Path, _: &str) -> Result<Option<String>, String> {
        let state = self.state();
        if state.remote_silent { Err("the remote does not answer".into()) } else { Ok(state.pushed.clone()) }
    }

    fn expired(&self, _: &std::path::Path, _: &str) -> Result<Owed, String> {
        self.state().expired.clone().unwrap_or(Ok(Owed::default()))
    }
}
