// implements: antigravity
//! Antigravity through the shared host transport: the daemon side of `alondra-antigravity-host`,
//! which drives `agy acp`, and the translation of its ACP session.
mod agent;
mod context;
mod decisions;
mod effort;
mod normalizer;
mod session_worktrees;

#[cfg(test)]
mod conformance_tests;
#[cfg(all(test, any(feature = "host_fixture", feature = "host_model")))]
#[path = "host_contract/antigravity_tests.rs"]
mod host_contract;

pub use agent::{Antigravity, capabilities, wire};
pub use alondra_provider_host::{EndedJournal, Execution, Found, HostOwner, Retained, conversation_session};
pub use context::{SessionFailure, account_refusal, failure_message, native_message, session_failure, signed_out};
pub use decisions::{chosen_option, is_question};
pub use effort::{LevelRefused, effort_of, level_for};
pub use normalizer::blocked_policy;
pub use session_worktrees::NoSessionWorktrees;

pub type AntigravityWorker = alondra_provider_host::HostWorker<Antigravity>;

/// Whether the host observed the end of its `agy acp`: its exit, or the transport failure after
/// which the host ends it.
pub fn native_exited(observation: &alondra_provider_contract::OrderedObservation) -> bool {
    alondra_provider_host::native_exited::<Antigravity>(observation)
}
