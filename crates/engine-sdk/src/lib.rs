//! The Agent SDK nodes and the launching of tasks: the owners of the SDK hosts (`sdk_owner`), the
//! moves of a task to another provider or account (`provider_transition`, `account_move`) and of
//! `claude --bg` nodes to the SDK (`bg_handover`), the automatic launch, its retries and the
//! scheduled runs (`auto_launch`, `start_retries`, `domain_schedule_runner`, `domain_schedule_api`),
//! and the closing of tasks and the release of resting hosts (`task_closer`, `idle_release`). It
//! asks the rest of the engine through the port `SdkEngine` (`engine`), and the rest of the engine
//! asks it through `SdkHosts` (`wiring`); `alondrad` puts them together. The library names no other
//! piece of the engine. Its tests that need no engine run on the doubles of `engine-doubles`
//! (`model_fixture`); the ones that open the whole engine, on the fixtures of `engine_fixtures`,
//! compile only with the feature `whole-engine`.

// The test crates of the features `codex` and `real-hosts` compile only their own cases over the
// whole crate and its fixtures; the default test crates and the library keep both lints.
#![cfg_attr(all(test, any(feature = "codex", feature = "real-hosts")), allow(dead_code, unused_imports))]

#[cfg(test)]
extern crate self as alondra_engine_sdk;

#[cfg(test)]
#[path = "../../test_support.rs"]
pub mod test_support;

#[macro_use]
extern crate alondra_foundation;

use alondra_daemon_support::{blocking_work, files_retention, locks, schedules};
use alondra_engine_ports::plugins;
use alondra_daemon_support::watcher;
#[cfg(test)]
#[cfg(feature = "whole-engine")]
use alondra_daemon_engine::{
    accounts, allow_always, provider_access, domain_agent_lifecycle, domain_messages, domain_orchestrator_reads,
    domain_orchestrator_tools, domain_transport, gate, launch_plans, live,
    node_close, node_exit, node_push, obligation_watch, options, sdk_handover,
    start_failures, untaken, usage_pause, usage_probe,
};
#[cfg(test)]
#[cfg(feature = "whole-engine")]
use alondra_engine_live::{contexts, sdk_live};
#[cfg(test)]
#[cfg(feature = "whole-engine")]
use alondra_engine_worktrees::{ended_worktrees, task_worktrees};
#[cfg(test)]
#[cfg(feature = "whole-engine")]
use alondra_engine_admission::{admission, machine_watch};
pub use alondra_engine_kernel_api::sdk_backend;
#[cfg(not(test))]
pub use alondra_engine_kernel_api::{domain_runtime, domain_store};
#[cfg(test)]
pub use alondra_engine_kernel::{domain_runtime, domain_store};

pub mod account_move;
pub mod auto_launch;
pub mod bg_handover;
pub mod domain_schedule_api;
pub mod domain_schedule_runner;
pub mod snooze_clock;
pub mod engine;
pub mod ended_hosts;
#[cfg(test)]
#[cfg(feature = "whole-engine")]
pub mod engine_assembly;
#[cfg(test)]
#[cfg(feature = "whole-engine")]
pub mod engine_fixtures;
#[cfg(test)]
#[cfg(feature = "whole-engine")]
#[path = "../../daemon-engine/src/opening.rs"]
pub mod engine_opening;
#[cfg(test)]
#[cfg(feature = "whole-engine")]
#[path = "../../daemon-engine/src/host_fixtures.rs"]
pub mod host_fixtures;
#[cfg(test)]
#[cfg(feature = "whole-engine")]
#[path = "../../daemon-engine/src/accounts_fixtures.rs"]
pub mod accounts_fixtures;
pub mod host_folders;
#[cfg(test)]
#[cfg(feature = "whole-engine")]
mod engine_tests;
pub mod idle_release;
pub(crate) mod launch_profile;
pub mod machine_hooks;
#[cfg(test)]
#[cfg(not(feature = "real-hosts"))]
pub mod model_fixture;
pub mod provider_transition;
pub mod spec_writes;
pub mod sdk_owner;
pub mod start_retries;
pub mod task_closer;
pub mod sdk_api;
pub mod wiring;
