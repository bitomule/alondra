//! Codex, through its app-server host. The engine reaches this provider only through the port `AgentProvider`, which
//! `wire` adds to the registry.
use alondra_agent_application::{Normalization, ObservationMetadata, ObservationNormalizer};
use alondra_agent_protocol::{Decision as WireDecision, Observation as WireObservation, SdkRelease};
use alondra_engine_ports::Registry;
use alondra_engine_ports::agent_workers::{AgentProvider, AgentProviders, AgentWorker, Provider, RecoveryRequest, Unrecoverable, WorkerConfiguration};
use alondra_foundation::CommandId;
use alondra_provider_contract::{AdapterError, Capability, OrderedObservation, ProviderBinding};
use alondra_provider_host::{Batches, HostScope, HostSpec, HostWorker, NativeProvider};
use alondra_store::{Decision, DecisionKind};
use serde_json::Value;
use std::collections::BTreeSet;
use std::sync::Arc;

/// Adds Codex to the providers the engine runs agents and orchestrator batches on.
pub fn wire(registry: &Registry) {
    AgentProviders::add(registry, Arc::new(Codex));
    alondra_engine_ports::batch_hosts::BatchProviders::add(registry, Arc::new(Batches::<Codex>::default()));
    alondra_engine_ports::worktrees::EveryProvider::add(registry, Provider::Codex, Arc::new(crate::NoSessionWorktrees));
}

pub struct Codex;

impl NativeProvider for Codex {
    const PROVIDER: Provider = Provider::Codex;
    const HOST: HostSpec = HostSpec {
        sdk: SdkRelease { name: "Codex app-server", version: "codex-app-server-0.163.0", adoptable: &["codex-app-server-0.163.0"], oldest_host_release: "0.3.5" },
        task_capabilities: &["streaming_input", "owner_attach", "commit_ack", "exact_decisions", "native_account_policy", "causal_child_continuations"],
        orchestrator_capabilities: Some(&["streaming_input", "owner_attach", "commit_ack", "native_account_policy"]),
        watches_native_child: true,
        receipt_after_native_opens: true,
        plan_supersession_announced: true,
        continues_native_sessions: true,
        mcp_controls: true,
        reports_handled_frames: false,
    };
    fn normalize(scope: &HostScope, batch: &OrderedObservation, metadata: &ObservationMetadata<'_, '_>) -> Result<Normalization, AdapterError> {
        crate::normalizer::Normalizer(scope).normalize(batch, metadata)
    }
    fn skip(scope: &HostScope, batch: &OrderedObservation, metadata: &ObservationMetadata<'_, '_>) -> Result<Normalization, AdapterError> {
        crate::normalizer::Normalizer(scope).skip(batch, metadata)
    }
    fn answer(kind: DecisionKind, asked: &Value, decision: &Decision) -> Result<WireDecision, AdapterError> {
        crate::decision::answer(kind, asked, decision)
    }
    /// Its exit, or the transport failure after which the host ends it.
    fn ends_native(observation: &WireObservation) -> bool {
        match observation {
            WireObservation::ProcessExited { .. } => true,
            WireObservation::Sdk { payload, .. } => payload.get("method").and_then(Value::as_str) == Some("alondra/transportFailed"),
            _ => false,
        }
    }
    /// A refused account or input reaches the orchestrator as the message it is.
    fn batch_message(payload: &Value) -> bool {
        matches!(payload["method"].as_str(), Some("alondra/accountBlocked" | "alondra/inputRefused"))
    }
    fn codex_message(batch: &OrderedObservation) -> Option<Value> {
        crate::context::native_message(batch)
    }
}

/// What a Codex execution's binding lets the domain ask of it, and what its sessions can do. A
/// Codex home is also a namespace of native history, which another account does not share, and
/// Codex opens no turn by itself when its background work ends.
pub fn capabilities() -> BTreeSet<Capability> {
    BTreeSet::from([
        Capability::OfferInput,
        Capability::Interrupt,
        Capability::ForceStop,
        Capability::SetModel,
        Capability::SetPermissionMode,
        Capability::McpStatus,
        Capability::McpSignIn,
        Capability::Decisions,
        Capability::BackgroundWork,
        Capability::ResumeAfterRestart,
        Capability::PlanSupersession,
    ])
}

impl AgentProvider for Codex {
    fn provider(&self) -> Provider { Provider::Codex }
    fn capabilities(&self) -> BTreeSet<Capability> { capabilities() }
    fn driver(&self) -> &'static str { "codex-app-server" }
    fn instance_tag(&self) -> Option<&'static str> { Some("codex") }
    fn recovery_evidence(&self, request: &RecoveryRequest<'_>) -> Result<(), Unrecoverable> { crate::recovery::recovery_evidence(request) }
    fn says_whether_it_keeps_a_conversation(&self) -> bool { true }
    fn native_said(&self, _: &OrderedObservation, _: &mut Option<String>) -> Option<String> { None }
    fn decision_response(&self, kind: alondra_provider_contract::DecisionKind) -> alondra_provider_contract::DecisionResponse { crate::normalizer::decision_response(kind) }
    fn configured(&self, binding: ProviderBinding, configuration: WorkerConfiguration) -> Result<Box<dyn AgentWorker>, AdapterError> {
        Ok(Box::new(HostWorker::<Codex>::configured(binding, configuration)?))
    }
    fn conversation_session(&self, metadata: &[u8]) -> Option<String> { alondra_provider_host::conversation_session(metadata) }
    fn answered_by_event(&self, command: &[u8]) -> Option<CommandId> { alondra_provider_host::answered_by_event(command) }
    fn answered_control(&self, observation: &OrderedObservation) -> Option<CommandId> { alondra_provider_host::answered_control(observation) }
    fn native_exited(&self, observation: &OrderedObservation) -> bool { crate::native_exited(observation) }
    fn background_left(&self, checkpoint: &[u8]) -> Vec<String> { crate::normalizer::background_left(checkpoint) }
    fn sdk_message(&self, _: &OrderedObservation) -> Option<serde_json::Value> { None }
    fn native_message(&self, observation: &OrderedObservation) -> Option<serde_json::Value> { crate::context::native_message(observation) }
    fn context_event(&self, _: &OrderedObservation) -> Option<alondra_provider_contract::ContextEvent> { None }
    fn live_scope(&self, checkpoint: &[u8]) -> Option<alondra_provider_contract::LiveScope> { crate::normalizer::live_scope(checkpoint) }
    fn signed_out(&self, _: &OrderedObservation) -> bool { false }
    fn session_failure(&self, observation: &OrderedObservation) -> Option<String> { crate::context::session_failure(observation).map(|failure| failure.to_string()) }
    fn session_opened(&self, observation: &OrderedObservation) -> bool { crate::context::native_message(observation).is_some_and(|message| message["method"] == "alondra/threadReady") }
    fn native_exit(&self, observation: &OrderedObservation) -> Option<alondra_engine_ports::agent_workers::StartupCause> { alondra_provider_host::native_exit(observation) }
    fn startup_cause(&self, observation: &OrderedObservation) -> Option<alondra_engine_ports::agent_workers::StartupCause> { crate::context::resume_refusal(observation) }
    fn account_refusal(&self, observation: &OrderedObservation) -> Option<&'static str> { crate::context::account_refusal(observation) }
    fn blocked_policy(&self, checkpoint: &[u8]) -> Option<String> { crate::normalizer::blocked_policy(checkpoint) }
}
