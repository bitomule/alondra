// implements: task-close
//! A task whose work is merged ends as delivered, presented or not. The merge Alondra observes and
//! the daemon's start are the only events that ask; a task whose agent is in a turn, one that owes
//! work after the merge and one the user still owes an answer to a message stay.
use super::*;
use alondra_domain_model::close_problem::{MERGED_CLOSE, MERGED_RESUME, MERGED_UNPROVEN_PREFIX, MergedUnproven, UNDONE_CLOSE, UNDONE_GO_ON, UndonePoint, undone_card};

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
    let card = MergedUnproven { title: t.title.clone(), pull_requests, points, undone: vec![], discard: vec![] };
    raise_merged_unproven(domain, id, task, &card, effects, created)
}

/// The card about the unproven points of a merged task stands only while what it says is true: it
/// leaves once the task goes back to work, has another pull request open or the user writes to it,
/// and the user is asked again once the task is parked like that again.
pub(crate) fn keep_merged_question_current(domain: &mut DomainState, effects: &mut Vec<DomainEffect>, created: &mut Vec<String>, lifecycles: &mut Lifecycles) -> Result<()> {
    let mut newest: BTreeMap<TaskId, (u64, InteractionId)> = BTreeMap::new();
    keep_undone_questions_current(domain, effects)?;
    for i in domain.interactions.values().filter(|i| i.system_card == Some(SystemCard::MergedUnproven) && undone_card(i).is_none()) {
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
        let card = MergedUnproven { title: t.title.clone(), pull_requests, points, undone: vec![], discard: vec![] };
        raise_merged_unproven(domain, id, &task, &card, effects, created)?;
    }
    Ok(())
}

fn raise_merged_unproven(domain: &mut DomainState, id: InteractionId, task: &TaskId, card: &MergedUnproven, effects: &mut Vec<DomainEffect>, created: &mut Vec<String>) -> Result<()> {
    let (need, why) = card.text(alondra_core::text::Lang::En);
    let mut spec = CardSpec::new(CardKind::Problem, need).why(why);
    spec.system = Some(SystemCard::MergedUnproven);
    spec.recommended = card.undone.is_empty().then(|| MERGED_RESUME.into());
    domain.insert_interaction(
        &Actor::System,
        &id,
        &Scope::Task { task_id: task.clone() },
        &Recipient::User,
        &card.to_body(),
        !card.undone.is_empty(),
        &[],
        InteractionPayload::Question { options: card.options(), answer: None },
        &spec,
        Source::Problem,
    )?;
    created.push(id.0.clone());
    effects.push(DomainEffect::NotifyUser { task_id: Some(task.clone()), interaction_id: id });
    Ok(())
}

/// A final result that stands proves every point, so it takes back the question about them.
pub(crate) fn withdraw_undone_question(domain: &mut DomainState, task: &TaskId) {
    if let Some((card, _)) = domain.open_undone_card(task) {
        domain.retire(&card);
    }
}

/// What a node is told when another task takes a point it said it will not do: its turn is over, so
/// without this its task would wait for an answer nobody owes any more.
const POINTS_GIVEN_AWAY: &str = "Another task has taken points of your approved plan that you said you will not do: do not do them, \
and the user is no longer asked about them. If you still hold a pending point, prove it or name it in cleanup_done's not_done. \
Otherwise end your work after the merge and call cleanup_done.";

/// The question about undone points stands only while the task waits to close with exactly those
/// points owed and nobody asked it for anything else.
fn keep_undone_questions_current(domain: &mut DomainState, effects: &mut Vec<DomainEffect>) -> Result<()> {
    let stale: Vec<InteractionId> = domain.interactions.values()
        .filter(|i| !i.withdrawn && matches!(i.payload, InteractionPayload::Question { answer: None, .. }))
        .filter_map(|i| {
            let card = undone_card(i)?;
            let Scope::Task { task_id } = &i.scope else { return None };
            let stands = domain.tasks.get(task_id).is_some_and(|t| {
                domain.in_cleanup(t) && domain.finished(t) && !domain.cleanup_confirmed(t)
                    && domain.checklist_owed(t).iter().map(|item| &item.id).eq(card.points.iter())
            });
            (!stands).then(|| i.id.clone())
        })
        .collect();
    if stale.is_empty() {
        return Ok(());
    }
    let given_away: BTreeSet<TaskId> = stale.iter().filter_map(|id| {
        let card = undone_card(&domain.interactions[id])?;
        let Scope::Task { task_id } = &domain.interactions[id].scope else { return None };
        let held = &domain.checklists.get(task_id)?.items;
        card.points.iter().any(|point| !held.iter().any(|item| item.id == *point)).then(|| task_id.clone())
    }).collect();
    for card in &stale {
        domain.retire(card);
    }
    domain.derive_states();
    for task in given_away {
        notify(domain, &task, None, POINTS_GIVEN_AWAY, effects)?;
    }
    Ok(())
}

/// Whether `not_done` accounts for every point of the approved plan `task` still owes, and for no
/// other, each with its reason.
pub(crate) fn undone_points_account(domain: &DomainState, task: &TaskId, not_done: &[PointNotDone]) -> Result<()> {
    let Some(plan) = domain.checklists.get(task) else {
        return refuse("checklist_without_plan", "not_done", "this task has no approved plan: leave not_done out");
    };
    let owed = domain.checklist_owed(domain.task(task)?);
    let mut named = BTreeSet::new();
    for PointNotDone { item, reason } in not_done {
        if !plan.items.iter().any(|point| point.id == *item) {
            return refuse("checklist_unknown_item", "not_done", &format!("point {item} is not in the approved plan of this task"));
        }
        if !named.insert(item.as_str()) {
            return refuse("checklist_unknown_item", "not_done", &format!("point {item} is named twice: name each point once"));
        }
        if !owed.iter().any(|point| point.id == *item) {
            return refuse("checklist_already_done", "not_done", &format!("point {item} is not pending: the delivery the user accepted already proves it. Leave it out"));
        }
        if reason.trim().is_empty() || reason.chars().count() > EVIDENCE_MAX_TEXT {
            return refuse("invalid_input", "not_done", &format!("point {item} needs the reason it will not be done, in the user's language and at most {EVIDENCE_MAX_TEXT} characters"));
        }
    }
    let missing: Vec<String> = owed.iter().filter(|point| !named.contains(point.id.as_str()))
        .map(|point| format!("{} “{}”", point.id, point.text)).collect();
    if !missing.is_empty() {
        return refuse("checklist_incomplete", "not_done", &format!(
            "the approved plan also needs evidence for {}. Name it in not_done too with its reason, or prove it with present_result first", missing.join(", ")));
    }
    Ok(())
}

/// The agent of `task` will not do the points in `not_done`: the user decides on one card whether
/// the task closes without them. The points were already checked against what the task owes.
pub(crate) fn ask_to_leave_undone(domain: &mut DomainState, task: &TaskId, not_done: &[PointNotDone], discard: &[String], effects: &mut Vec<DomainEffect>, created: &mut Vec<String>) -> Result<()> {
    let t = domain.task(task)?;
    let undone: Vec<UndonePoint> = domain.checklist_owed(t).into_iter().filter_map(|point| {
        let named = not_done.iter().find(|named| named.item == point.id)?;
        Some(UndonePoint { item: point.id.clone(), text: point.text.clone(), reason: named.reason.trim().to_owned() })
    }).collect();
    let card = MergedUnproven {
        title: t.title.clone(),
        pull_requests: domain.task_prs(t).filter(|pr| pr.state == PrState::Merged).map(|pr| format!("{}#{}", pr.repository, pr.number)).collect(),
        points: undone.iter().map(|point| point.item.clone()).collect(),
        undone,
        discard: discard.to_vec(),
    };
    if let Some((open, asked)) = domain.open_undone_card(task) {
        if asked == card {
            return refuse("ask_already_open", "not_done", "the user already has this question on a card: end your turn and wait for the answer");
        }
        domain.retire(&open);
    }
    let id = InteractionId(format!("{MERGED_UNPROVEN_PREFIX}{task}-{}", domain.revision + 1));
    raise_merged_unproven(domain, id, task, &card, effects, created)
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
pub(crate) fn settle_merged_unproven(domain: &mut DomainState, card: &InteractionId, option: &str, written: Option<&str>, effects: &mut Vec<DomainEffect>, lifecycles: &mut Lifecycles) -> Result<()> {
    let Some(i) = domain.interactions.get(card).filter(|i| i.system_card == Some(SystemCard::MergedUnproven) && i.author == Author::System) else { return Ok(()) };
    let Scope::Task { task_id } = i.scope.clone() else { return Ok(()) };
    let Some(asked) = MergedUnproven::from_body(&i.body) else { return Ok(()) };
    if domain.tasks.get(&task_id).is_none_or(|t| t.over() || t.ending.is_some()) {
        return Ok(());
    }
    match option {
        MERGED_CLOSE => {
            end_by_merged_work(domain, &task_id, asked.pull_requests, lifecycles)?;
            leave_undone(domain, &task_id, asked.points.into_iter().map(|item| PointNotDone { item, reason: String::new() }).collect());
            Ok(())
        }
        UNDONE_CLOSE => {
            leave_undone(domain, &task_id, asked.undone.into_iter().map(|point| PointNotDone { item: point.item, reason: point.reason }).collect());
            confirm_cleanup(domain, &task_id, &asked.discard, lifecycles)
        }
        UNDONE_GO_ON => {
            let notice = undone_wanted_notice(&asked.undone, written);
            match domain.tasks[&task_id].agent_id {
                Some(_) => notify(domain, &task_id, None, &notice, effects),
                None => domain.tell_task(&task_id, notice, lifecycles),
            }
        }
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

fn leave_undone(domain: &mut DomainState, task: &TaskId, points: Vec<PointNotDone>) {
    domain.tasks.get_mut(task).expect("checked before").wrap_up.left_undone = points;
}

fn undone_wanted_notice(undone: &[UndonePoint], written: Option<&str>) -> String {
    let points = undone.iter().map(|point| format!("{} “{}”", point.item, point.text)).collect::<Vec<_>>().join(", ");
    let words = written.map(str::trim).filter(|text| !text.is_empty()).map(|text| format!(" The user wrote: “{text}”.")).unwrap_or_default();
    format!("The user does not close your task without these points of its approved plan: {points}.{words} Go on with them. \
Once they are done, call present_result with every point and its evidence. If one still cannot be done, call cleanup_done \
with it in not_done and its reason.")
}
