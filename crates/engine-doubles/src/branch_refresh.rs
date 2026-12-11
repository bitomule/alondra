//! Bringing a branch up to date in a test: each plan answers the next scripted outcome, and every
//! request and publication is kept for the test to read. No git runs.
use alondra_engine_ports::branch_refresh::{BranchRefresher, Combination, Listing, Planned, Refresh, RefreshRequest};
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
    expired: Option<Result<Vec<String>, String>>,
    after_publish: Option<std::sync::Arc<dyn Fn(&Refresh) + Send + Sync>>,
    plans: Vec<RefreshRequest>,
    publications: Vec<(RefreshRequest, Refresh)>,
    /// The tip each fetch of a base answers, or why it failed; none scripted holds every head.
    tips: VecDeque<Result<String, String>>,
    tip: Option<Result<String, String>>,
    combination: Option<Combination>,
    held_tips: Vec<String>,
    fetches: usize,
    combined: Vec<(String, String)>,
    /// Where the remote branch is, when a test says; otherwise at the last head published.
    branch: Option<Result<Option<String>, String>>,
    published_head: Option<String>,
    hold: Option<(std::sync::Arc<Hold>, std::sync::mpsc::Sender<()>)>,
    released: Option<std::sync::Arc<Hold>>,
}

/// Plans wait while `held`.
#[derive(Default)]
struct Hold {
    held: Mutex<bool>,
    released: std::sync::Condvar,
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
    pub fn expires(&self, expired: Result<Vec<String>, String>) {
        self.state().expired = Some(expired);
    }

    /// What every fetch of a base answers from now on: the tip it moved to, or why it failed.
    pub fn base_at(&self, tip: Result<String, String>) {
        self.state().tip = Some(tip);
    }

    /// What the next fetch alone answers, before what `base_at` set.
    pub fn next_fetch(&self, tip: Result<String, String>) {
        self.state().tips.push_back(tip);
    }

    /// What every combination reads as; with nothing scripted, nothing is listed on either side.
    pub fn combines(&self, combination: Combination) {
        self.state().combination = Some(combination);
    }

    /// Every head holds `tip` from now on, as a head that merged it does.
    pub fn head_holds(&self, tip: &str) {
        self.state().held_tips.push(tip.to_owned());
    }

    /// Where every reading of the remote branch finds it from now on, or why it fails.
    pub fn branch_at(&self, branch: Result<Option<String>, String>) {
        self.state().branch = Some(branch);
    }

    /// The next plan waits, once asked for, until `release_plans`: the receiver gets a message as
    /// it starts waiting. The plans after it do not wait.
    pub fn hold_plans(&self) -> std::sync::mpsc::Receiver<()> {
        let (waiting, planning) = std::sync::mpsc::channel();
        let hold = std::sync::Arc::new(Hold { held: Mutex::new(true), released: std::sync::Condvar::new() });
        let mut state = self.state();
        state.released = Some(hold.clone());
        state.hold = Some((hold, waiting));
        planning
    }

    /// The plan that waits goes on.
    pub fn release_plans(&self) {
        let hold = self.state().released.clone();
        if let Some(hold) = hold {
            *hold.held.lock().unwrap_or_else(PoisonError::into_inner) = false;
            hold.released.notify_all();
        }
    }

    pub fn fetches(&self) -> usize {
        self.state().fetches
    }

    /// Every head and tip combined, in order.
    pub fn combinations(&self) -> Vec<(String, String)> {
        self.state().combined.clone()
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
        let hold = {
            let mut state = self.state();
            state.plans.push(request.clone());
            state.hold.take()
        };
        if let Some((hold, waiting)) = hold {
            let _ = waiting.send(());
            let mut held = hold.held.lock().unwrap_or_else(PoisonError::into_inner);
            while *held {
                held = hold.released.wait(held).unwrap_or_else(PoisonError::into_inner);
            }
        }
        self.state().planned.pop_front().unwrap_or_else(|| Planned::Unavailable("no outcome was scripted".into()))
    }

    fn publish(&self, request: &RefreshRequest, refresh: &Refresh) -> Result<(), String> {
        let mut state = self.state();
        state.publications.push((request.clone(), refresh.clone()));
        let published = state.published.pop_front().unwrap_or(Ok(()));
        if published.is_ok() {
            state.published_head = Some(refresh.new_head.clone());
        }
        if published.is_ok() && let Some(effect) = state.after_publish.clone() {
            drop(state);
            effect(refresh);
        }
        published
    }

    fn expired(&self, _: &std::path::Path, _: &str) -> Result<Vec<String>, String> {
        self.state().expired.clone().unwrap_or(Ok(vec![]))
    }

    fn fetch_base(&self, _: &std::path::Path, _: &str) -> Result<String, String> {
        let mut state = self.state();
        state.fetches += 1;
        match state.tips.pop_front() {
            Some(tip) => tip,
            None => state.tip.clone().unwrap_or_else(|| Ok(String::new())),
        }
    }

    /// A base whose tip was never scripted is held by every head.
    fn holds(&self, _: &std::path::Path, head: &str, tip: &str) -> Result<bool, String> {
        Ok(tip.is_empty() || head == tip || self.state().held_tips.iter().any(|held| held == tip))
    }

    fn branch_head(&self, _: &std::path::Path, _: &str) -> Result<Option<String>, String> {
        let state = self.state();
        state.branch.clone().unwrap_or_else(|| Ok(state.published_head.clone()))
    }

    fn combine(&self, _: &std::path::Path, head: &str, tip: &str) -> Result<Combination, String> {
        let mut state = self.state();
        state.combined.push((head.to_owned(), tip.to_owned()));
        Ok(state.combination.clone().unwrap_or(Combination::Read { combined: Listing::Owed(vec![]), tip: Listing::Owed(vec![]) }))
    }
}
