//! What an Antigravity host's observations mean for the task. The host forwards every ACP
//! `session/update` as it came and marks the life of each `session/prompt` itself
//! (`alondra/promptSent`, `alondra/promptEnded`, `alondra/promptFailed`), since ACP names no turn:
//! a prompt is a turn, open from its request to its answer.
use alondra_provider_host::{HostScope, InputRecord};
use alondra_agent_application::{Normalization, ObservationMetadata, ObservationNormalizer};
use alondra_agent_protocol::{Body, DecisionKind, DecisionOutcome, FramedReader, Observation as WireObservation};
use alondra_foundation::{InputId, MessageUuid, TurnId};
use alondra_provider_contract::{runs_gh_pr_close, AdapterError, ApiFailure, DecisionKind as ContractDecisionKind, DecisionResponse, InputStage, Observation, OrderedObservation, TurnDisposition, TurnOutcome};
use alondra_store::{ContextSource, TaskContextItem};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::io::Cursor;

/// Antigravity's translation, read under what the transport knows of the host.
pub(super) struct Normalizer<'a>(pub &'a HostScope);
impl std::ops::Deref for Normalizer<'_> {
    type Target = HostScope;
    fn deref(&self) -> &HostScope {
        self.0
    }
}

/// The most of a turn's answer kept for the task's context, as the JSON of the checkpoint holds
/// it: the checkpoint has its own limit, and the rest of its state needs room too.
const MAX_ANSWER_BYTES: usize = 32 * 1024;
/// The failure of a turn whose prompt agy answered without a stop reason it can be ended by.
pub(crate) const STOP_REASON_UNREADABLE: &str = "stop_reason_unreadable";
/// Session updates that describe the session, not the work of a turn: they arrive outside any
/// prompt too, after a session opens or a setting changes.
const SESSION_UPDATES: &[&str] = &["available_commands_update", "config_option_update", "current_mode_update", "session_info_update", "usage_update"];

#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Checkpoint {
    cursor: u64,
    initialized: bool,
    /// Inputs of ours the host queued while a prompt ran: agy holds each from then on.
    #[serde(default)]
    queued: std::collections::BTreeSet<String>,
    #[serde(default)]
    process: String,
    /// The ACP session the host runs. A host that could not resume opens another one.
    #[serde(default)]
    session: Option<String>,
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    cwd: Option<String>,
    #[serde(default)]
    prompt: Option<Prompt>,
    /// A turn Antigravity opened with no prompt of Alondra's, such as a scheduled instruction.
    #[serde(default)]
    unprompted: Option<String>,
    #[serde(default)]
    unprompted_turns: u64,
    #[serde(default)]
    asked: BTreeMap<u64, String>,
    /// Tool call ids of the open turn's commands that close a pull request.
    #[serde(default)]
    closing: BTreeSet<String>,
    #[serde(default)]
    answered: bool,
    #[serde(default)]
    answer: String,
    #[serde(default)]
    blocked_policy: Option<String>,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Prompt {
    turn: String,
    input: String,
    started: bool,
}

pub fn blocked_policy(bytes: &[u8]) -> Option<String> {
    serde_json::from_slice::<Checkpoint>(bytes).ok()?.blocked_policy.filter(|reason| !reason.is_empty() && reason.len() <= 1024)
}
fn invalid<T>() -> Result<T, AdapterError> {
    Err(AdapterError::InvalidObservation)
}
fn storage(error: impl std::fmt::Debug) -> AdapterError {
    AdapterError::Storage(format!("{error:?}"))
}
fn string<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}
fn scoped(batch: &OrderedObservation, process: &str, kind: &str, id: &str) -> String {
    format!("antigravity:{}:{process}:{kind}:{id}", batch.execution.generation())
}
fn native_turn(batch: &OrderedObservation, process: &str, id: &str) -> Result<TurnId, AdapterError> {
    TurnId::new(scoped(batch, process, "turn", id)).map_err(|_| AdapterError::InvalidObservation)
}
fn lookup(metadata: &ObservationMetadata<'_, '_>, id: &str) -> Result<InputId, AdapterError> {
    let message_id = MessageUuid::new(id).map_err(|_| AdapterError::InvalidObservation)?;
    let bytes = serde_json::to_vec(&InputRecord { message_id }).map_err(|_| AdapterError::InvalidObservation)?;
    let records = metadata.find_inputs(&[bytes]).map_err(storage)?.ok_or(AdapterError::UnknownInput)?;
    if records.len() != 1 {
        return invalid();
    }
    Ok(records[0].input().clone())
}
fn prior_checkpoint(batch: &OrderedObservation, metadata: &ObservationMetadata<'_, '_>) -> Result<Checkpoint, AdapterError> {
    match metadata.checkpoint().map_err(storage)? {
        Some(prior) => {
            let state: Checkpoint = serde_json::from_slice(prior.bytes()).map_err(|_| AdapterError::InvalidObservation)?;
            if state.cursor != prior.cursor() || state.cursor.checked_add(1) != Some(batch.cursor) {
                return invalid();
            }
            Ok(state)
        }
        None if batch.cursor == 1 => Ok(Checkpoint::default()),
        None => invalid(),
    }
}
impl Checkpoint {
    /// A new process or session carries nothing of the turn the last one had open.
    fn forget_turn(&mut self) {
        self.prompt = None;
        self.unprompted = None;
        self.closing.clear();
        self.answered = false;
        self.answer.clear();
    }
}

impl ObservationNormalizer for Normalizer<'_> {
    fn skip(&self, batch: &OrderedObservation, metadata: &ObservationMetadata<'_, '_>) -> Result<Normalization, AdapterError> {
        if &batch.execution != metadata.execution() || batch.cursor != metadata.cursor() {
            return invalid();
        }
        let mut state = prior_checkpoint(batch, metadata)?;
        state.cursor = batch.cursor;
        Normalization::new(Vec::new(), serde_json::to_vec(&state).map_err(|_| AdapterError::InvalidObservation)?)
    }
    fn normalize(&self, batch: &OrderedObservation, metadata: &ObservationMetadata<'_, '_>) -> Result<Normalization, AdapterError> {
        if &batch.execution != metadata.execution() || batch.cursor != metadata.cursor() || self.session.is_none() || batch.evidence.is_empty() || batch.evidence.len() > alondra_agent_protocol::MAX_FRAME_BYTES {
            return invalid();
        }
        let mut framed = (batch.evidence.len() as u32).to_be_bytes().to_vec();
        framed.extend_from_slice(&batch.evidence);
        let received = FramedReader::new(Cursor::new(framed)).read_received().map_err(|_| AdapterError::InvalidObservation)?.ok_or(AdapterError::InvalidObservation)?;
        let Body::Event(event) = &received.frame().body else { return invalid() };
        let alondra_agent_protocol::Execution::Task(execution) = &event.execution else { return invalid() };
        if event.cursor != batch.cursor || self.fence.as_ref() != Some(&event.fence)
            || execution.task_id != *batch.execution.task() || execution.agent_id != *batch.execution.node()
            || execution.conversation_id != batch.execution.conversation().as_str()
            || execution.process_instance_id != batch.execution.instance().as_str()
            || execution.generation != batch.execution.generation() || event.fence.host_id != batch.execution.host().as_str()
        {
            return invalid();
        }
        event.validate().map_err(|_| AdapterError::InvalidObservation)?;
        let mut state = prior_checkpoint(batch, metadata)?;
        if self.first_cursor == Some(batch.cursor) {
            state.forget_turn();
            state.queued.clear();
        }
        let mut facts = Vec::new();
        let mut context = Vec::new();
        match &event.observation {
            WireObservation::DecisionRequested { request_id, tool_use_id, kind, payload } => {
                if state.asked.len() >= 64 || state.asked.values().any(|id| id == &request_id.0) {
                    return invalid();
                }
                state.asked.insert(batch.cursor, request_id.0.clone());
                let kind = match kind {
                    DecisionKind::Permission => ContractDecisionKind::Permission,
                    DecisionKind::Question => ContractDecisionKind::Question,
                    DecisionKind::Plan | DecisionKind::Elicitation => return invalid(),
                };
                facts.push(Observation::Asked {
                    request: request_id.0.clone(),
                    epoch: batch.cursor,
                    tool_use: tool_use_id.clone(),
                    kind,
                    response: decision_response(kind),
                    payload: serde_json::to_vec(payload).map_err(|_| AdapterError::InvalidObservation)?,
                });
            }
            WireObservation::DecisionSettled { request_id, epoch, outcome } => {
                if state.asked.get(epoch) != Some(&request_id.0) {
                    return invalid();
                }
                state.asked.remove(epoch);
                facts.push(Observation::DecisionSettled { epoch: *epoch, answered: *outcome == DecisionOutcome::Answered, continued: state.prompt.is_some() || state.unprompted.is_some() });
            }
            WireObservation::Sdk { payload, .. } => {
                let method = string(payload, "method").unwrap_or("");
                let params = payload.get("params").unwrap_or(&Value::Null);
                match method {
                    "alondra/sessionReady" => {
                        let session = string(params, "sessionId").filter(|id| !id.is_empty() && id.len() <= 256).ok_or(AdapterError::InvalidObservation)?;
                        let process = string(params, "processGeneration").ok_or(AdapterError::InvalidObservation)?;
                        if state.initialized && (state.process != process || state.session.as_deref() != Some(session)) {
                            state.forget_turn();
                            state.asked.clear();
                        }
                        state.session = Some(session.to_owned());
                        state.process = process.to_owned();
                        state.model = string(params, "model").filter(|model| !model.is_empty()).map(str::to_owned);
                        state.cwd = string(params, "cwd").map(str::to_owned);
                        state.blocked_policy = None;
                        if !state.initialized {
                            state.initialized = true;
                            facts.push(Observation::Available);
                        }
                    }
                    "alondra/transportFailed" if !self.host_ended => facts.push(Observation::TransportLost),
                    "alondra/inputRefused" if params.get("nativeSubmitted").and_then(Value::as_bool) == Some(false) => {
                        let input = string(params, "inputId").ok_or(AdapterError::InvalidObservation)?;
                        state.queued.remove(input);
                        facts.push(Observation::Input { input: lookup(metadata, input)?, stage: InputStage::Refused });
                    }
                    _ if of_this_session(&state, params) => {
                        fold(batch, &mut state, method, params, &mut facts, &mut context, |id| lookup(metadata, id))?;
                    }
                    _ => {}
                }
            }
            WireObservation::ProcessExited { .. } if !self.host_ended => facts.push(Observation::ResourceReleased),
            _ => {}
        }
        if let Some(reason) = crate::context::account_refusal(batch) {
            state.blocked_policy = Some(reason.to_owned());
        }
        state.cursor = batch.cursor;
        let bytes = serde_json::to_vec(&state).map_err(|_| AdapterError::InvalidObservation)?;
        Normalization::new(facts, bytes)?.with_context(context)
    }
}

fn fold(
    batch: &OrderedObservation,
    state: &mut Checkpoint,
    method: &str,
    params: &Value,
    facts: &mut Vec<Observation>,
    context: &mut Vec<TaskContextItem>,
    lookup: impl Fn(&str) -> Result<InputId, AdapterError>,
) -> Result<(), AdapterError> {
    match method {
        // The host keeps an input sent during a prompt and sends it once agy answers that prompt:
        // it holds the input from now on.
        "alondra/inputQueued" => {
            let input = string(params, "inputId").filter(|id| !id.is_empty() && id.len() <= 256).ok_or(AdapterError::InvalidObservation)?;
            if state.queued.len() >= 64 || !state.queued.insert(input.into()) {
                return invalid();
            }
            match lookup(input) {
                Ok(input) => facts.push(Observation::Input { input, stage: InputStage::Accepted }),
                Err(AdapterError::UnknownInput) => {}
                Err(error) => return Err(error),
            }
        }
        // The host wrote the input's `session/prompt` to agy: agy holds it.
        "alondra/promptSent" => {
            let input = string(params, "inputId").filter(|id| !id.is_empty() && id.len() <= 256).ok_or(AdapterError::InvalidObservation)?;
            let turn = string(params, "turnId").filter(|id| !id.is_empty() && id.len() <= 256).ok_or(AdapterError::InvalidObservation)?;
            if state.prompt.is_some() {
                return invalid();
            }
            end_unprompted(batch, state, facts, context)?;
            match lookup(input) {
                Ok(_) if state.queued.remove(input) => {}
                Ok(input) => facts.push(Observation::Input { input, stage: InputStage::Accepted }),
                Err(AdapterError::UnknownInput) => {}
                Err(error) => return Err(error),
            }
            state.prompt = Some(Prompt { turn: turn.into(), input: input.into(), started: false });
        }
        // agy answered the prompt with a stop reason: it took the input, whether or not it said
        // anything first.
        "alondra/promptEnded" => {
            let Some(prompt) = answered_prompt(state, params)? else { return Ok(()) };
            start_turn(batch, state, &prompt, facts, &lookup)?;
            let outcome = match string(params, "stopReason") {
                Some("end_turn") if params.get("modelUsed").and_then(Value::as_bool) == Some(false) => refused_outcome(params),
                Some("end_turn") => TurnOutcome::Completed,
                Some("cancelled") => TurnOutcome::Interrupted,
                Some(reason) if !reason.is_empty() && reason.len() <= 64 => TurnOutcome::Failed { code: reason.into() },
                _ => TurnOutcome::Failed { code: STOP_REASON_UNREADABLE.into() },
            };
            end_turn(batch, state, &prompt.turn, outcome, facts, context)?;
        }
        // agy answered the prompt with a JSON-RPC error. A failure of the model's API means it took
        // the input and called the model, even before any update for it; any other error before an
        // update means it never took the input, and after one the turn it ran failed.
        "alondra/promptFailed" => {
            let Some(prompt) = answered_prompt(state, params)? else { return Ok(()) };
            let error = params.get("error").ok_or(AdapterError::InvalidObservation)?;
            let outcome = failed_outcome(error)?;
            if prompt.started || matches!(outcome, TurnOutcome::ApiFailed(_)) {
                start_turn(batch, state, &prompt, facts, &lookup)?;
                end_turn(batch, state, &prompt.turn, outcome, facts, context)?;
            } else {
                state.forget_turn();
                match lookup(&prompt.input) {
                    Ok(input) => facts.push(Observation::Input { input, stage: InputStage::Discarded }),
                    Err(AdapterError::UnknownInput) => {}
                    Err(error) => return Err(error),
                }
                facts.push(Observation::Reconciled { idle: true, live: Default::default() });
            }
        }
        "session/update" => {
            let update = params.get("update").unwrap_or(&Value::Null);
            let kind = string(update, "sessionUpdate").unwrap_or("");
            if SESSION_UPDATES.contains(&kind) {
                // agy reports the context it used once a model call is done: the last word of a
                // turn it opened by itself, which no prompt answers.
                if kind == "usage_update" && update.get("used").and_then(Value::as_u64).is_some_and(|used| used > 0) {
                    end_unprompted(batch, state, facts, context)?;
                }
                return Ok(());
            }
            match state.prompt.clone() {
                Some(prompt) => start_turn(batch, state, &prompt, facts, &lookup)?,
                // A tool call agy reports after it answered the prompt that ran it: no new work.
                None if state.unprompted.is_none() && kind == "tool_call_update" => return Ok(()),
                None if state.unprompted.is_none() => {
                    state.unprompted_turns += 1;
                    let turn = format!("unprompted-{}", state.unprompted_turns);
                    facts.push(Observation::TurnUnprompted { turn: native_turn(batch, &state.process, &turn)? });
                    state.unprompted = Some(turn);
                }
                None => {}
            }
            work(state, kind, update, facts, context, batch)?;
        }
        _ => {}
    }
    Ok(())
}

/// The open prompt `params` answers, taken out of the checkpoint; `None` for the answer of a prompt
/// a host before a restart sent.
fn answered_prompt(state: &mut Checkpoint, params: &Value) -> Result<Option<Prompt>, AdapterError> {
    let turn = string(params, "turnId").ok_or(AdapterError::InvalidObservation)?;
    match &state.prompt {
        Some(prompt) if prompt.turn == turn => Ok(state.prompt.clone()),
        Some(_) => invalid(),
        None => Ok(None),
    }
}

/// The prompt's first word from agy opens its turn, which takes its input.
fn start_turn(batch: &OrderedObservation, state: &mut Checkpoint, prompt: &Prompt, facts: &mut Vec<Observation>, lookup: &impl Fn(&str) -> Result<InputId, AdapterError>) -> Result<(), AdapterError> {
    if prompt.started {
        return Ok(());
    }
    let turn = native_turn(batch, &state.process, &prompt.turn)?;
    match lookup(&prompt.input) {
        Ok(input) => facts.push(Observation::TurnStarted { input, turn }),
        Err(AdapterError::UnknownInput) => facts.push(Observation::TurnUnprompted { turn }),
        Err(error) => return Err(error),
    }
    if let Some(open) = state.prompt.as_mut() {
        open.started = true;
    }
    Ok(())
}

/// What an update of a turn says: the model's first words, and the pull requests its commands open
/// or close.
fn work(state: &mut Checkpoint, kind: &str, update: &Value, facts: &mut Vec<Observation>, context: &mut Vec<TaskContextItem>, batch: &OrderedObservation) -> Result<(), AdapterError> {
    match kind {
        "agent_message_chunk" => {
            if let Some(text) = update.pointer("/content/text").and_then(Value::as_str) {
                if !state.answered {
                    state.answered = true;
                    facts.push(Observation::ModelAnswered);
                }
                state.answer.push_str(text);
                keep_end(&mut state.answer);
            }
        }
        "tool_call" | "tool_call_update" => {
            let Some(id) = string(update, "toolCallId").filter(|id| !id.is_empty() && id.len() <= 256) else { return Ok(()) };
            if string(update, "kind") == Some("execute") && !state.closing.contains(id) && state.closing.len() < 64 {
                let command = update.pointer("/rawInput/CommandLine").or_else(|| update.pointer("/rawInput/command")).and_then(Value::as_str).unwrap_or("");
                if runs_gh_pr_close(command) {
                    state.closing.insert(id.into());
                }
            }
            if string(update, "status") == Some("completed") {
                let output = command_output(update);
                if state.closing.remove(id) && update.pointer("/rawOutput/exit_code").and_then(Value::as_i64) == Some(0) {
                    facts.push(Observation::PullRequestsChanged);
                }
                if !output.is_empty() {
                    let identity = alondra_store::native_context_id(&format!("{}:{}:tool:{id}", scoped(batch, &state.process, "session", state.session.as_deref().unwrap_or("")), current_turn(state)));
                    let exit = update.pointer("/rawOutput/exit_code").and_then(Value::as_i64);
                    context.push(TaskContextItem::tool_result(identity, output, exit, None).map_err(storage)?);
                }
            }
        }
        _ => {}
    }
    Ok(())
}

// implements: antigravity-sessions/sessions/a-large-task-starts-after-agy-forgot
/// Drops the start of `answer` until what is left fits: the next session reads how it ended.
fn keep_end(answer: &mut String) {
    let mut bytes = 0;
    let fitting = answer.char_indices().rev().take_while(|(_, character)| {
        bytes += match character {
            '"' | '\\' | '\n' | '\r' | '\t' | '\u{8}' | '\u{c}' => 2,
            '\0'..='\u{1f}' => 6,
            _ => character.len_utf8(),
        };
        bytes <= MAX_ANSWER_BYTES
    });
    let start = fitting.last().map_or(answer.len(), |(at, _)| at);
    answer.drain(..start);
}

fn current_turn(state: &Checkpoint) -> &str {
    state.prompt.as_ref().map(|prompt| prompt.turn.as_str()).or(state.unprompted.as_deref()).unwrap_or("none")
}

/// What a finished tool call printed: its raw output, or the text of its content.
fn command_output(update: &Value) -> String {
    if let Some(output) = update.pointer("/rawOutput/output").and_then(Value::as_str) {
        return output.to_owned();
    }
    update.get("content").and_then(Value::as_array).into_iter().flatten()
        .filter_map(|content| content.pointer("/content/text").and_then(Value::as_str))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Ends the turn with `outcome`: nothing of it runs on, since ACP keeps no work past a prompt.
fn end_turn(batch: &OrderedObservation, state: &mut Checkpoint, turn: &str, outcome: TurnOutcome, facts: &mut Vec<Observation>, context: &mut Vec<TaskContextItem>) -> Result<(), AdapterError> {
    let answer = std::mem::take(&mut state.answer);
    if !answer.is_empty() {
        let identity = alondra_store::native_context_id(&format!("{}:{turn}:answer", scoped(batch, &state.process, "session", state.session.as_deref().unwrap_or(""))));
        context.push(TaskContextItem::text(identity, ContextSource::Assistant, answer).map_err(storage)?);
    }
    state.forget_turn();
    facts.push(Observation::TurnEnded { turn: native_turn(batch, &state.process, turn)?, outcome, disposition: TurnDisposition::Reusable });
    // An input the host queued during the prompt goes to agy next: agy is not idle.
    if state.queued.is_empty() {
        facts.push(Observation::Reconciled { idle: true, live: Default::default() });
    }
    Ok(())
}

/// A turn agy ended `end_turn` without any usage of the model: Google refused it. The host read
/// the session's log for it: a used-up quota carries its reset, and without one the reset is
/// unknown; a refused key is a refused sign-in.
fn refused_outcome(params: &Value) -> TurnOutcome {
    let says = |key: &str| params.get(key).and_then(Value::as_bool) == Some(true);
    if says("keyRefused") && !says("quotaExhausted") {
        return TurnOutcome::ApiFailed(ApiFailure { error: "authentication_failed".into(), status: Some(401), ..Default::default() });
    }
    let resets_at = params.get("quotaExhausted").and_then(Value::as_bool).filter(|exhausted| *exhausted).and_then(|_| params.get("quotaResetsAt")).and_then(Value::as_u64);
    TurnOutcome::ApiFailed(ApiFailure { error: "rate_limit".into(), status: Some(429), resets_at, ..Default::default() })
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

fn end_unprompted(batch: &OrderedObservation, state: &mut Checkpoint, facts: &mut Vec<Observation>, context: &mut Vec<TaskContextItem>) -> Result<(), AdapterError> {
    match state.unprompted.clone() {
        Some(turn) => end_turn(batch, state, &turn, TurnOutcome::Completed, facts, context),
        None => Ok(()),
    }
}

/// A JSON-RPC error answering a prompt. Its `data`, when it carries the upstream call's status in
/// Google's error shape (`code` an HTTP status, `status` a gRPC status), says the API failed and
/// how; otherwise the failure is named by the JSON-RPC code. Never by the error's text.
/// Whether a message of agy names the session this task opened: only those reach `fold`.
fn of_this_session(state: &Checkpoint, params: &Value) -> bool {
    state.session.is_some() && string(params, "sessionId") == state.session.as_deref()
}

fn failed_outcome(error: &Value) -> Result<TurnOutcome, AdapterError> {
    let code = error.get("code").and_then(Value::as_i64).ok_or(AdapterError::InvalidObservation)?;
    let data = error.get("data").filter(|data| data.is_object());
    let http = data.and_then(|data| data.get("code")).and_then(Value::as_u64).and_then(|status| u16::try_from(status).ok());
    let grpc = data.and_then(|data| string(data, "status"));
    let api = |error: &str, status: Option<u16>| TurnOutcome::ApiFailed(ApiFailure { error: error.into(), status, resets_at: None, ..Default::default() });
    Ok(match (http, grpc) {
        (Some(429), _) | (_, Some("RESOURCE_EXHAUSTED")) => api("rate_limit", Some(429)),
        (Some(401), _) | (_, Some("UNAUTHENTICATED")) => api("authentication_failed", Some(401)),
        (Some(403), _) | (_, Some("PERMISSION_DENIED")) => api("permission_error", Some(403)),
        (Some(status @ 500..=599), _) => api("api_error", Some(status)),
        _ => TurnOutcome::Failed { code: format!("agy_{code}") },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use alondra_foundation::{AgentId, ConversationId, ExecutionStamp, HostId, InstanceId, TaskId};
    use serde_json::json;

    fn batch() -> OrderedObservation {
        OrderedObservation { owner_generation: 1, execution: ExecutionStamp::new(TaskId("task".into()), AgentId("agent".into()), ConversationId::new("conversation").unwrap(), InstanceId::new("instance").unwrap(), HostId::new("alondra-sdk").unwrap(), 1).unwrap(), cursor: 1, evidence: vec![1] }
    }
    fn input(id: &str) -> Result<InputId, AdapterError> {
        match id {
            "60000000-0000-4000-8000-000000000001" => Ok(InputId::new("input-1").unwrap()),
            _ => Err(AdapterError::UnknownInput),
        }
    }
    const INPUT: &str = "60000000-0000-4000-8000-000000000001";
    fn session() -> Checkpoint {
        Checkpoint { initialized: true, session: Some("session-1".into()), process: "process-1".into(), ..Checkpoint::default() }
    }
    fn step(state: &mut Checkpoint, method: &str, params: Value) -> Vec<String> {
        let mut facts = vec![];
        let mut context = vec![];
        fold(&batch(), state, method, &params, &mut facts, &mut context, input).unwrap();
        facts.iter().map(|fact| match fact {
            Observation::Input { stage, .. } => format!("Input{stage:?}"),
            fact => format!("{fact:?}").split([' ', '{', '(']).next().unwrap().to_owned(),
        }).collect()
    }
    fn observed(state: &mut Checkpoint, method: &str, params: Value) -> Vec<Observation> {
        let mut facts = vec![];
        fold(&batch(), state, method, &params, &mut facts, &mut vec![], input).unwrap();
        facts
    }
    fn update(update: Value) -> Value {
        json!({"sessionId": "session-1", "update": update})
    }
    fn sent(state: &mut Checkpoint) {
        assert_eq!(step(state, "alondra/promptSent", json!({"sessionId": "session-1", "inputId": INPUT, "turnId": "alondra:7"})), ["InputAccepted"]);
    }
    fn ended(state: &mut Checkpoint, reason: &str) -> Vec<Observation> {
        let mut facts = vec![];
        fold(&batch(), state, "alondra/promptEnded", &json!({"sessionId": "session-1", "inputId": INPUT, "turnId": "alondra:7", "stopReason": reason}), &mut facts, &mut vec![], input).unwrap();
        facts
    }

    // spec: antigravity-turns/turns/session-updates-open-no-turn [unit]
    #[test]
    fn each_session_update_kind_of_a_turn() {
        let mut state = session();
        sent(&mut state);
        assert!(step(&mut state, "session/update", update(json!({"sessionUpdate": "usage_update", "used": 0, "size": 1048576}))).is_empty(), "a session update opens no turn");
        assert_eq!(step(&mut state, "session/update", update(json!({"sessionUpdate": "agent_thought_chunk", "content": {"type": "text", "text": "Thinking"}}))), ["TurnStarted"]);
        assert!(step(&mut state, "session/update", update(json!({"sessionUpdate": "plan", "entries": []}))).is_empty());
        assert!(step(&mut state, "session/update", update(json!({"sessionUpdate": "tool_call", "toolCallId": "call_1", "kind": "read", "status": "pending"}))).is_empty());
        assert_eq!(step(&mut state, "session/update", update(json!({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "Done"}}))), ["ModelAnswered"]);
        assert!(step(&mut state, "session/update", update(json!({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": " now."}}))).is_empty(), "ModelAnswered once per turn");
        assert!(step(&mut state, "session/update", update(json!({"sessionUpdate": "session_info_update", "title": "Task"}))).is_empty());
        let (mut facts, mut context) = (vec![], vec![]);
        fold(&batch(), &mut state, "alondra/promptEnded", &json!({"sessionId": "session-1", "inputId": INPUT, "turnId": "alondra:7", "stopReason": "end_turn"}), &mut facts, &mut context, input).unwrap();
        assert!(matches!(&facts[..], [Observation::TurnEnded { outcome: TurnOutcome::Completed, .. }, Observation::Reconciled { idle: true, live }] if live.is_empty()));
        assert!(matches!(&context[..], [item] if item.source == ContextSource::Assistant && item.content == "Done now."), "the turn's answer reaches the task: {context:?}");
        sent(&mut state);
        assert_eq!(step(&mut state, "session/update", update(json!({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "Again"}}))), ["TurnStarted", "ModelAnswered"], "the next turn answers again");
    }

    // spec: antigravity-turns/turns/stop-reasons [unit]
    #[test]
    fn each_stop_reason_ends_its_turn() {
        for (reason, outcome) in [
            ("end_turn", TurnOutcome::Completed),
            ("cancelled", TurnOutcome::Interrupted),
            ("max_tokens", TurnOutcome::Failed { code: "max_tokens".into() }),
            ("max_turn_requests", TurnOutcome::Failed { code: "max_turn_requests".into() }),
            ("refusal", TurnOutcome::Failed { code: "refusal".into() }),
        ] {
            let mut state = session();
            sent(&mut state);
            let facts = ended(&mut state, reason);
            assert!(matches!(&facts[..], [Observation::TurnStarted { .. }, Observation::TurnEnded { outcome: ended, .. }, Observation::Reconciled { .. }] if *ended == outcome), "{reason}: {facts:?}");
            assert!(state.prompt.is_none());
        }
    }

    // spec: antigravity-usage/quota/used-up-quota-ends-the-turn-rate-limited [unit]
    // spec: antigravity-usage/quota/turn-without-usage-and-no-quota-error-tries-again [unit]
    // spec: antigravity-usage/quota/turn-with-usage-is-completed [unit]
    // spec: antigravity-usage/quota/only-this-turns-steps-are-read [unit]
    #[test]
    fn a_turn_without_usage_of_the_model_ends_as_a_rate_limit() {
        let rate_limit = |resets_at: Option<u64>| TurnOutcome::ApiFailed(ApiFailure { error: "rate_limit".into(), status: Some(429), resets_at, ..Default::default() });
        for (extra, expected) in [
            (json!({"modelUsed": false, "quotaExhausted": true, "quotaResetsAt": 1893498688u64}), rate_limit(Some(1893498688))),
            (json!({"modelUsed": false, "quotaExhausted": true}), rate_limit(None)),
            (json!({"modelUsed": false}), rate_limit(None)),
            (json!({"modelUsed": false, "quotaResetsAt": 1893498688u64}), rate_limit(None)),
            (json!({"modelUsed": true}), TurnOutcome::Completed),
            (json!({"modelUsed": true, "quotaExhausted": true, "quotaResetsAt": 1893498688u64}), TurnOutcome::Completed),
            (json!({}), TurnOutcome::Completed),
        ] {
            let mut state = session();
            sent(&mut state);
            step(&mut state, "session/update", update(json!({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "Quota pool exhausted."}})));
            let mut params = json!({"sessionId": "session-1", "inputId": INPUT, "turnId": "alondra:7", "stopReason": "end_turn"});
            params.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            let facts = observed(&mut state, "alondra/promptEnded", params);
            assert!(matches!(&facts[..], [Observation::TurnEnded { outcome, disposition: TurnDisposition::Reusable, .. }, Observation::Reconciled { idle: true, .. }] if *outcome == expected), "{extra}: {facts:?}");
        }
    }

    /// The context each recording of a real agy leaves the task: the frames of its session, folded in turn.
    fn recorded_context(text: &str) -> Vec<(String, Option<i64>)> {
        let mut state = Checkpoint { initialized: true, session: Some("40000000-0000-4000-8000-000000000001".into()), process: "process-1".into(), ..Checkpoint::default() };
        let mut context = vec![];
        for line in text.lines() {
            let value: Value = serde_json::from_str(line).unwrap();
            let Some(payload) = value.pointer("/frame/payload").filter(|_| value.pointer("/frame/type") == Some(&json!("sdk"))) else { continue };
            let method = string(payload, "method").unwrap_or("");
            if method == "alondra/sessionReady" {
                continue;
            }
            fold(&batch(), &mut state, method, payload.get("params").unwrap_or(&Value::Null), &mut vec![], &mut context, input).unwrap();
        }
        context.into_iter().filter(|item| item.source == ContextSource::ToolResult).map(|item| (item.content, item.exit_code)).collect()
    }

    // spec: antigravity/conformance/real-agy-recordings [unit]
    #[test]
    fn a_real_command_s_output_is_kept_with_its_exit_code_and_a_denied_call_keeps_none() {
        let recordings = crate::conformance_tests::RECORDINGS;
        let commands = recorded_context(recordings.iter().find(|(name, _)| *name == "agy-mcp-tool-and-bypass-command").unwrap().1);
        assert!(commands.contains(&("«command output»".into(), Some(1))), "the command agy ran outside the sandbox exited 1: {commands:?}");
        let denied = recorded_context(recordings.iter().find(|(name, _)| *name == "agy-edit-outside-denied").unwrap().1);
        assert!(denied.is_empty(), "the denied edit keeps no result: {denied:?}");
    }

    // spec: antigravity-turns/turns/prompt-without-stop-reason-fails-its-turn [unit]
    #[test]
    fn a_prompt_ended_without_a_usable_stop_reason_fails_its_turn() {
        for reason in [None, Some(String::new()), Some("r".repeat(65))] {
            let mut state = session();
            sent(&mut state);
            let mut params = json!({"sessionId": "session-1", "inputId": INPUT, "turnId": "alondra:7"});
            if let Some(reason) = &reason {
                params["stopReason"] = json!(reason);
            }
            let mut facts = vec![];
            fold(&batch(), &mut state, "alondra/promptEnded", &params, &mut facts, &mut vec![], input).unwrap();
            assert!(matches!(&facts[..], [Observation::TurnStarted { .. }, Observation::TurnEnded { outcome: TurnOutcome::Failed { code }, .. }, Observation::Reconciled { idle: true, .. }] if code == STOP_REASON_UNREADABLE), "{reason:?}: {facts:?}");
            assert!(state.prompt.is_none(), "the node is idle");
            assert!(crate::context::failure_message(STOP_REASON_UNREADABLE).is_some());
        }
    }

    // spec: antigravity-turns/turns/late-update-after-a-prompt-ended-opens-no-turn [unit]
    #[test]
    fn a_tool_call_update_after_its_prompt_ended_opens_no_turn() {
        let mut state = session();
        sent(&mut state);
        step(&mut state, "session/update", update(json!({"sessionUpdate": "tool_call", "toolCallId": "call_1", "kind": "execute", "status": "pending"})));
        assert!(matches!(&ended(&mut state, "cancelled")[..], [Observation::TurnEnded { .. }, Observation::Reconciled { idle: true, .. }]));
        assert!(step(&mut state, "session/update", update(json!({"sessionUpdate": "tool_call_update", "toolCallId": "call_1", "status": "failed"}))).is_empty());
        assert!(state.prompt.is_none() && state.unprompted.is_none(), "the node stays idle");
        assert_eq!(step(&mut state, "session/update", update(json!({"sessionUpdate": "user_message_chunk", "content": {"type": "text", "text": "Scheduled check"}}))), ["TurnUnprompted"], "a message of agy's own still opens one");
    }

    // spec: antigravity-turns/turns/error-before-any-update-drops-the-input [unit]
    #[test]
    fn a_prompt_answered_with_an_error_before_any_update_drops_its_input() {
        let mut state = session();
        sent(&mut state);
        let facts = observed(&mut state, "alondra/promptFailed", json!({"sessionId": "session-1", "inputId": INPUT, "turnId": "alondra:7", "error": {"code": -32603}}));
        assert!(matches!(&facts[..], [Observation::Input { stage: InputStage::Discarded, .. }, Observation::Reconciled { idle: true, .. }]), "{facts:?}");
        assert!(state.prompt.is_none());
    }

    // spec: antigravity-turns/turns/errors-by-their-structured-data [unit]
    #[test]
    fn errors_with_and_without_structured_data() {
        let outcome = |error: Value| failed_outcome(&error).unwrap();
        let api = |error: &str, status: u16| TurnOutcome::ApiFailed(ApiFailure { error: error.into(), status: Some(status), resets_at: None, ..Default::default() });
        assert_eq!(outcome(json!({"code": -32603, "data": {"code": 429, "status": "RESOURCE_EXHAUSTED"}})), api("rate_limit", 429));
        assert_eq!(outcome(json!({"code": -32603, "data": {"status": "RESOURCE_EXHAUSTED"}})), api("rate_limit", 429));
        assert_eq!(outcome(json!({"code": -32603, "data": {"code": 401, "status": "UNAUTHENTICATED"}})), api("authentication_failed", 401));
        assert_eq!(outcome(json!({"code": -32603, "data": {"code": 403, "status": "PERMISSION_DENIED"}})), api("permission_error", 403));
        assert_eq!(outcome(json!({"code": -32603, "data": {"code": 503, "status": "UNAVAILABLE"}})), api("api_error", 503));
        assert_eq!(outcome(json!({"code": -32603})), TurnOutcome::Failed { code: "agy_-32603".into() });
        assert_eq!(outcome(json!({"code": -32000, "data": "Quota exceeded, retry later"})), TurnOutcome::Failed { code: "agy_-32000".into() }, "text is never read");
        assert!(failed_outcome(&json!({"message": "no code"})).is_err());
        for (error, expected) in [
            (json!({"code": -32603, "data": {"code": 429, "status": "RESOURCE_EXHAUSTED"}}), api("rate_limit", 429)),
            (json!({"code": -32603}), TurnOutcome::Failed { code: "agy_-32603".into() }),
            (json!({"code": -32000, "data": "Quota exceeded, retry later"}), TurnOutcome::Failed { code: "agy_-32000".into() }),
        ] {
            let mut state = session();
            sent(&mut state);
            step(&mut state, "session/update", update(json!({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "Working"}})));
            let mut facts = vec![];
            fold(&batch(), &mut state, "alondra/promptFailed", &json!({"sessionId": "session-1", "inputId": INPUT, "turnId": "alondra:7", "error": error}), &mut facts, &mut vec![], input).unwrap();
            assert!(matches!(&facts[..], [Observation::TurnEnded { outcome, .. }, Observation::Reconciled { .. }] if *outcome == expected), "a prompt agy started ends its turn {expected:?}: {facts:?}");
        }
    }

    // spec: antigravity-turns/turns/api-failure-before-any-update-is-a-failed-turn [unit]
    #[test]
    fn a_model_api_failure_before_any_update_is_a_failed_turn_not_a_dropped_input() {
        for (data, error) in [(json!({"code": 429, "status": "RESOURCE_EXHAUSTED"}), "rate_limit"), (json!({"code": 401}), "authentication_failed"), (json!({"code": 503}), "api_error")] {
            let mut state = session();
            sent(&mut state);
            step(&mut state, "session/update", update(json!({"sessionUpdate": "usage_update", "used": 0, "size": 1000000})));
            let mut facts = vec![];
            fold(&batch(), &mut state, "alondra/promptFailed", &json!({"sessionId": "session-1", "inputId": INPUT, "turnId": "alondra:7", "error": {"code": -32603, "data": data}}), &mut facts, &mut vec![], input).unwrap();
            assert!(matches!(&facts[..], [Observation::TurnStarted { .. }, Observation::TurnEnded { outcome: TurnOutcome::ApiFailed(failure), .. }, Observation::Reconciled { .. }] if failure.error == error), "{error}: {facts:?}");
            assert!(state.prompt.is_none());
        }
    }

    // spec: antigravity-turns/turns/error-before-any-update-drops-the-input [unit]
    #[test]
    fn a_prompt_held_is_consumed_dropped_or_left_uncertain() {
        // Consumed: answered with a stop reason, even with nothing said first.
        let mut consumed = session();
        sent(&mut consumed);
        assert!(matches!(&ended(&mut consumed, "end_turn")[..], [Observation::TurnStarted { .. }, Observation::TurnEnded { .. }, Observation::Reconciled { .. }]));
        // Dropped: answered with an error before any update.
        let mut dropped = session();
        sent(&mut dropped);
        let facts = observed(&mut dropped, "alondra/promptFailed", json!({"sessionId": "session-1", "inputId": INPUT, "turnId": "alondra:7", "error": {"code": -32602}}));
        assert!(matches!(&facts[..], [Observation::Input { stage: InputStage::Discarded, .. }, Observation::Reconciled { idle: true, .. }]), "{facts:?}");
        // Uncertain: the process died with the prompt held; nothing is decided about the input here,
        // and the next process's session forgets the turn.
        let mut uncertain = session();
        sent(&mut uncertain);
        assert!(uncertain.prompt.is_some());
        uncertain.forget_turn();
        assert!(uncertain.prompt.is_none());
    }

    // spec: antigravity-turns/turns/prompt-of-a-dead-process [unit]
    #[test]
    fn a_prompt_answered_after_the_process_died_is_the_last_host_s() {
        let mut state = session();
        sent(&mut state);
        state.forget_turn();
        assert!(ended(&mut state, "end_turn").is_empty(), "the answer of a prompt the last process held decides nothing");
        let mut other = session();
        sent(&mut other);
        let mut facts = vec![];
        let answered = fold(&batch(), &mut other, "alondra/promptEnded", &json!({"sessionId": "session-1", "turnId": "alondra:9", "stopReason": "end_turn"}), &mut facts, &mut vec![], input);
        assert!(matches!(answered, Err(AdapterError::InvalidObservation)), "the answer of another prompt while one is open: {answered:?}");
    }

    // spec: antigravity-turns/turns/turn-agy-opens-by-itself [unit]
    #[test]
    fn a_turn_agy_opens_by_itself_ends_when_its_model_call_reports_usage() {
        let mut state = session();
        assert_eq!(step(&mut state, "session/update", update(json!({"sessionUpdate": "user_message_chunk", "content": {"type": "text", "text": "Scheduled check"}}))), ["TurnUnprompted"]);
        assert_eq!(step(&mut state, "session/update", update(json!({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "Checked"}}))), ["ModelAnswered"]);
        let facts = observed(&mut state, "session/update", update(json!({"sessionUpdate": "usage_update", "used": 900, "size": 1048576})));
        assert!(matches!(&facts[..], [Observation::TurnEnded { .. }, Observation::Reconciled { idle: true, .. }]), "{facts:?}");
        assert_eq!(step(&mut state, "session/update", update(json!({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "Again"}}))), ["TurnUnprompted", "ModelAnswered"]);
        assert_eq!(step(&mut state, "alondra/promptSent", json!({"sessionId": "session-1", "inputId": INPUT, "turnId": "alondra:7"})), ["TurnEnded", "Reconciled", "InputAccepted"], "a prompt of Alondra's closes it");
    }

    /// No pull request is taken from a command's text or output; a closed one only tells the
    /// task to read its pull requests again.
    // spec: antigravity-turns/turns/pull-requests-only-from-a-successful-close [unit]
    #[test]
    fn no_pull_request_is_taken_from_a_commands_text_or_output() {
        let finished = |command: &str, exit: i64, output: &str| {
            let mut state = session();
            sent(&mut state);
            step(&mut state, "session/update", update(json!({"sessionUpdate": "tool_call", "toolCallId": "call_1", "kind": "execute", "status": "pending", "rawInput": {"CommandLine": command}})));
            let mut facts = vec![];
            let mut context = vec![];
            fold(&batch(), &mut state, "session/update", &update(json!({"sessionUpdate": "tool_call_update", "toolCallId": "call_1", "kind": "execute", "status": "completed",
                "rawInput": {"CommandLine": command}, "rawOutput": {"output": output, "exit_code": exit}})), &mut facts, &mut context, input).unwrap();
            let expected = if output.is_empty() { vec![] } else { vec![(ContextSource::ToolResult, output, Some(exit))] };
            let held: Vec<_> = context.iter().map(|item| (item.source, item.content.as_str(), item.exit_code)).collect();
            assert_eq!(held, expected, "the command's output is context of the task");
            facts
        };
        let output = "Command output:\nhttps://github.com/acme/storefront/pull/6\n";
        let plain = finished("make test", 0, output);
        assert!(!plain.contains(&Observation::PullRequestsChanged), "a command's output naming a pull request changes none");
        for command in ["gh pr create --fill", "make test && gh pr create --fill", "gh pr view 6"] {
            assert_eq!(finished(command, 0, output), plain, "{command}");
        }
        assert!(finished("gh pr close 6", 0, "").contains(&Observation::PullRequestsChanged));
        assert!(!finished("gh pr close 6", 1, output).contains(&Observation::PullRequestsChanged), "a failed close changed nothing");
    }

    // spec: antigravity-turns/turns/updates-of-another-session-ignored [unit]
    #[test]
    fn updates_of_another_session_are_not_this_task_s() {
        let mut state = session();
        let chunk = |session: Value| json!({"sessionId": session, "update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "x"}}});
        assert!(of_this_session(&state, &chunk(json!("session-1"))));
        for other in [json!("session-2"), json!(null), json!(1)] {
            assert!(!of_this_session(&state, &chunk(other.clone())), "{other}");
        }
        assert!(!of_this_session(&state, &json!({"update": {}})));
        state.session = None;
        assert!(!of_this_session(&state, &chunk(json!("session-1"))), "nothing is routed before a session opens");
    }

    // spec: antigravity-turns/turns/reconciled-work-is-antigravitys [unit]
    #[test]
    fn a_reconciled_antigravity_work_is_noticed_as_antigravity_s() {
        let named = |work: &str| alondra_provider_contract::reconciled_continuation(&alondra_foundation::WorkId::new(work).unwrap()).as_str().to_owned();
        assert_eq!(named("antigravity:1:process-1:work:call_1"), "antigravity-reconciled:antigravity:1:process-1:work:call_1");
        assert_eq!(named("codex:1:process-1:work:call_1"), "codex-reconciled:codex:1:process-1:work:call_1");
        assert_eq!(named("antigravityish:call_1"), "claude-reconciled:antigravityish:call_1");
    }
}
