use super::{
    task_state::{self, Block, StateLabel},
    BuildError, Confirm, Fact, FactKind, Facts, Icon, Item, Markdown, Notice, RenderContext,
    Style, Tone, Trailing, View, action_id::Verb, common, text::{t, t as tr, tf},
};
use alondra_domain_model::{DomainState, NodeEnd, Request, RequestId, Tally, Task, TaskId, TaskState};
use std::collections::{BTreeMap, BTreeSet};

/// A task's own screen says its state with the fact that explains it, unless what it does now has its own lines.
fn detail_state(task: &Task, context: &RenderContext<'_>) -> String {
    let presentation = task_state::present(task, context);
    match (presentation.fact(), presentation.block()) {
        (Some(fact), Block::ForYou | Block::Waiting) => format!("{} · {fact}", presentation.state()),
        (Some(fact), _) if presentation.fact_in_state() => format!("{} · {fact}", presentation.state()),
        _ => presentation.state().to_owned(),
    }
}

fn effort_label(effort: &str, lang: super::Lang) -> String {
    common::effort_label(effort, lang).unwrap_or(effort).into()
}

fn relaunch_action(task: &Task, context: &RenderContext<'_>) -> Option<super::Action> {
    if !common::node_closed(task, context) {
        return None;
    }
    let label = t!(context.lang, "Relaunch", "Relanzar");
    let mut action = common::action(Verb::Relaunch, &task.id.0, task.revision, label, Style::Primary)?;
    action.key = (context.client == super::Client::Tui).then(|| "l".into());
    Some(action)
}

/// The open tasks a live node is working on now, each with that node.
pub(super) fn in_progress<'a>(context: &'a RenderContext<'_>) -> impl Iterator<Item = (&'a Task, &'a alondra_domain_model::Agent)> {
    context.domain.agents.values()
        .filter(|agent| super::task_node::on_open_task(agent, context))
        .filter_map(|agent| common::current_task(context, &agent.id)
            .filter(|task| !task.archived && !task.state.terminal())
            .or_else(|| super::task_node::node_tasks(&agent.id, context).find(|task| !task.state.terminal()))
            .map(|task| (task, agent)))
}

/// How long an open task has been in its state, which each client counts from the start the row carries; how long an
/// ended one took.
pub(super) fn state_mark(task: &Task, presentation: &task_state::Presentation, context: &RenderContext<'_>) -> Option<super::Label> {
    if task.state.terminal() {
        return common::elapsed_mark(task, false, context);
    }
    let since = presentation.since()?.to_owned();
    let at = since.get(11..16).unwrap_or_default();
    Some(super::Label {
        text: tf!(context.lang, "since {at}", "desde las {at}"),
        tone: Tone::Neutral,
        elapsed: Some(super::Elapsed { since, until: None }),
    })
}

pub(super) fn task_row(task: &Task, context: &RenderContext<'_>) -> super::Row {
    presented_row(task, &task_state::present(task, context), context)
}

/// One task as the list draws it: its state in colour, its title, and one fact with since when it holds. The iPhone
/// reads the fact from the row's `activity` line, the Mac beside the state, the TUI under the title.
pub(super) fn presented_row(task: &Task, presentation: &task_state::Presentation, context: &RenderContext<'_>) -> super::Row {
    let mut row = common::row(&task.id.0, &format!("task:{}", task.id), presentation.icon(), task.title.clone(),
        Some(presentation.state().to_owned()));
    row.struck = presentation.label() == StateLabel::Cancelled;
    row.badges.push(super::Label { text: presentation.state().to_owned(), tone: presentation.tone(), elapsed: None });
    row.badges.extend(common::scheduled_mark(task, context));
    row.badges.extend(task.project.as_ref().map(|project| super::Label { text: project.clone(), tone: Tone::Neutral, elapsed: None }));
    row.badges.extend(state_mark(task, presentation, context));
    row.worktrees = live_worktrees(task);
    row.actions.extend(relaunch_action(task, context));
    row.actions.extend(super::pacing::task_actions(task, context));
    match context.client {
        super::Client::Tui => {
            row.subtitle = presentation.reason().map(str::to_owned);
            return row;
        }
        super::Client::Ios => {
            if let Some(reason) = presentation.reason() {
                let mut line = common::row("activity", "node", Icon::Notice, reason.to_owned(), None);
                line.link = None;
                row.children.push(line);
            }
        }
        _ => {
            row.subtitle = presentation.reason().map(str::to_owned);
            let count = waiting_count(task, context);
            row.trailing = (count > 0).then(|| Trailing::Text {
                text: match count {
                    1 => t!(context.lang, "1 question", "1 pregunta").into(),
                    _ => tf!(context.lang, "{count} questions", "{count} preguntas"),
                },
            });
            return row;
        }
    }
    row.trailing = Some(Trailing::Count {
        value: waiting_count(task, context) as u32,
    });
    row
}

fn live_worktrees(task: &Task) -> Vec<String> {
    if task.state.terminal() {
        return vec![];
    }
    task.open_worktrees().map(|(path, _)| path.clone()).collect()
}

fn waiting_count(task: &Task, context: &RenderContext<'_>) -> usize {
    context.reading(&task.id).map_or(0, |read| read.waiting.len())
}

/// A request's tasks, by id.
fn tasks_of<'a>(request: &RequestId, context: &RenderContext<'a>) -> Vec<&'a Task> {
    context.index.tasks_of_request(request).iter().filter_map(|id| context.domain.tasks.get(id)).collect()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Bucket {
    Active,
    Finished,
    Cleared,
}

fn bucket(request: &Request, tasks: &[&Task]) -> Bucket {
    if tasks.iter().any(|task| !task.state.terminal()) {
        Bucket::Active
    } else if request.cleared || (!tasks.is_empty() && tasks.iter().all(|task| task.archived)) {
        Bucket::Cleared
    } else if request.closed || !tasks.is_empty() {
        Bucket::Finished
    } else {
        Bucket::Active
    }
}

/// Where one task is listed. A task that has not ended is always in the active list, whatever its request
/// says or whether it still has one: the list is total over open work. Ended tasks go with their whole request
/// when it is completed, otherwise they fold away at the bottom, and a cleared one is in no list.
fn task_bucket(task: &Task, request: Option<Bucket>) -> Bucket {
    if !task.state.terminal() {
        Bucket::Active
    } else if task.archived || request == Some(Bucket::Cleared) {
        Bucket::Cleared
    } else {
        Bucket::Finished
    }
}

fn bucket_of(task: &Task, buckets: &BTreeMap<&RequestId, Bucket>) -> Bucket {
    task_bucket(task, buckets.get(&task.request_id).copied())
}

/// A message to the orchestrator is listed only once it made tasks: until then, and if it never does, it is
/// in no section. A request answered without tasks is in none either: its card in the inbox holds the answer.
/// A task whose request is missing still gets one, so its bucket never depends on a lookup that can fail.
fn request_buckets(domain: &DomainState) -> BTreeMap<&RequestId, Bucket> {
    let mut tasks: BTreeMap<&RequestId, Vec<&Task>> = BTreeMap::new();
    for task in domain.tasks.values() {
        tasks.entry(&task.request_id).or_default().push(task);
    }
    let mut buckets: BTreeMap<&RequestId, Bucket> = domain.requests.values()
        .filter_map(|request| {
            let own = tasks.get(&request.id).map_or(&[][..], Vec::as_slice);
            (!own.is_empty() || !(request.message || request.answered())).then(|| (&request.id, bucket(request, own)))
        })
        .collect();
    for (id, own) in &tasks {
        if !domain.requests.contains_key(*id) {
            buckets.insert(id, if own.iter().any(|task| !task.state.terminal()) { Bucket::Active } else { Bucket::Finished });
        }
    }
    buckets
}

const TITLE_LIMIT: usize = 60;

/// What the user wrote, short enough to read as a title: its first sentence, cut at a word.
pub(super) fn summary(body: &str) -> String {
    let line = body.lines().map(str::trim).find(|line| !line.is_empty()).unwrap_or_default();
    let sentence = line.char_indices()
        .find(|(at, c)| matches!(c, '.' | '?' | '!') && line[at + c.len_utf8()..].starts_with(' '))
        .map_or(line, |(at, c)| &line[..at + c.len_utf8()]);
    let sentence = sentence.trim_end_matches('.');
    if sentence.chars().count() <= TITLE_LIMIT {
        return sentence.to_owned();
    }
    let cut: String = sentence.chars().take(TITLE_LIMIT).collect();
    let words = cut.rsplit_once(' ').map_or(cut.as_str(), |(head, _)| head);
    format!("{}…", words.trim_end_matches([',', ';', ':', ' ']))
}

/// How the Tasks list places Tasks: under the Task they follow in their own Request, or, when that Task belongs
/// to another Request still in the active list, under it there.
struct Forest<'a> {
    domain: &'a DomainState,
    by_request: BTreeMap<&'a RequestId, Vec<&'a Task>>,
    same_parent: BTreeMap<&'a TaskId, &'a Task>,
    nested_under: BTreeMap<&'a TaskId, &'a Task>,
    dependents: BTreeMap<&'a TaskId, Vec<&'a Task>>,
    /// Requests still under way whose ended tasks this section lists apart from the rest.
    split: BTreeSet<&'a RequestId>,
}

impl<'a> Forest<'a> {
    /// The tasks one section lists, each request's tree made only of its tasks in that section.
    fn new(domain: &'a DomainState, section: Bucket, buckets: &BTreeMap<&'a RequestId, Bucket>) -> Self {
        let mut by_request: BTreeMap<&RequestId, Vec<&Task>> = BTreeMap::new();
        for task in domain.tasks.values()
            .filter(|task| bucket_of(task, buckets) == section)
        {
            by_request.entry(&task.request_id).or_default().push(task);
        }
        let listed: BTreeSet<&TaskId> = by_request.values().flatten().map(|task| &task.id).collect();
        let active: BTreeSet<&RequestId> = buckets.iter()
            .filter(|(_, whole)| section == Bucket::Active && **whole == Bucket::Active)
            .map(|(id, _)| *id)
            .collect();
        let mut same_parent = BTreeMap::new();
        let mut nested_under = BTreeMap::new();
        let mut dependents: BTreeMap<&TaskId, Vec<&Task>> = BTreeMap::new();
        for tasks in by_request.values() {
            for task in tasks {
                let parent = task.dependencies.iter().filter(|id| **id != task.id)
                    .filter_map(|id| tasks.iter().position(|candidate| candidate.id == *id).map(|position| (position, tasks[position])))
                    .max_by_key(|(position, _)| *position)
                    .map(|(_, parent)| parent);
                if let Some(parent) = parent {
                    same_parent.insert(&task.id, parent);
                    continue;
                }
                if !active.contains(&task.request_id) { continue; }
                let across = task.dependencies.iter().filter_map(|id| domain.tasks.get(id))
                    .find(|dependency| dependency.request_id != task.request_id
                        && active.contains(&dependency.request_id)
                        && listed.contains(&dependency.id)
                        && !Self::reaches(domain, dependency, &task.id));
                if let Some(parent) = across {
                    nested_under.insert(&task.id, parent);
                    dependents.entry(&parent.id).or_default().push(task);
                }
            }
        }
        let split = by_request.keys().copied()
            .filter(|id| section != Bucket::Active && buckets.get(id) == Some(&Bucket::Active))
            .collect();
        Self { domain, by_request, same_parent, nested_under, dependents, split }
    }

    fn reaches(domain: &DomainState, from: &Task, target: &TaskId) -> bool {
        let mut seen = BTreeSet::new();
        let mut stack = vec![from];
        while let Some(task) = stack.pop() {
            if !seen.insert(&task.id) { continue; }
            if task.dependencies.contains(target) { return true; }
            stack.extend(task.dependencies.iter().filter_map(|id| domain.tasks.get(id)));
        }
        false
    }

    fn tasks_of(&self, request: &RequestId) -> &[&'a Task] {
        self.by_request.get(request).map_or(&[], Vec::as_slice)
    }

    fn is_away(&self, task: &Task) -> bool {
        let mut current = task;
        for _ in 0..=self.same_parent.len() {
            if self.nested_under.contains_key(&current.id) { return true; }
            match self.same_parent.get(&current.id) {
                Some(parent) => current = parent,
                None => return false,
            }
        }
        false
    }

    fn other_requests_dependencies(&self, task: &Task) -> Vec<&'a Task> {
        task.dependencies.iter().filter_map(|id| self.domain.tasks.get(id))
            .filter(|dependency| dependency.request_id != task.request_id)
            .collect()
    }

    fn request_title(&self, request_id: &RequestId) -> Option<String> {
        let request = self.domain.requests.get(request_id)?;
        request.title.clone().or_else(|| match self.tasks_of(request_id) {
            [task] => Some(task.title.clone()),
            _ => None,
        })
    }
}

fn request_row(request: &Request, forest: &Forest<'_>, context: &RenderContext<'_>) -> super::Row {
    let tasks = forest.tasks_of(&request.id);
    let title = forest.request_title(&request.id).unwrap_or_else(|| summary(&request.body));
    let split = forest.split.contains(&request.id);
    let headline = (!split).then(|| request_state(request, tasks, context));
    let id = if split { format!("{}:ended", request.id) } else { request.id.0.clone() };
    let mut row = common::row(&id, &format!("request:{}", request.id), Icon::Mission, title, headline.map(Into::into));
    row.trailing = context
        .live
        .request_times
        .get(&request.id.0)
        .map(|at| Trailing::Time {
            at: at.clone(),
            format: super::TimeFormat::Relative,
        });
    if let Some(project) = context.index.request_project(&request.id) {
        row.badges.push(super::Label { text: project.into(), tone: Tone::Neutral, elapsed: None });
    }
    match tasks {
        [task] => row.link = Some(super::Link::View { key: format!("task:{}", task.id) }),
        [] if context.client == super::Client::Tui => {}
        _ => row.link = None,
    }
    let mut children = task_tree(tasks, forest, context);
    if context.client != super::Client::Ios && !split {
        match tasks {
            [task] => {
                let presented = task_state::present(task, context);
                row.icon = presented.icon();
                row.struck = presented.label() == StateLabel::Cancelled;
                row.subtitle = presented.reason().map(str::to_owned);
                row.badges.insert(0, super::Label { text: presented.state().to_owned(), tone: presented.tone(), elapsed: None });
                row.badges.extend(common::scheduled_mark(task, context));
                row.badges.extend(state_mark(task, &presented, context));
                row.actions.extend(relaunch_action(task, context));
                row.actions.extend(super::pacing::task_actions(task, context));
                row.children = match children.as_mut_slice() {
                    [only] if only.id == task.id.0 => std::mem::take(&mut only.children),
                    _ => children,
                };
                return row;
            }
            [] => {}
            _ if context.client == super::Client::Tui => {
                row.subtitle = None;
                row.folded = true;
                if let Some(text) = endings(&tasks_of(&request.id, context), context.lang) {
                    row.badges.insert(0, super::Label { text, tone: Tone::Neutral, elapsed: None });
                }
            }
            _ => {}
        }
    }
    row.children = children;
    row
}

/// How a group's tasks ended, «2 done · 6 cancelled», without the endings no task had.
fn endings(tasks: &[&Task], lang: super::Lang) -> Option<String> {
    let count = |state: TaskState| tasks.iter().filter(|task| task.state == state).count();
    let (done, cancelled) = (count(TaskState::Done), count(TaskState::Cancelled));
    let mut parts = Vec::new();
    if done > 0 {
        parts.push(match done {
            1 => t!(lang, "1 done", "1 hecha").to_owned(),
            _ => tf!(lang, "{done} done", "{done} hechas"),
        });
    }
    if cancelled > 0 {
        parts.push(match cancelled {
            1 => t!(lang, "1 cancelled", "1 cancelada").to_owned(),
            _ => tf!(lang, "{cancelled} cancelled", "{cancelled} canceladas"),
        });
    }
    (!parts.is_empty()).then(|| parts.join(" · "))
}

pub(super) fn request_state(request: &Request, tasks: &[&Task], context: &RenderContext<'_>) -> &'static str {
    let without_tasks = tasks.is_empty();
    if request.withdrawn {
        t!(context.lang, "Withdrawn", "Retirada")
    } else if request.closed && without_tasks && request.answer.is_some() {
        t!(context.lang, "Answered", "Respondida")
    } else if tasks.iter().all(|task| task.state.terminal()) && (request.closed || !without_tasks) {
        t!(context.lang, "Finished", "Terminada")
    } else if without_tasks && orchestrator_asks(context) {
        t!(context.lang, "Waiting for your decision", "Esperando tu decisión")
    } else if without_tasks && context.live.orchestrator.as_ref().is_some_and(|orchestrator| orchestrator.waits_for_sign_in) {
        t!(context.lang, "Waiting for a provider session", "Esperando una sesión de proveedor")
    } else if without_tasks {
        t!(context.lang, "Preparing its tasks", "Preparando sus tareas")
    } else {
        t!(context.lang, "Active", "Activa")
    }
}

fn request_items(request: &Request, forest: &Forest<'_>, context: &RenderContext<'_>) -> Vec<Item> {
    let tasks = forest.tasks_of(&request.id);
    if request.title.is_none() && tasks.len() > 1 {
        return task_tree(tasks, forest, context).into_iter().map(Item::Row).collect();
    }
    vec![Item::Row(request_row(request, forest, context))]
}

fn waits_row(dependent: &Task, parent: &Task, depth: u8, name_dependent: bool, context: &RenderContext<'_>) -> super::Row {
    let mut row = common::row(
        &format!("waits:{}:{}", dependent.id, parent.id),
        &format!("task:{}", dependent.id),
        Icon::Branch,
        tf!(context.lang, "waits for {title}", "espera a {title}", title = parent.title),
        name_dependent.then(|| dependent.title.clone()),
    );
    row.depth = depth;
    row
}

fn mark_origin(row: &mut super::Row, request: &str, context: &RenderContext<'_>) {
    let text = tf!(context.lang, "from: {request}", "de: {request}", request = request);
    match context.client {
        super::Client::Ios => {
            let mut note = common::row("from", "", Icon::Request, text, None);
            note.link = None;
            row.children.push(note);
        }
        super::Client::Tui => row.subtitle = Some(text),
        _ => row.subtitle = Some(match row.subtitle.take() {
            Some(state) => format!("{state} · {text}"),
            None => text,
        }),
    }
}

fn branch(task: &Task, depth: u8, forest: &Forest<'_>, placed: &mut BTreeSet<TaskId>,
    context: &RenderContext<'_>) -> Option<super::Row> {
    if !placed.insert(task.id.clone()) { return None; }
    let mut row = task_row(task, context);
    row.depth = depth;
    if forest.nested_under.contains_key(&task.id)
        && let Some(origin) = forest.request_title(&task.request_id) {
        mark_origin(&mut row, &origin, context);
    }
    let children = forest.tasks_of(&task.request_id).iter()
        .filter(|child| forest.same_parent.get(&child.id).is_some_and(|parent| parent.id == task.id))
        .chain(forest.dependents.get(&task.id).into_iter().flatten())
        .filter_map(|child| branch(child, depth.saturating_add(1), forest, placed, context))
        .collect::<Vec<_>>();
    row.children.extend(children);
    let named = forest.nested_under.get(&task.id).map(|parent| parent.id.clone());
    for parent in forest.other_requests_dependencies(task).into_iter().filter(|parent| Some(&parent.id) != named.as_ref()) {
        row.children.push(waits_row(task, parent, depth.saturating_add(1), false, context));
    }
    Some(row)
}

fn task_tree(tasks: &[&Task], forest: &Forest<'_>, context: &RenderContext<'_>) -> Vec<super::Row> {
    let mut placed = BTreeSet::new();
    let mut rows = Vec::new();
    for task in tasks.iter().filter(|task| !forest.same_parent.contains_key(&task.id)) {
        if forest.nested_under.contains_key(&task.id) {
            rows.extend(forest.other_requests_dependencies(task).into_iter()
                .map(|parent| waits_row(task, parent, 1, tasks.len() > 1, context)));
        } else if let Some(row) = branch(task, 1, forest, &mut placed, context) {
            rows.push(row);
        }
    }
    for task in tasks.iter().filter(|task| !forest.is_away(task)) {
        if let Some(row) = branch(task, 1, forest, &mut placed, context) { rows.push(row); }
    }
    rows
}

fn merge_order<'a>(context: &RenderContext<'a>, task: &'a Task) -> Vec<&'a Task> {
    let domain = context.domain;
    let mut seen = BTreeSet::from([task.id.clone()]);
    fn below<'a>(domain: &'a DomainState, task: &'a Task, seen: &mut BTreeSet<TaskId>, out: &mut Vec<&'a Task>) {
        for id in &task.dependencies {
            if !seen.insert(id.clone()) { continue; }
            if let Some(dependency) = domain.tasks.get(id) {
                below(domain, dependency, seen, out);
                out.push(dependency);
            }
        }
    }
    let mut order = Vec::new();
    below(domain, task, &mut seen, &mut order);
    order.push(task);
    let mut frontier = vec![task];
    while !frontier.is_empty() {
        let mut dependents: Vec<&TaskId> = frontier.iter().flat_map(|parent| context.index.dependents(&parent.id)).collect();
        dependents.sort();
        dependents.dedup();
        let next: Vec<_> = dependents.into_iter().filter_map(|id| domain.tasks.get(id))
            .filter(|candidate| seen.insert(candidate.id.clone())).collect();
        order.extend(next.iter().copied());
        frontier = next;
    }
    order
}

/// One entry of the active list: a task alone, or a request with a real title and several tasks under its header.
enum Entry<'a> {
    Task(&'a Task),
    Group(&'a Request, Vec<&'a Task>),
}

/// The list has one block for every task that waits, whether for room to start or for something else.
fn listed_block(tally: Tally) -> Tally {
    match tally {
        Tally::Queued => Tally::Waiting,
        other => other,
    }
}

/// The active list in three blocks, For you, In progress and Waiting: one row per task, a header only for a
/// request that is not a message to the orchestrator and has several tasks here. A task that waits on another
/// is in Waiting, saying what it waits for, and a block counts only tasks: the blocks add up to the Tasks tab.
fn active_items(buckets: &BTreeMap<&RequestId, Bucket>, context: &RenderContext<'_>) -> (Vec<Item>, u32) {
    let domain = context.domain;
    let listed = listed_active(domain, buckets);
    let shown: BTreeMap<&TaskId, task_state::Presentation> = listed.iter()
        .map(|task| (&task.id, task_state::present(task, context))).collect();
    let mut by_request: BTreeMap<&RequestId, Vec<&Task>> = BTreeMap::new();
    for task in &listed {
        by_request.entry(&task.request_id).or_default().push(task);
    }
    let grouped = |task: &Task| by_request.get(&task.request_id).filter(|tasks| tasks.len() > 1)
        .and_then(|_| domain.requests.get(&task.request_id))
        .filter(|request| !request.message && request.title.is_some());
    let mut entries: Vec<Entry<'_>> = Vec::new();
    let mut placed = BTreeSet::new();
    for task in &listed {
        match grouped(task) {
            Some(request) if placed.insert(&request.id) => entries.push(Entry::Group(request, by_request[&request.id].clone())),
            Some(_) => {}
            None => entries.push(Entry::Task(task)),
        }
    }
    let lead = |entry: &Entry<'_>| -> (Tally, Order) {
        let tasks = match entry {
            Entry::Task(task) => vec![*task],
            Entry::Group(_, tasks) => tasks.clone(),
        };
        tasks.iter().map(|task| {
            let presentation = &shown[&task.id];
            (listed_block(presentation.tally()), order_of(presentation))
        }).min().expect("an entry has a task")
    };
    let mut blocks: BTreeMap<Tally, Vec<(Entry<'_>, Order)>> = BTreeMap::new();
    for entry in entries {
        let Entry::Group(request, tasks) = entry else {
            let (block, key) = lead(&entry);
            blocks.entry(block).or_default().push((entry, key));
            continue;
        };
        let mut by_block: BTreeMap<Tally, Vec<&Task>> = BTreeMap::new();
        for task in tasks {
            by_block.entry(listed_block(shown[&task.id].tally())).or_default().push(task);
        }
        for (block, tasks) in by_block {
            if tasks.len() > 1 && matches!(block, Tally::NeedsYou | Tally::Working) {
                let entry = Entry::Group(request, tasks);
                let (_, key) = lead(&entry);
                blocks.entry(block).or_default().push((entry, key));
            } else {
                for task in tasks { blocks.entry(block).or_default().push((Entry::Task(task), order_of(&shown[&task.id]))); }
            }
        }
    }
    let mut items = Vec::new();
    for (block, mut entries) in blocks {
        entries.sort_by(|(_, left), (_, right)| left.cmp(right));
        let (id, title) = match block {
            Tally::NeedsYou => ("block:for-you", t!(context.lang, "Waiting for you", "Esperando por ti")),
            Tally::Working => ("block:working", t!(context.lang, "Working", "Trabajando")),
            Tally::Paused => ("block:paused", t!(context.lang, "Paused", "En pausa")),
            Tally::Queued | Tally::Waiting => ("block:waiting", t!(context.lang, "Waiting", "En espera")),
        };
        let mut row = common::row(id, "", Icon::Task, title.into(), None);
        row.link = None;
        if block == Tally::Waiting {
            row.subtitle = task_state::start_hold(&listed, context);
        }
        let mut count = 0;
        for (entry, _) in entries {
            match entry {
                Entry::Task(task) => {
                    count += 1;
                    let mut line = entry_row(task, 1, &shown, context);
                    if let Some(name) = grouped(task).map(request_name) {
                        append_fact(&mut line, &name, context);
                    }
                    row.children.push(line);
                }
                Entry::Group(request, tasks) => {
                    let mut header = group_row(request, &tasks, context);
                    for task in &tasks {
                        count += 1;
                        header.children.push(entry_row(task, 2, &shown, context));
                    }
                    row.children.push(header);
                }
            }
        }
        row.trailing = Some(Trailing::Text { text: count.to_string() });
        items.push(Item::Row(row));
    }
    (items, listed.len() as u32)
}

fn listed_active<'a>(domain: &'a DomainState, buckets: &BTreeMap<&RequestId, Bucket>) -> Vec<&'a Task> {
    domain.tasks.values()
        .filter(|task| bucket_of(task, buckets) == Bucket::Active)
        .collect()
}

/// A request not split yet waits for the user while the orchestrator stopped and its card asking
/// whether to retry is in the inbox; without that card nothing says it waits for the user.
fn orchestrator_asks(context: &RenderContext<'_>) -> bool {
    context.live.orchestrator.as_ref().is_some_and(|orchestrator| orchestrator.can_retry)
        && context.index.asks_outside_tasks()
}

/// Where a task goes inside its block: what needs the user longest waiting first; what works most recently active
/// first; the queue by its place, then the rest most recent first.
fn order_of(presentation: &task_state::Presentation) -> Order {
    order(presentation.block(), presentation.queue(), presentation.since().map(str::to_owned))
}

fn order(block: Block, queue: Option<usize>, at: Option<String>) -> Order {
    match (block, queue) {
        (Block::ForYou, _) => (0, 0, at.unwrap_or_else(|| "~".into()), std::cmp::Reverse(String::new())),
        (Block::Waiting, Some(place)) => (0, place, String::new(), std::cmp::Reverse(String::new())),
        _ => (1, 0, String::new(), std::cmp::Reverse(at.unwrap_or_default())),
    }
}

/// Local ISO times of one Mac compare as text.
type Order = (u8, usize, String, std::cmp::Reverse<String>);

pub(super) fn request_name(request: &Request) -> String {
    request.title.clone().unwrap_or_else(|| summary(request.body.trim_start_matches("[Alondra] ")))
}

/// A waiting line of a group without header names the group after its fact.
fn append_fact(row: &mut super::Row, name: &str, context: &RenderContext<'_>) {
    match context.client {
        super::Client::Ios => match row.children.iter_mut().find(|child| child.id == "activity") {
            Some(line) => line.title = format!("{} · {name}", line.title),
            None => {
                let mut line = common::row("activity", "node", Icon::Notice, name.into(), None);
                line.link = None;
                row.children.push(line);
            }
        },
        _ => row.subtitle = Some(match row.subtitle.take() {
            Some(text) => format!("{text} · {name}"),
            None => name.into(),
        }),
    }
}

fn group_row(request: &Request, tasks: &[&Task], context: &RenderContext<'_>) -> super::Row {
    let mut row = common::row(&format!("group:{}", request.id), &format!("request:{}", request.id), Icon::Mission,
        request_name(request), None);
    row.depth = 1;
    row.trailing = context.live.request_times.get(&request.id.0)
        .map(|at| Trailing::Time { at: at.clone(), format: super::TimeFormat::Relative });
    if let Some(project) = context.index.request_project(&request.id) {
        row.badges.push(super::Label { text: project.into(), tone: Tone::Neutral, elapsed: None });
    }
    row.link = None;
    if context.client == super::Client::Tui {
        row.badges.insert(0, super::Label {
            text: tf!(context.lang, "{count} tasks", "{count} tareas", count = tasks.len()),
            tone: Tone::Neutral,
            elapsed: None,
        });
    }
    row
}

fn entry_row(task: &Task, depth: u8, shown: &BTreeMap<&TaskId, task_state::Presentation>, context: &RenderContext<'_>) -> super::Row {
    let mut row = presented_row(task, &shown[&task.id], context);
    row.model = task_model_presentation(&task.id, context);
    row.depth = depth;
    row
}

pub(super) fn list(key: &str, context: &RenderContext<'_>) -> Result<View, BuildError> {
    let page = if key == "tasks" {
        None
    } else {
        let tail = key
            .strip_prefix("tasks?section=")
            .ok_or(BuildError::InvalidKey)?;
        let (section, after) = tail.split_once("&after=").ok_or(BuildError::InvalidKey)?;
        if !matches!(section, "active" | "finished") || after.parse::<usize>().is_err() {
            return Err(BuildError::InvalidKey);
        }
        Some((
            section,
            after.parse::<usize>().map_err(|_| BuildError::InvalidKey)?,
        ))
    };
    let mut view = common::view(
        "tasks",
        key,
        Some(t!(context.lang, "Tasks", "Tareas").into()),
        context,
        vec![],
    );
    let mut scheduled = common::section(
        "scheduled",
        None,
        vec![Item::Row(common::row(
            "schedules",
            "schedules",
            Icon::Schedule,
            t!(context.lang, "Scheduled Tasks", "Tareas programadas").into(),
            None,
        ))],
    );
    let scheduled_count = context.domain.schedule.schedules.values()
        .filter(|schedule| schedule.deleted_at.is_none()).count() as u32;
    scheduled.count = (scheduled_count > 0).then_some(scheduled_count);
    view.sections.push(scheduled);
    let buckets = request_buckets(context.domain);
    for (id, title, section) in [
        ("active", t!(context.lang, "Active", "Activas"), Bucket::Active),
        ("finished", t!(context.lang, "Completed", "Completadas"), Bucket::Finished),
    ] {
        if section == Bucket::Active {
            let (items, count) = active_items(&buckets, context);
            let mut active = common::section(id, Some(title.into()), items);
            active.count = Some(count);
            view.sections.push(active);
            continue;
        }
        let forest = Forest::new(context.domain, section, &buckets);
        let requests: Vec<_> = context
            .domain
            .requests
            .values()
            .filter(|request| buckets.get(&request.id) == Some(&section) || !forest.tasks_of(&request.id).is_empty())
            .collect();
        let asked = page.filter(|(part, _)| *part == id);
        let after = asked.map_or(0, |(_, after)| after);
        // Ended work is folded: only its title and count travel, and its rows come when it is opened.
        let folded = id != "active" && asked.is_none();
        let shown: Vec<_> = if folded {
            Vec::new()
        } else {
            requests.iter().skip(after).take(20)
                .flat_map(|request| request_items(request, &forest, context))
                .collect()
        };
        let mut section = common::section(id, Some(title.into()), shown);
        section.count = Some(requests.len() as u32);
        section.collapsed = folded;
        if !requests.is_empty() {
            section.actions.extend(clear_completed(context));
        }
        if folded && !requests.is_empty() {
            section.more = Some(super::More {
                key: format!("tasks?section={id}&after=0"),
                remaining: requests.len() as u32,
            });
        } else if requests.len() > after + 20 {
            section.more = Some(super::More {
                key: format!("tasks?section={id}&after={}", after + 20),
                remaining: (requests.len() - after - 20) as u32,
            });
        }
        view.sections.push(section);
    }
    if context.domain.tasks.is_empty() {
        view.empty = Some(Notice {
            text: t!(context.lang, "No tasks yet", "Aún no hay tareas").into(),
            tone: Tone::Neutral,
            action: None,
        });
    }
    Ok(view)
}

/// The header control that hides everything Completed lists, judged by the rule clearing runs.
fn clear_completed(context: &RenderContext<'_>) -> Option<super::Action> {
    if !context.domain.clear_completed_action().enabled {
        return None;
    }
    let mut action = common::action(
        Verb::ClearCompleted,
        "view",
        context.domain.revision,
        t!(context.lang, "Clear Completed", "Limpiar completadas"),
        Style::Secondary,
    )?;
    action.resolves_card = super::resolves::always_resolves(Verb::ClearCompleted);
    action.key = (context.client == super::Client::Tui).then(|| "A".into());
    Some(action)
}

/// What a task that has no card waits for, as a sentence.
fn wait_text(reason: &alondra_domain_model::WaitReason, context: &RenderContext<'_>) -> String {
    use alondra_domain_model::WaitReason as W;
    let lang = context.lang;
    match reason {
        W::BlockedBy { task } => {
            let title = context.domain.tasks.get(task).map_or(task.0.as_str(), |t| t.title.as_str());
            tf!(lang, "Waits for “{title}”", "Espera a «{title}»", title = title)
        }
        W::UpstreamPr { number } => tf!(lang, "Waits for PR #{number} to merge", "Espera al merge de la PR #{number}", number = number),
        W::Answer { card, need } => {
            let need = context.domain.interactions.get(card).map_or_else(|| need.clone(), |card| super::card::shown_need(card, context.domain, lang));
            tf!(lang, "Waits for your answer to “{need}”", "Espera tu respuesta a «{need}»", need = need)
        }
        W::NodeFixing { node, pr } => tf!(lang, "“{node}” is resolving the conflicts on PR #{pr}", "«{node}» está resolviendo los conflictos de la PR #{pr}", node = node, pr = pr),
        W::Merging { pr } => tf!(lang, "Merging PR #{pr}", "Haciendo merge de la PR #{pr}", pr = pr),
        W::Closing => t!(lang, "Closing", "Cerrando").into(),
    }
}

/// The sentence under a task's state that says what it waits for or what comes next. It reads the task's
/// `Situation`, so it never says something the state beside it contradicts.
fn now_line(task: &Task, context: &RenderContext<'_>) -> Option<super::Row> {
    use alondra_domain_model::{Delivery, Doing, Situation, WaitReason, WaitsFor};
    let lang = context.lang;
    let situation = task_state::situation(task, context);
    let line = |text: String, link: Option<super::Link>| {
        let mut row = common::row("now", "task", Icon::History, text, None);
        row.link = link;
        Some(row)
    };
    let wait = match context.attention(task) {
        alondra_domain_model::Attention::Wait(reason) => Some(reason),
        _ => None,
    };
    if let Some(reason) = wait.as_ref().filter(|reason| matches!(reason,
        WaitReason::BlockedBy { .. } | WaitReason::UpstreamPr { .. } | WaitReason::Answer { .. } | WaitReason::NodeFixing { .. }))
    {
        return line(wait_text(reason, context), None);
    }
    if let Some(error) = common::failed_launch(task, context) {
        return line(if error.is_empty() {
            t!(lang, "the scheduled run could not launch its node", "la ejecución programada no pudo lanzar su nodo").into()
        } else {
            tf!(lang, "the scheduled run could not launch its node: {error}",
                "la ejecución programada no pudo lanzar su nodo: {error}", error = error)
        }, None);
    }
    if let Some(work) = task.wrap_up.post_merge_work.as_ref().filter(|_| !task.state.terminal()) {
        return line(tf!(lang, "finishing after the merge: {reason}", "terminando tras el merge: {reason}", reason = work.reason), None);
    }
    match situation {
        Situation::NeedsYou => context.waiting_cards_of(&task.id).next().and_then(|item| line(
            tf!(lang, "question: {title}", "pregunta: {title}", title = item.title),
            Some(super::Link::View { key: super::card::card_key(item) }),
        )),
        Situation::Delivered(Delivery::Blocked) => wait.and_then(|reason| line(wait_text(&reason, context), None)),
        Situation::Delivered(Delivery::ForReview) => task.documents.keys().last()
            .and_then(|id| context.domain.documents.get(id))
            .and_then(|document| line(tf!(lang, "document: {title}", "documento: {title}", title = document.title), None)),
        Situation::Delivered(Delivery::Closing) => line(if task.wrap_up.asked_at.is_some() {
            t!(lang, "finished; the node cleans up before Alondra closes it", "terminada; el nodo limpia antes de que Alondra lo cierre").into()
        } else {
            t!(lang, "accepted; Alondra merges its pull request", "aceptada; Alondra hace merge de su PR").into()
        }, None),
        Situation::Cancelled if !task.state.terminal() => line(if task.agent_id.is_some() && task.wrap_up.node.is_none() {
            t!(lang, "cancelled; Alondra closes its node", "cancelada; Alondra cierra su nodo").into()
        } else {
            t!(lang, "cancelled; Alondra removes what it left", "cancelada; Alondra retira lo que dejó").into()
        }, None),
        Situation::Waiting(WaitsFor::Tasks) => task.stack.as_ref()
            .and_then(|stack| context.domain.pull_requests.get(&stack.pr_id))
            .and_then(|pr| line(tf!(lang, "waits for PR #{number} to be merged",
                "espera al merge de la PR #{number}", number = pr.number), None)),
        Situation::Finished | Situation::Cancelled => task.wrap_up.node.and_then(|end| match end {
            NodeEnd::Closed | NodeEnd::Gone => None,
            NodeEnd::KeptByUser => Some(t!(lang, "node left open: you chose to keep it", "nodo abierto: elegiste dejarlo")),
            NodeEnd::UsersOwn => Some(t!(lang, "node left open: it is your own session", "nodo abierto: es tu propia sesión")),
        }).and_then(|text| line(text.into(), None)),
        Situation::Working(Doing::Turn | Doing::OwnWork | Doing::AfterMerge) | Situation::Paused | Situation::Waiting(_) => None,
    }
}

/// “Send crash report”, on a task whose node failed in a way a report explains: it opens the
/// report's preview, whose issue goes as that failure. The terminal is the only client with that
/// preview for now.
fn crash_report_action(task: &Task, context: &RenderContext<'_>) -> Option<super::Action> {
    if context.client != super::Client::Tui || !context.domain.report_failure_action(&task.id).enabled {
        return None;
    }
    let failure = context.domain.task_failure(&task.id)?;
    let mut action = common::view_link("", t!(context.lang, "Send crash report", "Enviar informe del fallo"));
    action.style = Style::Secondary;
    action.role = Some(Style::Secondary.role());
    action.key = Some("!".into());
    action.link = Some(super::Link::Local { local: super::LocalLink::CrashReport { failure: failure.word().into() } });
    Some(action)
}

pub(super) fn detail(id: &str, context: &RenderContext<'_>) -> Result<View, BuildError> {
    common::id(id)?;
    let task = context
        .domain
        .tasks
        .get(&TaskId(id.into()))
        .ok_or(BuildError::NotFound)?;
    let mut view = common::view(
        "task",
        &format!("task:{id}"),
        Some(task.title.clone()),
        context,
        vec![],
    );
    let request = context.domain.requests.get(&task.request_id);
    let mut facts = vec![Fact {
        kind: Some(FactKind::State),
        label: t!(context.lang, "State", "Estado").into(),
        value: detail_state(task, context),
        tone: Some(task_state::present(task, context).tone()),
        link: None,
    }];
    let mut model_readings = vec![];
    if let Some(refused) = &task.move_refused {
        let account = refused.account.wire_id();
        model_readings.push(Fact {
            kind: None,
            label: t!(context.lang, "Move", "Mudanza").into(),
            value: match context.lang {
                super::Lang::Es => format!("No se pudo mover a {account}: {}", refused.reason),
                _ => format!("Could not move to {account}: {}", refused.reason),
            },
            tone: Some(Tone::Warning),
            link: None,
        });
    }
    if let Some(cause) = &task.fresh_session {
        model_readings.push(Fact { kind: None, label: t!(context.lang, "Session", "Sesión").into(), value: fresh_session(cause, task.provider.display_name(), context.lang), tone: None, link: None });
    }
    facts.push(Fact {
        kind: Some(FactKind::Request),
        label: t!(context.lang, "Request", "Solicitud").into(),
        value: request
            .and_then(|request| request.title.clone())
            .or_else(|| request.filter(|_| context.index.tasks_of_request(&task.request_id).len() == 1)
                .map(|_| task.title.clone()))
            .unwrap_or_else(|| match request {
                Some(request) if !request.message => summary(&request.body),
                Some(_) => t!(context.lang, "Untitled request", "Petición sin título").into(),
                None => t!(context.lang, "Request details unavailable", "Detalles de la solicitud no disponibles").into(),
            }),
        tone: None,
        link: (context.client != super::Client::Ios).then(|| super::Link::View {
            key: format!("request:{}", task.request_id),
        }),
    });
    if context.client == super::Client::Tui {
        facts.retain(|fact| fact.value != task.title);
    }
    let agent = task.agent_id.as_ref()
        .filter(|agent| !task.state.terminal() && common::current_task(context, agent).is_some_and(|current| current.id == task.id))
        .and_then(|agent| context.domain.agents.get(agent));
    let live = agent.and_then(|agent| context.live.nodes.iter().find(|node| node.agent_id == agent.id.0));
    view.sections.push(common::section(
        "header",
        None,
        vec![Item::Facts(Facts { items: facts })],
    ));
    model_readings.extend(live.map(|node| super::task_node::node_readings(node, context)).unwrap_or_default());
    if let Some(&cents) = context.live.task_costs.get(&task.id.0) {
        model_readings.push(Fact { kind: None, label: t!(context.lang, "Cost", "Coste").into(), value: super::task_node::cost(cents, context.lang), tone: None, link: None });
    }
    let readings = model_readings;
    if !readings.is_empty() {
        view.sections.push(common::section("readings", None, vec![Item::Facts(Facts { items: readings })]));
    }
    let stages = stage_facts(task, context);
    if !stages.is_empty() {
        view.sections.push(common::section("stages", Some(t!(context.lang, "Stages", "Etapas").into()), vec![Item::Facts(Facts { items: stages })]));
    }
    let specs = super::specs::task_facts(task, context);
    if !specs.is_empty() {
        let mut items = vec![Item::Facts(Facts { items: specs })];
        if let Some(open) = super::specs::task_link(task, context) {
            items.push(Item::Actions(super::ActionBar { actions: vec![open] }));
        }
        view.sections.push(common::section("specs", Some("Specs".into()), items));
    }
    if let Some(mark) = common::elapsed_mark(task, true, context) {
        let title = match mark.elapsed.as_ref().and_then(|elapsed| elapsed.until.as_ref()) {
            Some(_) => t!(context.lang, "Took", "Duró"),
            None => t!(context.lang, "Running for", "En marcha"),
        };
        let mut row = common::row("elapsed", "task", Icon::History, title.into(), None);
        row.link = None;
        row.badges.push(mark);
        view.sections.push(common::section("elapsed", None, vec![Item::Row(row)]));
    }
    if let Some(step) = context.live.task_history.get(id).and_then(|history| history.last()) {
        let mut row = common::row("since", "task", Icon::History, t!(context.lang, "Since", "Desde").into(), None);
        row.link = None;
        row.trailing = Some(Trailing::Time { at: step.at.clone(), format: super::TimeFormat::Relative });
        view.sections.push(common::section("since", None, vec![Item::Row(row)]));
    }
    if let Some(now) = now_line(task, context) {
        view.sections.push(common::section("now", None, vec![Item::Row(now)]));
    }
    view.sections.extend(agent.and_then(|agent| super::task_node::activity_rows(agent, context, Some(&task.id)))
        .map(|rows| common::section("activity", Some(t!(context.lang, "Right now", "Ahora mismo").into()), rows)));
    if let Some(node) = live {
        view.sections.extend(super::task_node::needs_section(node, context));
        view.sections.extend(super::task_node::work_sections(node, context.lang));
        view.sections.extend(super::task_node::background_sections(node, context));
        view.sections.extend(super::task_node::last_message_section(node, context));
    }
    let waiting: Vec<_> = context.waiting_cards_of(&task.id)
        .map(|item| super::card::from_item(item, context, false).map(Item::Card))
        .collect::<Result<Vec<_>, BuildError>>()?;
    if !waiting.is_empty() {
        view.sections.push(common::section(
            "waiting",
            Some(t!(context.lang, "Waiting for You", "Te espera").into()),
            waiting,
        ));
    }
    if let Some(request) = request {
        let mut section = common::section(
            "request",
            Some(t!(context.lang, "Request", "Solicitud").into()),
            vec![Item::Markdown(Markdown {
                text: request.body.clone(),
                truncated: false,
                more: None,
                commentable: false,
            })],
        );
        section.collapsed = true;
        view.sections.push(section);
    }
    let prs: Vec<_> = merge_order(context, task).into_iter()
        .flat_map(|owner| context.index.prs_of_task(&owner.id).iter().filter_map(|id| context.domain.pull_requests.get(id)).filter(|pr| pr.is_tracked())
            .map(move |pr| (owner, pr)))
        .map(|(owner, pr)| {
            let details = context.live.pull_requests.iter().find(|details| details.id == pr.id.0);
            let number = tf!(context.lang, "PR #{number}", "PR #{number}", number = pr.number);
            let title = match details.and_then(|details| details.title.as_deref()) {
                Some(title) => format!("{number} · {title}"),
                None => number,
            };
            let mut row = common::row(&pr.id.0, &format!("pull_request:{}", pr.id), Icon::PullRequest, title,
                (owner.id != task.id).then(|| owner.title.clone()));
            row.badges.push(super::pr_status::label(super::pr_status::status(pr, details), context.lang));
            Item::Row(row)
        })
        .collect();
    if !prs.is_empty() {
        view.sections.push(common::section(
            "pull_requests",
            Some(t!(context.lang, "Pull requests", "Solicitudes de cambios").into()),
            prs,
        ));
    }
    let mut listed_dependencies = std::collections::BTreeSet::new();
    let deps: Vec<_> = task
        .dependencies
        .iter()
        .chain(task.waiting_for_tasks.iter().filter(|id| !task.ended_task_waits.contains_key(*id)))
        .filter(|id| listed_dependencies.insert(*id))
        .filter_map(|id| context.domain.tasks.get(id))
        .map(|dep| Item::Row(task_row(dep, context)))
        .collect();
    if !deps.is_empty() {
        view.sections.push(common::section(
            "dependencies",
            Some(t!(context.lang, "Dependencies", "Dependencias").into()),
            deps,
        ));
    }
    let mut task_options = vec![Fact {
            kind: Some(FactKind::Priority),
            label: t!(context.lang, "Priority", "Prioridad").into(),
            value: super::pacing::priority_text(task.priority, context.lang).into(),
            tone: None,
            link: None,
        }, Fact {
            kind: None,
            label: t!(context.lang, "PR handling", "Gestión de PR").into(),
            value: if task.review_prs {
                t!(context.lang, "You review it; accepting it merges it", "La revisas tú; al aceptarla, Alondra hace el merge")
            } else {
                t!(context.lang, "Auto-merge: Alondra merges it once its checks pass", "Merge automático: Alondra hace el merge al pasar los checks")
            }.into(),
            tone: None,
            link: None,
        }];
    if let Some(project) = &task.project {
        task_options.push(Fact {
            kind: None,
            label: t!(context.lang, "Project", "Proyecto").into(),
            value: project.clone(),
            tone: None,
            link: None,
        });
    }
    let running_model = live.and_then(|node| node.model.as_deref());
    task_options.extend(model_fact(task, running_model, context));
    task_options.extend(unavailable_provider_fact(task, context));
    if let Some(account) = account_text(task, context) {
        let provider = super::accounts::provider_name(task.provider);
        task_options.push(Fact { kind: None, label: tf!(context.lang, "{provider} account", "Cuenta de {provider}", provider = provider), value: account, tone: None, link: None });
    }
    view.sections.push(common::section(
        "options",
        Some(t!(context.lang, "Options", "Opciones").into()),
        vec![Item::Facts(Facts { items: task_options })],
    ));
    let documents: Vec<_> = task
        .documents
        .iter()
        .filter_map(|(id, _)| context.domain.documents.get(id))
        .map(|doc| {
            Item::Row(common::row(
                &doc.id.0,
                &format!("document:{}", doc.current_revision),
                Icon::Document,
                doc.title.clone(),
                None,
            ))
        })
        .collect();
    if !documents.is_empty() {
        view.sections.push(common::section(
            "documents",
            Some(t!(context.lang, "Documents", "Documentos").into()),
            documents,
        ));
    }
    let revokes = context.index.grant_actions(context.domain, &task.id);
    view.sections.extend(super::allow_for_task::section(task, &revokes, context.lang));
    let mut actions = vec![];
    let node = task.agent_id.as_ref().filter(|id| context.domain.agents.contains_key(*id));
    let open = !task.state.terminal() && task.ending.is_none();
    let addressee = if request.is_some_and(|request| request.origin == alondra_domain_model::RequestOrigin::Schedule) {
        Some((Verb::TaskMsg, task.id.0.as_str(), None,
            tr!(context.lang, "Write a message: this creates a separate task…", "Escribe un mensaje: se creará una tarea independiente…")))
    } else { match node {
        Some(agent_id) => Some((Verb::Msg, agent_id.0.as_str(), Some(task.id.0.clone()),
            t!(context.lang, "Write to this task's node…", "Escribe al nodo de esta tarea…"))),
        None if open => Some((Verb::TaskMsg, task.id.0.as_str(), None,
            t!(context.lang, "Write to this task: its node reads it when it starts…", "Escribe a esta tarea: su nodo lo lee al arrancar…"))),
        None => None,
    } };
    if let Some((verb, subject, extra, placeholder)) = addressee {
        match super::action_id::ActionId::new(verb, subject, context.domain.revision, extra) {
            Ok(id) => if let Some(mut message) = common::action(
                verb, subject, context.domain.revision, t!(context.lang, "Message", "Mensaje"), Style::Secondary,
            ) {
                message.id = id.to_string();
                message.key = (context.client == super::Client::Tui).then(|| "r".into());
                message.input = super::Input::Text { placeholder: placeholder.into(), required: true, multiline: true, secret: false };
                message.attachments = true;
                actions.push(message);
            },
            Err(_) => { use std::io::Write as _; let _ = writeln!(std::io::stderr(), "Alondra omitted an action with an invalid identifier ({verb:?})"); },
        }
    }
    actions.extend(agent.and_then(|agent| super::task_node::interrupt_action(&agent.id.0, context)));
    actions.extend(relaunch_action(task, context));
    actions.extend(super::pacing::task_actions(task, context));
    actions.extend(super::pacing::priority_action(task, context));
    for available in context.index.task_actions(context.domain, &task.id).unwrap_or_default() {
        if !available.enabled {
            continue;
        }
        let (verb, label, style, key) = match available.kind.as_str() {
            "cancel_task" => (
                Verb::Cancel,
                t!(context.lang, "Cancel Task", "Cancelar tarea"),
                Style::Destructive,
                "x",
            ),
            "reopen_task" => (
                Verb::Reopen,
                t!(context.lang, "Reopen", "Reabrir"),
                Style::Secondary,
                "R",
            ),
            _ => continue,
        };
        if let Some(mut action) =
            common::action(verb, id, available.expected_revision, label, style)
        {
            action.key = (context.client == super::Client::Tui).then(|| key.into());
            if verb == Verb::Cancel {
                action.confirm = Some(Confirm { cancel: None,
                    title: label.into(),
                    message: t!(context.lang, "Cancel this task?", "¿Cancelar esta tarea?").into(),
                    button: label.into(),
                });
            }
            actions.push(action);
        }
    }
    actions.extend(move_action(task, context));
    if !task.state.terminal() && (!context.index.model_catalogs().is_empty() || task.selection.is_some())
    {
        actions.push(common::view_link(&format!("task_selection:{id}"), t!(context.lang, "Change model", "Cambiar modelo")));
    }
    actions.extend(crash_report_action(task, context));
    view.sections.push(common::section(
        "actions",
        None,
        vec![Item::Actions(super::ActionBar { actions })],
    ));
    Ok(view)
}

/// Account rescue is offered for a provider hold, a failed execution, or an account out of quota
/// whatever its turn shows, with each destination checked by the rule that runs the move.
fn move_action(task: &Task, context: &RenderContext<'_>) -> Option<super::Action> {
    let read = context.reading(&task.id)?;
    let recovery = context.live.observed_at.is_some_and(|now| context.domain.out_of_quota(&task.id, now))
        || matches!(read.situation, alondra_domain_model::Situation::Waiting(alondra_domain_model::WaitsFor::Usage | alondra_domain_model::WaitsFor::ProviderApi))
        || read.waiting.iter().filter_map(|id| context.domain.interactions.get(id)).any(|card| {
            card.author == alondra_domain_model::Author::System && matches!(card.system_card,
                Some(alondra_domain_model::SystemCard::HostLost { .. } | alondra_domain_model::SystemCard::SessionNeverStarts { .. } | alondra_domain_model::SystemCard::NewSessionEndedWithoutCause { .. } | alondra_domain_model::SystemCard::DoesNotStart { .. } | alondra_domain_model::SystemCard::WorktreeUnrecoverable | alondra_domain_model::SystemCard::NewSessionCancelled | alondra_domain_model::SystemCard::SessionEnded
                    | alondra_domain_model::SystemCard::StartProblem | alondra_domain_model::SystemCard::Stalled
                    | alondra_domain_model::SystemCard::ClaudeUsage { .. } | alondra_domain_model::SystemCard::ClaudeSignedOut
                    | alondra_domain_model::SystemCard::ClaudeOutage { .. }))
        });
    if !recovery { return None; }
    let lang = context.lang;
    let options: Vec<super::ActionOption> = context.domain.accounts.iter().filter_map(|account| {
        let key = alondra_core::accounts::AccountKey::new(account.provider, account.id.clone());
        context.domain.move_task_action(&task.id, key.clone()).enabled.then(|| super::ActionOption {
            id: key.wire_id(),
            label: format!("{} · {}", crate::accounts::provider_name(account.provider), crate::accounts::name(account, lang)),
            description: Some(t!(lang, "A new node there carries on with the same plan, worktree and branch", "Un nodo nuevo allí sigue con el mismo plan, worktree y rama").into()),
            style: Style::Secondary, input: super::Input::None, key: None, link: None })
    }).collect();
    if options.is_empty() {
        return None;
    }
    let stamp = context.domain.task_selection_stamp(&task.id)?;
    let only = (options.len() == 1).then(|| options[0].label.clone());
    let label = match &only {
        Some(account) => tf!(lang, "Move to {account}", "Mover a {account}"),
        None => t!(lang, "Move to…", "Mover a…").to_owned(),
    };
    let mut action = common::action(Verb::MoveTask, &task.id.0, 0, &label, Style::Secondary)?;
    action.id = super::action_id::ActionId::new(Verb::MoveTask, &task.id.0, 0, Some(stamp)).ok()?.to_string();
    action.presentation = super::Presentation::Menu;
    action.key = (context.client == super::Client::Tui).then(|| "V".into());
    action.options = options;
    action.confirm = Some(Confirm { cancel: None,
        title: t!(lang, "Move this task?", "¿Mover esta tarea?").into(),
        message: match &only {
            Some(account) => tf!(lang, "Its current node stops now. A new node on {account} carries on from the task's record, in the same worktree and branch.",
                "Su nodo actual se detiene ya. Un nodo nuevo en {account} sigue desde el registro de la tarea, en el mismo worktree y rama."),
            None => t!(lang, "Its current node stops now. A new node on the account you chose carries on from the task's record, in the same worktree and branch.",
                "Su nodo actual se detiene ya. Un nodo nuevo en la cuenta elegida sigue desde el registro de la tarea, en el mismo worktree y rama.").into(),
        },
        button: t!(lang, "Move", "Mover").into(),
    });
    Some(action)
}

pub(super) fn request(id: &str, context: &RenderContext<'_>) -> Result<View, BuildError> {
    common::id(id)?;
    let request = context
        .domain
        .requests
        .get(&alondra_domain_model::RequestId(id.into()))
        .ok_or(BuildError::NotFound)?;
    let mut view = common::view(
        "request",
        &format!("request:{id}"),
        Some(request.title.clone().unwrap_or_else(|| summary(&request.body))),
        context,
        vec![],
    );
    view.sections.push(common::section(
        "facts",
        None,
        vec![Item::Facts(Facts {
            items: vec![Fact {
                kind: None,
                label: t!(context.lang, "State", "Estado").into(),
                value: request_state(
                    request,
                    &tasks_of(&request.id, context),
                    context,
                ).into(),
                tone: None,
                link: None,
            }],
        })],
    ));
    let tasks = tasks_of(&request.id, context).into_iter()
        .map(|task| Item::Row(task_row(task, context)))
        .collect();
    view.sections.push(common::section(
        "tasks",
        Some(t!(context.lang, "Tasks", "Tareas").into()),
        tasks,
    ));
    view.sections.push(common::section(
        "body",
        None,
        vec![Item::Markdown(Markdown {
            text: request.body.clone(),
            truncated: false,
            more: None,
            commentable: false,
        })],
    ));
    if let Some(answer) = request.answer.as_ref().filter(|_| request.closed && !request.withdrawn) {
        view.sections.push(common::section(
            "answer",
            Some(t!(context.lang, "Answer", "Respuesta").into()),
            vec![Item::Markdown(Markdown { text: answer.clone(), truncated: false, more: None, commentable: false })],
        ));
    }
    if !request.closed && !request.withdrawn {
        if let Some(mut action) = common::action(
            Verb::Withdraw,
            id,
            context.domain.revision,
            t!(context.lang, "Withdraw Request", "Retirar solicitud"),
            Style::Destructive,
        ) {
            action.key = (context.client == super::Client::Tui).then(|| "x".into());
            action.confirm = Some(Confirm { cancel: None,
                title: action.label.clone(),
                message: t!(
                    context.lang,
                    "Withdraw this request?",
                    "¿Retirar esta solicitud?"
                )
                .into(),
                button: action.label.clone(),
            });
            view.sections.push(common::section(
                "actions",
                None,
                vec![Item::Actions(super::ActionBar {
                    actions: vec![action],
                })],
            ));
        }
    }
    Ok(view)
}

/// The account the task's node runs on, by the name the user gave it, once there is more than one
/// to tell apart. A task admitted before accounts were recorded runs on the default one.
fn account_text(task: &alondra_domain_model::Task, context: &RenderContext<'_>) -> Option<String> {
    let accounts = context.index.accounts();
    let account = task.account.as_ref()?;
    if accounts.len() < 2 && account.is_default() {
        return None;
    }
    let status = accounts.iter().find(|status| status.provider == task.provider && status.id == *account);
    let name = status.map_or_else(|| account.as_str().to_owned(), |status| status.name.clone());
    Some(match status.map(|status| &status.billing) {
        Some(alondra_core::accounts::AccountBilling::PayPerUse) => tf!(context.lang, "{name} · paid per use", "{name} · de pago por uso", name = name),
        _ => name,
    })
}


pub(super) fn without_launch_diagnostic(reason: &str) -> &str {
    let boundary = alondra_core::accounts::Provider::ALL.iter()
        .filter_map(|provider| reason.find(&format!(" launch on {}/", provider.as_str())))
        .min();
    boundary.map_or(reason, |at| &reason[..at])
}

enum SystemSelection { AsRequested, Substituted, Unavailable(alondra_core::accounts::Provider) }

const AS_REQUESTED: [&str; 3] = ["Requested model on the first compatible account", "Task profile on the first compatible account", "Automatic account selection."];
const SUBSTITUTED: &str = "Requested model unavailable; authorized model substitution";

fn strip_provider_prefix<'a>(reason: &'a str, prefix: impl Fn(&str) -> String) -> Option<(alondra_core::accounts::Provider, &'a str)> {
    alondra_core::accounts::Provider::ALL.iter()
        .find_map(|provider| reason.strip_prefix(prefix(super::accounts::provider_name(*provider)).as_str()).map(|rest| (*provider, rest)))
}

fn ends_in_a_system_template(rest: &str) -> bool {
    AS_REQUESTED.iter().chain([&SUBSTITUTED]).any(|template| rest.strip_suffix(template).is_some_and(|error| error.ends_with(". ")))
}

/// The sentences the daemon wrote before a selection recorded the provider that could not take the task,
/// matched whole, never words inside an authored explanation.
fn system_selection(reason: &str) -> Option<SystemSelection> {
    if AS_REQUESTED.contains(&reason) { return Some(SystemSelection::AsRequested); }
    if reason == SUBSTITUTED { return Some(SystemSelection::Substituted); }
    if let Some((_, rest)) = strip_provider_prefix(reason, |name| format!("Provisional Sonnet-level routing to {name}. ")) { return system_selection(rest); }
    if let Some((provider, rest)) = strip_provider_prefix(reason, |name| format!("{name} cannot serve this Sonnet-level task: ")) {
        return ends_in_a_system_template(rest).then_some(SystemSelection::Unavailable(provider));
    }
    let (provider, rest) = strip_provider_prefix(reason, |name| format!("No {name} account has margin for this "))?;
    let (family, rest) = rest.split_once("-level task: ")?;
    (!family.is_empty() && family.chars().all(|letter| letter.is_ascii_lowercase()) && ends_in_a_system_template(rest)).then_some(SystemSelection::Unavailable(provider))
}

fn selection_kind(selection: &alondra_core::model_selection::TaskSelection, reason: &str) -> Option<SystemSelection> {
    selection.unavailable_provider.map(SystemSelection::Unavailable).or_else(|| system_selection(reason))
}

/// One sentence, only when the task runs on something other than what was asked for. The full
/// diagnostic stays in the stored decision and quota numbers stay in the Accounts view.
fn selection_sentence(selection: &alondra_core::model_selection::TaskSelection, effective: Option<&str>, task: &TaskId, context: &RenderContext<'_>) -> Option<String> {
    let reason = without_launch_diagnostic(selection.reason.as_deref()?);
    let lang = context.lang;
    let Some(kind) = selection_kind(selection, reason) else { return Some(reason.into()) };
    let running_on = || context.domain.tasks.get(task).and_then(|task| account_text(task, context)).or_else(|| effective.map(str::to_owned));
    match kind {
        SystemSelection::AsRequested => None,
        SystemSelection::Substituted => Some(match running_on() {
            Some(place) => tf!(lang, "The requested model is unavailable: running on {place}", "El modelo solicitado no está disponible: va en {place}", place = place),
            None => t!(lang, "The requested model is unavailable", "El modelo solicitado no está disponible").into(),
        }),
        SystemSelection::Unavailable(provider) => {
            let head = super::provider_unavailable::head_for(provider, context);
            Some(match running_on() {
                Some(place) => tf!(lang, "{head}: running on {place}", "{head}: va en {place}", head = head, place = place),
                None => head,
            })
        }
    }
}

/// The one line about the task's model: the one in use, its node's while it runs and the launch's
/// otherwise, by name, with the effort in the reader's language.
fn model_fact(task: &Task, running: Option<&str>, context: &RenderContext<'_>) -> Option<Fact> {
    let lang = context.lang;
    let effective = context.index.task_selection(&task.id).and_then(|selection| selection.effective.as_ref());
    let model = running.map(str::to_owned)
        .or_else(|| effective.map(|selection| selection.model.model.clone()))
        .or_else(|| task.model.as_ref().map(|launched| launched.model.clone()))
        .map(|model| model_name(&model));
    let effort = context.live.task_options.get(&task.id.0).and_then(|options| options.effort.as_deref())
        .or_else(|| effective.and_then(|selection| selection.reasoning_effort.as_deref()))
        .map(|effort| effort_label(effort, lang));
    let (label, value) = match (model, effort) {
        (Some(model), Some(effort)) => (t!(lang, "Model", "Modelo"), format!("{model} · {}", effort.to_lowercase())),
        (Some(model), None) => (t!(lang, "Model", "Modelo"), model),
        (None, Some(effort)) => (t!(lang, "Effort", "Esfuerzo"), effort),
        (None, None) => return None,
    };
    Some(Fact { kind: None, label: label.into(), value, tone: None, link: None })
}

/// Why the provider asked for could not take the task, the one reason the detail keeps beside the model.
fn unavailable_provider_fact(task: &Task, context: &RenderContext<'_>) -> Option<Fact> {
    let selection = context.index.task_selection(&task.id)?;
    let reason = without_launch_diagnostic(selection.reason.as_deref()?);
    if !matches!(selection_kind(selection, reason), Some(SystemSelection::Unavailable(_))) {
        return None;
    }
    let provider = super::accounts::provider_name(task.provider);
    let value = selection_sentence(selection, Some(provider), &task.id, context)?;
    Some(Fact { kind: None, label: t!(context.lang, "Reason", "Motivo").into(), value, tone: None, link: None })
}

/// A Claude model by its family, «Opus»; a GPT one as «GPT-5.5 Codex»; any other id is its name.
fn model_name(model: &str) -> String {
    use alondra_core::model_label::{launched_model_label, model_family};
    if model.starts_with("claude-") || !model.contains(['-', '.']) {
        return launched_model_label(&model_family(model));
    }
    let Some(rest) = model.strip_prefix("gpt-") else { return model.to_owned() };
    let mut parts = rest.split('-');
    let version = format!("GPT-{}", parts.next().unwrap_or_default());
    parts.fold(version, |name, part| format!("{name} {}", launched_model_label(part)))
}

fn task_model_presentation(task: &TaskId, context: &RenderContext<'_>) -> Option<super::TaskModelPresentation> {
    let selection = context.index.task_selection(task)?;
    let model_name = |model: &alondra_core::model_selection::ModelKey, effort: Option<&str>| {
        let provider = super::accounts::provider_name(model.provider);
        match effort { Some(effort) => format!("{provider} · {} · {effort}", model.model), None => format!("{provider} · {}", model.model) }
    };
    let requested = selection.requested.as_ref().map(|model| model_name(model, selection.requested_reasoning_effort.as_deref()))
        .unwrap_or_else(|| t!(context.lang, "Automatic", "Automático").into());
    let effective = selection.effective.as_ref().map(|selection| model_name(&selection.model, selection.reasoning_effort.as_deref()));
    let pending = context.index.pending_task_selection(task);
    let reason = match pending {
        Some(pending) => Some(match pending.reason.as_str() {
            "User changed model selection" | "User requested a selection change" => t!(context.lang, "Model change requested", "Cambio de modelo solicitado").into(),
            _ => pending.reason.clone(),
        }),
        None => selection_sentence(selection, effective.as_deref(), task, context),
    };
    Some(super::TaskModelPresentation {
        requested, effective,
        pending: pending.map(|pending| format!("{} · {}", model_name(&pending.model.model, pending.model.reasoning_effort.as_deref()), pending.account.account)),
        reason,
    })
}

fn role_label(role: Option<alondra_domain_model::ExecutionRole>, lang: super::Lang) -> &'static str {
    use alondra_domain_model::ExecutionRole;
    match role {
        Some(ExecutionRole::Author) => t!(lang, "Author", "Autor"),
        Some(ExecutionRole::Implementer) => t!(lang, "Implementer", "Implementador"),
        Some(ExecutionRole::Validator) => t!(lang, "Validator", "Validador"),
        None => t!(lang, "Agent", "Agente"),
    }
}

/// How the task goes in stages and what each of its executions did: the orchestrator's choice and
/// why, the change of role it owes, and the role, model and cost of every execution. Nothing for a
/// task the orchestrator made no such choice for.
fn stage_facts(task: &Task, context: &RenderContext<'_>) -> Vec<Fact> {
    let stages = &task.stages;
    let lang = context.lang;
    if !stages.staged && stages.reason.is_none() {
        return vec![];
    }
    let fact = |label: String, value: String, tone: Option<Tone>| Fact { kind: None, label, value, tone, link: None };
    let mut facts = vec![];
    if let Some(reason) = &stages.reason {
        let choice = if stages.staged {
            t!(lang, "One agent per stage", "Un agente por etapa")
        } else {
            t!(lang, "One agent", "Un solo agente")
        };
        facts.push(fact(t!(lang, "Chosen", "Elegido").into(), format!("{choice} · {reason}"), None));
    }
    if let Some(handover) = &stages.handover {
        let who = role_label(Some(handover.to), lang);
        let (value, tone) = if handover.refused {
            (tf!(lang, "{who} · did not start: waits for you", "{who} · no arrancó: te espera", who = who), Some(Tone::Warning))
        } else if handover.transition.is_some() {
            (tf!(lang, "{who} · starting once the current agent rests", "{who} · arranca en cuanto el agente actual quede en reposo", who = who), None)
        } else {
            (tf!(lang, "{who} · about to start", "{who} · a punto de arrancar", who = who), None)
        };
        facts.push(fact(t!(lang, "Next", "Siguiente").into(), value, tone));
    }
    let costs = context.live.run_costs.get(&task.id.0);
    let first = stages.runs.len().saturating_sub(MAX_SHOWN_RUNS);
    for (n, run) in stages.runs.iter().enumerate().skip(first) {
        let mut parts = vec![];
        if let Some(model) = &run.model {
            parts.push(alondra_core::model_label::launched_model_label(&model.model));
        }
        let provider = super::accounts::provider_name(run.provider);
        parts.push(match &run.account {
            Some(account) => {
                let named = context.index.accounts().iter().find(|status| status.provider == run.provider && status.id == *account);
                format!("{provider} · {}", named.map_or_else(|| account.as_str().to_owned(), |status| status.name.clone()))
            }
            None => provider.to_owned(),
        });
        if let Some(&cents) = costs.and_then(|costs| costs.get(&run.agent.0)) {
            parts.push(super::task_node::cost(cents, lang));
        }
        if parts.is_empty() {
            parts.push(t!(lang, "Model not recorded", "Modelo sin registrar").into());
        }
        facts.push(fact(format!("{}. {}", n + 1, role_label(run.role, lang)), parts.join(" · "), None));
    }
    facts
}

/// The most executions a task's detail lists: the latest ones.
const MAX_SHOWN_RUNS: usize = 12;

/// Why the task went on in a new session.
fn fresh_session(cause: &alondra_domain_model::FreshSessionCause, provider: &str, lang: super::Lang) -> String {
    use alondra_domain_model::FreshSessionCause as Cause;
    match cause {
        Cause::ProfileFolderMissing => t!(lang, "New session: the account's Claude folder no longer exists", "Sesión nueva: la carpeta de Claude de la cuenta ya no existe").into(),
        Cause::ProfileRecreated => t!(lang, "New session: the account's Claude folder was created again and lost the earlier one", "Sesión nueva: la carpeta de Claude de la cuenta se creó de nuevo y perdió la anterior").into(),
        Cause::ProfileNotShared => t!(lang, "New session: the account keeps its Claude sessions apart from the shared folder", "Sesión nueva: la cuenta guarda sus sesiones de Claude aparte de la carpeta compartida").into(),
        Cause::TranscriptDeleted => t!(lang, "New session: the history of the earlier one was deleted", "Sesión nueva: el historial de la anterior se borró").into(),
        Cause::WorktreeRecreatedFromBranch => t!(lang, "New session: its work folder was deleted and Alondra recreated it from its branch", "Sesión nueva: su carpeta de trabajo se borró y Alondra la recreó desde su rama").into(),
        Cause::WorktreeRecreatedFromBase { base } => tf!(lang, "New session: its work folder and its branch were deleted; Alondra recreated it from {base}", "Sesión nueva: su carpeta de trabajo y su rama se borraron; Alondra la recreó desde {base}"),
        Cause::ResumedSessionNeverStarted => t!(lang, "New session: Claude did not start in the earlier one", "Sesión nueva: Claude no arrancaba en la anterior").into(),
        Cause::ConversationGone => tf!(lang, "New session: {provider} no longer had the conversation of the earlier one", "Sesión nueva: {provider} ya no tenía la conversación de la anterior"),
        Cause::SessionRefused { cause } => {
            let cause = startup_cause(cause, lang);
            tf!(lang, "New session: {provider} refused to resume the earlier one ({cause})", "Sesión nueva: {provider} no aceptó reanudar la anterior ({cause})")
        }
        Cause::ResumedSessionEndedWithoutCause { cause } => {
            let cause = startup_cause(cause, lang);
            tf!(lang, "New session: the earlier one ended without {provider} giving a cause ({cause})", "Sesión nueva: la anterior terminó sin que {provider} diera una causa ({cause})")
        }
    }
}

/// A host's cause for ending before its session opened, as a short note in the viewer's language.
pub(crate) fn startup_cause(cause: &alondra_domain_model::StartupCause, lang: super::Lang) -> String {
    use alondra_domain_model::StartupCause as Cause;
    match cause {
        Cause::ProviderReason { reason } => reason.clone(),
        Cause::ProviderError { code } => tf!(lang, "error {code}", "error {code}"),
        Cause::ExitStatus { code } => tf!(lang, "exit status {code}", "código de salida {code}"),
        Cause::Signal { signal } => tf!(lang, "signal {signal}", "señal {signal}"),
    }
}
