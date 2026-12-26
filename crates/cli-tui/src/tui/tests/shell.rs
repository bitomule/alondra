//! The frame a card with tabs opens in, the suite of the component `tui-shell`: the first tab on
//! Enter, Tab between tabs, the card's buttons and the changes asked for on every tab, and the way
//! back to the Inbox.
use super::screens::{card_screen, rendered};
use super::spec_map_tests::{arrives, go_to, link_action, opened, plan_view, press, selected, type_text};
use super::*;
use crate::i18n::Lang;
use alondra_view_model as views;

fn frame(app: &mut App, width: u16, height: u16) -> ratatui::buffer::Buffer {
    let backend = ratatui::backend::TestBackend::new(width, height);
    let mut terminal = ratatui::Terminal::new(backend).unwrap();
    terminal.draw(|frame| draw::draw(frame, app)).unwrap();
    terminal.backend().buffer().clone()
}

/// Whether the word `word` on the row that holds `row` is drawn underlined.
fn underlined(buffer: &ratatui::buffer::Buffer, row: &str, word: &str) -> bool {
    for y in 0..buffer.area.height {
        let text: Vec<&str> = (0..buffer.area.width).map(|x| buffer[(x, y)].symbol()).collect();
        let line = text.concat();
        if let Some(at) = line.find(row) {
            let column = line[..at].chars().count() + row.find(word).map_or(0, |inside| row[..inside].chars().count());
            return buffer[(column as u16, y)].modifier.contains(ratatui::style::Modifier::UNDERLINED);
        }
    }
    panic!("no row holds «{row}»");
}

fn first_button(view: &views::View) -> (String, String) {
    let card = view_render::typed_card(view).expect("a card");
    (card.actions[0].id.clone(), card.actions[0].label.clone())
}

// spec: tui-shell/tabs/enter-opens-first-tab [unit]
#[test]
fn enter_opens_a_card_with_tabs_on_its_first_tab_and_marks_it() {
    let mut app = opened(Lang::Es);
    let buffer = frame(&mut app, 160, 40);
    let screen = rendered(&mut app, 160, 40);
    assert!(screen.contains("Specs · Refund part of an order"), "the frame names the tab and the card:\n{screen}");
    assert!(screen.contains("Specs   Plan"), "the tab row:\n{screen}");
    assert!(underlined(&buffer, "Specs   Plan", "Specs") && !underlined(&buffer, "Specs   Plan", "Plan"), "Specs is the current tab");
    assert_eq!(selected(&app), "summary");
    assert!(screen.contains("Resumen") && screen.contains("COMPONENTES"), "the map of the specs:\n{screen}");
}

// spec: tui-shell/tabs/tab-switches [unit]
// spec: tui-shell/tabs/selection-kept [unit]
#[test]
fn tab_moves_between_tabs_and_keeps_the_selection_of_the_map() {
    let mut app = opened(Lang::Es);
    go_to(&mut app, "same time");
    assert_eq!(selected(&app), "scenario:billing.partial/two");
    press(&mut app, KeyCode::Tab);
    let plan = rendered(&mut app, 160, 40);
    assert!(app.reader.is_some() && plan.contains("Punto 1") && plan.contains("Punto 2"), "the plan's text and its points:\n{plan}");
    assert!(frame(&mut app, 160, 40).area.width == 160 && underlined(&frame(&mut app, 160, 40), "Specs   Plan", "Plan"), "Plan is the current tab");
    press(&mut app, KeyCode::Tab);
    assert!(app.reader.is_none());
    assert_eq!(selected(&app), "scenario:billing.partial/two", "the scenario is still selected");
    app.on_key(KeyEvent::new(KeyCode::BackTab, KeyModifiers::SHIFT));
    assert!(app.reader.is_some(), "Shift+Tab goes the other way");
}

fn card_without_tabs() -> views::View {
    serde_json::from_value(super::parity::view_fixture("card-question.json")).unwrap()
}

// spec: tui-shell/tabs/no-tabs-opens-reader [unit]
#[test]
fn a_card_without_tabs_opens_in_the_reader_as_before() {
    let mut app = card_screen(card_without_tabs(), Lang::Es);
    press(&mut app, KeyCode::Enter);
    assert!(app.reader.is_some() && app.shell.is_none(), "the reader opens, no frame");
    let screen = rendered(&mut app, 160, 40);
    assert!(!screen.contains("Specs   Plan") && !screen.contains("Plan   "), "no tab row is drawn:\n{screen}");
}

// spec: tui-shell/tabs/buttons-on-every-tab [unit]
#[test]
fn the_cards_buttons_work_from_every_tab_with_the_keys_the_daemon_gives_them() {
    for tab in ["Specs", "Plan"] {
        let mut app = opened(Lang::Es);
        if tab == "Plan" {
            press(&mut app, KeyCode::Tab);
        }
        let (id, label) = first_button(&plan_view(Lang::Es));
        let keys = draw::footer_keys(&app);
        assert!(keys.iter().any(|(key, l)| key == "1" && *l == label), "the keys row lists the card's button on {tab}: {keys:?}");
        press(&mut app, KeyCode::Char('1'));
        let sent = app.posted.borrow().clone();
        assert!(sent.iter().any(|(_, body)| body["action_id"] == id.as_str()), "the button answers the card from {tab}: {sent:?}");
    }
}

// spec: tui-shell/tabs/buttons-on-every-tab [unit]
#[test]
fn a_button_that_leads_to_another_view_shows_it_from_inside_the_card() {
    let mut value = serde_json::to_value(plan_view(Lang::Es)).unwrap();
    let mut button = link_action("task_specs:t-1");
    button["key"] = serde_json::json!("3");
    value["sections"][0]["items"][0]["actions"].as_array_mut().unwrap().push(button);
    let mut app = card_screen(serde_json::from_value(value).unwrap(), Lang::Es);
    press(&mut app, KeyCode::Enter);
    press(&mut app, KeyCode::Char('3'));
    let mut linked = plan_view(Lang::Es);
    linked.key = "task_specs:t-1".into();
    linked.title = Some("Specs of the task".into());
    linked.tabs.clear();
    linked.sections.retain(|section| section.id == "spec_map");
    for section in &mut linked.sections {
        section.tab = None;
    }
    arrives(&mut app, linked);
    let screen = rendered(&mut app, 160, 40);
    assert!(screen.contains("Specs of the task") && screen.contains("COMPONENTES"), "the linked map, not a wait that never ends:\n{screen}");
}

fn written(app: &App) -> Vec<(String, serde_json::Value)> {
    app.posted.borrow().iter().filter(|(_, body)| body["action_id"].as_str().is_some_and(|id| id.starts_with("requested_change:"))).cloned().collect()
}

// spec: tui-shell/tabs/changes-on-every-tab [unit]
// spec: task-specs-screen/requested-changes/passage-of-the-text [unit]
// spec: task-specs-screen/requested-changes/send-asks-first [unit]
#[test]
fn changes_asked_for_on_either_tab_are_kept_and_sent_together() {
    let mut app = opened(Lang::Es);
    go_to(&mut app, "same time");
    press(&mut app, KeyCode::Char('c'));
    type_text(&mut app, "What if a partial refund already exists?");
    press(&mut app, KeyCode::Enter);
    press(&mut app, KeyCode::Tab);
    let mut at = 0;
    while !app.reader.as_ref().is_some_and(|reader| reader.blocks.get(reader.cursor).is_some_and(|block| block.plain().contains("Punto 2"))) && at < 20 {
        press(&mut app, KeyCode::Char('j'));
        at += 1;
    }
    press(&mut app, KeyCode::Char('c'));
    type_text(&mut app, "Say what a limit is");
    press(&mut app, KeyCode::Enter);
    let asked = written(&app);
    assert_eq!(asked.len(), 2, "{asked:?}");
    assert_eq!(asked[0].1["input"]["fields"]["element"], "scenario:billing.partial/two");
    assert_eq!(asked[0].1["input"]["fields"]["title"], "Two refunds at the same time");
    assert_eq!(asked[0].1["input"]["text"], "What if a partial refund already exists?");
    assert!(asked[1].1["input"]["fields"]["element"].as_str().is_some_and(|element| element.starts_with("passage:") && element.contains("Punto 2")), "{asked:?}");
    press(&mut app, KeyCode::Char('s'));
    assert!(app.modal.is_some(), "sending asks first");
    press(&mut app, KeyCode::Enter);
    let sent = written(&app);
    assert_eq!(sent.len(), 3, "{sent:?}");
    assert!(sent[2].1["action_id"].as_str().is_some_and(|id| id.ends_with("~send")), "{sent:?}");
}

// spec: tui-shell/tabs/esc-goes-back [unit]
#[test]
fn esc_goes_back_to_the_inbox_with_the_same_card_selected() {
    let mut app = card_screen(plan_view(Lang::Es), Lang::Es);
    let before = app.sel.clone();
    press(&mut app, KeyCode::Enter);
    assert!(app.shell.is_some());
    press(&mut app, KeyCode::Esc);
    assert!(app.shell.is_none() && app.reader.is_none());
    assert_eq!(app.sel, before);
    let screen = rendered(&mut app, 160, 40);
    assert!(!screen.contains("Specs   Plan"), "{screen}");
}

// spec: task-specs-screen/large-maps/asked-on-a-moved-scenario [unit]
#[test]
fn a_change_is_asked_for_on_a_moved_scenario_that_holds_no_action_of_its_own() {
    let mut map = super::spec_map_tests::plan_map(Lang::En);
    let moved = map["nodes"].as_array_mut().unwrap().iter_mut().find(|node| node["id"] == "scenario:billing.partial/two").unwrap();
    moved["mark"] = serde_json::json!({ "symbol": "~", "word": "moved", "change": "changed" });
    moved["actions"] = serde_json::json!([]);
    moved["blocks"] = serde_json::json!([]);
    let mut app = card_screen(super::spec_map_tests::plan_view_with(map, Lang::En), Lang::En);
    press(&mut app, KeyCode::Enter);
    go_to(&mut app, "same time");
    press(&mut app, KeyCode::Char('c'));
    type_text(&mut app, "What if a partial refund already exists?");
    press(&mut app, KeyCode::Enter);
    let asked = written(&app);
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert_eq!(asked[0].1["input"]["fields"]["element"], "scenario:billing.partial/two");
    assert_eq!(asked[0].1["input"]["fields"]["title"], "Two refunds at the same time");
    assert_eq!(asked[0].1["input"]["text"], "What if a partial refund already exists?");
}
