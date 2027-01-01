// implements: delivery-card/agent-actions
//! A press on a button of a delivery and the report that ends it. Alondra only asks the agent and
//! keeps how it ended.
use super::*;
use alondra_domain_model::action_runs::{self, ActionOutcome, ActionRun, ActionRunState};

/// The buttons of a result keep their limits, and only a final delivery the user reviews offers them.
pub(crate) fn check_offer(card: &CardSpec, is_final: bool, nothing_to_review: bool) -> Result<()> {
    let Some(offer) = card.actions.as_deref() else { return Ok(()) };
    if !is_final || nothing_to_review {
        return refuse("actions_invalid", "actions", "Only a final result the user reviews offers buttons: leave actions out");
    }
    match action_runs::check(&offer.list) {
        Ok(()) => Ok(()),
        Err(problem) => refuse("actions_invalid", &problem.field, &problem.message),
    }
}

pub(crate) fn press(domain: &mut DomainState, actor: &Actor, delivery: &InteractionId, action: &str, lifecycles: &mut Lifecycles) -> Result<()> {
    let (task_id, offered, commit) = domain.press_action_guard(actor, delivery, action)?;
    domain.node_has_run(&task_id, lifecycles)?;
    let n = domain.tasks[&task_id].action_runs.len() + 1;
    let id = format!("{delivery}-a{n}");
    let input = domain.next_input(&task_id);
    let message = action_runs::request_message(&id, &offered, commit.as_deref());
    domain.tasks.get_mut(&task_id).expect("guarded above").action_runs.push(ActionRun {
        id,
        delivery: delivery.clone(),
        action: offered.id,
        label: offered.label,
        state: ActionRunState::Requested,
        text: None,
        input,
        reminded: false,
        seen: 0,
    });
    domain.tell_task(&task_id, message, lifecycles)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn report(
    domain: &mut DomainState,
    actor: &Actor,
    task_id: &TaskId,
    run: &str,
    outcome: ActionOutcome,
    text: &str,
    head: Option<&str>,
    dirty: bool,
    effects: &mut Vec<DomainEffect>,
    lifecycles: &mut Lifecycles,
) -> Result<()> {
    if domain.assigned(actor, task_id).is_err() {
        return refuse("action_run_unknown", "run", "This task has no run with that id");
    }
    domain.advance_action_run(task_id, run, effects, lifecycles)?;
    let Some(found) = domain.tasks[task_id].action_runs.iter().find(|r| r.id == run).cloned() else {
        return refuse("action_run_unknown", "run", "This task has no run with that id");
    };
    if !found.state.open() {
        return refuse("action_run_settled", "run", "That run already ended: there is nothing to report");
    }
    if found.state == ActionRunState::Requested && outcome != ActionOutcome::NeedsChange {
        return refuse("action_run_not_taken", "run",
            "That press has not reached a turn of yours yet: report it after its message arrives and you did what it asks");
    }
    let text = text.trim();
    if text.is_empty() || text.chars().count() > action_runs::TEXT_MAX {
        return refuse("action_text_invalid", "text", &format!("Say what happened in 1 to {} characters, for the user", action_runs::TEXT_MAX));
    }
    let offer_commit = domain.interactions.get(&found.delivery).and_then(|i| i.card.actions.as_ref()).and_then(|offer| offer.commit.clone());
    if outcome == ActionOutcome::Done && offer_commit.as_deref().is_some_and(|commit| dirty || head != Some(commit)) {
        return refuse("action_changed_code", "outcome",
            "Your worktree is no longer the delivered commit, so this is not done: report the outcome needs_change and say what you changed, or put the worktree back");
    }
    let state = match outcome {
        ActionOutcome::Done => ActionRunState::Done,
        ActionOutcome::Failed => ActionRunState::Failed,
        ActionOutcome::NeedsChange => ActionRunState::Withdrawn,
    };
    domain.set_action_run(task_id, run, |r| {
        r.state = state;
        r.text = Some(text.to_owned());
    });
    if outcome != ActionOutcome::NeedsChange {
        effects.push(DomainEffect::NotifyAction { task_id: task_id.clone(), interaction_id: found.delivery, run: found.id });
        return Ok(());
    }
    send_back(domain, task_id, &found, text, effects, lifecycles)
}

/// The action needs other code: the delivery is taken back like one the user sent back, and the
/// agent that implements it is told why. A task without stages keeps its own session.
fn send_back(domain: &mut DomainState, task_id: &TaskId, run: &ActionRun, reason: &str, effects: &mut Vec<DomainEffect>,
    lifecycles: &mut Lifecycles) -> Result<()> {
    let message = action_runs::needs_change_message(run, reason);
    invalidate_keeping_user_merges(domain, task_id, |state| state.invalidate(task_id));
    let revision = domain.revision + 1;
    if let Some(p) = domain.interactions.get_mut(&run.delivery) {
        if let InteractionPayload::Delivery { feedback, .. } = &mut p.payload {
            feedback.push(Feedback {
                target: FeedbackTarget::Delivery,
                reply_window_start: None,
                attachments: vec![],
                user_id: Feedback::ALONDRA.to_owned(),
                body: message.clone(),
                at_revision: revision,
                instruction: Instruction::Changes,
                merge_failure: None,
            });
        }
        p.revision = revision;
    }
    let delivery = run.delivery.clone();
    if domain.tasks[task_id].stages.staged {
        return_to_implementer(domain, task_id);
    }
    let told = domain.hand_back(task_id, &delivery, message.clone(), lifecycles)?;
    domain.retire(&delivery);
    if !told {
        notify(domain, task_id, Some(delivery), &message, effects)?;
    }
    Ok(())
}
