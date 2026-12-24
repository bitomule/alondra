// implements: task-flow
// implements: stage-handover/budget
//! What the engine gives the runtime it runs in: what the orchestrator, the gate and the SDK hosts
//! ask of it (`OrchestratorEngine`, `AdmissionEngine`, `SdkEngine`) and the subsystems of the engine
//! that hear of its commits. `alondrad` puts the whole engine together; the engine's own tests open
//! a runtime with only its part.
// implements: metrics-report
use crate::domain_runtime::CommitObserver;
#[cfg(test)]
use crate::domain_runtime::DomainRuntime;
use crate::domain_store::OutboxMessage;
use crate::live::LiveOf as _;
use crate::locks::Poisonable as _;
use alondra_engine_ports::admission::{AdmissionEngine, NodeReport};
use alondra_engine_ports::api::ApiWatch;
use alondra_engine_ports::hosts::Launched;
use alondra_engine_ports::orchestrator::{AccountWait, Exhausted, OrchestratorEngine};
use alondra_engine_ports::sdk::{LastRequest, SdkEngine, SessionStart, StartKind};
use alondra_engine_ports::node_close::{Answer, CloseOutcome, Sessions};
use alondra_engine_ports::{Registry, Runtime};
use alondra_core::Millis;
use alondra_core::accounts::{AccountId, AccountKey, Provider};
use alondra_domain_model::{AgentId, DomainError, DomainState, NodeEvent, StartFacts, TaskId};
use std::collections::BTreeMap;
use alondra_core::model_selection::{SelectionDecision, TaskSelection};
#[cfg(test)]
use alondra_engine_ports::journal::JournalFiles;
use anyhow::Result;
use std::path::Path;
use std::sync::Arc;
use tokio::sync::watch;

/// The engine as its own tests open it: as the test said on its thread with `open_with`, else the
/// engine alone with the doubles of the ports it does not own.
#[cfg(test)]
pub use crate::thread_opening::{Opener, open_with};

#[cfg(test)]
pub fn open(home: &Path) -> Result<DomainRuntime> {
    open_at(home, &crate::domain_store::active_path(home))
}

#[cfg(test)]
pub fn open_at(home: &Path, database: &Path) -> Result<DomainRuntime> {
    alondra_foundation::durability::relax();
    alondra_engine_kernel::TEST_JOURNAL.get_or_init(|| &alondra_store_sqlite::Sqlite(&alondra_domain_rules::Rules));
    open_on(home, database, alondra_engine_kernel::test_journal())
}

#[cfg(test)]
pub fn open_on(home: &Path, database: &Path, files: &dyn JournalFiles) -> Result<DomainRuntime> {
    crate::thread_opening::opener().unwrap_or(engine_alone)(home, database, files)
}

/// The engine alone, with its own observers and the ports it gives the orchestrator and the gate.
#[cfg(test)]
pub fn open_engine_at(home: &Path, database: &Path, files: &dyn JournalFiles) -> Result<DomainRuntime> {
    let runtime = DomainRuntime::open_observed(home, database, files, Some(held_cards()), vec![
        Box::new(crate::gate::PauseResume),
        Box::new(alondra_engine_live::sdk_live::EndedWaits),
        Box::new(crate::allow_always::ChosenAlways),
    ])?;
    wire(runtime.ports());
    alondra_engine_live::wire(runtime.ports());
    Ok(runtime)
}

#[cfg(test)]
fn engine_alone(home: &Path, database: &Path, files: &dyn JournalFiles) -> Result<DomainRuntime> {
    let runtime = open_engine_at(home, database, files)?;
    alondra_engine_doubles::machine::wire(runtime.ports(), alondra_daemon_support::watcher::claude_home);
    runtime.ports().provide::<dyn alondra_engine_ports::admission::AdmissionGate>(Arc::new(alondra_engine_doubles::gate::OpenGate::default()));
    runtime.ports().provide::<dyn crate::hosts::SdkHosts>(Arc::new(alondra_engine_doubles::hosts::NoHosts::default()));
    alondra_agent_runtime::wire(runtime.ports(), Default::default());
    alondra_provider_claude::wire(runtime.ports());
    alondra_provider_codex::wire(runtime.ports());
    alondra_engine_github::wire(runtime.ports());
    alondra_engine_mcp::wire(runtime.ports());
    alondra_engine_worktrees::wire(runtime.ports());
    Ok(runtime)
}

/// How the card of a decision a node's SDK host asks for is built.
pub fn held_cards() -> Arc<crate::domain_holds::HeldCards> {
    Arc::new(crate::domain_holds::HeldCards)
}

/// Gives the registry what the orchestrator, the gate and the SDK ask of the engine.
pub fn wire(registry: &Registry) {
    registry.provide::<dyn OrchestratorEngine>(Arc::new(Engine));
    registry.provide::<dyn AdmissionEngine>(Arc::new(Engine));
    registry.provide::<dyn SdkEngine>(Arc::new(Engine));
    registry.provide::<dyn alondra_engine_ports::domain_api::RuntimeApi>(Arc::new(crate::runtime_api::Api));
    registry.provide::<dyn alondra_engine_ports::domain_api::LiveApi>(Arc::new(crate::server_api::Api));
    registry.provide::<dyn alondra_engine_ports::domain_api::AccountsApi>(Arc::new(crate::server_api::Api));
    registry.provide::<dyn alondra_engine_ports::domain_api::MessagesApi>(Arc::new(crate::server_api::Api));
    registry.provide::<dyn alondra_engine_ports::domain_api::ToolsApi>(Arc::new(crate::server_api::Api));
}

/// The message of a host event the live view of `provider` reads: the Agent SDK's for a provider
/// whose host runs it, the native's for one whose frames only its adapter reads.
fn live_message(registry: &Registry, provider: Provider, observation: &alondra_provider_contract::OrderedObservation) -> std::io::Result<Option<serde_json::Value>> {
    let adapter = alondra_engine_ports::agent_workers::of(registry, provider)?;
    Ok(adapter.sdk_message(observation).or_else(|| adapter.native_message(observation)))
}

/// What a host event of `provider` says about the size of its root conversation.
fn context_event(registry: &Registry, provider: Provider, observation: &alondra_provider_contract::OrderedObservation) -> std::io::Result<Option<alondra_provider_contract::ContextEvent>> {
    Ok(alondra_engine_ports::agent_workers::of(registry, provider)?.context_event(observation))
}

/// What the live view of a session of `provider` adopted from `checkpoint` follows.
fn live_scope(registry: &Registry, provider: Provider, checkpoint: &[u8]) -> std::io::Result<Option<alondra_provider_contract::LiveScope>> {
    Ok(alondra_engine_ports::agent_workers::of(registry, provider)?.live_scope(checkpoint))
}

/// What a provider's adapter read, or nothing when no adapter of it was wired, which is logged.
fn read<T>(reading: std::io::Result<Option<T>>) -> Option<T> {
    reading.unwrap_or_else(|error| {
        log!("a host event went unread: {error}");
        None
    })
}

/// What the orchestrator asks of the engine.
pub struct Engine;

impl OrchestratorEngine for Engine {
    fn select_account(&self, runtime: &dyn Runtime, home: &Path, intent: &TaskSelection, conversation: Option<&AccountKey>, now: Millis) -> Result<SelectionDecision, DomainError> {
        crate::accounts::select_for_node(runtime, home, intent, conversation, None, now)
    }

    fn registered_accounts(&self, home: &Path, provider: Provider) -> Vec<AccountId> {
        crate::accounts::registered_provider(home, provider)
    }

    fn log_account_choice(&self, runtime: &dyn Runtime, what: &str, account: &AccountKey, now: Millis) {
        crate::accounts::log_choice(runtime, what, account, now);
    }

    fn account_wait<'a>(&self, runtime: &'a dyn Runtime) -> &'a AccountWait {
        &runtime.live().account_wait
    }

    fn follow_usage(&self, runtime: &dyn Runtime, now: Millis) {
        crate::usage_probe::follow(runtime, now);
    }

    fn reset_after_limit(&self, runtime: &dyn Runtime, account: &AccountId, now: Millis) -> Option<Millis> {
        runtime.live().measured.reset_after_limit(account, now)
    }

    fn usage_pause(&self, runtime: &dyn Runtime) -> Option<Exhausted> {
        runtime.live().usage_pause.current()
    }

    fn usage_changes(&self, runtime: &dyn Runtime) -> watch::Receiver<Option<Exhausted>> {
        runtime.live().usage_pause.subscribe()
    }

    fn settle_overdue(&self, runtime: &dyn Runtime, now: Millis) {
        crate::obligation_watch::pass(runtime, &mut runtime.live().obligations.lock_or_recover("the obligation watch"), now);
    }

    fn render_message(&self, home: &Path, state: &DomainState, message: &OutboxMessage) -> String {
        crate::domain_transport::render(home, state, message)
    }

    fn last_words(&self, runtime: &dyn Runtime, agent: &AgentId) -> Option<String> {
        crate::reports(runtime).session(runtime, &agent.0).and_then(|reported| reported.answer).map(|answer| answer.text)
    }
}

/// What the admission gate asks of the engine.
impl AdmissionEngine for Engine {
    fn report(&self, runtime: &dyn Runtime, session: &str) -> Option<NodeReport> {
        let reported = crate::reports(runtime).session(runtime, session)?;
        let running = reported.tool.map(|tool| alondra_engine_ports::node_reports::short_label(tool.summary.as_deref().unwrap_or(&tool.name)));
        Some(NodeReport { working_since: reported.working_since, running })
    }

    fn turn(&self, runtime: &dyn Runtime, session: &str) -> Option<u64> {
        runtime.live().node(session).map(|node| node.turn)
    }

    fn is_closed(&self, runtime: &dyn Runtime, session: &str) -> bool {
        runtime.live().is_closed(session)
    }

    fn is_launching(&self, runtime: &dyn Runtime, task: &TaskId) -> bool {
        runtime.live().is_launching(&task.0)
    }

    fn usage_paused(&self, runtime: &dyn Runtime) -> bool {
        runtime.live().usage_pause.is_active()
    }

    fn api_watch<'a>(&self, runtime: &'a dyn Runtime) -> &'a ApiWatch {
        &runtime.live().api_watch
    }

    fn usage_ready(&self, state: &DomainState, task: &TaskId, since: Millis, now: Millis) -> bool {
        crate::usage_pause::task_usage_ready(state, task, since, now)
    }

    fn tell_node(&self, runtime: &dyn Runtime, task: &TaskId, text: &str, command: &str) -> Result<(), String> {
        crate::domain_messages::tell_sdk_node(runtime, task, crate::node_push::ALONDRA, text, command, false).map_err(|error| error.to_string())
    }

    fn tell_session(&self, runtime: &dyn Runtime, session: &str, text: &str) -> bool {
        crate::sdk_handover::tell(runtime, session, crate::node_push::ALONDRA, text).is_ok()
    }

    fn node_event(&self, runtime: &dyn Runtime, agent: &AgentId, event: NodeEvent) -> Result<bool, String> {
        crate::domain_agent_lifecycle::node_event(runtime, agent, event).map_err(|error| error.to_string())
    }

    fn launch<'a>(&'a self, runtime: &'a dyn Runtime, home: &'a Path, queued: serde_json::Value) -> Launched<'a> {
        Box::pin(async move {
            let body = crate::domain_orchestrator_tools::LaunchBody::from_queue(&queued)
                .map_err(|error| DomainError::new("invalid_input", error.to_string()))?;
            let choices = |request: &alondra_domain_model::RequestId| crate::domain_orchestrator_tools::request_choices(runtime, request).ok().flatten();
            crate::domain_orchestrator_tools::launch_from(runtime, home, body, choices, crate::domain_orchestrator_tools::Origin::Admitted).await
        })
    }

    fn start_ended(&self, runtime: &dyn Runtime, task: &TaskId) -> Result<bool, String> {
        crate::start_failures::ended(runtime, task).map_err(|error| error.to_string())
    }

    fn start_failed(&self, runtime: &dyn Runtime, task: &TaskId, error: &DomainError, now: Millis) -> Result<(), String> {
        match crate::start_failures::problem_of(&*runtime.ports().accounts(), &error.code, &error.message, None) {
            Some(problem) => crate::start_failures::failed(runtime, task, problem, now).map_err(|error| error.to_string()),
            None => Ok(()),
        }
    }
}

/// What the owners of the SDK hosts and the launching of tasks ask of the engine.
impl SdkEngine for Engine {
    fn select_account(&self, runtime: &dyn Runtime, home: &Path, intent: &TaskSelection, denied_tools: &[String], now: Millis) -> Result<SelectionDecision, DomainError> {
        crate::accounts::select_for_launch_with_tools(runtime, home, intent, denied_tools, now)
    }

    fn choose_account(&self, runtime: &dyn Runtime, home: &Path, now: Millis) -> Option<AccountId> {
        crate::accounts::choose_for_launch(runtime, home, now)
    }

    fn require_initial_check(&self, runtime: &dyn Runtime) -> Result<(), DomainError> {
        crate::accounts::require_initial_check(runtime)
    }

    fn waits_for_session(&self, runtime: &dyn Runtime) -> bool {
        runtime.live().usage_pause.waits_for_session()
    }

    fn begin_launch(&self, runtime: &dyn Runtime, task: &TaskId) -> bool {
        runtime.live().begin_launch(&task.0)
    }

    fn end_launch(&self, runtime: &dyn Runtime, task: &TaskId) {
        runtime.live().end_launch(&task.0);
    }

    fn launch_planned<'a>(&'a self, runtime: &'a dyn Runtime, home: &'a Path, body: serde_json::Value) -> Launched<'a> {
        Box::pin(async move {
            let body = crate::domain_orchestrator_tools::LaunchBody::from_queue(&body)
                .map_err(|error| DomainError::new("invalid_input", error.to_string()))?;
            let choices = |request: &alondra_domain_model::RequestId| crate::domain_orchestrator_tools::request_choices(runtime, request).ok().flatten();
            crate::domain_orchestrator_tools::launch_from(runtime, home, body, choices, crate::domain_orchestrator_tools::Origin::Auto).await
        })
    }

    fn relaunch<'a>(&'a self, runtime: &'a dyn Runtime, home: &'a Path, task: &'a TaskId, by_itself: bool) -> Launched<'a> {
        use crate::domain_orchestrator_tools::Origin;
        let origin = if by_itself { Origin::Auto } else { Origin::Orchestrator };
        Box::pin(crate::domain_orchestrator_tools::relaunch_from(runtime, home, task, origin))
    }

    fn start_facts(&self, runtime: &dyn Runtime, state: &DomainState) -> Result<BTreeMap<TaskId, StartFacts>> {
        crate::start_failures::facts(runtime, state)
    }

    fn node(&self, runtime: &dyn Runtime, session: &str) -> Option<alondra_core::Node> {
        runtime.live().node(session)
    }

    fn node_removed(&self, runtime: &dyn Runtime, session: &str) {
        let live = runtime.live();
        live.mark_closed(session);
        live.apply(&alondra_core::Event::NodeRemoved { session_id: session.to_owned() });
    }

    fn close_interrupted_at(&self, runtime: &dyn Runtime, session: &str) -> Option<Millis> {
        runtime.live().close_interrupted_at(session)
    }

    fn set_close_interrupted(&self, runtime: &dyn Runtime, session: &str, at: Option<Millis>) {
        runtime.live().set_close_interrupted(session, at);
    }

    fn begin_watch(&self, runtime: &dyn Runtime, session: &str) -> bool {
        runtime.live().begin_watch(session)
    }

    fn end_watch(&self, runtime: &dyn Runtime, session: &str) {
        runtime.live().end_watch(session);
    }

    fn close_node<'a>(&'a self, runtime: &'a dyn Runtime, sessions: &'a dyn Sessions, agent: &'a AgentId, leave_if_not_listed: bool) -> Answer<'a, Result<CloseOutcome>> {
        Box::pin(crate::node_close::close_node(runtime, sessions, agent, leave_if_not_listed))
    }

    fn launched_by_alondra(&self, runtime: &dyn Runtime, agent: &AgentId) -> Result<bool> {
        runtime.launched_by_alondra(agent)
    }

    fn forget_ended_session(&self, runtime: &dyn Runtime, session: &str) -> Result<()> {
        runtime.forget_ended_session(session)
    }

    fn user_closed(&self, runtime: &dyn Runtime, session: &str) -> Result<()> {
        crate::node_exit::user_closed(runtime, session)
    }

    fn session_ended(&self, runtime: &dyn Runtime, agent: &AgentId) -> Result<()> {
        crate::domain_transport::session_ended(runtime, agent)
    }

    fn feed(&self, runtime: &dyn Runtime, provider: Provider, agent: &AgentId, observation: &alondra_provider_contract::OrderedObservation) {
        let Some(message) = read(live_message(runtime.ports(), provider, observation)) else { return };
        let reports = crate::reports(runtime);
        let before = reports.session(runtime, &agent.0).map_or(0, |session| session.successful_turns);
        reports.host_said(runtime, provider, agent, &message);
        if reports.session(runtime, &agent.0).is_some_and(|session| session.successful_turns > before) {
            runtime.live().api_watch.network_answered(provider);
        }
        if provider == Provider::Antigravity && matches!(message.get("method").and_then(serde_json::Value::as_str), Some("alondra/promptEnded" | "alondra/promptFailed")) {
            let account = runtime.read().state().tasks.values().find(|task| task.agent_id.as_ref() == Some(agent)).map(|task| task.account_key());
            if let Some(account) = account.filter(|account| account.provider == Provider::Antigravity) {
                crate::antigravity_accounts::turn_ended(runtime.home(), &account, alondra_core::now_millis());
            }
        }
    }

    fn host_ended(&self, runtime: &dyn Runtime, agent: &AgentId) {
        crate::reports(runtime).host_ended(runtime, agent);
    }

    fn restore_live_scope(&self, runtime: &dyn Runtime, provider: Provider, task: &TaskId, agent: &AgentId, checkpoint: &[u8]) {
        let Some(scope) = read(live_scope(runtime.ports(), provider, checkpoint)) else { return };
        let reports = crate::reports(runtime);
        reports.forget_context(runtime, task);
        reports.restore_scope(runtime, agent, scope);
    }

    fn note_output(&self, runtime: &dyn Runtime, task: &TaskId) {
        runtime.live().outputs.lock_or_recover("the node outputs").insert(task.clone(), alondra_core::now_millis());
    }

    fn context_launched(&self, runtime: &dyn Runtime, task: &TaskId, kind: StartKind) {
        crate::reports(runtime).context_launched(runtime, task, kind);
    }

    fn context_handed(&self, runtime: &dyn Runtime, task: &TaskId, at: Millis) {
        crate::reports(runtime).context_handed(runtime, task, at);
    }

    fn context_observed(&self, runtime: &dyn Runtime, task: &TaskId, provider: Provider, observation: &alondra_provider_contract::OrderedObservation, at: Millis) -> Option<SessionStart> {
        let event = read(context_event(runtime.ports(), provider, observation))?;
        if let alondra_provider_contract::ContextEvent::Answered { tokens: 1.., cached, .. } = &event
            && let Err(error) = runtime.store().lock_or_exit("the domain store")
                .record_answer_request(&task.0, cached.written_1h.saturating_add(cached.written_5m), cached.read) {
            log!("could not record what the first request of {task} after an answer cost: {error:#}");
        }
        crate::reports(runtime).context_observed(runtime, task, event, at)
    }

    fn forget_context(&self, runtime: &dyn Runtime, task: &TaskId) {
        crate::reports(runtime).forget_context(runtime, task);
    }

    fn last_request(&self, runtime: &dyn Runtime, task: &TaskId) -> Option<LastRequest> {
        crate::reports(runtime).last_request(runtime, task)
    }

    fn reported_window(&self, runtime: &dyn Runtime, account: &AccountKey, model: &str) -> Option<u64> {
        crate::reports(runtime).reported_window(runtime, account, model)
    }
}

#[cfg(test)]
#[path = "wiring/owner_fixtures.rs"]
pub mod owner_fixtures;
#[cfg(test)]
#[path = "wiring/owner_tests.rs"]
mod owner_tests;
#[cfg(test)]
#[path = "wiring/load_tests.rs"]
mod load_tests;
#[cfg(test)]
#[path = "wiring/metrics_tests.rs"]
mod metrics_tests;
#[cfg(test)]
#[path = "wiring/opening_tests.rs"]
mod opening_tests;
#[cfg(test)]
#[path = "wiring/provider_reads_tests.rs"]
mod provider_reads_tests;
