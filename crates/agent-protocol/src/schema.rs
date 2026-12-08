use crate::{Error, MAX_FRAME_BYTES, MAX_SAFE_INTEGER, PROTOCOL_VERSION};
use alondra_foundation::{AgentId, CommandId, DataEpoch, MessageUuid, RequestId, TaskId};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Frame {
    pub protocol_version: u16,
    pub body: Body,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Body {
    Hello(Hello),
    Command(Command),
    Receipt(Receipt),
    Event(Event),
    Challenge(Challenge),
    Attach(Attach),
    Attached(Attached),
    Acknowledge(Acknowledge),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fence {
    pub profile_id: String,
    pub account_id: String,
    pub data_epoch: DataEpoch,
    pub host_id: String,
}

/// What a host runs: a task's execution, or one batch of the orchestrator, which is no task.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Execution {
    Task(TaskExecution),
    Orchestrator(OrchestratorExecution),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaskExecution {
    pub task_id: TaskId,
    pub agent_id: AgentId,
    pub conversation_id: String,
    pub process_instance_id: String,
    pub generation: u64,
}

/// The `lane` an orchestrator batch's execution names on the wire.
pub const ORCHESTRATOR_LANE: &str = "orchestrator";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum OrchestratorLane {
    #[serde(rename = "orchestrator")]
    Orchestrator,
}

/// One orchestrator batch: its run, the Claude conversation it continues and its generation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OrchestratorExecution {
    pub lane: OrchestratorLane,
    pub run_id: String,
    pub conversation_id: String,
    pub generation: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Hello {
    pub protocol_versions: Vec<u16>,
    pub capabilities: Vec<String>,
    pub fence: Fence,
    pub host_release: String,
    pub host_sha256: String,
    pub sdk_version: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Challenge {
    pub fence: Fence,
    pub execution: Execution,
    pub host_instance_id: String,
    pub nonce: String,
    pub executable_sha256: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Attach {
    pub fence: Fence,
    pub execution: Execution,
    pub host_instance_id: String,
    pub nonce: String,
    pub owner_generation: u64,
    pub host_release: String,
    pub host_sha256: String,
    pub executable_sha256: String,
    pub sdk_version: String,
    pub proof: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Attached {
    pub fence: Fence,
    pub execution: Execution,
    pub host_instance_id: String,
    pub owner_generation: u64,
    pub proof: String,
}

/// Technical journal acknowledgement, never an SDK input-consumption fact.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Acknowledge {
    pub fence: Fence,
    pub execution: Execution,
    pub host_instance_id: String,
    pub owner_generation: u64,
    pub cursor: u64,
}

/// Expectations come from the owned host manifest, never from the peer's hello: the one this daemon
/// launched the host with, or the one an adopted host was launched with.
pub struct HostExpectation<'a> {
    pub fence: &'a Fence,
    pub host_release: &'a str,
    pub host_sha256: &'a str,
    pub sdk_version: &'a str,
    /// The SDK releases this daemon reads, of the provider the host runs.
    pub adoptable_sdk_versions: &'a [&'a str],
    pub required_capabilities: &'a [&'a str],
}

impl Hello {
    pub fn negotiate(&self, expected: &HostExpectation<'_>) -> Result<u16, Error> {
        self.validate()?;
        if self.fence != *expected.fence {
            return Err(Error::FenceMismatch);
        }
        if self.host_release != expected.host_release
            || self.host_sha256 != expected.host_sha256
            || self.sdk_version != expected.sdk_version
            || !expected.adoptable_sdk_versions.contains(&self.sdk_version.as_str())
        {
            return Err(Error::HostMismatch);
        }
        if !self.protocol_versions.contains(&PROTOCOL_VERSION) {
            return Err(Error::UnsupportedVersion);
        }
        if expected
            .required_capabilities
            .iter()
            .any(|required| !self.capabilities.iter().any(|c| c == required))
        {
            return Err(Error::MissingCapability);
        }
        Ok(PROTOCOL_VERSION)
    }

    fn validate(&self) -> Result<(), Error> {
        self.fence.validate()?;
        text(&self.host_release, 256)?;
        digest(&self.host_sha256)?;
        text(&self.sdk_version, 64)?;
        if self.protocol_versions.is_empty()
            || self.protocol_versions.len() > 16
            || self.protocol_versions.iter().any(|v| *v == 0)
        {
            return Err(Error::Invalid("protocol versions"));
        }
        if self.capabilities.len() > 32 {
            return Err(Error::Invalid("capabilities"));
        }
        for capability in &self.capabilities {
            text(capability, 64)?;
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Command {
    pub fence: Fence,
    pub execution: Execution,
    pub command_id: CommandId,
    pub deadline_ms: u64,
    pub action: Action,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    Start {
        cwd: String,
        input_id: MessageUuid,
        prompt: String,
    },
    Offer {
        input_id: MessageUuid,
        prompt: String,
    },
    Interrupt,
    /// The host closes the query and, while Claude's process has not exited, ends it with
    /// SIGTERM and then SIGKILL; its receipt comes once the process exited.
    ForceStop,
    Close,
    /// The answer to the request the host holds pending under this epoch, kind and tool use.
    Respond {
        request_id: RequestId,
        epoch: u64,
        kind: DecisionKind,
        #[serde(deserialize_with = "required_nullable")]
        tool_use_id: Option<String>,
        decision: Decision,
        /// The request as the domain kept it from the host's `decision_requested`: the host applies
        /// the decision only to the pending request it equals.
        #[serde(deserialize_with = "crate::json::object")]
        asked: serde_json::Map<String, Value>,
    },
    SetModel {
        model: String,
    },
    SetPermissionMode {
        mode: PermissionMode,
    },
    McpStatus,
    /// Claude connects the MCP server again, reading its stored sign-in anew.
    McpReconnect {
        server: String,
    },
    /// Claude opens a sign-in to the MCP server and answers with where the user signs in. Claude
    /// itself exchanges and stores what the sign-in returns; no credential reaches Alondra.
    McpAuthenticate {
        server: String,
    },
    /// Claude forgets and revokes its stored sign-in to the MCP server; the server is then signed
    /// out on this execution.
    McpClearAuth {
        server: String,
    },
    /// The host reports its session's state as a `host_state` event before its receipt.
    Report,
}

impl Action {
    /// The capability a host announces in its hello when it carries this action. An owner never
    /// sends an action its host did not announce: a host of an earlier release cannot even read
    /// one it does not know, so every action added after the protocol's version names its own.
    pub fn capability(&self) -> Option<&'static str> {
        match self {
            Self::Start { .. } | Self::Offer { .. } => Some("streaming_input"),
            Self::Respond { .. } => Some("exact_decisions"),
            Self::Close => None,
            Self::Interrupt => Some("interrupt"),
            Self::ForceStop => Some("force_stop"),
            Self::SetModel { .. } => Some("set_model"),
            Self::SetPermissionMode { .. } => Some("set_permission_mode"),
            Self::McpStatus => Some("mcp_status"),
            Self::McpReconnect { .. } => Some("mcp_reconnect"),
            Self::McpAuthenticate { .. } => Some("mcp_sign_in"),
            Self::McpClearAuth { .. } => Some("mcp_clear_auth"),
            Self::Report => Some(HOST_STATE),
        }
    }
}

/// The only permission modes Alondra can ask for: none of them grants a permission by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PermissionMode {
    Default,
    Plan,
    DontAsk,
}

pub const MAX_MODEL_BYTES: usize = 128;
pub const MAX_MCP_SERVERS: usize = 64;
pub const MAX_MCP_URL_BYTES: usize = 2048;
pub const MAX_SIGN_IN_URL_BYTES: usize = 8192;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "behavior", rename_all = "snake_case", deny_unknown_fields)]
pub enum Decision {
    Allow {
        #[serde(deserialize_with = "crate::json::object")]
        updated_input: serde_json::Map<String, Value>,
    },
    Deny {
        message: String,
    },
    Accept {
        #[serde(
            default,
            deserialize_with = "present_object",
            skip_serializing_if = "Option::is_none"
        )]
        content: Option<serde_json::Map<String, Value>>,
    },
    Decline {},
    /// Only for a host that announced `plan_supersession`: a newer plan replaced this one.
    Superseded {},
}

impl DecisionKind {
    /// An elicitation comes from an MCP server, not from a tool call; every other request names its tool use.
    pub fn has_tool_use(self) -> bool {
        self != Self::Elicitation
    }
}

impl Decision {
    pub fn answers(&self, kind: DecisionKind) -> bool {
        match self {
            Self::Allow { .. } | Self::Deny { .. } => kind.has_tool_use(),
            Self::Accept { .. } | Self::Decline {} => !kind.has_tool_use(),
            Self::Superseded {} => kind == DecisionKind::Plan,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Receipt {
    pub fence: Fence,
    pub execution: Execution,
    pub command_id: CommandId,
    pub command_sha256: String,
    pub outcome: ReceiptOutcome,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
pub enum ReceiptOutcome {
    Accepted { phase: ReceiptPhase },
    Rejected { code: String, message: String },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReceiptPhase {
    Admitted,
    Offered,
    Applied,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Event {
    pub fence: Fence,
    pub execution: Execution,
    /// Sequence is scoped to this execution, not to all sessions in the host.
    pub cursor: u64,
    pub observation: Observation,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Observation {
    Sdk {
        kind: SdkEventKind,
        native: NativeCorrelation,
        #[serde(deserialize_with = "crate::json::value")]
        payload: Value,
        failures: Vec<SdkFailure>,
    },
    DecisionRequested {
        request_id: RequestId,
        #[serde(
            default,
            deserialize_with = "present_string",
            skip_serializing_if = "Option::is_none"
        )]
        tool_use_id: Option<String>,
        kind: DecisionKind,
        #[serde(deserialize_with = "crate::json::value")]
        payload: Value,
    },
    /// The request whose `decision_requested` event has this cursor no longer waits: exactly once.
    DecisionSettled {
        request_id: RequestId,
        epoch: u64,
        outcome: DecisionOutcome,
    },
    ProcessExited {
        #[serde(deserialize_with = "required_nullable")]
        exit_code: Option<i32>,
        #[serde(deserialize_with = "required_nullable")]
        signal: Option<String>,
    },
    /// The host's own account of its session: whether a turn runs, how far the native process
    /// got, the inputs it holds, the last inputs it was handed, the decisions it waits on, and
    /// whether the provider said it is idle.
    HostState {
        turn_open: bool,
        native: NativeState,
        outstanding_inputs: Vec<String>,
        offered_inputs: Vec<String>,
        open_decisions: Vec<String>,
        idle: bool,
    },
}

/// The capability of a host that reports its state, and takes `report`.
pub const HOST_STATE: &str = "host_state";
/// How many inputs a host names in its state, and how many decisions.
pub const MAX_STATE_INPUTS: usize = 64;
pub const MAX_STATE_DECISIONS: usize = 32;

/// How far the host's native process got.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NativeState {
    Unstarted,
    Running,
    /// The provider's stream ended; the process may still be running.
    StreamEnded,
    Exited,
    /// The process never started.
    SpawnFailed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SdkEventKind {
    Initialized,
    Message,
    Result,
    Task,
    Status,
    Diagnostic,
    ControlResult,
    Unsupported,
}

/// The payload of a `control_result` observation: what a control that answers with data answered.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "control", rename_all = "snake_case", deny_unknown_fields)]
pub enum ControlResult {
    McpStatus {
        command_id: CommandId,
        servers: Vec<McpServer>,
    },
    /// The servers as Claude lists them after connecting `server` again, with why the
    /// reconnection failed when it did.
    McpReconnect {
        command_id: CommandId,
        server: String,
        #[serde(
            default,
            deserialize_with = "present_string",
            skip_serializing_if = "Option::is_none"
        )]
        error: Option<String>,
        servers: Vec<McpServer>,
    },
    McpAuthenticate {
        command_id: CommandId,
        server: String,
        sign_in: SignIn,
    },
    /// The servers as Claude lists them after forgetting its sign-in to `server`, with why it
    /// could not when it could not.
    McpClearAuth {
        command_id: CommandId,
        server: String,
        #[serde(
            default,
            deserialize_with = "present_string",
            skip_serializing_if = "Option::is_none"
        )]
        error: Option<String>,
        servers: Vec<McpServer>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct McpServer {
    pub name: String,
    /// Native status retained verbatim, including statuses this release does not know.
    pub status: String,
    #[serde(
        default,
        deserialize_with = "present_string",
        skip_serializing_if = "Option::is_none"
    )]
    pub error: Option<String>,
    /// Where it is configured (user, project, local, plugin, claudeai…), verbatim.
    #[serde(
        default,
        deserialize_with = "present_string",
        skip_serializing_if = "Option::is_none"
    )]
    pub source: Option<String>,
    /// How Claude reaches it (stdio, http, sse, sdk, claudeai-proxy…), verbatim.
    #[serde(
        default,
        deserialize_with = "present_string",
        skip_serializing_if = "Option::is_none"
    )]
    pub transport: Option<String>,
    /// A remote server's address, without credentials, query or fragment.
    #[serde(
        default,
        deserialize_with = "present_string",
        skip_serializing_if = "Option::is_none"
    )]
    pub url: Option<String>,
}

/// How a sign-in to an MCP server Claude opened goes on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "outcome", rename_all = "snake_case", deny_unknown_fields)]
pub enum SignIn {
    /// The user signs in at `url`. With `callback_port` the browser comes back to Claude's own
    /// listener at `http://localhost:<callback_port>/callback`, carrying `state`; without it the
    /// sign-in ends elsewhere (claude.ai) and Claude is told to connect again afterwards.
    Browser {
        url: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        callback_port: Option<u16>,
        #[serde(
            default,
            deserialize_with = "present_string",
            skip_serializing_if = "Option::is_none"
        )]
        state: Option<String>,
    },
    /// Claude needed nothing from the user: its stored sign-in still works.
    Connected {},
    Refused {
        error: String,
    },
}

impl McpServer {
    fn validate(&self) -> Result<(), Error> {
        text(&self.name, 256)?;
        text(&self.status, 256)?;
        for field in [&self.error, &self.source, &self.transport]
            .into_iter()
            .flatten()
        {
            text(field, 256)?;
        }
        if let Some(url) = &self.url {
            text(url, MAX_MCP_URL_BYTES)?;
            if url.contains(['?', '#', '@']) {
                return Err(Error::Invalid("MCP server address with credentials"));
            }
        }
        Ok(())
    }
}

fn servers(servers: &[McpServer]) -> Result<(), Error> {
    if servers.len() > MAX_MCP_SERVERS {
        return Err(Error::Invalid("too many MCP servers"));
    }
    servers.iter().try_for_each(McpServer::validate)
}

impl ControlResult {
    pub fn command_id(&self) -> &CommandId {
        match self {
            Self::McpStatus { command_id, .. }
            | Self::McpReconnect { command_id, .. }
            | Self::McpAuthenticate { command_id, .. }
            | Self::McpClearAuth { command_id, .. } => command_id,
        }
    }

    pub fn validate(&self) -> Result<(), Error> {
        text(&self.command_id().0, 256)?;
        match self {
            Self::McpStatus { servers: listed, .. } => servers(listed)?,
            Self::McpReconnect {
                server,
                error,
                servers: listed,
                ..
            }
            | Self::McpClearAuth {
                server,
                error,
                servers: listed,
                ..
            } => {
                text(server, 256)?;
                if let Some(error) = error {
                    text(error, 256)?;
                }
                servers(listed)?;
            }
            Self::McpAuthenticate {
                server, sign_in, ..
            } => {
                text(server, 256)?;
                match sign_in {
                    SignIn::Browser {
                        url,
                        callback_port,
                        state,
                    } => {
                        text(url, MAX_SIGN_IN_URL_BYTES)?;
                        if !url.starts_with("https://")
                            && !url.starts_with("http://localhost")
                            && !url.starts_with("http://127.0.0.1")
                        {
                            return Err(Error::Invalid("sign-in address"));
                        }
                        if *callback_port == Some(0) || callback_port.is_some() != state.is_some() {
                            return Err(Error::Invalid("sign-in callback"));
                        }
                        if let Some(state) = state {
                            text(state, 256)?;
                        }
                    }
                    SignIn::Connected {} => {}
                    SignIn::Refused { error } => text(error, 256)?,
                }
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DecisionKind {
    Permission,
    Question,
    Plan,
    Elicitation,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DecisionOutcome {
    /// An answer of the owner resolved Claude's request.
    Answered,
    /// Claude withdrew it, or the session ended or failed before an answer reached it: Claude was denied.
    Cancelled,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NativeCorrelation {
    #[serde(
        default,
        deserialize_with = "present_string",
        skip_serializing_if = "Option::is_none"
    )]
    pub message_id: Option<String>,
    #[serde(
        default,
        deserialize_with = "present_string",
        skip_serializing_if = "Option::is_none"
    )]
    pub turn_id: Option<String>,
    #[serde(
        default,
        deserialize_with = "present_string",
        skip_serializing_if = "Option::is_none"
    )]
    pub tool_use_id: Option<String>,
    #[serde(
        default,
        deserialize_with = "present_string",
        skip_serializing_if = "Option::is_none"
    )]
    pub parent_tool_use_id: Option<String>,
    #[serde(
        default,
        deserialize_with = "present_string",
        skip_serializing_if = "Option::is_none"
    )]
    pub task_id: Option<String>,
    #[serde(
        default,
        deserialize_with = "present_string",
        skip_serializing_if = "Option::is_none"
    )]
    pub run_id: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SdkFailure {
    pub surface: FailureSurface,
    /// Native code retained verbatim, including new codes this release does not know.
    pub code: String,
    #[serde(deserialize_with = "crate::json::value")]
    pub details: Value,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FailureSurface {
    Assistant,
    Startup,
    Result,
    Terminal,
    Exit,
    Hook,
    RateLimit,
    Settings,
    Mirror,
    Auth,
    Control,
    Iterator,
    Transport,
}

impl SdkFailure {
    pub fn is_known(&self) -> bool {
        known_codes(self.surface).contains(&self.code.as_str())
    }
}

/// Closed SDK error unions from the inspected 0.3.300 declarations. Open exception
/// surfaces use adapter codes, retaining the original exception in details.
pub fn known_codes(surface: FailureSurface) -> &'static [&'static str] {
    match surface {
        FailureSurface::Assistant => &[
            "authentication_failed",
            "oauth_org_not_allowed",
            "account_on_hold",
            "verification_required",
            "billing_error",
            "rate_limit",
            "overloaded",
            "invalid_request",
            "model_not_found",
            "server_error",
            "unknown",
            "max_output_tokens",
            "cloud_credential_error",
        ],
        FailureSurface::Startup => &[
            "org_pin_api_key_conflict",
            "provider_not_allowed",
            "org_verify_failed",
            "org_pin_mismatch",
            "managed_settings_invalid",
            "remote_settings_required_unavailable",
            "gateway_signin_required",
            "gateway_access_denied",
            "proxy_invalid",
            "temp_dir_unusable",
            "cwd_unavailable",
            "shell_tool_missing",
            "session_held_by_background",
            "worktree_resume_refused",
            "worktree_unverified",
            "cli_version_too_old",
            "bypass_root",
            "org_config_required_unavailable",
            "org_config_refused",
        ],
        FailureSurface::Result => &[
            "error_during_execution",
            "error_max_turns",
            "error_max_budget_usd",
            "error_max_structured_output_retries",
            "success_is_error",
        ],
        FailureSurface::Terminal => &[
            "blocking_limit",
            "rapid_refill_breaker",
            "prompt_too_long",
            "image_error",
            "model_error",
            "api_error",
            "malformed_tool_use_exhausted",
            "aborted_streaming",
            "aborted_tools",
            "stop_hook_prevented",
            "hook_stopped",
            "tool_deferred",
            "max_turns",
            "background_requested",
            "completed",
            "budget_exhausted",
            "structured_output_retry_exhausted",
            "tool_deferred_unavailable",
            "turn_setup_failed",
        ],
        FailureSurface::Exit => &["clear", "resume", "logout", "prompt_input_exit", "other"],
        FailureSurface::Hook => &["success", "error", "cancelled"],
        FailureSurface::RateLimit => &["allowed", "allowed_warning", "rejected"],
        FailureSurface::Settings => &["settings_parse_error", "permission_rules_error"],
        FailureSurface::Mirror => &["mirror_error"],
        FailureSurface::Auth => &["auth_status_error"],
        FailureSurface::Control => &["control_rejected", "callback_error", "aborted"],
        FailureSurface::Iterator => &["iterator_error", "eof_without_result"],
        FailureSurface::Transport => &[
            "malformed_sdk_message",
            "unknown_sdk_message",
            "truncated_sdk_message",
            "decision_too_large",
        ],
    }
}

impl Frame {
    pub fn new(body: Body) -> Self {
        Self {
            protocol_version: PROTOCOL_VERSION,
            body,
        }
    }
    pub fn validate(&self) -> Result<(), Error> {
        if self.protocol_version != PROTOCOL_VERSION {
            return Err(Error::UnsupportedVersion);
        }
        match &self.body {
            Body::Hello(hello) => hello.validate(),
            Body::Command(command) => command.validate(),
            Body::Receipt(receipt) => receipt.validate(),
            Body::Event(event) => event.validate(),
            Body::Challenge(challenge) => challenge.validate(),
            Body::Attach(attach) => attach.validate(),
            Body::Attached(attached) => attached.validate(),
            Body::Acknowledge(acknowledge) => acknowledge.validate(),
        }
    }
}

impl Challenge {
    pub fn validate(&self) -> Result<(), Error> {
        self.fence.validate()?;
        self.execution.validate()?;
        text(&self.host_instance_id, 256)?;
        digest(&self.nonce)?;
        digest(&self.executable_sha256)
    }
}
impl Attach {
    pub fn validate(&self) -> Result<(), Error> {
        self.validate_claim()?;
        digest(&self.proof)
    }

    pub(crate) fn validate_claim(&self) -> Result<(), Error> {
        self.fence.validate()?;
        self.execution.validate()?;
        text(&self.host_instance_id, 256)?;
        digest(&self.nonce)?;
        positive(self.owner_generation)?;
        text(&self.host_release, 256)?;
        digest(&self.host_sha256)?;
        digest(&self.executable_sha256)?;
        text(&self.sdk_version, 64)
    }
}
impl Attached {
    pub fn validate(&self) -> Result<(), Error> {
        self.fence.validate()?;
        self.execution.validate()?;
        text(&self.host_instance_id, 256)?;
        positive(self.owner_generation)?;
        digest(&self.proof)
    }
}
impl Acknowledge {
    pub fn validate(&self) -> Result<(), Error> {
        self.fence.validate()?;
        self.execution.validate()?;
        text(&self.host_instance_id, 256)?;
        positive(self.owner_generation)?;
        positive(self.cursor)
    }
}

impl Fence {
    pub fn validate(&self) -> Result<(), Error> {
        for field in [
            &self.profile_id,
            &self.account_id,
            &self.data_epoch.0,
            &self.host_id,
        ] {
            text(field, 256)?;
        }
        Ok(())
    }
}
impl Execution {
    pub fn validate(&self) -> Result<(), Error> {
        for field in self.segments().iter().take(self.segments().len() - 1) {
            text(field, 256)?;
        }
        positive(self.generation())
    }
    pub fn generation(&self) -> u64 {
        match self {
            Self::Task(task) => task.generation,
            Self::Orchestrator(batch) => batch.generation,
        }
    }
    /// The execution as the owner proofs bind it, in order; the generation comes last.
    pub fn segments(&self) -> Vec<String> {
        match self {
            Self::Task(task) => vec![
                task.task_id.0.clone(),
                task.agent_id.0.clone(),
                task.conversation_id.clone(),
                task.process_instance_id.clone(),
                task.generation.to_string(),
            ],
            Self::Orchestrator(batch) => vec![
                ORCHESTRATOR_LANE.into(),
                batch.run_id.clone(),
                batch.conversation_id.clone(),
                batch.generation.to_string(),
            ],
        }
    }
}
impl Command {
    pub fn validate(&self) -> Result<(), Error> {
        self.fence.validate()?;
        self.execution.validate()?;
        text(&self.command_id.0, 256)?;
        positive(self.deadline_ms)?;
        match &self.action {
            Action::Start {
                cwd,
                input_id: _,
                prompt,
            } => {
                text(cwd, 4096)?;
                if !cwd.starts_with('/') {
                    return Err(Error::Invalid("absolute cwd required"));
                }
                text(prompt, MAX_FRAME_BYTES)?;
            }
            Action::Offer {
                input_id: _,
                prompt,
            } => {
                text(prompt, MAX_FRAME_BYTES)?;
            }
            Action::Respond {
                request_id,
                epoch,
                kind,
                tool_use_id,
                decision,
                asked,
            } => {
                text(&request_id.0, 256)?;
                if serde_json::to_vec(asked).map_or(true, |bytes| bytes.len() > MAX_FRAME_BYTES) {
                    return Err(Error::Invalid("asked"));
                }
                positive(*epoch)?;
                tool_use(*kind, tool_use_id.as_deref())?;
                if !decision.answers(*kind) {
                    return Err(Error::Invalid("decision does not answer this kind"));
                }
                if let Decision::Deny { message } = decision {
                    text(message, MAX_FRAME_BYTES)?;
                }
            }
            Action::SetModel { model } => {
                text(model, MAX_MODEL_BYTES)?;
                if model.chars().any(char::is_control) || model.trim().is_empty() {
                    return Err(Error::Invalid("model"));
                }
            }
            Action::McpReconnect { server }
            | Action::McpAuthenticate { server }
            | Action::McpClearAuth { server } => {
                text(server, 256)?;
            }
            Action::Interrupt
            | Action::ForceStop
            | Action::Report
            | Action::Close
            | Action::SetPermissionMode { .. }
            | Action::McpStatus => {}
        }
        Ok(())
    }
}
impl Receipt {
    pub fn validate(&self) -> Result<(), Error> {
        self.fence.validate()?;
        self.execution.validate()?;
        text(&self.command_id.0, 256)?;
        digest(&self.command_sha256)?;
        if let ReceiptOutcome::Rejected { code, message } = &self.outcome {
            text(code, 256)?;
            text(message, MAX_FRAME_BYTES)?;
        }
        Ok(())
    }
}
impl Event {
    pub fn validate(&self) -> Result<(), Error> {
        self.fence.validate()?;
        self.execution.validate()?;
        positive(self.cursor)?;
        match &self.observation {
            Observation::Sdk {
                kind,
                native,
                payload,
                failures,
            } => {
                if !payload.is_object() {
                    return Err(Error::Invalid("SDK object required"));
                }
                if *kind == SdkEventKind::ControlResult {
                    ControlResult::deserialize(payload)
                        .map_err(|_| Error::Invalid("control result"))?
                        .validate()?;
                }
                for field in [
                    &native.message_id,
                    &native.turn_id,
                    &native.tool_use_id,
                    &native.parent_tool_use_id,
                    &native.task_id,
                    &native.run_id,
                ]
                .into_iter()
                .flatten()
                {
                    text(field, 256)?;
                }
                if failures.len() > 32 {
                    return Err(Error::Invalid("too many failures"));
                }
                for failure in failures {
                    text(&failure.code, 256)?;
                }
            }
            Observation::DecisionRequested {
                request_id,
                tool_use_id,
                kind,
                payload,
            } => {
                text(&request_id.0, 256)?;
                tool_use(*kind, tool_use_id.as_deref())?;
                if !payload.is_object() {
                    return Err(Error::Invalid("decision object required"));
                }
            }
            Observation::DecisionSettled {
                request_id, epoch, ..
            } => {
                text(&request_id.0, 256)?;
                positive(*epoch)?;
            }
            Observation::ProcessExited { signal, .. } => {
                if let Some(signal) = signal {
                    text(signal, 64)?;
                }
            }
            Observation::HostState { outstanding_inputs, offered_inputs, open_decisions, .. } => {
                if outstanding_inputs.len() > MAX_STATE_INPUTS || offered_inputs.len() > MAX_STATE_INPUTS || open_decisions.len() > MAX_STATE_DECISIONS {
                    return Err(Error::Invalid("host state"));
                }
                for id in outstanding_inputs.iter().chain(offered_inputs).chain(open_decisions) {
                    text(id, 256)?;
                }
            }
        }
        Ok(())
    }

    /// An unknown observation is preserved as evidence but cannot authorize effects.
    /// Even supported events still require domain validation after durable storage.
    pub fn validate_for_application(&self) -> Result<(), Error> {
        self.validate()?;
        if let Observation::Sdk { kind, failures, .. } = &self.observation
            && (*kind == SdkEventKind::Unsupported
                || failures.iter().any(|failure| !failure.is_known()))
        {
            return Err(Error::UnsupportedSdk);
        }
        Ok(())
    }
}

fn present_string<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<String>, D::Error> {
    String::deserialize(deserializer).map(Some)
}

fn present_object<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<serde_json::Map<String, Value>>, D::Error> {
    crate::json::object(deserializer).map(Some)
}

fn tool_use(kind: DecisionKind, tool_use_id: Option<&str>) -> Result<(), Error> {
    match (kind.has_tool_use(), tool_use_id) {
        (true, Some(id)) => text(id, 256),
        (false, None) => Ok(()),
        _ => Err(Error::Invalid("tool use does not match the decision kind")),
    }
}

fn required_nullable<'de, T: Deserialize<'de>, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<T>, D::Error> {
    Option::<T>::deserialize(deserializer)
}

fn text(value: &str, max: usize) -> Result<(), Error> {
    if value.is_empty() || value.len() > max || value.contains('\0') {
        return Err(Error::Invalid("string bound"));
    }
    Ok(())
}
fn positive(value: u64) -> Result<(), Error> {
    if value == 0 || value > MAX_SAFE_INTEGER {
        return Err(Error::Invalid("safe positive integer"));
    }
    Ok(())
}
fn digest(value: &str) -> Result<(), Error> {
    if value.len() != 64
        || !value
            .bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
    {
        return Err(Error::Invalid("SHA256"));
    }
    Ok(())
}
