use super::*;
use alondra_domain_model::{AgentId, McpStatus, TaskId};
use alondra_view_model::Lang;
use std::os::unix::fs::PermissionsExt;

const LINEAR: &str = "https://mcp.linear.app/mcp";

fn server(name: &str, source: &str, url: Option<&str>) -> McpServerState {
    let transport = if url.is_some() { "http" } else { "stdio" };
    McpServerState {
        name: name.into(), status: McpStatus::Connected, error: None, source: Some(source.into()), transport: Some(transport.into()),
        url: url.map(Into::into), traits: alondra_provider_claude::mcp_traits(Some(source), Some(transport), "connected"),
    }
}

fn node(agent: &str, generation: u64, servers: Vec<McpServerState>) -> McpNodeReading {
    McpNodeReading { task: TaskId::from(format!("t-{agent}").as_str()), agent: AgentId::from(agent), generation, servers, signing_in: vec![] }
}

fn target(name: &str, url: Option<&str>) -> String {
    McpServerKey { name: name.into(), url: url.map(Into::into) }.target()
}

/// A home with a fake `claude` that keeps each call's folder and arguments and removes the server,
/// or fails with what `fails` holds and leaves `.claude.json` as the test wrote it.
pub struct Fixture {
    home: crate::test_support::Directory,
    backend: SdkBackend,
    projects: Vec<ProjectEntry>,
}

impl Fixture {
    fn new() -> Self {
        let home = crate::test_support::Directory::new();
        let project = home.join("Projects/quill");
        std::fs::create_dir_all(&project).unwrap();
        let native = home.join("claude");
        std::fs::write(&native, r#"#!/bin/sh
printf '%s|%s\n' "$PWD" "$*" >> "$HOME/calls"
if [ -e "$HOME/fails" ]; then cat "$HOME/fails" >&2; exit 1; fi
echo "Removed MCP server $6"
"#).unwrap();
        std::fs::set_permissions(&native, std::fs::Permissions::from_mode(0o755)).unwrap();
        let backend = SdkBackend { provider:alondra_core::accounts::Provider::Claude,origin:None,
            node: PathBuf::new(), node_sha256: String::new(), host: PathBuf::new(), host_sha256: String::new(),
            native, native_sha256: String::new(), host_environment: BTreeMap::new(),
            native_environment: BTreeMap::from([("HOME".into(), home.display().to_string()), ("PATH".into(), "/usr/bin:/bin".into())]),
            confinement: None, state_root: home.join("sdk"), io_timeout_seconds: 1, installed_native: false, release: crate::sdk_backend::this_release(),
        };
        let projects = vec![ProjectEntry { name: "quill".into(), path: project, last_used: None, nodes: 0 }];
        Self { home, backend, projects }
    }

    fn fails(&self, output: &str, settings: serde_json::Value) {
        std::fs::write(self.home.join("fails"), output).unwrap();
        std::fs::write(self.home.join(".claude.json"), settings.to_string()).unwrap();
    }

    fn calls(&self) -> Vec<String> {
        std::fs::read_to_string(self.home.join("calls")).map(|calls| calls.lines().map(str::to_owned).collect()).unwrap_or_default()
    }
}

// The user's own server is deleted from their settings for every project, and a project's own from
// its settings, in its folder. Nodes that had it loaded stop listing it on the screen; a check that
// found it no longer lists it either.
#[test]
fn a_server_in_the_user_s_own_settings_is_deleted_through_claude_code() {
    let fixture = Fixture::new();
    let nodes = [
        node("zeta", 3, vec![server("linear", "user", Some(LINEAR)), server("db", "local", None)]),
        node("queued", 1, vec![server("linear", "user", Some(LINEAR))]),
    ];
    let probes = McpProbes::default();
    probes.finish("lumo", LiveMcpProbe::Checked { at: "2026-10-24T09:00:00".into(), servers: vec![server("linear", "user", Some(LINEAR))] });

    assert_eq!(remove(&alondra_provider_claude::ClaudeMcpServers, &nodes, &probes, &fixture.projects, &alondra_engine_doubles::agent_host::InProcessHosts::default(), &fixture.backend, &target("linear", Some(LINEAR))), Ok("linear".into()));
    let quill = fixture.projects[0].path.display().to_string();
    let subject = format!("{}.{}", target("db", None), project_target("quill"));
    assert_eq!(remove(&alondra_provider_claude::ClaudeMcpServers, &nodes, &probes, &fixture.projects, &alondra_engine_doubles::agent_host::InProcessHosts::default(), &fixture.backend, &subject), Ok("db".into()));
    assert_eq!(fixture.calls(), [
        format!("{}|mcp remove --scope user -- linear", fixture.home.display()),
        format!("{quill}|mcp remove --scope local -- db"),
    ]);

    let removals = probes.removals();
    assert_eq!(removals[0].loaded, BTreeMap::from([("queued".to_owned(), 1), ("zeta".to_owned(), 3)]), "each node that has it loaded, by its execution");
    assert_eq!(removals[1].loaded, BTreeMap::from([("zeta".to_owned(), 3)]));
    assert!(matches!(&probes.snapshot()["lumo"], LiveMcpProbe::Checked { servers, .. } if servers.is_empty()), "a check that found it no longer lists it");
}

// Claude's words never decide: after a failure the server counts as deleted only when its scope in
// `.claude.json` no longer has it.
#[test]
fn a_failed_deletion_counts_as_done_only_when_the_settings_no_longer_have_the_server() {
    let fixture = Fixture::new();
    let nodes = [node("zeta", 1, vec![server("linear", "user", Some(LINEAR)), server("db", "local", None)])];
    let quill = fixture.projects[0].path.display().to_string();
    let linear = target("linear", Some(LINEAR));
    let db = format!("{}.{}", target("db", None), project_target("quill"));

    let probes = McpProbes::default();
    fixture.fails("No MCP server named \"linear\" in user scope", serde_json::json!({"mcpServers": {"linear": {"type": "http"}}}));
    assert_eq!(remove(&alondra_provider_claude::ClaudeMcpServers, &nodes, &probes, &fixture.projects, &alondra_engine_doubles::agent_host::InProcessHosts::default(), &fixture.backend, &linear).unwrap_err(),
        (Some("linear".into()), Refused::Failed("No MCP server named \"linear\" in user scope".into())),
        "still in the user's settings, whatever Claude wrote");
    assert!(probes.removals().is_empty(), "a server Claude could not delete stays on the screen");

    fixture.fails("Server linear not found", serde_json::json!({"mcpServers": {}, "projects": {quill.clone(): {"mcpServers": {"linear": {}}}}}));
    assert_eq!(remove(&alondra_provider_claude::ClaudeMcpServers, &nodes, &probes, &fixture.projects, &alondra_engine_doubles::agent_host::InProcessHosts::default(), &fixture.backend, &linear), Ok("linear".into()),
        "deleted elsewhere since: it is gone, which is what the user asked");

    fixture.fails("Server db not found", serde_json::json!({"mcpServers": {"db": {}}, "projects": {quill.clone(): {"mcpServers": {"db": {}}}}}));
    assert_eq!(remove(&alondra_provider_claude::ClaudeMcpServers, &nodes, &probes, &fixture.projects, &alondra_engine_doubles::agent_host::InProcessHosts::default(), &fixture.backend, &db).unwrap_err().1, Refused::Failed("Server db not found".into()),
        "still in the project's private settings");
    fixture.fails("Server db not found", serde_json::json!({"mcpServers": {"db": {}}, "projects": {quill.clone(): {"mcpServers": {}}}}));
    assert_eq!(remove(&alondra_provider_claude::ClaudeMcpServers, &nodes, &probes, &fixture.projects, &alondra_engine_doubles::agent_host::InProcessHosts::default(), &fixture.backend, &db), Ok("db".into()), "only the project's own settings count");
    assert_eq!(probes.removals().len(), 2);

    fixture.fails("Error: could not write the settings", serde_json::json!({}));
    std::fs::write(fixture.home.join(".claude.json"), "{not json").unwrap();
    let refused = remove(&alondra_provider_claude::ClaudeMcpServers, &nodes, &McpProbes::default(), &fixture.projects, &alondra_engine_doubles::agent_host::InProcessHosts::default(), &fixture.backend, &linear).unwrap_err();
    assert_eq!(refused, (Some("linear".into()), Refused::Failed("Error: could not write the settings".into())), "settings it cannot read are no proof");
    assert_eq!(refused.1.message("linear", Lang::Es), "Claude Code no pudo borrar linear: Error: could not write the settings");
}

// A repository's shared settings, a plugin, the account's connector and the organization's server
// are deleted where they are configured: Alondra refuses them and says where, without running
// Claude Code.
#[test]
fn a_server_configured_elsewhere_is_refused_with_where_to_delete_it() {
    let fixture = Fixture::new();
    let nodes = [node("zeta", 1, vec![
        server("files", "project", None),
        server("telegram", "plugin", None),
        server("claude.ai Gmail", "claudeai", None),
        server("vault", "managed", Some("https://vault.example.com/mcp")),
    ])];
    let probes = McpProbes::default();
    let refused = |name: &str, url: Option<&str>| remove(&alondra_provider_claude::ClaudeMcpServers, &nodes, &probes, &fixture.projects, &alondra_engine_doubles::agent_host::InProcessHosts::default(), &fixture.backend, &target(name, url)).unwrap_err();
    assert_eq!(refused("files", None), (Some("files".into()), Refused::Kept(McpOrigin::ProjectSettings)));
    assert_eq!(refused("telegram", None), (Some("telegram".into()), Refused::Kept(McpOrigin::Plugin)));
    assert_eq!(refused("claude.ai Gmail", None).1, Refused::Kept(McpOrigin::Connector));
    assert_eq!(refused("vault", Some("https://vault.example.com/mcp")).1, Refused::Kept(McpOrigin::Managed));
    assert_eq!(Refused::Kept(McpOrigin::Plugin).message("telegram", Lang::Es), "telegram lo aporta un plugin: desinstala el plugin para quitarlo");
    assert_eq!(Refused::Kept(McpOrigin::ProjectSettings).message("files", Lang::En),
        "files is in the project's shared settings, in its repository: delete it there");
    assert!(fixture.calls().is_empty(), "Claude Code never ran");
    assert!(probes.removals().is_empty());
}

#[test]
fn a_server_or_project_no_longer_listed_is_gone() {
    let fixture = Fixture::new();
    let nodes = [node("zeta", 1, vec![server("db", "local", None)])];
    let probes = McpProbes::default();
    let gone = |subject: &str| remove(&alondra_provider_claude::ClaudeMcpServers, &nodes, &probes, &fixture.projects, &alondra_engine_doubles::agent_host::InProcessHosts::default(), &fixture.backend, subject).unwrap_err().1;
    assert_eq!(gone(&target("linear", Some(LINEAR))), Refused::Gone);
    assert_eq!(gone(&format!("{}.{}", target("db", None), project_target("blurcamera"))), Refused::Gone, "a project no longer listed");
    assert_eq!(gone(&target("db", None)), Refused::Gone, "a project's own server without its project has no folder to run in");
    assert!(fixture.calls().is_empty());
}

/// A provider whose agent deletes every server with its own command, and keeps those of a project.
struct Agent;

impl McpServers for Agent {
    fn traits(&self, _: Option<&str>, _: Option<&str>, _: &str) -> McpTraits {
        McpTraits { remove: true, ..McpTraits::default() }
    }

    fn remove_arguments(&self, name: &str, traits: McpTraits) -> Option<Vec<String>> {
        (traits.origin != McpOrigin::LocalSettings).then(|| vec!["forget".into(), name.into()])
    }

    fn still_configured(&self, _: Option<&Path>, _: &Path, _: &str, _: McpTraits, _: &Path) -> Option<bool> {
        None
    }
}

// Which servers are deleted, and how, is the provider's: the engine asks it, never Claude's rules.
#[test]
fn a_server_is_deleted_with_the_arguments_its_provider_gives() {
    let fixture = Fixture::new();
    let mine = McpServerState { traits: McpTraits { origin: McpOrigin::UserSettings, remove: true, ..McpTraits::default() }, ..server("linear", "plugin", Some(LINEAR)) };
    let kept = McpServerState { traits: McpTraits { origin: McpOrigin::LocalSettings, remove: true, ..McpTraits::default() }, ..server("db", "user", None) };
    let nodes = [node("zeta", 3, vec![mine, kept])];
    let (_, removal) = resolve(&Agent, &nodes, &BTreeMap::new(), &fixture.projects, &target("linear", Some(LINEAR))).unwrap();
    assert_eq!(removal.arguments, ["forget", "linear"]);
    assert_eq!(resolve(&Agent, &nodes, &BTreeMap::new(), &fixture.projects, &format!("{}.{}", target("db", None), project_target("quill"))).unwrap_err(),
        (Some("db".into()), Refused::Kept(McpOrigin::LocalSettings)));
}
