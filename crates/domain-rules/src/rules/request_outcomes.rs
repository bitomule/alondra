use super::*;
use alondra_domain_model::request_outcome::{After, DoneCard, DoneTask};

pub(super) fn refresh_absorbed_outcomes(domain: &mut DomainState, before: &DomainState, created: &mut Vec<String>, effects: &mut Vec<DomainEffect>) -> Result<()> {
    let requests: BTreeSet<RequestId> = domain.task_absorptions.keys().filter_map(|id| domain.tasks.get(id))
        .map(|task| task.request_id.clone()).filter(|id| domain.requests.get(id).is_some_and(|r| !r.withdrawn))
        .filter(|id| request_outcome(domain, id) != request_outcome(before, id)).collect();
    for request in requests {
        if request_outcome(domain, &request).tasks.iter().any(|task| task.pending) {
            let record = domain.requests.get_mut(&request).expect("the absorbed task's request exists");
            record.closed = false;
            record.cleared = false;
            record.answer = None;
        }
        tell_it_is_done(domain, &request, None, created, effects)?;
    }
    Ok(())
}

pub(super) fn request_outcome(domain: &DomainState, request: &RequestId) -> DoneCard {
    let mut tasks = domain.tasks_of_request(request);
    tasks.sort_by(|a, b| a.revision.cmp(&b.revision).then_with(|| a.id.cmp(&b.id)));
    let mut seen = BTreeSet::new();
    let resolved: Vec<(&Task, &Task)> = tasks.iter().flat_map(|task| outcome_tasks(domain, task).into_iter().map(move |outcome| (*task, outcome)))
        .filter(|(task, outcome)| outcome.request_id == *request || domain.task_absorptions.contains_key(&task.id))
        .filter(|(task, outcome)| seen.insert((domain.task_absorptions.get(&task.id).map(|_| &task.id), &outcome.id))).collect();
    let results: Vec<DoneTask> = resolved.iter().map(|(task, outcome)| {
        let task = if outcome.request_id == *request && !domain.task_absorptions.contains_key(&task.id) { outcome } else { task };
        let prs: Vec<OpenedPr> = domain.task_prs(outcome).filter(|pr| pr.state == PrState::Merged)
            .map(|pr| OpenedPr { host: pr.host.clone(), repository: pr.repository.clone(), number: pr.number }).collect();
        let delivery = outcome.final_presentation.as_ref().filter(|_| outcome.state == TaskState::Done).and_then(|id| domain.interactions.get(id));
        DoneTask {
            headline: delivery.and_then(|delivery| delivery.card.title.clone()),
            id: task.id.0.clone(), title: task.title.clone(), cancelled: outcome.cancelled(),
            result: delivery.and_then(delivery_result),
            pending: !outcome.over(), pr: prs.first().map(|pr| pr.number), prs,
            absorbed_into: (outcome.id != task.id).then(|| After { id: outcome.id.0.clone(), title: outcome.title.clone() }),
        }
    }).collect();
    let summary = if results.iter().any(|task| task.cancelled || task.pending) {
        None
    } else {
        delivered_plans_summary(domain, request).or_else(|| {
            let mut seen = BTreeSet::new();
            let lines: Vec<String> = resolved.iter().filter_map(|(_, outcome)| {
                if !seen.insert(&outcome.id) { return None; }
                let presentation = domain.interactions.get(outcome.final_presentation.as_ref()?)?;
                let body = delivery_result(presentation)?;
                Some(format!("{}: {body}", outcome.title))
            }).collect();
            (!lines.is_empty()).then(|| lines.join("\n"))
        })
    };
    let record = domain.requests.get(request);
    let title = record.and_then(|request| request.title.as_deref())
        .map(|title| title.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|title| !title.is_empty());
    DoneCard { request_id: request.0.clone(), request: title, withdrawn: record.is_some_and(|request| request.withdrawn), summary, tasks: results }
}

/// Check new system outcomes against the same state that supplies both their title and body.
/// Existing cards remain readable without rewriting historical records.
pub(super) fn validate_new_request_outcomes(domain: &DomainState, before: &DomainState) -> Result<()> {
    for card in domain.interactions.values().filter(|card| card.system_card == Some(SystemCard::RequestDone)
        && !before.interactions.contains_key(&card.id)) {
        let Scope::Orchestrator { request_id: Some(request) } = &card.scope else {
            return refuse("request_outcome_mismatch", "scope", "A request outcome needs its request");
        };
        let expected = request_outcome(domain, request);
        let (title, why) = expected.text(alondra_core::text::Lang::En);
        if expected.tasks.is_empty() || DoneCard::from_body(&card.body).as_ref() != Some(&expected)
            || card.card.effective_title() != title || card.card.why != why
            || card.card.content.is_some() || card.card.kind != CardKind::Know || card.author != Author::System {
            return refuse("request_outcome_mismatch", "card", "The outcome title and body must describe the request's recorded task states");
        }
    }
    Ok(())
}

fn delivery_result(delivery: &Interaction) -> Option<String> {
    delivery.card.content.as_ref().map(|content| content.body.as_str())
        .filter(|body| !body.trim().is_empty()).or(Some(delivery.body.as_str()))
        .map(str::trim).filter(|body| !body.is_empty()).map(String::from)
}
