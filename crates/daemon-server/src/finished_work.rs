// implements: finished-work/access
// implements: finished-work/usage
//! The search of finished work as the orchestrator and the agents ask for it: what each may reach
//! comes from its credential, and each use is counted. A list of setbacks goes through here too.
use crate::domain_bootstrap::DomainDaemon;
use crate::locks::Poisonable as _;
use crate::principal::Principal;
use alondra_domain_model::{AgentId, DomainError};
use alondra_engine_ports::Runtime;
use alondra_engine_ports::finished_work::{DEFAULT_RESULTS, FinishedWork, Opening, Reach, Reader, Search, SetbackSearch, Use};
use axum::Json;
use axum::extract::{ConnectInfo, RawQuery, State, rejection::JsonRejection};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde_json::Value;
use std::net::SocketAddr;
use std::sync::Arc;

const STORE: &str = "the domain store";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SearchQuery {
    #[serde(default)]
    words: String,
    #[serde(default)]
    setbacks: bool,
    #[serde(default)]
    since: Option<String>,
    #[serde(default)]
    until: Option<String>,
    #[serde(default)]
    project: Option<String>,
    #[serde(default)]
    limit: Option<usize>,
    #[serde(default)]
    offset: usize,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct OpenQuery {
    reference: String,
    #[serde(default)]
    offset: usize,
}

fn reader(domain: &dyn Runtime, bearer: &str) -> Result<(Reader, Reach, Option<String>), DomainError> {
    let refused = || DomainError::new("forbidden", "A current node or orchestrator capability is required");
    match domain.resolve_bearer(bearer).map_err(|_| refused())? {
        Principal::Orchestrator { .. } => Ok((Reader::Orchestrator, Reach::Everything, None)),
        Principal::Agent { session_id, .. } => {
            let read = domain.read();
            let task = read.index().task_of_node(&AgentId::from(session_id)).cloned().ok_or_else(refused)?;
            let project = domain.state().tasks.get(&task).and_then(|task| task.project.clone())
                .ok_or_else(|| DomainError::new("no_project", "Your task belongs to no project, so it has no finished work to search"))?;
            Ok((Reader::Agent, Reach::Project(project), Some(task.0)))
        }
        _ => Err(refused()),
    }
}

fn finished_work(domain: &dyn Runtime) -> Result<Arc<dyn FinishedWork>, DomainError> {
    domain.store().lock_or_exit(STORE).finished_work().ok_or_else(|| DomainError::new("search_unavailable", "Finished work cannot be searched here"))
}

fn count(domain: &dyn Runtime, reader: Reader, used: Use) {
    if let Err(error) = domain.store().lock_or_exit(STORE).count_finished_work_use(reader, used, alondra_core::now_millis()) {
        eprintln!("a use of the search of finished work was not counted: {error:#}");
    }
}

fn answered(value: impl serde::Serialize) -> Result<Value, DomainError> {
    serde_json::to_value(value).map_err(|error| DomainError::new("search_unavailable", error.to_string()))
}

fn searched(domain: &dyn Runtime, bearer: &str, query: SearchQuery) -> Result<Value, DomainError> {
    let (reader, reach, task) = reader(domain, bearer)?;
    let reach = match (query.project, reader) {
        (None, _) => reach,
        (Some(project), Reader::Orchestrator) => Reach::Project(project),
        (Some(_), Reader::Agent) => return Err(DomainError::new("forbidden", "An agent searches only the project of its task")),
    };
    let (offset, limit) = (query.offset, query.limit.unwrap_or(DEFAULT_RESULTS));
    let (total, found) = if query.setbacks {
        if !query.words.is_empty() {
            return Err(DomainError::new("invalid_input", "Send words or setbacks, not both"));
        }
        let search = SetbackSearch { since: query.since, until: query.until, task, reach, offset, limit, now: alondra_core::now_millis() };
        let listed = finished_work(domain)?.setbacks(&search)?;
        (listed.found.total, answered(listed))
    } else {
        if query.since.is_some() || query.until.is_some() {
            return Err(DomainError::new("invalid_input", "since and until go with setbacks"));
        }
        let found = finished_work(domain)?.search(&Search { words: query.words, reach, offset, limit })?;
        (found.total, answered(found))
    };
    if offset == 0 {
        count(domain, reader, Use::Search { found: total > 0 });
    }
    found
}

fn opened(domain: &dyn Runtime, bearer: &str, query: OpenQuery) -> Result<Value, DomainError> {
    let (reader, reach, _) = reader(domain, bearer)?;
    let opening = Opening { reference: query.reference, reach, offset: query.offset };
    let opened = finished_work(domain)?.open(&opening)?;
    if opening.offset == 0 {
        count(domain, reader, Use::Opening);
    }
    answered(opened)
}

async fn serve<T: Send + 'static>(
    state: &DomainDaemon, peer: SocketAddr, headers: &HeaderMap, body: Result<Json<T>, JsonRejection>,
    answer: fn(&dyn Runtime, &str, T) -> Result<Value, DomainError>,
) -> Response {
    let bearer = headers.get("authorization").and_then(|value| value.to_str().ok()).and_then(|value| value.strip_prefix("Bearer "))
        .filter(|_| crate::auth::is_local(&peer, headers)).map(str::to_owned);
    let Some(bearer) = bearer else {
        return crate::domain_api::domain_error(DomainError::new("forbidden", "A current node or orchestrator capability is required"));
    };
    let Ok(Json(query)) = body else { return crate::domain_api::domain_error(DomainError::new("invalid_input", "Invalid request")) };
    let domain = state.domain();
    match alondra_core::clock::spawn_blocking(move || answer(&*domain, &bearer, query)).await {
        Ok(Ok(answer)) => Json(answer).into_response(),
        Ok(Err(error)) => crate::domain_api::domain_error(error),
        Err(_) => crate::domain_api::domain_error(DomainError::new("search_unavailable", "Finished work could not be read")),
    }
}

pub(crate) async fn search(
    State(state): State<Arc<DomainDaemon>>, ConnectInfo(peer): ConnectInfo<SocketAddr>, headers: HeaderMap, body: Result<Json<SearchQuery>, JsonRejection>,
) -> Response {
    serve(&state, peer, &headers, body, searched).await
}

pub(crate) async fn open(
    State(state): State<Arc<DomainDaemon>>, ConnectInfo(peer): ConnectInfo<SocketAddr>, headers: HeaderMap, body: Result<Json<OpenQuery>, JsonRejection>,
) -> Response {
    serve(&state, peer, &headers, body, opened).await
}

/// How much the search was used, for `alondra metrics search`; local only. Its query is `period`:
/// 7d, 30d, 90d or all.
pub(crate) async fn uses(
    State(state): State<Arc<DomainDaemon>>, ConnectInfo(peer): ConnectInfo<SocketAddr>, headers: HeaderMap, RawQuery(query): RawQuery,
) -> Response {
    use alondra_core::metrics::report::Period;
    if !crate::auth::is_local(&peer, &headers) {
        return crate::domain_api::domain_error(DomainError::new("forbidden", "Only this Mac reads how much the search is used"));
    }
    let period = match query.as_deref().unwrap_or_default().split('&').find_map(|pair| pair.strip_prefix("period=")) {
        None => Some(Period::Month),
        Some(period) => Period::parse(period),
    };
    let Some(period) = period else {
        return crate::domain_api::domain_error(DomainError::new("invalid_input", "the period must be 7d, 30d, 90d or all"));
    };
    let domain = state.domain();
    let read = move || domain.store().lock_or_exit(STORE).finished_work_uses(period.days().map(|days| alondra_core::now_millis() - days * alondra_core::metrics::report::DAY_MS));
    match alondra_core::clock::spawn_blocking(read).await {
        Ok(Ok(report)) => Json(report).into_response(),
        _ => crate::domain_api::domain_error(DomainError::new("storage_unavailable", "the uses could not be read")),
    }
}
