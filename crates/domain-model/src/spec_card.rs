// implements: spec-summaries
//! Alondra's cards about a task's specs: a change to the approved specs, and a lasting decision
//! proposed on its own. Their body names what they are about, so every client words them in its
//! own language from the task's record.

use crate::specs::{self, SpecContent, SpecDirs, SpecFileKind, SpecFiles};
use crate::validation::{RoundItem, TaskValidation, ValidationRound, ValidationState};
use crate::{CardKind, CardSpec, ContentKind, QuestionOption, Task, TaskSpecs, clip};
use alondra_core::text::Lang;
use alondra_core::text::{t, tf};
use crate::specs::engine;
use serde::{Deserialize, Serialize};

pub const AMENDMENT_PREFIX: &str = "spec-amendment-";
pub const DECISION_PREFIX: &str = "spec-decision-";
pub const VALIDATION_PREFIX: &str = "spec-validation-";
pub const APPROVE: &str = "approve";
pub const REJECT: &str = "reject";
/// The implementer goes on with the model of the task's author.
pub const STRONGER: &str = "stronger";
/// The task goes back to an author to change the specs the work cannot meet.
pub const CHANGE_SPECS: &str = "change_specs";
/// A new validator tries again what could not be run.
pub const VALIDATE_AGAIN: &str = "validate_again";
pub const CANCEL: &str = "cancel";

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SpecCard {
    /// A change to the approved specs the author drafted.
    Amendment { task: String, id: String },
    /// A lasting decision the author proposed on a card of its own.
    Decision { task: String, id: String },
    /// The validator sent the work back in the last round Alondra allows in a row.
    ValidationExhausted {
        task: String,
        round: u32,
        /// The task has approved specs an author can change.
        #[serde(default)]
        specs: bool,
    },
    /// Two validators in a row could not run what the work still needs.
    ValidationStuck { task: String, round: u32 },
}

impl SpecCard {
    pub fn to_body(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    pub fn from_body(body: &str) -> Option<Self> {
        serde_json::from_str(body).ok()
    }

    pub fn options(&self, lang: Lang) -> Vec<QuestionOption> {
        let option = |id: &str, label: &str, description: &str| QuestionOption { id: id.into(), label: label.into(), description: Some(description.into()) };
        match self {
            Self::Amendment { .. } => vec![
                option(APPROVE, t!(lang, "Approve the change", "Aprobar el cambio"),
                    t!(lang, "The approved specs take this change, Alondra writes it into the task's worktree and the implementer commits it",
                        "Las specs aprobadas incorporan este cambio, Alondra lo escribe en el worktree de la tarea y el implementador lo comitea")),
                option(REJECT, t!(lang, "Keep the approved specs", "Mantener las specs"),
                    t!(lang, "Nothing changes in the specs; the implementer is told, with what you write here",
                        "Las specs no cambian; el implementador se entera, con lo que escribas aquí")),
            ],
            Self::Decision { .. } => vec![
                option(APPROVE, t!(lang, "Accept the decision", "Aceptar la decisión"),
                    t!(lang, "It is written to the project's decisions as accepted, and any decision it replaces is marked as replaced by it",
                        "Se escribe en las decisiones del proyecto como aceptada, y la que sustituya queda marcada como sustituida por ella")),
                option(REJECT, t!(lang, "Reject the decision", "Rechazar la decisión"),
                    t!(lang, "Nothing is written; Alondra keeps that you rejected it, with what you write here",
                        "No se escribe nada; Alondra guarda que la rechazaste, con lo que escribas aquí")),
            ],
            Self::ValidationExhausted { specs, .. } => [
                option(STRONGER, t!(lang, "Go on with the strong model", "Seguir con el modelo fuerte"),
                    t!(lang, "A new implementer takes the task with the model of its author and the validator's findings; the validator checks it again after",
                        "Un implementador nuevo sigue con el modelo del autor y los hallazgos del validador; después el validador lo vuelve a comprobar")),
                option(CHANGE_SPECS, t!(lang, "Change the specs", "Cambiar las specs"),
                    t!(lang, "An author drafts a change of the specs these scenarios rest on, and you decide on it before the work goes on",
                        "Un autor redacta un cambio de las specs en las que se apoyan estos escenarios, y decides sobre él antes de seguir")),
                option(CANCEL, t!(lang, "Cancel the task", "Cancelar la tarea"),
                    t!(lang, "The task is cancelled and its work stays in its worktree until it closes", "La tarea se cancela y su trabajo queda en su worktree hasta que se cierre")),
            ].into_iter().filter(|option| *specs || option.id != CHANGE_SPECS).collect(),
            Self::ValidationStuck { .. } => vec![
                option(VALIDATE_AGAIN, t!(lang, "Validate again", "Validar otra vez"),
                    t!(lang, "A new validator runs what is still owed; if it cannot either, this card comes back",
                        "Un validador nuevo ejecuta lo que falta; si tampoco puede, vuelve esta tarjeta")),
                option(CANCEL, t!(lang, "Cancel the task", "Cancelar la tarea"),
                    t!(lang, "The task is cancelled and its work stays in its worktree until it closes", "La tarea se cancela y su trabajo queda en su worktree hasta que se cierre")),
            ],
        }
    }

    /// The card, in `lang`, from what the task records of it.
    pub fn card(&self, task: &Task, lang: Lang) -> CardSpec {
        let need = |text: String| clip(&text, CardSpec::NEED_MAX);
        let why = |text: String| clip(&text, CardSpec::WHY_MAX);
        let (title, specs): (&str, &TaskSpecs) = (&task.title, &task.specs);
        match self {
            Self::Amendment { id, .. } => {
                let amendment = specs.amendment(id);
                let need = clip(&tf!(lang, "Approve or answer the change to the specs of “{title}”", "Aprueba o responde el cambio de las specs de «{title}»"), CardSpec::TITLED_NEED_MAX);
                let why = why(t!(lang, "Its implementer found something the approved specs do not cover. Until you decide, it carries on with what does not depend on it.",
                    "Su implementador encontró algo que las specs aprobadas no cubren. Mientras decides, sigue con lo que no depende de ello.").to_owned());
                match amendment.and_then(|amendment| amendment.summary.as_ref()) {
                    Some(summary) => summarized(CardSpec::new(CardKind::Decide, clip(summary.headline.trim(), CardSpec::TITLE_MAX))
                        .needing(need).why(why).content(ContentKind::Document, explained(summary, lang)), t!(lang, "What changes and why", "Qué cambia y por qué")),
                    None => {
                        let dirs = amendment.and_then(|a| a.check.as_deref().map(|check| check.dirs.clone())).or_else(|| specs.approved.as_ref().map(|a| a.dirs.clone())).unwrap_or_default();
                        let reason = amendment.map(|a| a.reason.as_str()).unwrap_or_default();
                        let mut body = format!("**{}**\n\n{}", t!(lang, "Why", "Por qué"), reason.trim());
                        if let Some(amendment) = amendment && let Some(touched) = touched_specs(&amendment.files, &dirs, lang) {
                            body.push_str("\n\n");
                            body.push_str(&touched);
                        }
                        CardSpec::new(CardKind::Decide, tf!(lang, "Change to the specs of “{title}”", "Cambio en las specs de «{title}»"))
                            .needing(need).why(why).content(ContentKind::Document, body)
                    }
                }
            }
            Self::Decision { id, .. } => {
                let proposed = specs.proposed_decisions.iter().find(|d| d.id == *id);
                let decision_title = proposed.map(|d| d.title.as_str()).unwrap_or(id);
                let need = clip(t!(lang, "Accept or reject this lasting decision", "Acepta o rechaza esta decisión duradera"), CardSpec::TITLED_NEED_MAX);
                let why = why(tf!(lang, "The author of “{title}” proposes it as a lasting decision of the project: specs may rest on it once you accept it.",
                    "El autor de «{title}» la propone como decisión duradera del proyecto: las specs pueden apoyarse en ella cuando la aceptes."));
                match proposed.and_then(|decision| decision.summary.as_ref()) {
                    Some(summary) => summarized(CardSpec::new(CardKind::Decide, clip(summary.headline.trim(), CardSpec::TITLE_MAX))
                        .needing(need).why(why).content(ContentKind::Document, explained(summary, lang)), t!(lang, "What it decides and why", "Qué decide y por qué")),
                    None => {
                        let decision = proposed.and_then(|d| d.files.iter().find_map(|(path, content)| match (d.dirs.kind(path), content) {
                            (Some(SpecFileKind::Decision), Some(SpecContent::Text(text))) => Some(specs::decision_fields(text).decision),
                            _ => None,
                        })).unwrap_or_default();
                        CardSpec::new(CardKind::Decide, clip(&tf!(lang, "Accept the decision “{decision_title}”?", "¿Aceptar la decisión «{decision_title}»?"), CardSpec::TITLE_MAX)).why(why)
                            .content(ContentKind::Document, decision.trim().to_owned())
                    }
                }
            }
            Self::ValidationExhausted { round, .. } => {
                CardSpec::new(CardKind::Decide, need(tf!(lang, "The validator sent back “{title}” three times: how does it go on?", "El validador devolvió «{title}» tres veces: ¿cómo sigue?")))
                    .why(why(t!(lang, "A validator that did not write the work checked it against its specs, and these scenarios still fail. Alondra does not send it back a fourth time by itself.",
                        "Un validador que no escribió el trabajo lo comprobó contra sus specs, y estos escenarios siguen fallando. Alondra no lo devuelve una cuarta vez por su cuenta.").to_owned()))
                    .content(ContentKind::Report, failing_named(task, *round, lang))
            }
            Self::ValidationStuck { round, .. } => {
                CardSpec::new(CardKind::Decide, need(tf!(lang, "“{title}” cannot be validated: how does it go on?", "«{title}» no se puede validar: ¿cómo sigue?")))
                    .why(why(t!(lang, "Two validators in a row could not run what its specs still need. Nothing counts as passed or failed until it runs.",
                        "Dos validadores seguidos no pudieron ejecutar lo que sus specs aún necesitan. Nada cuenta como aprobado ni fallido hasta que se ejecute.").to_owned()))
                    .content(ContentKind::Diagnosis, failing_named(task, *round, lang))
            }
        }
    }
}

/// What a round left failing or not run, each with what the validator said of it, then its findings.
pub fn failing(validation: &TaskValidation, number: u32, lang: Lang) -> String {
    let Some(round) = validation.rounds.iter().find(|round| round.number == number) else { return String::new() };
    with_findings(round, left_failing(validation, number, lang), lang)
}

/// What a round left failing or not run, without its findings: an explanation that repeats them
/// is not said, so whoever shows this shows the findings too.
pub fn left_failing(validation: &TaskValidation, number: u32, lang: Lang) -> String {
    failures(validation, number, lang, |item, what| format!("`{}` ({}) {what}", item.subject, kind_name(item.kind, lang)))
}

fn findings(round: &ValidationRound) -> Option<&str> {
    round.findings.as_deref().map(str::trim).filter(|findings| !findings.is_empty())
}

fn with_findings(round: &ValidationRound, failures: String, lang: Lang) -> String {
    let Some(findings) = findings(round) else { return failures };
    let label = t!(lang, "The validator's findings", "Hallazgos del validador");
    let gap = if failures.is_empty() { "" } else { "\n" };
    format!("{failures}{gap}\n**{label}**\n\n{findings}")
}

/// What a round left failing or not run, one line each as `line` writes it with what became of it.
/// An explanation several of them share is said once under all of them, and one that repeats the
/// round's findings is left to the findings.
fn failures(validation: &TaskValidation, number: u32, lang: Lang, line: impl Fn(&RoundItem, &str) -> String) -> String {
    let Some(round) = validation.rounds.iter().find(|round| round.number == number) else { return String::new() };
    let findings = findings(round);
    let mut groups: Vec<(Option<&str>, Vec<String>)> = vec![];
    let mut by_said: std::collections::HashMap<&str, usize> = Default::default();
    for item in round.items.iter().filter(|item| item.left()) {
        let what = match item.state {
            ValidationState::Unmet if item.rejected => t!(lang, "does not prove its rule", "no demuestra su regla"),
            ValidationState::Unmet => t!(lang, "fails", "falla"),
            _ => t!(lang, "could not be run", "no se pudo ejecutar"),
        };
        let said = validation.record(&item.subject, item.kind, &item.inputs)
            .and_then(|record| record.reasoning.as_deref().or(record.output.as_deref()))
            .or(item.reason.as_deref())
            .map(str::trim)
            .filter(|said| !said.is_empty() && Some(*said) != findings);
        let group = match said {
            Some(said) => *by_said.entry(said).or_insert(groups.len()),
            None => groups.len(),
        };
        if group == groups.len() {
            groups.push((said, vec![]));
        }
        groups[group].1.push(format!("- {}", line(item, what)));
    }
    groups.into_iter().map(|(said, lines)| match (said, lines.as_slice()) {
        (Some(said), [only]) => format!("{only}: {said}"),
        (Some(said), several) => format!("{}\n\n{} {said}\n", several.join("\n"), tf!(lang, "The same explanation for these {count}:", "La misma explicación para estas {count}:", count = several.len())),
        (None, lines) => lines.join("\n"),
    }).collect::<Vec<_>>().join("\n")
}

/// A kind of validation in plain words.
pub fn kind_name(kind: crate::validation::ValidationKind, lang: Lang) -> &'static str {
    use crate::validation::ValidationKind;
    match kind {
        ValidationKind::Suite => t!(lang, "test suite", "suite de tests"),
        ValidationKind::Adequate => t!(lang, "its test checks it · judgment", "su test lo comprueba · juicio"),
        ValidationKind::Judged => t!(lang, "judgment on its evidence", "juicio sobre su evidencia"),
        ValidationKind::Reference => t!(lang, "reference still true · judgment", "referencia vigente · juicio"),
        ValidationKind::Check => t!(lang, "test", "test"),
        ValidationKind::Composition => t!(lang, "its rules add up to it · judgment", "sus reglas la completan · juicio"),
        ValidationKind::Person => t!(lang, "your judgment", "tu juicio"),
    }
}

/// The summary as the body of a card that has nothing else, under the line that says whose words they are.
fn explained(summary: &crate::spec_summary::SpecSummary, lang: Lang) -> String {
    format!("*{}*\n\n{}", crate::spec_summary::SpecSummary::origin(lang), summary.markdown(lang))
}

/// The line that names the specs `files` change by their titles, when any of them is a spec.
fn summarized(mut card: CardSpec, label: &str) -> CardSpec {
    if let Some(content) = card.content.as_mut() {
        content.summary = Some(label.to_owned());
    }
    card
}

fn touched_specs(files: &SpecFiles, dirs: &SpecDirs, lang: Lang) -> Option<String> {
    let titles: Vec<String> = files.iter()
        .filter(|(path, _)| dirs.kind(path) == Some(SpecFileKind::Spec))
        .filter_map(|(path, content)| engine::read_spec(path, content.as_ref()?.text()?.as_bytes()).ok())
        .map(|spec| tf!(lang, "“{title}”", "«{title}»", title = spec.title))
        .collect();
    let (last, rest) = titles.split_last()?;
    let list = match rest {
        [] => last.clone(),
        _ => tf!(lang, "{rest} and {last}", "{rest} y {last}", rest = rest.join(", "), last = last),
    };
    Some(match titles.len() {
        1 => tf!(lang, "Changes the spec {list}", "Cambia la spec {list}"),
        _ => tf!(lang, "Changes the specs {list}", "Cambia las specs {list}"),
    })
}

/// What a round left failing or not run as the user reads it: each scenario by its title and the
/// title of its spec, never by its identifier.
pub fn failing_named(task: &Task, number: u32, lang: Lang) -> String {
    let Some(round) = task.validation.rounds.iter().find(|round| round.number == number) else { return String::new() };
    let titles = scenario_titles(&task.specs);
    let failures = failures(&task.validation, number, lang, |item, what| {
        let name = match titles.get(&item.subject) {
            Some((scenario, spec)) => tf!(lang, "“{scenario}”, in “{spec}”", "«{scenario}», en «{spec}»"),
            None => tf!(lang, "{what} ({kind})", "{what} ({kind})", what = item.subject, kind = kind_name(item.kind, lang)),
        };
        format!("{name}: {what}")
    });
    with_findings(round, failures, lang)
}

/// The title of each scenario of the approved specs and of its spec, by `<spec>/<scenario>`.
fn scenario_titles(specs: &TaskSpecs) -> std::collections::BTreeMap<String, (String, String)> {
    let Some(approved) = &specs.approved else { return Default::default() };
    approved.files.iter()
        .filter(|(path, _)| approved.dirs.kind(path) == Some(SpecFileKind::Spec))
        .filter_map(|(path, content)| engine::read_spec(path, content.as_ref()?.text()?.as_bytes()).ok())
        .flat_map(|spec| spec.scenarios.iter().map(|scenario| (format!("{}/{}", spec.id, scenario.id), (scenario.title.clone(), spec.title.clone()))).collect::<Vec<_>>())
        .collect()
}
