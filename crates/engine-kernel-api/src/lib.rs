//! What the engine's pieces use of the kernel, written on `dyn Runtime`: the journal's records,
//! the SDK backend, the handovers of `claude --bg` sessions, launches, accounts, start failures,
//! untaken work, the capture of metrics, sessions, the settings projection, the observers of commits
//! and their seals. The kernel implements `Runtime`; only the roots and the tests open it.

#[cfg(test)]
#[path = "../../test_support.rs"]
pub mod test_support;

#[macro_use]
extern crate alondra_foundation;

use alondra_daemon_support::{domain_content, locks};

pub use alondra_daemon_engine_model::options;
pub use alondra_engine_ports::{Runtime, extension};

pub mod accounts_file;
pub mod bg_sessions;
pub mod domain_runtime;
pub mod domain_sessions;
pub mod domain_store;
pub mod launches;
pub mod metrics_capture;
pub mod sdk_backend;
pub mod settings_projection;
pub mod stage_packet;
pub mod start_failures;
pub mod untaken;
