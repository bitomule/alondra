// implements: antigravity-host/host-opening/alondra-mcp-server-given
//! What each provider's native agent is launched with: its environment, Alondra's plugin and the
//! settings and instructions it loads. This is launch configuration, written per provider until
//! each adapter declares its own; no decision about a running session is taken here.
mod node_environment;

use alondra_daemon_engine_model::{Failed, LaunchOptions, account_of};
use alondra_engine_kernel_api::sdk_backend::SdkBackend;
use alondra_daemon_engine_model::WrittenFailure as _;
use alondra_core::accounts::Provider;
use alondra_engine_ports::Runtime;
use alondra_engine_ports::agent_host::VerifiedArtifact;
use alondra_engine_ports::agent_workers::{WorkerConfiguration, WorkerProfile};
use alondra_provider_contract::ProviderBinding;
use alondra_foundation::AgentId;
use std::collections::BTreeMap;
use std::time::Duration;

/// The host's folder is `state_root/<instance>`, so the execution's own identity names it and a
/// daemon that comes back finds it without searching. A launch creates it; an adoption reuses it.
pub(crate) fn configuration(domain: &dyn Runtime, backend: &SdkBackend, binding: &ProviderBinding, directory: &str, instance: &str, create: bool, worker: Option<WorkerProfile>) -> Result<WorkerConfiguration, Failed> {
    let state_directory = backend.state_root.join(instance);
    if create {
        std::fs::create_dir_all(&backend.state_root).map_err(|error| Failed::written(format!("creating the SDK state root: {error}"), &error))?;
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new()
            .mode(0o700)
            .create(&state_directory)
            .map_err(|error| Failed::written(format!("creating the host's folder: {error}"), &error))?;
    }
    let mut native_environment = backend.native_environment.clone();
    if let Some(provider) = Provider::from_driver(binding.driver()) {
        native_environment.insert("ALONDRA_PROVIDER".into(), provider.as_str().into());
        if backend.installed_native && let (Some(alondra_home), Some(user_home)) = (backend.state_root.parent(), backend.native_environment.get("HOME")) {
            let daemon = |name: &str| std::env::var(name).ok();
            node_environment::add_granted(&mut native_environment, alondra_home, std::path::Path::new(user_home), std::path::Path::new(directory), provider, &daemon);
        }
    }
    if binding.driver() == "codex-app-server"
        && let Some(plugin) = worker.as_ref().and_then(|profile| profile.plugins.first()) {
        native_environment.insert("ALONDRA_NODE_PLUGIN".into(), plugin.display().to_string());
    }
    let mut worker = worker;
    if Provider::from_driver(binding.driver()) == Some(Provider::Antigravity) && let Some(profile) = worker.as_mut() {
        antigravity_account(domain.home(), &account_of(binding.credential()), profile)?;
    }
    Ok(WorkerConfiguration {
        artifact: VerifiedArtifact::verify(&backend.node, &backend.host, &backend.node_sha256, &backend.host_sha256)
            .map_err(|error| Failed::new(format!("verifying the SDK host: {error}")))?,
        state_directory,
        host_environment: backend.host_environment.clone(),
        native_executable: backend.native.clone(),
        native_directory: directory.into(),
        earlier_directories: vec![],
        native_environment,
        profile_id: "alondra".into(),
        account_id: binding.credential().into(),
        host_release: backend.release.clone(),
        io_timeout: Duration::from_secs(backend.io_timeout_seconds),
        confinement: backend.confinement.clone(),
        hosts: alondra_engine_ports::agent_host::of(domain.ports()).map_err(|error| Failed::new(format!("starting the SDK host: {error}")))?,
        worker,
    })
}

/// Alondra's node plugin and launch settings, which a task's Claude loads on top of the user's own.
/// Its Claude runs in the default permission mode, so the settings allow editing inside the node's
/// own worktree: an edit there never puts a permission card to the user.
pub(crate) fn worker_profile(plugin: &std::path::Path, options: &LaunchOptions, worktree: &str) -> Result<WorkerProfile, Failed> {
    let initial_mode = if options.selection.as_ref().is_some_and(|selection| selection.profile == alondra_core::model_selection::ModelProfile::Design) { "plan" } else { "default" };
    if options.provider == Provider::Antigravity {
        if !options.disallowed_tools.is_empty() { return Err(Failed::new("Antigravity cannot enforce this task's per-tool deny list; choose a supported task tool policy before launching".into())); }
        let instructions = node_instructions(plugin, "Antigravity")?;
        let antigravity = serde_json::json!({
            "instructions": instructions,
            "mcp_servers": {"alondra": {"command": plugin.join("bin/alondra"), "args": ["mcp-node"]}},
            "initial_mode": initial_mode,
        });
        return Ok(WorkerProfile { plugins: vec![plugin.to_path_buf()], settings: serde_json::Map::from_iter([("antigravity".into(), antigravity)]), model: options.model.clone(), effort: options.effort.clone(), disallowed_tools: Vec::new(), handoff_context: None });
    }
    if options.provider == Provider::Codex {
        if !options.disallowed_tools.is_empty() { return Err(Failed::new("The selected Codex runtime cannot enforce this task's per-tool deny list; choose a supported task tool policy before launching".into())); }
        let instructions = node_instructions(plugin, "Codex")?;
        let codex = serde_json::json!({
            "developerInstructions": instructions,
            "mcp_servers": {"alondra": {"command": plugin.join("bin/alondra"), "args": ["mcp-node"], "tool_timeout_sec": 3900}},
            "nativeAccountPolicy": {"paidAccountId": options.selection.as_ref().and_then(|selection|selection.paid_account_grant.as_ref().filter(|grant|grant.provider==Provider::Codex && selection.account.as_ref()==Some(*grant))).map(|grant|grant.account.as_str())},
            "reasoning_effort": options.effort,
            "initial_mode": initial_mode,
        });
        return Ok(WorkerProfile { plugins: vec![plugin.to_path_buf()], settings: serde_json::Map::from_iter([("codex".into(), codex)]), model: options.model.clone(), effort: None, disallowed_tools: Vec::new(), handoff_context: None });
    }
    let permissions = serde_json::json!({"allow": own_worktree_edits(std::path::Path::new(worktree))});
    Ok(WorkerProfile {
        plugins: vec![plugin.to_path_buf()],
        settings: crate::plugins::launch_settings_with(Some(permissions)).as_object().cloned().unwrap_or_default(),
        model: options.model.clone(),
        effort: options.effort(),
        disallowed_tools: options.disallowed_tools.clone(),
        handoff_context: None,
    })
}

/// The node's instructions, which Codex and Antigravity take as text: Claude loads them as a skill of the plugin.
fn node_instructions(plugin: &std::path::Path, provider: &str) -> Result<String, Failed> {
    let instructions = std::fs::read_to_string(plugin.join("skills/alondra/SKILL.md")).map_err(|_| Failed::new(format!("Alondra's {provider} node mission is missing; run alondra doctor --fix before starting this task")))?;
    if instructions.trim().is_empty() || instructions.len() > alondra_foundation::HOST_STARTUP_DATA_LIMIT / 2 { return Err(Failed::new(format!("Alondra's {provider} node mission is empty or too large; run alondra doctor --fix"))); }
    Ok(instructions)
}

/// What the host of a node on an Antigravity account needs of the account to start its `agy`: its
/// access, the folder of a named account and, for a key, the path of the file that keeps it, which
/// only the host reads. The key itself never passes through the daemon.
fn antigravity_account(home: &std::path::Path, account: &alondra_core::accounts::AccountId, profile: &mut WorkerProfile) -> Result<(), Failed> {
    let config = alondra_engine_kernel_api::accounts_file::config(home).map_err(Failed::new)?;
    let settings = config.antigravity_settings(account);
    let registered = alondra_engine_kernel_api::accounts_file::registered_provider(home, Provider::Antigravity);
    let folder = alondra_engine_kernel_api::sdk_backend::managed_account_folder(home, Provider::Antigravity, account, &registered).map_err(|error| Failed::new(format!("{error:#}")))?;
    use alondra_core::antigravity_account::Access;
    // An API key account cannot run without its key, which the host says before agy starts; a Cloud
    // project uses a key only when one is set, else Google's application default credentials.
    let key_file = folder.as_ref().map(|folder| folder.join(alondra_core::antigravity_account::KEY_FILE)).filter(|file| match settings.access {
        Access::ApiKey => true,
        Access::CloudProject => std::fs::symlink_metadata(file).is_ok_and(|meta| meta.is_file()),
        Access::Google | Access::Enterprise => false,
    });
    let entry = profile.settings.entry("antigravity").or_insert_with(|| serde_json::json!({}));
    let fields = entry.as_object_mut().ok_or_else(|| Failed::new("the node's Antigravity settings are not an object".into()))?;
    fields.insert("access".into(), settings.access.as_str().into());
    for (name, value) in [("account_folder", folder), ("key_file", key_file), ("credentials_file", settings.credentials_file)] {
        if let Some(path) = value { fields.insert(name.into(), path.display().to_string().into()); }
    }
    for (name, value) in [("project", settings.project), ("location", settings.location)] {
        if let Some(value) = value { fields.insert(name.into(), value.into()); }
    }
    Ok(())
}

/// Claude Code's `Edit` rules cover Edit, Write and NotebookEdit; `//` anchors a rule at the root
/// of the disk. The worktree is named as given and as its real path, when they differ. A path a
/// rule cannot spell literally gets no rule, and edits there ask as before.
pub(crate) fn own_worktree_edits(worktree: &std::path::Path) -> Vec<String> {
    let mut paths = vec![worktree.to_path_buf()];
    if let Ok(real) = worktree.canonicalize()
        && real != worktree {
        paths.push(real);
    }
    paths
        .iter()
        .filter_map(|path| path.to_str())
        .filter(|path| path.starts_with('/') && !path.contains(['*', '?', '[', ']', '{', '}', '(', ')', '!', '\\']))
        .map(|path| format!("Edit(/{}/**)", path.trim_end_matches('/')))
        .collect()
}

/// How the task's Claude reaches Alondra through the node plugin's MCP server: as its node, with
/// the capability issued to it, by the daemon's own address. The plugin's only hooks make and remove
/// the worktrees Claude Code asks for, with that same capability. Outside a terminal Claude Code offers no task list unless
/// `CLAUDE_CODE_ENABLE_TODO_TOOLS` asks for it; with it the node plans in steps, as it did as a
/// `claude --bg` session, and the task's detail shows them.
///
/// The conversation's prompt cache lasts an hour, also once an account pays for usage beyond its
/// plan, where Claude Code would drop it to five minutes: a node often waits minutes between
/// requests. A subagent's lasts five minutes, which costs 1.25 times the input to write against
/// twice for an hour, and a subagent seldom waits (code.claude.com/docs/en/prompt-caching).
pub(crate) fn node_environment(home: &std::path::Path, agent: &AgentId, capability: &str) -> BTreeMap<String, String> {
    let mut environment = BTreeMap::from([
        ("ALONDRA_HOME".to_owned(), home.display().to_string()),
        ("ALONDRA_SESSION_ID".to_owned(), agent.0.clone()),
        ("ALONDRA_DOMAIN_CAPABILITY".to_owned(), capability.to_owned()),
        ("ALONDRA_DOMAIN_PROTOCOL".to_owned(), "2".to_owned()),
        ("CLAUDE_CODE_ENABLE_TODO_TOOLS".to_owned(), "1".to_owned()),
        ("CLAUDE_CODE_PROMPT_CACHE_TTL".to_owned(), "1h".to_owned()),
        ("CLAUDE_CODE_SUBAGENT_PROMPT_CACHE_TTL".to_owned(), "5m".to_owned()),
    ]);
    for name in ["ALONDRA_PORT", "ALONDRA_SANDBOX"] {
        if let Ok(value) = std::env::var(name) {
            environment.insert(name.to_owned(), value);
        }
    }
    environment
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: session-recovery/refused-launch/the-node-guide-fits [unit]
    #[test]
    fn the_shipped_node_guide_leaves_half_of_the_startup_data_free() {
        let plugin = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(plugin.path().join("skills/alondra")).unwrap();
        std::fs::write(plugin.path().join("skills/alondra/SKILL.md"), include_str!("../../../plugin/skills/alondra/SKILL.md")).unwrap();
        for provider in [Provider::Codex, Provider::Antigravity] {
            let options = LaunchOptions { provider, ..LaunchOptions::default() };
            let profile = worker_profile(plugin.path(), &options, "/Users/ana/worktree").unwrap();
            let bytes = serde_json::to_vec(&profile).unwrap().len();
            assert!(bytes <= alondra_foundation::HOST_STARTUP_DATA_LIMIT / 2, "{provider:?}: the guide and its settings weigh {bytes} bytes");
        }
    }

    // spec: session-recovery/refused-launch/the-host-reads-up-to-the-limit [unit]
    #[test]
    fn the_host_reads_as_much_startup_data_as_the_daemon_writes() {
        let reader = include_str!("../../../agent-host/bootstrap.ts");
        let limit = format!("stat.size > {})", alondra_foundation::HOST_STARTUP_DATA_LIMIT);
        assert!(reader.contains(&limit), "agent-host/bootstrap.ts does not refuse with `{limit}`");
    }
}
