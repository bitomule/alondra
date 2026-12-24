// implements: worktree-volume
//! The worktrees Claude Code asks for while a node works (an isolated subagent, `EnterWorktree`),
//! through the plugin's `WorktreeCreate` and `WorktreeRemove` hooks: the daemon makes them in the
//! worktrees folder and records them as the task's as it does.
use crate::domain_bootstrap::DomainDaemon;
use crate::principal::Principal;
use alondra_domain_model::{Command, CommandEnvelope, DomainError, PROTOCOL_VERSION, Task, TaskId, WorktreeEnd, WorktreeOrigin};
use alondra_engine_ports::Runtime;
use alondra_engine_ports::worktrees::{LaunchError, TaskWorktree, root_for, subagent_name};
use axum::Json;
use axum::extract::{ConnectInfo, State, rejection::JsonRejection};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde_json::{Value, json};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Asked {
    Create { cwd: PathBuf, name: String, #[serde(default)] from_head: bool },
    Remove { path: String },
}

pub(crate) async fn route(
    State(state): State<Arc<DomainDaemon>>, ConnectInfo(peer): ConnectInfo<SocketAddr>, headers: HeaderMap,
    body: Result<Json<Asked>, JsonRejection>,
) -> Response {
    let bearer = headers.get("authorization").and_then(|value| value.to_str().ok()).and_then(|value| value.strip_prefix("Bearer "));
    let Some(bearer) = bearer.filter(|_| crate::auth::is_local(&peer, &headers)) else {
        return crate::domain_api::domain_error(DomainError::new("forbidden", "A current node capability is required"));
    };
    let Ok(Json(asked)) = body else { return crate::domain_api::domain_error(DomainError::new("invalid_input", "Invalid worktree request")) };
    match serve(&*state.domain(), bearer, asked).await {
        Ok(answer) => Json(answer).into_response(),
        Err(error) => crate::domain_api::domain_error(error),
    }
}

pub(crate) async fn serve(domain: &dyn Runtime, bearer: &str, asked: Asked) -> Result<Value, DomainError> {
    let task = task_of(domain, bearer)?;
    match asked {
        Asked::Create { cwd, name, from_head } => create(domain, &task, cwd, &name, from_head).await,
        Asked::Remove { path } => remove(domain, &task, path).await,
    }
}

fn task_of(domain: &dyn Runtime, bearer: &str) -> Result<Task, DomainError> {
    let refused = || DomainError::new("forbidden", "A current node capability is required");
    let Principal::Agent { session_id, .. } = domain.resolve_bearer(bearer).map_err(|_| refused())? else { return Err(refused()) };
    domain.state().tasks.values()
        .find(|task| !task.state.terminal() && task.agent_id.as_ref().is_some_and(|agent| agent.0 == session_id))
        .cloned()
        .ok_or_else(|| DomainError::new("not_assigned", "Only the node of an open task makes worktrees for it"))
}

async fn create(domain: &dyn Runtime, task: &Task, cwd: PathBuf, name: &str, from_head: bool) -> Result<Value, DomainError> {
    let name = subagent_name(name).ok_or_else(|| DomainError::new("invalid_input", "A worktree name has only letters, digits, dots, dashes and underscores, in parts separated by /"))?;
    let configured = alondra_engine_ports::options::options_at(domain.home())
        .map_err(|_| DomainError::new("storage_unavailable", "Alondra's settings could not be read"))?.worktrees_root;
    let worktrees = domain.ports().worktrees();
    let refused = |why| match why {
        LaunchError::Storage(why) => DomainError::new("worktrees_unavailable", why),
        why => DomainError::new("worktree_failed", why.to_string()),
    };
    let root = root_for(&*worktrees, domain.home(), configured).await.map_err(refused)?;
    let dir = worktrees.isolate_subagent(&cwd, &task.id.0, &name, from_head, root.as_ref()).await.map_err(refused)?;
    let path = dir.to_str().ok_or_else(|| DomainError::new("worktree_failed", "The worktree path is not valid UTF-8"))?.to_owned();
    let origin = if name.starts_with("agent-") { WorktreeOrigin::Subagent } else { WorktreeOrigin::Entered };
    let record = Command::RecordTaskWorktree { task_id: task.id.clone(), path: path.clone(), origin, branch: Some(format!("worktree-{name}")) };
    execute(domain, record)?;
    Ok(json!({"path": path}))
}

async fn remove(domain: &dyn Runtime, task: &Task, path: String) -> Result<Value, DomainError> {
    let asked_for = task.worktrees.get(&path)
        .is_some_and(|worktree| worktree.end.is_none() && matches!(worktree.origin, WorktreeOrigin::Subagent | WorktreeOrigin::Entered));
    if !asked_for {
        return Err(DomainError::new("not_found", format!("{path} is not a worktree this task made for a subagent or with EnterWorktree")));
    }
    let released = domain.ports().worktrees().release_finished_worktree(path.as_ref(), None, false, false).await
        .map_err(|why| DomainError::new("worktree_failed", why))?;
    match released {
        TaskWorktree::Removed { .. } | TaskWorktree::Absent => {}
        TaskWorktree::Unsaved(left) => return Err(DomainError::new("worktree_unsaved", format!("{left}: Alondra keeps it; commit and push that work first"))),
        TaskWorktree::Unavailable(why) => return Err(DomainError::new("worktrees_unavailable", why)),
        TaskWorktree::NotAlondras => return Err(DomainError::new("worktree_failed", format!("{path} is not a worktree Alondra can remove"))),
    }
    execute(domain, Command::ReleaseTaskWorktree { task_id: task.id.clone(), path, end: WorktreeEnd::Removed })?;
    Ok(json!({"removed": true}))
}

fn execute(domain: &dyn Runtime, command: Command) -> Result<(), DomainError> {
    let envelope = CommandEnvelope {
        protocol_version: PROTOCOL_VERSION,
        data_epoch: domain.state().data_epoch.clone(),
        command_id: format!("worktree-{}", alondra_foundation::random_hex(16)).into(),
        expected_revision: 0,
        command,
    };
    domain.system_command(envelope).map(drop)
}
