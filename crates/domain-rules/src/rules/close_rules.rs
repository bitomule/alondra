// implements: task-close
//! How a task ends and what is left of it: completing, cancelling, reopening and releasing it,
//! its cleanup, the work after its merge, its worktrees and the cards of ended tasks.
use super::*;

/// A task ends only once every worktree it made or took has ended.
pub(crate) fn no_open_worktrees(domain: &DomainState, task: &TaskId) -> Result<()> {
    match domain.task(task)?.open_worktrees().next() {
        Some((path, _)) => fail("worktrees_open", &format!("Task {task} still has its worktree {path}: it ends only once each of its worktrees is removed")),
        None => Ok(()),
    }
}

/// An Agent works on one Task at a time: the other non-terminal Task it holds, if any.
/// What the next node of a task whose node is being taken from it needs of that node.
pub(crate) fn closed_node(domain: &DomainState, task: &TaskId, cwd: Option<String>, relaunch: Relaunch) -> ClosedNode {
    let agent = domain.tasks.get(task).and_then(|task| task.agent_id.as_ref());
    let name = agent.and_then(|agent| domain.agents.get(agent)).map(|known| known.name.clone())
        .or_else(|| agent.map(|agent| format!("node/{}", agent.0.chars().take(8).collect::<String>())))
        .unwrap_or_else(|| format!("node/{}", task.0));
    ClosedNode { name, cwd, relaunch }
}

/// The user chose to close the node on the card about its work after the merge: that choice is
/// the fact that ends the work, in the same commit as the answer.
pub(crate) fn settle_post_merge_problem(domain: &mut DomainState, card: &InteractionId, option: &str, lifecycles: &mut Lifecycles) -> Result<()> {
    let Some(i) = domain.interactions.get(card).filter(|i| i.system_card == Some(SystemCard::PostMergeProblem) && i.author == Author::System) else { return Ok(()) };
    let Scope::Task { task_id } = i.scope.clone() else { return Ok(()) };
    if option != POST_MERGE_CLOSE || domain.tasks.get(&task_id).is_none_or(Task::over) {
        return Ok(());
    }
    domain.require_checklist_proof(&domain.tasks[&task_id])?;
    domain.end_post_merge(&task_id, PostMergeEnd::UserDecision, lifecycles)
}

pub(crate) fn retire_cards_of_ended_tasks(domain: &mut DomainState, before: &DomainState, effects: &mut Vec<DomainEffect>) -> Result<()> {
    // A state this rule already swept left no card of an ended task open, so only a card the
    // command wrote, or a card of a task it wrote, can be left open now.
    let written = Written::of(domain, before);
    let swept = before.swept.0;
    let whole = checked() || !swept;
    let reached = |i: &Interaction, task_id: &TaskId| !swept || written.cards.contains(&i.id) || written.tasks.contains(task_id);
    let cards = || domain.interactions.values()
        .filter_map(|i| match &i.scope { Scope::Task { task_id } => Some((task_id, i)), Scope::Orchestrator { .. } => None })
        .filter(|(task_id, i)| whole || reached(i, task_id));
    let mut left: Vec<(TaskId, InteractionId)> = cards()
        .filter(|(task_id, i)| domain.tasks.get(*task_id).is_some_and(|t| t.state.terminal() && !DomainState::winding_down(t)) && left_open(domain, i, task_id))
        .inspect(|(task_id, i)| assert!(reached(i, task_id), "card {} of the ended task {task_id} was left open by no write of the command", i.id))
        .map(|(task_id, i)| (task_id.clone(), i.id.clone()))
        .collect();
    left.sort();
    let stale_notices: Vec<InteractionId> = cards()
        .filter(|(_, i)| i.author == Author::System && !i.withdrawn && matches!(i.system_card, Some(SystemCard::EndedUnanswered { .. })))
        .filter(|(task_id, _)| domain.tasks.get(*task_id).is_some_and(|t| t.state == TaskState::Cancelled))
        .inspect(|(task_id, i)| assert!(reached(i, task_id), "notice {} of the cancelled task {task_id} was left by no write of the command", i.id))
        .map(|(_, i)| i.id.clone())
        .collect();
    for notice in stale_notices {
        domain.retire(&notice);
    }
    for (task_id, question) in left {
        domain.retire(&question);
        let q = &domain.interactions[&question];
        if domain.tasks[&task_id].state == TaskState::Cancelled || q.card.kind == CardKind::Review || q.recipient != Recipient::User {
            continue;
        }
        let id = InteractionId(format!("{ENDED_UNANSWERED_PREFIX}{}", question.0));
        if domain.interactions.contains_key(&id) {
            continue;
        }
        let need = clip(&format!("No longer waits for your answer: {}", q.card.effective_title()), CardSpec::NEED_MAX);
        let why = clip("The work was finished before you answered", CardSpec::WHY_MAX);
        let body = q.card.content.as_ref().map_or_else(|| q.body.clone(), |c| c.body.clone());
        let card = CardSpec::new(CardKind::Know, need).why(&why).content(ContentKind::Report, &body);
        let interaction = Interaction {
            attachments: vec![],
            id: id.clone(),
            scope: Scope::Task { task_id: task_id.clone() },
            author: Author::System,
            recipient: Recipient::User,
            body,
            blocking: false,
            subject: None,
            payload: InteractionPayload::Information { read_by: BTreeSet::new() },
            revision: domain.revision + 1,
            order: domain.revision + 1,
            withdrawn: false,
            card,
            clarification: None, snoozed_until: None, resurfaced_at_revision: None,
            system_card: Some(SystemCard::EndedUnanswered { question: question.clone() }), shortened: false,
        };
        domain.insert_system_card(interaction)?;
        effects.push(DomainEffect::NotifyUser { task_id: Some(task_id), interaction_id: id });
    }
    Ok(())
}

/// The cleanup of `task_id` is confirmed: Alondra closes its node and its worktrees, those in
/// `discard` as they are.
pub(crate) fn confirm_cleanup(domain: &mut DomainState, task_id: &TaskId, discard: &[String], lifecycles: &mut Lifecycles) -> Result<()> {
    let revision = domain.revision + 1;
    let task = domain.tasks.get_mut(task_id).unwrap();
    for path in discard {
        if let Some(worktree) = task.worktrees.get_mut(path).filter(|worktree| worktree.end.is_none()) {
            worktree.discard = true;
        }
    }
    task.wrap_up.cleaned_at = Some(revision);
    domain.end_post_merge(task_id, PostMergeEnd::Cleanup, lifecycles)?;
    domain.drain(task_id, lifecycles, |owed| matches!(owed, Drained::Cleanup { .. }))?;
    domain.reconcile_recovery_cards(task_id, lifecycles)
}

/// Asks the node of every task whose delivery just settled to clean up, and forgets the
/// request of one whose delivery is no longer settled. A task a move left without a node is asked
/// too: the request waits for the node it starts next.
pub(crate) fn wrap_up_step(domain: &mut DomainState, effects: &mut Vec<DomainEffect>, lifecycles: &mut Lifecycles) -> Result<()> {
    let revision = domain.revision + 1;
    let cards = TaskCards::new(domain);
    let ids: Vec<TaskId> = domain.open_tasks()
        .filter(|t| !cards.blockers(&t.id) && !cards.unanswered(&t.id) && domain.open_action_run(&t.id).is_none())
        .map(|t| t.id.clone())
        .collect();
    let mut told = false;
    for id in ids {
        let t = &domain.tasks[&id];
        let finished = domain.finished(t);
        let moved = finished && owes_work_with_no_node(domain, t, lifecycles)?;
        if moved || (finished && domain.wraps_up(t) && t.wrap_up.asked_at.is_none()) {
            let agent_id = t.agent_id.clone();
            let message = match &t.wrap_up.post_merge_work {
                Some(work) => post_merge_reminder(&t.title, &t.id, &work.reason),
                None => match domain.require_checklist_proof(t) {
                    Err(error) => error.message,
                    Ok(()) => cleanup_request(&t.title, &t.id, &t.open_worktrees().map(|(path, _)| path.as_str()).collect::<Vec<_>>()),
                },
            };
            let wrap_up = &mut domain.tasks.get_mut(&id).unwrap().wrap_up;
            wrap_up.asked_at = Some(revision);
            wrap_up.cleanup_turn = None;
            match agent_id {
                Some(agent_id) => effects.push(DomainEffect::NotifyAgent { agent_id, task_id: Some(id), interaction_id: None, message }),
                None => {
                    domain.tell_task(&id, message, lifecycles)?;
                    told = true;
                }
            }
        } else if !finished && (t.wrap_up.asked_at.is_some() || t.wrap_up.cleaned_at.is_some()) {
            let wrap_up = &mut domain.tasks.get_mut(&id).unwrap().wrap_up;
            wrap_up.asked_at = None;
            wrap_up.cleaned_at = None;
            wrap_up.cleanup_turn = None;
            wrap_up.left_undone.clear();
        }
    }
    if told {
        domain.derive_states();
    }
    Ok(())
}

/// Whether the settled task `t` still owes work and nothing would start a node for it: a move ended
/// its execution, no input waits for the next one, and no card or other task holds it.
fn owes_work_with_no_node(domain: &DomainState, t: &Task, lifecycles: &mut Lifecycles) -> Result<bool> {
    if t.agent_id.is_some() || t.paused_in_queue.is_some() || domain.waiting_after_merge(t).is_some()
        || (t.wrap_up.post_merge_work.is_none() && domain.checklist_owed(t).is_empty()) {
        return Ok(false);
    }
    let lifecycle = domain.lifecycle(lifecycles, &t.id)?;
    Ok(lifecycle.phase() == alondra_domain::TaskPhase::Delivered && lifecycle.execution().is_none()
        && lifecycle.pending_inputs().is_empty() && lifecycle.cards().is_empty())
}

/// A reviewer whose blocked tasks are all over (cancelled, merged outside, finished) has
/// nothing left to review: it is cancelled, its node told, and its delivery never reaches the
/// user.
pub(crate) fn cancel_orphan_reviewers(domain: &mut DomainState, effects: &mut Vec<DomainEffect>, lifecycles: &mut Lifecycles) -> Result<bool> {
    let orphans: Vec<TaskId> = domain
        .open_tasks()
        .filter(|b| !b.blocks.is_empty() && !domain.finished(b))
        .filter(|b| b.pending_user_inputs.is_empty())
        .filter(|b| !b.blocks.iter().any(|a| domain.tasks.get(a).is_some_and(|a| !a.over() && !domain.finished(a))))
        .map(|b| b.id.clone())
        .collect();
    for id in &orphans {
        domain.cancel(id, effects, lifecycles)?;
    }
    Ok(!orphans.is_empty())
}

/// Records `path`, the worktree of another repository a node names when it registers a pull
/// request, as the task's: the daemon already checked it with git before the command came here.
pub(crate) fn take_named_worktree(domain: &mut DomainState, task_id: &TaskId, path: &str, branch: Option<&str>) -> Result<()> {
    let refused = |why: String| refuse("pr_worktree_refused", "worktree", &format!(
        "Nothing was registered: {path} cannot be this task's worktree of the pull request's repository: {why}. \
         Give the path of the worktree you made of that repository, on the pull request's branch."));
    if !path.starts_with('/') {
        return refused("it is not an absolute path".into());
    }
    if branch.is_none() {
        return refused("the branch of the pull request is needed to check it: send it in branch".into());
    }
    if let Some(holder) = domain.worktree_held_by_other(path, task_id) {
        return refused(format!("task {} holds it", holder.0));
    }
    domain.task(task_id)?;
    let worktrees = &mut domain.tasks.get_mut(task_id).unwrap().worktrees;
    match worktrees.get_mut(path) {
        Some(known) if known.end.is_none() => known.branch = branch.map(str::to_owned),
        _ => {
            worktrees.insert(path.to_owned(), TaskWorktree { origin: WorktreeOrigin::Entered, branch: branch.map(str::to_owned), discard: false, end: None });
        }
    }
    Ok(())
}

pub(crate) fn complete_task(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, presentation_id: &InteractionId, lifecycles: &mut Lifecycles) -> Result<()> {
    if matches!(actor, Actor::Agent { .. }) {
        return fail("forbidden", ALONDRA_MERGES);
    }
    system(actor)?;
    domain.active(task_id)?;
    let (p, t, targets) = domain.presentation(presentation_id)?;
    if &t.id != task_id {
        return fail("forbidden", "Presentation belongs to another Task");
    };
    let auto_merged = domain.requests.get(&t.request_id).is_some_and(|r| r.auto_merge)
        && matches!(&p.payload, InteractionPayload::Delivery { acceptance: None, feedback, .. } if feedback.is_empty())
        && targets.iter().any(|x| matches!(x, DeliveryTarget::PullRequest { .. }));
    if !domain.accepted(p) && !auto_merged {
        return fail(
            if matches!(&p.payload, InteractionPayload::Delivery { acceptance: Some(a), feedback, .. }
                if !a.valid && feedback.last().is_some_and(|f| f.at_revision > a.at_revision))
            {
                "acceptance_stale"
            } else {
                "acceptance_missing"
            },
            "Current delivery needs valid user acceptance",
        );
    };
    if domain.pending_reply(p, &FeedbackTarget::Delivery) {
        return fail("pending_user_reply", "A reply still needs a final delivery before completing the task");
    }
    domain.completable(t, targets, domain.accepted(p))?;
    if !domain.wraps_up(t) && !domain.unanswered(task_id) {
        domain.finish_task(task_id, lifecycles)?;
    }
    Ok(())
}

pub(crate) fn cancel_task(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, effects: &mut Vec<DomainEffect>, lifecycles: &mut Lifecycles) -> Result<()> {
    domain.cancel_guard(actor, task_id)?;
    domain.close_task(actor, task_id, effects, lifecycles)?;
    Ok(())
}

pub(crate) fn absorb_task(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, into_task: &TaskId, effects: &mut Vec<DomainEffect>, lifecycles: &mut Lifecycles) -> Result<()> {
    domain.manager(actor)?;
    domain.active(task_id)?;
    domain.active(into_task)?;
    domain.not_ending(into_task)?;
    if task_id == into_task || outcome_tasks(domain, domain.task(into_task)?).iter().any(|task| task.id == *task_id) {
        return refuse("absorption_cycle", "into_task", "A task cannot absorb itself or form a cycle");
    }
    if domain.open_pr_of(task_id).is_some() {
        return refuse("open_pr", "task_id", "Resolve the original task's open PR before moving its work");
    }
    domain.cancel_guard(actor, task_id)?;
    domain.close_task(actor, task_id, effects, lifecycles)?;
    domain.task_absorptions.insert(task_id.clone(), into_task.clone());
    Ok(())
}

pub(crate) fn adopt_open_pr(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, pr_id: &PrId, branch: &String, status: &OpenPrStatus,
    effects: &mut Vec<DomainEffect>, created: &mut Vec<String>, lifecycles: &mut Lifecycles) -> Result<()> {
    system(actor)?;
    nonempty(branch)?;
    if domain.branch_has_live_task(branch) { return Ok(()); }
    domain.not_continued(task_id)?;
    if !domain.task(task_id)?.state.terminal() {
        return fail("task_not_active", "Only a closed task's PR can be adopted");
    }
    if matches!(domain.task(task_id)?.open_pr, Some(OpenPrPending::Close { .. })) { return Ok(()); }
    if domain.pull_requests.get(pr_id).is_none_or(|pr| pr.task_id != *task_id) {
        return fail("not_found", "The PR is not registered by that task");
    }
    let t = domain.tasks.get_mut(task_id).unwrap();
    if t.pr_id.as_ref() != Some(pr_id) {
        if let Some(previous) = t.pr_id.replace(pr_id.clone()) {
            t.later_prs.retain(|id| id != pr_id);
            t.later_prs.push(previous);
        }
    }
    let request = domain.task(task_id)?.request_id.clone();
    let request = domain.requests.get_mut(&request).expect("the task's request exists");
    request.closed = false;
    request.withdrawn = false;
    request.answer = None;
    request.cleared = false;
    domain.invalidate(task_id);
    let t = domain.tasks.get_mut(task_id).unwrap();
    let result = match &t.stall_closing {
        Some(StallClosing::Settled { result }) => Some(result.clone()),
        _ => None,
    };
    t.archived = false;
    t.stall_closing = None;
    t.wrap_up = WrapUp::default();
    t.final_presentation = None;
    t.open_pr = Some(OpenPrPending::Deliver { result, unvalidated: false });
    domain.decide(lifecycles, task_id, LifecycleRecord::Reopened { input: domain.next_input(task_id) })?;
    settle_open_pr(domain, actor, task_id, status, Some(pr_id), effects, created, lifecycles)?;
    Ok(())
}

pub(crate) fn reopen_task(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, lifecycles: &mut Lifecycles) -> Result<()> {
    domain.not_continued(task_id)?;
    domain.reopen_guard(actor, task_id)?;
    domain.invalidate(task_id);
    let t = domain.tasks.get_mut(task_id).unwrap();
    t.archived = false;
    t.stall_closing = None;
    t.open_pr = None;
    t.wrap_up = WrapUp::default();
    let record = LifecycleRecord::Reopened { input: domain.next_input(task_id) };
    domain.decide(lifecycles, task_id, record)?;
    domain.tasks.get_mut(task_id).unwrap().final_presentation = None;
    Ok(())
}

pub(crate) fn confirm_cleanup_command(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, discard: &Vec<String>, not_done: &Vec<PointNotDone>,
    effects: &mut Vec<DomainEffect>, created: &mut Vec<String>, lifecycles: &mut Lifecycles) -> Result<()> {
    let t = domain.assigned(actor, task_id)?;
    if !t.pending_user_inputs.is_empty() {
        return fail("pending_user_message", "A user message still needs a final delivery before cleanup");
    }
    if t.final_presentation.as_ref().and_then(|id| domain.interactions.get(id)).is_some_and(|p| domain.pending_reply(p, &FeedbackTarget::Delivery)) {
        return fail("pending_user_reply", "A reply still needs a final delivery before cleanup");
    }
    if t.wrap_up.asked_at.is_none() && !(t.ending() && t.open_worktrees().next().is_some()) {
        return fail("not_closing", &format!(
            "Task {} is not closing, so there is nothing to clean up yet: deliver your result with present_result first.", task_id.0));
    }
    if !t.cancelled() && t.ending != Some(TaskEnding::Cancelling) {
        if not_done.is_empty() { domain.require_checklist_proof(t)?; } else { undone_points_account(domain, task_id, not_done)?; }
    }
    if let Some(path) = discard.iter().find(|path| t.worktrees.get(*path).is_none_or(|w| w.end.is_some())) {
        return fail("not_found", &format!(
            "{path} is not a worktree of task {} that still exists: discard only the worktrees Alondra named.", task_id.0));
    }
    if not_done.is_empty() {
        confirm_cleanup(domain, task_id, discard, lifecycles)?;
    } else {
        ask_to_leave_undone(domain, task_id, not_done, discard, effects, created)?;
    }
    Ok(())
}

pub(crate) fn declare_post_merge_work(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, reason: &Option<String>, waits_for: &Vec<WaitTarget>,
    lifecycles: &mut Lifecycles) -> Result<()> {
    role_allows(domain, actor, task_id, RoleTool::PostMergeWork)?;
    let task = domain.assigned(actor, task_id)?;
    let declared_at = domain.revision + 1;
    let work = reason.as_deref().map(str::trim).filter(|reason| !reason.is_empty())
        .map(|reason| PostMergeWork { reason: clip(reason, POST_MERGE_WORK_MAX), declared_at, turn_since: false });
    if work.is_none() && task.final_presentation.is_some() && !task.cancelled() && task.ending != Some(TaskEnding::Cancelling) {
        domain.require_checklist_proof(task)?;
    }
    let waited = wait_targets(domain, task_id, waits_for, work.is_some())?;
    match work {
        Some(work) => domain.declare_post_merge(task_id, work, lifecycles)?,
        None => domain.end_post_merge(task_id, PostMergeEnd::NodeDeclaredEnd, lifecycles)?,
    }
    if !waited.is_empty() {
        domain.invalidate(task_id);
        domain.tasks.get_mut(task_id).unwrap().dependencies.extend(waited);
        domain.dependency_graph()?;
    }
    Ok(())
}

pub(crate) fn record_node_end(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, end: &NodeEnd, agent_id: &Option<AgentId>, lifecycles: &mut Lifecycles) -> Result<()> {
    system(actor)?;
    let t = domain.task(task_id)?;
    if agent_id.as_ref().is_some_and(|node| t.agent_id.as_ref() != Some(node)) {
        return fail("conflict", "The task has another node by now");
    }
    match t.wrap_up.node {
        Some(recorded) if recorded == *end => return Ok(()),
        Some(_) => return fail("conflict", "node end already recorded"),
        None => {}
    }
    if t.ending() && t.agent_id.is_none() {
        return fail("not_closing", &format!("Task {} has no node: its cleanup is the receipt", task_id.0));
    }
    let closing = domain.in_cleanup(t) && domain.wraps_up(t)
        && (t.cancelled() || t.ending == Some(TaskEnding::Cancelling) || domain.checklist_owed(t).is_empty());
    if !closing && !t.state.terminal() && !t.ending() {
        if matches!(end, NodeEnd::Closed | NodeEnd::Gone) && t.agent_id.is_some() {
            let node = closed_node(domain, task_id, None, Relaunch::ByItself);
            domain.end_post_merge(task_id, PostMergeEnd::SessionOver, lifecycles)?;
            domain.release(task_id, lifecycles)?;
            let task = domain.tasks.get_mut(task_id).unwrap();
            task.wrap_up = WrapUp::default();
            task.released = Some(node);
            return Ok(());
        }
        return fail("not_closing", &format!("Task {} is not closing", task_id.0));
    }
    let fact = match end {
        NodeEnd::Gone => PostMergeEnd::SessionOver,
        NodeEnd::KeptByUser | NodeEnd::UsersOwn => PostMergeEnd::UserDecision,
        NodeEnd::Closed if t.cancelled() => PostMergeEnd::UserDecision,
        NodeEnd::Closed => {
            if domain.lifecycle(lifecycles, task_id)?.post_merge().is_some() {
                return fail("post_merge_running", &format!(
                    "Task {}'s node still runs work after the merge: only the node, its cleanup or the user ends it, never Alondra closing it", task_id.0));
            }
            PostMergeEnd::SessionOver
        }
    };
    if matches!(end, NodeEnd::Closed | NodeEnd::Gone) {
        no_open_worktrees(domain, task_id)?;
    }
    domain.end_post_merge(task_id, fact, lifecycles)?;
    let task = domain.tasks.get_mut(task_id).unwrap();
    task.wrap_up.node = Some(*end);
    if domain.tasks[task_id].ending() {
        domain.drain(task_id, lifecycles, |_| true)?;
    } else if domain.lifecycle(lifecycles, task_id)?.execution().is_some() {
        domain.release(task_id, lifecycles)?;
    }
    Ok(())
}

pub(crate) fn release_task(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, reason: &String, relaunch: &Relaunch, cwd: &Option<String>,
    lifecycles: &mut Lifecycles) -> Result<()> {
    system(actor)?;
    nonempty(reason)?;
    let task = domain.active(task_id)?;
    if task.ending() {
        return fail("task_not_active", "Task is ending: its node is drained by its receipts");
    }
    if task.agent_id.is_none() || task.final_presentation.is_some() {
        return fail("conflict", "Task has no working Agent to release");
    }
    let node = closed_node(domain, task_id, cwd.clone(), *relaunch);
    domain.release(task_id, lifecycles)?;
    domain.tasks.get_mut(task_id).unwrap().released = Some(node);
    Ok(())
}

pub(crate) fn record_task_cleanup(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, lifecycles: &mut Lifecycles) -> Result<()> {
    system(actor)?;
    let t = domain.task(task_id)?;
    if !t.ending() {
        return fail("not_closing", &format!("Task {} is not ending", task_id.0));
    }
    if domain.wraps_up(t) {
        return fail("conflict", "The task still has its node: its end is the receipt");
    }
    no_open_worktrees(domain, task_id)?;
    domain.drain(task_id, lifecycles, |_| true)?;
    Ok(())
}

pub(crate) fn record_task_worktree(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, path: &String, origin: &WorktreeOrigin, branch: &Option<String>) -> Result<()> {
    system(actor)?;
    nonempty(path)?;
    if !path.starts_with('/') {
        return fail("invalid_input", "A worktree path is absolute");
    }
    if domain.task(task_id)?.state.terminal() {
        return fail("task_not_active", &format!("Task {} has ended", task_id.0));
    }
    let worktrees = &mut domain.tasks.get_mut(task_id).unwrap().worktrees;
    match worktrees.get_mut(path) {
        Some(known) if known.end.is_none() => {
            if branch.is_some() {
                known.branch = branch.clone();
            }
        }
        _ => {
            worktrees.insert(path.clone(), TaskWorktree { origin: *origin, branch: branch.clone(), discard: false, end: None });
        }
    }
    Ok(())
}

pub(crate) fn release_task_worktree(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, path: &String, end: &WorktreeEnd) -> Result<()> {
    system(actor)?;
    let t = domain.task(task_id)?;
    match t.worktrees.get(path) {
        // A worktree found only when the task ends is recorded with how it ended.
        None if *end != WorktreeEnd::HandedOver && (t.state.terminal() || t.ending() || t.wrap_up.asked_at.is_some()) => {
            domain.tasks.get_mut(task_id).unwrap().worktrees.insert(path.clone(), TaskWorktree {
                origin: WorktreeOrigin::Task, branch: None, discard: false, end: Some(*end),
            });
            return Ok(());
        }
        None => return fail("not_found", &format!("{path} is not a worktree of task {}", task_id.0)),
        Some(known) if known.end == Some(*end) => return Ok(()),
        Some(known) if *end == WorktreeEnd::Removed && matches!(known.end, Some(WorktreeEnd::KeptByUser | WorktreeEnd::UsersOwn | WorktreeEnd::ReleasedWhileIdle)) => {}
        Some(known) if matches!(known.end, Some(WorktreeEnd::LeftLocked | WorktreeEnd::UsersOwn)) && *end != WorktreeEnd::ReleasedWhileIdle => {}
        Some(known) if known.end == Some(WorktreeEnd::ReleasedWhileIdle) && *end == WorktreeEnd::LeftLocked => {}
        // Kept only because an older release left the session open: nobody chose to keep it.
        Some(known) if known.end == Some(WorktreeEnd::KeptByUser) && t.wrap_up.node == Some(NodeEnd::KeptByUser)
            && matches!(end, WorktreeEnd::UsersOwn | WorktreeEnd::HandedOver | WorktreeEnd::LeftLocked) => {}
        Some(known) if known.end.is_some() => return fail("conflict", "The worktree already ended"),
        Some(_) => {}
    }
    if *end == WorktreeEnd::ReleasedWhileIdle && (t.state.terminal() || t.ending()) {
        return fail("conflict", &format!("Task {} is ending: its worktrees end with it", task_id.0));
    }
    if *end == WorktreeEnd::LeftLocked && !(t.state.terminal() || t.ending() || t.wrap_up.asked_at.is_some()) {
        return fail("conflict", &format!("Task {} is not ending: its worktree stays its own, locked or not", task_id.0));
    }
    if *end == WorktreeEnd::HandedOver && domain.worktree_held_by_other(path, task_id).is_none() {
        return fail("conflict", &format!("No other open task works in {path}, so it cannot be handed over"));
    }
    domain.tasks.get_mut(task_id).unwrap().worktrees.get_mut(path).unwrap().end = Some(*end);
    Ok(())
}

pub(crate) fn move_task_worktree(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, path: &String, to: &String) -> Result<()> {
    system(actor)?;
    if !to.starts_with('/') || path == to {
        return fail("invalid_input", "A worktree moves to another absolute path");
    }
    let t = domain.task(task_id)?;
    if t.over() || t.ending() {
        return fail("conflict", &format!("Task {} is ending: its worktrees end with it", task_id.0));
    }
    if t.agent_id.is_some() && !domain.lifecycle_of(task_id)?.host_released() {
        return fail("conflict", &format!("A node has task {}: its worktree moves once it has none", task_id.0));
    }
    if domain.commands_use_worktree(task_id) {
        return fail("conflict", &format!("A command of task {} uses its worktree", task_id.0));
    }
    let Some(known) = t.worktrees.get(path).filter(|known| matches!(known.end, None | Some(WorktreeEnd::ReleasedWhileIdle))) else {
        return fail("not_found", &format!("{path} is not a worktree task {} has", task_id.0));
    };
    if t.worktrees.get(to).is_some_and(|there| there.end.is_none()) || domain.worktree_held_by_other(path, task_id).or(domain.worktree_held_by_other(to, task_id)).is_some() {
        return fail("conflict", &format!("Another worktree or task is in the way of moving {path} to {to}"));
    }
    let moved = known.clone();
    let worktrees = &mut domain.tasks.get_mut(task_id).unwrap().worktrees;
    worktrees.get_mut(path).unwrap().end = Some(WorktreeEnd::Removed);
    worktrees.insert(to.clone(), moved);
    Ok(())
}
