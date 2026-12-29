//! What a provider's adapter gives the host transport: the native SDK its host runs, what that host
//! must declare and can do, and the translation of what the host sees and is told. The transport
//! itself is the same for every provider.
// implements: antigravity-turns/token-spend
use crate::records::SessionRecord;
use alondra_agent_application::{Normalization, ObservationMetadata, ObservationNormalizer};
use alondra_agent_protocol::{Decision as WireDecision, Fence, NativeState, Observation as WireObservation, SdkRelease};
use alondra_provider_contract::NativeProcess;
use alondra_engine_ports::agent_workers::Provider;
use alondra_provider_contract::{AdapterError, OrderedObservation};
use alondra_store::{Decision, DecisionKind};
use serde_json::Value;
use std::marker::PhantomData;

/// How a provider's host is launched, adopted and attached, and what it can do.
#[derive(Clone, Copy, Debug)]
pub struct HostSpec {
    pub sdk: SdkRelease,
    /// What the host must declare before an owner of a task attaches.
    pub task_capabilities: &'static [&'static str],
    /// What the host must declare before an orchestrator batch attaches; `None` when the provider
    /// runs no orchestrator, whose hosts are refused whatever they declare.
    pub orchestrator_capabilities: Option<&'static [&'static str]>,
    /// The host runs one direct native child whose life the worker watches: a host whose child is
    /// lost is stopped as such, and an adopted host must still have it.
    pub watches_native_child: bool,
    /// The host answers an input only once its native session has the thread the input goes to,
    /// which a new host opens first: the owner waits for that receipt as long as the host lives.
    pub receipt_after_native_opens: bool,
    /// The host can cancel an obsolete plan without a native turn only when it announces
    /// `plan_supersession`; otherwise it always can.
    pub plan_supersession_announced: bool,
    /// A conversation may continue an existing native session, whose first host resumes it.
    pub continues_native_sessions: bool,
    /// The host reads the MCP servers' status, reconnects them and signs in to them.
    pub mcp_controls: bool,
    /// Under a virtual clock the host says when it has handled each frame written to it, so a
    /// frame in flight counts as work until then; a host that never says it is not waited for.
    pub reports_handled_frames: bool,
}

/// A provider's translation between its native session and Alondra.
pub trait NativeProvider: Sized + 'static {
    const PROVIDER: Provider;
    const HOST: HostSpec;

    /// The neutral facts one host event holds, folded from the checkpoint the earlier ones left.
    fn normalize(scope: &HostScope, batch: &OrderedObservation, metadata: &ObservationMetadata<'_, '_>) -> Result<Normalization, AdapterError>;

    /// Moves the checkpoint past `batch` with no fact and nothing of its evidence read.
    fn skip(scope: &HostScope, batch: &OrderedObservation, metadata: &ObservationMetadata<'_, '_>) -> Result<Normalization, AdapterError>;

    /// Moves the checkpoint past a host's report that its native session runs no turn and holds no
    /// input: a turn the checkpoint still holds open ended unseen, and the next event starts anew.
    fn no_turn(scope: &HostScope, batch: &OrderedObservation, metadata: &ObservationMetadata<'_, '_>) -> Result<Normalization, AdapterError> {
        Self::skip(scope, batch, metadata)
    }

    /// The answer the native session gets for `decision`, built from the request as it asked it
    /// (`asked`, as the host persisted it). Nothing else widens what the native session may do.
    fn answer(kind: DecisionKind, asked: &Value, decision: &Decision) -> Result<WireDecision, AdapterError>;

    /// Whether this host event says the native session the host runs is over.
    fn ends_native(observation: &WireObservation) -> bool {
        matches!(observation, WireObservation::ProcessExited { .. })
    }

    /// Whether an SDK diagnostic an orchestrator batch reads is a message the caller reads as it
    /// came, rather than text for display.
    fn batch_message(_payload: &Value) -> bool {
        false
    }

    /// The Codex message whose token counters the store measures, when this host event holds one.
    fn codex_message(_batch: &OrderedObservation) -> Option<Value> {
        None
    }
    fn antigravity_message(_batch: &OrderedObservation) -> Option<Value> {
        None
    }
}

/// What the normalizer knows of the host whose events it reads.
#[derive(Default)]
pub struct HostScope {
    pub session: Option<SessionRecord>,
    pub fence: Option<Fence>,
    /// The first cursor of a host launched after its execution's previous host ended: the turn and
    /// work that host's native session had open ended with it.
    pub first_cursor: Option<u64>,
    /// The events being committed are the last of a host that ended: the exit of its native
    /// process and the end of its SDK iterator are evidence, not facts.
    pub host_ended: bool,
}

/// The normalizer of a provider's host: the provider's translation, under what the transport knows
/// of the host.
pub struct HostNormalizer<P> {
    pub scope: HostScope,
    provider: PhantomData<fn() -> P>,
}

impl<P> HostNormalizer<P> {
    pub fn new(scope: HostScope) -> Self {
        Self { scope, provider: PhantomData }
    }
}

impl<P: NativeProvider> ObservationNormalizer for HostNormalizer<P> {
    /// A host's report of its own state moves no provider's checkpoint: it is the same fact for
    /// every provider. The last events of a host that ended report nothing: its end does.
    fn normalize(&self, batch: &OrderedObservation, metadata: &ObservationMetadata<'_, '_>) -> Result<Normalization, AdapterError> {
        match crate::adapter::host_event(batch).map(|event| event.observation) {
            Some(WireObservation::HostState { turn_open, native, outstanding_inputs, offered_inputs, open_decisions, idle }) => {
                let skipped = if native == NativeState::Running && !turn_open && outstanding_inputs.is_empty() {
                    P::no_turn(&self.scope, batch, metadata)?
                } else {
                    P::skip(&self.scope, batch, metadata)?
                };
                if self.scope.host_ended {
                    return Ok(skipped);
                }
                skipped.with_fact(alondra_provider_contract::Observation::HostState(alondra_provider_contract::HostReport {
                    turn_open,
                    native: match native {
                        NativeState::Unstarted => NativeProcess::Unstarted,
                        NativeState::Running => NativeProcess::Running,
                        NativeState::StreamEnded => NativeProcess::StreamEnded,
                        NativeState::Exited => NativeProcess::Exited,
                        NativeState::SpawnFailed => NativeProcess::SpawnFailed,
                    },
                    outstanding_inputs: alondra_inputs(metadata, outstanding_inputs)?,
                    offered_inputs: alondra_inputs(metadata, offered_inputs)?,
                    open_decisions: open_decisions.into_iter().collect(),
                    idle,
                }))
            }
            _ => P::normalize(&self.scope, batch, metadata),
        }
    }
    fn skip(&self, batch: &OrderedObservation, metadata: &ObservationMetadata<'_, '_>) -> Result<Normalization, AdapterError> {
        P::skip(&self.scope, batch, metadata)
    }
    fn codex_message(&self, batch: &OrderedObservation) -> Option<Value> {
        P::codex_message(batch)
    }
    fn antigravity_message(&self, batch: &OrderedObservation) -> Option<Value> {
        P::antigravity_message(batch)
    }
}

/// The inputs Alondra handed among the native ids a host names; one it never handed (a message
/// the provider made by itself) is not Alondra's to account for.
fn alondra_inputs(metadata: &ObservationMetadata<'_, '_>, ids: Vec<String>) -> Result<std::collections::BTreeSet<String>, AdapterError> {
    let mut inputs = std::collections::BTreeSet::new();
    for id in ids {
        let Ok(message_id) = alondra_foundation::MessageUuid::new(&id) else { continue };
        let key = serde_json::to_vec(&crate::records::InputRecord { message_id }).map_err(|_| AdapterError::InvalidObservation)?;
        let found = metadata.find_inputs(&[key]).map_err(|error| AdapterError::Storage(format!("{error:?}")))?;
        inputs.extend(found.into_iter().flatten().map(|binding| binding.input().as_str().to_owned()));
    }
    Ok(inputs)
}

#[cfg(test)]
pub(crate) const TEST_HOST: HostSpec = HostSpec {
    sdk: SdkRelease { name: "Test SDK", version: "0.3.300", adoptable: &["0.3.300"], oldest_host_release: "0.3.5" },
    task_capabilities: &["streaming_input", "owner_attach", "commit_ack", "exact_decisions"],
    orchestrator_capabilities: Some(&["streaming_input", "owner_attach", "commit_ack"]),
    watches_native_child: false,
    receipt_after_native_opens: true,
    plan_supersession_announced: true,
    continues_native_sessions: true,
    mcp_controls: true,
    reports_handled_frames: true,
};

/// A provider with no translation, for the transport's own tests.
#[cfg(test)]
pub(crate) struct TestProvider;

#[cfg(test)]
impl NativeProvider for TestProvider {
    const PROVIDER: Provider = Provider::Claude;
    const HOST: HostSpec = TEST_HOST;
    fn normalize(_: &HostScope, _: &OrderedObservation, _: &ObservationMetadata<'_, '_>) -> Result<Normalization, AdapterError> {
        Err(AdapterError::Unsupported)
    }
    fn skip(_: &HostScope, _: &OrderedObservation, _: &ObservationMetadata<'_, '_>) -> Result<Normalization, AdapterError> {
        Err(AdapterError::Unsupported)
    }
    fn answer(_: DecisionKind, _: &Value, _: &Decision) -> Result<WireDecision, AdapterError> {
        Err(AdapterError::Unsupported)
    }
}
