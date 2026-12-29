// implements: delivery-captures/gate
// implements: worktree-volume
//! The daemon's input adapter: the HTTP routes, the iroh and direct transports, the pushes and the
//! screens' cache the clients read. `alondrad` assembles it with the engine and the screens.
// implements: model-catalog
#[cfg(test)]
#[path = "../../test_support.rs"]
pub mod test_support;
#[cfg(test)]
#[path = "../../finished_history.rs"]
mod finished_history;
#[cfg(test)]
#[path = "../../daemon-engine/src/opening.rs"]
pub mod engine_opening;
#[cfg(test)]
#[path = "../../daemon-engine/src/domain_transport/fixtures.rs"]
pub mod transport_fixtures;
#[cfg(test)]
#[path = "../../daemon-engine/src/host_fixtures.rs"]
pub mod host_fixtures;
#[cfg(test)]
#[path = "../../daemon-engine/src/usage_pause/fixtures.rs"]
pub mod usage_pause_fixtures;
#[cfg(test)]
#[path = "../../daemon-engine/src/plan_reviews/fixtures.rs"]
pub mod plan_review_fixtures;

#[macro_use]
extern crate alondra_foundation;

pub use alondra_engine_ports::plugins;
pub use alondra_foundation::{blocking_work, exit, locks, log, principal};
pub use alondra_engine_ports::{
    approval_lease,
    domain_cutover,
    files_retention,
    job_state,
    local_network,
    reports,
    stored_files,
    uploads,
    watcher,
};
pub mod auth;
pub mod card_language;
pub mod classify;
pub mod device_usage;
pub mod legacy_home;
pub mod open_files;
pub mod pr_heads;
pub mod pr_ids;
pub mod push;
pub mod relaunch;
pub mod result_files;
pub mod revoked_devices;
pub mod scoped_reads;
pub mod service_files;
pub mod start_guard;
pub mod updates;
pub mod model_data;
pub mod program_updates;
pub mod workflow_state;
#[cfg(test)]
pub use alondra_engine_ports::disk;
#[cfg(test)]
pub use alondra_store_sqlite::domain_database_migration;
#[cfg(test)]
pub use alondra_engine_live::{node_reports, node_work, sdk_live};
#[cfg(test)]
pub use alondra_daemon_engine::{
    accounts,
    antigravity_accounts,
    allow_always,
    provider_access,
    cleanup,
    domain_holds,
    domain_messages,
    domain_orchestrator_reads,
    domain_orchestrator_tools,
    domain_transport,
    issues,
    launch_plans,
    local_network_card,
    machine,
    node_close,
    node_push,
    obligation_watch,
    options,
    runtime_api,
    task_context,
    usage_pause,
    usage_probe,
};
#[cfg(test)]
pub use alondra_engine_sdk::{account_move, auto_launch, domain_schedule_api, domain_schedule_runner, idle_release, provider_transition, sdk_owner, task_closer};
#[cfg(test)]
pub use alondra_engine_github::{domain_github, domain_merges, pr_identity, pr_images};
#[cfg(test)]
pub use alondra_engine_mcp::{mcp_probe, mcp_remove, mcp_waits};
#[cfg(test)]
pub use alondra_engine_worktrees::{home_renames, task_worktrees};
#[cfg(test)]
pub use alondra_engine_admission::{admission, machine_state, machine_watch, pauses};
#[cfg(test)]
pub use alondra_engine_orchestrator::domain_orchestrator;
#[cfg(test)]
pub use alondra_engine_kernel::{domain_runtime, domain_store, retention};
#[cfg(test)]
pub use alondra_daemon_engine::domain_agent_lifecycle;

pub mod operation_journal;
pub mod direct;
pub mod claude_check;
pub mod domain_api;
pub mod iroh_terminals;
pub mod domain_bootstrap;
pub mod delivery_review;
pub mod domain_delivery;
mod iroh_admission;
pub mod iroh_endpoint;
pub mod reachability;
pub(crate) mod app_requests;
pub mod device_expiry;
pub mod notices;
pub mod public_content;
pub(crate) mod delivery_captures;
pub mod push_gate;
pub mod person_ledger;
pub mod push_transport;
pub mod activity_push;
pub mod push_alerts;
pub mod push_retract;
pub mod service;
pub use service::scenario_phone;
pub mod settings;
mod node_tools;
mod edit_notices;
mod finished_work;
#[cfg(test)]
mod finished_work_tests;
mod subagent_worktrees;
pub(crate) mod spec_checks;
mod spec_commands;
#[cfg(test)]
mod spec_commands_tests;
mod spec_editor;
#[cfg(test)]
mod spec_editor_tests;
pub(crate) mod spec_views;
#[cfg(test)]
mod spec_views_tests;
pub mod validation_checks;
pub mod client_routes;
pub mod reply;
pub mod views;
#[cfg(test)]
mod engine_tests;
/// The SDK's launches on the doubled hosts the host models play, which the engine's fixtures name
/// `crate::model_fixture` as in the SDK's crate.
#[cfg(test)]
#[cfg(not(feature = "real-hosts"))]
#[path = "../../engine-sdk/src/model_fixture/launch_fixture.rs"]
mod model_fixture;

pub mod screens;

use std::sync::Arc;

/// What approving a direct pairing request does on this Mac: pin the device's keys in
/// `service.toml`, approve it in the registry, and make the running service accept it. A device
/// it could never approve (revoked here, or an id pinned with other keys) is refused before the
/// request reaches the user.
pub fn direct_approval(
    home: std::path::PathBuf,
    auth: Arc<auth::Auth>,
    service: Arc<service::Service>,
) -> direct::DeviceApproval {
    use alondra_core::service_config::{NewDevice, ServiceConfigLock, add_device, pins_other_keys};
    use auth::ServiceApprovalError;
    use direct::pairing::PairingError;
    fn keys(device: &direct::pairing::ApprovedDevice) -> NewDevice<'_> {
        NewDevice { device_id: &device.device_id, signing_key: &device.signing_key, agreement_key: &device.agreement_key }
    }
    let admit = {
        let (home, auth) = (home.clone(), auth.clone());
        Box::new(move |device: &direct::pairing::ApprovedDevice| {
            match auth.service_admits(&device.device_id, &device.signing_key) {
                Err(ServiceApprovalError::Revoked) => return Err(PairingError::Denied),
                Err(ServiceApprovalError::OtherKey) => return Err(PairingError::Conflict),
                Err(ServiceApprovalError::Refused(reason)) => return Err(PairingError::Internal(reason)),
                Ok(()) => {}
            }
            match pins_other_keys(&home, &keys(device)) {
                Ok(false) => Ok(()),
                Ok(true) => Err(PairingError::Conflict),
                Err(error) => Err(PairingError::Internal(error.to_string())),
            }
        })
    };
    let persist = Box::new(move |device: &direct::pairing::ApprovedDevice| {
        let lock = ServiceConfigLock::exclusive(&home).map_err(|error| error.to_string())?;
        add_device(&home, &lock, &keys(device)).map_err(|error| error.to_string())?;
        direct::remember_direct(&home, &device.device_id).map_err(|error| error.to_string())?;
        drop(lock);
        auth.approve_service(&device.device_id, &device.name, &device.signing_key)?;
        service.reload_devices().map_err(|error| format!("{error:#}"))
    });
    direct::DeviceApproval { admit, persist }
}
