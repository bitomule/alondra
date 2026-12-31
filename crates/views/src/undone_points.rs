// implements: task-close/undone-points
//! What the screen of a task says of the points of its approved plan the user closed it without.
use super::{Fact, Item, Notice, RenderContext, Tone, text::{t, tf}};
use alondra_domain_model::Task;

/// How much of its approved plan a task closed with points undone did.
pub(super) fn fact(task: &Task, context: &RenderContext<'_>) -> Option<Fact> {
    let plan = context.domain.checklists.get(&task.id).filter(|_| !task.wrap_up.left_undone.is_empty())?;
    let done = plan.items.len() - context.domain.unproved_checklist(task).len();
    Some(Fact {
        kind: None,
        label: t!(context.lang, "Approved plan", "Plan aprobado").into(),
        value: tf!(context.lang, "{done} of {total} done", "{done} de {total} hechos", done = done, total = plan.items.len()),
        tone: None,
        link: None,
    })
}

/// Each point the task closed without, and why.
pub(super) fn notices(task: &Task, context: &RenderContext<'_>) -> Vec<Item> {
    let lang = context.lang;
    let items = context.domain.checklists.get(&task.id).map(|plan| plan.items.as_slice()).unwrap_or_default();
    task.wrap_up.left_undone.iter().map(|undone| {
        let point = items.iter().find(|item| item.id == undone.item).map(|item| item.text.trim().trim_end_matches('.').to_owned())
            .unwrap_or_else(|| tf!(lang, "point {n}", "punto {n}", n = undone.item));
        let reason = undone.reason.trim().trim_end_matches('.');
        let text = if reason.is_empty() {
            tf!(lang, "Not done: {point}.", "Sin hacer: {point}.", point = point)
        } else {
            tf!(lang, "Not done: {point}. Reason: {reason}.", "Sin hacer: {point}. Motivo: {reason}.", point = point, reason = reason)
        };
        Item::Notice(Notice { text, tone: Tone::Neutral, action: None })
    }).collect()
}
