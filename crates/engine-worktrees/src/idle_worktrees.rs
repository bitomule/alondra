// implements: task-close
//! The worktree of a task that waits with no node. Its folder goes while nothing of the task's own
//! is in it (no uncommitted or untracked file, no commit that neither a remote nor the default branch has),
//! its branch stays, and the folder comes back at the same path before the task's agent starts
//! again. A worktree with work of its own, that another program locked, where a command of the task's node
//! runs or where Alondra updates its pull request or runs the tests that left expired, is never touched.
use std::path::Path;

use alondra_domain_model::{Command, DomainState, TaskId, WorktreeEnd, WorktreeOrigin};
use alondra_engine_ports::Runtime;
use alondra_engine_kernel_api::domain_runtime::RuntimeRecords as _;
use alondra_engine_ports::worktrees::{Recreated, TaskWorktree, slug};
use alondra_foundation::locks::Poisonable as _;
use alondra_view_model::Lang;
use anyhow::{Result, anyhow};

/// What a release removed: how many worktrees and their bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Freed {
    pub worktrees: usize,
    pub bytes: u64,
}

/// Held while a worktree is released and while one is made again, so a resume that lands during a
/// release finds the folder gone and makes it again, never the reverse.
static IDLE_WORKTREES: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Whether a command of the node of `task` uses its worktree: it runs, or its outcome is still on its
/// way to the node. The message is looked for before the state: once delivered it is an input there.
fn commands_use_worktree(domain: &dyn Runtime, task: &TaskId) -> Result<bool> {
    let owed = domain.store().lock_or_exit("the domain store").owes_node_a_message(task)?;
    let state = domain.state();
    Ok(state.commands_use_worktree(task) || (owed && state.tasks.get(task).is_some_and(|own| !own.command_runs.is_empty())))
}

fn pull_request_uses_worktree(domain: &dyn Runtime, task: &TaskId) -> bool {
    domain.ports().branch_update_claims().use_worktree(&domain.state(), task)
}

/// Removes each worktree of `task` that Alondra made for it, in the folder named after it, that holds
/// no work of its own, and records it as released while idle. One that approved specs are about to be
/// written in stays, and so does one another program locked. The caller knows no agent of the task runs.
pub async fn release(domain: &dyn Runtime, task: &TaskId) -> Result<Freed> {
    let _here = crate::relocation::in_place(task).await;
    let _held = IDLE_WORKTREES.lock().await;
    let used = commands_use_worktree(domain, task)?;
    let state = domain.state();
    let Some(own) = state.tasks.get(task).filter(|own| !own.over() && !own.ending() && own.specs.due().is_empty()) else { return Ok(Freed::default()) };
    if used {
        log!("keeping the worktrees of {task} while it waits: a command of its node uses them");
        return Ok(Freed::default());
    }
    if pull_request_uses_worktree(domain, task) {
        log!("keeping the worktrees of {task} while it waits: Alondra works on its pull request in them");
        return Ok(Freed::default());
    }
    // A turn that holds its slot is about to start its agent here, and may have looked at the folder already.
    let starts_its_turn = |state: &DomainState| state.tasks.get(task).is_some_and(|own| own.owns_slot()
        && own.agent_id.as_ref().is_some_and(|agent| !state.paused_nodes().contains_key(agent)))
        && state.lifecycle_of(task).is_ok_and(|lifecycle| !lifecycle.pending_inputs().is_empty());
    if starts_its_turn(&state) {
        return Ok(Freed::default());
    }
    let name = slug(&task.0);
    let paths: Vec<(String, Option<String>)> = own.open_worktrees()
        .filter(|(path, worktree)| matches!(worktree.origin, WorktreeOrigin::Task | WorktreeOrigin::Inherited)
            && Path::new(path.as_str()).file_name().is_some_and(|folder| folder == name.as_str())
            && state.worktree_held_by_other(path, task).is_none())
        .map(|(path, worktree)| (path.clone(), worktree.branch.clone())).collect();
    let execution = |state: &DomainState| state.lifecycle_of(task).ok()
        .map(|lifecycle| (lifecycle.pending_inputs().len(), lifecycle.host_released(), lifecycle.takeover(), lifecycle.activity()));
    let looked_at = execution(&state);
    drop(state);
    let worktrees = domain.ports().worktrees();
    let mut freed = Freed::default();
    for (path, recorded) in paths {
        let dir = Path::new(&path);
        if !worktrees.exists(dir) || worktrees.unreachable_link(dir).is_some() || crate::task_worktrees::may_handle(domain, &path).is_err() {
            continue;
        }
        if worktrees.locked_by_another(dir) {
            log!("keeping the worktree {path} of {task} while it waits: another program locked it");
            continue;
        }
        let work = worktrees.own_work(dir).await.map_err(|why| anyhow!(why))?;
        if !work.nothing() {
            log!("keeping the worktree {path} of {task} while it waits: {} uncommitted file(s), {} commit(s) of its own", work.files, work.commits);
            continue;
        }
        let branch = worktrees.branch_in(dir).await;
        if commands_use_worktree(domain, task)? || pull_request_uses_worktree(domain, task) || execution(&domain.state()) != looked_at || starts_its_turn(&domain.state()) {
            break;
        }
        if branch.is_some() && branch != recorded {
            domain.execute_system_command(Command::RecordTaskWorktree { task_id: task.clone(), path: path.clone(), origin: WorktreeOrigin::Task, branch: branch.clone() })
                .map_err(|error| anyhow!("{error}"))?;
        }
        let bytes = match worktrees.remove_linked(dir).await {
            Ok(TaskWorktree::Removed { freed }) => Some(freed),
            Ok(TaskWorktree::Absent) => None,
            Ok(_) => continue,
            Err(why) if worktrees.exists(dir) => return Err(anyhow!("the worktree {path} of {task} could not be released: {why}")),
            Err(why) => {
                log!("part of the released worktree {path} of {task} stays on disk until its next deletion: {why}");
                Some(0)
            }
        };
        if let Some(bytes) = bytes {
            log!("released the worktree {path} of {task}: it waits with no agent or command running and holds no work of its own; its branch {} stays and {} freed",
                branch.or(recorded).as_deref().unwrap_or("(none)"), alondra_core::machine_incident::bytes_text(bytes, Lang::En));
            freed.worktrees += 1;
            freed.bytes += bytes;
        }
        domain.execute_system_command(Command::ReleaseTaskWorktree { task_id: task.clone(), path, end: WorktreeEnd::ReleasedWhileIdle })
            .map_err(|error| anyhow!("{error}"))?;
    }
    Ok(freed)
}

/// Makes again, at the same path and on the branch it had, each worktree of `task` released while it
/// waited, and records it as the task's again: one another program made again meanwhile is no
/// worktree and is made whole. The base one was made from when its branch was gone. Git's refusal is
/// a `LaunchError` in the chain of the error.
pub async fn restore(domain: &dyn Runtime, task: &TaskId) -> Result<Option<String>> {
    let _here = crate::relocation::in_place(task).await;
    let _held = IDLE_WORKTREES.lock().await;
    let released: Vec<(String, Option<String>)> = domain.state().tasks.get(task).filter(|own| !own.over())
        .map(|own| own.worktrees.iter().filter(|(_, worktree)| worktree.end == Some(WorktreeEnd::ReleasedWhileIdle))
            .map(|(path, worktree)| (path.clone(), worktree.branch.clone())).collect())
        .unwrap_or_default();
    let worktrees = domain.ports().worktrees();
    let mut from_base = None;
    for (path, branch) in released {
        let dir = Path::new(&path);
        if !worktrees.exists(dir) || worktrees.is_broken(dir) {
            let made = worktrees.recreate(dir, &slug(&task.0), branch.as_deref()).await
                .map_err(|why| anyhow::Error::new(why).context(format!("the worktree {path} of {task} could not be made again")))?;
            if let Recreated::FromBase(base) = made {
                from_base = Some(base);
            }
        }
        let branch = worktrees.branch_in(dir).await;
        domain.execute_system_command(Command::RecordTaskWorktree { task_id: task.clone(), path: path.clone(), origin: WorktreeOrigin::Task, branch })
            .map_err(|error| anyhow!("{error}"))?;
        log!("made the worktree {path} of {task} again for its next turn");
    }
    Ok(from_base)
}
