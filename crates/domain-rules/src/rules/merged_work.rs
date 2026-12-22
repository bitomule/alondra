// implements: task-close
//! A task whose work is merged ends as delivered, presented or not. The merge Alondra observes and
//! the daemon's start are the only events that ask; a task whose agent is in a turn, one that owes
//! work after the merge and one the user still owes an answer to a message stay.
use super::*;
use alondra_domain_model::close_problem::{MERGED_CLOSE, MERGED_RESUME, MERGED_UNPROVEN_PREFIX, MergedUnproven};

/// The pull requests whose merge ends `task`, as `owner/repo#7`; `None` while it does not end.
fn merged_work(domain: &DomainState, task: &TaskId, lifecycles: &mut Lifecycles) -> Result<Option<Vec<String>>> {
    let Some(t) = domain.tasks.get(task).filter(|t| !t.over() && t.ending.is_none() && !t.archived) else { return Ok(None) };
    let merged: Vec<String> = domain.task_prs(t).filter(|pr| pr.state == PrState::Merged).map(|pr| format!("{}#{}", pr.repository, pr.number)).collect();
    if merged.is_empty() || domain.open_prs(t).next().is_some() || !t.opened_prs.is_empty() || t.open_pr.is_some()
        || !t.pending_user_inputs.is_empty() || domain.finished(t) || domain.post_merge_owed(t) {
        return Ok(None);
    }
    let lifecycle = domain.lifecycle(lifecycles, task)?;
    let running = !lifecycle.held_by_pause() && matches!(lifecycle.activity(),
        alondra_domain::ActivityView::Starting | alondra_domain::ActivityView::Working
            | alondra_domain::ActivityView::OwnWork | alondra_domain::ActivityView::Continuation);
    Ok((!running).then_some(merged))
}

/// Ends `task` if its work is merged, or, with points of its approved plan unproven, asks the
/// user once whether to close it.
pub(crate) fn review_merged_work(domain: &mut DomainState, task: &TaskId, effects: &mut Vec<DomainEffect>, created: &mut Vec<String>, lifecycles: &mut Lifecycles) -> Result<()> {
    let Some(pull_requests) = merged_work(domain, task, lifecycles)? else { return Ok(()) };
    let t = &domain.tasks[task];
    let points: Vec<String> = domain.unproved_checklist(t).into_iter().map(|item| item.id.to_string()).collect();
    if points.is_empty() {
        return end_by_merged_work(domain, task, pull_requests, lifecycles);
    }
    let id = InteractionId(format!("{MERGED_UNPROVEN_PREFIX}{task}"));
    if domain.interactions.contains_key(&id) {
        return Ok(());
    }
    let card = MergedUnproven { title: t.title.clone(), pull_requests, points };
    raise_merged_unproven(domain, id, task, &card, effects, created)
}

/// The card about the unproven points of a merged task stands only while what it says is true: it
/// leaves once the task goes back to work, has another pull request open or the user writes to it,
/// and the user is asked again once the task is parked like that again.
pub(crate) fn keep_merged_question_current(domain: &mut DomainState, effects: &mut Vec<DomainEffect>, created: &mut Vec<String>, lifecycles: &mut Lifecycles) -> Result<()> {
    let mut newest: BTreeMap<TaskId, (u64, InteractionId)> = BTreeMap::new();
    for i in domain.interactions.values().filter(|i| i.system_card == Some(SystemCard::MergedUnproven)) {
        let Scope::Task { task_id } = &i.scope else { continue };
        if newest.get(task_id).is_none_or(|(order, _)| *order < i.order) {
            newest.insert(task_id.clone(), (i.order, i.id.clone()));
        }
    }
    for (task, (_, card)) in newest {
        let i = &domain.interactions[&card];
        if !matches!(i.payload, InteractionPayload::Question { answer: None, .. }) {
            continue;
        }
        let withdrawn = i.withdrawn;
        let merged = merged_work(domain, &task, lifecycles)?;
        let Some(pull_requests) = merged else {
            if !withdrawn {
                domain.retire(&card);
            }
            continue;
        };
        if !withdrawn {
            continue;
        }
        // An input still on its way to the node starts a turn: the task is not parked yet.
        let lifecycle = domain.lifecycle(lifecycles, &task)?;
        if !lifecycle.held_by_pause() && !lifecycle.pending_inputs().is_empty() {
            continue;
        }
        let t = &domain.tasks[&task];
        let points: Vec<String> = domain.unproved_checklist(t).into_iter().map(|item| item.id.to_string()).collect();
        if points.is_empty() {
            continue;
        }
        let id = InteractionId(format!("{MERGED_UNPROVEN_PREFIX}{task}-{}", domain.revision + 1));
        let card = MergedUnproven { title: t.title.clone(), pull_requests, points };
        raise_merged_unproven(domain, id, &task, &card, effects, created)?;
    }
    Ok(())
}

fn raise_merged_unproven(domain: &mut DomainState, id: InteractionId, task: &TaskId, card: &MergedUnproven, effects: &mut Vec<DomainEffect>, created: &mut Vec<String>) -> Result<()> {
    let (need, why) = card.text(alondra_core::text::Lang::En);
    let mut spec = CardSpec::new(CardKind::Problem, need).why(why);
    spec.system = Some(SystemCard::MergedUnproven);
    spec.recommended = Some(MERGED_RESUME.into());
    domain.insert_interaction(
        &Actor::System,
        &id,
        &Scope::Task { task_id: task.clone() },
        &Recipient::User,
        &card.to_body(),
        false,
        &[],
        InteractionPayload::Question { options: card.options(), answer: None },
        &spec,
        Source::Problem,
    )?;
    created.push(id.0.clone());
    effects.push(DomainEffect::NotifyUser { task_id: Some(task.clone()), interaction_id: id });
    Ok(())
}

/// Every task the daemon's start finds already in that state.
pub(crate) fn review_all_merged_work(domain: &mut DomainState, effects: &mut Vec<DomainEffect>, created: &mut Vec<String>, lifecycles: &mut Lifecycles) -> Result<()> {
    let open: Vec<TaskId> = domain.tasks.values().filter(|t| !t.over()).map(|t| t.id.clone()).collect();
    for task in open {
        review_merged_work(domain, &task, effects, created, lifecycles)?;
    }
    Ok(())
}

/// The task's agent is not woken to be told: Alondra closes its node.
fn end_by_merged_work(domain: &mut DomainState, task: &TaskId, pull_requests: Vec<String>, lifecycles: &mut Lifecycles) -> Result<()> {
    domain.invalidate(task);
    let held: Vec<InteractionId> = domain.lifecycle(lifecycles, task)?.cards().into_iter().map(|(card, _)| card.clone()).collect();
    let open: Vec<InteractionId> = domain.interactions.values()
        .filter(|i| !i.withdrawn && matches!(&i.scope, Scope::Task { task_id } if task_id == task))
        .filter(|i| matches!(i.payload, InteractionPayload::Question { answer: None, .. } | InteractionPayload::ActionRequest { answer: None, .. })
            || (matches!(i.payload, InteractionPayload::Delivery { acceptance: None, .. }) && domain.tasks[task].final_presentation.as_ref() == Some(&i.id)))
        .map(|i| i.id.clone())
        .chain(held.into_iter().filter(|card| !domain.interactions.get(card).is_some_and(DomainState::answered_question)))
        .collect();
    for card in &open {
        domain.retire(card);
    }
    let record = LifecycleRecord::WorkMerged { cleanup: domain.next_operation("cleanup", task), pull_requests: pull_requests.clone() };
    domain.decide(lifecycles, task, record)?;
    domain.settle_scheduled_launch(task)?;
    let t = domain.tasks.get_mut(task).expect("decided above");
    t.final_presentation = None;
    t.paused_in_queue = None;
    t.wrap_up.work_merged = pull_requests;
    Ok(())
}

/// The user's answer on the card about the unproven points of a merged task.
pub(crate) fn settle_merged_unproven(domain: &mut DomainState, card: &InteractionId, option: &str, effects: &mut Vec<DomainEffect>, lifecycles: &mut Lifecycles) -> Result<()> {
    let Some(i) = domain.interactions.get(card).filter(|i| i.system_card == Some(SystemCard::MergedUnproven) && i.author == Author::System) else { return Ok(()) };
    let Scope::Task { task_id } = i.scope.clone() else { return Ok(()) };
    let Some(asked) = MergedUnproven::from_body(&i.body) else { return Ok(()) };
    if domain.tasks.get(&task_id).is_none_or(|t| t.over() || t.ending.is_some()) {
        return Ok(());
    }
    match option {
        MERGED_CLOSE => end_by_merged_work(domain, &task_id, asked.pull_requests, lifecycles),
        MERGED_RESUME => {
            if let Some(pause) = domain.held_pause(&task_id) {
                let record = domain.end_of_pause(&task_id, &pause, lifecycles)?;
                domain.decide(lifecycles, &task_id, record)?;
                domain.retire(&pause);
            }
            domain.tasks.get_mut(&task_id).expect("checked above").paused_in_queue = None;
            let notice = asked.pull_requests.iter().filter_map(|pr| pr.rsplit_once('#')?.1.parse().ok())
                .map(|number| merged_notice(number, 0)).collect::<Vec<_>>().join(" ");
            notify(domain, &task_id, None, &notice, effects)
        }
        _ => Ok(()),
    }
}
