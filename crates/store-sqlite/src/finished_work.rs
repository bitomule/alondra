// implements: finished-work/search
// implements: finished-work/reading
//! The search of finished work over an index of its own, and the whole text of each result.
use crate::repository::{CardsOf, load_cards};
use alondra_domain_model::{Author, CardKind, DomainError, Feedback, Instruction, Interaction, InteractionPayload, Recipient, UNSETTLED_RESPONDER, answer_said};
use alondra_engine_ports::finished_work::{
    FinishedWork, Found, Hit, Kind, MAX_FRAGMENT_CHARS, MAX_PAGE_BYTES, MAX_QUERY_CHARS, MAX_RESULTS, Named, Opened, Opening, Part, PullRequest, Reach, Search, SetbackSearch, Setbacks, Source,
};
use anyhow::{Context, Result};
use rusqlite::{Connection, OpenFlags, OptionalExtension, params};
use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};

mod index;
mod setbacks;
mod uses;
mod window;
#[cfg(test)]
mod tests;

pub(crate) use uses::SCHEMA as USES;

const INDEX_FILE: &str = "finished-work-index.sqlite";
const MATCH_START: char = '\u{1}';
const MATCH_END: char = '\u{2}';

/// One search at a time brings the index up to date and reads it.
static TURN: Mutex<()> = Mutex::new(());

pub(crate) struct StoredFinishedWork {
    database: PathBuf,
    index: PathBuf,
}

/// The request or ended task its entries come from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Origin {
    Request,
    Task,
}

impl Origin {
    fn name(self) -> &'static str {
        match self {
            Self::Request => "request",
            Self::Task => "task",
        }
    }
}

/// A closed request or an ended task, as the domain database holds it now.
struct Work {
    origin: Origin,
    id: String,
    title: String,
    text: String,
    answer: Option<String>,
    project: Option<String>,
    at: i64,
    stamp: String,
}

/// What one search result stands for.
struct Entry {
    kind: Kind,
    reference: String,
    heading: String,
    body: String,
    at: i64,
    answered_by: Option<&'static str>,
    answer: Option<String>,
}

fn kind_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Request => "request",
        Kind::Task => "task",
        Kind::Delivery => "delivery",
        Kind::Decision => "decision",
        Kind::Change => "change",
        Kind::Validation => "validation",
        Kind::Answer => "answer",
    }
}

fn first_line(text: &str) -> String {
    text.lines().map(str::trim).find(|line| !line.is_empty()).unwrap_or_default().chars().take(160).collect()
}

fn project_key(project: &str) -> String {
    project.trim().to_lowercase()
}

const TASKS: &str = "SELECT t.id,t.title,coalesce(c.reason,''),p.project,coalesce(a.at,r.created_at),
    t.state||'|'||t.revision||'|'||coalesce(h.revision,0)||'|'||coalesce(i.cards,'')||'|'||coalesce(f.changes,0)
  FROM tasks t JOIN requests r ON r.id=t.request_id
  LEFT JOIN task_cancel_reason c ON c.task_id=t.id
  LEFT JOIN task_projects p ON p.task_id=t.id
  LEFT JOIN (SELECT task_id,max(revision) AS revision FROM task_history GROUP BY task_id) h ON h.task_id=t.id
  LEFT JOIN command_audit a ON a.revision=h.revision
  LEFT JOIN (SELECT task_id,count(*)||'|'||max(revision)||'|'||sum(withdrawn)||'|'||sum(answer IS NOT NULL) AS cards FROM interactions WHERE scope_kind='task' GROUP BY task_id) i ON i.task_id=t.id
  LEFT JOIN (SELECT n.task_id,count(*) AS changes FROM delivery_feedback d JOIN interactions n ON n.id=d.interaction_id GROUP BY n.task_id) f ON f.task_id=t.id
  WHERE t.state IN('done','cancelled') AND (?1 IS NULL OR t.id=?1)";

const REQUESTS: &str = "SELECT r.id,r.title,r.body,r.answer,coalesce(l.project,CASE WHEN t.projects=1 AND t.without=0 THEN t.project END),coalesce(a.at,r.created_at),
    r.withdrawn||'|'||coalesce(t.tasks,0)||'|'||coalesce(t.ended,0)||'|'||coalesce(i.cards,'')
  FROM requests r
  LEFT JOIN request_launch l ON l.request_id=r.id
  LEFT JOIN (SELECT k.request_id,count(*) AS tasks,count(DISTINCT lower(trim(p.project))) AS projects,sum(p.project IS NULL) AS without,min(p.project) AS project,max(h.revision) AS ended
    FROM tasks k LEFT JOIN task_projects p ON p.task_id=k.id
    LEFT JOIN (SELECT task_id,max(revision) AS revision FROM task_history GROUP BY task_id) h ON h.task_id=k.id GROUP BY k.request_id) t ON t.request_id=r.id
  LEFT JOIN command_audit a ON a.revision=t.ended
  LEFT JOIN (SELECT request_id,count(*)||'|'||max(revision)||'|'||sum(withdrawn)||'|'||sum(answer IS NOT NULL) AS cards FROM interactions WHERE scope_kind='orchestrator' AND request_id IS NOT NULL GROUP BY request_id) i ON i.request_id=r.id
  WHERE r.closed=1 AND r.id NOT IN(SELECT request_id FROM maintenance_requests) AND (?1 IS NULL OR r.id=?1)";

/// Hands `each` every finished piece of work of `origin`, or the one with `id`, one at a time.
fn finished(domain: &Connection, origin: Origin, id: Option<&str>, each: &mut dyn FnMut(Work) -> Result<()>) -> Result<()> {
    let mut query = domain.prepare(match origin { Origin::Task => TASKS, Origin::Request => REQUESTS })?;
    let mut rows = query.query([id])?;
    while let Some(row) = rows.next()? {
        let mut work = match origin {
            Origin::Task => Work { origin, id: row.get(0)?, title: row.get(1)?, text: row.get(2)?, answer: None, project: row.get(3)?, at: row.get(4)?, stamp: row.get(5)? },
            Origin::Request => {
                let text: String = row.get(2)?;
                let title = row.get::<_, Option<String>>(1)?.unwrap_or_else(|| first_line(&text));
                Work { origin, id: row.get(0)?, title, text, answer: row.get(3)?, project: row.get(4)?, at: row.get(5)?, stamp: row.get(6)? }
            }
        };
        work.project = work.project.filter(|project| !project.trim().is_empty());
        each(work)?;
    }
    Ok(())
}

fn finished_one(domain: &Connection, origin: Origin, id: &str) -> Result<Option<Work>> {
    let mut found = None;
    finished(domain, origin, Some(id), &mut |work| {
        found = Some(work);
        Ok(())
    })?;
    Ok(found)
}

fn cards(domain: &Connection, work: &Work) -> Result<Vec<Interaction>> {
    let of = match work.origin {
        Origin::Task => CardsOf::Task(&work.id),
        Origin::Request => CardsOf::Request(&work.id),
    };
    Ok(load_cards(domain, of)?.into_iter().map(|(_, card)| card).collect())
}

fn time_of(domain: &Connection, revision: u64) -> Result<Option<i64>> {
    Ok(domain.query_row("SELECT at FROM command_audit WHERE revision=?1", [revision as i64], |row| row.get(0)).optional()?)
}

fn utc(domain: &Connection, at: i64) -> Result<String> {
    Ok(domain.query_row("SELECT strftime('%Y-%m-%dT%H:%M:%SZ',?1,'unixepoch')", [at.div_euclid(1000)], |row| row.get(0))?)
}

fn heading(card: &Interaction) -> String {
    card.card.title.clone().unwrap_or_else(|| card.card.need.clone())
}

fn responder(card: &Interaction, responder: &str) -> &'static str {
    match card.recipient {
        _ if responder == UNSETTLED_RESPONDER => "alondra",
        Recipient::User => "user",
        Recipient::Orchestrator => "orchestrator",
        Recipient::Agent { .. } => "agent",
    }
}

fn by_the_user(feedback: &Feedback) -> bool {
    feedback.user_id != Feedback::ALONDRA && feedback.merge_failure.is_none() && feedback.instruction != Instruction::Conflicts
}

fn part(name: &str, text: impl Into<String>) -> Part {
    Part { name: name.into(), text: text.into(), by: None, date: None }
}

/// What a card asked or delivered, in the order it reads; none for one that is no finished work.
fn parts_of(domain: &Connection, card: &Interaction) -> Result<Option<Vec<Part>>> {
    if card.withdrawn || card.author == Author::System || card.system_card.is_some() || card.card.kind == CardKind::Authorize {
        return Ok(None);
    }
    let mut parts = vec![part("title", heading(card))];
    let mut add = |name: &str, text: &str| {
        if !text.trim().is_empty() {
            parts.push(part(name, text));
        }
    };
    if card.card.title.is_some() {
        add("need", &card.card.need);
    }
    add("why", &card.card.why);
    let content = card.shown_content();
    add("body", content.as_ref().map_or(card.body.as_str(), |content| content.body.as_str()));
    add("plan", card.card.plan.as_deref().unwrap_or_default());
    add("verify", card.card.verify.as_deref().unwrap_or_default());
    match &card.payload {
        InteractionPayload::Information { .. }
        | InteractionPayload::Question { answer: None, .. }
        | InteractionPayload::ActionRequest { answer: None, .. } => return Ok(None),
        InteractionPayload::Question { options, answer: Some(answer) } | InteractionPayload::ActionRequest { options, answer: Some(answer) } => {
            for option in options {
                let text = option.description.as_deref().map_or_else(|| option.label.clone(), |description| format!("{}\n{description}", option.label));
                add("option", &text);
            }
            let mut said = answer_said(card).unwrap_or_default();
            if let Some(note) = answer.decision.as_ref().and_then(|decision| decision.note()).filter(|note| !said.contains(note)) {
                said = format!("{said} {note}");
            }
            let date = time_of(domain, answer.at_revision)?.map(|at| utc(domain, at)).transpose()?;
            parts.push(Part { name: "answer".into(), text: said.trim().to_owned(), by: Some(responder(card, &answer.responder).into()), date });
        }
        InteractionPayload::Delivery { targets, feedback, .. } => {
            for target in targets {
                if let alondra_domain_model::DeliveryTarget::Text { text, .. } = target {
                    add("text", text);
                }
            }
            for asked in feedback.iter().filter(|feedback| by_the_user(feedback)) {
                let date = time_of(domain, asked.at_revision)?.map(|at| utc(domain, at)).transpose()?;
                parts.push(Part { name: "change".into(), text: asked.body.clone(), by: Some("user".into()), date });
            }
        }
    }
    Ok(Some(parts))
}

fn entries_of(domain: &Connection, work: &Work, card: &Interaction) -> Result<Vec<Entry>> {
    let Some(parts) = parts_of(domain, card)? else { return Ok(vec![]) };
    let body = parts.iter().filter(|part| !matches!(part.name.as_str(), "title" | "change")).map(|part| part.text.as_str()).collect::<Vec<_>>().join("\n");
    let at = |revision| Ok::<_, anyhow::Error>(time_of(domain, revision)?.unwrap_or(work.at));
    let entry = |kind: Kind, revision, answered_by, answer| {
        Ok::<_, anyhow::Error>(Entry { kind, reference: format!("{}:{}", kind_name(kind), card.id), heading: heading(card), body, at: at(revision)?, answered_by, answer })
    };
    Ok(match &card.payload {
        InteractionPayload::Question { answer: Some(answer), .. } | InteractionPayload::ActionRequest { answer: Some(answer), .. } => {
            let said = parts.iter().find(|part| part.name == "answer").map(|part| part.text.clone());
            vec![entry(Kind::Decision, answer.at_revision, Some(responder(card, &answer.responder)), said)?]
        }
        InteractionPayload::Delivery { feedback, .. } => {
            let mut entries = vec![entry(Kind::Delivery, card.order, None, None)?];
            for (n, asked) in feedback.iter().enumerate().filter(|(_, feedback)| by_the_user(feedback)) {
                entries.push(Entry {
                    kind: Kind::Decision, reference: format!("change:{n}:{}", card.id), heading: String::new(), body: asked.body.clone(),
                    at: at(asked.at_revision)?, answered_by: Some("user"), answer: Some(asked.body.clone()),
                });
            }
            entries
        }
        _ => vec![],
    })
}

/// Every entry of a finished piece of work: its own and those of its cards.
fn entries(domain: &Connection, work: &Work) -> Result<Vec<Entry>> {
    let (kind, body) = match work.origin {
        Origin::Task => (Kind::Task, work.text.clone()),
        Origin::Request => (Kind::Request, format!("{}\n{}", work.text, work.answer.as_deref().unwrap_or_default())),
    };
    let mut entries = vec![Entry { kind, reference: format!("{}:{}", kind_name(kind), work.id), heading: work.title.clone(), body, at: work.at, answered_by: None, answer: None }];
    for card in cards(domain, work)? {
        entries.extend(entries_of(domain, work, &card)?);
    }
    Ok(entries)
}

fn named_request(domain: &Connection, id: &str) -> Result<(Named, String)> {
    let (title, body, withdrawn, folded): (Option<String>, String, bool, bool) = domain.query_row(
        "SELECT title,body,withdrawn,EXISTS(SELECT 1 FROM request_folds WHERE request_id=?1) FROM requests WHERE id=?1",
        [id], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)))?;
    let ended = if withdrawn { "withdrawn" } else if folded { "folded" } else { "closed" };
    Ok((Named { id: id.into(), title: title.unwrap_or_else(|| first_line(&body)) }, ended.into()))
}

/// The pull requests a task holds now, following the records that joined another.
fn pull_requests(domain: &Connection, origin: Origin, id: &str) -> Result<Vec<PullRequest>> {
    let tasks = match origin {
        Origin::Task => "SELECT ?1",
        Origin::Request => "SELECT id FROM tasks WHERE request_id=?1",
    };
    let mut query = domain.prepare(&format!(
        "WITH RECURSIVE chain(id,depth) AS(
           SELECT pr_id,0 FROM pull_request_tasks WHERE task_id IN({tasks})
           UNION SELECT p.superseded_by,chain.depth+1 FROM chain JOIN pull_requests p ON p.id=chain.id WHERE p.superseded_by IS NOT NULL AND chain.depth<64)
         SELECT DISTINCT p.repository||'#'||p.number,p.state FROM chain JOIN pull_requests p ON p.id=chain.id WHERE p.tracking<>'superseded' ORDER BY p.repository,p.number"))?;
    Ok(query.query_map([id], |row| Ok(PullRequest { name: row.get(0)?, state: row.get(1)? }))?.collect::<rusqlite::Result<_>>()?)
}

fn source(domain: &Connection, origin: Origin, id: &str, kind: Kind, reference: &str, at: i64, answered_by: Option<String>) -> Result<Source> {
    let (task, request, ended) = match origin {
        Origin::Task => {
            let (title, state, request): (String, String, String) = domain.query_row("SELECT title,state,request_id FROM tasks WHERE id=?1", [id], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
            (Some(Named { id: id.into(), title }), named_request(domain, &request)?.0, state)
        }
        Origin::Request => {
            let (request, ended) = named_request(domain, id)?;
            (None, request, ended)
        }
    };
    Ok(Source { reference: reference.into(), kind, date: utc(domain, at)?, ended, project: None, task, request, pull_requests: pull_requests(domain, origin, id)?, answered_by })
}

fn cut(text: &str, chars: usize) -> String {
    match text.char_indices().nth(chars) {
        None => text.to_owned(),
        Some(_) => format!("{}…", text.chars().take(chars - 1).collect::<String>()),
    }
}

/// The text around the first match, on one line and at most `MAX_FRAGMENT_CHARS` long.
fn fragment(marked: &str) -> String {
    let line = marked.split_whitespace().collect::<Vec<_>>().join(" ");
    let before: Vec<char> = line.chars().take_while(|c| *c != MATCH_START).collect();
    let plain: Vec<char> = line.chars().filter(|c| !matches!(*c, MATCH_START | MATCH_END)).collect();
    if plain.len() <= MAX_FRAGMENT_CHARS {
        return plain.into_iter().collect();
    }
    let room = MAX_FRAGMENT_CHARS - 2;
    let found = if before.len() < plain.len() { before.len() } else { 0 };
    let start = found.saturating_sub(room / 3).min(plain.len() - room);
    let end = start + room;
    format!("{}{}{}", if start > 0 { "…" } else { "" }, plain[start..end].iter().collect::<String>(), if end < plain.len() { "…" } else { "" })
}

/// Each word as a prefix that a result has to hold; the index reads signs inside it as spaces.
fn expression(words: &str) -> Option<String> {
    let words: Vec<String> = words.split_whitespace().map(|word| word.replace(['"', '\0'], " ")).filter(|word| word.chars().any(char::is_alphanumeric))
        .map(|word| format!("\"{}\"*", word.trim())).collect();
    (!words.is_empty()).then(|| words.join(" AND "))
}

fn invalid(message: &str) -> DomainError {
    DomainError::new("invalid_input", message)
}

fn not_found() -> DomainError {
    DomainError::new("not_found", "No finished work has this reference")
}

fn unavailable(error: &anyhow::Error) -> DomainError {
    DomainError::new("search_unavailable", format!("Finished work cannot be searched now: {error:#}"))
}

fn within(reach: &Reach, project: Option<&str>) -> bool {
    match reach {
        Reach::Everything => true,
        Reach::Project(own) => project.is_some_and(|project| project_key(project) == project_key(own)),
    }
}

/// The bytes of `parts` from `offset` on that fit in a page, and where the next one starts.
fn page(parts: Vec<Part>, offset: usize) -> Option<(Vec<Part>, Option<usize>)> {
    let total: usize = parts.iter().map(|part| part.text.len()).sum();
    if offset > 0 && offset >= total {
        return None;
    }
    let (mut at, mut room, mut shown) = (0, MAX_PAGE_BYTES, vec![]);
    let mut reached = offset;
    for part in parts {
        let (start, length) = (at, part.text.len());
        at += length;
        if at <= offset {
            continue;
        }
        let from = offset.saturating_sub(start);
        let mut to = (from + room).min(length);
        if !part.text.is_char_boundary(from) {
            return None;
        }
        while !part.text.is_char_boundary(to) {
            to -= 1;
        }
        if to > from {
            shown.push(Part { text: part.text[from..to].to_owned(), ..part });
            room -= to - from;
            reached = start + to;
        }
        if to < length || room == 0 {
            break;
        }
    }
    Some((shown, (reached < total).then_some(reached)))
}

impl StoredFinishedWork {
    /// The finished work of the database `connection` is open on; none for one only in memory.
    pub(crate) fn of(connection: &Connection) -> Option<Self> {
        let database = PathBuf::from(connection.path().filter(|path| !path.is_empty())?);
        let index = database.with_file_name(INDEX_FILE);
        Some(Self { database, index })
    }

    fn domain(&self) -> Result<Connection> {
        let connection = Connection::open_with_flags(&self.database, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NOFOLLOW)?;
        connection.busy_timeout(std::time::Duration::from_secs(5))?;
        connection.execute_batch("BEGIN")?;
        Ok(connection)
    }

    fn found(&self, search: &Search, expression: &str) -> Result<Found> {
        let _turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
        let domain = self.domain()?;
        index::reading(&self.index, &domain, |index| {
            let project = match &search.reach {
                Reach::Everything => None,
                Reach::Project(project) => Some(project_key(project)),
            };
            let total: i64 = index.query_row(
                "SELECT count(*) FROM words JOIN entries e ON e.id=words.rowid WHERE words MATCH ?1 AND (?2 IS NULL OR e.project_key=?2)", params![expression, project], |row| row.get(0))?;
            let mut query = index.prepare(
                "SELECT e.id,e.origin,e.work,e.kind,e.reference,e.at,e.answered_by,e.answer,e.project FROM words JOIN entries e ON e.id=words.rowid
                 WHERE words MATCH ?1 AND (?2 IS NULL OR e.project_key=?2)
                 ORDER BY e.id IN(SELECT rowid FROM words WHERE words MATCH ?3) DESC,e.at DESC,e.id LIMIT ?4 OFFSET ?5")?;
            let mut rows = query.query(params![expression, project, format!("{{heading}} : ({expression})"), search.limit as i64, search.offset as i64])?;
            let mut results = vec![];
            while let Some(row) = rows.next()? {
                let id: i64 = row.get(0)?;
                let origin = if row.get::<_, String>(1)? == Origin::Task.name() { Origin::Task } else { Origin::Request };
                let kind: Kind = serde_json::from_value(serde_json::Value::String(row.get(3)?))?;
                let marked: String = index.query_row(
                    "SELECT snippet(words,-1,char(1),char(2),'…',48) FROM words WHERE words MATCH ?1 AND rowid=?2", params![expression, id], |row| row.get(0))?;
                let mut source = source(&domain, origin, &row.get::<_, String>(2)?, kind, &row.get::<_, String>(4)?, row.get(5)?, row.get(6)?)?;
                source.project = row.get(8)?;
                results.push(Hit { source, answer: row.get::<_, Option<String>>(7)?.map(|answer| cut(&answer, MAX_FRAGMENT_CHARS)), fragment: fragment(&marked) });
            }
            let (total, reached) = (total as usize, search.offset + results.len());
            Ok(Found { total, next: (!results.is_empty() && reached < total).then_some(reached), results })
        })
    }

    fn opened(&self, opening: &Opening) -> Result<Option<Opened>> {
        let domain = self.domain()?;
        let Some((name, id)) = opening.reference.split_once(':') else { return Ok(None) };
        if name == "validation" {
            return setbacks::opened_validation(&domain, id, opening);
        }
        let (kind, id) = match name {
            "request" => (Kind::Request, id),
            "task" => (Kind::Task, id),
            "delivery" => (Kind::Delivery, id),
            "decision" => (Kind::Decision, id),
            "change" => match id.split_once(':') {
                Some((_, card)) => (Kind::Delivery, card),
                None => return Ok(None),
            },
            _ => return Ok(None),
        };
        let owner = match kind {
            Kind::Request => Some((Origin::Request, id.to_owned())),
            Kind::Task => Some((Origin::Task, id.to_owned())),
            Kind::Delivery | Kind::Decision | Kind::Change | Kind::Validation | Kind::Answer => domain.query_row("SELECT task_id,request_id FROM interactions WHERE id=?1", [id], |row| Ok((row.get::<_, Option<String>>(0)?, row.get::<_, Option<String>>(1)?)))
                .optional()?.and_then(|(task, request)| task.map(|task| (Origin::Task, task)).or(request.map(|request| (Origin::Request, request)))),
        };
        let Some((origin, owner)) = owner else { return Ok(None) };
        let Some(work) = finished_one(&domain, origin, &owner)?.filter(|work| within(&opening.reach, work.project.as_deref())) else { return Ok(None) };
        let mut all = cards(&domain, &work)?;
        if name == "change" {
            all.iter_mut().filter(|card| card.id.0 == id && setbacks::asked_to_change(card)).for_each(|card| card.withdrawn = false);
        }
        let (parts, at, answered_by, shortened) = match kind {
            Kind::Request | Kind::Task => (self.parts_of_work(&domain, &work, &all)?, work.at, None, false),
            Kind::Delivery | Kind::Decision | Kind::Change | Kind::Validation | Kind::Answer => {
                let Some(card) = all.iter().find(|card| card.id.0 == id) else { return Ok(None) };
                let reference = format!("{}:{id}", kind_name(kind));
                let Some(entry) = entries_of(&domain, &work, card)?.into_iter().find(|entry| entry.reference == reference) else { return Ok(None) };
                (parts_of(&domain, card)?.unwrap_or_default(), entry.at, entry.answered_by.map(str::to_owned), card.shortened)
            }
        };
        let Some((parts, next)) = page(parts, opening.offset) else { return Ok(None) };
        let mut source = source(&domain, origin, &work.id, kind, &opening.reference, at, answered_by)?;
        source.project = work.project;
        Ok(Some(Opened { source, shortened, parts, next }))
    }

    fn parts_of_work(&self, domain: &Connection, work: &Work, cards: &[Interaction]) -> Result<Vec<Part>> {
        let mut parts = vec![part("title", work.title.as_str())];
        if !work.text.is_empty() {
            parts.push(part(match work.origin { Origin::Task => "reason", Origin::Request => "body" }, work.text.as_str()));
        }
        if let Some(answer) = &work.answer {
            parts.push(part("answer", answer.as_str()));
        }
        if work.origin == Origin::Request {
            let mut query = domain.prepare("SELECT id,title,state FROM tasks WHERE request_id=?1 ORDER BY rowid")?;
            let lines = query.query_map([&work.id], |row| Ok(format!("{} · {} · {}", row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get::<_, String>(2)?)))?;
            for line in lines {
                parts.push(part("task", line?));
            }
        }
        for card in cards {
            for entry in entries_of(domain, work, card)?.into_iter().filter(|entry| !entry.heading.is_empty()) {
                parts.push(part(kind_name(entry.kind), format!("{} · {}", entry.reference, entry.heading)));
            }
        }
        Ok(parts)
    }
}

impl FinishedWork for StoredFinishedWork {
    fn search(&self, search: &Search) -> Result<Found, DomainError> {
        if search.words.chars().count() > MAX_QUERY_CHARS {
            return Err(invalid("Search with at most 200 characters"));
        }
        let expression = expression(&search.words).ok_or_else(|| invalid("Write at least one word to search"))?;
        if !(1..=MAX_RESULTS).contains(&search.limit) {
            return Err(invalid("Ask for 1 to 20 results"));
        }
        self.found(search, &expression).map_err(|error| unavailable(&error))
    }

    fn setbacks(&self, search: &SetbackSearch) -> Result<Setbacks, DomainError> {
        if !(1..=MAX_RESULTS).contains(&search.limit) {
            return Err(invalid("Ask for 1 to 20 results"));
        }
        self.listed_setbacks(search)
    }

    fn open(&self, opening: &Opening) -> Result<Opened, DomainError> {
        self.opened(opening).context("reading the result").map_err(|error| unavailable(&error))?.ok_or_else(not_found)
    }
}
