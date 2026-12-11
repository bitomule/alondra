//! Antigravity, through the host that drives `agy acp`. The engine reaches this provider only through the port `AgentProvider`, which
//! `wire` adds to the registry.
use alondra_agent_application::{Normalization, ObservationMetadata, ObservationNormalizer};
use alondra_agent_protocol::{Decision as WireDecision, Observation as WireObservation, SdkRelease};
use alondra_engine_ports::Registry;
use alondra_engine_ports::agent_workers::{AgentProvider, AgentProviders, AgentWorker, Provider, RecoveryRequest, Unrecoverable, WorkerConfiguration};
use alondra_foundation::CommandId;
use alondra_provider_contract::{AdapterError, Capability, OrderedObservation, ProviderBinding};
use alondra_provider_host::{HostScope, HostSpec, HostWorker, NativeProvider};
use alondra_store::{Decision, DecisionKind};
use serde_json::Value;
use std::collections::BTreeSet;
use std::sync::Arc;

/// Adds Antigravity to the providers the engine runs agents on.
pub fn wire(registry: &Registry) {
    AgentProviders::add(registry, Arc::new(Antigravity));
    alondra_engine_ports::worktrees::EveryProvider::add(registry, Provider::Antigravity, Arc::new(crate::NoSessionWorktrees));
}

pub struct Antigravity;

/// ACP has no MCP status, sign-in or reconnection, and Antigravity runs no orchestrator and
/// continues no session of its CLI.
impl NativeProvider for Antigravity {
    const PROVIDER: Provider = Provider::Antigravity;
    const HOST: HostSpec = HostSpec {
        sdk: SdkRelease { name: "Antigravity host protocol", version: "antigravity-acp-1", adoptable: &["antigravity-acp-1"], oldest_host_release: "0.3.65" },
        task_capabilities: &["streaming_input", "owner_attach", "commit_ack", "exact_decisions"],
        orchestrator_capabilities: None,
        watches_native_child: true,
        receipt_after_native_opens: true,
        plan_supersession_announced: false,
        continues_native_sessions: false,
        mcp_controls: false,
        reports_handled_frames: false,
    };
    fn normalize(scope: &HostScope, batch: &OrderedObservation, metadata: &ObservationMetadata<'_, '_>) -> Result<Normalization, AdapterError> {
        crate::normalizer::Normalizer(scope).normalize(batch, metadata)
    }
    fn skip(scope: &HostScope, batch: &OrderedObservation, metadata: &ObservationMetadata<'_, '_>) -> Result<Normalization, AdapterError> {
        crate::normalizer::Normalizer(scope).skip(batch, metadata)
    }
    fn answer(kind: DecisionKind, asked: &Value, decision: &Decision) -> Result<WireDecision, AdapterError> {
        crate::decisions::answer(kind, asked, decision)
    }
    /// The exit of its `agy acp`, or the transport failure after which the host ends it.
    fn ends_native(observation: &WireObservation) -> bool {
        match observation {
            WireObservation::ProcessExited { .. } => true,
            WireObservation::Sdk { payload, .. } => payload.get("method").and_then(Value::as_str) == Some("alondra/transportFailed"),
            _ => false,
        }
    }
}

/// What an Antigravity execution's binding lets the domain ask of it, and what its sessions can do.
/// ACP names no background work, MCP state or compaction, and a named account's sessions live in
/// that account's own folder, which another account does not read.
pub fn capabilities() -> BTreeSet<Capability> {
    BTreeSet::from([
        Capability::OfferInput,
        Capability::Interrupt,
        Capability::ForceStop,
        Capability::SetModel,
        Capability::SetPermissionMode,
        Capability::Decisions,
        Capability::ResumeAfterRestart,
        Capability::PlanSupersession,
    ])
}

impl AgentProvider for Antigravity {
    fn provider(&self) -> Provider { Provider::Antigravity }
    fn capabilities(&self) -> BTreeSet<Capability> { capabilities() }
    fn driver(&self) -> &'static str { "antigravity-acp" }
    fn instance_tag(&self) -> Option<&'static str> { Some("antigravity") }
    /// agy keeps its sessions where only its own host can ask for them: the host lists them before it
    /// resumes one, and starts a new session from the task's records when the one it would resume
    /// is not there (`agent-host/antigravity-session.ts`).
    fn recovery_evidence(&self, _: &RecoveryRequest<'_>) -> Result<(), Unrecoverable> { Ok(()) }
    fn native_said(&self, _: &OrderedObservation, _: &mut Option<String>) -> Option<String> { None }
    fn decision_response(&self, kind: alondra_provider_contract::DecisionKind) -> alondra_provider_contract::DecisionResponse { crate::normalizer::decision_response(kind) }
    fn configured(&self, binding: ProviderBinding, configuration: WorkerConfiguration) -> Result<Box<dyn AgentWorker>, AdapterError> {
        Ok(Box::new(HostWorker::<Antigravity>::configured(binding, configuration)?))
    }
    fn conversation_session(&self, metadata: &[u8]) -> Option<String> { alondra_provider_host::conversation_session(metadata) }
    fn answered_by_event(&self, _: &[u8]) -> Option<CommandId> { None }
    fn answered_control(&self, _: &OrderedObservation) -> Option<CommandId> { None }
    fn native_exited(&self, observation: &OrderedObservation) -> bool { crate::native_exited(observation) }
    fn background_left(&self, _: &[u8]) -> Vec<String> { Vec::new() }
    fn sdk_message(&self, _: &OrderedObservation) -> Option<serde_json::Value> { None }
    fn native_message(&self, observation: &OrderedObservation) -> Option<serde_json::Value> { crate::context::native_message(observation) }
    fn context_event(&self, _: &OrderedObservation) -> Option<alondra_provider_contract::ContextEvent> { None }
    fn live_scope(&self, _: &[u8]) -> Option<alondra_provider_contract::LiveScope> { None }
    fn signed_out(&self, observation: &OrderedObservation) -> bool { crate::context::signed_out(observation) }
    fn session_failure(&self, observation: &OrderedObservation) -> Option<String> { crate::context::session_failure(observation).map(|failure| failure.to_string()) }
    fn session_opened(&self, observation: &OrderedObservation) -> bool { crate::context::native_message(observation).is_some_and(|message| message["method"] == "alondra/sessionReady") }
    fn native_exit(&self, observation: &OrderedObservation) -> Option<alondra_engine_ports::agent_workers::StartupCause> { alondra_provider_host::native_exit(observation) }
    fn startup_cause(&self, observation: &OrderedObservation) -> Option<alondra_engine_ports::agent_workers::StartupCause> { crate::context::resume_refusal(observation) }
    fn account_refusal(&self, observation: &OrderedObservation) -> Option<&'static str> { crate::context::account_refusal(observation) }
    fn blocked_policy(&self, checkpoint: &[u8]) -> Option<String> { crate::normalizer::blocked_policy(checkpoint) }
    fn refused_effort(&self, effort: &str, offered: &[String]) -> Option<String> {
        crate::level_for(effort, &offered.iter().map(String::as_str).collect::<Vec<_>>()).err().map(|refused| refused.to_string())
    }
    fn hands_off_a_forgotten_session(&self) -> bool { true }
    fn says_whether_it_keeps_a_conversation(&self) -> bool { true }
}

#[cfg(test)]
mod tests {
    use super::Antigravity;
    use alondra_agent_protocol::{Body, Error, Frame, Hello, HostExpectation};
    use alondra_provider_host::NativeProvider;

    // spec: antigravity.turns/task-host-needs-decisions-and-no-orchestrator-host
    #[test]
    fn a_task_host_must_carry_decisions_and_no_orchestrator_host_is_attached() {
        let spec = Antigravity::HOST;
        let frame = serde_json::json!({"protocol_version": 1, "body": {
            "type": "hello",
            "protocol_versions": [1],
            "capabilities": ["streaming_input", "owner_attach", "commit_ack"],
            "fence": {"profile_id": "default", "account_id": "account-test", "data_epoch": "epoch-test", "host_id": "host-test"},
            "host_release": "fixture-release",
            "host_sha256": "a".repeat(64),
            "sdk_version": spec.sdk.version,
        }});
        let Body::Hello(mut hello) = serde_json::from_value::<Frame>(frame).unwrap().body else { unreachable!() };
        let attach = |hello: &Hello| hello.negotiate(&HostExpectation {
            fence: &hello.fence,
            host_release: &hello.host_release,
            host_sha256: &hello.host_sha256,
            sdk_version: &hello.sdk_version,
            adoptable_sdk_versions: spec.sdk.adoptable,
            required_capabilities: spec.task_capabilities,
        });
        assert!(matches!(attach(&hello), Err(Error::MissingCapability)));
        hello.capabilities.push("exact_decisions".into());
        assert!(attach(&hello).is_ok());
        assert!(spec.orchestrator_capabilities.is_none());
    }
}
