//! How the card of a decision Claude asks for is built, which the journal does not know.
use alondra_domain_model::{DecisionPrompt, Hold, McpServerOrigin};
use alondra_provider_contract::DecisionKind;
use serde_json::Value;
use std::path::Path;

/// What the domain is told of a decision Claude asks for through a task's SDK execution: the call
/// it is about and the card the user would answer, built exactly as a held hook's card.
pub struct SdkDecision {
    pub hold: Hold,
    pub tool: Option<String>,
    pub input: Value,
    pub mcp_server: Option<McpServerOrigin>,
    pub prompt: DecisionPrompt,
}

/// A decision Claude asks for, as its card is built from it.
pub struct DecisionAsked<'a> {
    pub task_title: &'a str,
    pub kind: DecisionKind,
    pub payload: &'a Value,
    pub worktree: Option<&'a str>,
    pub worktrees: &'a [String],
    pub exclusive: &'a [String],
    pub home: &'a Path,
}

/// How the card of a decision Claude asks for is built, which the store does not know. `worktrees`
/// are the task's open worktrees; `exclusive` those of them no other task has open or keeps.
pub trait SdkDecisions: Send + Sync {
    fn decide(&self, asked: DecisionAsked<'_>) -> SdkDecision;
}
