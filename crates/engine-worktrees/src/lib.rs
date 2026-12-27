// implements: task-close
//! The engine's worktrees: the one each task's node works in, recorded as the task's and released
//! once it is gone, those of ended tasks, and the startup moves of HOME files to their current
//! names. It sits on `engine-kernel` and names no other engine subsystem; the rest of the engine
//! asks for it through the port `TaskWorktrees`, which `wire` gives the registry.

#[cfg(test)]
#[path = "../../test_support.rs"]
pub mod test_support;

#[macro_use]
extern crate alondra_foundation;

use alondra_daemon_support::{domain_cutover, locks};

pub mod ended_worktrees;
pub mod home_renames;
pub mod idle_worktrees;
pub mod port;
pub mod relocation;
pub mod task_worktrees;

/// Gives the registry the task worktrees.
pub fn wire(registry: &alondra_engine_ports::Registry) {
    registry.provide::<dyn alondra_engine_ports::task_worktrees::TaskWorktrees>(std::sync::Arc::new(port::Port::default()));
}
