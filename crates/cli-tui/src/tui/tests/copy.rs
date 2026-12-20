//! Selecting and copying with the mouse, the reader at full width, and the key bar.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};

use super::screens::{card_screen, edited, english, press, rendered};
use super::selection::Zone;
use super::*;

const LONG_PATH: &str = "/Users/someone/Projects/application/docs/t-security-audit-report.md";

fn mouse(app: &mut App, kind: MouseEventKind, column: u16, row: u16) {
    app.on_mouse(MouseEvent { kind, column, row, modifiers: KeyModifiers::NONE });
}

fn drag(app: &mut App, from: (u16, u16), to: (u16, u16)) {
    mouse(app, MouseEventKind::Down(MouseButton::Left), from.0, from.1);
    mouse(app, MouseEventKind::Drag(MouseButton::Left), to.0, to.1);
    mouse(app, MouseEventKind::Up(MouseButton::Left), to.0, to.1);
}

fn copied() -> Vec<String> {
    clipboard::COPIED.with(|copied| copied.borrow().clone())
}

fn reading(why: &str) -> ViewDocument {
    edited("card-question.json", |card| {
        card["why"] = serde_json::json!(why);
        card["subtitle"] = card["why"].clone();
    })
}

fn on_block_with(app: &mut App, text: &str) -> usize {
    let reader = app.reader.as_mut().unwrap();
    let at = reader.blocks.iter().position(|block| block.source().contains(text)).unwrap_or_else(|| panic!("{text}"));
    reader.cursor = at;
    at
}

fn region_rect(app: &App, zone: Zone) -> ratatui::layout::Rect {
    app.mouse.regions.iter().find(|region| region.zone == zone).unwrap_or_else(|| panic!("{zone:?}")).rect
}

// spec: tui-copy/selection/drag-copies-the-block-as-written [unit]
#[test]
fn dragging_in_the_reader_copies_the_paragraph_without_borders_or_wrap_breaks() {
    let why = format!("The report is saved at {LONG_PATH} and the audit is not finished yet.");
    let mut app = english(reading(&why));
    app.open_reader();
    let screen = rendered(&mut app, 60, 30);
    assert!(screen.lines().any(|line| line.contains("The report is saved at")), "{screen}");
    let rect = region_rect(&app, Zone::Reader);
    let block = on_block_with(&mut app, "The report is saved");
    let (start, end) = app.reader.as_ref().unwrap().ranges[block];
    let top = app.mouse.regions[0].top;
    let first = rect.y + (start - top) as u16;
    let last = rect.y + (end - 1 - top) as u16;
    drag(&mut app, (rect.x, first), (rect.right() - 1, last));
    let copy = copied().pop().expect("the drag copied");
    assert_eq!(copy.trim_end(), why, "the paragraph exactly as written");
    assert!(!copy.contains('│') && !copy.contains('▌') && !copy.contains('╭'), "{copy:?}");
}

// spec: tui-copy/selection/drag-stays-in-its-panel [unit]
#[test]
fn a_drag_in_the_detail_never_takes_the_list_next_to_it() {
    let mut app = card_screen(edited("card-question.json", |_| {}), crate::i18n::Lang::En);
    rendered(&mut app, 120, 30);
    let list = app.mouse.regions.iter().find(|region| region.zone == Zone::List).expect("the list").clone();
    let detail = region_rect(&app, Zone::Detail);
    assert!(detail.x > list.rect.right(), "side by side");
    drag(&mut app, (detail.x, detail.y), (119, 29));
    let copy = copied().pop().expect("the drag copied");
    let detail_lines: Vec<String> = app.mouse.regions.iter().filter(|region| region.zone == Zone::Detail).flat_map(|region| region.lines.iter().map(|line| line.to_string())).collect();
    let rows: Vec<String> = list
        .lines
        .iter()
        .map(|line| line.to_string())
        .filter(|text| text.trim().len() > 12 && !detail_lines.iter().any(|line| line.contains(text.trim())))
        .collect();
    assert!(!rows.is_empty(), "the list has rows to compare");
    for row in &rows {
        assert!(!copy.contains(row.trim()), "{copy:?} holds a row of the list: {row:?}");
    }
    assert!(!copy.contains('│') && !copy.contains('╮'), "{copy:?}");
    assert!(!copy.trim().is_empty(), "the drag copied the detail");
}

// spec: tui-copy/selection/click-copies-nothing-double-click-copies-the-path [unit] tui-copy/selection/click-copies-nothing-double-click-copies-the-path-2 [unit]
#[test]
fn a_plain_click_copies_nothing_and_a_double_click_copies_the_path_whole() {
    let why = format!("Open {LONG_PATH} now");
    let mut app = english(reading(&why));
    app.open_reader();
    rendered(&mut app, 120, 30);
    let rect = region_rect(&app, Zone::Reader);
    let block = on_block_with(&mut app, "Open /Users");
    let (start, _) = app.reader.as_ref().unwrap().ranges[block];
    let row = rect.y + (start - app.mouse.regions[0].top) as u16;
    mouse(&mut app, MouseEventKind::Down(MouseButton::Left), rect.x + 10, row);
    mouse(&mut app, MouseEventKind::Up(MouseButton::Left), rect.x + 10, row);
    assert_eq!(copied(), Vec::<String>::new());
    mouse(&mut app, MouseEventKind::Down(MouseButton::Left), rect.x + 10, row);
    mouse(&mut app, MouseEventKind::Up(MouseButton::Left), rect.x + 10, row);
    assert_eq!(copied(), vec![LONG_PATH.to_owned()]);
}

// spec: tui-copy/reader/whole-width [unit]
#[test]
fn the_reader_uses_the_whole_width_and_has_no_panel_of_keys() {
    let why = "Every word of this sentence stays on one line when the reader has the whole width of the terminal for it.";
    let mut app = english(reading(why));
    app.open_reader();
    let screen = rendered(&mut app, 120, 30);
    assert!(screen.lines().any(|line| line.contains(why)), "{screen}");
    assert!(!screen.contains("None yet.") && !screen.contains("Comments"), "{screen}");
}

// spec: tui-copy/reader/o-opens-a-path [unit]
#[test]
fn o_opens_a_path_written_in_the_text_and_does_not_leave_the_reader() {
    let mut app = english(reading("The notes are in /etc/hosts for now."));
    app.open_reader();
    rendered(&mut app, 120, 30);
    on_block_with(&mut app, "The notes are in");
    press(&mut app, KeyCode::Char('o'));
    assert!(app.reader.is_some(), "o no longer closes the reader");
    assert_eq!(OPENED.with(|opened| opened.borrow().clone()), vec!["/etc/hosts".to_owned()]);
}

// spec: tui-copy/reader/a-program-is-never-opened [unit]
#[test]
fn a_path_that_is_a_program_is_never_opened_from_a_document() {
    let mut app = english(reading("Run /usr/bin/true or /Applications/Notes.app please."));
    app.open_reader();
    rendered(&mut app, 120, 30);
    on_block_with(&mut app, "Run /usr/bin/true");
    press(&mut app, KeyCode::Char('o'));
    press(&mut app, KeyCode::Char('1'));
    press(&mut app, KeyCode::Char('o'));
    press(&mut app, KeyCode::Char('2'));
    assert_eq!(OPENED.with(|opened| opened.borrow().clone()), Vec::<String>::new());
}

// spec: tui-copy/selection/keys-copy-the-block-and-its-link [unit] tui-copy/selection/keys-copy-the-block-and-its-link-2 [unit]
#[test]
fn y_copies_the_selected_block_as_written_and_shift_l_its_link() {
    let mut app = english(reading("See [the guide](https://docs.rs/alondra) for **more**."));
    app.open_reader();
    rendered(&mut app, 120, 30);
    on_block_with(&mut app, "See the guide");
    press(&mut app, KeyCode::Char('y'));
    assert_eq!(copied().pop().as_deref(), Some("See the guide for more."));
    app.on_key(KeyEvent::new(KeyCode::Char('L'), KeyModifiers::SHIFT));
    assert_eq!(copied().pop().as_deref(), Some("https://docs.rs/alondra"));
}

// spec: tui-copy/reader/one-line-key-bar [unit]
#[test]
fn the_key_bar_of_the_task_list_fits_one_line_and_the_rest_waits_under_help() {
    let (domain, live) = super::screens::busy();
    let mut app = super::screens::task_screen(&domain, &live, "r-3", "t-3");
    app.focus = Pane::List;
    let keys = draw::footer_keys(&app);
    assert!(keys.len() <= 8, "{keys:?}");
    assert_eq!(draw::foot_lines(&app, 118).len(), 1, "{keys:?}");
    let help = draw::help_lines(&app, 94).iter().map(|line| line.to_string()).collect::<Vec<_>>().join("\n");
    assert!(help.contains("Salir") || help.contains("salir"), "what left the bar stays under ?: {help}");
}

const TUI_COPY_BOUNDARY: &str = include_str!("../../../../../specs/tui-copy/boundary.toml");

// spec: tui-copy/boundary/depends-on-no-component [unit]
#[test]
fn copying_depends_on_no_other_component() {
    let listed: Vec<&str> = TUI_COPY_BOUNDARY.lines().filter_map(|line| line.strip_prefix("depends_on")).map(|rest| rest.trim_start().trim_start_matches('=').trim()).collect();
    assert_eq!(listed, ["[]"], "copying");
}
