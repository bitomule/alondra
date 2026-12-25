// implements: task-screens
//! The engine's live view of each node: what its Agent SDK, Codex or Antigravity host observes
//! (the call it runs, what it said last, its subagents, workflows and task list), and what each SDK
//! task measured of its conversation. Nothing here moves a node's state, which the domain alone
//! decides. It sits on the kernel's port and names no other engine subsystem; the engine asks for it
//! through the port `LiveReports`, which `wire` gives the registry.

#[cfg(test)]
#[path = "../../test_support.rs"]
pub mod test_support;

#[macro_use]
extern crate alondra_foundation;

use alondra_daemon_support::{hook_text, locks};
use alondra_engine_kernel_api::{domain_runtime, extension, metrics_capture};

pub mod antigravity_live;
pub mod codex_live;
pub mod contexts;
pub mod node_reports;
pub mod port;
pub mod sdk_live;

pub use alondra_engine_ports::node_work;

/// Gives the registry the live reports.
pub fn wire(registry: &alondra_engine_ports::Registry) {
    registry.provide::<dyn alondra_engine_ports::node_reports::LiveReports>(std::sync::Arc::new(port::Port));
}
