// implements: session-recovery
//! The engine reads what a host said through the adapter of its provider the root wired, and a
//! provider no adapter was wired for is named instead of being read as silence.
use alondra_engine_live::node_reports::ReportsOf as _;
use super::*;
use alondra_engine_live::contexts::ContextsOf as _;
use alondra_engine_ports::agent_workers::{AgentProvider, AgentProviders, AgentWorker, WorkerConfiguration};
use alondra_foundation::{CommandId, ConversationId, ExecutionStamp, HostId, InstanceId};
use alondra_provider_contract::{AdapterError, Cached, ContextEvent, LiveScope, OrderedObservation, ProviderBinding};
use serde_json::json;
use std::sync::Arc;

/// A provider whose every host event says the same: an answer of 42,000 tokens, the Agent SDK's
/// message it is given, and a checkpoint that follows `native-model`.
pub(crate) struct Says(pub(crate) Provider, pub(crate) serde_json::Value);

impl Says {
    pub(crate) fn starting_a_session(provider: Provider) -> Self {
        Self(provider, json!({"type": "system", "subtype": "init", "model": "sdk-model"}))
    }
}

impl AgentProvider for Says {
    fn provider(&self) -> Provider { self.0 }
    fn capabilities(&self) -> std::collections::BTreeSet<alondra_provider_contract::Capability> { std::collections::BTreeSet::new() }
    fn driver(&self) -> &'static str { "says" }
    fn instance_tag(&self) -> Option<&'static str> { None }
    fn recovery_evidence(&self, _: &alondra_engine_ports::agent_workers::RecoveryRequest<'_>) -> std::result::Result<(), String> { Ok(()) }
    fn native_said(&self, _: &OrderedObservation, _: &mut Option<String>) -> Option<String> { None }
    fn decision_response(&self, _: alondra_provider_contract::DecisionKind) -> alondra_provider_contract::DecisionResponse { alondra_provider_contract::DecisionResponse::Live }
    fn configured(&self, _: ProviderBinding, _: WorkerConfiguration) -> std::result::Result<Box<dyn AgentWorker>, AdapterError> { Err(AdapterError::Unsupported) }
    fn conversation_session(&self, _: &[u8]) -> Option<String> { None }
    fn answered_by_event(&self, _: &[u8]) -> Option<CommandId> { None }
    fn answered_control(&self, _: &OrderedObservation) -> Option<CommandId> { None }
    fn native_exited(&self, _: &OrderedObservation) -> bool { false }
    fn background_left(&self, _: &[u8]) -> Vec<String> { Vec::new() }
    fn sdk_message(&self, _: &OrderedObservation) -> Option<serde_json::Value> {
        Some(self.1.clone())
    }
    fn native_message(&self, _: &OrderedObservation) -> Option<serde_json::Value> { None }
    fn context_event(&self, _: &OrderedObservation) -> Option<ContextEvent> {
        Some(ContextEvent::Answered { tokens: 42_000, cache: None, model: Some("sdk-model".into()), cached: Cached::default() })
    }
    fn live_scope(&self, _: &[u8]) -> Option<LiveScope> {
        Some(LiveScope { thread: "root".into(), turn: Some("turn".into()), model: Some("native-model".into()), model_turn: None, rerouted_turn: None, cwd: Some("/workspace".into()) })
    }
    fn signed_out(&self, _: &OrderedObservation) -> bool { false }
    fn session_failure(&self, _: &OrderedObservation) -> Option<String> { None }
    fn account_refusal(&self, _: &OrderedObservation) -> Option<&'static str> { None }
    fn blocked_policy(&self, _: &[u8]) -> Option<String> { None }
}

pub(crate) fn observation() -> OrderedObservation {
    let execution = ExecutionStamp::new(
        "task".into(), "agent".into(), ConversationId::new("conversation").unwrap(),
        InstanceId::new("instance").unwrap(), HostId::new("alondra-sdk").unwrap(), 1,
    ).unwrap();
    OrderedObservation { owner_generation: 1, execution, cursor: 1, evidence: b"a host event".to_vec() }
}

fn home() -> crate::test_support::Directory {
    let home = crate::test_support::Directory::new();
    std::fs::create_dir_all(&home).unwrap();
    home
}

#[test]
fn what_a_claude_host_said_is_read_through_the_adapter_its_root_wired() {
    let home = home();
    let runtime = open(&home).unwrap();
    AgentProviders::add(runtime.ports(), Arc::new(Says::starting_a_session(Provider::Claude)));
    let (task, agent): (TaskId, AgentId) = ("task".into(), "agent".into());
    Engine.context_observed(&runtime, &task, Provider::Claude, &observation(), 10);
    assert_eq!(runtime.contexts().used(&task).map(|used| used.tokens), Some(42_000), "the size of the conversation is the one the adapter read");
    Engine.feed(&runtime, Provider::Claude, &agent, &observation());
    assert_eq!(runtime.reports().session(&agent.0).and_then(|session| session.model).as_deref(), Some("sdk-model"));
}

#[test]
fn an_adopted_codex_session_follows_the_scope_its_adapter_read_from_the_checkpoint() {
    let home = home();
    let runtime = open(&home).unwrap();
    AgentProviders::add(runtime.ports(), Arc::new(Says::starting_a_session(Provider::Codex)));
    let (task, agent): (TaskId, AgentId) = ("task".into(), "agent".into());
    Engine.restore_live_scope(&runtime, Provider::Codex, &task, &agent, b"a checkpoint");
    let session = runtime.reports().session(&agent.0).expect("the adopted session is followed");
    assert_eq!((session.model.as_deref(), session.cwd.as_deref()), (Some("native-model"), Some("/workspace")));
}

#[test]
fn a_provider_no_adapter_was_wired_for_is_named_instead_of_read_as_silence() {
    let registry = Registry::default();
    let unread = [
        live_message(&registry, Provider::Codex, &observation()).err(),
        context_event(&registry, Provider::Claude, &observation()).err(),
        live_scope(&registry, Provider::Codex, b"a checkpoint").err(),
    ];
    let said: Vec<String> = unread.into_iter().map(|error| error.expect("an unwired provider is an error, not nothing").to_string()).collect();
    assert_eq!(said, ["no provider for Codex is wired", "no provider for Claude is wired", "no provider for Codex is wired"]);
}
