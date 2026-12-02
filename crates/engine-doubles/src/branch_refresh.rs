//! Bringing a branch up to date in a test: each plan answers the next scripted outcome, and every
//! request and publication is kept for the test to read. No git runs.
use alondra_engine_ports::branch_refresh::{BranchRefresher, Planned, Refresh, RefreshRequest};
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
        state.published.pop_front().unwrap_or(Ok(()))
    }
}
