//! The ended groups of the Tasks list and the search.
use super::*;

const NOW: &str = "2026-11-29T20:00:00";

/// A domain with no task, to which each case adds its own requests.
fn empty() -> (DomainState, Task) {
    let mut state = fixture();
    let template = state.tasks.remove(&"t-1".into()).unwrap();
    state.requests.clear();
    state.agents.clear();
    state.interactions.clear();
    state.revision = 5;
    (state, template)
}

fn task(state: &mut DomainState, template: &Task, id: &str, request: &str, title: &str, task_state: TaskState) {
    let mut task = template.clone();
    (task.id, task.request_id, task.title, task.state) = (id.into(), request.into(), title.into(), task_state);
    task.final_presentation = None;
    state.tasks.insert(task.id.clone(), task);
}

/// A request with a title and one task per state; with no state it is withdrawn.
fn request(state: &mut DomainState, template: &Task, id: &str, tasks: &[TaskState]) {
    let mut request = Request::new(id.into(), format!("Ask {id}"));
    request.title = Some(format!("Ask {id}"));
    request.closed = tasks.iter().all(|state| state.terminal());
    request.withdrawn = tasks.is_empty();
    state.requests.insert(request.id.clone(), request);
    for (index, task_state) in tasks.iter().enumerate() {
        task(state, template, &format!("{id}-{index}"), id, &format!("Task {index} of {id}"), *task_state);
    }
}

fn view(state: &DomainState, live: &LiveSnapshot, lang: Lang, key: &str) -> View {
    render(state, live, Client::Mac, lang, key, NOW)
}

fn section<'a>(view: &'a View, id: &str) -> &'a Section {
    view.sections.iter().find(|section| section.id == id).unwrap_or_else(|| panic!("no section {id}: {view:?}"))
}

fn rows(section: &Section) -> Vec<&Row> {
    section.items.iter().filter_map(|item| match item { Item::Row(row) => Some(row), _ => None }).collect()
}

fn listed(state: &DomainState, live: &LiveSnapshot, key: &str, group: &str) -> Vec<String> {
    rows(section(&view(state, live, Lang::En, key), group)).iter().map(|row| row.id.trim_end_matches(":ended").to_owned()).collect()
}

fn ended_at(row: &Row) -> Option<&str> {
    match &row.trailing { Some(Trailing::Time { at, .. }) => Some(at), _ => None }
}

fn two_groups() -> DomainState {
    use TaskState::{Cancelled, Done};
    let (mut state, template) = empty();
    request(&mut state, &template, "r-a", &[Done]);
    request(&mut state, &template, "r-b", &[Cancelled]);
    request(&mut state, &template, "r-c", &[Done, Cancelled]);
    request(&mut state, &template, "r-d", &[Cancelled, Cancelled]);
    state
}

// spec: task-lists/finished-sections/two-folded-groups
#[test]
fn delivered_and_cancelled_come_folded_after_active() {
    let view = view(&two_groups(), &LiveSnapshot::default(), Lang::En, "tasks");
    let ids: Vec<&str> = view.sections.iter().map(|section| section.id.as_str()).collect();
    assert_eq!(ids, ["scheduled", "active", "finished", "cancelled"]);
    for (id, title) in [("finished", "Delivered"), ("cancelled", "Cancelled")] {
        let group = section(&view, id);
        assert_eq!((group.title.as_deref(), group.count, group.collapsed, group.items.len()), (Some(title), Some(2), true, 0));
        let more = group.more.as_ref().unwrap();
        assert_eq!((more.key.as_str(), more.remaining), (format!("tasks?section={id}&after=0").as_str(), 2));
    }
}

// spec: task-lists/finished-sections/titles-in-spanish
#[test]
fn the_two_groups_are_titled_in_spanish() {
    let view = view(&two_groups(), &LiveSnapshot::default(), Lang::Es, "tasks");
    assert_eq!(section(&view, "finished").title.as_deref(), Some("Entregadas"));
    assert_eq!(section(&view, "cancelled").title.as_deref(), Some("Canceladas"));
}

// spec: task-lists/finished-sections/group-of-a-request
#[test]
fn a_request_is_delivered_when_one_of_its_ended_tasks_was() {
    use TaskState::{Cancelled, Done, Running};
    for (tasks, expected) in [
        (&[Done][..], "finished"),
        (&[Done, Cancelled, Cancelled], "finished"),
        (&[Cancelled, Cancelled], "cancelled"),
        (&[], "cancelled"),
        (&[Running, Done], "finished"),
        (&[Running, Cancelled], "cancelled"),
    ] {
        let (mut state, template) = empty();
        request(&mut state, &template, "r-x", tasks);
        for group in ["finished", "cancelled"] {
            let found = listed(&state, &LiveSnapshot::default(), &format!("tasks?section={group}&after=0"), group);
            assert_eq!(found.is_empty(), group != expected, "{tasks:?} in {group}: {found:?}");
        }
    }
}

fn delivered(requests: &[(&str, Option<&str>, &[Option<&str>])]) -> (DomainState, LiveSnapshot) {
    let (mut state, template) = empty();
    let mut live = LiveSnapshot::default();
    for (id, asked, ended) in requests {
        request(&mut state, &template, id, &vec![TaskState::Done; ended.len()]);
        if let Some(asked) = asked {
            live.request_times.insert((*id).into(), (*asked).into());
        }
        for (index, at) in ended.iter().enumerate() {
            if let Some(at) = at {
                live.task_since.insert(format!("{id}-{index}"), (*at).into());
            }
        }
    }
    (state, live)
}

const FINISHED: &str = "tasks?section=finished&after=0";

/// Three delivered requests and two cancelled ones, each of one task, that ended on different days.
pub(super) fn ended_on_different_days() -> (DomainState, LiveSnapshot) {
    let (mut state, template) = empty();
    let mut live = LiveSnapshot::default();
    for (id, title, ended, at) in [
        ("r-csv", "Export the orders to CSV", TaskState::Done, "2026-11-28T10:00:00Z"),
        ("r-refund", "Refund part of an order", TaskState::Done, "2026-11-30T07:00:00Z"),
        ("r-search", "Search the orders by city", TaskState::Done, "2026-11-25T10:00:00Z"),
        ("r-fax", "Send the invoices by fax", TaskState::Cancelled, "2026-11-20T10:00:00Z"),
        ("r-print", "Print the order twice", TaskState::Cancelled, "2026-11-29T10:00:00Z"),
    ] {
        request(&mut state, &template, id, &[ended]);
        state.requests.get_mut(&id.into()).unwrap().title = Some(title.into());
        state.tasks.get_mut(&format!("{id}-0").as_str().into()).unwrap().title = title.into();
        live.task_since.insert(format!("{id}-0"), at.into());
    }
    (state, live)
}

// spec: task-lists/finished-sections/newest-ended-first
#[test]
fn each_group_lists_the_request_that_ended_last_first() {
    let (state, live) = delivered(&[
        ("r-old", Some("2026-11-04T09:00:00"), &[Some("2026-11-29T18:00:00")]),
        ("r-mid", Some("2026-11-28T08:00:00"), &[Some("2026-11-28T10:00:00")]),
        ("r-new", Some("2026-11-29T07:00:00"), &[Some("2026-11-29T09:00:00")]),
    ]);
    assert_eq!(listed(&state, &live, FINISHED, "finished"), ["r-old", "r-new", "r-mid"]);
}

// spec: task-lists/finished-sections/ended-is-the-last-task
#[test]
fn a_request_ends_with_its_last_task_and_its_row_shows_it() {
    let (state, live) = delivered(&[("r-x", Some("2026-11-20T10:00:00"), &[Some("2026-11-29T10:00:00"), Some("2026-11-29T12:00:00")])]);
    for client in [Client::Ios, Client::Mac, Client::Tui] {
        let view = render(&state, &live, client, Lang::En, FINISHED, NOW);
        assert_eq!(ended_at(rows(section(&view, "finished"))[0]), Some("2026-11-29T12:00:00"), "{client:?}");
    }
}

// spec: task-lists/finished-sections/no-recorded-end
#[test]
fn a_request_with_no_recorded_end_goes_by_when_it_was_asked() {
    let (state, live) = delivered(&[
        ("r-y", Some("2026-11-01T10:00:00"), &[Some("2026-11-09T10:00:00")]),
        ("r-x", Some("2026-11-10T10:00:00"), &[None]),
    ]);
    assert_eq!(listed(&state, &live, FINISHED, "finished"), ["r-x", "r-y"]);
    let view = view(&state, &live, Lang::En, FINISHED);
    assert_eq!(ended_at(rows(section(&view, "finished"))[0]), Some("2026-11-10T10:00:00"));
}

// spec: task-lists/finished-sections/same-moment-by-id
#[test]
fn requests_that_ended_at_the_same_moment_go_by_their_id() {
    let (state, live) = delivered(&[("r-b", None, &[Some("2026-11-29T12:00:00")]), ("r-a", None, &[Some("2026-11-29T12:00:00")])]);
    assert_eq!(listed(&state, &live, FINISHED, "finished"), ["r-a", "r-b"]);
}

// spec: task-lists/finished-sections/pages-of-twenty
#[test]
fn each_group_opens_twenty_requests_at_a_time() {
    for (group, task_state, after, shown, more) in [
        ("finished", TaskState::Done, 0, 1..=20, Some(("tasks?section=finished&after=20", 25))),
        ("finished", TaskState::Done, 40, 41..=45, None),
        ("cancelled", TaskState::Cancelled, 20, 21..=40, Some(("tasks?section=cancelled&after=40", 5))),
    ] {
        let (mut state, template) = empty();
        let mut live = LiveSnapshot::default();
        for place in 1..=45 {
            let id = format!("r-{:02}", 46 - place);
            request(&mut state, &template, &id, &[task_state]);
            live.task_since.insert(format!("{id}-0"), format!("2026-11-29T10:{:02}:00", 60 - place));
        }
        let key = format!("tasks?section={group}&after={after}");
        let expected: Vec<String> = shown.map(|place| format!("r-{:02}", 46 - place)).collect();
        assert_eq!(listed(&state, &live, &key, group), expected, "{key}");
        let view = view(&state, &live, Lang::En, &key);
        assert_eq!(section(&view, group).more.as_ref().map(|more| (more.key.as_str(), more.remaining)), more, "{key}");
    }
}

// spec: task-lists/finished-sections/unknown-group
#[test]
fn a_page_of_a_group_that_does_not_exist_is_refused() {
    let state = two_groups();
    let live = LiveSnapshot::default();
    let index = alondra_domain_model::ReadIndex::build(&state);
    let refused = build("tasks?section=delivered&after=0", RenderContext { domain: &state, index: &index, live: &live,
        client: Client::Tui, lang: Lang::En, transport: Transport::Loopback, cursor: "c", rendered_at: NOW });
    assert_eq!(refused.err(), Some(BuildError::InvalidKey));
}

// spec: task-lists/finished-sections/clear-from-either-group
#[test]
fn clearing_ended_work_is_offered_from_either_group() {
    let view = view(&two_groups(), &LiveSnapshot::default(), Lang::En, "tasks");
    for group in ["finished", "cancelled"] {
        assert!(section(&view, group).actions.iter().any(|action| action.id.starts_with("clear_completed:view@")), "{group}");
    }
}

fn titled(titles: &[&str]) -> (DomainState, Task) {
    let (mut state, template) = empty();
    for (index, title) in titles.iter().enumerate() {
        let id = format!("t-{index:03}");
        task(&mut state, &template, &id, &format!("r-{index:03}"), title, TaskState::Done);
    }
    (state, template)
}

fn results(view: &View) -> Vec<String> {
    view.sections.iter().filter(|section| section.id == "results").flat_map(rows).map(|row| row.title.clone()).collect()
}

// spec: task-lists/search/fewer-than-three-letters
#[test]
fn under_three_letters_nothing_is_searched() {
    let (mut state, _) = titled(&["ab tui"]);
    let mut live = LiveSnapshot { search_matches: Some(vec!["a-1".into()]), ..LiveSnapshot::default() };
    state.tasks.get_mut(&"t-000".into()).unwrap().agent_id = Some("a-1".into());
    live.task_since.insert("t-000".into(), NOW.into());
    for (lang, key, notice) in [
        (Lang::Es, "search", "Escribe al menos 3 letras para buscar"),
        (Lang::Es, "search?q=%20ab", "Escribe al menos 3 letras para buscar"),
        (Lang::En, "search?q=ab", "Type at least 3 letters to search"),
    ] {
        let view = view(&state, &live, lang, key);
        assert!(results(&view).is_empty(), "{key}: {view:?}");
        assert_eq!(view.empty.map(|empty| empty.text).as_deref(), Some(notice), "{key}");
    }
}

// spec: task-lists/search/title-in-any-case
#[test]
fn a_match_is_the_text_inside_a_title_in_any_case() {
    let (state, _) = titled(&["Pulir la TUI", "tui search", "Inbox cards"]);
    let mut found = results(&view(&state, &LiveSnapshot::default(), Lang::En, "search?q=Tui"));
    found.sort();
    assert_eq!(found, ["Pulir la TUI", "tui search"]);
}

// spec: task-lists/search/newest-first
#[test]
fn matches_are_listed_by_when_each_task_last_changed_state() {
    let (mut state, _) = titled(&["tui a", "tui b", "tui c", "tui archived"]);
    state.tasks.get_mut(&"t-003".into()).unwrap().archived = true;
    let mut live = LiveSnapshot::default();
    for (task, at) in [("t-000", "2026-11-29T10:00:00"), ("t-001", "2026-11-27T10:00:00"), ("t-002", "2026-11-28T10:00:00")] {
        live.task_since.insert(task.into(), at.into());
    }
    live.request_times.insert("r-003".into(), "2026-11-28T12:00:00".into());
    assert_eq!(results(&view(&state, &live, Lang::En, "search?q=tui")), ["tui a", "tui archived", "tui c", "tui b"]);
}

fn numbered(count: usize) -> (DomainState, LiveSnapshot) {
    let titles: Vec<String> = (0..count).map(|index| format!("tarea {index:03}")).collect();
    let (state, _) = titled(&titles.iter().map(String::as_str).collect::<Vec<_>>());
    let live = LiveSnapshot {
        task_since: (0..count).map(|index| (format!("t-{index:03}"), format!("2026-11-29T{:02}:{:02}:00", index / 60, index % 60))).collect(),
        ..LiveSnapshot::default()
    };
    (state, live)
}

// spec: task-lists/search/fifty-most-recent
#[test]
fn more_than_fifty_matches_show_the_fifty_most_recent_and_how_many_there_are() {
    let (state, live) = numbered(120);
    let expected: Vec<String> = (70..120).rev().map(|index| format!("tarea {index:03}")).collect();
    for (lang, heading) in [(Lang::Es, "Las 50 más recientes de 120 resultados"), (Lang::En, "The 50 most recent of 120 results")] {
        let view = view(&state, &live, lang, "search?q=tarea");
        assert_eq!(results(&view), expected);
        let group = section(&view, "results");
        assert_eq!(group.title.as_deref(), Some(heading));
        assert!(group.more.is_none());
    }
}

// spec: task-lists/search/count-up-to-fifty
#[test]
fn up_to_fifty_matches_the_heading_says_how_many() {
    for (count, lang, heading) in [(1, Lang::Es, "1 resultado encontrado"), (50, Lang::Es, "50 resultados encontrados"), (7, Lang::En, "7 results found")] {
        let (state, live) = numbered(count);
        assert_eq!(section(&view(&state, &live, lang, "search?q=tarea"), "results").title.as_deref(), Some(heading));
    }
}

// spec: task-lists/search/no-match
#[test]
fn a_search_that_matches_nothing_says_so() {
    let (state, _) = titled(&["Inbox cards"]);
    let view = view(&state, &LiveSnapshot::default(), Lang::Es, "search?q=zzz");
    assert_eq!(view.empty.map(|empty| empty.text).as_deref(), Some("No se encontraron resultados"));
}

// spec: task-lists/search/conversation-matches
#[test]
fn a_task_whose_conversation_holds_the_text_is_listed_once() {
    let (mut state, _) = titled(&["Fix the inbox", "payload limits"]);
    for (task, agent) in [("t-000", "a-fix"), ("t-001", "a-limits")] {
        state.tasks.get_mut(&task.into()).unwrap().state = TaskState::Running;
        state.tasks.get_mut(&task.into()).unwrap().agent_id = Some(agent.into());
        state.agents.insert(agent.into(), Agent { id: agent.into(), name: agent.into(), phase: NodePhase::ThroughSdk, since: 0 });
    }
    let live = LiveSnapshot { search_matches: Some(vec!["a-fix".into(), "a-limits".into()]), ..LiveSnapshot::default() };
    let mut found = results(&view(&state, &live, Lang::En, "search?q=payload"));
    found.sort();
    assert_eq!(found, ["Fix the inbox", "payload limits"]);
}

const OWNED: [(&str, &str); 2] = [("task_lists.rs", include_str!("task_lists.rs")), ("search.rs", include_str!("search.rs"))];

// spec: task-lists/boundary/builders-reach-nothing-outside
#[test]
fn the_list_and_search_builders_reach_nothing_outside() {
    for (file, source) in OWNED {
        for forbidden in ["std::fs", "std::process", "std::net", "std::thread"] {
            assert!(!source.contains(forbidden), "{file} uses {forbidden}");
        }
    }
}
