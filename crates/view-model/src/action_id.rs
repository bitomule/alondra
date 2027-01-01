use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verb {
    Ans,
    Read,
    Accept,
    Changes,
    Merge,
    Cancel,
    Reopen,
    ClearCompleted,
    Withdraw,
    Clarify,
    Ctx,
    Reply,
    AskPr,
    Conflicts,
    Msg,
    /// Keep a message on the task named as the subject, even before it has a node.
    TaskMsg,
    Relaunch,
    Close,
    Interrupt,
    OrchRetry,
    OrchAck,
    OrchStop,
    SchedRun,
    SchedToggle,
    SchedDelete,
    SchedSave,
    NewRequest,
    NewRequestSelection,
    ScheduleSelection,
    /// Close the delivered PR on GitHub without merging it, and cancel its task.
    CloseUnmerged,
    /// Take a pull request Alondra cannot check out of Alondra, without closing or merging it.
    DetachPr,
    /// Take back an answer to one of the questions asked together with this one.
    Retake,
    /// Pause a working node, or take a queued task out of the queue.
    Pause,
    /// Resume a paused node or task as soon as the limit has a slot for it.
    Resume,
    /// Set how many nodes work at once on this Mac: `auto` or a number, as `option_id`.
    SetLimit,
    /// Set a task's priority: `high`, `normal` or `low`, as `option_id`.
    SetPriority,
    /// Remove a rule «allow always» added to a repo's local settings on this Mac.
    RemoveRule,
    /// Take back what the user allowed in a task from one of its permission cards, named in extra.
    RevokeGrant,
    /// End Claude's process for a node whose turn stayed open after Claude accepted its interrupt.
    ForceStop,
    /// Have Claude forget, and revoke, its sign-in to an MCP server, named by its target.
    McpSignOut,
    /// Check the MCP servers of a project no node runs in, named by its target.
    McpCheck,
    /// Delete an MCP server from the agent's settings, named by its target, and for one of a
    /// project's own by the project's after a dot.
    McpRemove,
    ModelsCheck,
    ModelsAutomatic,
    /// Update the program named as the subject: `claude`, `codex` or `antigravity`.
    ProgramUpdate,
    /// Cancel the update of that program while it has not begun.
    ProgramCancel,
    ProgramsCheck,
    /// Turn the programs' automatic mode `on` or `off`, as `option_id`.
    ProgramsAutomatic,
    /// Turn an account on or off, take it away, or move it in the order, named by its id.
    AccountEnable,
    AccountDisable,
    AccountRemove,
    AccountUp,
    AccountDown,
    /// Set an account's weight: a number, or `auto` for its plan's, as `option_id`.
    AccountWeight,
    /// Set how new work is spread over the accounts: `margin` or `chain`, as `option_id`.
    AccountPolicy,
    /// Set how this Mac merges PRs: `squash`, `merge` or `rebase`, as `option_id`.
    SetMergeMethod,
    /// Set how nodes bring their PR's base into their branch: `rebase` or `merge`, as `option_id`.
    SetBranchUpdate,
    /// Whether a node whose account reaches its limit goes on with another: `on` or `off`, as
    /// `option_id`.
    AccountMoves,
    AccountRename,
    AccountOrder,
    /// Codex device sign-in from older daemons: still read, always refused.
    AccountLogin,
    AccountLoginCancel,
    AccountCheck,
    AccountModels,
    ModelProfile,
    TaskSelection,
    MoveTask,
    /// Use a provider, named as the subject, through its own sign-in on the Mac. It never signs in.
    ProviderConnect,
    /// Add an account to the provider named as the subject, with the name given as text.
    AccountAdd,
    /// Set the key of the account named as the subject (its provider as `extra`) to the text, or
    /// clear it with the option `clear`. The key goes to the account's file, never to the domain.
    AccountCredential,
    /// Edit the specs a task proposes with its plan, named as the subject: `extra` says which
    /// spec, scenario or decision and how, the revision is the proposal's.
    SpecEdit,
    /// Change the user's edit of the specs of the task named as the subject, or apply it: `extra`
    /// says how, the revision is the edit's version, 0 when there is none.
    SpecText,
    /// Discard the user's edit of the specs of the task named as the subject.
    SpecDiscard,
    /// Ask the agent for a change on an element of the plan or delivery named as the subject, or
    /// edit, remove or send the changes waiting: `extra` says which.
    RequestedChange,
    /// Press a button the agent offers with its delivery, named in extra.
    AgentAction,
}
impl Verb {
    pub const ALL: [Self; 75] = [
        Self::Ans,
        Self::Read,
        Self::Accept,
        Self::Changes,
        Self::Merge,
        Self::Cancel,
        Self::Reopen,
        Self::ClearCompleted,
        Self::Withdraw,
        Self::Clarify,
        Self::Ctx,
        Self::Reply,
        Self::AskPr,
        Self::Conflicts,
        Self::Msg,
        Self::TaskMsg,
        Self::Relaunch,
        Self::Close,
        Self::Interrupt,
        Self::OrchRetry,
        Self::OrchAck,
        Self::OrchStop,
        Self::SchedRun,
        Self::SchedToggle,
        Self::SchedDelete,
        Self::SchedSave,
        Self::NewRequest,
        Self::NewRequestSelection,
        Self::ScheduleSelection,
        Self::CloseUnmerged,
        Self::DetachPr,
        Self::Retake,
        Self::Pause,
        Self::Resume,
        Self::SetLimit,
        Self::SetPriority,
        Self::RemoveRule,
        Self::RevokeGrant,
        Self::ForceStop,
        Self::McpSignOut,
        Self::McpCheck,
        Self::McpRemove,
        Self::ModelsCheck,
        Self::ModelsAutomatic,
        Self::ProgramUpdate,
        Self::ProgramCancel,
        Self::ProgramsCheck,
        Self::ProgramsAutomatic,
        Self::SetMergeMethod,
        Self::SetBranchUpdate,
        Self::AccountEnable,
        Self::AccountDisable,
        Self::AccountRemove,
        Self::AccountUp,
        Self::AccountDown,
        Self::AccountWeight,
        Self::AccountPolicy,
        Self::AccountMoves,
        Self::AccountRename,
        Self::AccountOrder,
        Self::AccountLogin,
        Self::AccountLoginCancel,
        Self::AccountCheck,
        Self::AccountModels,
        Self::ModelProfile,
        Self::TaskSelection,
        Self::MoveTask,
        Self::ProviderConnect,
        Self::AccountAdd,
        Self::AccountCredential,
        Self::SpecEdit,
        Self::SpecText,
        Self::SpecDiscard,
        Self::RequestedChange,
        Self::AgentAction,
    ];
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ans => "ans",
            Self::Read => "read",
            Self::Accept => "accept",
            Self::Changes => "changes",
            Self::Merge => "merge",
            Self::Cancel => "cancel",
            Self::Reopen => "reopen",
            Self::ClearCompleted => "clear_completed",
            Self::Withdraw => "withdraw",
            Self::Clarify => "clarify",
            Self::Ctx => "ctx",
            Self::Reply => "reply",
            Self::AskPr => "ask_pr",
            Self::Conflicts => "conflicts",
            Self::Msg => "msg",
            Self::TaskMsg => "task_msg",
            Self::Relaunch => "relaunch",
            Self::Close => "close",
            Self::Interrupt => "interrupt",
            Self::OrchRetry => "orch_retry",
            Self::OrchAck => "orch_ack",
            Self::OrchStop => "orch_stop",
            Self::SchedRun => "sched_run",
            Self::SchedToggle => "sched_toggle",
            Self::SchedDelete => "sched_delete",
            Self::SchedSave => "sched_save",
            Self::NewRequest => "new_request",
            Self::NewRequestSelection => "new_request_selection",
            Self::ScheduleSelection => "schedule_selection",
            Self::CloseUnmerged => "close_unmerged",
            Self::DetachPr => "detach_pr",
            Self::Retake => "retake",
            Self::Pause => "pause",
            Self::Resume => "resume",
            Self::SetLimit => "set_limit",
            Self::SetPriority => "set_priority",
            Self::RemoveRule => "remove_rule",
            Self::RevokeGrant => "revoke_grant",
            Self::ForceStop => "force_stop",
            Self::McpSignOut => "mcp_sign_out",
            Self::McpCheck => "mcp_check",
            Self::McpRemove => "mcp_remove",
            Self::ModelsCheck => "models_check",
            Self::ModelsAutomatic => "models_automatic",
            Self::ProgramUpdate => "program_update",
            Self::ProgramCancel => "program_cancel",
            Self::ProgramsCheck => "programs_check",
            Self::ProgramsAutomatic => "programs_automatic",
            Self::SetMergeMethod => "set_merge_method",
            Self::SetBranchUpdate => "set_branch_update",
            Self::AccountEnable => "account_enable",
            Self::AccountDisable => "account_disable",
            Self::AccountRemove => "account_remove",
            Self::AccountUp => "account_up",
            Self::AccountDown => "account_down",
            Self::AccountWeight => "account_weight",
            Self::AccountPolicy => "account_policy",
            Self::AccountMoves => "account_moves",
            Self::AccountRename => "account_rename",
            Self::AccountOrder => "account_order",
            Self::AccountLogin => "account_login",
            Self::AccountLoginCancel => "account_login_cancel",
            Self::AccountCheck => "account_check",
            Self::AccountModels => "account_models",
            Self::ModelProfile => "model_profile",
            Self::TaskSelection => "task_selection",
            Self::MoveTask => "move_task",
            Self::ProviderConnect => "provider_connect",
            Self::AccountAdd => "account_add",
            Self::AccountCredential => "account_credential",
            Self::SpecEdit => "spec_edit",
            Self::SpecText => "spec_text",
            Self::SpecDiscard => "spec_discard",
            Self::RequestedChange => "requested_change",
            Self::AgentAction => "agent_action",
        }
    }
    fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|verb| verb.as_str() == value)
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActionId {
    pub verb: Verb,
    pub subject: String,
    pub revision: u64,
    pub extra: Option<String>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActionIdError {
    Invalid,
    TooLong,
}
impl ActionId {
    pub fn new(
        verb: Verb,
        subject: impl Into<String>,
        revision: u64,
        extra: Option<String>,
    ) -> Result<Self, ActionIdError> {
        let id = Self {
            verb,
            subject: subject.into(),
            revision,
            extra,
        };
        id.validate()?;
        Ok(id)
    }
    pub fn parse(value: &str) -> Result<Self, ActionIdError> {
        if value.len() > 320 {
            return Err(ActionIdError::TooLong);
        }
        let (verb, tail) = value.split_once(':').ok_or(ActionIdError::Invalid)?;
        let (subject, revision_extra) = tail.split_once('@').ok_or(ActionIdError::Invalid)?;
        let (revision, extra) = match revision_extra.split_once('~') {
            Some((revision, extra)) => (revision, Some(extra.to_owned())),
            None => (revision_extra, None),
        };
        if revision.is_empty() || !revision.bytes().all(|b| b.is_ascii_digit()) {
            return Err(ActionIdError::Invalid);
        }
        let revision = revision.parse().map_err(|_| ActionIdError::Invalid)?;
        Self::new(
            Verb::parse(verb).ok_or(ActionIdError::Invalid)?,
            subject,
            revision,
            extra,
        )
    }
    fn validate(&self) -> Result<(), ActionIdError> {
        if self.to_string().len() > 320 {
            return Err(ActionIdError::TooLong);
        }
        let valid = |s: &str| {
            !s.is_empty()
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        };
        let orchestrator_action = self.subject == "orchestrator"
            && matches!(self.verb, Verb::OrchRetry | Verb::OrchAck | Verb::OrchStop);
        if self.subject != "view" && !orchestrator_action && !alondra_core::id::valid(&self.subject) {
            return Err(ActionIdError::Invalid);
        }
        if self.extra.as_deref().is_some_and(|extra| !valid(extra)) {
            return Err(ActionIdError::Invalid);
        }
        Ok(())
    }
}
impl fmt::Display for ActionId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}:{}@{}",
            self.verb.as_str(),
            self.subject,
            self.revision
        )?;
        if let Some(extra) = &self.extra {
            write!(f, "~{extra}")?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn real_subjects_round_trip_and_unsafe_delimiters_fail() {
        for subject in ["hf-weekly-2026-09-30", "a98d034b-249e-4487-a89b-57de38c26372",
            "github.com/bitomule/alondra#154"] {
            let id = ActionId::new(Verb::Msg, subject, 117, None).unwrap();
            assert_eq!(ActionId::parse(&id.to_string()).unwrap(), id);
        }
        for subject in ["../secret", "github.com/../repo#154", "a@12", "a~b", "a:b"] {
            assert!(ActionId::new(Verb::Msg, subject, 117, None).is_err());
        }
    }
}

/// The option id that carries why the user asks a card's author to say it again.
pub fn clarification_name(reason: alondra_domain_model::ClarificationReason) -> &'static str {
    use alondra_domain_model::ClarificationReason::*;
    match reason {
        Unclear => "unclear",
        Contradicts => "contradicts",
        MissingContext => "missing_context",
    }
}
pub fn clarification_reason(name: &str) -> Option<alondra_domain_model::ClarificationReason> {
    use alondra_domain_model::ClarificationReason::*;
    match name {
        "unclear" => Some(Unclear),
        "contradicts" => Some(Contradicts),
        "missing_context" => Some(MissingContext),
        _ => None,
    }
}

/// The `extra` of the button that approves the plan a result proposes. Its bytes stay those of
/// the button that preceded it, so a card an app still shows from before keeps working.
pub const APPROVE_PLAN: &str = "implement";
/// The `extra` of «Only archive», which apps may still send from a card they show from before.
pub const ARCHIVE_PLAN: &str = "archive";

/// Opens the `extra` of a merge the user confirms while a message of theirs is unanswered.
pub const MERGE_ANYWAY: &str = "anyway_";

/// What an accept action's `extra` chooses for a result's proposed plan.
pub fn plan_choice(extra: &str) -> Option<alondra_domain_model::PlanChoice> {
    match extra {
        APPROVE_PLAN => Some(alondra_domain_model::PlanChoice::Implement),
        ARCHIVE_PLAN => Some(alondra_domain_model::PlanChoice::Archive),
        _ => None,
    }
}
