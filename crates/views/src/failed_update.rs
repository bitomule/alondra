// implements: merge-queue
//! An accepted pull request Alondra could not bring up to date with its base yet, on its task: what
//! failed, which try it was and the button that starts another.
use super::{Action, Item, Notice, Presentation, RenderContext, Tone, card, text::{t, tf}};
use alondra_domain_model::{PrState, PullRequest, Task, UpdateObstacle};
use alondra_view_model::live::LiveFailedUpdate;

fn of_task<'a>(task: &Task, context: &'a RenderContext<'_>) -> Vec<(&'a PullRequest, &'a LiveFailedUpdate)> {
    context.live.failed_updates.iter()
        .filter_map(|(id, failed)| Some((context.domain.pull_requests.get(&id.as_str().into())?, failed)))
        .filter(|(pr, _)| pr.task_id == task.id && pr.state == PrState::Open)
        .collect()
}

fn why(obstacle: &UpdateObstacle, context: &RenderContext<'_>) -> String {
    let lang = context.lang;
    match obstacle {
        UpdateObstacle::NoWorktree { error: None } => t!(lang, "the task has no worktree of its own", "la tarea no tiene worktree propio").into(),
        UpdateObstacle::NoWorktree { error: Some(error) } => tf!(lang, "its worktree could not be made again: {error}", "no se pudo volver a crear su worktree: {error}", error = error),
        UpdateObstacle::BaseUnread { error } => tf!(lang, "the default branch could not be read: {error}", "no se pudo leer la rama principal: {error}", error = error),
        UpdateObstacle::TooLong => t!(lang, "preparing the update took too long", "preparar la actualización tardó demasiado").into(),
        UpdateObstacle::LedgerUnread { error, .. } => tf!(lang, "its validation results could not be read: {error}", "no se pudieron leer sus resultados de validación: {error}", error = error),
        UpdateObstacle::Said { error } => error.clone(),
    }
}

/// What the state of `task` says while one of its accepted pull requests waits for another try.
pub(super) fn fact(task: &Task, context: &RenderContext<'_>) -> Option<String> {
    let (pr, _) = *of_task(task, context).first()?;
    Some(tf!(context.lang, "Accepted · PR #{number} is not up to date yet", "Aceptada · la PR #{number} aún no está al día", number = pr.number))
}

pub(super) fn notices(task: &Task, context: &RenderContext<'_>) -> Vec<Item> {
    of_task(task, context).into_iter().map(|(pr, failed)| {
        let why = why(&failed.why, context);
        let why = why.trim().trim_end_matches('.');
        let text = tf!(context.lang,
            "PR #{number} could not be brought up to date with {base} (try {tries} of {of}): {why}. Alondra tries again when {base} gets a commit, the PR's checks end or GitHub answers again.",
            "La PR #{number} no se pudo poner al día con {base} (intento {tries} de {of}): {why}. Alondra lo intenta de nuevo cuando {base} recibe un commit, terminan los checks de la PR o GitHub vuelve a responder.",
            number = pr.number, base = failed.base, tries = failed.tries, of = failed.of, why = why);
        Item::Notice(Notice { text, tone: Tone::Warning, action: None })
    }).collect()
}

/// “Retry”, which authorizes the merge again: a new authorization is what starts another try.
pub(super) fn retries(task: &Task, context: &RenderContext<'_>) -> Vec<Action> {
    let failed = of_task(task, context);
    let several = failed.len() > 1;
    failed.into_iter().filter_map(|(pr, _)| {
        let authorized = context.domain.merge_authorizations.values().find(|authorization| authorization.stands() && authorization.pr_id == pr.id);
        let presentation = authorized.map(|authorization| &authorization.presentation_id).or(task.final_presentation.as_ref())?;
        let mut retry = card::merge_button(&pr.id.0, context.domain.interactions.get(presentation)?, pr, &pr.head, context)?;
        retry.label = match several {
            true => tf!(context.lang, "Retry PR #{number}", "Reintentar la PR #{number}", number = pr.number),
            false => t!(context.lang, "Retry", "Reintentar").into(),
        };
        if retry.presentation != Presentation::Menu {
            retry.stamp = Some(t!(context.lang, "Trying again…", "Reintentando…").into());
        }
        Some(retry)
    }).collect()
}
