// implements: task-close
//! The path of one command: the checks around `apply` and the passes every command runs after it.
use super::*;

/// A Request is closed or cleared only while none of its Tasks is open: a Task that starts again (a reply
/// after its merge, a reopening) takes its Request back, so open work never sits under a Request the
/// lists consider completed.
pub(crate) fn reopen_requests_with_open_tasks(domain: &mut DomainState) {
    let ended: BTreeSet<RequestId> = domain.open_tasks().filter_map(|task| domain.requests.get(&task.request_id))
        .filter(|request| request.closed || request.cleared)
        .map(|request| request.id.clone()).collect();
    for id in ended {
        let request = domain.requests.get_mut(&id).expect("found above");
        request.closed = false;
        request.withdrawn = false;
        request.answer = None;
        request.cleared = false;
    }
}

/// A message to the orchestrator that made tasks is done once the last of them ends: nobody
/// is left to close it, since `close_request` waits for its tasks.
pub(crate) fn close_finished_messages(domain: &mut DomainState) {
    for id in open_requests_with_every_task_over(domain) {
        if domain.requests[&id].message {
            domain.requests.get_mut(&id).expect("listed above").closed = true;
        }
    }
}

/// A request whose tasks just ended closes by itself when they built every approved plan it
/// holds, its Done card summing up each task's final result. Without a plan, or with a point
/// of one no finished task delivered, it stays for the orchestrator.
pub(crate) fn close_delivered_plans(domain: &mut DomainState, before: &DomainState, created: &mut Vec<String>, effects: &mut Vec<DomainEffect>) -> Result<()> {
    let ended_before = open_requests_with_every_task_over(&before);
    for request_id in open_requests_with_every_task_over(domain) {
        if ended_before.contains(&request_id) {
            continue;
        }
        if let Some(summary) = delivered_plans_summary(domain, &request_id) {
            close_request(domain, &request_id, Some(&summary), false, None, None, created, effects)?;
        }
    }
    Ok(())
}

/// What each task of the request delivered, when every one of them finished and together they
/// marked done every point of every plan approved for it.
pub(crate) fn delivered_plans_summary(domain: &DomainState, request: &RequestId) -> Option<String> {
    let mut tasks = domain.tasks_of_request(request);
    let carried_on: BTreeSet<&TaskId> = tasks.iter().filter_map(|t| t.continues.as_ref()).collect();
    tasks.retain(|t| !carried_on.contains(&t.id));
    if tasks.iter().any(|t| t.state != TaskState::Done) {
        return None;
    }
    let held: Vec<(&Task, &Checklist)> = tasks.iter().filter_map(|t| domain.checklists.get(&t.id).map(|c| (*t, c))).collect();
    let mut plans: BTreeSet<&InteractionId> = held.iter().map(|(_, c)| &c.plan).collect();
    plans.extend(domain.request_plans.get(request).map(|approved| &approved.presentation_id));
    if plans.is_empty() {
        return None;
    }
    for plan in plans {
        let mut holders = held.iter().filter(|(_, c)| &c.plan == plan).peekable();
        holders.peek()?;
        if !holders.all(|(t, c)| marked_every_point(domain, t, c)) {
            return None;
        }
    }
    tasks.sort_by_key(|t| t.revision);
    let lines: Vec<String> = tasks.iter().filter_map(|t| {
        let result = domain.interactions.get(t.final_presentation.as_ref()?)?;
        let said = result.card.content.as_ref().and_then(|c| c.summary.as_deref()).map(str::trim).filter(|s| !s.is_empty())
            .map_or_else(|| body_title(&result.body).trim_start_matches('#').trim().to_owned(), str::to_owned);
        Some(if said.is_empty() { t.title.clone() } else { format!("{}: {said}", t.title) })
    }).collect();
    Some(lines.join("\n")).filter(|summary| !summary.is_empty())
}

/// Open Requests that have Tasks and none of them still open: only the orchestrator moves them
/// on, by closing them or creating their next Tasks.
pub(crate) fn open_requests_with_every_task_over(domain: &DomainState) -> BTreeSet<RequestId> {
    let with_open_task: BTreeSet<&RequestId> = domain.open_tasks().map(|task| &task.request_id).collect();
    // Continuations belong to the same request; only an absorption needs to resolve work outside it.
    let ended = |task: &&Task| task.over()
        && (!domain.task_absorptions.contains_key(&task.id) || outcome_tasks(domain, task).iter().all(|task| task.over()));
    domain.open_requests()
        .filter(|request| !with_open_task.contains(&request.id))
        .filter(|request| {
            let tasks = domain.tasks_of_request(&request.id);
            !tasks.is_empty() && tasks.iter().all(ended)
        })
        .map(|request| request.id.clone())
        .collect()
}

/// A node that waited on other Tasks goes on by itself once they are done: nobody has to
/// tell it, and it is told once, by the command that ended the wait, or by the one that gives it
/// back its delivery when the wait ended while that delivery needed nothing of it: an accepted
/// delivery waits for its merge in the same state as a task that waits for others. `told` was
/// already told what changed by the command itself.
pub(crate) fn resume_waiting_nodes(domain: &mut DomainState, before: &DomainState, told: Option<&TaskId>, effects: &mut Vec<DomainEffect>) {
    let revision = domain.revision + 1;
    let mut restamped = vec![];
    let mut notified = vec![];
    let mut to_tell_later = vec![];
    // Only a task that waited before the command can resume.
    for b in before.unsettled_tasks().filter(|b| b.state == TaskState::WaitingDependency) {
        let Some(t) = domain.tasks.get(&b.id) else { continue };
        if told == Some(&t.id) || (t.dependencies.is_empty() && untold_waits(t).next().is_none()) {
            continue;
        }
        let waited = before.unmet_dependency_ids(b);
        let waited_for_others = !waited.is_empty() || before.has_work_before_delivery(b) || before.works_after_merge(b);
        if !waited_for_others && t.ended_task_waits.values().all(|ended| ended.told) {
            continue;
        }
        let landed = landed_dependencies(domain, t);
        let message = match &t.wrap_up.post_merge_work {
            Some(work) if domain.works_after_merge(t) => {
                if t.state != TaskState::Running {
                    continue;
                }
                restamped.push(t.id.clone());
                post_merge_wait_over_notice(&t.id, &work.reason, &landed)
            }
            _ if matches!(t.state, TaskState::Running | TaskState::NeedsYou) && t.final_presentation.as_ref()
                .is_none_or(|p| domain.interactions.get(p).is_some_and(|p| domain.handed_back(p).is_some())) =>
                dependencies_done_notice(&landed, domain.branch_update),
            _ => {
                if t.started && domain.unmet_dependency_ids(t).is_empty() {
                    to_tell_later.extend(waited.into_iter().filter(|id| t.dependencies.contains(*id))
                        .filter_map(|id| Some((t.id.clone(), id.clone(), task_wait_result(domain, domain.tasks.get(id)?)))));
                }
                continue;
            }
        };
        let _ = notify(domain, &t.id, None, &message, effects);
        notified.push(t.id.clone());
    }
    for (id, waited, ended) in to_tell_later {
        domain.tasks.get_mut(&id).unwrap().ended_task_waits.entry(waited).or_insert(ended);
    }
    for id in restamped {
        if let Some(work) = domain.tasks.get_mut(&id).and_then(|t| t.wrap_up.post_merge_work.as_mut()) {
            work.declared_at = revision;
        }
    }
    for id in notified {
        for ended in domain.tasks.get_mut(&id).unwrap().ended_task_waits.values_mut() {
            ended.told = true;
        }
    }
}

/// The waits of `t` that ended outside what it still lists, cancelled tasks Alondra took out,
/// whose end its node has not been told.
pub(crate) fn untold_waits(t: &Task) -> impl Iterator<Item = &Landed> {
    t.ended_task_waits.iter()
        .filter(|(id, ended)| !ended.told && !t.dependencies.contains(*id))
        .map(|(_, ended)| ended)
}

/// Why `cancelled` was cancelled, when the command that cancelled it says so.
fn cancel_reason(command: &Command, cancelled: &TaskId) -> Option<String> {
    match command {
        Command::CancelTask { task_id, reason } if task_id == cancelled => reason.clone(),
        Command::SettlePlanReview { task_id, outcome: PlanReviewOutcome::Cancelled { reason }, .. } if task_id == cancelled => Some(reason.clone()),
        _ => None,
    }
}

/// The task that goes on with the work of the cancelled `task`: the one that continues it, past
/// those in the chain that were cancelled too.
pub(crate) fn continuation<'a>(domain: &'a DomainState, task: &TaskId) -> Option<&'a Task> {
    let mut current = task.clone();
    for _ in 0..domain.tasks.len() {
        let next = domain.tasks.values().find(|t| t.continues.as_ref() == Some(&current))?;
        if !next.cancelled() {
            return Some(next);
        }
        current = next.id.clone();
    }
    None
}

/// What the node of a task that still waits is told to do.
const END_TURN_TO_WAIT: &str = "End your turn; Alondra tells you when that wait is over.";

/// A cancelled task never stays as a wait of a started task: Alondra takes it out of its
/// dependencies, and the end of that wait reaches the node with the rest of what it waited for. When another task continues the cancelled one, the wait
/// moves onto it, or ends with its result when it is already over. A state an older version
/// stored with such a wait is repaired by the first command that reads it.
pub(crate) fn take_cancelled_out_of_waits(domain: &mut DomainState, command: &Command, effects: &mut Vec<DomainEffect>) {
    let waits: BTreeSet<(TaskId, TaskId)> = domain.unsettled_tasks()
        .filter(|t| t.started && !t.state.terminal())
        .flat_map(|t| t.dependencies.iter()
            .filter(|id| domain.tasks.get(*id).is_some_and(Task::cancelled))
            .map(|id| (t.id.clone(), id.clone())))
        .collect();
    for (waiting, cancelled) in waits {
        let ended = Landed { reason: cancel_reason(command, &cancelled), ..task_wait_result(domain, &domain.tasks[&cancelled]) };
        let next = continuation(domain, &cancelled).filter(|next| next.id != waiting)
            .map(|next| (next.id.clone(), DomainState::task_wait_finished(next).then(|| task_wait_result(domain, next))));
        domain.invalidate(&waiting);
        let t = domain.tasks.get_mut(&waiting).unwrap();
        t.dependencies.remove(&cancelled);
        match next {
            Some((next, None)) => {
                let before = domain.clone();
                let t = domain.tasks.get_mut(&waiting).unwrap();
                t.dependencies.insert(next.clone());
                t.ended_task_waits.remove(&next);
                if domain.dependency_graph().is_err() {
                    *domain = before;
                    domain.tasks.get_mut(&waiting).unwrap().ended_task_waits.insert(cancelled, ended);
                    continue;
                }
                let title = domain.tasks[&next].title.clone();
                let message = format!("“{}” was cancelled and “{title}” continues it: your task now waits for “{title}”. {END_TURN_TO_WAIT}", ended.title);
                domain.tasks.get_mut(&waiting).unwrap().ended_task_waits.insert(cancelled, Landed { told: true, ..ended });
                let _ = notify(domain, &waiting, None, &message, effects);
            }
            Some((next, Some(over))) => {
                t.ended_task_waits.insert(cancelled, Landed { told: true, ..ended });
                if !t.dependencies.contains(&next) {
                    t.ended_task_waits.insert(next, over);
                }
            }
            None => {
                t.ended_task_waits.insert(cancelled, ended);
            }
        }
    }
}

/// The node of a started task whose dependencies the orchestrator changed is told what changed
/// and why, in the same step: the task it was told of.
pub(crate) fn tell_changed_dependencies(domain: &mut DomainState, before: &DomainState, command: &Command, effects: &mut Vec<DomainEffect>) -> Option<TaskId> {
    let Command::SetDependencies { task_id, reason, .. } = command else { return None };
    let (old, new) = (before.tasks.get(task_id)?, domain.tasks.get(task_id)?);
    if !new.started || new.agent_id.is_none() {
        return None;
    }
    let removed: Vec<TaskId> = old.dependencies.difference(&new.dependencies).cloned().collect();
    let added: Vec<TaskId> = new.dependencies.difference(&old.dependencies).cloned().collect();
    if removed.is_empty() && added.is_empty() {
        return None;
    }
    let names = |ids: &[TaskId]| ids.iter().map(|id| format!("“{}”", domain.tasks.get(id).map_or(id.0.as_str(), |t| t.title.as_str())))
        .collect::<Vec<_>>().join(", ");
    let mut change = vec![];
    if !removed.is_empty() {
        change.push(format!("it no longer waits for {}", names(&removed)));
    }
    if !added.is_empty() {
        let also = if old.dependencies.intersection(&new.dependencies).next().is_some() { "also " } else { "" };
        change.push(format!("it now {also}waits for {}", names(&added)));
    }
    let why = match reason.as_deref().map(str::trim).filter(|reason| !reason.is_empty()) {
        Some(reason) => format!("Why: {}.", reason.trim_end_matches('.')),
        None => "It gave no reason.".to_owned(),
    };
    let next = if domain.unmet_dependency_ids(new).is_empty() { "Go on with your task." } else { END_TURN_TO_WAIT };
    let message = format!("The orchestrator changed what your task waits for: {}. {why}\n{next}", change.join("; "));
    let titles: Vec<(TaskId, String)> = removed.iter().map(|id| (id.clone(), domain.tasks.get(id).map_or_else(|| id.0.clone(), |t| t.title.clone()))).collect();
    let t = domain.tasks.get_mut(task_id).unwrap();
    for (id, title) in titles {
        t.ended_task_waits.entry(id).or_insert_with(|| Landed { title, cancelled: false, result: None, merged_pr: None, reason: None, told: true }).told = true;
    }
    for id in &added {
        t.ended_task_waits.remove(id);
    }
    let _ = notify(domain, task_id, None, &message, effects);
    Some(task_id.clone())
}

/// A request whose tasks the user all cancelled, the last before any node ran it, has nothing
/// for the orchestrator to sum up or follow: it closes as withdrawn.
pub(crate) fn withdraw_cancelled_requests(domain: &mut DomainState, before: &DomainState, actor: &Actor) {
    if !matches!(actor, Actor::User { .. }) {
        return;
    }
    let requests: BTreeSet<RequestId> = domain.tasks.changes_from(&before.tasks).changed.into_iter()
        .filter(|id| domain.tasks[*id].cancelled())
        .filter_map(|id| before.tasks.get(id))
        .filter(|t| !t.cancelled() && !t.started && t.agent_id.is_none())
        .map(|t| t.request_id.clone())
        .collect();
    for request_id in requests {
        if domain.tasks_of_request(&request_id).iter().any(|t| !t.cancelled() || domain.task_absorptions.contains_key(&t.id)) {
            continue;
        }
        if let Some(request) = domain.requests.get_mut(&request_id).filter(|r| !r.closed) {
            request.closed = true;
            request.withdrawn = true;
        }
    }
}

/// A question the task left unanswered when it ended: the user's, or the one its node asked the
/// orchestrator, or a suggestion it sent, which nobody can answer any more.
pub(crate) fn left_open(domain: &DomainState, i: &Interaction, t: &TaskId) -> bool {
    domain.unanswered_card(i, t)
        || (matches!(&i.scope, Scope::Task { task_id } if task_id == t)
            && (DomainState::asks_the_orchestrator(i) || suggests(i))
            && !i.withdrawn
            && matches!(i.payload, InteractionPayload::Question { answer: None, .. }))
}

/// A node that asks the user something after its final delivery takes that delivery back: it
/// leaves the user's queue, the task is in progress again, and the node presents again once it
/// has the answers. A delivery the user accepted or a PR already merged stays.
pub(crate) fn withdraw_deliveries_asked_after(domain: &mut DomainState, effects: &mut Vec<DomainEffect>, lifecycles: &mut Lifecycles) -> Result<()> {
    let cards = TaskCards::new(domain);
    let asked: Vec<(TaskId, InteractionId)> = domain.open_tasks()
        .filter(|t| cards.asked_aside(&t.id))
        .filter_map(|t| {
            let p = domain.interactions.get(t.final_presentation.as_ref()?)?;
            (!domain.accepted(p) && !domain.settled(t, p)).then(|| (t.id.clone(), p.id.clone()))
        })
        .collect();
    for (task_id, delivery) in asked {
        domain.invalidate(&task_id);
        domain.retire(&delivery);
        let told = domain.hand_back(&task_id, &delivery, delivery_withdrawn_for_questions(), lifecycles)?;
        let t = domain.tasks.get_mut(&task_id).unwrap();
        if let Some(agent_id) = t.agent_id.clone().filter(|_| !told) {
            effects.push(DomainEffect::NotifyAgent {
                agent_id, task_id: Some(task_id), interaction_id: None, message: delivery_withdrawn_for_questions(),
            });
        }
    }
    Ok(())
}

/// A final delivery whose pull request got new commits, or whose document got a new revision,
/// could no longer be accepted as presented: it leaves the user's queue and the task is in
/// progress again until its node presents what is current. The revision may come from the
/// node of another task sharing the document, so the node is told. A merged PR settles the
/// delivery instead. A node working on conflicts or changes Alondra handed back already knows
/// the delivery is stale and is on its way to present the new head: the push that moves the
/// head retires the delivery without a second notice, which would only make it present twice.
pub(crate) fn withdraw_deliveries_behind_their_targets(domain: &mut DomainState, effects: &mut Vec<DomainEffect>, lifecycles: &mut Lifecycles) -> Result<()> {
    let behind: Vec<(TaskId, InteractionId, String, bool)> = domain.open_tasks()
        .filter_map(|t| {
            let p = domain.interactions.get(t.final_presentation.as_ref()?)?;
            let sent_back = matches!(domain.handed_back(p), Some(Instruction::Conflicts | Instruction::Changes));
            let InteractionPayload::Delivery { targets, .. } = &p.payload else { return None };
            if p.withdrawn || domain.settled(t, p) {
                return None;
            }
            targets.iter().find_map(|target| match target {
                DeliveryTarget::PullRequest { pr_id, head } => domain.pull_requests.get(pr_id).filter(|pr| pr.state != PrState::Closed).and_then(|pr| {
                    let rebased = t.gated() && t.validation.reading_of(head, false).is_some_and(|reading| !domain.read_against_its_base(reading, pr));
                    if pr.head != *head { Some(delivery_withdrawn_behind_pr(pr.number)) } else { rebased.then(|| delivery_withdrawn_base_moved(pr.number, &pr.base)) }
                }),
                DeliveryTarget::DocumentRevision { document_id, revision_id } => domain.documents.get(document_id)
                    .filter(|d| d.current_revision != *revision_id)
                    .map(|d| delivery_withdrawn_behind_document(&d.title)),
                DeliveryTarget::Text { .. } => None,
            }).map(|notice| (t.id.clone(), p.id.clone(), notice, sent_back))
        })
        .collect();
    for (task_id, delivery, notice, sent_back) in behind {
        let moved = domain.tasks.get(&task_id).and_then(|task| domain.open_prs(task).next()).map(|pr| pr.head.clone());
        let notice = moved.and_then(|head| validated_head_moved(domain, &task_id, &head)).unwrap_or(notice);
        domain.invalidate(&task_id);
        domain.retire(&delivery);
        let working = matches!(domain.lifecycle(lifecycles, &task_id)?.activity(), alondra_domain::ActivityView::Working);
        let quiet = sent_back && working;
        let unheard = quiet.then(|| domain.next_input(&task_id));
        let told = domain.hand_back(&task_id, &delivery, notice.clone(), lifecycles)?;
        if let Some(unheard) = unheard {
            domain.consume_replacement_notice(&task_id, unheard, lifecycles)?;
        }
        let t = domain.tasks.get_mut(&task_id).unwrap();
        if let Some(agent_id) = t.agent_id.clone().filter(|_| !told && !quiet) {
            effects.push(DomainEffect::NotifyAgent { agent_id, task_id: Some(task_id), interaction_id: None, message: notice });
        }
    }
    Ok(())
}

/// A validator that delivered can record nothing more, so once its pull request's commit owes
/// validations, accepted or not, the work goes back to an implementer with what is owed.
pub(crate) fn return_work_owed_without_a_round(domain: &mut DomainState, effects: &mut Vec<DomainEffect>, lifecycles: &mut Lifecycles) -> Result<()> {
    let owing: Vec<(TaskId, FeedbackTarget, MergeFailure)> = domain.open_tasks().filter_map(|task| {
        let (pr, reading) = domain.owed_without_a_round(task)?;
        let owed: Vec<String> = reading.owed.iter().map(|item| item.subject.clone()).collect();
        let reason = format!("at {} {}", pr.head, expired_entries(&owed).trim_end_matches('.'));
        Some((task.id.clone(), FeedbackTarget::PullRequest { pr_id: pr.id.clone(), head: pr.head.clone() }, MergeFailure { number: pr.number, reason }))
    }).collect();
    for (task_id, target, failure) in owing {
        return_to_implementer(domain, &task_id);
        let Some(delivery) = domain.tasks[&task_id].final_presentation.clone() else {
            let input = domain.next_input(&task_id);
            domain.decide(lifecycles, &task_id, LifecycleRecord::Told { input, text: Some(stage_input(ExecutionRole::Implementer)), answers: None })?;
            continue;
        };
        let notice = format!("Pull request #{} cannot be merged yet: {}. An implementer takes it over.", failure.number, failure.reason);
        domain.invalidate(&task_id);
        let at_revision = domain.revision + 1;
        if let Some(InteractionPayload::Delivery { feedback, .. }) = domain.interactions.get_mut(&delivery).map(|card| &mut card.payload) {
            feedback.push(Feedback { target, reply_window_start: None, attachments: vec![], user_id: Feedback::ALONDRA.into(), body: notice.clone(), at_revision,
                instruction: Instruction::Conflicts, merge_failure: Some(failure) });
        }
        domain.retire(&delivery);
        if !domain.hand_back(&task_id, &delivery, notice.clone(), lifecycles)? {
            notify(domain, &task_id, None, &notice, effects)?;
        }
    }
    Ok(())
}

/// A node that opens a pull request while it closes a task the user accepted, with nothing merged,
/// leaves work nobody reviewed: the acceptance never covered it, and nothing would ever merge or
/// close it. The task is in progress again until its node presents that pull request.
pub(crate) fn go_on_with_prs_opened_after_acceptance(domain: &mut DomainState, before: &DomainState, effects: &mut Vec<DomainEffect>, lifecycles: &mut Lifecycles) -> Result<()> {
    let opened: Vec<(TaskId, InteractionId, String)> = domain.open_tasks()
        .filter_map(|t| {
            let p = domain.interactions.get(t.final_presentation.as_ref()?)?;
            let pr = domain.undelivered_pr(t)?;
            (before.tasks.get(&t.id).is_some_and(|earlier| before.finished(earlier)) && !domain.merged_delivery(p))
                .then(|| (t.id.clone(), p.id.clone(), opened_after_acceptance(pr.number)))
        })
        .collect();
    for (task_id, delivery, notice) in opened {
        domain.invalidate(&task_id);
        domain.retire(&delivery);
        if !domain.hand_back(&task_id, &delivery, notice.clone(), lifecycles)? {
            notify(domain, &task_id, None, &notice, effects)?;
        }
    }
    Ok(())
}

/// A card that replaces the current final delivery withdraws it as `Withdraw` does: the task is
/// in progress again, never left delivered with nothing for the user to act on.
pub(crate) fn hand_back_replaced_deliveries(domain: &mut DomainState, lifecycles: &mut Lifecycles) -> Result<()> {
    let replaced: Vec<(TaskId, InteractionId)> = domain.open_tasks()
        .filter_map(|t| {
            let p = domain.interactions.get(t.final_presentation.as_ref()?)?;
            p.withdrawn.then(|| (t.id.clone(), p.id.clone()))
        })
        .collect();
    for (task_id, delivery) in replaced {
        domain.invalidate(&task_id);
        domain.hand_back(&task_id, &delivery, delivery_withdrawn(), lifecycles)?;
    }
    Ok(())
}

/// The cards of a task that ended leave the user's queue. A cancelled task takes them away in
/// silence: the user stopped the work, so nothing it asked matters any more. A task that ended
/// with its work done tells the user once about a question it left behind, unless it only
/// asked to approve a plan or document for work that is already done. What the node of a
/// cancelled task asks while it still winds down is about that ending, such as work it cannot
/// leave as it is: it stays with the user until the node is gone.
/// What the user allowed in a task lasts only while it is open.
pub(crate) fn forget_what_ended_tasks_allowed(domain: &mut DomainState) {
    let over: Vec<TaskId> = domain.unsettled_tasks().filter(|task| task.over() && !task.allowed.is_empty()).map(|task| task.id.clone()).collect();
    for id in over {
        domain.tasks.get_mut(&id).expect("listed above").allowed.clear();
    }
}

/// The tasks and cards a command has written so far: those of `next` that differ from `before`.
pub(crate) struct Written {
    pub tasks: BTreeSet<TaskId>,
    pub cards: BTreeSet<InteractionId>,
}

impl Written {
    pub(crate) fn of(next: &DomainState, before: &DomainState) -> Self {
        let tasks = next.tasks.changes_from(&before.tasks);
        let cards = next.interactions.changes_from(&before.interactions);
        Self {
            tasks: tasks.changed.into_iter().chain(tasks.removed).cloned().collect(),
            cards: cards.changed.into_iter().chain(cards.removed).cloned().collect(),
        }
    }
}

/// Whether the rules that read only what a command wrote also read the whole domain, to prove
/// that nothing else needed them: in the tests that check the invariants after every command.
pub(crate) fn checked() -> bool {
    cfg!(test) || alondra_domain_model::invariants::checked()
}

/// Tasks whose revision must move: their row, their decisions and
/// deliveries, PR, authorizations, stack readiness, reviews or linked
/// document versions differ in `next`. Information neither blocks nor dates
/// a decision (R07), so it never moves a Task's revision.
pub(crate) fn touched_tasks(domain: &DomainState, next: &DomainState) -> BTreeSet<TaskId> {
    let mut touched: BTreeSet<TaskId> = next.tasks.changes_from(&domain.tasks).changed.into_iter().cloned().collect();
    for id in next.interactions.changes_from(&domain.interactions).changed {
        let interaction = &next.interactions[id];
        if matches!(interaction.payload, InteractionPayload::Information { .. }) {
            continue;
        }
        if let Scope::Task { task_id } = &interaction.scope {
            touched.insert(task_id.clone());
        }
    }
    for id in next.pull_requests.changes_from(&domain.pull_requests).changed {
        touched.insert(next.pull_requests[id].task_id.clone());
    }
    for id in next.merge_authorizations.changes_from(&domain.merge_authorizations).changed {
        touched.insert(next.merge_authorizations[id].task_id.clone());
    }
    for (id, _) in next.pr_checks.iter().filter(|(id, checks)| domain.pr_checks.get(*id) != Some(*checks)) {
        let Some(task) = next.pull_requests.get(id).and_then(|pr| next.tasks.get(&pr.task_id)) else { continue };
        if domain.tasks.get(&task.id).is_some_and(|before| domain.failing_checks(before) != next.failing_checks(task)) {
            touched.insert(task.id.clone());
        }
    }
    for (id, readiness) in &next.stack_readiness {
        if domain.stack_readiness.get(id) != Some(readiness) {
            touched.insert(id.clone());
        }
    }
    for review in &next.document_reviews {
        if !domain.document_reviews.contains(review) {
            touched.insert(review.task_id.clone());
        }
    }
    touched.extend(domain.lifecycle_journal.grown(&next.lifecycle_journal).map(|(id, _)| id.clone()));
    for (id, review) in &next.plan_reviews {
        let before = domain.plan_reviews.get(id);
        touched.extend(review.dependents.iter()
            .filter(|(task, settled)| before.and_then(|b| b.dependents.get(*task)) != Some(*settled))
            .map(|(task, _)| task.clone()));
    }
    for (id, document) in &next.documents {
        if domain.documents.get(id) != Some(document) {
            touched.extend(
                next.tasks
                    .values()
                    .filter(|task| task.documents.contains_key(id))
                    .map(|task| task.id.clone()),
            );
        }
    }
    touched
}

/// Clone, validate, swap: even an error discovered after preparing several changes is atomic.
/// The current state was validated when it was loaded or committed; only the result is checked.
/// Semantic receipts belong to the SQL transaction and are looked up before this method.
pub(crate) fn execute(domain: &mut DomainState, actor: &Actor, envelope: &CommandEnvelope) -> Result<CommandOutcome> {
    let (next, outcome) = transition(domain, actor, envelope)?;
    *domain = next;
    Ok(outcome)
}

/// The state `envelope` leaves and its outcome, decided on a single copy of this one, which
/// stays as it was.
pub(crate) fn transition(domain: &DomainState, actor: &Actor, envelope: &CommandEnvelope) -> Result<(DomainState, CommandOutcome)> {
    let (next, outcome) = prepare_transition(domain, actor, envelope)?;
    crate::invariants::assert_hold(domain, actor, envelope, &next);
    #[cfg(test)]
    crate::invariants::check_every_button();
    #[cfg(test)]
    crate::invariants::assert_declared(domain, &next, &envelope.command);
    Ok((next, outcome))
}

pub(crate) fn prepare_transition(domain: &DomainState, actor: &Actor, envelope: &CommandEnvelope) -> Result<(DomainState, CommandOutcome)> {
    domain.admit(actor, envelope)?;
    let mut next = domain.clone();
    let mut effects = vec![];
    let mut created = vec![];
    let mut lifecycles = Lifecycles::new();
    count_progress(&mut next, actor, envelope.command.taken());
    apply(&mut next, actor, &envelope.command, &mut effects, &mut created, &mut lifecycles)?;
    let told = tell_changed_dependencies(&mut next, domain, &envelope.command, &mut effects);
    take_cancelled_out_of_waits(&mut next, &envelope.command, &mut effects);
    github_wait_rules::drop_waits_nothing_ends(&mut next);
    next.end_lapsed_awaits(&mut effects, &mut lifecycles)?;
    if !matches!(envelope.command, Command::CompactEndedTasks { .. }) {
        retire_replaced_pr_records(&mut next, &mut effects, &mut lifecycles)?;
    }
    withdraw_released_stalls(&mut next, &mut lifecycles)?;
    hand_back_replaced_deliveries(&mut next, &mut lifecycles)?;
    withdraw_deliveries_asked_after(&mut next, &mut effects, &mut lifecycles)?;
    withdraw_deliveries_behind_their_targets(&mut next, &mut effects, &mut lifecycles)?;
    return_work_owed_without_a_round(&mut next, &mut effects, &mut lifecycles)?;
    go_on_with_prs_opened_after_acceptance(&mut next, domain, &mut effects, &mut lifecycles)?;
    if let Command::SubmitFeedback { presentation_id, body, instruction, .. } = &envelope.command
        && approved_plan_build(&next, presentation_id).is_none()
        && let Scope::Task { task_id } = next.interactions[presentation_id].scope.clone()
        && next.task(&task_id)?.agent_id.is_none()
        && next.lifecycle(&mut lifecycles, &task_id)?.execution().is_none()
    {
        let input = next.next_input(&task_id);
        if !next.lifecycle(&mut lifecycles, &task_id)?.pending_inputs().iter().any(|pending| pending.as_str() == input) {
            next.decide(&mut lifecycles, &task_id, LifecycleRecord::Told {
                input, text: Some(instruction.message(body)), answers: None,
            })?;
        }
    }
    next.adopt_declared_post_merge(&mut lifecycles)?;
    next.finish_settled_deliveries(&mut lifecycles)?;
    withdraw_cancelled_requests(&mut next, domain, actor);
    next.record_start_waits(&mut lifecycles)?;
    drop_undrafted_spec_changes(&mut next);
    next.derive_states();
    if cancel_orphan_reviewers(&mut next, &mut effects, &mut lifecycles)? {
        take_cancelled_out_of_waits(&mut next, &envelope.command, &mut effects);
        next.derive_states();
    }
    keep_merged_question_current(&mut next, &mut effects, &mut created, &mut lifecycles)?;
    retire_cards_of_ended_tasks(&mut next, domain, &mut effects)?;
    reconcile_snoozed_cards(&mut next, domain, &mut effects);
    forget_what_ended_tasks_allowed(&mut next);
    drop_requested_changes_of_ended_tasks(&mut next);
    drop_spec_edits_of_ended_tasks(&mut next);
    github_wait_rules::drop_waits_nothing_ends(&mut next);
    reopen_requests_with_open_tasks(&mut next);
    close_finished_messages(&mut next);
    close_delivered_plans(&mut next, domain, &mut created, &mut effects)?;
    next.record_running_reasons();
    refresh_absorbed_outcomes(&mut next, domain, &mut created, &mut effects)?;
    validate_absorptions(&next)?;
    validate_new_request_outcomes(&next, domain)?;
    let ended_before = open_requests_with_every_task_over(domain);
    for request_id in open_requests_with_every_task_over(&next).into_iter().filter(|id| !ended_before.contains(id)) {
        let tasks = next.tasks_of_request(&request_id);
        let last = tasks.iter().copied().find(|t| !domain.tasks.get(&t.id).is_some_and(Task::over)).or_else(|| tasks.first().copied());
        if let Some(task) = last {
            effects.push(DomainEffect::RequestTasksOver { request_id, task_id: task.id.clone() });
        }
    }
    let acting_before = domain.acting();
    for (task_id, card) in next.acting() {
        if acting_before.get(&task_id).map(|before| &before.interaction) != Some(&card.interaction) {
            effects.push(DomainEffect::NotifyUser { task_id: Some(task_id), interaction_id: card.interaction });
        }
    }
    resume_waiting_nodes(&mut next, domain, told.as_ref(), &mut effects);
    wrap_up_step(&mut next, &mut effects, &mut lifecycles)?;
    next.tell_finished_checks(domain, &mut lifecycles)?;
    let hears: BTreeSet<TaskId> = effects.iter().filter_map(|effect| match effect {
        DomainEffect::NotifyAgent { task_id: Some(task), .. } => Some(task.clone()),
        _ => None,
    }).collect();
    let before = (!matches!(envelope.command, Command::RecoverStoppedTasks { .. })).then_some(domain);
    next.wake_tasks_left_alone(before, &hears, &mut lifecycles)?;
    next.settle_slots(domain.revision + 1);
    next.record_running_reasons();
    merge_lapse::keep_why_merges_lapsed(&mut next, domain, actor, &envelope.command);
    // Compacting an ended task changes nothing a screen shows of it, so the buttons it already
    // shows, which carry its revision, stay valid.
    let touched = if matches!(envelope.command, Command::CompactEndedTasks { .. }) { BTreeSet::new() } else { touched_tasks(domain, &next) };
    for id in &touched {
        let task = next.tasks.get_mut(id).unwrap();
        if task.started_without_node() && !domain.tasks.get(id).is_some_and(Task::started_without_node) {
            return fail("conflict", &format!("Task {} would be in progress with no node", id.0));
        }
        task.revision = domain.revision + 1;
    }
    let changed = next != *domain;
    let outside = effect_outside_the_domain(&envelope.command);
    if !changed && outside.is_none() && answers_with_its_effect(actor) {
        return Err(no_effect(domain, &envelope.command));
    }
    let effect = if changed {
        next.revision += 1;
        describe_effect(domain, &next, &touched)
    } else {
        effects.clear();
        outside.map(|line| vec![line.to_owned()]).unwrap_or_default()
    };
    next.keep_open_work();
    let checked = next.validate_change(domain);
    // Where the invariants are checked, the check of what the command changed must agree with the
    // check of the whole domain on every command that runs.
    if (cfg!(test) || alondra_domain_model::invariants::checked()) && domain.validate().is_ok() {
        assert!(next.open_work_is_whole(), "{:?}: the open work the next command reads is not all there is", envelope.command);
        assert_eq!(checked.is_ok(), next.validate().is_ok(), "{:?}: the check of what it changed and the check of the whole domain disagree: {checked:?}", envelope.command);
    }
    checked?;
    next.validate_lifecycles(touched.iter())?;
    let superseded_acceptances = domain
        .interactions
        .values()
        .filter(|p| domain.accepted(p))
        .filter_map(|p| superseded(&next, &next.interactions[&p.id]))
        .collect();
    next.swept = Swept(true);
    let outcome = CommandOutcome {
        revision: next.revision,
        changed,
        effects,
        created_ids: created,
        superseded_acceptances,
        effect,
    };
    Ok((next, outcome))
}
