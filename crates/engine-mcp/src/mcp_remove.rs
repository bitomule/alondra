//! Deletes an MCP server from the agent's settings, as the user asked on the MCP servers screen.
//! The provider says which servers are in the user's own settings and how they are deleted;
//! Alondra runs that in the project's folder and touches no configuration file itself. A server a
//! repository, a plugin, the user's account or their organization configures is refused: it is
//! deleted there. Nodes that had it loaded keep it until their agent starts again, and the screen
//! stops listing it for them meanwhile.
use alondra_core::clock;
use crate::mcp_probe::McpProbes;
use crate::sdk_backend::SdkBackend;
use alondra_engine_ports::agent_host::AgentHost;
use alondra_engine_ports::mcp::McpServers;
use alondra_domain_model::{McpNodeReading, McpServerKey, McpServerState};
use alondra_core::options::ProjectEntry;
use alondra_view_model::mcp::project_target;
use alondra_view_model::{LiveMcpProbe, LiveMcpRemoval};
use alondra_foundation::{McpOrigin, McpTraits};
use std::collections::BTreeMap;
use std::io::Read;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

/// Claude reads and writes its settings well within this.
const DEADLINE: Duration = Duration::from_secs(30);
const MAX_OUTPUT: u64 = 64 * 1024;

/// What deleting a server the screen names takes.
#[derive(Clone, Debug, PartialEq)]
pub struct Removal {
    pub key: McpServerKey,
    pub traits: McpTraits,
    pub arguments: Vec<String>,
    /// The project whose own settings hold it; none for the user's settings of every project.
    pub project: Option<ProjectEntry>,
    /// Each node that has it loaded now, by agent, with its execution.
    pub loaded: BTreeMap<String, u64>,
}

pub use alondra_engine_ports::mcp::Refused;

/// The server `subject` names (its target, and its project's after a dot) as the open tasks'
/// `nodes` and the checks report it, and what deleting it takes. `Err` carries the server's name
/// when it is known.
pub fn resolve(
    servers: &dyn McpServers,
    nodes: &[McpNodeReading],
    probes: &BTreeMap<String, LiveMcpProbe>,
    projects: &[ProjectEntry],
    subject: &str,
) -> Result<(String, Removal), (Option<String>, Refused)> {
    let (target, project) = match subject.split_once('.') {
        Some((target, project)) => (target, Some(project)),
        None => (subject, None),
    };
    let probed = probes.values().flat_map(|probe| match probe {
        LiveMcpProbe::Checked { servers, .. } => servers.as_slice(),
        _ => &[],
    });
    let named: Vec<&McpServerState> = nodes.iter().flat_map(|node| &node.servers).chain(probed)
        .filter(|server| McpServerKey::of(server).target() == target).collect();
    let Some(first) = named.first() else { return Err((None, Refused::Gone)) };
    let name = first.name.clone();
    let Some(server) = named.iter().find(|server| server.traits.remove) else {
        return Err((Some(name), Refused::Kept(first.traits.origin)));
    };
    let project = match (server.traits.origin, project) {
        (McpOrigin::UserSettings, _) => None,
        (McpOrigin::LocalSettings, Some(project)) => match projects.iter().find(|entry| project_target(&entry.name) == project) {
            Some(entry) => Some(entry.clone()),
            None => return Err((Some(name), Refused::Gone)),
        },
        _ => return Err((Some(name), Refused::Gone)),
    };
    let Some(arguments) = servers.remove_arguments(&server.name, server.traits) else {
        return Err((Some(name), Refused::Kept(server.traits.origin)));
    };
    let key = McpServerKey::of(server);
    let loaded = nodes.iter()
        .filter(|node| node.servers.iter().any(|reported| key.names(reported) && reported.traits.origin == server.traits.origin))
        .map(|node| (node.agent.0.clone(), node.generation))
        .collect();
    Ok((name, Removal { key, traits: server.traits, arguments, project, loaded }))
}

/// Runs the provider's deletion in `directory` with the native agent the nodes run, within
/// `DEADLINE`. When Claude fails, the server counts as deleted only if its settings, read again,
/// no longer have it.
pub fn run(hosts: &dyn AgentHost, servers: &dyn McpServers, backend: &SdkBackend, removal: &Removal, directory: &Path) -> Result<(), String> {
    let backend = backend.for_start(hosts).map_err(|error| error.to_string())?;
    let mut command = match &backend.confinement {
        Some(profile) => {
            let mut command = Command::new("/usr/bin/sandbox-exec");
            command.arg("-f").arg(profile).arg(&backend.native);
            command
        }
        None => Command::new(&backend.native),
    };
    let mut child = command.args(&removal.arguments).current_dir(directory).env_clear().envs(&backend.native_environment)
        .stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).process_group(0)
        .spawn().map_err(|error| format!("could not start Claude Code: {error}"))?;
    let read = |mut pipe: Box<dyn Read + Send>| {
        let (sender, receiver) = alondra_core::clock::channel();
        alondra_core::clock::spawn_thread(move || {
            let mut output = String::new();
            let _ = (&mut pipe).take(MAX_OUTPUT).read_to_string(&mut output);
            let _ = sender.send(output);
        });
        receiver
    };
    let stdout = read(Box::new(child.stdout.take().expect("piped stdout")));
    let stderr = read(Box::new(child.stderr.take().expect("piped stderr")));
    let started = clock::instant();
    let output = alondra_core::clock::recv_timeout(&stderr, DEADLINE).and_then(|errors| {
        let left = DEADLINE.saturating_sub(alondra_core::clock::since(started));
        alondra_core::clock::recv_timeout(&stdout, left).map(|output| format!("{output}{errors}"))
    });
    let Ok(output) = output else {
        // SAFETY: Claude leads its own process group.
        unsafe { libc::killpg(child.id() as libc::pid_t, libc::SIGKILL) };
        let _ = child.wait();
        return Err(format!("it did not answer within {} s", DEADLINE.as_secs()));
    };
    let status = child.wait().map_err(|error| error.to_string())?;
    if status.success() || still_configured(servers, &backend.native_environment, &removal.key.name, removal.traits, directory) == Some(false) {
        return Ok(());
    }
    let why = output.lines().map(str::trim).find(|line| !line.is_empty()).unwrap_or("it gave no reason");
    Err(why.chars().take(240).collect())
}

/// Whether Claude's settings, read with the environment it runs in, still have the server. `None`
/// when they cannot be read.
fn still_configured(servers: &dyn McpServers, environment: &BTreeMap<String, String>, name: &str, traits: McpTraits, directory: &Path) -> Option<bool> {
    let profile = alondra_core::claude_account::configured_profile(&|key: &str| environment.get(key).cloned());
    let home = PathBuf::from(environment.get("HOME")?);
    servers.still_configured(profile.as_deref(), &home, name, traits, directory)
}

/// Deletes the server `subject` names and has the screen stop listing it. `Ok` is its name.
pub fn remove(
    servers: &dyn McpServers,
    nodes: &[McpNodeReading],
    probes: &McpProbes,
    projects: &[ProjectEntry],
    hosts: &dyn AgentHost,
    backend: &SdkBackend,
    subject: &str,
) -> Result<String, (Option<String>, Refused)> {
    let (name, removal) = resolve(servers, nodes, &probes.snapshot(), projects, subject)?;
    let directory = match &removal.project {
        Some(project) => project.path.clone(),
        None => backend.native_environment.get("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/")),
    };
    run(hosts, servers, backend, &removal, &directory).map_err(|why| (Some(name.clone()), Refused::Failed(why)))?;
    log!("deleted the MCP server {name} from the agent's settings");
    probes.removed(LiveMcpRemoval { key: removal.key, loaded: removal.loaded }, removal.project.as_ref().map(|project| project.name.as_str()));
    Ok(name)
}

#[cfg(test)]
#[path = "mcp_remove_tests.rs"]
mod tests;
