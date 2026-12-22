#![forbid(unsafe_code)]
//! Claude through the shared host transport: what its Agent SDK host runs and declares, and the
//! translation of Claude's messages and decisions.
mod agent;
mod context;
mod decision;
mod mcp;
mod normalizer;
mod said;
mod session_worktrees;

pub use agent::{Claude, capabilities, wire};
pub use alondra_provider_host::{
    EndedJournal, Execution, Found, HostEvent, HostOwner, McpServer, OrchestratorExecution, OrchestratorLane, OrchestratorProfile, PendingHostEvent,
    Retained, answered_by_event, answered_control, conversation_session,
};
pub use context::{context_event, sdk_message};
pub use mcp::{CONNECTORS_PAGE, ClaudeMcpServers, mcp_traits};
pub use normalizer::background_left;
pub use session_worktrees::SubagentNotes;

/// Opaque technical worker. The application owns SQL, policy and publication.
/// Configuration alone creates no host, SDK query or native process.
/// ```
/// use alondra_provider_claude::ClaudeWorker;
/// let _ = ClaudeWorker::configured;
/// ```
/// The technical facade has no connection-owning constructor:
/// ```compile_fail,E0599
/// use alondra_provider_claude::ClaudeWorker;
/// let _ = ClaudeWorker::open;
/// ```
/// Submission requires actual SQL commit evidence:
/// ```
/// use alondra_provider_claude::ClaudeWorker;
/// use alondra_store::{CommittedCommand, CommittedControl};
/// fn submit(worker: &mut ClaudeWorker, value: &CommittedCommand) { let _ = worker.submit(value); }
/// fn control(worker: &mut ClaudeWorker, value: &CommittedControl) { let _ = worker.submit_control(value); }
/// ```
pub type ClaudeWorker = alondra_provider_host::HostWorker<Claude>;
pub type BatchHost<O> = alondra_provider_host::BatchHost<Claude, O>;
pub type Batches = alondra_provider_host::Batches<Claude>;

/// Whether the host observed the exit of its Claude. The host outlives it with no session left to
/// run, so its owner ends the host as one that ended with its Claude.
pub fn native_exited(observation: &alondra_provider_contract::OrderedObservation) -> bool {
    alondra_provider_host::native_exited::<Claude>(observation)
}

#[cfg(test)]
#[path = "../../test_support.rs"]
mod test_support;
#[cfg(test)]
#[path = "../../agent-application/tests/support/controller.rs"]
mod fixture_controller;
#[cfg(test)]
mod controller_tests;
#[cfg(test)]
mod conformance_tests;
#[cfg(all(test, feature = "sdk_fixture"))]
mod sdk_tests;
#[cfg(all(test, any(feature = "sdk_fixture", feature = "host_model")))]
mod host_cases_tests;
