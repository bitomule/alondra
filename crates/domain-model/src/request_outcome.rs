//! Alondra's card that tells the user how a request of theirs ended once all its tasks are over.
//! Its body holds the facts, so every client words it in its own language.

use serde::{Deserialize, Serialize};

use crate::{CardSpec, TaskPriority, clip};
use alondra_core::text::Lang;
use alondra_core::text::{t, tf};

pub const DONE_PREFIX: &str = "request-done-";

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct DoneTask {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub cancelled: bool,
    #[serde(default)]
    pub pr: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub absorbed_into: Option<After>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pending: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub prs: Vec<crate::OpenedPr>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<String>,
    /// What its delivery was titled: what was done, in the node's words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub headline: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct DoneCard {
    pub request_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub withdrawn: bool,
    /// What its finished tasks delivered, never the orchestrator's closing text.
    #[serde(default)]
    pub summary: Option<String>,
    pub tasks: Vec<DoneTask>,
}

impl DoneCard {
    pub fn id(request_id: &str) -> String {
        format!("{DONE_PREFIX}{request_id}")
    }

    pub fn to_body(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    pub fn from_body(body: &str) -> Option<Self> {
        serde_json::from_str(body).ok()
    }

    fn cancelled(&self) -> usize {
        self.tasks.iter().filter(|task| task.cancelled).count()
    }

    pub fn text(&self, lang: Lang) -> (String, String) {
        if self.withdrawn {
            return (self.titled(lang, t!(lang, "Withdrawn", "Retirada"), t!(lang, "Request withdrawn", "Petición retirada")),
                t!(lang, "The request was withdrawn. Its recorded task states are shown below.", "Se retiró la petición. Debajo figura el estado registrado de sus tareas.").into());
        }
        let total = self.tasks.len();
        let cancelled = self.cancelled();
        if self.tasks.iter().any(|task| task.pending) {
            let all_transferred = self.tasks.iter().filter(|task| task.pending).all(|task| task.absorbed_into.is_some());
            let mut named = std::collections::BTreeSet::new();
            let names: Vec<String> = self.tasks.iter().filter(|task| task.pending)
                .map(|task| task.absorbed_into.as_ref().map_or(task.title.as_str(), |task| task.title.as_str()))
                .filter(|title| named.insert(*title))
                .map(|title| quoted(lang, title))
                .collect();
            return (
                if all_transferred { self.titled(lang, t!(lang, "Continues elsewhere", "Continúa en otra tarea"), t!(lang, "The work continues in another task", "El trabajo continúa en otra tarea")) }
                else { self.titled(lang, t!(lang, "Still pending", "Sigue pendiente"), t!(lang, "The work is still pending", "El trabajo sigue pendiente")) },
                clip(&tf!(lang, "Still pending: {tasks}.", "Sigue pendiente en {tasks}.", tasks = list(lang, &names)), CardSpec::WHY_MAX),
            );
        }
        let need = match (cancelled, total) {
            (0, _) => self.titled(lang, t!(lang, "Done", "Hecho"), &self.done_title(lang)),
            (1, 1) => self.titled(lang, t!(lang, "Not done", "No se hizo"), t!(lang, "Not done: its task was cancelled", "No se hizo: se canceló su tarea")),
            (c, n) if c == n => self.titled(lang, t!(lang, "Not done", "No se hizo"), t!(lang, "Not done: its tasks were cancelled", "No se hizo: se cancelaron sus tareas")),
            (1, n) => self.titled(lang, t!(lang, "Done in part", "Hecho en parte"), &tf!(lang, "Done in part: 1 of {n} tasks was cancelled", "Hecho en parte: se canceló 1 de {n} tareas", n = n)),
            (c, n) => self.titled(lang, t!(lang, "Done in part", "Hecho en parte"), &tf!(lang, "Done in part: {c} of {n} tasks were cancelled", "Hecho en parte: se cancelaron {c} de {n} tareas", c = c, n = n)),
        };
        let why = match self.legacy_summary() {
            Some(summary) => clip(summary, CardSpec::WHY_MAX),
            None if cancelled > 0 => self.states(lang),
            None => self.changes(lang),
        };
        (need, why)
    }

    /// The request and how it ended; `unnamed` for a request with no title.
    fn titled(&self, lang: Lang, outcome: &str, unnamed: &str) -> String {
        let title = self.request.as_deref()
            .map_or_else(|| unnamed.to_owned(), |request| format!("{outcome}: {}", quoted(lang, request)));
        clip(&title, CardSpec::NEED_MAX)
    }

    fn done_title(&self, lang: Lang) -> String {
        match self.tasks.as_slice() {
            [task] => task.headline.as_deref().map(str::trim).filter(|headline| !headline.is_empty() && *headline != task.title)
                .map_or_else(|| t!(lang, "Your request is done", "Tu petición está hecha").into(), str::to_owned),
            [] => t!(lang, "Your request is done", "Tu petición está hecha").into(),
            tasks => tf!(lang, "The {n} tasks of your request are done", "Las {n} tareas de tu petición están hechas", n = tasks.len()),
        }
    }

    /// What changed, as each delivery was titled, and the PRs that carry it.
    fn changes(&self, lang: Lang) -> String {
        if self.request.is_none() {
            return self.delivered(lang);
        }
        let mut seen = std::collections::BTreeSet::new();
        let changes: Vec<&str> = self.tasks.iter()
            .map(|task| task.headline.as_deref().map(str::trim).filter(|headline| !headline.is_empty()).unwrap_or(&task.title))
            .map(|change| change.trim_end_matches('.'))
            .filter(|change| seen.insert(*change))
            .collect();
        if changes.is_empty() {
            return self.delivered(lang);
        }
        let prs = pr_numbers(self.tasks.iter());
        let prs = if prs.is_empty() { String::new() } else { format!(" {}.", list(lang, &prs)) };
        let room = CardSpec::WHY_MAX.saturating_sub(prs.chars().count());
        clip(&format!("{}{prs}", clip(&format!("{}.", changes.join(". ")), room)), CardSpec::WHY_MAX)
    }

    /// Where the finished work is: the PRs that were merged.
    fn delivered(&self, lang: Lang) -> String {
        let prs = pr_numbers(self.tasks.iter());
        match (prs.len(), self.tasks.len()) {
            (0, 1) => t!(lang, "Its task finished without any PR to merge.", "Su tarea terminó sin ninguna PR que fusionar.").into(),
            (0, _) => t!(lang, "All its work is finished.", "Todo su trabajo está terminado.").into(),
            _ => tf!(lang, "The changes are merged: {prs}.", "Los cambios ya están fusionados: {prs}.", prs = list(lang, &prs)),
        }
    }

    /// Each task by its state, the cancelled ones first so a long list never cuts them.
    fn states(&self, lang: Lang) -> String {
        let group = |cancelled: bool, one: &str, many: &str| {
            let tasks: Vec<&DoneTask> = self.tasks.iter().filter(|task| task.cancelled == cancelled).collect();
            let names: Vec<String> = tasks.iter().map(|task| quoted(lang, &task.title)).collect();
            let prs = pr_numbers(tasks.iter().copied());
            let prs = if prs.is_empty() { String::new() } else { format!(" ({})", list(lang, &prs)) };
            let head = if names.len() == 1 { one } else { many };
            (!names.is_empty()).then(|| format!("{head}: {}{prs}.", list(lang, &names)))
        };
        let groups: Vec<String> = [
            group(true, t!(lang, "Cancelled", "Cancelada"), t!(lang, "Cancelled", "Canceladas")),
            group(false, t!(lang, "Done", "Hecha"), t!(lang, "Done", "Hechas")),
        ].into_iter().flatten().collect();
        clip(&groups.join(" "), CardSpec::WHY_MAX)
    }

    /// Each merged PR as a Markdown link.
    pub fn pr_links(&self) -> Vec<String> {
        self.tasks.iter().flat_map(|task| &task.prs)
            .map(|pr| format!("[{}#{}](https://{}/{}/pull/{})", pr.repository, pr.number, pr.host, pr.repository, pr.number))
            .collect()
    }

    /// The summary of a card stored before tasks kept what they delivered.
    fn legacy_summary(&self) -> Option<&str> {
        self.summary.as_deref()
            .filter(|_| self.cancelled() == 0 && self.tasks.iter().all(|task| task.headline.is_none() && task.result.is_none()))
            .map(str::trim).filter(|summary| !summary.is_empty())
    }

    /// The whole summary when the card's line had to cut it.
    pub fn full_summary(&self) -> Option<&str> {
        self.legacy_summary().filter(|summary| !self.withdrawn && !self.tasks.iter().any(|t| t.pending) && summary.chars().count() > CardSpec::WHY_MAX)
    }

    pub fn task_line(task: &DoneTask, lang: Lang) -> (String, String) {
        let label = if task.absorbed_into.is_some() { t!(lang, "Absorbed", "Absorbida") }
            else if task.pending { t!(lang, "Pending", "Pendiente") }
            else if task.cancelled { t!(lang, "Cancelled", "Cancelada") } else { t!(lang, "Done", "Hecha") };
        let mut value = match task.pr.filter(|_| task.prs.is_empty()) {
            Some(number) => format!("{} · PR #{number}", task.title),
            None => task.title.clone(),
        };
        if let Some(into) = &task.absorbed_into {
            value.push_str(&tf!(lang, " · in “{title}”", " · en «{title}»", title = into.title));
            if task.cancelled {
                value.push_str(t!(lang, " · cancelled", " · cancelada"));
            }
        }
        for pr in &task.prs {
            value.push_str(&format!(" · {}/{}#{}", pr.host, pr.repository, pr.number));
        }
        (label.into(), value)
    }
}

pub const TASKS_PREFIX: &str = "request-tasks-";

/// A task the card waits on: one of the card when its id is there, an earlier one by its title.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct After {
    pub id: String,
    pub title: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct AnnouncedTask {
    pub id: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "TaskPriority::is_normal")]
    pub priority: TaskPriority,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub after: Vec<After>,
}

/// Alondra's card that tells the user which tasks a request of theirs got, in the order they run.
/// The cards of a request are also the record of which of its tasks were announced.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct TasksCard {
    pub request_id: String,
    /// An earlier card of the request already named some of its tasks.
    #[serde(default)]
    pub more: bool,
    pub tasks: Vec<AnnouncedTask>,
}

impl TasksCard {
    pub fn id(request_id: &str, n: usize) -> String {
        format!("{TASKS_PREFIX}{request_id}-{n}")
    }

    pub fn to_body(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    pub fn from_body(body: &str) -> Option<Self> {
        serde_json::from_str(body).ok()
    }

    fn position(&self, id: &str) -> Option<usize> {
        self.tasks.iter().position(|task| task.id == id)
    }

    /// How deep each task sits in the order: 0 when nothing of this card goes before it.
    fn levels(&self) -> Vec<usize> {
        let mut levels: Vec<usize> = Vec::with_capacity(self.tasks.len());
        for task in &self.tasks {
            let level = task.after.iter()
                .filter_map(|after| self.position(&after.id).and_then(|i| levels.get(i)))
                .map(|level| level + 1)
                .max()
                .unwrap_or(0);
            levels.push(level);
        }
        levels
    }

    /// The card's title; the task's name is the line under it.
    pub fn headline(&self, lang: Lang) -> String {
        match (self.tasks.as_slice(), self.more) {
            ([_], false) => t!(lang, "I created the task for your request", "He creado la tarea de tu petición").into(),
            ([_], true) => t!(lang, "I created one more task for your request", "He creado una tarea más para tu petición").into(),
            (tasks, false) => tf!(lang, "I created {n} tasks", "He creado {n} tareas", n = tasks.len()),
            (tasks, true) => tf!(lang, "I created {n} more tasks", "He creado {n} tareas más", n = tasks.len()),
        }
    }

    pub fn text(&self, lang: Lang) -> (String, String) {
        let need = self.headline(lang);
        let why = self.order(lang, false);
        let why = if why.chars().count() > CardSpec::WHY_MAX { self.order(lang, true) } else { why };
        (clip(&need, CardSpec::NEED_MAX), clip(&why, CardSpec::WHY_MAX))
    }

    /// The order the tasks run in, naming each by its title or, when that is too long, its number.
    fn order(&self, lang: Lang, by_number: bool) -> String {
        let name = |i: usize| match by_number {
            true => (i + 1).to_string(),
            false => match lang {
                Lang::En => format!("“{}”", self.tasks[i].title),
                Lang::Es => format!("«{}»", self.tasks[i].title),
            },
        };
        if let [task] = self.tasks.as_slice() {
            let earlier: Vec<String> = task.after.iter().map(|after| match lang {
                Lang::En => format!("“{}”", after.title),
                Lang::Es => format!("«{}»", after.title),
            }).collect();
            return match earlier.len() {
                0 => t!(lang, "It starts as soon as there is room.", "Empieza en cuanto haya hueco.").into(),
                1 => tf!(lang, "It starts once {earlier} is done.", "Empieza cuando termine {earlier}.", earlier = earlier[0]),
                _ => tf!(lang, "It starts once {earlier} are done.", "Empieza cuando terminen {earlier}.", earlier = list(lang, &earlier)),
            };
        }
        let levels = self.levels();
        let deepest = levels.iter().copied().max().unwrap_or(0);
        if deepest == 0 {
            return tf!(lang, "All {n} at once, in parallel.", "Las {n} a la vez, en paralelo.", n = self.tasks.len());
        }
        let steps: Vec<String> = (0..=deepest).map(|level| {
            let names: Vec<String> = (0..self.tasks.len()).filter(|&i| levels[i] == level).map(name).collect();
            let together = names.len() > 1;
            let names = list(lang, &names);
            match (level, together) {
                (0, false) => tf!(lang, "First {names}", "Primero {names}", names = names),
                (0, true) => tf!(lang, "First {names}, in parallel", "Primero {names}, en paralelo", names = names),
                (1, false) => tf!(lang, "then {names}", "{names} después", names = names),
                (1, true) => tf!(lang, "then {names}, in parallel", "{names} después, en paralelo", names = names),
                (_, false) => tf!(lang, "then {names}", "luego {names}", names = names),
                (_, true) => tf!(lang, "then {names}, in parallel", "luego {names}, en paralelo", names = names),
            }
        }).collect();
        format!("{}.", steps.join("; "))
    }

    /// The task's line in the card's list: its number, then its title, priority and what it waits on.
    pub fn task_line(&self, i: usize, lang: Lang) -> (String, String) {
        let task = &self.tasks[i];
        let mut value = task.title.clone();
        match task.priority {
            TaskPriority::High => value.push_str(t!(lang, " · High priority", " · Prioridad alta")),
            TaskPriority::Low => value.push_str(t!(lang, " · Low priority", " · Prioridad baja")),
            TaskPriority::Normal => {}
        }
        let after: Vec<String> = task.after.iter().map(|after| match (self.position(&after.id), lang) {
            (Some(position), _) => (position + 1).to_string(),
            (None, Lang::En) => format!("“{}”", after.title),
            (None, Lang::Es) => format!("«{}»", after.title),
        }).collect();
        if !after.is_empty() {
            value.push_str(&tf!(lang, " · after {after}", " · después de {after}", after = list(lang, &after)));
        }
        (format!("{}.", i + 1), value)
    }
}

fn pr_numbers<'a>(tasks: impl Iterator<Item = &'a DoneTask>) -> Vec<String> {
    tasks.flat_map(|task| task.prs.iter().map(|pr| pr.number).chain(task.pr.filter(|_| task.prs.is_empty())))
        .map(|number| format!("PR #{number}")).collect()
}

fn quoted(lang: Lang, title: &str) -> String {
    match lang {
        Lang::En => format!("“{title}”"),
        Lang::Es => format!("«{title}»"),
    }
}

/// «a, b and c» in the reader's language.
fn list(lang: Lang, names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} {} {last}", rest.join(", "), t!(lang, "and", "y")),
    }
}
