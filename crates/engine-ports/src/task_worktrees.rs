// implements: task-close
//! What the engine asks of the worktrees each task's nodes work in, which `engine-worktrees`
//! provides: whether one is ready for a node, the ones a node's tools made, who inherits one, and
//! their release once the task ends or is cancelled.
use crate::Runtime;
use crate::sdk::Work;
use alondra_domain_model::{AgentId, Task, TaskId};
use std::sync::Arc;

pub trait TaskWorktrees: Send + Sync {
    /// Makes sure the worktree at `path` is ready for a node.
    fn ready<'a>(&'a self, runtime: &'a dyn Runtime, path: &'a str) -> Work<'a, anyhow::Result<()>>;
    /// Records as its task's the worktree a tool of `agent` made, as its hook `payload` reports it.
    fn record_from_hook(&self, runtime: &dyn Runtime, agent: &AgentId, payload: &serde_json::Value) -> anyhow::Result<()>;
    /// The open task that inherits the worktree at `path` from `task`, recorded as its own.
    fn heir(&self, runtime: &dyn Runtime, task: &Task, path: &str) -> anyhow::Result<Option<TaskId>>;
    /// Whether Alondra may handle the worktree at `path`; why not otherwise.
    fn may_handle(&self, runtime: &dyn Runtime, path: &str) -> Result<(), String>;
    /// What each worktree of `task` still holds that no remote has, by path.
    fn leftovers<'a>(&'a self, runtime: &'a dyn Runtime, task: &'a Task) -> Work<'a, Vec<(String, String)>>;
    /// Releases every worktree of `task`, which is ending.
    fn release_all<'a>(&'a self, runtime: &'a dyn Runtime, task: &'a Task) -> Work<'a, anyhow::Result<()>>;
    /// Removes the worktrees of `task`, which waits with no agent running, that hold no work of their
    /// own, keeping their branches; how many went and their bytes.
    fn release_idle<'a>(&'a self, runtime: &'a dyn Runtime, task: &'a TaskId) -> Work<'a, anyhow::Result<(usize, u64)>>;
    /// Makes again, at the same paths, the worktrees of `task` released while it waited. The base
    /// one was made from when its branch was gone.
    fn restore_idle<'a>(&'a self, runtime: &'a dyn Runtime, task: &'a TaskId) -> Work<'a, anyhow::Result<Option<String>>>;
    /// Moves to the worktrees folder `root` the worktrees of `task` that are not in it. The caller
    /// keeps every agent process of the task out until it ends. How many moved.
    fn relocate<'a>(&'a self, runtime: &'a dyn Runtime, task: &'a TaskId, root: &'a alondra_core::options::WorktreesRoot) -> Work<'a, anyhow::Result<usize>>;
    /// Deletes the originals of moved worktrees that a daemon stopped before deleting.
    fn finish_relocations<'a>(&'a self, runtime: &'a dyn Runtime) -> Work<'a, anyhow::Result<()>>;
    /// Locks the worktree of each open task that is not locked yet.
    fn lock_open<'a>(&'a self, _runtime: &'a dyn Runtime) -> Work<'a, ()> {
        Box::pin(async {})
    }
    /// Releases what ended tasks still have on disk.
    fn sweep_ended<'a>(&'a self, runtime: &'a dyn Runtime) -> Work<'a, anyhow::Result<()>>;
    /// Deletes the subagent folders no task holds and asks about the ones with unsaved work.
    fn sweep_orphans<'a>(&'a self, _runtime: &'a dyn Runtime) -> Work<'a, anyhow::Result<()>> {
        Box::pin(async { Ok(()) })
    }
    /// Notes that a turn of the orchestrator ended: the next pass looks for orphan folders.
    fn orchestrator_turn_ended(&self) {}
    /// Sweeps the orphan folders when a turn of the orchestrator ended since the last time.
    fn sweep_orphans_after_turn<'a>(&'a self, _runtime: &'a dyn Runtime) -> Work<'a, anyhow::Result<()>> {
        Box::pin(async { Ok(()) })
    }
    /// Deletes what ended tasks left of their worktrees once git removed the contents; how many went.
    fn sweep_shells<'a>(&'a self, runtime: &'a dyn Runtime) -> Work<'a, anyhow::Result<usize>>;
    /// Deletes what the user chose to delete and releases what archived tasks still have.
    fn settle<'a>(&'a self, runtime: &'a dyn Runtime) -> Work<'a, anyhow::Result<()>>;
}

/// The registry's task worktrees.
pub fn of(registry: &crate::Registry) -> Arc<dyn TaskWorktrees> {
    registry.port::<dyn TaskWorktrees>().expect("engine-worktrees gives the registry the task worktrees")
}
