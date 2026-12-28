// implements: codex-cut/codex-cut
use alondra_provider_host::{HostScope, InputRecord};
use alondra_agent_application::{Normalization, ObservationMetadata, ObservationNormalizer};
use alondra_agent_protocol::{Body, ControlResult, DecisionKind, DecisionOutcome, FramedReader, Observation as WireObservation, SdkEventKind, SignIn};
use alondra_foundation::{ContinuationId, InputId, MessageUuid, TurnId, WorkId};
use alondra_provider_contract::{runs_gh_pr_close, ENDED_WITHOUT_RESULT, AdapterError, ApiFailure, DecisionKind as ContractDecisionKind, DecisionResponse, InputStage, McpServerReport, McpSignInReport, Observation, OrderedObservation, TurnDisposition, TurnOutcome};
use alondra_store::{ContextSource, TaskContextItem};
use serde::{de::IgnoredAny, Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap,BTreeSet};
use std::io::Cursor;

/// Codex's translation, read under what the transport knows of the host.
pub(super) struct Normalizer<'a>(pub &'a HostScope);
impl std::ops::Deref for Normalizer<'_> {
    type Target = HostScope;
    fn deref(&self) -> &HostScope {
        self.0
    }
}
#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Checkpoint {
    cursor: u64,
    initialized: bool,
    /// Inputs of ours the host queued while a turn ran: Codex holds each from then on.
    #[serde(default)]
    queued: BTreeSet<String>,
    #[serde(default)]
    blocked_policy:Option<String>,
    #[serde(default)]
    process: String,
    thread: Option<String>,
    turn: Option<String>,
    #[serde(default)]
    model:Option<String>,
    #[serde(default)]
    model_turn:Option<String>,
    #[serde(default)]
    rerouted_turn:Option<String>,
    #[serde(default)]
    cwd:Option<String>,
    work: BTreeMap<String, Work>,
    asked: BTreeMap<u64, String>,
    continuation: Option<String>,
    #[serde(default)]
    continuations: BTreeSet<String>,
    #[serde(default)]
    child_continuations:BTreeMap<String,u64>,
    #[serde(default)]
    input_starts:BTreeMap<String,u64>,
    #[serde(default)]
    child_groups: BTreeMap<String,BTreeSet<String>>,
    #[serde(default)]
    child_activations: BTreeMap<String,String>,
    #[serde(default)]
    accepted: BTreeMap<String, String>,
    #[serde(default)]
    accepted_plans: BTreeMap<String, PlanAcceptance>,
    /// Codex said the thread went idle while its turn was open: that turn's turn/completed comes
    /// next, and anything else ends the turn without a result.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    idled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reviewed: Option<Reviewed>,
    /// Written while Alondra followed Code Mode scripts as work: read from older checkpoints, never written.
    #[serde(default, skip_serializing)]
    code_cells: Option<IgnoredAny>,
    #[serde(default, skip_serializing)]
    ended_cells: Option<IgnoredAny>,
    #[serde(default, skip_serializing)]
    completed_root_turn: Option<IgnoredAny>,
}
/// Work keys of the scripts older releases opened; they end on the first observation after an upgrade.
const LEGACY_CELL_WORK: &str = "code-cell:";
/// What Codex's approval reviewer did during the open turn: the actions it refused, and whether it
/// warned that it stops the turn for refusing too many.
#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Reviewed {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    stopping: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    denied: Vec<String>,
}
impl Reviewed {
    fn refused(&mut self, action: String) {
        if self.denied.len() < DENIED_KEPT && !self.denied.contains(&action) { self.denied.push(action); }
    }
}
const DENIED_KEPT: usize = 16;
const DENIED_CHARS: usize = 200;
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PlanAcceptance { epoch: u64, request: String, client: String }
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Work { id: String, turn: String, #[serde(default, skip_serializing_if = "std::ops::Not::not")] background: bool }

pub fn live_scope(bytes:&[u8])->Option<alondra_provider_contract::LiveScope>{
    let state:Checkpoint=serde_json::from_slice(bytes).ok()?;
    Some(alondra_provider_contract::LiveScope{thread:state.thread.filter(|thread|!thread.is_empty())?,turn:state.turn,model:state.model,model_turn:state.model_turn,rerouted_turn:state.rerouted_turn,cwd:state.cwd})
}

pub fn blocked_policy(bytes:&[u8])->Option<String>{serde_json::from_slice::<Checkpoint>(bytes).ok()?.blocked_policy.filter(|reason|!reason.is_empty() && reason.len()<=1024)}
pub fn background_left(bytes: &[u8]) -> Vec<String> {
    serde_json::from_slice::<Checkpoint>(bytes).map(|state| state.work.into_values().map(|work| work.id).collect()).unwrap_or_default()
}
fn invalid<T>() -> Result<T, AdapterError> { Err(AdapterError::InvalidObservation) }
fn storage(error: impl std::fmt::Debug) -> AdapterError { AdapterError::Storage(format!("{error:?}")) }
fn string<'a>(value: &'a Value, key: &str) -> Option<&'a str> { value.get(key).and_then(Value::as_str) }
fn scoped(batch: &OrderedObservation, process: &str, kind: &str, id: &str) -> String {
    format!("codex:{}:{process}:{kind}:{id}", batch.execution.generation())
}
fn native_turn(batch: &OrderedObservation, process: &str, id: &str) -> Result<TurnId, AdapterError> {
    TurnId::new(scoped(batch, process, "turn", id)).map_err(|_| AdapterError::InvalidObservation)
}
fn lookup(metadata: &ObservationMetadata<'_, '_>, id: &str) -> Result<InputId, AdapterError> {
    let message_id = MessageUuid::new(id).map_err(|_| AdapterError::InvalidObservation)?;
    let bytes = serde_json::to_vec(&InputRecord { message_id }).map_err(|_| AdapterError::InvalidObservation)?;
    let records = metadata.find_inputs(&[bytes]).map_err(storage)?.ok_or(AdapterError::UnknownInput)?;
    if records.len() != 1 { return invalid(); }
    Ok(records[0].input().clone())
}

/// The checkpoint the observation before `batch` left, which `batch` must follow.
fn prior_checkpoint(batch: &OrderedObservation, metadata: &ObservationMetadata<'_, '_>) -> Result<Checkpoint, AdapterError> {
    match metadata.checkpoint().map_err(storage)? {
        Some(prior) => {
            let state: Checkpoint = serde_json::from_slice(prior.bytes()).map_err(|_| AdapterError::InvalidObservation)?;
            if state.cursor != prior.cursor() || state.cursor.checked_add(1) != Some(batch.cursor) { return invalid(); }
            Ok(state)
        }
        None if batch.cursor == 1 => Ok(Checkpoint::default()),
        None => invalid(),
    }
}

impl ObservationNormalizer for Normalizer<'_> {
    fn skip(&self, batch: &OrderedObservation, metadata: &ObservationMetadata<'_, '_>) -> Result<Normalization, AdapterError> {
        if &batch.execution != metadata.execution() || batch.cursor != metadata.cursor() { return invalid(); }
        let mut state = prior_checkpoint(batch, metadata)?;
        state.cursor = batch.cursor;
        Normalization::new(Vec::new(), serde_json::to_vec(&state).map_err(|_| AdapterError::InvalidObservation)?)
    }
    fn normalize(&self, batch: &OrderedObservation, metadata: &ObservationMetadata<'_, '_>) -> Result<Normalization, AdapterError> {
        if &batch.execution != metadata.execution() || batch.cursor != metadata.cursor() || self.session.is_none() || batch.evidence.is_empty() || batch.evidence.len() > alondra_agent_protocol::MAX_FRAME_BYTES { return invalid(); }
        let mut framed = (batch.evidence.len() as u32).to_be_bytes().to_vec(); framed.extend_from_slice(&batch.evidence);
        let received = FramedReader::new(Cursor::new(framed)).read_received().map_err(|_| AdapterError::InvalidObservation)?.ok_or(AdapterError::InvalidObservation)?;
        let Body::Event(event) = &received.frame().body else { return invalid() };
        let alondra_agent_protocol::Execution::Task(execution) = &event.execution else { return invalid() };
        if event.cursor != batch.cursor || self.fence.as_ref() != Some(&event.fence)
            || execution.task_id != *batch.execution.task() || execution.agent_id != *batch.execution.node()
            || execution.conversation_id != batch.execution.conversation().as_str()
            || execution.process_instance_id != batch.execution.instance().as_str()
            || execution.generation != batch.execution.generation() || event.fence.host_id != batch.execution.host().as_str() { return invalid(); }
        event.validate().map_err(|_| AdapterError::InvalidObservation)?;
        let mut state = prior_checkpoint(batch, metadata)?;
        if self.first_cursor == Some(batch.cursor) { state.queued.clear(); state.turn = None; state.idled = false; state.model_turn=None;state.rerouted_turn=None;state.work.clear(); state.continuation = None; state.continuations.clear(); state.child_continuations.clear();state.input_starts.clear();state.child_groups.clear();state.child_activations.clear(); }
        let mut facts = Vec::new();
        end_legacy_cells(batch, &mut state, &mut facts)?;
        match &event.observation {
            WireObservation::DecisionRequested { request_id, tool_use_id, kind, payload } => {
                if state.asked.len() >= 64 || state.asked.values().any(|id| id == &request_id.0) { return invalid(); }
                state.asked.insert(batch.cursor, request_id.0.clone());
                let kind = match kind { DecisionKind::Permission => ContractDecisionKind::Permission, DecisionKind::Question => ContractDecisionKind::Question, DecisionKind::Plan => ContractDecisionKind::Plan, DecisionKind::Elicitation => ContractDecisionKind::Elicitation };
                facts.push(Observation::Asked {
                    request: request_id.0.clone(), epoch: batch.cursor, tool_use: tool_use_id.clone(),
                    kind, response: decision_response(kind),
                    payload: serde_json::to_vec(payload).map_err(|_| AdapterError::InvalidObservation)?,
                });
            }
            WireObservation::DecisionSettled { request_id, epoch, outcome } => {
                if state.asked.get(epoch) != Some(&request_id.0) { return invalid(); }
                state.asked.remove(epoch);
                facts.push(Observation::DecisionSettled { epoch: *epoch, answered: *outcome == DecisionOutcome::Answered, continued: state.turn.is_some() || !state.work.is_empty() });
            }
            WireObservation::Sdk { kind: SdkEventKind::ControlResult, payload, .. } => {
                let result: ControlResult = serde_json::from_value(payload.clone()).map_err(|_| AdapterError::InvalidObservation)?;
                facts.push(match result {
                    ControlResult::McpStatus { servers, .. } | ControlResult::McpReconnect { servers, .. } | ControlResult::McpClearAuth { servers, .. } => Observation::McpServers { servers: servers.into_iter().map(|server| McpServerReport { traits: alondra_foundation::McpTraits::default(), name: server.name, status: server.status, error: server.error, source: server.source, transport: server.transport, url: server.url }).collect() },
                    ControlResult::McpAuthenticate { server, sign_in, .. } => Observation::McpSignIn { server, sign_in: match sign_in {
                        SignIn::Browser { url, callback_port, state } => McpSignInReport::Browser { url, callback_port, state },
                        SignIn::Connected {} => McpSignInReport::Connected, SignIn::Refused { error } => McpSignInReport::Refused { error },
                    } },
                });
            }
            WireObservation::Sdk { payload, .. } => {
                let method = string(payload, "method").unwrap_or("");
                let params = payload.get("params").unwrap_or(&Value::Null);
                if method == "alondra/threadReady" {
                    let thread = string(params, "threadId").ok_or(AdapterError::InvalidObservation)?;
                    if state.thread.as_deref().is_some_and(|previous| previous != thread) { return invalid(); }
                    state.thread = Some(thread.to_owned());state.blocked_policy=None;
                    let process = string(params, "processGeneration").ok_or(AdapterError::InvalidObservation)?;
                    if state.initialized && state.process != process {
                        state.turn = None; state.idled = false; state.model_turn=None;state.rerouted_turn=None;state.work.clear(); state.asked.clear(); state.accepted.clear(); state.queued.clear(); state.accepted_plans.clear(); state.continuation = None; state.continuations.clear(); state.child_continuations.clear();state.input_starts.clear();state.child_groups.clear();state.child_activations.clear();
                    }
                    state.model=string(params,"model").filter(|model|!model.is_empty()).map(str::to_owned);state.cwd=string(params,"cwd").map(str::to_owned);
                    state.process = process.to_owned();
                    if !state.initialized { state.initialized = true; facts.push(Observation::Available); }
                } else if method.starts_with("alondra/codeCell") {
                } else if method == "alondra/transportFailed" && !self.host_ended {
                    facts.push(Observation::TransportLost);
                } else if method=="alondra/inputRefused" && params.get("nativeSubmitted").and_then(Value::as_bool)==Some(false) {
                    if state.initialized{fold(batch,&mut state,method,params,&mut facts,|id|lookup(metadata,id))?;}
                } else if string(params, "threadId") == state.thread.as_deref() && state.thread.is_some() {
                    fold(batch, &mut state, method, params, &mut facts, |id| lookup(metadata, id))?;
                }
            }
            WireObservation::ProcessExited { .. } if !self.host_ended => facts.push(Observation::ResourceReleased),
            _ => {}
        }
        if let Some(reason)=crate::context::account_refusal(batch){state.blocked_policy=Some(reason.to_owned());}
        state.cursor = batch.cursor;
        let bytes = serde_json::to_vec(&state).map_err(|_| AdapterError::InvalidObservation)?;
        Normalization::new(facts, bytes)?.with_context(public_context(batch, &event.observation, state.thread.as_deref(), &state.process)?)
    }
}

fn fold(batch: &OrderedObservation, state: &mut Checkpoint, method: &str, params: &Value, facts: &mut Vec<Observation>, lookup: impl FnOnce(&str) -> Result<InputId, AdapterError>) -> Result<(), AdapterError> {
    if state.thread.as_deref().is_some_and(|root|string(params,"threadId").is_some_and(|thread|thread!=root)){return Ok(())}
    let status = (method == "thread/status/changed").then(|| params.pointer("/status/type").and_then(Value::as_str)).flatten();
    if state.idled && method != "turn/completed" && status != Some("idle") {
        if state.turn.is_some() {
            end_turn(batch, state, TurnOutcome::Failed { code: ENDED_WITHOUT_RESULT.into() }, facts, TurnDisposition::Reusable)?;
        } else {
            state.idled = false;
            reconcile(state, facts)?;
        }
    }
    match method {
        // Codex's own word on the thread: idle as the turn is over, just before its
        // turn/completed. An input of ours is taken only when Codex records it as the turn's user
        // message, which names it.
        // A turn Codex started for an input of ours that it has not recorded yet is still open: the
        // thread is reconciled only once that turn says what became of the input.
        "thread/status/changed" => match status {
            Some("idle") if state.turn.is_some() || !state.accepted.is_empty() => state.idled = true,
            Some("idle") => reconcile(state, facts)?,
            _ => {}
        },
        // The host keeps an input sent during a turn and starts it once that turn is over: it holds
        // the input from now on.
        "alondra/inputQueued" => {
            let client = string(params, "inputId").filter(|id| !id.is_empty() && id.len() <= 256).ok_or(AdapterError::InvalidObservation)?;
            if state.queued.len() >= 64 || !state.queued.insert(client.into()) { return invalid(); }
            match lookup(client) {
                Ok(input) => facts.push(Observation::Input { input, stage: InputStage::Accepted }),
                Err(AdapterError::UnknownInput) => {},
                Err(error) => return Err(error),
            }
        }
        "alondra/inputStarting"=>{
            let input=string(params,"inputId").filter(|id|!id.is_empty() && id.len()<=256).ok_or(AdapterError::InvalidObservation)?;
            if state.input_starts.len()>=64 || state.input_starts.contains_key(input){return invalid()}
            state.input_starts.insert(input.into(),batch.cursor);
        }
        "alondra/inputRefused" => {
            if params.get("nativeSubmitted").and_then(Value::as_bool)!=Some(false){return invalid()}
            let client=string(params,"inputId").ok_or(AdapterError::InvalidObservation)?;
            state.queued.remove(client);state.input_starts.remove(client);facts.push(Observation::Input { input:lookup(client)?, stage: InputStage::Refused });
        }
        // Codex answered the turn/start of an input of ours with an error: it refused it.
        "alondra/inputRejected" => {
            let client=string(params,"inputId").ok_or(AdapterError::InvalidObservation)?;
            if state.accepted.values().any(|accepted|accepted==client){return invalid()}
            state.input_starts.remove(client);facts.push(Observation::Input { input:lookup(client)?, stage: InputStage::Refused });
        }
        "alondra/planContinuationAccepted" => {
            let epoch = params.get("epoch").and_then(Value::as_u64).ok_or(AdapterError::InvalidObservation)?;
            let request = string(params, "requestId").ok_or(AdapterError::InvalidObservation)?;
            if state.asked.get(&epoch).map(String::as_str) != Some(request) || !request.starts_with("plan:") || state.turn.is_some() || state.accepted_plans.len() >= 64 { return invalid(); }
            let turn = string(params, "turnId").ok_or(AdapterError::InvalidObservation)?;
            let client = string(params, "inputId").ok_or(AdapterError::InvalidObservation)?;
            state.accepted_plans.insert(turn.into(), PlanAcceptance { epoch, request: request.into(), client: client.into() });
        }
        "alondra/inputAccepted" => {
            let client = string(params, "inputId").ok_or(AdapterError::InvalidObservation)?;
            let turn = string(params, "turnId").ok_or(AdapterError::InvalidObservation)?;
            if state.accepted.len() >= 64 { return invalid(); }
            if state.accepted.get(turn).is_some_and(|previous| previous != client) { return invalid(); }
            state.accepted.insert(turn.into(), client.into());
            match lookup(client) {
                Ok(_) if state.queued.remove(client) => {},
                Ok(input) => facts.push(Observation::Input { input, stage: InputStage::Accepted }),
                Err(AdapterError::UnknownInput) => {},
                Err(error) => return Err(error),
            }
            if state.rerouted_turn.as_deref()!=Some(turn){state.model=string(params,"model").filter(|model|!model.is_empty()).map(str::to_owned).or_else(||state.model.clone());}
            if string(params,"model").is_some() || state.rerouted_turn.as_deref()==Some(turn){state.model_turn=Some(turn.into());}
        }
        "model/rerouted"=>{
            if let (Some(turn),Some(from),Some(to))=(string(params,"turnId"),string(params,"fromModel"),string(params,"toModel"))
                && (state.turn.as_deref()==Some(turn) || state.accepted.contains_key(turn)) && !to.is_empty() && string(params,"reason")==Some("highRiskCyberActivity") && state.model.as_deref().is_none_or(|model|model==from){state.model=Some(to.into());state.model_turn=Some(turn.into());state.rerouted_turn=Some(turn.into());}
        }
        "alondra/childQuiescent"=>{
            let child=string(params,"childThreadId").ok_or(AdapterError::InvalidObservation)?;
            let activation=string(params,"activationKey").ok_or(AdapterError::InvalidObservation)?;
            if state.child_activations.get(child).map(String::as_str)!=Some(activation){return Ok(())}
            let mut ended=vec![];
            for (id,children) in &mut state.child_groups{
                if children.remove(child) && children.is_empty(){ended.push(id.clone())}
            }
            for id in ended{state.child_groups.remove(&id);end_work(batch,state,&id,facts,true)?;}
        }
        "turn/started" => {
            if let Some(id) = params.pointer("/turn/id").and_then(Value::as_str) {
                if state.turn.is_none() && !state.accepted.contains_key(id) && !state.accepted_plans.contains_key(id) {
                    let turn = native_turn(batch, &state.process, id)?;
                    if let Some(legacy)=state.continuation.take(){state.continuations.insert(legacy);}
                    let resumed=state.continuations.iter().find(|id|!state.child_continuations.contains_key(*id)).cloned();if let Some(id)=&resumed{state.continuations.remove(id);}
                    match resumed{
                        Some(continuation)=>facts.push(Observation::TurnResumed{continuation:ContinuationId::new(continuation).map_err(|_|AdapterError::InvalidObservation)?,turn}),
                        None=>facts.push(Observation::TurnUnprompted{turn}),
                    }
                    consume_continuations(state,facts,None)?;
                    state.turn = Some(id.to_owned());if state.model_turn.as_deref()!=Some(id){state.model_turn=None;state.rerouted_turn=None;}
                }
            }
        }
        "guardianWarning" => if state.turn.is_some() { state.reviewed.get_or_insert_default().stopping = true; },
        "item/autoApprovalReview/completed" => {
            if state.turn.is_some() && string(params, "turnId") == state.turn.as_deref()
                && matches!(params.pointer("/review/status").and_then(Value::as_str), Some("denied" | "aborted"))
                && let Some(action) = params.get("action").and_then(reviewed_action)
            {
                state.reviewed.get_or_insert_default().refused(action);
            }
        }
        "turn/completed" => {
            let id = params.pointer("/turn/id").and_then(Value::as_str);
            if let Some(turn) = id && state.turn.as_deref() != Some(turn) && let Some(client) = state.accepted.remove(turn) {
                // The turn Codex started for an input of ours ended without recording it.
                state.input_starts.remove(&client);
                facts.push(Observation::Input { input: lookup(&client)?, stage: InputStage::Discarded });
                if state.turn.is_none() && state.accepted.is_empty() && std::mem::take(&mut state.idled) { reconcile(state, facts)?; }
            } else if id.is_some() && id == state.turn.as_deref() {
                let status = params.pointer("/turn/status").and_then(Value::as_str).unwrap_or("");
                let outcome = match status {
                    "completed" => Some(TurnOutcome::Completed),
                    "interrupted" => Some(interrupted_outcome(params.get("turn").unwrap_or(&Value::Null), state.reviewed.take())),
                    "failed" => Some(failed_outcome(params.get("turn").unwrap_or(&Value::Null), state.thread.as_deref().is_some_and(|thread| string(params, "threadId") == Some(thread)))),
                    _ => None,
                };
                match outcome {
                    Some(outcome) => {
                        let disposition = turn_disposition(&outcome);
                        end_turn(batch, state, outcome, facts, disposition)?;
                    }
                    None => facts.push(Observation::UnreadTurnEnd),
                }
            }
        }
        // A command whose call returned while it runs on as a session the model reads and writes
        // later: its first event may carry no process, and this one names it.
        "item/commandExecution/terminalInteraction" => {
            if let (Some(id), Some(_)) = (string(params, "itemId"), string(params, "processId").filter(|process| !process.is_empty()))
                && let Some(work) = state.work.get_mut(id)
            {
                work.background = true;
            }
        }
        "thread/closed" => {
            let open: Vec<String> = state.work.keys().cloned().collect();
            for key in open { cancel_work(batch, state, &key, facts)?; }
            state.child_groups.clear();
        }
        "item/started" | "item/completed" => {
            let item = params.get("item").unwrap_or(&Value::Null);
            let item_type = string(item, "type").unwrap_or("");
            let id = string(item, "id").unwrap_or("");
            if item_type == "userMessage" {
                if let (Some(turn), Some(client)) = (string(params, "turnId"), string(item, "clientId")) {
                    if state.accepted.get(turn).map(String::as_str) == Some(client) {
                        let input = lookup(client)?;
                        match state.turn.as_deref() {
                            Some(previous) if previous == turn => facts.push(Observation::Input { input, stage: InputStage::Started }),
                            Some(_) => return invalid(),
                            None => { state.turn = Some(turn.into()); facts.push(Observation::TurnStarted { input, turn: native_turn(batch, &state.process, turn)? }); }
                        }
                        state.accepted.remove(turn);
                        let started=state.input_starts.remove(client);consume_continuations(state,facts,started)?;
                    } else if state.accepted_plans.get(turn).is_some_and(|plan| plan.client == client) {
                        if state.turn.is_some() { return invalid(); }
                        let plan = state.accepted_plans.remove(turn).unwrap();
                        if state.asked.remove(&plan.epoch).as_deref() != Some(&plan.request) { return invalid(); }
                        state.turn = Some(turn.into());
                        facts.push(Observation::TurnUnprompted { turn: native_turn(batch, &state.process, turn)? });
                        facts.push(Observation::DecisionSettled { epoch: plan.epoch, answered: true, continued: true });
                        let started=state.input_starts.remove(client);consume_continuations(state,facts,started)?;
                    }
                }
            }
            if item_type=="subAgentActivity"{
                if matches!(string(item,"kind"),Some("started"|"interacted")) && let Some(child)=string(item,"agentThreadId"){
                    if state.child_activations.contains_key(child){state.child_activations.insert(child.into(),id.into());}
                }
            }
            if item_type=="collabAgentToolCall"{
                let activating=matches!(string(item,"tool"),Some("spawnAgent"|"sendInput"|"resumeAgent"|"followupTask"));
                let key=format!("collab:{id}");
                if activating && (method=="item/started" || !state.work.contains_key(&key)){start_work(batch,state,&key,facts)?;}
                if activating{
                    let receivers:BTreeSet<_>=item.get("receiverThreadIds").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).filter(|id|!id.is_empty()).map(str::to_owned).collect();
                    if receivers.len()>64 || state.child_activations.len().saturating_add(receivers.len())>128{return invalid()}
                    for receiver in &receivers{state.child_activations.insert(receiver.clone(),id.into());}
                    if !receivers.is_empty(){state.child_groups.entry(key.clone()).or_default().extend(receivers);}
                    else if method=="item/completed" && string(item,"status")==Some("failed"){end_work(batch,state,&key,facts,true)?;}
                }
            }
            if method == "item/completed" && item_type == "agentMessage" && string(item, "text").is_some() { facts.push(Observation::ModelAnswered); }
            if method == "item/completed" && string(item, "status") == Some("declined") && state.turn.is_some()
                && string(params, "turnId").is_none_or(|turn| Some(turn) == state.turn.as_deref())
                && let Some(action) = declined_item(item)
            {
                state.reviewed.get_or_insert_default().refused(action);
            }
            if method == "item/completed" && item_type == "commandExecution" && item.get("exitCode").and_then(Value::as_i64) == Some(0)
                && string(item, "command").is_some_and(runs_gh_pr_close)
            {
                facts.push(Observation::PullRequestsChanged);
            }
            if ["commandExecution", "mcpToolCall", "dynamicToolCall"].contains(&item_type) && !id.is_empty() {
                let finished = method == "item/completed" && !(item_type=="commandExecution" && string(item,"status")==Some("inProgress"));
                let background = item_type == "commandExecution" && string(item, "processId").is_some_and(|process| !process.is_empty());
                if !finished && let Some(work) = state.work.get_mut(id) { work.background |= background; }
                else if !finished && state.work.len() < 64 {
                    if let Some(turn) = state.turn.as_deref() {
                        let work = scoped(batch, &state.process, "work", id);
                        facts.push(Observation::WorkStarted { turn: native_turn(batch, &state.process, turn)?, work: WorkId::new(work.clone()).map_err(|_| AdapterError::InvalidObservation)? });
                        state.work.insert(id.into(), Work { id: work, turn: turn.into(), background });
                    }
                } else if finished {
                    end_work(batch,state,id,facts,false)?;
                    if item_type == "mcpToolCall" && item.get("error").is_some_and(|error| !error.is_null()) { facts.push(Observation::McpToolFailed); }
                }
            }
        }
        _ => {}
    }
    Ok(())
}
/// Ends the open turn with `outcome`, and with it the foreground work it ran; after an idle thread,
/// what still runs is reconciled with the task's record.
fn end_turn(batch: &OrderedObservation, state: &mut Checkpoint, outcome: TurnOutcome, facts: &mut Vec<Observation>, disposition: TurnDisposition) -> Result<(), AdapterError> {
    let Some(turn) = state.turn.take() else { return Ok(()) };
    state.reviewed = None;
    let left: Vec<String> = state.work.iter().filter(|(key, work)| work.turn == turn && !work.background && !key.starts_with("collab:")).map(|(key, _)| key.clone()).collect();
    for key in left { cancel_work(batch, state, &key, facts)?; }
    facts.push(Observation::TurnEnded { turn: native_turn(batch, &state.process, &turn)?, outcome, disposition });
    // An input the host queued during the turn starts next: the thread is not idle.
    if std::mem::take(&mut state.idled) && state.queued.is_empty() { reconcile(state, facts)?; }
    Ok(())
}
/// The thread is idle: of its work only what a command left in the background and the subagents
/// it started go on.
fn reconcile(state: &mut Checkpoint, facts: &mut Vec<Observation>) -> Result<(), AdapterError> {
    state.work.retain(|key, work| work.background || key.starts_with("collab:"));
    let live = state.work.values().map(|work| WorkId::new(work.id.clone()).map_err(|_| AdapterError::InvalidObservation)).collect::<Result<_, _>>()?;
    facts.push(Observation::Reconciled { idle: true, live });
    Ok(())
}
fn consume_continuations(state:&mut Checkpoint,facts:&mut Vec<Observation>,input_started:Option<u64>)->Result<(),AdapterError>{
    if let Some(legacy)=state.continuation.take(){state.continuations.insert(legacy);}
    let eligible:Vec<_>=state.continuations.iter().filter(|id|state.child_continuations.get(*id).is_none_or(|cutoff|input_started.is_some_and(|started|started>*cutoff))).cloned().collect();
    for continuation in eligible{state.continuations.remove(&continuation);state.child_continuations.remove(&continuation);facts.push(Observation::ContinuationConsumed{continuation:ContinuationId::new(continuation).map_err(|_|AdapterError::InvalidObservation)?});}Ok(())
}
fn start_work(batch:&OrderedObservation,state:&mut Checkpoint,id:&str,facts:&mut Vec<Observation>)->Result<(),AdapterError>{
    if state.work.contains_key(id){return Ok(())}
    if state.work.len()>=128{return invalid()}
    let Some(turn)=state.turn.as_deref() else{return invalid()};
    let work=scoped(batch,&state.process,"work",id);
    facts.push(Observation::WorkStarted{turn:native_turn(batch,&state.process,turn)?,work:WorkId::new(&work).map_err(|_|AdapterError::InvalidObservation)?});
    state.work.insert(id.into(),Work{id:work,turn:turn.into(),background:false});Ok(())
}
fn end_work(batch:&OrderedObservation,state:&mut Checkpoint,id:&str,facts:&mut Vec<Observation>,await_next_input:bool)->Result<(),AdapterError>{
    if let Some(work)=state.work.remove(id){
        let value=scoped(batch,&state.process,"continuation",id);let continuation=ContinuationId::new(&value).map_err(|_|AdapterError::InvalidObservation)?;
        facts.push(Observation::WorkEnded{work:WorkId::new(work.id).map_err(|_|AdapterError::InvalidObservation)?,continuation:continuation.clone()});
        if await_next_input{state.child_continuations.insert(value.clone(),batch.cursor);}
        if await_next_input || state.turn.is_none(){state.continuations.insert(value);}else{facts.push(Observation::ContinuationConsumed{continuation});}
    }Ok(())
}
fn end_legacy_cells(batch:&OrderedObservation,state:&mut Checkpoint,facts:&mut Vec<Observation>)->Result<(),AdapterError>{
    let legacy:Vec<String>=state.work.keys().filter(|key|key.starts_with(LEGACY_CELL_WORK)).cloned().collect();
    for key in legacy{cancel_work(batch,state,&key,facts)?;}Ok(())
}
/// Ends native work Codex will not finish on its own: nothing waits for it, so no turn is woken.
fn cancel_work(batch:&OrderedObservation,state:&mut Checkpoint,id:&str,facts:&mut Vec<Observation>)->Result<(),AdapterError>{
    if let Some(work)=state.work.remove(id){
        let continuation=ContinuationId::new(scoped(batch,&state.process,"continuation",id)).map_err(|_|AdapterError::InvalidObservation)?;
        facts.push(Observation::WorkEnded{work:WorkId::new(work.id).map_err(|_|AdapterError::InvalidObservation)?,continuation:continuation.clone()});
        facts.push(Observation::ContinuationConsumed{continuation});
    }Ok(())
}
fn public_context(batch: &OrderedObservation, observation: &WireObservation, thread: Option<&str>, process: &str) -> Result<Vec<TaskContextItem>, AdapterError> {
    let WireObservation::Sdk { payload, .. } = observation else { return Ok(Vec::new()) };
    if string(payload,"method")==Some("alondra/childQuiescent"){
        let params=payload.get("params").unwrap_or(&Value::Null);
        if thread.is_none() || string(params,"threadId")!=thread{return Ok(Vec::new())}
        let Some(report)=string(params,"report") else{return Ok(Vec::new())};
        let child=string(params,"childThreadId").ok_or(AdapterError::InvalidObservation)?;
        let activation=string(params,"activationKey").ok_or(AdapterError::InvalidObservation)?;
        let identity=format!("codex:{}:{process}:{}:child:{child}:{activation}",batch.execution.generation(),thread.unwrap());
        return Ok(vec![TaskContextItem::tool_result(alondra_store::native_context_id(&identity),report,None,None).map_err(storage)?]);
    }
    if string(payload, "method") != Some("item/completed") { return Ok(Vec::new()); }
    let params = payload.get("params").unwrap_or(&Value::Null);
    if thread.is_none() || string(params, "threadId") != thread { return Ok(Vec::new()); }
    let item = params.get("item").unwrap_or(&Value::Null);
    let Some(id) = string(item, "id") else { return Ok(Vec::new()) };
    let turn = string(params, "turnId").unwrap_or("unknown");
    let identity = format!("codex:{}:{process}:{}:{turn}:{id}", batch.execution.generation(), thread.unwrap());
    let identity = alondra_store::native_context_id(&identity);
    let item = match string(item, "type") {
        Some("agentMessage") => match string(item, "text") { Some(text) => Some(TaskContextItem::text(identity, ContextSource::Assistant, text).map_err(storage)?), None => None },
        Some("commandExecution") => {
            let output = string(item, "aggregatedOutput").unwrap_or("");
            Some(TaskContextItem::tool_result(identity, output, item.get("exitCode").and_then(Value::as_i64), None).map_err(storage)?)
        }
        Some("mcpToolCall" | "dynamicToolCall") => {
            let content = item.pointer("/result/content").or_else(|| item.get("contentItems")).and_then(Value::as_array);
            let text = content.into_iter().flatten().filter(|content| string(content, "type") == Some("text")).filter_map(|content| string(content, "text")).collect::<Vec<_>>().join("\n");
            (!text.is_empty()).then(|| TaskContextItem::tool_result(identity, text, None, None)).transpose().map_err(storage)?
        }
        _ => None,
    };
    Ok(item.into_iter().collect())
}

/// Whether a decision of `kind` outlives the native process that asked it: a question is answered
/// as a message the resumed session reads; a permission or a plan belongs to the process that
/// asked; an MCP server's request for input goes with that server's connection, and a resumed
/// session does not ask it again.
pub(crate) fn decision_response(kind: ContractDecisionKind) -> DecisionResponse {
    match kind {
        ContractDecisionKind::Question => DecisionResponse::Message,
        ContractDecisionKind::Permission | ContractDecisionKind::Plan => DecisionResponse::Live,
        ContractDecisionKind::Elicitation => DecisionResponse::NotResumable,
    }
}

/// A thread whose context window is full takes no other input until it is compacted: the turn
/// leaves it broken. Every other end leaves the thread as it was.
fn turn_disposition(outcome: &TurnOutcome) -> TurnDisposition {
    match outcome {
        TurnOutcome::Failed { code } if code == CONTEXT_EXCEEDED => TurnDisposition::Broken,
        _ => TurnDisposition::Reusable,
    }
}

const CONTEXT_EXCEEDED: &str = "codex_context_exceeded";

/// An interrupted turn Codex's approval reviewer stopped by itself: it warned that it stops the
/// turn, or the turn says so in its typed error. Any other interruption is just that.
fn interrupted_outcome(turn: &Value, reviewed: Option<Reviewed>) -> TurnOutcome {
    let flagged = turn.pointer("/error/codexErrorInfo").and_then(Value::as_str) == Some("tooManyDenials");
    match reviewed {
        Some(reviewed) if reviewed.stopping || flagged => TurnOutcome::ReviewerStopped { denied: reviewed.denied },
        None if flagged => TurnOutcome::ReviewerStopped { denied: vec![] },
        _ => TurnOutcome::Interrupted,
    }
}

/// The action the approval reviewer refused, as the node reads it: the command, the files or the
/// tool, never the reviewer's own words.
fn reviewed_action(action: &Value) -> Option<String> {
    let joined = |key: &str| action.get(key).and_then(Value::as_array).map(|values| values.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(" "));
    let text = match string(action, "type")? {
        "command" => string(action, "command")?.to_owned(),
        "execve" => joined("argv").filter(|argv| !argv.is_empty()).or_else(|| string(action, "program").map(str::to_owned))?,
        "applyPatch" => format!("edit {}", joined("files")?),
        "networkAccess" => format!("network access to {}", string(action, "target")?),
        "mcpToolCall" => format!("{} tool {}", string(action, "server")?, string(action, "toolName")?),
        "writeStdin" => "input to a running command".into(),
        "requestPermissions" => "more permissions".into(),
        _ => return None,
    };
    described(text)
}

/// A command or file change Codex declined to run.
fn declined_item(item: &Value) -> Option<String> {
    match string(item, "type")? {
        "commandExecution" => described(string(item, "command")?.to_owned()),
        "fileChange" => {
            let files: Vec<&str> = item.get("changes").and_then(Value::as_array)?.iter().filter_map(|change| string(change, "path")).collect();
            described(format!("edit {}", files.join(" ")))
        }
        _ => None,
    }
}

fn described(text: String) -> Option<String> {
    let text = text.trim();
    (!text.is_empty()).then(|| text.chars().take(DENIED_CHARS).collect())
}

/// A failure Codex gave up on that passes by itself: an overloaded server, or a connection that
/// failed or dropped. One the server answered with a refusal of the request (a 4xx other than a
/// timeout), a usage limit among them, does not pass by trying again.
fn transient_failure(info: &Value) -> Option<String> {
    if info.as_str() == Some("serverOverloaded") { return Some("serverOverloaded".into()); }
    let object = info.as_object().filter(|object| object.len() == 1)?;
    let (kind, detail) = object.iter().next()?;
    let refused = detail.get("httpStatusCode").and_then(Value::as_u64).is_some_and(|status| (400..500).contains(&status) && status != 408);
    match kind.as_str() {
        "httpConnectionFailed" | "responseStreamConnectionFailed" | "responseStreamDisconnected" | "responseTooManyFailedAttempts" if !refused => Some(kind.clone()),
        _ => None,
    }
}

fn failed_outcome(turn: &Value, scoped: bool) -> TurnOutcome {
    let error = turn.get("error").unwrap_or(&Value::Null);
    if let Some(code) = error.get("codexErrorInfo").and_then(transient_failure) {
        return TurnOutcome::Transient { code };
    }
    match error.get("codexErrorInfo").and_then(Value::as_str) {
        Some("badRequest") if scoped => TurnOutcome::Failed { code: "codex_request_rejected".into() },
        Some("contextWindowExceeded") if scoped => TurnOutcome::Failed { code: CONTEXT_EXCEEDED.into() },
        Some("usageLimitExceeded") => TurnOutcome::ApiFailed(ApiFailure { error: "rate_limit".into(), status: Some(429), resets_at: None, ..Default::default() }),
        Some("unauthorized") => TurnOutcome::ApiFailed(ApiFailure { error: "authentication_failed".into(), status: Some(401), resets_at: None, ..Default::default() }),
        _ => TurnOutcome::Failed { code: "codex_turn_failed".into() },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alondra_foundation::{AgentId, ConversationId, ExecutionStamp, HostId, InputId, InstanceId, TaskId};
    use serde_json::json;

    fn batch() -> OrderedObservation {
        OrderedObservation { owner_generation: 1, execution: ExecutionStamp::new(TaskId("task".into()), AgentId("agent".into()), ConversationId::new("conversation").unwrap(), InstanceId::new("instance").unwrap(), HostId::new("alondra-sdk").unwrap(), 1).unwrap(), cursor: 1, evidence: vec![1] }
    }
    /// What one recording of a real `codex app-server` 0.180.0 leaves in Alondra. The host's
    /// acceptance of each input is added where the host sends it, right after the answer to
    /// turn/start.
    struct Played { facts: Vec<Observation>, context: Vec<TaskContextItem>, thread: String }
    fn play(recording: &str) -> Played {
        const READ: [&str; 5] = ["thread/status/changed", "turn/started", "turn/completed", "item/started", "item/completed"];
        const PROGRESS_ONLY: [&str; 10] = ["thread/started", "thread/settings/updated", "thread/readState/changed", "thread/tokenUsage/updated", "thread/goal/cleared",
            "mcpServer/startupStatus/updated", "item/agentMessage/delta", "turn/diff/updated", "turn/moderationMetadata", "serverRequest/resolved"];
        let batch = batch();
        let lines: Vec<Value> = recording.lines().filter(|line| !line.starts_with('#')).map(|line| serde_json::from_str(line).unwrap()).collect();
        let thread = lines.iter().find_map(|line| line.pointer("/params/threadId").and_then(Value::as_str)).unwrap().to_owned();
        let mut state = Checkpoint { thread: Some(thread.clone()), process: "process".into(), initialized: true, ..Default::default() };
        let (mut facts, mut context, mut inputs) = (vec![], vec![], 0);
        for mut line in lines {
            if line["response"] == "turn/start" {
                inputs += 1;
                let accepted = json!({"threadId": thread, "turnId": line["turn"]["id"], "inputId": format!("input-{inputs}")});
                fold(&batch, &mut state, "alondra/inputAccepted", &accepted, &mut facts, |id| Ok(InputId::new(id).unwrap())).unwrap();
                continue;
            }
            if let Some(request) = line.get("request") {
                assert_eq!(request, "item/commandExecution/requestApproval", "a request the host does not expose");
                continue;
            }
            let method = line["method"].as_str().unwrap().to_owned();
            assert!(READ.contains(&method.as_str()) || PROGRESS_ONLY.contains(&method.as_str()), "{method} is left without a meaning");
            if let Some(item) = line.pointer("/params/item/type").and_then(Value::as_str) {
                assert!(["userMessage", "agentMessage", "commandExecution", "fileChange"].contains(&item), "{item} is left without a meaning");
            }
            if line["params"]["item"]["type"] == "userMessage" { line["params"]["item"]["clientId"] = json!(format!("input-{inputs}")); }
            fold(&batch, &mut state, &method, &line["params"], &mut facts, |id| Ok(InputId::new(id).unwrap())).unwrap();
            let observed = WireObservation::Sdk { kind: SdkEventKind::Message, native: Default::default(), payload: line, failures: vec![] };
            context.extend(public_context(&batch, &observed, Some(&thread), "process").unwrap());
        }
        Played { facts, context, thread }
    }
    fn outcomes(played: &Played) -> Vec<&TurnOutcome> {
        played.facts.iter().filter_map(|fact| match fact { Observation::TurnEnded { outcome, .. } => Some(outcome), _ => None }).collect()
    }
    fn works(played: &Played) -> (usize, usize) {
        (played.facts.iter().filter(|fact| matches!(fact, Observation::WorkStarted { .. })).count(),
            played.facts.iter().filter(|fact| matches!(fact, Observation::WorkEnded { .. })).count())
    }

    // spec: program-updates/codex-versions/recorded-with-a-current-codex [unit]
    #[test]
    fn what_a_current_codex_says_is_understood() {
        let answers = play(include_str!("../fixtures/native/current/answers.jsonl"));
        assert_eq!(outcomes(&answers), [&TurnOutcome::Completed]);
        assert!(answers.context.iter().any(|item| item.source == ContextSource::Assistant && item.content == "ready"), "{:?}", answers.context);

        let edits = play(include_str!("../fixtures/native/current/edits-and-runs.jsonl"));
        assert_eq!(outcomes(&edits), [&TurnOutcome::Completed]);
        assert!(edits.context.iter().any(|item| item.source == ContextSource::ToolResult && item.exit_code == Some(0) && item.content.contains("hello")), "{:?}", edits.context);
        let (started, ended) = works(&edits);
        assert!(started > 0 && started == ended, "{started} {ended}");

        let asks = play(include_str!("../fixtures/native/current/asks-permission.jsonl"));
        assert_eq!(outcomes(&asks), [&TurnOutcome::Completed], "a refused command does not stop the turn");

        let paused = play(include_str!("../fixtures/native/current/paused.jsonl"));
        assert_eq!(outcomes(&paused), [&TurnOutcome::Interrupted]);

        let resumed = play(include_str!("../fixtures/native/current/resumed.jsonl"));
        assert_eq!(resumed.thread, paused.thread, "the same conversation");
        assert!(resumed.facts.iter().any(|fact| matches!(fact, Observation::TurnStarted { .. })));
        assert_eq!(outcomes(&resumed), [&TurnOutcome::Completed]);
    }
    #[test]
    fn input_acceptance_ignores_only_missing_metadata() {
        for missing in [true, false] {
            let mut state = Checkpoint { thread: Some("root".into()), ..Default::default() };
            let mut facts = vec![];
            let result = fold(&batch(), &mut state, "alondra/inputAccepted", &json!({"threadId":"root","turnId":"turn","inputId":"native"}), &mut facts, |_| {
                Err(if missing { AdapterError::UnknownInput } else { AdapterError::Storage("metadata read failed".into()) })
            });
            if missing {
                assert!(result.is_ok());
                assert!(facts.is_empty());
            } else {
                assert!(matches!(result, Err(AdapterError::Storage(_))), "storage failures cannot become successful observations");
            }
        }
    }

    #[test]
    fn native_input_acceptance_without_metadata_commits_and_replays_in_the_store() {
        use alondra_agent_application::stage_observation;
        use alondra_agent_protocol::{Event, Frame, NativeCorrelation};
        use alondra_domain::Event as DomainEvent;
        use alondra_provider_contract::{Capability, Placement, ProviderBinding};
        use alondra_store::{AuthorityScope, CommandEvidence, InputPayload, LifecycleTransaction, ObservationAcceptance};
        use alondra_provider_host::HostOwner;
        use rusqlite::{Connection, Transaction, TransactionBehavior};
        let directory = crate::test_support::Directory::new();
        std::fs::create_dir_all(&*directory).unwrap();
        let path = directory.join("domain.db");
        let connection = Connection::open(&path).unwrap();
        connection.execute_batch("PRAGMA foreign_keys=ON").unwrap();
        connection.execute_batch(include_str!("../../domain-store-schema/schema.sql")).unwrap();
        connection.execute_batch("CREATE TABLE task_worktrees(task_id TEXT PRIMARY KEY,dir TEXT NOT NULL,at INTEGER NOT NULL); INSERT INTO domain_meta VALUES(1,'epoch',0,0); INSERT INTO requests(id,body,closed) VALUES('request','Work',0); INSERT INTO agents(id,name) VALUES('node','Worker'); INSERT INTO tasks(id,request_id,title,state,revision,started,review_prs,archived) VALUES('task','request','Task','not_started',0,0,0,0)").unwrap();
        connection.execute("INSERT INTO task_worktrees VALUES('task',?1,0)", [directory.to_str().unwrap()]).unwrap();
        let mut sql = Transaction::new_unchecked(&connection, TransactionBehavior::Immediate).unwrap();
        LifecycleTransaction::install(&mut sql).unwrap();
        sql.commit().unwrap();
        let scope = AuthorityScope::new("epoch".into()).unwrap();
        let binding = ProviderBinding::new("binding".into(), "fixture".into(), "instance".into(), "config".into(), 1, 1, BTreeSet::from([Capability::OfferInput]), "credential".into(), 1).unwrap();
        let sql = Transaction::new_unchecked(&connection, TransactionBehavior::Immediate).unwrap();
        let mut tx = LifecycleTransaction::attach(sql, scope.clone()).unwrap();
        let initial = InputId::new("initial").unwrap();
        tx.create(&"task".into(), InputPayload::new(initial.clone(), "Initial prompt").unwrap()).unwrap();
        tx.apply(&"task".into(), 0, "admit", DomainEvent::Admit {
            node: "node".into(), conversation: ConversationId::new("conversation").unwrap(),
            instance: InstanceId::new("instance").unwrap(), host: HostId::new("host").unwrap(),
        }).unwrap();
        tx.stage_launch(&"task".into(), &Placement::LocalDirectory(directory.to_str().unwrap().into()), &binding).unwrap();
        let stamp = tx.load(&"task".into()).unwrap().execution().unwrap().clone();
        tx.reserve_owner(&stamp, 0).unwrap();
        tx.accept_observation(&stamp, 1, CommandEvidence::new(b"fixture seed".to_vec()).unwrap()).unwrap();
        let state = Checkpoint { cursor: 1, initialized: true, thread: Some("root".into()), ..Default::default() };
        tx.put_normalization_checkpoint(&stamp, 1, None, serde_json::to_vec(&state).unwrap()).unwrap();
        let owner = tx.commit().unwrap().owners.pop().unwrap();
        let fence = alondra_agent_protocol::Fence { profile_id: "fixture".into(), account_id: "fixture".into(), data_epoch: "epoch".into(), host_id: "host".into() };
        let host_scope = HostScope { session: Some(alondra_provider_host::SessionRecord { session_id: MessageUuid::new("10000000-0000-4000-8000-000000000001").unwrap(), continued: false }), fence: Some(fence.clone()), first_cursor: None, host_ended: false };
        let normalizer = Normalizer(&host_scope);
        let frame = Frame::new(Body::Event(Event {
            fence, execution: owner.wire_execution(), cursor: 2,
            observation: WireObservation::Sdk {
                kind: SdkEventKind::Message, native: NativeCorrelation::default(), failures: vec![],
                payload: json!({"method":"alondra/inputAccepted","params":{"threadId":"root","turnId":"turn","inputId":"20000000-0000-4000-8000-000000000001"}}),
            },
        }));
        let encoded = alondra_agent_protocol::encode(&frame).unwrap();
        let batch = OrderedObservation { execution: stamp.clone(), owner_generation: owner.generation(), cursor: 2, evidence: encoded[4..].to_vec() };
        for expected in [ObservationAcceptance::Accepted, ObservationAcceptance::Duplicate] {
            let reopened = Connection::open(&path).unwrap();
            reopened.execute_batch("PRAGMA foreign_keys=ON").unwrap();
            let sql = Transaction::new_unchecked(&reopened, TransactionBehavior::Immediate).unwrap();
            let mut tx = LifecycleTransaction::attach(sql, scope.clone()).unwrap();
            let pending = stage_observation(&mut tx, &binding, owner.generation(), &batch, &normalizer).unwrap();
            assert!(pending.facts().is_empty(), "native acceptance does not confirm our input");
            assert_eq!(pending.settle(&mut tx).unwrap(), expected);
            assert_eq!(tx.load(&"task".into()).unwrap().pending_inputs(), [&initial]);
            tx.commit().unwrap();
        }
        assert_eq!(connection.query_row("SELECT count(*) FROM provider_observations WHERE cursor=2", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
        assert_eq!(connection.query_row("SELECT count(*) FROM provider_input_metadata", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
    }
    /// What a finished command says is the same whether it ran `gh pr create` or not, and
    /// whatever pull requests its output prints: no pull request is taken from a command.
    #[test]
    fn no_pull_request_is_taken_from_a_commands_text_or_output() {
        let batch=batch();
        let finished=|command:&str,exit:i64,output:&str|{
            let mut state=Checkpoint{thread:Some("root".into()),process:"process".into(),turn:Some("origin".into()),..Checkpoint::default()};
            let mut facts=vec![];
            fold(&batch,&mut state,"item/completed",&json!({"threadId":"root","item":{"type":"commandExecution","id":"pr","status":"completed","command":command,"exitCode":exit,"aggregatedOutput":output}}),&mut facts,|_|invalid()).unwrap();
            facts
        };
        let output="test fixtures ok: https://github.com/acme/app/pull/12\nhttps://github.com/acme/storefront/pull/6\n";
        let plain=finished("make test",0,"");
        for command in ["make test && gh pr create --fill","bash -lc 'gh pr create --fill'","grep -rn 'gh pr create' crates","gh pr view 6"] {
            assert_eq!(finished(command,0,output),plain,"{command}");
        }
        assert_eq!(finished("gh pr create --fill",0,""),plain,"nothing asks the node which PR it was");
        for output in ["", "Closed pull request acme/app#65", "already closed"] {
            assert!(finished("gh pr close 65 --repo acme/app",0,output).contains(&Observation::PullRequestsChanged));
        }
        assert!(!finished("gh pr close 65",1,"Closed").contains(&Observation::PullRequestsChanged));
    }

    #[test]
    fn a_tool_still_open_when_its_turn_ends_is_cancelled_without_waking_a_turn() {
        let batch=batch();let mut state=Checkpoint{thread:Some("root".into()),process:"process".into(),turn:Some("origin".into()),..Checkpoint::default()};let mut facts=vec![];
        fold(&batch,&mut state,"item/started",&json!({"threadId":"root","item":{"type":"mcpToolCall","id":"exec-paused","status":"inProgress"}}),&mut facts,|_|invalid()).unwrap();
        fold(&batch,&mut state,"item/started",&json!({"threadId":"root","item":{"type":"commandExecution","id":"server","processId":"42","status":"inProgress"}}),&mut facts,|_|invalid()).unwrap();
        fold(&batch,&mut state,"item/started",&json!({"threadId":"root","item":{"type":"collabAgentToolCall","id":"spawn","tool":"spawnAgent","receiverThreadIds":["child"]}}),&mut facts,|_|invalid()).unwrap();
        facts.clear();
        fold(&batch,&mut state,"turn/completed",&json!({"threadId":"root","turn":{"id":"origin","status":"completed"}}),&mut facts,|_|invalid()).unwrap();
        assert!(matches!(&facts[..],[Observation::WorkEnded{work,continuation},Observation::ContinuationConsumed{continuation:consumed},Observation::TurnEnded{..}] if work.as_str()=="codex:1:process:work:exec-paused" && continuation==consumed));
        assert_eq!(state.work.keys().map(String::as_str).collect::<Vec<_>>(),["collab:spawn","server"],"background commands and children outlive their turn");
        assert!(state.continuations.is_empty());
        facts.clear();
        fold(&batch,&mut state,"item/completed",&json!({"threadId":"root","item":{"type":"mcpToolCall","id":"exec-paused","status":"completed"}}),&mut facts,|_|invalid()).unwrap();
        assert!(facts.is_empty(),"the late end of a cancelled tool changes nothing");
    }
    // An idle thread whose turn/completed never came: the next word of the thread ends that turn,
    // and the tool it ran; the background command and the subagent go on.
    #[test]
    fn an_idle_thread_ends_its_turn_and_keeps_only_what_runs_in_the_background() {
        let batch=batch();let mut state=Checkpoint{thread:Some("root".into()),process:"process".into(),turn:Some("origin".into()),..Checkpoint::default()};let mut facts=vec![];
        fold(&batch,&mut state,"item/started",&json!({"threadId":"root","item":{"type":"mcpToolCall","id":"exec-paused","status":"inProgress"}}),&mut facts,|_|invalid()).unwrap();
        fold(&batch,&mut state,"item/started",&json!({"threadId":"root","item":{"type":"commandExecution","id":"server","processId":"42","status":"inProgress"}}),&mut facts,|_|invalid()).unwrap();
        fold(&batch,&mut state,"item/started",&json!({"threadId":"root","item":{"type":"collabAgentToolCall","id":"spawn","tool":"spawnAgent","receiverThreadIds":["child"]}}),&mut facts,|_|invalid()).unwrap();
        facts.clear();
        fold(&batch,&mut state,"thread/status/changed",&json!({"threadId":"root","status":{"type":"active","activeFlags":["waitingOnApproval"]}}),&mut facts,|_|invalid()).unwrap();
        assert!(facts.is_empty() && state.turn.is_some(),"an active thread still runs its turn");
        fold(&batch,&mut state,"thread/status/changed",&json!({"threadId":"root","status":{"type":"idle"}}),&mut facts,|_|invalid()).unwrap();
        assert!(facts.is_empty() && state.turn.is_some(),"its turn/completed comes right after");
        fold(&batch,&mut state,"thread/status/changed",&json!({"threadId":"root","status":{"type":"active","activeFlags":[]}}),&mut facts,|_|invalid()).unwrap();
        let live=BTreeSet::from([WorkId::new("codex:1:process:work:server").unwrap(),WorkId::new("codex:1:process:work:collab:spawn").unwrap()]);
        assert_eq!(facts.len(),4,"{facts:?}");
        assert!(matches!(&facts[0],Observation::WorkEnded{work,..} if work.as_str()=="codex:1:process:work:exec-paused"));
        assert_eq!(facts[2],Observation::TurnEnded{turn:TurnId::new("codex:1:process:turn:origin").unwrap(),outcome:TurnOutcome::Failed{code:ENDED_WITHOUT_RESULT.into()}, disposition: TurnDisposition::Reusable });
        assert_eq!(facts[3],Observation::Reconciled{idle:true,live});
        assert!(state.turn.is_none());
        assert_eq!(state.work.keys().map(String::as_str).collect::<Vec<_>>(),["collab:spawn","server"]);
    }
    /// Two turns of a real `codex app-server` 0.163, recorded with only the thread's own messages
    /// kept; the host's acceptance of each input, which the recording has no part in, is added
    /// where the host sends it, right after the answer to turn/start.
    fn recorded_codex()->Vec<(String,Value)>{
        let mut inputs=0;let mut out=vec![];
        for line in include_str!("../fixtures/native/two-turns.jsonl").lines(){
            let mut message:Value=serde_json::from_str(line).unwrap();
            if message["response"]=="turn/start"{
                inputs+=1;
                out.push(("alondra/inputAccepted".to_owned(),json!({"threadId":"root","turnId":message["turn"]["id"],"inputId":format!("input-{inputs}")})));
                continue;
            }
            let method=message["method"].as_str().unwrap().to_owned();
            message["params"]["threadId"]=json!("root");
            if message["params"]["item"]["type"]=="userMessage"{message["params"]["item"]["clientId"]=json!(format!("input-{inputs}"));}
            out.push((method,message["params"].clone()));
        }
        out
    }
    // Codex records each input as its turn's user message, naming it, and says the thread is idle
    // just before the turn's turn/completed: the first turn starts at its user message and
    // completes; the second, whose turn/completed the recording stops before, ends at the
    // thread's next word.
    #[test]
    fn a_codex_thread_that_goes_idle_ends_its_turn() {
        let batch=batch();let mut state=Checkpoint{thread:Some("root".into()),process:"process".into(),initialized:true,..Checkpoint::default()};
        let mut per=vec![];
        for (method,params) in recorded_codex(){
            let mut facts=vec![];
            fold(&batch,&mut state,&method,&params,&mut facts,|id|Ok(InputId::new(id).unwrap())).unwrap();
            per.push((method,params,facts));
        }
        let started:Vec<_>=per.iter().filter(|(_,_,facts)|facts.iter().any(|fact|matches!(fact,Observation::TurnStarted{..}))).collect();
        assert_eq!(started.len(),2);
        assert!(started.iter().all(|(method,params,_)|method=="item/started" && params["item"]["type"]=="userMessage"),"each turn starts as Codex records its input");
        let ended:Vec<&Observation>=per.iter().flat_map(|(_,_,facts)|facts).filter(|fact|matches!(fact,Observation::TurnEnded{..})).collect();
        assert_eq!(ended.len(),1);
        assert!(matches!(ended[0],Observation::TurnEnded{outcome:TurnOutcome::Completed,..}),"an idle thread whose turn/completed follows keeps its outcome");
        assert!(state.idled && state.turn.is_some());
        let mut facts=vec![];
        fold(&batch,&mut state,"thread/status/changed",&json!({"threadId":"root","status":{"type":"active","activeFlags":[]}}),&mut facts,|id|Ok(InputId::new(id).unwrap())).unwrap();
        assert!(matches!(&facts[0],Observation::TurnEnded{outcome:TurnOutcome::Failed{code},..} if code==ENDED_WITHOUT_RESULT),"{facts:?}");
        assert!(state.turn.is_none() && !state.idled);
    }
    // Codex answers the turn/start of an input of ours with an error, or ends the turn it started
    // for it without recording it as the turn's user message: it never took it.
    #[test]
    fn an_input_codex_refuses_or_never_records_is_dropped() {
        let batch=batch();let input=|id:&str|{assert_eq!(id,"client");Ok(InputId::new("registered").unwrap())};
        let dropped=|facts:&[Observation]|matches!(facts,[Observation::Input { input, stage: InputStage::Discarded | InputStage::Refused }] if input.as_str()=="registered");
        let mut state=Checkpoint{thread:Some("root".into()),process:"process".into(),initialized:true,..Checkpoint::default()};let mut facts=vec![];
        fold(&batch,&mut state,"alondra/inputStarting",&json!({"threadId":"root","inputId":"client"}),&mut facts,|_|invalid()).unwrap();
        fold(&batch,&mut state,"alondra/inputRejected",&json!({"threadId":"root","inputId":"client","code":"-32600"}),&mut facts,input).unwrap();
        assert!(dropped(&facts),"{facts:?}");assert!(state.input_starts.is_empty());

        let mut state=Checkpoint{thread:Some("root".into()),process:"process".into(),initialized:true,..Checkpoint::default()};let mut facts=vec![];
        fold(&batch,&mut state,"alondra/inputAccepted",&json!({"threadId":"root","turnId":"turn","inputId":"client"}),&mut facts,|_|Err(AdapterError::UnknownInput)).unwrap();
        fold(&batch,&mut state,"thread/status/changed",&json!({"threadId":"root","status":{"type":"active","activeFlags":[]}}),&mut facts,|_|invalid()).unwrap();
        fold(&batch,&mut state,"turn/started",&json!({"threadId":"root","turn":{"id":"turn"}}),&mut facts,|_|invalid()).unwrap();
        assert!(facts.is_empty(),"an accepted input is not taken until Codex records it: {facts:?}");
        fold(&batch,&mut state,"thread/status/changed",&json!({"threadId":"root","status":{"type":"idle"}}),&mut facts,|_|invalid()).unwrap();
        facts.clear();
        fold(&batch,&mut state,"turn/completed",&json!({"threadId":"root","turn":{"id":"turn","status":"failed"}}),&mut facts,input).unwrap();
        assert!(dropped(&facts[..1]),"{facts:?}");assert!(state.accepted.is_empty() && state.turn.is_none());
        assert!(matches!(&facts[1..],[Observation::Reconciled{idle:true,..}]),"the thread is reconciled only after the drop: {facts:?}");
    }
    // 7 Nov, t-model-spread-by-margin: a long check started with no process named, its call returned
    // a session that kept running, and the turn ended. The command was taken for a tool its turn
    // left open: Alondra said no work of the node's own ran, and ignored the command's end.
    #[test]
    fn a_command_that_runs_on_as_a_session_outlives_its_turn_and_its_end_wakes_the_node() {
        let batch=batch();let mut state=Checkpoint{thread:Some("root".into()),process:"process".into(),turn:Some("origin".into()),..Checkpoint::default()};let mut facts=vec![];
        fold(&batch,&mut state,"item/started",&json!({"threadId":"root","item":{"type":"commandExecution","id":"check","status":"inProgress"}}),&mut facts,|_|invalid()).unwrap();
        fold(&batch,&mut state,"item/commandExecution/terminalInteraction",&json!({"threadId":"root","turnId":"origin","itemId":"check","processId":"11310","stdin":""}),&mut facts,|_|invalid()).unwrap();
        facts.clear();
        fold(&batch,&mut state,"turn/completed",&json!({"threadId":"root","turn":{"id":"origin","status":"completed"}}),&mut facts,|_|invalid()).unwrap();
        assert!(matches!(&facts[..],[Observation::TurnEnded{..}]),"the session is work of the node's own: {facts:?}");
        assert_eq!(state.work.keys().map(String::as_str).collect::<Vec<_>>(),["check"]);
        facts.clear();
        fold(&batch,&mut state,"item/completed",&json!({"threadId":"root","item":{"type":"commandExecution","id":"check","status":"completed","processId":"11310","exitCode":0}}),&mut facts,|_|invalid()).unwrap();
        assert!(matches!(&facts[..],[Observation::WorkEnded{work,continuation}] if work.as_str()=="codex:1:process:work:check" && continuation.as_str()=="codex:1:process:continuation:check"),"its end wakes the node: {facts:?}");
        assert!(state.work.is_empty());
    }
    #[test]
    fn a_closed_thread_ends_all_its_open_work_without_waking_a_turn() {
        let batch=batch();let mut state=Checkpoint{thread:Some("root".into()),process:"process".into(),turn:Some("origin".into()),..Checkpoint::default()};let mut facts=vec![];
        fold(&batch,&mut state,"item/started",&json!({"threadId":"root","item":{"type":"commandExecution","id":"server","processId":"42","status":"inProgress"}}),&mut facts,|_|invalid()).unwrap();
        fold(&batch,&mut state,"turn/completed",&json!({"threadId":"root","turn":{"id":"origin","status":"completed"}}),&mut facts,|_|invalid()).unwrap();
        facts.clear();
        fold(&batch,&mut state,"thread/closed",&json!({"threadId":"root"}),&mut facts,|_|invalid()).unwrap();
        assert!(state.work.is_empty() && state.continuations.is_empty());
        assert!(matches!(&facts[..],[Observation::WorkEnded{..},Observation::ContinuationConsumed{..}]));
    }
    #[test]
    fn a_checkpoint_that_followed_scripts_still_reads_and_its_script_work_ends() {
        let old=json!({"cursor":4,"initialized":true,"process":"process","thread":"root","turn":null,"work":{"code-cell:[\"root\",\"origin\",\"exec\"]":{"id":"codex:1:process:cell:x","turn":"origin"},"collab:spawn":{"id":"codex:1:process:work:collab:spawn","turn":"origin"}},"asked":{},"continuation":null,
            "code_cells":{"[\"root\",\"origin\",\"exec\"]":{"origin":"origin","cell":"17","parent":null,"work":"codex:1:process:cell:x","work_key":"code-cell:[\"root\",\"origin\",\"exec\"]","finished":false,"woken":true,"cursor":3}},"ended_cells":{"wait":2},"completed_root_turn":"origin"});
        let mut state:Checkpoint=serde_json::from_value(old).unwrap();
        let rewritten=serde_json::to_value(&state).unwrap();
        assert!(rewritten.get("code_cells").is_none() && rewritten.get("ended_cells").is_none() && rewritten.get("completed_root_turn").is_none());
        let mut facts=vec![];
        end_legacy_cells(&batch(),&mut state,&mut facts).unwrap();
        assert_eq!(state.work.keys().map(String::as_str).collect::<Vec<_>>(),["collab:spawn"]);
        assert!(matches!(&facts[..],[Observation::WorkEnded{work,..},Observation::ContinuationConsumed{..}] if work.as_str()=="codex:1:process:cell:x"));
    }
    #[test]
    fn native_plan_approval_settles_the_ended_turn_before_starting_its_new_turn() {
        for background in [false, true] {
            let batch = batch();
            let mut state = Checkpoint { thread: Some("root".into()), ..Checkpoint::default() };
            state.asked.insert(7, "plan:request".into());
            if background {
                state.work.insert("child".into(), Work { id: "background-work".into(), turn: "previous-turn".into(), background: true });
            }
            let mut facts = vec![];
            fold(&batch, &mut state, "alondra/inputStarting", &json!({"threadId":"root","inputId":"plan:7"}), &mut facts, |_| invalid()).unwrap();
            fold(&batch, &mut state, "alondra/planContinuationAccepted", &json!({"threadId":"root","requestId":"plan:request","epoch":7,"inputId":"plan:7","turnId":"new-turn"}), &mut facts, |_| invalid()).unwrap();
            fold(&batch, &mut state, "turn/started", &json!({"threadId":"root","turn":{"id":"new-turn"}}), &mut facts, |_| invalid()).unwrap();
            assert!(facts.is_empty(), "acceptance waits for the exact native user item");
            let params = json!({"threadId":"root","turnId":"new-turn","item":{"type":"userMessage","id":"native-user-item","clientId":"plan:7"}});
            fold(&batch, &mut state, "item/started", &params, &mut facts, |_| invalid()).unwrap();
            assert_eq!(facts.len(), 2);
            assert!(matches!(facts[0], Observation::TurnUnprompted { .. }), "the positively consumed native user item starts the implementation turn before Core settles its decision");
            assert!(matches!(facts[1], Observation::DecisionSettled { epoch:7, answered:true, continued:true }));
            assert!(!facts.iter().any(|fact| matches!(fact, Observation::ContinuationConsumed { .. })), "Core consumes its decision continuation through RecordDecisionSettled, never generic work consumption");
            assert!(state.asked.is_empty());assert!(state.accepted_plans.is_empty());
            fold(&batch, &mut state, "item/completed", &params, &mut facts, |_| invalid()).unwrap();
            assert_eq!(facts.len(), 2, "the completed copy cannot settle, start or consume the turn again");
        }
    }

    #[test]
    fn long_native_message_ids_keep_public_content_without_fabricating_complete_empty_history() {
        let observed = |id:&str| serde_json::from_value::<WireObservation>(json!({"type":"sdk","kind":"message","native":{},"failures":[],"payload":{"method":"item/completed","params":{"threadId":"root","turnId":"turn","item":{"type":"agentMessage","id":id,"text":"The durable public result"}}}})).unwrap();
        let first=public_context(&batch(),&observed(&"native-id".repeat(1024)),Some("root"),"process").unwrap();
        assert_eq!(first.len(),1);assert_eq!(first[0].content,"The durable public result");assert!(first[0].native_id.len()<=4096);
        assert_eq!(first,public_context(&batch(),&observed(&"native-id".repeat(1024)),Some("root"),"process").unwrap());
        assert_ne!(first[0].native_id,public_context(&batch(),&observed(&"other-native-id".repeat(1024)),Some("root"),"process").unwrap()[0].native_id);
    }
    #[test]
    fn native_completion_ends_only_the_known_turn_and_keeps_background_work() {
        let batch = batch();
        let mut state = Checkpoint { turn: Some("turn".into()), ..Checkpoint::default() };
        let mut facts = Vec::new();
        fold(&batch, &mut state, "item/started", &json!({"item":{"id":"terminal","type":"commandExecution","processId":"42"}}), &mut facts, |_| invalid()).unwrap();
        fold(&batch, &mut state, "turn/completed", &json!({"turn":{"id":"other","status":"completed"}}), &mut facts, |_| invalid()).unwrap();
        assert_eq!(state.turn.as_deref(), Some("turn"));
        fold(&batch, &mut state, "turn/completed", &json!({"turn":{"id":"turn","status":"completed"}}), &mut facts, |_| invalid()).unwrap();
        assert!(matches!(facts.last(), Some(Observation::TurnEnded { outcome: TurnOutcome::Completed, .. })));
        assert!(state.turn.is_none()); assert_eq!(state.work.len(), 1);
        fold(&batch, &mut state, "item/completed", &json!({"item":{"id":"terminal","type":"commandExecution"}}), &mut facts, |_| invalid()).unwrap();
        assert!(matches!(facts.last(), Some(Observation::WorkEnded { .. })));
    }
    #[test]
    fn native_request_rejections_are_task_local_and_require_the_exact_thread_and_turn() {
        for (kind, code) in [("badRequest", "codex_request_rejected"), ("contextWindowExceeded", "codex_context_exceeded")] {
            for (thread, turn, expected) in [("root", "turn", true), ("child", "turn", false), ("root", "other", false)] {
                let mut state = Checkpoint { thread: Some("root".into()), turn: Some("turn".into()), ..Checkpoint::default() };
                let mut facts = Vec::new();
                fold(&batch(), &mut state, "turn/completed", &json!({"threadId":thread,"turn":{"id":turn,"status":"failed","error":{"codexErrorInfo":kind,"message":"The requested model cannot be used for this request"}}}), &mut facts, |_| invalid()).unwrap();
                if expected { assert!(matches!(facts.as_slice(), [Observation::TurnEnded { outcome: TurnOutcome::Failed { code: actual }, .. }] if actual == code)); }
                else { assert!(facts.is_empty()); assert_eq!(state.turn.as_deref(), Some("turn")); }
            }
        }
        for kind in [json!("other"), json!({"httpConnectionFailed":{"httpStatusCode":400}})] {
            assert!(matches!(failed_outcome(&json!({"error":{"codexErrorInfo":kind,"message":"Model not found or quota exceeded"}}), true), TurnOutcome::Failed { code } if code == "codex_turn_failed"));
        }
        assert!(matches!(failed_outcome(&json!({"error":{"codexErrorInfo":"badRequest"}}), false), TurnOutcome::Failed { code } if code == "codex_turn_failed"));
        assert!(matches!(failed_outcome(&json!({"error":{"codexErrorInfo":"unauthorized"}}), true), TurnOutcome::ApiFailed(ApiFailure { status: Some(401), .. })));
        assert!(matches!(failed_outcome(&json!({"error":{"codexErrorInfo":"usageLimitExceeded"}}), true), TurnOutcome::ApiFailed(ApiFailure { status: Some(429), .. })));
    }

    #[test]
    fn native_acceptance_without_correlated_user_item_cannot_consume_input() {
        let batch = batch(); let mut state = Checkpoint::default(); let mut facts = Vec::new();
        fold(&batch, &mut state, "alondra/inputAccepted", &json!({"turnId":"turn","inputId":"client-message"}), &mut facts, |_| Ok(InputId::new("input").unwrap())).unwrap();
        assert_eq!(facts, vec![Observation::Input { input: InputId::new("input").unwrap(), stage: InputStage::Accepted }], "turn/start response proves the provider holds the input, not that it read it");
        facts.clear();
        fold(&batch, &mut state, "turn/started", &json!({"turn":{"id":"turn"}}), &mut facts, |_| invalid()).unwrap();
        assert!(facts.is_empty(), "a native turn without its identified user item cannot consume this input");
        fold(&batch, &mut state, "item/started", &json!({"turnId":"turn","item":{"id":"user","type":"userMessage","clientId":"wrong-message"}}), &mut facts, |_| panic!("an unrelated native user item is not consumption proof")).unwrap();
        assert!(facts.is_empty());
        fold(&batch, &mut state, "item/started", &json!({"turnId":"turn","item":{"id":"user","type":"userMessage","clientId":"client-message"}}), &mut facts, |id| { assert_eq!(id, "client-message"); Ok(InputId::new("input").unwrap()) }).unwrap();
        assert!(matches!(facts.as_slice(), [Observation::TurnStarted { input, .. }] if input.as_str() == "input"));
        fold(&batch, &mut state, "item/completed", &json!({"turnId":"turn","item":{"id":"user","type":"userMessage","clientId":"client-message"}}), &mut facts, |_| panic!("the completed echo must not consume twice")).unwrap();
        assert_eq!(facts.len(), 1);
    }
    #[test]
    fn unknown_turn_status_is_retained_without_claiming_completion() {
        let batch = batch(); let mut state = Checkpoint { turn: Some("turn".into()), ..Checkpoint::default() }; let mut facts = Vec::new();
        fold(&batch, &mut state, "turn/completed", &json!({"turn":{"id":"turn","status":"futureStatus"}}), &mut facts, |_| invalid()).unwrap();
        assert_eq!(facts, vec![Observation::UnreadTurnEnd], "the lifecycle hears of an end it cannot read"); assert!(state.turn.is_some());
    }
    #[test]
    fn a_native_child_outlives_its_parent_turn_until_positive_scoped_quiescence(){
        let batch=batch();let mut state=Checkpoint{thread:Some("parent".into()),turn:Some("root-turn".into()),..Default::default()};let mut facts=vec![];
        fold(&batch,&mut state,"item/started",&json!({"threadId":"parent","item":{"type":"collabAgentToolCall","id":"spawn","tool":"spawnAgent","receiverThreadIds":[]}}),&mut facts,|_|invalid()).unwrap();
        fold(&batch,&mut state,"item/completed",&json!({"threadId":"parent","item":{"type":"collabAgentToolCall","id":"spawn","tool":"spawnAgent","status":"completed","receiverThreadIds":["child"],"agentsStates":{"child":{"status":"running"}}}}),&mut facts,|_|invalid()).unwrap();
        fold(&batch,&mut state,"turn/completed",&json!({"threadId":"parent","turn":{"id":"root-turn","status":"completed"}}),&mut facts,|_|invalid()).unwrap();
        assert_eq!(state.work.len(),1);assert!(state.turn.is_none());assert!(!facts.iter().any(|fact|matches!(fact,Observation::WorkEnded{..})));
        for (thread,child,epoch) in [("foreign","child","spawn"),("parent","unknown","spawn"),("parent","child","stale")]{fold(&batch,&mut state,"alondra/childQuiescent",&json!({"threadId":thread,"childThreadId":child,"activationKey":epoch}),&mut facts,|_|invalid()).unwrap();}
        assert_eq!(state.work.len(),1,"foreign, unknown and stale completion cannot release a managed child");
        fold(&batch,&mut state,"alondra/childQuiescent",&json!({"threadId":"parent","childThreadId":"child","activationKey":"spawn"}),&mut facts,|_|invalid()).unwrap();
        assert!(state.work.is_empty());assert_eq!(state.continuations.len(),1);assert!(matches!(facts.last(),Some(Observation::WorkEnded{..})));
        let checkpoint=serde_json::to_vec(&state).unwrap();let mut restored:Checkpoint=serde_json::from_slice(&checkpoint).unwrap();let before=facts.len();
        fold(&batch,&mut restored,"alondra/childQuiescent",&json!({"threadId":"parent","childThreadId":"child","activationKey":"spawn"}),&mut facts,|_|invalid()).unwrap();assert_eq!(facts.len(),before);
    }
    #[test]
    fn multiple_native_completions_survive_checkpoint_and_are_taken_up_once(){
        let batch=batch();let mut state=Checkpoint{turn:Some("turn".into()),..Default::default()};let mut facts=vec![];
        for id in ["first","second"]{fold(&batch,&mut state,"item/started",&json!({"item":{"type":"commandExecution","id":id,"processId":id}}),&mut facts,|_|invalid()).unwrap();}
        fold(&batch,&mut state,"turn/completed",&json!({"turn":{"id":"turn","status":"completed"}}),&mut facts,|_|invalid()).unwrap();
        for id in ["first","second"]{fold(&batch,&mut state,"item/completed",&json!({"item":{"type":"commandExecution","id":id,"status":"completed"}}),&mut facts,|_|invalid()).unwrap();}
        assert_eq!(state.continuations.len(),2);
        let mut restored:Checkpoint=serde_json::from_slice(&serde_json::to_vec(&state).unwrap()).unwrap();let before=facts.len();
        fold(&batch,&mut restored,"turn/started",&json!({"turn":{"id":"continued"}}),&mut facts,|_|invalid()).unwrap();
        assert!(matches!(facts[before],Observation::TurnResumed{..}));assert!(matches!(facts[before+1],Observation::ContinuationConsumed{..}));assert!(restored.continuations.is_empty());
    }
    #[test]
    fn a_child_user_item_cannot_consume_its_parents_registered_input(){
        let batch=batch();let mut state=Checkpoint{thread:Some("parent".into()),..Default::default()};let mut facts=vec![];
        fold(&batch,&mut state,"alondra/inputAccepted",&json!({"threadId":"parent","turnId":"turn","inputId":"registered"}),&mut facts,|_|Err(AdapterError::UnknownInput)).unwrap();
        fold(&batch,&mut state,"item/started",&json!({"threadId":"child","turnId":"turn","item":{"type":"userMessage","clientId":"registered"}}),&mut facts,|_|panic!("child cannot look up parent input metadata")).unwrap();assert!(facts.is_empty());assert_eq!(state.accepted.len(),1);
    }
    #[test]
    fn background_command_item_completion_with_running_status_does_not_release_work(){
        let batch=batch();let mut state=Checkpoint{turn:Some("turn".into()),..Default::default()};let mut facts=vec![];
        fold(&batch,&mut state,"item/started",&json!({"item":{"type":"commandExecution","id":"background"}}),&mut facts,|_|invalid()).unwrap();
        fold(&batch,&mut state,"item/completed",&json!({"item":{"type":"commandExecution","id":"background","status":"inProgress"}}),&mut facts,|_|invalid()).unwrap();assert_eq!(state.work.len(),1);assert!(!facts.iter().any(|fact|matches!(fact,Observation::WorkEnded{..})));
    }

    #[test]
    fn child_completion_during_an_existing_parent_turn_requires_a_later_positive_input(){
        let batch=batch();let mut state=Checkpoint{thread:Some("parent".into()),turn:Some("already-running".into()),..Default::default()};let mut facts=vec![];
        fold(&batch,&mut state,"item/completed",&json!({"threadId":"parent","item":{"type":"collabAgentToolCall","id":"spawn","tool":"spawnAgent","receiverThreadIds":["child"],"agentsStates":{"child":{"status":"running"}}}}),&mut facts,|_|invalid()).unwrap();
        fold(&batch,&mut state,"alondra/childQuiescent",&json!({"threadId":"parent","childThreadId":"child","activationKey":"spawn","report":"Public child report"}),&mut facts,|_|invalid()).unwrap();
        assert_eq!(state.continuations.len(),1);assert!(!facts.iter().any(|fact|matches!(fact,Observation::ContinuationConsumed{..})),"an already running turn cannot have consumed a later child report");
        fold(&batch,&mut state,"turn/completed",&json!({"threadId":"parent","turn":{"id":"already-running","status":"completed"}}),&mut facts,|_|invalid()).unwrap();
        state=serde_json::from_slice(&serde_json::to_vec(&state).unwrap()).unwrap();
        let mut next=batch.clone();next.cursor+=1;
        fold(&next,&mut state,"alondra/inputStarting",&json!({"threadId":"parent","inputId":"next-client"}),&mut facts,|_|invalid()).unwrap();
        fold(&batch,&mut state,"alondra/inputAccepted",&json!({"threadId":"parent","turnId":"next","inputId":"next-client"}),&mut facts,|_|Err(AdapterError::UnknownInput)).unwrap();
        fold(&batch,&mut state,"turn/started",&json!({"threadId":"parent","turn":{"id":"next"}}),&mut facts,|_|invalid()).unwrap();assert_eq!(state.continuations.len(),1,"RPC acceptance is not report consumption");
        fold(&batch,&mut state,"item/started",&json!({"threadId":"parent","turnId":"next","item":{"id":"user","type":"userMessage","clientId":"next-client"}}),&mut facts,|_|Ok(InputId::new("next-input").unwrap())).unwrap();
        fold(&batch,&mut state,"item/completed",&json!({"threadId":"parent","turnId":"next","item":{"id":"user","type":"userMessage","clientId":"next-client"}}),&mut facts,|_|panic!("duplicate user echo must not consume twice")).unwrap();
        assert!(state.continuations.is_empty());assert_eq!(facts.iter().filter(|fact|matches!(fact,Observation::ContinuationConsumed{..})).count(),1);
    }

    #[test]
    fn native_auth_refusal_is_positive_no_submission_not_input_consumption(){
        let batch=batch();let mut state=Checkpoint::default();let mut facts=vec![];
        fold(&batch,&mut state,"alondra/inputRefused",&json!({"inputId":"client","nativeSubmitted":false,"code":"paid_authorization_required"}),&mut facts,|id|{assert_eq!(id,"client");Ok(InputId::new("registered").unwrap())}).unwrap();
        assert!(matches!(facts.as_slice(),[Observation::Input { input, stage: InputStage::Refused }] if input.as_str()=="registered"));assert!(state.turn.is_none());assert!(state.accepted.is_empty());
        assert!(fold(&batch,&mut state,"alondra/inputRefused",&json!({"inputId":"client","nativeSubmitted":true}),&mut facts,|_|panic!("uncertain submission cannot be reported as a refusal")).is_err());
    }

    #[test]
    fn compacted_live_scope_keeps_root_turn_and_actual_rerouted_model_without_private_content(){
        let batch=batch();let mut state=Checkpoint{thread:Some("root".into()),model:Some("selected".into()),cwd:Some("/workspace".into()),..Default::default()};let mut facts=vec![];
        fold(&batch,&mut state,"alondra/inputAccepted",&json!({"threadId":"root","turnId":"active","inputId":"client","model":"selected"}),&mut facts,|_|Err(AdapterError::UnknownInput)).unwrap();
        fold(&batch,&mut state,"model/rerouted",&json!({"threadId":"root","turnId":"active","fromModel":"selected","toModel":"actual","reason":"highRiskCyberActivity"}),&mut facts,|_|invalid()).unwrap();
        fold(&batch,&mut state,"item/started",&json!({"threadId":"root","turnId":"active","item":{"id":"user","type":"userMessage","clientId":"client"}}),&mut facts,|_|Ok(InputId::new("input").unwrap())).unwrap();
        let bytes=serde_json::to_vec(&state).unwrap();let scope=live_scope(&bytes).unwrap();assert_eq!(scope.thread,"root");assert_eq!(scope.turn.as_deref(),Some("active"));assert_eq!(scope.model.as_deref(),Some("actual"));assert_eq!(scope.model_turn.as_deref(),Some("active"));assert_eq!(scope.rerouted_turn.as_deref(),Some("active"));
        assert!(!String::from_utf8(bytes).unwrap().contains("reasoning"));assert!(live_scope(b"{}").is_none());
    }

    #[test]
    fn delayed_user_echo_for_an_input_started_before_child_quiescence_cannot_consume_its_later_report(){
        let mut batch=batch();let mut state=Checkpoint{thread:Some("parent".into()),turn:Some("first".into()),..Default::default()};let mut facts=vec![];
        let mut note=|state:&mut Checkpoint,method:&str,params:Value,facts:&mut Vec<Observation>|{batch.cursor+=1;fold(&batch,state,method,&params,facts,|client|Ok(InputId::new(format!("input-{client}")).unwrap())).unwrap();};
        note(&mut state,"item/completed",json!({"threadId":"parent","item":{"type":"collabAgentToolCall","id":"spawn","tool":"spawnAgent","receiverThreadIds":["child"],"agentsStates":{"child":{"status":"running"}}}}),&mut facts);
        note(&mut state,"turn/completed",json!({"threadId":"parent","turn":{"id":"first","status":"completed"}}),&mut facts);
        note(&mut state,"alondra/inputStarting",json!({"threadId":"parent","inputId":"earlier-client"}),&mut facts);
        note(&mut state,"alondra/inputAccepted",json!({"threadId":"parent","turnId":"earlier","inputId":"earlier-client"}),&mut facts);
        note(&mut state,"turn/started",json!({"threadId":"parent","turn":{"id":"earlier"}}),&mut facts);
        note(&mut state,"alondra/childQuiescent",json!({"threadId":"parent","childThreadId":"child","activationKey":"spawn","report":"Public report now available"}),&mut facts);
        state=serde_json::from_slice(&serde_json::to_vec(&state).unwrap()).unwrap();
        note(&mut state,"item/started",json!({"threadId":"parent","turnId":"earlier","item":{"type":"userMessage","id":"late-echo","clientId":"earlier-client"}}),&mut facts);
        assert_eq!(state.continuations.len(),1);assert!(!facts.iter().any(|fact|matches!(fact,Observation::ContinuationConsumed{..})),"arrival of an older accepted input cannot prove a later child report was read");
        note(&mut state,"turn/completed",json!({"threadId":"parent","turn":{"id":"earlier","status":"completed"}}),&mut facts);
        note(&mut state,"alondra/inputStarting",json!({"threadId":"parent","inputId":"new-client"}),&mut facts);
        note(&mut state,"alondra/inputAccepted",json!({"threadId":"parent","turnId":"new","inputId":"new-client"}),&mut facts);
        note(&mut state,"item/started",json!({"threadId":"parent","turnId":"new","item":{"type":"userMessage","id":"new-echo","clientId":"new-client"}}),&mut facts);
        note(&mut state,"item/completed",json!({"threadId":"parent","turnId":"new","item":{"type":"userMessage","id":"new-echo","clientId":"new-client"}}),&mut facts);
        assert!(state.continuations.is_empty());assert!(state.child_continuations.is_empty());assert_eq!(facts.iter().filter(|fact|matches!(fact,Observation::ContinuationConsumed{..})).count(),1);
    }

    #[test]
    fn a_policy_refusal_survives_raw_ack_and_checkpoint_roundtrip(){
        let state=Checkpoint{cursor:3,blocked_policy:Some("Restore the original native account".into()),..Default::default()};let bytes=serde_json::to_vec(&state).unwrap();
        assert_eq!(blocked_policy(&bytes).as_deref(),Some("Restore the original native account"));assert!(live_scope(&bytes).is_none(),"blocked initial auth never fabricates a native thread");
        let legacy:Checkpoint=serde_json::from_slice(br#"{"cursor":0,"initialized":false,"thread":null,"turn":null,"work":{},"asked":{},"continuation":null}"#).unwrap();assert!(legacy.blocked_policy.is_none());
    }

    fn ended(state: &mut Checkpoint, events: &[(&str, Value)]) -> TurnOutcome {
        let mut facts = vec![];
        for (method, params) in events { fold(&batch(), state, method, params, &mut facts, |_| invalid()).unwrap(); }
        match facts.last() { Some(Observation::TurnEnded { outcome, .. }) => outcome.clone(), other => panic!("{other:?}") }
    }
    fn open_turn() -> Checkpoint { Checkpoint { thread: Some("root".into()), turn: Some("t1".into()), ..Checkpoint::default() } }
    // spec: codex-cut/codex-cut/reviewer-read-from-typed-events [unit]
    #[test]
    fn a_turn_the_approval_reviewer_stops_ends_as_stopped_by_it_with_the_refused_actions() {
        let review = |status: &str, action: Value| ("item/autoApprovalReview/completed", json!({"threadId":"root","turnId":"t1","reviewId":"r","targetItemId":null,"startedAtMs":1,"completedAtMs":2,"decisionSource":"agent","review":{"status":status,"riskLevel":"high","userAuthorization":null,"rationale":"not authorized"},"action":action}));
        let events = [
            review("denied", json!({"type":"command","source":"shell","command":"docker system prune -af","cwd":"/work"})),
            ("item/completed", json!({"threadId":"root","turnId":"t1","item":{"type":"commandExecution","id":"c1","command":"docker system prune -af","status":"declined"}})),
            review("approved", json!({"type":"command","source":"shell","command":"ls","cwd":"/work"})),
            review("denied", json!({"type":"execve","source":"shell","program":"/bin/rm","argv":["rm","-rf","/work/build"],"cwd":"/work"})),
            review("aborted", json!({"type":"networkAccess","target":"https://example.com","host":"example.com","protocol":"https","port":443})),
            ("guardianWarning", json!({"threadId":"root","message":"Automatic approval review rejected too many approval requests for this turn; interrupting the turn"})),
            ("turn/completed", json!({"threadId":"root","turn":{"id":"t1","status":"interrupted","error":null}})),
        ];
        let denied = vec!["docker system prune -af".to_owned(), "rm -rf /work/build".into(), "network access to https://example.com".into()];
        assert_eq!(ended(&mut open_turn(), &events), TurnOutcome::ReviewerStopped { denied: denied.clone() });
        let strict = ("turn/completed", json!({"threadId":"root","turn":{"id":"t1","status":"interrupted","error":{"message":"","codexErrorInfo":"tooManyDenials","additionalDetails":null}}}));
        assert_eq!(ended(&mut open_turn(), &[events[0].clone(), strict.clone()]), TurnOutcome::ReviewerStopped { denied: vec![denied[0].clone()] }, "the typed error proves it without the warning");
        assert_eq!(ended(&mut open_turn(), &[strict]), TurnOutcome::ReviewerStopped { denied: vec![] });
        let mut state = open_turn();
        assert!(matches!(ended(&mut state, &events), TurnOutcome::ReviewerStopped { .. }));
        assert!(state.reviewed.is_none(), "what the reviewer did ends with its turn");
    }
    // spec: codex-cut/codex-cut/reviewer-read-from-typed-events [unit]
    #[test]
    fn an_interrupted_turn_without_the_reviewer_stopping_it_is_only_interrupted() {
        let interrupted = ("turn/completed", json!({"threadId":"root","turn":{"id":"t1","status":"interrupted","error":null}}));
        assert_eq!(ended(&mut open_turn(), &[interrupted.clone()]), TurnOutcome::Interrupted);
        let denied_only = ("item/autoApprovalReview/completed", json!({"threadId":"root","turnId":"t1","review":{"status":"denied"},"action":{"type":"command","command":"make deploy"}}));
        assert_eq!(ended(&mut open_turn(), &[denied_only, interrupted.clone()]), TurnOutcome::Interrupted, "a refusal alone does not say the reviewer stopped the turn");
        let earlier = ("item/autoApprovalReview/completed", json!({"threadId":"root","turnId":"t0","review":{"status":"denied"},"action":{"type":"command","command":"make deploy"}}));
        let mut state = open_turn();
        assert_eq!(ended(&mut state, &[earlier, ("guardianWarning", json!({"threadId":"other","message":"x"})), interrupted]), TurnOutcome::Interrupted, "another turn's review and another thread's warning are not this turn's");
    }
    // spec: codex-cut/codex-cut/which-failures-pass [unit]
    #[test]
    fn failures_codex_gave_up_on_that_pass_by_themselves_end_as_transient() {
        let failed = |info: Value| ("turn/completed", json!({"threadId":"root","turn":{"id":"t1","status":"failed","error":{"message":"anything","codexErrorInfo":info,"additionalDetails":null}}}));
        for (info, code) in [
            (json!("serverOverloaded"), "serverOverloaded"),
            (json!({"httpConnectionFailed":{"httpStatusCode":null}}), "httpConnectionFailed"),
            (json!({"httpConnectionFailed":{"httpStatusCode":503}}), "httpConnectionFailed"),
            (json!({"httpConnectionFailed":{"httpStatusCode":408}}), "httpConnectionFailed"),
            (json!({"responseStreamConnectionFailed":{"httpStatusCode":502}}), "responseStreamConnectionFailed"),
            (json!({"responseStreamDisconnected":{"httpStatusCode":null}}), "responseStreamDisconnected"),
            (json!({"responseTooManyFailedAttempts":{"httpStatusCode":503}}), "responseTooManyFailedAttempts"),
            (json!({"responseTooManyFailedAttempts":{"httpStatusCode":null}}), "responseTooManyFailedAttempts"),
        ] {
            assert_eq!(ended(&mut open_turn(), &[failed(info.clone())]), TurnOutcome::Transient { code: code.into() }, "{info}");
        }
        for info in [json!({"responseTooManyFailedAttempts":{"httpStatusCode":429}}), json!({"httpConnectionFailed":{"httpStatusCode":401}}), json!("internalServerError"), json!({"activeTurnNotSteerable":{"turnKind":"review"}}), json!("other")] {
            assert_eq!(ended(&mut open_turn(), &[failed(info.clone())]), TurnOutcome::Failed { code: "codex_turn_failed".into() }, "{info}");
        }
    }

}
