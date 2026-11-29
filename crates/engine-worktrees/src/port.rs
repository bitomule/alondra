//! The task worktrees as the rest of the engine asks for them, through `TaskWorktrees`.
use alondra_domain_model::{AgentId, Task, TaskId};
use alondra_engine_ports::Runtime;
use alondra_engine_ports::sdk::Work;
use alondra_engine_ports::task_worktrees::TaskWorktrees;

pub struct Port;

impl TaskWorktrees for Port {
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
        crate::task_worktrees::may_handle(runtime, path)
    }

    fn leftovers<'a>(&'a self, runtime: &'a dyn Runtime, task: &'a Task) -> Work<'a, Vec<(String, String)>> {
        Box::pin(crate::task_worktrees::leftovers(runtime, task))
    }

    fn release_all<'a>(&'a self, runtime: &'a dyn Runtime, task: &'a Task) -> Work<'a, anyhow::Result<Vec<(String, String)>>> {
        Box::pin(crate::task_worktrees::release_all(runtime, task))
    }

    fn sweep_cancelled<'a>(&'a self, runtime: &'a dyn Runtime) -> Work<'a, anyhow::Result<()>> {
        Box::pin(crate::cancelled_worktrees::sweep(runtime))
    }

    fn sweep_shells<'a>(&'a self, runtime: &'a dyn Runtime) -> Work<'a, anyhow::Result<usize>> {
        Box::pin(crate::task_worktrees::sweep_shells(runtime))
    }

    fn release_cancelled<'a>(&'a self, runtime: &'a dyn Runtime, task: &'a Task) -> Work<'a, anyhow::Result<()>> {
        Box::pin(crate::cancelled_worktrees::release_cancelled(runtime, task))
    }

    fn apply_cancelled_answers<'a>(&'a self, runtime: &'a dyn Runtime) -> Work<'a, anyhow::Result<()>> {
        Box::pin(crate::cancelled_worktrees::apply_answers(runtime))
    }
}
