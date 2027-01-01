// implements: card-reading
// implements: spec-summaries/captures
//! Every Done, Problem and Permission card of the catalog the daemon keeps in
//! `fixtures/views/card-catalog`, opened in the reader and saved as an HTML page in a dark and a
//! light terminal: `tools/card_gallery.py` turns the pages into the gallery's sheets.

use super::parity::views_fixtures;
use super::shots::{DARK, LIGHT, themed_page};
use super::*;

const HEIGHT: u16 = 40;

fn catalog(lang: &str) -> Vec<(String, ViewDocument)> {
    entries(&views_fixtures("card-catalog").join(format!("card-catalog-tui-{lang}.json")))
}

fn entries(path: &std::path::Path) -> Vec<(String, ViewDocument)> {
    let entries: Vec<serde_json::Value> =
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    entries
        .into_iter()
        .map(|entry| {
            let name = entry["name"].as_str().unwrap().to_owned();
            (name, serde_json::from_value(entry["view"].clone()).unwrap())
        })
        .collect()
}

fn reader(view: ViewDocument) -> App {
    let (tx, _rx) = std::sync::mpsc::sync_channel(64);
    let mut app = App::new(tx);
    app.view_navigation.push(view.key.clone());
    app.card_view = Some(view);
    app.open_reader();
    app
}

#[test]
#[ignore = "writes the gallery's pages: python3 tools/card_gallery.py tui"]
fn card_gallery() {
    let out = std::path::PathBuf::from(
        std::env::var("TEST_UNDECLARED_OUTPUTS_DIR").expect("run through Bazel"),
    );
    for (lang, name) in [(crate::i18n::Lang::En, "en"), (crate::i18n::Lang::Es, "es")] {
        crate::i18n::set_for_this_thread(lang);
        for (index, (card, view)) in catalog(name).into_iter().enumerate() {
            for (theme, colors) in [("dark", DARK), ("light", LIGHT)] {
                let page = themed_page(&mut reader(view.clone()), colors, HEIGHT);
                std::fs::write(out.join(format!("{name}-{theme}-{index:02}-{card}.html")), page).unwrap();
            }
        }
    }
}

/// The plan, its specs and the result that open with a summary, in Spanish.
#[test]
#[ignore = "writes the gallery's pages: python3 tools/card_gallery.py --gallery visual-summaries tui"]
fn summaries_gallery() {
    let out = std::path::PathBuf::from(std::env::var("TEST_UNDECLARED_OUTPUTS_DIR").expect("run through Bazel")).join("visual-summaries");
    std::fs::create_dir_all(&out).unwrap();
    for (index, (name, view)) in entries(&views_fixtures("card-catalog").join("visual-summaries-tui.json")).into_iter().enumerate() {
        for (theme, colors) in [("dark", DARK), ("light", LIGHT)] {
            let mut app = super::screens::card_screen(view.clone(), crate::i18n::Lang::Es);
            if spec_map::map_of(&view, None).is_some() {
                app.open_shell(view.clone());
            } else {
                app.on_key(KeyEvent::from(KeyCode::Enter));
            }
            std::fs::write(out.join(format!("es-{theme}-{index:02}-{name}.html")), themed_page(&mut app, colors, 48)).unwrap();
        }
    }
}

const TALL: u16 = 200;

fn screen(app: &mut App, width: u16, height: u16) -> Vec<String> {
    let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(width, height)).unwrap();
    terminal.draw(|frame| draw::draw(frame, app)).unwrap();
    let buffer = terminal.backend().buffer();
    (0..height).map(|y| (0..width).map(|x| buffer[(x, y)].symbol()).collect()).collect()
}

fn words(text: &str) -> String {
    text.split_whitespace().filter(|word| !word.chars().all(|c| "│┃▌".contains(c))).collect::<Vec<_>>().join(" ")
}

fn lines_text(lines: &[ratatui::text::Line<'_>]) -> Vec<String> {
    lines.iter().map(|line| line.spans.iter().map(|span| span.content.as_ref()).collect()).collect()
}

fn assert_in_order(name: &str, rows: &[String], card: &alondra_view_model::Card) {
    let row_of = |part: &str| rows.iter().position(|row| row.contains(part));
    let start = |text: &str| text.chars().take(20).collect::<String>();
    let header = row_of("studio-mac").unwrap_or_else(|| panic!("{name}: no header\n{}", rows.join("\n")));
    let expected = start(&words(&card.title.replace('`', "")));
    let title = rows.iter().position(|row| words(row).contains(&expected));
    assert!(title.is_some_and(|title| header < title), "{name}: the header goes before the title\n{}", rows.join("\n"));
    let whole = words(&rows.join(" "));
    for (index, action) in card.actions.iter().enumerate() {
        let Some(description) = action.description.as_deref() else { continue };
        let description = words(&description.replace('`', ""));
        assert_eq!(whole.matches(&description).count(), 1, "{name}: {description:?} once\n{}", rows.join("\n"));
        let key = format!(" {}  {}", index + 1, start(&action.label));
        let label = row_of(&key).unwrap_or_else(|| panic!("{name}: no option {key:?}\n{}", rows.join("\n")));
        assert!(words(&rows[label + 1]).starts_with(&start(&description)), "{name}: {description:?} goes under its label\n{}", rows.join("\n"));
    }
}

#[test]
fn every_card_reads_header_first_with_each_option_described_once_under_its_label() {
    for (lang, code) in [(crate::i18n::Lang::En, "en"), (crate::i18n::Lang::Es, "es")] {
        crate::i18n::set_for_this_thread(lang);
        for (name, view) in catalog(code) {
            let card = view_render::typed_card(&view).unwrap().clone();
            let mut pane = lines_text(&view_render::document_lines(&view, 160, false, false));
            pane.extend(lines_text(&view_render::button_lines(&card, 160)));
            assert_in_order(&format!("{name} {code} pane"), &pane, &card);
            assert_in_order(&format!("{name} {code} opened"), &screen(&mut reader(view), 180, TALL), &card);
        }
    }
}

#[test]
fn the_technical_detail_is_the_last_part_under_a_dim_heading() {
    crate::i18n::set_for_this_thread(crate::i18n::Lang::Es);
    let (_, view) = catalog("es").into_iter().find(|(name, _)| name == "start_problem.launch_failed").unwrap();
    let option = view_render::typed_card(&view).unwrap().actions[0].label.clone();
    let rows = screen(&mut reader(view), 120, TALL);
    let row_of = |part: &str| rows.iter().position(|row| row.contains(part)).unwrap_or_else(|| panic!("no {part:?}\n{}", rows.join("\n")));
    assert!(row_of(&option) < row_of("DETALLE TÉCNICO") && row_of("DETALLE TÉCNICO") < row_of("spawn failed"), "{}", rows.join("\n"));
}

#[test]
fn enter_on_the_subject_of_an_opened_card_opens_its_task() {
    let (_, view) = catalog("en").into_iter().find(|(name, _)| name == "host_lost").unwrap();
    let mut app = reader(view);
    let subject = app.reader.as_ref().unwrap().blocks.iter().position(|block| block.targets.iter().any(|target| target.kind == md::TargetKind::View)).unwrap();
    app.reader.as_mut().unwrap().cursor = subject;
    app.on_key(KeyEvent::from(KeyCode::Enter));
    assert_eq!(app.view_navigation.last().map(String::as_str), Some("task:t-1"));
    assert!(app.reader.is_none());
}

#[test]
fn the_detail_scrollbar_covers_no_character() {
    let mut value = super::parity::view_fixture("card-question.json");
    value["sections"].as_array_mut().unwrap().push(serde_json::json!({
        "id": "long", "collapsed": false,
        "items": [{"type": "markdown", "id": "long", "text": "z".repeat(4000), "truncated": false, "commentable": false}]
    }));
    let mut app = super::screens::english(serde_json::from_value(value).unwrap());
    app.detail_scroll = 12;
    let rows = screen(&mut app, 120, 24);
    let widths: std::collections::BTreeSet<usize> = rows.iter().map(|row| row.matches('z').count()).filter(|&count| count > 20).collect();
    assert!(rows.iter().any(|row| row.contains('┃')), "{}", rows.join("\n"));
    assert_eq!(widths.len(), 1, "{widths:?}\n{}", rows.join("\n"));
}

// spec: delivery-card/agent-actions/the-card-shows-each-button-with-what-it-does
#[test]
fn an_agents_buttons_answer_to_the_cards_numbers_and_the_reader_says_how_they_went() {
    crate::i18n::set_for_this_thread(crate::i18n::Lang::En);
    let (_, mut view) = catalog("en").into_iter().find(|(name, _)| name == "host_lost").unwrap();
    let card = view_render::typed_card(&view).unwrap();
    let numbered = card.actions.len();
    let mut button = serde_json::to_value(&card.actions[0]).unwrap();
    button["id"] = "v1:agent_action:i-3:1:open-web".into();
    button["label"] = "Open the web".into();
    view.sections.push(serde_json::from_value(serde_json::json!({
        "id": "agent_actions", "title": "What the agent can do for you", "collapsed": false,
        "items": [
            {"type": "markdown", "id": "does", "text": "**Open the web** · Starts it on this Mac", "truncated": false, "commentable": false},
            {"type": "actions", "id": "bar", "actions": [button]},
            {"type": "notice", "text": "Failed: port 3000 is taken", "tone": "critical"}
        ]
    })).unwrap());
    view_render::placeholders(&mut view);
    let mut app = reader(view);
    let rows = screen(&mut app, 120, TALL).join("\n");
    assert!(rows.contains(&format!(" {}  Open the web", numbered + 1)), "{rows}");
    let lines: Vec<&str> = rows.lines().collect();
    let at = |needle: &str| lines.iter().position(|line| line.contains(needle)).unwrap_or_else(|| panic!("no {needle}: {rows}"));
    let button = at(&format!(" {}  Open the web", numbered + 1));
    assert!(at("What the agent can do for you") < button, "{rows}");
    assert_eq!(at("Starts it on this Mac"), button + 1, "{rows}");
    assert!(at("Failed: port 3000 is taken") > button, "{rows}");
    let key = char::from_digit(numbered as u32 + 1, 10).unwrap();
    assert!(app.bindings().find(&KeyEvent::from(KeyCode::Char(key))).is_some(), "{rows}");
}
