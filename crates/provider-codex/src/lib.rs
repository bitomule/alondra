//! Codex through the shared host transport: what its host is, and the translation of its native
//! app-server session.
mod agent;
mod context;
mod decision;
mod failure;
mod normalizer;
mod recovery;
mod session_worktrees;

#[cfg(test)]
#[path = "../../test_support.rs"]
mod test_support;
#[cfg(test)]
mod conformance_tests;
#[cfg(test)]
mod failure_tests;
#[cfg(all(test, any(feature = "host_fixture", feature = "host_model")))]
mod host_cases_tests;

pub use agent::{Codex, capabilities, wire};
pub use alondra_provider_host::{
    EndedJournal, Execution, Found, HostEvent, HostOwner, McpServer, OrchestratorExecution, OrchestratorLane, OrchestratorProfile, PendingHostEvent,
    Retained, answered_by_event, answered_control, conversation_session,
};
pub use context::{SessionFailure, native_message, account_refusal, session_failure};
pub use failure::{classify_failure, provider_failure};
pub use normalizer::{background_left,live_scope,blocked_policy};
pub use session_worktrees::NoSessionWorktrees;

pub type CodexWorker = alondra_provider_host::HostWorker<Codex>;
pub type BatchHost<O> = alondra_provider_host::BatchHost<Codex, O>;
pub type Batches = alondra_provider_host::Batches<Codex>;

/// Whether the host observed the end of its Codex: its exit, or the transport failure after which
/// the host ends it.
pub fn native_exited(observation: &alondra_provider_contract::OrderedObservation) -> bool {
    alondra_provider_host::native_exited::<Codex>(observation)
}
