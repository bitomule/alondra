//! The live reports as the engine asks for them: the port `LiveReports` over the runtime's node
//! reports and contexts.
use crate::contexts::ContextsOf as _;
use crate::node_reports::ReportsOf as _;
use alondra_core::accounts::Provider;
use alondra_core::{Millis, now_millis};
use alondra_domain_model::{AgentId, TaskId};
use alondra_engine_ports::Runtime;
use alondra_engine_ports::live_view::Used;
use alondra_engine_ports::node_reports::{Envelope, Hello, LiveReports, Reported};
use alondra_engine_ports::sdk::{LastRequest, SessionStart, StartKind};
use alondra_foundation::changes::{Cursor, Delta};
use alondra_provider_contract::{ContextEvent, LiveScope};
use serde_json::Value;
use std::path::PathBuf;

pub struct Port;

impl LiveReports for Port {
    fn session(&self, runtime: &dyn Runtime, session: &str) -> Option<Reported> {
        runtime.reports().session(session)
    }

    fn connect(&self, runtime: &dyn Runtime, hello: Hello, at: Millis) -> u64 {
        runtime.reports().connect(hello, at)
    }

    fn report(&self, runtime: &dyn Runtime, envelope: Envelope, at: Millis) {
        runtime.reports().apply(envelope, at);
    }

    fn disconnect(&self, runtime: &dyn Runtime, session: &str, number: u64) -> bool {
        runtime.reports().disconnect(session, number)
    }

    fn set_peer(&self, runtime: &dyn Runtime, session: &str, pid: u32) {
        runtime.reports().set_peer(session, pid);
    }

    fn connected(&self, runtime: &dyn Runtime, session: &str) -> bool {
        runtime.reports().connected(session)
    }

    fn is_node(&self, runtime: &dyn Runtime, session: &str) -> bool {
        runtime.reports().is_node(session)
    }

    fn started_with_a_launch_key(&self, runtime: &dyn Runtime, session: &str) -> bool {
        runtime.reports().started_with_a_launch_key(session)
    }

    fn changes(&self, runtime: &dyn Runtime) -> tokio::sync::watch::Receiver<()> {
        runtime.reports().changed.subscribe()
    }

    fn change_cursor(&self, runtime: &dyn Runtime) -> Cursor {
        runtime.reports().change_cursor()
    }

    fn changes_since(&self, runtime: &dyn Runtime, cursor: &Cursor) -> Delta<String> {
        runtime.reports().changes_since(cursor)
    }

    fn host_said(&self, runtime: &dyn Runtime, provider: Provider, agent: &AgentId, message: &Value) {
        match provider {
            Provider::Claude => crate::sdk_live::feed(runtime, runtime.reports(), agent, message),
            Provider::Codex => crate::codex_live::feed(runtime, runtime.reports(), agent, message),
            Provider::Antigravity => crate::antigravity_live::feed(runtime.reports(), agent, message),
        }
    }

    fn host_ended(&self, runtime: &dyn Runtime, agent: &AgentId) {
        runtime.reports().sdk_ended(&agent.0, now_millis());
    }

    fn restore_scope(&self, runtime: &dyn Runtime, agent: &AgentId, scope: LiveScope) {
        runtime.reports().restore_codex_scope(&agent.0, scope, now_millis());
    }

    fn threads(&self, runtime: &dyn Runtime, session: &str) -> Option<Vec<alondra_core::activity::Activity>> {
        let session = runtime.reports().session(session)?;
        crate::codex_live::activity(&session).or_else(|| crate::antigravity_live::activity(&session)).or_else(|| crate::sdk_live::activity(&session))
    }

    fn wait_file(&self, runtime: &dyn Runtime, provider: Provider, instance: &str) -> Option<PathBuf> {
        crate::sdk_live::wait_file(runtime, provider, instance)
    }

    fn context_launched(&self, runtime: &dyn Runtime, task: &TaskId, kind: StartKind) {
        runtime.contexts().launched(task, kind);
    }

    fn context_handed(&self, runtime: &dyn Runtime, task: &TaskId, at: Millis) {
        runtime.contexts().handed(task, at);
    }

    fn context_observed(&self, runtime: &dyn Runtime, task: &TaskId, event: ContextEvent, at: Millis) -> Option<SessionStart> {
        let start = runtime.contexts().observed(task, event, at)?;
        Some(SessionStart { kind: start.kind, requested_at: start.requested_at, since_previous: start.since_previous, tokens: start.tokens,
            written_1h: start.cached.written_1h, written_5m: start.cached.written_5m, read: start.cached.read })
    }

    fn forget_context(&self, runtime: &dyn Runtime, task: &TaskId) {
        runtime.contexts().forget(task);
    }

    fn last_request(&self, runtime: &dyn Runtime, task: &TaskId) -> Option<LastRequest> {
        runtime.contexts().last_request(task)
    }

    fn context_used(&self, runtime: &dyn Runtime, task: &TaskId) -> Option<Used> {
        runtime.contexts().used(task)
    }

    fn contexts_version(&self, runtime: &dyn Runtime) -> u64 {
        runtime.contexts().version()
    }

    fn contexts_cursor(&self, runtime: &dyn Runtime) -> Cursor {
        runtime.contexts().change_cursor()
    }

    fn contexts_since(&self, runtime: &dyn Runtime, cursor: &Cursor) -> Delta<TaskId> {
        runtime.contexts().changes_since(cursor)
    }
}
