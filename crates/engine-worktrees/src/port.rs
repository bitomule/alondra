// implements: task-close
//! The task worktrees as the rest of the engine asks for them, through `TaskWorktrees`.
use std::sync::atomic::{AtomicBool, Ordering};

use alondra_domain_model::{AgentId, Task, TaskId};
use alondra_engine_ports::Runtime;
use alondra_engine_ports::sdk::Work;
use alondra_engine_ports::task_worktrees::TaskWorktrees;

#[derive(Default)]
pub struct Port {
    turn_ended: AtomicBool,
    /// Held over a sweep of orphan folders, so two never ask about the same one.
    orphans: tokio::sync::Mutex<()>,
}

impl TaskWorktrees for Port {
    fn sweep_orphans<'a>(&'a self, runtime: &'a dyn Runtime) -> Work<'a, anyhow::Result<()>> {
        Box::pin(async move {
            let _one = self.orphans.lock().await;
            crate::ended_worktrees::sweep_orphans(runtime).await
        })
    }

    fn orchestrator_turn_ended(&self) {
        self.turn_ended.store(true, Ordering::SeqCst);
    }

    fn sweep_orphans_after_turn<'a>(&'a self, runtime: &'a dyn Runtime) -> Work<'a, anyhow::Result<()>> {
        Box::pin(async move {
            match self.turn_ended.swap(false, Ordering::SeqCst) {
                true => self.sweep_orphans(runtime).await,
                false => Ok(()),
            }
        })
    }

    fn ready<'a>(&'a self, runtime: &'a dyn Runtime, path: &'a str) -> Work<'a, anyhow::Result<()>> {
        Box::pin(crate::task_worktrees::ready(runtime, path))
    }

    fn record_from_hook(&self, runtime: &dyn Runtime, agent: &AgentId, payload: &serde_json::Value) -> anyhow::Result<()> {
        crate::task_worktrees::record_from_hook(runtime, agent, payload)
    }

    fn heir(&self, runtime: &dyn Runtime, task: &Task, path: &str) -> anyhow::Result<Option<TaskId>> {
        crate::task_worktrees::heir(runtime, task, path)
    }

    fn may_handle(&self, runtime: &dyn Runtime, path: &str) -> Result<(), String> {
        crate::task_worktrees::may_handle(runtime, path).map_err(|why| why.to_string())
    }

    fn leftovers<'a>(&'a self, runtime: &'a dyn Runtime, task: &'a Task) -> Work<'a, Vec<(String, String)>> {
        Box::pin(crate::task_worktrees::leftovers(runtime, task))
    }

    fn release_all<'a>(&'a self, runtime: &'a dyn Runtime, task: &'a Task) -> Work<'a, anyhow::Result<()>> {
        Box::pin(crate::ended_worktrees::release_all(runtime, task))
    }

    fn release_idle<'a>(&'a self, runtime: &'a dyn Runtime, task: &'a TaskId) -> Work<'a, anyhow::Result<(usize, u64)>> {
        Box::pin(async move { crate::idle_worktrees::release(runtime, task).await.map(|freed| (freed.worktrees, freed.bytes)) })
    }

    fn restore_idle<'a>(&'a self, runtime: &'a dyn Runtime, task: &'a TaskId) -> Work<'a, anyhow::Result<Option<String>>> {
        Box::pin(crate::idle_worktrees::restore(runtime, task))
    }

    fn relocate<'a>(&'a self, runtime: &'a dyn Runtime, task: &'a TaskId, root: &'a alondra_core::options::WorktreesRoot) -> Work<'a, anyhow::Result<usize>> {
        Box::pin(crate::relocation::relocate(runtime, task, root))
    }

    fn finish_relocations<'a>(&'a self, runtime: &'a dyn Runtime) -> Work<'a, anyhow::Result<()>> {
        Box::pin(crate::relocation::finish(runtime))
    }

    fn lock_open<'a>(&'a self, runtime: &'a dyn Runtime) -> Work<'a, ()> {
        Box::pin(crate::ended_worktrees::lock_open(runtime))
    }

    fn sweep_ended<'a>(&'a self, runtime: &'a dyn Runtime) -> Work<'a, anyhow::Result<()>> {
        Box::pin(crate::ended_worktrees::sweep(runtime))
    }

    fn sweep_shells<'a>(&'a self, runtime: &'a dyn Runtime) -> Work<'a, anyhow::Result<usize>> {
        Box::pin(crate::task_worktrees::sweep_shells(runtime))
    }

    fn settle<'a>(&'a self, runtime: &'a dyn Runtime) -> Work<'a, anyhow::Result<()>> {
        Box::pin(crate::ended_worktrees::settle(runtime))
    }
}
