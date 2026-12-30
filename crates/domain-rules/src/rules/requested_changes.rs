use super::*;
use alondra_domain_model::requested_changes::{sent_text, RequestedChange, MAX_REQUESTED_CHANGES, MAX_REQUESTED_CHANGE_CHARS};
use alondra_domain_model::specs;

/// The card of a task that waits for the user to approve or ask for changes.
enum Waiting {
    Plan(InteractionId),
    Delivery(InteractionId, Vec<DeliveryTarget>),
}

fn waiting(domain: &DomainState, task_id: &TaskId) -> Option<Waiting> {
    if let Some(card) = domain.open_plan_card(task_id) {
        return Some(Waiting::Plan(card.id.clone()));
    }
    let delivery = domain.interactions.get(domain.tasks.get(task_id)?.final_presentation.as_ref()?)?;
    match &delivery.payload {
        InteractionPayload::Delivery { targets, is_final: true, .. } if !delivery.withdrawn && !domain.accepted(delivery) => Some(Waiting::Delivery(delivery.id.clone(), targets.clone())),
        _ => None,
    }
}

fn the_user(domain: &DomainState, actor: &Actor, task_id: &TaskId) -> Result<String> {
    let user_id = user(actor)?;
    domain.active(task_id)?;
    Ok(user_id)
}

fn changes_mut<'a>(domain: &'a mut DomainState, task_id: &TaskId) -> &'a mut Vec<RequestedChange> {
    &mut domain.tasks.get_mut(task_id).expect("active").specs.requested.0
}

fn text_problem(text: &str) -> Result<()> {
    if text.trim().is_empty() {
        return fail("invalid_input", "Write what should change");
    }
    if text.chars().count() > MAX_REQUESTED_CHANGE_CHARS {
        return fail("invalid_input", &format!("A requested change holds at most {} characters", group_thousands(MAX_REQUESTED_CHANGE_CHARS)));
    }
    Ok(())
}

fn group_thousands(n: usize) -> String {
    let digits = n.to_string();
    let mut grouped = String::new();
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at) % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    grouped
}

pub(crate) fn ask_requested_change(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, change_id: &str, element: &str, title: &str, text: &str, at: u64) -> Result<()> {
    let user_id = the_user(domain, actor, task_id)?;
    if waiting(domain, task_id).is_none() {
        return refuse("nothing_waits", "task_id", "Changes are asked for while the plan or the delivery waits for you");
    }
    nonempty(change_id)?;
    nonempty(element)?;
    text_problem(text)?;
    let held = changes_mut(domain, task_id);
    if held.iter().any(|change| change.id == change_id) {
        return refuse("duplicate", "change_id", "This change was already asked for");
    }
    if held.len() >= MAX_REQUESTED_CHANGES {
        return fail("too_many", &format!("At most {MAX_REQUESTED_CHANGES} requested changes wait at once: send them first"));
    }
    held.push(RequestedChange { id: change_id.into(), element: element.into(), title: title.into(), text: text.trim().into(), user_id, at, orphaned: false });
    Ok(())
}

pub(crate) fn edit_requested_change(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, change_id: &str, text: &str) -> Result<()> {
    the_user(domain, actor, task_id)?;
    text_problem(text)?;
    let Some(change) = changes_mut(domain, task_id).iter_mut().find(|change| change.id == change_id) else {
        return refuse("not_found", "change_id", "This change is no longer waiting");
    };
    change.text = text.trim().into();
    Ok(())
}

pub(crate) fn remove_requested_change(domain: &mut DomainState, actor: &Actor, task_id: &TaskId, change_id: &str) -> Result<()> {
    the_user(domain, actor, task_id)?;
    let held = changes_mut(domain, task_id);
    let Some(at) = held.iter().position(|change| change.id == change_id) else {
        return refuse("not_found", "change_id", "This change is no longer waiting");
    };
    held.remove(at);
    Ok(())
}

/// Sends the waiting changes together as the card's request for changes, once.
pub(crate) fn send_requested_changes(
    domain: &mut DomainState, actor: &Actor, task_id: &TaskId, change_ids: &[String],
    effects: &mut Vec<DomainEffect>, created: &mut Vec<String>, lifecycles: &mut Lifecycles,
) -> Result<()> {
    the_user(domain, actor, task_id)?;
    let held = &domain.tasks[task_id].specs.requested;
    let sent: Vec<RequestedChange> = change_ids.iter().filter_map(|id| held.get(id).cloned()).collect();
    if change_ids.is_empty() || sent.len() != change_ids.len() {
        return fail("already_sent", "These changes were already sent");
    }
    let Some(card) = waiting(domain, task_id) else {
        return refuse("nothing_waits", "task_id", "Changes are sent while the plan or the delivery waits for you");
    };
    let text = sent_text(&sent);
    changes_mut(domain, task_id).retain(|change| !change_ids.contains(&change.id));
    let inner = match card {
        Waiting::Plan(interaction_id) => Command::AnswerQuestion {
            interaction_id, option_id: Hold::REQUEST_CHANGES.into(), attachments: vec![],
            inputs: BTreeMap::from([(Hold::NOTE.to_owned(), InputValue::Text(text))]),
        },
        Waiting::Delivery(presentation_id, targets) => Command::SubmitFeedback {
            presentation_id, targets, body: text, attachments: vec![], instruction: Instruction::Changes, merge_failure: None,
        },
    };
    apply(domain, actor, &inner, effects, created, lifecycles)
}

/// Takes a card as good and drops the changes that were not sent, in one step.
pub(crate) fn take_dropping_requested_changes(
    domain: &mut DomainState, actor: &Actor, take: &Command,
    effects: &mut Vec<DomainEffect>, created: &mut Vec<String>, lifecycles: &mut Lifecycles,
) -> Result<()> {
    user(actor)?;
    let card = match take.taken() {
        Command::AnswerQuestion { interaction_id, option_id, .. }
            if option_id == Hold::APPROVE && domain.holds.get(interaction_id) == Some(&Hold::Plan) => interaction_id,
        Command::AcceptDelivery { presentation_id, .. }
        | Command::DecideProposedPlan { presentation_id, .. }
        | Command::AuthorizeMerge { presentation_id, .. } => presentation_id,
        _ => return refuse("not_a_take", "take", "Requested changes are dropped only by approving a plan or taking a delivery as good"),
    };
    let Scope::Task { task_id } = domain.interaction(card)?.scope.clone() else {
        return refuse("not_found", "take", "This card belongs to no task");
    };
    domain.active(&task_id)?;
    changes_mut(domain, &task_id).clear();
    apply(domain, actor, take, effects, created, lifecycles)
}

/// Taking a card as good while changes wait is refused: they are sent, or dropped on purpose.
pub(crate) fn requested_changes_refusal(domain: &DomainState, task_id: &TaskId) -> Result<()> {
    let unsent = domain.tasks.get(task_id).map_or(0, |task| task.specs.requested.len());
    let count = match unsent {
        0 => return Ok(()),
        1 => "1 requested change was".to_owned(),
        _ => format!("{unsent} requested changes were"),
    };
    fail("requested_changes_unsent", &format!("{count} not sent: send them, or say to drop them"))
}

/// What a new proposal of a task's specs leaves of the changes asked for on them.
pub(crate) fn mark_orphans_of_the_proposal(domain: &mut DomainState, task_id: &TaskId) {
    let Some(task) = domain.tasks.get_mut(task_id) else { return };
    let Some(draft) = &task.specs.draft else { return };
    match draft.check.probata.as_ref().map(alondra_domain_model::KeptMap::read) {
        Some(map) => task.specs.requested.mark_orphans(|element| map.holds(element)),
        None => {
            let elements = specs::draft_elements(draft);
            task.specs.requested.mark_orphans(|element| elements.contains(element));
        }
    }
}

pub(crate) fn drop_requested_changes_of_ended_tasks(domain: &mut DomainState) {
    let ended: Vec<TaskId> = domain.unsettled_tasks().filter(|task| task.over() && !task.specs.requested.is_empty()).map(|task| task.id.clone()).collect();
    for id in ended {
        if let Some(task) = domain.tasks.get_mut(&id) {
            task.specs.requested.0.clear();
        }
    }
}
