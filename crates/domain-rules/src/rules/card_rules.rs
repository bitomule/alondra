//! Questions and their answers, withdrawing and clarifying cards, notices and suggestions.
use super::*;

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

pub(crate) fn snooze_card(domain: &mut DomainState, actor: &Actor, interaction_id: &InteractionId, until: &i64, now: &i64) -> Result<()> {
    domain.snooze_guard(actor, interaction_id, *until, *now, domain)?;
    let card = domain.interactions.get_mut(interaction_id).unwrap();
    card.snoozed_until = Some(*until);
    card.revision = domain.revision + 1;
    Ok(())
}

pub(crate) fn unsnooze_card(domain: &mut DomainState, actor: &Actor, interaction_id: &InteractionId, effects: &mut Vec<DomainEffect>) -> Result<()> {
    domain.unsnooze_guard(actor, interaction_id)?;
    resurface_card(domain, interaction_id, effects);
    Ok(())
}

pub(crate) fn resurface_due_cards(domain: &mut DomainState, actor: &Actor, now: &i64, effects: &mut Vec<DomainEffect>) -> Result<()> {
    system(actor)?;
    let due: Vec<_> = domain.interactions.values()
        .filter(|i| i.snoozed_until.is_some_and(|until| until <= *now) && domain.open(i))
        .map(|i| i.id.clone()).collect();
    for id in due { resurface_card(domain, &id, effects); }
    Ok(())
}

pub(crate) fn publish_information(domain: &mut DomainState, actor: &Actor, attachments: &Vec<AttachmentRef>, interaction_id: &InteractionId, scope: &Scope,
    recipient: &Recipient, body: &String, card: &CardSpec, effects: &mut Vec<DomainEffect>, created: &mut Vec<String>) -> Result<()> {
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
    Ok(())
}

pub(crate) fn ask_question(domain: &mut DomainState, actor: &Actor, c: &Command, attachments: &Vec<AttachmentRef>, interaction_id: &InteractionId, scope: &Scope,
    recipient: &Recipient, body: &String, blocking: &bool, options: &Vec<QuestionOption>, card: &CardSpec, effects: &mut Vec<DomainEffect>, created: &mut Vec<String>) -> Result<()> {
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
    Ok(())
}

pub(crate) fn ask_questions(domain: &mut DomainState, actor: &Actor, interaction_id: &InteractionId, scope: &Scope, recipient: &Recipient, blocking: &bool, why: &String,
    questions: &Vec<GroupQuestion>, language: &Option<alondra_foundation::Lang>, effects: &mut Vec<DomainEffect>, created: &mut Vec<String>) -> Result<()> {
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
    Ok(())
}

pub(crate) fn ask_judgment_command(domain: &mut DomainState, actor: &Actor, interaction_id: &InteractionId, scope: &Scope, judges: &String, blocking: &bool,
    why: &String, language: &Option<alondra_foundation::Lang>, replaces: &Option<InteractionId>, asked: &Option<alondra_domain_model::person_judgment::JudgedRule>,
    head: &Option<String>, effects: &mut Vec<DomainEffect>, created: &mut Vec<String>) -> Result<()> {
    let question = JudgmentQuestion { card: interaction_id, scope, judges, blocking: *blocking, why, lang: *language, replaces: replaces.as_ref(), asked: asked.as_ref(), head: head.as_deref() };
    ask_judgment(domain, actor, question, effects, created)?;
    Ok(())
}

pub(crate) fn hold_questions(domain: &mut DomainState, actor: &Actor, interaction_id: &InteractionId, task_id: &TaskId, agent_id: &AgentId,
    questions: &Vec<GroupQuestion>, effects: &mut Vec<DomainEffect>, created: &mut Vec<String>) -> Result<()> {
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
    Ok(())
}

pub(crate) fn reopen_answer(domain: &mut DomainState, actor: &Actor, interaction_id: &InteractionId) -> Result<()> {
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
    Ok(())
}

pub(crate) fn hold_hook(domain: &mut DomainState, actor: &Actor, interaction_id: &InteractionId, task_id: &TaskId, agent_id: &AgentId, hold: &Hold, body: &String,
    options: &Vec<QuestionOption>, card: &CardSpec, effects: &mut Vec<DomainEffect>, created: &mut Vec<String>) -> Result<()> {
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
    Ok(())
}

pub(crate) fn withdraw_command(domain: &mut DomainState, actor: &Actor, interaction_id: &InteractionId, effects: &mut Vec<DomainEffect>, lifecycles: &mut Lifecycles) -> Result<()> {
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
    Ok(())
}

pub(crate) fn request_clarification(domain: &mut DomainState, actor: &Actor, interaction_id: &InteractionId, reason: &ClarificationReason, text: &Option<String>,
    effects: &mut Vec<DomainEffect>) -> Result<()> {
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
    Ok(())
}

pub(crate) fn raise_problem(domain: &mut DomainState, actor: &Actor, attachments: &Vec<AttachmentRef>, interaction_id: &InteractionId, scope: &Scope, body: &String,
    options: &Vec<QuestionOption>, card: &CardSpec, effects: &mut Vec<DomainEffect>, created: &mut Vec<String>) -> Result<()> {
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
    Ok(())
}

pub(crate) fn mark_read(domain: &mut DomainState, actor: &Actor, interaction_id: &InteractionId) -> Result<()> {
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
    Ok(())
}

pub(crate) fn answer_question(domain: &mut DomainState, actor: &Actor, attachments: &Vec<AttachmentRef>, interaction_id: &InteractionId, option_id: &String,
    inputs: &BTreeMap<String, InputValue>, effects: &mut Vec<DomainEffect>, lifecycles: &mut Lifecycles) -> Result<()> {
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
    Ok(())
}
