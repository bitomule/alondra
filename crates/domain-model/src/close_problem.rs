// implements: task-close
//! Alondra's card for a session it could not close in three tries. Its body holds the task and
//! what stops the close, so every client words it in its own language.

use serde::{Deserialize, Serialize};

use crate::{Author, CardSpec, DomainState, Interaction, InteractionId, InteractionPayload, QuestionOption, Scope, SystemCard, TaskId, clip};
use alondra_core::text::Lang;
use alondra_core::text::{t, tf};

pub const CLOSE_PROBLEM_PREFIX: &str = "problem-close-";
pub const CLOSE_NOW: &str = "retry";
pub const CLOSE_NOW_LABEL: &str = "Close it now";
pub const TRY_AGAIN_LABEL: &str = "Try again";
pub const LEAVE_OPEN: &str = "leave";
pub const LEAVE_OPEN_LABEL: &str = "Leave it open";
const ERROR_SHOWN: usize = 600;

pub const MERGED_UNPROVEN_PREFIX: &str = "problem-merged-unproven-";
pub const MERGED_CLOSE: &str = "close";
pub const MERGED_CLOSE_LABEL: &str = "Close the task";
pub const MERGED_RESUME: &str = "resume";
pub const MERGED_RESUME_LABEL: &str = "Resume the task";
pub const UNDONE_CLOSE: &str = "close_undone";
const UNDONE_CLOSE_ONE: &str = "Close without doing it";
const UNDONE_CLOSE_SEVERAL: &str = "Close without doing them";
pub const UNDONE_GO_ON: &str = "go_on";
const UNDONE_GO_ON_LABEL: &str = "Go on with the task";
const TITLE_SHOWN: usize = 40;

/// Alondra's card for a task whose work merged while points of its approved plan have no evidence.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct MergedUnproven {
    pub title: String,
    pub pull_requests: Vec<String>,
    pub points: Vec<String>,
    /// The points as the task's agent named them when it said it will not do them; empty on the card
    /// Alondra raises by itself for a paused task.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub undone: Vec<UndonePoint>,
    /// The worktrees the agent gives up once the user closes the task.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub discard: Vec<String>,
}

/// A point of the approved plan the task's agent will not do.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct UndonePoint {
    pub item: String,
    pub text: String,
    pub reason: String,
}

impl MergedUnproven {
    pub fn to_body(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    pub fn from_body(body: &str) -> Option<Self> {
        serde_json::from_str(body).ok()
    }

    pub fn options(&self) -> Vec<QuestionOption> {
        let option = |id: &str, label: &str| QuestionOption { id: id.into(), label: label.into(), description: None };
        if !self.undone.is_empty() {
            let close = if self.undone.len() == 1 { UNDONE_CLOSE_ONE } else { UNDONE_CLOSE_SEVERAL };
            return vec![option(UNDONE_CLOSE, close), option(UNDONE_GO_ON, UNDONE_GO_ON_LABEL)];
        }
        vec![option(MERGED_CLOSE, MERGED_CLOSE_LABEL), option(MERGED_RESUME, MERGED_RESUME_LABEL)]
    }

    fn points_text(&self, lang: Lang) -> String {
        match self.points.as_slice() {
            [only] => tf!(lang, "point {points}", "el punto {points}", points = only),
            [rest @ .., last] => tf!(lang, "points {rest} and {last}", "los puntos {rest} y {last}", rest = rest.join(", "), last = last),
            [] => String::new(),
        }
    }

    fn named(title: &str, lang: Lang) -> String {
        tf!(lang, "Close or resume “{title}”: its work is merged", "Cierra o retoma «{title}»: su trabajo está fusionado", title = title)
    }

    /// The card's title for the user, who reads the task under it.
    pub fn headline(&self, lang: Lang) -> String {
        match self.undone.len() {
            0 => {}
            1 => return t!(lang, "Its work is merged, but one point is not done", "Su trabajo está fusionado, pero queda un punto sin hacer").into(),
            count => return tf!(lang, "Its work is merged, but {count} points are not done", "Su trabajo está fusionado, pero quedan {count} puntos sin hacer", count = count),
        }
        t!(lang, "Its work is merged: close it or resume it?", "Su trabajo está fusionado: ¿la cierras o la retomas?").into()
    }

    /// What the card says it needs and why, in `lang`.
    pub fn text(&self, lang: Lang) -> (String, String) {
        if !self.undone.is_empty() {
            let title = clip(&self.title, TITLE_SHOWN);
            let need = tf!(lang, "Close “{title}” with work undone, or go on", "Cierra «{title}» con algo sin hacer, o sigue", title = title);
            let why = tf!(lang, "Its agent will not do {points} of its approved plan. If you close the task, that stays recorded as not done.",
                "Su agente no va a hacer {points} de su plan aprobado. Si cierras la tarea, queda registrado como no hecho.", points = self.points_text(lang));
            return (clip(&need, CardSpec::NEED_MAX), clip(&why, CardSpec::WHY_MAX));
        }
        let need = Self::named(&clip(&self.title, TITLE_SHOWN), lang);
        let why = tf!(lang, "Its pull requests are merged, but {points} of its approved plan still lack evidence.",
            "Sus PR están fusionadas, pero faltan pruebas de {points} de su plan aprobado.", points = self.points_text(lang));
        (clip(&need, CardSpec::NEED_MAX), clip(&why, CardSpec::WHY_MAX))
    }

    /// The card's detail: each point its agent will not do with its reason, and where its work merged.
    pub fn detail(&self, lang: Lang) -> String {
        let mut parts: Vec<String> = self.undone.iter().map(|point| tf!(lang,
            "**Point {item}.** {text}\n\n**Why it is not done:** {reason}", "**Punto {item}.** {text}\n\n**Por qué queda sin hacer:** {reason}",
            item = point.item, text = point.text, reason = point.reason)).collect();
        if !self.pull_requests.is_empty() {
            parts.push(tf!(lang, "Merged in {prs}.", "Fusionado en {prs}.", prs = self.pull_requests.join(", ")));
        }
        parts.join("\n\n")
    }
}

/// The card `i` is, when a task's agent asked on it to close with points undone.
pub fn undone_card(i: &Interaction) -> Option<MergedUnproven> {
    (i.system_card == Some(SystemCard::MergedUnproven) && i.author == Author::System)
        .then(|| MergedUnproven::from_body(&i.body)).flatten().filter(|card| !card.undone.is_empty())
}

impl DomainState {
    /// The open card on which the user decides whether `task` closes with points undone.
    pub fn open_undone_card(&self, task: &TaskId) -> Option<(InteractionId, MergedUnproven)> {
        self.interactions.values()
            .filter(|i| !i.withdrawn && matches!(&i.scope, Scope::Task { task_id } if task_id == task))
            .filter(|i| matches!(i.payload, InteractionPayload::Question { answer: None, .. }))
            .find_map(|i| Some((i.id.clone(), undone_card(i)?)))
    }
}

/// The words of the options of `MergedUnproven` in `lang`.
pub fn merged_option_text(id: &str, label: &str, lang: Lang) -> Option<(&'static str, &'static str)> {
    Some(match id {
        MERGED_CLOSE => (t!(lang, "Close the task", "Cerrar la tarea"),
            t!(lang, "The task ends as delivered and its worktrees are removed", "La tarea se da por entregada y se borran sus worktrees")),
        MERGED_RESUME => (t!(lang, "Resume the task", "Retomar la tarea"),
            t!(lang, "The task resumes and its agent is told the pull request is merged", "La tarea se retoma y su agente recibe el aviso de que la PR está fusionada")),
        UNDONE_CLOSE if label == UNDONE_CLOSE_SEVERAL => (t!(lang, "Close without doing them", "Cerrar sin hacerlos"),
            t!(lang, "The task ends as delivered and the points are recorded as not done", "La tarea se da por entregada y los puntos quedan registrados como no hechos")),
        UNDONE_CLOSE => (t!(lang, "Close without doing it", "Cerrar sin hacerlo"),
            t!(lang, "The task ends as delivered and the point is recorded as not done", "La tarea se da por entregada y el punto queda registrado como no hecho")),
        UNDONE_GO_ON => (t!(lang, "Go on with the task", "Seguir con la tarea"),
            t!(lang, "The task goes on and its agent is told that you want it done", "La tarea sigue y su agente recibe el aviso de que lo quieres hecho")),
        _ => return None,
    })
}

/// What stops the close.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CloseStop {
    /// The node keeps working after Alondra cut its turn.
    Working,
    /// Its worktree holds work git does not have elsewhere.
    Unsaved,
    /// Claude Code failed to close it.
    Error,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct CloseProblem {
    pub title: String,
    /// The task was cancelled: only its session is left.
    #[serde(default)]
    pub cancelled: bool,
    pub stop: CloseStop,
    #[serde(default)]
    pub detail: String,
}

impl CloseProblem {
    pub fn to_body(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    pub fn from_body(body: &str) -> Option<Self> {
        serde_json::from_str(body).ok()
    }

    /// The options, the one to retry worded by what it does for this stop, and the recommended one.
    pub fn options(&self) -> (Vec<QuestionOption>, &'static str) {
        let retry = if self.stop == CloseStop::Working { CLOSE_NOW_LABEL } else { TRY_AGAIN_LABEL };
        let option = |id: &str, label: &str| QuestionOption {
            id: id.into(), label: label.into(),
            description: (id == LEAVE_OPEN).then(|| "The session stays open and the task's worktrees are removed".into()),
        };
        let recommended = if self.stop == CloseStop::Unsaved { LEAVE_OPEN } else { CLOSE_NOW };
        (vec![option(CLOSE_NOW, retry), option(LEAVE_OPEN, LEAVE_OPEN_LABEL)], recommended)
    }

    /// The card's title for the user, who reads the task under it.
    pub fn headline(&self, lang: Lang) -> String {
        t!(lang, "Alondra can't close its session", "Alondra no puede cerrar su sesión").into()
    }

    fn named(&self, lang: Lang) -> String {
        tf!(lang, "Alondra can't close the session of “{title}”", "Alondra no puede cerrar la sesión de «{title}»", title = self.title)
    }

    /// What the card says it needs and why, in `lang`.
    pub fn text(&self, lang: Lang) -> (String, String) {
        let need = self.named(lang);
        let why = if self.cancelled {
            t!(lang,
                "It tried 3 times and failed. The task is already cancelled; only its session is still open.",
                "Lo intentó 3 veces y falló. La tarea ya está cancelada; solo queda su sesión abierta.")
        } else {
            t!(lang,
                "It tried 3 times and failed. The task does not finish until its session is closed or you leave it open.",
                "Lo intentó 3 veces y falló. La tarea no termina hasta que se cierre su sesión o decidas dejarla abierta.")
        };
        (clip(&need, CardSpec::NEED_MAX), why.into())
    }

    /// The card's detail: what stops the close.
    pub fn detail(&self, lang: Lang) -> String {
        let detail = self.detail.trim();
        let mut text = match self.stop {
            CloseStop::Working => t!(lang,
                "The node keeps working even after Alondra cut its turn. What it saved in git stays.",
                "El nodo sigue trabajando aunque Alondra le cortó el turno. Lo que guardó en git se queda.").to_owned(),
            CloseStop::Unsaved => tf!(lang,
                "Its folder has work that git has nowhere else: {detail}. Closing it would lose that work, so push or discard it first.",
                "Su carpeta tiene trabajo que git no tiene en ningún otro sitio: {detail}. Cerrarla lo perdería: súbelo o descártalo antes.",
                detail = detail),
            CloseStop::Error => t!(lang, "Claude Code failed to close it.", "Claude Code falló al cerrarla.").to_owned(),
        };
        if self.stop == CloseStop::Error && !detail.is_empty() {
            let shown: String = detail.chars().take(ERROR_SHOWN).collect();
            text.push_str(&format!("\n\n## {}\n\n```\n{shown}\n```", t!(lang, "Technical detail", "Detalle técnico")));
        }
        text
    }
}

/// The words of this card's options in `lang`, keyed by the id and English label they were built with.
pub fn option_text(id: &str, label: &str, lang: Lang) -> Option<(&'static str, &'static str)> {
    Some(match (id, label) {
        (CLOSE_NOW, CLOSE_NOW_LABEL) => (
            t!(lang, "Close it now", "Cerrarla ahora"),
            t!(lang, "Cuts what it is doing and closes the session", "Corta lo que esté haciendo y cierra la sesión"),
        ),
        (CLOSE_NOW, TRY_AGAIN_LABEL) => (
            t!(lang, "Try again", "Reintentar"),
            t!(lang, "Alondra tries to close the session again now", "Alondra vuelve a intentar cerrar la sesión ahora"),
        ),
        (LEAVE_OPEN, LEAVE_OPEN_LABEL) => (
            t!(lang, "Leave it open", "Dejarla abierta"),
            t!(lang, "The session stays open and the task's worktrees are removed", "La sesión se queda abierta y los worktrees de la tarea se borran"),
        ),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn problem(stop: CloseStop, cancelled: bool, detail: &str) -> CloseProblem {
        CloseProblem { title: "Make the editor readable".into(), cancelled, stop, detail: detail.into() }
    }

    #[test]
    fn the_card_says_in_spanish_what_stops_the_close_and_what_each_option_does() {
        let card = problem(CloseStop::Unsaved, false, "a.txt is not committed");
        let (need, why) = card.text(Lang::Es);
        assert_eq!(need, "Alondra no puede cerrar la sesión de «Make the editor readable»");
        assert!(why.starts_with("Lo intentó 3 veces y falló. La tarea no termina"), "{why}");
        let detail = card.detail(Lang::Es);
        assert!(detail.contains("Su carpeta tiene trabajo que git no tiene en ningún otro sitio: a.txt is not committed."), "{detail}");
        assert!(!detail.contains("Reintentar") && !detail.contains("Dejarla abierta"), "the buttons say what they do: {detail}");
        assert_eq!(CloseProblem::from_body(&card.to_body()), Some(card));
    }

    #[test]
    fn a_node_that_keeps_working_is_closed_now_and_that_is_recommended() {
        let card = problem(CloseStop::Working, true, "");
        let (options, recommended) = card.options();
        assert_eq!(options.iter().map(|o| (o.id.as_str(), o.label.as_str())).collect::<Vec<_>>(),
            [(CLOSE_NOW, CLOSE_NOW_LABEL), (LEAVE_OPEN, LEAVE_OPEN_LABEL)]);
        assert_eq!(recommended, CLOSE_NOW);
        assert_eq!(option_text(CLOSE_NOW, CLOSE_NOW_LABEL, Lang::Es).unwrap().0, "Cerrarla ahora");
        assert!(card.text(Lang::Es).1.contains("La tarea ya está cancelada"));
        assert!(card.detail(Lang::Es).starts_with("El nodo sigue trabajando aunque Alondra le cortó el turno."));
    }

    #[test]
    fn unsaved_work_recommends_leaving_it_open_and_an_error_shows_the_error() {
        assert_eq!(problem(CloseStop::Unsaved, false, "x").options().1, LEAVE_OPEN);
        let error = problem(CloseStop::Error, false, "claude rm did not answer in 60 s");
        assert_eq!(error.options().0[0].label, TRY_AGAIN_LABEL);
        assert!(error.detail(Lang::En).contains("```\nclaude rm did not answer in 60 s\n```"));
    }

    #[test]
    fn every_text_fits_a_card() {
        for stop in [CloseStop::Working, CloseStop::Unsaved, CloseStop::Error] {
            for cancelled in [false, true] {
                for lang in [Lang::En, Lang::Es] {
                    let (need, why) = CloseProblem { title: "t".repeat(200), cancelled, stop, detail: String::new() }.text(lang);
                    assert!(need.chars().count() <= CardSpec::NEED_MAX, "{need}");
                    assert!(why.chars().count() <= CardSpec::WHY_MAX, "{why}");
                }
            }
        }
    }
}
