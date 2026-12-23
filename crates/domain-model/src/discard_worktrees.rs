// implements: task-close
//! Alondra's card for the worktrees of cancelled tasks that hold changes git has nowhere else.
//! Its body holds the tasks and their files, so every client words it in its own language.

use serde::{Deserialize, Serialize};

use crate::{CardSpec, Hold, QuestionOption, clip};
use alondra_core::requested_form::{RequestedChoice, RequestedField, RequestedFieldKind, RequestedForm};
use alondra_core::text::Lang;
use alondra_core::text::{t, tf};

pub const DISCARD_WORKTREES_PREFIX: &str = "problem-discard-worktrees-";
pub const DISCARD: &str = "discard";
pub const DISCARD_LABEL: &str = "Delete";
pub const DISCARD_ALL_LABEL: &str = "Delete all";
pub const KEEP: &str = "keep";
pub const KEEP_LABEL: &str = "Keep";
pub const KEEP_ALL_LABEL: &str = "Keep all";
pub const DISCARD_TICKED: &str = Hold::ACCEPT;
pub const DISCARD_TICKED_LABEL: &str = "Delete the ticked";
/// The form field that holds the tasks whose worktrees the user ticked to delete.
pub const TICKED_FIELD: &str = "delete";
pub const DISCARD_WORK_LABEL: &str = "Discard the work";
pub const KEEP_WORKTREES_LABEL: &str = "Keep the worktrees";
const TITLE_SHOWN: usize = 40;
/// Starts the id of an entry that is no task's: a subagent folder nobody owns. What follows tells
/// that folder from a later one at the same path.
pub const ORPHAN_PREFIX: &str = "orphan:";

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct CancelledWorktree {
    pub task_id: String,
    pub title: String,
    pub files: usize,
    pub paths: Vec<String>,
    /// What each worktree holds. Empty on the cards an older release raised, which count files only.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub holds: Vec<Holding>,
}

/// The unsaved work of one worktree.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Holding {
    pub path: String,
    pub files: usize,
    pub commits: usize,
}

impl Holding {
    fn text(&self, lang: Lang) -> String {
        let files = (self.files > 0).then(|| if self.files == 1 {
            t!(lang, "1 uncommitted file", "1 fichero sin guardar en un commit").to_owned()
        } else {
            tf!(lang, "{files} uncommitted files", "{files} ficheros sin guardar en un commit", files = self.files)
        });
        let commits = (self.commits > 0).then(|| if self.commits == 1 {
            t!(lang, "1 commit not pushed", "1 commit sin subir").to_owned()
        } else {
            tf!(lang, "{commits} commits not pushed", "{commits} commits sin subir", commits = self.commits)
        });
        files.into_iter().chain(commits).collect::<Vec<_>>().join(t!(lang, " and ", " y "))
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct DiscardWorktrees {
    pub tasks: Vec<CancelledWorktree>,
}

fn files_text(lang: Lang, files: usize) -> String {
    if files == 1 {
        t!(lang, "1 file", "1 fichero").into()
    } else {
        tf!(lang, "{files} files", "{files} ficheros", files = files)
    }
}

impl DiscardWorktrees {
    pub fn to_body(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    pub fn from_body(body: &str) -> Option<Self> {
        serde_json::from_str(body).ok()
    }

    fn orphans(&self) -> bool {
        self.tasks.iter().all(|entry| entry.task_id.starts_with(ORPHAN_PREFIX))
    }

    fn orphan_text(&self, lang: Lang) -> (String, String) {
        let need = match self.tasks.as_slice() {
            [only] => tf!(lang, "No task, and unsaved work: delete “{title}”?", "Sin tarea y con trabajo sin guardar: ¿borro «{title}»?",
                title = clip(&only.title, TITLE_SHOWN)),
            folders => tf!(lang, "{count} subagent folders without a task have unsaved work: delete them?",
                "{count} carpetas de subagente sin tarea tienen trabajo sin guardar: ¿las borro?", count = folders.len()),
        };
        let why = t!(lang,
            "A subagent left work that is nowhere else and no task holds it. Alondra keeps no copy of what you delete.",
            "Un subagente dejó trabajo que no está en ningún otro sitio y ninguna tarea lo tiene. Alondra no guarda copia de lo que borres.");
        (clip(&need, CardSpec::NEED_MAX), why.into())
    }

    fn several(&self) -> bool {
        self.tasks.len() > 1
    }

    /// The one task of a card that says what each of its worktrees holds.
    fn ended(&self) -> Option<&CancelledWorktree> {
        match self.tasks.as_slice() {
            [only] if !only.holds.is_empty() && !self.orphans() => Some(only),
            _ => None,
        }
    }

    /// With several tasks the user ticks the ones to delete on the card's form, or deletes or
    /// keeps them all; the recommended answer never deletes.
    pub fn options(&self) -> (Vec<QuestionOption>, &'static str) {
        let option = |id: &str, label: &str| QuestionOption { id: id.into(), label: label.into(), description: None };
        let options = if self.ended().is_some() {
            vec![option(DISCARD, DISCARD_WORK_LABEL), option(KEEP, KEEP_WORKTREES_LABEL)]
        } else if self.several() {
            vec![option(DISCARD_TICKED, DISCARD_TICKED_LABEL), option(DISCARD, DISCARD_ALL_LABEL), option(KEEP, KEEP_ALL_LABEL)]
        } else {
            vec![option(DISCARD, DISCARD_LABEL), option(KEEP, KEEP_LABEL)]
        };
        (options, KEEP)
    }

    /// The tasks to tick, each with its files, when there is more than one to decide on.
    pub fn form(&self, lang: Lang) -> Option<RequestedForm> {
        self.several().then(|| RequestedForm { fields: vec![RequestedField {
            name: TICKED_FIELD.into(),
            title: Some(t!(lang, "Worktrees to delete", "Carpetas a borrar").into()),
            description: None,
            required: true,
            kind: RequestedFieldKind::Choices {
                options: self.tasks.iter().map(|task| RequestedChoice {
                    value: task.task_id.clone(),
                    title: Some(format!("{} · {}", task.title, match task.holds.as_slice() {
                        [holding] if self.orphans() => holding.text(lang),
                        _ => files_text(lang, task.files),
                    })),
                }).collect(),
                min_items: Some(1),
                max_items: None,
                default: vec![],
            },
        }] })
    }

    /// The tasks whose worktrees an answer deletes: all of them, the ones ticked, or none.
    pub fn deleted_by(&self, option: &str, form: Option<&serde_json::Map<String, serde_json::Value>>) -> Vec<&CancelledWorktree> {
        match option {
            DISCARD => self.tasks.iter().collect(),
            DISCARD_TICKED => {
                let ticked: Vec<&str> = form.and_then(|form| form.get(TICKED_FIELD)).and_then(serde_json::Value::as_array)
                    .map(|values| values.iter().filter_map(serde_json::Value::as_str).collect()).unwrap_or_default();
                self.tasks.iter().filter(|task| ticked.contains(&task.task_id.as_str())).collect()
            }
            _ => vec![],
        }
    }

    /// What the card says it needs and why, in `lang`.
    pub fn text(&self, lang: Lang) -> (String, String) {
        if self.orphans() {
            return self.orphan_text(lang);
        }
        if let Some(task) = self.ended() {
            let need = tf!(lang, "Discard or keep the unsaved work of “{title}”", "Descarta o conserva el trabajo sin guardar de «{title}»",
                title = clip(&task.title, TITLE_SHOWN));
            let why = t!(lang, "The task ended and its worktrees hold work that is nowhere else. Alondra keeps no copy of what you discard.",
                "La tarea terminó y sus worktrees tienen trabajo que no está en ningún otro sitio. Alondra no guarda copia de lo que descartes.");
            return (clip(&need, CardSpec::NEED_MAX), why.into());
        }
        let need = match self.tasks.as_slice() {
            [only] => tf!(lang,
                "Task “{title}” had unsaved changes in {files}: delete them?",
                "La tarea «{title}» tenía cambios sin guardar en {files}: ¿los borro?",
                title = clip(&only.title, TITLE_SHOWN), files = files_text(lang, only.files)),
            tasks => tf!(lang,
                "{count} cancelled tasks have unsaved changes: delete them?",
                "{count} tareas canceladas tienen cambios sin guardar: ¿los borro?",
                count = tasks.len()),
        };
        let why = t!(lang,
            "The tasks are cancelled. Their changes are in no commit and Alondra keeps no copy: once deleted they cannot be recovered.",
            "Las tareas están canceladas. Sus cambios no están en ningún commit y Alondra no guarda copia: al borrarlos no se pueden recuperar.");
        (clip(&need, CardSpec::NEED_MAX), why.into())
    }

    /// The card's detail: each task with its files, and what each option does.
    pub fn detail(&self, lang: Lang) -> String {
        if let Some(task) = self.ended() {
            let list: String = task.holds.iter().map(|holding| format!("- `{}`: {}\n", holding.path, holding.text(lang))).collect();
            return tf!(lang,
                "**Unsaved work:**\n\n{list}\n**Discard the work:** deletes these worktrees with that work; there is no copy to recover it from.\n\n\
**Keep the worktrees:** leaves them on disk and Alondra does not ask again.",
                "**Trabajo sin guardar:**\n\n{list}\n**Descartar el trabajo:** borra estos worktrees con ese trabajo; no hay copia para recuperarlo.\n\n\
**Conservar los worktrees:** se quedan en el disco y Alondra no vuelve a preguntar.",
                list = list);
        }
        let list: String = match self.orphans() {
            true => self.tasks.iter().flat_map(|entry| &entry.holds)
                .map(|holding| format!("- `{}`: {}\n", holding.path, holding.text(lang))).collect(),
            false => self.tasks.iter().map(|task| format!("- **{}**: {}\n", task.title, files_text(lang, task.files))).collect(),
        };
        let (discard, keep) = if self.several() {
            (t!(lang, "Delete all", "Borrar todas"), t!(lang, "Keep all", "Conservar todas"))
        } else {
            (t!(lang, "Delete", "Borrar"), t!(lang, "Keep", "Conservar"))
        };
        let (discards, keeps) = (
            t!(lang, "deletes the worktrees with those changes; there is no copy to recover them from.", "borra los worktrees con esos cambios; no hay copia para recuperarlos."),
            t!(lang, "touches nothing and Alondra does not ask again.", "no toca nada y Alondra no vuelve a preguntar."),
        );
        let heading = t!(lang, "**Unsaved changes:**", "**Cambios sin guardar:**");
        let ticked = if self.several() {
            let (label, says) = (
                t!(lang, "Delete the ticked", "Borrar las marcadas"),
                t!(lang, "deletes only the worktrees you tick above and keeps the rest.", "borra solo las carpetas que marques arriba y conserva las demás."),
            );
            format!("**{label}:** {says}\n\n")
        } else {
            String::new()
        };
        format!("{heading}\n\n{list}\n{ticked}**{discard}:** {discards}\n\n**{keep}:** {keeps}")
    }
}

/// The words of this card's options in `lang`, keyed by the id and English label they were built with.
pub fn option_text(id: &str, label: &str, lang: Lang) -> Option<(&'static str, &'static str)> {
    let deletes = t!(lang, "Deletes the worktree and its unsaved changes for good", "Borra el worktree y sus cambios sin guardar para siempre");
    let keeps = t!(lang, "Leaves everything as it is and does not ask again", "Lo deja todo como está y no vuelve a preguntar");
    Some(match (id, label) {
        (DISCARD, DISCARD_WORK_LABEL) => (t!(lang, "Discard the work", "Descartar el trabajo"), deletes),
        (KEEP, KEEP_WORKTREES_LABEL) => (t!(lang, "Keep the worktrees", "Conservar los worktrees"), keeps),
        (DISCARD_TICKED, DISCARD_TICKED_LABEL) => (
            t!(lang, "Delete the ticked", "Borrar las marcadas"),
            t!(lang, "Deletes the worktrees ticked above for good and keeps the rest", "Borra para siempre las carpetas marcadas arriba y conserva las demás"),
        ),
        (DISCARD, DISCARD_LABEL) => (t!(lang, "Delete", "Borrar"), deletes),
        (DISCARD, DISCARD_ALL_LABEL) => (t!(lang, "Delete all", "Borrar todas"), deletes),
        (KEEP, KEEP_LABEL) => (t!(lang, "Keep", "Conservar"), keeps),
        (KEEP, KEEP_ALL_LABEL) => (t!(lang, "Keep all", "Conservar todas"), keeps),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn task(id: &str, files: usize) -> CancelledWorktree {
        CancelledWorktree { task_id: id.into(), title: format!("Title of {id}"), files, paths: vec![format!("/repo/.claude/worktrees/{id}")], holds: vec![] }
    }

    #[test]
    fn one_task_asks_in_spanish_whether_to_delete_its_unsaved_changes() {
        let card = DiscardWorktrees { tasks: vec![task("a", 3)] };
        let (need, why) = card.text(Lang::Es);
        assert_eq!(need, "La tarea «Title of a» tenía cambios sin guardar en 3 ficheros: ¿los borro?");
        assert!(why.contains("Alondra no guarda copia"), "{why}");
        let (options, recommended) = card.options();
        assert_eq!(options.iter().map(|o| (o.id.as_str(), o.label.as_str())).collect::<Vec<_>>(), [(DISCARD, DISCARD_LABEL), (KEEP, KEEP_LABEL)]);
        assert_eq!(recommended, KEEP, "deleting is never the suggested answer");
        assert_eq!(option_text(DISCARD, DISCARD_LABEL, Lang::Es).unwrap().0, "Borrar");
        assert_eq!(option_text(KEEP, KEEP_LABEL, Lang::Es).unwrap().0, "Conservar");
        assert!(DiscardWorktrees { tasks: vec![task("a", 1)] }.text(Lang::Es).0.contains("en 1 fichero:"));
        assert_eq!(DiscardWorktrees::from_body(&card.to_body()), Some(card));
    }

    #[test]
    fn several_tasks_are_one_card_with_a_list_and_buttons_for_all() {
        let card = DiscardWorktrees { tasks: vec![task("a", 3), task("b", 1)] };
        assert_eq!(card.text(Lang::Es).0, "2 tareas canceladas tienen cambios sin guardar: ¿los borro?");
        let detail = card.detail(Lang::Es);
        assert!(detail.contains("- **Title of a**: 3 ficheros") && detail.contains("- **Title of b**: 1 fichero"), "{detail}");
        let (options, _) = card.options();
        assert_eq!(options.iter().map(|o| o.label.as_str()).collect::<Vec<_>>(), [DISCARD_TICKED_LABEL, DISCARD_ALL_LABEL, KEEP_ALL_LABEL]);
        assert_eq!(option_text(DISCARD_TICKED, DISCARD_TICKED_LABEL, Lang::Es).unwrap().0, "Borrar las marcadas");
        let form = card.form(Lang::Es).expect("several tasks are decided one by one");
        let RequestedFieldKind::Choices { options, .. } = &form.fields[0].kind else { panic!("a multiple choice") };
        assert_eq!(options.iter().map(|o| (o.value.as_str(), o.title.as_deref().unwrap())).collect::<Vec<_>>(),
            [("a", "Title of a · 3 ficheros"), ("b", "Title of b · 1 fichero")]);
        assert!(DiscardWorktrees { tasks: vec![task("a", 1)] }.form(Lang::Es).is_none());
        let ticked: serde_json::Map<String, serde_json::Value> = serde_json::from_str(r#"{"delete": ["b"]}"#).unwrap();
        let ids = |tasks: Vec<&CancelledWorktree>| tasks.into_iter().map(|task| task.task_id.clone()).collect::<Vec<_>>();
        assert_eq!(ids(card.deleted_by(DISCARD_TICKED, Some(&ticked))), ["b"], "only the ticked one is deleted");
        assert_eq!(ids(card.deleted_by(DISCARD, None)), ["a", "b"]);
        assert!(card.deleted_by(KEEP, Some(&ticked)).is_empty());
        assert!(card.deleted_by(DISCARD_TICKED, None).is_empty(), "nothing ticked deletes nothing");
        assert_eq!(option_text(DISCARD, DISCARD_ALL_LABEL, Lang::Es).unwrap().0, "Borrar todas");
        assert_eq!(option_text(KEEP, KEEP_ALL_LABEL, Lang::En).unwrap().0, "Keep all");
        assert_eq!(option_text(KEEP, "Something else", Lang::Es), None);
    }

    #[test]
    fn every_text_fits_a_card() {
        for tasks in [vec![task("a", 100)], vec![task("a", 1), task("b", 2)]] {
            for lang in [Lang::En, Lang::Es] {
                let mut card = DiscardWorktrees { tasks: tasks.clone() };
                card.tasks[0].title = "t".repeat(200);
                let (need, why) = card.text(lang);
                assert!(need.chars().count() <= CardSpec::NEED_MAX, "{need}");
                assert!(why.chars().count() <= CardSpec::WHY_MAX, "{why}");
            }
        }
    }
}
