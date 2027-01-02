//! The daemon's engine: the domain runtime and its store, the nodes and their Agent SDK hosts and
//! the transports, everything below the admission gate and the routes and views that `alondrad`
//! serves. It asks the gate through the port of engine-ports (`gate`).
// implements: model-catalog

#[cfg(test)]
#[path = "../../test_support.rs"]
pub mod test_support;
#[cfg(test)]
#[path = "opening.rs"]
mod thread_opening;
#[cfg(test)]
use wiring as engine_opening;

#[macro_use]
extern crate alondra_foundation;
#[cfg(test)]
extern crate self as alondra_daemon_engine;

use alondra_daemon_support::{
    approval_lease,
    blocking_work,
    domain_authority,
    domain_content,
    files_retention,
    domain_cutover,
    hook_text,
    job_state,
    local_network,
    locks,
    log,
    node_cost,
    runtime_mutex,
    save,
    schedules,
    stored_files,
    uploads,
    watcher,
};

pub use alondra_engine_kernel_api::{domain_sessions, extension, metrics_capture, sdk_backend, settings_projection};
#[cfg(not(test))]
pub use alondra_engine_kernel_api::{domain_runtime, domain_store};
#[cfg(test)]
pub use alondra_engine_kernel::{TEST_JOURNAL, domain_runtime, domain_store, retention};

use alondra_engine_ports::node_reports;

/// The live reports `engine-live` keeps, which the registry hands out.
fn reports(runtime: &dyn alondra_engine_ports::Runtime) -> std::sync::Arc<dyn node_reports::LiveReports> {
    node_reports::of(runtime.ports())
}
#[cfg(test)]
use alondra_engine_github::domain_merges;
#[cfg(test)]
use alondra_engine_mcp::{mcp_sign_in, mcp_waits};

pub mod accounts;
pub mod antigravity_accounts;
pub mod allow_always;
mod api_connectivity;
pub mod api_failures;
pub mod provider_access;
pub use alondra_daemon_engine_model::claude_trust;
pub mod cleanup;
pub mod domain_agent_lifecycle;
pub mod domain_holds;
pub mod domain_messages;
pub mod domain_orchestrator_reads;
pub mod domain_orchestrator_tools;
pub mod domain_transport;
pub mod gate;
#[cfg(test)]
pub mod host_fixtures;
#[cfg(test)]
mod host_fixtures_tests;
pub mod hosts;
pub mod obligation_watch;
pub use alondra_daemon_engine_model::issues;
pub mod launch_plans;
pub mod live;
pub use alondra_engine_ports::local_actions;
pub mod local_network_card;
mod model_reads;
pub mod machine;
pub mod machine_hooks;
pub mod node_close;
pub mod node_exit;
pub mod node_push;
pub use alondra_daemon_engine_model::options;
mod silent_blocks;
pub mod plan_reviews;
pub mod report_held_card;
pub use alondra_daemon_engine_model::reply;
pub use alondra_daemon_engine_model::settings_file;
pub mod sign_in_records;
pub mod start_failures;
pub mod task_context;
pub use alondra_engine_kernel_api::untaken;
pub mod usage_pause;
pub mod usage_probe;
pub mod runtime_api;
pub mod server_api;
pub mod wiring;
