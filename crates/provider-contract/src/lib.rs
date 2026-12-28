// implements: session-recovery/refused-launch
#![forbid(unsafe_code)]
//! Technical worker execution contract. Business decisions and dispatch authority stay in the application.
use alondra_foundation::{CommandId, ContinuationId, ExecutionStamp, InputId, TurnId, WorkId};
use std::collections::BTreeSet;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InvalidBinding;
fn text(value: &str) -> Result<(), InvalidBinding> {
    if value.trim().is_empty() || value.len() > 256 || value.contains('\0') {
        Err(InvalidBinding)
    } else {
        Ok(())
    }
}
fn number(value: u64) -> Result<(), InvalidBinding> {
    if value == 0 || value > alondra_foundation::MAX_REVISION {
        Err(InvalidBinding)
    } else {
        Ok(())
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Capability {
    OfferInput,
    Interrupt,
    BackgroundWork,
    /// A new native process resumes the session a host that ended left, from what the provider
    /// itself kept of it.
    ResumeAfterRestart,
    SetModel,
    SetPermissionMode,
    Compact,
    McpStatus,
    Decisions,
    McpReconnect,
    McpSignIn,
    /// Ends Claude's process when a turn stays open after it accepted the interrupt.
    ForceStop,
    /// Has Claude forget, and revoke, its stored sign-in to an MCP server.
    McpClearAuth,
    /// A session goes on under another account of the same provider: the provider keeps no history
    /// per account that the other account would miss.
    ResumeOnOtherAccount,
    /// The provider opens a turn by itself when work it left running in the background ends;
    /// without it, Alondra wakes the node with that work's end.
    WakesAfterBackgroundWork,
    /// The provider's host cancels an obsolete plan without starting another native turn.
    PlanSupersession,
}
/// How far a host's native process got, by the host's own account.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NativeProcess {
    #[default]
    Unstarted,
    Running,
    StreamEnded,
    Exited,
    SpawnFailed,
}

/// A host's own account of its session: whether a turn runs, how far its native process got, the
/// inputs it holds, the last inputs it was handed, the decisions it waits on, and whether the
/// provider said it is idle.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HostReport {
    pub turn_open: bool,
    pub native: NativeProcess,
    pub outstanding_inputs: BTreeSet<String>,
    pub offered_inputs: BTreeSet<String>,
    pub open_decisions: BTreeSet<String>,
    pub idle: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProviderBinding {
    id: String,
    driver: String,
    instance: String,
    configuration: String,
    configuration_revision: u64,
    capability_revision: u64,
    capabilities: BTreeSet<Capability>,
    credential: String,
    credential_generation: u64,
}
impl ProviderBinding {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        id: String,
        driver: String,
        instance: String,
        configuration: String,
        configuration_revision: u64,
        capability_revision: u64,
        capabilities: BTreeSet<Capability>,
        credential: String,
        credential_generation: u64,
    ) -> Result<Self, InvalidBinding> {
        for value in [&id, &driver, &instance, &configuration, &credential] {
            text(value)?;
        }
        for value in [
            configuration_revision,
            capability_revision,
            credential_generation,
        ] {
            number(value)?;
        }
        Ok(Self {
            id,
            driver,
            instance,
            configuration,
            configuration_revision,
            capability_revision,
            capabilities,
            credential,
            credential_generation,
        })
    }
    pub fn id(&self) -> &str {
        &self.id
    }
    pub fn driver(&self) -> &str {
        &self.driver
    }
    pub fn instance(&self) -> &str {
        &self.instance
    }
    pub fn configuration(&self) -> &str {
        &self.configuration
    }
    pub fn configuration_revision(&self) -> u64 {
        self.configuration_revision
    }
    pub fn capability_revision(&self) -> u64 {
        self.capability_revision
    }
    pub fn capabilities(&self) -> &BTreeSet<Capability> {
        &self.capabilities
    }
    pub fn credential(&self) -> &str {
        &self.credential
    }
    pub fn credential_generation(&self) -> u64 {
        self.credential_generation
    }
    pub fn permits(&self, capability: Capability) -> bool {
        self.capabilities.contains(&capability)
    }
}
/// A conversation's native session: Alondra's id of the conversation and the provider's own
/// reference to the session, which only the provider's adapter reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionRef {
    conversation: String,
    native: String,
}
impl SessionRef {
    pub fn new(conversation: impl Into<String>, native: impl Into<String>) -> Result<Self, InvalidBinding> {
        let (conversation, native) = (conversation.into(), native.into());
        text(&conversation)?;
        text(&native)?;
        Ok(Self { conversation, native })
    }
    pub fn conversation(&self) -> &str {
        &self.conversation
    }
    pub fn native(&self) -> &str {
        &self.native
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Placement {
    LocalDirectory(String),
    RemoteWorkspace(String),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Operation {
    Launch,
    Input,
}
/// Correlation data is not dispatch authority. The application privately owns the submitting adapter.
pub struct Invocation<'a> {
    pub binding: &'a ProviderBinding,
    pub execution: &'a ExecutionStamp,
    pub command: CommandId,
    pub input: &'a InputId,
    pub text: &'a str,
    pub operation: Operation,
    pub placement: Option<&'a Placement>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Handoff {
    Offered,
    RefusedBeforeOffer,
    Uncertain,
}

/// A definitive receipt an adapter verified against the exact command and its execution.
/// Reaching the provider proves neither consumption nor completion.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HandoffProof {
    command: Vec<u8>,
    receipt: Handoff,
    evidence: Vec<u8>,
}
impl HandoffProof {
    pub fn new(command: Vec<u8>, receipt: Handoff, evidence: Vec<u8>) -> Result<Self, AdapterError> {
        if command.is_empty() || command.len() > 1_048_576 || evidence.is_empty() || evidence.len() > 1_048_576
            || receipt == Handoff::Uncertain
        {
            return Err(AdapterError::InvalidObservation);
        }
        Ok(Self { command, receipt, evidence })
    }
    pub fn command(&self) -> &[u8] { &self.command }
    pub fn receipt(&self) -> Handoff { self.receipt }
    pub fn evidence(&self) -> &[u8] { &self.evidence }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Observation {
    Available,
    TurnStarted {
        input: InputId,
        turn: TurnId,
    },
    /// Work that outlived its turn woke Claude, which took up its `continuation` in a root turn of
    /// its own, with no input of Alondra's.
    TurnResumed {
        continuation: ContinuationId,
        turn: TurnId,
    },
    /// Claude opened a root turn by itself, with no input of Alondra's and no work that woke it:
    /// a message a subagent handed back after the last turn ended.
    TurnUnprompted {
        turn: TurnId,
    },
    /// Where an input of Alondra's is, as the provider itself confirmed it: the normalizer names
    /// the input from the provider's own evidence and never infers it. An input the provider did
    /// not accept never counts as sent.
    Input {
        input: InputId,
        stage: InputStage,
    },
    WorkStarted {
        turn: TurnId,
        work: WorkId,
    },
    WorkEnded {
        work: WorkId,
        continuation: ContinuationId,
    },
    /// The root turn that started the work is still open when it ends: that same turn goes on with
    /// the work's continuation, so no later turn waits for it.
    ContinuationConsumed {
        continuation: ContinuationId,
    },
    /// Live native work needs a model follow-up through the domain's durable input queue.
    ContinuationRequested { work: WorkId, activation: String, text: String },
    /// The root turn ended, and how: the one end of every turn, completed, failed or stopped,
    /// which says whether the native session takes another input.
    TurnEnded {
        turn: TurnId,
        outcome: TurnOutcome,
        disposition: TurnDisposition,
    },
    /// The provider said, as a whole, what runs now: no root turn when `idle`, and of its work
    /// only `live`. Whatever the task's record holds beyond that ended, though the facts that
    /// would have said so were lost or never sent.
    Reconciled {
        idle: bool,
        live: BTreeSet<WorkId>,
    },
    /// The model answered the root turn: the API and the account Claude Code uses work.
    ModelAnswered,
    TransportLost,
    ResourceReleased,
    /// The provider ended a turn in a way the normalizer could not read: the lifecycle decides
    /// whether its own record still holds that turn open.
    UnreadTurnEnd,
    /// The host's own account of its session.
    HostState(HostReport),
    /// Claude asks for a decision. `epoch` is the host's journal cursor of the request, unique in
    /// its execution; `tool_use` names the tool call it is about, absent for an MCP server's
    /// request for input; `payload` is the request exactly as the host persisted it.
    Asked {
        request: String,
        epoch: u64,
        kind: DecisionKind,
        response: DecisionResponse,
        tool_use: Option<String>,
        payload: Vec<u8>,
    },
    /// Claude Code made or entered the git worktree at `path`: with EnterWorktree, or for a
    /// subagent (`subagent`) launched with an isolated worktree that it kept.
    WorktreeMade {
        path: String,
        branch: Option<String>,
        subagent: bool,
    },
    /// A subagent with an isolated worktree went on in the background: Claude Code names its
    /// worktree `agent-<agent>` in the repository's `.claude/worktrees`.
    SubagentWorktree {
        agent: String,
    },
    /// A successful `gh pr close` needs a fresh read from GitHub, regardless of its output.
    PullRequestsChanged,
    /// The request at `epoch` is over: `answered` when a decision resolved it, otherwise it was
    /// aborted, closed or its decision could not be delivered. `continued` when the root turn that
    /// asked is still open, so an answered request lets that same turn go on.
    DecisionSettled {
        epoch: u64,
        answered: bool,
        continued: bool,
    },
    /// The MCP servers Claude listed and how each is: as each prompt starts, or as a control of
    /// Alondra's answered.
    McpServers {
        servers: Vec<McpServerReport>,
    },
    /// How the sign-in Claude opened to `server` goes on.
    McpSignIn {
        server: String,
        sign_in: McpSignInReport,
    },
    /// A call to an MCP server's tool failed: how its server is may have changed.
    McpToolFailed,
    /// What the provider said of its account's usage: about the account of the binding that
    /// produced the observation.
    Usage(UsageReport),
}
/// Which window of the account's usage limits a reading is about: the provider's short session
/// window, its week, or another it names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UsageWindowKind {
    Session,
    Weekly,
    Other(String),
}
/// One usage window as the provider reported it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UsageWindow {
    pub kind: UsageWindowKind,
    /// The share used, in ten-thousandths: 0 is none and 10 000 all of it.
    pub used: u16,
    /// When the window resets, in Unix milliseconds.
    pub resets_at: Option<i64>,
    /// The provider refused work because this window ran out.
    pub exhausted: bool,
}
/// Some of the account's windows and, when the provider said it, the account's plan.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UsageReport {
    pub windows: Vec<UsageWindow>,
    pub plan: Option<String>,
}
/// An MCP server as the provider reported it; its status verbatim.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct McpServerReport {
    pub name: String,
    pub status: String,
    pub error: Option<String>,
    pub source: Option<String>,
    pub transport: Option<String>,
    /// A remote server's address, without credentials, query or fragment.
    pub url: Option<String>,
    /// Whose it is, where the provider found it and how the user connects it.
    pub traits: alondra_foundation::McpTraits,
}
/// How a sign-in Claude opened goes on: where the user signs in, and the port and state of
/// Claude's own listener the browser comes back to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum McpSignInReport {
    Browser {
        url: String,
        callback_port: Option<u16>,
        state: Option<String>,
    },
    Connected,
    Refused {
        error: String,
    },
}
/// What Claude asks a decision about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum DecisionKind {
    Permission,
    Question,
    Plan,
    Elicitation,
}
/// How an input of Alondra's goes, as its provider confirms it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum InputStage {
    /// The provider has it and will read it.
    Accepted,
    /// The provider took it into a turn.
    Started,
    /// The provider had it and finished or cancelled it without reading it, or answered it with
    /// a result that never delivered it.
    Discarded,
    /// The provider refused it before it ever had it.
    Refused,
}
/// Whether an open decision outlives the native process that asked it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum DecisionResponse {
    /// Answered to the process that asked, while it lives; a session resumed after it asks again
    /// if it still needs to.
    #[default]
    Live,
    /// Its answer reaches a resumed session as a message: the decision survives its process.
    Message,
    /// Gone with the process that asked, and a resumed session does not ask it again.
    NotResumable,
}
/// Whether the native session takes another input after its turn ended.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TurnDisposition {
    #[default]
    Reusable,
    /// The session the turn ran in can take no other input: its process or the session itself
    /// ended with the turn. Nothing of the turn stays open.
    Broken,
}
/// How a root turn ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TurnOutcome {
    Completed,
    /// Stopped as interrupted. Alondra may have asked for it; the domain knows whether it did.
    Interrupted,
    /// Interrupted after the provider's own approval reviewer refused these actions and stopped
    /// the turn by itself.
    ReviewerStopped { denied: Vec<String> },
    /// The provider gave up on a failure that passes, such as an overloaded server or a dropped
    /// connection: `code` names it.
    Transient { code: String },
    /// A Claude API error ended it, past Claude Code's own retries.
    ApiFailed(ApiFailure),
    /// Claude Code ended it as failed with `code`, such as `error_max_turns`, known or not.
    Failed { code: String },
}
/// The Claude API error a root turn ended with, as Claude Code reports it after its own retries.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ApiFailure {
    /// Claude Code's error category, such as `authentication_failed` or `rate_limit`.
    pub error: String,
    /// The HTTP status of the failed request, when one was answered.
    pub status: Option<u16>,
    /// When a rejected usage limit resets, in Unix seconds.
    pub resets_at: Option<u64>,
    /// Claude Code's finer code for the error, such as `connection_failed` or `usage_limit_reached`.
    pub detail: Option<String>,
    /// What Claude Code wrote of the error, for the user to read: never decided on.
    pub said: Option<String>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OrderedObservation {
    pub owner_generation: u64,
    pub execution: ExecutionStamp,
    pub cursor: u64,
    pub evidence: Vec<u8>,
}
#[derive(Debug)]
pub struct PreparedCommand {
    bytes: Vec<u8>,
}
impl PreparedCommand {
    pub fn new(bytes: Vec<u8>) -> Result<Self, AdapterError> {
        if bytes.is_empty() || bytes.len() > 1_048_576 {
            return Err(AdapterError::Protocol("command capacity".into()));
        }
        Ok(Self { bytes })
    }
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
}
/// Why Alondra refused to start a host before any process ran: what it hands the host, its
/// startup data, fails a check that every launch with the same session fails again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LaunchRefusal {
    StartupDataEmpty,
    /// The startup data exceeds the 256 KiB the daemon and the host accept.
    StartupDataTooLarge,
}
impl LaunchRefusal {
    /// The error a launch fails with: its kind is `PermissionDenied`, and the refusal is its inner
    /// error, which `of` reads back.
    pub fn error(self) -> std::io::Error {
        std::io::Error::new(std::io::ErrorKind::PermissionDenied, self)
    }
    /// The refusal `error` carries, when a launch failed for its startup data.
    pub fn of(error: &std::io::Error) -> Option<Self> {
        error.get_ref()?.downcast_ref::<Self>().copied()
    }
}
impl std::fmt::Display for LaunchRefusal {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::StartupDataEmpty => "its startup data is empty",
            Self::StartupDataTooLarge => "its startup data exceeds 256 KiB",
        })
    }
}
impl std::error::Error for LaunchRefusal {}
#[derive(Debug)]
pub enum AdapterError {
    Disconnected,
    /// The host could not be reached, and why: a launch, a connection or a handshake that failed.
    Unreachable(String),
    /// Alondra refused to launch the host before its process started, for a cause that repeats.
    LaunchRefused(LaunchRefusal),
    InvalidObservation,
    Unsupported,
    /// The observation names an input Alondra never handed over: the native process's own.
    UnknownInput,
    Storage(String),
    Protocol(String),
}
impl std::fmt::Display for AdapterError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unreachable(cause) => write!(formatter, "the host could not be reached: {cause}"),
            Self::LaunchRefused(cause) => write!(formatter, "the host was not launched: {cause}"),
            other => write!(formatter, "{other:?}"),
        }
    }
}
/// Production implementations keep their endpoint and launch/ownership credentials private.
pub trait Adapter {
    type NativeInput;
    fn binding(&self) -> &ProviderBinding;
    fn prepare(
        &mut self,
        invocation: Invocation<'_>,
        native: Self::NativeInput,
    ) -> Result<PreparedCommand, AdapterError>;
    fn submit(
        &mut self,
        invocation: Invocation<'_>,
        command: &PreparedCommand,
    ) -> Result<Handoff, AdapterError>;
    fn next(&mut self) -> Result<Option<OrderedObservation>, AdapterError>;
    fn acknowledge(&mut self, execution: &ExecutionStamp, cursor: u64) -> Result<(), AdapterError>;
}

/// Whether `agent` can be the id of a subagent a provider names an isolated worktree after: one
/// path segment of letters, digits, `-` and `_`.
pub fn subagent_id(agent: &str) -> bool {
    (1..=64).contains(&agent.len()) && agent.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// A worktree a provider made for a session of a task's conversations, as for an isolated
/// subagent, which may be gone since.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct SessionWorktree {
    pub path: std::path::PathBuf,
    pub branch: Option<String>,
}

/// What Alondra keeps of a task's conversations: the agent its node runs as, if any, and each
/// conversation's record as its provider wrote it, oldest first.
pub struct Conversations<'a> {
    pub agent: Option<&'a str>,
    pub records: &'a [Vec<u8>],
}

/// What a host event says about the size of the root conversation and the prompt cache its last
/// request wrote, as the live view measures it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ContextEvent {
    /// The native sends the model the next request of the root conversation: a tool's result goes
    /// back to it.
    Requested,
    /// `model` answered a request of the root conversation `tokens` long; `cache` is how long
    /// the prompt cache that request wrote lasts, unknown when it wrote none, and `cached` what it
    /// wrote to and read from that cache.
    Answered { tokens: u64, cache: Option<std::time::Duration>, model: Option<String>, cached: Cached },
    /// A turn ended, and the native said the context window of each model it used in it.
    Windows(Vec<(String, u64)>),
    /// The native compacted the conversation: what was measured before no longer holds.
    Compacted,
}

/// The tokens a request wrote to the prompt cache, by how long they last, and read from it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cached {
    pub written_1h: u64,
    pub written_5m: u64,
    pub read: u64,
}

/// What a provider's checkpoint says the live view of an adopted session follows: its root thread,
/// the turn it is on, the model that answers it and the folder it works in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LiveScope {
    pub thread: String,
    pub turn: Option<String>,
    pub model: Option<String>,
    pub model_turn: Option<String>,
    pub rerouted_turn: Option<String>,
    pub cwd: Option<String>,
}

/// The worktrees a provider noted the sessions of a task's conversations made. Each provider reads
/// only what it keeps: a record another provider wrote names nothing to it.
pub trait SessionWorktrees: Send + Sync {
    fn made_by(&self, conversations: &Conversations<'_>) -> Vec<SessionWorktree>;
    /// Takes the files the provider keeps of the conversations by the folder they ran in, `from`, to
    /// where it keeps those of `to`: their worktree moves there.
    fn follow(&self, _conversations: &Conversations<'_>, _from: &std::path::Path, _to: &std::path::Path) -> Result<(), String> {
        Ok(())
    }
}

/// Whether a shell command line runs `gh pr close`, also inside `sh -c '...'`. It only says that
/// the task's registered pull requests deserve a fresh read from GitHub: no pull request is ever
/// taken from a command's text or output.
pub fn runs_gh_pr_close(command: &str) -> bool {
    let words: Vec<&str> = command.split(|c: char| c.is_whitespace() || "'\"`()".contains(c)).filter(|word| !word.is_empty()).collect();
    words.iter().enumerate().filter(|(_, word)| **word == "gh").any(|(at, _)| {
        let call: Vec<&str> = words[at + 1..].iter().copied().take_while(|word| !word.contains([';', '|', '&'])).collect();
        call.windows(2).any(|pair| pair == ["pr", "close"])
    })
}

#[cfg(test)]
mod pull_request_tests {
    use super::*;

    #[test]
    fn closing_a_pr_is_detected_independently_of_its_output() {
        for command in ["gh pr close 65", "gh --repo acme/app pr close 65", "bash -lc 'gh pr close https://github.com/acme/app/pull/65'", "cd ../site && gh pr close 14 > close.log"] {
            assert!(runs_gh_pr_close(command), "{command}");
        }
        for command in ["gh pr view 65", "gh issue close 65", "gh pr create --title close", "gh pr list; echo pr close"] {
            assert!(!runs_gh_pr_close(command), "{command}");
        }
    }
}

/// How a turn ends when its provider went idle and no result of it ever came.
pub const ENDED_WITHOUT_RESULT: &str = "ended_without_result";

/// The code a turn interrupted at Alondra's request ends with, for the domain.
pub const INTERRUPTED: &str = "interrupted";

/// The notification of `work`, which ended with no word of its own: the provider's whole list of
/// what runs no longer named it.
pub fn reconciled_continuation(work: &WorkId) -> ContinuationId {
    let provider = ["codex", "antigravity"].into_iter().find(|provider| work.as_str().strip_prefix(provider).is_some_and(|rest| rest.starts_with(':'))).unwrap_or("claude");
    ContinuationId::new(format!("{provider}-reconciled:{}", work.as_str())).expect("a work id prefixed stays a valid continuation id")
}
