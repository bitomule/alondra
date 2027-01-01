//! The terminal's search, the pages of the ended groups and the views the daemon refuses.

use super::screens::{app_on, build_in, rendered, task};
use super::whole_text::{assert_keys, Drawn};
use super::*;
use alondra_domain_model::{DomainState, Request, TaskState};
use alondra_views::{LiveSnapshot, View};

const REFUSAL: &str = "payload_too_large";

struct World {
    domain: DomainState,
    live: LiveSnapshot,
    lang: crate::i18n::Lang,
}

impl World {
    fn new() -> Self {
        let mut domain = DomainState::new("task-lists");
        domain.revision = 1;
        World { domain, live: LiveSnapshot::default(), lang: crate::i18n::Lang::Es }
    }

    /// A request with one task of its own, which last changed state at minute `at`.
    fn add(&mut self, id: &str, title: &str, state: TaskState, at: u32) {
        let (request, task_id) = (format!("r-{id}"), format!("t-{id}"));
        let mut asked = Request::new(request.as_str().into(), title.to_owned());
        asked.closed = state.terminal();
        self.domain.requests.insert(request.as_str().into(), asked);
        self.domain.tasks.insert(task_id.as_str().into(), task(&task_id, &request, None, title, state));
        self.live.task_since.insert(task_id, format!("2026-11-29T{:02}:{:02}:00+00:00", 10 + at / 60, at % 60));
    }

    /// `count` requests in `state`; number 1 is the one that ended last.
    fn ended(&mut self, prefix: &str, count: u32, state: TaskState) {
        for place in 1..=count {
            self.add(&format!("{prefix}{place:02}"), &format!("{prefix} {place:02}"), state, 200 - place);
        }
    }

    fn view(&self, key: &str) -> View {
        build_in(self.lang, &self.domain, &self.live, key)
    }

    fn app(&self) -> App {
        let app = app_on(Screen::Tasks, self.view("tasks"));
        crate::i18n::set_for_this_thread(self.lang);
        app
    }
}

fn asked(app: &App, key: &str) -> usize {
    app.asked_views.borrow().iter().filter(|asked| *asked == key).count()
}

fn press(app: &mut App, code: KeyCode) {
    app.on_key(KeyEvent::new(code, KeyModifiers::NONE));
}

fn type_text(app: &mut App, text: &str) {
    for c in text.chars() {
        press(app, KeyCode::Char(c));
    }
}

/// Answers every page and search the terminal waits for, until it asks nothing more.
fn answer(app: &mut App, world: &World) {
    let mut answered = 0;
    loop {
        let Some(key) = app.asked_views.borrow().get(answered).cloned() else { break };
        answered += 1;
        if let Some(tail) = key.strip_prefix("tasks?section=") {
            let section = tail.split('&').next().unwrap().to_owned();
            app.on_msg(Msg::ViewSection { section, result: Ok(world.view(&key)), key });
        } else if key.starts_with("search?") || app.selected_view_key().as_deref() == Some(&key) {
            app.on_msg(Msg::ViewCard { result: Ok(world.view(&key)), key });
        }
    }
}

/// The id of the marked row, without the block that lists it.
fn selected(app: &App) -> String {
    let key = app.sel.as_ref().map(|key| key.0.clone()).unwrap_or_default();
    serde_json::from_str::<(String, String)>(&key).map_or(key, |(_, row)| row)
}

fn go_to(app: &mut App, id: &str) {
    let quoted = format!("\"{id}\"]");
    let at = app.inbox_keys().iter().position(|key| key.0 == id || key.0.ends_with(&quoted)).unwrap_or_else(|| panic!("no row {id}: {:?}", app.inbox_keys()));
    app.select_row(at as isize);
}

fn open_group(app: &mut App, world: &World, id: &str) {
    go_to(app, &format!("section:{id}"));
    press(app, KeyCode::Enter);
    answer(app, world);
}

fn group_rows(app: &App, id: &str) -> Vec<String> {
    app.shown_home().unwrap().sections.iter().find(|section| section.id == id).map_or_else(Vec::new, |section| {
        section.items.iter().filter_map(|item| match item { alondra_views::Item::Row(row) => Some(row.id.clone()), _ => None }).collect()
    })
}

fn requests(prefix: &str, places: std::ops::RangeInclusive<u32>) -> Vec<String> {
    places.map(|place| format!("r-{prefix}{place:02}")).collect()
}

fn two_matches() -> World {
    let mut world = World::new();
    world.add("pulir", "Pulir la TUI", TaskState::Running, 30);
    world.add("search", "tui search", TaskState::Running, 20);
    world.add("inbox", "Inbox cards", TaskState::Running, 10);
    world
}

fn searched(world: &World, text: &str) -> App {
    let mut app = world.app();
    press(&mut app, KeyCode::Char('/'));
    type_text(&mut app, text);
    answer(&mut app, world);
    app
}

// spec: tui-task-lists/search/nothing-asked-under-three
#[test]
fn under_three_letters_the_list_stays_and_nothing_is_asked() {
    let world = two_matches();
    let mut app = searched(&world, "ab");
    assert!(app.asked_views.borrow().iter().all(|key| !key.starts_with("search")));
    let screen = rendered(&mut app, 140, 40);
    assert!(screen.contains("Inbox cards") && screen.contains("Escribe al menos 3 letras para buscar"), "{screen}");
}

// spec: tui-task-lists/search/results-replace-the-list
#[test]
fn from_three_letters_the_list_shows_the_results_with_the_first_marked() {
    let world = two_matches();
    let mut app = searched(&world, "tui");
    assert_eq!(asked(&app, "search?q=tui"), 1);
    assert_eq!(app.inbox_keys().iter().map(|key| key.0.as_str()).collect::<Vec<_>>(), ["t-pulir", "t-search"]);
    assert_eq!(selected(&app), "t-pulir");
    assert_eq!(app.selected_view_key().as_deref(), Some("task:t-pulir"));
    let screen = rendered(&mut app, 140, 40);
    assert!(!screen.contains("Inbox cards") && screen.contains("Pulir la TUI"), "{screen}");
    assert!(screen.contains("2 RESULTADOS ENCONTRADOS") && !screen.contains("ENCONTRADOS 2"), "{screen}");
}

// spec: tui-task-lists/search/down-walks-results
#[test]
fn down_marks_the_next_result_while_the_line_keeps_taking_letters() {
    let world = two_matches();
    let mut app = searched(&world, "tui");
    press(&mut app, KeyCode::Down);
    assert_eq!(selected(&app), "t-search");
    assert_eq!(app.selected_view_key().as_deref(), Some("task:t-search"));
    assert_eq!(app.search.as_ref().map(Search::query).as_deref(), Some("tui"));
    type_text(&mut app, " ");
    type_text(&mut app, "s");
    assert_eq!(app.search.as_ref().map(Search::query).as_deref(), Some("tui s"));
}

// spec: tui-task-lists/search/up-walks-results
#[test]
fn up_marks_the_previous_result() {
    let world = two_matches();
    let mut app = searched(&world, "tui");
    press(&mut app, KeyCode::Down);
    press(&mut app, KeyCode::Up);
    assert_eq!(selected(&app), "t-pulir");
    assert_eq!(app.selected_view_key().as_deref(), Some("task:t-pulir"));
}

// spec: tui-task-lists/search/closing-selects-the-task
#[test]
fn enter_or_escape_closes_with_the_marked_task_selected() {
    for key in [KeyCode::Enter, KeyCode::Esc] {
        let world = two_matches();
        let mut app = searched(&world, "tui");
        press(&mut app, KeyCode::Down);
        press(&mut app, key);
        assert!(app.search.is_none(), "{key:?}");
        assert_eq!(app.selected_view_key().as_deref(), Some("task:t-search"), "{key:?}");
        let screen = rendered(&mut app, 140, 40);
        assert!(screen.contains("Inbox cards"), "the list shows Tasks: {screen}");
        assert_eq!(selected(&app), "t-search", "{key:?}");
    }
}

// spec: tui-task-lists/search/selects-inside-a-folded-group
#[test]
fn a_task_in_a_later_page_of_a_folded_group_is_reached() {
    let mut world = World::new();
    world.ended("hecha", 45, TaskState::Done);
    world.domain.tasks.get_mut(&"t-hecha30".into()).unwrap().title = "vieja".into();
    let mut app = searched(&world, "vieja");
    press(&mut app, KeyCode::Enter);
    answer(&mut app, &world);
    assert!(app.open_sections.contains("finished"));
    assert_eq!(group_rows(&app, "finished"), requests("hecha", 1..=40));
    assert_eq!(selected(&app), "r-hecha30");
}

// spec: tui-task-lists/search/cleared-task-keeps-the-detail
#[test]
fn a_cleared_task_stays_in_the_detail_while_the_list_keeps_its_place() {
    let mut world = two_matches();
    world.add("old", "antigua", TaskState::Done, 1);
    world.domain.tasks.get_mut(&"t-old".into()).unwrap().archived = true;
    let mut app = world.app();
    go_to(&mut app, "t-pulir");
    press(&mut app, KeyCode::Char('/'));
    type_text(&mut app, "antigua");
    answer(&mut app, &world);
    press(&mut app, KeyCode::Enter);
    assert_eq!(selected(&app), "t-pulir");
    assert_eq!(app.selected_view_key().as_deref(), Some("task:t-old"));
    press(&mut app, KeyCode::Down);
    assert_ne!(app.selected_view_key().as_deref(), Some("task:t-old"));
}

// spec: tui-task-lists/search/no-results-esc-restores
#[test]
fn without_results_escape_goes_back_to_where_the_cursor_was() {
    let world = two_matches();
    let mut app = world.app();
    go_to(&mut app, "t-pulir");
    press(&mut app, KeyCode::Char('/'));
    type_text(&mut app, "zzz");
    answer(&mut app, &world);
    let screen = rendered(&mut app, 140, 40);
    assert!(screen.contains("No se encontraron resultados"), "{screen}");
    press(&mut app, KeyCode::Esc);
    assert_eq!(selected(&app), "t-pulir");
    assert!(rendered(&mut app, 140, 40).contains("Inbox cards"));
}

// spec: tui-task-lists/search/typing-asks-again
#[test]
fn typing_another_letter_asks_again_and_marks_the_first_result() {
    let mut world = two_matches();
    world.add("tuis", "Ordenar las tuis", TaskState::Running, 15);
    world.add("tuis2", "Probar tuis", TaskState::Running, 5);
    let mut app = searched(&world, "tui");
    press(&mut app, KeyCode::Down);
    type_text(&mut app, "s");
    answer(&mut app, &world);
    assert_eq!(asked(&app, "search?q=tuis"), 1);
    assert_eq!(selected(&app), "t-tuis");
}

fn delivered(count: u32) -> World {
    let mut world = World::new();
    world.add("activa", "Activa", TaskState::Running, 1);
    world.ended("hecha", count, TaskState::Done);
    world
}

// spec: tui-task-lists/pages/open-shows-first-page
#[test]
fn opening_delivered_shows_its_twenty_that_ended_last() {
    let world = delivered(45);
    let mut app = world.app();
    open_group(&mut app, &world, "finished");
    assert_eq!(asked(&app, "tasks?section=finished&after=0"), 1);
    assert_eq!(group_rows(&app, "finished"), requests("hecha", 1..=20));
}

// spec: tui-task-lists/pages/down-past-the-last-loads-the-next
#[test]
fn down_on_the_last_loaded_row_loads_the_next_page_and_moves_into_it() {
    let world = delivered(45);
    let mut app = world.app();
    open_group(&mut app, &world, "finished");
    go_to(&mut app, "r-hecha20");
    press(&mut app, KeyCode::Down);
    answer(&mut app, &world);
    assert_eq!(asked(&app, "tasks?section=finished&after=20"), 1);
    assert_eq!(selected(&app), "r-hecha21");
}

#[test]
fn a_change_while_a_page_is_on_its_way_reads_it_again() {
    let mut world = delivered(25);
    let mut app = world.app();
    go_to(&mut app, "section:finished");
    press(&mut app, KeyCode::Enter);
    world.add("hecha00", "hecha 00", TaskState::Done, 200);
    app.on_msg(Msg::home(Ok(world.view("tasks"))));
    answer(&mut app, &world);
    assert_eq!(asked(&app, "tasks?section=finished&after=0"), 2);
    assert_eq!(group_rows(&app, "finished").first().map(String::as_str), Some("r-hecha00"));
}

// spec: tui-task-lists/search/search-reads-well
#[test]
fn a_search_shows_its_results_the_marked_task_and_its_keys_whole() {
    for (lang, hints) in [
        (crate::i18n::Lang::En, ["↑/↓ walk the results", "⏎ chooses", "Esc leaves"]),
        (crate::i18n::Lang::Es, ["↑/↓ recorre los resultados", "⏎ elige", "Esc sale"]),
    ] {
        let mut world = two_matches();
        world.lang = lang;
        let mut app = searched(&world, "tui");
        press(&mut app, KeyCode::Down);
        answer(&mut app, &world);
        assert_eq!(app.selected_view_key().as_deref(), Some("task:t-search"));

        let drawn = Drawn::screen(&mut app, 140, 40);
        drawn.assert_whole("the search", ["Pulir la TUI", "tui search"].into_iter().chain(hints));
        assert_keys("the search", &app, &drawn, 140);
        let list = |y: usize| drawn.row(y).chars().take(48).collect::<String>();
        let marked: Vec<String> = (0..40).map(list).filter(|row| row.contains('▌')).collect();
        assert!(!marked.is_empty() && marked.iter().any(|row| row.contains("tui search")) && marked.iter().all(|row| !row.contains("Pulir")), "only the second result is marked: {marked:?}\n{}", drawn.text());
        let detail: Vec<String> = (0..40).map(|y| drawn.row(y).chars().skip(48).collect()).collect();
        assert!(detail.iter().any(|row| row.contains("tui search")) && detail.iter().all(|row| !row.contains("Pulir")), "the detail is the marked task's:\n{}", drawn.text());
    }
}

fn two_ended_groups(delivered: u32, cancelled: u32) -> World {
    let mut world = World::new();
    world.ended("hecha", delivered, TaskState::Done);
    world.ended("quitada", cancelled, TaskState::Cancelled);
    world
}

// spec: tui-task-lists/pages/g-on-a-folded-last-group
#[test]
fn capital_g_marks_the_header_of_a_folded_last_group() {
    let world = two_ended_groups(45, 45);
    let mut app = world.app();
    open_group(&mut app, &world, "finished");
    press(&mut app, KeyCode::Char('G'));
    assert_eq!(selected(&app), "section:cancelled");
    assert!(app.asked_views.borrow().iter().all(|key| !key.contains("after=20")), "{:?}", app.asked_views.borrow());
}

// spec: tui-task-lists/pages/g-in-an-open-last-group
#[test]
fn capital_g_in_an_open_last_group_loads_its_pages_and_marks_its_last() {
    let world = two_ended_groups(0, 45);
    let mut app = world.app();
    open_group(&mut app, &world, "cancelled");
    press(&mut app, KeyCode::Char('G'));
    answer(&mut app, &world);
    assert_eq!(asked(&app, "tasks?section=cancelled&after=20"), 1);
    assert_eq!(asked(&app, "tasks?section=cancelled&after=40"), 1);
    assert_eq!(selected(&app), "r-quitada45");
}

// spec: tui-task-lists/pages/gg-goes-to-the-top
#[test]
fn gg_marks_the_first_row() {
    let world = delivered(60);
    let mut app = world.app();
    open_group(&mut app, &world, "finished");
    for last in ["r-hecha20", "r-hecha40"] {
        go_to(&mut app, last);
        press(&mut app, KeyCode::Down);
        answer(&mut app, &world);
    }
    go_to(&mut app, "r-hecha50");
    type_text(&mut app, "gg");
    assert_eq!(app.sel.as_ref(), app.inbox_keys().first());
}

/// The daemon changes something: the Tasks list arrives anew.
fn push_changes(app: &mut App, world: &mut World) {
    for change in 0..10 {
        world.add(&format!("cambio{change}"), "Cambio", TaskState::Running, change);
        app.on_msg(Msg::home(Ok(world.view("tasks"))));
    }
}

fn refuse_search(app: &mut App, key: &str) {
    app.on_msg(Msg::ViewCard { key: key.to_owned(), result: Err(REFUSAL.to_owned()) });
}

// spec: tui-task-lists/failed-views/refused-search-asked-once
#[test]
fn a_refused_search_is_not_asked_again_when_other_data_changes() {
    let mut world = two_matches();
    let mut app = world.app();
    press(&mut app, KeyCode::Char('/'));
    type_text(&mut app, "tui");
    refuse_search(&mut app, "search?q=tui");
    assert_eq!(app.flash.as_ref().map(|flash| flash.text.as_str()), Some(REFUSAL));
    let shown_at = app.flash.as_ref().unwrap().at;
    push_changes(&mut app, &mut world);
    assert_eq!(asked(&app, "search?q=tui"), 1);
    assert_eq!(app.flash.as_ref().map(|flash| flash.at), Some(shown_at), "it is said once");
    app.flash.as_mut().unwrap().at -= 4_501;
    app.on_timers();
    assert!(app.flash.is_none());
}

// spec: tui-task-lists/failed-views/refused-page-asked-once
#[test]
fn a_refused_page_is_not_asked_again_when_the_tasks_list_changes() {
    let mut world = delivered(45);
    let mut app = world.app();
    go_to(&mut app, "section:finished");
    press(&mut app, KeyCode::Enter);
    let key = "tasks?section=finished&after=0";
    app.on_msg(Msg::ViewSection { section: "finished".into(), key: key.into(), result: Err(REFUSAL.into()) });
    push_changes(&mut app, &mut world);
    assert_eq!(asked(&app, key), 1);
}

// spec: tui-task-lists/failed-views/asking-again-retries
#[test]
fn folding_and_opening_a_refused_page_asks_again() {
    let world = delivered(45);
    let mut app = world.app();
    go_to(&mut app, "section:finished");
    press(&mut app, KeyCode::Enter);
    let key = "tasks?section=finished&after=0";
    app.on_msg(Msg::ViewSection { section: "finished".into(), key: key.into(), result: Err(REFUSAL.into()) });
    press(&mut app, KeyCode::Enter);
    press(&mut app, KeyCode::Enter);
    assert_eq!(asked(&app, key), 2);
}

#[test]
fn down_and_capital_g_ask_a_refused_next_page_again() {
    let world = two_ended_groups(0, 45);
    let mut app = world.app();
    open_group(&mut app, &world, "cancelled");
    go_to(&mut app, "r-quitada20");
    press(&mut app, KeyCode::Down);
    let key = "tasks?section=cancelled&after=20";
    for (times, again) in [(2, KeyCode::Down), (3, KeyCode::Char('G'))] {
        app.on_msg(Msg::ViewSection { section: "cancelled".into(), key: key.into(), result: Err(REFUSAL.into()) });
        press(&mut app, again);
        assert_eq!(asked(&app, key), times);
    }
}

const OWNED: [(&str, &str); 7] = [
    ("agents.rs", include_str!("../agents.rs")),
    ("bindings.rs", include_str!("../bindings.rs")),
    ("inbox.rs", include_str!("../inbox.rs")),
    ("view_render.rs", include_str!("../view_render.rs")),
    ("search.rs", include_str!("../search.rs")),
    ("section_pages.rs", include_str!("../section_pages.rs")),
    ("failed_views.rs", include_str!("../failed_views.rs")),
];
const BOUNDARY: &str = include_str!("../../../../../specs/tui-task-lists/boundary.toml");

// spec: tui-task-lists/boundary/reaches-only-views
#[test]
fn the_search_and_the_pages_reach_nothing_but_views() {
    for (file, source) in OWNED {
        for forbidden in ["std::fs", "std::process", "std::net", "std::thread"] {
            assert!(!source.contains(forbidden), "{file} uses {forbidden}");
        }
    }
}

// spec: tui-task-lists/boundary/depends-only-on-task-lists
#[test]
fn the_terminals_task_lists_depend_only_on_the_task_lists() {
    let listed: Vec<&str> = BOUNDARY.lines().filter_map(|line| line.strip_prefix("depends"))
        .map(|rest| rest.trim_start().trim_start_matches('=').trim()).collect();
    assert_eq!(listed, [r#"["task-lists"]"#]);
}
