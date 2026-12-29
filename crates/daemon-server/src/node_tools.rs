// implements: antigravity-nodes
//! The notice Alondra's own MCP server gives when a node's agent starts it.
use crate::domain_bootstrap::DomainDaemon;
use crate::principal::Principal;
use alondra_domain_model::{AgentId, Command, CommandEnvelope, DomainError, PROTOCOL_VERSION};
use alondra_engine_ports::Runtime;
use axum::Json;
use axum::extract::{ConnectInfo, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use serde_json::json;
use std::net::SocketAddr;
use std::sync::Arc;

pub(crate) async fn route(State(state): State<Arc<DomainDaemon>>, ConnectInfo(peer): ConnectInfo<SocketAddr>, headers: HeaderMap) -> Response {
    let bearer = headers.get("authorization").and_then(|value| value.to_str().ok()).and_then(|value| value.strip_prefix("Bearer "));
    let Some(bearer) = bearer.filter(|_| crate::auth::is_local(&peer, &headers)) else {
        return crate::domain_api::domain_error(DomainError::new("forbidden", "A current node capability is required"));
    };
    match started(&*state.domain(), bearer) {
        Ok(()) => Json(json!({"ok": true})).into_response(),
        Err(error) => crate::domain_api::domain_error(error),
    }
}

/// The node of `bearer` has Alondra's tools; a node nobody waits to hear it from changes nothing.
pub(crate) fn started(domain: &dyn Runtime, bearer: &str) -> Result<(), DomainError> {
    let refused = || DomainError::new("forbidden", "A current node capability is required");
    let Principal::Agent { session_id, .. } = domain.resolve_bearer(bearer).map_err(|_| refused())? else { return Err(refused()) };
    let state = domain.state();
    let node = AgentId::from(session_id);
    let Some(task) = state.tasks.values().find(|task| !task.over() && task.agent_id.as_ref() == Some(&node)) else { return Ok(()) };
    let Some(tools) = task.node_tools.filter(|_| state.awaits_tools(&task.id)) else { return Ok(()) };
    domain.system_command(CommandEnvelope {
        protocol_version: PROTOCOL_VERSION,
        data_epoch: state.data_epoch.clone(),
        command_id: format!("tools-started-{}", alondra_foundation::random_hex(16)).into(),
        expected_revision: 0,
        command: Command::RecordToolsStarted { task_id: task.id.clone(), generation: tools.generation },
    }).map(drop)
}
