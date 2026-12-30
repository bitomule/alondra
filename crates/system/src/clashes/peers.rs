// implements: clash-notice
//! The tasks whose work is compared with a task's: every other one until its work is merged or it
//! is cancelled, but the ones stacked with it.
use alondra_domain_model::{DomainState, PrState, Task, TaskId, TaskState, WorktreeEnd};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// Where the work of a task is read: its worktree, or its branch once the worktree was released.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) enum Tree {
    Live(PathBuf),
    Released { repository: PathBuf, branch: String },
}

impl Tree {
    pub(super) fn folder(&self) -> &Path {
        match self {
            Tree::Live(root) => root,
            Tree::Released { repository, .. } => repository,
        }
    }
}

pub(super) struct Peer {
    pub task: TaskId,
    pub title: String,
    /// Each tree, with the repository when it is already known.
    pub trees: Vec<(Tree, Option<PathBuf>)>,
}

fn counts(state: &DomainState, task: &Task) -> bool {
    if task.state == TaskState::Cancelled || task.cancelled() {
        return false;
    }
    let states: Vec<PrState> = task.pr_ids().filter_map(|id| state.pull_requests.get(id)).map(|pr| pr.state).collect();
    if states.contains(&PrState::Open) {
        return true;
    }
    !states.contains(&PrState::Merged) && task.state != TaskState::Done && !task.ending()
}

fn builds_on(state: &DomainState, task: &TaskId, on: &TaskId) -> bool {
    let mut seen = BTreeSet::new();
    let mut at = task;
    while let Some(stack) = state.tasks.get(at).and_then(|task| task.stack.as_ref()) {
        if stack.upstream_task == *on {
            return true;
        }
        if !seen.insert(at) {
            return false;
        }
        at = &stack.upstream_task;
    }
    false
}

fn released(path: &str, branch: &str) -> Option<(Tree, Option<PathBuf>)> {
    let repository = crate::worktrees_root::stored(Path::new(path))?.repository.canonicalize().ok()?;
    Some((Tree::Released { repository: repository.clone(), branch: branch.to_owned() }, None))
}

pub(super) fn of(state: &DomainState, own: &TaskId) -> Vec<Peer> {
    state.tasks.iter()
        .filter(|(id, task)| *id != own && counts(state, task) && !builds_on(state, own, id) && !builds_on(state, id, own))
        .filter_map(|(id, task)| {
            let trees: Vec<_> = task.worktrees.iter().filter_map(|(path, worktree)| match worktree.end {
                None => Some((Tree::Live(Path::new(path).canonicalize().unwrap_or_else(|_| PathBuf::from(path))), None)),
                Some(WorktreeEnd::ReleasedWhileIdle) => released(path, worktree.branch.as_deref()?),
                Some(_) => None,
            }).collect();
            (!trees.is_empty()).then(|| Peer { task: id.clone(), title: task.title.clone(), trees })
        })
        .collect()
}
