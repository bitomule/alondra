// implements: problem-cards
//! Alondra's card for a task that cannot start by itself. Its body holds the problem, so every
//! client words it in its own language.

use crate::{ApiErrorKind, CardKind, CardSpec, ContentKind, QuestionOption, START_CANCEL, START_RETRIES, START_RETRY, START_WITHOUT, StartProblem, classify, clip};
use alondra_core::text::Lang;
use alondra_core::text::{t, tf};

pub fn from_body(body: &str) -> Option<StartProblem> {
    serde_json::from_str(body).ok()
}

/// What the card says about `title`'s problem; `dependency` is the title of the cancelled task it
/// waited for.
pub fn card(title: &str, problem: &StartProblem, dependency: Option<&str>, lang: Lang) -> CardSpec {
    worded(title, problem, dependency, lang, CardSpec::NEED_MAX)
}

/// The card's title with every task name whole.
pub fn headline(title: &str, problem: &StartProblem, dependency: Option<&str>, lang: Lang) -> String {
    worded(title, problem, dependency, lang, usize::MAX).effective_title().to_owned()
}

fn worded(title: &str, problem: &StartProblem, dependency: Option<&str>, lang: Lang, need_max: usize) -> CardSpec {
    let need = |text: String| clip(&text, need_max);
    let why = |text: String| clip(&text, CardSpec::WHY_MAX);
    match problem {
        StartProblem::LaunchFailed { error } => CardSpec::new(CardKind::Problem, need(tf!(lang, "“{title}” does not start", "«{title}» no arranca")))
            .why(why(tf!(lang, "Alondra tried to start it {n} times and it failed every time.", "Alondra intentó arrancarla {n} veces y falló todas.", n = START_RETRIES.len() + 1)))
            .content(ContentKind::Diagnosis, &with_technical_detail(t!(lang, "Its agent could not be started.", "No se pudo arrancar su agente."), error, lang)),
        StartProblem::PlanRefused { error } => CardSpec::new(CardKind::Problem, need(tf!(lang, "Fix the launch plan of “{title}” or cancel it", "Corrige el plan de arranque de «{title}» o cancélala")))
            .why(why(t!(lang, "Its start was refused for its plan, and the same plan is refused every time. Fix it with update_launch_plan or set_launch_plan, or answer cancel with the reason.",
                "Su arranque se rechazó por su plan, y el mismo plan se rechaza siempre. Corrígelo con update_launch_plan o set_launch_plan, o responde cancel con el motivo.").to_owned()))
            .content(ContentKind::Diagnosis, &with_technical_detail(t!(lang, "Its launch plan was refused, and the same plan is refused every time.", "Su plan de arranque se rechazó, y el mismo plan se rechaza siempre."), error, lang)),
        StartProblem::Untrusted { folder, error } => {
            let name = folder.rsplit('/').find(|part| !part.is_empty()).unwrap_or(folder);
            let reason = match error {
                None => t!(lang, "Claude Code only starts sessions in folders you trust, and it does not trust this one yet.",
                    "Claude Code solo arranca sesiones en carpetas de confianza, y aún no confía en esta.").to_owned(),
                Some(_) => t!(lang, "You chose to trust it, but Alondra could not save that in Claude Code's settings.",
                    "Elegiste confiar en ella, pero Alondra no pudo guardarlo en los ajustes de Claude Code.").to_owned(),
            };
            let mut detail = tf!(lang, "Folder: {folder}", "Carpeta: {folder}");
            if let Some(error) = error {
                detail.push_str(&tf!(lang, "\n\nWhy it failed: {error}", "\n\nPor qué falló: {error}"));
            }
            detail.push_str(&tf!(lang,
                "\n\n**Trust it and start it:** Alondra marks the folder as trusted in Claude Code, the same as accepting Claude Code's trust prompt there, and starts the task.\n\nOr on the Mac: run `claude` in {folder} and accept the prompt.",
                "\n\n**Confiar y arrancarla:** Alondra marca la carpeta como de confianza en Claude Code, igual que aceptar ahí el aviso de confianza de Claude Code, y arranca la tarea.\n\nO en el Mac: ejecuta `claude` en {folder} y acepta el aviso."));
            CardSpec::new(CardKind::Problem, need(tf!(lang, "Trust {name} so “{title}” can start", "Confía en {name} para que «{title}» arranque")))
                .why(why(reason))
                .content(ContentKind::Steps, &detail)
        }
        StartProblem::NodeClosed => CardSpec::new(CardKind::Problem, need(tf!(lang, "Relaunch “{title}” or cancel it", "Relanza «{title}» o cancélala")))
            .why(why(t!(lang, "Its node was closed while the task was still open. A relaunch starts a new node in the same folder, with its files.",
                "Su nodo se cerró con la tarea aún abierta. Al relanzarla, un nodo nuevo la arranca en la misma carpeta, con sus archivos.").to_owned())),
        StartProblem::ApiFailed { error, detail, attempts } => {
            let diagnosis = match detail.as_deref().map(str::trim).filter(|detail| !detail.is_empty()) {
                Some(detail) => format!("{detail} ({error})"),
                None => error.clone(),
            };
            let card = match classify(error) {
                ApiErrorKind::NeedsUser => CardSpec::new(CardKind::Problem, need(tf!(lang, "“{title}” is stopped: Claude Code cannot use the Claude API", "«{title}» está parada: Claude Code no puede usar la API de Claude")))
                    .why(why(tf!(lang, "{cause} Trying again does not help until that is fixed.", "{cause} Reintentar no sirve hasta que se arregle.", cause = needs_user_cause(error, lang)))),
                _ => CardSpec::new(CardKind::Problem, need(tf!(lang, "Claude API errors keep cutting “{title}”", "Los errores de la API de Claude cortan una y otra vez «{title}»")))
                    .why(why(tf!(lang,
                        "Alondra sent its node back to the task {n} times and the API cut its turn every time. Other nodes do get answers, so the API is not down for everyone.",
                        "Alondra devolvió su nodo a la tarea {n} veces y la API le cortó el turno todas. Otros nodos sí reciben respuesta, así que la API no está caída para todos.",
                        n = attempts.saturating_sub(1)))),
            };
            card.content(ContentKind::Diagnosis, &with_technical_detail(t!(lang, "The Claude API cut its node's turns.", "La API de Claude cortó los turnos de su nodo."), &diagnosis, lang))
        }
        StartProblem::MoveStartRefused { account, error } => {
            let account = account.wire_id();
            CardSpec::new(CardKind::Problem, need(tf!(lang, "“{title}” does not start on {account}", "«{title}» no arranca en {account}")))
                .why(why(tf!(lang, "It moved to {account}, and its start there is refused. Alondra does not try again by itself: the same start gets the same refusal.",
                    "Se movió a {account} y allí se rechaza su arranque. Alondra no lo reintenta sola: el mismo arranque recibe el mismo rechazo.")))
                .content(ContentKind::Diagnosis, &diagnosis(t!(lang, "It could not start on the new account.", "No pudo arrancar en la cuenta nueva."), error, lang))
        }
        StartProblem::StageStartRefused { role, error } => {
            let who = role_name(*role, lang);
            CardSpec::new(CardKind::Problem, need(tf!(lang, "The {who} of “{title}” does not start", "El {who} de «{title}» no arranca")))
                .why(why(tf!(lang, "Its plan is approved and a new agent should take it over as its {who}, but that agent does not start. Alondra does not try again by itself.",
                    "Su plan está aprobado y un agente nuevo debería seguir con ella como {who}, pero ese agente no arranca. Alondra no lo reintenta sola.")))
                .content(ContentKind::Diagnosis, &diagnosis(&tf!(lang, "The {who} could not start.", "El {who} no pudo arrancar."), error, lang))
        }
        StartProblem::DependencyCancelled { .. } => {
            let other = dependency.unwrap_or(t!(lang, "A task it depends on", "Una tarea de la que depende"));
            CardSpec::new(CardKind::Problem, need(tf!(lang, "“{other}” was cancelled: start “{title}” without it?", "«{other}» se canceló: ¿arrancar «{title}» sin ella?")))
                .why(why(tf!(lang, "“{title}” was waiting for “{other}” to finish, and it will not.", "«{title}» esperaba a que «{other}» terminara, y no va a terminar.")))
        }
    }
}

/// What the card shows of a refused start: when none was kept because the task's own records
/// refused it, a sentence of the card's language; otherwise `plain` and the refusal as it was
/// worded, apart under its own heading.
fn diagnosis(plain: &str, error: &str, lang: Lang) -> String {
    if error.is_empty() {
        return t!(lang, "The task was in a state that did not allow this change. Nothing was lost: try again.",
            "La tarea estaba en un estado que no permitía este cambio. No se ha perdido nada: reinténtalo.").to_owned();
    }
    with_technical_detail(plain, error, lang)
}

/// `plain`, then the raw `error` under a heading of its own, so the words come before the detail.
fn with_technical_detail(plain: &str, error: &str, lang: Lang) -> String {
    let heading = technical_heading(lang);
    format!("{plain}\n\n## {heading}\n\n{}", error.trim())
}

pub fn technical_heading(lang: Lang) -> &'static str {
    t!(lang, "Technical detail", "Detalle técnico")
}

/// A body written here taken apart again: the words, and the raw detail under its heading.
pub fn split_technical_detail(body: &str, lang: Lang) -> Option<(&str, &str)> {
    let marker = format!("## {}\n\n", technical_heading(lang));
    match body.strip_prefix(&marker) {
        Some(detail) => Some(("", detail)),
        None => body.split_once(&format!("\n\n{marker}")),
    }
}

/// The ways out the card offers, each saying what choosing it does.
pub fn options(problem: &StartProblem, lang: Lang) -> Vec<QuestionOption> {
    let option = |id: &str, label: &str, description: &str| QuestionOption { id: id.into(), label: label.into(), description: Some(description.into()) };
    let cancel = option(START_CANCEL, t!(lang, "Cancel the task", "Cancelar la tarea"), t!(lang, "The task closes without starting", "La tarea se cierra sin arrancar"));
    match problem {
        StartProblem::LaunchFailed { .. } => vec![
            option(START_RETRY, t!(lang, "Try again", "Reintentar"), t!(lang, "Alondra starts it again as soon as there is room", "Alondra la vuelve a arrancar en cuanto haya hueco")),
            cancel,
        ],
        StartProblem::PlanRefused { .. } => vec![
            option(START_CANCEL, t!(lang, "Cancel the task", "Cancelar la tarea"),
                t!(lang, "The task closes without starting; inputs.text holds the reason", "La tarea se cierra sin arrancar; inputs.text lleva el motivo")),
        ],
        StartProblem::Untrusted { .. } => vec![
            option(START_RETRY, t!(lang, "Trust it and start it", "Confiar y arrancarla"),
                t!(lang, "Alondra marks the folder as trusted in Claude Code, as its trust prompt does, and starts the task",
                    "Alondra marca la carpeta como de confianza en Claude Code, como hace su aviso de confianza, y arranca la tarea")),
            cancel,
        ],
        StartProblem::NodeClosed => vec![
            option(START_RETRY, t!(lang, "Relaunch", "Relanzar"), t!(lang, "A new node starts it in the folder the closed one worked in", "Un nodo nuevo la arranca en la carpeta donde trabajaba el que se cerró")),
            cancel,
        ],
        StartProblem::ApiFailed { .. } => vec![
            option(START_RETRY, t!(lang, "Try again now", "Reintentar ahora"),
                t!(lang, "Its node carries on where it left off; if the API cuts it again, Alondra retries by itself again",
                    "Su nodo sigue donde lo dejó; si la API vuelve a cortarlo, Alondra lo reintenta sola otra vez")),
            option(START_CANCEL, t!(lang, "Cancel the task", "Cancelar la tarea"), t!(lang, "The task is cancelled and its node closes", "La tarea se cancela y su nodo se cierra")),
        ],
        StartProblem::MoveStartRefused { account, .. } => vec![
            option(START_RETRY, &tf!(lang, "Try again on {account}", "Reintentar en {account}", account = account.wire_id()),
                t!(lang, "Alondra tries to start it there once more; if it is refused again, this card comes back",
                    "Alondra intenta arrancarla allí una vez más; si se rechaza otra vez, vuelve esta tarjeta")),
            option(START_CANCEL, t!(lang, "Cancel the task", "Cancelar la tarea"), t!(lang, "The task is cancelled and does not start", "La tarea se cancela y no arranca")),
        ],
        StartProblem::StageStartRefused { role, .. } => vec![
            option(START_RETRY, t!(lang, "Try again", "Reintentar"),
                &tf!(lang, "Alondra starts the {who} once more; if it does not start again, this card comes back",
                    "Alondra arranca el {who} una vez más; si vuelve a no arrancar, vuelve esta tarjeta", who = role_name(*role, lang))),
            option(START_CANCEL, t!(lang, "Cancel the task", "Cancelar la tarea"), t!(lang, "The task is cancelled and its work stays in its worktree until it closes", "La tarea se cancela y su trabajo queda en su worktree hasta que se cierre")),
        ],
        StartProblem::DependencyCancelled { .. } => vec![
            option(START_WITHOUT, t!(lang, "Start without it", "Arrancar sin ella"), t!(lang, "It no longer waits for that task and starts when there is room", "Deja de esperar a esa tarea y arranca cuando haya hueco")),
            option(START_CANCEL, t!(lang, "Cancel this task", "Cancelar esta tarea"), t!(lang, "It closes without starting", "Se cierra sin arrancar")),
        ],
    }
}

/// What the user has to fix for an API error that trying again cannot get past.
fn needs_user_cause(error: &str, lang: Lang) -> &'static str {
    match error {
        "authentication_failed" | "oauth_org_not_allowed" | "cloud_credential_error" => t!(lang,
            "Claude Code is not signed in, or its sign-in expired: run `claude` on the Mac and sign in.",
            "Claude Code no tiene sesión iniciada o le caducó: ejecuta `claude` en el Mac e inicia sesión."),
        "billing_error" | "account_on_hold" => t!(lang,
            "The Claude account cannot be used right now (billing, or the account is on hold).",
            "La cuenta de Claude no se puede usar ahora mismo (facturación, o la cuenta está suspendida)."),
        "model_not_found" => t!(lang,
            "The model this node uses does not exist or is not available to the account.",
            "El modelo que usa este nodo no existe o la cuenta no tiene acceso a él."),
        _ => t!(lang, "The Claude API refused what this node sent.", "La API de Claude rechazó lo que envió este nodo."),
    }
}

/// How a card names an execution's role.
pub fn role_name(role: crate::ExecutionRole, lang: Lang) -> &'static str {
    match role {
        crate::ExecutionRole::Author => t!(lang, "author", "autor"),
        crate::ExecutionRole::Implementer => t!(lang, "implementer", "implementador"),
        crate::ExecutionRole::Validator => t!(lang, "validator", "validador"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ExecutionRole;

    #[test]
    fn a_start_refused_by_the_tasks_own_records_reads_in_the_cards_language() {
        let problem = StartProblem::StageStartRefused { role: ExecutionRole::Validator, error: String::new() };
        for (lang, expected) in [(Lang::Es, "La tarea estaba en un estado que no permitía este cambio"), (Lang::En, "The task was in a state that did not allow this change")] {
            let body = card("Tarea", &problem, None, lang).content.expect("the card explains it").body;
            assert!(body.starts_with(expected), "{body}");
            assert!(!body.contains("lifecycle") && !body.contains("InvalidState"), "{body}");
        }
    }
}
