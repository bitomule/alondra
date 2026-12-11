//! Why an Antigravity session ended or refused an input, as its host reports it: a failure code
//! and, when `agy acp` never opened the session, the step it did not answer. Each code has the
//! message the node's result shows.
use alondra_provider_host::host_event;
use alondra_agent_protocol::Observation;
use alondra_provider_contract::OrderedObservation;
use serde_json::Value;

pub fn native_message(observation: &OrderedObservation) -> Option<Value> {
    match host_event(observation)?.observation {
        Observation::Sdk { payload, .. } => Some(payload),
        _ => None,
    }
}

/// The JSON-RPC error code agy refused to resume the stored session with, as its host reports it in
/// `alondra/resumeRefused` before it opens a new session.
pub fn resume_refusal(observation: &OrderedObservation) -> Option<alondra_engine_ports::agent_workers::StartupCause> {
    let message = native_message(observation)?;
    if message.get("method")?.as_str()? != "alondra/resumeRefused" { return None; }
    message.pointer("/params/code").and_then(Value::as_i64).map(|code| alondra_engine_ports::agent_workers::StartupCause::ProviderError { code })
}

/// Why a session ended without being asked to, from the host's `alondra/transportFailed`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionFailure {
    pub code: String,
    pub step: Option<String>,
}

impl std::fmt::Display for SessionFailure {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.step {
            Some(step) => write!(formatter, "{} at {step}", self.code),
            None => formatter.write_str(&self.code),
        }
    }
}

pub fn session_failure(observation: &OrderedObservation) -> Option<SessionFailure> {
    failure_of(&native_message(observation)?)
}

fn failure_of(message: &Value) -> Option<SessionFailure> {
    if message.get("method")?.as_str()? != "alondra/transportFailed" {
        return None;
    }
    let code = message.pointer("/params/code")?.as_str()?.to_owned();
    let step = message.pointer("/params/step").and_then(Value::as_str).map(str::to_owned);
    Some(SessionFailure { code, step })
}

/// The message for a failure code of the host, or of a turn the provider ended as failed.
pub fn failure_message(code: &str) -> Option<&'static str> {
    Some(match code {
        "authentication_required" => "Antigravity is not signed in on this account. Sign in to Antigravity outside Alondra with the account's sign-in command, then send the input again",
        "native_version_unsupported" => "This Antigravity CLI is older than 1.5.12. Update it with `agy update`; Alondra never updates it",
        "native_version_unreadable" => "Antigravity CLI did not say which version it is, so Alondra did not start the session",
        "native_incompatible" => "This Antigravity CLI speaks another protocol or cannot resume sessions. Update Antigravity CLI",
        "native_spawn_failed" => "Antigravity CLI could not be started. Check that `agy` is installed and that the disk has room",
        "native_initialization_timeout" => "Antigravity CLI did not open the session in time",
        "native_initialization_failed" => "Antigravity CLI refused to open the session",
        "alondra_mcp_missing" => "Alondra's MCP server is missing from the node's settings, so the node could not report to Alondra",
        "native_process_exited" => "Antigravity CLI ended on its own. The task resumes the session with its next input",
        "native_input_closed" | "native_output_closed" => "The connection to Antigravity CLI closed",
        "native_protocol_failed" => "Antigravity CLI sent something that is not the Agent Client Protocol",
        "native_response_uncertain" => "An answer to Antigravity could not be delivered, so Alondra ended the session",
        "native_prompt_uncertain" => "Alondra could not tell whether Antigravity received the input",
        "native_session_not_durable" => "Alondra could not keep the Antigravity session to resume it later, so Alondra ended the session",
        "native_decision_not_durable" | "native_decision_capacity" | "native_request_identity_conflict" => "Antigravity asked for a permission Alondra could not keep track of, so Alondra ended the session",
        "max_tokens" => "Antigravity stopped the turn at the model's output limit",
        "max_turn_requests" => "Antigravity stopped the turn after its most model requests in one turn",
        "refusal" => "The model refused to continue the turn",
        "interrupted" => "The turn was interrupted",
        crate::normalizer::STOP_REASON_UNREADABLE => "Antigravity ended the turn without saying why, so Alondra ended it as failed",
        code if code.starts_with("agy_") => "Antigravity answered the input with an error",
        _ => return None,
    })
}

/// A refusal before any `session/prompt` was sent for an input: the reason the task holds.
pub fn account_refusal(observation: &OrderedObservation) -> Option<&'static str> {
    refusal_of(&native_message(observation)?)
}

/// Whether the refusal is the account's sign-in or key: the user signs in before the task goes on.
pub fn signed_out(observation: &OrderedObservation) -> bool {
    native_message(observation).is_some_and(|message| signed_out_of(&message))
}

fn signed_out_of(message: &Value) -> bool {
    refusal_of(message).is_some() && message.pointer("/params/code").and_then(Value::as_str) == Some("authentication_required")
}

fn refusal_of(message: &Value) -> Option<&'static str> {
    match message.get("method")?.as_str()? {
        "alondra/accountBlocked" => {}
        "alondra/inputRefused" if message.pointer("/params/nativeSubmitted").and_then(Value::as_bool) == Some(false) => {}
        _ => return None,
    }
    match message.pointer("/params/code")?.as_str()? {
        code @ ("authentication_required" | "native_version_unsupported" | "native_version_unreadable" | "native_incompatible") => failure_message(code),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// What the host reports as `payload`, as the owner reads it.
    fn observed(payload: Value) -> OrderedObservation {
        use alondra_agent_protocol::{Body, Event, Fence, Frame, NativeCorrelation, SdkEventKind, TaskExecution, encode, Execution};
        use alondra_foundation::{AgentId, ConversationId, DataEpoch, ExecutionStamp, HostId, InstanceId, TaskId};
        let frame = Frame::new(Body::Event(Event {
            fence: Fence { profile_id: "alondra".into(), account_id: "native-login".into(), data_epoch: DataEpoch::from("epoch"), host_id: "alondra-sdk".into() },
            execution: Execution::Task(TaskExecution { task_id: TaskId::from("task"), agent_id: AgentId::from("agent"), conversation_id: "conversation".into(), process_instance_id: "instance".into(), generation: 1 }),
            cursor: 1,
            observation: Observation::Sdk { kind: SdkEventKind::Message, native: NativeCorrelation::default(), payload, failures: vec![] },
        }));
        let stamp = ExecutionStamp::new(TaskId("task".into()), AgentId("agent".into()), ConversationId::new("conversation").unwrap(), InstanceId::new("instance").unwrap(), HostId::new("alondra-sdk").unwrap(), 1).unwrap();
        OrderedObservation { owner_generation: 1, execution: stamp, cursor: 1, evidence: encode(&frame).unwrap()[4..].to_vec() }
    }

    // spec: session-recovery.never-starts/startup-cause-recorded
    #[test]
    fn agy_refusing_the_resume_with_32603_is_recorded_as_the_provider_error_32603() {
        let refused = observed(json!({"method": "alondra/resumeRefused", "params": {"code": -32603}}));
        assert_eq!(resume_refusal(&refused), Some(alondra_engine_ports::agent_workers::StartupCause::ProviderError { code: -32603 }));
        assert_eq!(resume_refusal(&observed(json!({"method": "alondra/sessionReady", "params": {}}))), None, "only a refused resume is a startup cause");
    }

    // spec: antigravity.turns/a-session-that-never-opened-names-its-step
    #[test]
    fn a_session_that_never_opened_names_the_step_agy_did_not_answer() {
        let failure = failure_of(&json!({"method": "alondra/transportFailed", "params": {"code": "native_initialization_timeout", "step": "session_new"}})).unwrap();
        assert_eq!(failure.to_string(), "native_initialization_timeout at session_new");
        let stepless = failure_of(&json!({"method": "alondra/transportFailed", "params": {"code": "native_process_exited"}})).unwrap();
        assert_eq!(stepless.step, None);
        assert_eq!(stepless.to_string(), "native_process_exited");
        assert_eq!(failure_of(&json!({"method": "alondra/accountBlocked", "params": {"code": "authentication_required"}})), None);
    }

    // spec: antigravity.turns/refusal-holds-only-before-agy-took-the-input
    #[test]
    fn only_a_refusal_that_lasts_holds_the_task_and_only_before_agy_took_the_input() {
        let refused = |method: &str, code: &str, submitted: bool| refusal_of(&json!({"method": method, "params": {"code": code, "nativeSubmitted": submitted}}));
        for code in ["authentication_required", "native_version_unsupported", "native_version_unreadable", "native_incompatible"] {
            assert_eq!(refused("alondra/accountBlocked", code, false), failure_message(code), "{code}");
            assert_eq!(refused("alondra/inputRefused", code, false), failure_message(code), "{code}");
            assert_eq!(refused("alondra/inputRefused", code, true), None, "{code} after agy took the input");
        }
        for code in ["native_spawn_failed", "native_initialization_timeout", "native_process_exited", "agy_-32603"] {
            assert_eq!(refused("alondra/inputRefused", code, false), None, "{code} is retried with the next input");
        }
        assert_eq!(refused("alondra/transportFailed", "authentication_required", false), None);
    }

    // spec: antigravity.turns/only-a-refused-sign-in-asks-to-sign-in
    #[test]
    fn only_a_refused_sign_in_or_key_asks_to_sign_in() {
        assert!(signed_out_of(&json!({"method": "alondra/accountBlocked", "params": {"code": "authentication_required"}})));
        assert!(signed_out_of(&json!({"method": "alondra/inputRefused", "params": {"code": "authentication_required", "nativeSubmitted": false}})));
        assert!(!signed_out_of(&json!({"method": "alondra/accountBlocked", "params": {"code": "native_version_unsupported"}})));
        assert!(!signed_out_of(&json!({"method": "alondra/inputRefused", "params": {"code": "authentication_required", "nativeSubmitted": true}})));
    }

    // spec: antigravity.turns/every-code-has-its-message
    #[test]
    fn every_code_the_host_and_the_normalizer_report_has_its_message() {
        for code in [
            "authentication_required", "native_version_unsupported", "native_version_unreadable", "native_incompatible",
            "native_spawn_failed", "native_initialization_timeout", "native_initialization_failed", "alondra_mcp_missing",
            "native_process_exited", "native_input_closed", "native_output_closed", "native_protocol_failed",
            "native_response_uncertain", "native_prompt_uncertain", "native_session_not_durable", "native_decision_not_durable", "native_decision_capacity",
            "native_request_identity_conflict", "max_tokens", "max_turn_requests", "refusal", "interrupted", "agy_-32603",
        ] {
            assert!(failure_message(code).is_some_and(|message| !message.is_empty()), "{code}");
        }
        assert_eq!(failure_message("something_new"), None);
    }
}
