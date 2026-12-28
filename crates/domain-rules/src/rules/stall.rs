// implements: node-stall
//! A node that stops with nothing explaining its next step is told what it lacks, never closed:
//! Alondra hands it back its turn up to `EMPTY_TURN_WAKES` times in a row, and the next stop is a
//! case for the orchestrator, which settles it with an instruction. Cases are counted since the
//! task last moved on; past the limit its task waits for the user. A delivery the user sent back
//! is not waiting for them: its node is told to go on like any other.
use super::*;

/// A settlement of a stopped node: the node gets the instruction. A case nobody settled in time is
/// left `Unsettled` by Alondra: a delivery waits for the user as it is, and any other node is told
/// to go on; its next stop past the limit waits for the user. Nothing is cancelled, closed or
/// delivered.
pub(crate) fn settle_stall(domain: &mut DomainState, actor: &Actor, case_id: &InteractionId, task: &TaskId, outcome: &StallOutcome,
    _effects: &mut Vec<DomainEffect>, lifecycles: &mut Lifecycles) -> Result<()> {
    domain.settle_stall_guard(actor, case_id, task, outcome)?;
    let delivered = domain.lifecycle(lifecycles, task)?.phase() == alondra_domain::TaskPhase::Delivered && !domain.delivery_sent_back(task);
    let text = outcome.written().map(|(_, text)| text.trim().to_owned());
    let at = domain.revision + 1;
    let i = domain.interactions.get_mut(case_id).expect("the guard found it");
    if let InteractionPayload::Question { answer, .. } = &mut i.payload {
        *answer = Some(Answer {
            attachments: vec![],
            option_id: outcome.option_id().into(),
            inputs: text.iter().map(|text| (ANSWER_TEXT.to_owned(), InputValue::Text(text.clone()))).collect(),
            responder: match actor { Actor::System => UNSETTLED_RESPONDER, _ => "alondra-orchestrator" }.into(),
            at_revision: at,
            decision: None,
        });
    }
    i.revision = at;
    let text = match outcome {
        StallOutcome::Instruct { .. } => text,
        _ if !delivered => Some(UNSETTLED_INSTRUCT.into()),
        _ if domain.work_after_merge(task, domain.lifecycle(lifecycles, task)?).is_some() => Some(UNSETTLED_AFTER_MERGE.into()),
        _ => Some(UNSETTLED_DELIVERY.into()),
    };
    let input = domain.next_input(task);
    let record = if domain.cannot_start(task) {
        LifecycleRecord::Resumed { card: case_id.clone(), input, text }
    } else {
        LifecycleRecord::Answered { card: case_id.clone(), input, text }
    };
    domain.decide(lifecycles, task, record)
}
/// A delivery, a card of the node to the user or the user's word on its task means the task
/// moved on: its count of cases starts again.
pub(crate) fn count_progress(domain: &mut DomainState, actor: &Actor, command: &Command) {
    let task = match (actor, command) {
        (Actor::Agent { .. }, Command::PresentResult { task_id, .. }) => Some(task_id.clone()),
        (Actor::Agent { .. }, Command::AskQuestion { scope: Scope::Task { task_id }, recipient: Recipient::User, .. }
            | Command::AskQuestions { scope: Scope::Task { task_id }, recipient: Recipient::User, .. }
            | Command::AskJudgment { scope: Scope::Task { task_id }, .. }
            | Command::RequestAction { scope: Scope::Task { task_id }, recipient: Recipient::User, .. }) => Some(task_id.clone()),
        (Actor::System, Command::TellNode { task_id, from_user: true, .. }) | (Actor::User { .. }, Command::ReopenTask { task_id }) => Some(task_id.clone()),
        (Actor::User { .. }, Command::AnswerQuestion { interaction_id, .. }
            | Command::SubmitFeedback { presentation_id: interaction_id, .. }
            | Command::AcceptDelivery { presentation_id: interaction_id, .. }
            | Command::DecideProposedPlan { presentation_id: interaction_id, .. }) => match domain.interactions.get(interaction_id).map(|i| &i.scope) {
            Some(Scope::Task { task_id }) => Some(task_id.clone()),
            _ => None,
        },
        _ => None,
    };
    if let Some(t) = task.and_then(|task| domain.tasks.get_mut(&task)) {
        t.stalls = 0;
    }
}
/// A case the lifecycle no longer waits on (the user told the node something, or it went on
/// by itself) is withdrawn, so the orchestrator never settles what no longer holds.
pub(crate) fn withdraw_released_stalls(domain: &mut DomainState, lifecycles: &mut Lifecycles) -> Result<()> {
    let open: Vec<(TaskId, InteractionId)> = domain.interactions.values()
        .filter(|i| is_stall_case(i) && domain.open(i))
        .filter_map(|i| match &i.scope { Scope::Task { task_id } => Some((task_id.clone(), i.id.clone())), Scope::Orchestrator { .. } => None })
        .collect();
    for (task, case) in open {
        let held = domain.tasks.get(&task).is_some_and(|t| !t.state.terminal())
            && domain.lifecycle_journal.contains_key(&task)
            && domain.lifecycle(lifecycles, &task)?.cards().iter().any(|(held, _)| **held == case);
        if !held {
            domain.retire(&case);
        }
    }
    Ok(())
}
