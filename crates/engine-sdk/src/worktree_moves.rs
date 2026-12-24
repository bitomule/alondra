// implements: worktree-volume
//! Moves into the configured worktrees folder the worktrees open tasks have outside it, one at a
//! time, each while no agent process has its task. A resting agent process is closed for it at once;
//! the task's next message resumes the session in the new folder. What failed is tried again when
//! its task changes: nothing here waits on a clock.
use crate::engine::EngineOf as _;
use crate::sdk_owner::{SdkOwners as _, WorktreeMoving, being_retaken};
use alondra_core::options::WorktreesRoot;
use alondra_domain_model::{DomainState, Task, TaskId};
use alondra_engine_kernel_api::sdk_backend::SdkOf as _;
use alondra_engine_ports::Runtime;
use alondra_engine_ports::worktrees::to_move;
use std::collections::HashMap;
use std::sync::Arc;

/// What a move that failed was tried with: it is tried again once any of it is another.
#[derive(PartialEq)]
struct Tried {
    root: WorktreesRoot,
    task: Task,
    revision: Option<u64>,
}

/// The moves that failed, by task.
#[derive(Default)]
pub struct Moves(HashMap<TaskId, Tried>);

fn tried(state: &DomainState, task: &Task, root: &WorktreesRoot) -> Tried {
    Tried { root: root.clone(), task: task.clone(), revision: state.lifecycle_of(&task.id).ok().map(|lifecycle| lifecycle.revision()) }
}

/// Whether no agent process has the task: it has no node, or its session waits with no host.
fn without_agent(state: &DomainState, task: &Task) -> bool {
    task.agent_id.is_none() || state.lifecycle_of(&task.id).is_ok_and(|lifecycle| lifecycle.host_released())
}

/// Looks once at every open task with a worktree outside the folder: moves those no agent process
/// has and asks to close the agent process of those that rest. How many worktrees moved.
pub async fn pass(domain: &Arc<dyn Runtime>, moves: &mut Moves) -> usize {
    let root = alondra_engine_ports::options::options_at(domain.home()).ok().and_then(|options| options.worktrees_root);
    let Some(root) = root else { return 0 };
    let worktrees = domain.ports().worktrees();
    let state = domain.state();
    let waiting: Vec<TaskId> = state.tasks.values()
        .filter(|task| !task.over() && !task.ending() && (!state.in_cleanup(task) || state.post_merge_owed(task)) && !state.node_closing(task)
            && to_move(&state, task, &root, &*worktrees).next().is_some() && !state.commands_use_worktree(&task.id))
        .map(|task| task.id.clone()).collect();
    moves.0.retain(|task, _| waiting.contains(task));
    drop(state);
    let mut moved = 0;
    for id in waiting {
        let state = domain.state();
        let Some(task) = state.tasks.get(&id) else { continue };
        let now = tried(&state, task, &root);
        if moves.0.get(&id) == Some(&now) {
            continue;
        }
        if !without_agent(&state, task) {
            if let Some(agent) = task.agent_id.as_ref().filter(|agent| domain.owns_sdk_host(agent) && state.host_releasable(&id)) {
                domain.ask_to_release_host(agent);
            }
            continue;
        }
        drop(state);
        if being_retaken(&**domain, &id) {
            continue;
        }
        let Some(_launching) = domain.engine().begin_launch(&id) else { continue };
        let Some(_moving) = WorktreeMoving::begin(domain, &id) else { continue };
        match domain.engine().relocate_worktrees(&id, &root).await {
            Ok(count) => {
                moved += count;
                let state = domain.state();
                if let Some(task) = state.tasks.get(&id).filter(|task| to_move(&state, task, &root, &*worktrees).next().is_some()) {
                    moves.0.insert(id, tried(&state, task, &root));
                }
            }
            Err(error) => {
                log!("a worktree of {id} did not move, and is tried again when the task changes: {error:#}");
                let state = domain.state();
                if let Some(task) = state.tasks.get(&id) {
                    moves.0.insert(id, tried(&state, task, &root));
                }
            }
        }
    }
    moved
}

pub async fn run(domain: Arc<dyn Runtime>) {
    if domain.sdk().is_none() {
        return;
    }
    let mut changed = domain.subscribe();
    if let Err(error) = domain.engine().finish_worktree_relocations().await {
        log!("could not delete what the moves of worktrees left: {error:#}");
    }
    let mut moves = Moves::default();
    loop {
        pass(&domain, &mut moves).await;
        if changed.changed().await.is_err() {
            return;
        }
    }
}
