//! Checks the MCP servers of a project no node runs in. The Agent SDK host starts Claude in the
//! project and only asks it how its servers are: no message reaches Claude, so the model is never
//! called, and Claude keeps no session of it. Each check is the user's: nothing checks on its own.
use crate::sdk_backend::SdkBackend;
use alondra_domain_model::{McpServerState, McpStatus};
use alondra_view_model::LiveMcpProbe;
use alondra_engine_ports::agent_host::{AgentHost, ProbeRun};
use std::path::Path;
use alondra_foundation::outside::Command;
use std::time::Duration;

/// The host's flag for a check (`agent-host/probe.ts`).
const FLAG: &str = "--mcp-probe";
/// Claude starts, connects its servers and answers well within this.
const DEADLINE: Duration = Duration::from_secs(60);
const MAX_OUTPUT: usize = 512 * 1024;

pub use alondra_engine_ports::mcp::McpProbes;
use alondra_engine_ports::mcp::McpServers;

/// What the host wrote: the servers, each read as the agent's provider says, or why it could not
/// list them.
fn parse(servers_of: &dyn McpServers, output: &str) -> Result<Vec<McpServerState>, String> {
    let value: serde_json::Value = serde_json::from_str(output.lines().next().unwrap_or_default())
        .map_err(|_| "Claude gave no answer".to_owned())?;
    if let Some(error) = value["error"].as_str() {
        return Err(error.chars().take(240).collect());
    }
    let servers = value["servers"].as_array().ok_or_else(|| "Claude gave no answer".to_owned())?;
    let text = |server: &serde_json::Value, field: &str| server[field].as_str().map(str::to_owned);
    Ok(servers.iter().filter_map(|server| {
        let status = server["status"].as_str()?;
        let (source, transport) = (text(server, "source"), text(server, "transport"));
        Some(McpServerState {
            name: text(server, "name")?,
            status: McpStatus::of(status),
            error: text(server, "error"),
            traits: servers_of.traits(source.as_deref(), transport.as_deref(), status),
            source,
            transport,
            url: text(server, "url"),
        })
    }).take(alondra_domain_model::MAX_MCP_SERVERS).collect())
}

/// Starts the host in `directory` as a check and reads what it answers, within `DEADLINE`.
fn run(hosts: &dyn AgentHost, servers: &dyn McpServers, backend: &SdkBackend, directory: &Path) -> Result<Vec<McpServerState>, String> {
    let backend = backend.for_start(hosts).map_err(|error| error.to_string())?;
    let mut command = match &backend.confinement {
        Some(profile) => {
            let mut command = Command::new("/usr/bin/sandbox-exec");
            command.arg("-f").arg(profile).arg(&backend.node);
            command
        }
        None => Command::new(&backend.node),
    };
    command.arg(&backend.host).arg(FLAG).current_dir(directory).env_clear().envs(&backend.host_environment);
    let config = serde_json::json!({"executable": backend.native, "cwd": directory, "env": backend.native_environment});
    let output = match hosts.run(ProbeRun { command, input: config.to_string().into_bytes(), timeout: Some(DEADLINE) }) {
        Ok(output) => output,
        Err(error) if error.kind() == std::io::ErrorKind::TimedOut => return Err(format!("Claude did not answer within {} s", DEADLINE.as_secs())),
        Err(error) => return Err(format!("could not start the Agent SDK host: {error}")),
    };
    let answered = &output.stdout[..output.stdout.len().min(MAX_OUTPUT)];
    parse(servers, &String::from_utf8_lossy(answered))
}

/// Checks `directory`, the project `project`, in the background; false when it is already being
/// checked. `done` runs once the result is in `probes`.
pub fn check(
    probes: std::sync::Arc<McpProbes>,
    hosts: std::sync::Arc<dyn AgentHost>,
    servers: std::sync::Arc<dyn McpServers>,
    backend: SdkBackend,
    project: String,
    directory: std::path::PathBuf,
    done: impl FnOnce() + Send + 'static,
) -> bool {
    if !probes.begin(&project) {
        return false;
    }
    alondra_core::clock::spawn_thread(move || {
        let at = crate::log::local_iso(alondra_core::now_millis().div_euclid(1000) as libc::time_t, 0);
        let probe = match run(&*hosts, &*servers, &backend, &directory) {
            Ok(servers) => LiveMcpProbe::Checked { at, servers },
            Err(error) => {
                log!("could not check the MCP servers of {project}: {error}");
                LiveMcpProbe::Failed { at, error }
            }
        };
        probes.finish(&project, probe);
        done();
    });
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_host_s_answer_is_the_servers_or_why_not() {
        let servers = parse(&alondra_provider_claude::ClaudeMcpServers, r#"{"servers":[{"name":"linear","status":"needs-auth","transport":"http","url":"https://mcp.linear.app/mcp"},{"name":"files","status":"a-later-status"},{"status":"connected"}]}"#).unwrap();
        assert_eq!(servers.iter().map(|server| (server.name.as_str(), server.status)).collect::<Vec<_>>(),
            [("linear", McpStatus::NeedsAuth), ("files", McpStatus::Unknown)], "a server without a name is left out");
        assert_eq!(servers[0].url.as_deref(), Some("https://mcp.linear.app/mcp"));
        assert_eq!(parse(&alondra_provider_claude::ClaudeMcpServers, r#"{"error":"Claude Code is not installed"}"#), Err("Claude Code is not installed".into()));
        assert_eq!(parse(&alondra_provider_claude::ClaudeMcpServers, ""), Err("Claude gave no answer".into()));
    }

    /// A provider that reads every server as one of the user's account it does not delete.
    struct Connectors;

    impl McpServers for Connectors {
        fn traits(&self, _: Option<&str>, _: Option<&str>, _: &str) -> alondra_foundation::McpTraits {
            alondra_foundation::McpTraits { origin: alondra_foundation::McpOrigin::Connector, remove: false, ..Default::default() }
        }

        fn remove_arguments(&self, _: &str, _: alondra_foundation::McpTraits) -> Option<Vec<String>> {
            None
        }

        fn still_configured(&self, _: Option<&Path>, _: &Path, _: &str, _: alondra_foundation::McpTraits, _: &Path) -> Option<bool> {
            None
        }
    }

    // What a listed server is comes from the provider of the agent that listed it.
    #[test]
    fn a_listed_server_reads_as_its_provider_says() {
        let servers = parse(&Connectors, r#"{"servers":[{"name":"linear","status":"needs-auth","source":"user","transport":"http"}]}"#).unwrap();
        assert_eq!(servers[0].traits, Connectors.traits(None, None, ""));
    }
}
