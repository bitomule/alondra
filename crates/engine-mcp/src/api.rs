// implements: mcp-sign-in/server-names
//! The MCP servers as the server asks for them, through the part `McpApi` of `DomainApi`. What
//! each server is, and how it is deleted, comes from the port `McpServers` of the agent's provider.
use crate::sdk_backend::SdkOf as _;
use alondra_core::options::ProjectEntry;
use alondra_domain_model::{DomainError, McpNodeReading, TaskId};
use alondra_engine_ports::Runtime;
use alondra_engine_ports::domain_api::{McpApi, Pending};
use alondra_engine_ports::mcp::{McpProbes, Opened, Refused, Target};
use std::path::PathBuf;
use std::sync::Arc;

pub struct Api;

impl McpApi for Api {
    fn connect<'a>(&'a self, runtime: &'a dyn Runtime, target: &'a Target) -> Pending<'a, Result<Opened, DomainError>> {
        Box::pin(crate::mcp_waits::connect(runtime, target))
    }

    fn give_back<'a>(&'a self, runtime: Arc<dyn Runtime>, target: &'a Target, address: String) -> Pending<'a, Result<(), DomainError>> {
        Box::pin(crate::mcp_waits::give_back(runtime, target, address))
    }

    fn learn<'a>(&'a self, runtime: &'a dyn Runtime, task: &'a TaskId, server: &'a str) -> Pending<'a, ()> {
        Box::pin(crate::mcp_waits::learn(runtime, task, server))
    }

    fn reconnect(&self, runtime: &dyn Runtime, target: &Target) -> Result<usize, DomainError> {
        crate::mcp_waits::reconnect(runtime, target)
    }

    fn sign_out(&self, runtime: &dyn Runtime, target: &Target) -> Result<String, DomainError> {
        crate::mcp_waits::sign_out(runtime, target)
    }

    fn check(&self, runtime: &dyn Runtime, probes: Arc<McpProbes>, project: String, directory: PathBuf, done: Box<dyn FnOnce() + Send>) -> bool {
        let (Some((backend, _)), Ok(hosts), Some(servers)) =
            (runtime.sdk(), alondra_engine_ports::agent_host::of(runtime.ports()), alondra_engine_ports::mcp::servers_of(runtime.ports()))
        else {
            return false;
        };
        crate::mcp_probe::check(probes, hosts, servers, backend.clone(), project, directory, done)
    }

    fn remove(&self, runtime: &dyn Runtime, nodes: &[McpNodeReading], probes: &McpProbes, projects: &[ProjectEntry], subject: &str)
        -> Result<String, (Option<String>, Refused)> {
        let (Some((backend, _)), Ok(hosts), Some(servers)) =
            (runtime.sdk(), alondra_engine_ports::agent_host::of(runtime.ports()), alondra_engine_ports::mcp::servers_of(runtime.ports()))
        else {
            return Err((None, Refused::Gone));
        };
        crate::mcp_remove::remove(&*servers, nodes, probes, projects, &*hosts, backend, subject)
    }
}
