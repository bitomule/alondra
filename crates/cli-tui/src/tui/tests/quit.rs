//! q goes back one step wherever something is on top of the Inbox or Tasks, and quits only from
//! those two lists.

use super::keyhints::{card, on, reader_on_question, tasks, view};
use super::*;

const QUESTION: &str = "a98d034b-249e-4487-a89b-57de38c26372";

fn press(app: &mut App, code: KeyCode) -> Flow {
    app.on_key(KeyEvent::new(code, KeyModifiers::NONE))
}

fn q(app: &mut App) -> Flow {
    press(app, KeyCode::Char('q'))
}

fn draw(app: &mut App) {
    let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(150, 40)).unwrap();
    terminal.draw(|frame| draw::draw(frame, app)).unwrap();
}

fn command(app: &mut App, line: &str) -> Flow {
    press(app, KeyCode::Char(':'));
    for c in line.chars() {
        press(app, KeyCode::Char(c));
    }
    press(app, KeyCode::Enter)
}

fn inbox() -> App {
    let mut app = on(Screen::Inbox, "home-tui.json");
    card(&mut app, QUESTION, "card-document-question-es-tui.json");
    draw(&mut app);
    app
}

fn tasks_list() -> App {
    let mut app = tasks();
    draw(&mut app);
    app
}

fn stays(app: &mut App) {
    let flow = q(app);
    assert!(matches!(flow, Flow::Go), "q does not quit here");
}

fn metrics_on_inbox() -> App {
    let mut app = inbox();
    press(&mut app, KeyCode::Char('M'));
    assert!(app.metrics.is_some());
    app
}

fn metrics_loaded() -> App {
    let mut app = metrics_on_inbox();
    let mut document = super::parity::metrics_fixture("metrics-ios.json");
    document["key"] = json!("metrics");
    app.on_msg(Msg::ViewCard { key: "metrics".into(), result: Ok(serde_json::from_value(document).unwrap()) });
    app
}

fn settings() -> App {
    let mut app = tasks_list();
    press(&mut app, KeyCode::Char(','));
    app.on_msg(Msg::ViewCard { key: "accounts".into(), result: Ok(view("accounts-ios.json")) });
    assert!(app.mcp_servers.is_some());
    app
}

fn account_rows(app: &App) -> Vec<String> {
    app.mcp_servers.as_ref().unwrap().rows().iter().filter(|row| row.account.is_some()).map(|row| row.id.clone()).collect()
}

fn on_first_account(app: &mut App) {
    let first = account_rows(app).remove(0);
    let screen = app.mcp_servers.as_mut().unwrap();
    screen.sel = screen.rows().iter().position(|row| row.id == first).unwrap();
}

fn confirmation(app: &mut App) {
    app.modal = Some(Modal {
        cancel: None,
        title: "Close it?".into(),
        body: String::new(),
        button: "Close".into(),
        destructive: true,
        then: ModalThen::Action {
            action: Box::new(serde_json::from_value(json!({"id":"close:x@1","label":"Close",
                "style":"destructive","presentation":"button","input":{"kind":"none"},"attachments":false,"enabled":true})).unwrap()),
            option_id: None,
            selected: Key("t-3".into()),
            epoch: "e".into(),
        },
    });
}

// spec: tui-quit/keys/goes-back [unit]
#[test]
fn q_closes_metrics_and_first_the_group_picked_in_it() {
    let mut app = metrics_on_inbox();
    stays(&mut app);
    assert!(app.metrics.is_none() && app.screen == Screen::Inbox);

    let mut app = metrics_loaded();
    let rows = app.metrics.as_ref().unwrap().rows().len();
    for _ in 0..rows {
        press(&mut app, KeyCode::Char('j'));
    }
    press(&mut app, KeyCode::Enter);
    let opened = app.metrics.as_ref().unwrap().key.clone();
    assert_ne!(opened, "metrics", "a group's row opens its own figures");
    stays(&mut app);
    assert_eq!(app.metrics.as_ref().expect("Metrics stays open").key, "metrics");
}

// spec: tui-quit/keys/goes-back [unit]
#[test]
fn q_closes_settings_and_each_screen_inside_it() {
    let mut app = settings();
    stays(&mut app);
    assert!(app.mcp_servers.is_none() && app.screen == Screen::Tasks);

    let mut app = settings();
    app.open_mcp_detail();
    stays(&mut app);
    assert!(!app.mcp_servers.as_ref().expect("back to Settings").detail);

    let mut app = settings();
    on_first_account(&mut app);
    press(&mut app, KeyCode::Enter);
    assert!(app.mcp_servers.as_ref().unwrap().account_detail.is_some());
    stays(&mut app);
    assert!(app.mcp_servers.as_ref().expect("back to Settings").account_detail.is_none());
}

// spec: tui-quit/keys/goes-back [unit]
#[test]
fn q_drops_the_draft_of_an_account_order_without_saving_it() {
    let mut app = settings();
    app.accounts_loaded(&super::views_tests::mixed_provider_accounts());
    let before = account_rows(&app);
    press(&mut app, KeyCode::Char('o'));
    press(&mut app, KeyCode::Char('J'));
    assert!(app.mcp_servers.as_ref().unwrap().order.is_some());
    stays(&mut app);
    assert!(app.mcp_servers.as_ref().unwrap().order.is_none());
    assert_eq!(account_rows(&app), before);
    assert!(app.posted.borrow().is_empty());
}

// spec: tui-quit/keys/goes-back [unit]
#[test]
fn q_closes_the_scheduled_work_and_the_allowed_rules() {
    let mut app = on(Screen::Tasks, "tasks-tui.json");
    press(&mut app, KeyCode::Char('s'));
    assert!(app.schedules_open);
    stays(&mut app);
    assert!(!app.schedules_open && app.screen == Screen::Tasks);

    let mut app = tasks_list();
    press(&mut app, KeyCode::Char('a'));
    assert!(app.rules.is_some());
    stays(&mut app);
    assert!(app.rules.is_none() && app.screen == Screen::Tasks);
}

// spec: tui-quit/keys/goes-back [unit]
#[test]
fn q_closes_a_document_a_menu_and_a_confirmation_with_nothing_done() {
    let mut app = reader_on_question(false);
    draw(&mut app);
    stays(&mut app);
    assert!(app.reader.is_none() && app.screen == Screen::Inbox);

    let mut app = on(Screen::Inbox, "home-tui.json");
    card(&mut app, "hf-weekly-2026-09-30", "card-delivery.json");
    draw(&mut app);
    press(&mut app, KeyCode::Char('m'));
    assert!(app.card_menu.is_some());
    stays(&mut app);
    assert!(app.card_menu.is_none() && app.posted.borrow().is_empty());

    let mut app = tasks_list();
    confirmation(&mut app);
    stays(&mut app);
    assert!(app.modal.is_none() && app.posted.borrow().is_empty());
}

// spec: tui-quit/keys/goes-back [unit]
#[test]
fn q_leaves_the_focused_detail_and_a_screen_opened_from_a_link() {
    let mut app = inbox();
    press(&mut app, KeyCode::Char('l'));
    assert!(app.focus == Pane::Detail);
    stays(&mut app);
    assert!(app.focus == Pane::List);

    let mut app = tasks_list();
    app.navigate_view("task:t-3");
    stays(&mut app);
    assert!(app.view_navigation.is_empty());
}

// spec: tui-quit/keys/quits-from-the-lists [unit]
#[test]
fn q_quits_from_the_inbox_and_from_tasks() {
    for mut app in [inbox(), tasks_list()] {
        assert!(matches!(q(&mut app), Flow::Quit));
    }
}

// spec: tui-quit/keys/quit-from-anywhere [unit]
#[test]
fn ctrl_c_quit_and_qa_quit_from_any_screen() {
    let mut app = metrics_on_inbox();
    assert!(matches!(app.on_key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL)), Flow::Quit));
    assert!(matches!(command(&mut settings(), "quit"), Flow::Quit));
    for line in ["quit", "qa"] {
        let mut app = reader_on_question(false);
        draw(&mut app);
        assert!(matches!(command(&mut app, line), Flow::Quit), "{line}");
    }
}

// spec: tui-quit/keys/colon-q-is-q [unit]
#[test]
fn the_command_q_does_what_the_q_key_does() {
    let mut app = metrics_on_inbox();
    assert!(matches!(command(&mut app, "q"), Flow::Go));
    assert!(app.metrics.is_none());

    let mut app = reader_on_question(false);
    draw(&mut app);
    assert!(matches!(command(&mut app, "q"), Flow::Go));
    assert!(app.reader.is_none());

    assert!(matches!(command(&mut inbox(), "q"), Flow::Quit));
}

// spec: tui-quit/keys/letter-when-typing [unit]
#[test]
fn in_a_text_box_q_is_a_letter() {
    let mut app = tasks_list();
    press(&mut app, KeyCode::Char('n'));
    app.on_msg(Msg::FormView { view: "new_request".into(), project: None, result: Ok(view("new-request-ios.json")) });
    stays(&mut app);
    assert_eq!(app.composer.as_ref().expect("still writing").input.text(), "q");
}

/// What the help reads beside each key hint that names q.
fn entries_of_q(app: &App) -> Vec<String> {
    draw::help_lines(app, 94).iter()
        .filter_map(|line| match &line.spans[..] {
            [hint, said] if hint.content.trim().split('/').any(|key| key == "q") => Some(said.content.to_string()),
            _ => None,
        })
        .collect()
}

// spec: tui-quit/keys/help-says-what-q-does [unit]
#[test]
fn the_help_says_what_q_does_on_each_screen() {
    let mut app = metrics_on_inbox();
    crate::i18n::set_for_this_thread(crate::i18n::Lang::Es);
    app.help = true;
    assert_eq!(entries_of_q(&app), ["volver"]);
    assert_eq!(entries_of_q(&inbox()), ["salir"]);
}

const TUI_QUIT_BOUNDARY: &str = include_str!("../../../../../specs/tui-quit/boundary.toml");

// spec: tui-quit/boundary/depends-on-no-component [unit]
#[test]
fn the_way_out_depends_on_no_other_component() {
    let listed: Vec<&str> = TUI_QUIT_BOUNDARY.lines().filter_map(|line| line.strip_prefix("depends_on")).map(|rest| rest.trim_start().trim_start_matches('=').trim()).collect();
    assert_eq!(listed, ["[]"], "the way out");
}
