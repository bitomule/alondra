//! The Tasks list: the active tasks in their blocks, and the ended requests in two folded groups,
//! Delivered and Cancelled, with the request that ended last first.
use super::{
    task_state::{self, Block},
    BuildError, Icon, Item, Notice, RenderContext, Style, TimeFormat, Tone, Trailing, View,
    action_id::Verb, common, tasks::{Forest, append_fact, entry_row, group_row, orchestrator_asks, request_items, request_name, request_state}, text::t,
};
use alondra_domain_model::{DomainState, Request, RequestId, Tally, Task, TaskId, TaskState};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};

const PAGE: usize = 20;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Bucket {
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

pub(super) fn bucket_of(task: &Task, buckets: &BTreeMap<&RequestId, Bucket>) -> Bucket {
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

/// One entry of the active list: a task alone, or a request with a real title and several tasks under its header.
enum Entry<'a> {
    Task(&'a Task),
    Group(&'a Request, Vec<&'a Task>),
    /// A request the orchestrator has not split into tasks yet.
    Request(&'a Request),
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
    let mut with_tasks: BTreeSet<&RequestId> = domain.tasks.values().map(|task| &task.request_id).collect();
    for request in domain.requests.values()
        .filter(|request| buckets.get(&request.id) == Some(&Bucket::Active) && with_tasks.insert(&request.id)) {
        entries.push(Entry::Request(request));
    }
    let lead = |entry: &Entry<'_>| -> (Tally, Order) {
        let tasks = match entry {
            Entry::Task(task) => vec![*task],
            Entry::Group(_, tasks) => tasks.clone(),
            Entry::Request(request) => {
                let since = context.live.request_times.get(&request.id.0).cloned();
                let (block, tally) = if orchestrator_asks(context) { (Block::ForYou, Tally::NeedsYou) } else { (Block::InProgress, Tally::Working) };
                return (tally, order(block, None, since));
            }
        };
        tasks.iter().map(|task| {
            let presentation = &shown[&task.id];
            (presentation.tally(), order_of(presentation))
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
            by_block.entry(shown[&task.id].tally()).or_default().push(task);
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
            Tally::Queued => ("block:queued", t!(context.lang, "Queued", "En cola")),
            Tally::Paused => ("block:paused", t!(context.lang, "Paused", "En pausa")),
            Tally::Waiting => ("block:waiting", t!(context.lang, "Waiting", "En espera")),
        };
        let mut row = common::row(id, "", Icon::Task, title.into(), None);
        row.link = None;
        if block == Tally::Queued {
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
                Entry::Request(request) => {
                    let mut line = common::row(&request.id.0, &format!("request:{}", request.id), Icon::Mission,
                        request_name(request), Some(request_state(request, &[], context).into()));
                    line.depth = 1;
                    line.trailing = context.live.request_times.get(&request.id.0)
                        .map(|at| Trailing::Time { at: at.clone(), format: super::TimeFormat::Relative });
                    line.link = None;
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

/// Where a task goes inside its block: what needs the user longest waiting first; what works most recently active
/// first; the queue by its place, then the rest most recent first.
fn order_of(presentation: &task_state::Presentation) -> Order {
    order(presentation.block(), presentation.queue(), presentation.since().map(str::to_owned))
}

fn order(block: Block, queue: Option<usize>, at: Option<String>) -> Order {
    match (block, queue) {
        (Block::ForYou, _) => (0, 0, at.unwrap_or_else(|| "~".into()), Reverse(String::new())),
        (Block::Waiting, Some(place)) => (0, place, String::new(), Reverse(String::new())),
        _ => (1, 0, String::new(), Reverse(at.unwrap_or_default())),
    }
}

/// Local ISO times of one Mac compare as text.
type Order = (u8, usize, String, Reverse<String>);

/// A group of ended work: Delivered holds the requests with a delivered task, Cancelled the others.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Ended {
    Delivered,
    Cancelled,
}

impl Ended {
    const ALL: [Self; 2] = [Self::Delivered, Self::Cancelled];

    fn id(self) -> &'static str {
        match self {
            Self::Delivered => "finished",
            Self::Cancelled => "cancelled",
        }
    }

    fn title(self, lang: super::Lang) -> &'static str {
        match self {
            Self::Delivered => t!(lang, "Delivered", "Entregadas"),
            Self::Cancelled => t!(lang, "Cancelled", "Canceladas"),
        }
    }

    fn of(tasks: &[&Task]) -> Self {
        if tasks.iter().any(|task| task.state == TaskState::Done) { Self::Delivered } else { Self::Cancelled }
    }
}

/// One request listed in a group of ended work, with when it ended: when its last task last changed state,
/// or when it was asked with no change recorded.
struct EndedRequest<'a> {
    request: &'a Request,
    ended: Option<&'a String>,
}

/// The ended requests of each group, the one that ended last first.
fn ended_requests<'a>(forest: &Forest<'a>, buckets: &BTreeMap<&RequestId, Bucket>, context: &RenderContext<'a>)
    -> [Vec<EndedRequest<'a>>; 2] {
    let mut groups: [Vec<EndedRequest<'a>>; 2] = Default::default();
    let live = context.live;
    for request in context.domain.requests.values() {
        let tasks = forest.tasks_of(&request.id);
        if buckets.get(&request.id) != Some(&Bucket::Finished) && tasks.is_empty() { continue; }
        let ended = tasks.iter().filter_map(|task| live.task_since.get(&task.id.0)).max()
            .or_else(|| live.request_times.get(&request.id.0));
        groups[Ended::of(tasks) as usize].push(EndedRequest { request, ended });
    }
    for group in &mut groups {
        group.sort_by_key(|entry| (Reverse(entry.ended), &entry.request.id));
    }
    groups
}

/// The section of Tasks that lists each task; a cleared one is in none.
pub(super) fn sections_of<'a>(context: &RenderContext<'a>) -> BTreeMap<&'a TaskId, &'static str> {
    let buckets = request_buckets(context.domain);
    let forest = Forest::new(context.domain, Bucket::Finished, &buckets);
    context.domain.tasks.values()
        .filter_map(|task| match bucket_of(task, &buckets) {
            Bucket::Active => Some((&task.id, "active")),
            Bucket::Finished => Some((&task.id, Ended::of(forest.tasks_of(&task.request_id)).id())),
            Bucket::Cleared => None,
        })
        .collect()
}

fn ended_items(entry: &EndedRequest<'_>, forest: &Forest<'_>, context: &RenderContext<'_>) -> Vec<Item> {
    let mut items = request_items(entry.request, forest, context);
    for item in &mut items {
        if let Item::Row(row) = item {
            row.trailing = entry.ended.map(|at| Trailing::Time { at: at.clone(), format: TimeFormat::Relative });
        }
    }
    items
}

fn page_of(key: &str) -> Result<Option<(&str, usize)>, BuildError> {
    if key == "tasks" {
        return Ok(None);
    }
    let tail = key.strip_prefix("tasks?section=").ok_or(BuildError::InvalidKey)?;
    let (section, after) = tail.split_once("&after=").ok_or(BuildError::InvalidKey)?;
    if section != "active" && !Ended::ALL.iter().any(|group| group.id() == section) {
        return Err(BuildError::InvalidKey);
    }
    Ok(Some((section, after.parse().map_err(|_| BuildError::InvalidKey)?)))
}

pub(super) fn list(key: &str, context: &RenderContext<'_>) -> Result<View, BuildError> {
    let page = page_of(key)?;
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
    let (items, count) = active_items(&buckets, context);
    let mut active = common::section("active", Some(t!(context.lang, "Active", "Activas").into()), items);
    active.count = Some(count);
    view.sections.push(active);
    let forest = Forest::new(context.domain, Bucket::Finished, &buckets);
    for (group, requests) in Ended::ALL.into_iter().zip(ended_requests(&forest, &buckets, context)) {
        let id = group.id();
        let asked = page.filter(|(part, _)| *part == id);
        let after = asked.map_or(0, |(_, after)| after);
        // Ended work is folded: only its title and count travel, and its rows come when it is opened.
        let folded = asked.is_none();
        let shown: Vec<_> = if folded {
            Vec::new()
        } else {
            requests.iter().skip(after).take(PAGE)
                .flat_map(|entry| ended_items(entry, &forest, context))
                .collect()
        };
        let mut section = common::section(id, Some(group.title(context.lang).into()), shown);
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
        } else if !folded && requests.len() > after + PAGE {
            section.more = Some(super::More {
                key: format!("tasks?section={id}&after={}", after + PAGE),
                remaining: (requests.len() - after - PAGE) as u32,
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

/// The header control that hides everything Delivered and Cancelled list, judged by the rule clearing runs.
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
