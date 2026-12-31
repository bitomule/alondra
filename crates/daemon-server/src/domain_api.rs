// implements: node-calls
//! Resource-oriented domain API. Both local HTTP and encrypted transport call the
//! same runtime through `DomainHost`.
use alondra_engine_ports::journal::IntoDomainError as _;
use alondra_core::clock;
use crate::locks::Poisonable as _;
use crate::auth::{Signed, is_local};
use crate::principal::Principal;
use alondra_engine_ports::journal::{StoreError, TransportIdentity};
use alondra_engine_ports::Runtime;
use alondra_engine_ports::branch_refresh::BranchRefresher;
use alondra_engine_ports::domain_api::Lane;
use alondra_engine_ports::github_reads::{Moment, since};
pub(crate) use crate::reply::status_for;
use std::path::Path as FsPath;
use alondra_domain_model::*;
use axum::extract::{ConnectInfo, Path, RawQuery, State, rejection::JsonRejection};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, patch, post, put};
use axum::{Extension, Json, Router};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Arc;

/// What a domain router needs from its daemon.
pub trait DomainHost: Send + Sync + 'static {
    fn domain(&self) -> &dyn Runtime;
    fn api(&self) -> &alondra_engine_ports::domain_api::DomainApi;
    fn home(&self) -> &FsPath;
    fn new_work_client(&self) -> Option<&crate::client_routes::Client> { None }
    fn delivery_reviews(&self) -> &crate::delivery_review::DeliveryReviews;
}

/// What a final delivery needs from GitHub before it is stored: no draft PR, and no configured
/// private name in a public one. Other commands need nothing.
async fn final_delivery_review(
    api: &alondra_engine_ports::domain_api::DomainApi, home: &FsPath, merger: Arc<dyn alondra_engine_ports::github::PrMerger>, gh: Arc<dyn alondra_engine_ports::github::Gh>, state: Arc<DomainState>,
    command: &Command,
) -> Result<Option<crate::public_content::Reviewed>, DomainError> {
    let Command::PresentResult { task_id, targets, is_final: true, .. } = command else { return Ok(None) };
    if let Some(refusal) = api.pull_requests.draft_refusal(&state, &state.with_open_prs(task_id, targets), &*merger).await {
        return Err(refusal);
    }
    crate::public_content::check(home, &state, command, &gh).await
}

/// A local command carries what the producer or the terminal sends, not what
/// fits one relay response; the relay path keeps its own budget.
const LOCAL_COMMAND_BYTES: usize = 8 * 1024 * 1024;

pub fn routes<H: DomainHost>() -> Router<Arc<H>> {
    let router = Router::new()
        .route("/schedules", get(schedule_list::<H>).post(schedule_mutation::<H>))
        .route("/schedules/{id}", get(schedule_detail::<H>).put(schedule_mutation::<H>).delete(schedule_mutation::<H>))
        .route("/schedules/{id}/runs", post(schedule_mutation::<H>))
        .route("/capabilities", get(capabilities::<H>))
        .route("/changes", get(changes::<H>))
        .route("/delivery-attempts", get(delivery_evidence::<H>))
        .route("/requests", post(request_resource::<H>))
        .route("/tasks/{id}", patch(resource_command::<H>))
        .route("/questions", post(resource_command::<H>))
        .route("/question-groups", post(resource_command::<H>))
        .route("/action-requests", post(resource_command::<H>))
        .route("/messages", post(resource_command::<H>))
        .route("/problems", post(resource_command::<H>))
        .route("/document-revisions/{id}/content", get(document_content::<H>))
        .route("/interactions/{id}/attachments/{attachment}/content", get(attachment_content::<H>));
    let mutations = [
        ("/requests/{id}/close", "POST"), ("/requests/{id}/title", "POST"),
        ("/requests/{request_id}/tasks", "POST"),
        ("/tasks/{id}/assignee", "PUT"),
        ("/tasks/{id}/dependencies", "PUT"), ("/tasks/{id}/relations", "PUT"), ("/tasks/{id}/priority", "PUT"), ("/tasks/{id}/verdict", "POST"),
        ("/tasks/{id}/start", "POST"),
        ("/tasks/{id}/documents", "POST"), ("/tasks/{id}/documents/{document_id}", "PUT"),
        ("/tasks/{id}/documents/{document_id}/review", "PUT"),
        ("/tasks/{id}/document-links", "POST"), ("/tasks/{id}/pull-requests", "POST"),
        ("/tasks/{id}/results", "POST"), ("/tasks/{id}/stack-readiness", "POST"),
        ("/tasks/{id}/completion", "POST"), ("/tasks/{id}/cancellation", "POST"),
        ("/tasks/{id}/absorption", "POST"),
        ("/tasks/{id}/reopening", "POST"), ("/tasks/{id}/plan-review", "POST"), ("/tasks/{id}/stall-settlement", "POST"),
        ("/tasks/{id}/cleanup", "POST"), ("/tasks/{id}/post-merge-work", "PUT"), ("/tasks/{id}/mcp-wait", "PUT"), ("/tasks/{id}/task-wait", "PUT"), ("/tasks/{id}/command-runs", "POST"), ("/tasks/{id}/spec-runs", "POST"),
        ("/tasks/{id}/specs", "POST"), ("/tasks/{id}/spec-changes", "POST"), ("/tasks/{id}/spec-amendments", "POST"), ("/tasks/{id}/decisions", "POST"),
        ("/tasks/{id}/validation-ready", "POST"), ("/tasks/{id}/validations", "POST"), ("/tasks/{id}/validation-end", "POST"),
        ("/interactions/{id}/answers", "POST"), ("/interactions/{id}/settlement", "POST"),
        ("/interactions/{id}/withdrawal", "POST"), ("/interactions/{id}/clarification", "POST"),
        ("/interactions/{id}/subject", "PUT"),
        ("/interactions/{id}/feedback", "POST"), ("/interactions/{id}/acceptance", "POST"),
        ("/interactions/{id}/merge-authorizations", "POST"), ("/interactions/{id}/read-state", "PUT"),
    ];
    let router = mutations.into_iter().fold(router, |router, (path, method)| {
        let endpoint = match method {
            "POST" => post(resource_command::<H>),
            "PUT" => put(resource_command::<H>),
            "PATCH" => patch(resource_command::<H>),
            _ => unreachable!("resource command methods are explicit"),
        };
        router.route(path, endpoint
            .layer(axum::extract::DefaultBodyLimit::max(LOCAL_COMMAND_BYTES)))
    });
    router
}

async fn blocking_read<H: DomainHost>(host: Arc<H>, read: impl FnOnce(&H) -> Response + Send + 'static) -> Response {
    let work = host.api().runtime.work(host.domain(), Lane::Read).clone();
    work.run(move || read(&host)).await.unwrap_or_else(|_| storage_error())
}

/// A schedule route's answer, `{"status", "body"}`, as its response.
pub(crate) fn schedule_response(value: Value) -> Response {
    let status = value["status"].as_u64().and_then(|status| StatusCode::from_u16(status as u16).ok())
        .unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    (status, Json(value["body"].clone())).into_response()
}

fn schedule_read<H: DomainHost>(host: &H, path: &str) -> Response {
    schedule_response(host.api().sdk.schedule_read(host.domain(), path))
}
async fn schedule_list<H: DomainHost>(State(host): State<Arc<H>>, signed: Option<Extension<Signed>>) -> Response {
    blocking_read(host, move |host| {
        if !signed_read(host, &signed) { return unsigned_read(); }
        let response = schedule_read(host, "/schedules");
        if !signed_read(host, &signed) { return unsigned_read(); }
        response
    }).await
}
async fn schedule_detail<H: DomainHost>(State(host): State<Arc<H>>, signed: Option<Extension<Signed>>, Path(id): Path<String>) -> Response {
    blocking_read(host, move |host| {
        if !signed_read(host, &signed) { return unsigned_read(); }
        let response = schedule_read(host, &format!("/schedules/{id}"));
        if !signed_read(host, &signed) { return unsigned_read(); }
        response
    }).await
}
/// A paired device speaking over loopback is the user, exactly as it is over
/// the relay. The device's approval is rechecked under the writer lock.
async fn schedule_mutation<H: DomainHost>(
    State(host): State<Arc<H>>,
    signed: Option<Extension<Signed>>,
    method: axum::http::Method,
    uri: axum::http::Uri,
    body: Result<Json<Value>, JsonRejection>,
) -> Response {
    let Some(device) = signed_device(&*host, &signed) else {
        return unsigned_read();
    };
    let bodyless = method == axum::http::Method::DELETE
        || (method == axum::http::Method::POST && uri.path().ends_with("/runs"));
    let body = match body {
        Ok(Json(body)) => Some(body),
        Err(_) if bodyless => None,
        Err(_) => return domain_error(DomainError::new("invalid_input", "invalid Schedule draft")),
    };
    let work = host.api().runtime.work(host.domain(), Lane::Command).clone();
    work.run(move || {
        let home = host.home().to_owned();
        schedule_response(host.api().sdk.schedule_mutation(
            host.domain(), host.home(), method.as_str(), uri.path(), body.as_ref(), None,
            &|| approved(&home, &device),
        ))
    }).await.unwrap_or_else(|_| storage_error())
}
async fn attachment_content<H: DomainHost>(
    State(host): State<Arc<H>>,
    signed: Option<Extension<Signed>>,
    Path((interaction, attachment)): Path<(String, String)>,
    RawQuery(query): RawQuery,
) -> Response {
    if !signed_read(&*host, &signed) { return unsigned_read(); }
    let response = attachment_content_inner(host.domain(), host.home(), interaction, attachment, query).await;
    if !signed_read(&*host, &signed) { return unsigned_read(); }
    response
}

async fn attachment_content_inner(
    domain: &dyn Runtime, home: &FsPath, interaction: String, attachment: String, query: Option<String>,
) -> Response {
    let Some((offset, version)) = query.as_deref().and_then(document_content_query) else {
        return domain_error(DomainError::new("invalid_input", "offset and version query are invalid"));
    };
    let state = domain.state();
    let card = InteractionId(interaction.clone());
    let state = match state.with_card(&card) {
        Ok(state) => state,
        Err(error) => return domain_error(error),
    };
    let Some(stored) = state.interactions.get(&card)
        .and_then(|card| card.attachments.iter().find(|item| item.id == attachment)).cloned() else {
        return domain_error(DomainError::new("not_found", "interaction attachment does not exist"));
    };
    let home = home.to_path_buf();
    let reads = alondra_engine_ports::domain_api::DomainApi::of(domain.ports()).runtime.stored_reads(domain);
    let digest = stored.content_digest.clone();
    match alondra_core::clock::spawn_blocking(move || {
        reads.attachment(&home, &stored.content_reference, &stored.content_digest, offset, version)
    }).await {
        Ok(Ok(mut chunk)) => {
            chunk["interaction_id"] = json!(interaction);
            chunk["attachment_id"] = json!(attachment);
            chunk["content_digest"] = json!(digest);
            Json(chunk).into_response()
        }
        _ => domain_error(DomainError::new("content_unavailable", "stored attachment content is unavailable")),
    }
}

fn attachment_content_path(path: &str) -> Option<(String, String, String)> {
    let (path, query) = path.split_once('?')?;
    let segments: Vec<_> = path.strip_prefix('/')?.split('/').collect();
    let ["interactions", interaction, "attachments", attachment, "content"] = segments.as_slice() else { return None };
    let decode = |raw: &str| {
        let id = percent_decoded(raw)?;
        (!id.trim().is_empty() && id.len() <= 256 && !id.chars().any(char::is_control)
            && alondra_core::id::path_segment(&id) == raw).then_some(id)
    };
    document_content_query(query)?;
    Some((decode(interaction)?, decode(attachment)?, query.to_owned()))
}

async fn document_content<H: DomainHost>(
    State(host): State<Arc<H>>,
    signed: Option<Extension<Signed>>,
    Path(id): Path<String>,
    RawQuery(query): RawQuery,
) -> Response {
    if !signed_read(&*host, &signed) {
        return unsigned_read();
    }
    let response = document_content_inner(host.domain(), host.home(), id, query).await;
    if !signed_read(&*host, &signed) {
        return unsigned_read();
    }
    response
}

pub(crate) async fn document_content_inner(domain: &dyn Runtime, home: &FsPath, id: String, query: Option<String>) -> Response {
    let Some((offset, version)) = query.as_deref().and_then(document_content_query) else {
        return domain_error(DomainError::new(
            "invalid_input",
            "offset and version query are invalid",
        ));
    };
    let state = domain.state();
    let Some(revision) = state.document_revisions.get(&DocumentRevisionId(id)) else {
        return domain_error(DomainError::new(
            "not_found",
            "document revision does not exist",
        ));
    };
    let reference = revision.content_reference.clone();
    let digest = revision.content_digest.clone();
    let response_digest = digest.clone();
    let revision_id = revision.id.clone();
    let home = home.to_path_buf();
    let reads = alondra_engine_ports::domain_api::DomainApi::of(domain.ports()).runtime.stored_reads(domain);
    let chunk = alondra_core::clock::spawn_blocking(move || {
        reads.verified(&home, &reference, &digest, offset, version)
    })
    .await;
    match chunk {
        Ok(Ok(mut chunk)) => {
            chunk["revision_id"] = json!(revision_id);
            chunk["content_digest"] = json!(response_digest);
            Json(chunk).into_response()
        }
        _ => domain_error(DomainError::new(
            "content_unavailable",
            "stored document content is unavailable",
        )),
    }
}

pub(crate) fn document_content_query(query: &str) -> Option<(u64, Option<String>)> {
    let (mut offset, mut version) = (None, None);
    for field in query.split('&') {
        let (key, value) = field.split_once('=')?;
        match key {
            "offset"
                if offset.is_none()
                    && !value.is_empty()
                    && value.bytes().all(|b| b.is_ascii_digit()) =>
            {
                offset = value.parse::<u64>().ok();
            }
            "version"
                if version.is_none()
                    && !value.is_empty()
                    && value.len() <= 256
                    && value.bytes().all(|b| b.is_ascii_digit() || b == b'-') =>
            {
                version = Some(value.to_owned());
            }
            _ => return None,
        }
    }
    let offset = offset?;
    if offset > 0 && version.is_none() {
        return None;
    }
    Some((offset, version))
}
async fn task_actions<H: DomainHost>(
    State(host): State<Arc<H>>,
    signed: Option<Extension<Signed>>,
    Path(id): Path<String>,
) -> Response {
    if !signed_read(&*host, &signed) {
        return unsigned_read();
    }
    let response = task_actions_inner(host.domain(), id);
    if !signed_read(&*host, &signed) {
        return unsigned_read();
    }
    response
}

pub(crate) fn task_actions_inner(domain: &dyn Runtime, id: String) -> Response {
    let state = domain.state();
    match state.task_actions(&TaskId(id)) {
        Some(actions) => Json(json!({"protocol_version": PROTOCOL_VERSION,
            "data_epoch": state.data_epoch, "revision": state.revision,
            "actions": actions}))
        .into_response(),
        None => domain_error(DomainError::new("not_found", "task does not exist")),
    }
}
pub(crate) async fn bounded_diff(gh: &dyn alondra_engine_ports::github::Gh, url: &str) -> Result<(Vec<u8>, bool), DomainError> {
    use alondra_engine_ports::github::DiffError;
    gh.diff(url).await.map(|diff| (diff.bytes, diff.truncated)).map_err(|error| {
        let message = match error {
            DiffError::Start(_) => "could not start PR diff",
            DiffError::Read => "PR diff timed out",
            DiffError::Finish => "could not load PR diff",
        };
        DomainError::new("external_read_failed", message)
    })
}

async fn changes<H: DomainHost>(
    State(host): State<Arc<H>>,
    signed: Option<Extension<Signed>>,
    RawQuery(query): RawQuery,
) -> Response {
    if !signed_read(&*host, &signed) {
        return unsigned_read();
    }
    let response = match (host.new_work_client(), signed_device(&*host, &signed)) {
        (Some(client), Some(device)) => crate::views::feed::handle(client, &device.device_id,
            query.as_deref().unwrap_or(""), alondra_view_model::Transport::Loopback).await,
        _ => domain_error(DomainError::new("forbidden", "signed user device required")),
    };
    if !signed_read(&*host, &signed) {
        return unsigned_read();
    }
    response
}

async fn capabilities<H: DomainHost>(
    State(host): State<Arc<H>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    signed: Option<Extension<Signed>>,
    headers: HeaderMap,
) -> Response {
    blocking_read(host, move |host| {
        let bearer = headers.get("authorization").and_then(|value| value.to_str().ok())
            .and_then(|value| value.strip_prefix("Bearer "));
        let producer_current = || bearer.is_some_and(|token| signed.is_none()
            && is_local(&peer, &headers)
            && host.domain().resolve_bearer(token).is_ok());
        if !signed_read(host, &signed) && !producer_current() {
            return domain_error(DomainError::new("forbidden", "signed device or local producer capability required"));
        }
        let response = capabilities_supported(host.domain(), true);
        if !signed_read(host, &signed) && !producer_current() {
            return domain_error(DomainError::new("forbidden", "signed device or local producer capability required"));
        }
        response
    }).await
}

fn capabilities_inner(domain: &dyn Runtime) -> Response {
    capabilities_supported(domain, false)
}
fn capabilities_supported(domain: &dyn Runtime, operation_results: bool) -> Response {
    let state = domain.state();
    let mut body = json!({"protocol_version": PROTOCOL_VERSION, "data_epoch": state.data_epoch, "revision": state.revision});
    if operation_results { body["operation_results"] = json!(true);body["operation_journal"] = json!(true); }
    Json(body).into_response()
}
/// Encrypted reads enter through a verified, still-approved device proof. They
/// never round-trip over the unsigned loopback HTTP listener.
pub(crate) async fn encrypted_read_runtime(
    domain: &dyn Runtime, api: &alondra_engine_ports::domain_api::DomainApi, home: &FsPath,
    approved: &crate::service::ApprovedDevice<'_>, path: &str,
) -> anyhow::Result<Response> {
    approved.recheck()?;
    let response = if alondra_engine_ports::schedule_routes::approved_read_path(path) {
        schedule_response(api.sdk.schedule_read(domain, path))
    } else if let Some(query) = path.strip_prefix("/delivery-attempts?") {
        delivery_evidence_inner(domain, query)
    } else if path == "/capabilities" {
        capabilities_inner(domain)
    } else if let Some((interaction, attachment, query)) = attachment_content_path(path) {
        attachment_content_inner(domain, home, interaction, attachment, Some(query)).await
    } else if let Some((id, query)) = path.strip_prefix("/document-revisions/")
        .and_then(|suffix| suffix.split_once("/content?")) {
        document_content_inner(domain, home, id.to_owned(), Some(query.to_owned())).await
    } else {
        anyhow::bail!("unapproved encrypted domain read path")
    };
    approved.recheck()?;
    Ok(response)
}

pub(crate) fn delivery_evidence_query(query: &str) -> Option<i64> {
    let value = query.strip_prefix("after=")?;
    if value.is_empty() || value.len() > 19 || !value.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    value.parse::<i64>().ok()
}

pub(crate) fn resolve_delivery_attempt_id(path: &str) -> Option<i64> {
    let value = path.strip_prefix("/delivery-attempts/")?
        .strip_suffix("/resolve")?;
    if value.is_empty() || value.len() > 19 || !value.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    value.parse::<i64>().ok().filter(|id| *id > 0)
}

async fn delivery_evidence<H: DomainHost>(
    State(host): State<Arc<H>>,
    signed: Option<Extension<Signed>>,
    RawQuery(query): RawQuery,
) -> Response {
    blocking_read(host, move |host| {
        if !signed_read(host, &signed) {
            return unsigned_read();
        }
        let response = delivery_evidence_inner(host.domain(), query.as_deref().unwrap_or_default());
        if !signed_read(host, &signed) {
            return unsigned_read();
        }
        response
    }).await
}

pub(crate) fn delivery_evidence_inner(domain: &dyn Runtime, query: &str) -> Response {
    let Some(after) = delivery_evidence_query(query) else {
        return domain_error(DomainError::new("invalid_input", "after cursor is invalid"));
    };
    let mut store = domain.store().lock_or_exit("the domain store");
    let state = match store.load() {
        Ok(state) => state,
        Err(_) => return storage_error(),
    };
    let mut items = match store.delivery_evidence_page(after) {
        Ok(items) => items,
        Err(_) => return storage_error(),
    };
    let has_more = items.len() > 100;
    items.truncate(100);
    let next_after = items.last().map_or(after, |item| item.attempt_id);
    Json(json!({"protocol_version":PROTOCOL_VERSION,"data_epoch":state.data_epoch,
        "revision":state.revision,"attempts":items,"next_after":next_after,"has_more":has_more})).into_response()
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum DeliveryDecision { Retry, Discard }

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ResolveDelivery {
    protocol_version: u32,
    data_epoch: DataEpoch,
    expected_version: u64,
    decision: DeliveryDecision,
}

pub(crate) fn encrypted_resolve_delivery_runtime(
    domain: &dyn Runtime, home: &FsPath, sender: &str, attempt_id: i64, body: Option<&Value>,
    identity: TransportIdentity<'_>, authorize: impl FnOnce() -> anyhow::Result<()>,
) -> anyhow::Result<Value> {
    if sender != identity.0 || attempt_id < 1 {
        return Ok(json!({"status":422,"body":DomainError::new("invalid_input", "invalid delivery identity")}));
    }
    let Some(body) = body.cloned().and_then(|value| serde_json::from_value::<ResolveDelivery>(value).ok()) else {
        return Ok(json!({"status":422,"body":DomainError::new("invalid_input", "invalid delivery resolution")}));
    };
    if body.protocol_version != PROTOCOL_VERSION {
        return Ok(json!({"status":409,"body":DomainError::new("incompatible_protocol", "domain protocol 2 is required")}));
    }
    let mut store = domain.store().lock_or_exit("the domain store");
    // Match DomainRuntime's lock order: domain store → approval lease. A
    // revocation cannot complete after this check but before the resolution
    // and its transport receipt commit.
    let _approval = crate::approval_lease::ApprovalLease::shared(home)?;
    if authorize().is_err() {
        return Ok(json!({"status":403,"body":DomainError::new("forbidden", "device approval was revoked")}));
    }
    let result = store.resolve_uncertain_authenticated(attempt_id, body.expected_version,
        &body.data_epoch.0, matches!(body.decision, DeliveryDecision::Retry), identity);
    Ok(match result {
        Ok(value) => json!({"status":200,"body":value}),
        Err(StoreError::Domain(error)) => json!({"status":status_for(&error).as_u16(),"body":error}),
        Err(StoreError::Storage(error)) => return Err(error),
    })
}
/// What the Agent of an auto-merge Task is told when it registers its PR.
pub(crate) fn auto_merge_notice(domain: &dyn Runtime, command: &Command) -> Option<String> {
    let Command::RegisterPr { task_id, .. } = command else { return None };
    let state = domain.state();
    let task = state.tasks.get(task_id)?;
    if !state.requests.get(&task.request_id)?.auto_merge {
        return None;
    }
    Some("This task merges automatically: present the pull request as your final result with present_result, and once its checks pass Alondra merges it and tells you; do not merge it yourself.".into())
}

fn run_commands_notice(command: &Command) -> Option<String> {
    let Command::RunCommands { commands, .. } = command else { return None };
    let count = commands.len();
    Some(format!("Alondra runs the {count} command(s) in your task's worktree. End your turn now: it wakes you once, when the last one ends, with each exit code, how long it ran, the end of its output and where the whole output is. Do not wait for them yourself."))
}

fn task_wait_notice(domain: &dyn Runtime, command: &Command) -> Option<String> {
    let Command::WaitForTasks { task_id, tasks } = command else { return None };
    let state = domain.state();
    let task = state.tasks.get(task_id)?;
    Some(if tasks.iter().all(|id| task.ended_task_waits.contains_key(id)) {
        let results: Vec<Landed> = tasks.iter().filter_map(|id| task.ended_task_waits.get(id).cloned()).collect();
        format!("Every task you named has already ended. Go on with your task; there is nothing to wait for.\n\n{}",
            dependencies_done_notice(&results, state.branch_update))
    } else {
        "Your task now waits for the tasks you named. End your turn; Alondra resumes you with their results when they finish or are cancelled. No question or review card was created.".into()
    })
}

/// What the agent does after `ready_for_validation` opened its round: the implementer of a task in
/// stages ends its turn for the validator, and the agent of a task without stages validates the
/// round itself.
fn ready_for_validation_notice(domain: &dyn Runtime, command: &Command) -> Option<String> {
    let Command::ReadyForValidation { task_id, .. } = command else { return None };
    let state = domain.state();
    let task = state.tasks.get(task_id)?;
    let notice = own_round_notice(task)?;
    let worktree = crate::validation_checks::elsewhere(domain, task_id).filter(|_| !task.stages.staged);
    Some(match worktree {
        Some(worktree) => format!("{notice}\n\n{}", in_worktree_of_its_pr(&worktree.display().to_string())),
        None => notice,
    })
}

/// Where the agent works on a round of a pull request the task's main worktree is not on.
fn in_worktree_of_its_pr(worktree: &str) -> String {
    format!("Alondra reads this round's commit in {worktree}: run and judge its checks there, and leave the main worktree on its branch.")
}

/// The worktree a validation call was read in when it is not the task's main one: the node's MCP
/// server writes the ledger entry of each judgment from it.
fn validated_elsewhere(domain: &dyn Runtime, command: &Command) -> Option<String> {
    let (Command::RecordValidation { task_id, .. } | Command::RecordValidations { task_id, .. }) = command else { return None };
    Some(crate::validation_checks::elsewhere(domain, task_id)?.display().to_string())
}

fn own_round_notice(task: &alondra_domain_model::Task) -> Option<String> {
    if task.stages.staged {
        return Some("End your turn now: the validator of this task takes the round over from what Alondra writes for it.".into());
    }
    let round = task.validation.current().filter(|round| round.state == alondra_domain_model::RoundState::Validating)?;
    let owed: Vec<String> = round.owed().map(|item| format!("- {} ({}{})", item.subject, item.kind.as_str(), if item.rejected { ", rejected before" } else { "" })).collect();
    let tests = if task.validation.by_probata() { format!(" {}", alondra_domain_model::validation::READ_THE_TESTS) } else { String::new() };
    task.validates_itself().then(|| format!(
        "Round {} of validation is yours: in this task you validate your own work and no other agent takes it over, so do not end your turn. \
         Run and judge each check the round lists, record each with record_validation, commit only the ledger and deliver with present_result \
         under an interaction_id you have not used.{tests} The round lists {}:\n{}", round.number, owed.len(), owed.join("\n")))
}

async fn resource_command<H: DomainHost>(
    State(host): State<Arc<H>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    signed: Option<Extension<Signed>>,
    headers: HeaderMap,
    method: axum::http::Method,
    uri: axum::http::Uri,
    Path(params): Path<HashMap<String, String>>,
    body: Result<Json<Value>, JsonRejection>,
) -> Response {
    let Ok(Json(mut body)) = body else {
        return domain_error(DomainError::new("invalid_input", "invalid resource command body"));
    };
    if let Err(error) = check_launch_shape(method.as_str(), uri.path(), &body) {
        return domain_error(error);
    }
    let state = host.domain().state();
    if let Err(error) = crate::pr_ids::assign(&state, method.as_str(), uri.path(), params.get("id").map(String::as_str), &mut body)
        .and_then(|()| crate::pr_heads::check(&state, method.as_str(), uri.path(), &mut body))
    {
        return domain_error(error);
    }
    let Some(envelope) = resource_envelope(method.as_str(), uri.path(), &params, body) else {
        return domain_error(unknown_operation(&headers));
    };
    execute_command(host, peer, signed, headers, envelope).await
}

/// A client newer than this daemon may send what only its release knows: during an upgrade that
/// says the daemon is behind, not that the client is wrong.
fn unknown_operation(headers: &HeaderMap) -> DomainError {
    let daemon = env!("CARGO_PKG_VERSION");
    match headers.get("x-alondra-client-version").and_then(|value| value.to_str().ok())
        .filter(|client| alondra_core::update::newer(client, daemon))
    {
        Some(client) => DomainError::new("version_mismatch", format!("this client is {client} and the daemon still runs {daemon}")),
        None => DomainError::new("invalid_input", "unsupported resource operation"),
    }
}

/// A new Task's launch plan, read on its own so a malformed one is refused saying what is wrong
/// with it rather than as an unknown command.
pub(crate) fn check_launch_shape(method: &str, path: &str, body: &Value) -> Result<(), DomainError> {
    let creates_task = method == "POST" && path.starts_with("/requests/") && path.ends_with("/tasks");
    let settles_into_task = method == "POST" && path.starts_with("/interactions/") && path.ends_with("/settlement");
    let replans_task = method == "POST" && path.starts_with("/tasks/") && path.ends_with("/plan-review");
    let launch = match (creates_task, settles_into_task, replans_task) {
        (true, _, _) => body.get("launch"),
        (_, true, _) => body.get("decision").and_then(|decision| decision.get("launch")),
        (_, _, true) => body.get("outcome").and_then(|outcome| outcome.get("launch")),
        _ => None,
    };
    match launch.filter(|launch| !launch.is_null()) {
        Some(launch) => serde_json::from_value::<alondra_domain_model::LaunchPlan>(launch.clone()).map(drop)
            .map_err(|error| DomainError::new("invalid_input", format!("launch: {error}"))),
        None => Ok(()),
    }
}

/// `POST /requests` accepts the resource form for producers and the established
/// launch form for a paired User. Both persist through DomainRuntime in one
/// transaction; only the User form resolves launch options and issue context.
async fn request_resource<H: DomainHost>(
    State(host): State<Arc<H>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    signed: Option<Extension<Signed>>,
    headers: HeaderMap,
    method: axum::http::Method,
    uri: axum::http::Uri,
    Path(params): Path<HashMap<String, String>>,
    body: Result<Json<Value>, JsonRejection>,
) -> Response {
    let Ok(Json(body)) = body else {
        return domain_error(DomainError::new("invalid_input", "invalid Request body"));
    };
    if body.get("text").is_some() {
        if headers.contains_key("authorization") || !is_local(&peer, &headers) {
            return domain_error(DomainError::new("forbidden", "the launch form is available to a paired User only"));
        }
        let Some(device) = signed_device(&*host, &signed) else { return unsigned_read(); };
        let work = host.api().runtime.work(host.domain(), Lane::External).clone();
        let runtime = tokio::runtime::Handle::current();
        return work.run(move || runtime.block_on(async move {
            let Some(client) = host.new_work_client() else { return storage_error(); };
            let user_id = format!("device:{}", device.device_id);
            let home = host.home().to_owned();
            match client.write(&user_id, crate::client_routes::Write::NewRequest, &body, None,
                &|| approved(&home, &device)).await {
                Ok(reply) => reply.into_response(),
                Err(_) => storage_error(),
            }
        })).await.unwrap_or_else(|_| storage_error());
    }
    if signed_device(&*host, &signed).is_some() {
        return domain_error(DomainError::new("invalid_input", "a paired User must submit the Request launch form"));
    }
    if !headers.contains_key("authorization") {
        return unsigned_read();
    }
    let Some(envelope) = resource_envelope(method.as_str(), uri.path(), &params, body) else {
        return domain_error(DomainError::new("invalid_input", "invalid Request resource"));
    };
    execute_command(host, peer, signed, headers, envelope).await
}

pub(crate) fn resource_envelope(
    method: &str,
    path: &str,
    params: &HashMap<String, String>,
    mut body: Value,
) -> Option<CommandEnvelope> {
    if params.values().any(|value| !valid_resource_id(value)) { return None; }
    let task = params.get("id");
    let request = params.get("request_id");
    let interaction = params.get("id");
    let doc = params.get("document_id");
    let (kind, path_field): (&str, Option<(&str, &str)>) = match (method, path) {
        ("POST", "/requests") => ("create_request", None),
        ("POST", "/questions") => (if body.get("judges").is_some() { "ask_judgment" } else { "ask_question" }, None),
        ("POST", "/question-groups") => ("ask_questions", None),
        ("POST", "/action-requests") => ("request_action", None),
        ("POST", "/messages") => ("publish_information", None),
        ("POST", "/problems") => ("raise_problem", None),
        ("POST", p) if p.starts_with("/requests/") && p.ends_with("/title") => ("title_request", Some(("request_id", params.get("id")?))),
        ("POST", p) if p.starts_with("/requests/") && p.ends_with("/close") => ("close_request", Some(("request_id", params.get("id")?))),
        ("POST", p) if p.starts_with("/requests/") && p.ends_with("/tasks") => ("create_task", Some(("request_id", request?))),
        ("PATCH", p) if p.starts_with("/tasks/") => ("retitle_task", Some(("task_id", task?))),
        ("PUT", p) if p.starts_with("/tasks/") && p.ends_with("/assignee") => ("assign_task", Some(("task_id", task?))),
        ("PUT", p) if p.starts_with("/tasks/") && p.ends_with("/dependencies") => ("set_dependencies", Some(("task_id", task?))),
        ("PUT", p) if p.starts_with("/tasks/") && p.ends_with("/relations") => ("set_relations", Some(("task_id", task?))),
        ("PUT", p) if p.starts_with("/tasks/") && p.ends_with("/priority") => ("set_priority", Some(("task_id", task?))),
        ("POST", p) if p.starts_with("/tasks/") && p.ends_with("/verdict") => ("record_verdict", Some(("task_id", task?))),
        ("POST", p) if p.starts_with("/tasks/") && p.ends_with("/specs") => ("propose_specs", Some(("task_id", task?))),
        ("POST", p) if p.starts_with("/tasks/") && p.ends_with("/spec-changes") => ("request_spec_change", Some(("task_id", task?))),
        ("POST", p) if p.starts_with("/tasks/") && p.ends_with("/spec-amendments") => ("propose_amendment", Some(("task_id", task?))),
        ("POST", p) if p.starts_with("/tasks/") && p.ends_with("/decisions") => ("propose_decision", Some(("task_id", task?))),
        ("POST", p) if p.starts_with("/tasks/") && p.ends_with("/validation-ready") => ("ready_for_validation", Some(("task_id", task?))),
        ("POST", p) if p.starts_with("/tasks/") && p.ends_with("/validations") => (if body.get("results").is_some() { "record_validations" } else { "record_validation" }, Some(("task_id", task?))),
        ("POST", p) if p.starts_with("/tasks/") && p.ends_with("/validation-end") => ("end_validation", Some(("task_id", task?))),
        ("POST", p) if p.starts_with("/tasks/") && p.ends_with("/start") => ("start_task", Some(("task_id", task?))),
        ("POST", p) if p.starts_with("/tasks/") && p.ends_with("/documents") => ("create_document", Some(("task_id", task?))),
        ("PUT", p) if p.starts_with("/tasks/") && p.ends_with("/review") => {
            let document_id = doc?;
            if body.get("document_id").is_some_and(|value| value.as_str() != Some(document_id)) { return None; }
            body["document_id"] = json!(document_id);
            ("decide_document_review", Some(("task_id", task?)))
        }
        ("PUT", p) if p.starts_with("/tasks/") && p.contains("/documents/") && !p.ends_with("/review") => {
            let id = params.get("id")?;
            let document_id = doc?;
            if body.get("document_id").is_some_and(|value| value.as_str() != Some(document_id)) { return None; }
            body["document_id"] = json!(document_id);
            ("revise_document", Some(("task_id", id)))
        }
        ("POST", p) if p.starts_with("/tasks/") && p.ends_with("/document-links") => ("link_task_document", Some(("task_id", task?))),
        ("POST", p) if p.starts_with("/tasks/") && p.ends_with("/pull-requests") => ("register_pr", Some(("task_id", task?))),
        ("POST", p) if p.starts_with("/tasks/") && p.ends_with("/results") => ("present_result", Some(("task_id", task?))),
        ("POST", p) if p.starts_with("/tasks/") && p.ends_with("/stack-readiness") => ("publish_stack_readiness", Some(("task_id", task?))),
        ("POST", p) if p.starts_with("/tasks/") && p.ends_with("/completion") => ("complete_task", Some(("task_id", task?))),
        ("POST", p) if p.starts_with("/tasks/") && p.ends_with("/cancellation") => ("cancel_task", Some(("task_id", task?))),
        ("POST", p) if p.starts_with("/tasks/") && p.ends_with("/absorption") => ("absorb_task", Some(("task_id", task?))),
        ("POST", p) if p.starts_with("/tasks/") && p.ends_with("/reopening") => ("reopen_task", Some(("task_id", task?))),
        ("POST", p) if p.starts_with("/tasks/") && p.ends_with("/plan-review") => ("settle_plan_review", Some(("task_id", task?))),
        ("POST", p) if p.starts_with("/tasks/") && p.ends_with("/stall-settlement") => ("settle_stall", Some(("task_id", task?))),
        ("POST", p) if p.starts_with("/tasks/") && p.ends_with("/cleanup") => ("confirm_cleanup", Some(("task_id", task?))),
        ("PUT", p) if p.starts_with("/tasks/") && p.ends_with("/post-merge-work") => ("declare_post_merge_work", Some(("task_id", task?))),
        ("PUT", p) if p.starts_with("/tasks/") && p.ends_with("/task-wait") => ("wait_for_tasks", Some(("task_id", task?))),
        ("POST", p) if p.starts_with("/tasks/") && p.ends_with("/command-runs") => ("run_commands", Some(("task_id", task?))),
        ("POST", p) if p.starts_with("/tasks/") && p.ends_with("/spec-runs") => ("run_specs", Some(("task_id", task?))),
        ("PUT", p) if p.starts_with("/tasks/") && p.ends_with("/mcp-wait") => ("wait_for_mcp", Some(("task_id", task?))),
        ("POST", p) if p.starts_with("/interactions/") && p.ends_with("/answers") => ("answer_question", Some(("interaction_id", interaction?))),
        ("POST", p) if p.starts_with("/interactions/") && p.ends_with("/settlement") => ("settle_suggestion", Some(("interaction_id", interaction?))),
        ("POST", p) if p.starts_with("/interactions/") && p.ends_with("/withdrawal") => ("withdraw", Some(("interaction_id", interaction?))),
        ("POST", p) if p.starts_with("/interactions/") && p.ends_with("/clarification") => ("request_clarification", Some(("interaction_id", interaction?))),
        ("PUT", p) if p.starts_with("/interactions/") && p.ends_with("/subject") => ("link_interaction_subject", Some(("interaction_id", interaction?))),
        ("PUT", p) if p.starts_with("/interactions/") && p.ends_with("/read-state") => ("mark_read", Some(("interaction_id", interaction?))),
        ("POST", p) if p.starts_with("/interactions/") && p.ends_with("/feedback") => ("submit_feedback", Some(("presentation_id", interaction?))),
        ("POST", p) if p.starts_with("/interactions/") && p.ends_with("/acceptance") => ("accept_delivery", Some(("presentation_id", interaction?))),
        ("POST", p) if p.starts_with("/interactions/") && p.ends_with("/merge-authorizations") => ("authorize_merge", Some(("presentation_id", interaction?))),
        _ => return None,
    };
    let object = body.as_object_mut()?;
    if object.contains_key("kind") || object.contains_key("protocol_version") { return None; }
    let data_epoch = object.get("data_epoch")?.clone();
    let command_id = object.get("command_id")?.clone();
    let expected_revision = object.get("expected_revision")?.clone();
    if let Some((field, value)) = path_field {
        if object.get(field).is_some_and(|existing| existing.as_str() != Some(value)) {
            return None;
        }
        object.insert(field.into(), json!(value));
    }
    object.insert("kind".into(), json!(kind));
    let mut envelope = body.clone();
    let envelope_body = envelope.as_object_mut()?;
    for key in ["data_epoch", "command_id", "expected_revision"] { envelope_body.remove(key); }
    adapt_legacy_card_fields(envelope_body);
    serde_json::from_value(json!({
        "protocol_version": 2,
        "data_epoch": data_epoch,
        "command_id": command_id,
        "expected_revision": expected_revision,
        "command": envelope,
    })).ok()
}

fn adapt_legacy_card_fields(command: &mut serde_json::Map<String, Value>) {
    let body = command.get("body").and_then(Value::as_str).filter(|body| !body.trim().is_empty()).map(str::to_owned);
    if let Some(card) = command.get_mut("card").and_then(Value::as_object_mut)
        && !card.contains_key("title")
        && let (Some(need), Some(kind)) = (card.get("need").and_then(Value::as_str), card.get("kind"))
        && let Ok(kind) = serde_json::from_value::<alondra_domain_model::CardKind>(kind.clone())
    {
        // A previous MCP process keeps its old catalog until its SDK host rests.
        let adapted = alondra_domain_model::CardSpec::new(kind, need);
        card.insert("title".into(), json!(adapted.title));
        card.insert("need".into(), json!(adapted.need));
        if card.get("content").is_none_or(Value::is_null)
            && let Some(body) = body
        {
            card.insert("content".into(), json!({"kind":"report","body":body}));
        }
    }
    if command.get("kind").and_then(Value::as_str) == Some("ask_questions")
        && let Some(questions) = command.get_mut("questions").and_then(Value::as_array_mut)
    {
        for (index, question) in questions.iter_mut().enumerate() {
            if let Some(question) = question.as_object_mut() {
                question.entry("title").or_insert_with(|| json!(format!("Question {}", index + 1)));
            }
        }
    }
}

pub(crate) fn resource_envelope_from_path(method: &str, path: &str, body: Value) -> Option<CommandEnvelope> {
    let segments: Vec<_> = path.strip_prefix('/')?.split('/').collect();
    let mut params = HashMap::new();
    match segments.as_slice() {
        ["requests", id, "close" | "title"] => { params.insert("id".into(), decode_path_id(id)?); }
        ["requests", request_id, "tasks"] => { params.insert("request_id".into(), decode_path_id(request_id)?); }
        ["tasks", id, "documents", document_id] => {
            params.insert("id".into(), decode_path_id(id)?);
            params.insert("document_id".into(), decode_path_id(document_id)?);
        }
        ["tasks", id, "documents", document_id, "review"] => {
            params.insert("id".into(), decode_path_id(id)?);
            params.insert("document_id".into(), decode_path_id(document_id)?);
        }
        ["tasks", id, ..] | ["interactions", id, ..] => { params.insert("id".into(), decode_path_id(id)?); }
        _ => {}
    }
    resource_envelope(method, path, &params, body)
}

pub(crate) fn is_resource_mutation_path(method: &str, path: &str) -> bool {
    let segments: Vec<_> = path.strip_prefix('/').unwrap_or_default().split('/').collect();
    let registered = match (method, segments.as_slice()) {
        ("POST", ["requests"] | ["questions"] | ["question-groups"] | ["action-requests"] | ["messages"] | ["problems"])
        | ("POST", ["requests", _, "close"] | ["requests", _, "title"] | ["requests", _, "tasks"])
        | ("POST", ["tasks", _, "verdict"] | ["tasks", _, "start"] | ["tasks", _, "documents"] | ["tasks", _, "document-links"]
            | ["tasks", _, "pull-requests"] | ["tasks", _, "results"] | ["tasks", _, "stack-readiness"]
            | ["tasks", _, "completion"] | ["tasks", _, "cancellation"] | ["tasks", _, "absorption"] | ["tasks", _, "reopening"] | ["tasks", _, "cleanup"]
            | ["tasks", _, "command-runs"] | ["tasks", _, "spec-runs"]
            | ["interactions", _, "answers"] | ["interactions", _, "withdrawal"] | ["interactions", _, "clarification"]
            | ["interactions", _, "feedback"] | ["interactions", _, "acceptance"] | ["interactions", _, "merge-authorizations"]) => true,
        ("PUT", ["tasks", _, "assignee"] | ["tasks", _, "post-merge-work"] | ["tasks", _, "mcp-wait"] | ["tasks", _, "task-wait"] | ["tasks", _, "dependencies"] | ["tasks", _, "relations"] | ["tasks", _, "priority"]
            | ["tasks", _, "documents", _] | ["tasks", _, "documents", _, "review"]
            | ["interactions", _, "subject"] | ["interactions", _, "read-state"]) => true,
        ("PATCH", ["tasks", _]) => true,
        _ => false,
    };
    registered && match segments.as_slice() {
        ["requests"] | ["questions"] | ["question-groups"] | ["action-requests"] | ["messages"] | ["problems"] => true,
        ["requests", id, ..] => valid_resource_id(id),
        ["tasks", id, ..] | ["interactions", id, ..] => valid_resource_id(id),
        _ => false,
    }
}

pub(crate) fn approved_resource_read_path(path: &str) -> bool {
    alondra_engine_ports::schedule_routes::approved_read_path(path)
        || attachment_content_path(path).is_some()
        || path == "/capabilities"
        || path.strip_prefix("/delivery-attempts?").is_some_and(|query| delivery_evidence_query(query).is_some())
        || path.strip_prefix("/document-revisions/").and_then(|s| s.split_once("/content?"))
            .is_some_and(|(id, query)| valid_resource_id(id) && document_content_query(query).is_some())
}

fn valid_resource_id(value: &str) -> bool {
    !value.is_empty() && value.len() <= 256 && value.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn decode_path_id(value: &str) -> Option<String> {
    percent_decoded(value).filter(|decoded| valid_resource_id(decoded))
}

/// A PR id is the registered `host/owner/repo#number`, so it travels percent-encoded once.
pub(crate) fn decoded_pull_request_id(raw: &str) -> Option<String> {
    let id = percent_decoded(raw)?;
    (alondra_core::id::valid(&id) && alondra_core::id::path_segment(&id) == raw).then_some(id)
}

/// Path segments are percent-encoded (RFC 3986 §2.1); the caller checks the decoded id's grammar.
fn percent_decoded(raw: &str) -> Option<String> {
    let bytes = raw.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let pair = bytes.get(index + 1..index + 3)?;
            if !pair.iter().all(u8::is_ascii_hexdigit) {
                return None;
            }
            decoded.push(u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok()?);
            index += 3;
        } else {
            decoded.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(decoded).ok()
}

pub(crate) async fn execute_command<H: DomainHost>(
    host: Arc<H>, peer: SocketAddr, signed: Option<Extension<Signed>>, headers: HeaderMap,
    envelope: CommandEnvelope,
) -> Response {
    if let Some(header) = headers.get("authorization") {
        if signed.is_some() || !is_local(&peer, &headers) {
            return domain_error(DomainError::new(
                "forbidden",
                "producer capabilities are local only",
            ));
        }
        let Some(token) = header.to_str().ok().and_then(|value| value.strip_prefix("Bearer ")) else {
            return domain_error(DomainError::new("forbidden", "invalid domain capability"));
        };
        let token = token.to_owned();
        let tools = Tools::of(&headers);
        let resolving = host.clone();
        let credential = token.clone();
        let principal = match host.api().runtime.work(host.domain(), Lane::Producer).run(move || resolving.domain().resolve_bearer(&credential)).await {
            Ok(Ok(principal)) => principal,
            Ok(Err(error)) => return store_error(error),
            Err(_) => return storage_error(),
        };
        if let (Principal::Agent { .. }, Command::PresentResult { interaction_id, is_final: true, .. }) = (&principal, &envelope.command)
            && !final_delivery_stored(host.domain(), interaction_id)
        {
            let interaction = interaction_id.clone();
            let fingerprint = delivery_fingerprint(&token, &envelope);
            let reviews = host.clone();
            let started = clock::instant();
            let delivered = reviews.delivery_reviews().deliver(&interaction, fingerprint, move || producer_command(host, principal, token, envelope, tools)).await;
            match &delivered {
                Ok(_) => log!("present_result {interaction}: answered stored after {} ms", alondra_core::clock::since(started).as_millis()),
                Err(error) => log!("present_result {interaction}: answered {} after {} ms", error.code, alondra_core::clock::since(started).as_millis()),
            }
            return answered(delivered);
        }
        if let Some(call) = validation_call(&principal, &envelope.command) {
            let fingerprint = validation_fingerprint(&token, &envelope.command);
            let reviews = host.clone();
            let started = clock::instant();
            let answer = reviews.delivery_reviews().validate(fingerprint, move || producer_command(host, principal, token, envelope, tools)).await;
            match &answer {
                Ok(_) => log!("{call}: answered stored after {} ms", alondra_core::clock::since(started).as_millis()),
                Err(error) => log!("{call}: answered {} after {} ms", error.code, alondra_core::clock::since(started).as_millis()),
            }
            return answered(answer);
        }
        return answered(producer_command(host, principal, token, envelope, tools).await);
    }
    if headers.contains_key("x-alondra-session")
        || headers.contains_key("x-alondra-orchestrator-execution")
    {
        return domain_error(DomainError::new(
            "incompatible_protocol",
            "this producer must resume with a domain capability",
        ));
    }
    // A device paired over loopback is the user, locally as over the relay.
    let Some(device) = signed_device(&*host, &signed) else {
        return unsigned_read();
    };
    let work = host.api().runtime.work(host.domain(), Lane::Command).clone();
    let mut envelope = envelope;
    work.run(move || {
        if let Err(refusal) = crate::spec_checks::stamp(host.domain(), &mut envelope.command)
            .and_then(|()| crate::validation_checks::stamp(host.domain(), host.delivery_reviews().readings(), &mut envelope.command, &Default::default())) {
            return domain_error(refusal);
        }
        let home = host.home().to_owned();
        let result = host.domain().execute(
            &Actor::User { user_id: format!("device:{}", device.device_id) },
            &envelope,
            None,
            || approved(&home, &device)
                .map_err(|_| DomainError::new("forbidden", "device approval was revoked").into()),
        );
        match result {
            Ok(outcome) => Json(outcome).into_response(),
            Err(error) => store_error(error),
        }
    }).await.unwrap_or_else(|_| storage_error())
}

fn answered(outcome: Result<Value, DomainError>) -> Response {
    match outcome {
        Ok(answer) => Json(answer).into_response(),
        Err(error) => domain_error(error),
    }
}

/// Whether the final delivery `interaction` is already stored. Sending it again checks nothing:
/// the store answers it as already recorded, or refuses it when it holds something else.
fn final_delivery_stored(domain: &dyn Runtime, interaction: &InteractionId) -> bool {
    domain.state().interactions.contains_key(interaction)
}

/// How the daemon's log names a node's validation call, `None` for any other call.
fn validation_call(principal: &Principal, command: &Command) -> Option<String> {
    match (principal, command) {
        (Principal::Agent { .. }, Command::ReadyForValidation { task_id, .. }) => Some(format!("ready_for_validation of {task_id}")),
        (Principal::Agent { .. }, Command::RecordValidation { task_id, subject, check, .. }) =>
            Some(format!("record_validation of {task_id} ({} {})", subject.trim(), check.as_str())),
        (Principal::Agent { .. }, Command::RecordValidations { task_id, results, .. }) =>
            Some(format!("record_validation of {task_id} ({} results)", results.len())),
        (Principal::Agent { .. }, Command::AskJudgment { scope: Scope::Task { task_id }, judges, .. }) =>
            Some(format!("ask of {task_id} (judges {})", judges.trim())),
        _ => None,
    }
}

/// Who sent a validation call and what it asks, without the command id each send carries: the
/// same call sent again joins the one under way.
fn validation_fingerprint(token: &str, command: &Command) -> String {
    use sha2::{Digest, Sha256};
    let mut digest = Sha256::new();
    digest.update(token.as_bytes());
    digest.update([0]);
    digest.update(serde_json::to_vec(command).unwrap_or_default());
    digest.finalize().iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Who sent a final delivery and what it holds: a call sent again only joins the delivery its
/// own session started with the same command.
fn delivery_fingerprint(token: &str, envelope: &CommandEnvelope) -> String {
    use sha2::{Digest, Sha256};
    let mut digest = Sha256::new();
    digest.update(token.as_bytes());
    digest.update([0]);
    digest.update(serde_json::to_vec(&envelope.command_id).unwrap_or_default());
    digest.update([0]);
    digest.update(serde_json::to_vec(&envelope.command).unwrap_or_default());
    digest.finalize().iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Writes to the daemon log, as each one ends, how long every step of a final delivery took and
/// how the delivery ended. Other commands are not logged.
struct Steps {
    delivery: Option<String>,
    started: clock::Instant,
    /// What was read of GitHub before it says nothing of what the node presents.
    presented: Moment,
}

impl Steps {
    fn of(principal: &Principal, command: &Command) -> Self {
        let delivery = match (principal, command) {
            (Principal::Agent { .. }, Command::PresentResult { interaction_id, task_id, is_final: true, .. }) =>
                Some(format!("present_result {interaction_id} of {task_id}")),
            _ => validation_call(principal, command),
        };
        if let Some(delivery) = &delivery {
            log!("{delivery}: checking");
        }
        Self { delivery, started: clock::instant(), presented: Moment::now() }
    }

    async fn step<T>(&self, step: &str, work: impl std::future::Future<Output = T>) -> T {
        let since = clock::instant();
        let done = work.await;
        if let Some(delivery) = &self.delivery {
            log!("{delivery}: {step} took {} ms", alondra_core::clock::since(since).as_millis());
        }
        done
    }

    /// `work` of the delivery, its calls to GitHub counted as the deliveries': it shares what the
    /// delivery already read, and nothing read before it.
    fn delivering<F: std::future::Future>(&self, work: F) -> impl std::future::Future<Output = F::Output> + use<F> {
        alondra_engine_ports::github_limit::counted_as(alondra_engine_ports::github_limit::Origin::Deliveries, since(self.presented, work))
    }

    fn ended(&self, outcome: Result<Value, DomainError>) -> Result<Value, DomainError> {
        if let Some(delivery) = &self.delivery {
            let took = alondra_core::clock::since(self.started).as_millis();
            match &outcome {
                Ok(_) => log!("{delivery}: stored, {took} ms in all"),
                Err(error) => log!("{delivery}: refused {} after {took} ms: {}", error.code, error.message),
            }
        }
        outcome
    }
}

/// The commits of a final delivery as Alondra read them, and what it shows of its specs.
type DeliveryRead = (Vec<alondra_domain_model::CommitReading>, Option<alondra_domain_model::DeliveredValidation>);

/// Why the commits of a final delivery were not read, or its specs refuse it.
struct Unread {
    refusal: DomainError,
    /// GitHub did not report a base branch the commits are compared with.
    base_unread: bool,
}

impl From<DomainError> for Unread {
    fn from(refusal: DomainError) -> Self {
        Self { refusal, base_unread: false }
    }
}

/// What `reading` answers, once `verifying` passes. Both run at once and a refusal of `verifying` is
/// the answer whatever `reading` says, without waiting for it.
async fn alongside<T, E>(verifying: impl std::future::Future<Output = Result<(), E>>, reading: impl std::future::Future<Output = T>) -> Result<T, E> {
    tokio::pin!(verifying, reading);
    tokio::select! {
        verified = &mut verifying => {
            verified?;
            Ok(reading.await)
        }
        read = &mut reading => {
            verifying.await?;
            Ok(read)
        }
    }
}

/// Reads the commits of the final delivery in `command` and checks them against its specs; `None`
/// when there is nothing of the kind to read. It records nothing.
async fn delivery_readings<H: DomainHost>(host: &Arc<H>, principal: &Principal, command: &Command, steps: &Steps, git_within: std::time::Duration)
    -> Option<Result<DeliveryRead, Unread>> {
    let (Principal::Agent { .. }, Command::PresentResult { task_id, interaction_id, targets, is_final: true, .. }) = (principal, command) else { return None };
    if host.domain().state().interactions.contains_key(interaction_id) {
        return None;
    }
    Some(read_delivery(host, task_id, interaction_id, targets, steps, git_within).await)
}

async fn read_delivery<H: DomainHost>(host: &Arc<H>, task_id: &TaskId, interaction_id: &InteractionId, targets: &[alondra_domain_model::DeliveryTarget],
    steps: &Steps, git_within: std::time::Duration) -> Result<DeliveryRead, Unread> {
    let storage = || DomainError::new("storage_unavailable", "domain transaction could not be completed");
    let (checking, task, presented) = (host.clone(), task_id.clone(), targets.to_vec());
    let refusal = steps.step("checking the task's specs", alondra_core::clock::spawn_blocking(move || {
        let state = checking.domain().state();
        crate::spec_checks::delivery_refusal(checking.domain(), &state, &task, &presented)
    })).await.unwrap_or_else(|_| Some(storage()));
    if let Some(refusal) = refusal {
        return Err(refusal.into());
    }
    let tips: std::collections::BTreeMap<_, _> = match host.new_work_client() {
        Some(client) => steps.step("reading the base branches of the task's pull requests on GitHub", steps.delivering(client.base_heads(task_id))).await,
        None => Default::default(),
    };
    let base_unread = {
        let state = host.domain().state();
        state.tasks.get(task_id).is_some_and(|task| state.open_prs(task).any(|pr| !tips.contains_key(&pr.id)))
    };
    let (checking, task, delivery, targets) = (host.clone(), task_id.clone(), interaction_id.clone(), targets.to_vec());
    let read = alondra_core::clock::spawn_blocking(move || {
        let state = checking.domain().state();
        std::thread::scope(|scope| {
            let shown = scope.spawn(|| crate::validation_checks::delivered(checking.domain(), &state, &task, &delivery));
            let readings = crate::validation_checks::read_delivery(checking.domain(), &state, &task, &targets, &tips)?;
            Ok::<_, alondra_engine_ports::spec_reading::DeliveryUnread>((readings, shown.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic))))
        })
    });
    match steps.step("reading the task's delivered commits", alondra_core::clock::timeout(git_within, read)).await {
        Ok(Ok(Ok(read))) => Ok(read),
        Ok(Ok(Err(why))) => Err(Unread {
            base_unread: matches!(why, alondra_engine_ports::spec_reading::DeliveryUnread::Commit(_)) && base_unread,
            refusal: crate::validation_checks::delivery_not_read(&why),
        }),
        Ok(Err(_)) => Err(crate::validation_checks::delivery_unreadable("the check stopped before it finished").into()),
        Err(_) => Err(crate::validation_checks::delivery_read_timed_out(git_within).into()),
    }
}

/// The tools of the agent that sends a command, by the version they declare.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tools {
    Current,
    /// Started before Alondra was updated: they lack the fields added since.
    Older,
}

impl Tools {
    fn of(headers: &HeaderMap) -> Self {
        let declared = headers.get("x-alondra-client-version").and_then(|value| value.to_str().ok());
        if declared.is_some_and(|tools| alondra_core::update::newer(env!("CARGO_PKG_VERSION"), tools)) { Self::Older } else { Self::Current }
    }
}

// implements: spec-summaries/result
/// Why a final result that the user would review goes back to its agent: it says nothing first.
fn summary_refusal(command: &Command, tools: Tools) -> Option<DomainError> {
    let Command::PresentResult { is_final: true, nothing_to_review: false, card, .. } = command else { return None };
    (card.summary.is_none() && tools == Tools::Current).then(|| {
        let mut refusal = DomainError::new("summary_required",
            "Send with the result its summary, in the user's language: headline (one line of what changes for them), why, and one to six blocks that show it. The card opens with it and content follows");
        refusal.subject = Some("summary".into());
        refusal
    })
}

// implements: delivery-card/own-decisions/must-answer
/// Why work handed over goes back to its agent: it does not say what it decided without asking.
pub(crate) fn own_decisions_refusal(command: &Command, tools: Tools, state: &DomainState) -> Option<DomainError> {
    let (task_id, list) = match command {
        Command::PresentResult { task_id, is_final: true, nothing_to_review: false, card, .. } => (task_id, &card.own_decisions),
        Command::ReadyForValidation { task_id, own_decisions, .. } => (task_id, own_decisions),
        _ => return None,
    };
    if list.is_some() || tools == Tools::Older {
        return None;
    }
    let stages = &state.tasks.get(task_id)?.stages;
    let asked = match command {
        Command::ReadyForValidation { .. } => stages.staged && stages.role() == Some(ExecutionRole::Implementer),
        _ => !(stages.staged && stages.role() == Some(ExecutionRole::Validator)),
    };
    asked.then(|| {
        let mut refusal = DomainError::new("own_decisions_required",
            "Send own_decisions with it: every decision you took without asking the user that they would see or use differently or that is costly to undo, and every departure from the approved plan, each with what, why and departs_from_plan, in the user's language. An empty list means nothing was decided");
        refusal.subject = Some("own_decisions".into());
        refusal
    })
}

// implements: merge-queue/standing-acceptance

// implements: delivery-card/changed-since-accepted
/// What git says of each pull request of a delivery the user had accepted at another head.
fn compare_with_accepted(state: &DomainState, refresher: &dyn BranchRefresher, task_id: &TaskId, targets: &[DeliveryTarget]) -> Vec<SinceAccepted> {
    state.with_open_prs(task_id, targets).iter().filter_map(|target| {
        let DeliveryTarget::PullRequest { pr_id, head } = target else { return None };
        let pr = state.pull_requests.get(pr_id)?;
        let accepted = state.accepted_merge(pr_id).filter(|accepted| accepted.is_compared() && &accepted.head != head)?;
        let compared = refresher.main_checkout_of(state, task_id, &pr.repository)
            .map_or(Compared::Unreadable, |checkout| refresher.since_accepted(&checkout, &pr.base, &accepted.head, head));
        Some(SinceAccepted { pr_id: pr_id.clone(), accepted_head: accepted.head.clone(), head: head.clone(), compared, what: None })
    }).collect()
}

/// Why a delivery that changes something the user accepted goes back to its agent: it does not say
/// what changed. A note that names no pull request of it is refused for that by the rules.
pub(crate) fn changed_note_refusal(state: &DomainState, card: &CardSpec) -> Option<DomainError> {
    let named = |pr_id: &PrId| state.pull_requests.get(pr_id).map(|pr| format!("{}#{}", pr.repository, pr.number));
    let (name, accepted, difference) = card.since_accepted.iter().find_map(|since| {
        let Compared::Changed(difference) = &since.compared else { return None };
        let name = named(&since.pr_id)?;
        (!card.changed_since_accepted.iter().any(|note| note.pull_request.eq_ignore_ascii_case(&name)))
            .then_some((name, &since.accepted_head, difference))
    })?;
    if card.changed_since_accepted.iter().any(|note| !card.since_accepted.iter().any(|since| named(&since.pr_id).is_some_and(|name| note.pull_request.eq_ignore_ascii_case(&name)))) {
        return None;
    }
    const NAMED: usize = 20;
    let more = difference.files.len().saturating_sub(NAMED);
    let more = if more == 0 { String::new() } else { format!(" and {more} more") };
    let files = difference.files.iter().take(NAMED).cloned().collect::<Vec<_>>().join(", ");
    let mut refusal = DomainError::new("changed_since_accepted_required", format!(
        "The user accepted {name} at {accepted} and it changed since: {files}{more}. Say what changed in changed_since_accepted, one line of at most {CHANGED_NOTE_MAX} characters per pull request, in the user's language"));
    refusal.subject = Some("changed_since_accepted".into());
    Some(refusal)
}

/// A producer's command, from the reads and checks it needs before it is stored to the store's
/// answer.
async fn producer_command<H: DomainHost>(host: Arc<H>, principal: Principal, token: String, envelope: CommandEnvelope, tools: Tools) -> Result<Value, DomainError> {
    let steps = Steps::of(&principal, &envelope.command);
    let outcome = checked_producer_command(host, principal, token, envelope, tools, &steps).await;
    steps.ended(outcome)
}

async fn checked_producer_command<H: DomainHost>(
    host: Arc<H>, principal: Principal, token: String, envelope: CommandEnvelope, tools: Tools, steps: &Steps,
) -> Result<Value, DomainError> {
    let storage = || DomainError::new("storage_unavailable", "domain transaction could not be completed");
    let stored = matches!(&envelope.command, Command::PresentResult { interaction_id, is_final: true, .. } if final_delivery_stored(host.domain(), interaction_id));
    if matches!(principal, Principal::Agent { .. }) && !stored && let Some(refusal) = summary_refusal(&envelope.command, tools) {
        return Err(refusal);
    }
    if matches!(principal, Principal::Agent { .. }) && !stored && let Some(refusal) = own_decisions_refusal(&envelope.command, tools, &host.domain().state()) {
        return Err(refusal);
    }
    if let (Principal::Agent { .. }, Command::ReadyForValidation { task_id, .. } | Command::PresentResult { task_id, is_final: true, .. }) = (&principal, &envelope.command)
        && !stored
        && host.domain().state().tasks.get(task_id).is_some_and(|task| task.validation.owed_judgments().next().is_some())
    {
        let (writing, task) = (host.clone(), task_id.clone());
        steps.step("writing the user's judgments to the ledger", alondra_core::clock::spawn_blocking(move || {
            crate::person_ledger::write(writing.domain(), &task, false, |_| true)
        })).await.map_err(|_| storage())?;
    }
    if matches!(principal, Principal::Agent { .. }) && !stored && crate::card_language::declares(&envelope.command) {
        let user = alondra_core::clock::spawn_blocking(alondra_core::user_language::current).await.map_err(|_| storage())?;
        if let Some(refusal) = crate::card_language::refusal(&envelope.command, user) {
            return Err(refusal);
        }
    }
    let git_within = host.delivery_reviews().limits().git_within;
    if let Some(client) = host.new_work_client().filter(|_| !stored) {
        if let Principal::Agent { session_id, .. } = &principal {
            steps.step("reading the task's pull requests on GitHub", async {
                steps.delivering(client.catch_up_task(&session_id.as_str().into(), &envelope.command)).await?;
                steps.delivering(client.catch_up_heads(&envelope.command)).await;
                Ok::<(), DomainError>(())
            }).await?;
        }
    }
    let verifying = async {
        match host.new_work_client().filter(|_| !stored) {
            Some(client) => steps.step("checking the presented pull requests on GitHub", steps.delivering(client.verify_presentation(&envelope.command))).await,
            None => Ok(()),
        }
    };
    let reading = delivery_readings(&host, &principal, &envelope.command, steps, git_within);
    let read = alongside(verifying, reading).await?;
    let mut delivered = None;
    if let (Some(read), Command::PresentResult { task_id, .. }) = (read, &envelope.command) {
        let (readings, shown) = match read {
            Ok(read) => read,
            Err(unread) => return Err(match (&principal, host.new_work_client()) {
                (Principal::Agent { session_id, .. }, Some(client)) if unread.base_unread =>
                    client.held_back(&session_id.as_str().into(), &envelope.command).unwrap_or(unread.refusal),
                _ => unread.refusal,
            }),
        };
        delivered = shown;
        for reading in readings {
            crate::validation_checks::record_reading(host.domain(), task_id, reading)?;
        }
    }
    if let (Principal::Agent { session_id, .. }, Command::PresentResult { task_id, interaction_id, targets, is_final: true, .. })
        = (&principal, &envelope.command)
        && let state = host.domain().state()
        && !state.interactions.contains_key(interaction_id)
        && let Some(refusal) = steps.step("checking the worktree with git", host.domain().ports().worktrees().final_refusal(&state, session_id, task_id, targets, git_within)).await
    {
        return Err(refusal);
    }
    if let (Principal::Agent { session_id, .. }, Command::PresentResult { task_id, interaction_id, checklist, is_final: true, .. }) = (&principal, &envelope.command)
        && !checklist.is_empty()
        && let state = host.domain().state()
        && !state.interactions.contains_key(interaction_id)
        && let Some(refusal) = steps.step("checking the checklist's commits with git", host.domain().ports().worktrees().evidence_refusal(&state, session_id, task_id, checklist, git_within)).await
    {
        return Err(refusal);
    }
    if let (Principal::Agent { session_id, .. }, Command::AskQuestion { scope: Scope::Task { task_id }, card, .. }) = (&principal, &envelope.command)
        && let Some(destination) = &card.secret_destination
        && let state = host.domain().state()
        && let Some(refusal) = host.domain().ports().worktrees().secret_refusal(&state, session_id, task_id, destination)
    {
        return Err(refusal);
    }
    if let (Principal::Agent { .. }, Command::ConfirmCleanup { task_id, discard, .. }) = (&principal, &envelope.command)
        && let state = host.domain().state()
        && let Some(task) = state.tasks.get(task_id)
    {
        let left: Vec<(String, String)> = host.api().pull_requests.leftovers(host.domain(), task).await.into_iter()
            .filter(|(path, _)| !discard.contains(path))
            .collect();
        if !left.is_empty() {
            let mut refusal = DomainError::new("worktree_not_clean", alondra_engine_ports::worktrees::settle_text(task_id, &left));
            refusal.subject = Some("discard".into());
            return Err(refusal);
        }
    }
    let reviewed = if matches!(principal, Principal::Agent { .. }) && !stored {
        let state = host.domain().state();
        let github = host.domain().ports().github();
        let merger = host.new_work_client().map_or_else(|| github.merger.clone(), crate::client_routes::Client::pr_merger);
        steps.step("the public content review", steps.delivering(final_delivery_review(host.api(), host.home(), merger, github.reads.clone(), state, &envelope.command))).await
            .map_err(|refusal| match (&principal, host.new_work_client()) {
                (Principal::Agent { session_id, .. }, Some(client)) if refusal.code == crate::public_content::UNAVAILABLE =>
                    client.held_back(&session_id.as_str().into(), &envelope.command).unwrap_or(refusal),
                _ => refusal,
            })?
    } else { None };
    let captures = if matches!(principal, Principal::Agent { .. }) && !stored {
        let state = host.domain().state();
        let evidence = match &envelope.command {
            Command::PresentResult { task_id, is_final: true, .. } => crate::delivery_captures::evidence(host.domain(), &state, task_id),
            _ => vec![],
        };
        let gh = host.domain().ports().github().reads.clone();
        steps.step("checking the captures the pull request shows", steps.delivering(crate::delivery_captures::check(host.home(), &state, &envelope.command, &gh, &evidence))).await
            .map_err(|refusal| match (&principal, host.new_work_client()) {
                (Principal::Agent { session_id, .. }, Some(client)) if refusal.code == crate::delivery_captures::UNREADABLE =>
                    client.held_back(&session_id.as_str().into(), &envelope.command).unwrap_or(refusal),
                _ => refusal,
            })?
    } else { None };
    let tips = match (&envelope.command, host.new_work_client()) {
        (Command::ReadyForValidation { task_id, .. } | Command::RecordValidation { task_id, .. } | Command::RecordValidations { task_id, .. }
            | Command::AskJudgment { scope: Scope::Task { task_id }, .. }, Some(client)) =>
            steps.step("reading the base branches of the task's pull requests on GitHub", steps.delivering(client.base_heads(task_id))).await,
        _ => Default::default(),
    };
    let mut envelope = envelope;
    if matches!(envelope.command, Command::ReadyForValidation { .. } | Command::RecordValidation { .. } | Command::RecordValidations { .. } | Command::AskJudgment { .. })
        || crate::validation_checks::names_a_worktree(&envelope.command) {
        let (reading, mut command) = (host.clone(), envelope.command.clone());
        let stamped = steps.step("reading the task's commit with git", alondra_core::clock::spawn_blocking(move || {
            crate::validation_checks::stamp(reading.domain(), reading.delivery_reviews().readings(), &mut command, &tips).map(|()| command)
        })).await.unwrap_or_else(|_| Err(storage()))?;
        envelope.command = stamped;
    }
    if matches!(principal, Principal::Agent { .. }) && !stored && let Command::PresentResult { task_id, targets, is_final: true, card, .. } = &mut envelope.command {
        let (reading, task, presented) = (host.clone(), task_id.clone(), targets.clone());
        card.since_accepted = steps.step("comparing what the user accepted with what is delivered", alondra_core::clock::timeout(git_within, alondra_core::clock::spawn_blocking(move || {
            let state = reading.domain().state();
            reading.domain().ports().branch_refresher().map(|refresher| compare_with_accepted(&state, &*refresher, &task, &presented)).unwrap_or_default()
        }))).await.ok().and_then(Result::ok).unwrap_or_default();
        if tools == Tools::Current && let Some(refusal) = changed_note_refusal(&host.domain().state(), card) {
            return Err(refusal);
        }
    }
    let work = host.api().runtime.work(host.domain(), Lane::Producer).clone();
    steps.step("storing it", work.run(move || {
        check_launch_plan(host.domain(), host.home(), &envelope.command)?;
        host.api().tools.stamp_project(host.domain(), host.home(), &mut envelope.command);
        if let (Some(captures), Command::PresentResult { attachments, .. }) = (&captures, &mut envelope.command) {
            crate::delivery_captures::in_card_order(attachments, captures);
        }
        crate::spec_checks::stamp(host.domain(), &mut envelope.command)?;
        let implementers = match &envelope.command {
            Command::PresentResult { task_id, targets, .. } => {
                let state = host.domain().state();
                state.tasks.get(task_id).filter(|task| task.stages.staged && task.stages.role() == Some(ExecutionRole::Validator))
                    .and_then(|task| state.implementers_decisions(task, targets))
            }
            _ => None,
        };
        let kept = crate::result_files::keep(host.home(), &mut envelope.command, implementers)?;
        let executed = host.api().runtime.execute_bearer_answered(host.domain(), &token, &envelope, Box::new(|state| {
            reviewed.as_ref().map_or(Ok(()), |reviewed| reviewed.verify(state))
        }));
        if executed.is_err() && let Some(file) = kept {
            let _ = std::fs::remove_file(file);
        }
        match executed {
            Ok((outcome, replayed)) => {
                if let (Some(validation), Command::PresentResult { task_id, interaction_id, .. }) = (delivered, &envelope.command) {
                    crate::validation_checks::record_delivered(host.domain(), task_id, interaction_id, validation);
                }
                let mut answer = json!(outcome);
                if replayed {
                    answer["replayed"] = json!(true);
                }
                if let Some(notice) = task_wait_notice(host.domain(), &envelope.command).or_else(|| run_commands_notice(&envelope.command))
                    .or_else(|| auto_merge_notice(host.domain(), &envelope.command))
                    .or_else(|| ready_for_validation_notice(host.domain(), &envelope.command)) {
                    answer["notice"] = json!(notice);
                }
                if let Some(worktree) = validated_elsewhere(host.domain(), &envelope.command) {
                    answer["worktree"] = json!(worktree);
                }
                Ok(answer)
            }
            Err(error) => Err(error.into_domain_error(&envelope)),
        }
    })).await.unwrap_or_else(|_| Err(storage()))
}

/// The exact device the middleware verified, only while its approval persists.
fn signed_device<H: DomainHost>(host: &H, signed: &Option<Extension<Signed>>) -> Option<Signed> {
    let Some(Extension(signed)) = signed else {
        return None;
    };
    approved(host.home(), signed).ok().map(|()| signed.clone())
}

fn approved(home: &FsPath, device: &Signed) -> anyhow::Result<()> {
    anyhow::ensure!(crate::auth::approved_devices(home)?.iter().any(|entry| entry.id == device.device_id
        && entry.public_key == device.public_key), "device approval was revoked");
    Ok(())
}

/// Sender is the verified envelope identity; a body cannot change this principal.
/// The caller retains its ciphertext journal and rechecks device approval at commit.
pub(crate) fn encrypted_command_runtime(
    domain: &dyn Runtime, sender: &str, body: Option<&Value>,
    identity: TransportIdentity<'_>, authorize: impl FnOnce() -> anyhow::Result<()>,
) -> anyhow::Result<Value> {
    if sender != identity.0 {
        return Ok(json!({"status":422,"body":DomainError::new("invalid_input", "invalid encrypted sender identity")}));
    }
    let mut envelope: CommandEnvelope = match body
        .cloned()
        .and_then(|value| serde_json::from_value(value).ok())
    {
        Some(envelope) => envelope,
        None => {
            return Ok(
                json!({"status":422,"body":DomainError::new("invalid_input", "invalid domain command envelope")}),
            );
        }
    };
    if let Err(refusal) = crate::spec_checks::stamp(domain, &mut envelope.command).and_then(|()| crate::validation_checks::stamp(domain, &Default::default(), &mut envelope.command, &Default::default())) {
        return Ok(json!({"status":422,"body":refusal}));
    }
    let result = domain.execute(
        &Actor::User {
            user_id: format!("device:{sender}"),
        },
        &envelope,
        Some(identity),
        || {
            authorize()
                .map_err(|_| DomainError::new("forbidden", "device approval was revoked").into())
        },
    );
    Ok(match result {
        Ok(outcome) => json!({"status":200,"body":outcome}),
        Err(StoreError::Domain(error)) => {
            json!({"status":status_for(&error).as_u16(),"body":error})
        }
        Err(StoreError::Storage(error)) => return Err(error),
    })
}

pub(crate) async fn encrypted_resource_command_runtime(
    domain: &dyn Runtime, new_work: Option<&crate::client_routes::Client>,
    sender: &str, method: &str, path: &str, body: Option<&Value>,
    identity: TransportIdentity<'_>, authorize: impl Fn() -> anyhow::Result<()> + Sync,
) -> anyhow::Result<Value> {
    if sender != identity.0 {
        return Ok(json!({"status":422,"body":DomainError::new("invalid_input", "invalid encrypted sender identity")}));
    }
    resource_command_runtime(domain, new_work, sender, method, path, body, Some(identity), authorize).await
}

pub(crate) async fn resource_command_runtime(
    domain: &dyn Runtime, new_work: Option<&crate::client_routes::Client>,
    sender: &str, method: &str, path: &str, body: Option<&Value>,
    identity: Option<TransportIdentity<'_>>, authorize: impl Fn() -> anyhow::Result<()> + Sync,
) -> anyhow::Result<Value> {
    if method == "POST" && path == "/requests" && body.is_some_and(|body| body.get("text").is_some()) {
        let Some(client) = new_work else { anyhow::bail!("request launch support unavailable"); };
        let Some(body) = body else { anyhow::bail!("request body required"); };
        let reply = client.write(&format!("device:{sender}"), crate::client_routes::Write::NewRequest,
            body, identity, &authorize).await?;
        return Ok(reply.into_value());
    }
    let envelope = body.cloned()
        .and_then(|value| resource_envelope_from_path(method, path, value))
        .ok_or_else(|| DomainError::new("invalid_input", "invalid resource command"));
    let Ok(envelope) = envelope else {
        return Ok(json!({"status":422,"body":DomainError::new("invalid_input", "invalid resource command")}));
    };
    let result = domain.execute(
        &Actor::User { user_id: format!("device:{sender}") }, &envelope, identity,
        || authorize().map_err(|_| DomainError::new("forbidden", "device approval was revoked").into()),
    );
    Ok(match result {
        Ok(outcome) => json!({"status":200,"body":outcome}),
        Err(StoreError::Domain(error)) => json!({"status":status_for(&error).as_u16(),"body":error}),
        Err(StoreError::Storage(error)) => return Err(error),
    })
}
pub(crate) fn domain_error(error: DomainError) -> Response {
    (status_for(&error), Json(error)).into_response()
}
fn unsigned_read() -> Response {
    domain_error(DomainError::new("forbidden", "signed user device required"))
}
fn signed_read<H: DomainHost>(host: &H, signed: &Option<Extension<Signed>>) -> bool {
    signed_device(host, signed).is_some()
}
fn storage_error() -> Response {
    domain_error(DomainError::new(
        "storage_unavailable",
        "domain transaction could not be completed",
    ))
}
/// Whether the launch plan of a new Task is one a launch would accept: its folder exists and its
/// model and effort fit the request. A Task without a plan is refused by the domain itself.
pub(crate) fn check_launch_plan(domain: &dyn Runtime, home: &std::path::Path, command: &Command) -> Result<(), DomainError> {
    let tools = alondra_engine_ports::domain_api::DomainApi::of(domain.ports()).tools;
    match command {
        Command::CreateTask { request_id, launch: Some(plan), .. }
        | Command::SettleSuggestion { decision: SuggestionDecision::NewTask { request_id, launch: plan, .. }, .. } =>
        {
            if plan.mission.as_deref().unwrap_or_default().lines().filter(|line| !line.trim().is_empty()).take(2).count() < 2 {
                return Err(DomainError { subject: Some("launch.mission".into()), ..DomainError::new(
                    "task_mission_required",
                    "launch.mission needs at least two non-empty lines: describe the coherent work and how it will be verified; fold related findings into an open task instead of creating one task per finding",
                ) });
            }
            tools.validate_launch_plan(domain, home, request_id, plan)
        }
        Command::SettlePlanReview { task_id, outcome: alondra_domain_model::PlanReviewOutcome::PlanChanged { launch: plan, .. }, .. } => {
            let state = domain.state();
            let task = state.tasks.get(task_id).ok_or_else(|| DomainError::new("not_found", "task does not exist"))?;
            tools.validate_launch_plan(domain, home, &task.request_id, plan)
        }
        _ => Ok(()),
    }
}
fn store_error(error: StoreError) -> Response {
    match error {
        StoreError::Domain(error) => domain_error(error),
        StoreError::Storage(_) => storage_error(),
    }
}
#[cfg(test)]
mod tests {
    use crate::engine_tests::Kernel as _;
    use super::*;
    use crate::principal::Principal;
    use axum::http::StatusCode;
    use base64::{
        Engine as _,
        engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
    };
    use p256::ecdsa::{Signature, SigningKey, signature::Signer};
    use sha2::{Digest as _, Sha256};
    use std::collections::BTreeSet;

    #[test]
    fn the_implementer_of_a_task_in_stages_is_told_to_end_its_turn_for_the_validator() {
        let mut task: alondra_domain_model::Task = serde_json::from_value(serde_json::json!({
            "id": "t", "request_id": "r", "agent_id": "c", "title": "Refund part of an order", "state": "running", "revision": 1,
            "started": true, "review_prs": false, "created_revision": 0, "pending_user_inputs": [], "final_presentation": null, "pr_id": null,
            "dependencies": [], "stack": null, "documents": {}, "archived": false, "model": null,
        })).expect("a task as it is stored");
        assert_eq!(own_round_notice(&task), None, "a task without stages and without a round of its own says nothing");
        task.stages.staged = true;

        let told = own_round_notice(&task).expect("the implementer is told what happens next");

        assert!(told.starts_with("End your turn now") && told.contains("validator"), "{told}");
    }

    #[test]
    fn the_agent_that_validates_its_own_round_is_told_every_check_it_lists() {
        let items: Vec<serde_json::Value> = (0..25).map(|n| serde_json::json!({"subject": format!("billing/check-{n}"), "kind": "suite", "inputs": "sha256:x", "state": "running"})).collect();
        let task: alondra_domain_model::Task = serde_json::from_value(serde_json::json!({
            "id": "t", "request_id": "r", "agent_id": "c", "title": "Refund part of an order", "state": "running", "revision": 1,
            "started": true, "review_prs": false, "created_revision": 0, "pending_user_inputs": [], "final_presentation": null, "pr_id": null,
            "dependencies": [], "stack": null, "documents": {}, "archived": false, "model": null,
            "validation": {"rounds": [{"number": 2, "head": "c2", "implemented": "c2", "items": items, "scope": [], "state": "validating"}]},
        })).expect("a task as it is stored");

        let told = own_round_notice(&task).expect("the agent is told its round");

        assert!(told.contains("The round lists 25:"), "{told}");
        assert!((0..25).all(|n| told.contains(&format!("billing/check-{n} (suite)"))), "{told}");
    }

    #[tokio::test(start_paused = true)]
    async fn shared_terminal_feeds_recheck_revocation_and_same_identity_key_replacement() {
        use std::{future::{Future, poll_fn}, task::Poll};
        for replace_key in [false, true] {
            let home = crate::test_support::Directory::new();
            std::fs::create_dir_all(&home).unwrap();
            let domain = crate::engine_tests::open(&home).unwrap();
            let host = crate::domain_bootstrap::DomainDaemon::over(&home, domain).unwrap();
            let key = SigningKey::from_slice(&[27u8; 32]).unwrap();
            let public = STANDARD.encode(key.verifying_key().to_sec1_bytes());
            let device = host.auth().pair(&host.auth().new_pairing_code(), "Terminal", &public).unwrap();
            let signed = Signed { device_id: device.id.clone(), name: device.name, public_key: public };
            let initial = changes(State(host.clone()), Some(Extension(signed.clone())),
                RawQuery(Some("protocol=1&client=tui&lang=en&wait=0".into()))).await;
            let bytes = axum::body::to_bytes(initial.into_body(), 1 << 20).await.unwrap();
            let initial: Value = serde_json::from_slice(&bytes).unwrap();
            let query = format!("protocol=1&client=tui&lang=en&wait=20&cursor={}", initial["cursor"].as_str().unwrap());
            let mut first = Box::pin(changes(State(host.clone()), Some(Extension(signed.clone())), RawQuery(Some(query.clone()))));
            let mut second = Box::pin(changes(State(host.clone()), Some(Extension(signed)), RawQuery(Some(query))));
            poll_fn(|cx| {
                assert!(first.as_mut().poll(cx).is_pending());
                assert!(second.as_mut().poll(cx).is_pending());
                assert!(first.as_mut().poll(cx).is_pending());
                Poll::Ready(())
            }).await;
            let authority = crate::auth::Auth::open(&home).unwrap();
            if replace_key {
                let replacement = SigningKey::from_slice(&[28u8; 32]).unwrap();
                let path = home.join("devices.json");
                let mut devices: Vec<crate::auth::Device> = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
                devices.iter_mut().find(|saved| saved.id == device.id).unwrap().public_key =
                    STANDARD.encode(replacement.verifying_key().to_sec1_bytes());
                std::fs::write(&path, serde_json::to_vec(&devices).unwrap()).unwrap();
            } else {
                assert!(authority.revoke(&device.id).unwrap());
            }
            tokio::time::advance(std::time::Duration::from_secs(20)).await;
            for response in [first.await, second.await] {
                assert_eq!(response.status(), StatusCode::FORBIDDEN,
                    "the saved approval is checked again before either pending feed returns");
            }
        }
    }

    #[test]
    fn task_wait_reply_distinguishes_a_pending_wait_and_survives_reopening_the_store() {
        let home = crate::test_support::Directory::new();
        std::fs::create_dir_all(&home).unwrap();
        let domain = crate::engine_tests::open(&home).unwrap();
        let apply = |actor: Actor, command: Command| {
            let state = domain.state().unwrap();
            domain.execute(&actor, &CommandEnvelope {
                protocol_version: PROTOCOL_VERSION, data_epoch: state.data_epoch.clone(),
                command_id: format!("step-{}", state.revision).into(), expected_revision: state.revision, command,
            }, None, || Ok(())).unwrap()
        };
        let user = Actor::User { user_id: "fixture".into() };
        let orchestrator = Actor::Orchestrator { generation: 0 };
        let node = Actor::Agent { agent_id: "node".into() };
        apply(Actor::System, Command::RegisterAgent { agent_id: "node".into(), name: "Node".into(), at: 0 });
        apply(user.clone(), Command::CreateRequest { request_id: "r".into(), body: "Work".into(), auto_merge: false, maintenance: false, message: false });
        apply(orchestrator.clone(), Command::TitleRequest { request_id: "r".into(), title: "Work".into() });
        for (id, agent) in [("t", Some("node".into())), ("d", None)] {
            apply(orchestrator.clone(), Command::CreateTask { priority: Default::default(),
                task_id: id.into(), request_id: "r".into(), title: id.into(), agent_id: agent, review_prs: false,
                dependencies: BTreeSet::new(), stack: None, launch: Some(LaunchPlan::new("node", "/tmp")), plan_items: None, continues: None,
            });
        }
        apply(node.clone(), Command::StartTask { task_id: "t".into() });
        let wait = Command::WaitForTasks { task_id: "t".into(), tasks: BTreeSet::from(["d".into()]) };
        apply(node, wait.clone());
        assert!(task_wait_notice(&domain, &wait).unwrap().contains("End your turn"));
        drop(domain);
        let domain = crate::engine_tests::open(&home).unwrap();
        assert_eq!(domain.state().unwrap().tasks[&TaskId::from("t")].state, TaskState::WaitingDependency);
        let state = domain.state().unwrap();
        domain.execute(&user, &CommandEnvelope {
            protocol_version: PROTOCOL_VERSION, data_epoch: state.data_epoch.clone(), command_id: "cancel-d".into(),
            expected_revision: state.revision, command: Command::CancelTask { task_id: "d".into(), reason: None },
        }, None, || Ok(())).unwrap();
        if !domain.state().unwrap().tasks[&TaskId::from("d")].state.terminal() {
            let state = domain.state().unwrap();
            domain.execute(&Actor::System, &CommandEnvelope {
                protocol_version: PROTOCOL_VERSION, data_epoch: state.data_epoch.clone(), command_id: "cleanup-d".into(),
                expected_revision: state.revision, command: Command::RecordTaskCleanup { task_id: "d".into() },
            }, None, || Ok(())).unwrap();
        }
        assert!(task_wait_notice(&domain, &wait).unwrap().contains("Go on with your task"));
        drop(domain);
        let domain = crate::engine_tests::open(&home).unwrap();
        assert!(task_wait_notice(&domain, &wait).unwrap().contains("Go on with your task"));
        assert_eq!(domain.state().unwrap().tasks[&TaskId::from("t")].state, TaskState::Running);
    }

    #[test]
    fn continuation_storage_diagnostic_keeps_the_cause_in_the_daemon() {
        const PROBE: &str = "ALONDRA_CONTINUATION_LOG_PROBE";
        if std::env::var_os(PROBE).is_none() {
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "domain_api::tests::continuation_storage_diagnostic_keeps_the_cause_in_the_daemon", "--nocapture"])
                .env(PROBE, "1").output().unwrap();
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert!(output.status.success(), "{}\n{stderr}", String::from_utf8_lossy(&output.stdout));
            for expected in ["domain storage failure: operation=create_task command_id=continue-api",
                "persisting domain state", "injected continuation cause"] {
                assert!(stderr.contains(expected), "missing {expected}: {stderr}");
            }
            assert!(!stderr.contains("DO_NOT_LOG_COMMAND_BODY"), "{stderr}");
            return;
        }
        let (_home, host) = fixture();
        let root = crate::test_support::Directory::new();
        let path = alondra_engine_doubles::worktrees::testing::task_worktree(&root, "original");
        let path = path.to_str().unwrap();
        let plan = "- [ ] Build the answer\n";
        for (actor, id, command) in [
            (Actor::Orchestrator { generation: 0 }, "title", Command::TitleRequest { request_id: "request-a".into(), title: "Answer".into() }),
            (Actor::System, "worktree", Command::RecordTaskWorktree { task_id: "task-a".into(), path: path.into(),
                origin: WorktreeOrigin::Task, branch: Some("worktree-original".into()) }),
            (Actor::System, "plan", Command::HoldHook { interaction_id: "plan".into(), task_id: "task-a".into(), agent_id: "agent-a".into(),
                hold: Hold::Plan, body: plan.into(), options: Hold::Plan.options(), card: CardSpec::new(CardKind::Review, "Plan").content(ContentKind::Plan, plan) }),
            (Actor::User { user_id: "local-user".into() }, "approve", Command::AnswerQuestion {
                attachments: vec![], interaction_id: "plan".into(), option_id: Hold::APPROVE.into(), inputs: Default::default() }),
        ] {
            host.domain.execute(&actor, &envelope(&host, id, command), None, || Ok(())).unwrap();
        }
        let token = host.domain.kernel().issue(Principal::Orchestrator { generation: 0, execution_id: "continuation-probe".into() }).unwrap();
        let mut headers = HeaderMap::new();
        headers.insert("authorization", format!("Bearer {}", token.expose_for_child_environment()).parse().unwrap());
        let command = envelope(&host, "continue-api", Command::CreateTask { priority: Default::default(),
            task_id: "continued".into(), request_id: "request-a".into(), title: "DO_NOT_LOG_COMMAND_BODY".into(), agent_id: None,
            review_prs: false, dependencies: Default::default(), stack: None, plan_items: None, continues: Some("task-a".into()),
            launch: Some(serde_json::from_value(json!({"name":"node", "cwd":path, "model":"sonnet", "reason":"fixture", "mission":"Implement the requested change.\nVerify its behavior with the relevant tests."})).unwrap()),
        });
        let observer = rusqlite::Connection::open(alondra_engine_ports::journal::active_path(&host.home)).unwrap();
        observer.execute_batch("CREATE TRIGGER fail_continuation BEFORE INSERT ON task_checklists WHEN NEW.task_id='continued'
            BEGIN SELECT RAISE(ABORT,'injected continuation cause'); END;").unwrap();
        let before = host.domain.state();
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        runtime.block_on(async {
            let reply = execute_command(host.daemon.clone(), "127.0.0.1:12345".parse().unwrap(), None, headers.clone(), command.clone()).await;
            let bytes = axum::body::to_bytes(reply.into_body(), usize::MAX).await.unwrap();
            let response: Value = serde_json::from_slice(&bytes).unwrap();
            let text = response.to_string();
            assert!(text.contains("storage_unavailable"), "{text}");
            assert!(text.contains("domain transaction could not be completed"), "{text}");
            assert!(!text.contains("injected continuation cause") && !text.contains("persisting domain state"), "{text}");
            assert_eq!(host.domain.state(), before);
            observer.execute_batch("DROP TRIGGER fail_continuation").unwrap();
            let reply = execute_command(host.daemon.clone(), "127.0.0.1:12345".parse().unwrap(), None, headers, command).await;
            assert_eq!(reply.status(), StatusCode::OK);
        });
        let after = host.domain.state();
        assert_eq!(after.checklists.get(&TaskId::from("continued")), before.checklists.get(&TaskId::from("task-a")));
        assert!(!after.checklists.contains_key(&TaskId::from("task-a")));
        assert_eq!(after.tasks[&TaskId::from("continued")].worktrees[path].origin, WorktreeOrigin::Inherited);
    }

    #[test]
    fn runtime_progress_producer_capability_resolution_and_commit_run_off_worker() {
        let directory = crate::test_support::Directory::new();
        std::fs::create_dir_all(&directory).unwrap();
        drop(crate::engine_tests::open(&directory).unwrap());
        let host = crate::domain_bootstrap::DomainDaemon::open(&directory, &alondra_store_sqlite::Sqlite(&alondra_domain_rules::Rules)).unwrap();
        let domain = host.domain();
        let state = domain.state();
        domain.execute(&Actor::User { user_id: "fixture".into() }, &CommandEnvelope {
            protocol_version: PROTOCOL_VERSION, data_epoch: state.data_epoch.clone(), command_id: "request".into(), expected_revision: state.revision,
            command: Command::CreateRequest { request_id: "request".into(), body: "Work".into(), auto_merge: false, maintenance: false, message: false },
        }, None, || Ok(())).unwrap();
        let token = domain.kernel().issue(Principal::Orchestrator { generation: 0, execution_id: "fixture".into() }).unwrap();
        let mut headers = HeaderMap::new();
        headers.insert("authorization", format!("Bearer {}", token.expose_for_child_environment()).parse().unwrap());
        let state = domain.state();
        let envelope = CommandEnvelope {
            protocol_version: PROTOCOL_VERSION, data_epoch: state.data_epoch.clone(), command_id: "task".into(), expected_revision: state.revision,
            command: Command::CreateTask { priority: Default::default(), plan_items: None, continues: None, task_id: "task".into(), request_id: "request".into(), title: "Work".into(), agent_id: None,
                review_prs: false, dependencies: Default::default(), stack: None, launch: Some(serde_json::from_value(json!({"name":"node", "cwd":directory.to_string_lossy(), "model":"sonnet", "reason":"fixture", "mission":"Implement the requested change.\nVerify its behavior with the relevant tests."})).unwrap()) },
        };
        let driver = std::thread::current().id();
        let threads = Arc::new(std::sync::Mutex::new(Vec::new()));
        let running = threads.clone();
        domain.kernel().producer_work.on_start(move || {
            let thread = std::thread::current().id();
            assert_ne!(thread, driver, "producer authority/store work occupies the async worker");
            running.lock().unwrap().push(thread);
        });
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        runtime.block_on(async {
            let reply = execute_command(host, "127.0.0.1:12345".parse().unwrap(), None, headers, envelope).await;
            assert_eq!(reply.status(), StatusCode::OK);
        });
        assert_eq!(threads.lock().unwrap().len(), 2, "both capability resolution and the actual command use the producer lane");
        assert!(domain.state().tasks.contains_key(&"task".into()));
    }

    #[tokio::test]
    async fn committed_local_changes_accepts_only_views_queries() {
        let scratch_directory = crate::test_support::Directory::new();
        let home = scratch_directory.parent().unwrap().join(format!(
            "alondra-changes-dispatch-{}",
            crate::auth::random_hex(8)
        ));
        std::fs::create_dir(&home).unwrap();
        drop(crate::engine_tests::open(&home).unwrap());
        let auth = crate::auth::Auth::open(&home).unwrap();
        let key = SigningKey::from_slice(&[7u8; 32]).unwrap();
        let device = auth.pair(&auth.new_pairing_code(), "test-device",
            &STANDARD.encode(key.verifying_key().to_sec1_bytes())).unwrap();
        let signed = Some(Extension(Signed { device_id: device.id,
            name: device.name, public_key: device.public_key }));
        let host = crate::domain_bootstrap::DomainDaemon::open(&home, &alondra_store_sqlite::Sqlite(&alondra_domain_rules::Rules)).unwrap();
        let epoch = host.domain().state().data_epoch.0.clone();

        let legacy = changes::<crate::domain_bootstrap::DomainDaemon>(State(host.clone()), signed.clone(),
            RawQuery(Some(format!("data_epoch={epoch}&after=0&wait=0")))).await;
        assert_eq!(legacy.status(), StatusCode::UNPROCESSABLE_ENTITY);

        let views = changes::<crate::domain_bootstrap::DomainDaemon>(State(host.clone()), signed,
            RawQuery(Some("protocol=1&client=tui&lang=en&wait=0".into()))).await;
        assert_eq!(views.status(), StatusCode::OK);
        let bytes = axum::body::to_bytes(views.into_body(), 1024 * 1024).await.unwrap();
        let body: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(body["protocol"], 1);
        assert_eq!(body["superseded"], false);

        let unsigned = changes::<crate::domain_bootstrap::DomainDaemon>(State(host.clone()), None,
            RawQuery(Some("protocol=1&client=tui&lang=en&wait=0".into()))).await;
        assert_eq!(unsigned.status(), StatusCode::FORBIDDEN);
        drop(host);
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn delivery_recovery_routes_accept_only_bounded_exact_ids_and_cursors() {
        assert_eq!(delivery_evidence_query("after=0"), Some(0));
        assert_eq!(delivery_evidence_query("after=42"), Some(42));
        assert_eq!(resolve_delivery_attempt_id("/delivery-attempts/42/resolve"), Some(42));
        for query in ["", "after=-1", "after=1&other=2", "after=999999999999999999999"] {
            assert_eq!(delivery_evidence_query(query), None);
        }
        for path in ["/delivery-attempts/0/resolve",
            "/delivery-attempts/1/resolve?retry=1",
            "/delivery-attempts/../resolve"] {
            assert_eq!(resolve_delivery_attempt_id(path), None);
        }
    }
    #[test]
    fn encrypted_delivery_resolution_requires_authorized_exact_decision_and_replays() {
        let (home, host) = fixture();
        let _directory = host.test_directory.clone();
        let mut store = host.domain.store().lock().unwrap();
        let message = store.pending_messages().unwrap().into_iter()
            .find(|item| item.recipient_kind == "user").unwrap();
        let claim = store.claim_message(message.id).unwrap().unwrap();
        store.finish_message(claim.attempt_id, claim.version,
            alondra_core::delivery::State::Uncertain, Some("push_unknown")).unwrap();
        drop(store);
        let epoch = host.domain.state().data_epoch.clone();
        let body = json!({"protocol_version":2,"data_epoch":epoch,"expected_version":2,
            "decision":"retry"});
        let digest = [31u8; 32];
        let denied = encrypted_resolve_delivery_runtime(&*host.domain, &host.home, "phone-a", claim.attempt_id,
            Some(&body), ("phone-a", "work-a", &digest), || anyhow::bail!("revoked")).unwrap();
        assert_eq!(denied["status"], 403);
        let first = encrypted_resolve_delivery_runtime(&*host.domain, &host.home, "phone-a", claim.attempt_id,
            Some(&body), ("phone-a", "work-a", &digest), || Ok(())).unwrap();
        assert_eq!(first["status"], 200);
        assert_eq!(first["body"]["state"], "retryable");
        assert_eq!(first, encrypted_resolve_delivery_runtime(&*host.domain, &host.home, "phone-a", claim.attempt_id,
            Some(&body), ("phone-a", "work-a", &digest), || Ok(())).unwrap());
        let changed = encrypted_resolve_delivery_runtime(&*host.domain, &host.home, "phone-a", claim.attempt_id,
            Some(&json!({"protocol_version":2,"data_epoch":epoch,"expected_version":2,
                "decision":"discard"})), ("phone-a", "work-a", &[32u8; 32]), || Ok(())).unwrap();
        assert_eq!(changed["body"]["code"], "idempotency_conflict");
        let response = delivery_evidence_inner(&*host.domain, "after=0");
        assert_eq!(response.status(), StatusCode::OK);
        drop(host);
        std::fs::remove_dir_all(home).unwrap();
    }
    #[test]
    fn revocation_waits_for_delivery_resolution_receipt_commit() {
        use std::sync::mpsc;
        use std::time::Duration;

        let (home, host) = fixture();

        let _directory = host.test_directory.clone();
        let auth = crate::auth::Auth::open(&home).unwrap();
        let key = SigningKey::from_slice(&[77u8; 32]).unwrap();
        let code = auth.new_pairing_code();
        let device = auth.pair(&code, "Recovery phone",
            &STANDARD.encode(key.verifying_key().to_sec1_bytes())).unwrap();
        let mut store = host.domain.store().lock().unwrap();
        let message = store.pending_messages().unwrap().into_iter()
            .find(|item| item.recipient_kind == "user").unwrap();
        let claim = store.claim_message(message.id).unwrap().unwrap();
        store.finish_message(claim.attempt_id, claim.version,
            alondra_core::delivery::State::Uncertain, Some("push_unknown")).unwrap();
        drop(store);
        let epoch = host.domain.state().data_epoch.clone();
        let body = json!({"protocol_version":2,"data_epoch":epoch,"expected_version":2,
            "decision":"retry"});
        let (checked_tx, checked_rx) = mpsc::channel();
        let (resume_tx, resume_rx) = mpsc::channel();
        let writer_home = home.clone();
        let writer_host = host.clone();
        let writer_id = device.id.clone();
        let writer = std::thread::spawn(move || {
            encrypted_resolve_delivery_runtime(&*writer_host.domain, &writer_host.home, &writer_id, claim.attempt_id,
                Some(&body), (&writer_id, "recovery-work", &[31u8; 32]), || {
                    anyhow::ensure!(crate::auth::Auth::open(&writer_home)?.list().iter()
                        .any(|entry| entry.id == writer_id));
                    checked_tx.send(()).unwrap();
                    resume_rx.recv().unwrap();
                    Ok(())
                }).unwrap()
        });
        checked_rx.recv().unwrap();
        let (revoked_tx, revoked_rx) = mpsc::channel();
        let revoker_home = home.clone();
        let revoke_id = device.id.clone();
        let revoker = std::thread::spawn(move || {
            revoked_tx.send(crate::auth::Auth::open(&revoker_home).unwrap()
                .revoke(&revoke_id).unwrap()).unwrap();
        });
        assert!(revoked_rx.recv_timeout(Duration::from_millis(50)).is_err(),
            "revocation returned before the recovery commit");
        resume_tx.send(()).unwrap();
        assert_eq!(writer.join().unwrap()["status"], 200);
        assert!(revoked_rx.recv().unwrap(), "revocation ends once the recovery committed, however long the machine takes");
        revoker.join().unwrap();
        assert!(!crate::auth::Auth::open(&home).unwrap().list().iter()
            .any(|entry| entry.id == device.id));
        drop(host);
        std::fs::remove_dir_all(home).unwrap();
    }
    fn envelope(host: &Host, id: &str, command: Command) -> CommandEnvelope {
        let state = host.domain.state();
        CommandEnvelope {
            protocol_version: 2,
            data_epoch: state.data_epoch.clone(),
            command_id: id.into(),
            expected_revision: state.revision,
            command,
        }
    }

    #[test]
    fn resource_router_constructs_without_method_collisions() {
        let _ = routes::<crate::domain_bootstrap::DomainDaemon>();
    }

    // spec: node-calls/spec-tools/spec-run-records-what-the-command-line-records
    #[tokio::test]
    async fn the_commands_a_node_hands_alondra_have_a_route() {
        let app = routes::<crate::domain_bootstrap::DomainDaemon>();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let (_, host) = fixture();
        let server = tokio::spawn(async move { axum::serve(listener, app.with_state(host.daemon.clone())).await.unwrap() });
        for path in ["/tasks/t-1/command-runs", "/tasks/t-1/spec-runs"] {
            let status = reqwest::Client::new().post(format!("{base}{path}")).send().await.unwrap().status();
            assert_ne!(status, reqwest::StatusCode::NOT_FOUND, "{path}");
        }
        server.abort();
    }

    #[test]
    fn attachment_download_paths_are_canonical_and_cannot_carry_filesystem_paths() {
        let root = "/interactions/i-1/attachments/clip.mp4/content";
        assert!(approved_resource_read_path(&format!("{root}?offset=0")));
        assert!(approved_resource_read_path(&format!("{root}?offset=65536&version=1-2-3")));
        assert_eq!(attachment_content_path("/interactions/github.com%2Fa%2Fb%231/attachments/a/content?offset=0"),
            Some(("github.com/a/b#1".into(), "a".into(), "offset=0".into())));
        for path in [
            format!("{root}?offset=0&path=/etc/passwd"),
            format!("{root}?offset=1"),
            format!("{root}?offset=0&offset=0"),
            "/interactions/i/attachments/%0A/content?offset=0".into(),
            "/interactions/i/attachments/%3aclip/content?offset=0".into(),
            "/interactions/i/attachments/clip.mp4/content/extra?offset=0".into(),
        ] {
            assert!(!approved_resource_read_path(&path), "{path}");
        }
    }

    #[test]
    fn resource_mutation_allowlist_tracks_the_registered_methods() {
        for (method, path) in [
            ("POST", "/requests"), ("POST", "/requests/r-1/tasks"),
            ("POST", "/questions"), ("POST", "/action-requests"), ("POST", "/messages"), ("POST", "/problems"),
            ("PATCH", "/tasks/t-1"), ("PUT", "/tasks/t-1/assignee"),
            ("POST", "/tasks/t-1/results"), ("PUT", "/interactions/i-1/subject"), ("POST", "/tasks/t-1/cleanup"), ("PUT", "/tasks/t-1/post-merge-work"),
            ("POST", "/schedules"), ("PUT", "/tasks/t-1/task-wait"), ("POST", "/tasks/t-1/spec-runs"),
        ] {
            let schedule = alondra_engine_ports::schedule_routes::approved_mutation_path(method, path, true);
            assert!(is_resource_mutation_path(method, path) || schedule, "{method} {path}");
        }
        assert!(!is_resource_mutation_path("POST", "/commands"));
        assert!(!is_resource_mutation_path("POST", "/merge-authorizations/claim"),
            "semantic merge resolution is local producer authority, never a relay route");
        assert!(!is_resource_mutation_path("POST", "/tasks/t-1/merge-authorizations/auth-1/claim"));
        for (method, path) in [
            ("GET", "/questions"), ("PUT", "/questions"),
            ("POST", "/questions/extra"), ("POST", "/action-requests/extra"),
            ("POST", "/messages/extra"),
        ] {
            assert!(!is_resource_mutation_path(method, path), "{method} {path}");
        }
        assert!(!is_resource_mutation_path("POST", "/tasks/t-1/unknown"));
        assert!(!approved_resource_read_path("/"));
        assert!(!approved_resource_read_path("/tasks?limit=20"));
        assert!(!approved_resource_read_path("/tasks?unknown=1"));
        assert!(!approved_resource_read_path("/merge-authorizations/auth-1"));
        assert!(!approved_resource_read_path("/pull-requests/github.com%2Fowner%2Frepo%23154/diff"));
        assert!(approved_resource_read_path("/delivery-attempts?after=0"));
        assert!(!approved_resource_read_path("/delivery-attempts?after=0&all=1"));
        assert_eq!(
            decoded_pull_request_id("github.com%2Fowner%2Frepo%23154")
                .as_deref(),
            Some("github.com/owner/repo#154")
        );
        assert!(
            decoded_pull_request_id("github.com%252Fowner%252Frepo%2523154")
                .is_none()
        );
        assert!(!approved_resource_read_path("/merge-authorizations/../auth-1"));
        assert!(!is_resource_mutation_path("POST", "/tasks//start"));
        assert!(!is_resource_mutation_path("POST", "/tasks/../start"));
    }

    #[test]
    fn card_title_contract_adapts_only_absent_legacy_fields() {
        let literal = "# Release design\n\nKeep every heading.";
        let legacy = json!({"kind":"publish_information", "card":{
            "kind":"know", "need":"Release design", "content":{"kind":"report","body":literal}
        }});
        let mut adapted = legacy.clone();
        adapt_legacy_card_fields(adapted.as_object_mut().unwrap());
        assert_eq!(adapted["card"]["title"], "Release design");
        assert_eq!(adapted["card"]["need"], "Read this update");
        assert_eq!(adapted["card"]["content"]["body"], literal);
        for content in [None, Some(Value::Null)] {
            let mut body_only = json!({"kind":"publish_information", "body":literal,
                "card":{"kind":"know","need":"Release design"}});
            if let Some(content) = content { body_only["card"]["content"] = content; }
            adapt_legacy_card_fields(body_only.as_object_mut().unwrap());
            assert_eq!(body_only["card"]["content"]["body"], literal);
        }
        for title in [json!("New subject"), json!(""), Value::Null] {
            let mut explicit = legacy.clone();
            explicit["card"]["title"] = title;
            let before = explicit.clone();
            adapt_legacy_card_fields(explicit.as_object_mut().unwrap());
            assert_eq!(explicit, before, "explicit titles reach domain validation unchanged");
        }
        let mut grouped = json!({"kind":"ask_questions","questions":[{"need":"Which design?"},{"title":"Theme","need":"Which theme?"}]});
        adapt_legacy_card_fields(grouped.as_object_mut().unwrap());
        assert_eq!(grouped["questions"][0]["title"], "Question 1");
        assert_eq!(grouped["questions"][0]["need"], "Which design?");
        assert_eq!(grouped["questions"][1]["title"], "Theme");
    }

    #[test]
    fn resource_routes_adapt_to_strict_typed_commands() {
        let meta = json!({"data_epoch":"epoch","command_id":"stable-1","expected_revision":7});
        let mut create_task = meta.clone();
        create_task["task_id"] = json!("task-1");
        create_task["title"] = json!("Build");
        create_task["agent_id"] = Value::Null;
        create_task["review_prs"] = json!(false);
        create_task["dependencies"] = json!([]);
        create_task["stack"] = Value::Null;
        let adapted = resource_envelope_from_path("POST", "/requests/r-1/tasks", create_task).unwrap();
        assert_eq!(adapted.command, Command::CreateTask { priority: Default::default(), plan_items: None, continues: None,
            task_id: "task-1".into(), request_id: "r-1".into(), title: "Build".into(),
            agent_id: None, review_prs: false, dependencies: Default::default(), stack: None, launch: None,
        });
        let mut assign = meta.clone();
        assign["agent_id"] = json!("node-1");
        let adapted = resource_envelope_from_path("PUT", "/tasks/task-1/assignee", assign).unwrap();
        assert_eq!(adapted.command, Command::AssignTask { task_id: "task-1".into(), agent_id: "node-1".into(), model: None });
        let mut absorb = meta.clone();
        absorb["into_task"] = json!("task-2");
        let adapted = resource_envelope_from_path("POST", "/tasks/task-1/absorption", absorb).unwrap();
        assert_eq!(adapted.command, Command::AbsorbTask { task_id: "task-1".into(), into_task: "task-2".into() });
        assert!(is_resource_mutation_path("POST", "/tasks/task-1/absorption"));
        let adapted = resource_envelope_from_path("POST", "/tasks/task-1/cleanup", meta.clone()).unwrap();
        assert_eq!(adapted.command, Command::ConfirmCleanup { task_id: "task-1".into(), discard: Vec::new(), not_done: vec![] });
        let mut declare = meta.clone();
        declare["reason"] = json!("release.sh");
        let adapted = resource_envelope_from_path("PUT", "/tasks/task-1/post-merge-work", declare).unwrap();
        assert_eq!(adapted.command, Command::DeclarePostMergeWork { task_id: "task-1".into(), reason: Some("release.sh".into()), waits_for: vec![] });
        let adapted = resource_envelope_from_path("PUT", "/tasks/task-1/post-merge-work", meta.clone()).unwrap();
        assert_eq!(adapted.command, Command::DeclarePostMergeWork { task_id: "task-1".into(), reason: None, waits_for: vec![] });
        let mut wait = meta.clone();
        wait["tasks"] = json!(["task-2", "task-3"]);
        let adapted = resource_envelope_from_path("PUT", "/tasks/task-1/task-wait", wait).unwrap();
        assert_eq!(adapted.command, Command::WaitForTasks { task_id: "task-1".into(), tasks: ["task-2".into(), "task-3".into()].into_iter().collect() });
        let mut mismatched = meta.clone();
        mismatched["task_id"] = json!("other-task");
        mismatched["title"] = json!("Build");
        assert!(resource_envelope_from_path("PATCH", "/tasks/task-1", mismatched).is_none());
        let mut unknown = meta.clone();
        unknown["surprise"] = json!(true);
        assert!(resource_envelope_from_path("POST", "/messages", unknown).is_none());
        let mut legacy_shape = json!({"data_epoch":"epoch","command_id":"stable-1","expected_revision":7,
            "protocol_version":2,"request_id":"request-1","body":"Work","auto_merge":false});
        assert!(resource_envelope_from_path("POST", "/requests", legacy_shape.take()).is_none());
    }
    fn seeded(host: &Host) {
        for (actor, id, command) in [
            (
                Actor::System,
                "agent",
                Command::RegisterAgent {
                    agent_id: "agent-a".into(),
                    name: "Synthetic agent".into(), at: 0
                },
            ),
            (
                Actor::User {
                    user_id: "local-user".into(),
                },
                "request",
                Command::CreateRequest {
                    request_id: "request-a".into(),
                    body: "Synthetic request".into(), auto_merge: false, maintenance: false, message: false,
                },
            ),
            (
                Actor::Orchestrator { generation: 0 },
                "task",
                Command::CreateTask { priority: Default::default(), plan_items: None, continues: None,
                    task_id: "task-a".into(),
                    request_id: "request-a".into(),
                    title: "Synthetic task".into(),
                    agent_id: Some("agent-a".into()),
                    review_prs: true,
                    dependencies: BTreeSet::new(),
                    stack: None,
                    launch: Some(alondra_domain_model::LaunchPlan::new("node", "/tmp")),
                },
            ),
            (
                Actor::System,
                "info",
                Command::PublishInformation {
                    interaction_id: "info-a".into(),
                    scope: Scope::Task {
                        task_id: "task-a".into(),
                    },
                    recipient: Recipient::User,
                    body: "Information".into(),
                    attachments: vec![], card: alondra_domain_model::CardSpec::derived(alondra_domain_model::CardKind::Know, "Read the update"),
                },
            ),
        ] {
            host.domain
                .execute(&actor, &envelope(host, id, command), None, || Ok(()))
                .unwrap();
        }
    }
    struct Host {
        daemon: Arc<crate::domain_bootstrap::DomainDaemon>,
        domain: Arc<dyn Runtime>,
        home: std::path::PathBuf,
        test_directory: Arc<crate::test_support::Directory>,
    }

    fn fixture() -> (std::path::PathBuf, Arc<Host>) {
        let directory = crate::test_support::Directory::new();
        std::fs::create_dir_all(&directory).unwrap();
        drop(crate::engine_tests::open(&directory).unwrap());
        let daemon = crate::domain_bootstrap::DomainDaemon::open(&directory, &alondra_store_sqlite::Sqlite(&alondra_domain_rules::Rules)).unwrap();
        let host = Arc::new(Host {
            domain: daemon.domain(),
            daemon,
            home: directory.to_path_buf(),
            test_directory: Arc::new(directory),
        });
        seeded(&host);
        (host.home.clone(), host)
    }
    async fn server(host: Arc<Host>) -> (String, tokio::task::JoinHandle<()>, SigningKey, String) {
        let auth = Arc::new(crate::auth::Auth::open(&host.home).unwrap());
        let key = SigningKey::from_slice(&[7u8; 32]).unwrap();
        let code = auth.new_pairing_code();
        let device = auth
            .pair(
                &code,
                "Test iPhone",
                &STANDARD.encode(key.verifying_key().to_sec1_bytes()),
            )
            .unwrap();
        let app = crate::domain_api::routes::<crate::domain_bootstrap::DomainDaemon>()
        .with_state(host.daemon.clone())
        .layer(axum::middleware::from_fn_with_state(
            auth,
            crate::auth::guard,
        ));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let handle = tokio::spawn(async move {
            axum::serve(
                listener,
                app.into_make_service_with_connect_info::<SocketAddr>(),
            )
            .await
            .unwrap();
        });
        (base, handle, key, device.id)
    }
    fn signed_get(
        client: &reqwest::Client,
        base: &str,
        key: &SigningKey,
        device_id: &str,
        path: &str,
    ) -> reqwest::RequestBuilder {
        // The verifier rejects replayed signatures. Two GETs in the same
        // millisecond otherwise sign identical bytes and make this test flaky.
        static LAST_TIMESTAMP: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);
        let now = alondra_core::now_millis();
        let timestamp = loop {
            let previous = LAST_TIMESTAMP.load(std::sync::atomic::Ordering::SeqCst);
            let next = now.max(previous + 1);
            if LAST_TIMESTAMP.compare_exchange(
                previous, next,
                std::sync::atomic::Ordering::SeqCst,
                std::sync::atomic::Ordering::SeqCst,
            ).is_ok() { break next; }
        };
        let message = crate::auth::signed_message("GET", path, &timestamp.to_string(), b"");
        let signature: Signature = key.sign(message.as_bytes());
        client
            .get(format!("{base}{path}"))
            .header("x-alondra-device", device_id)
            .header("x-alondra-timestamp", timestamp.to_string())
            .header(
                "x-alondra-signature",
                STANDARD.encode(signature.to_der().as_bytes()),
            )
    }
    #[tokio::test]
    async fn local_user_write_waits_for_cutover_while_encrypted_receipts_and_capabilities_work() {
        let (home, host) = fixture();
        let _directory = host.test_directory.clone();
        let (base, server, key, device_id) = server(host.clone()).await;
        let client = reqwest::Client::new();
        let request = envelope(
            &host,
            "read-once",
            Command::MarkRead {
                interaction_id: "info-a".into(),
            },
        );
        let first = client.post(format!("{base}/commands")).json(&request).send().await.unwrap();
        assert_eq!(first.status(), reqwest::StatusCode::NOT_FOUND, "there is no generic command endpoint");
        let body = serde_json::to_value(&request).unwrap();
        let result = encrypted_command_runtime(
            &*host.domain,
            "phone-a",
            Some(&body),
            ("phone-a", "request-one", &[1; 32]),
            || Ok(()),
        )
        .unwrap();
        assert_eq!(result["status"], 200);
        assert_eq!(
            result,
            encrypted_command_runtime(
                &*host.domain,
                "phone-a",
                Some(&body),
                ("phone-a", "request-one", &[1; 32]),
                || Ok(())
            )
            .unwrap()
        );
        let conflict = encrypted_command_runtime(
            &*host.domain,
            "phone-b",
            Some(&body),
            ("phone-b", "request-one", &[1; 32]),
            || Ok(()),
        )
        .unwrap();
        assert_eq!(
            conflict["status"], 409,
            "another sender is not a retry of the original user"
        );
        let second = envelope(&host, "info-b", Command::PublishInformation {
            interaction_id: "info-b".into(), scope: Scope::Task { task_id: "task-a".into() }, recipient: Recipient::User,
            body: "More information".into(), attachments: vec![],
            card: alondra_domain_model::CardSpec::derived(alondra_domain_model::CardKind::Know, "Read the second update"),
        });
        host.domain.execute(&Actor::System, &second, None, || Ok(())).unwrap();
        let remote = envelope(
            &host,
            "remote-read",
            Command::MarkRead {
                interaction_id: "info-b".into(),
            },
        );
        let body = serde_json::to_value(remote).unwrap();
        let result = encrypted_command_runtime(
            &*host.domain,
            "phone-a",
            Some(&body),
            ("phone-a", "request-two", &[2; 32]),
            || Ok(()),
        )
        .unwrap();
        assert_eq!(result["status"], 200);
        assert_eq!(
            result,
            encrypted_command_runtime(
                &*host.domain,
                "phone-a",
                Some(&body),
                ("phone-a", "request-two", &[2; 32]),
                || Ok(())
            )
            .unwrap()
        );
        let pending_before_mismatch = host.domain.store().lock().unwrap().pending_messages().unwrap();
        let mismatch = encrypted_command_runtime(
            &*host.domain,
            "phone-a",
            Some(&body),
            ("phone-a", "request-two", &[3; 32]),
            || Ok(()),
        )
        .unwrap();
        assert_eq!(mismatch["body"]["code"], "idempotency_conflict");
        assert_eq!(
            host.domain.store().lock().unwrap().pending_messages().unwrap(),
            pending_before_mismatch,
        );
        assert!(
            host.domain
                .store()
                .lock()
                .unwrap()
                .delivery_evidence()
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            client
                .get(format!("{base}/capabilities"))
                .send()
                .await
                .unwrap()
                .status(),
            reqwest::StatusCode::FORBIDDEN
        );
        let capabilities: Value = signed_get(&client, &base, &key, &device_id, "/capabilities")
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(capabilities["data_epoch"], host.domain.state().data_epoch.0);
        assert_eq!(
            signed_get(&client, &base, &key, &device_id, "/inbox?filter=all").send().await.unwrap().status(),
            reqwest::StatusCode::NOT_FOUND
        );
        crate::auth::Auth::open(&home)
            .unwrap()
            .revoke(&device_id)
            .unwrap();
        assert_eq!(
            signed_get(&client, &base, &key, &device_id, "/capabilities")
                .send()
                .await
                .unwrap()
                .status(),
            reqwest::StatusCode::FORBIDDEN
        );
        server.abort();
        let _ = server.await;
        drop(host);
        std::fs::remove_dir_all(home).unwrap();
    }
    #[tokio::test]
    async fn an_operation_this_daemon_does_not_know_says_its_client_is_newer() {
        let (_home, host) = fixture();
        let _directory = host.test_directory.clone();
        let (base, server, _, _) = server(host.clone()).await;
        let token = host.domain.kernel().issue(Principal::Agent {
            session_id: "agent-a".into(), task_binding: None, provider_agent_id: None,
        }).unwrap();
        let state = host.domain.state();
        let send = |client: &'static str| {
            reqwest::Client::new().post(format!("{base}/questions"))
                .bearer_auth(token.expose_for_child_environment())
                .header("x-alondra-client-version", client)
                .json(&json!({"data_epoch":state.data_epoch,"command_id":"card","expected_revision":state.revision,"interaction_id":"card",
                    "scope":{"kind":"task","task_id":"task-a"},"recipient":{"kind":"user"},"body":"x","blocking":false,
                    "card":{"kind":"decide","need":"Need","a_field_of_a_later_release":true}}))
                .send()
        };
        let newer = send("999.0.0").await.unwrap();
        assert_eq!(newer.status(), reqwest::StatusCode::CONFLICT);
        let refusal: Value = newer.json().await.unwrap();
        assert_eq!(refusal["code"], "version_mismatch", "{refusal}");
        let text = refusal["message"].as_str().unwrap();
        assert!(text.contains("999.0.0") && text.contains(env!("CARGO_PKG_VERSION")), "{text}");

        let same = send(env!("CARGO_PKG_VERSION")).await.unwrap();
        assert_eq!(same.status(), reqwest::StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(same.json::<Value>().await.unwrap()["code"], "invalid_input");
        server.abort();
    }

    #[tokio::test]
    async fn card_title_contract_accepts_a_live_legacy_mcp_producer() {
        let (home, host) = fixture();
        let _directory = host.test_directory.clone();
        let (base, server, _, _) = server(host.clone()).await;
        let token = host.domain.kernel().issue(Principal::Agent {
            session_id: "agent-a".into(), task_binding: None, provider_agent_id: None,
        }).unwrap();
        let state = host.domain.state();
        let literal = "# Release design\n\nThe document remains literal.";
        let response = reqwest::Client::new().post(format!("{base}/questions"))
            .bearer_auth(token.expose_for_child_environment())
            .json(&json!({"data_epoch":state.data_epoch,"command_id":"legacy-card","expected_revision":state.revision,
                "interaction_id":"legacy-card","scope":{"kind":"task","task_id":"task-a"},
                "recipient":{"kind":"user"},"body":literal,"blocking":false,
                "options":[{"id":"atlas","label":"Atlas","description":"Use the larger text"},
                    {"id":"borealis","label":"Borealis","description":"Use the compact text"}],
                "card":{"kind":"decide","need":"Release design","why":"The release needs one design",
                    "content":{"kind":"options","body":literal}}}))
            .send().await.unwrap();
        let status = response.status();
        let answer: Value = response.json().await.unwrap();
        assert_eq!(status, reqwest::StatusCode::OK, "{answer}");
        let state = host.domain.state();
        let card = &state.interactions[&"legacy-card".into()].card;
        assert_eq!(card.title.as_deref(), Some("Release design"));
        assert_eq!(card.need, "Choose an option");
        assert_eq!(card.content.as_ref().unwrap().body, literal);
        assert_eq!(card.language, None, "a session that started before the field passes without declaring it");
        server.abort();
        let _ = server.await;
        drop(host);
        std::fs::remove_dir_all(home).unwrap();
    }

    #[tokio::test]
    async fn a_node_card_in_another_language_than_the_users_is_refused_until_it_is_rewritten() {
        let (home, host) = fixture();
        let _directory = host.test_directory.clone();
        let (base, server, _, _) = server(host.clone()).await;
        let token = host.domain.kernel().issue(Principal::Agent {
            session_id: "agent-a".into(), task_binding: None, provider_agent_id: None,
        }).unwrap();
        let user = alondra_core::user_language::current();
        let other = if user == alondra_view_model::Lang::Es { "en" } else { "es" };
        let own = if user == alondra_view_model::Lang::Es { "es" } else { "en" };
        let send = |language: &'static str| {
            let state = host.domain.state();
            let request = reqwest::Client::new().post(format!("{base}/questions"))
                .bearer_auth(token.expose_for_child_environment())
                .json(&json!({"data_epoch":state.data_epoch,"command_id":format!("language-{language}"),"expected_revision":state.revision,
                    "interaction_id":"language-card","scope":{"kind":"task","task_id":"task-a"},
                    "recipient":{"kind":"user"},"body":"Elige un diseño","blocking":false,
                    "options":[{"id":"atlas","label":"Atlas"},{"id":"borealis","label":"Borealis"}],
                    "card":{"kind":"decide","title":"Release design","need":"Choose a design","why":"The release needs one design","language":language}}));
            async move { request.send().await.unwrap() }
        };
        let refused = send(other).await;
        assert_eq!(refused.status(), reqwest::StatusCode::UNPROCESSABLE_ENTITY);
        let body: Value = refused.json().await.unwrap();
        assert_eq!((body["code"].as_str(), body["subject"].as_str()), (Some("card_language_mismatch"), Some("language")), "{body}");
        assert!(body["message"].as_str().unwrap().contains(&format!("language \"{own}\"")), "{body}");
        assert!(!host.domain.state().interactions.contains_key(&"language-card".into()), "a refused card is not sent");
        let accepted = send(own).await;
        let status = accepted.status();
        assert_eq!(status, reqwest::StatusCode::OK, "{}", accepted.text().await.unwrap());
        let card = &host.domain.state().interactions[&"language-card".into()].card;
        assert_eq!(card.language, Some(user));
        server.abort();
        let _ = server.await;
        drop(host);
        std::fs::remove_dir_all(home).unwrap();
    }

    #[tokio::test]
    async fn a_producer_cannot_choose_user_authority_or_spoof_an_actor() {
        let (home, host) = fixture();
        let _directory = host.test_directory.clone();
        let (base, server, _, _) = server(host.clone()).await;
        let client = reqwest::Client::new();
        let token = host
            .domain
            .kernel().issue(Principal::Agent {
                session_id: "agent-a".into(),
                task_binding: None,
                provider_agent_id: None,
            })
            .unwrap();
        let cursor = client.get(format!("{base}/capabilities"))
            .bearer_auth(token.expose_for_child_environment()).send().await.unwrap();
        assert_eq!(cursor.status(), reqwest::StatusCode::OK);
        assert_eq!(cursor.json::<Value>().await.unwrap()["protocol_version"], PROTOCOL_VERSION);
        assert_eq!(client.get(format!("{base}/capabilities"))
            .bearer_auth("not-a-capability").send().await.unwrap().status(),
            reqwest::StatusCode::FORBIDDEN);
        assert_eq!(client.get(format!("{base}/merge-authorizations/missing"))
            .send().await.unwrap().status(), reqwest::StatusCode::NOT_FOUND);
        assert_eq!(client.get(format!("{base}/merge-authorizations/missing"))
            .bearer_auth(token.expose_for_child_environment()).send().await.unwrap().status(),
            reqwest::StatusCode::NOT_FOUND);
        let before = host.domain.state();
        let request = json!({"data_epoch":before.data_epoch,"command_id":"bad-read",
            "expected_revision":before.revision});
        let anonymous = client
            .put(format!("{base}/interactions/info-a/read-state"))
            .json(&request)
            .send()
            .await
            .unwrap();
        assert_eq!(anonymous.status(), reqwest::StatusCode::FORBIDDEN);
        for bearer in [token.expose_for_child_environment(), "not-a-capability"] {
            let response = client
                .put(format!("{base}/interactions/info-a/read-state"))
                .bearer_auth(bearer)
                .json(&request)
                .send()
                .await
                .unwrap();
            assert_eq!(response.status(), reqwest::StatusCode::FORBIDDEN, "a producer cannot mark the user's information read");
        }
        let response = client
            .put(format!("{base}/interactions/info-a/read-state"))
            .header("x-alondra-session", "agent-a")
            .json(&request)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::CONFLICT);
        let mut forged = request.clone();
        forged["actor"] = json!({"kind":"system"});
        let response = client
            .put(format!("{base}/interactions/info-a/read-state"))
            .json(&forged)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(before, host.domain.state());
        let revoked = encrypted_command_runtime(
            &*host.domain,
            "phone-a",
            Some(&serde_json::to_value(&request).unwrap()),
            ("phone-a", "revoked", &[4; 32]),
            || anyhow::bail!("device revoked"),
        )
        .unwrap();
        assert_eq!(revoked["status"], 422);
        assert_eq!(revoked["body"]["code"], "invalid_input");
        assert_eq!(before, host.domain.state());
        server.abort();
        let _ = server.await;
        drop(host);
        std::fs::remove_dir_all(home).unwrap();
    }
    #[tokio::test]
    async fn document_chunks_use_registered_domain_identity() {
        let (home, host) = fixture();
        let _directory = host.test_directory.clone();
        let data = b"# Synthetic design\n";
        std::fs::create_dir_all(home.join("files")).unwrap();
        std::fs::write(home.join("files/design.md"), data).unwrap();
        let before_bad_document = host.domain.state();
        let invalid = host.domain.execute(
            &Actor::Agent { agent_id: "agent-a".into() },
            &envelope(&host, "document-wrong-hash", Command::CreateDocument {
                task_id: "task-a".into(), document_id: "bad-doc".into(),
                title: "Bad".into(), revision_id: "bad-rev".into(),
                content_digest: "0".repeat(64), content_reference: "files/design.md".into(),
                role: "result".into(),
            }), None, || Ok(()));
        assert!(invalid.is_err());
        assert_eq!(host.domain.state(), before_bad_document);
        let valid_digest: String = Sha256::digest(data).iter().map(|b| format!("{b:02x}")).collect();
        let rejected = host.domain.execute(
            &Actor::Agent { agent_id: "agent-a".into() },
            &envelope(&host, "document-wrong-task", Command::CreateDocument {
                task_id: "other-task".into(), document_id: "orphan-doc".into(),
                title: "Orphan".into(), revision_id: "orphan-rev".into(),
                content_digest: valid_digest.clone(), content_reference: "files/design.md".into(),
                role: "result".into(),
            }), None, || Ok(()));
        assert!(rejected.is_err());
        assert!(!home.join("files/domain-v2").join(&valid_digest).exists());
        host.domain
            .execute(
                &Actor::Agent {
                    agent_id: "agent-a".into(),
                },
                &envelope(
                    &host,
                    "document",
                    Command::CreateDocument {
                        task_id: "task-a".into(),
                        document_id: "doc-a".into(),
                        title: "Design".into(),
                        revision_id: "rev-a".into(),
                        content_digest: Sha256::digest(data)
                            .iter()
                            .map(|b| format!("{b:02x}"))
                            .collect(),
                        content_reference: "files/design.md".into(),
                        role: "result".into(),
                    },
                ),
                None,
                || Ok(()),
            )
            .unwrap();
        let managed = host.domain.state().document_revisions[&DocumentRevisionId("rev-a".into())]
            .content_reference.clone();
        assert!(managed.starts_with("files/domain-v2/"));
        let (base, server, key, device_id) = server(host.clone()).await;
        let client = reqwest::Client::new();
        let actions_path = "/tasks/task-a/actions";
        assert_eq!(signed_get(&client, &base, &key, &device_id, actions_path)
            .send().await.unwrap().status(), reqwest::StatusCode::NOT_FOUND);
        host.domain.execute(
            &Actor::User { user_id: format!("device:{device_id}") },
            &envelope(&host, "approve-document", Command::DecideDocumentReview {
                task_id: "task-a".into(), document_id: "doc-a".into(),
                revision_id: "rev-a".into(), accepted: true,
            }), None, || Ok(())).unwrap();
        // Replacing the upload after approval cannot alter the accepted revision.
        std::fs::write(home.join("files/design.md"), b"# Changed after review\n").unwrap();
        let chunk_path = "/document-revisions/rev-a/content?offset=0";
        assert_eq!(
            client
                .get(format!("{base}{chunk_path}"))
                .send()
                .await
                .unwrap()
                .status(),
            reqwest::StatusCode::FORBIDDEN
        );
        let chunk: Value = signed_get(&client, &base, &key, &device_id, chunk_path)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(chunk["revision_id"], "rev-a");
        assert_eq!(
            chunk["content_digest"],
            Sha256::digest(data)
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
        );
        assert_eq!(
            URL_SAFE_NO_PAD
                .decode(chunk["data"].as_str().unwrap())
                .unwrap(),
            data
        );
        assert_eq!(chunk["eof"], true);
        // Even a same-UID writer that tampers with the managed copy gets a hard
        // content error, never changed bytes labeled with the accepted digest.
        std::fs::write(home.join(managed), b"# Tampered managed copy\n").unwrap();
        let tampered = signed_get(&client, &base, &key, &device_id, chunk_path)
            .send().await.unwrap();
        assert_eq!(tampered.status(), reqwest::StatusCode::CONFLICT);
        assert_eq!(tampered.json::<Value>().await.unwrap()["code"], "content_unavailable");
        assert!(document_content_query("offset=1").is_none());
        assert!(document_content_query("offset=0&offset=1").is_none());
        assert!(document_content_query("offset=0&version=../").is_none());
        server.abort();
        let _ = server.await;
        drop(host);
        std::fs::remove_dir_all(home).unwrap();
    }
}

#[cfg(test)]
mod alongside_tests {
    use super::alongside;

    // spec: github-reads/delivery-reads/commits-read-alongside
    #[tokio::test]
    async fn a_refusal_of_the_merge_check_is_the_answer_whatever_the_commits_said() {
        let (commits_read, merge_checked) = tokio::sync::oneshot::channel();
        let verifying = async { merge_checked.await.unwrap(); Err::<(), _>("conflicts") };
        let reading = async { commits_read.send(()).unwrap(); Err::<(), _>("the commits are not validated") };
        assert_eq!(alongside(verifying, reading).await, Err("conflicts"), "the commits were refused first");

        let never = std::future::pending::<Result<(), &str>>();
        assert_eq!(alongside(async { Err::<(), _>("conflicts") }, never).await, Err("conflicts"), "without waiting for the commits");
        assert_eq!(alongside(async { Ok::<_, &str>(()) }, async { Err::<(), _>("the commits are not validated") }).await, Ok(Err("the commits are not validated")));
    }
}

#[cfg(test)]
mod domain_encrypted_tests {
    use super::*;
    use crate::auth::Auth;
    use crate::domain_runtime::DomainRuntime;

    #[test]
    fn encrypted_user_command_replays_receipt_and_revocation_fences_write_without_hub() {
        let scratch_directory = crate::test_support::Directory::new();
        let home = scratch_directory.parent().unwrap().join(format!("alondra-relay-{}", crate::auth::random_hex(8)));
        std::fs::create_dir_all(&home).unwrap();
        let domain = crate::engine_tests::open(&home).unwrap();
        let epoch = domain.state().unwrap().data_epoch.clone();
        let envelope = CommandEnvelope {
            protocol_version: PROTOCOL_VERSION,
            data_epoch: epoch,
            command_id: "encrypted-request".into(),
            expected_revision: 0,
            command: Command::CreateRequest {
                request_id: "request-from-phone".into(),
                body: "Synthetic encrypted request".into(), auto_merge: false, maintenance: false, message: false,
            },
        };
        let body = serde_json::to_value(&envelope).unwrap();
        let digest = [7u8; 32];
        let authorized = || Ok(());
        let first = encrypted_command_runtime(&domain, "phone-a", Some(&body),
            ("phone-a", "sealed-request-1", &digest), authorized).unwrap();
        assert_eq!(first["status"], 200);
        assert_eq!(first["body"]["revision"], 1);
        let replay = encrypted_command_runtime(&domain, "phone-a", Some(&body),
            ("phone-a", "sealed-request-1", &digest), || Ok(())).unwrap();
        assert_eq!(replay, first);
        assert_eq!(domain.state().unwrap().revision, 1);
        let forged_identity = encrypted_command_runtime(&domain, "phone-a", Some(&body),
            ("phone-b", "sealed-request-forged", &digest), || Ok(())).unwrap();
        assert_eq!(forged_identity["status"], 422);
        let wrong_sender = encrypted_command_runtime(&domain, "phone-b", Some(&body),
            ("phone-b", "sealed-request-1", &digest), || Ok(())).unwrap();
        assert_eq!(wrong_sender["status"], 409);
        let revoked = CommandEnvelope {
            command_id: "encrypted-request-2".into(),
            expected_revision: 1,
            command: Command::CreateRequest {
                request_id: "request-after-revocation".into(),
                body: "Must not commit".into(), auto_merge: false, maintenance: false, message: false,
            },
            ..envelope
        };
        let revoked_body = serde_json::to_value(revoked).unwrap();
        let denied = encrypted_command_runtime(&domain, "phone-a", Some(&revoked_body),
            ("phone-a", "sealed-request-2", &[8u8; 32]),
            || anyhow::bail!("device revoked")).unwrap();
        assert_eq!(denied["status"], 403);
        assert!(!domain.state().unwrap().requests.contains_key(&"request-after-revocation".into()));
        drop(Auth::open(&home).unwrap());
        drop(domain);
        std::fs::remove_dir_all(home).unwrap();
    }
}
