// implements: task-lists
//! Search: from three letters, the tasks whose title or node conversation holds the text, the one
//! that changed state last first, at most fifty of them.
use super::{BuildError, Client, Item, Notice, RenderContext, Tone, View, common, text::t};
use alondra_domain_model::{AgentId, Task, TaskId};
use std::cmp::Reverse;
use std::collections::BTreeMap;

const MIN_LETTERS: usize = 3;
const SHOWN: usize = 50;

pub(super) fn search(key: &str, context: &RenderContext<'_>) -> Result<View, BuildError> {
    let q = common::key_param(key, "search", "q")?
        .unwrap_or_default()
        .trim()
        .to_lowercase();
    let mut view = common::view(
        "search",
        key,
        Some(if q.is_empty() { t!(context.lang, "Search", "Buscar").to_owned() }
            else { format!("{}: {q}", t!(context.lang, "Search", "Buscar")) }),
        context,
        vec![],
    );
    if q.chars().count() < MIN_LETTERS {
        view.empty = Some(notice(t!(context.lang, "Type at least 3 letters to search",
            "Escribe al menos 3 letras para buscar")));
        return Ok(view);
    }
    let titled = context.domain.tasks.values().filter(|task| task.title.to_lowercase().contains(&q));
    let said = context.live.search_matches.iter().flatten()
        .filter_map(|agent| common::current_task(context, &AgentId(agent.clone())));
    let found: BTreeMap<&TaskId, &Task> = titled.chain(said).map(|task| (&task.id, task)).collect();
    let total = found.len();
    let mut found: Vec<_> = found.into_values().collect();
    found.sort_by_key(|task| (Reverse(changed(task, context)), &task.id));
    found.truncate(SHOWN);
    let listed = (context.client == Client::Tui).then(|| super::task_lists::sections_of(context));
    let rows: Vec<_> = found.into_iter()
        .map(|task| {
            let mut row = super::tasks::task_row(task, context);
            row.listed_in = listed.as_ref().and_then(|listed| listed.get(&task.id)).map(|id| (*id).to_owned());
            Item::Row(row)
        })
        .collect();
    view.sections.push(common::section("results", Some(heading(total, context.lang)), rows));
    if total == 0 {
        view.empty = Some(notice(t!(context.lang, "No results found", "No se encontraron resultados")));
    }
    Ok(view)
}

/// When the task last changed state, or when its request was asked with no change recorded.
fn changed<'a>(task: &Task, context: &RenderContext<'a>) -> Option<&'a String> {
    context.live.task_since.get(&task.id.0)
        .or_else(|| context.live.request_times.get(&task.request_id.0))
}

fn heading(total: usize, lang: super::Lang) -> String {
    match (total, lang) {
        (1, _) => t!(lang, "1 result found", "1 resultado encontrado").into(),
        (..=SHOWN, super::Lang::Es) => format!("{total} resultados encontrados"),
        (..=SHOWN, super::Lang::En) => format!("{total} results found"),
        (_, super::Lang::Es) => format!("Las {SHOWN} más recientes de {total} resultados"),
        (_, super::Lang::En) => format!("The {SHOWN} most recent of {total} results"),
    }
}

fn notice(text: &str) -> Notice {
    Notice { text: text.into(), tone: Tone::Neutral, action: None }
}
