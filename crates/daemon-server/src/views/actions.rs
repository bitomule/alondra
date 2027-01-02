// implements: app-resend
//! Stateless action identifiers and the daemon's domain action adapter.
//!
//! Action IDs deliberately carry the subject revision. The renderer keeps no action table;
//! every submission is checked against the current domain snapshot and then committed through
//! the same command path as the resource API.
#[cfg(test)]
use alondra_daemon_engine::sdk_backend::SdkOf as _;
use alondra_engine_ports::gate::GateOf as _;

#[cfg(test)]
use alondra_daemon_engine::live::LiveOf as _;
use alondra_engine_ports::local_actions::LocalActionsOf as _;
use alondra_core::clock;
use alondra_engine_ports::local_actions::{LocalActionReceipt, LocalActionResource, LocalResourceGuard};
#[path = "model_input.rs"]
mod model_input;

use alondra_domain_model::{
    Actor, ANSWER_CONTENT, ANSWER_TEXT, AuthorizationId, Command, CommandEnvelope, CommandId, DataEpoch, DomainError, Hold, Instruction,
    InteractionId, InteractionPayload, MergeMethod, PrId, Refusal, Revision, Target, TaskId,
};
use alondra_view_model::{action_id::{ActionId, Verb}, Lang, Outcome, OutcomeKind, VIEWS_PROTOCOL, refusal_text};
use axum::{extract::State, http::StatusCode, response::{IntoResponse, Response}, Extension, Json};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ActionRequest {
    pub protocol: u32,
    pub command_id: String,
    pub data_epoch: String,
    pub client: String,
    pub lang: String,
    pub action_id: String,
    #[serde(default)]
    pub option_id: Option<String>,
    #[serde(default)]
    pub input: ActionInput,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ActionInput {
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub attachments: Vec<String>,
    #[serde(default)]
    pub comments: Vec<Comment>,
    #[serde(default)]
    pub fields: serde_json::Map<String, Value>,
    /// The values of a card's form, each of its field's type, sent with the option that accepts it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content: Option<serde_json::Map<String, Value>>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Comment {
    pub anchor: String,
    pub text: String,
    #[serde(default)]
    pub quote: Option<String>,
}

/// A yes/no field the CLI sets on a message (`maintenance`, `from_claude`); the apps never do.
fn flag(input: &ActionInput, name: &str) -> bool {
    input.fields.get(name).and_then(Value::as_bool).unwrap_or(false)
}

/// What the CLI's send writes to the orchestrator is maintenance unless it asks for a reply;
/// a message typed in an app never is. Older CLIs still say so with `maintenance`.
fn maintenance(input: &ActionInput) -> bool {
    flag(input, "maintenance") || (flag(input, "from_cli") && !flag(input, "reply"))
}

/// Whether an encrypted relay write is the exact protocol route handled here.
pub(crate) fn approved_path(method: &str, path: &str) -> bool {
    method == "POST" && path == "/actions"
}

/// Local paired-device route. The relay calls `execute` after its own receipt and approval
/// checks, preserving the same domain command and response contract.
pub(crate) async fn local(
    State(state): State<std::sync::Arc<crate::domain_bootstrap::DomainDaemon>>,
    signed: Option<Extension<crate::auth::Signed>>,
    body: axum::body::Bytes,
) -> Response {
    let home = crate::domain_api::DomainHost::home(&*state).to_owned();
    let Some(device) = crate::domain_bootstrap::signed_device(&home, &signed) else {
        return error("forbidden", "signed user device required");
    };
    let Ok(request) = serde_json::from_slice::<ActionRequest>(&body) else { return error("invalid_input", "invalid action request"); };
    let domain = state.domain();
    let external = ActionId::parse(&request.action_id).is_ok_and(|action| waits_outside(action.verb));
    let lane = if external { alondra_engine_ports::domain_api::Lane::External } else { alondra_engine_ports::domain_api::Lane::Command };
    let work = state.client().api.runtime.work(&*domain, lane).clone();
    let runtime = tokio::runtime::Handle::current();
    let (action_id, client, started) = (request.action_id.clone(), request.client.clone(), clock::instant());
    match work.run(move || runtime.block_on(alondra_foundation::runtime_mutex::user_first(async move {
        let client_routes = state.client();
        let response = super::action_results::execute_recorded(&*domain, &client_routes, &home, &device, &body, request, || {
            crate::domain_bootstrap::signed_device(&home, &signed)
                .map(|_| ())
                .ok_or_else(|| anyhow::anyhow!("device approval was revoked"))
        }).await;
        logged(&action_id, &client, started, response).await
    }))).await {
        Ok(response) => response,
        Err(error) => {
            log!("local action worker failed: {error}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// Logs how `response` ended the action, inside the work that runs it: a client that stopped
/// waiting does not cut the line.
async fn logged(action_id: &str, client: &str, started: clock::Instant, response: Response) -> Response {
    let (parts, body) = response.into_parts();
    let Ok(bytes) = axum::body::to_bytes(body, crate::service::MAX_LOCAL_RESPONSE).await else {
        log_result(action_id, client, parts.status.as_u16(), &Value::Null, alondra_core::clock::since(started));
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    log_result(action_id, client, parts.status.as_u16(), &serde_json::from_slice(&bytes).unwrap_or(Value::Null), alondra_core::clock::since(started));
    Response::from_parts(parts, axum::body::Body::from(bytes))
}

/// One line in the daemon's log per action answered: which action, from which client, how it
/// ended and how long it took.
pub(crate) fn log_result(action_id: &str, client: &str, status: u16, body: &Value, elapsed: std::time::Duration) {
    log!("{}", result_line(action_id, client, status, body, elapsed));
    let total = crate::app_requests::taken_at().map_or(elapsed, alondra_core::clock::since);
    let waited = alondra_foundation::runtime_mutex::user_waited().unwrap_or_default();
    if let Some(slow) = slow_line(action_id, total, total.saturating_sub(elapsed), waited) { log!("{slow}"); }
}

/// What an action that took a second or more since it arrived waited for: its turn, and the locks
/// with who had them.
fn slow_line(action_id: &str, total: std::time::Duration, turn: std::time::Duration, waited: alondra_foundation::runtime_mutex::Waited) -> Option<String> {
    if total < std::time::Duration::from_secs(1) { return None; }
    let verb = ActionId::parse(action_id).map_or("unknown_action", |action| action.verb.as_str());
    let behind = waited.behind.map_or_else(|| "nobody".to_owned(), ToString::to_string);
    Some(format!("slow action: {verb} total_ms={} turn_ms={} locks_ms={} behind={behind}", total.as_millis(), turn.as_millis(), waited.total.as_millis()))
}

fn result_line(action_id: &str, client: &str, status: u16, body: &Value, elapsed: std::time::Duration) -> String {
    use alondra_view_model::action_outcome::Pending;
    let verb = ActionId::parse(action_id).map_or("unknown_action", |action| action.verb.as_str());
    let client = match client { "ios" | "mac" | "tui" => client, _ => "other" };
    let outcome = match Pending::of(body) {
        Some(Pending::InProgress) => "in_progress".to_owned(),
        Some(Pending::Unknown(reason)) => format!("unknown ({})", reason.as_str()),
        None => match (body["outcome"].as_str(), body["result"]["kind"].as_str(), body["code"].as_str().or(body["error"].as_str())) {
            (Some(outcome), Some(kind), _) => format!("{outcome} ({kind})"),
            (Some(outcome), None, _) => outcome.to_owned(),
            (None, Some(kind), _) => kind.to_owned(),
            (None, None, Some(code)) => format!("error ({code})"),
            (None, None, None) => "error".to_owned(),
        },
    };
    format!("action result: {verb} from {client} → {outcome}, HTTP {status}, in {} ms", elapsed.as_millis())
}

pub(crate) async fn relay(
    client: &crate::client_routes::Client,
    sender: &str,
    body: &Value,
    identity: (&str, &str, &[u8; 32]),
    authorize: impl Fn() -> anyhow::Result<()> + Sync,
) -> anyhow::Result<Value> {
    let request: ActionRequest = match serde_json::from_value(body.clone()) {
        Ok(request) => request,
        Err(_) => return Ok(json!({"status":422,"body":DomainError::new("invalid_input", "invalid action request")})),
    };
    if sender != identity.0 {
        return Ok(json!({"status":403,"body":DomainError::new("forbidden", "invalid encrypted sender identity")}));
    }
    // Relay request receipts already deduplicate the transport command. Domain receipts still
    // bind the submitted command_id to the semantic action and actor. The resources it touches are
    // held as a local action holds them, so it never interleaves with one on the same resource.
    let (action_id, client_name, started) = (request.action_id.clone(), request.client.clone(), clock::instant());
    let action = ActionId::parse(&request.action_id).ok();
    let _resources = hold_resources(&*client.domain, action.as_ref()).await;
    let response = execute_action(&*client.domain, client, client.home(), sender, request, Some(identity), authorize).await?;
    log_result(&action_id, &client_name, 200, &response, alondra_core::clock::since(started));
    Ok(json!({"status":200,"body":response}))
}

/// What a receipt keeps of `request` to tell a repeat from a reused command id: its SHA-256, so a
/// key or a secret answer it carries is in no receipt. The serialized copy is zeroed once hashed.
fn request_digest(request: &ActionRequest) -> [u8; 32] {
    use sha2::Digest as _;
    let mut bytes = serde_json::to_vec(request).unwrap_or_default();
    let digest = sha2::Sha256::digest(&bytes).into();
    bytes.fill(0);
    digest
}

pub(super) async fn execute(
    domain: &dyn alondra_engine_ports::Runtime,
    client: &crate::client_routes::Client,
    home: &std::path::Path,
    device: &str,
    request: ActionRequest,
    identity: Option<(&str, &str, &[u8; 32])>,
    authorize: impl Fn() -> anyhow::Result<()> + Sync,
) -> Response {
    let action = ActionId::parse(&request.action_id).ok();
    let external = action.as_ref().is_some_and(|action| is_external(action.verb));
    let spanish = request.lang == "es";
    let receipt_key = (device.to_owned(), request.command_id.clone());
    let action_id = request.action_id.clone();
    let body = request_digest(&request);
    let gate = if identity.is_none() && external {
        match domain.local_actions().gate(&receipt_key) {
            Some(gate) => Some(gate),
            None => {
                if authorize().is_err() { return error("forbidden", "device approval was revoked"); }
                if let Some(entry) = domain.local_actions().cached(&receipt_key) {
                    if entry.digest != body { return error("idempotency_conflict", if spanish {
                        "El identificador del comando ya se usó con otra acción"
                    } else { "command_id was reused with different input" }); }
                    return (StatusCode::OK, Json(entry.reply.clone())).into_response();
                }
                let lang = if spanish { Lang::Es } else { Lang::En };
                let reply = with_result(error_value_lang(lang, "busy", "Alondra has too many pending actions. Try again."),
                    lang, action.as_ref(), Accepted::Result);
                return (StatusCode::OK, Json(reply)).into_response();
            },
        }
    } else { None };
    let mut command = match &gate {
        Some(gate) => Some(gate.lock.lock().await),
        None => None,
    };
    if gate.is_some() {
        if authorize().is_err() { return error("forbidden", "device approval was revoked"); }
        let entry = command.as_ref().and_then(|guard| guard.as_ref().cloned())
            .or_else(|| domain.local_actions().cached(&receipt_key));
        if let Some(entry) = entry {
            if entry.digest != body { return error("idempotency_conflict", if spanish {
                "El identificador del comando ya se usó con otra acción"
            } else { "command_id was reused with different input" }); }
            **command.as_mut().expect("local command gate missing") = Some(entry.clone());
            return (StatusCode::OK, Json(entry.reply.clone())).into_response();
        }
    }
    let (_resources, _worker) = if gate.is_some() {
        loop {
            let requested = action.as_ref().map_or_else(Vec::new,
                |action| resources_of(&domain.state(), action));
            let mut held = Vec::with_capacity(requested.len());
            for (key, exclusive) in &requested {
                let resource = domain.local_actions().resource(key.clone());
                held.push(if *exclusive {
                    LocalResourceGuard::Write { _guard: resource.write_owned().await }
                } else {
                    LocalResourceGuard::Read { _guard: resource.read_owned().await }
                });
            }
            let worker = domain.local_actions().workers.acquire().await.expect("local action workers closed");
            let current = action.as_ref().map_or_else(Vec::new,
                |action| resources_of(&domain.state(), action));
            if current == requested { break (held, Some(worker)); }
        }
    } else { (Vec::new(), None) };
    match execute_action(domain, client, home, device, request, identity, authorize).await {
        Ok(reply) => {
            if gate.is_some() {
                let entry = domain.local_actions().remember(receipt_key, LocalActionReceipt {
                    digest: body, reply: reply.clone(), at: clock::instant(),
                });
                **command.as_mut().expect("local command gate missing") = Some(entry);
            }
            (StatusCode::OK, Json(reply)).into_response()
        },
        Err(failure) => {
            log!("the action {action_id} could not be completed: {failure:#}");
            error("storage_unavailable", if spanish {
                "No se pudo completar la acción"
            } else { "action could not be completed" })
        }
    }
}

/// Locks what `action` touches, shared or exclusive, as the domain names them once they are held:
/// a resource the action reaches only after another change (a task's node, say) is locked too.
async fn hold_resources(domain: &dyn alondra_engine_ports::Runtime, action: Option<&ActionId>) -> Vec<LocalResourceGuard> {
    let Some(action) = action else { return Vec::new() };
    loop {
        let requested = resources_of(&domain.state(), action);
        let mut held = Vec::with_capacity(requested.len());
        for (key, exclusive) in &requested {
            let resource = domain.local_actions().resource(key.clone());
            held.push(if *exclusive {
                LocalResourceGuard::Write { _guard: resource.write_owned().await }
            } else {
                LocalResourceGuard::Read { _guard: resource.read_owned().await }
            });
        }
        if resources_of(&domain.state(), action) == requested { return held; }
    }
}

fn resources_of(state: &alondra_domain_model::DomainState, action: &ActionId) -> Vec<(LocalActionResource, bool)> {
    use alondra_domain_model::{AgentId, PrId, Scope};
    let mut keys = std::collections::BTreeMap::new();
    let mut add = |key, exclusive| { keys.entry(key).and_modify(|write| *write |= exclusive).or_insert(exclusive); };
    match action.verb {
        Verb::Reply => {
            add(LocalActionResource::Interaction(action.subject.clone()), true);
            if let Some(interaction) = state.interactions.get(&InteractionId(action.subject.clone()))
                && let Scope::Task { task_id } = &interaction.scope
            {
                add(LocalActionResource::Task(task_id.0.clone()), false);
                if let Some(agent) = state.tasks.get(task_id).and_then(|task| task.agent_id.as_ref()) {
                    add(LocalActionResource::Agent(agent.0.clone()), false);
                }
            }
        },
        Verb::TaskMsg => {
            add(LocalActionResource::Task(action.subject.clone()), false);
        },
        Verb::Msg if action.subject != "view" => {
            add(LocalActionResource::Agent(action.subject.clone()), false);
            if let Some(task) = &action.extra { add(LocalActionResource::Task(task.clone()), false); }
        },
        Verb::AskPr | Verb::Conflicts => {
            if let Some(pr) = state.pull_requests.get(&PrId(action.subject.clone())) {
                add(LocalActionResource::Task(pr.task_id.0.clone()), false);
                if let Some(agent) = state.tasks.get(&pr.task_id).and_then(|task| task.agent_id.as_ref()) {
                    add(LocalActionResource::Agent(agent.0.clone()), false);
                }
            }
        },
        Verb::Close => add(LocalActionResource::Agent(action.subject.clone()), true),
        Verb::Relaunch | Verb::Resume | Verb::Pause => {
            if state.agents.contains_key(&AgentId(action.subject.clone())) {
                add(LocalActionResource::Agent(action.subject.clone()), true);
            } else {
                add(LocalActionResource::Task(action.subject.clone()), true);
                if let Some(agent) = state.tasks.get(&TaskId(action.subject.clone())).and_then(|task| task.agent_id.as_ref()) {
                    add(LocalActionResource::Agent(agent.0.clone()), true);
                }
            }
        },
        Verb::CloseUnmerged => {
            if let Some(pr) = closed_pr(state, &action.subject) {
                add(LocalActionResource::PullRequest(pr.id.0.clone()), true);
                add(LocalActionResource::Task(pr.task_id.0.clone()), true);
            }
        },
        Verb::OrchRetry | Verb::OrchAck | Verb::OrchStop => add(LocalActionResource::OrchestratorDecision, true),
        Verb::SetLimit => add(LocalActionResource::NodeLimitSettings, true),
        Verb::AccountEnable | Verb::AccountDisable | Verb::AccountRemove | Verb::AccountUp | Verb::AccountDown
        | Verb::AccountWeight | Verb::AccountPolicy | Verb::AccountMoves | Verb::AccountRename | Verb::AccountOrder | Verb::AccountCheck | Verb::AccountModels | Verb::ProviderConnect | Verb::AccountAdd | Verb::AccountCredential | Verb::ModelProfile => add(LocalActionResource::AccountSettings, true),
        Verb::TaskSelection | Verb::MoveTask | Verb::SpecText | Verb::SpecDiscard => add(LocalActionResource::Task(action.subject.clone()), true),
        Verb::RemoveRule => add(LocalActionResource::AllowedRules, true),
        Verb::McpSignOut | Verb::McpCheck | Verb::McpRemove => add(LocalActionResource::Mcp(action.subject.clone()), true),
        _ => {},
    }
    keys.into_iter().collect()
}

pub(crate) fn reaches_outside(body: &Value) -> bool {
    body.get("action_id").and_then(Value::as_str).and_then(|id| ActionId::parse(id).ok())
        .is_some_and(|action| waits_outside(action.verb))
}

/// A merge asks GitHub before it is stored, so it never takes a turn an answer needs.
fn waits_outside(verb: Verb) -> bool {
    is_external(verb) || verb == Verb::Merge
}

fn is_external(verb: Verb) -> bool {
    matches!(verb, Verb::Reply | Verb::AskPr | Verb::Conflicts | Verb::Msg | Verb::TaskMsg | Verb::Relaunch | Verb::Close | Verb::Interrupt | Verb::ForceStop |
        Verb::OrchRetry | Verb::OrchAck | Verb::OrchStop | Verb::SchedRun | Verb::SchedToggle |
        Verb::SchedDelete | Verb::SchedSave | Verb::NewRequest | Verb::NewRequestSelection | Verb::ScheduleSelection | Verb::CloseUnmerged | Verb::Pause | Verb::Resume | Verb::SetLimit | Verb::RemoveRule |
        Verb::McpSignOut | Verb::McpCheck | Verb::McpRemove | Verb::ModelsCheck | Verb::ModelsAutomatic | Verb::ProgramUpdate | Verb::ProgramCancel | Verb::ProgramsCheck | Verb::ProgramsAutomatic | Verb::AccountEnable | Verb::AccountDisable | Verb::AccountRemove | Verb::AccountUp
        | Verb::AccountDown | Verb::AccountWeight | Verb::AccountPolicy | Verb::AccountMoves | Verb::AccountRename | Verb::AccountOrder | Verb::AccountCheck | Verb::AccountModels | Verb::AccountLogin | Verb::AccountLoginCancel | Verb::ProviderConnect | Verb::AccountAdd | Verb::AccountCredential | Verb::ModelProfile | Verb::TaskSelection | Verb::MoveTask | Verb::SpecEdit | Verb::SpecText | Verb::SpecDiscard | Verb::RequestedChange)
}

pub(crate) async fn execute_action(
    domain: &dyn alondra_engine_ports::Runtime,
    client: &crate::client_routes::Client,
    home: &std::path::Path,
    device: &str,
    request: ActionRequest,
    identity: Option<(&str, &str, &[u8; 32])>,
    authorize: impl Fn() -> anyhow::Result<()> + Sync,
) -> anyhow::Result<Value> {
    let lang = if request.lang == "es" { Lang::Es } else { Lang::En };
    let action = ActionId::parse(&request.action_id).ok();
    let accepted = Some(domain.state()).zip(action.as_ref()).map_or(Accepted::Result, |(state, action)| Accepted::of(&state, action));
    let mut reply = execute_inner(domain, client, home, device, request, identity, authorize).await?;
    if reply["outcome"] == "no_longer_available"
        && let Some(card) = action.as_ref().and_then(|action| replacing_card(&domain.state(), &InteractionId(action.subject.clone()))) {
        reply["replaced_by"] = json!(card);
    }
    Ok(with_result(reply, lang, action.as_ref(), accepted))
}

/// The card the user can answer instead of `answered`, where what they wrote may go: never from a
/// card that asks for a secret to one that shows its answer.
fn replacing_card(state: &alondra_domain_model::DomainState, answered: &InteractionId) -> Option<InteractionId> {
    let secret = state.interactions.get(answered)?.card.secret_destination.is_some();
    state.open_replacement(answered)
        .filter(|card| card.recipient == alondra_domain_model::Recipient::User)
        .filter(|card| !secret || card.card.secret_destination.is_some())
        .map(|card| card.id.clone())
}

async fn execute_inner(
    domain: &dyn alondra_engine_ports::Runtime,
    client: &crate::client_routes::Client,
    home: &std::path::Path,
    device: &str,
    request: ActionRequest,
    identity: Option<(&str, &str, &[u8; 32])>,
    authorize: impl Fn() -> anyhow::Result<()> + Sync,
) -> anyhow::Result<Value> {
    let lang = match request.lang.as_str() { "en" => Lang::En, "es" => Lang::Es, _ => return Ok(error_value("invalid_input", "invalid language")) };
    let action = match ActionId::parse(&request.action_id) {
        Ok(action) => action,
        Err(_) => return Ok(error_value_lang(lang, "invalid_input", "invalid action_id")),
    };
    if request.protocol != VIEWS_PROTOCOL {
        return Ok(error_value_lang(lang, "incompatible_protocol", "Update Alondra"));
    }
    if !matches!(request.client.as_str(), "ios" | "mac" | "tui") || !alondra_core::operation_id::valid_action_id(&request.command_id) {
        return Ok(error_value_lang(lang, "invalid_input", "invalid action request"));
    }
    let attachments = match resolve_attachments(home, &attached_ids(&request.input)) {
        Ok(attachments) => attachments,
        Err(_) => return Ok(rejected_field(lang, "attachments", "An attachment is no longer available")),
    };
    let state = domain.state();
    if state.data_epoch.0 != request.data_epoch {
        return Ok(no_longer_available(lang, "This item is no longer available"));
    }
    if action.revision > state.revision {
        return Ok(no_longer_available(lang, "This item has changed"));
    }
    if let Some(response) = changed_pr_head(&state, &action, lang) {
        return Ok(response);
    }
    if let Some(response) = newer_document_review(&state, &action, lang) {
        return Ok(response);
    }
    if matches!(action.verb, Verb::Changes | Verb::AskPr | Verb::Reply)
        && request.input.text.as_deref().is_none_or(|text| text.trim().is_empty())
        && request.input.comments.is_empty()
        && (action.verb != Verb::Reply || attachments.is_empty()) {
        return Ok(rejected_field(lang, "text", "This option needs text"));
    }
    if action.verb == Verb::Ans && request.option_id.as_deref().is_none_or(str::is_empty)
        && request.input.text.as_deref().is_none_or(|text| text.trim().is_empty()) {
        return Ok(rejected_field(lang, "option_id", "Choose an option"));
    }
    if action.verb == Verb::Ans && request.option_id.as_deref() == Some(alondra_domain_model::MOVE_TO_CLAUDE)
        && let Some(refused) = move_to_claude(domain, client, home, device, &state, &action, &authorize, lang)? {
        return Ok(refused);
    }
    if is_external(action.verb) && !alondra_view_model::resolves::handed_back(&state, &action) {
        execute_external(domain, client, home, device, &request, &attachments, &action, identity, authorize, lang).await
    } else {
        if action.verb == Verb::Merge && authorize().is_ok() {
            ask_a_blocked_verdict(domain, client, &state, &action).await?;
        }
        execute_value(domain, device, request, &attachments, identity, authorize)
    }
}

/// A merge pressed on a pull request last read as blocked asks GitHub now, ahead of everything the
/// background reads, so the press is not refused for a block that is gone.
async fn ask_a_blocked_verdict(
    domain: &dyn alondra_engine_ports::Runtime,
    client: &crate::client_routes::Client,
    state: &alondra_domain_model::DomainState,
    action: &ActionId,
) -> anyhow::Result<()> {
    use alondra_engine_ports::github_limit::{Origin, counted_as};
    let pressed = state.pull_requests.get(&alondra_domain_model::PrId(action.subject.clone()))
        .or_else(|| state.interactions.get(&InteractionId(action.subject.clone())).and_then(|interaction| pr_of(state, interaction)));
    let Some(pr) = pressed.filter(|pr| pr.state == alondra_domain_model::PrState::Open) else { return Ok(()) };
    let blocked = state.merge_verdicts.get(&pr.id)
        .is_some_and(|observed| observed.head == pr.head && matches!(observed.verdict, alondra_domain_model::MergeVerdict::Blocked { .. }));
    if !blocked {
        return Ok(());
    }
    let asked = counted_as(Origin::Press, alondra_engine_ports::github_reads::afresh(client.pr_merger().verdict(pr))).await;
    match asked {
        Ok(verdict) => client.api.pull_requests.record_verdict(domain, pr, verdict),
        Err(reason) => {
            log!("cannot tell whether {} can merge: {reason}", pr.id);
            Ok(())
        }
    }
}

/// The user chose to move a task Codex kept cutting, or kept failing, to Claude on its card: it
/// moves as from the task's detail, to the Claude account the user's distribution picks among
/// those that can take it, and the answer then tells the moved task how to go on. `Some` is the
/// reply when it cannot move.
#[allow(clippy::too_many_arguments)]
fn move_to_claude(
    domain: &dyn alondra_engine_ports::Runtime,
    client: &crate::client_routes::Client,
    home: &std::path::Path,
    device: &str,
    state: &alondra_domain_model::DomainState,
    action: &ActionId,
    authorize: &(impl Fn() -> anyhow::Result<()> + Sync),
    lang: Lang,
) -> anyhow::Result<Option<Value>> {
    use alondra_domain_model::{InteractionPayload, Scope};
    if authorize().is_err() {
        return Ok(Some(device_not_approved_value(lang)));
    }
    let gone = || Ok(Some(no_longer_available(lang, "This item is no longer available")));
    let Some(interaction) = state.interactions.get(&InteractionId(action.subject.clone())) else { return gone() };
    let offered = matches!(&interaction.payload, InteractionPayload::Question { options, answer: None }
        if options.iter().any(|option| option.id == alondra_domain_model::MOVE_TO_CLAUDE));
    let (true, Scope::Task { task_id }) = (offered, &interaction.scope) else { return gone() };
    let Some(expected) = state.task_selection_stamp(task_id) else { return gone() };
    let actor = Actor::User { user_id: format!("device:{device}") };
    match client.api.sdk.move_to_claude(domain, home, &actor, task_id, &expected,
        Box::new(|| authorize().map_err(|_| DomainError::new("forbidden", "device approval was revoked")))) {
        Ok(_) => Ok(None),
        Err(error) if error.code == "no_account" => Ok(Some(rejected_field(lang, "account", NO_CLAUDE_TAKER))),
        Err(error) => Ok(Some(domain_refusal_value(&error, lang))),
    }
}

async fn execute_external(
    domain: &dyn alondra_engine_ports::Runtime,
    client: &crate::client_routes::Client,
    home: &std::path::Path,
    device: &str,
    request: &ActionRequest,
    attachments: &[alondra_domain_model::AttachmentRef],
    action: &ActionId,
    identity: Option<(&str, &str, &[u8; 32])>,
    authorize: impl Fn() -> anyhow::Result<()> + Sync,
    lang: Lang,
) -> anyhow::Result<Value> {
    use crate::client_routes::Write;
    use alondra_domain_model::{AgentId, PrId, Scope};

    let state = domain.state();
    if authorize().is_err() {
        return Ok(device_not_approved_value(lang));
    }
    if matches!(action.verb, Verb::AccountLogin | Verb::AccountLoginCancel) {
        return Ok(no_longer_available(lang, "Alondra no longer signs in for you: sign in with the provider in Terminal on the Mac"));
    }
    if let Some(refusal) = untracked_pr_refusal(&state, action) {
        return Ok(refused_value(&refusal, lang));
    }
    let user_id = format!("device:{device}");
    let transport = identity.map(|(sender, request_id, digest)| (sender, request_id, digest));
    let stamp = match action.verb {
        Verb::Reply => "Reply sent",
        Verb::AskPr => "Question sent",
        Verb::Conflicts => "Conflicts requested",
        Verb::Msg | Verb::TaskMsg => "Message sent",
        Verb::Relaunch => "Relaunched",
        Verb::Close => "Closed",
        Verb::Interrupt => "Interrupted",
        Verb::ForceStop => "Stopping",
        Verb::OrchRetry => "Retried",
        Verb::OrchAck => "Acknowledged",
        Verb::OrchStop => "Stopped",
        Verb::SchedRun => "Run started",
        Verb::SchedToggle => "Schedule updated",
        Verb::SchedDelete => "Schedule deleted",
        Verb::SchedSave | Verb::ScheduleSelection => "Schedule saved",
        Verb::NewRequest | Verb::NewRequestSelection => "Request sent",
        Verb::CloseUnmerged => "PR closed",
        Verb::Pause => "Paused",
        Verb::Resume => "Resumed",
        Verb::SetLimit => "Limit updated",
        Verb::RemoveRule => "Removed",
        Verb::McpSignOut => "Signed out",
        Verb::McpCheck => "Checking",
        Verb::McpRemove => "Deleted",
        Verb::ModelsCheck => "Updating",
        Verb::ModelsAutomatic => "Updated",
        Verb::ProgramUpdate => "Updating",
        Verb::ProgramCancel => "Cancelled",
        Verb::ProgramsCheck => "Checking",
        Verb::ProgramsAutomatic => "Updated",
        Verb::AccountEnable => "Turned on",
        Verb::AccountDisable => "Turned off",
        Verb::AccountRemove => "Removed",
        Verb::AccountUp | Verb::AccountDown => "Moved",
        Verb::AccountWeight => "Weight updated",
        Verb::AccountRename => "Renamed",
        Verb::AccountOrder => "Order saved",
        Verb::ModelProfile => "Model profile saved",
        Verb::TaskSelection => "Selection change requested",
        Verb::SpecEdit => "Specs updated",
        Verb::SpecText => "Edit saved",
        Verb::SpecDiscard => "Edit discarded",
        Verb::RequestedChange => "Request saved",
        Verb::MoveTask => "Moving",
        Verb::ProviderConnect => "Connected",
        Verb::AccountAdd => "Added",
        Verb::AccountCheck => "Accounts checked",
        Verb::AccountModels => "Models refreshed",
        Verb::AccountCredential => "Key updated",
        Verb::AccountPolicy => "Updated",
        Verb::AccountMoves => "Updated",
        _ => return Ok(no_longer_available(lang, "This action is no longer available")),
    };
    let stamp = if lang == Lang::Es { match action.verb {
        Verb::Reply => "Respuesta enviada",
        Verb::AskPr => "Pregunta enviada", Verb::Conflicts => "Conflictos comunicados",
        Verb::Msg | Verb::TaskMsg => "Mensaje enviado", Verb::Relaunch => "Relanzada", Verb::Close => "Cerrado", Verb::Interrupt => "Interrumpido", Verb::ForceStop => "Parando",
        Verb::OrchRetry => "Reintentado", Verb::OrchAck => "Confirmado", Verb::OrchStop => "Detenido",
        Verb::SchedRun => "Ejecución iniciada", Verb::SchedToggle => "Tarea actualizada",
        Verb::SchedDelete => "Tarea eliminada", Verb::SchedSave | Verb::ScheduleSelection => "Tarea guardada",
        Verb::NewRequest | Verb::NewRequestSelection => "Solicitud enviada", Verb::CloseUnmerged => "PR cerrada",
        Verb::Pause => "En pausa", Verb::Resume => "Reanudado", Verb::SetLimit => "Límite actualizado", Verb::RemoveRule => "Quitado",
        Verb::McpSignOut => "Sesión cerrada", Verb::McpCheck => "Comprobando", Verb::McpRemove => "Borrado", Verb::ModelsCheck => "Actualizando", Verb::ModelsAutomatic => "Actualizado", Verb::ProgramUpdate => "Actualizando", Verb::ProgramCancel => "Cancelada", Verb::ProgramsCheck => "Comprobando", Verb::ProgramsAutomatic => "Actualizado",
        Verb::AccountEnable => "Activada", Verb::AccountDisable => "Desactivada", Verb::AccountRemove => "Quitada",
        Verb::AccountUp | Verb::AccountDown => "Movida", Verb::AccountWeight => "Peso actualizado", Verb::AccountPolicy | Verb::AccountMoves => "Actualizado",
        Verb::AccountRename => "Renombrada", Verb::AccountOrder => "Orden guardado", Verb::ProviderConnect => "Conectado", Verb::AccountAdd => "Añadida", Verb::AccountCheck => "Cuentas comprobadas", Verb::AccountModels => "Modelos actualizados", Verb::AccountCredential => "Clave actualizada", Verb::ModelProfile => "Perfil de modelos guardado", Verb::TaskSelection => "Cambio de selección solicitado", Verb::MoveTask => "Moviéndola", Verb::SpecText => "Edición guardada", Verb::SpecDiscard => "Edición descartada", _ => stamp,
    }} else { stamp };
    let to_applied = |status: u16, body: Value| -> Value { applied(action.verb, lang, stamp, state.revision, status, body) };
    match action.verb {
        Verb::Reply => {
            let interaction_id = InteractionId(action.subject.clone());
            let Some(interaction) = state.interactions.get(&interaction_id)
                .filter(|interaction| !interaction.withdrawn && interaction.revision == action.revision)
            else {
                return Ok(no_longer_available(lang, "This item is no longer available"));
            };
            let (agent, task_id) = match &interaction.scope {
                Scope::Task { task_id } => {
                    let Some(agent) = state.tasks.get(task_id).and_then(|task| task.agent_id.clone()) else {
                        return Ok(no_longer_available(lang, "This item has no active node"));
                    };
                    (agent, Some(task_id.0.clone()))
                }
                Scope::Orchestrator { .. } if matches!(interaction.payload, InteractionPayload::Information { .. }) => {
                    let text = request.input.text.as_deref().unwrap_or_default().trim();
                    if text.is_empty() { return Ok(error_value_lang(lang, "invalid_input", "text is required")); }
                    let body = json!({"text":text,"attachments":attachments,"reply_to":interaction_id,
                        "from_claude":flag(&request.input, "from_claude")});
                    let reply = client.write(&user_id, Write::OrchestratorMessage, &body, transport, &authorize).await?;
                    return Ok(to_applied(reply.status.as_u16(), reply.body));
                }
                Scope::Orchestrator { .. } => return Ok(no_longer_available(lang, "This item has no active node")),
            };
            if !state.agents.contains_key(&agent) { return Ok(no_longer_available(lang, "This node is no longer available")); }
            let comments: Vec<_> = request.input.comments.iter()
                .map(|comment| (comment.anchor.clone(), comment.text.clone(), comment.quote.clone())).collect();
            let text = alondra_view_model::review_export::text_with_quotes(&comments, request.input.text.as_deref().unwrap_or_default());
            if text.is_empty() { return Ok(error_value_lang(lang, "invalid_input", "text is required")); }
            let mark_read = matches!(interaction.payload, InteractionPayload::Information { .. });
            let body = json!({"text":text,"attachments":attachments,"kind":"reply",
                "mark_read":mark_read,"interaction_id":interaction_id,"task_id":task_id});
            let reply = crate::domain_bootstrap::send_agent_message(&client.api, domain, home, device, &agent, body).await;
            if let Some(unreachable) = unreachable_reply(&state, &agent, &reply, lang) { return Ok(unreachable); }
            let status = reply["status"].as_u64().unwrap_or(500) as u16;
            Ok(to_applied(status, reply["body"].clone()))
        }
        Verb::AskPr => {
            let pr_id = PrId(action.subject.clone());
            let Some(pr) = state.pull_requests.get(&pr_id).filter(|pr| pr.state == alondra_domain_model::PrState::Open) else {
                return Ok(no_longer_available(lang, "This pull request is no longer open"));
            };
            let Some(task) = state.tasks.get(&pr.task_id) else { return Ok(no_longer_available(lang, "This pull request is no longer available")); };
            let Some(agent) = task.agent_id.as_ref().filter(|agent| state.agents.contains_key(*agent)) else {
                return Ok(no_longer_available(lang, "This pull request has no active node"));
            };
            let text = request.input.text.as_deref().unwrap_or_default().trim();
            if text.is_empty() { return Ok(error_value_lang(lang, "invalid_input", "text is required")); }
            let body = json!({"text":text,"attachments":attachments,"kind":"pr_question",
                "pr_id":pr.id,"task_id":task.id});
            let reply = crate::domain_bootstrap::send_agent_message(&client.api, domain, home, device, agent, body).await;
            if let Some(unreachable) = unreachable_reply(&state, agent, &reply, lang) { return Ok(unreachable); }
            Ok(to_applied(reply["status"].as_u64().unwrap_or(500) as u16, reply["body"].clone()))
        }
        Verb::CloseUnmerged => {
            let looks_elsewhere = |pr: &alondra_domain_model::PullRequest| look_for_by_locator(&client.api, domain, pr);
            let Closing { pr, task_id, was_open, deferred } = match close_on_github(&state, client.github().as_ref(), &action.subject, lang, &looks_elsewhere).await {
                Ok(closed) => closed,
                Err(refused) => return Ok(refused),
            };
            let number = pr.number;
            if pr.state == alondra_domain_model::PrState::Open && !deferred {
                let closed = Command::ObservePrState { pr_id: pr.id.clone(), head: pr.head.clone(), base: pr.base.clone(),
                    state: alondra_domain_model::PrState::Closed, merged_head: None };
                if let Err(error) = client.api.runtime.execute_system(domain, closed) {
                    log!("could not record that PR #{number} was closed: {error}");
                }
            }
            // The close is recorded at once, and the domain decides what it does to the task: its
            // other PRs stay on their cards, one that merged ends it, and with nothing left it is
            // cancelled.
            let now = domain.state();
            let task_now = now.tasks.get(&task_id);
            let over = task_now.is_none_or(|task| task.over());
            if over || task_now.is_some_and(|task| now.open_prs(task).any(|other| other.id != pr.id) || now.merged_pr(task).is_some()) {
                let es = lang == Lang::Es;
                let text = match (over, was_open, es) {
                    (true, false, true) => format!("La PR #{number} ya estaba cerrada. Tarea cancelada."),
                    (true, false, false) => format!("PR #{number} was already closed. Task cancelled."),
                    (true, true, true) => format!("PR #{number} cerrada sin hacer merge. Tarea cancelada."),
                    (true, true, false) => format!("PR #{number} closed without merging. Task cancelled."),
                    (false, _, true) => format!("PR #{number} cerrada sin hacer merge."),
                    (false, _, false) => format!("PR #{number} closed without merging."),
                };
                return Ok(json!({"protocol": VIEWS_PROTOCOL, "outcome": "applied", "revision": now.revision, "result": Outcome::done(text)}));
            }
            let cancel = ActionId::new(Verb::Cancel, task_id.0.clone(), domain.state().revision, None)
                .map_err(|_| anyhow::anyhow!("invalid cancel id"))?;
            let mut request = request.clone();
            request.action_id = cancel.to_string();
            let mut reply = execute_value(domain, device, request, attachments, identity, authorize)?;
            if reply["outcome"] == "applied" && (deferred || !was_open) {
                reply["result"] = json!(Outcome::done(match (deferred, lang) {
                    (true, Lang::Es) => format!("La PR #{number} se cerrará en GitHub en cuanto Alondra compruebe qué PR es. Tarea cancelada."),
                    (true, _) => format!("PR #{number} will be closed on GitHub as soon as Alondra checks which pull request it is. Task cancelled."),
                    (false, Lang::Es) => format!("La PR #{number} ya estaba cerrada. Tarea cancelada."),
                    (false, _) => format!("PR #{number} was already closed. Task cancelled."),
                }));
            }
            Ok(reply)
        }
        Verb::Conflicts => {
            let pr_id = PrId(action.subject.clone());
            let Some(_pr) = state.pull_requests.get(&pr_id).filter(|pr| pr.state == alondra_domain_model::PrState::Open) else {
                return Ok(no_longer_available(lang, "This pull request is no longer open"));
            };
            let reply = client.write(&user_id, Write::ResolveConflicts(pr_id.0), &json!({}), transport, &authorize).await?;
            Ok(to_applied(reply.status.as_u16(), reply.body))
        }
        Verb::TaskMsg => {
            let task = TaskId(action.subject.clone());
            let text = request.input.text.as_deref().unwrap_or_default().trim();
            if text.is_empty() { return Ok(error_value_lang(lang, "invalid_input", "text is required")); }
            let body = json!({"text":text,"attachments":attachments,"kind":"message","task_id":task,
                "from_claude":flag(&request.input, "from_claude")});
            let reply = crate::reply::Reply::answer(client.api.messages.relayed_to_task(domain, home, device, &task, Some(&body)));
            Ok(to_applied(reply.status.as_u16(), reply.body))
        }
        Verb::Msg if action.subject == "view" || matches!(state.resolve_target(&action.subject), Target::Orchestrator(_)) => {
            let text = request.input.text.as_deref().unwrap_or_default().trim();
            if text.is_empty() { return Ok(error_value_lang(lang, "invalid_input", "text is required")); }
            let body = json!({"text":text,"attachments":attachments,
                "maintenance":maintenance(&request.input),"from_claude":flag(&request.input, "from_claude")});
            let reply = client.write(&user_id, Write::OrchestratorMessage, &body, transport, &authorize).await?;
            Ok(to_applied(reply.status.as_u16(), reply.body))
        }
        Verb::Msg => {
            let agent = AgentId(action.subject.clone());
            if !state.agents.contains_key(&agent) { return Ok(no_longer_available(lang, "This node is no longer available")); }
            let text = request.input.text.as_deref().unwrap_or_default().trim();
            if text.is_empty() { return Ok(error_value_lang(lang, "invalid_input", "text is required")); }
            let task_id = if let Some(id) = action.extra.as_deref() {
                let task = state.tasks.get(&TaskId(id.into()))
                    .filter(|task| task.agent_id.as_ref() == Some(&agent));
                let Some(task) = task else { return Ok(no_longer_available(lang, "This task is no longer assigned to the node")); };
                Some(task.id.clone())
            } else { None };
            let body = json!({"text":text,"attachments":attachments,"kind":"message","task_id":task_id,
                "from_claude":flag(&request.input, "from_claude")});
            let reply = crate::domain_bootstrap::send_agent_message(&client.api, domain, home, device, &agent, body).await;
            if let Some(unreachable) = unreachable_reply(&state, &agent, &reply, lang) { return Ok(unreachable); }
            Ok(to_applied(reply["status"].as_u64().unwrap_or(500) as u16, reply["body"].clone()))
        }
        Verb::Relaunch => {
            let launched = client.api.tools.relaunch(domain, home, &TaskId(action.subject.clone())).await;
            let (status, body) = relaunch_reply(launched);
            Ok(to_applied(status, body))
        }
        Verb::Close => {
            let agent = AgentId(action.subject.clone());
            if !state.agents.contains_key(&agent) { return Ok(no_longer_available(lang, "This node is no longer available")); }
            if domain.read().index().node(&agent).is_some_and(|node| node.through_sdk) {
                return Ok(error_value_lang(lang, "unsupported", "This node runs through the Agent SDK: answer its card, or cancel its task"));
            }
            let reply = client.write(&user_id, Write::Close(agent.0), &json!({}), transport, &authorize).await?;
            Ok(to_applied(reply.status.as_u16(), reply.body))
        }
        Verb::Interrupt => {
            let agent = AgentId(action.subject.clone());
            if !state.agents.contains_key(&agent) { return Ok(no_longer_available(lang, "This node is no longer available")); }
            if domain.read().index().node(&agent).is_some_and(|node| node.through_sdk) {
                let envelope = CommandEnvelope {
                    protocol_version: 2,
                    data_epoch: state.data_epoch.clone(),
                    command_id: CommandId(request.command_id.clone()),
                    expected_revision: state.revision,
                    command: Command::InterruptTurn { agent_id: agent },
                };
                return match domain.execute(&Actor::User { user_id }, &envelope, transport,
                    || authorize().map_err(|_| DomainError::new("forbidden", "device approval was revoked").into())) {
                    Ok(outcome) => Ok(applied(action.verb, lang, stamp, outcome.revision, 200, json!({"interrupted": action.subject}))),
                    Err(alondra_engine_ports::journal::StoreError::Domain(error)) => Ok(domain_refusal_value(&error, lang)),
                    Err(alondra_engine_ports::journal::StoreError::Storage(error)) => Err(error),
                };
            }
            Ok(node_unreachable_value(&state, &agent, lang))
        }
        Verb::ForceStop => {
            let agent = AgentId(action.subject.clone());
            if !state.agents.contains_key(&agent) { return Ok(no_longer_available(lang, "This node is no longer available")); }
            let envelope = CommandEnvelope {
                protocol_version: 2,
                data_epoch: state.data_epoch.clone(),
                command_id: CommandId(request.command_id.clone()),
                expected_revision: state.revision,
                command: Command::ForceStopTurn { agent_id: agent },
            };
            match domain.execute(&Actor::User { user_id }, &envelope, transport,
                || authorize().map_err(|_| DomainError::new("forbidden", "device approval was revoked").into())) {
                Ok(outcome) => Ok(applied(action.verb, lang, stamp, outcome.revision, 200, json!({"force_stopped": action.subject}))),
                Err(alondra_engine_ports::journal::StoreError::Domain(error)) => Ok(domain_refusal_value(&error, lang)),
                Err(alondra_engine_ports::journal::StoreError::Storage(error)) => Err(error),
            }
        }
        Verb::Pause => {
            let now = alondra_core::now_millis();
            let paused = if state.agents.contains_key(&AgentId(action.subject.clone())) {
                domain.gate().pause_by_user(&action.subject, now)
            } else {
                client.api.admission.hold_queued(domain, &TaskId(action.subject.clone()), now)
            };
            match paused {
                Ok(()) => Ok(to_applied(200, json!({"paused": action.subject}))),
                Err(why) => Ok(error_value_lang(lang, "conflict", why)),
            }
        }
        Verb::Resume => {
            let now = alondra_core::now_millis();
            if domain.gate().resume_now(&action.subject, now) {
                return Ok(to_applied(200, json!({"resumed": action.subject})));
            }
            match client.api.admission.release_queued(domain, &TaskId(action.subject.clone())) {
                Ok(()) => Ok(to_applied(200, json!({"resumed": action.subject}))),
                Err(why) => Ok(error_value_lang(lang, "conflict", why)),
            }
        }
        Verb::SetLimit => {
            let limit = match request.option_id.as_deref() {
                Some(alondra_core::options::AUTO) => alondra_core::options::NodeLimit::Auto,
                Some(count) => match count.parse::<u32>() {
                    Ok(count) if (1..=client.api.admission.most_working_nodes(domain)).contains(&count) => alondra_core::options::NodeLimit::Fixed(count),
                    _ => return Ok(rejected_field(lang, "option_id", "Choose an option")),
                },
                None => return Ok(rejected_field(lang, "option_id", "Choose an option")),
            };
            match client.api.admission.set_node_limit(home, limit) {
                Ok(()) => Ok(to_applied(200, json!({"max_working_nodes": limit}))),
                Err(why) => Ok(error_value_lang(lang, "conflict", why)),
            }
        }
        Verb::RemoveRule => {
            let Some(id) = action.subject.strip_prefix("rule-").and_then(|id| id.parse::<i64>().ok()) else {
                return Ok(no_longer_available(lang, "This permission is no longer listed"));
            };
            match client.api.runtime.remove_allowed_rule(domain, id) {
                Ok(Some(rule)) => Ok(to_applied(200, json!({"removed": rule.rule, "repo": rule.repo}))),
                Ok(None) => Ok(no_longer_available(lang, "This permission is no longer listed")),
                Err(why) => {
                    log!("allow always: could not remove rule {id}: {why:#}");
                    Ok(error_value_lang(lang, "conflict", "Alondra could not change the repo's settings file"))
                }
            }
        }
        Verb::McpSignOut => {
            let Some(target @ alondra_engine_ports::mcp::Target::Server(_)) = alondra_engine_ports::mcp::Target::of(&action.subject) else {
                return Ok(no_longer_available(lang, "No running task uses this MCP server any more"));
            };
            match client.api.mcp.sign_out(domain, &target) {
                Ok(server) => Ok(to_applied(200, json!({"signed_out": server}))),
                Err(error) if error.code == "not_found" => Ok(no_longer_available(lang, "No running task uses this MCP server any more")),
                Err(error) => Ok(error_value(&error.code, &error.message)),
            }
        }
        Verb::ModelProfile => {
            let Some((provider, profile)) = alondra_view_model::model_controls::parse_profile(&action.subject) else { return Ok(rejected_field(lang, "profile", "Choose a model profile")); };
            let Some(expected) = action.extra.as_deref() else { return Ok(rejected_field(lang, "profile", "Reload this model profile and try again")); };
            let current = state.model_profiles.get(&provider).and_then(|profiles| profiles.get(&profile));
            let policy = match model_input::profile(&request.input.fields, request.option_id.as_deref(), current, provider) { Ok(policy) => policy, Err(message) => return Ok(rejected_field(lang, "model", message)) };
            let actor = Actor::User { user_id: user_id.clone() };
            match client.api.accounts.set_model_profile(domain, home, &actor, provider, profile, &policy, expected, &authorize, lang) {
                Ok(()) => Ok(to_applied(200, json!({"model_profile_saved": true}))),
                Err(alondra_engine_ports::domain_api::AccountRefusal::Domain(error)) => Ok(domain_refusal_value(&error, lang)),
                Err(alondra_engine_ports::domain_api::AccountRefusal::Conflict(message)) => Ok(error_value("conflict", &message)),
            }
        }
        Verb::SpecEdit => crate::views::spec_actions::execute(domain, &state, action, request, &user_id, lang, &authorize),
        Verb::SpecText | Verb::SpecDiscard => crate::views::spec_actions::edit(domain, &state, action, &request, &user_id, lang, &authorize),
        Verb::RequestedChange => crate::views::spec_actions::requested_change(domain, &state, action, &request, &user_id, lang, &authorize),
        Verb::TaskSelection => {
            let task_id = TaskId(action.subject.clone());
            let Some(task) = state.tasks.get(&task_id) else { return Ok(no_longer_available(lang, "This task is no longer listed")); };
            let Some(expected) = action.extra.as_deref() else { return Ok(rejected_field(lang, "model", "Reload this task and try again")); };
            let base = task.selection.clone().unwrap_or_else(|| {
                let mut intent = alondra_core::model_selection::TaskSelection::automatic(alondra_core::model_selection::ModelProfile::Implementation);
                if let Some(model) = task.model.as_ref().filter(|model| model.chosen_by == alondra_domain_model::ModelChooser::User) {
                    intent.request_model(Some(alondra_core::model_selection::ModelKey { provider: task.provider, model: model.model.clone() }));
                }
                intent
            });
            let intent = match model_input::task(&request.input.fields, base, &task.account_key()) { Ok(value) => value, Err(message) => return Ok(rejected_field(lang, "model", message)) };
            let chosen = match client.api.accounts.select_for_active_model(domain, &task_id, &intent) { Ok(chosen) => chosen, Err(error) => return Ok(error_value(&error.code, &error.message)) };
            let actor = Actor::User { user_id: user_id.clone() };
            match client.api.sdk.change_provider(domain, &actor, &task_id, chosen.account, chosen.selection, intent, "User changed model selection", expected,
                Box::new(|| authorize().map_err(|_| DomainError::new("forbidden", "device approval was revoked")))) {
                Ok(value) => Ok(to_applied(202, value)),
                Err(error) => Ok(error_value(&error.code, &error.message)),
            }
        }
        Verb::MoveTask => {
            let task_id = TaskId(action.subject.clone());
            let Some(expected) = action.extra.as_deref() else { return Ok(rejected_field(lang, "account", "Reload this task and try again")); };
            let Some(account) = request.option_id.as_deref().and_then(|option| alondra_core::accounts::AccountKey::parse_wire(option).ok()) else {
                return Ok(rejected_field(lang, "account", "Choose the account to move the task to"));
            };
            let actor = Actor::User { user_id: user_id.clone() };
            match client.api.sdk.move_task(domain, &actor, &task_id, account, expected,
                Box::new(|| authorize().map_err(|_| DomainError::new("forbidden", "device approval was revoked")))) {
                Ok(value) if value["status"] == "moved" => Ok(applied(action.verb, lang, if lang == Lang::Es { "Movida" } else { "Moved" }, state.revision, 200, value)),
                Ok(value) => Ok(to_applied(202, value)),
                Err(error) => Ok(domain_refusal_value(&error, lang)),
            }
        }
        Verb::AccountModels => {
            let Some(provider) = alondra_view_model::accounts::action_provider(action) else { return Ok(rejected_field(lang, "provider", "Choose an available provider")); };
            let Ok(account) = alondra_core::accounts::AccountId::parse(&action.subject) else { return Ok(rejected_field(lang, "account", "Choose an account")); };
            let key = alondra_core::accounts::AccountKey { provider, account };
            let (runtime, api, home) = (client.domain.clone(), client.api.clone(), home.to_path_buf());
            match alondra_core::clock::spawn_blocking(move || api.accounts.refresh_models(&*runtime, &home, &key)).await? {
                Ok(()) => Ok(to_applied(200, json!({"models_refreshed": true}))),
                Err(message) => Ok(error_value("unavailable", &message)),
            }
        }
        Verb::ProviderConnect | Verb::AccountAdd => {
            let Ok(provider) = alondra_core::accounts::Provider::parse(&action.subject) else {
                return Ok(rejected_field(lang, "provider", "Choose an available provider"));
            };
            let actor = Actor::User { user_id: user_id.clone() };
            let made = if action.verb == Verb::ProviderConnect { client.api.accounts.connect(domain, home, &actor, provider, &authorize, lang) } else {
                let Some(name) = request.input.text.as_deref().map(str::trim).filter(|name| !name.is_empty()) else {
                    return Ok(rejected_field(lang, "text", "This option needs text"));
                };
                let antigravity = match provider {
                    alondra_core::accounts::Provider::Antigravity => {
                        let field = |name: &str| request.input.fields.get(name).and_then(Value::as_str).map(str::trim).filter(|value| !value.is_empty()).map(str::to_owned);
                        let Ok(access) = alondra_core::antigravity_account::Access::parse(request.option_id.as_deref().unwrap_or("google")) else {
                            return Ok(rejected_field(lang, "option_id", "Choose how the account reaches Google"));
                        };
                        Some(alondra_core::antigravity_account::Settings { access, project: field("project"), location: field("location"), credentials_file: None })
                    }
                    _ => None,
                };
                client.api.accounts.change(domain, home, &actor, provider, &alondra_core::accounts::AccountChange::Add { antigravity, name: name.into() }, &authorize, lang)
            };
            match made {
                Ok(()) => Ok(to_applied(200, json!({"accounts": action.subject}))),
                Err(alondra_engine_ports::domain_api::AccountRefusal::Domain(error)) => Ok(domain_refusal_value(&error, lang)),
                Err(alondra_engine_ports::domain_api::AccountRefusal::Conflict(message)) => Ok(error_value("conflict", &message)),
            }
        }
        Verb::AccountCredential => {
            let Some(provider) = alondra_view_model::accounts::action_provider(action) else { return Ok(rejected_field(lang, "provider", "Choose an available provider")); };
            let Ok(account) = alondra_core::accounts::AccountId::parse(&action.subject) else { return Ok(rejected_field(lang, "account", "Choose an account")); };
            if account.is_default() { return Ok(rejected_field(lang, "account", "The default account is agy's own sign-in: add a named account for a key")); }
            let secret = match (request.option_id.as_deref(), request.input.text.as_deref().map(str::trim)) {
                (Some("clear"), _) => None,
                (None, Some(text)) if !text.is_empty() => Some(alondra_core::antigravity_account::Secret::new(text.to_owned())),
                _ => return Ok(rejected_field(lang, "text", "Write the key, or choose to remove it")),
            };
            if let Some(problem) = secret.as_ref().and_then(|secret| alondra_core::antigravity_account::key_problem(secret.expose())) {
                return Ok(rejected_field(lang, "text", problem));
            }
            let takes_key = state.accounts.iter().find(|status| status.provider == provider && status.id == account)
                .and_then(|status| status.antigravity.as_ref()).is_some_and(|status| status.access.takes_key());
            if secret.is_some() && !takes_key { return Ok(rejected_field(lang, "account", "This account signs in with Google and keeps no key")); }
            let cleared = secret.is_none();
            let actor = Actor::User { user_id: user_id.clone() };
            let key = alondra_core::accounts::AccountKey { provider, account };
            match client.api.accounts.set_credential(domain, home, &actor, &key, secret, &authorize, lang) {
                Ok(()) => {
                    let (runtime, api, home) = (client.domain.clone(), client.api.clone(), home.to_path_buf());
                    alondra_core::clock::spawn_blocking(move || api.accounts.check(&*runtime, &home)).await?;
                    Ok(to_applied(200, json!({"credential": if cleared { "cleared" } else { "set" }})))
                }
                Err(alondra_engine_ports::domain_api::AccountRefusal::Domain(error)) => Ok(domain_refusal_value(&error, lang)),
                Err(alondra_engine_ports::domain_api::AccountRefusal::Conflict(message)) => Ok(error_value("conflict", &message)),
            }
        }
        Verb::AccountCheck => {
            let (runtime, api, home) = (client.domain.clone(), client.api.clone(), home.to_path_buf());
            alondra_core::clock::spawn_blocking(move || api.accounts.check_now(&*runtime, &home)).await?;
            Ok(to_applied(200, json!({"accounts_checked": true})))
        }
        Verb::AccountOrder => {
            let Some(order) = request.input.fields.get("order").and_then(|value| serde_json::from_value::<Vec<alondra_core::accounts::AccountKey>>(value.clone()).ok()) else {
                return Ok(rejected_field(lang, "order", "Choose every account in its new order"));
            };
            let Some(expected) = request.input.fields.get("expected_config_version").and_then(Value::as_str)
                .filter(|version| action.extra.as_deref() == Some(*version)) else {
                return Ok(rejected_field(lang, "expected_config_version", "Reload the account order and try again"));
            };
            let actor = Actor::User { user_id: user_id.clone() };
            let made = client.api.accounts.set_order(domain, home, &actor, &order, expected, &authorize, lang);
            match made {
                Ok(()) => Ok(to_applied(200, json!({"account_order_saved": true}))),
                Err(alondra_engine_ports::domain_api::AccountRefusal::Domain(error)) => Ok(domain_refusal_value(&error, lang)),
                Err(alondra_engine_ports::domain_api::AccountRefusal::Conflict(message)) => Ok(error_value("conflict", &message)),
            }
        }
        Verb::AccountEnable | Verb::AccountDisable | Verb::AccountRemove | Verb::AccountUp | Verb::AccountDown
        | Verb::AccountWeight | Verb::AccountPolicy | Verb::AccountMoves | Verb::AccountRename => {
            let Some(provider) = alondra_view_model::accounts::action_provider(action) else {
                return Ok(rejected_field(lang, "provider", "Choose an available provider"));
            };
            let Some(change) = account_change(action, request.option_id.as_deref(), request.input.text.as_deref()) else {
                return Ok(rejected_field(lang, "option_id", "Choose an option"));
            };
            let actor = Actor::User { user_id: user_id.clone() };
            let made = client.api.accounts.change(domain, home, &actor, provider, &change, &authorize, lang);
            match made {
                Ok(()) => Ok(to_applied(200, json!({"accounts": action.subject}))),
                Err(alondra_engine_ports::domain_api::AccountRefusal::Domain(error)) => Ok(domain_refusal_value(&error, lang)),
                Err(alondra_engine_ports::domain_api::AccountRefusal::Conflict(message)) => Ok(error_value("conflict", &message)),
            }
        }
        Verb::ModelsCheck => {
            let models = client.models();
            tokio::spawn(async move { models.check(alondra_core::now_millis(), true).await });
            Ok(to_applied(200, json!({"checking": true})))
        }
        Verb::ModelsAutomatic => {
            let Some(on) = request.option_id.as_deref().map(|option| option == "on") else { return Ok(no_longer_available(lang, "This action is no longer available")) };
            client.models().set_automatic(on)?;
            Ok(to_applied(200, json!({"automatic": on})))
        }
        Verb::ProgramUpdate | Verb::ProgramCancel => {
            let Some((programs, program)) = client.programs().zip(alondra_core::program_updates::Program::parse(&action.subject)) else {
                return Ok(no_longer_available(lang, "This action is no longer available"));
            };
            let now = alondra_core::now_millis();
            if action.verb == Verb::ProgramCancel {
                if !programs.cancel(program) { return Ok(no_longer_available(lang, "This action is no longer available")) }
            } else if programs.press(program, now) == alondra_core::program_updates::Pressed::NothingToInstall {
                return Ok(no_longer_available(lang, "This action is no longer available"));
            }
            tokio::spawn(async move { programs.advance(now).await });
            Ok(to_applied(200, json!({"program": action.subject})))
        }
        Verb::ProgramsCheck => {
            let Some(programs) = client.programs() else { return Ok(no_longer_available(lang, "This action is no longer available")) };
            tokio::spawn(async move { programs.check(alondra_core::now_millis()).await });
            Ok(to_applied(200, json!({"checking": true})))
        }
        Verb::ProgramsAutomatic => {
            let Some((programs, on)) = client.programs().zip(request.option_id.as_deref().map(|option| option == "on")) else {
                return Ok(no_longer_available(lang, "This action is no longer available"));
            };
            programs.set_automatic(on);
            Ok(to_applied(200, json!({"automatic": on})))
        }
        Verb::McpCheck => {
            let (root, projects, _) = client.project_list();
            let Some(project) = projects.into_iter().find(|entry| alondra_view_model::mcp::project_target(&entry.name) == action.subject) else {
                return Ok(no_longer_available(lang, "This project is no longer listed"));
            };
            if !client.api.runtime.sdk_enabled(domain) || alondra_engine_ports::agent_host::of(domain.ports()).is_err() {
                return Ok(error_value_lang(lang, "conflict", "This Alondra has no Agent SDK host to check with"));
            }
            if let Some(repository) = domain.ports().accounts().ensure_trusted(None, &project.path, Some(&root)) {
                let folder = super::live::home_relative(&repository.to_string_lossy());
                return Ok(error_value("workspace_untrusted", &if lang == Lang::Es {
                    format!("Claude Code no confía en {folder}. Ejecuta `claude` en esa carpeta en el Mac, acepta confiar en ella y vuelve a comprobar.")
                } else {
                    format!("Claude Code does not trust {folder}. Run `claude` in that folder on the Mac, accept to trust it, and check again.")
                }));
            }
            let shared = std::sync::Arc::downgrade(&client.shared());
            let woken = move || if let Some(client) = shared.upgrade() {
                client.feeds.wake();
                client.view_observation.add(super::observation::Metric::WakeMcpFinished, 1);
            };
            let started = client.api.mcp.check(domain, client.mcp_probes.clone(), project.name.clone(), project.path, Box::new(woken));
            if started {
                client.feeds.wake();
                client.view_observation.add(super::observation::Metric::WakeMcpStarted, 1);
            }
            Ok(to_applied(200, json!({"checking": project.name})))
        }
        Verb::McpRemove => {
            let (_, projects, _) = client.project_list();
            if !client.api.runtime.sdk_enabled(domain) || alondra_engine_ports::agent_host::of(domain.ports()).is_err() {
                return Ok(error_value_lang(lang, "conflict", "This Alondra has no Agent SDK host to reach Claude Code with"));
            }
            let (nodes, probes, subject) = (state.mcp_nodes(), client.mcp_probes.clone(), action.subject.clone());
            let (runtime, api) = (client.domain.clone(), client.api.clone());
            let removed = alondra_core::clock::spawn_blocking_unwatched(move || api.mcp.remove(&*runtime, &nodes, &probes, &projects, &subject)).await?;
            match removed {
                Ok(server) => {
                    client.feeds.wake();
                    client.view_observation.add(super::observation::Metric::WakeMcpRemoved, 1);
                    Ok(to_applied(200, json!({"removed": server})))
                }
                Err((name, refused @ alondra_engine_ports::mcp::Refused::Gone)) => Ok(no_longer_available(lang, &refused.message(name.as_deref().unwrap_or_default(), lang))),
                Err((name, refused)) => Ok(error_value("conflict", &refused.message(name.as_deref().unwrap_or("this MCP server"), lang))),
            }
        }
        Verb::OrchRetry | Verb::OrchAck | Verb::OrchStop => {
            let run = client.api.orchestrator.active_run(home)?;
            let Some((run_id, decision)) = orchestrator_decision(&run, action) else {
                return Ok(no_longer_available(lang, "This run is no longer active"));
            };
            let reply = crate::domain_bootstrap::apply_orchestrator_decision(&client.api, client.domain.clone(), home, decision, Some(&json!({"run_id":run_id})));
            Ok(to_applied(reply["status"].as_u64().unwrap_or(500) as u16, reply["body"].clone()))
        }
        Verb::SchedRun | Verb::SchedToggle | Verb::SchedDelete | Verb::SchedSave | Verb::ScheduleSelection => {
            schedule_action(domain, &client.api, home, request, action, identity, &authorize, lang, stamp).await
        }
        Verb::NewRequest | Verb::NewRequestSelection => {
            let fields = &request.input.fields;
            let text = fields.get("text").and_then(Value::as_str).unwrap_or_default().trim();
            if text.is_empty() { return Ok(error_value_lang(lang, "invalid_input", "text is required")); }
            let mut options = fields.get("options").and_then(Value::as_object).cloned().unwrap_or_default();
            for (key, value) in fields {
                if matches!(key.as_str(), "text" | "attachments" | "project" | "issue" | "options") { continue; }
                if value.is_boolean() || value.is_string() { options.insert(key.clone(), value.clone()); }
            }
            let body = json!({"request_id":request.command_id.clone(),
                "text":text,
                "attachments":attachments,
                "project":fields.get("project").and_then(Value::as_str).filter(|value| !value.is_empty()),
                "issue":fields.get("issue").and_then(Value::as_str).filter(|value| !value.is_empty()),
                "options":options});
            let reply = client.write(&user_id, Write::NewRequest, &body, transport, &authorize).await?;
            Ok(to_applied(reply.status.as_u16(), reply.body))
        }
        _ => Ok(no_longer_available(lang, "This action is no longer available")),
    }
}

fn relaunch_reply(result: Result<Value, DomainError>) -> (u16, Value) {
    match result {
        Ok(launched) => (200, launched),
        Err(error) => {
            let status = match error.code.as_str() {
                "not_found" => 404,
                "conflict" | "agent_busy" | "agent_used" | "task_closing" => 409,
                _ => 422,
            };
            (status, json!({"code": error.code, "message": error.message}))
        }
    }
}

fn orchestrator_decision<'a>(
    run: &alondra_engine_ports::orchestrator::ActiveRun,
    action: &'a ActionId,
) -> Option<(&'a str, alondra_engine_ports::orchestrator::Decision)> {
    if action.subject != "orchestrator" {
        return None;
    }
    let run_id = action.extra.as_deref()?;
    let ambiguous = run.run_id.is_some() && run.failed;
    if run.run_id.as_deref() != Some(run_id) {
        return None;
    }
    let decision = match action.verb {
        Verb::OrchRetry if ambiguous => alondra_engine_ports::orchestrator::Decision::Retry,
        Verb::OrchAck if ambiguous => alondra_engine_ports::orchestrator::Decision::Acknowledge,
        Verb::OrchStop if !ambiguous => alondra_engine_ports::orchestrator::Decision::Cancel,
        _ => return None,
    };
    Some((run_id, decision))
}

#[allow(clippy::too_many_arguments)]
async fn schedule_action(
    domain: &dyn alondra_engine_ports::Runtime,
    api: &alondra_engine_ports::domain_api::DomainApi,
    home: &std::path::Path,
    request: &ActionRequest,
    action: &ActionId,
    identity: Option<(&str, &str, &[u8; 32])>,
    authorize: &(dyn Fn() -> anyhow::Result<()> + Sync),
    lang: Lang,
    stamp: &str,
) -> anyhow::Result<Value> {
    use alondra_domain_model::ScheduleId;
    let state = domain.state();
    if matches!(action.verb, Verb::SchedSave | Verb::ScheduleSelection) && matches!(action.subject.as_str(), "view" | alondra_view_model::screens::REVIEW_ID) {
        let options = schedule_option_specs(home, &request.input.fields, None);
        let body = schedule_draft(&request.input.fields, None, &options);
        if let Some(rejection) = schedule_field_rejection(&request.input.fields, &body, lang) {
            return Ok(rejection);
        }
        if action.subject == alondra_view_model::screens::REVIEW_ID && body["project"].is_null() {
            return Ok(schedule_field_message(lang, "project", "Choose the project to review", "Elige el proyecto que repasar"));
        }
        let result = api.sdk.schedule_mutation(domain, home, "POST", "/schedules", Some(&body), identity, authorize);
        return Ok(schedule_reply(result, lang, stamp, state.revision));
    }
    let Some(raw_id) = action.subject.strip_prefix("s-") else {
        return Ok(no_longer_available(lang, "This schedule is no longer available"));
    };
    let schedule_id = ScheduleId(raw_id.to_owned());
    let Some(schedule) = state.schedule.schedules.get(&schedule_id).filter(|schedule| schedule.deleted_at.is_none()) else {
        return Ok(no_longer_available(lang, "This schedule is no longer available"));
    };
    if action.revision != schedule.revision as u64 {
        return Ok(no_longer_available(lang, "This schedule has changed"));
    }
    let (method, path, body) = match action.verb {
        Verb::SchedRun => ("POST", format!("/schedules/{raw_id}/runs"), None),
        Verb::SchedDelete => ("DELETE", format!("/schedules/{raw_id}"), None),
        Verb::SchedToggle => {
            let mut body = schedule_draft(&serde_json::Map::new(), Some(schedule), &[]);
            body["enabled"] = json!(!schedule.enabled);
            ("PUT", format!("/schedules/{raw_id}"), Some(body))
        }
        Verb::SchedSave | Verb::ScheduleSelection => {
            let options = schedule_option_specs(home, &request.input.fields, Some(schedule));
            let draft = schedule_draft(&request.input.fields, Some(schedule), &options);
            if let Some(rejection) = schedule_field_rejection(&request.input.fields, &draft, lang) {
                return Ok(rejection);
            }
            ("PUT", format!("/schedules/{raw_id}"), Some(draft))
        },
        _ => return Ok(no_longer_available(lang, "This schedule action is unavailable")),
    };
    let result = api.sdk.schedule_mutation(domain, home, method, &path,
        body.as_ref(), identity, authorize);
    Ok(schedule_reply(result, lang, stamp, state.revision))
}

fn schedule_option_specs(home: &std::path::Path, fields: &serde_json::Map<String, Value>, schedule: Option<&alondra_domain_model::Schedule>) -> Vec<alondra_core::options::Spec> {
    let project = fields.get("project").and_then(Value::as_str)
        .or_else(|| schedule.and_then(|schedule| schedule.project.as_deref()))
        .filter(|project| !project.is_empty());
    let file = std::fs::read_to_string(alondra_core::options::path_in(home)).ok()
        .and_then(|contents| alondra_core::options::OptionsFile::parse(&contents).ok())
        .unwrap_or_default();
    file.catalog(project)
}

fn schedule_draft(fields: &serde_json::Map<String, Value>, schedule: Option<&alondra_domain_model::Schedule>, option_specs: &[alondra_core::options::Spec]) -> Value {
    let text = |key: &str, fallback: &str| -> String {
        fields.get(key).and_then(Value::as_str).unwrap_or(fallback).to_owned()
    };
    let time = fields.get("time").and_then(Value::as_str);
    let (hour, minute) = time.and_then(|time| {
        let (hour, minute) = time.split_once(':')?;
        Some((hour.parse::<u8>().ok()?, minute.parse::<u8>().ok()?))
    }).or_else(|| schedule.map(|schedule| (schedule.hour, schedule.minute))).unwrap_or((9, 0));
    let frequency = fields.get("repeat").cloned().unwrap_or_else(|| {
        schedule.map(|schedule| json!(schedule.frequency)).unwrap_or(json!("daily"))
    });
    let project = if let Some(value) = fields.get("project") {
        value.as_str().filter(|value| !value.is_empty()).map(|value| json!(value)).unwrap_or(Value::Null)
    } else {
        schedule.and_then(|schedule| schedule.project.as_ref().map(|value| json!(value))).unwrap_or(Value::Null)
    };
    let disallowed_tools = fields.get("disallowed_tools").and_then(Value::as_str)
        .map(|value| value.lines().map(str::trim).filter(|line| !line.is_empty()).collect::<Vec<_>>())
        .map(|lines| json!(lines)).unwrap_or_else(|| schedule.map(|schedule| json!(schedule.disallowed_tools)).unwrap_or(json!([])));
    let previous_project = schedule.and_then(|schedule| schedule.project.as_deref()).unwrap_or("");
    let selected_project = project.as_str().unwrap_or("");
    let mut options = serde_json::Map::new();
    if previous_project == selected_project {
        for (id, choice) in schedule.into_iter().flat_map(|schedule| &schedule.options) {
            let value = json!(choice);
            if option_specs.is_empty() || option_specs.iter().find(|spec| spec.id == id.as_str())
                .is_some_and(|spec| valid_schedule_option(spec, &value) && value != json!(spec.default))
            {
                options.insert(id.clone(), value);
            }
        }
    }
    for spec in option_specs {
        if let Some(value) = fields.get(&spec.id) {
            options.remove(&spec.id);
            if valid_schedule_option(spec, value) && value != &json!(spec.default) {
                options.insert(spec.id.clone(), value.clone());
            }
        }
    }
    json!({
        "title":text("name", schedule.map_or("", |schedule| schedule.title.as_str())),
        "text":text("mission", schedule.map_or("", |schedule| schedule.text.as_str())),
        "project":project,
        "options":Value::Object(options),
        "disallowed_tools":disallowed_tools,
        "frequency":frequency,
        "hour":hour,
        "minute":minute,
        "weekday":fields.get("weekday").cloned().unwrap_or_else(|| schedule.map(|schedule| json!(schedule.weekday)).unwrap_or(Value::Null)),
        "interval":fields.get("interval").cloned().unwrap_or_else(|| schedule.map(|schedule| json!(schedule.interval)).unwrap_or(Value::Null)),
        "start_at":fields.get("start_at").cloned().unwrap_or_else(|| schedule.map(|schedule| json!(schedule.start_at)).unwrap_or(Value::Null)),
        "enabled":fields.get("active").and_then(Value::as_bool).unwrap_or_else(|| schedule.is_none_or(|schedule| schedule.enabled)),
        "revision":schedule.map_or(0, |schedule| schedule.revision),
    })
}

fn valid_schedule_option(spec: &alondra_core::options::Spec, value: &Value) -> bool {
    match spec.kind {
        alondra_core::options::Kind::Toggle => value.is_boolean(),
        alondra_core::options::Kind::Choice => value.as_str().is_some_and(|selected| {
            spec.values.iter().any(|candidate| candidate.id == selected)
        }),
    }
}

const SCHEDULE_DATE_LIMIT_MILLIS: i64 = 4_102_444_800_000;

fn schedule_field_message(lang: Lang, field: &'static str, english: &'static str, spanish: &'static str) -> Value {
    let message = if lang == Lang::Es { spanish } else { english };
    json!({"protocol":VIEWS_PROTOCOL,"outcome":"rejected","field":field,"message":message})
}

fn schedule_field_rejection(fields: &serde_json::Map<String, Value>, draft: &Value, lang: Lang) -> Option<Value> {
    let reject = |field, english, spanish| Some(schedule_field_message(lang, field, english, spanish));
    let title = draft["title"].as_str().unwrap_or_default();
    if title.trim().is_empty() || title.len() > 120 {
        return reject("name", "Enter a name of up to 120 characters.", "Escribe un nombre de hasta 120 caracteres.");
    }
    let mission = draft["text"].as_str().unwrap_or_default();
    if mission.trim().is_empty() || mission.len() > 20_000 {
        return reject("mission", "Enter instructions of up to 20,000 characters.", "Escribe instrucciones de hasta 20.000 caracteres.");
    }
    let valid_time = fields.get("time").and_then(Value::as_str).is_none_or(|time| {
        time.split_once(':').is_some_and(|(hour, minute)| {
            hour.parse::<u8>().is_ok_and(|hour| hour < 24) && minute.parse::<u8>().is_ok_and(|minute| minute < 60)
        })
    });
    if !valid_time {
        return reject("time", "Choose a valid time.", "Elige una hora válida.");
    }
    let frequency = draft["frequency"].as_str().unwrap_or_default();
    if frequency == "weekly" && !draft["weekday"].as_i64().is_some_and(|weekday| (0..=6).contains(&weekday)) {
        return reject("weekday", "Choose a day of the week.", "Elige un día de la semana.");
    }
    let custom = matches!(frequency, "every_hours" | "every_days" | "every_months");
    if custom && !draft["interval"].as_i64().is_some_and(|interval| (1..=365).contains(&interval)) {
        return reject("interval", "Choose an interval from 1 to 365.", "Elige un intervalo entre 1 y 365.");
    }
    if (custom || frequency == "once")
        && !draft["start_at"].as_i64().is_some_and(|at| (0..=SCHEDULE_DATE_LIMIT_MILLIS).contains(&at)) {
        return reject("start_at", "Choose a date before 2100.", "Elige una fecha anterior al año 2100.");
    }
    let tools = draft["disallowed_tools"].as_array().map(Vec::as_slice).unwrap_or_default();
    if tools.len() > 100 || tools.iter().filter_map(Value::as_str).any(|pattern| {
        pattern.len() > 200 || pattern.chars().any(char::is_whitespace) || pattern.starts_with('-')
    }) {
        return reject("disallowed_tools", "Enter up to 100 tool patterns without spaces.", "Escribe hasta 100 patrones de herramientas sin espacios.");
    }
    None
}

fn schedule_daemon_rejection(message: &str, lang: Lang) -> Option<Value> {
    let (field, english, spanish) = match message {
        "one-time date must be in the future" => ("start_at", "Choose a future date and time.", "Elige una fecha y hora futuras."),
        "project cannot be empty" | "project must be one of the available project folders" =>
            ("project", "Choose an available project.", "Elige un proyecto disponible."),
        "projects directory does not exist" =>
            ("project", "The Projects folder is unavailable.", "La carpeta Proyectos no está disponible."),
        _ => return None,
    };
    Some(schedule_field_message(lang, field, english, spanish))
}

fn schedule_reply(result: Value, lang: Lang, stamp: &str, revision: u64) -> Value {
    let status = result["status"].as_u64().unwrap_or(500) as u16;
    let body = result["body"].clone();
    if (200..300).contains(&status) {
        json!({"protocol":VIEWS_PROTOCOL,"outcome":"applied","stamp":stamp,"revision":revision,"detail":body})
    } else if status == 404 || status == 409 {
        no_longer_available(lang, body.get("message").and_then(Value::as_str).unwrap_or("This schedule changed"))
    } else {
        let message = body.get("message").and_then(Value::as_str).unwrap_or("Schedule action failed");
        if let Some(rejection) = schedule_daemon_rejection(message, lang) {
            return rejection;
        }
        let code = body.get("code").and_then(Value::as_str).unwrap_or("schedule_rejected");
        json!({"protocol":VIEWS_PROTOCOL,"outcome":"rejected","code":code,"message":rejection_message(lang, code, message)})
    }
}

fn execute_value(
    domain: &dyn alondra_engine_ports::Runtime,
    device: &str,
    mut request: ActionRequest,
    attachments: &[alondra_domain_model::AttachmentRef],
    identity: Option<(&str, &str, &[u8; 32])>,
    authorize: impl Fn() -> anyhow::Result<()> + Sync,
) -> anyhow::Result<Value> {
    let lang = match request.lang.as_str() { "en" => Lang::En, "es" => Lang::Es, _ => return Ok(error_value("invalid_input", "invalid language")) };
    if request.protocol != VIEWS_PROTOCOL {
        return Ok(error_value_lang(lang, "incompatible_protocol", "Update Alondra"));
    }
    if !matches!(request.client.as_str(), "ios" | "mac" | "tui") {
        return Ok(error_value_lang(lang, "invalid_input", "invalid client"));
    }
    let action = match ActionId::parse(&request.action_id) {
        Ok(action) => action,
        Err(_) => return Ok(error_value_lang(lang, "invalid_input", "invalid action_id")),
    };
    if !alondra_core::operation_id::valid_action_id(&request.command_id) {
        return Ok(error_value_lang(lang, "invalid_input", "command_id must be a supported operation ID"));
    }
    let command_id = CommandId(request.command_id.clone());
    let state = domain.state();
    if state.data_epoch.0 != request.data_epoch {
        return Ok(no_longer_available(lang, "This item is no longer available"));
    }
    if let Some(interaction) = secret_card(&state, &action, &request) {
        if !attachments.is_empty() {
            return Ok(rejected_field(lang, "attachments", "Write the secret: it cannot go as a file"));
        }
        match domain.ports().worktrees().write_secret(&state, interaction, request.input.text.as_deref().unwrap_or_default()) {
            Ok(written) => request.input.text = Some(written),
            Err(problem) => return Ok(rejected_field(lang, "text", &format!("{}: {problem}", localize(lang, "Alondra could not save the secret")))),
        }
    }
    let pressed = attachments.is_empty().then_some(request.option_id.clone()).flatten()
        .filter(|_| request.input.content.is_none() && request.input.text.as_deref().is_none_or(|text| text.trim().is_empty()));
    let (command, stamp) = match map_domain_action(&state, &action, &request, attachments, lang) {
        Ok(mapped) => mapped,
        Err(refusal) => return Ok(match already_ended(&state, &action, &pressed, &authorize, lang) {
            Some(done) => done,
            None => refused_value(&refusal, lang),
        }),
    };
    let expected_revision = expected_revision(&state, &command, &action);
    let conflicts = (action.verb == Verb::Conflicts)
        .then(|| state.pull_requests.get(&alondra_domain_model::PrId(action.subject.clone())))
        .flatten();
    let (actor, command_id) = match conflicts {
        Some(pr) => (Actor::System, conflicts_command_id(pr)),
        None => (Actor::User { user_id: format!("device:{device}") }, command_id),
    };
    let envelope = CommandEnvelope {
        protocol_version: 2,
        data_epoch: DataEpoch(request.data_epoch),
        command_id,
        expected_revision,
        command,
    };
    let transport = identity.map(|(sender, request_id, digest)| (sender, request_id, digest));
    let outcome = match domain.execute(&actor, &envelope, transport,
        || authorize().map_err(|_| DomainError::new("forbidden", "device approval was revoked").into())) {
        Ok(outcome) => outcome,
        Err(alondra_engine_ports::journal::StoreError::Domain(error)) => {
            return Ok(already_ended(&domain.state(), &action, &pressed, &authorize, lang).unwrap_or_else(|| domain_refusal_value(&error, lang)));
        }
        Err(alondra_engine_ports::journal::StoreError::Storage(error)) => return Err(error.into()),
    };
    let response = json!({"protocol":VIEWS_PROTOCOL,"outcome":"applied","stamp":stamp,"revision":outcome.revision});
    Ok(response)
}

/// What a press answers on the card of a provider's hold that ended before it arrived: what the
/// press asks for, the task going on, is done. Nothing changes; `pressed` is the option alone,
/// since words written with it would reach nobody.
fn already_ended(state: &alondra_domain_model::DomainState, action: &ActionId, pressed: &Option<String>, authorize: impl Fn() -> anyhow::Result<()>, lang: Lang) -> Option<Value> {
    let card = state.interactions.get(&InteractionId(action.subject.clone())).filter(|_| action.verb == Verb::Ans)?;
    let hold = alondra_domain_model::ProviderHold::of(card)?;
    if state.open(card) || *pressed != Some(hold.option().id) || authorize().is_err() { return None; }
    let stamp = if lang == Lang::Es { "Ya estaba hecho" } else { "Already done" };
    Some(json!({"protocol":VIEWS_PROTOCOL,"outcome":"applied","stamp":stamp,"revision":state.revision}))
}

/// The open card whose secret this action's text is: the text goes to the card's file, never to
/// the domain.
fn secret_card<'a>(state: &'a alondra_domain_model::DomainState, action: &ActionId, request: &ActionRequest) -> Option<&'a alondra_domain_model::Interaction> {
    let typed = match action.verb {
        Verb::Reply => true,
        Verb::Ans => request.option_id.as_deref().is_none_or(str::is_empty),
        _ => false,
    };
    let interaction = state.interactions.get(&InteractionId(action.subject.clone()))?;
    let open = matches!(&interaction.payload, InteractionPayload::Question { answer: None, .. });
    (typed && open && interaction.card.secret_destination.is_some()).then_some(interaction)
}

/// The command an action asks for, or why Alondra will not do it. Every action is judged against
/// the task's current final delivery, never against the one the user's id was made from.
fn map_domain_action(
    state: &alondra_domain_model::DomainState,
    action: &ActionId,
    request: &ActionRequest,
    attachments: &[alondra_domain_model::AttachmentRef],
    lang: Lang,
) -> Result<(Command, String), Refusal> {
    if let Some(refusal) = untracked_pr_refusal(state, action) {
        return Err(refusal);
    }
    if request.option_id.as_deref() == Some(SEND) && matches!(action.verb, Verb::Merge | Verb::Accept) {
        return send_instead(state, action, lang).ok_or_else(|| unavailable(state, action));
    }
    if action.verb == Verb::Merge {
        return map_merge(state, action, request, lang);
    }
    if action.verb == Verb::Accept {
        seen_delivery_is_current(state, &action.subject)?;
    }
    map_action(state, action, request, attachments, lang).ok_or_else(|| unavailable(state, action))
}

/// The choices of a button that asks before taking a card as good while requested changes wait.
const SEND: &str = "send";
const DROP: &str = "drop";
/// The choice that takes a card as good and discards the user's edit of the specs: alone, or before
/// what else the choice says.
const DISCARD: &str = "discard";

/// Whether `option` discards the edit, and what is left of it for the rest of the choice.
fn discarding_edit(option: Option<&str>) -> (bool, Option<&str>) {
    match option.and_then(|option| option.strip_prefix(DISCARD)) {
        Some(rest) => (true, rest.strip_prefix('_')),
        None => (false, option),
    }
}

fn taking(take: Command, dropping: bool, discarding: bool) -> Command {
    let take = if dropping { Command::DroppingRequestedChanges { take: Box::new(take) } } else { take };
    if discarding { Command::DiscardingSpecEdit { take: Box::new(take) } } else { take }
}

/// Sends the requested changes of the card's task instead of taking the card as good. A merge
/// names its PR as subject on the card of one of several.
fn send_instead(state: &alondra_domain_model::DomainState, action: &ActionId, lang: Lang) -> Option<(Command, String)> {
    let interaction = state.interactions.get(&InteractionId(action.subject.clone()))
        .or_else(|| pr_presentation(state, state.pull_requests.get(&PrId(action.subject.clone()))?))?;
    let alondra_domain_model::Scope::Task { task_id } = &interaction.scope else { return None };
    let change_ids = state.tasks.get(task_id)?.specs.requested.iter().map(|change| change.id.clone()).collect();
    Some((Command::SendRequestedChanges { task_id: task_id.clone(), change_ids }, changes_stamp(lang).to_owned()))
}

fn changes_stamp(lang: Lang) -> &'static str {
    if lang == Lang::Es { "Cambios solicitados" } else { "Changes requested" }
}

/// An action on the card of a pull request that joined another record, or that the user removed:
/// nothing is done, and the user is told why.
fn untracked_pr_refusal(state: &alondra_domain_model::DomainState, action: &ActionId) -> Option<Refusal> {
    let pr = state.pull_requests.get(&PrId(action.subject.clone()))?;
    state.tracked_pr(&pr.id).err().map(|error| error.why())
}

/// Why an action that maps to nothing is no longer possible.
fn unavailable(state: &alondra_domain_model::DomainState, action: &ActionId) -> Refusal {
    let Some(interaction) = state.interactions.get(&InteractionId(action.subject.clone())) else {
        return Refusal::NoLongerAvailable;
    };
    match &interaction.payload {
        _ if interaction.withdrawn => Refusal::Withdrawn,
        InteractionPayload::Question { answer: Some(_), .. } | InteractionPayload::ActionRequest { answer: Some(_), .. } => Refusal::AlreadyAnswered,
        InteractionPayload::Delivery { acceptance: Some(acceptance), .. } if acceptance.valid => Refusal::AlreadyAnswered,
        _ => Refusal::NoLongerAvailable,
    }
}

/// Accepting or merging is decided on what the user saw: when the task has presented a newer
/// result since, or the PR moved under the one that was shown, nothing is accepted or merged.
fn seen_delivery_is_current(state: &alondra_domain_model::DomainState, interaction: &str) -> Result<(), Refusal> {
    let Some(interaction) = state.interactions.get(&InteractionId(interaction.to_owned())) else { return Ok(()); };
    let InteractionPayload::Delivery { targets, .. } = &interaction.payload else { return Ok(()); };
    let alondra_domain_model::Scope::Task { task_id } = &interaction.scope else { return Ok(()); };
    if state.tasks.get(task_id).and_then(|task| task.final_presentation.as_ref()).is_some_and(|current| *current != interaction.id) {
        return Err(Refusal::NewerResult);
    }
    for target in targets {
        if let alondra_domain_model::DeliveryTarget::PullRequest { pr_id, head } = target
            && let Some(pr) = state.pull_requests.get(pr_id)
            && pr.head != *head
        {
            return Err(Refusal::StaleHead { number: pr.number });
        }
    }
    Ok(())
}

/// The delivery an action about `interaction` is for: its task's current final one.
fn current_delivery<'a>(
    state: &'a alondra_domain_model::DomainState,
    interaction: &'a alondra_domain_model::Interaction,
) -> &'a alondra_domain_model::Interaction {
    let alondra_domain_model::Scope::Task { task_id } = &interaction.scope else { return interaction; };
    if !matches!(interaction.payload, InteractionPayload::Delivery { .. }) { return interaction; }
    state.tasks.get(task_id)
        .and_then(|task| task.final_presentation.as_ref())
        .and_then(|id| state.interactions.get(id))
        .filter(|current| matches!(current.payload, InteractionPayload::Delivery { .. }))
        .unwrap_or(interaction)
}

/// What "Close without merging" settled before the task is cancelled.
#[derive(Debug)]
struct Closing {
    pr: alondra_domain_model::PullRequest,
    task_id: TaskId,
    was_open: bool,
    /// Nobody has read yet which pull request this is: the task is cancelled with the close
    /// pending, and Alondra closes it on GitHub as soon as a read says which one it is.
    deferred: bool,
}

/// Asks the engine to find `pr` again by its locator: its address answered with another pull request.
fn look_for_by_locator(api: &alondra_engine_ports::domain_api::DomainApi, domain: &dyn alondra_engine_ports::Runtime, pr: &alondra_domain_model::PullRequest) {
    let command = Command::ObservePrAddress { pr_id: pr.id.clone(), read: alondra_domain_model::PrRead::Address { repository: pr.repository.clone() },
        read_started_at: alondra_engine_ports::github::read_start(), verdict: alondra_domain_model::PrAddressVerdict::NamesAnotherPr };
    if let Err(error) = api.runtime.execute_system(domain, command) {
        log!("could not ask for {}#{} by its locator: {error}", pr.repository, pr.number);
    }
}

/// "Close without merging" on GitHub, before Alondra records it: the PR its card names, whether
/// it was still open there, and its task. A copy that joined another record, a removed PR or one
/// Alondra cannot check is refused without reaching GitHub. A PR nobody has read yet is accepted
/// when it is the only one its task has open, and closed once a read says which one it is.
/// `looks_elsewhere` runs when GitHub answers that the address is another pull request now.
async fn close_on_github(state: &alondra_domain_model::DomainState, github: &dyn crate::client_routes::Github, subject: &str, lang: Lang,
    looks_elsewhere: &dyn Fn(&alondra_domain_model::PullRequest)) -> Result<Closing, Value> {
    let Some(pr) = closed_pr(state, subject) else { return Err(refused_value(&Refusal::NoLongerAvailable, lang)); };
    if let Err(error) = state.tracked_pr(&pr.id) {
        return Err(domain_refusal_value(&error, lang));
    }
    if pr.identity.is_unresolvable() {
        return Err(refused_value(&Refusal::PrUncheckable, lang));
    }
    let Some(task) = state.tasks.get(&pr.task_id).filter(|task| !task.over()) else {
        return Err(refused_value(&Refusal::TaskNotActive, lang));
    };
    let number = pr.number;
    let mut was_open = pr.state == alondra_domain_model::PrState::Open;
    let expected = match (&pr.identity, was_open) {
        (alondra_domain_model::PrIdentity::Verified { key, .. }, _) => Some(key),
        (_, true) => {
            let alone = state.open_prs(task).all(|other| other.id == pr.id) && state.merged_pr(task).is_none();
            if !alone {
                return Err(refused_value(&Refusal::PrNotCheckedYet, lang));
            }
            return Ok(Closing { pr: pr.clone(), task_id: task.id.clone(), was_open, deferred: true });
        }
        (_, false) => None,
    };
    if was_open && let Some(expected) = expected
        && let Err(detail) = github.close_pr(&pr.host, &pr.repository, number, expected, &alondra_domain_model::cancelled_pr_comment(&task.title)).await
    {
        log!("could not close PR #{number} on GitHub: {detail}");
        if let Some(limit) = detail.limit() {
            return Err(refused_value(&Refusal::GithubLimited { message: limit.message.clone(),
                resumes_at: alondra_engine_ports::github_limit::resumes_at(Some(limit.clone()), alondra_core::clock::now_millis(), lang == Lang::Es) }, lang));
        }
        if matches!(detail, alondra_engine_ports::github::GhFailure::IdentityMismatch(_)) {
            looks_elsewhere(pr);
            return Err(refused_value(&Refusal::PrNotCheckedYet, lang));
        }
        match github.pr_state(&pr.host, &pr.repository, number).await {
            Ok(alondra_domain_model::PrState::Merged) => return Err(refused_value(&Refusal::PrAlreadyMerged { number }, lang)),
            Ok(alondra_domain_model::PrState::Closed) => was_open = false,
            Ok(alondra_domain_model::PrState::Open) | Err(_) => return Err(refused_value(&Refusal::GithubUnreachable, lang)),
        }
    }
    Ok(Closing { pr: pr.clone(), task_id: task.id.clone(), was_open, deferred: false })
}

/// The PR "Close without merging" is about: the one its card names, or its delivery's.
fn closed_pr<'a>(state: &'a alondra_domain_model::DomainState, subject: &str) -> Option<&'a alondra_domain_model::PullRequest> {
    if let Some(pr) = state.pull_requests.get(&PrId(subject.to_owned())) {
        return Some(pr);
    }
    let interaction = state.interactions.get(&InteractionId(subject.to_owned()))?;
    pr_of(state, current_delivery(state, interaction))
}

fn pr_of<'a>(
    state: &'a alondra_domain_model::DomainState,
    interaction: &alondra_domain_model::Interaction,
) -> Option<&'a alondra_domain_model::PullRequest> {
    let InteractionPayload::Delivery { targets, .. } = &interaction.payload else { return None; };
    let prs: Vec<&alondra_domain_model::PullRequest> = targets.iter().filter_map(|target| match target {
        alondra_domain_model::DeliveryTarget::PullRequest { pr_id, .. } => state.pull_requests.get(pr_id),
        _ => None,
    }).collect();
    prs.iter().find(|pr| pr.state == alondra_domain_model::PrState::Open).or(prs.first()).copied()
}

/// Changes and replies belong to the task's current delivery, so they are judged against that
/// delivery's own revision, and the requested changes a card sends against their task, which moved
/// when they were asked for; accepting and merging keep the revision of the card they came from.
fn expected_revision(state: &alondra_domain_model::DomainState, command: &Command, action: &ActionId) -> Revision {
    let floor = match command {
        Command::SubmitFeedback { presentation_id, .. } => state.interactions.get(presentation_id).map(|interaction| interaction.revision),
        Command::SendRequestedChanges { task_id, .. } => state.tasks.get(task_id).map(|task| task.revision),
        _ => None,
    }
    .unwrap_or(0);
    (action.revision as Revision).max(floor as Revision)
}

fn map_merge(
    state: &alondra_domain_model::DomainState,
    action: &ActionId,
    request: &ActionRequest,
    lang: Lang,
) -> Result<(Command, String), Refusal> {
    let gone = Refusal::NoLongerAvailable;
    let presented = if state.pull_requests.contains_key(&alondra_domain_model::PrId(action.subject.clone())) {
        action.extra.as_deref().and_then(|extra| extra.split_once('-')).map(|(_, presentation)| presentation.to_owned())
    } else {
        Some(action.subject.clone())
    };
    let interaction = presented
        .and_then(|id| state.interactions.get(&InteractionId(id)))
        .ok_or_else(|| gone.clone())?;
    seen_delivery_is_current(state, &interaction.id.0)?;
    let pr = state.pull_requests.get(&alondra_domain_model::PrId(action.subject.clone())).or(pr_of(state, interaction)).ok_or_else(|| gone.clone())?;
    let InteractionPayload::Delivery { targets, .. } = &interaction.payload else { return Err(gone); };
    let head = targets.iter().find_map(|target| match target {
        alondra_domain_model::DeliveryTarget::PullRequest { pr_id, head } if *pr_id == pr.id => Some(head.clone()),
        _ => None,
    }).ok_or(Refusal::NoLongerAvailable)?;
    if pr.head != head { return Err(Refusal::StaleHead { number: pr.number }); }
    if pr.state != alondra_domain_model::PrState::Open { return Err(Refusal::PrClosed { number: pr.number }); }
    let (discarding, option) = discarding_edit(request.option_id.as_deref());
    let (dropping, chosen) = match option {
        Some("drop") => (true, None),
        Some("drop_merge") => (true, Some("merge")),
        Some("drop_squash") => (true, Some("squash")),
        Some("drop_rebase") => (true, Some("rebase")),
        option => (false, option),
    };
    let method = match (chosen.filter(|id| !id.is_empty()), pr.allowed_methods.as_slice()) {
        (Some("merge"), _) => MergeMethod::Merge,
        (Some("squash"), _) => MergeMethod::Squash,
        (Some("rebase"), _) => MergeMethod::Rebase,
        (None, [only]) => *only,
        _ => return Err(Refusal::NoMethodChosen { number: pr.number }),
    };
    if !pr.allowed_methods.contains(&method) {
        return Err(Refusal::MethodNotAllowed { method, allowed: pr.allowed_methods.clone() });
    }
    // A merge already in flight at GitHub cannot be pressed again: say so. One still waiting for its
    // checks is not: pressing again makes the merger look at the PR right now.
    let merging = state.merge_authorizations.values().any(|a| a.stands() && a.pr_id == pr.id && a.head == head
        && a.method == method && a.presentation_id == interaction.id
        && matches!(a.attempt, alondra_domain_model::MergeAttemptState::Claimed
            | alondra_domain_model::MergeAttemptState::Uncertain));
    if merging { return Err(Refusal::MergeInProgress { number: pr.number }); }
    let stamp = if lang == Lang::Es { "Haciendo merge…" } else { "Merging…" };
    let merge = Command::AuthorizeMerge {
        authorization_id: AuthorizationId(format!("auth-{}", request.command_id)),
        presentation_id: interaction.id.clone(), pr_id: pr.id.clone(),
        expected_head: head, method,
        despite_pending_message: action.extra.as_deref().is_some_and(|extra| extra.starts_with(alondra_view_model::action_id::MERGE_ANYWAY)),
    };
    Ok((taking(merge, dropping, discarding), stamp.to_owned()))
}

const ANSWER_STAMP_LIMIT: usize = 60;

fn map_action(
    state: &alondra_domain_model::DomainState,
    action: &ActionId,
    request: &ActionRequest,
    attachments: &[alondra_domain_model::AttachmentRef],
    lang: Lang,
) -> Option<(Command, String)> {
    let stamp = |en: &str, es: &str| if lang == Lang::Es { es } else { en }.to_owned();
    let answered_with = |text: &str| format!("{} · {}", stamp("You answered", "Respondiste"), alondra_domain_model::clip(text, ANSWER_STAMP_LIMIT));
    match action.verb {
        Verb::Ans => {
            let interaction = state.interactions.get(&InteractionId(action.subject.clone()))?;
            let (InteractionPayload::Question { options, answer: None } | InteractionPayload::ActionRequest { options, answer: None }) = &interaction.payload else { return None; };
            let option_id = request.option_id.clone().unwrap_or_default();
            let mut inputs = std::collections::BTreeMap::new();
            let option = options.iter().find(|option| option.id == option_id);
            if option_id.is_empty() {
                if request.input.content.is_some() { return None; }
                let text = request.input.text.as_ref()?.trim();
                if text.is_empty() { return None; }
                inputs.insert("text".into(), alondra_domain_model::InputValue::Text(text.into()));
            } else {
                option?;
                if let Some(text) = request.input.text.as_deref().map(str::trim).filter(|text| !text.is_empty()) {
                    inputs.insert(ANSWER_TEXT.into(), alondra_domain_model::InputValue::Text(text.into()));
                }
                if let Some(content) = &request.input.content {
                    inputs.insert(ANSWER_CONTENT.into(), alondra_domain_model::InputValue::Form(content.clone()));
                }
            }
            Some((Command::AnswerQuestion {
                interaction_id: interaction.id.clone(), option_id,
                inputs, attachments: attachments.to_vec(),
            }, match option {
                Some(option) => format!("{} · {}", stamp("Answered", "Respondida"),
                    crate::screens::get().answer_label(state, interaction, option, lang)),
                None => answered_with(request.input.text.as_deref().unwrap_or_default()),
            }))
        }
        Verb::Ctx => {
            let interaction = state.interactions.get(&InteractionId(action.subject.clone()))?;
            let (InteractionPayload::Question { answer: None, .. } | InteractionPayload::ActionRequest { answer: None, .. }) = &interaction.payload else { return None; };
            if state.holds.contains_key(&interaction.id) { return None; }
            let note = request.input.text.as_deref().unwrap_or_default().trim();
            let inputs = std::collections::BTreeMap::from([("text".to_owned(), alondra_domain_model::InputValue::Text(context_request(note)))]);
            Some((Command::AnswerQuestion { interaction_id: interaction.id.clone(), option_id: String::new(),
                inputs, attachments: vec![] }, stamp("Context requested", "Contexto solicitado")))
        }
        Verb::Reply => {
            let interaction = state.interactions.get(&InteractionId(action.subject.clone()))?;
            if let InteractionPayload::Question { answer: None, .. } | InteractionPayload::ActionRequest { answer: None, .. } = &interaction.payload {
                let option_id = match state.holds.get(&interaction.id) {
                    Some(Hold::Permission) => Hold::DENY,
                    Some(Hold::Plan) => Hold::REQUEST_CHANGES,
                    Some(Hold::Elicitation) => Hold::ACCEPT,
                    Some(Hold::Question) | None => "",
                };
                let text = request.input.text.as_deref().unwrap_or_default().trim();
                if text.is_empty() && (attachments.is_empty() || !option_id.is_empty()) { return None; }
                let inputs = if text.is_empty() { Default::default() } else {
                    std::collections::BTreeMap::from([(ANSWER_TEXT.to_owned(), alondra_domain_model::InputValue::Text(text.into()))])
                };
                return Some((Command::AnswerQuestion { interaction_id: interaction.id.clone(), option_id: option_id.into(),
                    inputs, attachments: attachments.to_vec() }, if text.is_empty() { stamp("You answered", "Respondiste") } else { answered_with(text) }));
            }
            let interaction = current_delivery(state, interaction);
            let InteractionPayload::Delivery { targets, .. } = &interaction.payload else { return None; };
            let comments: Vec<_> = request.input.comments.iter()
                .map(|comment| (comment.anchor.clone(), comment.text.clone(), comment.quote.clone())).collect();
            let text = alondra_view_model::review_export::text_with_quotes(&comments, request.input.text.as_deref().unwrap_or_default());
            if text.trim().is_empty() { return None; }
            Some((Command::SubmitFeedback { presentation_id: interaction.id.clone(), targets: targets.clone(),
                body: text, attachments: attachments.to_vec(), instruction: Instruction::Reply, merge_failure: None },
                stamp("Reply sent", "Respuesta enviada")))
        }
        Verb::AskPr | Verb::Conflicts => {
            let pr = state.pull_requests.get(&alondra_domain_model::PrId(action.subject.clone()))?;
            let presentation = pr_presentation(state, pr)?;
            let InteractionPayload::Delivery { .. } = &presentation.payload else { return None; };
            let (body, attachments, instruction, stamp) = if action.verb == Verb::AskPr {
                let text = request.input.text.as_deref().unwrap_or_default().trim();
                if text.is_empty() { return None; }
                (text.to_owned(), attachments.to_vec(), Instruction::Question, stamp("Question sent", "Pregunta enviada"))
            } else {
                (alondra_engine_ports::outbox::conflicts_text(&alondra_core::config::user_name(), pr, state.branch_update), vec![],
                    Instruction::Conflicts, stamp("Conflicts requested", "Conflictos comunicados"))
            };
            Some((Command::SubmitFeedback { presentation_id: presentation.id.clone(),
                targets: vec![alondra_domain_model::DeliveryTarget::PullRequest { pr_id: pr.id.clone(), head: pr.head.clone() }],
                body, attachments, instruction, merge_failure: None }, stamp))
        }
        Verb::Retake => {
            let interaction = state.interactions.get(&InteractionId(action.subject.clone()))?;
            let reopened = state.interactions.get(&InteractionId(request.option_id.clone().filter(|id| !id.is_empty())?))?;
            if state.group_members(interaction).iter().all(|member| member.id != reopened.id) {
                return None;
            }
            Some((Command::ReopenAnswer { interaction_id: reopened.id.clone() }, stamp("Question reopened", "Pregunta reabierta")))
        }
        Verb::Clarify => {
            let interaction = state.interactions.get(&InteractionId(action.subject.clone()))?;
            let reason = match request.option_id.as_deref().filter(|id| !id.is_empty()) {
                Some(name) => alondra_view_model::action_id::clarification_reason(name)?,
                None => alondra_domain_model::ClarificationReason::Unclear,
            };
            let text = request.input.text.as_deref().map(str::trim).filter(|text| !text.is_empty()).map(str::to_owned);
            Some((Command::RequestClarification { interaction_id: interaction.id.clone(), reason, text },
                stamp("Clarification requested", "Aclaración solicitada")))
        }
        Verb::Read => {
            let interaction = state.interactions.get(&InteractionId(action.subject.clone()))?;
            Some((Command::MarkRead { interaction_id: interaction.id.clone() }, stamp("Marked as read", "Marcada como leída")))
        }
        Verb::Accept => {
            let interaction = state.interactions.get(&InteractionId(action.subject.clone()))?;
            let (take, stamp) = if held_plan(state, interaction) && matches!(interaction.payload, InteractionPayload::Question { answer: None, .. }) {
                (Command::AnswerQuestion { interaction_id: interaction.id.clone(), option_id: Hold::APPROVE.into(),
                    inputs: Default::default(), attachments: vec![] }, stamp("Approved", "Aprobado"))
            } else {
                let InteractionPayload::Delivery { targets, acceptance, .. } = &interaction.payload else { return None; };
                if acceptance.as_ref().is_some_and(|acceptance| acceptance.valid) { return None; }
                if interaction.card.plan.is_some() {
                    let choice = alondra_view_model::action_id::plan_choice(action.extra.as_deref()?)?;
                    (Command::DecideProposedPlan { presentation_id: interaction.id.clone(), targets: targets.clone(), choice },
                        stamp("Approved", "Aprobado"))
                } else {
                    let done = if only_text(targets) { stamp("Seen", "Visto") } else { stamp("Accepted", "Aceptada") };
                    (Command::AcceptDelivery { presentation_id: interaction.id.clone(), targets: targets.clone() }, done)
                }
            };
            let (discarding, option) = discarding_edit(request.option_id.as_deref());
            Some((taking(take, option == Some(DROP), discarding), stamp))
        }
        Verb::Changes => {
            let (interaction, pr_head) = if state.pull_requests.contains_key(&alondra_domain_model::PrId(action.subject.clone())) {
                let pr = state.pull_requests.get(&alondra_domain_model::PrId(action.subject.clone()))?;
                (pr_presentation(state, pr)?, Some(pr.head.clone()))
            } else {
                (current_delivery(state, state.interactions.get(&InteractionId(action.subject.clone()))?), None)
            };
            let comments: Vec<_> = request.input.comments.iter()
                .map(|comment| (comment.anchor.clone(), comment.text.clone(), comment.quote.clone())).collect();
            let body = alondra_view_model::review_export::text_with_quotes(&comments, request.input.text.as_deref().unwrap_or_default());
            if body.trim().is_empty() && request.input.comments.is_empty() { return None; }
            let body = match state.interactions.get(&InteractionId(action.subject.clone())).and_then(|read| older_version(state, read, interaction)) {
                Some(note) => format!("{note}\n\n{body}"),
                None => body,
            };
            if let InteractionPayload::Question { answer: None, .. } | InteractionPayload::ActionRequest { answer: None, .. } = &interaction.payload {
                let option_id = if held_plan(state, interaction) {
                    Hold::REQUEST_CHANGES.to_owned()
                } else if matches!(interaction.subject, Some(alondra_domain_model::InteractionSubject::DocumentReview { .. })) {
                    String::new()
                } else {
                    return None;
                };
                let inputs = std::collections::BTreeMap::from([(Hold::NOTE.to_owned(), alondra_domain_model::InputValue::Text(body))]);
                return Some((Command::AnswerQuestion { interaction_id: interaction.id.clone(), option_id,
                    inputs, attachments: attachments.to_vec() }, stamp("Changes requested", "Cambios solicitados")));
            }
            let InteractionPayload::Delivery { targets, .. } = &interaction.payload else { return None; };
            let submitted = if let Some(head) = pr_head {
                let target = alondra_domain_model::DeliveryTarget::PullRequest { pr_id: action.subject.clone().into(), head };
                if !targets.contains(&target) { return None; }
                vec![target]
            } else { targets.clone() };
            Some((Command::SubmitFeedback { presentation_id: interaction.id.clone(), targets: submitted, body,
                attachments: attachments.to_vec(), instruction: Instruction::Changes, merge_failure: None }, stamp("Changes requested", "Cambios solicitados")))
        }
        Verb::Withdraw => {
            if !state.requests.get(&alondra_domain_model::RequestId(action.subject.clone()))?.closed {
                Some((Command::CloseRequest { covered_by: vec![], outcome: None, request_id: action.subject.clone().into(), answer: None, withdrawn: true, title: None, headline: None, folded_into: None }, stamp("Withdrawn", "Retirada")))
            } else { None }
        }
        Verb::SetPriority => {
            let task = state.tasks.get(&TaskId(action.subject.clone())).filter(|task| !task.over())?;
            let priority = match request.option_id.as_deref()? {
                "high" => alondra_domain_model::TaskPriority::High,
                "normal" => alondra_domain_model::TaskPriority::Normal,
                "low" => alondra_domain_model::TaskPriority::Low,
                _ => return None,
            };
            Some((Command::SetPriority { task_id: task.id.clone(), priority }, stamp("Priority changed", "Prioridad cambiada")))
        }
        Verb::SetMergeMethod => {
            let method = MergeMethod::parse(request.option_id.as_deref()?)?;
            Some((Command::SetMergeMethod { method }, stamp("Merge method changed", "Modo de merge cambiado")))
        }
        Verb::SetBranchUpdate => {
            let update = alondra_domain_model::BranchUpdate::parse(request.option_id.as_deref()?)?;
            Some((Command::SetBranchUpdate { update }, stamp("Branch update changed", "Modo de actualizar la rama cambiado")))
        }
        Verb::DetachPr => {
            let pr = state.pull_requests.get(&PrId(action.subject.clone()))?;
            Some((Command::DetachPr { pr_id: pr.id.clone(), at: alondra_core::now_millis() }, stamp("Removed", "Quitado")))
        }
        Verb::Cancel => {
            let task = state.tasks.get(&TaskId(action.subject.clone()))?;
            Some((Command::CancelTask { task_id: task.id.clone(), reason: None }, stamp("Cancelled", "Cancelada")))
        }
        Verb::Reopen => {
            let task = state.tasks.get(&TaskId(action.subject.clone()))?;
            Some((Command::ReopenTask { task_id: task.id.clone() }, stamp("Reopened", "Reabierta")))
        }
        Verb::ClearCompleted if action.subject == "view" => {
            Some((Command::ClearCompleted { seen: action.revision }, stamp("Completed cleared", "Completadas limpiadas")))
        }
        Verb::RevokeGrant => {
            let task = state.tasks.get(&TaskId(action.subject.clone()))?;
            let card = InteractionId(action.extra.clone()?);
            task.allowed.contains_key(&card).then(|| (Command::RevokeTaskGrant { task_id: task.id.clone(), card }, stamp("Revoked", "Revocado")))
        }
        _ => None,
    }
}

/// Resolve conflicts is Alondra's own request, whether the user tapped it or Alondra noticed:
/// one per PR head, so a second one for the same head changes nothing.
pub(crate) fn conflicts_command_id(pr: &alondra_domain_model::PullRequest) -> CommandId {
    CommandId(format!("conflicts-{}-{}", pr.slug(), pr.head))
}

pub(crate) use alondra_view_model::pr_presentation;

fn held_plan(state: &alondra_domain_model::DomainState, interaction: &alondra_domain_model::Interaction) -> bool {
    state.holds.get(&interaction.id) == Some(&Hold::Plan)
}

/// "Request changes" from a card whose PR got new commits since: ask before sending, with the same
/// action pointed at the new head. Merging never asks: it is refused when what was shown is stale.
fn changed_pr_head(
    state: &alondra_domain_model::DomainState,
    action: &ActionId,
    lang: Lang,
) -> Option<Value> {
    if action.verb != Verb::Changes { return None; }
    let pr_id = alondra_domain_model::PrId(action.subject.clone());
    let old_prefix = action.extra.as_deref()?;
    let pr = state.pull_requests.get(&pr_id)?;
    let new_prefix = head_prefix(&pr.head);
    if old_prefix == new_prefix { return None; }
    let fresh = ActionId::new(Verb::Changes, pr_id.0.clone(), state.revision, Some(new_prefix.to_owned())).ok()?.to_string();
    Some(json!({
        "protocol":VIEWS_PROTOCOL,
        "outcome":"changed",
        "message":if lang == Lang::Es { format!("La PR #{} tiene commits nuevos", pr.number) } else { format!("PR #{} has new commits", pr.number) },
        "confirm":{"action_id":fresh,"button":if lang == Lang::Es {"Enviar igualmente"} else {"Send anyway"}}
    }))
}

/// Feedback written on a document delivery the node has since presented again with a newer
/// revision says which version it was written on.
fn older_version(state: &alondra_domain_model::DomainState, read: &alondra_domain_model::Interaction,
    current: &alondra_domain_model::Interaction) -> Option<String> {
    if read.id == current.id { return None; }
    let revisions = |interaction: &alondra_domain_model::Interaction| match &interaction.payload {
        InteractionPayload::Delivery { targets, .. } => targets.iter().filter_map(|target| match target {
            alondra_domain_model::DeliveryTarget::DocumentRevision { document_id, revision_id } => Some((document_id.clone(), revision_id.clone())),
            _ => None,
        }).collect::<Vec<_>>(),
        _ => vec![],
    };
    let now = revisions(current);
    let (document, read_revision) = revisions(read).into_iter()
        .find(|(document, revision)| now.iter().any(|(other, newer)| other == document && newer != revision))?;
    let (_, newer) = now.iter().find(|(other, _)| *other == document)?;
    let number = |revision| state.document_revisions.get(revision).map_or(0, |revision: &alondra_domain_model::DocumentRevision| revision.number);
    let title = state.documents.get(&document).map_or_else(|| document.0.clone(), |document| document.title.clone());
    Some(format!("These comments are on version {} of “{title}”, which the user was reading; you have since presented version {}.",
        number(&read_revision), number(newer)))
}

/// Comments on a document review whose card its node replaced, usually to ask about a newer
/// revision, are offered to that newer review instead of being lost.
fn newer_document_review(state: &alondra_domain_model::DomainState, action: &ActionId, lang: Lang) -> Option<Value> {
    use alondra_domain_model::InteractionSubject;
    if action.verb != Verb::Changes { return None; }
    let read = state.interactions.get(&InteractionId(action.subject.clone()))?;
    let Some(InteractionSubject::DocumentReview { document_id, revision_id: read_revision }) = &read.subject else { return None; };
    let open = |interaction: &alondra_domain_model::Interaction| !interaction.withdrawn
        && matches!(interaction.payload, InteractionPayload::Question { answer: None, .. } | InteractionPayload::ActionRequest { answer: None, .. });
    if open(read) { return None; }
    let newer = state.interactions.values()
        .filter(|candidate| candidate.id != read.id && candidate.scope == read.scope && open(candidate))
        .filter(|candidate| matches!(&candidate.subject, Some(InteractionSubject::DocumentReview { document_id: other, .. }) if other == document_id))
        .max_by_key(|candidate| candidate.order)?;
    let fresh = ActionId::new(Verb::Changes, newer.id.0.clone(), newer.revision, None).ok()?.to_string();
    let title = state.documents.get(document_id).map_or_else(|| document_id.0.clone(), |document| document.title.clone());
    let number = |revision: &alondra_domain_model::DocumentRevisionId| state.document_revisions.get(revision).map_or(0, |revision| revision.number);
    let newer_revision = match &newer.subject { Some(InteractionSubject::DocumentReview { revision_id, .. }) => number(revision_id), _ => 0 };
    let read_revision = number(read_revision);
    let (message, detail, button) = match (lang, newer_revision == read_revision) {
        (Lang::Es, false) => (format!("«{title}» tiene una versión nueva"),
            format!("Mientras comentabas, el nodo pidió revisar la versión {newer_revision}; tú leías la {read_revision}. Tus comentarios siguen sin enviar."),
            "Enviarlos a la versión nueva"),
        (Lang::Es, true) => (format!("La revisión de «{title}» cambió"),
            "Mientras comentabas, el nodo cambió su petición de revisión. Tus comentarios siguen sin enviar.".to_owned(),
            "Enviarlos a la petición nueva"),
        (_, false) => (format!("“{title}” has a new version"),
            format!("While you commented, the node asked for a review of version {newer_revision}; you were reading version {read_revision}. Your comments are not sent yet."),
            "Send them to the new version"),
        (_, true) => (format!("The review of “{title}” changed"),
            "While you commented, the node changed its review request. Your comments are not sent yet.".to_owned(),
            "Send them to the new request"),
    };
    Some(json!({
        "protocol":VIEWS_PROTOCOL,
        "outcome":"changed",
        "message":message,
        "detail":detail,
        "confirm":{"action_id":fresh,"button":button}
    }))
}

fn context_request(note: &str) -> String {
    let detail = if note.is_empty() { String::new() } else { format!(" [What is missing: {note}]") };
    format!("I need more context before deciding.{detail} Explain what is at stake, the options with their consequences and your recommendation, and ask again.")
}

fn no_longer_available(lang: Lang, message: &str) -> Value {
    json!({"protocol":VIEWS_PROTOCOL,"outcome":"no_longer_available","message":localize(lang, message)})
}

/// A refusal worded for the user. Clients still reading the old `outcome` see the same kinds as
/// before; the sentence is the catalog's, in the user's language.
/// The change a Settings button of the accounts makes, from its verb, the account it names and
/// the option chosen.
fn account_change(action: &ActionId, option: Option<&str>, text: Option<&str>) -> Option<alondra_core::accounts::AccountChange> {
    use alondra_core::accounts::{AccountChange, AccountId, Policy};
    if action.verb == Verb::AccountMoves {
        let on = match option? {
            "on" => true,
            "off" => false,
            _ => return None,
        };
        return Some(AccountChange::SetMoveWhenExhausted { on });
    }
    if action.verb == Verb::AccountPolicy {
        let policy = match option? {
            "margin" => Policy::Margin,
            "chain" => Policy::Chain,
            _ => return None,
        };
        return Some(AccountChange::SetPolicy { policy });
    }
    let account = AccountId::parse(&action.subject).ok()?;
    Some(match action.verb {
        Verb::AccountRename => AccountChange::Rename { account, name: text?.trim().into() },
        Verb::AccountEnable => AccountChange::Enable { account },
        Verb::AccountDisable => AccountChange::Disable { account },
        Verb::AccountRemove => AccountChange::Remove { account },
        Verb::AccountUp => AccountChange::MoveUp { account },
        Verb::AccountDown => AccountChange::MoveDown { account },
        Verb::AccountWeight => AccountChange::SetWeight { account, weight: match option? {
            "auto" => None,
            weight => Some(weight.parse().ok()?),
        } },
        _ => return None,
    })
}

fn refused_value(refusal: &Refusal, lang: Lang) -> Value {
    let gone = matches!(refusal, Refusal::NoLongerAvailable | Refusal::AlreadyAnswered | Refusal::TaskNotActive
        | Refusal::Withdrawn | Refusal::Changed | Refusal::NewerResult | Refusal::PrClosed { .. });
    json!({"protocol":VIEWS_PROTOCOL,"outcome":if gone {"no_longer_available"} else {"rejected"},
        "message":refusal_text(refusal, lang),"result":Outcome::refused(refusal, lang)})
}

fn device_not_approved_value(lang: Lang) -> Value {
    let mut value = refused_value(&Refusal::DeviceNotApproved, lang);
    value["code"] = json!("forbidden");
    value
}

fn node_unreachable_value(state: &alondra_domain_model::DomainState, agent: &alondra_domain_model::AgentId, lang: Lang) -> Value {
    let node = state.tasks.values().find(|task| task.agent_id.as_ref() == Some(agent) && !task.archived).map(|task| task.title.clone())
        .or_else(|| state.agents.get(agent).map(|agent| agent.name.clone()))
        .unwrap_or_else(|| agent.0.chars().take(8).collect());
    let mut value = refused_value(&Refusal::NodeUnreachable { node }, lang);
    value["code"] = json!("session_unreachable");
    value
}

/// A node that is not connected, when a message to it says so.
fn unreachable_reply(
    state: &alondra_domain_model::DomainState,
    agent: &alondra_domain_model::AgentId,
    reply: &Value,
    lang: Lang,
) -> Option<Value> {
    (reply["body"]["code"] == "session_unreachable").then(|| node_unreachable_value(state, agent, lang))
}

pub(super) fn domain_refusal_value(error: &DomainError, lang: Lang) -> Value {
    let mut value = refused_value(&error.why(), lang);
    if value["outcome"] == "rejected" {
        value["code"] = json!(error.code);
    }
    value
}

/// A delivery the user only reads: no pull request to merge and no document to approve.
fn only_text(targets: &[alondra_domain_model::DeliveryTarget]) -> bool {
    targets.iter().all(|target| matches!(target, alondra_domain_model::DeliveryTarget::Text { .. }))
}

/// What an accept verb is accepting, read before the action changes the card.
#[derive(Clone, Copy, PartialEq)]
enum Accepted {
    Plan,
    Document,
    Result,
    Report,
    ProposedPlan,
}

impl Accepted {
    fn of(state: &alondra_domain_model::DomainState, action: &ActionId) -> Self {
        let Some(interaction) = state.interactions.get(&InteractionId(action.subject.clone())) else { return Self::Result; };
        if held_plan(state, interaction) {
            return Self::Plan;
        }
        if interaction.card.plan.is_some() {
            return Self::ProposedPlan;
        }
        match &interaction.payload {
            InteractionPayload::Delivery { targets, .. } if only_text(targets) => Self::Report,
            InteractionPayload::Delivery { targets, .. } if !targets.is_empty()
                && targets.iter().all(|target| matches!(target, alondra_domain_model::DeliveryTarget::DocumentRevision { .. })) => Self::Document,
            InteractionPayload::Question { .. } if matches!(interaction.subject, Some(alondra_domain_model::InteractionSubject::DocumentReview { .. })) => Self::Document,
            _ => Self::Result,
        }
    }
}

/// What the user is told an applied action did.
fn applied_outcome(verb: Verb, lang: Lang, stamp: &str, accepted: Accepted) -> Outcome {
    let es = lang == Lang::Es;
    let verb = if matches!(verb, Verb::Merge | Verb::Accept) && stamp == changes_stamp(lang) { Verb::Changes } else { verb };
    let say = |en: &str, es_text: &str| if es { es_text } else { en }.to_owned();
    match verb {
        Verb::Merge => Outcome::started(
            say("The PR is merging", "Se está haciendo merge de la PR"),
            Some(say("You'll see it finished in its task when GitHub confirms.", "La verás terminada en su tarea cuando GitHub lo confirme.")),
        ),
        Verb::CloseUnmerged => Outcome::done(say("PR closed without merging. The task is cancelled.", "PR cerrada sin hacer merge. La tarea está cancelada.")),
        Verb::DetachPr => Outcome::done(say("Removed from Alondra. The pull request stays as it is on GitHub.", "Quitado de Alondra. El PR sigue como estaba en GitHub.")),
        Verb::Accept => Outcome::done(match accepted {
            Accepted::Plan => say("Plan approved.", "Plan aprobado."),
            Accepted::Document => say("Document accepted.", "Documento aceptado."),
            Accepted::Result => say("Result accepted.", "Resultado aceptado."),
            Accepted::Report => say("Marked as seen.", "Marcado como visto."),
            Accepted::ProposedPlan => say("Plan approved: Alondra creates the tasks that build it.", "Plan aprobado: Alondra crea las tareas que lo construyen."),
        }),
        Verb::Changes if accepted == Accepted::Document => Outcome::done(say("Changes sent to its node. The document comes back with its next version.", "Cambios enviados a su nodo. El documento volverá con su próxima versión.")),
        Verb::Changes => Outcome::done(say("Changes sent. The card comes back when it is presented again.", "Cambios enviados. La tarjeta volverá cuando se presente de nuevo.")),
        Verb::Ans if stamp.contains(" · ") => Outcome::done(stamp.to_owned()),
        Verb::Ans => Outcome::done(say("Answer sent.", "Respuesta enviada.")),
        Verb::Ctx | Verb::Clarify => Outcome::done(say("Clarification asked. Its new card replaces this one.", "Aclaración pedida. Su nueva tarjeta sustituirá a esta.")),
        Verb::Retake => Outcome::done(say("Question reopened: answer it again.", "Pregunta reabierta: respóndela de nuevo.")),
        Verb::Read => Outcome::done(say("Marked as read.", "Marcada como leída.")),
        Verb::Reply => Outcome::done(say("Reply sent.", "Respuesta enviada.")),
        Verb::Conflicts => Outcome::done(say("Asked its node to resolve the conflicts.", "Pedido a su nodo que resuelva los conflictos.")),
        Verb::ClearCompleted => Outcome::done(say("Completed cleared.", "Completadas limpiadas.")),
        Verb::RevokeGrant => Outcome::done(say("Revoked: the next time the node needs it, it asks again.", "Revocado: la próxima vez que el nodo lo necesite, volverá a preguntar.")),
        Verb::SchedRun => Outcome::started(say("Run started: its task appears in Tasks.", "Ejecución iniciada: su tarea aparece en Tareas."), None),
        Verb::SchedToggle => Outcome::done(say("Scheduled task updated.", "Tarea programada actualizada.")),
        Verb::SchedDelete => Outcome::done(say("Scheduled task deleted.", "Tarea programada eliminada.")),
        Verb::SchedSave => Outcome::done(say("Scheduled task saved.", "Tarea programada guardada.")),
        Verb::Pause => Outcome::done(say("Paused. Alondra does not resume it by itself: only you do.", "En pausa. Alondra no la reanuda sola: solo tú.")),
        Verb::Resume => Outcome::done(say("Resumes as soon as a slot is free.", "Se reanuda en cuanto haya hueco.")),
        Verb::SetLimit => Outcome::done(say("Limit changed: it counts from now on.", "Límite cambiado: cuenta desde ahora.")),
        Verb::RemoveRule => Outcome::done(say("Removed: the next call of that command asks again.", "Quitado: la próxima llamada de ese comando vuelve a preguntar.")),
        Verb::SetPriority => Outcome::done(say("Priority changed. The queue follows it now.", "Prioridad cambiada. La cola ya la sigue.")),
        Verb::SetMergeMethod => Outcome::done(say("Merge method changed: PRs merge this way from now on.",
            "Modo de merge cambiado: las PR se mergean así desde ahora.")),
        Verb::SetBranchUpdate => Outcome::done(say("Branch update changed: nodes bring main into their PR's branch this way from now on.",
            "Modo de actualizar la rama cambiado: los nodos traen main a la rama de su PR así desde ahora.")),
        _ => Outcome::done(stamp.to_owned()),
    }
}

/// Adds the typed `result` beside the fields the first clients read.
fn with_result(mut reply: Value, lang: Lang, action: Option<&ActionId>, accepted: Accepted) -> Value {
    if reply.get("result").is_some() {
        return reply;
    }
    let outcome = match reply["outcome"].as_str() {
        Some("applied") => {
            let verb = action.map_or(Verb::Msg, |action| action.verb);
            let stamp = reply["stamp"].as_str().unwrap_or_default().to_owned();
            applied_outcome(verb, lang, &stamp, accepted)
        }
        Some("changed") => {
            let es = lang == Lang::Es;
            let title = reply["message"].as_str().unwrap_or_default().to_owned();
            let id = reply["confirm"]["action_id"].as_str().unwrap_or_default().to_owned();
            let label = reply["confirm"]["button"].as_str().unwrap_or_default();
            let detail = reply["detail"].as_str().map(str::to_owned).unwrap_or_else(|| if es {
                "Revisaste una versión anterior. Envíalo igualmente o abre la PR para ver qué cambió."
            } else {
                "You reviewed an older version. Send anyway, or open the PR to see what changed."
            }.to_owned());
            Outcome::changed(title, detail, alondra_view_model::send_anyway(id, label))
        }
        _ => {
            let message = reply["message"].as_str().unwrap_or_default().to_owned();
            let kind = if reply["code"].as_str().is_some_and(|code| matches!(code, "storage_unavailable" | "external_read_failed" | "github_unavailable")) {
                OutcomeKind::Failed
            } else {
                OutcomeKind::Refused
            };
            Outcome { kind, title: message, body: None, next: None }
        }
    };
    reply["result"] = json!(outcome);
    reply
}

/// The uploads an action carries: its `attachments`, plus the ones a form names in its own
/// `attachments` field, where the TUI of earlier releases put them.
fn attached_ids(input: &ActionInput) -> Vec<String> {
    let mut ids = input.attachments.clone();
    let named = input.fields.get("attachments").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str);
    for id in named {
        if !ids.iter().any(|seen| seen == id) {
            ids.push(id.to_owned());
        }
    }
    ids
}

fn resolve_attachments(
    home: &std::path::Path,
    ids: &[String],
) -> anyhow::Result<Vec<alondra_domain_model::AttachmentRef>> {
    let plain_ids: Vec<String> = ids.iter()
        .map(|id| id.strip_prefix("att:").unwrap_or(id).to_owned())
        .collect();
    let files = crate::uploads::resolve(home, &plain_ids)
        .map_err(|error| anyhow::anyhow!(error))?;
    plain_ids.into_iter().zip(files).map(|(id, file)| {
        let path = file.stored_path.ok_or_else(|| anyhow::anyhow!("missing stored attachment"))?;
        crate::stored_files::attachment_ref(home, id, file.name, std::path::Path::new(&path))
    }).collect()
}

fn error_value(code: &str, message: &str) -> Value {
    json!({"protocol":VIEWS_PROTOCOL,"outcome":"rejected","code":code,"message":message})
}

fn error_value_lang(lang: Lang, code: &str, message: &'static str) -> Value {
    error_value(code, localize(lang, message))
}

fn rejected_field(lang: Lang, field: &str, message: &str) -> Value {
    json!({"protocol":VIEWS_PROTOCOL,"outcome":"rejected","field":field,"message":localize(lang, message)})
}

/// What a local reply's status and body mean to the client. A message the node has taken says so,
/// one told to a node of the SDK says where it stands, one waiting on a busy node says that, and a
/// node that is not connected is refused as such, not as an action that is no longer available.
fn applied(verb: Verb, lang: Lang, stamp: &str, revision: u64, status: u16, body: Value) -> Value {
    let code = body.get("code").and_then(Value::as_str);
    if (200..300).contains(&status) {
        let reaches = body.get("reaches").and_then(Value::as_str);
        let stamp = match (verb, body.get("delivery_state").and_then(Value::as_str), lang == Lang::Es) {
            (Verb::Msg | Verb::TaskMsg, Some("handed"), false) => "Message delivered",
            (Verb::Msg | Verb::TaskMsg, Some("handed"), true) => "Mensaje entregado",
            (Verb::Msg | Verb::TaskMsg, Some("dispatching"), es) if reaches.is_some() => sdk_message_stamp(reaches, es),
            (Verb::Msg | Verb::TaskMsg, Some("dispatching"), false) => "Message queued: the node is busy and takes it when its turn ends. If it does not move on, Interrupt ends the turn",
            (Verb::Msg | Verb::TaskMsg, Some("dispatching"), true) => "Mensaje en cola: el nodo está ocupado y lo recibe cuando termine su turno. Si no avanza, Interrumpir termina el turno",
            _ => stamp,
        };
        json!({"protocol":VIEWS_PROTOCOL,"outcome":"applied","stamp":stamp,"revision":revision,"detail":body})
    } else if code == Some("close_refused") {
        json!({"protocol":VIEWS_PROTOCOL,"outcome":"rejected","code":"close_refused","message":close_refusal(lang, &body)})
    } else if code == Some("message_receipt_unavailable") {
        refused_value(&Refusal::UserMessageUnavailable, lang)
    } else if verb == Verb::TaskMsg && code == Some("task_not_active") {
        refused_value(&Refusal::TaskNotActive, lang)
    } else if status == 404 || (status == 409 && !matches!(code, Some("session_unreachable" | "close_failed"))) {
        no_longer_available(lang, body.get("message").and_then(Value::as_str).unwrap_or("This action is no longer available"))
    } else {
        let message = body.get("message").and_then(Value::as_str).unwrap_or("Action was rejected");
        let code = code.unwrap_or("action_rejected");
        json!({"protocol":VIEWS_PROTOCOL,"outcome":"rejected","message":rejection_message(lang, code, message),"code":code})
    }
}

/// Where a message told to a node of the SDK stands, as the stamp says it.
fn sdk_message_stamp(reaches: Option<&str>, es: bool) -> &'static str {
    if reaches == Some("task") {
        return alondra_view_model::scheduled_message_stamp(if es { Lang::Es } else { Lang::En });
    }
    match (reaches, es) {
        (Some("turn"), false) => "Message sent: the node reads it during its current turn",
        (Some("turn"), true) => "Mensaje enviado: el nodo lo lee durante su turno actual",
        (Some("pause"), false) => "Message kept: the node gets it when you resume it",
        (Some("pause"), true) => "Mensaje guardado: el nodo lo recibe cuando lo reanudes",
        (Some("disk"), false) => "Message kept: the task waits for room on the disk and gets it as soon as there is room; you need not do anything",
        (Some("disk"), true) => "Mensaje guardado: la tarea espera sitio en disco y lo recibe en cuanto lo haya; no tienes que hacer nada",
        (Some("memory"), false) => "Message kept: the task waits for free memory and gets it as soon as there is some; you need not do anything",
        (Some("memory"), true) => "Mensaje guardado: la tarea espera memoria libre y lo recibe en cuanto la haya; no tienes que hacer nada",
        (Some("usage"), false) => "Message kept: the task waits for its account's usage limit and gets it when the limit renews; you need not do anything",
        (Some("usage"), true) => "Mensaje guardado: la tarea espera el límite de uso de su cuenta y lo recibe cuando se renueve; no tienes que hacer nada",
        (Some("provider_api"), false) => "Message kept: the task waits for its provider's API and gets it when it answers again; you need not do anything",
        (Some("provider_api"), true) => "Mensaje guardado: la tarea espera a la API de su proveedor y lo recibe cuando vuelva a responder; no tienes que hacer nada",
        (Some("slot"), false) => "Message kept: the task waits for its turn and gets it as soon as a slot frees up; you need not do anything",
        (Some("slot"), true) => "Mensaje guardado: la tarea espera su turno y lo recibe en cuanto quede un hueco libre; no tienes que hacer nada",
        (Some("update"), false) => "Message kept: the task waits for its program to be updated and gets it when the update ends; you need not do anything",
        (Some("update"), true) => "Mensaje guardado: la tarea espera a que se actualice su programa y lo recibe cuando termine; no tienes que hacer nada",
        (Some("doubt"), false) => "Message kept: the node gets it once you settle the message in doubt",
        (Some("doubt"), true) => "Mensaje guardado: el nodo lo recibe cuando resuelvas el mensaje en duda",
        (Some("start"), false) => "Message kept: the task's node reads it when it starts",
        (Some("start"), true) => "Mensaje guardado: el nodo de la tarea lo lee al arrancar",
        (Some("session"), false) => "Message kept: the node gets it when its session is back",
        (Some("session"), true) => "Mensaje guardado: el nodo lo recibe cuando vuelva su sesión",
        (_, false) => "Message sent: the node starts on it now",
        (_, true) => "Mensaje enviado: el nodo se pone con él ahora",
    }
}

/// Why a node was not closed, from the reasons the close route gives, in the user's language.
fn close_refusal(lang: Lang, body: &Value) -> String {
    let es = lang == Lang::Es;
    let reasons: Vec<String> = body.get("reasons").and_then(Value::as_array).into_iter().flatten().map(|reason| {
        let detail = reason.get("detail").and_then(Value::as_str).unwrap_or_default();
        match (reason.get("kind").and_then(Value::as_str).unwrap_or_default(), es) {
            ("busy", false) => "it is working; wait until it stops".to_owned(),
            ("busy", true) => "está trabajando; espera a que termine".to_owned(),
            ("permission", false) => "it is waiting for a permission; answer it first".to_owned(),
            ("permission", true) => "espera un permiso; respóndelo primero".to_owned(),
            ("worktree", false) => format!("its worktree has work not saved anywhere else ({detail}); commit and push it, or discard it"),
            ("worktree", true) => format!("su worktree tiene trabajo sin guardar en otro sitio ({detail}); haz commit y push, o descártalo"),
            (kind, _) => if detail.is_empty() { kind.to_owned() } else { detail.to_owned() },
        }
    }).collect();
    if es { format!("No se cerró: {}", reasons.join("; ")) } else { format!("It was not closed: {}", reasons.join("; ")) }
}

fn rejection_message(lang: Lang, code: &str, english: &str) -> String {
    let known = Refusal::for_code(code);
    if known != Refusal::NoLongerAvailable { return refusal_text(&known, lang); }
    if lang != Lang::Es { return english.to_owned(); }
    match code {
        "incompatible_protocol" => "Actualiza Alondra para completar esta acción",
        "forbidden" => "Este dispositivo ya no tiene permiso para completar la acción",
        "invalid_input" => "Revisa los datos de la acción e inténtalo de nuevo",
        "not_found" | "no_longer_available" => "Este elemento ya no está disponible",
        "conflict" | "stale_head" | "stale_revision" | "stale_epoch" | "stale_generation"
        | "acceptance_stale" => "El elemento ha cambiado; actualiza la vista e inténtalo de nuevo",
        "stack_not_ready" => "La pila todavía no está lista para esta acción",
        "task_not_active" => "La tarea ya no está activa",
        "withdrawn" => "La persona autora retiró esta pregunta",
        "dependency_not_done" => "Completa primero la tarea dependiente",
        "not_assigned" => "La tarea ya no está asignada a este nodo",
        "agent_busy" => "Ese nodo está en otra tarea hasta que acabe: lanza un nodo nuevo para esta",
        "agent_used" => "Ese nodo ya trabajó en otra tarea: lanza un nodo nuevo para esta",
        "task_closing" => "La PR de esta tarea ya está mergeada y la tarea se está cerrando: pide más trabajo como una petición nueva",
        "invalid_action_for_kind" => "Esta acción no se puede aplicar a este elemento",
        "acceptance_missing" => "Autoriza primero el merge de la PR presentada",
        "subject_already_linked" => "Este elemento ya está vinculado a otra tarea",
        "delivery_uncertain" => "No se pudo confirmar si el nodo recibió el mensaje",
        "blocking_interaction" => "Responde primero a la interacción pendiente de la tarea",
        "merge_not_confirmed" => "No se pudo confirmar el merge de la PR",
        "task_not_cancelled" => "La tarea todavía no está cancelada",
        "interactive_session" => "La sesión del nodo requiere interacción manual",
        "launch_failed" => "No se pudo iniciar la sesión del nodo",
        "session_unreachable" => "El nodo no está conectado a Alondra: su sesión está parada. No se ha enviado nada",
        "unavailable" => "Esta acción no está disponible ahora mismo",
        "pr_not_open" => "Esta PR ya no está abierta",
        "pr_being_read" => "Alondra aún está leyendo la PR de esta tarea",
        "pr_owned_by_other_task" => "Esta PR ya pertenece a otra tarea",
        "idempotency_conflict" => "El identificador del comando ya se usó con otros datos",
        "dependency_cycle" => "La dependencia crearía un ciclo entre tareas",
        "content_unavailable" => "El contenido ya no está disponible",
        "payload_too_large" => "La solicitud supera el tamaño permitido",
        "storage_unavailable" => "Los datos de Alondra no están disponibles ahora mismo",
        "external_read_failed" | "github_unavailable" => "No se pudo comprobar el estado remoto",
        "schedule_rejected" => "No se pudo completar la acción de programación",
        _ => "No se pudo completar la acción",
    }.to_owned()
}

const NO_CLAUDE_TAKER: &str = "No Claude account can take this task: connect one or sign in to it";

fn localize<'a>(lang: Lang, message: &'a str) -> &'a str {
    if lang != Lang::Es { return message; }
    match message {
        NO_CLAUDE_TAKER => "Ninguna cuenta de Claude puede llevar esta tarea: conecta una o inicia sesión en ella",
        "invalid action_id" => "Acción no válida",
        "Alondra could not save the secret" => "Alondra no pudo guardar el secreto",
        "Write the secret: it cannot go as a file" => "Escribe el secreto: no puede ir como archivo",
        "Update Alondra" => "Actualiza Alondra",
        "Alondra no longer signs in for you: sign in with the provider in Terminal on the Mac" => "Alondra ya no inicia sesión por ti: inicia sesión con el proveedor en Terminal en el Mac",
        "invalid action request" => "Solicitud de acción no válida",
        "Alondra has too many pending actions. Try again." => "Alondra tiene demasiadas acciones pendientes. Vuelve a intentarlo.",
        "invalid client" => "Cliente no válido",
        "device approval was revoked" => "Se ha revocado la aprobación del dispositivo",
        "text is required" | "This option needs text" => "Escribe un texto",
        "Write the key, or choose to remove it" => "Escribe la clave, o elige quitarla",
        "The default account is agy's own sign-in: add a named account for a key" => "La cuenta principal es la sesión propia de agy: añade una cuenta con nombre para usar una clave",
        "Choose how the account reaches Google" => "Elige cómo llega la cuenta a Google",
        "A key is 1 to 512 characters, with no spaces" => "Una clave tiene de 1 a 512 caracteres, sin espacios",
        "This account signs in with Google and keeps no key" => "Esta cuenta inicia sesión con Google y no guarda ninguna clave",
        "command_id must be a supported operation ID" => "El identificador del comando no es válido",
        "An attachment is no longer available" => "Un archivo adjunto ya no está disponible",
        "Choose an option" => "Elige una opción",
        "Create another node to use a different account or provider" => "Crea otro nodo para usar otra cuenta o proveedor",
        "Choose reasoning effort when creating another node" => "Elige el esfuerzo de razonamiento al crear otro nodo",
        "No running task uses this MCP server any more" => "Ya ninguna tarea en marcha usa este servidor MCP",
        "This project is no longer listed" => "Este proyecto ya no aparece",
        "This Alondra has no Agent SDK host to check with" => "Este Alondra no tiene el host del Agent SDK para comprobarlo",
        "This item is no longer available" => "Este elemento ya no está disponible",
        "This node has no open task" => "Este nodo no tiene ninguna tarea abierta",
        "This task is not queued" => "Esta tarea no está en cola",
        "This node or task is not paused" => "Este nodo o esta tarea no está en pausa",
        "Alondra could not read options.toml" => "Alondra no pudo leer options.toml",
        "Alondra could not write options.toml" => "Alondra no pudo escribir options.toml",
        "options.toml has an error: fix it first" => "options.toml tiene un error: corrígelo primero",
        "Alondra could not start the task" => "Alondra no pudo arrancar la tarea",
        "This item has changed" => "Este elemento ha cambiado",
        "This action is no longer available" => "Esta acción ya no está disponible",
        "This permission is no longer listed" => "Este permiso ya no está en la lista",
        "Alondra could not change the repo's settings file" => "Alondra no pudo cambiar el fichero de ajustes del repo",
        "This item has no active node" => "Este elemento no tiene un nodo activo",
        "This node is no longer available" => "Este nodo ya no está disponible",
        "This node runs through the Agent SDK: answer its card, or cancel its task" => "Este nodo funciona con el Agent SDK: responde a su tarjeta o cancela su tarea",
        "This pull request is no longer open" => "Esta PR ya no está abierta",
        "This pull request is no longer available" => "Esta PR ya no está disponible",
        "This pull request has no active node" => "Esta PR no tiene un nodo activo",
        "This task is no longer assigned to the node" => "Esta tarea ya no está asignada al nodo",
        "This run is no longer active" => "Esta ejecución ya no está activa",
        "This schedule is no longer available" => "Esta programación ya no está disponible",
        "This schedule has changed" | "This schedule changed" => "Esta programación ha cambiado",
        "This schedule action is unavailable" => "Esta acción de programación no está disponible",
        "This view has changed" => "Esta vista ha cambiado",
        "A completed task changed; refresh the view" => "Una tarea completada ha cambiado; actualiza la vista",
        _ => "Esto ya no está disponible.",
    }
}

fn error(code: &str, message: &str) -> Response {
    crate::domain_api::domain_error(DomainError::new(code, message))
}

pub(super) fn is_uuid_v4(value: &str) -> bool {
    value.len() == 36
        && [8, 13, 18, 23]
            .into_iter()
            .all(|index| value.as_bytes()[index] == b'-')
        && value.bytes().enumerate().all(|(index, byte)| {
            [8, 13, 18, 23].contains(&index) || byte.is_ascii_hexdigit()
        })
        && value.as_bytes()[14] == b'4'
        && matches!(
            value.as_bytes()[19].to_ascii_lowercase(),
            b'8' | b'9' | b'a' | b'b'
        )
}

fn head_prefix(head: &str) -> &str {
    head.get(..8).unwrap_or(head)
}

#[cfg(test)]
pub(crate) mod tests {
    use alondra_domain_rules::Apply as _;
    use crate::engine_tests::Kernel as _;
    use alondra_engine_admission::AdmissionOf as _;
    use super::*;

    mod antigravity_key_tests;

    #[test]
    fn fixed_native_session_choices_have_actionable_spanish_refusals() {
        assert_eq!(rejected_field(Lang::Es, "model", "Create another node to use a different account or provider")["message"],
            "Crea otro nodo para usar otra cuenta o proveedor");
        assert_eq!(rejected_field(Lang::Es, "reasoning_effort", "Choose reasoning effort when creating another node")["message"],
            "Elige el esfuerzo de razonamiento al crear otro nodo");
    }

    #[test]
    fn each_action_result_logs_its_action_client_outcome_and_time() {
        use alondra_view_model::action_outcome::{UnknownReason, in_progress_body, unknown_body};
        let add = ActionId::new(Verb::AccountAdd, "claude", 3, None).unwrap().to_string();
        let took = std::time::Duration::from_millis(12_034);
        assert_eq!(result_line(&add, "tui", 409, &unknown_body(UnknownReason::Interrupted), took),
            "action result: account_add from tui → unknown (interrupted), HTTP 409, in 12034 ms");
        assert_eq!(result_line(&add, "ios", 503, &in_progress_body(), took),
            "action result: account_add from ios → in_progress, HTTP 503, in 12034 ms");
        assert_eq!(result_line(&add, "mac", 200, &json!({"outcome": "applied", "result": {"kind": "done"}}), took),
            "action result: account_add from mac → applied (done), HTTP 200, in 12034 ms");
        assert_eq!(result_line("nonsense", "curl", 422, &json!({"code": "invalid_input"}), took),
            "action result: unknown_action from other → error (invalid_input), HTTP 422, in 12034 ms");
    }

    // spec: app-serving/actions/the-log-says-what-a-slow-action-waited-for
    #[test]
    fn an_action_of_a_second_or_more_leaves_one_line_with_what_it_waited_for_and_no_text() {
        use crate::app_requests::{Route, current, observing, resuming};
        use alondra_foundation::runtime_mutex::{RuntimeMutex, user_first};
        use std::time::Duration;
        for (queued, logged) in [
            (99, None),
            (100, Some(format!("slow action: account_add total_ms=1000 turn_ms=100 locks_ms=900 behind={}:", file!()))),
        ] {
            let lines = clock::VirtualRuntime::new(1_000).unwrap().block_on(async {
                let log = alondra_foundation::log::record_run();
                let store = std::sync::Arc::new(RuntimeMutex::new(()));
                let (waits, waiting) = tokio::sync::oneshot::channel();
                let waits = std::sync::Mutex::new(Some(waits));
                store.on_wait(move || waits.lock().unwrap().take().unwrap().send(()).unwrap());
                let held = store.lock().unwrap();
                observing(Route::InProcess, async {
                    clock::advance(Duration::from_millis(queued)).await;
                    let (request, runtime, store) = (current(), tokio::runtime::Handle::current(), store.clone());
                    let action = clock::spawn_blocking(move || runtime.block_on(resuming(request, user_first(async move {
                        let started = clock::instant();
                        drop(store.lock().unwrap());
                        let add = ActionId::new(Verb::AccountAdd, "claude", 3, None).unwrap().to_string();
                        let answer = json!({"outcome": "applied", "result": {"kind": "done"}, "text": "Pick the parser"});
                        log_result(&add, "ios", 200, &answer, clock::since(started));
                    }))));
                    waiting.await.unwrap();
                    clock::advance(Duration::from_millis(900)).await;
                    drop(held);
                    action.await.unwrap();
                }).await;
                log.lines()
            });
            let slow: Vec<_> = lines.iter().filter(|line| line.contains("slow action")).collect();
            assert_eq!(slow.len(), usize::from(logged.is_some()), "{lines:?}");
            assert!(slow.iter().zip(&logged).all(|(line, logged)| line.contains(logged)), "{lines:?}");
            assert!(lines.iter().all(|line| !line.contains("Pick the parser")), "{lines:?}");
        }
    }

    #[test]
    fn a_slow_action_that_waited_for_no_lock_says_so() {
        let second = std::time::Duration::from_secs(1);
        assert_eq!(slow_line("nonsense", second, second, Default::default()).unwrap(),
            "slow action: unknown_action total_ms=1000 turn_ms=1000 locks_ms=0 behind=nobody");
    }

    #[test]
    fn spanish_says_merge_for_a_pull_request() {
        let found: Vec<&str> = include_str!("actions.rs").lines()
            .filter(|line| [concat!("fu", "sion"), "fusi\u{f3}n"].iter().any(|word| line.to_lowercase().contains(word)))
            .collect();
        assert!(found.is_empty(), "in Spanish a PR gets a merge: {found:#?}");
    }

    fn mapped(
        state: &alondra_domain_model::DomainState,
        action: &ActionId,
        request: &ActionRequest,
        attachments: &[alondra_domain_model::AttachmentRef],
        lang: Lang,
    ) -> Option<(Command, String)> {
        map_domain_action(state, action, request, attachments, lang).ok()
    }

    fn choice_spec(id: &str, selected: &str, default: &str) -> alondra_core::options::Spec {
        alondra_core::options::Spec {
            id: id.into(), label: id.into(), kind: alondra_core::options::Kind::Choice,
            values: vec![
                alondra_core::options::SpecValue { id: selected.into(), label: selected.into(), description: None },
                alondra_core::options::SpecValue { id: default.into(), label: default.into(), description: None },
            ],
            default: alondra_core::options::Choice::Value(default.into()), builtin: false,
        }
    }

    #[test]
    fn schedule_draft_accepts_only_options_in_the_selected_catalog() {
        let fields = json!({"name":"Morning", "mission":"Review work", "project":"App",
            "pr":"review", "effort":"high", "injected":"unexpected"});
        let specs = [choice_spec("pr", "review", "auto"), choice_spec("effort", "high", "normal")];
        let draft = schedule_draft(fields.as_object().unwrap(), None, &specs);
        assert_eq!(draft["options"], json!({"pr":"review", "effort":"high"}));
        assert_eq!(draft["project"], "App");
    }

    #[test]
    fn schedule_draft_drops_old_project_options_when_project_changes() {
        let schedule: alondra_domain_model::Schedule = serde_json::from_value(json!({
            "id":"schedule-1", "title":"Morning", "text":"Review work",
            "project":"Old", "options":{"old_option":"old_value"},
            "disallowed_tools":[], "frequency":"daily", "hour":9, "minute":0,
            "weekday":null, "interval":null, "start_at":null, "enabled":true,
            "next_run":null, "revision":1, "deleted_at":null
        })).unwrap();
        let fields = json!({"project":"New", "new_option":"new_value", "old_option":"stale"});
        let specs = [choice_spec("new_option", "new_value", "default")];
        let draft = schedule_draft(fields.as_object().unwrap(), Some(&schedule), &specs);
        assert_eq!(draft["options"], json!({"new_option":"new_value"}));
        let same_project = json!({"project":"Old"});
        let draft = schedule_draft(same_project.as_object().unwrap(), Some(&schedule), &[]);
        assert_eq!(draft["options"], json!({"old_option":"old_value"}));
    }

    pub(crate) fn apply_seed_command(
        domain: &dyn alondra_engine_ports::Runtime,
        actor: Actor,
        command_id: &str,
        command: Command,
    ) {
        let state = domain.state();
        domain.execute(&actor, &CommandEnvelope {
            protocol_version: 2,
            data_epoch: state.data_epoch.clone(),
            command_id: command_id.into(),
            expected_revision: state.revision,
            command,
        }, None, || Ok(())).unwrap();
    }

    fn semantic_receipt_count(home: &std::path::Path) -> i64 {
        let database = alondra_engine_ports::journal::active_path(home);
        let connection = rusqlite::Connection::open(database).unwrap();
        connection.query_row("SELECT count(*) FROM semantic_receipts", [], |row| row.get(0)).unwrap()
    }

    fn pacing_request(state: &alondra_domain_model::DomainState, verb: Verb, subject: &str, option: &str, lang: &str) -> ActionRequest {
        ActionRequest {
            protocol: VIEWS_PROTOCOL,
            command_id: format!("5f0c2d9e-8d0b-4c71-9b0e-{}", crate::auth::random_hex(6)),
            data_epoch: state.data_epoch.0.clone(),
            client: "ios".into(),
            lang: lang.into(),
            action_id: ActionId::new(verb, subject, state.revision, None).unwrap().to_string(),
            option_id: Some(option.into()),
            input: ActionInput::default(),
        }
    }

    #[test]
    fn runtime_progress_local_action_runs_off_worker_with_durable_replay() {
        use base64::{Engine as _, engine::general_purpose::STANDARD};
        let directory = crate::test_support::Directory::new();
        std::fs::create_dir_all(&directory).unwrap();
        drop(crate::engine_tests::open(&directory).unwrap());
        let daemon = crate::domain_bootstrap::DomainDaemon::open(&directory, &alondra_store_sqlite::Sqlite(&alondra_domain_rules::Rules)).unwrap();
        let key = p256::ecdsa::SigningKey::from_slice(&[21u8; 32]).unwrap();
        let public_key = STANDARD.encode(key.verifying_key().to_sec1_bytes());
        let auth = daemon.auth();
        let device = auth.pair(&auth.new_pairing_code(), "Fixture phone", &public_key).unwrap();
        let signed = Some(Extension(crate::auth::Signed { device_id: device.id, name: device.name, public_key }));
        let domain = daemon.domain();
        let request = pacing_request(&domain.state(), Verb::SetLimit, "limit", "4", "en");
        let body: axum::body::Bytes = serde_json::to_vec(&request).unwrap().into();
        let driver = std::thread::current().id();
        let threads = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let running = threads.clone();
        domain.kernel().external_work.on_start(move || {
            let thread = std::thread::current().id();
            assert_ne!(thread, driver, "local action occupied the async worker");
            running.lock().unwrap().push(thread);
        });
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        runtime.block_on(async {
            let mut replies = Vec::new();
            for _ in 0..2 {
                let response = local(State(daemon.clone()), signed.clone(), body.clone()).await;
                assert_eq!(response.status(), StatusCode::OK);
                replies.push(axum::body::to_bytes(response.into_body(), 1 << 20).await.unwrap());
            }
            let reply: Value = serde_json::from_slice(&replies[0]).unwrap();
            assert_eq!(reply["outcome"], "applied", "{reply}");
            assert_eq!(replies[0], replies[1], "the exact action replays its durable result");
        });
        assert_eq!(threads.lock().unwrap().len(), 2);
        assert!(std::fs::read_to_string(alondra_core::options::path_in(&directory)).unwrap().contains("max_working_nodes = 4"));
    }

    struct ReleaseJobs(Vec<std::sync::mpsc::Sender<()>>);
    impl Drop for ReleaseJobs {
        fn drop(&mut self) { for release in &self.0 { let _ = release.send(()); } }
    }

    #[test]
    fn runtime_progress_slow_external_jobs_do_not_hold_a_fast_local_action() {
        use base64::{Engine as _, engine::general_purpose::STANDARD};
        use std::future::Future;
        let directory = crate::test_support::Directory::new();
        std::fs::create_dir_all(&directory).unwrap();
        drop(crate::engine_tests::open(&directory).unwrap());
        let daemon = crate::domain_bootstrap::DomainDaemon::open(&directory, &alondra_store_sqlite::Sqlite(&alondra_domain_rules::Rules)).unwrap();
        let domain = daemon.domain();
        apply_seed_command(&*domain, Actor::User { user_id: "fixture".into() }, "request", Command::CreateRequest {
            request_id: "request".into(), body: "Work".into(), auto_merge: false, maintenance: false, message: false,
        });
        apply_seed_command(&*domain, Actor::Orchestrator { generation: 0 }, "task", Command::CreateTask { priority: Default::default(), plan_items: None, continues: None,
            task_id: "task".into(), request_id: "request".into(), title: "Work".into(), agent_id: None,
            review_prs: false, dependencies: Default::default(), stack: None, launch: Some(alondra_domain_model::LaunchPlan::new("node", directory.to_string_lossy().into_owned())),
        });
        let key = p256::ecdsa::SigningKey::from_slice(&[22u8; 32]).unwrap();
        let public_key = STANDARD.encode(key.verifying_key().to_sec1_bytes());
        let auth = daemon.auth();
        let device = auth.pair(&auth.new_pairing_code(), "Fixture phone", &public_key).unwrap();
        let signed = Some(Extension(crate::auth::Signed { device_id: device.id, name: device.name, public_key }));
        let request = pacing_request(&domain.state(), Verb::SetPriority, "task", "high", "en");
        let body: axum::body::Bytes = serde_json::to_vec(&request).unwrap().into();
        let (entered, started) = tokio::sync::oneshot::channel();
        let (fast_release, fast_held) = std::sync::mpsc::channel();
        let entered = std::sync::Mutex::new(Some(entered));
        let fast_held = std::sync::Mutex::new(fast_held);
        domain.kernel().command_work.on_start(move || {
            entered.lock().unwrap().take().unwrap().send(()).unwrap();
            fast_held.lock().unwrap().recv().unwrap();
        });
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        runtime.block_on(async {
            let fast_release = ReleaseJobs(vec![fast_release]);
            let mut holders = Vec::new();
            let mut releases = ReleaseJobs(Vec::new());
            for _ in 0..2 {
                let lane = domain.kernel().external_work.clone();
                let (entered, started) = tokio::sync::oneshot::channel();
                let (release, held) = std::sync::mpsc::channel();
                holders.push(tokio::spawn(async move { lane.run(move || { entered.send(()).unwrap(); held.recv().unwrap(); }).await.unwrap() }));
                started.await.unwrap();
                releases.0.push(release);
            }
            let mut pending = Box::pin(local(State(daemon), signed, body));
            assert!(pending.as_mut().poll(&mut std::task::Context::from_waker(std::task::Waker::noop())).is_pending());
            assert_eq!(domain.kernel().command_work.available(), 1, "the action enters the fast lane even with both external jobs held");
            started.await.unwrap();
            drop(fast_release);
            let reply = pending.await;
            assert_eq!(reply.status(), StatusCode::OK);
            let bytes = axum::body::to_bytes(reply.into_body(), 1 << 20).await.unwrap();
            let reply: Value = serde_json::from_slice(&bytes).unwrap();
            assert_eq!(reply["outcome"], "applied", "{reply}");
            assert_eq!(domain.state().tasks[&"task".into()].priority, alondra_domain_model::TaskPriority::High);
            assert_eq!(domain.kernel().external_work.available(), 0, "both slow jobs are still physically held");
            drop(releases);
            for holder in holders { holder.await.unwrap(); }
            println!("external_jobs_held=2 fast_action=applied physical_jobs_drained=true");
        });
    }

    /// Codex with a session the user signed in to in Terminal. It logs every command line and
    /// request it gets; it never signs in.
    const SIGNED_IN_CODEX: &str = r#"#!/usr/bin/python3
import json,os,sys
from pathlib import Path
calls=Path(os.environ['HOME'])/'calls'
with calls.open('a') as log: log.write(' '.join(['codex']+sys.argv[1:])+'\n')
if 'login' in sys.argv: raise SystemExit(1)
for line in sys.stdin:
 request=json.loads(line); method=request['method']
 with calls.open('a') as log: log.write(method+'\n')
 if 'id' not in request: continue
 if method=='initialize': result={}
 elif method=='account/read': result={'account':{'type':'chatgpt','email':'fixture@example.test','planType':'plus'},'requiresOpenaiAuth':True}
 elif method=='getAuthStatus': result={'authMethod':'chatgpt'}
 elif method=='config/read': result={'config':{'cli_auth_credentials_store':'file'}}
 elif method=='model/list': result={'data':[{'id':'model','model':'model','displayName':'Model','isDefault':True,'hidden':False,'supportedReasoningEfforts':[]}]}
 elif method=='account/rateLimits/read': result={}
 else: raise AssertionError(method)
 print(json.dumps({'id':request['id'],'result':result}),flush=True)
"#;

    #[tokio::test]
    async fn alondra_refuses_to_sign_in_and_connects_a_provider_with_the_session_already_on_the_mac() {
        use std::os::unix::fs::PermissionsExt as _;
        use alondra_core::accounts::Provider;
        let directory = crate::test_support::Directory::new();
        let (home, user) = (directory.join("alondra"), directory.join("user"));
        std::fs::create_dir_all(&home).unwrap(); std::fs::create_dir_all(&user).unwrap();
        let native = directory.join("codex");
        std::fs::write(&native, SIGNED_IN_CODEX).unwrap();
        std::fs::set_permissions(&native, std::fs::Permissions::from_mode(0o700)).unwrap();
        std::fs::write(alondra_core::options::path_in(&home), alondra_core::accounts::AccountsConfig::fresh().to_toml()).unwrap();
        let domain = std::sync::Arc::new(crate::engine_tests::open(&home).unwrap());
        domain.enable_sdk(alondra_daemon_engine::sdk_backend::SdkBackend { provider: Provider::Codex, origin: None, native,
            node: directory.join("unused-node"), host: directory.join("unused-host"), node_sha256: String::new(), host_sha256: String::new(), native_sha256: String::new(),
            host_environment: Default::default(), native_environment: crate::test_support::fixture_environment(&user),
            confinement: None, state_root: directory.join("host-state"), io_timeout_seconds: 30, installed_native: false, release: alondra_daemon_engine::sdk_backend::this_release() });
        let client = crate::client_routes::Client::open(domain.clone(), &home, Default::default());
        let request = |verb: Verb, subject: &str, extra: Option<&str>| {
            let state = domain.state().unwrap();
            ActionRequest { action_id: ActionId::new(verb, subject, state.revision, extra.map(Into::into)).unwrap().to_string(), option_id: None,
                ..pacing_request(&state, verb, subject, "", "en") }
        };

        for (verb, extra) in [(Verb::AccountLogin, "codex"), (Verb::AccountLoginCancel, "attempt")] {
            let reply = execute_action(&*domain, &client, &home, "test-device", request(verb, "default", Some(extra)), None, || Ok(())).await.unwrap();
            assert_eq!(reply["outcome"], "no_longer_available", "{reply}");
        }
        assert!(domain.state().unwrap().account_logins.is_empty(), "no sign-in was started");
        assert!(!user.join("calls").exists(), "Codex was never run to sign in");

        let reply = execute_action(&*domain, &client, &home, "test-device", request(Verb::ProviderConnect, "codex", None), None, || Ok(())).await.unwrap();
        assert_eq!(reply["outcome"], "applied", "{reply}");
        assert!(crate::accounts::config(&home).unwrap().is_connected(Provider::Codex));
        let state = domain.state().unwrap();
        let codex = state.accounts.iter().find(|account| account.provider == Provider::Codex).expect("the provider's own account");
        assert_eq!(codex.state, alondra_core::accounts::AccountState::SignedIn, "the session already on the Mac is used");
        assert!(state.account_logins.is_empty());
        assert!(!alondra_engine_doubles::accounts::of(domain.ports()).codex_probes().is_empty(), "the session already on the Mac is read");
        assert!(!user.join("calls").exists(), "Codex was never run to sign in");
    }

    /// Turning the Antigravity account off from Settings answers before the accounts are checked
    /// again, shows it off at once, and holds after the daemon starts again.
    #[tokio::test]
    async fn an_antigravity_account_turned_off_in_settings_answers_at_once_and_stays_off_after_a_restart() {
        use alondra_core::accounts::{AccountChange, Provider};
        let directory = crate::test_support::Directory::new();
        let home = directory.join("alondra");
        std::fs::create_dir_all(&home).unwrap();
        let mut config = alondra_core::accounts::AccountsConfig::fresh();
        config.connect(Provider::Claude);
        config.connect(Provider::Antigravity);
        let config = config.changed(Provider::Antigravity, &AccountChange::Add { name: "Second".into(), antigravity: None }).unwrap();
        std::fs::write(alondra_core::options::path_in(&home), config.to_toml()).unwrap();
        let domain = std::sync::Arc::new(crate::engine_tests::open(&home).unwrap());
        let client = crate::client_routes::Client::open(domain.clone(), &home, Default::default());
        alondra_daemon_engine::accounts::check_now(&*domain, &home);
        let second = domain.state().unwrap().accounts.iter().find(|status| status.provider == Provider::Antigravity).expect("the account is listed").clone();
        let state = domain.state().unwrap();
        let request = ActionRequest { action_id: ActionId::new(Verb::AccountDisable, second.id.as_str(), state.revision, Some("antigravity".into())).unwrap().to_string(),
            option_id: None, ..pacing_request(&state, Verb::AccountDisable, second.id.as_str(), "", "en") };
        let checks = &domain.live().account_check;
        while tokio::time::timeout(std::time::Duration::ZERO, checks.notified()).await.is_ok() {}
        let reply = execute_action(&*domain, &client, &home, "test-device", request, None, || Ok(())).await.unwrap();
        assert_eq!(reply["outcome"], "applied", "{reply}");
        assert!(tokio::time::timeout(std::time::Duration::ZERO, checks.notified()).await.is_ok(),
            "the answer does not wait for the probes of every account: the daemon's own check runs next");
        let off = |config: &alondra_core::accounts::AccountsConfig| !config.accounts(Provider::Antigravity).iter().find(|account| account.id == second.id).unwrap().enabled;
        let shown = |state: &alondra_domain_model::DomainState| state.accounts.iter()
            .find(|status| status.provider == Provider::Antigravity && status.id == second.id).unwrap().state;
        assert!(off(&crate::accounts::config(&home).unwrap()));
        assert_eq!(shown(&domain.state().unwrap()), alondra_core::accounts::AccountState::Disabled);

        drop(client);
        drop(domain);
        let domain = crate::engine_tests::open(&home).unwrap();
        alondra_daemon_engine::accounts::check_now(&domain, &home);
        assert!(off(&crate::accounts::config(&home).unwrap()), "it stays off after a restart");
        assert_eq!(shown(&domain.state().unwrap()), alondra_core::accounts::AccountState::Disabled);
    }

    #[tokio::test]
    async fn the_limit_chosen_in_an_app_is_written_to_options_and_a_task_priority_changes_from_its_detail() {
        use std::fs;
        let scratch_directory = crate::test_support::Directory::new();
        let home = scratch_directory.parent().unwrap().join(format!("alondra-pacing-action-{}", crate::auth::random_hex(8)));
        fs::create_dir(&home).unwrap();
        struct TestHome(std::path::PathBuf);
        impl Drop for TestHome {
            fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
        }
        let _home = TestHome(home.clone());
        let options = alondra_core::options::path_in(&home);
        fs::write(&options, "# mine\n[defaults]\neffort = \"light\"\n").unwrap();
        let domain = std::sync::Arc::new(crate::engine_tests::open(&home).unwrap());
        let client = crate::client_routes::Client::open(domain.clone(), &home, Default::default());
        let state = domain.state().unwrap();

        let reply = execute_action(&*domain, &client, &home, "test-device", pacing_request(&state, Verb::SetLimit, "limit", "4", "es"), None, || Ok(())).await.unwrap();
        assert_eq!(reply["outcome"], "applied", "{reply}");
        assert_eq!(fs::read_to_string(&options).unwrap(), "# mine\nmax_working_nodes = 4\n\n[defaults]\neffort = \"light\"\n");
        assert_eq!(domain.admission().live(&*domain, alondra_core::now_millis()).unwrap().fixed, Some(4));
        let reply = execute_action(&*domain, &client, &home, "test-device", pacing_request(&state, Verb::SetLimit, "limit", "auto", "en"), None, || Ok(())).await.unwrap();
        assert_eq!(reply["outcome"], "applied", "{reply}");
        assert!(fs::read_to_string(&options).unwrap().contains("max_working_nodes = \"auto\""));
        let most = crate::admission::most_working_nodes(&*domain);
        let reply = execute_action(&*domain, &client, &home, "test-device", pacing_request(&state, Verb::SetLimit, "limit", &most.to_string(), "es"), None, || Ok(())).await.unwrap();
        assert_eq!(reply["outcome"], "applied", "{reply}");
        let reply = execute_action(&*domain, &client, &home, "test-device", pacing_request(&state, Verb::SetLimit, "limit", &(most + 1).to_string(), "es"), None, || Ok(())).await.unwrap();
        assert_ne!(reply["outcome"], "applied", "{reply}");
        fs::write(&options, "[defaults\n").unwrap();
        let reply = execute_action(&*domain, &client, &home, "test-device", pacing_request(&state, Verb::SetLimit, "limit", "3", "es"), None, || Ok(())).await.unwrap();
        assert!(reply.to_string().contains("options.toml tiene un error: corrígelo primero"), "{reply}");
        assert_eq!(fs::read_to_string(&options).unwrap(), "[defaults\n", "a broken file is never overwritten");

        apply_seed_command(&*domain, Actor::User { user_id: "user".into() }, "create-request", Command::CreateRequest {
            request_id: "request".into(), body: "Work".into(), auto_merge: false, maintenance: false, message: false,
        });
        apply_seed_command(&*domain, Actor::Orchestrator { generation: 0 }, "create-task", Command::CreateTask { priority: Default::default(), plan_items: None, continues: None,
            task_id: "task-a".into(), request_id: "request".into(), title: "Work".into(),
            agent_id: None, review_prs: false, dependencies: Default::default(), stack: None,
            launch: Some(alondra_domain_model::LaunchPlan::new("node", "/tmp")),
        });
        let state = domain.state().unwrap();
        let reply = execute_action(&*domain, &client, &home, "test-device", pacing_request(&state, Verb::SetPriority, "task-a", "high", "es"), None, || Ok(())).await.unwrap();
        assert_eq!(reply["outcome"], "applied", "{reply}");
        let task = &domain.state().unwrap().tasks[&TaskId("task-a".into())];
        assert_eq!(task.priority, alondra_domain_model::TaskPriority::High);

        let state = domain.state().unwrap();
        let reply = execute_action(&*domain, &client, &home, "test-device", pacing_request(&state, Verb::SetMergeMethod, "merge_method", "rebase", "es"), None, || Ok(())).await.unwrap();
        assert_eq!(reply["outcome"], "applied", "{reply}");
        assert_eq!(reply["result"]["title"], "Modo de merge cambiado: las PR se mergean así desde ahora.", "{reply}");
        assert_eq!(domain.state().unwrap().merge_method, MergeMethod::Rebase);
        let reply = execute_action(&*domain, &client, &home, "test-device", pacing_request(&state, Verb::SetMergeMethod, "merge_method", "octopus", "en"), None, || Ok(())).await.unwrap();
        assert_ne!(reply["outcome"], "applied", "{reply}");
        assert_eq!(domain.state().unwrap().merge_method, MergeMethod::Rebase);

        use alondra_domain_model::BranchUpdate;
        let state = domain.state().unwrap();
        assert_eq!(state.branch_update, BranchUpdate::Rebase, "nodes rebase until the user picks otherwise");
        let reply = execute_action(&*domain, &client, &home, "test-device", pacing_request(&state, Verb::SetBranchUpdate, "branch_update", "merge", "es"), None, || Ok(())).await.unwrap();
        assert_eq!(reply["outcome"], "applied", "{reply}");
        assert_eq!(reply["result"]["title"], "Modo de actualizar la rama cambiado: los nodos traen main a la rama de su PR así desde ahora.", "{reply}");
        assert_eq!(domain.state().unwrap().branch_update, BranchUpdate::Merge);
        let reply = execute_action(&*domain, &client, &home, "test-device", pacing_request(&state, Verb::SetBranchUpdate, "branch_update", "squash", "en"), None, || Ok(())).await.unwrap();
        assert_ne!(reply["outcome"], "applied", "{reply}");
        assert_eq!(domain.state().unwrap().branch_update, BranchUpdate::Merge);
    }

    #[tokio::test]
    async fn clear_completed_applies_one_command_and_repeating_it_changes_nothing() {
        use alondra_domain_model::DeliveryTarget;
        use std::{fs, path::PathBuf};

        struct TestHome(PathBuf);
        impl Drop for TestHome {
            fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
        }

        let home = crate::test_support::Directory::new();
        fs::create_dir(&home).unwrap();
        let _home = TestHome(home.to_path_buf());
        let domain = std::sync::Arc::new(crate::engine_tests::open(&home).unwrap());
        let client = crate::client_routes::Client::open(domain.clone(), &home, Default::default());
        apply_seed_command(&*domain, Actor::System, "register-agent", Command::RegisterAgent {
            agent_id: "agent-a".into(), name: "Agent A".into(), at: 0
        });
        apply_seed_command(&*domain, Actor::User { user_id: "user".into() }, "create-request", Command::CreateRequest {
            request_id: "request".into(), body: "Work".into(), auto_merge: false, maintenance: false, message: false,
        });
        apply_seed_command(&*domain, Actor::User { user_id: "user".into() }, "title-request", Command::TitleRequest {
            request_id: "request".into(), title: "Work".into(),
        });
        for task_id in ["task-a", "task-b"] {
            let agent = format!("agent-{task_id}");
            apply_seed_command(&*domain, Actor::System, &format!("register-{task_id}"), Command::RegisterAgent {
                agent_id: agent.clone().into(), name: agent.clone(), at: 0
            });
            apply_seed_command(&*domain, Actor::Orchestrator { generation: 0 }, &format!("create-{task_id}"), Command::CreateTask { priority: Default::default(), plan_items: None, continues: None,
                task_id: task_id.into(), request_id: "request".into(), title: task_id.into(),
                agent_id: Some(agent.clone().into()), review_prs: false,
                dependencies: Default::default(), stack: None,
                launch: Some(alondra_domain_model::LaunchPlan::new("node", "/tmp")),
            });
            let delivery_id = format!("delivery-{task_id}");
            apply_seed_command(&*domain, Actor::Agent { agent_id: agent.clone().into() }, &format!("present-{task_id}"), Command::PresentResult {
                checklist: Vec::new(),
                attachments: vec![], task_id: task_id.into(), interaction_id: delivery_id.clone().into(),
                body: "Complete".into(), targets: vec![DeliveryTarget::Text { text: "Complete".into() }],
                is_final: true, nothing_to_review: false, card: alondra_domain_model::CardSpec::delivery("Review the result", &[], true),
            });
            apply_seed_command(&*domain, Actor::User { user_id: "user".into() }, &format!("accept-{task_id}"), Command::AcceptDelivery {
                presentation_id: delivery_id.clone().into(),
                targets: vec![DeliveryTarget::Text { text: "Complete".into() }],
            });
            apply_seed_command(&*domain, Actor::System, &format!("end-{task_id}"), Command::RecordNodeEnd {
                task_id: task_id.into(), end: alondra_domain_model::NodeEnd::Closed, agent_id: None,
            });
        }

        let before = domain.state().unwrap();
        let action = ActionId::new(Verb::ClearCompleted, "view", before.revision, None).unwrap();
        let request = ActionRequest {
            protocol: VIEWS_PROTOCOL,
            command_id: "5f0c2d9e-8d0b-4c71-9b0e-2b6f5d8f1a10".into(),
            data_epoch: before.data_epoch.0.clone(),
            client: "ios".into(),
            lang: "en".into(),
            action_id: action.to_string(),
            option_id: None,
            input: ActionInput::default(),
        };
        let receipts_before = semantic_receipt_count(&home);
        let first = execute_action(&*domain, &client, &home, "test-device", request.clone(), None, || Ok(())).await.unwrap();
        assert_eq!(first["outcome"], "applied", "{first}");
        let archived = domain.state().unwrap();
        assert!(archived.tasks.values().all(|task| task.archived));
        assert_eq!(archived.revision, before.revision + 1, "both tasks are cleared in one revision");
        assert_eq!(semantic_receipt_count(&home), receipts_before + 1,
            "the first application commits one durable clear command");

        let second = execute_action(&*domain, &client, &home, "test-device", request.clone(), None, || Ok(())).await.unwrap();
        assert_eq!(second["outcome"], "applied", "{second}");
        let repeated = domain.state().unwrap();
        assert_eq!(repeated.revision, archived.revision, "repeating the action changes no domain revision");
        assert_eq!(semantic_receipt_count(&home), receipts_before + 1,
            "the repeated action creates no duplicate durable commands");

        let again = ActionRequest { command_id: "7a1d3e5f-2b4c-4d6e-8f01-23456789abcd".into(), ..request };
        let third = execute_action(&*domain, &client, &home, "test-device", again, None, || Ok(())).await.unwrap();
        assert_ne!(third["outcome"], "applied", "nothing is left to clear: {third}");
        assert_eq!(domain.state().unwrap().revision, archived.revision);
    }

    #[test]
    fn accepts_only_uuid_v4_command_ids() {
        assert!(is_uuid_v4("5f0c2d9e-8d0b-4c71-9b0e-2b6f5d8f1a10"));
        assert!(!is_uuid_v4("5f0c2d9e-8d0b-1c71-9b0e-2b6f5d8f1a10"));
        assert!(!is_uuid_v4("5f0c2d9e-8d0b-4c71-7b0e-2b6f5d8f1a10"));
        assert!(!is_uuid_v4("not-a-uuid"));
    }

    #[test]
    fn spanish_action_errors_keep_the_specific_reason() {
        assert_eq!(rejected_field(Lang::Es, "attachments", "An attachment is no longer available")["message"],
            "Un archivo adjunto ya no está disponible");
        assert_eq!(rejected_field(Lang::Es, "option_id", "Choose an option")["message"],
            "Elige una opción");
        assert_eq!(no_longer_available(Lang::Es, "This pull request is no longer open")["message"],
            "Esta PR ya no está abierta");
        assert_eq!(rejection_message(Lang::Es, "stale_head", "head changed"),
            "El elemento ha cambiado; actualiza la vista e inténtalo de nuevo");
        assert_eq!(rejection_message(Lang::Es, "storage_unavailable", "database unavailable"),
            "Alondra no pudo guardarlo. No cambió nada; inténtalo de nuevo.");
        assert_eq!(rejection_message(Lang::En, "storage_unavailable", "database unavailable"),
            "Alondra couldn't save this. Nothing changed; try again.");
        for (code, expected) in [
            ("stack_not_ready", "La pila todavía no está lista para esta acción"),
            ("acceptance_stale", "Hay un resultado más nuevo: revísalo."),
            ("task_not_active", "Esta tarea ya terminó o se canceló."),
            ("withdrawn", "Su autor retiró esta tarjeta."),
            ("dependency_not_done", "Completa primero la tarea dependiente"),
            ("subject_already_linked", "Este elemento ya está vinculado a otra tarea"),
            ("delivery_uncertain", "No se pudo confirmar si el nodo recibió el mensaje"),
            ("blocking_interaction", "Responde primero a la interacción pendiente de la tarea"),
            ("merge_not_confirmed", "No se pudo confirmar el merge de la PR"),
            ("task_not_cancelled", "La tarea todavía no está cancelada"),
            ("incompatible_protocol", "Actualiza Alondra para completar esta acción"),
            ("interactive_session", "La sesión del nodo requiere interacción manual"),
            ("launch_failed", "No se pudo iniciar la sesión del nodo"),
            ("session_unreachable", "El nodo no está conectado a Alondra: su sesión está parada. No se ha enviado nada"),
            ("unavailable", "Esta acción no está disponible ahora mismo"),
        ] {
            assert_eq!(rejection_message(Lang::Es, code, "domain detail"), expected, "{code}");
        }
        assert_eq!(rejection_message(Lang::Es, "revision_conflict", "legacy"), "No se pudo completar la acción");
    }

    #[test]
    fn a_message_says_whether_the_node_took_it_is_busy_where_it_stands_or_is_not_connected() {
        let reply = |lang, status, body: Value| applied(Verb::Msg, lang, "Message sent", 7, status, body);
        let handed = reply(Lang::En, 200, json!({"delivery_state": "handed"}));
        assert_eq!((handed["outcome"].as_str(), handed["stamp"].as_str()), (Some("applied"), Some("Message delivered")));
        assert_eq!(reply(Lang::Es, 200, json!({"delivery_state": "handed"}))["stamp"], "Mensaje entregado");
        let busy = reply(Lang::En, 200, json!({"delivery_state": "dispatching"}));
        assert_eq!(busy["stamp"], "Message queued: the node is busy and takes it when its turn ends. If it does not move on, Interrupt ends the turn");
        assert_eq!(reply(Lang::Es, 200, json!({"delivery_state": "dispatching"}))["stamp"],
            "Mensaje en cola: el nodo está ocupado y lo recibe cuando termine su turno. Si no avanza, Interrumpir termina el turno");
        for (reaches, english, spanish) in [
            ("task", "Message saved as a separate task", "Mensaje guardado como una tarea independiente"),
            ("now", "Message sent: the node starts on it now", "Mensaje enviado: el nodo se pone con él ahora"),
            ("turn", "Message sent: the node reads it during its current turn", "Mensaje enviado: el nodo lo lee durante su turno actual"),
            ("pause", "Message kept: the node gets it when you resume it", "Mensaje guardado: el nodo lo recibe cuando lo reanudes"),
            ("doubt", "Message kept: the node gets it once you settle the message in doubt", "Mensaje guardado: el nodo lo recibe cuando resuelvas el mensaje en duda"),
            ("session", "Message kept: the node gets it when its session is back", "Mensaje guardado: el nodo lo recibe cuando vuelva su sesión"),
        ] {
            let told = json!({"delivery_state": "dispatching", "reaches": reaches});
            assert_eq!(reply(Lang::En, 200, told.clone())["stamp"], english, "a message told to a node of the SDK says where it stands");
            assert_eq!(reply(Lang::Es, 200, told)["stamp"], spanish);
        }
        let refused = reply(Lang::En, 409, json!({"code": "session_unreachable", "message": "the node is not connected to Alondra"}));
        assert_eq!((refused["outcome"].as_str(), refused["code"].as_str(), refused["message"].as_str()),
            (Some("rejected"), Some("session_unreachable"), Some("the node is not connected to Alondra")));
        let es = reply(Lang::Es, 409, json!({"code": "session_unreachable", "message": "x"}));
        assert!(es["message"].as_str().unwrap().starts_with("El nodo no está conectado a Alondra"), "{es}");
        assert_eq!(reply(Lang::En, 409, json!({"code": "conflict", "message": "stale"}))["outcome"], "no_longer_available");
        assert_eq!(applied(Verb::Reply, Lang::En, "Reply sent", 7, 200, json!({"delivery_state": "handed"}))["stamp"], "Reply sent");
    }

    // spec: running-reason/held-input/send-names-the-disk
    // spec: running-reason/held-input/send-names-memory
    // spec: running-reason/held-input/send-names-usage
    // spec: running-reason/held-input/send-asks-only-when-paused-by-user
    #[test]
    fn a_kept_message_names_the_wait_of_its_task() {
        for (reaches, lang, stamp) in [
            ("disk", Lang::En, "Message kept: the task waits for room on the disk and gets it as soon as there is room; you need not do anything"),
            ("memory", Lang::Es, "Mensaje guardado: la tarea espera memoria libre y lo recibe en cuanto la haya; no tienes que hacer nada"),
            ("usage", Lang::En, "Message kept: the task waits for its account's usage limit and gets it when the limit renews; you need not do anything"),
            ("pause", Lang::En, "Message kept: the node gets it when you resume it"),
        ] {
            let told = json!({"delivery_state": "dispatching", "reaches": reaches});
            assert_eq!(applied(Verb::Msg, lang, "Message sent", 7, 200, told)["stamp"], stamp, "{reaches}");
        }
    }

    #[test]
    fn a_refused_close_is_rejected_with_its_reasons_not_gone() {
        let reply = |lang, status, body: Value| applied(Verb::Close, lang, "Closed", 7, status, body);
        let refused = json!({"code": "close_refused", "message": "a1b2c3d4 still has something pending",
            "reasons": [{"kind": "permission"}, {"kind": "worktree", "detail": "2 uncommitted file(s) in /w"}]});
        let es = reply(Lang::Es, 409, refused.clone());
        assert_eq!((es["outcome"].as_str(), es["code"].as_str()), (Some("rejected"), Some("close_refused")), "{es}");
        assert_eq!(es["message"], "No se cerró: espera un permiso; respóndelo primero; su worktree tiene trabajo sin guardar en otro sitio (2 uncommitted file(s) in /w); haz commit y push, o descártalo");
        assert_eq!(reply(Lang::En, 409, json!({"code": "close_refused", "reasons": [{"kind": "busy"}]}))["message"],
            "It was not closed: it is working; wait until it stops");
        let failed = reply(Lang::En, 409, json!({"code": "close_failed", "message": "claude rm said 'x' but a1b2c3d4 is still listed"}));
        assert_eq!((failed["outcome"].as_str(), failed["message"].as_str()), (Some("rejected"), Some("claude rm said 'x' but a1b2c3d4 is still listed")));
    }

    #[test]
    fn more_context_without_a_note_still_requests_explanation() {
        assert_eq!(context_request(""),
            "I need more context before deciding. Explain what is at stake, the options with their consequences and your recommendation, and ask again.");
        assert!(context_request("Timing").contains("[What is missing: Timing]"));
    }

    #[test]
    fn a_disabled_action_is_not_executed() {
        use alondra_engine_ports::orchestrator::{ActiveRun, Decision};

        let retry = ActionId::new(Verb::OrchRetry, "orchestrator", 1, Some("run-1".into())).unwrap();
        let acknowledge = ActionId::new(Verb::OrchAck, "orchestrator", 1, Some("run-1".into())).unwrap();
        let stop = ActionId::new(Verb::OrchStop, "orchestrator", 1, Some("run-1".into())).unwrap();
        assert!(orchestrator_decision(&ActiveRun::default(), &retry).is_none(),
            "a retry that is not rendered for an active run must not execute");

        let mut runtime = ActiveRun { run_id: Some("run-1".into()), failed: false };
        assert!(orchestrator_decision(&runtime, &retry).is_none());
        assert_eq!(orchestrator_decision(&runtime, &stop).map(|(_, decision)| decision), Some(Decision::Cancel));

        runtime.failed = true;
        assert_eq!(orchestrator_decision(&runtime, &retry).map(|(_, decision)| decision), Some(Decision::Retry));
        assert_eq!(orchestrator_decision(&runtime, &acknowledge).map(|(_, decision)| decision), Some(Decision::Acknowledge));
        assert!(orchestrator_decision(&runtime, &stop).is_none());

        let forged = ActionId::new(Verb::OrchRetry, "another-subject", 1, Some("run-1".into())).unwrap();
        assert!(orchestrator_decision(&runtime, &forged).is_none());
    }

    #[test]
    fn free_text_question_maps_to_empty_option_and_text_input() {
        use alondra_domain_model::{Author, Interaction, InteractionPayload, Recipient, Scope, InputValue, QuestionOption};
        let mut state = alondra_domain_model::DomainState::new("epoch");
        state.interactions.insert("q-1".into(), Interaction { system_card: None,
            attachments: vec![], id: "q-1".into(), scope: Scope::Task { task_id: "t-1".into() },
            author: Author::System, recipient: Recipient::User, body: "Pick one or explain".into(),
            blocking: true, subject: None, payload: InteractionPayload::Question {
                options: vec![QuestionOption {
                    id: "yes".into(), label: "Yes".into(), description: None,
                }], answer: None,
            }, revision: 1, order: 1, withdrawn: false, card: alondra_domain_model::CardSpec::derived(alondra_domain_model::CardKind::Know, "Read the update"), clarification: None, snoozed_until: None, resurfaced_at_revision: None, shortened: false,
        });
        let request = ActionRequest {
            protocol: VIEWS_PROTOCOL, command_id: "5f0c2d9e-8d0b-4c71-9b0e-2b6f5d8f1a10".into(),
            data_epoch: "epoch".into(), client: "ios".into(), lang: "en".into(),
            action_id: String::new(), option_id: Some(String::new()),
            input: ActionInput { text: Some("  My own answer  ".into()), ..Default::default() },
        };
        let action = ActionId::new(Verb::Ans, "q-1", 1, None).unwrap();
        let Some((Command::AnswerQuestion { option_id, inputs, .. }, _)) =
            mapped(&state, &action, &request, &[], Lang::En) else { panic!("free answer") };
        assert!(option_id.is_empty());
        assert_eq!(inputs.get("text"), Some(&InputValue::Text("My own answer".into())));
        let mut blank = request;
        blank.input.text = Some("   ".into());
        assert!(mapped(&state, &action, &blank, &[], Lang::En).is_none());
        blank.option_id = Some("yes".into());
        blank.input.text = None;
        let Some((Command::AnswerQuestion { option_id, inputs, .. }, _)) =
            mapped(&state, &action, &blank, &[], Lang::En) else { panic!("option answer") };
        assert_eq!(option_id, "yes");
        assert!(inputs.is_empty());
    }

    #[test]
    fn an_option_answers_at_once_and_carries_what_the_user_wrote_on_the_card() {
        use alondra_domain_model::{Author, Interaction, InteractionPayload, Recipient, Scope, InputValue, QuestionOption};
        let mut state = alondra_domain_model::DomainState::new("epoch");
        let options = ["done", "cannot"].map(|id| QuestionOption { id: id.into(), label: id.into(), description: None }).to_vec();
        state.interactions.insert("q-1".into(), Interaction { system_card: None,
            attachments: vec![], id: "q-1".into(), scope: Scope::Task { task_id: "t-1".into() },
            author: Author::Agent { agent_id: "a-1".into() }, recipient: Recipient::User, body: "Rotate the key".into(),
            blocking: true, subject: None, payload: InteractionPayload::ActionRequest { options, answer: None },
            revision: 1, order: 1, withdrawn: false, card: alondra_domain_model::CardSpec::derived(alondra_domain_model::CardKind::Do, "Rotate the key"), clarification: None, snoozed_until: None, resurfaced_at_revision: None, shortened: false,
        });
        let pressed = |text: Option<&str>| ActionRequest {
            protocol: VIEWS_PROTOCOL, command_id: "5f0c2d9e-8d0b-4c71-9b0e-2b6f5d8f1a10".into(),
            data_epoch: "epoch".into(), client: "ios".into(), lang: "en".into(),
            action_id: String::new(), option_id: Some("done".into()),
            input: ActionInput { text: text.map(Into::into), ..Default::default() },
        };
        let action = ActionId::new(Verb::Ans, "q-1", 1, None).unwrap();
        for text in [None, Some(""), Some("   ")] {
            let Some((Command::AnswerQuestion { option_id, inputs, .. }, _)) =
                mapped(&state, &action, &pressed(text), &[], Lang::En) else { panic!("Done answers with {text:?}") };
            assert_eq!(option_id, "done");
            assert!(inputs.is_empty(), "{text:?}");
        }
        let Some((Command::AnswerQuestion { option_id, inputs, .. }, _)) =
            mapped(&state, &action, &pressed(Some(" Rotated both keys ")), &[], Lang::En) else { panic!("Done answers with a note") };
        assert_eq!(option_id, "done");
        assert_eq!(inputs.get(ANSWER_TEXT), Some(&InputValue::Text("Rotated both keys".into())));
    }

    #[test]
    fn words_alone_on_a_held_card_answer_it_as_claude_code_would() {
        use alondra_domain_model::{Author, Interaction, InteractionPayload, Recipient, Scope, InputValue};
        let request = ActionRequest {
            protocol: VIEWS_PROTOCOL, command_id: "5f0c2d9e-8d0b-4c71-9b0e-2b6f5d8f1a10".into(),
            data_epoch: "epoch".into(), client: "tui".into(), lang: "en".into(),
            action_id: String::new(), option_id: None,
            input: ActionInput { text: Some("Use the staging bucket".into()), ..Default::default() },
        };
        for (hold, expected) in [(Hold::Permission, Hold::DENY), (Hold::Plan, Hold::REQUEST_CHANGES),
            (Hold::Elicitation, Hold::ACCEPT), (Hold::Question, "")] {
            let mut state = alondra_domain_model::DomainState::new("epoch");
            state.interactions.insert("hold-1".into(), Interaction { system_card: None,
                attachments: vec![], id: "hold-1".into(), scope: Scope::Task { task_id: "t-1".into() },
                author: Author::System, recipient: Recipient::User, body: "Run it?".into(), blocking: true, subject: None,
                payload: InteractionPayload::Question { options: hold.options(), answer: None },
                revision: 1, order: 1, withdrawn: false, card: alondra_domain_model::CardSpec::derived(alondra_domain_model::CardKind::Authorize, "Run it?"), clarification: None, snoozed_until: None, resurfaced_at_revision: None, shortened: false,
            });
            state.holds.insert("hold-1".into(), hold);
            let reply = ActionId::new(Verb::Reply, "hold-1", 1, None).unwrap();
            let Some((Command::AnswerQuestion { option_id, inputs, .. }, _)) =
                mapped(&state, &reply, &request, &[], Lang::En) else { panic!("{hold:?} is answered by the words alone") };
            assert_eq!(option_id, expected, "{hold:?}");
            assert_eq!(inputs.get(ANSWER_TEXT), Some(&InputValue::Text("Use the staging bucket".into())), "{hold:?}");
        }
    }

    #[test]
    fn requesting_changes_on_a_document_question_answers_it_with_the_block_comments() {
        use alondra_domain_model::{Author, InputValue, Interaction, InteractionSubject, QuestionOption, Recipient, Scope};
        let mut state = alondra_domain_model::DomainState::new("epoch");
        state.interactions.insert("q-1".into(), Interaction { system_card: None,
            attachments: vec![], id: "q-1".into(), scope: Scope::Task { task_id: "t-1".into() },
            author: Author::Agent { agent_id: "a-1".into() }, recipient: Recipient::User, body: "Approve the plan?".into(),
            blocking: true, subject: Some(InteractionSubject::DocumentReview {
                document_id: "plan".into(), revision_id: "plan-r1".into() }),
            payload: InteractionPayload::Question {
                options: vec![QuestionOption { id: "approve".into(), label: "Approve".into(), description: None }],
                answer: None,
            }, revision: 1, order: 1, withdrawn: false, card: alondra_domain_model::CardSpec::derived(alondra_domain_model::CardKind::Know, "Read the update"), clarification: None, snoozed_until: None, resurfaced_at_revision: None, shortened: false,
        });
        let request = ActionRequest {
            protocol: VIEWS_PROTOCOL, command_id: "5f0c2d9e-8d0b-4c71-9b0e-2b6f5d8f1a10".into(),
            data_epoch: "epoch".into(), client: "ios".into(), lang: "es".into(),
            action_id: String::new(), option_id: None,
            input: ActionInput { text: Some("Split it in two PRs".into()),
                comments: vec![Comment { anchor: "p-2".into(), text: "Drop this step".into(), quote: None }],
                ..Default::default() },
        };
        let changes = ActionId::new(Verb::Changes, "q-1", 1, None).unwrap();
        let Some((Command::AnswerQuestion { interaction_id, option_id, inputs, .. }, stamp)) =
            mapped(&state, &changes, &request, &[], Lang::Es) else { panic!("changes answer the question") };
        assert_eq!((interaction_id.0.as_str(), option_id.as_str(), stamp.as_str()), ("q-1", "", "Cambios solicitados"));
        assert_eq!(inputs.get("text"), Some(&InputValue::Text(
            "I reviewed your code and have the following comments. Please address them.\n\n1. `p-2` - Drop this step\n\nSplit it in two PRs".into())));
        state.interactions.get_mut(&"q-1".into()).unwrap().subject = None;
        assert!(mapped(&state, &changes, &request, &[], Lang::Es).is_none(),
            "a question about no document is answered, not reviewed");
    }

    #[test]
    fn a_held_plan_is_approved_or_sent_back_with_the_comments_on_its_blocks() {
        use alondra_domain_model::{Author, InputValue, Interaction, Recipient, Scope};
        let mut state = alondra_domain_model::DomainState::new("epoch");
        state.interactions.insert("hold-1".into(), Interaction { system_card: None,
            attachments: vec![], id: "hold-1".into(), scope: Scope::Task { task_id: "t-1".into() },
            author: Author::System, recipient: Recipient::User, body: "# Plan\n\n1. Split the lexer".into(),
            blocking: true, subject: None,
            payload: InteractionPayload::Question { options: Hold::Plan.options(), answer: None },
            revision: 1, order: 1, withdrawn: false, card: alondra_domain_model::CardSpec::derived(alondra_domain_model::CardKind::Know, "Read the update"), clarification: None, snoozed_until: None, resurfaced_at_revision: None, shortened: false,
        });
        state.holds.insert("hold-1".into(), Hold::Plan);
        let request = ActionRequest {
            protocol: VIEWS_PROTOCOL, command_id: "5f0c2d9e-8d0b-4c71-9b0e-2b6f5d8f1a10".into(),
            data_epoch: "epoch".into(), client: "ios".into(), lang: "en".into(),
            action_id: String::new(), option_id: None,
            input: ActionInput { comments: vec![Comment { anchor: "p-1".into(), text: "Keep the lexer".into(), quote: None }],
                ..Default::default() },
        };
        let changes = ActionId::new(Verb::Changes, "hold-1", 1, None).unwrap();
        let Some((Command::AnswerQuestion { option_id, inputs, .. }, _)) =
            mapped(&state, &changes, &request, &[], Lang::En) else { panic!("changes answer the plan") };
        assert_eq!(option_id, Hold::REQUEST_CHANGES);
        assert_eq!(inputs.get(Hold::NOTE), Some(&InputValue::Text(
            "I reviewed your code and have the following comments. Please address them.\n\n1. `p-1` - Keep the lexer".into())));
        let quoted = ActionRequest { input: ActionInput { text: Some("Looks right.".into()),
            comments: vec![Comment { anchor: "paragraph:1:0".into(), text: "Keep the lexer".into(), quote: Some("Split the lexer".into()) }],
            ..Default::default() }, ..request.clone() };
        let Some((Command::AnswerQuestion { inputs, .. }, _)) =
            mapped(&state, &changes, &quoted, &[], Lang::En) else { panic!("changes answer the plan") };
        assert_eq!(inputs.get(Hold::NOTE), Some(&InputValue::Text(
            "I reviewed this and have the following comments. Please address them.\n\n> Split the lexer\nKeep the lexer\n\nLooks right.".into())));
        let approve = ActionId::new(Verb::Accept, "hold-1", 1, None).unwrap();
        let Some((Command::AnswerQuestion { option_id, inputs, .. }, stamp)) =
            mapped(&state, &approve, &request, &[], Lang::En) else { panic!("approve answers the plan") };
        assert_eq!((option_id.as_str(), stamp.as_str()), (Hold::APPROVE, "Approved"));
        assert!(inputs.is_empty());
        state.holds.clear();
        assert!(mapped(&state, &approve, &request, &[], Lang::En).is_none(), "only a held plan is approved");
        assert!(mapped(&state, &changes, &request, &[], Lang::En).is_none());
    }

    fn accepting_card(id: &str, targets: Option<Vec<alondra_domain_model::DeliveryTarget>>) -> alondra_domain_model::DomainState {
        use alondra_domain_model::{Author, Interaction, Recipient, Scope};
        let mut state = alondra_domain_model::DomainState::new("epoch");
        let payload = match targets {
            Some(targets) => InteractionPayload::Delivery { targets, is_final: true, acceptance: None, feedback: vec![] },
            None => {
                state.holds.insert(id.into(), Hold::Plan);
                InteractionPayload::Question { options: Hold::Plan.options(), answer: None }
            }
        };
        state.interactions.insert(id.into(), Interaction { system_card: None,
            attachments: vec![], id: id.into(), scope: Scope::Task { task_id: "t-1".into() },
            author: Author::System, recipient: Recipient::User, body: "Body".into(),
            blocking: true, subject: None, payload,
            revision: 1, order: 1, withdrawn: false, card: alondra_domain_model::CardSpec::derived(alondra_domain_model::CardKind::Know, "Read the update"), clarification: None, snoozed_until: None, resurfaced_at_revision: None, shortened: false,
        });
        state
    }

    fn accept_title(state: &alondra_domain_model::DomainState, id: &str, lang: Lang) -> String {
        let accept = ActionId::new(Verb::Accept, id, 1, None).unwrap();
        let reply = json!({"outcome": "applied", "stamp": "Approved"});
        with_result(reply, lang, Some(&accept), Accepted::of(state, &accept))["result"]["title"].as_str().unwrap().to_owned()
    }

    fn document_targets() -> Vec<alondra_domain_model::DeliveryTarget> {
        vec![alondra_domain_model::DeliveryTarget::DocumentRevision { document_id: "doc".into(), revision_id: "doc-r1".into() }]
    }

    fn pull_request_targets() -> Vec<alondra_domain_model::DeliveryTarget> {
        vec![alondra_domain_model::DeliveryTarget::PullRequest { pr_id: "pr".into(), head: "abc".into() }]
    }

    #[test]
    fn accepting_a_held_plan_says_the_plan_is_approved() {
        let state = accepting_card("hold-1", None);
        assert_eq!(accept_title(&state, "hold-1", Lang::En), "Plan approved.");
        assert_eq!(accept_title(&state, "hold-1", Lang::Es), "Plan aprobado.");
    }

    #[test]
    fn accepting_a_document_says_the_document_is_accepted() {
        let state = accepting_card("doc-card", Some(document_targets()));
        assert_eq!(accept_title(&state, "doc-card", Lang::En), "Document accepted.");
        assert_eq!(accept_title(&state, "doc-card", Lang::Es), "Documento aceptado.");
    }

    #[test]
    fn accepting_a_result_says_the_result_is_accepted() {
        let state = accepting_card("result", Some(pull_request_targets()));
        assert_eq!(accept_title(&state, "result", Lang::En), "Result accepted.");
        assert_eq!(accept_title(&state, "result", Lang::Es), "Resultado aceptado.");
    }

    // 2026-11-21: an accepted report came back to the inbox once its acceptance was taken back, and
    // its Seen button answered "You already answered this." while the card stayed open.
    #[test]
    fn a_result_whose_acceptance_was_taken_back_is_accepted_again_and_only_a_standing_one_is_answered() {
        use alondra_domain_model::{Acceptance, DeliveryTarget};
        let mut state = accepting_card("result", Some(vec![DeliveryTarget::Text { text: "The report".into() }]));
        let accept = ActionId::new(Verb::Accept, "result", 1, None).unwrap();
        let request = ActionRequest {
            protocol: VIEWS_PROTOCOL, command_id: "5f0c2d9e-8d0b-4c71-9b0e-2b6f5d8f1a10".into(),
            data_epoch: "epoch".into(), client: "ios".into(), lang: "en".into(),
            action_id: accept.to_string(), option_id: None, input: ActionInput::default(),
        };
        let mut accepted = |valid: bool| {
            let InteractionPayload::Delivery { acceptance, .. } = &mut state.interactions.get_mut(&"result".into()).unwrap().payload else { unreachable!() };
            *acceptance = Some(Acceptance { user_id: "device:1".into(), at_revision: 1, valid });
            (mapped(&state, &accept, &request, &[], Lang::En), unavailable(&state, &accept))
        };
        let (taken_back, _) = accepted(false);
        let Some((Command::AcceptDelivery { presentation_id, .. }, stamp)) = taken_back else { panic!("the open result is accepted again") };
        assert_eq!((presentation_id.0.as_str(), stamp.as_str()), ("result", "Seen"));
        let (standing, why) = accepted(true);
        assert!(standing.is_none(), "a standing acceptance is not accepted twice");
        assert_eq!(why, Refusal::AlreadyAnswered);
    }

    struct ActionHome(crate::test_support::Directory);
    impl Drop for ActionHome {
        fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
    }

    fn action_home() -> (ActionHome, std::sync::Arc<dyn alondra_engine_ports::Runtime>, std::sync::Arc<crate::client_routes::Client>) {
        let home = crate::test_support::Directory::new();
        std::fs::create_dir(&home).unwrap();
        let domain = std::sync::Arc::new(crate::engine_tests::open(&home).unwrap());
        let client = crate::client_routes::Client::open(domain.clone(), &home, Default::default());
        (ActionHome(home), domain, client)
    }

    fn action_request(domain: &dyn alondra_engine_ports::Runtime, command_id: &str, lang: &str,
        action_id: String, option_id: Option<&str>, fields: Value) -> ActionRequest {
        ActionRequest {
            protocol: VIEWS_PROTOCOL,
            command_id: command_id.into(),
            data_epoch: domain.state().data_epoch.0.clone(),
            client: "ios".into(),
            lang: lang.into(),
            action_id,
            option_id: option_id.map(str::to_owned),
            input: ActionInput {
                fields: fields.as_object().cloned().unwrap_or_default().into_iter().collect(),
                ..Default::default()
            },
        }
    }

    #[tokio::test]
    async fn an_independent_local_action_finishes_while_a_node_close_waits() {
        use std::future::Future;
        use std::task::{Context, Poll, Waker};
        let (home, domain, client) = action_home();
        apply_seed_command(&*domain, Actor::System, "register-agent", Command::RegisterAgent {
            agent_id: "agent-a".into(), name: "Agent A".into(), at: 0
        });
        let sessions = std::sync::Arc::new(HeldClose { removes:Default::default(), listed:true.into(), release:tokio::sync::Semaphore::new(0) });
        client.use_sessions(sessions.clone());
        let state = domain.state();
        let close = pacing_request(&state, Verb::Close, "agent-a", "", "en");
        let mut first = Box::pin(execute(&*domain, &client, &home.0, "test-device", close, None, || Ok(())));
        let mut context = Context::from_waker(Waker::noop());
        assert!(first.as_mut().poll(&mut context).is_pending());
        assert_eq!(sessions.removes.load(std::sync::atomic::Ordering::Relaxed), 1, "the close entered node removal before waiting");
        let limit = pacing_request(&state, Verb::SetLimit, "limit", "4", "en");
        let mut independent = Box::pin(execute(&*domain, &client, &home.0, "test-device", limit,
            None, || Ok(())));
        let Poll::Ready(reply) = independent.as_mut().poll(&mut context) else {
            panic!("a close waiting for its node must not block an independent local action");
        };
        assert_eq!(reply.status(), StatusCode::OK);
        assert!(std::fs::read_to_string(alondra_core::options::path_in(&home.0)).unwrap()
            .contains("max_working_nodes = 4"));
        sessions.release.add_permits(1);
        let Poll::Ready(reply) = first.as_mut().poll(&mut context) else {
            panic!("the released close must complete");
        };
        assert_eq!(reply.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn a_message_to_a_task_with_no_node_is_kept_in_order_for_the_node_that_starts_it() {
        let (home, domain, client) = action_home();
        apply_seed_command(&*domain, Actor::User { user_id: "user".into() }, "create-request", Command::CreateRequest {
            request_id: "request".into(), body: "Work".into(), auto_merge: false, maintenance: false, message: false,
        });
        apply_seed_command(&*domain, Actor::Orchestrator { generation: 0 }, "create-task", Command::CreateTask { priority: Default::default(), plan_items: None, continues: None,
            task_id: "task-a".into(), request_id: "request".into(), title: "Work".into(),
            agent_id: None, review_prs: false, dependencies: Default::default(), stack: None,
            launch: Some(alondra_domain_model::LaunchPlan::new("node", "/tmp")),
        });
        apply_seed_command(&*domain, Actor::System, "unrelated-node", Command::RegisterAgent {
            agent_id: "task-a".into(), name: "Unrelated node".into(), at: 0,
        });
        for (text, lang, stamp) in [("Keep the old API", "en", "Message kept: the task's node reads it when it starts"),
            ("Then update the docs", "es", "Mensaje guardado: el nodo de la tarea lo lee al arrancar")] {
            let mut request = pacing_request(&domain.state(), Verb::TaskMsg, "task-a", "", lang);
            request.input.text = Some(text.into());
            let reply = execute(&*domain, &client, &home.0, "test-device", request.clone(), None, || Ok(())).await;
            let bytes = axum::body::to_bytes(reply.into_body(), 1024 * 1024).await.unwrap();
            let retry = execute(&*domain, &client, &home.0, "test-device", request, None, || Ok(())).await;
            assert_eq!(axum::body::to_bytes(retry.into_body(), 1024 * 1024).await.unwrap(), bytes, "a retry returns the receipt");
            let reply: Value = serde_json::from_slice(&bytes).unwrap();
            assert_eq!((reply["outcome"].as_str(), reply["stamp"].as_str()), (Some("applied"), Some(stamp)), "{reply}");
        }
        let state = domain.state();
        let task = TaskId("task-a".into());
        assert!(state.tasks[&task].agent_id.is_none(), "a message starts no node");
        let told: Vec<&str> = state.lifecycle_journal[&task].iter().filter_map(|record| match record {
            alondra_domain_model::LifecycleRecord::Told { text: Some(text), .. } => Some(text.as_str()),
            _ => None,
        }).collect();
        assert_eq!(told.len(), 2, "{told:?}");
        assert!(told[0].contains("[Task task-a “Work”] Keep the old API") && told[1].contains("[Task task-a “Work”] Then update the docs"), "{told:?}");
        assert_eq!(state.lifecycle_of(&task).unwrap().pending_inputs().len(), 3, "the task starts with its plan, then both messages");
        let mut stale = pacing_request(&state, Verb::TaskMsg, "task-a", "", "es");
        stale.input.text = Some("Too late".into());
        apply_seed_command(&*domain, Actor::User { user_id: "user".into() }, "cancel-task", Command::CancelTask { task_id: task.clone(), reason: None });
        let before = domain.state().lifecycle_journal.read(&task).unwrap();
        let reply = execute_action(&*domain, &client, &home.0, "test-device", stale, None, || Ok(())).await.unwrap();
        assert_eq!(reply["outcome"], "no_longer_available", "{reply}");
        assert_eq!(reply["message"], "Esta tarea ya terminó o se canceló.", "it says why: the task ended");
        assert_eq!(domain.state().lifecycle_journal.read(&task).unwrap(), before, "a stale action cannot tell an ended task");
    }

    #[tokio::test]
    async fn simultaneous_local_retries_and_a_lost_reply_close_a_node_only_once() {
        use std::future::Future;
        use std::task::{Context, Poll, Waker};
        let (home, domain, client) = action_home();
        apply_seed_command(&*domain, Actor::System, "register-agent", Command::RegisterAgent {
            agent_id: "agent-a".into(), name: "Agent A".into(), at: 0
        });
        let sessions = std::sync::Arc::new(HeldClose { removes:Default::default(), listed:true.into(), release:tokio::sync::Semaphore::new(0) });
        client.use_sessions(sessions.clone());
        let removes = || sessions.removes.load(std::sync::atomic::Ordering::Relaxed);
        let mut request = pacing_request(&domain.state(), Verb::Close, "agent-a", "", "en");
        let mut first = Box::pin(execute(&*domain, &client, &home.0, "test-device", request.clone(), None, || Ok(())));
        let mut retry = Box::pin(execute(&*domain, &client, &home.0, "test-device", request.clone(), None, || Ok(())));
        let mut context = Context::from_waker(Waker::noop());
        assert!(first.as_mut().poll(&mut context).is_pending());
        assert_eq!(removes(), 1);
        assert!(retry.as_mut().poll(&mut context).is_pending());
        assert_eq!(removes(), 1);
        sessions.release.add_permits(1);
        let Poll::Ready(reply) = first.as_mut().poll(&mut context) else { panic!("close not completed"); };
        drop(reply);
        let Poll::Ready(reply) = retry.as_mut().poll(&mut context) else { panic!("coalesced retry not completed"); };
        assert_eq!(reply.status(), StatusCode::OK);
        let reply = axum::body::to_bytes(reply.into_body(), 1024 * 1024).await.unwrap();
        let replay = execute(&*domain, &client, &home.0, "test-device", request.clone(), None, || Ok(())).await;
        assert_eq!(axum::body::to_bytes(replay.into_body(), 1024 * 1024).await.unwrap(), reply);
        request.input.text = Some("Different input".into());
        let conflict = execute(&*domain, &client, &home.0, "test-device", request, None, || Ok(())).await;
        assert_eq!(conflict.status(), StatusCode::CONFLICT);
        assert_eq!(removes(), 1);
    }

    #[tokio::test]
    async fn a_cached_local_action_rechecks_device_approval() {
        let (home, domain, client) = action_home();
        let request = pacing_request(&domain.state(), Verb::SetLimit, "limit", "4", "en");
        assert_eq!(execute(&*domain, &client, &home.0, "test-device", request.clone(), None, || Ok(())).await.status(), StatusCode::OK);
        let denied = execute(&*domain, &client, &home.0, "test-device", request, None,
            || anyhow::bail!("device approval was revoked")).await;
        assert_eq!(denied.status(), StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn local_receipts_do_not_cross_domain_homes() {
        let (first_home, first_domain, first_client) = action_home();
        let (second_home, second_domain, second_client) = action_home();
        let request = pacing_request(&first_domain.state(), Verb::SetLimit, "limit", "4", "en");
        assert_eq!(execute(&*first_domain, &first_client, &first_home.0, "test-device", request.clone(), None, || Ok(())).await.status(), StatusCode::OK);
        let mut other = pacing_request(&second_domain.state(), Verb::SetLimit, "limit", "6", "en");
        other.command_id = request.command_id;
        assert_eq!(execute(&*second_domain, &second_client, &second_home.0, "test-device", other, None, || Ok(())).await.status(), StatusCode::OK);
        assert!(std::fs::read_to_string(alondra_core::options::path_in(&second_home.0)).unwrap().contains("max_working_nodes = 6"));
    }

    #[tokio::test]
    async fn local_external_execution_is_bounded_and_a_finished_action_releases_capacity() {
        use std::future::Future;
        use std::task::{Context, Poll, Waker};
        let (home, domain, client) = action_home();
        for agent in ["agent-a", "agent-b"] {
            apply_seed_command(&*domain, Actor::System, &format!("register-{agent}"), Command::RegisterAgent {
                agent_id: agent.into(), name: agent.into(), at: 0
            });
        }
        let sessions = std::sync::Arc::new(HeldClose { removes:Default::default(), listed:true.into(), release:tokio::sync::Semaphore::new(0) });
        client.use_sessions(sessions.clone());
        let state = domain.state();
        let close_a = pacing_request(&state, Verb::Close, "agent-a", "", "en");
        let close_b = pacing_request(&state, Verb::Close, "agent-b", "", "en");
        let mut first = Box::pin(execute(&*domain, &client, &home.0, "test-device", close_a, None, || Ok(())));
        let mut second = Box::pin(execute(&*domain, &client, &home.0, "test-device", close_b, None, || Ok(())));
        let mut context = Context::from_waker(Waker::noop());
        assert!(first.as_mut().poll(&mut context).is_pending());
        assert!(second.as_mut().poll(&mut context).is_pending());
        assert_eq!(sessions.removes.load(std::sync::atomic::Ordering::Relaxed), 2, "both closes hold a worker");
        let limit = pacing_request(&state, Verb::SetLimit, "limit", "4", "en");
        let mut queued = Box::pin(execute(&*domain, &client, &home.0, "test-device", limit, None, || Ok(())));
        assert!(queued.as_mut().poll(&mut context).is_pending());
        assert!(!alondra_core::options::path_in(&home.0).exists());
        sessions.release.add_permits(1);
        assert!(matches!(first.as_mut().poll(&mut context), Poll::Ready(_)));
        let Poll::Ready(reply) = queued.as_mut().poll(&mut context) else { panic!("capacity was not released"); };
        assert_eq!(reply.status(), StatusCode::OK);
        assert!(second.as_mut().poll(&mut context).is_pending());
        sessions.release.add_permits(1);
        assert!(matches!(second.as_mut().poll(&mut context), Poll::Ready(_)));
    }

    #[tokio::test]
    async fn a_waiting_retry_keeps_its_reply_when_other_commands_evict_the_cache() {
        use std::future::Future;
        use std::task::{Context, Poll, Waker};
        let (home, domain, client) = action_home();
        apply_seed_command(&*domain, Actor::System, "register-agent", Command::RegisterAgent {
            agent_id: "agent-a".into(), name: "Agent A".into(), at: 0
        });
        let sessions = std::sync::Arc::new(HeldClose { removes:Default::default(), listed:true.into(), release:tokio::sync::Semaphore::new(0) });
        client.use_sessions(sessions.clone());
        let request = pacing_request(&domain.state(), Verb::Close, "agent-a", "", "en");
        let mut first = Box::pin(execute(&*domain, &client, &home.0, "test-device", request.clone(), None, || Ok(())));
        let mut retry = Box::pin(execute(&*domain, &client, &home.0, "test-device", request, None, || Ok(())));
        let mut context = Context::from_waker(Waker::noop());
        assert!(first.as_mut().poll(&mut context).is_pending());
        assert!(retry.as_mut().poll(&mut context).is_pending());
        sessions.release.add_permits(1);
        let Poll::Ready(reply) = first.as_mut().poll(&mut context) else { panic!("close not completed"); };
        let reply = axum::body::to_bytes(reply.into_body(), 1024 * 1024).await.unwrap();
        sessions.listed.store(true, std::sync::atomic::Ordering::Relaxed);
        let newer = tokio::time::Instant::now() + std::time::Duration::from_secs(1);
        for index in 0..1024 {
            domain.local_actions().remember(("other-device".into(), index.to_string()), LocalActionReceipt {
                digest: [0; 32], reply: json!({}), at: newer,
            });
        }
        let Poll::Ready(retried) = retry.as_mut().poll(&mut context) else { panic!("cache eviction redispatched a waiting retry"); };
        assert_eq!(retried.status(), StatusCode::OK);
        assert_eq!(axum::body::to_bytes(retried.into_body(), 1024 * 1024).await.unwrap(), reply);
        assert_eq!(sessions.removes.load(std::sync::atomic::Ordering::Relaxed), 1);
    }

    #[tokio::test]
    async fn different_commands_cannot_reply_to_the_same_stale_information_card() {
        let (home, domain, client) = action_home();
        apply_seed_command(&*domain, Actor::System, "register-agent", Command::RegisterAgent {
            agent_id: "agent-a".into(), name: "Agent A".into(), at: 0
        });
        apply_seed_command(&*domain, Actor::User { user_id:"user".into() }, "request", Command::CreateRequest {
            request_id:"request".into(), body:"Work".into(), message:false, auto_merge:false, maintenance:false,
        });
        apply_seed_command(&*domain, Actor::Orchestrator { generation: 0 }, "task", Command::CreateTask { priority: Default::default(), plan_items: None, continues: None,
            task_id:"task".into(), request_id:"request".into(), title:"Work".into(), agent_id:Some("agent-a".into()),
            review_prs:false, dependencies:Default::default(), stack:None,
            launch: Some(alondra_domain_model::LaunchPlan::new("node", "/tmp")),
        });
        alondra_engine_kernel::domain_store::admit_through_sdk_with_host(domain.kernel(), &"task".into(), "agent-a", "alondra-sdk");
        apply_seed_command(&*domain, Actor::System, "info", Command::PublishInformation {
            attachments:vec![], interaction_id:"info".into(), scope:alondra_domain_model::Scope::Task { task_id:"task".into() },
            recipient:alondra_domain_model::Recipient::User, body:"Update".into(),
            card:alondra_domain_model::CardSpec::derived(alondra_domain_model::CardKind::Know, "Read the update"),
        });
        let state = domain.state();
        let mut request = pacing_request(&state, Verb::Reply, "info", "", "en");
        request.input.text = Some("First reply".into());
        let mut other = pacing_request(&state, Verb::Reply, "info", "", "en");
        other.input.text = Some("Stale reply".into());
        let reply = execute(&*domain, &client, &home.0, "test-device", request, None, || Ok(())).await;
        let body: Value = serde_json::from_slice(&axum::body::to_bytes(reply.into_body(), 1024 * 1024).await.unwrap()).unwrap();
        assert_eq!(body["outcome"], "applied", "{body}");
        let after = domain.state();
        let pending = after.tasks[&alondra_domain_model::TaskId::from("task")].pending_user_inputs.clone();
        assert_eq!(pending.len(), 1);
        assert!(alondra_domain_model::ReadIndex::build(&after).waiting_card(&"info".into()).is_none(), "the reply read the update");
        let reply = execute(&*domain, &client, &home.0, "test-device", other, None, || Ok(())).await;
        let body: Value = serde_json::from_slice(&axum::body::to_bytes(reply.into_body(), 1024 * 1024).await.unwrap()).unwrap();
        assert_eq!(body["outcome"], "no_longer_available");
        assert_eq!(domain.state().tasks[&alondra_domain_model::TaskId::from("task")].pending_user_inputs, pending);
    }

    struct HeldClose {
        removes: std::sync::atomic::AtomicUsize,
        listed: std::sync::atomic::AtomicBool,
        release: tokio::sync::Semaphore,
    }
    impl alondra_engine_ports::node_close::Sessions for HeldClose {
        fn claude<'a>(&'a self, args: Vec<String>) -> alondra_engine_ports::node_close::Answer<'a, Result<crate::node_close::Ran, String>> {
            Box::pin(async move {
                use std::sync::atomic::Ordering;
                match args[0].as_str() {
                    "agents" => Ok(crate::node_close::Ran::ok(if self.listed.load(Ordering::Relaxed) { json!([{"id":"agent-a"}, {"id":"agent-b"}]).to_string() } else { "[]".into() })),
                    "rm" => {
                        self.removes.fetch_add(1, Ordering::Relaxed);
                        self.release.acquire().await.unwrap().forget();
                        self.listed.store(false, Ordering::Relaxed);
                        Ok(crate::node_close::Ran::ok("removed agent-a"))
                    },
                    _ => panic!("unexpected synthetic session operation"),
                }
            })
        }
        fn leftovers<'a>(&'a self, _: &'a str) -> alondra_engine_ports::node_close::Answer<'a, Option<String>> {
            Box::pin(async { None })
        }
    }

    #[tokio::test]
    async fn distinct_close_commands_do_not_remove_one_node_concurrently() {
        use std::future::Future;
        use std::task::{Context, Poll, Waker};
        let (home, domain, client) = action_home();
        apply_seed_command(&*domain, Actor::System, "register-agent", Command::RegisterAgent {
            agent_id:"agent-a".into(), name:"Agent A".into(), at: 0
        });
        let sessions = std::sync::Arc::new(HeldClose { removes:Default::default(), listed:true.into(), release:tokio::sync::Semaphore::new(0) });
        client.use_sessions(sessions.clone());
        let state = domain.state();
        let first_request = pacing_request(&state, Verb::Close, "agent-a", "", "en");
        let second_request = pacing_request(&state, Verb::Close, "agent-a", "", "en");
        let mut first = Box::pin(execute(&*domain, &client, &home.0, "test-device", first_request, None, || Ok(())));
        let mut second = Box::pin(execute(&*domain, &client, &home.0, "test-device", second_request, None, || Ok(())));
        let mut context = Context::from_waker(Waker::noop());
        assert!(first.as_mut().poll(&mut context).is_pending());
        assert!(second.as_mut().poll(&mut context).is_pending());
        assert_eq!(sessions.removes.load(std::sync::atomic::Ordering::Relaxed), 1, "both commands entered node removal");
        let limit = pacing_request(&state, Verb::SetLimit, "limit", "4", "en");
        let mut independent = Box::pin(execute(&*domain, &client, &home.0, "test-device", limit, None, || Ok(())));
        assert!(matches!(independent.as_mut().poll(&mut context), Poll::Ready(_)), "waiting for a node close consumed another executor");
        sessions.release.add_permits(1);
        assert!(matches!(first.as_mut().poll(&mut context), Poll::Ready(_)));
        assert!(matches!(second.as_mut().poll(&mut context), Poll::Ready(_)));
        assert_eq!(sessions.removes.load(std::sync::atomic::Ordering::Relaxed), 1);
    }

    #[tokio::test]
    async fn local_orchestrator_decisions_share_one_resource_lane() {
        use std::future::Future;
        use std::task::{Context, Waker};
        struct DecisionThread {
            resume: Option<std::sync::mpsc::Sender<()>>,
            thread: Option<std::thread::JoinHandle<Response>>,
        }
        impl Drop for DecisionThread {
            fn drop(&mut self) {
                if let Some(resume) = self.resume.take() { let _ = resume.send(()); }
                if let Some(thread) = self.thread.take() { let _ = thread.join(); }
            }
        }
        let (home, domain, client) = action_home();
        let runtime = crate::domain_orchestrator::Runtime {
            active_run:Some(crate::domain_orchestrator::Run { id:"run".into(), message_ids:vec![], attempts:vec![], started_at:0, spawned:true, replans_only: false }),
            ..Default::default()
        };
        std::fs::write(home.0.join(crate::domain_orchestrator::FILE), serde_json::to_vec(&runtime).unwrap()).unwrap();
        let state = domain.state();
        let mut first_request = pacing_request(&state, Verb::OrchStop, "orchestrator", "", "en");
        first_request.action_id = ActionId::new(Verb::OrchStop, "orchestrator", state.revision, Some("run".into())).unwrap().to_string();
        let mut second_request = first_request.clone();
        second_request.command_id = pacing_request(&state, Verb::OrchStop, "orchestrator", "", "en").command_id;
        let (entered_tx, entered_rx) = std::sync::mpsc::channel();
        let (resume_tx, resume_rx) = std::sync::mpsc::channel();
        let (thread_domain, thread_client, thread_home) = (domain.clone(), client.clone(), home.0.to_path_buf());
        let thread = std::thread::spawn(move || {
            let calls = std::sync::atomic::AtomicUsize::new(0);
            let resume = std::sync::Mutex::new(resume_rx);
            tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(execute(
                &*thread_domain, &thread_client, &thread_home, "test-device", first_request, None, || {
                    if calls.fetch_add(1, std::sync::atomic::Ordering::Relaxed) == 1 {
                        entered_tx.send(()).unwrap();
                        resume.lock().unwrap().recv().unwrap();
                    }
                    Ok(())
                }))
        });
        let mut owner = DecisionThread { resume:Some(resume_tx), thread:Some(thread) };
        entered_rx.recv().unwrap();
        let mut second = Box::pin(execute(&*domain, &client, &home.0, "test-device", second_request, None, || Ok(())));
        let mut context = Context::from_waker(Waker::noop());
        assert!(second.as_mut().poll(&mut context).is_pending(), "a second decision entered the shared runtime transaction");
        owner.resume.take().unwrap().send(()).unwrap();
        assert_eq!(owner.thread.take().unwrap().join().unwrap().status(), StatusCode::OK);
        assert_eq!(second.await.status(), StatusCode::OK);
        assert!(crate::domain_orchestrator::load(&home.0).unwrap().cancel_requested);
    }

    #[tokio::test]
    async fn full_local_admission_rejects_without_dispatching_or_leaving_an_ambiguous_wait() {
        use std::future::Future;
        use std::task::{Context, Poll, Waker};
        let (home, domain, client) = action_home();
        apply_seed_command(&*domain, Actor::System, "agent", Command::RegisterAgent { agent_id:"agent-a".into(), name:"Agent".into(), at: 0 });
        let sessions = std::sync::Arc::new(HeldClose { removes:Default::default(), listed:true.into(), release:tokio::sync::Semaphore::new(0) });
        client.use_sessions(sessions.clone());
        let removes = || sessions.removes.load(std::sync::atomic::Ordering::Relaxed);
        let full = domain.local_actions().slots.clone().acquire_many_owned(1024).await.unwrap();
        let request = pacing_request(&domain.state(), Verb::Close, "agent-a", "", "en");
        let mut pending = Box::pin(execute(&*domain, &client, &home.0, "test-device", request.clone(), None, || Ok(())));
        let mut context = Context::from_waker(Waker::noop());
        let Poll::Ready(reply) = pending.as_mut().poll(&mut context) else { panic!("capacity created an unregistered ambiguous wait"); };
        assert_eq!(reply.status(), StatusCode::OK);
        let body: Value = serde_json::from_slice(&axum::body::to_bytes(reply.into_body(), 1024 * 1024).await.unwrap()).unwrap();
        assert_eq!(body["outcome"], "rejected");
        assert_eq!(body["code"], "busy");
        assert_eq!(body["result"]["kind"], "refused");
        assert_eq!(removes(), 0);
        drop(full);
        let mut retry = Box::pin(execute(&*domain, &client, &home.0, "test-device", request, None, || Ok(())));
        assert!(retry.as_mut().poll(&mut context).is_pending());
        assert_eq!(removes(), 1);
        sessions.release.add_permits(1);
        assert!(matches!(retry.as_mut().poll(&mut context), Poll::Ready(_)));
    }

    #[tokio::test]
    async fn a_message_waits_for_its_node_close_without_blocking_an_independent_action() {
        use std::future::Future;
        use std::task::{Context, Poll, Waker};
        let (home, domain, client) = action_home();
        apply_seed_command(&*domain, Actor::System, "agent", Command::RegisterAgent { agent_id:"agent-a".into(), name:"Agent".into(), at: 0 });
        let sessions = std::sync::Arc::new(HeldClose { removes:Default::default(), listed:true.into(), release:tokio::sync::Semaphore::new(0) });
        client.use_sessions(sessions.clone());
        let state = domain.state();
        let close = pacing_request(&state, Verb::Close, "agent-a", "", "en");
        let mut message = pacing_request(&state, Verb::Msg, "agent-a", "", "en");
        message.input.text = Some("Do not send into removal".into());
        let mut closing = Box::pin(execute(&*domain, &client, &home.0, "test-device", close, None, || Ok(())));
        let mut sending = Box::pin(execute(&*domain, &client, &home.0, "test-device", message, None, || Ok(())));
        let mut context = Context::from_waker(Waker::noop());
        assert!(closing.as_mut().poll(&mut context).is_pending());
        assert!(sending.as_mut().poll(&mut context).is_pending(), "a message entered a node during removal");
        let limit = pacing_request(&state, Verb::SetLimit, "limit", "4", "en");
        let mut independent = Box::pin(execute(&*domain, &client, &home.0, "test-device", limit, None, || Ok(())));
        assert!(matches!(independent.as_mut().poll(&mut context), Poll::Ready(_)));
        sessions.release.add_permits(1);
        assert!(matches!(closing.as_mut().poll(&mut context), Poll::Ready(_)));
        let Poll::Ready(reply) = sending.as_mut().poll(&mut context) else { panic!("message did not finish after removal"); };
        let body: Value = serde_json::from_slice(&axum::body::to_bytes(reply.into_body(), 1024 * 1024).await.unwrap()).unwrap();
        assert_eq!(body["outcome"], "rejected");
        assert_eq!(body["code"], "session_unreachable");
    }

    struct HeldPrClose {
        calls: std::sync::atomic::AtomicUsize,
        release: tokio::sync::Semaphore,
    }
    impl crate::client_routes::Github for HeldPrClose {
        fn search_issues<'a>(&'a self, _: &'a [String]) -> alondra_engine_ports::node_close::Answer<'a, Result<Value, String>> { Box::pin(async { Err("not used".into()) }) }
        fn issue_view<'a>(&'a self, _: &'a str, _: u64) -> alondra_engine_ports::node_close::Answer<'a, Result<Value, String>> { Box::pin(async { Err("not used".into()) }) }
        fn close_pr<'a>(&'a self, _: &'a str, _: &'a str, _: u64, _: &'a alondra_domain_model::ProviderPrKey, _: &'a str) -> alondra_engine_ports::node_close::Answer<'a, Result<(), alondra_engine_ports::github::GhFailure>> {
            Box::pin(async move {
                self.calls.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                self.release.acquire().await.unwrap().forget();
                Ok(())
            })
        }
        fn pr_state<'a>(&'a self, _: &'a str, _: &'a str, _: u64) -> alondra_engine_ports::node_close::Answer<'a, Result<alondra_domain_model::PrState, String>> {
            Box::pin(async { Err("not used".into()) })
        }
    }

    #[tokio::test]
    async fn different_delivery_ids_cannot_close_the_same_resolved_pr_concurrently() {
        use std::future::Future;
        use std::task::{Context, Poll, Waker};
        let (home, domain, client) = action_home();
        presented_pr(&*domain);
        present_again(&*domain, "result-latest");
        let github = std::sync::Arc::new(HeldPrClose { calls:Default::default(), release:tokio::sync::Semaphore::new(0) });
        client.use_github(github.clone());
        let state = domain.state();
        let old = pacing_request(&state, Verb::CloseUnmerged, "result", "", "en");
        let current = pacing_request(&state, Verb::CloseUnmerged, "result-latest", "", "en");
        let mut first = Box::pin(execute(&*domain, &client, &home.0, "test-device", old, None, || Ok(())));
        let mut second = Box::pin(execute(&*domain, &client, &home.0, "test-device", current, None, || Ok(())));
        let mut context = Context::from_waker(Waker::noop());
        assert!(first.as_mut().poll(&mut context).is_pending());
        assert!(second.as_mut().poll(&mut context).is_pending());
        assert_eq!(github.calls.load(std::sync::atomic::Ordering::Relaxed), 1, "both delivery IDs entered the same GitHub close");
        github.release.add_permits(1);
        assert!(matches!(first.as_mut().poll(&mut context), Poll::Ready(_)));
        let Poll::Ready(reply) = second.as_mut().poll(&mut context) else { panic!("second close did not finish"); };
        let body: Value = serde_json::from_slice(&axum::body::to_bytes(reply.into_body(), 1024 * 1024).await.unwrap()).unwrap();
        assert_eq!(body["outcome"], "no_longer_available");
        assert_eq!(github.calls.load(std::sync::atomic::Ordering::Relaxed), 1);
        assert!(domain.state().tasks[&"task".into()].cancelled());
    }

    #[tokio::test]
    async fn completed_local_receipts_replay_under_full_admission_with_conflict_and_approval_checks() {
        let (home, domain, client) = action_home();
        let request = pacing_request(&domain.state(), Verb::SetLimit, "limit", "4", "en");
        let original = execute(&*domain, &client, &home.0, "test-device", request.clone(), None, || Ok(())).await;
        let bytes = axum::body::to_bytes(original.into_body(), 1024 * 1024).await.unwrap();
        let body: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(body["outcome"], "applied");
        let _full = domain.local_actions().slots.clone().acquire_many_owned(1024).await.unwrap();
        let recovered = execute(&*domain, &client, &home.0, "test-device", request.clone(), None, || Ok(())).await;
        assert_eq!(axum::body::to_bytes(recovered.into_body(), 1024 * 1024).await.unwrap(), bytes,
            "admission must not replace an available applied receipt with busy");
        let mut different = request.clone();
        different.option_id = Some("6".into());
        assert_eq!(execute(&*domain, &client, &home.0, "test-device", different, None, || Ok(())).await.status(), StatusCode::CONFLICT);
        assert_eq!(execute(&*domain, &client, &home.0, "test-device", request, None,
            || anyhow::bail!("revoked")).await.status(), StatusCode::FORBIDDEN);
        assert!(std::fs::read_to_string(alondra_core::options::path_in(&home.0)).unwrap().contains("max_working_nodes = 4"));
    }

    /// Task `task` held by the sign-in of the Claude account, and its card.
    fn signed_out_task(domain: &dyn alondra_engine_ports::Runtime) -> InteractionId {
        use alondra_core::accounts::{AccountState, AccountStatus, Provider};
        let run = |id: &str, actor: Actor, command: Command| apply_seed_command(domain, actor, id, command);
        run("accounts", Actor::System, Command::RecordAccounts { reserve: alondra_core::usage::default_reserve(), accounts: vec![AccountStatus {
            antigravity: None, provider: Provider::Claude, id: alondra_core::accounts::AccountKey::native(Provider::Claude).account, name: "Personal".into(), state: AccountState::SignedIn, native_identity: None,
            email: None, plan: None, billing: Default::default(), sign_ins: 0, profile: None }] });
        run("agent", Actor::System, Command::RegisterAgent { agent_id: "agent-a".into(), name: "Agent A".into(), at: 0 });
        run("request", Actor::User { user_id: "user".into() }, Command::CreateRequest {
            request_id: "request".into(), body: "Work".into(), auto_merge: false, maintenance: false, message: false });
        run("task", Actor::Orchestrator { generation: 0 }, Command::CreateTask { priority: Default::default(), plan_items: None, continues: None,
            task_id: "task".into(), request_id: "request".into(), title: "Task".into(), agent_id: None, review_prs: false,
            dependencies: Default::default(), stack: None, launch: Some(alondra_domain_model::LaunchPlan::new("node", "/tmp")) });
        alondra_engine_kernel::domain_store::admit_through_sdk(domain.kernel(), &"task".into(), "agent-a");
        let input = domain.state().lifecycle_journal[&"task".into()].iter().find_map(|record| match record {
            alondra_domain_model::LifecycleRecord::Planned { input } => Some(input.clone()), _ => None }).unwrap();
        run("start", Actor::System, Command::RecordRuntimeFacts { task_id: "task".into(), generation: 1, facts: vec![
            alondra_domain_model::RuntimeObservation::ResourceAvailable,
            alondra_domain_model::RuntimeObservation::TurnStarted { turn: "turn-1".into(), input } ] });
        run("expire", Actor::System, Command::RecordTurnBoundary { task_id: "task".into(), generation: 1, turn: "turn-1".into(), failed: None,
            failure: Some(alondra_domain_model::SdkApiFailure { error: "authentication_failed".into(), status: Some(401), resets_at: None, ..Default::default() }) });
        domain.state().sign_in_holds().into_iter().next().unwrap().card
    }

    // 2026-12-31: the user signed in, pressed "I signed in" on a card Alondra had just withdrawn for
    // that same sign-in, and read a red error.
    // spec: usage-hold/signed-out-account-keeps-its-work/pressing-i-signed-in-on-a-card-that-already-ended-is-a-success
    #[tokio::test]
    async fn pressing_i_signed_in_on_a_card_that_already_ended_is_a_success() {
        const SIGNED_IN: &str = "signed_in";
        for already_pressed in [false, true] {
            let (home, domain, client) = action_home();
            let card = signed_out_task(&*domain);
            let action = ActionId::new(Verb::Ans, &card.0, domain.state().interactions[&card].revision, None).unwrap().to_string();
            if already_pressed {
                let first = action_request(&*domain, "5f0c2d9e-8d0b-4c71-9b0e-2b6f5d8f1a10", "es", action.clone(), Some(SIGNED_IN), json!({}));
                let first = execute_action(&*domain, &client, &home.0, "test-device", first, None, || Ok(())).await.unwrap();
                assert_eq!(first["outcome"], "applied", "{first}");
            } else {
                let account = alondra_core::accounts::AccountKey::native(alondra_core::accounts::Provider::Claude);
                apply_seed_command(&*domain, Actor::System, "worked", Command::RecordSessionWorked { account, cards: vec![card.clone()] });
            }
            let settled = domain.state().revision;
            for (id, lang, stamp) in [("7a1d3c5e-2b4f-4a6c-8d9e-0f1a2b3c4d5e", "es", "Ya estaba hecho"), ("7a1d3c5e-2b4f-4a6c-8d9e-0f1a2b3c4d5f", "en", "Already done")] {
                let late = action_request(&*domain, id, lang, action.clone(), Some(SIGNED_IN), json!({}));
                let late = execute_action(&*domain, &client, &home.0, "test-device", late, None, || Ok(())).await.unwrap();
                assert_eq!((late["outcome"].as_str(), late["stamp"].as_str()), (Some("applied"), Some(stamp)), "already pressed {already_pressed}: {late}");
            }
            let mut written = action_request(&*domain, "7a1d3c5e-2b4f-4a6c-8d9e-0f1a2b3c4d60", "es", action.clone(), Some(SIGNED_IN), json!({}));
            written.input.text = Some("Use the other account".into());
            let written = execute_action(&*domain, &client, &home.0, "test-device", written, None, || Ok(())).await.unwrap();
            assert_ne!(written["outcome"], "applied", "words that reach nobody are never said to have arrived: {written}");
            assert_eq!(domain.state().revision, settled, "a late press changes nothing");
        }
    }

    #[tokio::test]
    async fn an_answered_question_is_no_longer_available() {
        use alondra_domain_model::{Recipient, Scope, QuestionOption};
        let (home, domain, client) = action_home();
        let user = Actor::User { user_id: "user".into() };
        apply_seed_command(&*domain, Actor::System, "register-agent", Command::RegisterAgent {
            agent_id: "agent-a".into(), name: "Agent A".into(), at: 0
        });
        apply_seed_command(&*domain, user.clone(), "create-request", Command::CreateRequest {
            request_id: "request".into(), body: "Work".into(), auto_merge: false, maintenance: false, message: false,
        });
        apply_seed_command(&*domain, Actor::Orchestrator { generation: 0 }, "create-task", Command::CreateTask { priority: Default::default(), plan_items: None, continues: None,
            task_id: "task".into(), request_id: "request".into(), title: "Task".into(),
            agent_id: Some("agent-a".into()), review_prs: false, dependencies: Default::default(), stack: None,
            launch: Some(alondra_domain_model::LaunchPlan::new("node", "/tmp")),
        });
        apply_seed_command(&*domain, Actor::Agent { agent_id: "agent-a".into() }, "ask", Command::AskQuestion {
            attachments: vec![], interaction_id: "question".into(), scope: Scope::Task { task_id: "task".into() },
            recipient: Recipient::User, body: "Ship it?".into(), blocking: true,
            options: vec![QuestionOption { id: "yes".into(), label: "Yes".into(), description: None }], card: alondra_domain_model::CardSpec::derived(alondra_domain_model::CardKind::Provide, "Answer the question"),
        });
        let state = domain.state();
        let revision = state.interactions[&"question".into()].revision;
        let action = ActionId::new(Verb::Ans, "question", revision, None).unwrap().to_string();
        let first = action_request(&*domain, "5f0c2d9e-8d0b-4c71-9b0e-2b6f5d8f1a10", "en", action.clone(), Some("yes"), json!({}));
        let applied = execute_action(&*domain, &client, &home.0, "test-device", first, None, || Ok(())).await.unwrap();
        assert_eq!(applied["outcome"], "applied", "{applied}");
        let revision_after_answer = domain.state().revision;
        let second = action_request(&*domain, "7a1d3c5e-2b4f-4a6c-8d9e-0f1a2b3c4d5e", "en", action, Some("yes"), json!({}));
        let stale = execute_action(&*domain, &client, &home.0, "test-device", second, None, || Ok(())).await.unwrap();
        assert_eq!(stale["outcome"], "no_longer_available", "{stale}");
        assert_eq!(domain.state().revision, revision_after_answer, "the second answer changes nothing");
    }

    // spec: app-resend/delivery/the-text-of-an-answer-to-a-card-that-is-no-longer-open-is-not-lost
    #[tokio::test]
    async fn a_superseded_question_ends_repeated_answers_without_new_work_or_duplicate_cards() {
        use alondra_domain_model::{Recipient, Scope, QuestionOption, CardSpec, CardKind, ReadIndex};
        let (home, domain, client) = action_home();
        apply_seed_command(&*domain, Actor::System, "register-agent", Command::RegisterAgent {
            agent_id: "agent-a".into(), name: "Agent A".into(), at: 0,
        });
        apply_seed_command(&*domain, Actor::User { user_id: "user".into() }, "request", Command::CreateRequest {
            request_id: "request".into(), body: "Work".into(), auto_merge: false, maintenance: false, message: false,
        });
        apply_seed_command(&*domain, Actor::Orchestrator { generation: 0 }, "task", Command::CreateTask { priority: Default::default(),
            task_id: "task".into(), request_id: "request".into(), title: "Task".into(), agent_id: Some("agent-a".into()),
            review_prs: false, dependencies: Default::default(), stack: None, plan_items: None, continues: None,
            launch: Some(alondra_domain_model::LaunchPlan::new("node", "/synthetic/repository")),
        });
        let ask = |id: &str, replaces: Option<&str>| {
            let mut card = CardSpec::new(CardKind::Decide, "Choose the name").why("The release needs a name");
            card.replaces = replaces.map(Into::into);
            Command::AskQuestion { attachments: vec![], interaction_id: id.into(),
                scope: Scope::Task { task_id: "task".into() }, recipient: Recipient::User, body: "Choose the name".into(),
                blocking: true, options: vec![
                    QuestionOption { id: "atlas".into(), label: "Atlas".into(), description: Some("Use Atlas".into()) },
                    QuestionOption { id: "borealis".into(), label: "Borealis".into(), description: Some("Use Borealis".into()) },
                ], card }
        };
        apply_seed_command(&*domain, Actor::Agent { agent_id: "agent-a".into() }, "ask-old", ask("old", None));
        let revision = domain.state().interactions[&InteractionId::from("old")].revision;
        let action = ActionId::new(Verb::Ans, "old", revision, None).unwrap().to_string();
        apply_seed_command(&*domain, Actor::Agent { agent_id: "agent-a".into() }, "ask-new", ask("new", Some("old")));
        let before = domain.state().revision;
        for index in 1..=67 {
            let request = action_request(&*domain, &format!("10000000-0000-4000-8000-{index:012}"), "es",
                action.clone(), Some("atlas"), json!({}));
            let reply = execute_action(&*domain, &client, &home.0, "test-device", request, None, || Ok(())).await.unwrap();
            assert_eq!(reply["outcome"], "no_longer_available", "{reply}");
            assert_eq!(reply["replaced_by"], "new", "the reply names the card that waits instead: {reply}");
            assert_eq!(domain.state().revision, before);
        }
        apply_seed_command(&*domain, Actor::Agent { agent_id: "agent-a".into() }, "ask-newest", ask("newest", Some("new")));
        let retried = |command: &'static str| {
            let request = action_request(&*domain, command, "es", action.clone(), Some("atlas"), json!({}));
            execute_action(&*domain, &client, &home.0, "test-device", request, None, || Ok(()))
        };
        assert_eq!(retried("20000000-0000-4000-8000-000000000001").await.unwrap()["replaced_by"], "newest", "it follows every replacement");
        apply_seed_command(&*domain, Actor::Agent { agent_id: "agent-a".into() }, "withdraw", Command::Withdraw { interaction_id: "newest".into() });
        let withdrawn = retried("20000000-0000-4000-8000-000000000002").await.unwrap();
        assert_eq!(withdrawn["outcome"], "no_longer_available", "{withdrawn}");
        assert!(withdrawn.get("replaced_by").is_none(), "nothing waits in its place: {withdrawn}");
        apply_seed_command(&*domain, Actor::Agent { agent_id: "agent-a".into() }, "ask-again", ask("new-again", None));
        let state = domain.state();
        let index = ReadIndex::build(&state);
        assert_eq!(index.waiting().iter().map(|item| item.id.as_str()).collect::<Vec<_>>(), ["interaction:new-again"]);
        assert!(state.interactions[&InteractionId::from("old")].withdrawn);
        assert!(!domain.store().lock().unwrap().pending_messages().unwrap().iter()
            .any(|message| message.recipient_kind == "agent" && message.interaction_id.as_deref() == Some("old")));
    }

    /// A read of GitHub confirmed which pull request each registered one is, at its own address:
    /// what the watcher's first round leaves before anyone acts on a card.
    pub(crate) fn checked_on_github(domain: &dyn alondra_engine_ports::Runtime) {
        let state = domain.state();
        for pr in state.pull_requests.values().filter(|pr| pr.is_tracked() && pr.identity.is_unverified()) {
            apply_seed_command(domain, Actor::System, &format!("checked-{}", pr.id), Command::ObservePrAddress { pr_id: pr.id.clone(),
                read: alondra_domain_model::PrRead::Address { repository: pr.repository.clone() }, read_started_at: 1_000,
                verdict: alondra_domain_model::PrAddressVerdict::Confirmed { key: crate::domain_merges::fake_key(pr.number),
                    locator: alondra_domain_model::ProviderLocator(format!("PR_{}", pr.number)), current_repository: pr.repository.clone(), branch: None } });
        }
    }

    pub(crate) fn presented_pr(domain: &dyn alondra_engine_ports::Runtime) {
        presented_pr_at(domain, "0123456789abcdef");
    }

    fn presented_pr_at(domain: &dyn alondra_engine_ports::Runtime, head: &str) {
        use alondra_domain_model::DeliveryTarget;
        let user = Actor::User { user_id: "user".into() };
        let agent = Actor::Agent { agent_id: "agent-a".into() };
        apply_seed_command(domain, Actor::System, "register-agent", Command::RegisterAgent {
            agent_id: "agent-a".into(), name: "Agent A".into(), at: 0
        });
        apply_seed_command(domain, user.clone(), "create-request", Command::CreateRequest {
            request_id: "request".into(), body: "Work".into(), auto_merge: false, maintenance: false, message: false,
        });
        apply_seed_command(domain, Actor::Orchestrator { generation: 0 }, "create-task", Command::CreateTask { priority: Default::default(), plan_items: None, continues: None,
            task_id: "task".into(), request_id: "request".into(), title: "Task".into(),
            agent_id: Some("agent-a".into()), review_prs: false, dependencies: Default::default(), stack: None,
            launch: Some(alondra_domain_model::LaunchPlan::new("node", "/tmp")),
        });
        apply_seed_command(domain, agent.clone(), "register-pr", Command::RegisterPr {
            task_id: "task".into(), pr_id: "pr".into(), host: "github.com".into(), repository: "me/app".into(),
            number: 7, head: head.into(), base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None
        });
        apply_seed_command(domain, agent, "present", Command::PresentResult {
            checklist: Vec::new(),
            attachments: vec![], task_id: "task".into(), interaction_id: "result".into(), body: "Ready".into(),
            targets: vec![DeliveryTarget::PullRequest { pr_id: "pr".into(), head: head.into() }],
            is_final: true, nothing_to_review: false, card: alondra_domain_model::CardSpec::delivery("Review the result", &[], true),
        });
        checked_on_github(domain);
        apply_seed_command(domain, Actor::System, "merge-verdict", Command::ObserveMergeVerdict {
            pr_id: "pr".into(), head: head.into(), verdict: alondra_domain_model::MergeVerdict::mergeable(),
        });
    }

    fn waits_for_the_user(domain: &dyn alondra_engine_ports::Runtime) -> bool {
        !domain.read().index().waiting().is_empty()
    }

    #[tokio::test]
    async fn resolving_conflicts_or_asking_about_a_presented_pr_hands_it_back_to_its_node() {
        use alondra_domain_model::{Feedback, Instruction};
        for (verb, text, author, instruction) in [(Verb::Conflicts, None, Feedback::ALONDRA, Instruction::Conflicts),
            (Verb::AskPr, Some("Why a new table?"), "device:test-device", Instruction::Question)] {
            let (home, domain, client) = action_home();
            presented_pr(&*domain);
            assert!(waits_for_the_user(&*domain));
            let action = ActionId::new(verb, "pr", domain.state().revision, None).unwrap().to_string();
            let mut request = action_request(&*domain, "5f0c2d9e-8d0b-4c71-9b0e-2b6f5d8f1a10", "es", action, None, json!({}));
            request.input.text = text.map(str::to_owned);
            let applied = execute_action(&*domain, &client, &home.0, "test-device", request, None, || Ok(())).await.unwrap();
            assert_eq!(applied["outcome"], "applied", "{applied}");
            let state = domain.state();
            let InteractionPayload::Delivery { feedback, .. } = &state.interactions[&"result".into()].payload else { unreachable!() };
            assert_eq!(feedback.iter().map(|f| (f.user_id.as_str(), f.instruction)).collect::<Vec<_>>(), [(author, instruction)]);
            assert_eq!(state.task_handed_back(&"task".into()), Some(instruction));
            assert!(!waits_for_the_user(&*domain), "{verb:?} takes the card out of Waiting for You");
        }
    }

    #[tokio::test]
    async fn asking_for_more_context_answers_the_question_so_its_card_leaves() {
        use alondra_domain_model::{Recipient, Scope, QuestionOption};
        let (home, domain, client) = action_home();
        presented_pr(&*domain);
        apply_seed_command(&*domain, Actor::Agent { agent_id: "agent-a".into() }, "ask", Command::AskQuestion {
            attachments: vec![], interaction_id: "question".into(), scope: Scope::Task { task_id: "task".into() },
            recipient: Recipient::User, body: "Which API?".into(), blocking: true,
            options: vec![QuestionOption { id: "new".into(), label: "New".into(), description: None }], card: alondra_domain_model::CardSpec::derived(alondra_domain_model::CardKind::Provide, "Answer the question"),
        });
        let revision = domain.state().interactions[&"question".into()].revision;
        let action = ActionId::new(Verb::Ctx, "question", revision, None).unwrap().to_string();
        let mut request = action_request(&*domain, "5f0c2d9e-8d0b-4c71-9b0e-2b6f5d8f1a10", "en", action, None, json!({}));
        request.input.text = Some("the cost".into());
        let applied = execute_action(&*domain, &client, &home.0, "test-device", request, None, || Ok(())).await.unwrap();
        assert_eq!((applied["outcome"].as_str(), applied["stamp"].as_str()), (Some("applied"), Some("Context requested")), "{applied}");
        let state = domain.state();
        let InteractionPayload::Question { answer: Some(answer), .. } = &state.interactions[&"question".into()].payload else { unreachable!() };
        assert_eq!(answer.inputs["text"], alondra_domain_model::InputValue::Text(context_request("the cost")));
        assert!(alondra_domain_model::ReadIndex::build(&state).waiting_card(&"question".into()).is_none());
    }

    #[test]
    fn a_moved_pr_head_answers_changed_with_a_fresh_id() {
        use alondra_domain_model::{PrState, PullRequest};
        let id = "github.com/bitomule/alondra#154";
        let mut state = alondra_domain_model::DomainState::new("epoch");
        state.pull_requests.insert(id.into(), PullRequest {
            id: id.into(), task_id: "t-1".into(), host: "github.com".into(),
            repository: "bitomule/alondra".into(), number: 154,
            head: "bbbbbbbb2222".into(), base: "main".into(), state: PrState::Open,
            merged_head: None, allowed_methods: vec![MergeMethod::Merge], review: None, aliases: Default::default(), address_read_at: 0, identity: Default::default(), tracking: Default::default(), missing: None, relocation_asked_at: None, branch: None,
        });
        let reviewed = ActionId::new(Verb::Changes, id, 1, Some("aaaaaaaa".into())).unwrap();
        let reply = changed_pr_head(&state, &reviewed, Lang::Es).unwrap();
        assert_eq!(reply["outcome"], "changed");
        assert_eq!(reply["confirm"]["button"], "Enviar igualmente");
        let fresh = ActionId::parse(reply["confirm"]["action_id"].as_str().unwrap()).unwrap();
        assert_eq!((fresh.verb, fresh.subject.as_str(), fresh.extra.as_deref()), (Verb::Changes, id, Some("bbbbbbbb")));
        assert_ne!(fresh, reviewed);
        assert!(changed_pr_head(&state, &fresh, Lang::Es).is_none(), "the fresh id is accepted as is");
    }

    #[tokio::test]
    async fn sched_save_rejects_with_the_field() {
        let (home, domain, client) = action_home();
        let save = ActionId::new(Verb::SchedSave, "view", domain.state().revision, None).unwrap().to_string();
        let valid = json!({"name":"Morning", "mission":"Review work", "repeat":"daily", "time":"09:00"});
        let cases = [
            (json!({"name":"  "}), "name", "Enter a name of up to 120 characters.", "Escribe un nombre de hasta 120 caracteres."),
            (json!({"mission":""}), "mission", "Enter instructions of up to 20,000 characters.", "Escribe instrucciones de hasta 20.000 caracteres."),
            (json!({"time":"25:00"}), "time", "Choose a valid time.", "Elige una hora válida."),
            (json!({"repeat":"weekly", "weekday":null}), "weekday", "Choose a day of the week.", "Elige un día de la semana."),
            (json!({"repeat":"every_days", "interval":0, "start_at":1_800_000_000_000_i64}), "interval", "Choose an interval from 1 to 365.", "Elige un intervalo entre 1 y 365."),
            (json!({"repeat":"once", "start_at":5_000_000_000_000_i64}), "start_at", "Choose a date before 2100.", "Elige una fecha anterior al año 2100."),
            (json!({"disallowed_tools":"Bash(rm *)"}), "disallowed_tools", "Enter up to 100 tool patterns without spaces.", "Escribe hasta 100 patrones de herramientas sin espacios."),
        ];
        for (change, field, english, spanish) in cases {
            for (lang, message) in [("en", english), ("es", spanish)] {
                let mut fields = valid.as_object().unwrap().clone();
                fields.extend(change.as_object().unwrap().clone());
                let request = action_request(&*domain, "5f0c2d9e-8d0b-4c71-9b0e-2b6f5d8f1a10", lang, save.clone(), None, Value::Object(fields));
                let revision = domain.state().revision;
                let reply = execute_action(&*domain, &client, &home.0, "test-device", request, None, || Ok(())).await.unwrap();
                assert_eq!(reply["outcome"], "rejected", "{reply}");
                assert_eq!(reply["field"], field, "{reply}");
                assert_eq!(reply["message"], message, "{reply}");
                assert_eq!(domain.state().revision, revision, "a rejected save changes nothing");
            }
        }
    }

    const REVIEW_LINE: [(Lang, &str, &str); 2] = [
        (Lang::En, "Review repeated failures", "Suggests better instructions for the agents of a project"),
        (Lang::Es, "Repaso de fallos repetidos", "Propone mejoras a las instrucciones de los agentes de un proyecto"),
    ];

    fn schedule_view(domain: &dyn alondra_engine_ports::Runtime, key: &str, lang: Lang, live: &alondra_view_model::LiveSnapshot) -> alondra_view_model::View {
        let read = domain.read();
        alondra_views::build(key, alondra_view_model::RenderContext {
            domain: read.state(), index: read.index(), live, client: alondra_view_model::Client::Ios, lang,
            transport: alondra_view_model::Transport::Loopback, cursor: "cursor", rendered_at: "",
        }).unwrap()
    }

    fn offered(view: &alondra_view_model::View) -> Vec<(String, String)> {
        view.sections.iter().filter(|section| section.id == "offers").flat_map(|section| &section.items)
            .filter_map(|item| match item { alondra_view_model::Item::Row(row) => Some((row.title.clone(), row.subtitle.clone().unwrap_or_default())), _ => None })
            .collect()
    }

    fn form_values(view: &alondra_view_model::View) -> std::collections::BTreeMap<String, Value> {
        view.sections.iter().flat_map(|section| &section.items)
            .find_map(|item| match item { alondra_view_model::Item::Form(form) => Some(form), _ => None }).unwrap()
            .fields.iter().map(|field| (field.id.clone(), field.value.clone())).collect()
    }

    async fn save_review(domain: &dyn alondra_engine_ports::Runtime, client: &std::sync::Arc<crate::client_routes::Client>, home: &std::path::Path, subject: &str, lang: &str, fields: Value) -> Value {
        let save = ActionId::new(Verb::SchedSave, subject, domain.state().revision, None).unwrap().to_string();
        let request = action_request(domain, "5f0c2d9e-8d0b-4c71-9b0e-2b6f5d8f1a11", lang, save, None, fields);
        execute_action(domain, client, home, "test-device", request, None, || Ok(())).await.unwrap()
    }

    /// An action home whose Projects folder holds the repository `shop`.
    fn review_home() -> (ActionHome, std::sync::Arc<dyn alondra_engine_ports::Runtime>, std::sync::Arc<crate::client_routes::Client>) {
        let home = crate::test_support::Directory::new();
        let root = home.join("projects");
        std::fs::create_dir_all(root.join("shop/.git")).unwrap();
        let options = format!("projects_root = {:?}\n", root.display().to_string());
        std::fs::write(alondra_core::options::path_in(&home), options).unwrap();
        let domain = std::sync::Arc::new(crate::engine_tests::open(&home).unwrap());
        let client = crate::client_routes::Client::open(domain.clone(), &home, Default::default());
        (ActionHome(home), domain, client)
    }

    fn review_fields(project: &str) -> Value {
        let (_home, domain, _client) = action_home();
        let view = schedule_view(&*domain, "schedule:repeated-failures", Lang::En, &Default::default());
        let mut fields: serde_json::Map<String, Value> = form_values(&view).into_iter().filter(|(_, value)| !value.is_null()).collect();
        fields.insert("project".into(), json!(project));
        Value::Object(fields)
    }

    // spec: failure-review/form/schedules-offers-it
    #[tokio::test]
    async fn schedules_offers_the_review_with_and_without_schedules() {
        for schedules in [0, 2] {
            let (home, domain, client) = review_home();
            for (number, name) in ["One", "Two"].iter().take(schedules).enumerate() {
                let fields = json!({"name":name, "mission":"Work", "repeat":"daily", "time":"09:00"});
                let save = ActionId::new(Verb::SchedSave, "view", domain.state().revision, None).unwrap().to_string();
                let request = action_request(&*domain, &format!("5f0c2d9e-8d0b-4c71-9b0e-2b6f5d8f1a2{number}"), "en", save, None, fields);
                let reply = execute_action(&*domain, &client, &home.0, "test-device", request, None, || Ok(())).await.unwrap();
                assert_eq!(reply["outcome"], "applied", "{reply}");
            }
            for (lang, title, line) in REVIEW_LINE {
                let view = schedule_view(&*domain, "schedules", lang, &Default::default());
                assert_eq!(offered(&view), [(title.to_owned(), line.to_owned())]);
            }
            assert_eq!(domain.state().schedule.schedules.len(), schedules, "offering creates nothing");
        }
    }

    // spec: failure-review/form/the-form-comes-filled-in
    #[test]
    fn the_review_form_comes_filled_in_with_reviewed_pull_requests() {
        let (_home, domain, _client) = action_home();
        let options = alondra_core::options::OptionsFile::parse("[projects.shop]\ndefaults = { pr = \"auto_merge\" }\n").unwrap();
        let live = alondra_view_model::LiveSnapshot {
            project_options: std::collections::BTreeMap::from([("shop".to_owned(), options.catalog(Some("shop")))]),
            ..Default::default()
        };
        for (lang, title, _) in REVIEW_LINE {
            let values = form_values(&schedule_view(&*domain, "schedule:repeated-failures?project=shop", lang, &live));
            assert_eq!(values["name"], title);
            assert!(values["mission"].as_str().unwrap().contains("\"failure-review\""), "{}", values["mission"]);
            assert_eq!((&values["project"], &values["repeat"], &values["weekday"], &values["time"], &values["active"], &values["pr"]),
                (&json!("shop"), &json!("weekly"), &json!(1), &json!("09:00"), &json!(true), &json!("review")));
        }
    }

    // spec: failure-review/form/the-form-comes-filled-in
    #[tokio::test]
    async fn the_review_form_as_the_mac_serves_it_asks_for_reviewed_pull_requests() {
        let (home, domain, client) = review_home();
        let path = alondra_core::options::path_in(&home.0);
        let options = format!("{}[projects.shop]\ndefaults = {{ pr = \"auto_merge\" }}\n", std::fs::read_to_string(&path).unwrap());
        std::fs::write(path, options).unwrap();
        let read = domain.read();
        for key in ["schedule:repeated-failures", "schedule:repeated-failures?project=shop"] {
            let live = crate::views::live::gather(&client, &read, Lang::En, &[key.to_owned()], false, false).await;
            let view = client.views.render(key, &read, &live, alondra_view_model::Client::Ios, Lang::En, alondra_view_model::Transport::Loopback).unwrap();
            assert_eq!(form_values(&view).get("pr"), Some(&json!("review")), "{key}");
        }
    }

    // spec: failure-review/form/it-needs-a-project
    #[tokio::test]
    async fn the_review_is_not_saved_without_a_project() {
        for (lang, message) in [("en", "Choose the project to review"), ("es", "Elige el proyecto que repasar")] {
            let (home, domain, client) = review_home();
            let reply = save_review(&*domain, &client, &home.0, "repeated-failures", lang, review_fields("")).await;
            assert_eq!((&reply["outcome"], &reply["field"], &reply["message"]), (&json!("rejected"), &json!("project"), &json!(message)), "{reply}");
            assert!(domain.state().schedule.schedules.is_empty());
        }
    }

    // spec: failure-review/form/saved-it-is-one-more-schedule
    #[tokio::test]
    async fn a_saved_review_is_one_more_schedule() {
        let (home, domain, client) = review_home();
        let reply = save_review(&*domain, &client, &home.0, "repeated-failures", "en", review_fields("shop")).await;
        assert_eq!(reply["outcome"], "applied", "{reply}");
        let state = domain.state();
        let schedules: Vec<_> = state.schedule.schedules.values().collect();
        assert_eq!(schedules.len(), 1);
        let schedule = schedules[0];
        assert_eq!((schedule.project.as_deref(), schedule.frequency, schedule.weekday, schedule.hour, schedule.minute, schedule.enabled),
            (Some("shop"), alondra_domain_model::ScheduleFrequency::Weekly, Some(1), 9, 0, true));
        let next = schedule.next_run.expect("it will run");
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64;
        assert!(next > now && next - now <= 7 * 86_400_000 + 3_600_000, "{next} is not the next Monday after {now}");
        let seconds = (next / 1000) as libc::time_t;
        let mut local = unsafe { std::mem::zeroed::<libc::tm>() };
        unsafe { libc::localtime_r(&seconds, &mut local) };
        assert_eq!((local.tm_wday, local.tm_hour, local.tm_min), (1, 9, 0));
        assert_eq!(offered(&schedule_view(&*domain, "schedules", Lang::En, &Default::default())).len(), 1);
    }

    #[test]
    fn action_route_is_an_exact_post() {
        assert!(approved_path("POST", "/actions"));
        assert!(!approved_path("GET", "/actions"));
        assert!(!approved_path("POST", "/actions?protocol=1"));
        assert!(!approved_path("POST", "/actions/"));
    }

    /// Closes PRs with their comment, or fails with the error in `.1`; `.3` is the state GitHub then reports, `None` when it does not answer.
    struct ClosesPrs(std::sync::Mutex<Vec<(u64, String)>>, Option<alondra_engine_ports::github::GhFailure>, Option<Box<dyn Fn() + Send + Sync>>, Option<alondra_domain_model::PrState>);
    impl crate::client_routes::Github for ClosesPrs {
        fn search_issues<'a>(&'a self, _: &'a [String]) -> alondra_engine_ports::node_close::Answer<'a, Result<Value, String>> {
            Box::pin(async { Err("not used".into()) })
        }
        fn issue_view<'a>(&'a self, _: &'a str, _: u64) -> alondra_engine_ports::node_close::Answer<'a, Result<Value, String>> {
            Box::pin(async { Err("not used".into()) })
        }
        fn close_pr<'a>(&'a self, _: &'a str, _: &'a str, number: u64, _: &'a alondra_domain_model::ProviderPrKey, comment: &'a str) -> alondra_engine_ports::node_close::Answer<'a, Result<(), alondra_engine_ports::github::GhFailure>> {
            Box::pin(async move {
                if let Some(error) = &self.1 { return Err(error.clone()); }
                if let Some(during) = &self.2 { during(); }
                self.0.lock().unwrap().push((number, comment.to_owned()));
                Ok(())
            })
        }
        fn pr_state<'a>(&'a self, _: &'a str, _: &'a str, _: u64) -> alondra_engine_ports::node_close::Answer<'a, Result<alondra_domain_model::PrState, String>> {
            Box::pin(async move { self.3.ok_or_else(|| "GitHub did not answer".to_owned()) })
        }
    }

    const FIRST: &str = "5f0c2d9e-8d0b-4c71-9b0e-2b6f5d8f1a10";
    const SECOND: &str = "7a1d3c5e-2b4f-4a6c-8d9e-0f1a2b3c4d5e";

    async fn act(
        home: &ActionHome,
        domain: &dyn alondra_engine_ports::Runtime,
        client: &crate::client_routes::Client,
        command_id: &str,
        action: ActionId,
        option: Option<&str>,
        text: Option<&str>,
    ) -> Value {
        let mut request = action_request(domain, command_id, "es", action.to_string(), option, json!({}));
        request.input.text = text.map(str::to_owned);
        execute_action(domain, client, &home.0, "test-device", request, None, || Ok(())).await.unwrap()
    }

    fn present_again(domain: &dyn alondra_engine_ports::Runtime, interaction: &str) {
        use alondra_domain_model::DeliveryTarget;
        apply_seed_command(domain, Actor::Agent { agent_id: "agent-a".into() }, interaction, Command::PresentResult {
            checklist: Vec::new(),
            attachments: vec![], task_id: "task".into(), interaction_id: interaction.into(), body: "Ready again".into(),
            targets: vec![DeliveryTarget::PullRequest { pr_id: "pr".into(), head: "0123456789abcdef".into() }],
            is_final: true, nothing_to_review: false, card: alondra_domain_model::CardSpec::delivery("Review the result", &[], true),
        });
    }

    fn presented_plan(domain: &dyn alondra_engine_ports::Runtime) {
        use alondra_domain_model::DeliveryTarget;
        apply_seed_command(domain, Actor::System, "register-agent", Command::RegisterAgent { agent_id: "agent-a".into(), name: "Agent A".into(), at: 0 });
        apply_seed_command(domain, Actor::User { user_id: "user".into() }, "create-request", Command::CreateRequest {
            request_id: "request".into(), body: "How do others index the library?".into(), auto_merge: false, maintenance: false, message: false,
        });
        apply_seed_command(domain, Actor::Orchestrator { generation: 0 }, "create-task", Command::CreateTask { priority: Default::default(), plan_items: None, continues: None,
            task_id: "task".into(), request_id: "request".into(), title: "Library index research".into(),
            agent_id: Some("agent-a".into()), review_prs: false, dependencies: Default::default(), stack: None,
            launch: Some(alondra_domain_model::LaunchPlan::new("node", "/tmp")),
        });
        let targets = vec![DeliveryTarget::Text { text: "Report".into() }];
        apply_seed_command(domain, Actor::Agent { agent_id: "agent-a".into() }, "present", Command::PresentResult {
            checklist: Vec::new(), attachments: vec![], task_id: "task".into(), interaction_id: "result".into(), body: "Viable".into(),
            card: alondra_domain_model::CardSpec::delivery("Read the report", &targets, true).plan("- [ ] Index the library\n"),
            targets, is_final: true, nothing_to_review: false,
        });
    }

    #[tokio::test]
    async fn approving_a_proposed_plan_hands_it_on_and_an_old_only_archive_button_closes_nothing() {
        let (home, domain, client) = action_home();
        presented_plan(&*domain);
        let id = ActionId::new(Verb::Accept, "result", domain.state().revision, Some("archive".into())).unwrap();
        let reply = act(&home, &*domain, &client, FIRST, id, None, None).await;
        assert_ne!(reply["outcome"], "applied", "{reply}");
        let state = domain.state();
        assert!(matches!(&state.interactions[&"result".into()].payload, InteractionPayload::Delivery { acceptance: None, .. }));
        assert!(!state.requests.contains_key(&"implement-result".into()));

        let id = ActionId::new(Verb::Accept, "result", state.revision, Some("implement".into())).unwrap();
        let reply = act(&home, &*domain, &client, FIRST, id, None, None).await;
        assert_eq!(reply["outcome"], "applied", "{reply}");
        let state = domain.state();
        assert!(matches!(&state.interactions[&"result".into()].payload, InteractionPayload::Delivery { acceptance: Some(a), .. } if a.valid));
        assert!(state.requests.contains_key(&"implement-result".into()));
    }

    #[tokio::test]
    async fn a_plain_accept_never_decides_a_result_that_proposes_a_plan() {
        let (home, domain, client) = action_home();
        presented_plan(&*domain);
        let id = ActionId::new(Verb::Accept, "result", domain.state().revision, None).unwrap();
        let reply = act(&home, &*domain, &client, FIRST, id, None, None).await;
        assert_ne!(reply["outcome"], "applied", "{reply}");
        assert!(matches!(&domain.state().interactions[&"result".into()].payload, InteractionPayload::Delivery { acceptance: None, .. }));
    }

    async fn requested(home: &ActionHome, domain: &dyn alondra_engine_ports::Runtime, client: &crate::client_routes::Client, command_id: &str, extra: &str, fields: Value, text: &str) -> Value {
        let action = ActionId::new(Verb::RequestedChange, "task", domain.state().revision, Some(extra.into())).unwrap();
        let mut request = action_request(domain, command_id, "es", action.to_string(), None, fields);
        request.input.text = Some(text.into());
        execute_action(domain, client, &home.0, "test-device", request, None, || Ok(())).await.unwrap()
    }

    #[tokio::test]
    async fn a_requested_change_is_asked_edited_and_removed_from_its_action_and_an_unknown_one_is_refused() {
        let (home, domain, client) = action_home();
        presented_plan(&*domain);
        let held = |domain: &dyn alondra_engine_ports::Runtime| domain.state().tasks[&"task".into()].specs.requested.0.clone();
        let element = json!({"element": "scenario:billing.refunds/full", "title": "Full refund"});

        let reply = requested(&home, &*domain, &client, FIRST, "ask", element.clone(), "What if a partial refund already exists?").await;
        assert_eq!((reply["outcome"].as_str(), reply["stamp"].as_str()), (Some("applied"), Some("Petición guardada")), "{reply}");
        let changes = held(&*domain);
        assert_eq!(changes.len(), 1, "{changes:?}");
        assert_eq!((changes[0].element.as_str(), changes[0].title.as_str(), changes[0].text.as_str()), ("scenario:billing.refunds/full", "Full refund", "What if a partial refund already exists?"));

        requested(&home, &*domain, &client, FIRST, "ask", element, "What if a partial refund already exists?").await;
        assert_eq!(held(&*domain).len(), 1, "asking twice with the same request keeps one");

        let edited = requested(&home, &*domain, &client, SECOND, &format!("edit-{}", changes[0].id), json!({}), "Say what happens to the second refund").await;
        assert_eq!(edited["outcome"], "applied", "{edited}");
        assert_eq!(held(&*domain)[0].text, "Say what happens to the second refund");

        let unknown = requested(&home, &*domain, &client, "9b2e4f6a-1c3d-4e5f-8a7b-6c5d4e3f2a1b", "bogus", json!({}), "x").await;
        assert_eq!((unknown["outcome"].as_str(), unknown["field"].as_str()), (Some("rejected"), Some("text")), "{unknown}");

        let removed = requested(&home, &*domain, &client, "3c4d5e6f-7a8b-4c9d-8e0f-1a2b3c4d5e6f", &format!("rm-{}", changes[0].id), json!({}), "").await;
        assert_eq!(removed["outcome"], "applied", "{removed}");
        assert!(held(&*domain).is_empty());
    }

    /// A task whose plan waits for the user, with its card id.
    fn waiting_plan_home() -> (ActionHome, std::sync::Arc<dyn alondra_engine_ports::Runtime>, std::sync::Arc<crate::client_routes::Client>, alondra_domain_model::InteractionId) {
        use alondra_domain_model::{CardKind, CardSpec, ContentKind, DecisionPrompt};
        let home = crate::test_support::Directory::new();
        std::fs::create_dir(&home).unwrap();
        let runtime = std::sync::Arc::new(crate::engine_tests::open(&home).unwrap());
        let domain: &dyn alondra_engine_ports::Runtime = &*runtime;
        apply_seed_command(domain, Actor::System, "register-agent", Command::RegisterAgent { agent_id: "agent-a".into(), name: "Agent A".into(), at: 0 });
        apply_seed_command(domain, Actor::User { user_id: "user".into() }, "create-request", Command::CreateRequest {
            request_id: "request".into(), body: "Refund policy".into(), auto_merge: false, maintenance: false, message: false,
        });
        apply_seed_command(domain, Actor::Orchestrator { generation: 0 }, "create-task", Command::CreateTask { priority: Default::default(), plan_items: None, continues: None,
            task_id: "task".into(), request_id: "request".into(), title: "Refund policy".into(),
            agent_id: None, review_prs: false, dependencies: Default::default(), stack: None,
            launch: Some(alondra_domain_model::LaunchPlan::new("node", "/tmp")),
        });
        apply_seed_command(domain, Actor::System, "stages", Command::RecordTaskStages {
            task_id: "task".into(), staged: false, reason: "Simple work".into(), selections: Default::default(),
        });
        alondra_engine_kernel::domain_store::admit_through_sdk_deciding(&runtime, &"task".into(), "agent-a");
        let body = "# Refunds\n\nThe work below changes what happens today.\n\nThe user asked for it.\n\nNothing else changes.\n\n- [ ] Pay 40 EUR on a full refund\n";
        let card = CardSpec::new(CardKind::Review, "Review the plan").content(ContentKind::Plan, body);
        apply_seed_command(domain, Actor::System, "plan-card", Command::RecordDecisionRequest {
            task_id: "task".into(), generation: 1, epoch: 7, hold: Hold::Plan, tool: Some("plan".into()), input: json!({}), mcp_server: None,
            prompt: DecisionPrompt::Card { body: body.into(), options: Hold::Plan.options_offering(false), card },
        });
        let card = alondra_domain_model::decision_card_id(&"task".into(), 1, 7);
        let domain: std::sync::Arc<dyn alondra_engine_ports::Runtime> = runtime;
        let client = crate::client_routes::Client::open(domain.clone(), &home, Default::default());
        (ActionHome(home), domain, client, card)
    }

    async fn asked(home: &ActionHome, domain: &dyn alondra_engine_ports::Runtime, client: &crate::client_routes::Client, command_id: &str, element: &str, title: &str, text: &str) {
        let reply = requested(home, domain, client, command_id, "ask", json!({"element": element, "title": title}), text).await;
        assert_eq!(reply["outcome"], "applied", "{reply}");
    }

    const THIRD: &str = "3c4d5e6f-7a8b-4c9d-8e0f-1a2b3c4d5e6f";
    const FOURTH: &str = "8e9f0a1b-2c3d-4e5f-9a6b-7c8d9e0f1a2b";
    const FIFTH: &str = "1b2c3d4e-5f6a-4b7c-8d9e-0a1b2c3d4e5f";

    include!("spec_requests_tests.rs");

    fn answer_of(domain: &dyn alondra_engine_ports::Runtime, card: &alondra_domain_model::InteractionId) -> Option<(String, String)> {
        let state = domain.state();
        let InteractionPayload::Question { answer: Some(answer), .. } = &state.interactions[card].payload else { return None };
        let text = match answer.inputs.get(Hold::NOTE) {
            Some(alondra_domain_model::InputValue::Text(text)) => text.clone(),
            _ => String::new(),
        };
        Some((answer.option_id.clone(), text))
    }

    #[tokio::test]
    async fn approving_with_unsent_changes_without_choosing_approves_nothing() {
        let (home, domain, client, card) = waiting_plan_home();
        asked(&home, &*domain, &client, FIRST, "spec:billing.refunds", "Refunds", "One").await;
        let approve = ActionId::new(Verb::Accept, &card.0, domain.state().revision, None).unwrap();
        let reply = act(&home, &*domain, &client, SECOND, approve, None, None).await;
        assert_ne!(reply["outcome"], "applied", "{reply}");
        assert_eq!(answer_of(&*domain, &card), None);
        assert_eq!(domain.state().tasks[&"task".into()].specs.requested.len(), 1, "the change still waits");
    }

    #[tokio::test]
    async fn changes_on_a_pr_apply_to_its_current_delivery_after_three_redeliveries() {
        let (home, domain, client) = action_home();
        presented_pr(&*domain);
        let seen = domain.state().revision;
        let first_card = ActionId::new(Verb::Changes, "pr", seen, Some("01234567".into())).unwrap();
        present_again(&*domain, "result-2");
        present_again(&*domain, "result-3");
        present_again(&*domain, "result-4");
        let current = ActionId::new(Verb::Changes, "pr", domain.state().revision, Some("01234567".into())).unwrap();
        for (command_id, action) in [(FIRST, first_card), (SECOND, current)] {
            let reply = act(&home, &*domain, &client, command_id, action, None, Some("Rename the table")).await;
            assert_eq!(reply["outcome"], "applied", "{reply}");
            let state = domain.state();
            let final_delivery = state.tasks[&"task".into()].final_presentation.clone().unwrap();
            let InteractionPayload::Delivery { feedback, .. } = &state.interactions[&final_delivery].payload else { unreachable!() };
            assert!(!feedback.is_empty(), "the changes reached the delivery the task has now");
            present_again(&*domain, &format!("again-{}", &command_id[..4]));
        }
    }

    /// A task with two PRs in two repositories, both in its final delivery, `result`.
    fn presented_two_prs(domain: &dyn alondra_engine_ports::Runtime) -> (PrId, PrId) {
        apply_seed_command(domain, Actor::System, "register-agent", Command::RegisterAgent { agent_id: "agent-a".into(), name: "Agent A".into(), at: 0 });
        let agent = Actor::Agent { agent_id: "agent-a".into() };
        apply_seed_command(domain, Actor::User { user_id: "user".into() }, "create-request", Command::CreateRequest {
            request_id: "request".into(), body: "Work".into(), auto_merge: false, maintenance: false, message: false,
        });
        apply_seed_command(domain, Actor::Orchestrator { generation: 0 }, "create-task", Command::CreateTask { priority: Default::default(), plan_items: None, continues: None,
            task_id: "task".into(), request_id: "request".into(), title: "Task".into(),
            agent_id: Some("agent-a".into()), review_prs: false, dependencies: Default::default(), stack: None,
            launch: Some(alondra_domain_model::LaunchPlan::new("node", "/tmp")),
        });
        for (id, repository, number, head) in [("app", "me/app", 7, "0123456789abcdef"), ("site", "me/site", 6, "fedcba9876543210")] {
            apply_seed_command(domain, agent.clone(), id, Command::RegisterPr {
                task_id: "task".into(), pr_id: alondra_domain_model::hosted_pr_id("github.com", repository, number), host: "github.com".into(), repository: repository.into(),
                number, head: head.into(), base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None
            });
        }
        let site = alondra_domain_model::hosted_pr_id("github.com", "me/site", 6);
        apply_seed_command(domain, agent, "present", Command::PresentResult {
            checklist: Vec::new(), attachments: vec![], task_id: "task".into(), interaction_id: "result".into(), body: "Ready".into(),
            targets: vec![alondra_domain_model::DeliveryTarget::PullRequest { pr_id: site.clone(), head: "fedcba9876543210".into() }],
            is_final: true, nothing_to_review: false, card: alondra_domain_model::CardSpec::delivery("Review the result", &[], true),
        });
        checked_on_github(domain);
        apply_seed_command(domain, Actor::System, "merge-verdict", Command::ObserveMergeVerdict {
            pr_id: site.clone(), head: "fedcba9876543210".into(), verdict: alondra_domain_model::MergeVerdict::mergeable(),
        });
        (alondra_domain_model::hosted_pr_id("github.com", "me/app", 7), site)
    }

    #[tokio::test]
    async fn a_merge_on_a_delivery_of_several_prs_merges_the_pr_it_names() {
        let (home, domain, client) = action_home();
        let (_, site) = presented_two_prs(&*domain);
        let revision = domain.state().revision;
        let id = ActionId::new(Verb::Merge, &site.0, revision, Some("fedcba98-result".into())).unwrap();
        let merged = act(&home, &*domain, &client, FIRST, id, None, None).await;
        assert_eq!(merged["outcome"], "applied", "{merged}");
        let state = domain.state();
        let authorized: Vec<_> = state.merge_authorizations.values().map(|a| (a.pr_id.clone(), a.head.as_str())).collect();
        assert_eq!(authorized, [(site, "fedcba9876543210")], "the PR the button names, at the commit presented");
    }

    #[tokio::test]
    async fn a_merge_confirmed_over_an_unanswered_message_merges_and_records_it() {
        let (home, domain, client) = action_home();
        let (_, site) = presented_two_prs(&*domain);
        apply_seed_command(&*domain, Actor::System, "message", Command::TellNode {
            task_id: "task".into(), text: "Rename the button too".into(), from_user: true, answers: None,
        });
        let revision = domain.state().revision;
        let unconfirmed = ActionId::new(Verb::Merge, &site.0, revision, Some("fedcba98-result".into())).unwrap();
        let refused = act(&home, &*domain, &client, FIRST, unconfirmed, None, None).await;
        assert_ne!(refused["outcome"], "applied", "{refused}");
        assert!(domain.state().merge_authorizations.is_empty());
        let revision = domain.state().revision;
        let confirmed = ActionId::new(Verb::Merge, &site.0, revision,
            Some(format!("{}fedcba98-result", alondra_view_model::action_id::MERGE_ANYWAY))).unwrap();
        let merged = act(&home, &*domain, &client, FIRST, confirmed, None, None).await;
        assert_eq!(merged["outcome"], "applied", "{merged}");
        let state = domain.state();
        assert!(state.merge_authorizations.values().all(|a| a.pr_id == site && a.despite_pending_message), "{:?}", state.merge_authorizations);
    }

    #[test]
    fn a_final_delivery_of_three_prs_reaches_the_inbox_as_three_cards_and_one_notice() {
        let (_home, domain, _client) = action_home();
        let (app, site) = presented_two_prs(&*domain);
        let docs = alondra_domain_model::hosted_pr_id("github.com", "me/docs", 3);
        let agent = Actor::Agent { agent_id: "agent-a".into() };
        apply_seed_command(&*domain, agent.clone(), "docs", Command::RegisterPr {
            task_id: "task".into(), pr_id: docs.clone(), host: "github.com".into(), repository: "me/docs".into(),
            number: 3, head: "abcdefabcdefabcd".into(), base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None
        });
        apply_seed_command(&*domain, agent, "present-again", Command::PresentResult {
            checklist: Vec::new(), attachments: vec![], task_id: "task".into(), interaction_id: "result-2".into(), body: "Ready".into(),
            targets: vec![alondra_domain_model::DeliveryTarget::PullRequest { pr_id: app.clone(), head: String::new() }],
            is_final: true, nothing_to_review: false, card: alondra_domain_model::CardSpec::delivery("Review the result", &[], true),
        });
        let read = domain.read();
        let cards: Vec<Option<PrId>> = read.index().cards().into_iter().map(|item| {
            let alondra_domain_model::InboxSubject::Interaction { pr_id, .. } = &item.subject;
            pr_id.clone()
        }).collect();
        assert_eq!(cards, [Some(app), Some(site), Some(docs)], "one card per PR, each naming its PR");
        assert_eq!(alondra_views::inbox_badge(read.index()), 3);
        assert_eq!(alondra_views::waiting_cards(read.index()), ["result-2"], "the phone is told once about the delivery");
    }

    #[tokio::test]
    async fn closing_one_pr_of_several_closes_only_it_and_the_last_one_cancels_a_task_with_nothing_merged() {
        let (home, domain, client) = action_home();
        let github = std::sync::Arc::new(ClosesPrs(Default::default(), None, None, None));
        client.use_github(github.clone());
        let (app, site) = presented_two_prs(&*domain);
        let close = |pr: &PrId| ActionId::new(Verb::CloseUnmerged, &pr.0, domain.state().revision, None).unwrap();
        let reply = act(&home, &*domain, &client, FIRST, close(&site), None, None).await;
        assert_eq!(reply["outcome"], "applied", "{reply}");
        assert_eq!(reply["result"]["title"], "PR #6 cerrada sin hacer merge.");
        let state = domain.state();
        assert_eq!(state.pull_requests[&site].state, alondra_domain_model::PrState::Closed, "recorded at once, before the watcher's round");
        assert_eq!(state.pull_requests[&app].state, alondra_domain_model::PrState::Open);
        assert!(!state.tasks[&"task".into()].over(), "the other PR still waits on its card");
        assert_eq!(github.0.lock().unwrap().iter().map(|(number, _)| *number).collect::<Vec<_>>(), [6]);

        let reply = act(&home, &*domain, &client, SECOND, close(&app), None, None).await;
        assert_eq!(reply["outcome"], "applied", "{reply}");
        assert!(domain.state().tasks[&"task".into()].cancelled(), "nothing merged and nothing left open");
    }

    /// The domain state alone, as the commands leave it: what storage cannot keep yet is still there.
    fn state_after(commands: Vec<(Actor, Command)>) -> alondra_domain_model::DomainState {
        let mut state = alondra_domain_model::DomainState::new("epoch");
        for (actor, command) in commands {
            let shown = format!("{command:?}");
            state.execute(&actor, &CommandEnvelope { protocol_version: 2, data_epoch: state.data_epoch.clone(),
                command_id: format!("c-{}", state.revision).into(), expected_revision: state.revision, command })
                .unwrap_or_else(|error| panic!("{shown}: {error}"));
        }
        state
    }

    fn task_with_prs(prs: &[(&PrId, &str, u64)]) -> Vec<(Actor, Command)> {
        use alondra_domain_model::DeliveryTarget;
        let agent = Actor::Agent { agent_id: "agent-a".into() };
        let mut commands = vec![
            (Actor::System, Command::RegisterAgent { agent_id: "agent-a".into(), name: "Agent A".into(), at: 0 }),
            (Actor::User { user_id: "user".into() }, Command::CreateRequest {
                request_id: "request".into(), body: "Work".into(), auto_merge: false, maintenance: false, message: false }),
            (Actor::Orchestrator { generation: 0 }, Command::CreateTask { priority: Default::default(), plan_items: None, continues: None,
                task_id: "task".into(), request_id: "request".into(), title: "Task".into(),
                agent_id: Some("agent-a".into()), review_prs: false, dependencies: Default::default(), stack: None,
                launch: Some(alondra_domain_model::LaunchPlan::new("node", "/tmp")) }),
        ];
        for (pr, repository, number) in prs {
            commands.push((agent.clone(), Command::RegisterPr {
                task_id: "task".into(), pr_id: (*pr).clone(), host: "github.com".into(), repository: (*repository).into(),
                number: *number, head: "0123456789abcdef".into(), base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None }));
        }
        commands.push((agent, Command::PresentResult {
            checklist: Vec::new(), attachments: vec![], task_id: "task".into(), interaction_id: "result".into(), body: "Ready".into(),
            targets: prs.iter().map(|(pr, _, _)| DeliveryTarget::PullRequest { pr_id: (*pr).clone(), head: "0123456789abcdef".into() }).collect(),
            is_final: true, nothing_to_review: false, card: alondra_domain_model::CardSpec::delivery("Review the result", &[], true) }));
        commands
    }

    fn observed(pr: &PrId, via: &str, verdict: alondra_domain_model::PrAddressVerdict) -> (Actor, Command) {
        (Actor::System, Command::ObservePrAddress { pr_id: pr.clone(),
            read: alondra_domain_model::PrRead::Address { repository: via.into() }, read_started_at: 1_000, verdict })
    }

    /// `ana/lumo` moved to `lumo-org/lumo`: the task delivered its PR at both addresses, and a read
    /// at the old one confirmed it lives at the new one, so the copy at the new address joined it.
    fn joined_copy() -> (alondra_domain_model::DomainState, PrId, PrId) {
        use alondra_domain_model::{PrAddressVerdict, ProviderLocator, ProviderPrKey};
        let (kept, copy) = (alondra_domain_model::hosted_pr_id("github.com", "ana/lumo", 42), alondra_domain_model::hosted_pr_id("github.com", "lumo-org/lumo", 42));
        let mut commands = task_with_prs(&[(&kept, "ana/lumo", 42), (&copy, "lumo-org/lumo", 42)]);
        commands.push(observed(&kept, "ana/lumo", PrAddressVerdict::Confirmed { key: ProviderPrKey("key-a".into()),
            locator: ProviderLocator("locator-a".into()), current_repository: "lumo-org/lumo".into(), branch: None }));
        let state = state_after(commands);
        assert_eq!(state.pull_requests[&copy].tracking, alondra_domain_model::PrTracking::Superseded { by: kept.clone() });
        (state, kept, copy)
    }

    fn request_for(state: &alondra_domain_model::DomainState, action: &ActionId, lang: &str) -> ActionRequest {
        ActionRequest { protocol: VIEWS_PROTOCOL, command_id: FIRST.into(), data_epoch: state.data_epoch.0.clone(), client: "ios".into(),
            lang: lang.into(), action_id: action.to_string(), option_id: Some("squash".into()), input: ActionInput::default() }
    }

    // spec: task-specs-screen/edits-on-the-map/delivery-with-requested-changes-too
    #[test]
    fn merging_and_discarding_both_is_one_command() {
        let pr = alondra_domain_model::hosted_pr_id("github.com", "ana/lumo", 42);
        let state = state_after(task_with_prs(&[(&pr, "ana/lumo", 42)]));
        let action = ActionId::new(Verb::Merge, &pr.0, state.revision, Some("01234567-result".into())).unwrap();
        let mut request = request_for(&state, &action, "es");
        request.option_id = Some("discard_drop_squash".into());

        let (command, _) = map_domain_action(&state, &action, &request, &[], Lang::Es).unwrap();

        let Command::DiscardingSpecEdit { take } = command else { panic!("the edit is not discarded: {command:?}") };
        let Command::DroppingRequestedChanges { take } = *take else { panic!("the requested changes are not dropped: {take:?}") };
        assert!(matches!(*take, Command::AuthorizeMerge { method: MergeMethod::Squash, .. }), "{take:?}");
    }

    #[tokio::test]
    async fn an_action_on_a_joined_card_is_refused_and_touches_nothing() {
        let (state, _, copy) = joined_copy();
        let github = ClosesPrs(Default::default(), None, None, Some(alondra_domain_model::PrState::Open));
        for (lang, said) in [(Lang::En, "This card was another copy of the same pull request; use the one that remains"),
            (Lang::Es, "Esta tarjeta era otra copia del mismo PR; usa la que queda")] {
            let refused = close_on_github(&state, &github, &copy.0, lang, &|_| {}).await.unwrap_err();
            assert_eq!((refused["outcome"].as_str(), refused["code"].as_str()), (Some("rejected"), Some("pr_superseded")), "{refused}");
            assert_eq!(refused["message"], said);
            for verb in [Verb::Merge, Verb::Changes, Verb::DetachPr] {
                let action = ActionId::new(verb, &copy.0, state.revision, (verb == Verb::Merge).then(|| "01234567-result".into())).unwrap();
                let request = request_for(&state, &action, if lang == Lang::Es { "es" } else { "en" });
                assert_eq!(map_domain_action(&state, &action, &request, &[], lang).unwrap_err(), Refusal::PrSuperseded, "{action}");
            }
            let ask = ActionId::new(Verb::AskPr, &copy.0, state.revision, None).unwrap();
            assert_eq!(untracked_pr_refusal(&state, &ask), Some(Refusal::PrSuperseded), "the copy's node is not asked either");
        }
        assert!(github.0.lock().unwrap().is_empty(), "nothing reached GitHub");
    }

    #[tokio::test]
    async fn an_unresolvable_pr_offers_only_removal_and_removal_touches_nothing() {
        let pr = alondra_domain_model::hosted_pr_id("github.com", "me/app", 7);
        let mut commands = task_with_prs(&[(&pr, "me/app", 7)]);
        commands.push(observed(&pr, "me/app", alondra_domain_model::PrAddressVerdict::NamesAnotherPr));
        let mut state = state_after(commands);
        assert!(state.pull_requests[&pr].identity.is_unresolvable());
        let github = ClosesPrs(Default::default(), None, None, Some(alondra_domain_model::PrState::Open));
        for subject in [pr.0.as_str(), "result"] {
            let refused = close_on_github(&state, &github, subject, Lang::Es, &|_| {}).await.unwrap_err();
            assert_eq!(refused["outcome"], "rejected", "{refused}");
            assert_eq!(refused["message"], "Alondra no puede comprobar qué PR es, así que no hace nada en GitHub. Quítalo de Alondra.");
        }

        let detach = ActionId::new(Verb::DetachPr, &pr.0, state.revision, None).unwrap();
        let (command, stamp) = map_domain_action(&state, &detach, &request_for(&state, &detach, "es"), &[], Lang::Es).unwrap();
        assert!(matches!(&command, Command::DetachPr { pr_id, .. } if *pr_id == pr), "{command:?}");
        assert_eq!(stamp, "Quitado");
        assert_eq!(applied_outcome(Verb::DetachPr, Lang::Es, &stamp, Accepted::Result).title, "Quitado de Alondra. El PR sigue como estaba en GitHub.");
        let outcome = state.execute(&Actor::User { user_id: "device:phone".into() }, &CommandEnvelope { protocol_version: 2,
            data_epoch: state.data_epoch.clone(), command_id: "detach".into(), expected_revision: detach.revision as Revision, command }).unwrap();
        assert!(outcome.effects.iter().all(|effect| !matches!(effect, alondra_domain_model::DomainEffect::Relocate { .. })), "{:?}", outcome.effects);
        assert!(matches!(state.pull_requests[&pr].tracking, alondra_domain_model::PrTracking::Detached { .. }));
        assert_eq!(state.pull_requests[&pr].state, alondra_domain_model::PrState::Open, "the PR stays as it is on GitHub");
        assert!(state.tasks[&"task".into()].cancelled(), "a delivery of only that PR ends as when the PR closes unmerged");
        assert_eq!(map_domain_action(&state, &detach, &request_for(&state, &detach, "es"), &[], Lang::Es).unwrap_err(), Refusal::PrDetached);
        assert!(github.0.lock().unwrap().is_empty(), "nothing reached GitHub");
    }

    /// GitHub as a close from a card finds it: the address now answers with another pull request.
    struct AnotherPrThere(std::sync::Mutex<Vec<u64>>);
    impl crate::client_routes::Github for AnotherPrThere {
        fn search_issues<'a>(&'a self, _: &'a [String]) -> alondra_engine_ports::node_close::Answer<'a, Result<Value, String>> { Box::pin(async { Err("not used".into()) }) }
        fn issue_view<'a>(&'a self, _: &'a str, _: u64) -> alondra_engine_ports::node_close::Answer<'a, Result<Value, String>> { Box::pin(async { Err("not used".into()) }) }
        fn close_pr<'a>(&'a self, _: &'a str, _: &'a str, number: u64, _: &'a alondra_domain_model::ProviderPrKey, _: &'a str)
            -> alondra_engine_ports::node_close::Answer<'a, Result<(), alondra_engine_ports::github::GhFailure>> {
            self.0.lock().unwrap().push(number);
            Box::pin(async { Err(alondra_engine_ports::github::GhFailure::IdentityMismatch("another pull request".into())) })
        }
        fn pr_state<'a>(&'a self, _: &'a str, _: &'a str, _: u64) -> alondra_engine_ports::node_close::Answer<'a, Result<alondra_domain_model::PrState, String>> {
            Box::pin(async { Ok(alondra_domain_model::PrState::Open) })
        }
    }

    /// "Close without merging" acts on GitHub only on a pull request a read confirmed. One nobody
    /// has read yet is accepted when it is its task's only open one, and closed once a read says
    /// which it is, without reaching GitHub now; with other open ones it is refused. One whose
    /// address answers with another pull request is left open and looked for by its locator.
    #[tokio::test]
    async fn close_without_merging_needs_the_pull_request_a_read_confirmed() {
        let pr = alondra_domain_model::hosted_pr_id("github.com", "me/app", 7);
        let unread = state_after(task_with_prs(&[(&pr, "me/app", 7)]));
        let github = ClosesPrs(Default::default(), None, None, Some(alondra_domain_model::PrState::Open));
        let closing = close_on_github(&unread, &github, pr.0.as_str(), Lang::En, &|_| panic!("nothing to look for")).await.unwrap_or_else(|refused| panic!("{refused}"));
        assert!((closing.deferred, closing.was_open) == (true, true) && closing.pr.id == pr, "accepted, to be closed when a read says which PR it is");
        assert!(github.0.lock().unwrap().is_empty(), "nothing reached GitHub");

        let other = alondra_domain_model::hosted_pr_id("github.com", "me/app", 8);
        let two = state_after(task_with_prs(&[(&pr, "me/app", 7), (&other, "me/app", 8)]));
        for (lang, said) in [(Lang::En, "Alondra is still checking on GitHub which pull request this is. Nothing was changed; this unlocks when GitHub confirms it."),
            (Lang::Es, "Alondra aún está comprobando en GitHub qué PR es. No se cambió nada; se activará cuando GitHub lo confirme.")] {
            let refused = close_on_github(&two, &github, pr.0.as_str(), lang, &|_| {}).await.err().expect("another PR stays open: nothing would close this one");
            assert_eq!((refused["outcome"].as_str(), refused["message"].as_str()), (Some("rejected"), Some(said)), "{refused}");
        }
        assert!(github.0.lock().unwrap().is_empty(), "nothing reached GitHub");

        let mut commands = task_with_prs(&[(&pr, "me/app", 7)]);
        commands.push(observed(&pr, "me/app", alondra_domain_model::PrAddressVerdict::Confirmed { key: alondra_domain_model::ProviderPrKey("key-a".into()),
            locator: alondra_domain_model::ProviderLocator("locator-a".into()), current_repository: "me/app".into(), branch: None }));
        let read = state_after(commands);
        let elsewhere = AnotherPrThere(Default::default());
        let looked_for = std::sync::Mutex::new(Vec::new());
        let refused = close_on_github(&read, &elsewhere, pr.0.as_str(), Lang::En, &|pr| looked_for.lock().unwrap().push(pr.id.clone())).await.err().expect("refused");
        assert_eq!(refused["message"], "Alondra is still checking on GitHub which pull request this is. Nothing was changed; this unlocks when GitHub confirms it.");
        assert_eq!(*elsewhere.0.lock().unwrap(), [7], "asked once, and GitHub closed nothing");
        assert_eq!(*looked_for.lock().unwrap(), [pr], "the pull request is looked for by its locator");
    }

    #[tokio::test]
    async fn a_merge_method_the_pr_does_not_allow_is_refused_saying_which_it_does() {
        let (home, domain, client) = action_home();
        presented_pr(&*domain);
        let revision = domain.state().revision;
        let id = |rev| ActionId::new(Verb::Merge, "result", rev, Some("01234567-result".into())).unwrap();
        let refused = act(&home, &*domain, &client, FIRST, id(revision), Some("merge"), None).await;
        assert_eq!(refused["outcome"], "rejected", "{refused}");
        assert_eq!(refused["message"], "Esta PR solo admite: squash.");
        assert_eq!(refused["result"]["kind"], "refused");
        assert_eq!(domain.state().revision, revision, "nothing was authorized");
        let preset = act(&home, &*domain, &client, SECOND, id(revision), None, None).await;
        assert_eq!(preset["outcome"], "applied", "a PR with one method needs no choice: {preset}");
        assert_eq!(preset["result"]["kind"], "started");
    }

    #[tokio::test]
    async fn merging_an_accepted_task_presses_again_while_it_waits_and_is_told_when_the_merge_is_in_flight() {
        let (home, domain, client) = action_home();
        presented_pr(&*domain);
        let revision = domain.state().revision;
        let accept = ActionId::new(Verb::Accept, "result", revision, None).unwrap();
        assert_eq!(act(&home, &*domain, &client, FIRST, accept, None, None).await["outcome"], "applied");
        let state = domain.state();
        assert_eq!(state.tasks[&"task".into()].state, alondra_domain_model::TaskState::WaitingDependency);
        assert!(crate::domain_merges::due(&state).iter().any(|item| item.pr.id.0 == "pr" && item.method == MergeMethod::Squash),
            "accepting already queued the merge");
        // Alondra has not claimed it yet (it waits for the checks): pressing again makes it look now.
        let merge = ActionId::new(Verb::Merge, "result", state.revision, Some("01234567-result".into())).unwrap();
        let waiting = act(&home, &*domain, &client, SECOND, merge.clone(), Some("squash"), None).await;
        assert_eq!(waiting["outcome"], "applied", "{waiting}");
        assert_eq!(waiting["result"]["kind"], "started");
        // Once GitHub has been asked (the attempt is claimed) there is nothing to press: it says so.
        let state = domain.state();
        let authorization = state.merge_authorizations.values().find(|a| a.stands()).unwrap().id.clone();
        apply_seed_command(&*domain, Actor::System, "claim", Command::ClaimMergeAuthorization {
            authorization_id: authorization, remote_head: "0123456789abcdef".into(), remote_base: "main".into(), base_verified: true,
        });
        let again = ActionId::new(Verb::Merge, "result", domain.state().revision, Some("01234567-result".into())).unwrap();
        let in_flight = act(&home, &*domain, &client, "9b2e4d6f-1a3c-4e5b-8f70-a1b2c3d4e5f6", again, Some("squash"), None).await;
        assert_eq!(in_flight["result"]["kind"], "refused", "{in_flight}");
        assert_eq!(in_flight["message"], "Alondra ya está haciendo merge de la PR #7; espera a que GitHub lo confirme.");
    }

    /// The daemon's own GitHub adapter over a `gh` that logs its calls: PR 7 of me/app as its test
    /// last said, and a base whose rules require nothing.
    struct ScriptedGh {
        directory: crate::test_support::Directory,
        gh: std::sync::Arc<alondra_github_gh::GhCli>,
    }

    impl ScriptedGh {
        const HEAD: &str = "0123456789abcdef0123456789abcdef01234567";

        fn new() -> Self {
            use std::os::unix::fs::PermissionsExt as _;
            let directory = crate::test_support::Directory::new();
            std::fs::create_dir_all(&*directory).unwrap();
            let program = directory.join("gh");
            std::fs::write(&program, format!("#!/bin/sh\nprintf '%s\\n' \"$*\" >> {}\ncase \"$*\" in\n\
                *graphql*) /bin/cat {};;\n\
                *rules/branches/main*) printf 'HTTP/2.0 200 OK\\r\\n\\r\\n[]';;\n\
                *protection*) printf 'HTTP/2.0 404 Not Found\\r\\n\\r\\n{{}}';;\n\
                *) exit 1;;\nesac\n", directory.join("calls").display(), directory.join("graphql").display())).unwrap();
            std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700)).unwrap();
            let gh = std::sync::Arc::new(alondra_github_gh::GhCli::at(program).without_limits());
            Self { directory, gh }
        }

        fn answers(&self, status: &str, body: &Value) {
            std::fs::write(self.directory.join("graphql"), format!("HTTP/2.0 {status}\r\n\r\n{body}")).unwrap();
        }

        fn reports(&self, mergeable: &str, merge_state: &str, review: Value) {
            self.answers("200 OK", &json!({"data":{"repository":{"squashMergeAllowed":true, "p7":{"state":"OPEN", "headRefOid":Self::HEAD,
                "headRefName":"work", "baseRefName":"main", "fullDatabaseId":"7", "id":"PR_7", "url":"https://github.com/me/app/pull/7",
                "mergeable":mergeable, "mergeStateStatus":merge_state, "reviewDecision":review}}}}));
        }

        fn waits_for_a_review(&self) {
            self.reports("MERGEABLE", "BLOCKED", json!("REVIEW_REQUIRED"));
        }

        /// The calls so far: the grouped reads, and the ones that ask for the rules of the base.
        fn calls(&self) -> (usize, usize) {
            let calls = std::fs::read_to_string(self.directory.join("calls")).unwrap_or_default();
            let to = |what: &str| calls.lines().filter(|call| call.contains(what)).count();
            (to("graphql"), to("rules/branches/main"))
        }
    }

    // spec: github-reads/merge-order/block-is-asked-again-before-refusing
    #[tokio::test]
    async fn a_merge_pressed_on_a_blocked_pull_request_asks_github_once_before_it_is_answered() {
        use alondra_domain_model::{MergeBlocker, MergeVerdict};
        use alondra_engine_ports::github::PrMerger as _;
        use alondra_engine_ports::github_limit::{Origin, counted_as};
        type Now = fn(&ScriptedGh);
        let cases: [(&str, Now, usize, bool); 4] = [
            ("can merge", |github| github.reports("MERGEABLE", "CLEAN", Value::Null), 0, true),
            ("still waits for a review", ScriptedGh::waits_for_a_review, 1, false),
            ("does not know yet", |github| github.reports("UNKNOWN", "UNKNOWN", Value::Null), 0, true),
            ("HTTP 502", |github| github.answers("502 Bad Gateway", &json!({})), 0, false),
        ];
        for (answer, now, rules, accepted) in cases {
            let (home, domain, client) = action_home();
            presented_pr_at(&*domain, ScriptedGh::HEAD);
            let github = ScriptedGh::new();
            github.waits_for_a_review();
            let pr = domain.state().pull_requests[&"pr".into()].clone();
            let read = counted_as(Origin::Verdicts, github.gh.verdict(&pr)).await.unwrap();
            assert_eq!(read, MergeVerdict::Blocked { blockers: vec![MergeBlocker::ReviewRequired] });
            apply_seed_command(&*domain, Actor::System, "blocked", Command::ObserveMergeVerdict {
                pr_id: "pr".into(), head: ScriptedGh::HEAD.into(), verdict: read.clone(),
            });
            let before = github.calls();
            assert_eq!(counted_as(Origin::Verdicts, github.gh.verdict(&pr)).await.unwrap(), read);
            assert_eq!(github.calls(), before, "nothing announced a change: the background takes the read it kept");

            now(&github);
            client.use_pr_merger(github.gh.clone());
            let merge = ActionId::new(Verb::Merge, "result", domain.state().revision, Some("01234567-result".into())).unwrap();
            let pressed = act(&home, &*domain, &client, FIRST, merge, Some("squash"), None).await;
            let after = github.calls();
            assert_eq!(after.0 - before.0, 1, "{answer}: one grouped read, whatever was kept");
            assert_eq!(after.1 - before.1, rules, "{answer}: the rules of the base are asked once at most");
            if accepted {
                assert_eq!(pressed["outcome"], "applied", "{answer}: {pressed}");
            } else {
                assert_eq!(pressed["result"]["kind"], "refused", "{answer}: {pressed}");
                assert!(pressed["message"].as_str().unwrap().contains("revisión"), "{answer}: {pressed}");
                assert!(domain.state().merge_authorizations.is_empty(), "{answer}: the delivery stays as it was");
            }
        }
    }

    #[tokio::test]
    async fn a_second_merge_while_the_checks_wait_makes_the_merger_look_at_the_pr_at_once() {
        let (home, domain, client) = action_home();
        presented_pr(&*domain);
        let github = crate::domain_merges::FakeGithub::new();
        github.open(7, "0123456789abcdef", crate::domain_merges::Checks::Pending);
        github.required.lock().unwrap().insert(7, Ok(vec!["build".into()]));
        let accept = ActionId::new(Verb::Accept, "result", domain.state().revision, None).unwrap();
        act(&home, &*domain, &client, FIRST, accept, None, None).await;
        let mut merger = crate::domain_merges::Merger::with(std::time::Duration::from_secs(3600), std::time::Duration::from_secs(3600));
        assert!(merger.merge_due(domain.kernel(), &github).await.unwrap(), "the required check is pending: it waits");
        github.open(7, "0123456789abcdef", crate::domain_merges::Checks::Passed);
        assert!(merger.merge_due(domain.kernel(), &github).await.unwrap(), "and keeps waiting out its poll");
        let merge = ActionId::new(Verb::Merge, "result", domain.state().revision, Some("01234567-result".into())).unwrap();
        let pressed = act(&home, &*domain, &client, SECOND, merge, Some("squash"), None).await;
        assert_eq!(pressed["outcome"], "applied", "{pressed}");
        merger.merge_due(domain.kernel(), &github).await.unwrap();
        assert_eq!(github.merged.lock().unwrap().len(), 1, "pressing again merged it without waiting for the next poll");
    }

    // spec: merge-queue/queue/a-task-whose-accepted-pull-request-could-not-be-brought-up-to-date-says-why-and-offers-to-try-again
    // spec: merge-queue/queue/a-failed-try-to-bring-an-accepted-pull-request-up-to-date-is-repeated-when-something-happens
    #[tokio::test]
    async fn retry_on_the_task_authorizes_the_merge_again() {
        use alondra_view_model::Item;
        let (home, domain, client) = action_home();
        presented_pr(&*domain);
        let accept = ActionId::new(Verb::Accept, "result", domain.state().revision, None).unwrap();
        act(&home, &*domain, &client, FIRST, accept, None, None).await;
        let authorized = || domain.state().merge_authorizations.values().filter(|a| a.stands()).map(|a| a.id.clone()).collect::<Vec<_>>();
        let first = authorized();
        domain.ports().failed_updates().record(&"pr".into(), alondra_engine_ports::branch_refresh::FailedUpdate { base: "main".into(), tries: 2, of: 6,
            why: alondra_domain_model::UpdateObstacle::TooLong });

        let read = domain.read();
        let live = crate::views::live::gather(&client, &read, Lang::En, &["task:task".to_owned()], true, false).await;
        let view = alondra_views::build("task:task", alondra_view_model::RenderContext {
            domain: read.state(), index: read.index(), live: &live, client: alondra_view_model::Client::Ios, lang: Lang::En,
            transport: alondra_view_model::Transport::Loopback, cursor: "cursor", rendered_at: "2026-11-01T10:00:00Z",
        }).unwrap();
        let retry = view.sections.iter().flat_map(|section| &section.items)
            .filter_map(|item| match item { Item::Actions(bar) => Some(&bar.actions), _ => None }).flatten()
            .find(|action| action.label == "Retry").expect("the task offers Retry");
        let pressed = act(&home, &*domain, &client, SECOND, ActionId::parse(&retry.id).unwrap(), retry.option_id.as_deref(), None).await;

        assert_eq!(pressed["outcome"], "applied", "{pressed}");
        assert_eq!((first.len(), authorized().len()), (1, 1));
        assert_ne!(authorized(), first, "a new authorization starts another try");
    }

    #[tokio::test]
    async fn merging_from_an_old_card_whose_pr_got_new_commits_is_refused_not_offered_again() {
        let (home, domain, client) = action_home();
        presented_pr(&*domain);
        let old_card = ActionId::new(Verb::Merge, "result", domain.state().revision, Some("01234567-result".into())).unwrap();
        let moved = "fedcba9876543210";
        apply_seed_command(&*domain, Actor::System, "observed", Command::ObservePrState {
            pr_id: "pr".into(), head: moved.into(), base: "main".into(),
            state: alondra_domain_model::PrState::Open, merged_head: None,
        });
        apply_seed_command(&*domain, Actor::Agent { agent_id: "agent-a".into() }, "present-moved", Command::PresentResult {
            checklist: Vec::new(),
            attachments: vec![], task_id: "task".into(), interaction_id: "result-2".into(), body: "Pushed again".into(),
            targets: vec![alondra_domain_model::DeliveryTarget::PullRequest { pr_id: "pr".into(), head: moved.into() }],
            is_final: true, nothing_to_review: false, card: alondra_domain_model::CardSpec::delivery("Review the result", &[], true),
        });
        let revision = domain.state().revision;
        let reply = act(&home, &*domain, &client, FIRST, old_card, Some("squash"), None).await;
        assert_eq!(reply["outcome"], "no_longer_available", "{reply}");
        assert_eq!(reply["result"]["kind"], "refused", "never \"send anyway\": {reply}");
        assert!(reply["result"].get("next").is_none(), "{reply}");
        assert_eq!(reply["message"], "Hay un resultado más nuevo: revísalo.");
        assert_eq!(domain.state().revision, revision, "nothing was authorized");
    }

    #[tokio::test]
    async fn a_close_github_refuses_is_decided_by_the_state_github_reports_not_by_its_words() {
        use alondra_domain_model::PrState;
        for (error, state, cancelled, title) in [
            ("unexpected wording", PrState::Closed, true, "La PR #7 ya estaba cerrada. Tarea cancelada."),
            ("unexpected wording", PrState::Merged, false, "La PR #7 ya estaba mergeada, así que no se puede cerrar sin hacer merge."),
            ("! Pull request me/app#7 is already closed", PrState::Open, false, "Alondra no pudo contactar con GitHub. No cambió nada; inténtalo de nuevo."),
        ] {
            let (home, domain, client) = action_home();
            client.use_github(std::sync::Arc::new(ClosesPrs(Default::default(), Some(error.into()), None, Some(state))));
            presented_pr(&*domain);
            let close = ActionId::new(Verb::CloseUnmerged, "result", domain.state().revision, None).unwrap();
            let reply = act(&home, &*domain, &client, FIRST, close, None, None).await;
            let state = domain.state();
            assert_eq!(state.tasks[&"task".into()].cancelled(), cancelled, "{reply}");
            let said = if cancelled { reply["result"]["title"].clone() } else { reply["message"].clone() };
            assert_eq!(said, title, "{error} with GitHub saying {state:?}: {reply}");
        }
    }

    #[tokio::test]
    async fn replying_to_a_question_answers_it_with_its_own_words() {
        use alondra_domain_model::{Recipient, Scope, QuestionOption};
        let (home, domain, client) = action_home();
        presented_pr(&*domain);
        apply_seed_command(&*domain, Actor::Agent { agent_id: "agent-a".into() }, "ask", Command::AskQuestion {
            attachments: vec![], interaction_id: "question".into(), scope: Scope::Task { task_id: "task".into() },
            recipient: Recipient::User, body: "Which API?".into(), blocking: true,
            options: vec![QuestionOption { id: "new".into(), label: "New".into(), description: None }],
            card: alondra_domain_model::CardSpec::derived(alondra_domain_model::CardKind::Provide, "Answer the question"),
        });
        let revision = domain.state().interactions[&"question".into()].revision;
        let reply = ActionId::new(Verb::Reply, "question", revision, None).unwrap();
        let applied = act(&home, &*domain, &client, FIRST, reply, None, Some("Neither: keep the old one")).await;
        assert_eq!(applied["outcome"], "applied", "{applied}");
        let state = domain.state();
        let InteractionPayload::Question { answer: Some(answer), .. } = &state.interactions[&"question".into()].payload else {
            panic!("the reply answered the question: {applied}")
        };
        assert_eq!(answer.inputs["text"], alondra_domain_model::InputValue::Text("Neither: keep the old one".into()));
        assert!(alondra_domain_model::ReadIndex::build(&state).waiting_card(&"question".into()).is_none());
    }

    /// A reply to the orchestrator's information reaches the orchestrator with the card it is about
    /// and reads the card, which leaves the inbox like any answered card.
    #[tokio::test]
    async fn a_reply_to_the_orchestrators_information_reads_it_and_reaches_the_orchestrator() {
        use alondra_domain_model::{CardKind, CardSpec, Recipient, Scope};
        let (home, domain, client) = action_home();
        apply_seed_command(&*domain, Actor::Orchestrator { generation: 0 }, "notice", Command::PublishInformation {
            attachments: vec![], interaction_id: "notice".into(), scope: Scope::Orchestrator { request_id: None },
            recipient: Recipient::User, body: "The weekly report is ready.".into(),
            card: CardSpec::derived(CardKind::Know, "Read the weekly report"),
        });
        let state = domain.state();
        assert!(alondra_domain_model::ReadIndex::build(&state).waiting_card(&"notice".into()).is_some());
        let reply = ActionId::new(Verb::Reply, "notice", state.interactions[&"notice".into()].revision, None).unwrap();
        assert!(alondra_view_model::resolves_card(&state, &reply), "the client takes the card out as it sends the reply");
        let applied = act(&home, &*domain, &client, FIRST, reply, None, Some("Why so late?")).await;
        assert_eq!(applied["outcome"], "applied", "{applied}");
        let state = domain.state();
        assert!(alondra_domain_model::ReadIndex::build(&state).waiting_card(&"notice".into()).is_none(), "the reply read the notice");
        let request = state.requests.values().find(|request| request.reply_to.is_some()).expect("the reply is a request to the orchestrator");
        assert_eq!(request.body, "Why so late?");
        assert_eq!(request.reply_to.as_ref().unwrap().interaction_id, "notice".into());
    }

    /// The user wrote «Hazlo tú» under the orchestrator's Decide card: it is the answer to that card,
    /// never a loose request.
    #[tokio::test]
    async fn words_under_a_decide_card_answer_it_and_reach_whoever_asked_with_its_id() {
        use alondra_domain_model::{CardKind, CardSpec, Recipient, Scope, QuestionOption};
        let option = |id: &str| QuestionOption { id: id.into(), label: id.into(), description: None };
        for (asker, scope, recipient_kind) in [
            (Actor::Orchestrator { generation: 0 }, Scope::Orchestrator { request_id: None }, "orchestrator"),
            (Actor::Agent { agent_id: "agent-a".into() }, Scope::Task { task_id: "task".into() }, "agent"),
        ] {
            let (home, domain, client) = action_home();
            presented_pr(&*domain);
            apply_seed_command(&*domain, asker, "ask", Command::AskQuestion {
                attachments: vec![], interaction_id: "decide".into(), scope, recipient: Recipient::User,
                body: "Who fixes the memory pauses?".into(), blocking: false, options: vec![option("mine"), option("new_task")],
                card: CardSpec::derived(CardKind::Decide, "Decide who fixes the memory pauses"),
            });
            let requests = domain.state().requests.len();
            let revision = domain.state().interactions[&"decide".into()].revision;
            let reply = ActionId::new(Verb::Reply, "decide", revision, None).unwrap();
            assert!(alondra_view_model::resolves_card(&domain.state(), &reply), "{recipient_kind}: the card leaves the queue");
            let applied = act(&home, &*domain, &client, FIRST, reply, None, Some("Hazlo tú")).await;
            assert_eq!(applied["outcome"], "applied", "{recipient_kind}: {applied}");
            assert_eq!(applied["stamp"], "Respondiste · Hazlo tú", "{recipient_kind}: {applied}");
            let state = domain.state();
            let InteractionPayload::Question { answer: Some(answer), .. } = &state.interactions[&"decide".into()].payload else {
                panic!("{recipient_kind}: the words answered the card: {applied}")
            };
            assert_eq!(answer.inputs["text"], alondra_domain_model::InputValue::Text("Hazlo tú".into()));
            assert_eq!(state.requests.len(), requests, "{recipient_kind}: no loose request");
            let message = domain.store().lock().unwrap().pending_messages().unwrap().into_iter()
                .find(|message| message.interaction_id.as_deref() == Some("decide") && message.recipient_kind == recipient_kind)
                .unwrap_or_else(|| panic!("{recipient_kind} is told the card was answered"));
            let told = crate::domain_transport::render(&home.0, &state, &message);
            assert!(told.ends_with("Hazlo tú"), "{recipient_kind}: {told}");
            if recipient_kind == "orchestrator" {
                assert!(told.contains("(card decide)"), "the orchestrator knows which card: {told}");
            }
        }
    }

    /// The user attaches a screenshot to a new request in the TUI and sends it: the request keeps the
    /// file, whether the client names it in the action's `attachments` or, as the TUI of earlier
    /// releases did, only in the form's `attachments` field.
    #[tokio::test]
    async fn a_new_request_keeps_the_files_attached_to_it() {
        let (home, domain, client) = action_home();
        let (id, _) = crate::uploads::store(&home.0, "shot.txt", b"the error on screen").unwrap();
        for (command_id, fields_only) in [("5d1c8e0a-7b3f-4a62-8c19-0e4d2f6a9b31", true), ("9a7e3c52-1d64-4f08-b5a2-6c0e8d4f1a73", false)] {
            let revision = domain.state().revision;
            let action = ActionId::new(Verb::NewRequest, "view", revision, None).unwrap();
            let mut request = action_request(&*domain, command_id, "en", action.to_string(), None,
                json!({"text": "What is this error?", "attachments": [id.clone()]}));
            request.client = "tui".into();
            if !fields_only {
                request.input.fields.remove("attachments");
                request.input.attachments = vec![id.clone()];
            }
            let applied = execute_action(&*domain, &client, &home.0, "test-device", request, None, || Ok(())).await.unwrap();
            assert_eq!(applied["outcome"], "applied", "{command_id}: {applied}");
            let launch = domain.store().lock().unwrap().request_launch(&command_id.into()).unwrap().expect("the request kept its launch");
            let names: Vec<&str> = launch.attachments.iter().map(|attachment| attachment.name.as_str()).collect();
            assert_eq!(names, ["shot.txt"], "{command_id}: the file was lost on the way to the request");
        }
    }

    fn files_holding(dir: &std::path::Path, needle: &[u8]) -> Vec<std::path::PathBuf> {
        let mut found = vec![];
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if entry.file_type().unwrap().is_dir() {
                found.extend(files_holding(&path, needle));
            } else if std::fs::read(&path).unwrap_or_default().windows(needle.len()).any(|window| window == needle) {
                found.push(path);
            }
        }
        found
    }

    /// The user types the Stripe key on the node's card: it lands in the ignored `.env` of the
    /// worktree and of the main checkout, and the domain, its database and the node only learn
    /// where it went.
    #[tokio::test]
    async fn a_secret_goes_to_its_file_and_never_to_the_domain_or_the_node() {
        use alondra_domain_model::{CardKind, CardSpec, QuestionOption, Recipient, Scope, WorktreeOrigin};
        use alondra_core::secret_destination::SecretDestination;
        const SECRET: &str = "sk_live_never_in_the_domain_42";
        let (home, domain, client) = action_home();
        presented_pr(&*domain);
        let root = crate::test_support::Directory::new();
        let worktree = alondra_engine_doubles::worktrees::testing::task_worktree(&root, "secret");
        let main = root.join("repo");
        std::fs::write(main.join(".git/info/exclude"), ".env\n").unwrap();
        apply_seed_command(&*domain, Actor::System, "worktree", Command::RecordTaskWorktree {
            task_id: "task".into(), path: worktree.to_str().unwrap().into(), origin: WorktreeOrigin::Task, branch: None });
        let destination = SecretDestination { file: ".env".into(), variable: "STRIPE_KEY".into() };
        let not_ignored = SecretDestination { file: "config.env".into(), variable: "STRIPE_KEY".into() };
        let state = domain.state();
        let refused = domain.ports().worktrees().secret_refusal(&state, "agent-a", &"task".into(), &not_ignored).expect("a file git keeps is refused");
        assert!(refused.message.contains("does not ignore"), "{}", refused.message);
        assert!(domain.ports().worktrees().secret_refusal(&state, "agent-a", &"task".into(), &destination).is_none());
        apply_seed_command(&*domain, Actor::Agent { agent_id: "agent-a".into() }, "ask-secret", Command::AskQuestion {
            attachments: vec![], interaction_id: "secret".into(), scope: Scope::Task { task_id: "task".into() }, recipient: Recipient::User,
            body: "Send the Stripe key".into(), blocking: false,
            options: vec![QuestionOption { id: "skip".into(), label: "I can't provide it".into(), description: None }],
            card: CardSpec { secret_destination: Some(destination), ..CardSpec::new(CardKind::Provide, "Send the Stripe key").why("The payments test needs it") },
        });
        let revision = domain.state().interactions[&"secret".into()].revision;
        let reply = ActionId::new(Verb::Reply, "secret", revision, None).unwrap();
        let applied = act(&home, &*domain, &client, FIRST, reply, None, Some(SECRET)).await;
        assert_eq!(applied["outcome"], "applied", "{applied}");
        assert!(!applied.to_string().contains(SECRET), "{applied}");
        for checkout in [&worktree, &main] {
            let env = checkout.join(".env");
            assert_eq!(std::fs::read_to_string(&env).unwrap(), format!("STRIPE_KEY={SECRET}\n"), "{}", env.display());
            assert_eq!(std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(&env).unwrap().permissions()) & 0o777, 0o600);
        }
        let state = domain.state();
        let InteractionPayload::Question { answer: Some(answer), .. } = &state.interactions[&"secret".into()].payload else { panic!("unanswered") };
        assert_eq!(answer.inputs["text"], alondra_domain_model::InputValue::Text("STRIPE_KEY written to .env".into()));
        let message = domain.store().lock().unwrap().pending_messages().unwrap().into_iter()
            .find(|message| message.interaction_id.as_deref() == Some("secret")).expect("the node is told");
        let told = crate::domain_transport::render(&home.0, &state, &message);
        assert!(told.ends_with("STRIPE_KEY written to .env") && !told.contains(SECRET), "{told}");
        assert_eq!(files_holding(&home.0, SECRET.as_bytes()), Vec::<std::path::PathBuf>::new(), "the value is in no file of Alondra's");
    }

    /// Checking a project's MCP servers starts Claude there, which runs the project's own hooks and
    /// servers: like a launch, it needs Claude Code to trust the repository.
    #[tokio::test]
    async fn mcp_servers_are_checked_only_in_a_repository_claude_code_trusts() {
        use alondra_core::accounts::Provider;
        let directory = crate::test_support::Directory::new();
        let (home, user, root) = (directory.join("alondra"), directory.join("user"), directory.join("projects"));
        let project = root.join("app");
        for folder in [&home, &user, &project.join(".git")] { std::fs::create_dir_all(folder).unwrap(); }
        let options = format!("projects_root = {:?}\n{}", root.display().to_string(), alondra_core::accounts::AccountsConfig::fresh().to_toml());
        std::fs::write(alondra_core::options::path_in(&home), options).unwrap();
        let domain = std::sync::Arc::new(crate::engine_tests::open(&home).unwrap());
        domain.enable_sdk(alondra_daemon_engine::sdk_backend::SdkBackend { provider: Provider::Claude, origin: None, native: directory.join("unused-claude"),
            node: directory.join("unused-node"), host: directory.join("unused-host"), node_sha256: String::new(), host_sha256: String::new(), native_sha256: String::new(),
            host_environment: Default::default(), native_environment: crate::test_support::fixture_environment(&user),
            confinement: None, state_root: directory.join("host-state"), io_timeout_seconds: 30, installed_native: false, release: alondra_daemon_engine::sdk_backend::this_release() });
        let client = crate::client_routes::Client::open(domain.clone(), &home, Default::default());
        let repository = project.canonicalize().unwrap();
        let accounts = alondra_engine_doubles::accounts::of(domain.ports());
        accounts.set_trust(None, &[(&repository, false)]);
        accounts.refuse_trust_saves(true);
        let target = alondra_view_model::mcp::project_target("app");
        let check = |lang: &str| {
            let state = domain.state().unwrap();
            ActionRequest { option_id: None, ..pacing_request(&state, Verb::McpCheck, &target, "", lang) }
        };

        for (lang, said) in [("en", "accept to trust it, and check again."), ("es", "acepta confiar en ella y vuelve a comprobar.")] {
            let reply = execute_action(&*domain, &client, &home, "test-device", check(lang), None, || Ok(())).await.unwrap();
            assert_eq!(reply["code"], "workspace_untrusted", "{reply}");
            assert!(reply["message"].as_str().unwrap().ends_with(said), "{reply}");
        }
        assert!(alondra_engine_doubles::agent_host::of(domain.ports()).probed().is_empty(), "Claude never starts in a repository it does not trust");

        accounts.refuse_trust_saves(false);
        let reply = execute_action(&*domain, &client, &home, "test-device", check("en"), None, || Ok(())).await.unwrap();
        assert_eq!(reply["outcome"], "applied", "{reply}");
        assert!(accounts.trusts(None, &repository), "inside the projects folder the repository is trusted on the spot, as for a launch");
    }

    /// The file stopped being ignored after the card was asked: nothing is written and the card
    /// stays open.
    #[tokio::test]
    async fn a_secret_whose_file_git_no_longer_ignores_is_refused_and_written_nowhere() {
        use alondra_domain_model::{CardKind, CardSpec, Recipient, Scope, WorktreeOrigin};
        let (home, domain, client) = action_home();
        presented_pr(&*domain);
        let root = crate::test_support::Directory::new();
        let worktree = alondra_engine_doubles::worktrees::testing::task_worktree(&root, "secret");
        apply_seed_command(&*domain, Actor::System, "worktree", Command::RecordTaskWorktree {
            task_id: "task".into(), path: worktree.to_str().unwrap().into(), origin: WorktreeOrigin::Task, branch: None });
        let destination = alondra_core::secret_destination::SecretDestination { file: ".env".into(), variable: "STRIPE_KEY".into() };
        apply_seed_command(&*domain, Actor::Agent { agent_id: "agent-a".into() }, "ask-secret", Command::AskQuestion {
            attachments: vec![], interaction_id: "secret".into(), scope: Scope::Task { task_id: "task".into() }, recipient: Recipient::User,
            body: "Send the Stripe key".into(), blocking: false,
            options: vec![alondra_domain_model::QuestionOption { id: "skip".into(), label: "I can't provide it".into(), description: None }],
            card: CardSpec { secret_destination: Some(destination), ..CardSpec::new(CardKind::Provide, "Send the Stripe key").why("The payments test needs it") },
        });
        let revision = domain.state().interactions[&"secret".into()].revision;
        let reply = ActionId::new(Verb::Reply, "secret", revision, None).unwrap();
        let refused = act(&home, &*domain, &client, FIRST, reply, None, Some("sk_live_1")).await;
        assert_eq!((refused["outcome"].as_str(), refused["field"].as_str()), (Some("rejected"), Some("text")), "{refused}");
        assert!(!worktree.join(".env").exists() && !root.join("repo/.env").exists());
        let state = domain.state();
        assert!(matches!(&state.interactions[&"secret".into()].payload, InteractionPayload::Question { answer: None, .. }));
    }

    #[tokio::test]
    async fn closing_a_pr_without_merging_closes_it_on_github_and_cancels_the_task() {
        let (home, domain, client) = action_home();
        let github = std::sync::Arc::new(ClosesPrs(Default::default(), None, None, None));
        client.use_github(github.clone());
        presented_pr(&*domain);
        let close = ActionId::new(Verb::CloseUnmerged, "result", domain.state().revision, None).unwrap();
        let reply = act(&home, &*domain, &client, FIRST, close, None, None).await;
        assert_eq!(reply["outcome"], "applied", "{reply}");
        assert_eq!(*github.0.lock().unwrap(), [(7, "Cancelled in Alondra: Task".to_owned())], "closed with the reason, as every PR Alondra closes");
        assert!(domain.state().tasks[&"task".into()].cancelled());
    }

    #[tokio::test]
    async fn closing_a_pr_when_github_does_not_answer_keeps_the_task_and_hides_the_raw_error() {
        let (home, domain, client) = action_home();
        client.use_github(std::sync::Arc::new(ClosesPrs(Default::default(), Some("GitHub is down: raw gh error".into()), None, None)));
        presented_pr(&*domain);
        let close = ActionId::new(Verb::CloseUnmerged, "result", domain.state().revision, None).unwrap();
        let reply = act(&home, &*domain, &client, FIRST, close, None, None).await;
        assert_eq!(reply["result"]["kind"], "failed", "{reply}");
        assert_eq!(reply["message"], "Alondra no pudo contactar con GitHub. No cambió nada; inténtalo de nuevo.");
        assert!(!reply.to_string().contains("raw gh error"), "{reply}");
        assert!(!domain.state().tasks[&"task".into()].cancelled());
    }

    #[tokio::test]
    async fn closing_a_pr_when_github_answers_with_a_limit_says_so_and_when_it_retries() {
        for (resumes, ends) in [(Some(alondra_core::clock::now_millis() + 600_000), "a partir de las"), (None, "en unos minutos.")] {
            let (home, domain, client) = action_home();
            let mut limit = alondra_engine_ports::github_limit::RateLimit::primary("API rate limit exceeded for 203.0.113.7.");
            limit.resumes = resumes;
            client.use_github(std::sync::Arc::new(ClosesPrs(Default::default(), Some(alondra_engine_ports::github::GhFailure::RateLimited(limit)), None, None)));
            presented_pr(&*domain);
            let close = ActionId::new(Verb::CloseUnmerged, "result", domain.state().revision, None).unwrap();
            let reply = act(&home, &*domain, &client, FIRST, close, None, None).await;
            let message = reply["message"].as_str().unwrap();
            assert!(message.contains("API rate limit exceeded for 203.0.113.7.") && message.contains(ends), "{reply}");
            assert!(!message.contains("no pudo contactar"), "{reply}");
            assert!(!domain.state().tasks[&"task".into()].cancelled());
        }
    }

    #[tokio::test]
    async fn closing_cancels_the_task_as_it_is_after_a_change_during_the_close() {
        let (home, domain, client) = action_home();
        presented_pr(&*domain);
        let moved = domain.clone();
        client.use_github(std::sync::Arc::new(ClosesPrs(Default::default(), None,
            Some(Box::new(move || present_again(&*moved, "result-2"))), None)));
        let close = ActionId::new(Verb::CloseUnmerged, "result", domain.state().revision, None).unwrap();
        let reply = act(&home, &*domain, &client, FIRST, close, None, None).await;
        assert_eq!(reply["outcome"], "applied", "the task moved while GitHub answered and is still cancelled: {reply}");
        assert!(domain.state().tasks[&"task".into()].cancelled());
    }

    #[tokio::test]
    async fn a_pr_closed_on_github_cancels_its_task_and_its_card_has_nothing_left_to_close() {
        let (home, domain, client) = action_home();
        let github = std::sync::Arc::new(ClosesPrs(Default::default(), None, None, None));
        client.use_github(github.clone());
        presented_pr(&*domain);
        apply_seed_command(&*domain, Actor::System, "closed-on-github", Command::ObservePrState {
            pr_id: "pr".into(), head: "0123456789abcdef".into(), base: "main".into(),
            state: alondra_domain_model::PrState::Closed, merged_head: None,
        });
        assert!(domain.state().tasks[&"task".into()].cancelled(), "nothing is left to review");
        assert!(domain.read().index().cards().is_empty());
        let close = ActionId::new(Verb::CloseUnmerged, "result", domain.state().revision, None).unwrap();
        let reply = act(&home, &*domain, &client, FIRST, close, None, None).await;
        assert_eq!(reply["result"]["kind"], "refused", "{reply}");
        assert!(github.0.lock().unwrap().is_empty(), "nothing to close on GitHub");
    }

    #[tokio::test]
    async fn accepting_or_merging_from_an_old_card_never_takes_a_newer_delivery() {
        let (home, domain, client) = action_home();
        presented_pr(&*domain);
        let seen = domain.state().revision;
        let accept_old = ActionId::new(Verb::Accept, "result", seen, None).unwrap();
        let merge_old = ActionId::new(Verb::Merge, "result", seen, Some("01234567-result".into())).unwrap();
        present_again(&*domain, "result-2");
        let revision = domain.state().revision;
        for (command_id, action, option) in [(FIRST, accept_old, None), (SECOND, merge_old, Some("squash"))] {
            let reply = act(&home, &*domain, &client, command_id, action, option, None).await;
            assert_eq!(reply["result"]["kind"], "refused", "{reply}");
            assert_eq!(reply["message"], "Hay un resultado más nuevo: revísalo.");
        }
        let state = domain.state();
        assert_eq!(state.revision, revision, "nothing was accepted or authorized");
        assert!(state.merge_authorizations.is_empty());
        let accept_new = ActionId::new(Verb::Accept, "result-2", state.revision, None).unwrap();
        let reply = act(&home, &*domain, &client, "9b2e4d6f-1a3c-4e5b-8f70-a1b2c3d4e5f6", accept_new, None, None).await;
        assert_eq!(reply["outcome"], "applied", "the delivery the user saw can be accepted: {reply}");
    }

    #[tokio::test]
    async fn merging_from_a_card_whose_pr_got_new_commits_authorizes_nothing() {
        let (home, domain, client) = action_home();
        presented_pr(&*domain);
        let merge = ActionId::new(Verb::Merge, "result", domain.state().revision, Some("01234567-result".into())).unwrap();
        apply_seed_command(&*domain, Actor::System, "new-commits", Command::ObservePrState {
            pr_id: "pr".into(), head: "fedcba9876543210".into(), base: "main".into(),
            state: alondra_domain_model::PrState::Open, merged_head: None,
        });
        let reply = act(&home, &*domain, &client, FIRST, merge, Some("squash"), None).await;
        assert_eq!(reply["result"]["kind"], "refused", "{reply}");
        assert_eq!(reply["message"], "La PR #7 tiene commits nuevos desde que la miraste. Revísalos y vuelve a intentarlo.");
        assert!(domain.state().merge_authorizations.is_empty());
    }

    #[tokio::test]
    async fn changes_from_a_card_whose_pr_got_new_commits_ask_before_sending() {
        let (home, domain, client) = action_home();
        presented_pr(&*domain);
        let seen = domain.state().revision;
        let old_card = ActionId::new(Verb::Changes, "pr", seen, Some("deadbeef".into())).unwrap();
        let reply = act(&home, &*domain, &client, FIRST, old_card, None, Some("Rename the table")).await;
        assert_eq!(reply["outcome"], "changed", "{reply}");
        assert_eq!(reply["result"]["kind"], "changed");
        assert_eq!(reply["result"]["title"], "La PR #7 tiene commits nuevos");
        let next = reply["result"]["next"]["id"].as_str().unwrap();
        let sent = act(&home, &*domain, &client, SECOND, ActionId::parse(next).unwrap(), None, Some("Rename the table")).await;
        assert_eq!(sent["outcome"], "applied", "Send anyway applies the changes: {sent}");
    }

    #[tokio::test]
    async fn a_device_that_lost_its_approval_and_a_node_that_is_not_connected_are_refused_in_words() {
        let (home, domain, client) = action_home();
        apply_seed_command(&*domain, Actor::System, "register-agent", Command::RegisterAgent { agent_id: "agent-a".into(), name: "Agent A".into(), at: 0 });
        let interrupt = ActionId::new(Verb::Interrupt, "agent-a", domain.state().revision, None).unwrap();
        let request = action_request(&*domain, FIRST, "es", interrupt.to_string(), None, json!({}));
        let gone = execute_action(&*domain, &client, &home.0, "test-device", request, None, || Ok(())).await.unwrap();
        assert_eq!(gone["code"], "session_unreachable", "{gone}");
        assert_eq!(gone["message"], "«Agent A» no está conectado: su sesión se detuvo. No se envió nada.");
        let request = action_request(&*domain, SECOND, "es", interrupt.to_string(), None, json!({}));
        let revoked = execute_action(&*domain, &client, &home.0, "test-device", request, None, || Err(anyhow::anyhow!("revoked"))).await.unwrap();
        assert_eq!(revoked["message"], "Este dispositivo ya no está aprobado. Vuelve a aprobarlo desde el Mac.");
    }

    #[test]
    fn the_stamp_of_an_answer_names_the_option_by_its_translated_label_never_its_id() {
        use alondra_domain_model::{Author, Hold, Interaction, QuestionOption, Recipient, Scope};
        let option = |id: &str, label: &str| QuestionOption { id: id.into(), label: label.into(), description: None };
        let mut state = alondra_domain_model::DomainState::new("epoch");
        let mut ask = |id: &str, options: Vec<QuestionOption>, hold: Option<Hold>| {
            state.interactions.insert(id.into(), Interaction { system_card: None,
                attachments: vec![], id: id.into(), scope: Scope::Task { task_id: "t-1".into() }, author: Author::System,
                recipient: Recipient::User, body: "Ask".into(), blocking: true, subject: None,
                payload: InteractionPayload::Question { options, answer: None }, revision: 1, order: 1, withdrawn: false,
                card: alondra_domain_model::CardSpec::derived(alondra_domain_model::CardKind::Know, "Read the update"), clarification: None, snoozed_until: None, resurfaced_at_revision: None, shortened: false,
            });
            if let Some(hold) = hold { state.holds.insert(id.into(), hold); }
        };
        ask("permission", vec![option(Hold::ALLOW, "Allow"), option("deny", "Deny")], Some(Hold::Permission));
        ask("fixed", vec![option("done", "Done"), option("cannot", "I can't do it")], None);
        ask("authored", vec![option("additive", "Aditivo"), option("bump", "Subir protocolo")], None);
        let stamp = |lang: &str, interaction: &str, choice: &str| {
            let request = ActionRequest {
                protocol: VIEWS_PROTOCOL, command_id: "5f0c2d9e-8d0b-4c71-9b0e-2b6f5d8f1a10".into(),
                data_epoch: "epoch".into(), client: "ios".into(), lang: lang.into(),
                action_id: String::new(), option_id: Some(choice.into()), input: ActionInput::default(),
            };
            let action = ActionId::new(Verb::Ans, interaction, 1, None).unwrap();
            let lang = if lang == "es" { Lang::Es } else { Lang::En };
            map_domain_action(&state, &action, &request, &[], lang).unwrap().1
        };
        for (interaction, choice, english, spanish) in [
            ("permission", "allow", "Answered · Allow", "Respondida · Permitir"),
            ("permission", "deny", "Answered · Deny", "Respondida · Denegar"),
            ("fixed", "done", "Answered · Done", "Respondida · Hecho"),
            ("authored", "additive", "Answered · Aditivo", "Respondida · Aditivo"),
        ] {
            assert_eq!(stamp("en", interaction, choice), english);
            assert_eq!(stamp("es", interaction, choice), spanish);
        }
    }

// Insert inside crates/daemon-server/src/views/actions.rs::tests.
#[tokio::test]
async fn replaying_changes_from_an_older_pr_card_applies_once_to_the_current_delivery() {
    use alondra_domain_model::{CardSpec, DeliveryTarget, InboxSubject, ReadIndex};
    use alondra_view_model::{Client, Input, Item, LiveSnapshot, Outcome, OutcomeKind, RenderContext, Transport};

    fn painted_reply(domain: &dyn alondra_engine_ports::Runtime, interaction: &str) -> String {
        let state = domain.state();
        let index = ReadIndex::build(&state);
        let live = LiveSnapshot::default();
        let view = alondra_views::build(&format!("card:{interaction}"), RenderContext {
            domain: &state, index: &index, live: &live, client: Client::Ios, lang: Lang::Es,
            transport: Transport::Loopback, cursor: "cursor", rendered_at: "2026-11-01T10:00:00Z",
        }).unwrap();
        let card = view.sections.iter().flat_map(|section| &section.items).find_map(|item| {
            let Item::Card(card) = item else { return None };
            Some(card)
        }).expect("the open PR delivery is painted as a card");
        let action = card.reply.as_ref().expect("the PR card offers its feedback field");
        assert!(matches!(action.input, Input::Text { .. }));
        action.id.clone()
    }

    let (home, domain, client) = action_home();
    let node = Actor::Agent { agent_id: "agent-a".into() };
    apply_seed_command(&*domain, Actor::System, "register-agent", Command::RegisterAgent {
        agent_id: "agent-a".into(), name: "Agent A".into(), at: 0,
    });
    apply_seed_command(&*domain, Actor::User { user_id: "user".into() }, "request", Command::CreateRequest {
        request_id: "request".into(), body: "Work".into(), auto_merge: false, maintenance: false, message: false,
    });
    apply_seed_command(&*domain, Actor::Orchestrator { generation: 0 }, "task", Command::CreateTask { priority: Default::default(),
        task_id: "task".into(), request_id: "request".into(), title: "Task".into(), agent_id: Some("agent-a".into()),
        review_prs: false, dependencies: Default::default(), stack: None, plan_items: None, continues: None,
        launch: Some(alondra_domain_model::LaunchPlan::new("node", "/synthetic/repository")),
    });
    let head = "1".repeat(40);
    apply_seed_command(&*domain, node.clone(), "register-pr", Command::RegisterPr {
        task_id: "task".into(), pr_id: "pr".into(), host: "github.com".into(), repository: "acme/widgets".into(),
        number: 7, head: head.clone(), base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None
    });
    let present = |interaction: &str, text: &str| Command::PresentResult {
        checklist: vec![], attachments: vec![], task_id: "task".into(), interaction_id: interaction.into(), body: text.into(),
        targets: vec![DeliveryTarget::PullRequest { pr_id: "pr".into(), head: head.clone() }],
        is_final: true, nothing_to_review: false, card: CardSpec::delivery("Review the result", &[], true),
    };
    apply_seed_command(&*domain, node.clone(), "present-old", present("old-delivery", "The first explanation"));
    let old_action = painted_reply(&*domain, "old-delivery");
    let parsed_old = ActionId::parse(&old_action).unwrap();
    assert_eq!(parsed_old.verb, Verb::Changes);
    assert_eq!(parsed_old.subject, "pr");
    assert_eq!(parsed_old.extra.as_deref(), Some(&head[..8]));

    apply_seed_command(&*domain, node, "present-new", present("new-delivery", "The revised explanation"));
    let parsed_new = ActionId::parse(&painted_reply(&*domain, "new-delivery")).unwrap();
    assert_eq!((parsed_new.verb, &parsed_new.subject, &parsed_new.extra),
        (parsed_old.verb, &parsed_old.subject, &parsed_old.extra));
    assert!(parsed_new.revision > parsed_old.revision);
    let before = domain.state();
    assert!(before.interactions[&InteractionId::from("old-delivery")].withdrawn);
    assert!(!before.interactions[&InteractionId::from("new-delivery")].withdrawn);
    let index = ReadIndex::build(&before);
    assert_eq!(index.cards().len(), 1, "the PR has one current card after redelivery");
    assert!(matches!(&index.cards()[0].subject, InboxSubject::Interaction { interaction_id, .. }
        if *interaction_id == InteractionId::from("new-delivery")));
    assert_eq!(before.pull_requests[&PrId::from("pr")].head, head);
    let old_agent_messages = domain.store().lock().unwrap().pending_messages().unwrap().into_iter()
        .filter(|message| message.recipient_kind == "agent").count();

    let mut request = action_request(&*domain, "20000000-0000-4000-8000-000000000001", "es",
        old_action, None, json!({}));
    request.input.text = Some("Rename the table".into());
    let first = execute(&*domain, &client, &home.0, "test-device", request.clone(), None, || Ok(())).await;
    assert_eq!(first.status(), StatusCode::OK);
    let first: Value = serde_json::from_slice(&axum::body::to_bytes(first.into_body(), 1024 * 1024).await.unwrap()).unwrap();
    assert_eq!(first["outcome"], "applied", "the older action applies to the current delivery: {first}");
    let applied = domain.state();
    let InteractionPayload::Delivery { feedback, .. } = &applied.interactions[&InteractionId::from("new-delivery")].payload else {
        panic!("the current presentation remains a delivery")
    };
    assert_eq!(feedback.len(), 1);
    assert_eq!(feedback[0].instruction, Instruction::Changes);
    assert_eq!(feedback[0].body, "Rename the table");
    let InteractionPayload::Delivery { feedback: older, .. } = &applied.interactions[&InteractionId::from("old-delivery")].payload else {
        panic!("the withdrawn presentation remains in history")
    };
    assert!(older.is_empty());
    assert_eq!(applied.tasks[&TaskId::from("task")].final_presentation, Some("new-delivery".into()));
    let inputs = applied.lifecycle_of(&"task".into()).unwrap().pending_inputs().into_iter().cloned().collect::<Vec<_>>();
    let pending = domain.store().lock().unwrap().pending_messages().unwrap();
    let agent_messages: Vec<_> = pending.iter().filter(|message| message.recipient_kind == "agent").collect();
    assert_eq!(agent_messages.len(), old_agent_messages + 1, "the new user message is kept for the node once");
    assert_eq!(agent_messages.last().unwrap().interaction_id.as_deref(), Some("new-delivery"));
    let outbox: Vec<_> = pending.into_iter().map(|message| message.id).collect();

    for attempt in 1..=67 {
        let replay = execute(&*domain, &client, &home.0, "test-device", request.clone(), None, || Ok(())).await;
        assert_eq!(replay.status(), StatusCode::OK, "replay {attempt}");
        let replay: Value = serde_json::from_slice(&axum::body::to_bytes(replay.into_body(), 1024 * 1024).await.unwrap()).unwrap();
        let result: Outcome = serde_json::from_value(replay["result"].clone()).unwrap();
        assert!(matches!(result.kind, OutcomeKind::Done | OutcomeKind::Refused) && result.next.is_none(),
            "replay {attempt} finishes without asking to send again: {replay}");
        assert!(replay["outcome"] == "applied" || replay["outcome"] == "no_longer_available", "{replay}");
        assert!(replay.get("confirm").is_none());
        let after = domain.state();
        assert_eq!(after, applied, "replay {attempt} changed the domain instead of replaying the first result");
        assert_eq!(after.lifecycle_of(&"task".into()).unwrap().pending_inputs().into_iter().cloned().collect::<Vec<_>>(), inputs);
        assert_eq!(domain.store().lock().unwrap().pending_messages().unwrap().into_iter().map(|message| message.id).collect::<Vec<_>>(),
            outbox, "replay {attempt} duplicated an outbox message");
    }
}

}
