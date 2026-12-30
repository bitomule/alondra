// implements: edit-notice
//! What a host says of the files its agent changes, answered with the notices of their specs and
//! of their clashes, and the detail an agent asks of a file or a rule.
use crate::domain_bootstrap::DomainDaemon;
use crate::locks::Poisonable as _;
use crate::principal::Principal;
use alondra_domain_model::{AgentId, DomainError, TaskId};
use alondra_engine_ports::Runtime;
use alondra_engine_ports::clashes::Clashed;
use alondra_engine_ports::edit_notices::{Asked, DetailQuery, NoticeLog, Session};
use anyhow::Result;
use axum::Json;
use axum::extract::{ConnectInfo, State, rejection::JsonRejection};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};
use std::net::SocketAddr;
use std::sync::Arc;

const STORE: &str = "the domain store";

struct Log(Arc<dyn Runtime>);

fn now() -> i64 {
    alondra_foundation::clock::now_millis()
}

impl NoticeLog for Log {
    fn known(&self, session: &str, agent: &str) -> Result<Vec<String>> {
        self.0.store().lock_or_exit(STORE).edit_notices_known(session, agent)
    }
    fn claim(&self, session: &Session, agent: &str, components: &[String]) -> Result<Vec<String>> {
        self.0.store().lock_or_exit(STORE).claim_edit_notices(&session.task, &session.session, agent, components, now())
    }
    fn forget(&self, session: &str, agent: &str) -> Result<()> {
        self.0.store().lock_or_exit(STORE).forget_edit_notices(session, agent)
    }
    fn clashes_known(&self, session: &str, agent: &str) -> Result<Vec<Clashed>> {
        self.0.store().lock_or_exit(STORE).clash_notices_known(session, agent)
    }
    fn claim_clashes(&self, session: &Session, agent: &str, clashes: &[Clashed]) -> Result<Vec<Clashed>> {
        self.0.store().lock_or_exit(STORE).claim_clash_notices(&session.task, &session.session, agent, clashes, now())
    }
    fn checkout(&self, session: &str, root: &str) -> Result<Option<String>> {
        self.0.store().lock_or_exit(STORE).edit_notice_checkout(session, root)
    }
    fn save_checkout(&self, session: &str, root: &str, state: &str) -> Result<()> {
        self.0.store().lock_or_exit(STORE).save_edit_notice_checkout(session, root, state, now())
    }
}

/// The session of a task's own node, and that task; none for a node without one.
fn session_of(domain: &dyn Runtime, bearer: &str) -> Result<Option<Session>, DomainError> {
    let refused = || DomainError::new("forbidden", "A current node capability is required");
    let Principal::Agent { session_id, .. } = domain.resolve_bearer(bearer).map_err(|_| refused())? else { return Err(refused()) };
    let task = domain.read().index().task_of_node(&AgentId::from(session_id.clone())).map(|task| task.0.clone());
    Ok(task.map(|task| Session { session: session_id, task }))
}

/// The notices for what a host says, of the rules first and then of the clashes, both read at once
/// so that neither waits for the other; the line of one that could not be made goes to the log.
pub(crate) fn told(domain: Arc<dyn Runtime>, bearer: &str, asked: Asked) -> Result<Value, DomainError> {
    let Some(session) = session_of(&*domain, bearer)? else { return Ok(json!({"notice": null})) };
    let log: Arc<dyn NoticeLog> = Arc::new(Log(domain.clone()));
    let answers = std::thread::scope(|scope| {
        let clashes = domain.ports().clash_notices()
            .map(|port| {
            let (state, session, asked, log) = (domain.state(), &session, asked.clone(), log.clone());
            scope.spawn(move || port.notice(state, session, asked, log))
        });
        let rules = domain.ports().edit_notices().map(|port| port.notice(&session, asked.clone(), log.clone()));
        [rules, clashes.map(|thread| thread.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic)))]
    });
    let mut notices = Vec::new();
    for answer in answers.into_iter().flatten() {
        if let Some(problem) = &answer.problem {
            eprintln!("{problem}");
        }
        notices.extend(answer.notice);
    }
    Ok(json!({"notice": (!notices.is_empty()).then(|| notices.join("\n\n"))}))
}

/// The detail of a file or a rule, read in the worktrees of the node's task.
pub(crate) fn detail(domain: &dyn Runtime, bearer: &str, query: DetailQuery) -> Result<Value, DomainError> {
    let session = session_of(domain, bearer)?.ok_or_else(|| DomainError::new("not_assigned", "Only the node of a task reads its specs"))?;
    let task = TaskId::from(session.task);
    let state = domain.state();
    let off = || DomainError::new("specs_off", "This project does not use specs");
    let worktrees = domain.ports().spec_worktrees().ok_or_else(off)?;
    let own = worktrees.own(&state, &task).ok_or_else(off)?;
    let notices = domain.ports().edit_notices().ok_or_else(off)?;
    notices.detail(&own, &worktrees.all(&state, &task), &query).map_err(|refused| DomainError::new(refused.code, refused.message))
}

fn bearer(peer: &SocketAddr, headers: &HeaderMap) -> Option<String> {
    headers.get("authorization").and_then(|value| value.to_str().ok()).and_then(|value| value.strip_prefix("Bearer "))
        .filter(|_| crate::auth::is_local(peer, headers)).map(str::to_owned)
}

async fn serve<T: Send + 'static>(
    state: &DomainDaemon, peer: SocketAddr, headers: &HeaderMap, body: Result<Json<T>, JsonRejection>,
    answer: impl FnOnce(Arc<dyn Runtime>, &str, T) -> Result<Value, DomainError> + Send + 'static,
) -> Response {
    let Some(bearer) = bearer(&peer, headers) else {
        return crate::domain_api::domain_error(DomainError::new("forbidden", "A current node capability is required"));
    };
    let Ok(Json(query)) = body else { return crate::domain_api::domain_error(DomainError::new("invalid_input", "Invalid request")) };
    let domain = state.domain();
    match alondra_core::clock::spawn_blocking(move || answer(domain, &bearer, query)).await {
        Ok(Ok(answer)) => Json(answer).into_response(),
        Ok(Err(error)) => crate::domain_api::domain_error(error),
        Err(_) => crate::domain_api::domain_error(DomainError::new("storage_unavailable", "The specs could not be read")),
    }
}

pub(crate) async fn notice(
    State(state): State<Arc<DomainDaemon>>, ConnectInfo(peer): ConnectInfo<SocketAddr>, headers: HeaderMap, body: Result<Json<Asked>, JsonRejection>,
) -> Response {
    serve(&state, peer, &headers, body, told).await
}

pub(crate) async fn rules(
    State(state): State<Arc<DomainDaemon>>, ConnectInfo(peer): ConnectInfo<SocketAddr>, headers: HeaderMap, body: Result<Json<DetailQuery>, JsonRejection>,
) -> Response {
    serve(&state, peer, &headers, body, |domain, bearer, query| detail(&*domain, bearer, query)).await
}
