//! The rules of the commands the user is offered as buttons, judged on the state before the
//! command and without changing it. A screen asks them to know whether to show a button; `apply`
//! asks the same ones before it changes anything, so the two never disagree.
use super::*;

/// What a message about a delivery carries.
#[derive(Clone, Copy)]
pub struct SentFeedback<'a> {
    pub targets: &'a [DeliveryTarget],
    pub body: &'a str,
    pub attachments: &'a [AttachmentRef],
    pub instruction: Instruction,
    pub merge_failure: Option<&'a MergeFailure>,
}

/// The merge of one presented PR head someone asks Alondra for.
#[derive(Clone, Copy)]
pub struct MergeRequest<'a> {
    pub authorization_id: &'a AuthorizationId,
    pub presentation_id: &'a InteractionId,
    pub pr_id: &'a PrId,
    pub expected_head: &'a str,
    pub method: MergeMethod,
    pub despite_pending_message: bool,
}

impl DomainState {
    /// Whether the command would be refused, and why, without copying or changing the state:
    /// the envelope's checks, then the command's own rules. Only the commands a screen offers as
    /// buttons have them; any other command is judged only when it is applied.
    pub fn guard(&self, actor: &Actor, envelope: &CommandEnvelope) -> Result<()> {
        self.guard_given(actor, envelope, self)
    }

    /// The same rules, reading what holds a delivery back from `holds`.
    pub fn guard_given(&self, actor: &Actor, envelope: &CommandEnvelope, holds: &dyn Holds) -> Result<()> {
        self.admit(actor, envelope)?;
        self.refuse_untracked_prs(&envelope.command)?;
        match &envelope.command {
            Command::SnoozeCard { interaction_id, until, now } => self.snooze_guard(actor, interaction_id, *until, *now, holds),
            Command::UnsnoozeCard { interaction_id } => self.unsnooze_guard(actor, interaction_id),
            Command::ResurfaceDueCards { .. } => system(actor),
            Command::SubmitFeedback { attachments, presentation_id, targets, body, instruction, merge_failure } => {
                let sent = SentFeedback { targets, body, attachments, instruction: *instruction, merge_failure: merge_failure.as_ref() };
                self.feedback_guard(actor, presentation_id, sent).map(drop)
            }
            Command::AcceptDelivery { presentation_id, targets } => {
                self.accept_delivery_guard(actor, presentation_id, targets, holds).map(drop)
            }
            Command::DecideProposedPlan { presentation_id, targets, choice } => {
                self.decide_plan_guard(actor, presentation_id, targets, *choice, holds).map(drop)
            }
            Command::AuthorizeMerge { authorization_id, presentation_id, pr_id, expected_head, method, despite_pending_message } => {
                let request = MergeRequest { authorization_id, presentation_id, pr_id, expected_head, method: *method,
                    despite_pending_message: *despite_pending_message };
                self.merge_guard(actor, request, holds).map(drop)
            }
            Command::CancelTask { task_id, .. } => self.cancel_guard(actor, task_id),
            Command::SettleStall { case_id, task_id, outcome } => self.settle_stall_guard(actor, case_id, task_id, outcome),
            Command::ReopenTask { task_id } => self.reopen_guard(actor, task_id),
            Command::ArchiveTask { task_id, archived } => self.archive_guard(actor, task_id, *archived),
            Command::RevokeTaskGrant { task_id, card } => self.revoke_grant_guard(actor, task_id, card),
            Command::ReportFailure { task_id } => self.report_failure_guard(actor, task_id).map(drop),
            Command::ClearCompleted { seen } => self.clear_guard(actor, *seen).map(drop),
            Command::SetMergeMethod { method } => self.merge_method_guard(actor, *method),
            Command::SetBranchUpdate { update } => self.branch_update_guard(actor, *update),
            Command::InterruptTurn { agent_id } => self.interrupt_guard(actor, agent_id).map(drop),
            Command::ForceStopTurn { agent_id } => self.force_stop_guard(actor, agent_id).map(drop),
            Command::SetModel { task_id, model } => {
                self.control_guard(actor, task_id, ControlRecord::SetModel { model: model.clone() }).map(drop)
            }
            Command::SetPermissionMode { task_id, mode } => {
                self.control_guard(actor, task_id, ControlRecord::SetPermissionMode { mode: *mode }).map(drop)
            }
            Command::ReadMcpStatus { task_id } => self.control_guard(actor, task_id, ControlRecord::ReadMcpStatus).map(drop),
            Command::ReconnectMcp { task_id, server } => self.mcp_reconnect_guard(actor, task_id, server).map(drop),
            Command::StartMcpSignIn { task_id, server } => self.mcp_sign_in_guard(actor, task_id, server).map(drop),
            Command::ClearMcpSignIn { task_id, server } => self.mcp_sign_out_guard(actor, task_id, server).map(drop),
            Command::CompleteMcpSignIn { task_id, server, state } => self.mcp_complete_guard(actor, task_id, server, state).map(drop),
            Command::WaitForMcp { task_id, server } => self.mcp_wait_guard(actor, task_id, server).map(drop),
            Command::BeginAccountLogin { account, attempt, .. } => self.begin_account_login_guard(actor, account, attempt),
            Command::CancelAccountLogin { account, attempt } => self.cancel_account_login_guard(actor, account, attempt),
            Command::ChangeAccounts { provider, change } => self.accounts_guard(actor, *provider, change),
            Command::SetAccountOrder { order, expected_config_version } => self.account_order_guard(actor, order, expected_config_version),
            Command::SetModelProfile { provider, profile, policy, expected_config_version } => self.model_profile_guard(actor, *provider, *profile, policy, expected_config_version),
            Command::RequestTaskSelection { task_id, expected_selection, selection, pending } => self.task_selection_guard(actor, task_id, expected_selection, selection, pending),
            Command::MoveTask { task_id, expected_selection, account } => self.move_task_guard(actor, task_id, expected_selection, account).map(drop),
            Command::AnnounceRequestTasks | Command::AcknowledgeRequestTasks => self.announce_guard(actor),
            Command::RecordDecisionSettled { task_id, generation, epoch } => {
                self.decision_end_guard(actor, task_id, *generation, *epoch, true).map(drop)
            }
            Command::RecordDecisionAborted { task_id, generation, epoch } => {
                self.decision_end_guard(actor, task_id, *generation, *epoch, false).map(drop)
            }
            _ => fail("invalid_input", "Only the commands offered as buttons are judged before they run"),
        }
    }

    /// The checks every command passes before its own rules: protocol, epoch, command id, the
    /// actor's fence, and whether the client saw the last change to what it decides on.
    pub fn admit(&self, actor: &Actor, envelope: &CommandEnvelope) -> Result<()> {
        if envelope.protocol_version != PROTOCOL_VERSION {
            return fail("incompatible_protocol", "Protocol version 2 is required");
        };
        if envelope.data_epoch != self.data_epoch {
            return fail("stale_epoch", "Business data epoch changed");
        };
        id(&envelope.command_id.0)?;
        self.fence(actor)?;
        // §5: staleness is judged against the subject being decided. A client
        // may act on a snapshot that predates unrelated changes, never on one
        // that predates the last change to this subject or the future.
        let floor = self
            .subject_revision(&envelope.command)
            .unwrap_or(self.revision);
        if envelope.expected_revision < floor || envelope.expected_revision > self.revision {
            let mut e = DomainError::new("stale_revision", "Refresh before applying this decision");
            e.current_revision = Some(self.revision);
            return Err(e);
        };
        if self.revision >= MAX_REVISION {
            return fail("invalid_input", "Revision limit reached");
        };
        Ok(())
    }

    /// Who sends the feedback and the task it goes to.
    pub fn feedback_guard(
        &self,
        actor: &Actor,
        presentation_id: &InteractionId,
        sent: SentFeedback<'_>,
    ) -> Result<(String, TaskId)> {
        let SentFeedback { targets, body, attachments, instruction, merge_failure } = sent;
        let u = match (actor, instruction) {
            (Actor::System, Instruction::Conflicts) => Feedback::ALONDRA.to_owned(),
            _ if merge_failure.is_some() => return refuse("forbidden", "merge_failure", "Only Alondra says it could not merge a pull request"),
            _ => user(actor)?,
        };
        content(body, attachments)?;
        let (p, t, current) = self.presentation(presentation_id)?;
        Self::feedback_target(current, targets)?;
        if matches!(actor, Actor::User { .. }) && self.in_cleanup(t) && self.merged_delivery(p) {
            return fail("task_closing", "This task's pull request is already merged and the task is closing, so it takes no more changes: ask for more work as a new request.");
        }
        Ok((u, t.id.clone()))
    }

    pub fn feedback_target(current: &[DeliveryTarget], submitted: &[DeliveryTarget]) -> Result<FeedbackTarget> {
        if current == submitted {
            return Ok(FeedbackTarget::Delivery);
        }
        if let [target @ DeliveryTarget::PullRequest { pr_id, head }] = submitted
            && current.contains(target)
        {
            return Ok(FeedbackTarget::PullRequest { pr_id: pr_id.clone(), head: head.clone() });
        }
        fail("acceptance_stale", "Feedback targets changed")
    }

    /// Who accepts. Every PR the delivery carries that is neither merged at its head nor
    /// already authorized is authorized with it, so each must pass the merge rules too.
    pub fn accept_delivery_guard(
        &self,
        actor: &Actor,
        presentation_id: &InteractionId,
        targets: &[DeliveryTarget],
        holds: &dyn Holds,
    ) -> Result<String> {
        let u = user(actor)?;
        let (_, _, current) = self.presentation(presentation_id)?;
        if current != targets {
            return fail("acceptance_stale", "Delivery targets changed");
        };
        if self.interactions[presentation_id].card.plan.is_some() {
            return refuse("plan_choice_required", "choice",
                "this result proposes a plan: approve it with DecideProposedPlan, or ask its node for changes; accepting a report never approves a plan");
        }
        self.unblocked(presentation_id, holds)?;
        for (pr_id, head, method) in self.accepted_merges(presentation_id, targets)? {
            let authorization = self.acceptance_authorization(pr_id);
            let request = MergeRequest { authorization_id: &authorization, presentation_id, pr_id, expected_head: head, method,
                despite_pending_message: false };
            self.authorize_merge_guard(request, holds)?;
        }
        self.acceptance_guard(presentation_id)?;
        Ok(u)
    }

    /// The PRs accepting a delivery authorizes, each with its head and the method it merges by.
    pub fn accepted_merges<'a>(
        &self,
        presentation_id: &InteractionId,
        targets: &'a [DeliveryTarget],
    ) -> Result<Vec<(&'a PrId, &'a str, MergeMethod)>> {
        let mut merges = vec![];
        for target in targets {
            let DeliveryTarget::PullRequest { pr_id, head } = target else { continue };
            let pr = &self.pull_requests[pr_id];
            let already_merged = pr.state == PrState::Merged && pr.merged_head.as_ref() == Some(head);
            let locally_authorized = self.merge_authorizations.values().any(|a| {
                a.valid && a.presentation_id == *presentation_id && a.pr_id == *pr_id && a.head == *head
            });
            if already_merged || locally_authorized {
                continue;
            }
            let Some(method) = MergeMethod::for_pr(self.merge_method, &pr.allowed_methods) else {
                return fail("invalid_input", "Merge methods required");
            };
            merges.push((pr_id, head.as_str(), method));
        }
        Ok(merges)
    }

    pub fn acceptance_authorization(&self, pr_id: &PrId) -> AuthorizationId {
        AuthorizationId(format!("accept-{}-{}", self.revision + 1, pr_id.0))
    }

    /// Accepting records a decision on every document revision the delivery carries, which
    /// needs that document's review.
    pub fn acceptance_guard(&self, presentation: &InteractionId) -> Result<()> {
        let (p, t, targets) = self.presentation(presentation)?;
        if !t.pending_user_inputs.is_empty() {
            return fail("pending_user_message", "The user sent new work after this result: a new final delivery must address it or explain why it cannot be done");
        }
        if self.pending_reply(p, &FeedbackTarget::Delivery) {
            return fail("pending_user_reply", "The user's reply must be resolved before accepting this delivery");
        }
        for target in targets {
            if let DeliveryTarget::DocumentRevision { document_id, .. } = target
                && !self.document_reviews.iter().any(|r| r.task_id == t.id && &r.document_id == document_id)
            {
                return fail("not_found", "Document review missing");
            }
        }
        Ok(())
    }

    /// Who decides, and the plan the delivery proposes.
    pub fn decide_plan_guard(
        &self,
        actor: &Actor,
        presentation_id: &InteractionId,
        targets: &[DeliveryTarget],
        choice: PlanChoice,
        holds: &dyn Holds,
    ) -> Result<(String, String)> {
        let u = user(actor)?;
        if choice == PlanChoice::Archive {
            return refuse("plan_approve_or_change", "choice",
                "a proposed plan is approved or sent back with changes: to leave it unbuilt, ask its node for changes and it delivers the report alone");
        }
        let (_, _, current) = self.presentation(presentation_id)?;
        if current != targets {
            return fail("acceptance_stale", "Delivery targets changed");
        };
        let Some(plan) = self.interactions[presentation_id].card.plan.clone() else {
            return refuse("invalid_input", "choice", "this result proposes no plan: accept it with AcceptDelivery");
        };
        if matches!(&self.interactions[presentation_id].payload, InteractionPayload::Delivery { acceptance: Some(a), .. } if a.valid) {
            return refuse("invalid_input", "presentation_id", "this result is already accepted");
        }
        self.unblocked(presentation_id, holds)?;
        self.acceptance_guard(presentation_id)?;
        if choice == PlanChoice::Implement && self.requests.contains_key(&implementation_request(presentation_id)) {
            return fail("invalid_input", "Request already exists");
        }
        Ok((u, plan))
    }

    /// Who authorizes: the user, or Alondra on its own for an untouched delivery of an
    /// auto-merge Request.
    pub fn merge_guard(
        &self,
        actor: &Actor,
        request: MergeRequest<'_>,
        holds: &dyn Holds,
    ) -> Result<Option<String>> {
        let MergeRequest { authorization_id, presentation_id, pr_id, expected_head, .. } = request;
        id(&authorization_id.0)?;
        let u = if matches!(actor, Actor::System) {
            let (p, t, _) = self.presentation(presentation_id)?;
            let target = FeedbackTarget::PullRequest { pr_id: pr_id.clone(), head: expected_head.to_owned() };
            let untouched = matches!(&p.payload, InteractionPayload::Delivery { acceptance: None, feedback, .. }
                if feedback.iter().all(|feedback| !feedback.target.affects(&target))) && !self.pending_reply(p, &target);
            if !self.requests.get(&t.request_id).is_some_and(|r| r.auto_merge) || !untouched {
                return fail("forbidden", "Alondra merges on its own only an untouched delivery of an auto-merge Request");
            }
            self.unblocked(presentation_id, holds)?;
            None
        } else {
            Some(user(actor)?)
        };
        self.authorize_merge_guard(request, holds)?;
        Ok(u)
    }

    /// The go-ahead to merge one presented PR head. An attempt at an older head cannot be in
    /// flight while the PR is open at a newer one, so only an attempt at the current head holds
    /// a new authorization back.
    pub fn authorize_merge_guard(
        &self,
        request: MergeRequest<'_>,
        holds: &dyn Holds,
    ) -> Result<TaskId> {
        let MergeRequest { authorization_id, presentation_id, pr_id, expected_head, method, despite_pending_message } = request;
        let (presentation, t, targets) = self.presentation(presentation_id)?;
        let target = FeedbackTarget::PullRequest { pr_id: pr_id.clone(), head: expected_head.to_owned() };
        if self.merge_held(presentation, &target) {
            return fail("pending_user_reply", "The user's reply must be resolved before merging this pull request");
        }
        if !despite_pending_message && self.pending_user_message(presentation, &target) {
            return fail("unanswered_message", "The task has not answered the user's latest message: merging needs the user's confirmation")
                .map_err(|e| e.because(Refusal::UnansweredMessage));
        }
        self.unblocked(presentation_id, holds)?;
        let number = self.pull_requests[pr_id].number;
        if !targets.contains(&DeliveryTarget::PullRequest {
            pr_id: pr_id.clone(),
            head: expected_head.to_owned(),
        }) {
            return fail("stale_head", "PR/head not in current delivery").map_err(|e| e.because(Refusal::StaleHead { number }));
        };
        let pr = &self.pull_requests[pr_id];
        if pr.state != PrState::Open {
            return fail("invalid_action_for_kind", "Only an open PR can be authorized").map_err(|e| e.because(Refusal::PrClosed { number }));
        };
        if !pr.allowed_methods.contains(&method) {
            return fail("invalid_input", "Merge method not allowed")
                .map_err(|e| e.because(Refusal::MethodNotAllowed { method, allowed: pr.allowed_methods.clone() }));
        };
        self.identity_confirmed(pr_id)?;
        match self.merge_verdicts.get(pr_id).filter(|observed| observed.head == expected_head).map(|observed| &observed.verdict) {
            Some(MergeVerdict::Mergeable { .. }) => {}
            Some(MergeVerdict::Blocked { blockers }) => {
                return fail("merge_blocked", "The provider would not let this PR merge yet")
                    .map_err(|e| e.because(Refusal::MergeBlocked { number, blockers: blockers.clone() }));
            }
            Some(MergeVerdict::Unknown) | None => {
                return fail("merge_unknown", "The provider has not said whether this PR can merge")
                    .map_err(|e| e.because(Refusal::MergeVerdictUnknown { number }));
            }
        }
        if self.merge_authorizations.contains_key(authorization_id) {
            return fail("invalid_input", "Authorization ID already exists");
        };
        if self.merge_authorizations.values().any(|a| {
            a.pr_id == *pr_id
                && a.head == pr.head
                && matches!(a.attempt, MergeAttemptState::Claimed | MergeAttemptState::Uncertain)
        }) {
            return fail("delivery_uncertain", "Reconcile existing merge attempt before authorizing again")
                .map_err(|e| e.because(Refusal::MergeInProgress { number }));
        };
        Ok(t.id.clone())
    }

    /// The user, or Alondra, stops the turn or the work the node's SDK task runs now, or what
    /// holds Claude while the task waits for its background work to wake it or for Claude to take
    /// what it was handed.
    pub fn interrupt_guard(&self, actor: &Actor, agent_id: &AgentId) -> Result<(TaskId, LifecycleRecord)> {
        if !matches!(actor, Actor::User { .. } | Actor::System) {
            return fail("forbidden", "Only the user or Alondra interrupts a node");
        }
        if !self.agents.contains_key(agent_id) {
            return fail("not_found", "Agent missing");
        }
        let (task, lifecycle) = self.sdk_task_of(agent_id)?;
        let turn = match lifecycle.activity() {
            alondra_domain::ActivityView::Working => lifecycle.turn().map(|turn| turn.as_str().to_owned()),
            alondra_domain::ActivityView::OwnWork | alondra_domain::ActivityView::Continuation => None,
            alondra_domain::ActivityView::Starting if lifecycle.resource() == Some(alondra_domain::ResourceEvidence::Available) => None,
            _ => {
                return Err(DomainError::new("conflict", format!("Nothing is running on node {agent_id} to interrupt"))
                    .because(Refusal::NothingToInterrupt));
            }
        };
        if lifecycle.resource() != Some(alondra_domain::ResourceEvidence::Available) {
            let node = self.tasks.get(&task).map_or_else(|| agent_id.0.clone(), |task| task.title.clone());
            return Err(DomainError::new("conflict", format!("Node {agent_id} is not connected, so it cannot be interrupted now"))
                .because(Refusal::NodeUnreachable { node }));
        }
        let record = LifecycleRecord::ControlRequested {
            control: format!("control-{task}-{}", lifecycle.revision() + 1),
            operation: ControlRecord::Interrupt { turn },
        };
        let record = self.judged(&task, lifecycle, record)?;
        Ok((task, record))
    }

    /// The user, or Alondra, ends Claude's process when the turn the node's SDK task runs stayed
    /// open after Claude accepted its interrupt: never before, and only once.
    pub fn force_stop_guard(&self, actor: &Actor, agent_id: &AgentId) -> Result<(TaskId, LifecycleRecord)> {
        if !matches!(actor, Actor::User { .. } | Actor::System) {
            return fail("forbidden", "Only the user or Alondra force-stops a node");
        }
        if !self.agents.contains_key(agent_id) {
            return fail("not_found", "Agent missing");
        }
        let (task, lifecycle) = self.sdk_task_of(agent_id)?;
        let (Some(turn), Some(stop)) = (lifecycle.turn().filter(|_| lifecycle.activity() == alondra_domain::ActivityView::Working), lifecycle.turn_stop()) else {
            return Err(DomainError::new("conflict", format!("No turn is running on node {agent_id} to force-stop"))
                .because(Refusal::NothingToInterrupt));
        };
        if lifecycle.resource() != Some(alondra_domain::ResourceEvidence::Available) {
            let node = self.tasks.get(&task).map_or_else(|| agent_id.0.clone(), |task| task.title.clone());
            return Err(DomainError::new("conflict", format!("Node {agent_id} is not connected, so it cannot be stopped now"))
                .because(Refusal::NodeUnreachable { node }));
        }
        match stop {
            alondra_domain::TurnStop::Running => {
                return Err(DomainError::new("conflict", format!("Claude has not accepted an interrupt of the turn node {agent_id} runs"))
                    .because(Refusal::InterruptNotAccepted));
            }
            alondra_domain::TurnStop::ForceRequested => {
                return Err(DomainError::new("conflict", format!("Node {agent_id} is already being stopped"))
                    .because(Refusal::AlreadyStopping));
            }
            alondra_domain::TurnStop::InterruptAccepted => {}
        }
        let record = LifecycleRecord::ControlRequested {
            control: format!("control-{task}-{}", lifecycle.revision() + 1),
            operation: ControlRecord::ForceStop { turn: turn.as_str().into() },
        };
        let record = self.judged(&task, lifecycle, record)?;
        Ok((task, record))
    }

    /// Alondra runs an operation on the task's SDK execution.
    pub fn control_guard(&self, actor: &Actor, task_id: &TaskId, operation: ControlRecord) -> Result<LifecycleRecord> {
        system(actor)?;
        let lifecycle = self.sdk_lifecycle(task_id)?;
        let control = format!("control-{task_id}-{}", lifecycle.revision() + 1);
        self.judged(task_id, lifecycle, LifecycleRecord::ControlRequested { control, operation })
    }

    /// Alondra cancels on its own only a task nothing has started; anyone else must manage it.
    pub fn cancel_guard(&self, actor: &Actor, task_id: &TaskId) -> Result<()> {
        let unstarted = self.tasks.get(task_id).is_some_and(|task| {
            matches!(task.state, TaskState::NotStarted | TaskState::WaitingDependency) && !task.started && task.agent_id.is_none()
        });
        if !(matches!(actor, Actor::System) && unstarted) {
            self.manager(actor)?;
        }
        if self.active(task_id)?.ending() {
            return fail("task_not_active", "Task is already ending");
        }
        if matches!(actor, Actor::User { .. }) || self.open_pr_of(task_id).is_none() || self.live_continuation(task_id).is_some() {
            return Ok(());
        }
        self.delivered_pr_stays(actor, task_id, self.lifecycle_of(task_id)?.phase())
    }

    pub fn reopen_guard(&self, actor: &Actor, task_id: &TaskId) -> Result<()> {
        self.manager(actor)?;
        if self.task_absorptions.contains_key(task_id) {
            return refuse("task_absorbed", "task_id", "Its work continues in another task; reopen that task instead");
        }
        let task = self.task(task_id)?;
        if !task.state.terminal() {
            return fail("task_not_active", "Only terminal Tasks can be reopened");
        };
        if !self
            .requests
            .get(&task.request_id)
            .is_some_and(|r| !r.closed)
        {
            return fail("not_found", "Open Request required to reopen Task");
        }
        if !task.blocks.is_empty() && !self.reviewing_open(task) {
            return refuse(
                "invalid_input",
                "task_id",
                "The task this one reviewed is already over, so there is nothing left to review: create a new task if you want another review",
            );
        }
        Ok(())
    }

    pub fn revoke_grant_guard(&self, actor: &Actor, task_id: &TaskId, card: &InteractionId) -> Result<()> {
        user(actor)?;
        if !self.task(task_id)?.allowed.contains_key(card) {
            return fail("not_found", "That permission is no longer allowed in this task");
        }
        Ok(())
    }

    pub fn report_failure_guard(&self, actor: &Actor, task_id: &TaskId) -> Result<ReportedFailure> {
        user(actor)?;
        self.task(task_id)?;
        match self.task_failure(task_id) {
            Some(failure) => Ok(failure),
            None => fail("conflict", "Nothing failed in this task for a crash report to explain"),
        }
    }

    pub fn archive_guard(&self, actor: &Actor, task_id: &TaskId, archived: bool) -> Result<()> {
        user(actor)?;
        let task = self.task(task_id)?;
        if archived && !task.state.terminal() {
            return fail("task_not_active", "Only terminal Tasks can be archived");
        };
        if task.archived == archived {
            return fail("no_effect", &format!("archive_task changed nothing: task {task_id} is already {}. Nothing was recorded.",
                if archived { "archived" } else { "on the lists" }));
        }
        Ok(())
    }

    pub fn merge_method_guard(&self, actor: &Actor, method: MergeMethod) -> Result<()> {
        user(actor)?;
        if self.merge_method == method {
            return fail("no_effect", &format!("set_merge_method changed nothing: PRs already merge with {}. Nothing was recorded.", method.id()));
        }
        Ok(())
    }

    pub fn branch_update_guard(&self, actor: &Actor, update: BranchUpdate) -> Result<()> {
        user(actor)?;
        if self.branch_update == update {
            return fail("no_effect", &format!("set_branch_update changed nothing: branches are already updated with {}. Nothing was recorded.", update.id()));
        }
        Ok(())
    }

    /// What clearing the completed work takes off the lists: the ended Tasks the user saw at
    /// revision `seen`, and the closed Requests listed without Tasks (an answered one is not listed) or whose
    /// last Task is still ending.
    pub fn clear_guard(&self, actor: &Actor, seen: Revision) -> Result<(Vec<TaskId>, Vec<RequestId>)> {
        user(actor)?;
        if seen > self.revision {
            return fail("invalid_input", "The list was seen at a revision the state has not reached");
        }
        let tasks: Vec<TaskId> = self.tasks.values()
            .filter(|t| t.state.terminal() && !t.archived && t.revision <= seen)
            .map(|t| t.id.clone()).collect();
        let with_tasks: BTreeSet<&RequestId> = self.tasks.values().map(|t| &t.request_id).collect();
        let requests: Vec<RequestId> = self.requests.values()
            .filter(|r| r.closed && !r.cleared && !r.message && !r.answered() && !with_tasks.contains(&r.id)
                || self.closed_with_tasks_still_ending(r))
            .map(|r| r.id.clone()).collect();
        if tasks.is_empty() && requests.is_empty() {
            return fail("nothing_to_clear", "Nothing completed is left to clear");
        }
        Ok((tasks, requests))
    }

    /// A closed Request whose Tasks are all over but one still ending: that Task cannot be archived yet,
    /// so the Request leaves the list in its place and the Task follows it.
    pub fn closed_with_tasks_still_ending(&self, request: &Request) -> bool {
        let mut tasks = self.tasks.values().filter(|t| t.request_id == request.id).peekable();
        request.closed && !request.cleared && !request.message && tasks.peek().is_some()
            && tasks.all(|t| t.over() || t.archived)
            && self.tasks.values().any(|t| t.request_id == request.id && t.over() && !t.state.terminal())
    }
}

/// The Request that implementing a proposed plan creates.
pub fn implementation_request(presentation_id: &InteractionId) -> RequestId {
    RequestId(format!("implement-{}", presentation_id.0))
}
