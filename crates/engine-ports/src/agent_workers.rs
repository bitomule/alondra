//! The port through which the engine runs a task's agent on its provider: each provider's adapter
//! configures the worker that talks to its host and reads what its host writes. The engine asks
//! the registry for the provider a binding names and never sees which crate answers.
use crate::agent_host::{AgentHost, EndedHost, HostStop, VerifiedArtifact};
use alondra_agent_application::{InputMetadata, ObservationNormalizer};
pub use alondra_core::accounts::Provider;
use alondra_foundation::CommandId;
use alondra_foundation::clock::Bell;
use alondra_provider_contract::{AdapterError, Capability, DecisionKind, DecisionResponse, Handoff, HandoffProof, OrderedObservation, PreparedCommand, ProviderBinding, SessionRef};
use alondra_store::{AdapterState, CommittedCommand, CommittedControl, CommittedObservation, ControlAttempt, DispatchAttempt, OwnerGrant};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, PoisonError, RwLock};
use std::time::Duration;

/// Configuration carries no dispatch or process-launch authority.
pub struct WorkerConfiguration {
    pub artifact: VerifiedArtifact,
    pub state_directory: PathBuf,
    pub host_environment: BTreeMap<String, String>,
    pub native_executable: PathBuf,
    pub native_directory: PathBuf,
    pub native_environment: BTreeMap<String, String>,
    pub profile_id: String,
    pub account_id: String,
    pub host_release: String,
    pub io_timeout: Duration,
    /// A Seatbelt profile the whole host runs under, the native process included.
    pub confinement: Option<PathBuf>,
    /// Starts, adopts and reclaims the host process; a scenario swaps it.
    pub hosts: Arc<dyn AgentHost>,
    /// What a task's native agent loads besides the user's own settings, skills, plugins and MCP.
    pub worker: Option<WorkerProfile>,
}

/// Alondra's plugin directories and launch settings for a task's native agent, which loads them
/// on top of every setting source of the user's default profile.
#[derive(Clone, Debug, serde::Serialize)]
pub struct WorkerProfile {
    pub plugins: Vec<PathBuf>,
    pub settings: serde_json::Map<String, serde_json::Value>,
    /// The model, effort and denied tools the task was launched with; absent, the provider's own
    /// defaults apply.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub disallowed_tools: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub handoff_context: Option<String>,
}

/// The last durable receipt the ended host kept for a command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Retained {
    /// The input reached the native session (or the decision was applied).
    Offered,
    /// Refused before anything was offered.
    Refused,
    /// The host took the command and may have acted on it: its outcome is unknown.
    AdmittedOnly,
    /// The host never took the command: nothing of it reached the native session.
    Absent,
}

/// One unacknowledged event of the ended host, with its exact payload bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RetainedEvent {
    pub cursor: u64,
    pub payload: Vec<u8>,
}

/// What the journal of a host that ended proves.
pub trait EndedJournal: Send {
    fn events(&self) -> Vec<RetainedEvent>;
    fn retained(&self, command: &[u8]) -> Result<Retained, AdapterError>;
    fn last_cursor(&self) -> u64;
}

/// What a worker finds where its host ran.
pub enum Found {
    /// A host still runs: adopt it.
    Live,
    /// No host runs any more: what its journal proves, for a relaunch.
    Ended(Box<dyn EndedJournal>),
}

/// Kernel-backed native availability, independent of the host's control socket. A replacement
/// opens its native process lazily, so absence before its first input is not a failure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NativeLiveness {
    NotStarted,
    Alive(alondra_process_group::Member),
    Lost,
}

pub use alondra_domain_model::StartupCause;

/// How a host ended and the last thing it wrote on its error output.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostExit {
    pub how: String,
    pub errors: String,
    /// The exit status, when the host exited.
    pub code: Option<i32>,
    /// The signal that ended the host, when one did.
    pub signal: Option<i32>,
}
impl HostExit {
    pub fn of(status: std::process::ExitStatus, errors: &[u8]) -> Self {
        use std::os::unix::process::ExitStatusExt as _;
        let how = match (status.code(), status.signal()) {
            (Some(code), _) => format!("exited with code {code}"),
            (None, Some(signal)) => format!("was ended by signal {signal}"),
            (None, None) => "ended".to_owned(),
        };
        Self { how, errors: String::from_utf8_lossy(errors).trim().to_owned(), code: status.code(), signal: status.signal() }
    }

    /// How the host ended, as the cause of a session that did not open when its provider gave none.
    pub fn cause(&self) -> Option<alondra_domain_model::StartupCause> {
        match (self.code, self.signal) {
            (Some(code), _) => Some(alondra_domain_model::StartupCause::ExitStatus { code }),
            (None, Some(signal)) => Some(alondra_domain_model::StartupCause::Signal { signal }),
            (None, None) => None,
        }
    }
}

/// The worker of one execution: it owns the connection to its host.
pub trait AgentWorker: Send {
    fn state_directory(&self) -> &Path;
    fn binding(&self) -> &ProviderBinding;
    fn owner_generation(&self) -> Result<u64, AdapterError>;
    fn install_owner(&mut self, grant: OwnerGrant, state: AdapterState) -> Result<(), AdapterError>;
    fn adopt_owner(&mut self, grant: OwnerGrant, state: AdapterState) -> Result<(), AdapterError>;
    fn find_host(&mut self, grant: &OwnerGrant, state: &AdapterState) -> Result<Found, AdapterError>;
    fn take_ended(&mut self) -> Option<EndedHost>;
    #[allow(clippy::too_many_arguments)]
    fn relaunch(&mut self, grant: OwnerGrant, state: AdapterState, base: u64, resume: bool, opens_on_control: bool, environment: BTreeMap<String, String>) -> Result<(), AdapterError>;
    fn reconcile(&mut self, command: &[u8]) -> Result<Handoff, AdapterError>;
    fn archived_handoffs(&self, grant: &OwnerGrant, state: &AdapterState, commands: &[&[u8]]) -> Result<Vec<HandoffProof>, AdapterError>;
    fn ended_handoffs(&self, grant: &OwnerGrant, state: &AdapterState, commands: &[&[u8]]) -> Result<Vec<HandoffProof>, AdapterError>;
    /// Resumes the native session `session`; a provider that cannot refuses it as unsupported.
    fn continue_session(&mut self, session: &str) -> Result<(), AdapterError>;
    fn stage_input(&mut self, metadata: InputMetadata<'_, '_>) -> Result<(), AdapterError>;
    fn prepare(&mut self, attempt: &DispatchAttempt, metadata: InputMetadata<'_, '_>) -> Result<PreparedCommand, AdapterError>;
    fn submit(&mut self, command: &CommittedCommand) -> Result<Handoff, AdapterError>;
    /// Forgets a dispatch it prepared and will not submit.
    fn discard_prepared(&mut self);
    fn stopper(&self) -> Option<HostStop>;
    fn retired_host(&mut self) -> Option<PathBuf>;
    fn host_group(&self) -> Option<i32>;
    fn supports_plan_supersession(&self) -> bool;
    /// Asks the host to report its session's state, under the command id `request`. Whether it
    /// was asked: a host that does not report its state never is.
    fn request_state(&mut self, _request: &str) -> Result<bool, AdapterError> {
        Ok(false)
    }
    fn runs_another_release(&self) -> bool;
    fn host_exited(&mut self) -> bool;
    /// How the host this worker launched ended, once it was stopped; `None` while it has not, or
    /// for a worker that cannot tell.
    fn host_exit(&self) -> Option<HostExit> {
        None
    }
    /// Whether the native process runs, for a provider whose native runs as a process of its own;
    /// `None` for one whose native lives inside its host.
    fn native_liveness(&mut self) -> Result<Option<NativeLiveness>, AdapterError>;
    /// Whether the provider's native runs as a process of its own that the host watches, which the
    /// host outlives, rather than inside the host.
    fn watches_native(&self) -> bool;
    fn prepare_control(&mut self, attempt: &ControlAttempt) -> Result<PreparedCommand, AdapterError>;
    fn submit_control(&mut self, command: &CommittedControl) -> Result<Handoff, AdapterError>;
    fn stop(&mut self) -> Result<(), AdapterError>;
    fn poll(&mut self) -> Result<Option<OrderedObservation>, AdapterError>;
    fn readable(&self, timeout: Duration) -> Result<bool, AdapterError>;
    fn readable_unless_rung(&self, timeout: Duration, bell: &Bell) -> Result<bool, AdapterError>;
    fn normalizer(&self) -> &dyn ObservationNormalizer;
    fn acknowledge(&mut self, observation: &CommittedObservation) -> Result<(), AdapterError>;
}

/// What a provider is asked to prove before a new native process resumes `session`, which a host
/// that ended left on `account`, in `directory`.
pub struct RecoveryRequest<'a> {
    pub session: &'a SessionRef,
    pub account: &'a str,
    pub directory: &'a Path,
    /// The folder of Alondra's hosts on that account.
    pub state_root: &'a Path,
    pub native_environment: &'a BTreeMap<String, String>,
    /// The native account the session ran on kept a proof that it was an account the provider
    /// manages, not a key.
    pub managed_identity: bool,
    /// The provider's own history of the session must still be there.
    pub require_history: bool,
    /// The native executable a new process would run, located only when the proof needs it.
    pub native_executable: &'a dyn Fn() -> Result<PathBuf, String>,
    pub accounts: &'a dyn crate::accounts::Accounts,
}

/// Why a session cannot be resumed. `Gone`: the provider's own store answered that the saved
/// conversation is no longer there, so no new process could ever resume it. `Unproven`: anything
/// else, the check itself failing included, which says nothing of whether it is there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unrecoverable {
    Gone(String),
    Unproven(String),
}

impl Unrecoverable {
    pub fn gone(&self) -> bool { matches!(self, Self::Gone(_)) }
    pub fn into_reason(self) -> String { match self { Self::Gone(why) | Self::Unproven(why) => why } }
}

impl std::fmt::Display for Unrecoverable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self { Self::Gone(why) | Self::Unproven(why) => f.write_str(why) }
    }
}

impl From<String> for Unrecoverable {
    fn from(why: String) -> Self { Self::Unproven(why) }
}

/// One provider: how its workers are configured and how its host's frames and records read.
pub trait AgentProvider: Send + Sync {
    fn provider(&self) -> Provider;
    /// What the provider's sessions can do and the domain may ask of them: the same for every
    /// execution of the provider, also one an earlier release admitted.
    fn capabilities(&self) -> BTreeSet<Capability>;
    /// The driver its bindings name.
    fn driver(&self) -> &'static str;
    /// The word its hosts' instances carry after the host's name; `None` for the instances hosts
    /// were named before a second provider existed, which a running host is still found by.
    fn instance_tag(&self) -> Option<&'static str>;
    /// Why a new native process cannot resume the session `request` names, or nothing when the
    /// provider holds what it needs to: with `require_history`, proof that its saved conversation
    /// is still there. `Gone` only when the provider's own store answered that it is not.
    fn recovery_evidence(&self, request: &RecoveryRequest<'_>) -> Result<(), Unrecoverable>;
    /// The log line of a step in the life of the native session that a host event shows: the
    /// session it runs, once per session, which it notes in `session`, an API error with the
    /// provider's own words, or the end of a turn. A provider whose events never show its session
    /// leaves `session` empty.
    fn native_said(&self, observation: &OrderedObservation, session: &mut Option<String>) -> Option<String>;
    /// Whether a decision of `kind` the provider asks outlives the native process that asked it,
    /// as its normalizer declares it on each request.
    fn decision_response(&self, kind: DecisionKind) -> DecisionResponse;
    fn configured(&self, binding: ProviderBinding, configuration: WorkerConfiguration) -> Result<Box<dyn AgentWorker>, AdapterError>;
    /// The native session a conversation's metadata records.
    fn conversation_session(&self, metadata: &[u8]) -> Option<String>;
    /// The command id of a recorded control the host answers with an event of its own.
    fn answered_by_event(&self, command: &[u8]) -> Option<CommandId>;
    /// The control a host event answers, when it is the result of one.
    fn answered_control(&self, observation: &OrderedObservation) -> Option<CommandId>;
    /// Whether the host observed the end of its native process.
    fn native_exited(&self, observation: &OrderedObservation) -> bool;
    /// The background work a checkpoint says the native session left running.
    fn background_left(&self, checkpoint: &[u8]) -> Vec<String>;
    /// The Agent SDK message a host event carries, for a provider whose host runs the Agent SDK.
    fn sdk_message(&self, observation: &OrderedObservation) -> Option<serde_json::Value>;
    /// The native message the live view reads in place of the host's frame, for a provider whose
    /// frames only its adapter reads.
    fn native_message(&self, observation: &OrderedObservation) -> Option<serde_json::Value>;
    /// What a host event says about the size of the root conversation, for a provider whose
    /// events say it on their own; one whose size its live view reads in order says none.
    fn context_event(&self, observation: &OrderedObservation) -> Option<alondra_provider_contract::ContextEvent>;
    /// What the live view of a session adopted from `checkpoint` follows, for a provider whose
    /// checkpoint keeps it.
    fn live_scope(&self, checkpoint: &[u8]) -> Option<alondra_provider_contract::LiveScope>;
    /// Whether the native refused its input because it is signed out.
    fn signed_out(&self, observation: &OrderedObservation) -> bool;
    /// Why the native session ended without being asked to, as its host said it.
    fn session_failure(&self, observation: &OrderedObservation) -> Option<String>;
    /// Why, as the provider said in `observation`, its session did not open: Claude's startup
    /// failure reason, or the JSON-RPC error code agy or Codex answered the resume with.
    fn startup_cause(&self, _observation: &OrderedObservation) -> Option<alondra_domain_model::StartupCause> { None }
    /// Whether `observation` says the native session opened, for a provider whose host announces it
    /// (Codex, agy). Claude's opens when it says something (`native_said`).
    fn session_opened(&self, _observation: &OrderedObservation) -> bool { false }
    /// How the native process ended, when `observation` says it did.
    fn native_exit(&self, _observation: &OrderedObservation) -> Option<alondra_domain_model::StartupCause> { None }
    /// A refusal of the account before the provider took the input.
    fn account_refusal(&self, observation: &OrderedObservation) -> Option<&'static str>;
    /// The policy a checkpoint says blocked the session.
    fn blocked_policy(&self, checkpoint: &[u8]) -> Option<String>;
    /// Why a node cannot start with `effort` on a model whose catalog offers the efforts
    /// `offered`; none when it can, or when the provider leaves the effort to its native.
    fn refused_effort(&self, _effort: &str, _offered: &[String]) -> Option<String> { None }
    /// Whether its host keeps the task's handoff and puts it before the next input only when the
    /// native no longer holds the node's session.
    fn hands_off_a_forgotten_session(&self) -> bool { false }
    /// Whether `recovery_evidence` answers, before a host resumes a session, that the provider no
    /// longer holds its conversation. Claude's is read from its transcript by the launch check.
    fn says_whether_it_keeps_a_conversation(&self) -> bool { false }
}

/// Every provider the root wired, by the provider it is.
#[derive(Default)]
pub struct AgentProviders(RwLock<BTreeMap<Provider, Arc<dyn AgentProvider>>>);

impl AgentProviders {
    /// Adds `provider` to the registry's providers, in place of any of the same provider.
    pub fn add(registry: &crate::Registry, provider: Arc<dyn AgentProvider>) {
        let providers = registry.port::<AgentProviders>().unwrap_or_else(|| {
            let providers = Arc::new(AgentProviders::default());
            registry.provide::<AgentProviders>(providers.clone());
            providers
        });
        providers.0.write().unwrap_or_else(PoisonError::into_inner).insert(provider.provider(), provider);
    }

    /// The providers no adapter was wired for.
    pub fn missing(&self) -> Vec<Provider> {
        let wired = self.0.read().unwrap_or_else(PoisonError::into_inner);
        Provider::ALL.into_iter().filter(|provider| !wired.contains_key(provider)).collect()
    }
}

/// The registry's adapter of `provider`, or an error naming it when none was wired.
pub fn of(registry: &crate::Registry, provider: Provider) -> std::io::Result<Arc<dyn AgentProvider>> {
    registry.port::<AgentProviders>()
        .and_then(|providers| providers.0.read().unwrap_or_else(PoisonError::into_inner).get(&provider).cloned())
        .ok_or_else(|| std::io::Error::other(format!("no provider for {} is wired", provider.display_name())))
}

/// The registry's adapter of the provider `binding` names.
pub fn of_binding(registry: &crate::Registry, binding: &ProviderBinding) -> std::io::Result<Arc<dyn AgentProvider>> {
    let provider = Provider::from_driver(binding.driver()).ok_or_else(|| std::io::Error::other(format!("no provider drives {}", binding.driver())))?;
    of(registry, provider)
}

#[cfg(test)]
#[path = "agent_workers_tests.rs"]
mod tests;
