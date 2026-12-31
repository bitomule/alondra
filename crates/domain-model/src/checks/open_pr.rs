// implements: task-cancel
//! A task never ends with its pull request open and nobody to answer for it. Whoever cancels it,
//! the user, the orchestrator or Alondra closing a stall case, Alondra closes the PR on GitHub with
//! the reason, unless the task already delivered it: that PR waits for the user, who alone accepts
//! or cancels it. A close an older build left waiting is settled on what GitHub reports: a merged
//! PR finishes the task, a closed one lets it be cancelled, and an open one reaches the user as a
//! delivery; a cancel replaces it with the close of that PR.
//! A task another task continues hands that task its open PRs, so cancelling it neither delivers
//! nor closes them, and it never gets a new agent while the task that continues it is not finished.
use super::*;
use crate::open_pr_delivery::{OPEN_PR_DELIVERY_PREFIX, OpenPrDelivery, PrReadiness};

/// The comment Alondra closes the PR of a cancelled task with.
pub fn cancelled_pr_comment(title: &str) -> String {
    format!("Cancelled in Alondra: {title}")
}

impl DomainState {
    /// Whether a task not yet finished works on `branch`: the task it was made for, or a task that
    /// continues it in the worktree it inherited.
    pub fn branch_has_live_task(&self, branch: &str) -> bool {
        let named = branch.strip_prefix("worktree-").is_some_and(|id|
            self.tasks.get(&TaskId::from(id)).is_some_and(|task| !task.state.terminal()));
        named || self.tasks.values().filter(|task| !task.state.terminal()).any(|task| task.open_worktrees()
            .any(|(_, worktree)| worktree.origin == WorktreeOrigin::Inherited && worktree.branch.as_deref() == Some(branch)))
    }

    /// The task not yet finished that continues `task`, the latest created first.
    pub fn live_continuation(&self, task: &TaskId) -> Option<&Task> {
        self.tasks.values()
            .filter(|next| next.continues.as_ref() == Some(task) && !next.state.terminal())
            .max_by_key(|next| next.created_revision)
    }

    /// A task that a task not yet finished continues never gets a new agent.
    pub fn not_continued(&self, task: &TaskId) -> Result<()> {
        let Some(next) = self.live_continuation(task) else { return Ok(()) };
        refuse("task_continued", "task_id", &format!(
            "Task {task} is continued by task {} «{}», which is not finished: its work, worktree and pull requests are that task's now, so no new agent takes {task}. Send what is left to task {}",
            next.id, next.title, next.id))
    }

    /// `pr` leaves the task that holds it for `to`, with its history: the earlier owner no longer
    /// names it, delivers it or closes it.
    pub fn release_pr(&mut self, pr: &PrId, to: &TaskId) {
        let Some(from) = self.pull_requests.get(pr).map(|pr| pr.task_id.clone()) else { return };
        self.invalidate(&from);
        let owners = self.pr_task_history.get_or_insert_with(pr.clone(), Default::default);
        owners.insert(from.clone());
        owners.insert(to.clone());
        if let Some(old) = self.tasks.get_mut(&from) {
            if old.pr_id.as_ref() == Some(pr) {
                old.pr_id = old.later_prs.pop();
            }
            old.later_prs.retain(|id| id != pr);
            old.open_pr = None;
        }
    }

    /// Every open PR of `from` becomes `to`'s, as it is on GitHub.
    pub fn hand_open_prs(&mut self, from: &TaskId, to: &TaskId) {
        let Some(task) = self.tasks.get(from) else { return };
        let open: Vec<PrId> = self.open_prs(task).map(|pr| pr.id.clone()).collect();
        for pr in open {
            self.release_pr(&pr, to);
            let review_prs = self.tasks.get(to).is_some_and(|task| task.review_prs);
            let moved = self.pull_requests.get_mut(&pr).expect("an open PR of the task");
            moved.task_id = to.clone();
            if moved.review.is_none() && review_prs {
                moved.review = Some(PullRequestReview { decisions: vec![] });
            }
            let next = self.tasks.get_mut(to).expect("the continuing task exists");
            if next.pr_id.is_none() {
                next.pr_id = Some(pr);
            } else if next.pr_id.as_ref() != Some(&pr) && !next.later_prs.contains(&pr) {
                next.later_prs.push(pr);
            }
        }
    }


    /// The first of the task's pull requests still open on GitHub.
    pub fn open_pr_of(&self, task: &TaskId) -> Option<&PullRequest> {
        self.open_prs(self.tasks.get(task)?).next()
    }

    /// Ends `task` for `actor`, who closes it without a delivery. Its open PRs the task has not
    /// delivered are closed on GitHub with the reason; one it delivered waits for the user, so
    /// only the user's cancel ends it then.
    pub fn close_task(&mut self, actor: &Actor, task: &TaskId, effects: &mut Vec<DomainEffect>, lifecycles: &mut Lifecycles) -> Result<()> {
        let by_user = matches!(actor, Actor::User { .. });
        if !by_user && !self.task(task)?.pending_user_inputs.is_empty() {
            return fail("pending_user_message", "A user message still needs a final delivery before the task can be cancelled");
        }
        if by_user {
            self.tasks.get_mut(task).unwrap().pending_user_inputs.clear();
        }
        self.tasks.get_mut(task).unwrap().paused_in_queue = None;
        if let Some(next) = self.live_continuation(task).map(|next| next.id.clone()) {
            self.hand_open_prs(task, &next);
        }
        if self.open_pr_of(task).is_some() {
            self.delivered_pr_stays(actor, task, self.lifecycle(lifecycles, task)?.phase())?;
            let t = self.tasks.get_mut(task).expect("the PR's task exists");
            t.open_pr = Some(OpenPrPending::Close { comment: cancelled_pr_comment(&t.title) });
        }
        self.cancel(task, effects, lifecycles)
    }

    /// A PR the task delivered waits for the user's review: only the user accepts or cancels it.
    pub fn delivered_pr_stays(&self, actor: &Actor, task: &TaskId, phase: alondra_domain::TaskPhase) -> Result<()> {
        let Some(pr) = self.open_pr_of(task).filter(|_| !matches!(actor, Actor::User { .. }) && phase == alondra_domain::TaskPhase::Delivered) else {
            return Ok(());
        };
        refuse("open_pr_delivered", "task_id", &format!(
            "Task {task} delivered its pull request #{}, which waits for the user's review: only the user accepts or cancels it", pr.number))
    }



    /// Alondra's delivery of the open `pr` of `task` to the user, as `status` reports it, once the
    /// guard of its validation admits it, or at once when the user chose to review it `unvalidated`.
    #[allow(clippy::too_many_arguments)]
    pub fn deliver_open_pr(&mut self, task: &TaskId, pr: &PullRequest, status: &OpenPrStatus, result: Option<String>, unvalidated: bool,
        created: &mut Vec<String>, lifecycles: &mut Lifecycles) -> Result<()> {
        let targets = self.with_every_open_pr(task, &[DeliveryTarget::PullRequest { pr_id: pr.id.clone(), head: status.head.clone() }]);
        let check = self.delivery_check(task, &targets);
        if !unvalidated && !check.admits() {
            return self.hold_unvalidated_delivery(task, check, result, lifecycles);
        }
        let t = &self.tasks[task];
        let card = OpenPrDelivery { title: t.title.clone(), repository: pr.repository.clone(), number: pr.number,
            readiness: PrReadiness::of(status), result };
        let (need, why) = card.text(alondra_core::text::Lang::En);
        let id = InteractionId(format!("{OPEN_PR_DELIVERY_PREFIX}{}-{}", pr.slug(), self.revision + 1));
        let kind = if status.state == PrState::Open { CardKind::Review } else { CardKind::Know };
        let content = CardContent { kind: ContentKind::Report, summary: None, body: card.detail(alondra_core::text::Lang::En, &[]) };
        let own_decisions = if t.stages.staged { self.implementers_decisions(t, &targets) } else { None };
        let spec = CardSpec { system: Some(SystemCard::OpenPrDelivery), need, why, content: Some(content), own_decisions,
            ..CardSpec::new(kind, clip(&t.title, CardSpec::TITLE_MAX)) };
        self.insert_interaction(&Actor::System, &id, &Scope::Task { task_id: task.clone() }, &Recipient::User, &card.to_body(), false, &[],
            InteractionPayload::Delivery { targets, is_final: true, acceptance: None, feedback: vec![] }, &spec, Source::Delivery)?;
        self.invalidate(task);
        if unvalidated {
            self.tasks.get_mut(task).expect("the delivering task exists").validation.waived.push(id.clone());
        }
        let standing = self.lifecycle(lifecycles, task)?.delivery().cloned();
        let mut replacement_notice = None;
        if let Some(previous) = standing {
            replacement_notice = Some(self.next_input(task));
            self.hand_back(task, &previous, delivery_replaced(), lifecycles)?;
        }
        self.decide(lifecycles, task, LifecycleRecord::Presented { delivery: id.clone() })?;
        if let Some(notice) = replacement_notice {
            self.consume_replacement_notice(task, notice, lifecycles)?;
        }
        let t = self.tasks.get_mut(task).expect("found above");
        t.final_presentation = Some(id.clone());
        t.verdict = None;
        created.push(id.0);
        Ok(())
    }
}
