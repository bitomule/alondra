#![forbid(unsafe_code)]
//! The durable transport between the daemon and a provider's host: launch, adoption, ownership,
//! commands, receipts and the host's journal. It is the same for every provider; each provider's
//! adapter gives it only what its host is and the translation of its native session
//! (`NativeProvider`).
//!
//! Terminal observations still require the real Task/card application transaction;
//! the controller deliberately leaves those observations unacknowledged.
mod adapter;
mod agent;
mod batch;
mod ended;
mod provider;
mod records;
mod wire;

pub use adapter::{Found, HostAdapter, HostWorker, answered_by_event, answered_control, host_event, native_exited, respond_action};
pub use alondra_agent_protocol::{Execution, OrchestratorExecution, OrchestratorLane};
pub use batch::{BatchHost, Batches, DiagnosticSource, HostEvent, McpServer, OrchestratorProfile, PendingHostEvent};
pub use ended::{EndedJournal, Retained};
pub use provider::{HostNormalizer, HostScope, HostSpec, NativeProvider};
pub use records::{InputRecord, SessionRecord, conversation_session};
pub use wire::HostOwner;

#[cfg(test)]
use alondra_agent_protocol as archive_protocol;
#[cfg(test)]
mod archive_tests;
#[cfg(test)]
#[path = "../../test_support.rs"]
mod test_support;
