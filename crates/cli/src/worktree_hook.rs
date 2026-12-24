// implements: worktree-volume
//! The plugin's `WorktreeCreate` and `WorktreeRemove` hooks: the daemon makes and removes those
//! worktrees, so the task knows them. https://code.claude.com/docs/en/hooks
use crate::client::Client;
use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Claude Code gives a command hook 600 seconds.
const LIMIT: Duration = Duration::from_secs(540);

/// What Claude Code reads of the hook: the folder of a worktree made.
pub(crate) fn hook() -> Result<()> {
    let payload: Value = serde_json::from_reader(std::io::stdin().lock()).context("the hook came without its payload")?;
    if !matches!(payload["hook_event_name"].as_str(), Some("WorktreeCreate" | "WorktreeRemove")) {
        return Ok(());
    }
    let Ok(bearer) = std::env::var("ALONDRA_DOMAIN_CAPABILITY") else {
        bail!("{}", tr!(
            "Alondra makes worktrees only in the sessions it starts. Disable its plugin in yours: claude plugin disable alondra@alondra",
            "Alondra solo crea worktrees en las sesiones que arranca ella. Desactiva su plugin en la tuya: claude plugin disable alondra@alondra"));
    };
    let config = std::env::var_os("CLAUDE_CONFIG_DIR").map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| Path::new(&home).join(".claude")));
    let project = std::env::var_os("CLAUDE_PROJECT_DIR").map(PathBuf::from);
    let answer = Client::new(LIMIT).domain_post("/agents/worktree", &bearer, &asked(&payload, project.as_deref(), config.as_deref())?)?;
    if let Some(path) = answer["path"].as_str() {
        println!("{path}");
    }
    Ok(())
}

fn asked(payload: &Value, project: Option<&Path>, config: Option<&Path>) -> Result<Value> {
    let text = |field: &str| payload[field].as_str().with_context(|| format!("the hook came without {field}"));
    if text("hook_event_name")? == "WorktreeRemove" {
        return Ok(json!({"action": "remove", "path": text("worktree_path")?}));
    }
    let cwd = text("cwd")?;
    let from_head = from_head(project.unwrap_or(Path::new(cwd)), config);
    Ok(json!({"action": "create", "cwd": cwd, "name": text("name")?, "from_head": from_head}))
}

/// Claude Code's `worktree.baseRef`, which its own worktrees follow: the local, the project's and
/// the user's settings, the first that says.
fn from_head(project: &Path, config: Option<&Path>) -> bool {
    [Some(project.join(".claude/settings.local.json")), Some(project.join(".claude/settings.json")), config.map(|dir| dir.join("settings.json"))]
        .into_iter().flatten()
        .filter_map(|file| serde_json::from_slice::<Value>(&std::fs::read(file).ok()?).ok())
        .find_map(|settings| settings["worktree"]["baseRef"].as_str().map(|base| base == "head"))
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: worktree-volume/placement/plugin-hands-claude-codes-worktrees-to-alondra [unit]
    #[test]
    fn the_plugin_has_alondra_make_and_remove_claude_codes_worktrees() {
        let plugin: Value = serde_json::from_str(include_str!("../../../plugin/hooks/hooks.json")).unwrap();
        for event in ["WorktreeCreate", "WorktreeRemove"] {
            assert_eq!(plugin["hooks"][event][0]["hooks"][0]["command"], json!("\"${CLAUDE_PLUGIN_ROOT}/bin/alondra\" hook"), "{event}");
        }
    }

    #[test]
    fn a_new_worktree_and_a_removal_are_asked_as_the_hook_names_them() {
        let project = crate::test_support::Directory::new();
        let create = json!({"hook_event_name": "WorktreeCreate", "cwd": "/repo", "name": "agent-a1"});
        assert_eq!(asked(&create, Some(&project), None).unwrap(), json!({"action": "create", "cwd": "/repo", "name": "agent-a1", "from_head": false}));
        std::fs::create_dir_all(project.join(".claude")).unwrap();
        std::fs::write(project.join(".claude/settings.json"), r#"{"worktree": {"baseRef": "head"}}"#).unwrap();
        assert_eq!(asked(&create, Some(&project), None).unwrap()["from_head"], json!(true));
        std::fs::write(project.join(".claude/settings.local.json"), r#"{"worktree": {"baseRef": "fresh"}}"#).unwrap();
        assert_eq!(asked(&create, Some(&project), None).unwrap()["from_head"], json!(false), "the local settings win");
        let remove = json!({"hook_event_name": "WorktreeRemove", "cwd": "/repo", "worktree_path": "/w/agent-a1"});
        assert_eq!(asked(&remove, None, None).unwrap(), json!({"action": "remove", "path": "/w/agent-a1"}));
        assert!(asked(&json!({"hook_event_name": "WorktreeCreate", "cwd": "/repo"}), None, None).is_err());
    }
}
