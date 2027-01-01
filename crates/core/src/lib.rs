// implements: antigravity-keys/key-file/same-credential-variables
// implements: worktree-volume
#[cfg(test)]
#[path = "../../test_support.rs"]
mod test_support;

pub mod accounts;
pub mod antigravity_account;
pub mod codex_account;
pub mod codex_login;
pub mod home_lock;
pub mod id;
pub mod service_config;
pub mod delivery;
pub mod activity;
pub mod operation_id;
pub mod allow_always;
pub mod allow_for_task;
pub mod task_git;
pub mod own_worktree;
pub mod artifact;
pub mod automerge;
pub mod config;
pub use alondra_foundation::daemon_log;
pub use alondra_foundation::log as run_log;
pub mod event;
pub mod file_changes;
pub mod issues;
pub mod machine_incident;
pub mod markdown;
pub mod model;
pub mod model_catalog;
pub mod model_label;
pub mod model_prices;
pub mod model_decider;
pub mod model_selection;
pub mod model_sheets;
pub mod model_table;
pub mod selection_transition;
pub mod claude_account;
pub mod options;
pub mod worktree_volume;
pub mod projects_folder;
pub mod orchestrator;
pub mod pr;
pub mod program_updates;
pub mod requested_form;
pub mod secret_destination;
pub mod sessions;
pub mod stack;
#[cfg(test)]
mod recorded;
pub mod states;
pub mod tasks;
pub mod text;
pub mod task_tags;
pub mod metrics;
pub mod update;
pub mod user_language;
pub mod unrecorded_worktrees;
pub mod upkeep;
pub mod usage;
pub mod view;

pub use event::{DaemonObservation, Event, HookEvent, ReviewVerdict};
pub use model::*;
pub use view::View;

pub const DEFAULT_PORT: u16 = 47800;

/// How long the launch of a node can take, its Agent SDK host's start included.
pub const LAUNCH_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(60);

/// Set in every session Alondra launches, so its hooks and its tools say it is Alondra's.
pub const LAUNCHED_ENV: &str = "ALONDRA_LAUNCHED";

/// The header the plugin's hooks carry `ALONDRA_LAUNCHED` in.
pub const LAUNCHED_HEADER: &str = "x-alondra-launched";

/// Alondra's plugins as a global install enables them in every session.
pub const GLOBAL_PLUGINS: [&str; 2] = ["alondra@alondra", "alondra-orchestrator@alondra"];

/// The `--settings` of every session Alondra launches: the mark, and any global install of
/// Alondra's plugins off, since the session loads them with `--plugin-dir`.
pub fn launch_settings() -> String {
    let off: serde_json::Map<String, serde_json::Value> = GLOBAL_PLUGINS.iter().map(|id| (id.to_string(), false.into())).collect();
    serde_json::json!({"enabledPlugins": off, "env": {LAUNCHED_ENV: "1"}}).to_string()
}

pub use clock::now_millis;

pub use alondra_foundation::clock;
