//! Creating, closing and announcing requests.
use super::*;

/// A Request gets another Task only while it has none, once all of its Tasks are over, or in
/// the same orchestrator batch that created the ones it has.
pub(crate) fn may_add_task(domain: &DomainState, request_id: &RequestId) -> bool {
    let Some(base) = domain.orchestrator_batch_base else {
        return true;
    };
    domain.tasks.values()
        .filter(|task| &task.request_id == request_id)
        .all(|task| task.over() || task.created_revision > base)
}

/// A Request folds only into an open Task of another Request, and only while it has no Task of its own.
pub(crate) fn check_fold(domain: &DomainState, request_id: &RequestId, task_id: &TaskId, withdrawn: bool) -> Result<()> {
    if withdrawn {
        return refuse("invalid_input", "folded_into", "A withdrawn Request folds into no Task: omit folded_into or withdrawn");
    }
    let Some(task) = domain.tasks.get(task_id) else {
        return refuse("not_found", "folded_into", "No Task has this id: name the open Task that already covers this Request");
    };
    if task.over() {
        return refuse("fold_target_over", "folded_into", "This Task is over: create a Task for this Request, or fold it into one still open");
    }
    if domain.tasks.values().any(|t| &t.request_id == request_id) {
        return refuse("fold_request_has_tasks", "folded_into", "This Request already has Tasks of its own: close it without folded_into");
    }
    Ok(())
}

/// The orchestrator closes a Request with one outcome, and the outcome is what the Request and
/// the other fields show: answered or covered only while it has no Task of its own, its Tasks
/// ended only when it has some, covered with the Tasks it names, folded into a Task, withdrawn
/// as withdrawn. The user and Alondra may leave it out; one they give is checked the same way.
pub(crate) fn check_close_outcome(domain: &DomainState, actor: &Actor, request_id: &RequestId, outcome: Option<CloseOutcome>, withdrawn: bool,
    folded_into: Option<&TaskId>, covered_by: &[TaskId]) -> Result<()> {
    let Some(outcome) = outcome else {
        if matches!(actor, Actor::Orchestrator { .. }) {
            return refuse("close_outcome_required", "outcome",
                "Say what came of the Request: answered, covered (with covered_by), folded (with folded_into), withdrawn or tasks_ended");
        }
        if !covered_by.is_empty() {
            return refuse("close_outcome_mismatch", "covered_by", "covered_by goes with the outcome covered");
        }
        return Ok(());
    };
    let has_tasks = domain.tasks.values().any(|task| &task.request_id == request_id);
    let mismatch = |fix: &str| refuse("close_outcome_mismatch", "outcome", fix);
    if (outcome == CloseOutcome::Withdrawn) != withdrawn {
        return mismatch("withdrawn goes with the outcome withdrawn, and only with it");
    }
    if (outcome == CloseOutcome::Folded) != folded_into.is_some() {
        return mismatch("folded_into goes with the outcome folded, and only with it");
    }
    if (outcome == CloseOutcome::Covered) != !covered_by.is_empty() {
        return mismatch("covered_by goes with the outcome covered, and it names at least one Task");
    }
    match outcome {
        CloseOutcome::Answered | CloseOutcome::Covered if has_tasks =>
            mismatch("This Request has Tasks of its own: once every one has ended, close it with the outcome tasks_ended"),
        CloseOutcome::TasksEnded if !has_tasks =>
            mismatch("This Request has no Task of its own: close it as answered, covered, folded or withdrawn"),
        _ => Ok(()),
    }
}

/// A request without tasks needs the orchestrator's answer. A request with tasks derives its
/// outcome, including withdrawal, from their recorded states and accepted deliveries.
pub(crate) fn check_close_answer(domain: &DomainState, actor: &Actor, request_id: &RequestId, answer: Option<&str>, _withdrawn: bool) -> Result<()> {
    let Some(request) = domain.requests.get(request_id) else { return Ok(()) };
    let has_tasks = domain.tasks.values().any(|task| &task.request_id == request_id);
    let answers_the_user = matches!(actor, Actor::Orchestrator { .. }) && request.origin.the_user_asked() && !request.maintenance && !request.message
        && !has_tasks;
    if answers_the_user && answer.is_none() {
        return refuse("close_answer_required", "answer",
            "The user made this Request: say in answer what came of it, or why it no longer applies; the user reads it on the Request's card");
    }
    Ok(())
}

/// The Tasks a Request is closed as covered by are Tasks Alondra knows, whatever their state:
/// an archived or finished Task still counts, a made-up id never does.
pub(crate) fn check_cover(domain: &DomainState, covered_by: &[TaskId], withdrawn: bool) -> Result<()> {
    if withdrawn && !covered_by.is_empty() {
        return refuse("invalid_input", "covered_by", "A withdrawn Request is covered by no Task: omit covered_by or withdrawn");
    }
    if let Some(missing) = covered_by.iter().find(|task| !domain.tasks.contains_key(*task)) {
        return refuse("not_found", "covered_by", &format!("No Task has the id {missing}: name only Tasks that exist, as tasks_in_progress or task_detail shows them"));
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn close_request(domain: &mut DomainState, request_id: &RequestId, answer: Option<&String>, withdrawn: bool, title: Option<&String>, headline: Option<&str>,
    created: &mut Vec<String>, effects: &mut Vec<DomainEffect>) -> Result<()> {
    let has_tasks = domain.tasks.values().any(|t| &t.request_id == request_id);
    let derived = has_tasks.then(|| request_outcome(domain, request_id).summary).flatten();
    let answer = if has_tasks { derived.as_ref() } else { answer };
    let request = domain
        .requests
        .get_mut(request_id)
        .ok_or_else(|| DomainError::new("not_found", "Request missing"))?;
    let was_withdrawn = request.withdrawn;
    request.closed = true;
    request.withdrawn = withdrawn;
    if has_tasks || answer.is_some() {
        request.answer = answer.cloned();
    }
    if title.is_some() {
        request.title = title.cloned();
    }
    let tell = !(withdrawn && was_withdrawn) && !request.maintenance && (has_tasks || !request.withdrawn || answer.is_some()) && request.origin.the_user_asked();
    if tell && has_tasks {
        tell_it_is_done(domain, request_id, answer.map(String::as_str), created, effects)?;
    } else if let Some(answer) = answer.filter(|_| tell) {
        tell_the_answer(domain, request_id, answer, headline, created, effects)?;
    }
    Ok(())
}

pub(crate) fn request_of_scope<'a>(domain: &'a DomainState, scope: &Scope) -> Option<&'a Request> {
    let id = match scope {
        Scope::Orchestrator { request_id } => request_id.as_ref()?,
        Scope::Task { task_id } => &domain.tasks.get(task_id)?.request_id,
    };
    domain.requests.get(id)
}

/// A card the orchestrator wrote about the request before Alondra wrote its outcome cards.
pub(crate) fn orchestrator_told(domain: &DomainState, request: &RequestId) -> bool {
    domain.interactions.values().any(|i| {
        i.recipient == Recipient::User
            && matches!(i.author, Author::Orchestrator { .. })
            && matches!(i.payload, InteractionPayload::Information { .. })
            && matches!(&i.scope, Scope::Orchestrator { request_id: Some(id) } if id == request)
    })
}

/// R22: a request of the user closed without tasks tells them its answer.
pub(crate) fn tell_the_answer(domain: &mut DomainState, request: &RequestId, answer: &str, headline: Option<&str>,
    created: &mut Vec<String>, effects: &mut Vec<DomainEffect>) -> Result<()> {
    if orchestrator_told(domain, request) {
        return Ok(());
    }
    let answer = answer.trim();
    let card = match headline {
        Some(headline) if answer.chars().count() > CardSpec::WHY_MAX || answer.lines().filter(|l| !l.trim().is_empty()).count() > 1 =>
            CardSpec::new(CardKind::Know, headline).content(ContentKind::Report, answer),
        Some(headline) => CardSpec::new(CardKind::Know, headline).why(answer),
        None => {
            let title = domain.requests.get(request).and_then(|request| request.title.as_deref())
                .map(|title| title.split_whitespace().collect::<Vec<_>>().join(" "));
            let title = title.as_deref().filter(|title| !title.is_empty()).unwrap_or("Answer");
            CardSpec::new(CardKind::Know, clip(title, CardSpec::TITLE_MAX)).content(ContentKind::Report, answer)
        }
    };
    tell_the_user(domain, format!("{request}-answer"), request, answer.into(), card, None, created, effects)
}

/// A request of the user closed once all its tasks are over tells them how it ended.
pub(crate) fn tell_it_is_done(domain: &mut DomainState, request: &RequestId, _summary: Option<&str>,
    created: &mut Vec<String>, effects: &mut Vec<DomainEffect>) -> Result<()> {
    if domain.requests.get(request).is_none_or(|r| r.maintenance || !r.origin.the_user_asked()) {
        return Ok(());
    }
    if orchestrator_told(domain, request) {
        return Ok(());
    }
    let done = request_outcome(domain, request);
    if domain.interactions.values().any(|i| !i.withdrawn
        && i.system_card == Some(SystemCard::RequestDone)
        && i.scope == Scope::Orchestrator { request_id: Some(request.clone()) }
        && alondra_domain_model::request_outcome::DoneCard::from_body(&i.body).as_ref() == Some(&done)) {
        return Ok(());
    }
    let previous: Vec<_> = domain.interactions.values().filter(|i| !i.withdrawn
        && i.system_card == Some(SystemCard::RequestDone)
        && i.scope == Scope::Orchestrator { request_id: Some(request.clone()) })
        .map(|i| i.id.clone()).collect();
    for id in previous { domain.retire(&id); }
    let (need, why) = done.text(alondra_core::text::Lang::En);
    let card = CardSpec::new(CardKind::Know, clip(&need, CardSpec::NEED_MAX)).why(why);
    retire_unread_tasks_cards(domain, request);
    tell_the_user(domain, alondra_domain_model::request_outcome::DoneCard::id(&request.0), request, done.to_body(), card, Some(SystemCard::RequestDone), created, effects)
}

/// `quiet` records the tasks as announced on a withdrawn card nobody sees: what the daemon
/// does with the tasks it finds when it opens its domain, which the user already knows.
pub(crate) fn announce_request_tasks(domain: &mut DomainState, quiet: bool, created: &mut Vec<String>, effects: &mut Vec<DomainEffect>) -> Result<()> {
    for (request, tasks) in domain.unannounced_tasks() {
        let earlier = domain.tasks_cards(&request).len();
        let card = alondra_domain_model::request_outcome::TasksCard {
            request_id: request.0.clone(),
            more: earlier > 0,
            tasks: tasks.iter().map(|id| {
                let task = &domain.tasks[id];
                alondra_domain_model::request_outcome::AnnouncedTask {
                    id: id.0.clone(),
                    title: task.title.clone(),
                    priority: task.priority,
                    after: task.dependencies.iter().chain(&task.delivered_dependencies)
                        .filter_map(|other| domain.tasks.get(other))
                        .map(|other| alondra_domain_model::request_outcome::After { id: other.id.0.clone(), title: other.title.clone() })
                        .collect(),
                }
            }).collect(),
        };
        let (need, why) = card.text(alondra_core::text::Lang::En);
        let spec = CardSpec::new(CardKind::Know, need).why(why);
        let id = alondra_domain_model::request_outcome::TasksCard::id(&request.0, earlier + 1);
        if quiet {
            write_system_card(domain, id, &request, card.to_body(), spec, Some(SystemCard::RequestTasks), true)?;
        } else {
            tell_the_user(domain, id, &request, card.to_body(), spec, Some(SystemCard::RequestTasks), created, effects)?;
        }
    }
    Ok(())
}

/// «Done» takes the place of the cards that named the request's tasks and nobody read.
pub(crate) fn retire_unread_tasks_cards(domain: &mut DomainState, request: &RequestId) {
    let unread: Vec<InteractionId> = domain.tasks_cards(request).into_iter()
        .filter(|(i, _)| !i.withdrawn && matches!(&i.payload, InteractionPayload::Information { read_by } if read_by.is_empty()))
        .map(|(i, _)| i.id.clone())
        .collect();
    for card in &unread {
        domain.retire(card);
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn tell_the_user(domain: &mut DomainState, id: String, request: &RequestId, body: String, card: CardSpec, system_card: Option<SystemCard>,
    created: &mut Vec<String>, effects: &mut Vec<DomainEffect>) -> Result<()> {
    let id = write_system_card(domain, id, request, body, card, system_card, false)?;
    created.push(id.0.clone());
    effects.push(DomainEffect::NotifyUser { task_id: None, interaction_id: id });
    Ok(())
}

/// A card of Alondra about a request; a `withdrawn` one only keeps what it records.
pub(crate) fn write_system_card(domain: &mut DomainState, id: String, request: &RequestId, body: String, card: CardSpec, system_card: Option<SystemCard>,
    withdrawn: bool) -> Result<InteractionId> {
    let mut id = InteractionId(id);
    while domain.interactions.contains_key(&id) {
        id.0.push('-');
    }
    domain.insert_system_card(Interaction {
        attachments: vec![],
        id: id.clone(),
        scope: Scope::Orchestrator { request_id: Some(request.clone()) },
        author: Author::System,
        recipient: Recipient::User,
        body,
        blocking: false,
        subject: None,
        payload: InteractionPayload::Information { read_by: BTreeSet::new() },
        revision: domain.revision + 1,
        order: domain.revision + 1,
        withdrawn,
        card,
        clarification: None, snoozed_until: None, resurfaced_at_revision: None, system_card, shortened: false,
    })?;
    Ok(id)
}

/// The user wrote to the task: its node owes them an answer before the task can finish, and
/// what the node presented before no longer settles it.
pub(crate) fn awaits_answer_to_user(domain: &mut DomainState, task: &TaskId, input: String) {
    invalidate_keeping_user_merges(domain, task, |state| state.invalidate(task));
    standing_acceptance::user_wrote(domain, task);
    domain.tasks.get_mut(task).expect("the task the user wrote to exists").pending_user_inputs.insert(input);
}

pub(crate) fn announce_request_tasks_command(domain: &mut DomainState, actor: &Actor, effects: &mut Vec<DomainEffect>, created: &mut Vec<String>) -> Result<()> {
    domain.announce_guard(actor)?;
    announce_request_tasks(domain, false, created, effects)?;
    Ok(())
}

pub(crate) fn acknowledge_request_tasks(domain: &mut DomainState, actor: &Actor, effects: &mut Vec<DomainEffect>, created: &mut Vec<String>) -> Result<()> {
    domain.announce_guard(actor)?;
    announce_request_tasks(domain, true, created, effects)?;
    Ok(())
}

pub(crate) fn create_card_reply(domain: &mut DomainState, actor: &Actor, request_id: &RequestId, interaction_id: &InteractionId, body: &String, auto_merge: &bool,
    effects: &mut Vec<DomainEffect>, created: &mut Vec<String>, lifecycles: &mut Lifecycles) -> Result<()> {
    let reader = user(actor)?;
    let Some(card) = domain.interactions.get(interaction_id)
        .filter(|card| !card.withdrawn && card.recipient == Recipient::User) else {
        return refuse("invalid_input", "interaction_id", "Choose an existing card addressed to the user");
    };
    let (source_request, task_ids) = match &card.scope {
        Scope::Task { task_id } => {
            let task = domain.tasks.get(task_id).ok_or_else(|| DomainError::new("not_found", "Task not found"))?;
            (Some(task.request_id.clone()), vec![task_id.clone()])
        }
        Scope::Orchestrator { request_id } => {
            let tasks = domain.tasks.values().filter(|task| Some(&task.request_id) == request_id.as_ref())
                .map(|task| task.id.clone()).collect();
            (request_id.clone(), tasks)
        }
    };
    let reference = CardReference {
        interaction_id: card.id.clone(), title: card.card.effective_title().to_owned(),
        scope: card.scope.clone(), request_id: source_request, task_ids,
    };
    apply(domain, actor, &Command::CreateRequest {
        request_id: request_id.clone(), body: body.clone(), auto_merge: *auto_merge,
        maintenance: false, message: true,
    }, effects, created, lifecycles)?;
    domain.requests.get_mut(request_id).unwrap().reply_to = Some(reference);
    let revision = domain.revision + 1;
    let card = domain.interactions.get_mut(interaction_id).expect("the card was found above");
    if let InteractionPayload::Information { read_by } = &mut card.payload
        && read_by.is_empty()
    {
        read_by.insert(reader);
        card.revision = revision;
    }
    Ok(())
}

pub(crate) fn create_request(domain: &mut DomainState, actor: &Actor, request_id: &RequestId, body: &String, auto_merge: &bool, maintenance: &bool, message: &bool,
    effects: &mut Vec<DomainEffect>, created: &mut Vec<String>) -> Result<()> {
    domain.manager(actor)?;
    if *auto_merge && !matches!(actor, Actor::User { .. }) {
        return refuse("forbidden", "auto_merge", "Only the user chooses automatic merge for a request");
    }
    id(&request_id.0)?;
    nonempty(body)?;
    if domain.requests.contains_key(request_id) {
        return fail("invalid_input", "Request already exists");
    };
    domain.requests.insert(
        request_id.clone(),
        Request {
            auto_merge: *auto_merge, maintenance: *maintenance, message: *message || *maintenance,
            origin: if matches!(actor, Actor::Orchestrator { .. }) { RequestOrigin::Orchestrator } else { RequestOrigin::User },
            ..Request::new(request_id.clone(), body.clone())
        },
    );
    created.push(request_id.0.clone());
    // 8ccd131 handed every new request of the user to the orchestrator.
    if matches!(actor, Actor::User { .. }) {
        effects.push(DomainEffect::NotifyOrchestrator { interaction_id: None, request_id: Some(request_id.clone()) });
    }
    Ok(())
}

pub(crate) fn close_request_command(domain: &mut DomainState, actor: &Actor, request_id: &RequestId, answer: &Option<String>, withdrawn: &bool, title: &Option<String>,
    headline: &Option<String>, folded_into: &Option<TaskId>, covered_by: &Vec<TaskId>, outcome: &Option<CloseOutcome>, effects: &mut Vec<DomainEffect>,
    created: &mut Vec<String>) -> Result<()> {
    if !matches!(actor, Actor::System) {
        domain.manager(actor)?;
    }
    if let Some(task_id) = folded_into {
        check_fold(domain, request_id, task_id, *withdrawn)?;
    }
    if domain
        .tasks
        .values()
        .any(|t| &t.request_id == request_id && (!t.over() || outcome_tasks(domain, t).iter().any(|task| !task.over())))
    {
        return fail("task_not_active", "Request still has unfinished Tasks");
    };
    check_close_outcome(domain, actor, request_id, *outcome, *withdrawn, folded_into.as_ref(), covered_by)?;
    check_cover(domain, covered_by, *withdrawn)?;
    check_close_answer(domain, actor, request_id, answer.as_deref(), *withdrawn)?;
    for (field, text) in [("answer", answer.as_deref()), ("title", title.as_deref())] {
        if text.is_some_and(|text| text.trim().is_empty()) {
            return refuse("invalid_input", field, "Provide non-empty text, or omit this field");
        }
    }
    if let Some(headline) = headline
        && (headline.trim().is_empty() || headline.chars().count() > CardSpec::NEED_MAX || headline.contains(['\n', '\r']))
    {
        return refuse("invalid_input", "headline", "Provide a non-empty subject on one line, at most 90 characters; put the complete answer in answer");
    }
    close_request(domain, request_id, answer.as_ref(), *withdrawn, title.as_ref(), headline.as_deref(), created, effects)?;
    if let Some(request) = domain.requests.get_mut(request_id) {
        request.folded_into = folded_into.clone();
    }
    Ok(())
}

pub(crate) fn title_request(domain: &mut DomainState, actor: &Actor, request_id: &RequestId, title: &String) -> Result<()> {
    domain.manager(actor)?;
    nonempty(title)?;
    if title.chars().count() > REQUEST_TITLE_LIMIT {
        return fail("invalid_input", "Request title is too long");
    }
    domain.requests
        .get_mut(request_id)
        .ok_or_else(|| DomainError::new("not_found", "Request missing"))?
        .title = Some(title.clone());
    Ok(())
}
