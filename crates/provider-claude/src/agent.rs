//! Claude Code, through the Agent SDK host. `wire` adds its ports `AgentProvider` and `McpServers` to the registry;
//! `engine-mcp` reaches it only through `McpServers`.
use alondra_agent_application::{Normalization, ObservationMetadata, ObservationNormalizer};
use alondra_agent_protocol::{Decision as WireDecision, SdkRelease};
use alondra_engine_ports::Registry;
use alondra_engine_ports::agent_workers::{AgentProvider, AgentProviders, AgentWorker, Provider, RecoveryRequest, Unrecoverable, WorkerConfiguration};
use alondra_foundation::CommandId;
use alondra_provider_contract::{AdapterError, Capability, OrderedObservation, ProviderBinding};
use alondra_provider_host::{Batches, HostScope, HostSpec, HostWorker, NativeProvider};
use alondra_store::{Decision, DecisionKind};
use serde_json::Value;
use std::collections::BTreeSet;
use std::sync::Arc;

/// Adds Claude to the providers the engine runs agents and orchestrator batches on, with the MCP
/// servers it configures.
pub fn wire(registry: &Registry) {
    AgentProviders::add(registry, Arc::new(Claude));
    alondra_engine_ports::batch_hosts::BatchProviders::add(registry, Arc::new(Batches::<Claude>::default()));
    registry.provide::<dyn alondra_engine_ports::mcp::McpServers>(Arc::new(crate::mcp::ClaudeMcpServers));
    alondra_engine_ports::worktrees::EveryProvider::add(registry, Provider::Claude, Arc::new(crate::SubagentNotes { claude_home: alondra_engine_ports::watcher::claude_home }));
}

pub struct Claude;

impl NativeProvider for Claude {
    const PROVIDER: Provider = Provider::Claude;
    const HOST: HostSpec = HostSpec {
        sdk: SdkRelease { name: "Agent SDK", version: "0.3.300", adoptable: &["0.3.300"], oldest_host_release: "0.3.5" },
        task_capabilities: &["streaming_input", "owner_attach", "commit_ack", "exact_decisions"],
        orchestrator_capabilities: Some(&["streaming_input", "owner_attach", "commit_ack"]),
        watches_native_child: false,
        receipt_after_native_opens: false,
        plan_supersession_announced: false,
        continues_native_sessions: true,
        mcp_controls: true,
        reports_handled_frames: true,
    };
    fn normalize(scope: &HostScope, batch: &OrderedObservation, metadata: &ObservationMetadata<'_, '_>) -> Result<Normalization, AdapterError> {
        crate::normalizer::Normalizer(scope).normalize(batch, metadata)
    }
    fn skip(scope: &HostScope, batch: &OrderedObservation, metadata: &ObservationMetadata<'_, '_>) -> Result<Normalization, AdapterError> {
        crate::normalizer::Normalizer(scope).skip(batch, metadata)
    }
    fn no_turn(scope: &HostScope, batch: &OrderedObservation, metadata: &ObservationMetadata<'_, '_>) -> Result<Normalization, AdapterError> {
        crate::normalizer::Normalizer(scope).no_turn(batch, metadata)
    }
    fn answer(kind: DecisionKind, asked: &Value, decision: &Decision) -> Result<WireDecision, AdapterError> {
        crate::decision::answer(kind, asked, decision)
    }
}

/// What a Claude execution's binding lets the domain ask of it, and what its sessions can do: one
/// history per session that any account resumes, and a turn Claude opens by itself when its
/// background work ends.
pub fn capabilities() -> BTreeSet<Capability> {
    BTreeSet::from([
        Capability::OfferInput,
        Capability::Interrupt,
        Capability::SetModel,
        Capability::SetPermissionMode,
        Capability::Compact,
        Capability::McpStatus,
        Capability::Decisions,
        Capability::McpReconnect,
        Capability::McpSignIn,
        Capability::ForceStop,
        Capability::McpClearAuth,
        Capability::ResumeAfterRestart,
        Capability::ResumeOnOtherAccount,
        Capability::WakesAfterBackgroundWork,
        Capability::PlanSupersession,
    ])
}

impl AgentProvider for Claude {
    fn provider(&self) -> Provider { Provider::Claude }
    fn capabilities(&self) -> BTreeSet<Capability> { capabilities() }
    fn driver(&self) -> &'static str { "claude-agent-sdk" }
    fn instance_tag(&self) -> Option<&'static str> { None }
    fn recovery_evidence(&self, request: &RecoveryRequest<'_>) -> Result<(), Unrecoverable> {
        if !request.require_history {
            return Ok(());
        }
        match alondra_engine_ports::claude_history::located(request.native_environment, request.session.native(), request.directory) {
            Ok(Some(_)) => Ok(()),
            Ok(None) => Err(Unrecoverable::Gone("Claude Code's transcript of the session is gone from its native profile".into())),
            Err(error) => Err(Unrecoverable::Unproven(format!("Claude Code's transcript of the session could not be looked for: {error}"))),
        }
    }
    fn native_said(&self, observation: &OrderedObservation, session: &mut Option<String>) -> Option<String> {
        crate::context::sdk_message(observation).and_then(|message| crate::said::said(&message, session))
    }
    fn decision_response(&self, kind: alondra_provider_contract::DecisionKind) -> alondra_provider_contract::DecisionResponse { crate::normalizer::decision_response(kind) }
    fn configured(&self, binding: ProviderBinding, configuration: WorkerConfiguration) -> Result<Box<dyn AgentWorker>, AdapterError> {
        Ok(Box::new(HostWorker::<Claude>::configured(binding, configuration)?))
    }
    fn conversation_session(&self, metadata: &[u8]) -> Option<String> { alondra_provider_host::conversation_session(metadata) }
    fn answered_by_event(&self, command: &[u8]) -> Option<CommandId> { alondra_provider_host::answered_by_event(command) }
    fn answered_control(&self, observation: &OrderedObservation) -> Option<CommandId> { alondra_provider_host::answered_control(observation) }
    fn native_exited(&self, observation: &OrderedObservation) -> bool { crate::native_exited(observation) }
    fn background_left(&self, checkpoint: &[u8]) -> Vec<String> { crate::normalizer::background_left(checkpoint) }
    fn sdk_message(&self, observation: &OrderedObservation) -> Option<serde_json::Value> { crate::context::sdk_message(observation) }
    fn native_message(&self, _: &OrderedObservation) -> Option<serde_json::Value> { None }
    fn context_event(&self, observation: &OrderedObservation) -> Option<alondra_provider_contract::ContextEvent> { crate::context::context_event(observation) }
    fn live_scope(&self, _: &[u8]) -> Option<alondra_provider_contract::LiveScope> { None }
    fn signed_out(&self, _: &OrderedObservation) -> bool { false }
    fn session_failure(&self, _: &OrderedObservation) -> Option<String> { None }
    fn native_exit(&self, observation: &OrderedObservation) -> Option<alondra_engine_ports::agent_workers::StartupCause> { alondra_provider_host::native_exit(observation) }
    fn startup_cause(&self, observation: &OrderedObservation) -> Option<alondra_engine_ports::agent_workers::StartupCause> { crate::context::startup_failure(observation) }
    fn account_refusal(&self, _: &OrderedObservation) -> Option<&'static str> { None }
    fn blocked_policy(&self, _: &[u8]) -> Option<String> { None }
}
