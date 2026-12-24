// implements: worktree-volume
//! What the owners of the SDK hosts and the launching of tasks ask of the rest of the engine,
//! through the ports the daemon wires, each bound to the runtime they run in: `SdkEngine`, and what
//! they share with the gate (`AdmissionEngine`), the orchestrator (`OrchestratorEngine`) and the task
//! worktrees (`TaskWorktrees`).
use alondra_core::accounts::{AccountId, AccountKey, Provider};
use alondra_core::model_selection::{SelectionDecision, TaskSelection};
use alondra_core::{Millis, Node};
use alondra_domain_model::{AgentId, DomainError, DomainState, NodeEvent, StartFacts, Task, TaskId};
use alondra_engine_ports::Runtime;
use alondra_engine_ports::admission::AdmissionEngine;
use alondra_engine_ports::node_close::{CloseOutcome, Sessions};
use alondra_engine_ports::orchestrator::{Exhausted, OrchestratorEngine};
use alondra_engine_ports::sdk::{LastRequest, SdkEngine, SessionStart, StartKind};
use alondra_engine_ports::task_worktrees::TaskWorktrees;
use alondra_provider_contract::OrderedObservation;
use alondra_domain::ActivityView;
use std::collections::{BTreeMap, HashSet};
use std::path::Path;
use std::sync::Arc;
use tokio::sync::watch;

pub trait EngineOf {
    fn engine(&self) -> Engine<'_>;
}

impl<R: Runtime + ?Sized> EngineOf for R {
    fn engine(&self) -> Engine<'_> {
        Engine { runtime: self.as_runtime(), port: self.ports().port::<dyn SdkEngine>().expect("the daemon gives the runtime what the SDK hosts ask of the engine") }
    }
}

/// The engine as one runtime's SDK hosts see it.
pub struct Engine<'a> {
    runtime: &'a dyn Runtime,
    port: Arc<dyn SdkEngine>,
}

/// A launch of a task under way: no other launch of it starts until it is dropped.
pub struct Launching<'a> {
    engine: Engine<'a>,
    task: TaskId,
}

impl Drop for Launching<'_> {
    fn drop(&mut self) {
        self.engine.port.end_launch(self.engine.runtime, &self.task);
    }
}

impl<'a> Engine<'a> {
    fn admission(&self) -> Arc<dyn AdmissionEngine> {
        self.runtime.ports().port::<dyn AdmissionEngine>().expect("the daemon gives the runtime what the admission gate asks of the engine")
    }

    fn worktrees(&self) -> Arc<dyn TaskWorktrees> {
        alondra_engine_ports::task_worktrees::of(self.runtime.ports())
    }

    fn orchestrator(&self) -> Arc<dyn OrchestratorEngine> {
        self.runtime.ports().port::<dyn OrchestratorEngine>().expect("the engine gives the runtime what the orchestrator asks of it")
    }

    pub fn select_account(&self, home: &Path, intent: &TaskSelection, denied_tools: &[String], now: Millis) -> Result<SelectionDecision, DomainError> {
        self.port.select_account(self.runtime, home, intent, denied_tools, now)
    }

    pub fn choose_account(&self, home: &Path, now: Millis) -> Option<AccountId> {
        self.port.choose_account(self.runtime, home, now)
    }

    pub fn require_initial_check(&self) -> Result<(), DomainError> {
        self.port.require_initial_check(self.runtime)
    }

    pub fn waits_for_session(&self) -> bool {
        self.port.waits_for_session(self.runtime)
    }

    pub fn log_account_choice(&self, what: &str, account: &AccountKey, now: Millis) {
        self.orchestrator().log_account_choice(self.runtime, what, account, now);
    }

    pub fn usage_pause(&self) -> Option<Exhausted> {
        self.orchestrator().usage_pause(self.runtime)
    }

    pub fn usage_changes(&self) -> watch::Receiver<Option<Exhausted>> {
        self.orchestrator().usage_changes(self.runtime)
    }

    pub fn usage_paused(&self) -> bool {
        self.admission().usage_paused(self.runtime)
    }

    pub fn api_down(&self, now: Millis) -> bool {
        self.admission().api_watch(self.runtime).down(now)
    }

    /// None when `task` is being launched already.
    pub fn begin_launch(self, task: &TaskId) -> Option<Launching<'a>> {
        self.port.begin_launch(self.runtime, task).then(|| Launching { engine: self, task: task.clone() })
    }

    pub async fn launch_planned(&self, home: &Path, body: serde_json::Value) -> Result<serde_json::Value, DomainError> {
        self.port.launch_planned(self.runtime, home, body).await
    }

    pub async fn relaunch(&self, home: &Path, task: &TaskId, by_itself: bool) -> Result<serde_json::Value, DomainError> {
        self.port.relaunch(self.runtime, home, task, by_itself).await
    }

    pub fn start_facts(&self, state: &DomainState) -> anyhow::Result<BTreeMap<TaskId, StartFacts>> {
        self.port.start_facts(self.runtime, state)
    }

    pub fn node(&self, session: &str) -> Option<Node> {
        self.port.node(self.runtime, session)
    }

    pub fn node_removed(&self, session: &str) {
        self.port.node_removed(self.runtime, session);
    }

    pub fn close_interrupted_at(&self, session: &str) -> Option<Millis> {
        self.port.close_interrupted_at(self.runtime, session)
    }

    pub fn set_close_interrupted(&self, session: &str, at: Option<Millis>) {
        self.port.set_close_interrupted(self.runtime, session, at);
    }

    pub fn begin_watch(&self, session: &str) -> bool {
        self.port.begin_watch(self.runtime, session)
    }

    pub fn end_watch(&self, session: &str) {
        self.port.end_watch(self.runtime, session);
    }

    pub fn interrupt(&self, session: &str) -> bool {
        self.admission().interrupt(self.runtime, session)
    }

    pub async fn close_node(&self, sessions: &dyn Sessions, agent: &AgentId, leave_if_not_listed: bool) -> anyhow::Result<CloseOutcome> {
        self.port.close_node(self.runtime, sessions, agent, leave_if_not_listed).await
    }

    pub fn launched_by_alondra(&self, agent: &AgentId) -> anyhow::Result<bool> {
        self.port.launched_by_alondra(self.runtime, agent)
    }

    pub fn forget_ended_session(&self, session: &str) -> anyhow::Result<()> {
        self.port.forget_ended_session(self.runtime, session)
    }

    pub fn user_closed(&self, session: &str) -> anyhow::Result<()> {
        self.port.user_closed(self.runtime, session)
    }

    pub fn session_ended(&self, agent: &AgentId) -> anyhow::Result<()> {
        self.port.session_ended(self.runtime, agent)
    }

    pub fn node_event(&self, agent: &AgentId, event: NodeEvent) -> Result<bool, String> {
        self.admission().node_event(self.runtime, agent, event)
    }

    pub fn tell_node(&self, task: &TaskId, text: &str, command: &str) -> Result<(), String> {
        self.admission().tell_node(self.runtime, task, text, command)
    }

    pub fn tell_session(&self, session: &str, text: &str, as_user: bool) -> bool {
        self.admission().tell_session(self.runtime, session, text, as_user)
    }

    pub fn feed(&self, provider: Provider, agent: &AgentId, observation: &OrderedObservation) {
        self.port.feed(self.runtime, provider, agent, observation);
    }

    pub fn host_ended(&self, agent: &AgentId) {
        self.port.host_ended(self.runtime, agent);
    }

    pub fn restore_live_scope(&self, provider: Provider, task: &TaskId, agent: &AgentId, checkpoint: &[u8]) {
        self.port.restore_live_scope(self.runtime, provider, task, agent, checkpoint);
    }

    pub fn note_output(&self, task: &TaskId) {
        self.port.note_output(self.runtime, task);
    }

    pub fn context_launched(&self, task: &TaskId, kind: StartKind) {
        self.port.context_launched(self.runtime, task, kind);
    }

    pub fn context_handed(&self, task: &TaskId, at: Millis) {
        self.port.context_handed(self.runtime, task, at);
    }

    pub fn context_observed(&self, task: &TaskId, provider: Provider, observation: &OrderedObservation, at: Millis) -> Option<SessionStart> {
        self.port.context_observed(self.runtime, task, provider, observation, at)
    }

    pub fn forget_context(&self, task: &TaskId) {
        self.port.forget_context(self.runtime, task);
    }

    pub fn last_request(&self, task: &TaskId) -> Option<LastRequest> {
        self.port.last_request(self.runtime, task)
    }

    pub async fn worktree_ready(&self, path: &str) -> anyhow::Result<()> {
        self.worktrees().ready(self.runtime, path).await
    }

    pub fn worktree_heir(&self, task: &Task, path: &str) -> anyhow::Result<Option<TaskId>> {
        self.worktrees().heir(self.runtime, task, path)
    }

    pub fn may_handle_worktree(&self, path: &str) -> Result<(), String> {
        self.worktrees().may_handle(self.runtime, path)
    }

    pub async fn worktree_leftovers(&self, task: &Task) -> Vec<(String, String)> {
        self.worktrees().leftovers(self.runtime, task).await
    }

    pub async fn release_worktrees(&self, task: &Task) -> anyhow::Result<()> {
        self.worktrees().release_all(self.runtime, task).await
    }

    pub async fn release_idle_worktrees(&self, task: &TaskId) -> anyhow::Result<(usize, u64)> {
        self.worktrees().release_idle(self.runtime, task).await
    }

    pub async fn relocate_worktrees(&self, task: &TaskId, root: &alondra_core::options::WorktreesRoot) -> anyhow::Result<usize> {
        self.worktrees().relocate(self.runtime, task, root).await
    }

    pub async fn finish_worktree_relocations(&self) -> anyhow::Result<()> {
        self.worktrees().finish_relocations(self.runtime).await
    }

    pub async fn restore_idle_worktrees(&self, task: &TaskId) -> anyhow::Result<Option<String>> {
        self.worktrees().restore_idle(self.runtime, task).await
    }

    /// Releases the worktrees without work of their own of the open tasks that came to wait with no
    /// agent process: those not in `seen`, which holds the ones already looked at while they wait.
    /// At the daemon's start a paused node counts too, since its pause stopped its Claude. How many
    /// tasks gave one up, and the bytes freed.
    pub async fn release_waiting_worktrees(&self, seen: &mut HashSet<TaskId>, at_start: bool) -> (usize, u64) {
        let state = self.runtime.state();
        let waiting: HashSet<TaskId> = state.tasks.values()
            .filter(|task| !task.over() && !state.in_cleanup(task) && !state.node_closing(task)
                && task.open_worktrees().next().is_some() && waits_without_agent(&state, task, at_start))
            .map(|task| task.id.clone()).collect();
        drop(state);
        seen.retain(|task| waiting.contains(task));
        let (mut tasks, mut bytes) = (0, 0);
        for task in waiting {
            if seen.contains(&task) {
                continue;
            }
            let Some(_launching) = self.runtime.engine().begin_launch(&task) else {
                continue;
            };
            seen.insert(task.clone());
            match self.worktrees().release_idle(self.runtime, &task).await {
                Ok((0, _)) => {}
                Ok((_, freed)) => {
                    tasks += 1;
                    bytes += freed;
                }
                Err(error) => log!("could not release the worktree of {task}, which waits: {error:#}"),
            }
        }
        (tasks, bytes)
    }

    pub async fn lock_open_worktrees(&self) {
        self.worktrees().lock_open(self.runtime).await
    }

    pub async fn sweep_ended_worktrees(&self) -> anyhow::Result<()> {
        self.worktrees().sweep_ended(self.runtime).await
    }

    pub async fn sweep_orphan_worktrees(&self) -> anyhow::Result<()> {
        self.worktrees().sweep_orphans(self.runtime).await
    }

    pub async fn sweep_orphan_worktrees_after_turn(&self) -> anyhow::Result<()> {
        self.worktrees().sweep_orphans_after_turn(self.runtime).await
    }

    pub async fn sweep_worktree_shells(&self) -> anyhow::Result<usize> {
        self.worktrees().sweep_shells(self.runtime).await
    }

    pub async fn settle_worktrees(&self) -> anyhow::Result<()> {
        self.worktrees().settle(self.runtime).await
    }
}

/// Whether no Claude process of `task`, nor a command of its node, can be using its worktree until
/// something wakes it.
fn waits_without_agent(state: &DomainState, task: &Task, at_start: bool) -> bool {
    if state.commands_use_worktree(&task.id) {
        return false;
    }
    let Some(agent) = &task.agent_id else { return at_start || task.started };
    if at_start && state.paused_nodes().contains_key(agent) {
        return true;
    }
    state.lifecycle_of(&task.id).is_ok_and(|lifecycle| lifecycle.host_released() && lifecycle.pending_inputs().is_empty()
        && lifecycle.takeover() == alondra_domain::Takeover::None
        && matches!(lifecycle.activity(), ActivityView::None | ActivityView::Resting))
}
