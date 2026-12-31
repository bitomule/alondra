// implements: finished-work/setbacks
//! What came back or had to be asked in the tasks that ended in a period: the changes the user asked
//! for, the validations sent back and the questions the user answered.
use super::*;
use alondra_domain_model::{Hold, InputValue, RoundState, TaskValidation, ValidationState};

/// An ended task of the period.
struct Ended {
    id: String,
    project: Option<String>,
    at: i64,
}

struct Setback {
    kind: Kind,
    reference: String,
    task: usize,
    at: i64,
    answered_by: Option<&'static str>,
    text: String,
}

const ENDED: &str = "SELECT t.id,p.project,coalesce(a.at,r.created_at) AS ended
  FROM tasks t JOIN requests r ON r.id=t.request_id
  LEFT JOIN task_projects p ON p.task_id=t.id
  LEFT JOIN (SELECT task_id,max(revision) AS revision FROM task_history GROUP BY task_id) h ON h.task_id=t.id
  LEFT JOIN command_audit a ON a.revision=h.revision
  WHERE t.state IN('done','cancelled') AND coalesce(a.at,r.created_at)>=?1 AND coalesce(a.at,r.created_at)<?2
  ORDER BY ended,t.id";

fn changes_asked(card: &Interaction) -> impl Iterator<Item = (usize, &Feedback)> {
    let feedback = match &card.payload {
        InteractionPayload::Delivery { feedback, .. } if card.author != Author::System && card.system_card.is_none() => feedback.as_slice(),
        _ => &[],
    };
    feedback.iter().enumerate().filter(|(_, asked)| by_the_user(asked) && asked.instruction == Instruction::Changes)
}

/// A delivery the user sent back counts also once a later one replaced it.
pub(super) fn asked_to_change(card: &Interaction) -> bool {
    changes_asked(card).next().is_some()
}

fn approved_without_a_word(domain: &Connection, card: &Interaction) -> Result<bool> {
    let InteractionPayload::Question { answer: Some(answer), .. } = &card.payload else { return Ok(false) };
    let written = answer.inputs.values().any(|value| matches!(value, InputValue::Text(text) if !text.trim().is_empty()));
    if answer.option_id != Hold::APPROVE || written || !answer.attachments.is_empty() {
        return Ok(false);
    }
    let held: Option<String> = domain.query_row("SELECT hold FROM interaction_holds WHERE interaction_id=?1", [&card.id.0], |row| row.get(0)).optional()?;
    Ok(held.as_deref() == Some("plan"))
}

fn answered(domain: &Connection, card: &Interaction) -> Result<Option<(u64, String)>> {
    let InteractionPayload::Question { answer: Some(answer), .. } = &card.payload else { return Ok(None) };
    if responder(card, &answer.responder) != "user" || approved_without_a_word(domain, card)? {
        return Ok(None);
    }
    Ok(parts_of(domain, card)?.and_then(|parts| parts.into_iter().find(|part| part.name == "answer")).map(|part| (answer.at_revision, part.text)))
}

fn validation_of(domain: &Connection, task: &str) -> Result<TaskValidation> {
    let stored: Option<String> = domain.query_row("SELECT validation FROM task_validations WHERE task_id=?1", [task], |row| row.get(0)).optional()?;
    Ok(stored.map(|stored| serde_json::from_str(&stored)).transpose()?.unwrap_or_default())
}

/// When the validator recorded the last of a round; a round with nothing recorded has no date.
fn round_time(domain: &Connection, validation: &TaskValidation, round: u32) -> Result<Option<i64>> {
    match validation.records.iter().filter(|record| record.round == round).map(|record| record.revision).max() {
        Some(revision) => time_of(domain, revision),
        None => Ok(None),
    }
}

fn setbacks_of(domain: &Connection, task: &Ended, index: usize) -> Result<Vec<Setback>> {
    let mut found = vec![];
    for (_, card) in load_cards(domain, CardsOf::Task(&task.id))? {
        for (n, asked) in changes_asked(&card) {
            let at = time_of(domain, asked.at_revision)?.unwrap_or(task.at);
            found.push(Setback { kind: Kind::Change, reference: format!("change:{n}:{}", card.id), task: index, at, answered_by: Some("user"), text: asked.body.clone() });
        }
        if let Some((revision, text)) = answered(domain, &card)? {
            let at = time_of(domain, revision)?.unwrap_or(task.at);
            found.push(Setback { kind: Kind::Answer, reference: format!("decision:{}", card.id), task: index, at, answered_by: Some("user"), text });
        }
    }
    let validation = validation_of(domain, &task.id)?;
    for round in validation.rounds.iter().filter(|round| round.state == RoundState::Failed) {
        let at = round_time(domain, &validation, round.number)?.unwrap_or(task.at);
        let text = round.findings.clone().unwrap_or_default();
        found.push(Setback { kind: Kind::Validation, reference: format!("validation:{}:{}", round.number, task.id), task: index, at, answered_by: None, text });
    }
    found.sort_by(|a, b| (a.at, &a.reference).cmp(&(b.at, &b.reference)));
    Ok(found)
}

pub(super) fn opened_validation(domain: &Connection, id: &str, opening: &Opening) -> Result<Option<Opened>> {
    let Some((number, task)) = id.split_once(':') else { return Ok(None) };
    let Ok(number) = number.parse::<u32>() else { return Ok(None) };
    let Some(work) = finished_one(domain, Origin::Task, task)?.filter(|work| within(&opening.reach, work.project.as_deref())) else { return Ok(None) };
    let validation = validation_of(domain, task)?;
    let Some(round) = validation.rounds.iter().find(|round| round.number == number && round.state == RoundState::Failed) else { return Ok(None) };
    let mut parts = vec![part("title", work.title.as_str())];
    if let Some(findings) = &round.findings {
        parts.push(part("findings", findings.as_str()));
    }
    for item in round.items.iter().filter(|item| item.state == ValidationState::Unmet) {
        let reasoning = validation.records.iter().rev()
            .find(|record| record.round == number && record.subject == item.subject && record.kind == item.kind)
            .and_then(|record| record.reasoning.as_deref());
        parts.push(part("check", reasoning.map_or_else(|| item.subject.clone(), |reasoning| format!("{}\n{reasoning}", item.subject))));
    }
    let Some((parts, next)) = page(parts, opening.offset) else { return Ok(None) };
    let at = round_time(domain, &validation, number)?.unwrap_or(work.at);
    let mut source = source(domain, Origin::Task, task, Kind::Validation, &opening.reference, at, None)?;
    source.project = work.project;
    Ok(Some(Opened { source, shortened: false, parts, next }))
}

impl StoredFinishedWork {
    pub(super) fn listed_setbacks(&self, search: &SetbackSearch) -> Result<Setbacks, DomainError> {
        let domain = self.domain().map_err(|error| unavailable(&error))?;
        let window = window::of(&domain, search)?;
        self.page_of_setbacks(&domain, search, window).map_err(|error| unavailable(&error))
    }

    fn page_of_setbacks(&self, domain: &Connection, search: &SetbackSearch, window: window::Window) -> Result<Setbacks> {
        let mut query = domain.prepare(ENDED)?;
        let ended = query.query_map([window.from, window.to], |row| Ok(Ended { id: row.get(0)?, project: row.get(1)?, at: row.get(2)? }))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let tasks: Vec<Ended> = ended.into_iter().filter(|task| within(&search.reach, task.project.as_deref())).collect();
        let mut all = vec![];
        for (index, task) in tasks.iter().enumerate() {
            all.extend(setbacks_of(domain, task, index)?);
        }
        let total = all.len();
        let mut results = vec![];
        for setback in all.into_iter().skip(search.offset).take(search.limit) {
            let task = &tasks[setback.task];
            let mut source = source(domain, Origin::Task, &task.id, setback.kind, &setback.reference, setback.at, setback.answered_by.map(str::to_owned))?;
            source.project = task.project.clone().filter(|project| !project.trim().is_empty());
            results.push(Hit { source, answer: None, fragment: fragment(&setback.text) });
        }
        let reached = search.offset + results.len();
        let reviews = window.reviews.filter(|_| search.offset == 0);
        Ok(Setbacks {
            since: utc(domain, window.from)?,
            until: utc(domain, window.to)?,
            reviews,
            found: Found { total, next: (!results.is_empty() && reached < total).then_some(reached), results },
        })
    }
}
