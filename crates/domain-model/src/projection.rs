use super::*;
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::collections::BTreeMap;
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct InboxCounts {
    pub roots: u64,
    pub pending: u64,
    pub unread_information: u64,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum InboxSubject {
    /// A card, or for a delivery of several PRs the card of one of them.
    Interaction {
        interaction_id: InteractionId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pr_id: Option<PrId>,
    },
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InboxItem {
    pub id: String,
    pub kind: String,
    pub subject: InboxSubject,
    pub title: String,
    pub body: Option<String>,
    pub task_id: Option<TaskId>,
    pub request_id: Option<RequestId>,
    pub agent_id: Option<AgentId>,
    pub revision: Revision,
    pub order: Revision,
    pub pending: bool,
    pub available_actions: Vec<AvailableAction>,
    pub card: CardSpec,
    /// The deliveries this card holds back until it is answered.
    #[serde(default)]
    pub blocks: Vec<InteractionId>,
    /// The open cards, and for a stacked PR the upstream delivery, that hold this delivery back.
    #[serde(default)]
    pub blocked_by: Vec<InteractionId>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AvailableAction {
    pub kind: String,
    pub enabled: bool,
    pub disabled_reason: Option<String>,
    /// Why it cannot be used, for the person the card is for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refusal: Option<Refusal>,
    pub expected_revision: Revision,
    pub presentation_id: Option<InteractionId>,
    pub expected_head: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pr_id: Option<PrId>,
}
pub(super) struct InboxOrderFacts<'a> {
    pub(super) resurfaced: Option<Revision>,
    pub(super) id: &'a str,
    pub(super) interaction_id: &'a InteractionId,
    pub(super) order: Revision,
    pub(super) kind: CardKind,
    pub(super) blocking: bool,
    pub(super) blocked_by: &'a [InteractionId],
}

impl DomainState {
    /// The project a request's work belongs to: that of its first task that has one.
    pub fn request_project(&self, request: &RequestId) -> Option<&str> {
        self.tasks.values().filter(|task| task.request_id == *request).find_map(|task| task.project.as_deref())
    }
    /// Whether the user may make `change` to the accounts from Settings, by the guard of its
    /// command.
    pub fn account_login_action(&self, account: alondra_core::accounts::AccountKey, cancel: Option<&str>) -> AvailableAction {
        let command = match cancel {
            Some(attempt) => Command::CancelAccountLogin { account, attempt: attempt.into() },
            None => Command::BeginAccountLogin { account, attempt: "requested".into(), started_at: 0 },
        };
        self.action("account_login", command, None, None, self)
    }
    pub fn account_action(&self, provider: alondra_core::accounts::Provider, change: alondra_core::accounts::AccountChange) -> AvailableAction {
        self.action("change_accounts", Command::ChangeAccounts { provider, change }, None, None, self)
    }
    pub fn task_selection_action(&self, task_id: &TaskId, selection: alondra_core::model_selection::TaskSelection, pending: alondra_core::model_selection::PendingTaskSelection) -> AvailableAction {
        self.action("task_selection", Command::RequestTaskSelection { task_id: task_id.clone(), expected_selection: self.task_selection_stamp(task_id).unwrap_or_default(), selection, pending }, None, None, self)
    }
    /// The button that moves the task to `account`, judged by the rule the move runs.
    pub fn move_task_action(&self, task_id: &TaskId, account: alondra_core::accounts::AccountKey) -> AvailableAction {
        self.action("move_task", Command::MoveTask { task_id: task_id.clone(), expected_selection: self.task_selection_stamp(task_id).unwrap_or_default(), account }, None, None, self)
    }

    pub fn model_profile_action(&self, provider: alondra_core::accounts::Provider, profile: alondra_core::model_selection::ModelProfile,
        policy: alondra_core::model_selection::RoleModelPolicy, expected_config_version: String) -> AvailableAction
    {
        self.action("set_model_profile", Command::SetModelProfile { provider, profile, policy, expected_config_version }, None, None, self)
    }
    /// User task controls are computed by the same guards as command execution.
    pub fn task_actions(&self, task_id: &TaskId) -> Option<Vec<AvailableAction>> {
        self.task_actions_given(task_id, self)
    }
    pub(super) fn task_actions_given(&self, task_id: &TaskId, holds: &dyn Holds) -> Option<Vec<AvailableAction>> {
        self.tasks.get(task_id)?;
        Some(vec![
            self.action(
                "cancel_task",
                Command::CancelTask {
                    task_id: task_id.clone(),
                    reason: None,
                },
                None,
                None,
                holds,
            ),
            self.action(
                "reopen_task",
                Command::ReopenTask {
                    task_id: task_id.clone(),
                },
                None,
                None,
                holds,
            ),
        ])
    }
    /// The button that clears the completed work off the lists, judged by the rule clearing runs.
    pub fn clear_completed_action(&self) -> AvailableAction {
        self.action("clear_completed", Command::ClearCompleted { seen: self.revision }, None, None, self)
    }
    /// The Revoke button of each thing the user allowed in the task, by the card it was allowed on.
    pub fn grant_actions(&self, task_id: &TaskId) -> Vec<(InteractionId, AvailableAction)> {
        self.grant_actions_given(task_id, self)
    }
    pub(super) fn grant_actions_given(&self, task_id: &TaskId, holds: &dyn Holds) -> Vec<(InteractionId, AvailableAction)> {
        let Some(task) = self.tasks.get(task_id) else { return vec![] };
        task.allowed.keys().map(|card| {
            let revoke = Command::RevokeTaskGrant { task_id: task_id.clone(), card: card.clone() };
            (card.clone(), self.action("revoke_task_grant", revoke, None, None, holds))
        }).collect()
    }
    /// The button that makes `method` this Mac's way of merging PRs, judged by the rule setting it runs.
    pub fn set_merge_method_action(&self, method: MergeMethod) -> AvailableAction {
        self.action("set_merge_method", Command::SetMergeMethod { method }, None, None, self)
    }
    /// The button that makes `update` the way nodes bring their PR's base into their branch.
    pub fn set_branch_update_action(&self, update: BranchUpdate) -> AvailableAction {
        self.action("set_branch_update", Command::SetBranchUpdate { update }, None, None, self)
    }
    /// The buttons of a delivery whose task holds unsent requested changes or an edit of its specs
    /// stay pressable: they ask first and then say to drop them, so that is the command they are
    /// judged by.
    fn dropping_unsent(&self, command: Command) -> Command {
        let (Command::AcceptDelivery { presentation_id, .. }
        | Command::DecideProposedPlan { presentation_id, .. }
        | Command::AuthorizeMerge { presentation_id, .. }) = &command else {
            return command;
        };
        let (unsent, edited) = self.presentation(presentation_id)
            .map_or((false, false), |(_, task, _)| (!task.specs.requested.is_empty(), task.specs.edit.is_some()));
        let command = if unsent { Command::DroppingRequestedChanges { take: Box::new(command) } } else { command };
        if edited { Command::DiscardingSpecEdit { take: Box::new(command) } } else { command }
    }
    pub(super) fn action(
        &self,
        kind: &str,
        command: Command,
        presentation: Option<InteractionId>,
        head: Option<String>,
        holds: &dyn Holds,
    ) -> AvailableAction {
        let actor = Actor::User { user_id: "projection-user".into() };
        let command = self.dropping_unsent(command);
        let pr_id = match command.taken() { Command::AuthorizeMerge { pr_id, .. } => Some(pr_id.clone()), _ => None };
        let envelope = CommandEnvelope {
            protocol_version: PROTOCOL_VERSION,
            data_epoch: self.data_epoch.clone(),
            command_id: "projection-validation".into(),
            expected_revision: self.revision,
            command,
        };
        let error = self.guard_given(&actor, &envelope, holds).err();
        if let Some(check) = BUTTON_CHECK.get() {
            check(self, &actor, &envelope, error.as_ref());
        }
        let expected_revision = self.subject_revision(&envelope.command).unwrap_or(self.revision);
        AvailableAction {
            kind: kind.into(),
            enabled: error.is_none(),
            refusal: error.as_ref().map(DomainError::why),
            disabled_reason: error.map(|e| e.code),
            expected_revision,
            presentation_id: presentation,
            expected_head: head,
            pr_id,
        }
    }
    /// The instruction a delivery went back to its Agent with, since its acceptance. Only the
    /// Agent presenting again puts it back in front of the user, except after a reply: that one
    /// holds it only while its node attends to it (`open_reply`).
    pub fn handed_back(&self, presentation: &Interaction) -> Option<Instruction> {
        self.handed_back_for(presentation, &FeedbackTarget::Delivery)
    }

    pub fn handed_back_for(&self, presentation: &Interaction, target: &FeedbackTarget) -> Option<Instruction> {
        let InteractionPayload::Delivery { acceptance, feedback, .. } = &presentation.payload else {
            return None;
        };
        let reply = feedback.last().and_then(|last| {
            let start = last.reply_window_start.unwrap_or(last.at_revision);
            feedback.iter().rev().find(|reply| reply.at_revision >= start && reply.target.affects(target))
        }).filter(|reply| reply.instruction == Instruction::Reply
            && self.open_reply(presentation) && self.node_attends(presentation) && self.reply_in_hand(presentation, reply));
        reply
            .or_else(|| feedback.iter().rev().find(|feedback| feedback.target.affects(target) && feedback.instruction != Instruction::Reply))
            .filter(|f| acceptance.as_ref().is_none_or(|a| f.at_revision > a.at_revision))
            .map(|f| f.instruction)
    }

    /// An unresolved response survives the node consuming its input or ending a turn.
    pub fn pending_reply(&self, presentation: &Interaction, target: &FeedbackTarget) -> bool {
        self.merge_held(presentation, target) || self.pending_user_message(presentation, target)
    }

    /// Something the user wrote to the task or on this delivery that its node has not answered
    /// with a new delivery yet: the user may still merge, once they confirm.
    pub fn pending_user_message(&self, presentation: &Interaction, target: &FeedbackTarget) -> bool {
        self.pending_message_revision(presentation, target).is_some()
    }

    /// When the newest of those unanswered messages arrived, as the revision that recorded it;
    /// `Some(0)` when the message carries no revision of its own.
    pub fn pending_message_revision(&self, presentation: &Interaction, target: &FeedbackTarget) -> Option<Revision> {
        let InteractionPayload::Delivery { acceptance, feedback, .. } = &presentation.payload else { return None };
        let replies = feedback.iter().filter(|f| matches!(f.instruction, Instruction::Reply | Instruction::Question)
            && f.target.affects(target) && acceptance.as_ref().is_none_or(|a| f.at_revision > a.at_revision))
            .map(|f| f.at_revision);
        let Scope::Task { task_id } = &presentation.scope else { return replies.max() };
        let told = self.tasks.get(task_id).into_iter().flat_map(|task| &task.pending_user_inputs)
            .map(|input| input.rsplit(':').next().and_then(|revision| revision.parse().ok()).unwrap_or(0));
        replies.chain(told).max()
    }

    /// Every current delivery with a PR its task still owes the user an answer about, with the
    /// revision of the newest unanswered message: what the card says since when.
    pub fn unanswered_message_revisions(&self) -> Vec<(InteractionId, Revision)> {
        self.tasks.values().filter_map(|task| self.interactions.get(task.final_presentation.as_ref()?)).filter_map(|presentation| {
            let InteractionPayload::Delivery { targets, .. } = &presentation.payload else { return None };
            targets.iter().filter_map(|target| match target {
                DeliveryTarget::PullRequest { pr_id, head } => self.pending_message_revision(presentation,
                    &FeedbackTarget::PullRequest { pr_id: pr_id.clone(), head: head.clone() }),
                _ => None,
            }).max().filter(|revision| *revision > 0).map(|revision| (presentation.id.clone(), revision))
        }).collect()
    }

    /// What holds back a merge someone already authorized: the user's own go-ahead stands over a
    /// message they send afterwards; Alondra's own merge still waits for every answer.
    pub fn authorized_merge_held(&self, presentation: &Interaction, authorized_by: &str, target: &FeedbackTarget) -> bool {
        if authorized_by == Feedback::ALONDRA { self.pending_reply(presentation, target) } else { self.merge_held(presentation, target) }
    }

    /// What holds a merge back even when the user would merge anyway: a clarification they asked
    /// for, conflicts on an open PR, or a reply that went to the orchestrator as a request.
    pub fn merge_held(&self, presentation: &Interaction, target: &FeedbackTarget) -> bool {
        let InteractionPayload::Delivery { acceptance, feedback, targets, .. } = &presentation.payload else { return false };
        if presentation.clarification.is_some() || feedback.iter().any(|f| {
            !matches!(f.instruction, Instruction::Changes | Instruction::Reply | Instruction::Question) && f.target.affects(target)
                && acceptance.as_ref().is_none_or(|a| f.at_revision > a.at_revision)
                && (f.instruction != Instruction::Conflicts || targets.iter().any(|pr| {
                    let DeliveryTarget::PullRequest { pr_id, head } = pr else { return false };
                    f.target.affects(&FeedbackTarget::PullRequest { pr_id: pr_id.clone(), head: head.clone() })
                        && self.pull_requests.get(pr_id).is_none_or(|pr| pr.state == PrState::Open)
                }))
        }) {
            return true;
        }
        matches!(presentation.scope, Scope::Task { .. })
            && self.requests.values().filter(|request| !request.closed).filter_map(|request| request.reply_to.as_ref())
                .filter(|reply| !self.about_the_build_of(reply))
                .any(|reply| {
                reply.interaction_id == presentation.id || self.interactions.get(&reply.interaction_id).is_some_and(|older| {
                    older.scope == presentation.scope && matches!(older.payload, InteractionPayload::Delivery { .. })
                })
            })
    }

    /// Words on an approved plan go to the build of that plan, not to the delivery that proposed it.
    fn about_the_build_of(&self, reply: &CardReference) -> bool {
        reply.request_id.as_ref().and_then(|build| self.request_plans.get(build))
            .is_some_and(|approved| approved.presentation_id == reply.interaction_id)
    }

    pub(super) fn has_reviewable_pr(&self, presentation: &Interaction) -> bool {
        let InteractionPayload::Delivery { targets, .. } = &presentation.payload else { return false };
        targets.iter().any(|target| {
            let DeliveryTarget::PullRequest { pr_id, head } = target else { return false };
            self.pull_requests.get(pr_id).is_some_and(|pr| pr.state == PrState::Open && &pr.head == head)
                && self.handed_back_for(presentation, &FeedbackTarget::PullRequest { pr_id: pr_id.clone(), head: head.clone() }).is_none()
        })
    }
    /// A reply is the last thing that changed the delivery: its node has not ended a turn, been
    /// paused or lost its session since, and nothing else moved the delivery.
    pub fn open_reply(&self, presentation: &Interaction) -> bool {
        let InteractionPayload::Delivery { feedback, .. } = &presentation.payload else {
            return false;
        };
        feedback.last().is_some_and(|f| f.instruction == Instruction::Reply && f.at_revision == presentation.revision)
    }
    /// The delivery's node can act on what the user sends it now: it is not paused, lost or gone.
    pub fn node_attends(&self, presentation: &Interaction) -> bool {
        let Scope::Task { task_id } = &presentation.scope else {
            return false;
        };
        self.tasks.get(task_id).and_then(|t| t.agent_id.as_ref()).and_then(|id| self.agents.get(id))
            .is_some_and(|a| a.phase.live() && self.node_pause(&a.id).is_none())
    }
    /// A node of the Agent SDK holds the reply until it took it and its session rests with nothing
    /// to wait for. That alone gives the delivery back, whatever fact
    /// of its turns reached Alondra, so a delivery is never out of the user's queue while its node
    /// does nothing for them.
    fn reply_in_hand(&self, presentation: &Interaction, reply: &Feedback) -> bool {
        let Scope::Task { task_id } = &presentation.scope else { return false };
        let sdk = self.tasks.get(task_id).and_then(|t| t.agent_id.as_ref())
            .is_some_and(|agent| self.node_phase(agent) == Some(&NodePhase::ThroughSdk) || self.through_sdk(agent));
        if !sdk || !self.told_since(task_id, reply.at_revision) {
            return true;
        }
        self.lifecycle_of(task_id).is_ok_and(|lifecycle| lifecycle.working_on_reply().is_some() || lifecycle.awaits().is_some())
    }
    /// The same for an active Task, through its current final delivery.
    /// The PR number and reason when the current final delivery went back because Alondra
    /// could not merge it.
    pub fn task_merge_failure(&self, task_id: &TaskId) -> Option<(u64, String)> {
        self.task_handed_back(task_id).filter(|i| *i == Instruction::Conflicts)?;
        let task = self.tasks.get(task_id)?;
        let InteractionPayload::Delivery { feedback, .. } = &self.interactions.get(task.final_presentation.as_ref()?)?.payload else {
            return None;
        };
        let failure = feedback.last()?.merge_failure.as_ref()?;
        Some((failure.number, failure.reason.clone()))
    }
    pub fn task_handed_back(&self, task_id: &TaskId) -> Option<Instruction> {
        let task = self.tasks.get(task_id).filter(|t| !t.over())?;
        self.handed_back(self.interactions.get(task.final_presentation.as_ref()?)?)
    }
    /// A delivery of several PRs is one card per PR still open, each offering only that PR's
    /// merge, so the user reviews and merges each apart. Any other card stands for itself.
    pub fn pr_cards<'a>(&self, item: &'a InboxItem) -> Vec<Cow<'a, InboxItem>> {
        let whole = || vec![Cow::Borrowed(item)];
        let InboxSubject::Interaction { interaction_id, pr_id: None } = &item.subject else { return whole() };
        let Some(interaction) = self.interactions.get(interaction_id) else { return whole() };
        let InteractionPayload::Delivery { targets, .. } = &interaction.payload else {
            return whole();
        };
        let prs: Vec<(&PrId, &str)> = targets.iter().filter_map(|target| match target {
            DeliveryTarget::PullRequest { pr_id, head } => Some((pr_id, head.as_str())),
            _ => None,
        }).collect();
        let mut open: Vec<(&PrId, &str)> = prs.iter().copied()
            .filter(|(id, head)| self.pull_requests.get(*id).is_some_and(|pr| pr.is_tracked() && pr.state == PrState::Open && pr.head == *head)
                && self.interactions.get(interaction_id).is_some_and(|presentation|
                    self.handed_back_for(presentation, &FeedbackTarget::PullRequest { pr_id: (*id).clone(), head: (*head).to_owned() }).is_none()
                    && !self.accepted_before(presentation, id)))
            .collect();
        open.sort_by_key(|(id, _)| self.pull_requests.get(*id).map_or(0, |pr| self.stack_of(pr).iter().position(|member| member.id == pr.id).unwrap_or(0)));
        if prs.is_empty() {
            return whole();
        }
        if open.is_empty() { return if self.is_merged_pr_report(interaction) { whole() } else { vec![] }; }
        if prs.len() == 1 { return whole(); }
        open.into_iter().filter_map(|(pr_id, _)| self.card_for_pr(item, pr_id)).map(Cow::Owned).collect()
    }

    // implements: merge-queue/standing-acceptance
    /// Whether the merge of `pr` that `delivery` carries was accepted on an earlier one and still stands.
    fn accepted_before(&self, delivery: &Interaction, pr: &PrId) -> bool {
        self.accepted_merge(pr).is_some_and(|a| a.stands() && a.presentation_id == delivery.id && a.at_revision < delivery.order)
    }

    pub fn card_for_pr(&self, item: &InboxItem, pr_id: &PrId) -> Option<InboxItem> {
        let InboxSubject::Interaction { interaction_id, .. } = &item.subject;
        let presentation = self.interactions.get(interaction_id)?;
        let InteractionPayload::Delivery { targets, .. } = &presentation.payload else { return None };
        let head = targets.iter().find_map(|target| match target {
            DeliveryTarget::PullRequest { pr_id: id, head } if id == pr_id => Some(head),
            _ => None,
        })?;
        if targets.iter().filter(|target| matches!(target, DeliveryTarget::PullRequest { .. })).count() == 1 {
            return Some(item.clone());
        }
        let mut card = item.clone();
        card.subject = InboxSubject::Interaction { interaction_id: interaction_id.clone(), pr_id: Some(pr_id.clone()) };
        card.pending &= self.handed_back_for(presentation, &FeedbackTarget::PullRequest { pr_id: pr_id.clone(), head: head.clone() }).is_none();
        card.available_actions.retain(|action| action.kind != "accept_delivery"
            && (action.kind != "authorize_merge" || action.pr_id.as_ref() == Some(pr_id)));
        Some(card)
    }

    /// The card decided from the state alone: what the index must agree with.
    #[doc(hidden)]
    pub fn item(&self, i: &Interaction) -> InboxItem {
        let pending = self.inbox_pending(i, |t| self.attention(t));
        self.item_given(i, pending, self.inbox_blockers(i), self.blocked_deliveries(i), self)
    }
    fn inbox_task(&self, i: &Interaction) -> Option<&Task> {
        match &i.scope {
            Scope::Task { task_id } => self.tasks.get(task_id),
            _ => None,
        }
    }
    fn inbox_active(task: Option<&Task>) -> bool {
        task.is_none_or(|t| !t.over() || Self::winding_down(t))
    }
    /// Whether the card waits for the user now, which is what lists it in Waiting for You; a
    /// delivery only while its task's attention is that card.
    pub(super) fn inbox_pending(&self, i: &Interaction, attention: impl FnOnce(&Task) -> Attention) -> bool {
        i.snoozed_until.is_none() && self.card_waits_for_user(i, attention)
    }
    pub(super) fn card_waits_for_user(&self, i: &Interaction, attention: impl FnOnce(&Task) -> Attention) -> bool {
        let task = self.inbox_task(i);
        let active = Self::inbox_active(task);
        match &i.payload {
            InteractionPayload::Information { read_by } => read_by.is_empty() && !i.withdrawn,
            InteractionPayload::Question { .. } | InteractionPayload::ActionRequest { .. } => {
                active && self.answer_refusal(i).is_none() && !self.grouped_away(i) && !self.mcp_grouped_away(i) && !self.out_of_sight(i)
            }
            InteractionPayload::Delivery { acceptance, .. } => {
                task.is_some_and(|t| t.final_presentation.as_ref() == Some(&i.id))
                    && !self.pr_targets_resolved(i)
                    && active
                    && !acceptance.as_ref().is_some_and(|a| a.valid)
                    && (self.handed_back(i).is_none() || self.has_reviewable_pr(i))
                    && task.is_some_and(|t| matches!(attention(t), Attention::Act(card) if card.interaction == i.id))
            }
        }
    }
    /// Whether the inbox shows delivery `i` to the user, snoozed or not.
    pub fn delivery_shown(&self, i: &Interaction) -> bool {
        matches!(i.payload, InteractionPayload::Delivery { .. }) && self.card_waits_for_user(i, |t| self.attention(t))
    }
    pub(super) fn pr_targets_resolved(&self, i: &Interaction) -> bool {
        let InteractionPayload::Delivery { targets, .. } = &i.payload else { return false };
        let mut prs = targets.iter().filter_map(|target| match target {
            DeliveryTarget::PullRequest { pr_id, .. } => Some(self.pull_requests.get(pr_id)),
            _ => None,
        }).peekable();
        prs.peek().is_some() && prs.all(|pr| pr.is_none_or(|pr| pr.state != PrState::Open))
    }
    /// A new report about merged work still has content to read, unlike its former PR review.
    pub fn is_merged_pr_report(&self, i: &Interaction) -> bool {
        let InteractionPayload::Delivery { targets, .. } = &i.payload else { return false };
        let mut prs = targets.iter().filter_map(|target| match target {
            DeliveryTarget::PullRequest { pr_id, .. } => Some(self.pull_requests.get(pr_id)),
            _ => None,
        }).peekable();
        i.card.kind == CardKind::Know && prs.peek().is_some() && prs.all(|pr| pr.is_some_and(|pr| pr.state == PrState::Merged))
    }
    /// The card with its buttons, given whether it waits for the user and what it holds back or
    /// is held back by.
    pub(super) fn item_given(
        &self,
        i: &Interaction,
        pending: bool,
        blocked_by: Vec<InteractionId>,
        blocks: Vec<InteractionId>,
        holds: &dyn Holds,
    ) -> InboxItem {
        let task_id = match &i.scope {
            Scope::Task { task_id } => Some(task_id.clone()),
            _ => None,
        };
        let task = self.inbox_task(i);
        let request_id = task
            .map(|t| t.request_id.clone())
            .or_else(|| match &i.scope {
                Scope::Orchestrator { request_id } => request_id.clone(),
                _ => None,
            });
        let agent_id = match &i.author {
            Author::Agent { agent_id } => Some(agent_id.clone()),
            _ => None,
        };
        let active = Self::inbox_active(task);
        let (kind, mut actions) = match &i.payload {
            InteractionPayload::Information { read_by } => (
                "information",
                vec![AvailableAction {
                    kind: "mark_read".into(),
                    enabled: read_by.is_empty(),
                    disabled_reason: (!read_by.is_empty()).then(|| "already_read".into()),
                    refusal: None,
                    expected_revision: i.revision,
                    presentation_id: None,
                    expected_head: None, pr_id: None,
                }],
            ),
            InteractionPayload::Question { answer, .. }
            | InteractionPayload::ActionRequest { answer, .. } => {
                let enabled = active && self.answer_refusal(i).is_none() && i.recipient == Recipient::User;
                let reason = if i.withdrawn {
                    Some("withdrawn".into())
                } else if i.recipient != Recipient::User {
                    Some("forbidden".into())
                } else if !active {
                    Some("task_not_active".into())
                } else if answer.is_some() {
                    Some("invalid_action_for_kind".into())
                } else {
                    None
                };
                (
                    match self.holds.get(&i.id) {
                        Some(Hold::Permission) => "permission",
                        Some(Hold::Plan) => "plan",
                        Some(Hold::Question | Hold::Elicitation) => "question",
                        None if matches!(i.payload, InteractionPayload::Question { .. }) => "question",
                        None => "action_request",
                    },
                    vec![AvailableAction {
                        kind: "answer_question".into(),
                        enabled,
                        disabled_reason: reason,
                        refusal: None,
                        expected_revision: i.revision,
                        presentation_id: None,
                        expected_head: None, pr_id: None,
                    }],
                )
            }
            InteractionPayload::Delivery { targets, .. } => {
                let accepting = if i.card.plan.is_some() {
                    vec![self.action(
                        "approve_plan",
                        Command::DecideProposedPlan { presentation_id: i.id.clone(), targets: targets.clone(), choice: PlanChoice::Implement },
                        Some(i.id.clone()),
                        None,
                        holds,
                    )]
                } else {
                    vec![self.action(
                        "accept_delivery",
                        Command::AcceptDelivery {
                            presentation_id: i.id.clone(),
                            targets: targets.clone(),
                        },
                        Some(i.id.clone()),
                        None,
                        holds,
                    )]
                };
                let mut actions = accepting;
                actions.extend([
                    self.action(
                        "submit_feedback",
                        Command::SubmitFeedback {
                            attachments: vec![],
                            presentation_id: i.id.clone(),
                            targets: targets.clone(),
                            body: "feedback".into(),
                            instruction: Instruction::Changes,
                            merge_failure: None,
                        },
                        Some(i.id.clone()),
                        None,
                        holds,
                    ),
                ]);
                for target in targets {
                    if let DeliveryTarget::PullRequest { pr_id, head } = target {
                        if let Some(pr) = self.pull_requests.get(pr_id) {
                            if let Some(method) = MergeMethod::for_pr(self.merge_method, &pr.allowed_methods) {
                                let mut token = "projection-authorization".to_owned();
                                while self
                                    .merge_authorizations
                                    .contains_key(&AuthorizationId(token.clone()))
                                {
                                    token.push('x');
                                }
                                let despite_pending_message = self.pending_user_message(i,
                                    &FeedbackTarget::PullRequest { pr_id: pr_id.clone(), head: head.clone() });
                                actions.push(self.action(
                                    "authorize_merge",
                                    Command::AuthorizeMerge {
                                        authorization_id: token.into(),
                                        presentation_id: i.id.clone(),
                                        pr_id: pr_id.clone(),
                                        expected_head: head.clone(),
                                        method,
                                        despite_pending_message,
                                    },
                                    Some(i.id.clone()),
                                    Some(head.clone()),
                                    holds,
                                ));
                            }
                        }
                    }
                }
                ("delivery", actions)
            }
        };
        if let Some(action) = self.clarification_action(i) {
            actions.push(action);
        }
        InboxItem {
            id: format!("interaction:{}", i.id),
            kind: kind.into(),
            subject: InboxSubject::Interaction {
                interaction_id: i.id.clone(),
                pr_id: None,
            },
            title: task
                .map(|t| t.title.clone())
                .unwrap_or_else(|| "Orchestrator".into()),
            body: Some(i.body.clone()),
            task_id,
            request_id,
            agent_id,
            revision: i.revision,
            order: i.order,
            pending,
            available_actions: actions,
            card: i.card.clone(),
            blocks,
            blocked_by,
        }
    }
    /// "Ask for clarification" is offered on an open card an agent or the orchestrator wrote,
    /// unless Claude Code is waiting on it; the same guards as the command.
    fn clarification_action(&self, i: &Interaction) -> Option<AvailableAction> {
        if i.recipient != Recipient::User
            || self.holds.contains_key(&i.id)
            || matches!(i.author, Author::System)
            || matches!(i.payload, InteractionPayload::Delivery { .. }) && !self.open(i)
        {
            return None;
        }
        let open = self.open(i);
        Some(AvailableAction {
            kind: "request_clarification".into(),
            enabled: open,
            disabled_reason: (!open).then(|| "invalid_action_for_kind".into()),
            refusal: None,
            expected_revision: i.revision,
            presentation_id: None,
            expected_head: None, pr_id: None,
        })
    }
    /// What holds a delivery back: the open cards that block it. A delivery stacked on another
    /// one is not held back: its card comes at once, after the one below.
    pub fn delivery_blocked_by(&self, delivery: &Interaction) -> Vec<InteractionId> {
        self.blocked_by(&delivery.id)
    }
    /// The "Waiting for You" order: a problem, then what holds a node up right now, then what
    /// to review or test, what to provide, proposals and notices; the oldest first in each
    /// group, and a card that holds another back sits right above it.
    fn inbox_rank(kind: CardKind, blocking: bool) -> u8 {
        match kind {
            CardKind::Problem => 0,
            CardKind::Authorize | CardKind::Do | CardKind::Decide | CardKind::Provide if blocking => 1,
            CardKind::Authorize | CardKind::Do | CardKind::Decide | CardKind::Review | CardKind::Test => 2,
            CardKind::Provide => 3,
            CardKind::Propose => 4,
            CardKind::Know => 5,
        }
    }
    pub(super) fn inbox_sequence(facts: &[InboxOrderFacts<'_>]) -> Vec<usize> {
        let mut sorted: Vec<(u8, usize)> = facts
            .iter()
            .enumerate()
            .map(|(index, item)| (Self::inbox_rank(item.kind, item.blocking), index))
            .collect();
        sorted.sort_by(|(ra, a), (rb, b)| {
            let a = &facts[*a];
            let b = &facts[*b];
            (a.resurfaced.is_none(), std::cmp::Reverse(a.resurfaced), ra, a.order, a.id)
                .cmp(&(b.resurfaced.is_none(), std::cmp::Reverse(b.resurfaced), rb, b.order, b.id))
        });
        let position: BTreeMap<InteractionId, usize> = sorted
            .iter()
            .enumerate()
            .map(|(index, (_, item))| (facts[*item].interaction_id.clone(), index))
            .collect();
        let blockers: Vec<Vec<usize>> = sorted
            .iter()
            .map(|(_, item)| {
                let mut at: Vec<usize> = facts[*item].blocked_by.iter().filter_map(|id| position.get(id).copied()).collect();
                at.sort_unstable();
                at
            })
            .collect();
        let mut dependents = vec![vec![]; blockers.len()];
        for (dependent, held_by) in blockers.iter().enumerate() {
            for (offset, &blocker) in held_by.iter().enumerate() {
                if offset == 0 || held_by[offset - 1] != blocker {
                    dependents[blocker].push(dependent);
                }
            }
        }
        let mut placed = vec![false; sorted.len()];
        let mut sequence = Vec::with_capacity(sorted.len());
        fn place(at: usize, blockers: &[Vec<usize>], dependents: &[Vec<usize>], placed: &mut [bool], sequence: &mut Vec<usize>) {
            if placed[at] {
                return;
            }
            placed[at] = true;
            for &blocker in &blockers[at] {
                place(blocker, blockers, dependents, placed, sequence);
            }
            sequence.push(at);
            for &dependent in &dependents[at] {
                if !placed[dependent] && blockers[dependent].iter().all(|b| placed[*b]) {
                    place(dependent, blockers, dependents, placed, sequence);
                }
            }
        }
        for at in 0..sorted.len() {
            place(at, &blockers, &dependents, &mut placed, &mut sequence);
        }
        sequence.into_iter().map(|at| sorted[at].1).collect()
    }
    #[doc(hidden)]
    pub fn order_inbox(&self, items: Vec<InboxItem>) -> Vec<InboxItem> {
        let sequence = {
            let facts: Vec<_> = items.iter().map(|item| {
                let InboxSubject::Interaction { interaction_id, .. } = &item.subject;
                InboxOrderFacts {
                    id: &item.id,
                    interaction_id,
                    order: item.order,
                    resurfaced: self.interactions.get(interaction_id).and_then(|i| i.resurfaced_at_revision),
                    kind: item.card.kind,
                    blocking: self.interactions.get(interaction_id).is_some_and(|i| i.blocking),
                    blocked_by: &item.blocked_by,
                }
            }).collect();
            Self::inbox_sequence(&facts)
        };
        let mut slots: Vec<Option<InboxItem>> = items.into_iter().map(Some).collect();
        sequence.into_iter().filter_map(|at| slots[at].take()).collect()
    }
    fn inbox_blockers(&self, i: &Interaction) -> Vec<InteractionId> {
        match &i.payload {
            InteractionPayload::Delivery { .. } => self.delivery_blocked_by(i),
            _ => vec![],
        }
    }
    pub(super) fn select_inbox<'a, T>(&'a self, project: impl FnMut(&'a Interaction) -> T) -> Vec<T> {
        self.interactions.values().filter(|i| self.in_inbox(i)).map(project).collect()
    }
    /// Whether `i` is listed in the inbox: a card for the user of a task not archived, a
    /// delivery only while it is its task's final one.
    pub(super) fn in_inbox(&self, i: &Interaction) -> bool {
        if i.recipient != Recipient::User {
            return false;
        }
        let task = match &i.scope {
            Scope::Task { task_id } => self.tasks.get(task_id),
            _ => None,
        };
        !task.is_some_and(|t| t.archived)
            && !(matches!(i.payload, InteractionPayload::Delivery { .. }) && task.is_none_or(|t| t.final_presentation.as_ref() != Some(&i.id)))
    }
    /// Whether `i` counts as an unread notice of the inbox.
    pub(super) fn unread_notice(&self, i: &Interaction) -> bool {
        i.recipient == Recipient::User
            && matches!(&i.payload, InteractionPayload::Information { read_by } if read_by.is_empty())
            && !matches!(&i.scope, Scope::Task { task_id } if self.tasks.get(task_id).is_some_and(|t| t.archived))
    }
    pub fn inbox_orders(&self) -> Vec<(String, Revision)> {
        let entries = self.select_inbox(|i| (format!("interaction:{}", i.id), i, self.inbox_blockers(i)));
        let sequence = {
            let facts: Vec<_> = entries.iter().map(|(id, i, blocked_by)| InboxOrderFacts {
                id,
                interaction_id: &i.id,
                order: i.order,
                resurfaced: i.resurfaced_at_revision,
                kind: i.card.kind,
                blocking: self.interactions.get(&i.id).is_some_and(|i| i.blocking),
                blocked_by,
            }).collect();
            Self::inbox_sequence(&facts)
        };
        let mut slots: Vec<_> = entries.into_iter().map(|(id, i, _)| Some((id, i.order))).collect();
        sequence.into_iter().filter_map(|at| slots[at].take()).collect()
    }

}

#[cfg(test)]
mod inbox_order_tests {
    use super::*;

    fn item(id: &str, order: Revision, kind: CardKind, blockers: &[&str]) -> InboxItem {
        InboxItem {
            id: format!("interaction:{id}"), kind: "information".into(),
            subject: InboxSubject::Interaction { interaction_id: id.into(), pr_id: None },
            title: id.into(), body: Some("Body is irrelevant to ordering".into()),
            task_id: None, request_id: None, agent_id: None,
            revision: order, order, pending: false, available_actions: vec![],
            card: CardSpec::new(kind, "Ordering fixture"), blocks: vec![],
            blocked_by: blockers.iter().map(|id| (*id).into()).collect(),
        }
    }
    fn ordered(items: Vec<InboxItem>) -> Vec<String> {
        DomainState::new("ordering-fixture").order_inbox(items).into_iter().map(|item| item.id).collect()
    }

    #[test]
    fn inbox_rank_then_revision_then_formatted_id_is_preserved() {
        let items = vec![
            item("z", 2, CardKind::Know, &[]), item("a0", 2, CardKind::Know, &[]),
            item("a-1", 2, CardKind::Know, &[]), item("a", 2, CardKind::Know, &[]),
            item("proposal", 1, CardKind::Propose, &[]), item("provide", 1, CardKind::Provide, &[]),
            item("test", 1, CardKind::Test, &[]), item("problem", 8, CardKind::Problem, &[]),
        ];
        assert_eq!(ordered(items), ["interaction:problem", "interaction:test", "interaction:provide", "interaction:proposal",
            "interaction:a", "interaction:a-1", "interaction:a0", "interaction:z"]);
    }

    #[test]
    fn inbox_chain_multiple_and_missing_blockers_place_every_item_once() {
        let items = vec![
            item("leaf", 1, CardKind::Know, &["middle", "root", "not-selected"]),
            item("middle", 2, CardKind::Know, &["root"]), item("root", 3, CardKind::Know, &[]),
            item("other", 4, CardKind::Know, &["not-selected"]),
        ];
        assert_eq!(ordered(items), ["interaction:root", "interaction:middle", "interaction:leaf", "interaction:other"]);
    }

    #[test]
    fn inbox_synthetic_cycle_preserves_the_existing_each_once_permutation() {
        // Command guards reject cycles; the ordering kernel still terminates on this input.
        assert_eq!(ordered(vec![item("a", 1, CardKind::Know, &["b"]), item("b", 2, CardKind::Know, &["a"])]),
            ["interaction:b", "interaction:a"]);
    }
    #[test]
    fn inbox_duplicate_blockers_self_edges_and_cycles_keep_mark_before_emission() {
        assert_eq!(ordered(vec![
            item("a", 1, CardKind::Know, &["b", "b"]),
            item("b", 2, CardKind::Know, &["a", "b"]),
            item("c", 3, CardKind::Know, &["b", "b", "missing"]),
        ]), ["interaction:b", "interaction:c", "interaction:a"]);
    }

    #[test]
    fn inbox_diamond_checks_readiness_during_recursive_ascending_scan() {
        assert_eq!(ordered(vec![
            item("leaf", 1, CardKind::Know, &["a", "b"]),
            item("c", 2, CardKind::Know, &["a"]),
            item("a", 3, CardKind::Know, &[]), item("b", 4, CardKind::Know, &[]),
        ]), ["interaction:a", "interaction:c", "interaction:b", "interaction:leaf"]);
    }

    #[test]
    fn inbox_ready_siblings_use_sorted_position_not_arrival_order() {
        assert_eq!(ordered(vec![
            item("z", 2, CardKind::Know, &["root"]),
            item("a0", 2, CardKind::Know, &["root"]),
            item("root", 9, CardKind::Know, &[]),
            item("a", 2, CardKind::Know, &["root", "root"]),
        ]), ["interaction:root", "interaction:a0", "interaction:z", "interaction:a"]);
    }

    #[test]
    fn inbox_disconnected_cycle_components_keep_the_root_loop_order() {
        assert_eq!(ordered(vec![
            item("a", 1, CardKind::Know, &["b"]), item("b", 2, CardKind::Know, &["a"]),
            item("c", 3, CardKind::Know, &["d"]), item("d", 4, CardKind::Know, &["c"]),
        ]), ["interaction:b", "interaction:a", "interaction:d", "interaction:c"]);
    }

    // Frozen pre-index procedure; the expected permutation does not call the production kernel.
    fn legacy_sequence(blockers: &[Vec<usize>]) -> Vec<usize> {
        fn place(at: usize, blockers: &[Vec<usize>], placed: &mut [bool], sequence: &mut Vec<usize>) {
            if placed[at] { return; }
            placed[at] = true;
            for &blocker in &blockers[at] { place(blocker, blockers, placed, sequence); }
            sequence.push(at);
            for (dependent, held_by) in blockers.iter().enumerate() {
                if !placed[dependent] && held_by.contains(&at) && held_by.iter().all(|b| placed[*b]) {
                    place(dependent, blockers, placed, sequence);
                }
            }
        }
        let mut placed = vec![false; blockers.len()];
        let mut sequence = vec![];
        for at in 0..blockers.len() { place(at, blockers, &mut placed, &mut sequence); }
        sequence
    }

    #[test]
    fn inbox_all_three_node_edge_graphs_match_the_frozen_scan_permutation() {
        let ids = ["a", "b", "c"];
        for graph in 0..512 {
            let blockers: Vec<Vec<usize>> = (0..3).map(|dependent| {
                (0..3).filter(|blocker| graph & (1 << (dependent * 3 + blocker)) != 0).collect()
            }).collect();
            let expected: Vec<_> = legacy_sequence(&blockers).into_iter().map(|i| format!("interaction:{}", ids[i])).collect();
            let items = (0..3).map(|i| {
                let held_by: Vec<_> = blockers[i].iter().map(|b| ids[*b]).collect();
                item(ids[i], i as u64 + 1, CardKind::Know, &held_by)
            }).collect();
            let actual = ordered(items);
            assert_eq!(actual.len(), 3, "graph {graph} must emit every entry once");
            assert_eq!(actual, expected, "edge graph {graph}");
        }
    }

}

/// A check of a projected button against the command it stands for: the state, the actor, the
/// command and the guard's refusal, if any.
pub type ButtonCheck = fn(&DomainState, &Actor, &CommandEnvelope, Option<&DomainError>);

static BUTTON_CHECK: std::sync::OnceLock<ButtonCheck> = std::sync::OnceLock::new();

/// From now on, every button this process projects is also judged by `check`. For the tests of
/// the rules, which run each button's command; the installed daemon never sets one.
pub fn check_every_button_with(check: ButtonCheck) {
    let _ = BUTTON_CHECK.set(check);
}
