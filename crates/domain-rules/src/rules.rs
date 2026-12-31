//! What each command changes in the domain's state, the passes every command runs after it, and
//! the cards they raise. The guards that decide whether a command may run, and every read, live in
//! the model (`alondra_domain_model`), which the screens share.
use alondra_domain_model::*;
use alondra_domain_model::checks::*;
use alondra_domain_model::checks::{decisions::*, mcp::*, spec_rules::*};
use std::collections::{BTreeMap, BTreeSet};

#[path = "account_login.rs"]
mod account_login;
#[path = "account_settings.rs"]
mod account_settings;
#[path = "provider_access.rs"]
mod provider_access;
#[path = "compaction.rs"]
mod compaction;
mod continuation_rules;
#[path = "decisions.rs"]
mod decisions;
mod effect;
mod request_outcomes;
use request_outcomes::*;
#[path = "mcp.rs"]
mod mcp;
#[path = "mcp_wait.rs"]
mod mcp_wait;
mod merge_lapse;
mod merged_work;
#[path = "node_machine.rs"]
mod node_machine;
mod open_pr;
mod branch_refresh_rules;
mod plan_review;
mod pr_identity;
mod requested_changes;
mod scheduled_launch;
mod snooze;
mod spec_edit_rules;
mod spec_rules;
mod validation_rules;
mod command_run_rules;
mod github_wait_rules;
#[path = "stage_rules.rs"]
mod stage_rules;
mod stall;
mod close_rules;
mod transition;
mod account_rules;
mod merge_rules;
mod delivery_rules;

pub(crate) use self::{account_login::*, account_settings::*, provider_access::*, compaction::*, continuation_rules::*, decisions::*, effect::*, mcp::*, mcp_wait::*, merged_work::*, node_machine::*, open_pr::*, plan_review::*, pr_identity::*, requested_changes::*, scheduled_launch::*, snooze::*, spec_edit_rules::*, spec_rules::*, stage_rules::*, stall::*, validation_rules::*, close_rules::*, transition::*, account_rules::*, merge_rules::*, delivery_rules::*};

type Result<T, E = DomainError> = std::result::Result<T, E>;

/// The cards of several questions asked together: 2 to 4 that each stand on their own.
pub(crate) fn group_cards(group: &InteractionId, why: &str, questions: &[GroupQuestion]) -> Result<Vec<(InteractionId, CardSpec, Vec<QuestionOption>)>> {
    id(&group.0)?;
    if !(2..=QuestionGroup::MAX).contains(&questions.len()) {
        return refuse("invalid_input", "questions", &format!("Ask 2 to {} questions together, or one question with options", QuestionGroup::MAX));
    }
    questions.iter().enumerate().map(|(at, question)| {
        if question.need.trim().is_empty() || question.need.contains('\n') {
            return refuse("invalid_input", "card.need", "Every question is one clear line that stands on its own");
        }
        let own_why = if question.why.trim().is_empty() { why } else { question.why.as_str() };
        let mut card = CardSpec::new(CardKind::Decide, question.need.trim()).why(own_why.trim());
        card.title = question.title.clone();
        card.need = question.need.clone();
        card.recommended = question.recommended.clone();
        card.group = Some(QuestionGroup { id: group.0.clone(), index: (at + 1) as u8, total: questions.len() as u8 });
        Ok((QuestionGroup::card_id(group, at + 1), card, question.options.clone()))
    }).collect()
}
pub(crate) fn no_cancelled_dependency(domain: &DomainState, dependencies: &BTreeSet<TaskId>) -> Result<()> {
    match dependencies.iter().find(|d| domain.tasks.get(*d).is_some_and(Task::cancelled)) {
        Some(cancelled) => refuse("invalid_input", "dependencies", &format!(
            "Task {cancelled} is cancelled, so a task that waits for it would never start: leave it out, wait for the task that replaces it, or reopen it")),
        None => Ok(()),
    }
}
pub(crate) fn busy_with<'a>(domain: &'a DomainState, agent: &AgentId, except: &TaskId) -> Option<&'a Task> {
    domain.tasks.values().find(|t| &t.id != except && t.agent_id.as_ref() == Some(agent) && !t.over())
}
/// A node works on one Task for its whole life: the other Task, open or not, it holds or held.
pub(crate) fn used_by_other(domain: &DomainState, agent: &AgentId, except: &TaskId) -> Result<()> {
    match domain.tasks.values().find(|t| &t.id != except && t.agent_id.as_ref() == Some(agent)) {
        Some(other) => fail("agent_used", &format!(
            "Node {} already worked on task “{}”, and a node works on one task only: launch a new node for this task with launch.",
            domain.agents.get(agent).map_or(agent.0.as_str(), |a| a.name.as_str()), other.title)),
        None => Ok(()),
    }
}
pub(crate) fn free(domain: &DomainState, agent: &AgentId, task: &TaskId) -> Result<()> {
    match busy_with(domain, agent, task) {
        Some(other) => fail("agent_busy", &format!("Agent {} already works on Task {}: launch a new node for this Task", agent.0, other.id.0)),
        None => Ok(()),
    }
}
pub(crate) fn task_editor(domain: &DomainState, actor: &Actor, task: &TaskId) -> Result<()> {
    domain.active(task)?;
    if matches!(actor, Actor::Agent { .. }) {
        domain.assigned(actor, task)?;
    } else {
        domain.manager(actor)?;
    }
    Ok(())
}
pub(crate) fn suggests(i: &Interaction) -> bool {
    matches!(i.author, Author::Agent { .. }) && i.recipient == Recipient::Orchestrator && i.card.kind == CardKind::Propose
        && matches!(i.payload, InteractionPayload::Question { .. })
}
/// The orchestrator settles a node's suggestion with one decision, in one command: a new task
/// is created here, under a request of its own, or nothing is recorded at all.
pub(crate) fn settle_suggestion(domain: &mut DomainState, actor: &Actor, interaction_id: &InteractionId, decision: &SuggestionDecision,
    effects: &mut Vec<DomainEffect>, created: &mut Vec<String>, lifecycles: &mut Lifecycles) -> Result<()> {
    domain.fence(actor)?;
    let discarded_by_alondra = matches!(actor, Actor::System) && matches!(decision, SuggestionDecision::Discard { .. });
    if !matches!(actor, Actor::Orchestrator { .. }) && !discarded_by_alondra {
        return fail("forbidden", "Only the orchestrator settles a suggestion; Alondra only discards one left unsettled");
    }
    let i = domain.interaction(interaction_id)?.clone();
    let (CardKind::Propose, Author::Agent { .. }, Scope::Task { task_id }) = (i.card.kind, &i.author, &i.scope) else {
        return refuse("invalid_action_for_kind", "interaction_id", "Only a node's suggestion is settled: answer other questions with answer_question");
    };
    match &i.payload {
        InteractionPayload::Question { answer: Some(_), .. } =>
            return refuse("question_already_answered", "interaction_id", "This suggestion is already settled and its decision is final"),
        InteractionPayload::Question { answer: None, .. } => {}
        _ => return fail("invalid_action_for_kind", "This Interaction cannot be answered"),
    }
    if i.withdrawn {
        return fail("withdrawn", "Its author withdrew this suggestion");
    }
    match decision {
        SuggestionDecision::NewTask { task_id: new_task, request_id, title, launch, dependencies, note } => {
            if let Some(note) = note {
                nonempty(note)?;
            }
            id(&request_id.0)?;
            apply(domain, actor, &Command::CreateRequest {
                request_id: request_id.clone(), body: format!("{}\n\n{}", i.card.effective_title(), i.body),
                auto_merge: false, maintenance: false, message: true,
            }, effects, created, lifecycles)?;
            if let (Author::Agent { agent_id }, Some(request)) = (&i.author, domain.requests.get_mut(request_id)) {
                request.origin = RequestOrigin::Node { agent_id: agent_id.clone() };
            }
            apply(domain, actor, &Command::TitleRequest { request_id: request_id.clone(), title: title.clone() }, effects, created, lifecycles)?;
            apply(domain, actor, &Command::CreateTask { priority: Default::default(), plan_items: None, continues: None,
                task_id: new_task.clone(), request_id: request_id.clone(), title: title.clone(), agent_id: None,
                review_prs: false, dependencies: dependencies.clone(), stack: None, launch: Some(launch.clone()),
            }, effects, created, lifecycles)?;
        }
        SuggestionDecision::CurrentTask { note } => {
            nonempty(note)?;
            if domain.task(task_id)?.over() {
                return refuse("task_not_active", "decision.kind",
                    "The task that suggested it has ended, so it cannot do it: create a new task or discard it");
            }
        }
        SuggestionDecision::Discard { reason } => nonempty(reason)?,
    }
    let inputs = decision.note().map(|note| BTreeMap::from([(ANSWER_TEXT.to_owned(), InputValue::Text(note.to_owned()))])).unwrap_or_default();
    let at = domain.revision + 1;
    let i = domain.interactions.get_mut(interaction_id).unwrap();
    if let InteractionPayload::Question { answer, .. } = &mut i.payload {
        *answer = Some(Answer {
            attachments: vec![], option_id: decision.option_id().into(), inputs,
            responder: if discarded_by_alondra { "alondra" } else { "alondra-orchestrator" }.into(), at_revision: at, decision: Some(decision.clone()),
        });
    }
    i.revision = at;
    notify(domain, task_id, Some(interaction_id.clone()), "Suggestion settled", effects)
}
pub(crate) fn node_answer(domain: &DomainState, task_id: &TaskId, card: &InteractionId) -> Result<()> {
    if !domain.answers_a_node_card(task_id, card) {
        return refuse("invalid_input", "answers", &format!("Card {card} is not an answered card of a node of task {task_id}"));
    }
    Ok(())
}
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
    domain.tasks.get_mut(task).expect("the task the user wrote to exists").pending_user_inputs.insert(input);
}
pub(crate) fn notify(
    domain: &DomainState,
    task: &TaskId,
    interaction: Option<InteractionId>,
    message: &str,
    effects: &mut Vec<DomainEffect>,
) -> Result<()> {
    if let Some(agent_id) = &domain.task(task)?.agent_id {
        effects.push(DomainEffect::NotifyAgent {
            agent_id: agent_id.clone(),
            task_id: Some(task.clone()),
            interaction_id: interaction,
            message: message.into(),
        });
    }
    Ok(())
}
/// The Tasks a node's work after its merge waits on, from the Tasks or pull requests it named.
pub(crate) fn wait_targets(domain: &DomainState, task: &TaskId, targets: &[WaitTarget], with_reason: bool) -> Result<BTreeSet<TaskId>> {
    if targets.is_empty() {
        return Ok(BTreeSet::new());
    }
    if !with_reason {
        return refuse("invalid_input", "reason",
            "waits_for needs reason: say in one line what you will do once what you wait for lands");
    }
    if domain.merged_pr(domain.task(task)?).is_none() {
        return refuse("invalid_input", "waits_for",
            "waits_for is for work after your pull request merged; before that, declare wait_for_tasks with the other task id");
    }
    let mut waited = BTreeSet::new();
    for target in targets {
        let other = match target {
            WaitTarget::Task { task_id } => match domain.tasks.get(task_id) {
                Some(t) => t,
                None => return refuse("invalid_input", "waits_for",
                    &format!("No Alondra task is called {task_id}: name the task by its id, or its pull request by repository and number")),
            },
            WaitTarget::PullRequest { repository, number } => {
                let pr = domain.pull_requests.values().find(|pr| pr.is_tracked() && !pr.identity.is_unresolvable() && pr.number == *number
                    && (pr.repository.eq_ignore_ascii_case(repository) || pr.aliases.iter().any(|alias| alias.eq_ignore_ascii_case(repository))));
                match pr.and_then(|pr| domain.tasks.get(&pr.task_id)) {
                    Some(t) => t,
                    None => return refuse("invalid_input", "waits_for", &format!(
                        "No Alondra task registered {repository}#{number}, so Alondra cannot see when it lands: ask the orchestrator for a task that delivers it, then wait on that task")),
                }
            }
        };
        if other.id == *task {
            return refuse("invalid_input", "waits_for", "Your task cannot wait on itself: name the other task or its pull request");
        }
        if other.cancelled() {
            return refuse("invalid_input", "waits_for",
                &format!("“{}” was cancelled, so it never lands: ask the orchestrator what replaces it", other.title));
        }
        if domain.landed(other) {
            return refuse("invalid_input", "waits_for",
                &format!("“{}” has already landed: go on with your work without waiting for it", other.title));
        }
        waited.insert(other.id.clone());
    }
    Ok(waited)
}
pub(crate) fn task_wait_result(domain: &DomainState, task: &Task) -> Landed {
    Landed {
        title: task.title.clone(),
        cancelled: task.cancelled(),
        result: task.final_presentation.as_ref().and_then(|p| domain.interactions.get(p)).map(|p| result_excerpt(&p.body).text),
        merged_pr: domain.merged_pr(task).map(|pr| format!("https://{}/{}/pull/{}", pr.host, pr.repository, pr.number)),
        reason: None,
        told: false,
    }
}
/// Each Task `t` depends on, with what it left: its final result and its merged PR, and the
/// cancelled ones Alondra took out of its waits since its node was last told.
pub(crate) fn landed_dependencies(domain: &DomainState, t: &Task) -> Vec<Landed> {
    t.dependencies.iter()
        .filter_map(|id| t.ended_task_waits.get(id).cloned().or_else(|| domain.tasks.get(id).map(|dep| task_wait_result(domain, dep))))
        .chain(untold_waits(t).cloned())
        .collect()
}
/// Moves one phase of an approved plan to a new Task: the points leave the Task that held
/// them, so each point of the plan stays with exactly one Task. A task whose every point is
/// taken (a design-only task whose plan is built elsewhere) is left with none, so nothing it owes blocks its delivery.
pub(crate) fn take_plan_items(domain: &mut DomainState, task_id: &TaskId, request_id: &RequestId, taken: &PlanItems) -> Result<()> {
    let source = domain.tasks.get(&taken.from_task).filter(|t| t.request_id == *request_id);
    let Some(source) = source else {
        return refuse("invalid_input", "plan_items.from_task", "plan_items takes points from a task of this same request");
    };
    if matches!(source.state, TaskState::AwaitingBlocker | TaskState::ForYourReview | TaskState::Closing | TaskState::Done | TaskState::Cancelled) {
        return refuse("plan_items_unavailable", "plan_items.from_task",
            "that task has already delivered or closed, so its points are no longer free to take: create a new request for the work left");
    }
    let Some(held) = domain.checklists.get(&taken.from_task) else {
        return refuse("invalid_input", "plan_items.from_task", "that task has no approved plan to take points from");
    };
    let wanted: BTreeSet<&str> = taken.items.iter().map(String::as_str).collect();
    if wanted.is_empty() || wanted.len() != taken.items.len() || wanted.iter().any(|id| !held.items.iter().any(|item| item.id == *id)) {
        return refuse("plan_items_unknown", "plan_items.items",
            "name each point once, by its number in the approved plan, among the points that task still holds");
    }
    let (moved, kept): (Vec<_>, Vec<_>) = held.items.iter().cloned().partition(|item| wanted.contains(item.id.as_str()));
    let plan = held.plan.clone();
    domain.checklists.insert(taken.from_task.clone(), Checklist { plan: plan.clone(), items: kept });
    domain.checklists.insert(task_id.clone(), Checklist { plan, items: moved });
    Ok(())
}
pub(crate) fn ready_to_start(domain: &DomainState, t: &Task) -> Result<()> {
    domain.waits_are_over(t)?;
    domain.stack_ready(t)
}
pub(crate) fn plan_waits(domain: &DomainState, task: &TaskId) -> Result<()> {
    let waited = domain.waited_tasks(task);
    if waited.is_empty() {
        return Ok(());
    }
    refuse("task_waiting", "option_id", &plan_while_waiting_notice(&waited))
        .map_err(|error| error.because(Refusal::WaitsForTask { title: waited.join(", ") }))
}
/// What the user chose on a start problem card that the domain does itself: cancel the task, or
/// let it start without the cancelled task it waited for. "Try again" is the daemon's to do.
pub(crate) fn settle_start_problem(domain: &mut DomainState, actor: &Actor, card: &InteractionId, option: &str, effects: &mut Vec<DomainEffect>, lifecycles: &mut Lifecycles) -> Result<()> {
    let Some(i) = domain.interactions.get(card).filter(|i| i.system_card == Some(SystemCard::StartProblem) && i.author == Author::System) else { return Ok(()) };
    let Scope::Task { task_id } = i.scope.clone() else { return Ok(()) };
    let Ok(problem) = serde_json::from_str::<StartProblem>(&i.body) else { return Ok(()) };
    if domain.tasks.get(&task_id).is_none_or(Task::over) {
        return Ok(());
    }
    match (option, problem) {
        (START_CANCEL, _) => domain.close_task(actor, &task_id, effects, lifecycles)?,
        (START_RETRY, StartProblem::StageStartRefused { .. }) => retry_stage_handover(domain, &task_id),
        (START_WITHOUT, StartProblem::DependencyCancelled { dependency }) => {
            domain.invalidate(&task_id);
            let t = domain.tasks.get_mut(&task_id).unwrap();
            t.dependencies.remove(&dependency);
            t.delivered_dependencies.remove(&dependency);
            if t.stack.as_ref().is_some_and(|stack| stack.upstream_task == dependency) {
                t.stack = None;
            }
        }
        _ => {}
    }
    Ok(())
}

pub(crate) fn schedule_unchanged(domain: &DomainState, id: &ScheduleId, expected: Option<i64>) -> Result<()> {
    let Some(expected) = expected else {
        return Ok(());
    };
    if domain
        .schedule
        .schedules
        .get(id)
        .is_some_and(|s| s.revision != expected)
    {
        let mut e = DomainError::new("stale_revision", "Schedule changed; refresh before applying");
        e.current_revision = Some(domain.revision);
        return Err(e);
    }
    Ok(())
}
pub(crate) fn apply(
    domain: &mut DomainState,
    actor: &Actor,
    c: &Command,
    effects: &mut Vec<DomainEffect>,
    created: &mut Vec<String>,
    lifecycles: &mut Lifecycles,
) -> Result<()> {
    domain.refuse_untracked_prs(c)?;
    match c {
        Command::ObservePrAddress { pr_id, read, read_started_at, verdict } => {
            system(actor)?;
            observe_pr_address(domain, pr_id, read, *read_started_at, verdict, effects)?;
        }
        Command::DetachPr { pr_id, at } => {
            detach_pr(domain, actor, pr_id, *at, effects, lifecycles)?;
        }
        Command::SnoozeCard { interaction_id, until, now } => {
            domain.snooze_guard(actor, interaction_id, *until, *now, domain)?;
            let card = domain.interactions.get_mut(interaction_id).unwrap();
            card.snoozed_until = Some(*until);
            card.revision = domain.revision + 1;
        }
        Command::UnsnoozeCard { interaction_id } => {
            domain.unsnooze_guard(actor, interaction_id)?;
            resurface_card(domain, interaction_id, effects);
        }
        Command::ResurfaceDueCards { now } => {
            system(actor)?;
            let due: Vec<_> = domain.interactions.values()
                .filter(|i| i.snoozed_until.is_some_and(|until| until <= *now) && domain.open(i))
                .map(|i| i.id.clone()).collect();
            for id in due { resurface_card(domain, &id, effects); }
        }
        Command::CreateSchedule { schedule } => {
            system(actor)?;
            id(&schedule.id.0)?;
            schedule.validate()?;
            if schedule.revision != 1 || schedule.deleted_at.is_some() {
                return fail("invalid_input", "New Schedule needs revision one and no deletion");
            }
            if domain.schedule.schedules.contains_key(&schedule.id) {
                return fail("idempotency_conflict", "Schedule ID already exists");
            }
            domain.schedule
                .schedules
                .insert(schedule.id.clone(), schedule.clone());
            created.push(schedule.id.0.clone());
        }
        Command::UpdateSchedule { schedule } => {
            system(actor)?;
            id(&schedule.id.0)?;
            schedule.validate()?;
            let current = domain
                .schedule
                .schedules
                .get(&schedule.id)
                .ok_or_else(|| DomainError::new("not_found", "Schedule does not exist"))?;
            if current.deleted_at.is_some() || schedule.deleted_at.is_some() {
                return fail("not_found", "Schedule was deleted");
            }
            if domain.schedule.runs.values().any(|run| {
                run.schedule_id == schedule.id && run.state == ScheduleRunState::Launching
            }) {
                return fail("conflict", "Schedule run is being sent");
            }
            if current.revision.checked_add(1) != Some(schedule.revision) {
                return fail("stale_revision", "Schedule revision must advance by one");
            }
            domain.schedule
                .schedules
                .insert(schedule.id.clone(), schedule.clone());
        }
        Command::DeleteSchedule {
            schedule_id,
            deleted_at,
            expected_schedule_revision,
        } => {
            system(actor)?;
            if *deleted_at < 0 {
                return fail("invalid_input", "Invalid deletion time");
            }
            schedule_unchanged(domain, schedule_id, *expected_schedule_revision)?;
            let schedule = domain
                .schedule
                .schedules
                .get_mut(schedule_id)
                .ok_or_else(|| DomainError::new("not_found", "Schedule does not exist"))?;
            if schedule.deleted_at.is_some() {
                return fail("not_found", "Schedule was deleted");
            }
            if domain.schedule.runs.values().any(|run| {
                &run.schedule_id == schedule_id && run.state == ScheduleRunState::Launching
            }) {
                return fail("conflict", "Schedule run is being sent");
            }
            if schedule.revision >= MAX_REVISION as i64 {
                return fail("invalid_input", "Schedule revision limit reached");
            }
            schedule.revision += 1;
            schedule.enabled = false;
            schedule.next_run = None;
            schedule.deleted_at = Some(*deleted_at);
        }
        Command::ClaimScheduleRun {
            schedule_id,
            run_id,
            origin,
            now,
            next_after_now,
            expected_schedule_revision,
        } => {
            system(actor)?;
            id(&run_id.0)?;
            schedule_unchanged(domain, schedule_id, *expected_schedule_revision)?;
            domain.schedule.claim(
                schedule_id,
                run_id.clone(),
                *origin,
                *now,
                *next_after_now,
            )?;
            created.push(run_id.0.clone());
        }
        Command::RecordScheduleRunSent {
            run_id,
            request,
            task,
            launch,
            finished_at,
        } => {
            system(actor)?;
            id(&request.id.0)?;
            id(&task.id.0)?;
            nonempty(&request.body)?;
            nonempty(&task.title)?;
            let run = domain
                .schedule
                .runs
                .get(run_id)
                .ok_or_else(|| DomainError::new("not_found", "Schedule run not found"))?;
            let definition = run
                .definition_snapshot
                .as_ref()
                .ok_or_else(|| DomainError::new("invalid_input", "Run has no claimed definition"))?;
            launch.validate(definition)?;
            let project = definition.project.clone();
            if request.body != definition.text
                || task.title != definition.title
                || task.request_id != request.id
                || request.closed
                || task.agent_id.is_some()
                || task.state != TaskState::NotStarted
                || task.started
                || task.final_presentation.is_some()
                || task.pr_id.is_some()
                || !task.dependencies.is_empty()
                || task.stack.is_some()
                || !task.documents.is_empty()
                || task.archived
            {
                return fail("invalid_input", "Request and Task must match the claimed Schedule definition and initial Task state");
            }
            if domain.requests.contains_key(&request.id) || domain.tasks.contains_key(&task.id) {
                return fail("idempotency_conflict", "Scheduled Request or Task ID already exists");
            }
            domain.schedule.record_sent(
                run_id,
                request.id.clone(),
                task.id.clone(),
                launch.clone(),
                *finished_at,
            )?;
            domain.requests.insert(request.id.clone(), Request { origin: RequestOrigin::Schedule, ..request.clone() });
            domain.tasks.insert(task.id.clone(), Task { project, ..task.clone() });
            domain.plan_lifecycle(lifecycles, &task.id)?;
            created.push(request.id.0.clone());
            created.push(task.id.0.clone());
        }
        Command::ClaimScheduleLaunch { run_id, now } => {
            system(actor)?;
            domain.scheduled_launch_guard(run_id)?;
            domain.schedule.claim_launch(run_id, *now)?;
        }
        Command::RecordScheduleLaunchHanded { run_id, session_id, agent_id, finished_at } => {
            system(actor)?;
            if let Some(agent_id) = agent_id {
                if !domain.agents.contains_key(agent_id) {
                    return fail("not_found", "Agent missing");
                }
                let task_id = domain.schedule.runs.get(run_id)
                    .and_then(|run| run.task_id.clone())
                    .ok_or_else(|| DomainError::new("conflict", "Scheduled Run has no Task"))?;
                let task = domain.active(&task_id)?;
                if task.agent_id.is_some() {
                    return fail("conflict", "Scheduled Task is already assigned");
                }
                domain.schedule.record_launch_handed(run_id, session_id.clone(), Some(agent_id.clone()), *finished_at)?;
                domain.admit_node(&task_id, agent_id, lifecycles)?;
            } else {
                domain.schedule.record_launch_handed(run_id, session_id.clone(), None, *finished_at)?;
            }
        }
        Command::RaiseStartProblem { task_id, problem } => {
            system(actor)?;
            let task = domain.task(task_id)?;
            if task.over() {
                return fail("task_not_active", "A closed Task has nothing to start");
            }
            if domain.open_start_problem(task_id).is_some() {
                return Ok(());
            }
            let title = task.title.clone();
            let n = domain.interactions.keys().filter(|i| i.0.starts_with(&format!("{START_PROBLEM_PREFIX}{}-", task_id.0))).count() + 1;
            let problem_id = InteractionId(format!("{START_PROBLEM_PREFIX}{}-{n}", task_id.0));
            let dependency = match problem {
                StartProblem::DependencyCancelled { dependency } => domain.tasks.get(dependency).map(|t| t.title.as_str()),
                _ => None,
            };
            let card = CardSpec { system: Some(SystemCard::StartProblem), ..alondra_domain_model::start_problem::card(&title, problem, dependency, alondra_core::text::Lang::En) };
            let options = alondra_domain_model::start_problem::options(problem, alondra_core::text::Lang::En);
            let recipient = match problem {
                StartProblem::PlanRefused { .. } => Recipient::Orchestrator,
                _ => Recipient::User,
            };
            domain.insert_interaction(
                actor,
                &problem_id,
                &Scope::Task { task_id: task_id.clone() },
                &recipient,
                &serde_json::to_string(problem).map_err(|e| DomainError::new("invalid_input", e.to_string()))?,
                false,
                &[],
                InteractionPayload::Question { options, answer: None },
                &card,
                Source::Problem,
            )?;
            created.push(problem_id.0.clone());
            effects.push(match recipient {
                Recipient::Orchestrator => DomainEffect::NotifyOrchestrator { interaction_id: Some(problem_id), request_id: None },
                _ => DomainEffect::NotifyUser { task_id: Some(task_id.clone()), interaction_id: problem_id },
            });
        }
        Command::RecordScheduleRunFailed {
            run_id,
            reason,
            finished_at,
        } => {
            system(actor)?;
            domain.schedule
                .record_failed(run_id, reason.clone(), *finished_at)?;
            let open_task = domain.schedule.runs[run_id].task_id.as_ref().and_then(|id| domain.tasks.get(id))
                .filter(|task| !task.over() && !task.archived).cloned();
            if let Some(task) = open_task {
                effects.push(DomainEffect::ScheduleLaunchFailed {
                    task_id: task.id.clone(),
                    title: task.title.clone(),
                    reason: reason.trim().to_owned(),
                });
                let problem = InteractionId(format!("{LAUNCH_PROBLEM_PREFIX}{}", run_id.0));
                let mut card = CardSpec::new(CardKind::Problem, clip(&format!("Scheduled task \"{}\" could not start", task.title), CardSpec::NEED_MAX))
                    .why(clip(reason, CardSpec::WHY_MAX))
                    .content(ContentKind::Diagnosis, reason.trim());
                card.system = Some(SystemCard::LaunchProblem { run: run_id.0.clone() });
                domain.insert_interaction(
                    actor,
                    &problem,
                    &Scope::Task { task_id: task.id.clone() },
                    &Recipient::User,
                    reason.trim(),
                    false,
                    &[],
                    InteractionPayload::Question {
                        options: vec![
                            QuestionOption { id: LAUNCH_RETRY_OPTION.into(), label: "Try again".into(), description: Some("Launch this schedule once more".into()) },
                            QuestionOption { id: "seen".into(), label: "Skip it".into(), description: Some("Its task is cancelled; the schedule runs again at its next time".into()) },
                        ],
                        answer: None,
                    },
                    &card,
                    Source::Problem,
                )?;
                created.push(problem.0.clone());
                effects.push(DomainEffect::NotifyUser { task_id: Some(task.id), interaction_id: problem });
            }
        }
        Command::InterruptScheduleRunsOnRestart => {
            system(actor)?;
            domain.schedule.interrupt_on_restart();
        }
        Command::ReviewWaits => {
            system(actor)?;
            set_right_unseen_merged_reviews(domain, lifecycles)?;
            review_all_merged_work(domain, effects, created, lifecycles)?;
        }
        Command::BeginAccountLogin { account, attempt, started_at } => begin_account_login(domain, actor, account, attempt, *started_at)?,
        Command::CancelAccountLogin { account, attempt } => cancel_account_login(domain, actor, account, attempt)?,
        Command::RecordAccountLogin { login } => record_account_login(domain, actor, login)?,
        Command::AnnounceRequestTasks => {
            domain.announce_guard(actor)?;
            announce_request_tasks(domain, false, created, effects)?;
        }
        Command::AcknowledgeRequestTasks => {
            domain.announce_guard(actor)?;
            announce_request_tasks(domain, true, created, effects)?;
        }
        Command::RecordAccounts { accounts, reserve } => record_accounts_command(domain, actor, accounts, reserve, lifecycles)?,
        Command::RecordAccountPolicyRefused { provider, account } => record_account_policy_refused(domain, actor, provider, account)?,
        Command::RecordDistribution { policy, move_when_exhausted } => record_distribution(domain, actor, policy, move_when_exhausted)?,
        Command::ChangeAccounts { provider, change } => change_accounts_command(domain, actor, provider, change)?,
        Command::SetAccountOrder { order, expected_config_version } => set_account_order(domain, actor, order, expected_config_version)?,
        Command::ReplaceAccountConfiguration { accounts, expected_config_version } => replace_account_configuration_command(domain, actor, accounts, expected_config_version)?,
        Command::RecordAccountCredential { account, set } => record_account_credential(domain, actor, account, *set)?,
        Command::RecordAccountConfiguration { order, version } => record_account_configuration(domain, actor, order, version)?,
        Command::RecordModelCatalog { catalog } => record_model_catalog(domain, actor, catalog, lifecycles)?,
        Command::RequestTaskSelection { task_id, expected_selection, selection, pending } => request_task_selection(domain, actor, task_id, expected_selection, selection, pending, lifecycles)?,
        Command::MoveTask { task_id, expected_selection, account } => move_task(domain, actor, task_id, expected_selection, account, lifecycles)?,
        Command::RecordTaskSelection { task_id, selection, pending } => record_task_selection(domain, actor, task_id, selection, pending)?,
        Command::RecordModelProfiles { profiles, version } => record_model_profiles(domain, actor, profiles, version)?,
        Command::RecordImplementerTrial { trial } => {
            record_implementer_trial(domain, actor, trial.as_ref())?;
        }
        Command::SetModelProfile { provider, profile, policy, expected_config_version } => set_model_profile(domain, actor, provider, profile, policy, expected_config_version)?,
        Command::RecordAccountUsage { provider, account, reading, at, day } => record_account_usage(domain, actor, provider, account, reading, at, day)?,
        Command::CreateCardReply { request_id, interaction_id, body, auto_merge } => {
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
        }
        Command::CreateRequest { request_id, body, auto_merge, maintenance, message } => {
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
        }
        Command::CloseRequest { request_id, answer, withdrawn, title, headline, folded_into, covered_by, outcome } => {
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
        }
        Command::RegisterAgent { agent_id, name, at } => {
            system(actor)?;
            id(&agent_id.0)?;
            nonempty(name)?;
            if domain.agents.contains_key(agent_id) {
                return fail("invalid_input", "Agent instance already exists");
            };
            domain.agents.insert(
                agent_id.clone(),
                Agent {
                    id: agent_id.clone(),
                    name: name.clone(),
                    phase: NodePhase::ThroughSdk,
                    since: *at,
                },
            );
            created.push(agent_id.0.clone());
        }
        Command::MoveNode { agent_id, event } => {
            system(actor)?;
            move_node(domain, agent_id, event, lifecycles)?;
        }
        Command::RecordLastWords { agent_id, text } => {
            system(actor)?;
            if !domain.agents.contains_key(agent_id) {
                return fail("not_found", "Agent missing");
            }
            domain.last_words.insert(agent_id.clone(), clip(text.trim(), LAST_WORDS_MAX));
        }
        Command::RecordTurnHolds { holds } => {
            system(actor)?;
            let changed: Vec<TaskId> = domain.tasks.values()
                .filter(|task| task.turn_held != holds.get(&task.id).copied()).map(|task| task.id.clone()).collect();
            for id in changed {
                domain.tasks.get_mut(&id).unwrap().turn_held = holds.get(&id).copied();
            }
        }
        Command::ReturnSlots { task_ids } => {
            system(actor)?;
            for id in task_ids {
                if domain.at_a_pause(domain.task(id)?) {
                    domain.tasks.get_mut(id).unwrap().slot_since = None;
                }
            }
        }
        Command::RecordDiskRoom { short } => {
            system(actor)?;
            domain.disk_short = *short;
        }
        Command::AdvanceOrchestratorGeneration { generation } => {
            system(actor)?;
            if *generation <= domain.orchestrator_generation || *generation > MAX_REVISION {
                return fail("stale_generation", "Generation must advance monotonically");
            };
            domain.orchestrator_generation = *generation;
        }
        Command::BindOrchestratorSession { session_id } => {
            system(actor)?;
            if session_id.0.trim().is_empty() {
                return fail("invalid_input", "The orchestrator's session id is empty");
            }
            domain.orchestrator_session = Some(session_id.clone());
            domain.orchestrator_batch_base = Some(domain.revision + 1);
        }
        Command::CreateTask {
            task_id,
            request_id,
            title,
            agent_id,
            review_prs,
            dependencies,
            stack,
            launch,
            plan_items,
            continues,
            priority,
        } => {
            domain.fence(actor)?;
            if !matches!(actor, Actor::Orchestrator { .. }) {
                return fail("forbidden", "Only the orchestrator creates Tasks: the user asks for work with a Request, which the orchestrator splits into Tasks");
            }
            id(&task_id.0)?;
            nonempty(title)?;
            match launch.as_ref().map(LaunchPlan::missing) {
                None => return refuse("launch_plan_required", "launch",
                    "every Task is created with its launch plan: pass launch with at least name and cwd (and, with auto effort, model and reason), so Alondra starts it by itself when there is room and what it depends on is done"),
                Some(Some(field)) => return refuse("launch_plan_required", field, "a launch plan needs a name and a folder to start the node in"),
                Some(None) => {}
            }
            if domain.tasks.contains_key(task_id) {
                return fail("invalid_input", "Task already exists");
            };
            no_cancelled_dependency(domain, dependencies)?;
            let Some(request) = domain.requests.get(request_id).filter(|r| !r.closed) else {
                return fail("not_found", "Open Request required");
            };
            if request.title.is_none() && domain.tasks.values().any(|task| task.request_id == *request_id) {
                return refuse(
                    "request_title_required",
                    "request.title",
                    "Name the Request with title_request (a few words, in the user's language, never the prompt) before adding a second Task",
                );
            }
            if continues.is_none() && plan_items.is_none() && !may_add_task(domain, request_id) {
                return refuse("request_has_tasks", "request_id",
                    "this Request already has Tasks from an earlier batch: fold what is new into the Task that covers it (send it to that Task's node), or create a new Request for separate work");
            }
            if let Some(original) = continues {
                continuation_refusal(domain, original, request_id, plan_items.is_some())?;
            }
            if agent_id
                .as_ref()
                .is_some_and(|a| !domain.agents.contains_key(a))
            {
                return fail("not_found", "Agent missing");
            };
            if let Some(agent) = agent_id {
                free(domain, agent, task_id)?;
                if matches!(actor, Actor::Orchestrator { .. }) {
                    used_by_other(domain, agent, task_id)?;
                }
            }
            domain.tasks.insert(
                task_id.clone(),
                Task {
                    id: task_id.clone(),
                    request_id: request_id.clone(),
                    agent_id: agent_id.clone(),
                    title: title.clone(),
                    state: TaskState::NotStarted,
                    revision: domain.revision + 1,
                    created_revision: domain.revision + 1,
                    started: false,
                    review_prs: *review_prs,
                    final_presentation: None, pending_user_inputs: Default::default(),
                    pr_id: None,
                    later_prs: vec![],
                    opened_prs: BTreeSet::new(),
                    dependencies: dependencies.clone(),
                    stack: stack.clone(),
                    documents: BTreeMap::new(),
                    archived: false,
                    model: None,
                    ended_task_waits: Default::default(), command_runs: Default::default(), github_wait: None, delivered_dependencies: Default::default(), blocks: Default::default(), verdict: None, review_rounds: 0, wrap_up: WrapUp::default(), priority: *priority, paused_in_queue: None, running_reason: None, turn_held: None, slot_since: None, slot: Default::default(), host_failures: Default::default(), node_tools: None, ending: None, stalls: 0, stall_closing: None, open_pr: None, released: None, stages: Default::default(), specs: Default::default(), validation: Default::default(), continues: continues.clone(), worktrees: Default::default(), provider: Default::default(), selection: None, pending_selection: None, move_refused: None, fresh_session: None, native_retries: None, cancelled_new_session: None, account: None, allowed: Default::default(), project: launch.as_ref().and_then(|launch| launch.project.clone()),
                },
            );
            domain.dependency_graph()?;
            if let Some(original) = continues {
                take_over(domain, task_id, original);
            } else if let Some(taken) = plan_items {
                take_plan_items(domain, task_id, request_id, taken)?;
            } else if let Some(approved) = domain.request_plans.get(request_id) {
                if domain.checklists.values().any(|c| c.plan == approved.presentation_id) {
                    return refuse("approved_plan_has_task", "plan_items",
                        "this request's approved plan already has a task: name with plan_items the points of that plan this task takes from the task that holds them, or create a new request for work the plan does not cover");
                }
                let plan = &domain.interactions[&approved.presentation_id];
                let checklist = Checklist { plan: approved.presentation_id.clone(), items: checklist_items(plan.card.plan.as_deref().unwrap_or_default()) };
                domain.checklists.insert(task_id.clone(), checklist);
            }
            domain.plan_lifecycle(lifecycles, task_id)?;
            if let Some(agent) = agent_id {
                domain.decide(lifecycles, task_id, LifecycleRecord::Admitted { node: agent.clone(), execution: None })?;
            }
            created.push(task_id.0.clone());
        }
        Command::AssignTask { task_id, agent_id, model } => {
            domain.not_continued(task_id)?;
            not_held_for_plan_review(domain, task_id)?;
            domain.not_ending(task_id)?;
            if matches!(actor, Actor::System) {
                let t = domain.task(task_id)?;
                if t.state != TaskState::NotStarted || t.started || t.agent_id.is_some() {
                    return fail("conflict", "Task already has a node");
                }
            } else {
                domain.manager(actor)?;
            }
            domain.active(task_id)?;
            if domain.schedule.runs.values().any(|run| run.task_id.as_ref() == Some(task_id)
                && run.launch.as_ref().is_some_and(|launch| matches!(launch.state,
                    ScheduleLaunchState::Pending | ScheduleLaunchState::Dispatching))) {
                return fail("conflict", "Scheduled Task launch is pending or dispatching");
            }
            if !domain.agents.contains_key(agent_id) {
                return fail("not_found", "Agent missing");
            };
            if domain.task(task_id)?.agent_id.as_ref() != Some(agent_id) {
                if matches!(actor, Actor::Orchestrator { .. } | Actor::System) {
                    used_by_other(domain, agent_id, task_id)?;
                }
                free(domain, agent_id, task_id)?;
                domain.invalidate(task_id);
                domain.admit_node(task_id, agent_id, lifecycles)?;
            }
            if model.is_some() {
                domain.tasks.get_mut(task_id).unwrap().model = model.clone();
            }
        }
        Command::TitleRequest { request_id, title } => {
            domain.manager(actor)?;
            nonempty(title)?;
            if title.chars().count() > REQUEST_TITLE_LIMIT {
                return fail("invalid_input", "Request title is too long");
            }
            domain.requests
                .get_mut(request_id)
                .ok_or_else(|| DomainError::new("not_found", "Request missing"))?
                .title = Some(title.clone());
        }
        Command::RetitleTask { task_id, title } => {
            domain.manager(actor)?;
            nonempty(title)?;
            domain.task(task_id)?;
            domain.tasks.get_mut(task_id).unwrap().title = title.clone();
        }
        Command::WaitForTasks { task_id, tasks } => {
            let task = domain.assigned(actor, task_id)?;
            domain.not_ending(task_id)?;
            if let Some(presentation) = task.final_presentation.as_ref().and_then(|id| domain.interactions.get(id))
                && domain.handed_back(presentation).is_none() {
                return refuse("conflict", "task_id", "Your final result is still under review: withdraw it before declaring a task wait");
            }
            if tasks.is_empty() {
                return refuse("invalid_input", "tasks", "Name at least one task to wait for");
            }
            for other in tasks {
                id(&other.0)?;
                domain.task(other)?;
                if other == task_id {
                    return refuse("dependency_cycle", "tasks", "A task cannot wait for itself");
                }
            }
            let mut ended = vec![];
            let mut waited = vec![];
            for other in tasks {
                let task = domain.task(other)?;
                if task.cancelled() || domain.landed(task) {
                    ended.push((other.clone(), Landed { told: true, ..task_wait_result(domain, task) }));
                }
                if !task.cancelled() {
                    waited.push(other.clone());
                }
            }
            let task = domain.tasks.get_mut(task_id).unwrap();
            for other in &waited {
                task.ended_task_waits.remove(other);
            }
            task.dependencies.extend(waited);
            task.ended_task_waits.extend(ended);
            domain.dependency_graph()?;
        }
        Command::SetDependencies {
            task_id,
            dependencies,
            stack,
            ..
        } => {
            domain.manager(actor)?;
            domain.active(task_id)?;
            if domain.schedule.runs.values().any(|run| run.task_id.as_ref() == Some(task_id)
                && run.launch.as_ref().is_some_and(|launch| matches!(launch.state,
                    ScheduleLaunchState::Pending | ScheduleLaunchState::Dispatching))) {
                return fail("conflict", "Scheduled Task launch is pending or dispatching");
            }
            no_cancelled_dependency(domain, dependencies)?;
            domain.invalidate(task_id);
            let t = domain.tasks.get_mut(task_id).unwrap();
            t.dependencies = dependencies.clone();
            t.stack = stack.clone();
            domain.dependency_graph()?;
        }
        Command::SetRelations { task_id, delivered_dependencies, blocks } => {
            domain.manager(actor)?;
            domain.active(task_id)?;
            for other in delivered_dependencies.iter().chain(blocks) {
                if domain.task(other)?.state == TaskState::Cancelled {
                    return refuse("invalid_input", "relations", "A cancelled task cannot be related: reopen it or leave it out");
                }
            }
            for blocked in blocks {
                let over = domain.task(blocked)?;
                if over.over() || domain.finished(over) {
                    return refuse(
                        "invalid_input",
                        "blocks",
                        &format!("Task {blocked} is already over, so there is nothing to block or review: leave it out"),
                    );
                }
            }
            if !blocks.is_empty() && domain.task(task_id)?.pr_id.is_some() {
                return refuse(
                    "invalid_input",
                    "blocks",
                    "A task with a registered pull request cannot block others: a reviewer delivers a verdict, not a pull request",
                );
            }
            let reviewed = blocks.iter().filter_map(|blocked| domain.tasks.get(blocked)).map(|blocked| blocked.priority).min();
            let t = domain.tasks.get_mut(task_id).unwrap();
            t.delivered_dependencies = delivered_dependencies.clone();
            t.blocks = blocks.clone();
            if let Some(priority) = reviewed {
                t.priority = priority;
            }
            domain.dependency_graph()?;
        }
        Command::SetPriority { task_id, priority } => {
            domain.manager(actor)?;
            domain.active(task_id)?;
            let reviewers: Vec<TaskId> = domain.tasks.values()
                .filter(|other| other.blocks.contains(task_id) && !other.over())
                .map(|other| other.id.clone()).collect();
            if std::iter::once(task_id).chain(&reviewers).all(|id| domain.tasks[id].priority == *priority) {
                return fail("unchanged", &format!("Task {} is already {} priority: nothing changed", task_id.0, format!("{priority:?}").to_lowercase()));
            }
            for id in std::iter::once(task_id).chain(&reviewers) {
                domain.tasks.get_mut(id).unwrap().priority = *priority;
            }
        }
        Command::PauseQueuedTask { task_id, at } => {
            if !matches!(actor, Actor::System) {
                domain.manager(actor)?;
            }
            domain.active(task_id)?;
            let t = domain.task(task_id)?;
            if t.agent_id.is_some() {
                return fail("conflict", "This task already has a node: pause its node instead");
            }
            if t.paused_in_queue.is_some() {
                return fail("unchanged", "This task is already paused");
            }
            domain.tasks.get_mut(task_id).unwrap().paused_in_queue = Some(*at);
        }
        Command::RecordHostStarted { task_id, incarnation } => {
            system(actor)?;
            domain.task(task_id)?;
            domain.tasks.get_mut(task_id).unwrap().slot.host_started(*incarnation);
        }
        Command::RecordHostExited { task_id, incarnation } => {
            system(actor)?;
            domain.task(task_id)?;
            domain.tasks.get_mut(task_id).unwrap().slot.host_exited(*incarnation);
        }
        Command::GrantSlot { task_id } => {
            system(actor)?;
            domain.task(task_id)?;
            if !domain.task(task_id)?.queued() {
                return fail("unchanged", &format!("Task {} does not wait for a slot", task_id.0));
            }
            domain.tasks.get_mut(task_id).unwrap().slot_since = Some(domain.revision + 1);
        }
        Command::StampQueued { task_ids, at } => {
            system(actor)?;
            for id in task_ids {
                domain.task(id)?;
            }
            for id in task_ids {
                if let Some(task) = domain.tasks.get_mut(id) {
                    task.slot.stamp(*at);
                }
            }
        }
        Command::ReconcileHosts { alive, unknown } => {
            system(actor)?;
            for id in alive.keys().chain(unknown) {
                domain.task(id)?;
            }
            let ids: Vec<TaskId> = domain.tasks.values().filter(|t| t.slot.host().is_some() || alive.contains_key(&t.id))
                .map(|t| t.id.clone()).collect();
            for id in ids {
                domain.tasks.get_mut(&id).unwrap().slot.reconcile(alive.get(&id).copied(), unknown.contains(&id));
            }
        }
        Command::ImportQueueTimes { since } => {
            system(actor)?;
            for id in since.keys() {
                domain.task(id)?;
            }
            domain.settle_slots(domain.revision + 1);
            for (id, at) in since {
                if let Some(task) = domain.tasks.get_mut(id) {
                    task.slot.import(*at);
                }
            }
        }
        Command::ResumeQueuedTask { task_id } => {
            if !matches!(actor, Actor::System) {
                domain.manager(actor)?;
            }
            if domain.task(task_id)?.paused_in_queue.is_none() {
                return fail("conflict", "This node or task is not paused");
            }
            domain.tasks.get_mut(task_id).unwrap().paused_in_queue = None;
        }
        Command::RecordVerdict { task_id, presentation_id, verdict } => record_verdict(domain, actor, task_id, presentation_id, verdict, effects)?,
        Command::StartTask { task_id } => {
            domain.not_continued(task_id)?;
            task_editor(domain, actor, task_id)?;
            domain.not_ending(task_id)?;
            let t = domain.task(task_id)?;
            if t.agent_id.is_none() {
                return fail("not_assigned", "Task requires an Agent");
            };
            not_held_for_plan_review(domain, task_id)?;
            let t = domain.task(task_id)?;
            ready_to_start(domain, t)?;
            domain.node_has_run(task_id, lifecycles)?;
        }
        Command::PublishInformation {
            attachments,
            interaction_id,
            scope,
            recipient,
            body,
            card,
        } => {
            if matches!(actor, Actor::Agent { .. }) && matches!(recipient, Recipient::User) {
                return refuse("forbidden", "card.kind", NODES_DO_NOT_NOTIFY);
            }
            if let Scope::Orchestrator { request_id: Some(request) } = scope
                && matches!(recipient, Recipient::User)
                && domain.requests.get(request).is_some_and(|r| r.maintenance)
            {
                return refuse("maintenance_request", "scope.request_id", MAINTENANCE_GETS_NO_CARD);
            }
            if matches!(actor, Actor::Orchestrator { .. })
                && matches!(recipient, Recipient::User)
                && request_of_scope(domain, scope).is_some_and(|r| r.origin.the_user_asked() && !r.maintenance)
            {
                return refuse("outcome_card", "scope", ALONDRA_TELLS_THE_OUTCOME);
            }
            if let Some(existing) = domain.insert_interaction(
                actor,
                interaction_id,
                scope,
                recipient,
                body,
                false,
                attachments,
                InteractionPayload::Information {
                    read_by: BTreeSet::new(),
                },
                card,
                Source::Information,
            )? {
                created.push(existing.0);
                return Ok(());
            }
            created.push(interaction_id.0.clone());
            if matches!(recipient, Recipient::User) {
                effects.push(DomainEffect::NotifyUser {
                    task_id: match scope {
                        Scope::Task { task_id } => Some(task_id.clone()),
                        Scope::Orchestrator { .. } => None,
                    },
                    interaction_id: interaction_id.clone(),
                });
            }
            if matches!(actor, Actor::System) && matches!(recipient, Recipient::Orchestrator) {
                effects.push(DomainEffect::NotifyOrchestrator {
                    interaction_id: Some(interaction_id.clone()),
                    request_id: None,
                });
            }
        }
        Command::AskQuestion {
            attachments,
            interaction_id,
            scope,
            recipient,
            body,
            blocking,
            options,
            card,
        }
        | Command::RequestAction {
            attachments,
            interaction_id,
            scope,
            recipient,
            body,
            blocking,
            options,
            card,
        } => {
            validate_options(options)?;
            refuse_blocking_during_spec_decision(domain, actor, scope, recipient, *blocking)?;
            let payload = if matches!(c, Command::AskQuestion { .. }) {
                InteractionPayload::Question {
                    options: options.clone(),
                    answer: None,
                }
            } else {
                InteractionPayload::ActionRequest {
                    options: options.clone(),
                    answer: None,
                }
            };
            let source = if matches!(c, Command::AskQuestion { .. }) { Source::Question } else { Source::Action };
            domain.insert_interaction(
                actor,
                interaction_id,
                scope,
                recipient,
                body,
                *blocking,
                attachments,
                payload,
                card,
                source,
            )?;
            created.push(interaction_id.0.clone());
            if matches!(recipient, Recipient::User) {
                effects.push(DomainEffect::NotifyUser {
                    task_id: match scope {
                        Scope::Task { task_id } => Some(task_id.clone()),
                        Scope::Orchestrator { .. } => None,
                    },
                    interaction_id: interaction_id.clone(),
                });
            }
            if matches!(recipient, Recipient::Orchestrator) {
                effects.push(DomainEffect::NotifyOrchestrator {
                    interaction_id: Some(interaction_id.clone()),
                    request_id: None,
                });
            }
        }
        Command::AskQuestions { interaction_id, scope, recipient, blocking, why, questions, language } => {
            refuse_blocking_during_spec_decision(domain, actor, scope, recipient, *blocking)?;
            for (card_id, mut card, options) in group_cards(interaction_id, why, questions)? {
                card.language = *language;
                validate_options(&options)?;
                domain.insert_interaction(
                    actor, &card_id, scope, recipient, &card.need, *blocking, &[],
                    InteractionPayload::Question { options, answer: None }, &card, Source::Question,
                )?;
                created.push(card_id.0.clone());
                if matches!(recipient, Recipient::User) {
                    effects.push(DomainEffect::NotifyUser {
                        task_id: match scope {
                            Scope::Task { task_id } => Some(task_id.clone()),
                            Scope::Orchestrator { .. } => None,
                        },
                        interaction_id: card_id.clone(),
                    });
                }
                if matches!(recipient, Recipient::Orchestrator) {
                    effects.push(DomainEffect::NotifyOrchestrator { interaction_id: Some(card_id.clone()), request_id: None });
                }
            }
        }
        Command::AskJudgment { interaction_id, scope, judges, blocking, why, language, replaces, asked, head } => {
            let question = JudgmentQuestion { card: interaction_id, scope, judges, blocking: *blocking, why, lang: *language, replaces: replaces.as_ref(), asked: asked.as_ref(), head: head.as_deref() };
            ask_judgment(domain, actor, question, effects, created)?;
        }
        Command::HoldQuestions { interaction_id, task_id, agent_id, questions } => {
            if !matches!(actor, Actor::System) {
                return fail("forbidden", "Only Alondra holds a hook");
            }
            let scope = Scope::Task { task_id: task_id.clone() };
            domain.assigned(&Actor::Agent { agent_id: agent_id.clone() }, task_id)?;
            for (card_id, card, options) in group_cards(interaction_id, "", questions)? {
                validate_options(&options)?;
                domain.insert_interaction(
                    &Actor::Agent { agent_id: agent_id.clone() }, &card_id, &scope, &Recipient::User, &card.need, true, &[],
                    InteractionPayload::Question { options, answer: None }, &card, Source::Hold,
                )?;
                domain.holds.insert(card_id.clone(), Hold::Question);
                created.push(card_id.0.clone());
                effects.push(DomainEffect::NotifyUser { task_id: Some(task_id.clone()), interaction_id: card_id.clone() });
            }
        }
        Command::ReopenAnswer { interaction_id } => {
            user(actor)?;
            let i = domain.interaction(interaction_id)?.clone();
            if i.card.group.is_none() {
                return refuse("invalid_action_for_kind", "interaction_id", "Only a question asked together with others can be reopened");
            }
            if !DomainState::answered_question(&i) || i.withdrawn {
                return refuse("invalid_action_for_kind", "interaction_id", "This question has no answer to take back");
            }
            if domain.group_complete(&i) {
                return refuse("question_already_answered", "interaction_id", "Every question is answered and its author has the answers: they are final");
            }
            if let Scope::Task { task_id } = &i.scope {
                domain.active(task_id)?;
            }
            let revision = domain.revision + 1;
            let i = domain.interactions.get_mut(interaction_id).unwrap();
            match &mut i.payload {
                InteractionPayload::Question { answer, .. } | InteractionPayload::ActionRequest { answer, .. } => *answer = None,
                _ => unreachable!(),
            }
            i.revision = revision;
        }
        Command::HoldHook {
            interaction_id,
            task_id,
            agent_id,
            hold,
            body,
            options,
            card,
        } => {
            if !matches!(actor, Actor::System) {
                return fail("forbidden", "Only Alondra holds a hook");
            }
            validate_options(options)?;
            if *hold == Hold::Plan {
                plan_checklist(body)?;
                plan_waits(domain, task_id)?;
            }
            let scope = Scope::Task { task_id: task_id.clone() };
            let winding_down = domain.tasks.get(task_id).is_some_and(|t| DomainState::winding_down(t) && t.agent_id.as_ref() == Some(agent_id));
            if !winding_down {
                domain.assigned(&Actor::Agent { agent_id: agent_id.clone() }, task_id)?;
            }
            domain.insert_interaction(
                &Actor::Agent { agent_id: agent_id.clone() },
                interaction_id,
                &scope,
                &Recipient::User,
                body,
                true,
                &[],
                InteractionPayload::Question {
                    options: options.clone(),
                    answer: None,
                },
                card,
                Source::Hold,
            )?;
            domain.holds.insert(interaction_id.clone(), *hold);
            created.push(interaction_id.0.clone());
            effects.push(DomainEffect::NotifyUser {
                task_id: Some(task_id.clone()),
                interaction_id: interaction_id.clone(),
            });
        }
        Command::Withdraw { interaction_id } => {
            let i = domain.interaction(interaction_id)?;
            match (&i.author, actor) {
                (Author::Agent { .. }, Actor::Agent { agent_id }) if domain.acts_for(&Author::Agent { agent_id: agent_id.clone() }, i) => {}
                (Author::Orchestrator { .. }, Actor::Orchestrator { .. }) => {}
                (_, Actor::System) if domain.holds.contains_key(interaction_id) => {}
                (Author::System, Actor::System) => {}
                (Author::Agent { .. }, Actor::System) if DomainState::asks_the_orchestrator(i) => {}
                _ => return refuse("forbidden", "interaction_id", "Only a card's author, or the node that holds its Task now, withdraws it: withdraw only your own cards or your Task's"),
            }
            let unanswered = match (&i.author, &i.scope, actor) {
                (Author::Agent { agent_id }, Scope::Task { task_id }, Actor::System) if DomainState::asks_the_orchestrator(i) && !i.withdrawn =>
                    Some((agent_id.clone(), task_id.clone(), unanswered_withdrawn_notice(i.card.effective_title()))),
                _ => None,
            };
            if i.card.group.is_some() {
                if domain.group_complete(i) {
                    return refuse("question_already_answered", "interaction_id", &domain.already_answered(i));
                }
            } else if DomainState::answered_question(i) {
                return refuse("question_already_answered", "interaction_id", &domain.already_answered(i));
            }
            if matches!(&i.payload, InteractionPayload::Delivery { acceptance: Some(a), .. } if a.valid) {
                return refuse("invalid_action_for_kind", "interaction_id", "The user already accepted this delivery: it cannot be withdrawn");
            }
            if !i.withdrawn {
                let presented = match (&i.scope, &i.payload) {
                    (Scope::Task { task_id }, InteractionPayload::Delivery { .. })
                        if domain.tasks.get(task_id).is_some_and(|t| t.final_presentation.as_ref() == Some(interaction_id)) => Some(task_id.clone()),
                    _ => None,
                };
                let current = domain.interactions[interaction_id].clone();
                let siblings: Vec<InteractionId> = domain.group_members(&current).iter().map(|member| member.id.clone()).collect();
                domain.retire(interaction_id);
                for sibling in &siblings {
                    domain.retire(sibling);
                    if let Some(InteractionPayload::Question { answer, .. } | InteractionPayload::ActionRequest { answer, .. }) =
                        domain.interactions.get_mut(sibling).map(|member| &mut member.payload)
                    {
                        *answer = None;
                    }
                }
                if let Some(task) = presented {
                    domain.invalidate(&task);
                    domain.hand_back(&task, interaction_id, delivery_withdrawn(), lifecycles)?;
                }
            }
            if let Some((agent_id, task_id, message)) = unanswered {
                effects.push(DomainEffect::NotifyAgent { agent_id, task_id: Some(task_id), interaction_id: None, message });
            }
        }
        Command::RequestClarification { interaction_id, reason, text } => {
            let u = user(actor)?;
            if let Some(text) = text {
                nonempty(text)?;
            }
            let i = domain.interaction(interaction_id)?;
            if i.recipient != Recipient::User {
                return refuse("forbidden", "interaction_id", "Ask for a clarification only on a card addressed to you");
            }
            if domain.holds.contains_key(interaction_id) || matches!(i.author, Author::System) {
                return refuse("invalid_action_for_kind", "interaction_id", "Alondra wrote this card from a Claude Code prompt: answer it or reply to the node instead");
            }
            if !domain.open(i) {
                return refuse("invalid_action_for_kind", "interaction_id", "This card is no longer open: there is nothing to clarify");
            }
            let message = format!(
                "The user asks you to clarify card {interaction_id} ({}){}. Send its corrected version with card.replaces = \"{interaction_id}\", or withdraw it.",
                match reason { ClarificationReason::Unclear => "it is unclear", ClarificationReason::Contradicts => "it contradicts something", ClarificationReason::MissingContext => "it lacks context" },
                text.as_ref().map(|t| format!(": {}", t.trim())).unwrap_or_default(),
            );
            let (author, scope) = (i.author.clone(), i.scope.clone());
            let i = domain.interactions.get_mut(interaction_id).unwrap();
            i.clarification = Some(Clarification { reason: *reason, text: text.clone(), user_id: u, at_revision: domain.revision + 1 });
            i.revision = domain.revision + 1;
            match (author, scope) {
                // As an answer does (D05), the request reaches whoever holds the Task now.
                (Author::Agent { agent_id }, Scope::Task { task_id }) => effects.push(DomainEffect::NotifyAgent {
                    agent_id: domain.tasks.get(&task_id).and_then(|t| t.agent_id.clone()).unwrap_or(agent_id),
                    task_id: Some(task_id), interaction_id: Some(interaction_id.clone()), message,
                }),
                (Author::Orchestrator { .. }, _) => effects.push(DomainEffect::NotifyOrchestrator {
                    interaction_id: Some(interaction_id.clone()), request_id: None,
                }),
                _ => {}
            }
        }
        Command::RaiseProblem { attachments, interaction_id, scope, body, options, card } => {
            if !matches!(actor, Actor::System | Actor::Orchestrator { .. }) {
                return refuse("forbidden", "card.kind", "Only Alondra and the orchestrator raise a problem: describe it with ask instead");
            }
            refuse_problem_during_spec_decision(domain, actor, scope)?;
            validate_options(options)?;
            domain.insert_interaction(
                actor,
                interaction_id,
                scope,
                &Recipient::User,
                body,
                false,
                attachments,
                InteractionPayload::Question { options: options.clone(), answer: None },
                card,
                Source::Problem,
            )?;
            created.push(interaction_id.0.clone());
            effects.push(DomainEffect::NotifyUser {
                task_id: match scope {
                    Scope::Task { task_id } => Some(task_id.clone()),
                    Scope::Orchestrator { .. } => None,
                },
                interaction_id: interaction_id.clone(),
            });
        }
        Command::MarkRead { interaction_id } => {
            let to_orchestrator = domain.interactions.get(interaction_id).is_some_and(|i| i.recipient == Recipient::Orchestrator);
            let u = match actor {
                Actor::System if to_orchestrator => ORCHESTRATOR_READER.to_owned(),
                _ => user(actor)?,
            };
            let i = domain
                .interactions
                .get_mut(interaction_id)
                .ok_or_else(|| DomainError::new("not_found", "Interaction missing"))?;
            let InteractionPayload::Information { read_by } = &mut i.payload else {
                return fail(
                    "invalid_action_for_kind",
                    "Only information can be marked read",
                );
            };
            if read_by.is_empty() {
                read_by.insert(u);
                i.revision = domain.revision + 1;
            }
        }
        Command::AnswerQuestion {
            attachments,
            interaction_id,
            option_id,
            inputs,
        } => {
            let i = domain.interaction(interaction_id)?.clone();
            let responder = match (&i.recipient, actor) {
                (Recipient::User, Actor::User { user_id }) => user_id.clone(),
                (Recipient::Agent { agent_id }, Actor::Agent { agent_id: a })
                    if agent_id == a =>
                {
                    a.0.clone()
                }
                (Recipient::Orchestrator, Actor::Orchestrator { .. }) => {
                    "alondra-orchestrator".into()
                }
                (Recipient::User, Actor::System) if retakes(&i) => "alondra".into(),
                _ => return fail("forbidden", "Only the intended recipient can answer"),
            };
            if i.card.kind == CardKind::Propose {
                return refuse("suggestion_needs_decision", "interaction_id",
                    "A suggestion is settled with settle_suggestion and one decision: new_task (create it now), current_task (the node does it in its task) or discard (with the reason)");
            }
            if is_stall_case(&i) {
                return refuse("stall_needs_outcome", "interaction_id",
                    "A stopped node is settled with settle_stall and one outcome: instruct (the node gets your instruction) or close (the task ends with your result)");
            }
            let reasoned = inputs.values().any(|value| matches!(value, InputValue::Text(text) if !text.trim().is_empty()));
            if is_plan_refusal(&i) && (option_id != START_CANCEL || !reasoned) {
                return refuse("plan_refused_needs_outcome", "interaction_id",
                    "A refused launch plan is settled with one outcome: fix the plan with update_launch_plan or set_launch_plan (this card closes and the task starts), or answer cancel with the reason in inputs.text");
            }
            let (options, answer) = match &i.payload {
                InteractionPayload::Question { options, answer }
                | InteractionPayload::ActionRequest { options, answer } => (options, answer),
                _ => {
                    return fail(
                        "invalid_action_for_kind",
                        "This Interaction cannot be answered",
                    );
                }
            };
            if answer.is_some() {
                return refuse("question_already_answered", "interaction_id", &domain.already_answered(&i));
            };
            if i.withdrawn {
                return fail("withdrawn", "Its author withdrew this question");
            }
            if let Scope::Task { task_id } = &i.scope
                && !domain.tasks.get(task_id).is_some_and(DomainState::winding_down)
            {
                domain.active(task_id)?;
            }
            validate_answer(options, option_id, inputs, attachments)?;
            secret_answer_guard(&i.card, option_id, inputs, attachments)?;
            form_answer_guard(&i.card, option_id, inputs)?;
            mcp_answer_guard(&i, option_id)?;
            validate_attachments(attachments)?;
            if let (Some(Hold::Plan), Scope::Task { task_id }) = (domain.holds.get(interaction_id), &i.scope)
                && option_id == Hold::APPROVE
            {
                plan_waits(domain, task_id)?;
                plan_specs_refusal(domain, task_id)?;
                requested_changes_refusal(domain, task_id)?;
            }
            let a = Answer {
                attachments: attachments.clone(),
                option_id: option_id.clone(),
                inputs: inputs.clone(),
                responder,
                at_revision: domain.revision + 1,
                decision: None,
            };
            let i = domain.interactions.get_mut(interaction_id).unwrap();
            match &mut i.payload {
                InteractionPayload::Question { answer, .. }
                | InteractionPayload::ActionRequest { answer, .. } => *answer = Some(a),
                _ => unreachable!(),
            };
            i.revision = domain.revision + 1;
            if let (Some(Hold::Plan), Scope::Task { task_id }) = (domain.holds.get(interaction_id), &i.scope)
                && option_id == Hold::APPROVE
            {
                let checklist = Checklist { plan: interaction_id.clone(), items: checklist_items(&i.body) };
                let task_id = task_id.clone();
                domain.checklists.insert(task_id.clone(), checklist);
                let generation = domain.lifecycle(lifecycles, &task_id)?.generation();
                let words = inputs.values().find_map(|value| match value { InputValue::Text(text) => Some(text.clone()), _ => None });
                approve_plan_specs(domain, &task_id, interaction_id, words.as_deref());
                record_plan_approval(domain, &task_id, interaction_id, generation, lifecycles)?;
            }
            let written = inputs.values().find_map(|value| match value { InputValue::Text(text) => Some(text.clone()), _ => None });
            if !settle_claude_card(domain, interaction_id, written.as_deref(), lifecycles)?
                && !settle_mcp_card(domain, interaction_id, lifecycles)?
                && !decide_sdk_card(domain, interaction_id, lifecycles)?
                && !domain.settle_host_lost(interaction_id, option_id, written.as_deref(), lifecycles)?
            {
                domain.answer_lifecycle_card(actor, interaction_id, option_id, written.as_deref(), effects, lifecycles)?;
            }
            settle_start_problem(domain, actor, interaction_id, option_id, effects, lifecycles)?;
            settle_spec_card(domain, interaction_id, option_id, written.as_deref(), lifecycles)?;
            settle_validation_card(domain, actor, interaction_id, option_id, written.as_deref(), effects, lifecycles)?;
            settle_judgment_card(domain, interaction_id, option_id, written.as_deref());
            settle_post_merge_problem(domain, interaction_id, option_id, lifecycles)?;
            settle_merged_unproven(domain, interaction_id, option_id, written.as_deref(), effects, lifecycles)?;
            settle_plan_review_problem(domain, interaction_id, option_id, lifecycles)?;
            if matches!(actor, Actor::User { .. }) {
                hold_for_plan_review(domain, interaction_id, effects, lifecycles)?;
            }
            // D05: the answer reaches whoever holds the Task now, not the
            // session that asked and may since have been replaced.
            let complete = domain.group_complete(&domain.interactions[interaction_id]);
            let i = domain.interactions.get_mut(interaction_id).unwrap();
            match (i.author.clone(), i.scope.clone()) {
                _ if domain.holds.contains_key(interaction_id) || !complete => {}
                (Author::Agent { agent_id }, Scope::Task { task_id }) => {
                    let node = domain.task(&task_id)?.agent_id.clone().unwrap_or(agent_id);
                    effects.push(DomainEffect::NotifyAgent {
                        agent_id: node, task_id: Some(task_id), interaction_id: Some(interaction_id.clone()), message: "Question answered".into(),
                    });
                }
                (Author::Orchestrator { .. }, _) => effects.push(DomainEffect::NotifyOrchestrator {
                    interaction_id: Some(interaction_id.clone()),
                    request_id: None,
                }),
                _ => {}
            }
        }
        Command::SettleSuggestion { interaction_id, decision } => {
            settle_suggestion(domain, actor, interaction_id, decision, effects, created, lifecycles)?;
        }
        Command::SettlePlanReview { review_id, task_id, outcome } => {
            settle_plan_review(domain, actor, review_id, task_id, outcome, effects, created, lifecycles)?;
        }
        Command::SettleStall { case_id, task_id, outcome } => {
            settle_stall(domain, actor, case_id, task_id, outcome, effects, lifecycles)?;
        }
        Command::CreateDocument {
            task_id,
            document_id,
            title,
            revision_id,
            content_digest,
            content_reference,
            role,
        } => create_document(domain, actor, task_id, document_id, title, revision_id, content_digest, content_reference, role, created)?,
        Command::LinkTaskDocument {
            task_id,
            document_id,
            role,
        } => link_task_document(domain, actor, task_id, document_id, role)?,
        Command::ReviseDocument {
            task_id,
            document_id,
            revision_id,
            content_digest,
            content_reference,
        } => revise_document(domain, actor, task_id, document_id, revision_id, content_digest, content_reference, created)?,
        Command::DecideDocumentReview {
            task_id,
            document_id,
            revision_id,
            accepted,
        } => decide_document_review(domain, actor, task_id, document_id, revision_id, accepted, effects)?,
        Command::RegisterPr {
            task_id,
            pr_id,
            host,
            repository,
            number,
            head: sha,
            base,
            allowed_methods,
            branch,
            worktree,
        } => register_pr(domain, actor, task_id, pr_id, host, repository, number, sha, base, allowed_methods, branch, worktree, effects, created, lifecycles)?,
        Command::NotePrChanges { task_id } => note_pr_changes(domain, actor, task_id)?,
        Command::NotePrOpened { task_id, host, repository, number } => note_pr_opened(domain, actor, task_id, host, repository, number)?,
        Command::RecordOpenedPr { task_id, host, repository, number, head: sha, base, state, merged_head, allowed_methods } => record_opened_pr(domain, actor, task_id, host, repository, number, sha, base, state, merged_head, allowed_methods, effects, created, lifecycles)?,
        Command::AskToRegisterPr { task_id } => {
            system(actor)?;
            domain.task(task_id)?;
        }
        Command::LinkInteractionSubject {
            interaction_id,
            subject,
        } => link_interaction_subject(domain, actor, interaction_id, subject)?,
        Command::PresentResult {
            attachments,
            task_id,
            interaction_id,
            body,
            targets,
            is_final,
            nothing_to_review,
            checklist,
            card,
        } => present_result(domain, actor, attachments, task_id, interaction_id, body, targets, is_final, nothing_to_review, checklist, card, effects, created, lifecycles)?,
        Command::SubmitFeedback {
            attachments,
            presentation_id,
            targets,
            body,
            instruction,
            merge_failure,
        } => submit_feedback(domain, actor, attachments, presentation_id, targets, body, instruction, merge_failure, effects, created, lifecycles)?,
        Command::AcceptDelivery {
            presentation_id,
            targets,
        } => accept_delivery(domain, actor, presentation_id, targets, created)?,
        Command::DecideProposedPlan { presentation_id, targets, choice } => decide_proposed_plan(domain, actor, presentation_id, targets, choice, effects, created)?,
        Command::AuthorizeMerge {
            authorization_id,
            presentation_id,
            pr_id,
            expected_head,
            method,
            despite_pending_message,
        } => authorize_merge_command(domain, actor, authorization_id, presentation_id, pr_id, expected_head, method, despite_pending_message, created)?,
        Command::ClaimMergeAuthorization {
            authorization_id,
            remote_head,
            remote_base,
            base_verified,
        } => claim_merge_authorization(domain, actor, authorization_id, remote_head, remote_base, base_verified)?,
        Command::ObserveMergeAttempt {
            authorization_id,
            state,
        } => observe_merge_attempt(domain, actor, authorization_id, state)?,
        Command::ObservePrState {
            pr_id,
            head: sha,
            base,
            state,
            merged_head,
        } => observe_pr_state(domain, actor, pr_id, sha, base, state, merged_head, effects, created, lifecycles)?,
        Command::ObserveMergeVerdict { pr_id, head: sha, verdict } => observe_merge_verdict(domain, actor, pr_id, sha, verdict)?,
        Command::ObservePrChecks { pr_id, head: sha, run } => observe_pr_checks(domain, actor, pr_id, sha, run)?,
        Command::RecordBranchRefresh { pr_id, from_head, to_head } => {
            system(actor)?;
            branch_refresh_rules::record(domain, pr_id, from_head, to_head)?;
        }
        Command::SettleBranchRefresh { pr_id } => {
            system(actor)?;
            branch_refresh_rules::settle(domain, pr_id)?;
        }
        Command::DropBranchRefresh { pr_id } => {
            system(actor)?;
            branch_refresh_rules::drop_planned(domain, pr_id)?;
        }
        Command::ObservePrMergeMethods {
            pr_id,
            allowed_methods,
        } => observe_pr_merge_methods(domain, actor, pr_id, allowed_methods)?,
        Command::PublishStackReadiness {
            task_id,
            presentation_id,
            pr_id,
            head: sha,
            ready,
        } => publish_stack_readiness(domain, actor, task_id, presentation_id, pr_id, sha, ready)?,
        Command::CompleteTask {
            task_id,
            presentation_id,
        } => complete_task(domain, actor, task_id, presentation_id, lifecycles)?,
        Command::CancelTask { task_id, .. } => cancel_task(domain, actor, task_id, effects, lifecycles)?,
        Command::AbsorbTask { task_id, into_task } => absorb_task(domain, actor, task_id, into_task, effects, lifecycles)?,
        Command::SettleOpenPr { task_id, status } => {
            settle_open_pr(domain, actor, task_id, status, None, effects, created, lifecycles)?;
        }
        Command::ClosePrOfCancelledTask { task_id, pr_id, branch, status } => {
            close_pr_of_cancelled_task(domain, actor, task_id, pr_id, branch, status, effects, created, lifecycles)?;
        }
        Command::AdoptOpenPr { task_id, pr_id, branch, status } => adopt_open_pr(domain, actor, task_id, pr_id, branch, status, effects, created, lifecycles)?,
        Command::ReopenTask { task_id } => reopen_task(domain, actor, task_id, lifecycles)?,
        Command::ConfirmCleanup { task_id, discard, not_done } => confirm_cleanup_command(domain, actor, task_id, discard, not_done, effects, created, lifecycles)?,
        Command::DeclarePostMergeWork { task_id, reason, waits_for } => declare_post_merge_work(domain, actor, task_id, reason, waits_for, lifecycles)?,
        Command::RecordNodeEnd { task_id, end, agent_id } => record_node_end(domain, actor, task_id, end, agent_id, lifecycles)?,
        Command::ReleaseTask { task_id, reason, relaunch, cwd } => release_task(domain, actor, task_id, reason, relaunch, cwd, lifecycles)?,
        Command::AdmitExecution { task_id, agent_id, conversation, instance, host, model, account, provider, leaves_limit } => {
            system(actor)?;
            not_held_for_plan_review(domain, task_id)?;
            domain.not_ending(task_id)?;
            domain.active(task_id)?;
            if !domain.agents.contains_key(agent_id) {
                return fail("not_found", "Agent missing");
            }
            if domain.task(task_id)?.agent_id.as_ref() != Some(agent_id) {
                domain.not_continued(task_id)?;
                used_by_other(domain, agent_id, task_id)?;
                free(domain, agent_id, task_id)?;
            }
            let task=domain.task(task_id)?;
            let previously_admitted=domain.lifecycle_journal.get(task_id).is_some_and(|records|records.iter().any(|record|matches!(record,LifecycleRecord::Admitted{execution:Some(_),..}|LifecycleRecord::ResourceAvailable)));
            let target=alondra_core::accounts::AccountKey::new(*provider,account.clone().unwrap_or_else(alondra_core::accounts::AccountId::default_account));
            let moved_here=target!=task.account_key() && task.selection.as_ref().and_then(|selection|selection.account.as_ref())==Some(&target) && task.pending_selection.is_none() && domain.lifecycle_of(task_id).is_ok_and(|lifecycle|lifecycle.execution().is_none());
            if (previously_admitted || task.started) && domain.pending_reopening(task_id).is_none()
                && target!=task.account_key() && domain.moving_to(task_id)!=Some(&target) && !moved_here{return fail("active_account_immutable","Choose an account and provider when creating a new node. This task keeps its original native session and account")}
            if let Some(card) = leaves_limit {
                let to = account.clone().unwrap_or_else(alondra_core::accounts::AccountId::default_account);
                leave_limit(domain, task_id, card, *provider, &to, lifecycles)?;
            }
            let identity = ExecutionIdentity { conversation: conversation.clone(), instance: instance.clone(), host: host.clone() };
            domain.admit_execution(task_id, agent_id, identity, lifecycles)?;
            let task = domain.tasks.get_mut(task_id).expect("admitted above");
            task.slot.execution_admitted();
            if model.is_some() {
                task.model = model.clone();
            }
            task.account = account.clone().filter(|account| !account.is_default());
            task.provider = *provider;
            if moved_here {
                task.move_refused = None;
            }
            let generation = domain.lifecycle(lifecycles, task_id)?.generation();
            record_run(domain, task_id, agent_id, generation, model.as_ref());
            domain.await_tools(task_id, generation);
        }
        Command::RecordRuntimeFacts { task_id, generation, facts } => {
            system(actor)?;
            domain.task(task_id)?;
            domain.record_runtime_facts(task_id, *generation, facts, effects, lifecycles)?;
        }
        Command::RecordTurnBoundary { task_id, generation, turn, failure, failed } => {
            system(actor)?;
            domain.task(task_id)?;
            nonempty(turn)?;
            if let Some(code) = failed {
                nonempty(code)?;
            }
            domain.record_turn_boundary(task_id, *generation, turn, failure.as_ref(), failed.as_deref(), effects, lifecycles)?;
        }
        Command::RecordNativeCut { task_id, generation, turn, cut, at } => {
            system(actor)?;
            domain.task(task_id)?;
            nonempty(turn)?;
            domain.record_native_cut(task_id, *generation, turn, cut, *at, effects, lifecycles)?;
        }
        Command::RetryNativeTurns { now } => {
            system(actor)?;
            domain.retry_due_native_turns(*now, lifecycles)?;
        }
        Command::RecordClaudeHold { task_id, generation, failure } => {
            system(actor)?;
            domain.task(task_id)?;
            domain.sdk_execution(task_id, *generation, lifecycles)?;
            domain.hold_after_failure(task_id, failure, effects, lifecycles)?;
        }
        Command::RecordDroppedInput { task_id, generation, input, text } => {
            system(actor)?;
            domain.task(task_id)?;
            nonempty(input)?;
            nonempty(text)?;
            domain.record_dropped_input(task_id, *generation, input, text, lifecycles)?;
        }
        Command::RecoverStoppedTasks { release } => {
            system(actor)?;
            let hosted: Vec<TaskId> = domain.tasks.values().filter(|task| task.slot.host().is_some()).map(|task| task.id.clone()).collect();
            for id in hosted {
                domain.tasks.get_mut(&id).unwrap().slot.owner_lost();
            }
            domain.recover_stopped_tasks(release, lifecycles)?;
        }
        Command::RecordHostEnded { task_id, generation, resumes, ended_work, by_alondra, end } => {
            system(actor)?;
            domain.task(task_id)?;
            domain.record_host_ended(task_id, *generation, *resumes, *by_alondra, ended_work, end.as_ref(), effects, lifecycles)?;
            if *resumes { domain.await_tools(task_id, *generation); }
        }
        Command::DeferTaskMove { task_id, account } => defer_task_move(domain, actor, task_id, account, lifecycles)?,
        Command::RecordFreshSession { task_id, cause } => {
            system(actor)?;
            domain.not_ending(task_id)?;
            domain.active(task_id)?;
            domain.may_start_anew(task_id)?;
            let task = domain.tasks.get_mut(task_id).expect("checked above");
            task.fresh_session = Some(cause.clone());
            task.cancelled_new_session = None;
            task.host_failures.starts_anew();
        }
        Command::RecordCancelledNewSession { task_id, conversation } => {
            system(actor)?;
            domain.task(task_id)?;
            let task = domain.tasks.get_mut(task_id).expect("checked above");
            task.host_failures.new_session_cancelled();
            task.cancelled_new_session = task.fresh_session.clone().map(|cause| alondra_domain_model::CancelledNewSession { conversation: conversation.clone(), cause });
        }
        Command::RecordHostReleased { task_id, generation } => {
            system(actor)?;
            domain.task(task_id)?;
            domain.record_host_released(task_id, *generation, lifecycles)?;
        }
        Command::RecordCommandsStopped { task_id, at, commands } => {
            system(actor)?;
            domain.task(task_id)?;
            domain.record_commands_stopped(task_id, *at, commands, lifecycles)?;
        }
        Command::RunCommands { task_id, interaction_id, commands } => {
            command_run_rules::run_commands(domain, actor, task_id, interaction_id, commands)?;
        }
        Command::RunSpecs { task_id, interaction_id, component, worktree } => {
            command_run_rules::run_specs(domain, actor, task_id, interaction_id, component.as_deref(), worktree.as_deref())?;
        }
        Command::RecordCommandStarted { task_id, run, index, boot, at_ms } => {
            command_run_rules::record_started(domain, actor, task_id, run, *index, boot, *at_ms)?;
        }
        Command::RecordJudgmentLedger { task_id, card, unwritten } => {
            validation_rules::record_judgment_ledger(domain, actor, task_id, card, unwritten.as_deref(), effects)?;
        }
        Command::RecordCommandEnded { task_id, run, index, end } => {
            command_run_rules::record_ended(domain, actor, task_id, run, *index, end, effects)?;
        }
        Command::RecordGithubWait { task_id, agent_id, delivery } => {
            github_wait_rules::record_wait(domain, actor, task_id, agent_id, delivery)?;
        }
        Command::EndGithubWait { task_id } => {
            github_wait_rules::end_wait(domain, actor, task_id, lifecycles)?;
        }
        Command::RecordHostRetaken { task_id, generation, end } => {
            system(actor)?;
            domain.task(task_id)?;
            domain.record_host_retaken(task_id, *generation, end.as_ref(), effects, lifecycles)?;
            domain.await_tools(task_id, *generation);
            domain.validator_retaken(task_id, *generation);
        }
        Command::RecordUnappliedEvidence { task_id, generation, evidence } => {
            system(actor)?;
            domain.task(task_id)?;
            domain.record_unapplied_evidence(task_id, *generation, *evidence, effects, lifecycles)?;
        }
        Command::RecordHostState { task_id, generation, state, handed } => {
            system(actor)?;
            domain.task(task_id)?;
            domain.record_host_state(task_id, *generation, state, handed.as_deref(), effects, lifecycles)?;
        }
        Command::RecordOwnerEnded { task_id, generation, .. } => {
            system(actor)?;
            domain.task(task_id)?;
            domain.record_owner_ended(task_id, *generation, effects, lifecycles)?;
        }
        Command::RecordForceUnapplied { task_id, generation } => {
            system(actor)?;
            domain.task(task_id)?;
            domain.record_force_unapplied(task_id, *generation, effects, lifecycles)?;
        }
        Command::RecordProviderIdle { task_id, generation } => {
            system(actor)?;
            domain.task(task_id)?;
            domain.record_provider_idle(task_id, *generation, effects, lifecycles)?;
        }
        Command::RecordTaskStages { task_id, staged, reason, selections } => {
            record_task_stages(domain, actor, task_id, *staged, reason, selections)?;
        }
        Command::RecordRunModel { task_id, agent, model } => {
            record_run_model(domain, actor, task_id, agent, model)?;
        }
        Command::BeginStageHandover { task_id, expected_selection, transition, pending, trial_arm } => {
            begin_stage_handover(domain, actor, task_id, expected_selection, transition, pending, trial_arm.as_ref())?;
        }
        Command::StageHandoverFailed { task_id, transition, refused } => {
            stage_handover_failed(domain, actor, task_id, transition.as_deref(), *refused)?;
        }
        Command::ProposeSpecs { task_id, level, files, check, summary } => {
            propose_specs(domain, actor, task_id, *level, files, check, summary.as_ref())?;
        }
        Command::ReviseSpecs { task_id, expected, level, files, check } => {
            revise_specs(domain, actor, task_id, *expected, *level, files, check)?;
        }
        Command::SaveSpecEdit { task_id, expected, files, at, reading } => {
            save_spec_edit(domain, actor, task_id, *expected, files, *at, reading)?;
        }
        Command::ApplySpecEdit { task_id, expected, reading } => {
            apply_spec_edit(domain, actor, task_id, *expected, reading, effects, lifecycles)?;
        }
        Command::DiscardSpecEdit { task_id } => discard_spec_edit(domain, actor, task_id)?,
        Command::DiscardingSpecEdit { take } => {
            take_discarding_spec_edit(domain, actor, take, effects, created, lifecycles)?;
        }
        Command::AskRequestedChange { task_id, change_id, element, title, text, at } => {
            ask_requested_change(domain, actor, task_id, change_id, element, title, text, *at)?;
        }
        Command::EditRequestedChange { task_id, change_id, text } => {
            edit_requested_change(domain, actor, task_id, change_id, text)?;
        }
        Command::RemoveRequestedChange { task_id, change_id } => {
            remove_requested_change(domain, actor, task_id, change_id)?;
        }
        Command::SendRequestedChanges { task_id, change_ids } => {
            send_requested_changes(domain, actor, task_id, change_ids, effects, created, lifecycles)?;
        }
        Command::DroppingRequestedChanges { take } => {
            take_dropping_requested_changes(domain, actor, take, effects, created, lifecycles)?;
        }
        Command::RecordSpecSettings { task_id, problem } => {
            record_spec_settings(domain, actor, task_id, problem.as_ref())?;
        }
        Command::RecordSpecsUnwritten { task_id, reason } => record_specs_unwritten(domain, actor, task_id, reason, lifecycles)?,
        Command::RecordSpecsWritten { task_id, written } => {
            record_specs_written(domain, actor, task_id, written, lifecycles)?;
        }
        Command::RequestSpecChange { task_id, reason } => {
            request_spec_change(domain, actor, task_id, reason, lifecycles)?;
        }
        Command::ProposeAmendment { task_id, amendment_id, files, check, summary } => {
            propose_amendment(domain, actor, task_id, amendment_id, files, check, summary.as_ref(), effects, created, lifecycles)?;
        }
        Command::ProposeDecision { task_id, decision, files, check, summary } => {
            propose_decision(domain, actor, task_id, decision, files, check, summary.as_ref(), effects, created)?;
        }
        Command::ReadyForValidation { task_id, pull_request, head, items, scope, unpassed, own_decisions, language: _ } => {
            ready_for_validation(domain, actor, task_id, pull_request.as_deref(), head, items, scope, unpassed, own_decisions.as_deref(), lifecycles)?;
        }
        Command::RecordValidation { task_id, subject, check, verdict, reasoning, nearest_wrong, output, evidence, inputs, listed, head } => {
            let record = Recorded { subject, kind: *check, verdict: *verdict, reasoning: reasoning.as_deref(), nearest_wrong: nearest_wrong.as_deref(), output: output.as_deref(), evidence, inputs, listed: listed.as_deref(), head: head.as_deref() };
            record_validation(domain, actor, task_id, record)?;
        }
        Command::RecordValidations { task_id, results, listed, head } => {
            record_validations(domain, actor, task_id, results, listed.as_deref(), head.as_deref())?;
        }
        Command::EndValidation { task_id, findings } => {
            end_validation(domain, actor, task_id, findings, effects, created, lifecycles)?;
        }
        Command::RecordCommitReading { task_id, reading } => {
            record_commit_reading(domain, actor, task_id, reading)?;
        }
        Command::RecordDeliveredValidation { task_id, validation } => {
            record_delivered_validation(domain, actor, task_id, validation)?;
        }
        Command::AbortTaskSelection { task_id, selection, refused } => abort_task_selection(domain, actor, task_id, selection, refused)?,
        Command::RecordDoubtfulHandoff { task_id, generation, input, text, resumes, .. } => {
            system(actor)?;
            domain.task(task_id)?;
            nonempty(input)?;
            nonempty(text)?;
            domain.record_doubtful_handoff(task_id, *generation, input, text, *resumes, effects, lifecycles)?;
        }
        Command::ReconcileRecoveryCards { task_id } => {
            system(actor)?;
            domain.task(task_id)?;
            domain.reconcile_recovery_cards(task_id, lifecycles)?;
        }
        Command::RecordHostLost { task_id, reason, quiet, signed_out, node, cause, release } => {
            system(actor)?;
            if node.is_some() && domain.task(task_id)?.agent_id != *node {
                return Err(DomainError::new("conflict", format!("Task {task_id} no longer runs on the node whose host was lost")));
            }
            domain.task(task_id)?;
            nonempty(reason)?;
            domain.record_host_lost(task_id, reason, *quiet, *signed_out, cause.as_ref(), release, effects, lifecycles)?;
        }
        Command::ResendUntakenInput { task_id, generation, input, text } => {
            system(actor)?;
            domain.task(task_id)?;
            nonempty(input)?;
            nonempty(text)?;
            domain.resend_untaken(task_id, *generation, input, text, lifecycles)?;
        }
        Command::ProbeClaudeAccess { provider, hold, account, pool } => probe_claude_access(domain, actor, provider, hold, account, pool, lifecycles)?,
        Command::InterruptTurn { agent_id } => {
            let (task, record) = domain.interrupt_guard(actor, agent_id)?;
            domain.decide(lifecycles, &task, record)?;
        }
        Command::ForceStopTurn { agent_id } => {
            let (task, record) = domain.force_stop_guard(actor, agent_id)?;
            domain.decide(lifecycles, &task, record)?;
        }
        Command::RecordInterruptAccepted { task_id, generation, turn } => {
            system(actor)?;
            domain.task(task_id)?;
            nonempty(turn)?;
            domain.record_interrupt_accepted(task_id, *generation, turn, lifecycles)?;
        }
        Command::SetModel { task_id, model } => {
            let record = domain.control_guard(actor, task_id, ControlRecord::SetModel { model: model.clone() })?;
            domain.decide(lifecycles, task_id, record)?;
        }
        Command::SetPermissionMode { task_id, mode } => {
            let record = domain.control_guard(actor, task_id, ControlRecord::SetPermissionMode { mode: *mode })?;
            domain.decide(lifecycles, task_id, record)?;
        }
        Command::ReadMcpStatus { task_id } => {
            let record = domain.control_guard(actor, task_id, ControlRecord::ReadMcpStatus)?;
            domain.decide(lifecycles, task_id, record)?;
        }
        Command::ReconnectMcp { task_id, server } => {
            let record = domain.mcp_reconnect_guard(actor, task_id, server)?;
            domain.decide(lifecycles, task_id, record)?;
        }
        Command::StartMcpSignIn { task_id, server } => {
            let record = domain.mcp_sign_in_guard(actor, task_id, server)?;
            domain.decide(lifecycles, task_id, record)?;
        }
        Command::ClearMcpSignIn { task_id, server } => {
            let record = domain.mcp_sign_out_guard(actor, task_id, server)?;
            domain.decide(lifecycles, task_id, record)?;
        }
        Command::RecordToolsStarted { task_id, generation } => {
            system(actor)?;
            domain.task(task_id)?;
            domain.record_tools_started(task_id, *generation, lifecycles)?;
        }
        Command::RecordMcpServers { task_id, generation, servers } => {
            record_mcp_servers(domain, actor, task_id, *generation, servers)?;
            mcp_reported(domain, task_id, lifecycles)?;
        }
        Command::WaitForMcp { task_id, server } => wait_for_mcp(domain, actor, task_id, server, effects, lifecycles)?,
        Command::RecordMcpSignIn { task_id, generation, server, sign_in } => {
            record_mcp_sign_in(domain, actor, task_id, *generation, server, sign_in)?;
        }
        Command::CompleteMcpSignIn { task_id, server, state } => complete_mcp_sign_in(domain, actor, task_id, server, state)?,
        Command::CompactEndedTasks { task_ids } => {
            system(actor)?;
            compact_ended_tasks(domain, task_ids)?;
        }
        Command::TellNode { task_id, text, from_user, answers } => {
            system(actor)?;
            nonempty(text)?;
            if *from_user && answers.is_none() && domain.is_scheduled_task(task_id) {
                return scheduled_message(domain, task_id, text, effects, created, lifecycles);
            }
            let task = domain.task(task_id)?;
            if task.state.terminal() || (*from_user && task.ending.is_some()) {
                return fail("task_not_active", &format!("Task {task_id} has ended or is closing"));
            }
            if let Some(card) = answers {
                node_answer(domain, task_id, card)?;
            }
            if (!*from_user || answers.is_some()) && domain.lifecycle(lifecycles, task_id)?.execution().is_some_and(|stamp| stamp.host().as_str() == alondra_domain::CLAUDE_BG_HOST) {
                return fail("conflict", &format!("Task {task_id} has a node that does not run through the Agent SDK"));
            }
            let held = domain.held_cards(task_id, lifecycles)?;
            // The user writing to a task whose host was lost is their «Try again», with what they wrote.
            let lost = held.iter().find(|card| *from_user && answers.is_none() && domain.interactions.get(*card).is_some_and(retakes)).cloned();
            let user_input = domain.next_input(task_id);
            if let Some(card) = lost {
                domain.settle_host_lost(&card, RETAKE, Some(text), lifecycles)?;
            } else if *from_user && answers.is_none() && domain.try_start_again(task_id, Some(text), lifecycles)? {
            } else {
                let input = domain.next_input(task_id);
                let record = LifecycleRecord::Told { input: input.clone(), text: Some(text.clone()), answers: answers.clone() };
                domain.decide(lifecycles, task_id, record)?;
            }
            if *from_user && answers.is_none() {
                awaits_answer_to_user(domain, task_id, user_input);
            }
            domain.retire_let_go(task_id, held, lifecycles)?;
        }
        Command::RecordDecisionRequest { task_id, generation, epoch, hold, tool, input, mcp_server, prompt } => {
            record_decision_request(domain, actor, task_id, *generation, *epoch, *hold, tool.as_deref(), input,
                mcp_server.as_ref(), prompt, effects, created, lifecycles)?;
        }
        Command::RefuseDecisionRequest { task_id, generation, epoch, reason } => {
            refuse_decision_request(domain, actor, task_id, *generation, *epoch, reason, lifecycles)?;
        }
        Command::RecordDecisionSettled { task_id, generation, epoch } => {
            end_decision(domain, actor, task_id, *generation, *epoch, true, lifecycles)?;
        }
        Command::RecordDecisionAborted { task_id, generation, epoch } => {
            end_decision(domain, actor, task_id, *generation, *epoch, false, lifecycles)?;
        }
        Command::RecordTaskCleanup { task_id } => record_task_cleanup(domain, actor, task_id, lifecycles)?,
        Command::RecordTaskWorktree { task_id, path, origin, branch } => record_task_worktree(domain, actor, task_id, path, origin, branch)?,
        Command::ReleaseTaskWorktree { task_id, path, end } => release_task_worktree(domain, actor, task_id, path, end)?,
        Command::MoveTaskWorktree { task_id, path, to } => move_task_worktree(domain, actor, task_id, path, to)?,
        Command::ArchiveTask { task_id, archived } => {
            domain.archive_guard(actor, task_id, *archived)?;
            domain.tasks.get_mut(task_id).unwrap().archived = *archived;
        }
        Command::RevokeTaskGrant { task_id, card } => {
            domain.revoke_grant_guard(actor, task_id, card)?;
            domain.tasks.get_mut(task_id).unwrap().allowed.remove(card);
        }
        Command::ReportFailure { task_id } => {
            domain.report_failure_guard(actor, task_id)?;
        }
        Command::ClearCompleted { seen } => {
            let (tasks, requests) = domain.clear_guard(actor, *seen)?;
            for id in tasks {
                domain.tasks.get_mut(&id).unwrap().archived = true;
            }
            for id in requests {
                domain.requests.get_mut(&id).unwrap().cleared = true;
            }
        }
        Command::SetMergeMethod { method } => set_merge_method(domain, actor, method)?,
        Command::SetBranchUpdate { update } => set_branch_update(domain, actor, update)?,
    }
    Ok(())
}
/// An option is a button: its answer carries at most the words the user wrote on the card. With no
/// option, the answer is those words or the files the user attached.
/// A card whose secret goes to a file is answered only with where it was written, or with one of
/// its options: its value never enters the domain.
pub(crate) fn secret_answer_guard(card: &CardSpec, option: &str, inputs: &BTreeMap<String, InputValue>, attachments: &[AttachmentRef]) -> Result<()> {
    let Some(destination) = &card.secret_destination else { return Ok(()) };
    let written = destination.written();
    let only_written = inputs.values().all(|value| matches!(value, InputValue::Text(text) if *text == written));
    if !attachments.is_empty() || !only_written || (option.is_empty() && inputs.is_empty()) {
        return refuse("invalid_input", "inputs", &format!("Alondra writes the secret to {} and answers with where it went: the value never goes in an answer", destination.file));
    }
    Ok(())
}
/// A form's values only answer a card that carries the form, with the option that accepts it, and
/// only when they fill it.
pub(crate) fn form_answer_guard(card: &CardSpec, option: &str, inputs: &BTreeMap<String, InputValue>) -> Result<()> {
    let Some(InputValue::Form(content)) = inputs.get(ANSWER_CONTENT) else { return Ok(()) };
    let Some(form) = &card.form else {
        return refuse("invalid_input", "input.content", "Only a card with a form takes form values");
    };
    if option != Hold::ACCEPT {
        return refuse("invalid_input", "input.content", "Form values go with the option that accepts the form");
    }
    form.check(content).or_else(|problem| refuse("invalid_input", "input.content", &problem.to_string()))
}
