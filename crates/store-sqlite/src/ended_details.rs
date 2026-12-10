//! A command reads the details of the ended tasks it names, and of the tasks those build on, as if
//! they had never left memory; once it is committed, the tasks it left ended let go of them again.
use alondra_domain_model::{Command, DomainError, DomainState};
use alondra_foundation::{InteractionId, TaskId};
use std::collections::BTreeSet;
use std::sync::Arc;

const LONGEST_ID: usize = 160;

fn strings<'a>(value: &'a serde_json::Value, found: &mut Vec<&'a str>) {
    match value {
        serde_json::Value::String(text) if text.len() <= LONGEST_ID && !text.contains(char::is_whitespace) => found.push(text),
        serde_json::Value::Array(items) => items.iter().for_each(|item| strings(item, found)),
        serde_json::Value::Object(fields) => fields.iter().filter(|(name, _)| *name != "kind").for_each(|(_, field)| strings(field, found)),
        _ => {}
    }
}

/// The tasks `command` names: by their id, by a card of theirs, by a pull request or a node of
/// theirs, or by a request whose approved plan one of them holds.
fn named(state: &DomainState, command: &Command) -> Result<BTreeSet<TaskId>, DomainError> {
    let value = serde_json::to_value(command).map_err(|error| DomainError::new("invalid_input", error.to_string()))?;
    let mut found = vec![];
    strings(&value, &mut found);
    let mut tasks = BTreeSet::new();
    let mut unknown = vec![];
    for text in found {
        let task = TaskId::from(text);
        if state.tasks.contains_key(&task) {
            tasks.insert(task);
        } else if let Some(approved) = state.request_plans.get(&alondra_foundation::RequestId::from(text)) {
            tasks.insert(approved.task_id.clone());
        } else if let Some(pr) = state.pull_requests.get(&alondra_foundation::PrId::from(text)) {
            tasks.insert(pr.task_id.clone());
        } else if let Some(card) = state.interactions.get(&InteractionId::from(text)) {
            tasks.extend(match &card.scope {
                alondra_domain_model::Scope::Task { task_id } => Some(task_id.clone()),
                _ => None,
            });
        } else {
            unknown.push(InteractionId::from(text));
        }
    }
    if !unknown.is_empty() {
        let names: BTreeSet<&str> = unknown.iter().map(|card| card.0.as_str()).collect();
        tasks.extend(state.tasks.values().filter(|task| task.agent_id.as_ref().is_some_and(|agent| names.contains(agent.0.as_str()))).map(|task| task.id.clone()));
    }
    tasks.extend(state.ended_details.tasks_of_cards(&unknown)?);
    Ok(tasks)
}

/// `state` with the details of every task `command` may read back in memory, and those tasks.
pub(crate) fn restored_for(state: &Arc<DomainState>, command: &Command) -> Result<(Arc<DomainState>, BTreeSet<TaskId>), DomainError> {
    if !state.ended_details.can_release() {
        return Ok((Arc::clone(state), BTreeSet::new()));
    }
    let tasks = state.related_tasks(&named(state, command)?)?;
    let whole = match state.with_details_of(&tasks)? {
        std::borrow::Cow::Borrowed(_) => Arc::clone(state),
        std::borrow::Cow::Owned(whole) => Arc::new(whole),
    };
    Ok((whole, tasks))
}

/// Lets the ended tasks among those `command` read or changed go of their details again.
pub(crate) fn release_after(base: &DomainState, next: &mut DomainState, read: &BTreeSet<TaskId>) {
    if !next.ended_details.can_release() {
        return;
    }
    let mut touched = read.clone();
    touched.extend(next.tasks.changes_from(&base.tasks).changed.into_iter().cloned());
    next.release_ended_details(Some(&touched));
}
