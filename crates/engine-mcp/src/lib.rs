//! The engine's MCP servers: what a node waits for while a server signs in, the sign-in's return,
//! and the checks and deletions the user asks for on the MCP servers screen. It sits on
//! `engine-kernel` and names no other engine subsystem; the server asks for it through the part
//! `McpApi` of `DomainApi`, which `wire` gives the registry.

#[cfg(test)]
#[path = "../../test_support.rs"]
pub mod test_support;

#[macro_use]
extern crate alondra_foundation;

use alondra_daemon_support::{locks, log};
use alondra_engine_kernel_api::{extension, sdk_backend};
#[cfg(not(test))]
use alondra_engine_kernel_api::{domain_runtime, domain_store};
#[cfg(test)]
use alondra_engine_kernel::{domain_runtime, domain_store};

pub mod api;
pub mod mcp_probe;
pub mod mcp_remove;
pub mod mcp_sign_in;
pub mod mcp_waits;

/// Gives the registry the MCP servers the server asks for.
pub fn wire(registry: &alondra_engine_ports::Registry) {
    registry.provide::<dyn alondra_engine_ports::domain_api::McpApi>(std::sync::Arc::new(api::Api));
}
