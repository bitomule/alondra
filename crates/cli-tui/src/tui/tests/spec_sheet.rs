// implements: task-specs-screen
//! The sheets of the terminal, driven by keys over an invented Probata project, opened from the map
//! of a plan that waits. The check of the text is held until a test releases it.
use super::palette::DIM;
use super::screens::rendered;
use super::spec_colors::TABLE;
use super::spec_editor_tests::{confirm, control, cursor, deliver, file, line, part, path, release, sent, text};
use super::spec_map_tests::{action, node, plan_value, plan_view_of, press, selected, type_text};
use super::spec_sheet::{Key, Sheet};
use super::*;
use crate::i18n::Lang;
use alondra_spec_sheet::feature::Phase;
use alondra_view_model as views;
use alondra_view_model::spec_editor::{preview_key, SpecFileText};
use ratatui::style::Color;
use serde_json::json;

const PROJECT: &str = "specs/probata.toml";
const PARTIAL: &str = "specs/billing/partial-refunds.feature";
const RECEIPTS: &str = "specs/billing/receipts.feature";
const DECISION: &str = "specs/billing/adr/never-more-than-what-is-left.md";
const LEDGER: &str = "specs/billing/adr/keep-the-ledger.md";
const MACHINE: &str = "specs/billing/partial-refunds.toml";

const PROJECT_TEXT: &str = "# What runs the tests of the project.\n[runner.unit]\npath = \"tools/unit\"\n";
const PARTIAL_TEXT: &str = "@spec:billing.partial-refunds
Feature: Partial refunds
  A paid order can be refunded in part.

  @unit
  Scenario: Refund part of an order
    Given a paid order of 30 EUR
      | item | price |
      | book | 20    |
      | pen  | 10    |
    When 10 EUR are refunded
    Then the customer receives 10 EUR
    And 20 EUR are left to refund

  @unit
  Scenario: Two refunds at once
    Given a paid order of 30 EUR
    When two refunds arrive
    Then only one is paid
";
const RECEIPTS_TEXT: &str = "@spec:billing.receipts
Feature: Receipts
  Each refund of [[partial-refunds/two-refunds-at-once]] has a receipt.

  @unit
  Scenario: A receipt is sent
    Given a refunded order
    When the refund is paid
    Then a receipt is sent
";
const DECISION_TEXT: &str = "---\ntitle: Never more than what is left\n---\n## Context\n\nA refund is money.\n\n## Decision\n\nNever refund more than what is left.\n";
const LEDGER_TEXT: &str = "---\ntitle: Keep the ledger\n---\n## Context\n\nMoney is followed.\n\n## Decision\n\nEvery refund is written down.\n";
const MACHINE_TEXT: &str = "[machine.Order]
verify = [\"unit\"]
states = [\"paid*\", \"part-refunded\", \"refunded!\"]
transitions = [
  { event = \"refund-part\", from = [\"paid\", \"part-refunded\"], to = \"part-refunded\", guard = \"money is left after it\" },
  { event = \"refund-rest\", from = [\"paid\", \"part-refunded\"], to = \"refunded\" },
]
";

const SCENARIO_NODE: &str = "scenario:billing/partial-refunds/refund-part-of-an-order";
const SPEC_NODE: &str = "spec:billing/partial-refunds";
const BROKEN_DECISION: &str = "  @unit @decision:never-more-than-what-is-lef\n  Scenario: Refund part of an order";
const SCENARIO_HEAD: &str = "  @unit\n  Scenario: Refund part of an order";

fn project() -> Vec<SpecFileText> {
    vec![file(PARTIAL, PARTIAL_TEXT), file(PROJECT, PROJECT_TEXT), file(RECEIPTS, RECEIPTS_TEXT), file(DECISION, DECISION_TEXT), file(LEDGER, LEDGER_TEXT)]
}

/// The project with `from` written as `to` in one of its files.
fn with(path: &str, from: &str, to: &str) -> Vec<SpecFileText> {
    let mut files = project();
    let found = files.iter_mut().find(|file| file.path == path).expect("a file of the project");
    assert!(found.text.contains(from), "{from}");
    found.text = found.text.replacen(from, to, 1);
    files
}

fn with_machine(machine: &str) -> Vec<SpecFileText> {
    let mut files = project();
    files.push(file(MACHINE, machine));
    files
}

fn text_of<'a>(files: &'a [SpecFileText], path: &str) -> &'a str {
    &files.iter().find(|file| file.path == path).expect("a file of the project").text
}

/// The line, counted from 1, of the last line of `path` that holds `needle`.
fn line_of(files: &[SpecFileText], path: &str, needle: &str) -> u32 {
    let lines: Vec<&str> = text_of(files, path).lines().collect();
    lines.iter().rposition(|line| line.contains(needle)).unwrap_or_else(|| panic!("no «{needle}» in {path}")) as u32 + 1
}

struct Node {
    id: &'static str,
    kind: &'static str,
    title: &'static str,
    mark: &'static str,
}

const SCENARIO: Node = Node { id: SCENARIO_NODE, kind: "scenario", title: "Refund part of an order", mark: "changed" };
const SPEC: Node = Node { id: SPEC_NODE, kind: "spec", title: "Partial refunds", mark: "changed" };

fn mark(change: &str) -> Value {
    let symbol = if change == "new" { "+" } else { "~" };
    json!({"change": change, "symbol": symbol, "word": change})
}

/// The map of the plan with `target` selected, which holds `actions`.
fn map_on(target: &Node, actions: Vec<Value>) -> Value {
    let mut nodes = vec![
        node("summary", None, "summary", "Resumen", Value::Null, ""),
        node("components", None, "group", "Componentes", Value::Null, ""),
        node("component:billing", Some("components"), "component", "billing", mark("changed"), ""),
        node(SPEC_NODE, Some("component:billing"), "spec", "Partial refunds", mark("changed"), ""),
        node(SCENARIO_NODE, Some(SPEC_NODE), "scenario", "Refund part of an order", mark("changed"), ""),
    ];
    if !nodes.iter().any(|found| found["id"] == target.id) {
        nodes.push(node(target.id, Some("component:billing"), target.kind, target.title, mark(target.mark), ""));
    }
    for found in &mut nodes {
        found["open"] = json!(true);
        if found["id"] == target.id {
            found["actions"] = json!(actions);
        }
    }
    json!({"stage": "Plan por aprobar", "summary": "1 componente", "nodes": nodes, "selected": target.id, "actions": []})
}

fn edit(path: &str, line: u32) -> Value {
    let mut edit = action("", "Editar", "e");
    edit["link"] = json!({"kind": "local", "local": {"kind": "spec_editor", "task": "t-1", "path": path, "line": line}});
    edit
}

fn map_app(lang: Lang, target: &Node, actions: Vec<Value>) -> App {
    let mut app = super::screens::card_screen(plan_view_of(plan_value(map_on(target, actions), lang)), lang);
    press(&mut app, KeyCode::Enter);
    app
}

/// What `e` opens on `target`, whose place is `path` at `line`, with the project read and checked.
fn open(lang: Lang, target: &Node, path: &str, line: u32, files: Vec<SpecFileText>) -> App {
    let mut app = map_app(lang, target, vec![edit(path, line)]);
    press(&mut app, KeyCode::Char('e'));
    deliver(&mut app, part(0, 1, files));
    release(&mut app);
    let _ = rendered(&mut app, 160, 45);
    app
}

fn scenario_of(files: Vec<SpecFileText>, title: &str) -> App {
    let line = line_of(&files, PARTIAL, title);
    open(Lang::Es, &SCENARIO, PARTIAL, line, files)
}

fn scenario(files: Vec<SpecFileText>) -> App {
    scenario_of(files, ": Refund part of an order")
}

fn machine_sheet(machine: &str) -> App {
    let files = with_machine(machine);
    let line = line_of(&files, MACHINE, "[machine.Order]");
    let target = Node { id: "machine:billing/Order", kind: "machine", title: "Order", mark: "changed" };
    open(Lang::Es, &target, MACHINE, line, files)
}

fn sheet(app: &App) -> &Sheet {
    app.spec.editor.as_ref().and_then(|editor| editor.sheet.as_deref()).expect("a sheet is open")
}

fn file_text(app: &App, path: &str) -> String {
    let editor = app.spec.editor.as_ref().expect("the editor is open");
    editor.files.iter().find(|file| file.path == path).expect("a file of the project").text()
}

fn step(app: &App, text: &str) -> Key {
    let element = sheet(app).element().expect("an element");
    Key::Step(element.steps.iter().position(|step| step.text == text).unwrap_or_else(|| panic!("no step «{text}»")))
}

fn steps(app: &App, phase: Phase) -> Vec<String> {
    let element = sheet(app).element().expect("an element");
    element.steps_of(phase).into_iter().map(|at| element.steps[at].text.clone()).collect()
}

/// Takes the cursor to `wanted` with the arrows, up first and then down.
fn walk(app: &mut App, wanted: Key) {
    for keys in [[KeyCode::Home, KeyCode::Left], [KeyCode::End, KeyCode::Right]] {
        for _ in 0..80 {
            if sheet(app).key == wanted {
                return;
            }
            for key in keys {
                press(app, key);
            }
        }
    }
    panic!("the cursor never reaches {wanted:?}");
}

fn erase(app: &mut App) {
    press(app, KeyCode::End);
    let length = sheet(app).value(sheet(app).key).expect("a text").chars().count();
    for _ in 0..length {
        press(app, KeyCode::Backspace);
    }
}

/// The rows of the panel of the sheet, from the heading `first` down.
fn panel_of(screen: &str, first: &str) -> Vec<String> {
    let heading = format!(" {first}");
    let (top, left) = screen.lines().enumerate().find_map(|(row, line)| line.find(&heading).map(|at| (row, line[..at].chars().count())))
        .unwrap_or_else(|| panic!("no «{first}» on screen:\n{screen}"));
    screen.lines().skip(top).map(|line| line.chars().skip(left).collect::<String>().trim_end_matches('│').trim_end().to_owned()).collect()
}

fn row_of(rows: &[String], needle: &str) -> usize {
    rows.iter().position(|row| row.contains(needle)).unwrap_or_else(|| panic!("no «{needle}» in:\n{}", rows.join("\n")))
}

/// The colour of the first letter of `word` on the first row that holds `row`.
fn colour_of(app: &mut App, row: &str, word: &str) -> Color {
    let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(160, 45)).unwrap();
    terminal.draw(|frame| draw::draw(frame, app)).unwrap();
    let buffer = terminal.backend().buffer();
    for y in 0..45 {
        let shown: String = (0..160).map(|x| buffer[(x, y)].symbol()).collect();
        if let Some(from) = shown.find(row)
            && let Some(at) = shown[from..].find(word)
        {
            let x = shown[..from + at].chars().count() as u16;
            return buffer[(x, y)].fg;
        }
    }
    panic!("no «{word}» on a row with «{row}»");
}

fn alt(app: &mut App, code: KeyCode) {
    app.on_key(KeyEvent::new(code, KeyModifiers::ALT));
}

// spec: task-specs-screen/spec-sheet/edit-opens-the-sheet-of-the-element
#[test]
fn edit_opens_the_sheet_of_the_element() {
    let decision = Node { id: "decision:billing/never-more-than-what-is-left", kind: "decision", title: "Never more than what is left", mark: "new" };
    for (target, path, needle, headings) in [
        (&SCENARIO, PARTIAL, ": Refund part of an order", &["Título", "Partiendo de", "Cuando", "Entonces", "Cómo se comprueba", "Se apoya en"][..]),
        (&SPEC, PARTIAL, "Feature: Partial refunds", &["Título", "Explicación", "De fondo", "Se apoya en"]),
        (&decision, DECISION, "title:", &["Título", "Context", "Decision"]),
    ] {
        let mut app = open(Lang::Es, target, path, line_of(&project(), path, needle), project());
        assert_eq!(sheet(&app).key, Key::Title, "{}", target.id);
        let screen = rendered(&mut app, 160, 45);
        assert!(screen.contains("Resumen"), "the tree stays beside it:\n{screen}");
        let rows = panel_of(&screen, "Título");
        let at: Vec<usize> = headings.iter().map(|heading| {
            rows.iter().position(|row| row.trim() == *heading).unwrap_or_else(|| panic!("no «{heading}»:\n{screen}"))
        }).collect();
        assert!(at.windows(2).all(|pair| pair[0] < pair[1]), "{at:?}:\n{screen}");
        assert!(rows[at[0] + 1].trim_start().starts_with('›'), "the cursor is in the title:\n{screen}");
    }
}

// spec: task-specs-screen/spec-sheet/the-sheet-shows-no-syntax
#[test]
fn the_sheet_shows_no_syntax() {
    let mut app = scenario(project());
    let screen = rendered(&mut app, 160, 45);
    let mut rows = panel_of(&screen, "Título");
    rows.truncate(row_of(&rows, "+ otra decisión") + 1);
    let panel = rows.join("\n");
    for wanted in ["Refund part of an order", "Partiendo de", "a paid order of 30 EUR", "10 EUR are refunded", "the customer receives 10 EUR", "20 EUR are left to refund"] {
        assert!(panel.contains(wanted), "{wanted}:\n{panel}");
    }
    for (item, price) in [("item", "price"), ("book", "20"), ("pen", "10")] {
        let row = &rows[row_of(&rows, &format!("{item} "))];
        assert!(row.contains(price) && row.contains('│'), "{row}");
    }
    for syntax in ["@", "|", "#", "Given", "When", "Then", "And ", "Feature", "Scenario", ".feature", "specs/", "unit"] {
        assert!(!panel.contains(syntax), "«{syntax}»:\n{panel}");
    }
}

// spec: task-specs-screen/spec-sheet/in-a-narrow-terminal-the-sheet-takes-the-whole-panel
#[test]
fn in_a_narrow_terminal_the_sheet_takes_the_whole_panel() {
    let mut app = scenario(with(PARTIAL, SCENARIO_HEAD, BROKEN_DECISION));
    let mut fields = std::collections::BTreeSet::new();
    for _ in 0..40 {
        let screen = rendered(&mut app, 80, 24);
        for wanted in ["billing › Partial refunds", "1 cosa por arreglar", "Tab siguiente campo", "Esc listo"] {
            assert!(screen.contains(wanted), "lacks «{wanted}»:\n{screen}");
        }
        assert!(!screen.contains("Resumen"), "the tree is not there:\n{screen}");
        let key = sheet(&app).key;
        match key {
            Key::Cell(..) | Key::Case(..) => {
                let value = sheet(&app).value(key).expect("a cell");
                assert!(screen.contains(&value), "{key:?}:\n{screen}");
            }
            _ => assert!(screen.lines().any(|row| row.trim_start_matches('│').trim_start().starts_with('›')), "{key:?}:\n{screen}"),
        }
        fields.insert(sheet(&app).field_of(key));
        press(&mut app, KeyCode::Down);
    }
    // Title, the three phases, how it is checked, what it rests on and the way out.
    for field in [0, 2, 3, 4, 7, 10, 13] {
        assert!(fields.contains(&field), "{field}: {fields:?}");
    }
}

// spec: task-specs-screen/spec-sheet/what-has-no-sheet-opens-as-text-and-says-why
#[test]
fn what_has_no_sheet_opens_as_text_and_says_why() {
    let settings = Node { id: "file:specs/probata.toml", kind: "file", title: PROJECT, mark: "changed" };
    let component = Node { id: "component:billing", kind: "component", title: "billing", mark: "changed" };
    let unreadable = "specs/billing/broken.feature";
    let spanish = "specs/billing/devoluciones.feature";
    let mut files = project();
    files.push(file(unreadable, "nothing\n"));
    files.push(file(spanish, "# language: es\n@spec:billing.devoluciones\nCaracterística: Devoluciones\n\n  @unit\n  Escenario: Devolver\n    Dado un pedido\n    Cuando se devuelve\n    Entonces llega el dinero\n"));
    for (target, path, at, reason) in [
        (&settings, PROJECT, 2, "Los ajustes del proyecto se editan como texto"),
        (&component, PARTIAL, 2, "Un componente se edita como texto; sus specs y decisiones tienen ficha"),
        (&SCENARIO, unreadable, 1, "Este fichero tiene un error que impide leerlo: corrígelo aquí"),
        (&SCENARIO, spanish, 6, "Las specs con las palabras clave en otro idioma se editan como texto"),
    ] {
        let mut app = open(Lang::Es, target, path, at, files.clone());
        assert!(app.spec.editor.as_ref().is_some_and(|editor| editor.sheet.is_none()), "{path}");
        assert_eq!((super::spec_editor_tests::path(&app).as_str(), cursor(&app).0), (path, at as usize - 1));
        let screen = rendered(&mut app, 160, 45);
        assert!(screen.contains(reason), "{screen}");
    }
}

// spec: task-specs-screen/spec-sheet/a-field-is-written-directly
#[test]
fn a_field_is_written_directly() {
    let receives = "the customer receives 10 EUR";
    let left = "20 EUR are left to refund";

    let mut app = scenario(project());
    let at = step(&app, receives);
    walk(&mut app, at);
    press(&mut app, KeyCode::End);
    press(&mut app, KeyCode::Enter);
    type_text(&mut app, "by card");
    assert_eq!(steps(&app, Phase::Then), [receives, "by card", left]);
    assert!(file_text(&app, PARTIAL).contains("    Then the customer receives 10 EUR\n    And by card\n    And 20 EUR"), "{}", file_text(&app, PARTIAL));

    let mut app = scenario(project());
    let at = step(&app, receives);
    walk(&mut app, at);
    press(&mut app, KeyCode::End);
    press(&mut app, KeyCode::Enter);
    assert_eq!(steps(&app, Phase::Then), [receives, "", left]);
    press(&mut app, KeyCode::Backspace);
    assert_eq!(steps(&app, Phase::Then), [receives, left]);
    assert_eq!((sheet(&app).key, sheet(&app).col), (at, receives.len()));
    assert_eq!(file_text(&app, PARTIAL), PARTIAL_TEXT);

    let mut app = scenario(project());
    let at = step(&app, left);
    walk(&mut app, at);
    alt(&mut app, KeyCode::Up);
    assert_eq!(steps(&app, Phase::Then), [left, receives]);
    assert!(file_text(&app, PARTIAL).contains("    Then 20 EUR are left to refund\n    And the customer receives 10 EUR\n"), "{}", file_text(&app, PARTIAL));

    let mut app = scenario(project());
    walk(&mut app, Key::AddStep(Phase::Given));
    press(&mut app, KeyCode::Enter);
    type_text(&mut app, "the shop is open");
    assert_eq!(steps(&app, Phase::Given), ["a paid order of 30 EUR", "the shop is open"]);
    assert!(file_text(&app, PARTIAL).contains("      | pen  | 10    |\n    And the shop is open\n    When"), "{}", file_text(&app, PARTIAL));

    let mut app = scenario(project());
    let at = step(&app, "10 EUR are refunded");
    walk(&mut app, at);
    press(&mut app, KeyCode::Tab);
    assert_eq!(sheet(&app).key, step(&app, receives));

    let mut app = scenario(project());
    let at = step(&app, receives);
    walk(&mut app, at);
    press(&mut app, KeyCode::End);
    press(&mut app, KeyCode::Enter);
    app.on_paste("it is sent by mail\nwith a receipt\nthe same day");
    assert_eq!(steps(&app, Phase::Then), [receives, "it is sent by mail", "with a receipt", "the same day", left]);

    let mut app = scenario(project());
    walk(&mut app, Key::Title);
    press(&mut app, KeyCode::End);
    type_text(&mut app, "q");
    control(&mut app, 'z');
    assert_eq!(sheet(&app).title, "Refund part of an order");
    control(&mut app, 'y');
    assert_eq!(sheet(&app).title, "Refund part of an orderq");
}

// spec: task-specs-screen/spec-sheet/a-long-line-is-read-whole
#[test]
fn a_long_line_is_read_whole() {
    let words: Vec<String> = (0..60).map(|n| format!("w{n:03}")).collect();
    let long = format!("{}x", words.join(" "));
    assert_eq!(long.chars().count(), 300);
    for (width, height) in [(160, 45), (80, 24)] {
        let mut app = scenario(with(PARTIAL, "10 EUR are refunded", &long));
        let at = step(&app, &long);
        let _ = rendered(&mut app, width, height);
        walk(&mut app, at);
        press(&mut app, KeyCode::End);
        let screen = rendered(&mut app, width, height);
        for word in &words {
            assert!(screen.contains(word.as_str()), "{word} at {width}x{height}:\n{screen}");
        }
        press(&mut app, KeyCode::Up);
        let above = sheet(&app).col;
        assert_eq!(sheet(&app).key, at, "the cursor moves by row");
        assert!(above < 300 && above > 0, "{above}");
        press(&mut app, KeyCode::Down);
        assert_eq!(sheet(&app).key, at);
        assert!(sheet(&app).col > above);
    }
}

// spec: task-specs-screen/spec-sheet/a-table-is-written-by-cells
#[test]
fn a_table_is_written_by_cells() {
    let twenty = Key::Cell(0, 1, 1);
    let at_twenty = || {
        let mut app = scenario(project());
        walk(&mut app, twenty);
        press(&mut app, KeyCode::End);
        app
    };

    let mut app = at_twenty();
    type_text(&mut app, "5");
    assert!(file_text(&app, PARTIAL).contains("      | item | price |\n      | book | 205   |\n      | pen  | 10    |\n"), "{}", file_text(&app, PARTIAL));
    let screen = rendered(&mut app, 160, 45);
    assert!(screen.contains("205"), "{screen}");

    let mut app = at_twenty();
    press(&mut app, KeyCode::Enter);
    assert_eq!(sheet(&app).key, Key::Cell(0, 2, 0));
    assert!(file_text(&app, PARTIAL).contains("| book | 20    |\n      |      |       |\n      | pen"), "{}", file_text(&app, PARTIAL));

    let mut app = at_twenty();
    press(&mut app, KeyCode::Tab);
    assert_eq!(sheet(&app).key, Key::Cell(0, 2, 0));

    let mut app = at_twenty();
    type_text(&mut app, "|");
    assert_eq!(sheet(&app).value(twenty).as_deref(), Some("20"));
    assert_eq!(file_text(&app, PARTIAL), PARTIAL_TEXT);
    let screen = rendered(&mut app, 160, 45);
    let rows = panel_of(&screen, "Título");
    assert_eq!(row_of(&rows, "Una celda no puede llevar barras"), row_of(&rows, "book") + 1, "{screen}");
}

// spec: task-specs-screen/spec-sheet/the-cases-of-a-scenario-are-a-table-of-their-own
#[test]
fn the_cases_of_a_scenario_are_a_table_of_their_own() {
    let cases = "  @unit\n  Scenario Outline: Refund part of an order\n    Given an order of <paid> EUR\n    When it is refunded\n    Then the customer receives it\n\n    Examples:\n      | paid | refunded |\n      | 30   | 10       |\n      | 20   | 20       |\n      | 5    | 5        |\n";
    let mut files = project();
    files[0] = file(PARTIAL, &format!("@spec:billing.partial-refunds\nFeature: Partial refunds\n\n{cases}"));
    let mut app = scenario(files);
    let screen = rendered(&mut app, 160, 45);
    let rows = panel_of(&screen, "Título");
    assert!(row_of(&rows, "Entonces") < row_of(&rows, "Casos"), "{screen}");
    let table = &sheet(&app).element().and_then(|element| element.examples.as_ref()).expect("cases").table;
    assert_eq!((table.columns(), table.rows.len()), (2, 4));

    walk(&mut app, Key::Case(0, 0));
    erase(&mut app);
    type_text(&mut app, "price");
    walk(&mut app, Key::Title);
    let written = file_text(&app, PARTIAL);
    assert!(written.contains("Given an order of <price> EUR"), "{written}");
    assert!(written.contains("| price | refunded |"), "{written}");
    let screen = rendered(&mut app, 160, 45);
    assert!(screen.contains("an order of price EUR") && !screen.contains("<price>"), "{screen}");
    let column = colour_of(&mut app, "an order of", "price");
    assert_eq!(column, TABLE);
    assert_eq!(column, colour_of(&mut app, "price │ refunded", "price"));
    assert_ne!(column, colour_of(&mut app, "an order of", "order"));
}

// spec: task-specs-screen/spec-sheet/how-a-scenario-is-checked-is-chosen-from-a-list
#[test]
fn how_a_scenario_is_checked_is_chosen_from_a_list() {
    for (query, tag, looks_at_files) in [
        ("tests", None, false),
        ("agente", Some("@agent"), false),
        ("persona", Some("@person"), false),
        ("captura", Some("@capture"), true),
        ("vídeo", Some("@video"), true),
    ] {
        let mut app = scenario(project());
        walk(&mut app, Key::Check);
        press(&mut app, KeyCode::Enter);
        type_text(&mut app, query);
        press(&mut app, KeyCode::Enter);
        release(&mut app);
        let screen = rendered(&mut app, 160, 60);
        assert_eq!(screen.contains("Qué se mira"), tag.is_some(), "{query}:\n{screen}");
        assert_eq!(screen.contains("Ficheros que se miran"), looks_at_files, "{query}:\n{screen}");
        let Some(tag) = tag else {
            assert_eq!(file_text(&app, PARTIAL), PARTIAL_TEXT);
            continue;
        };
        assert!(file_text(&app, PARTIAL).contains(&format!("  {tag}\n  Scenario: Refund part of an order")), "{}", file_text(&app, PARTIAL));
        assert_eq!(sheet(&app).key, Key::Criteria(0), "the cursor is in what to look at");
        type_text(&mut app, "the message");
        assert!(file_text(&app, PARTIAL).contains("Criteria: the message"), "{}", file_text(&app, PARTIAL));
    }
}

// spec: task-specs-screen/spec-sheet/with-several-programs-that-run-tests-the-list-names-each-one
#[test]
fn with_several_programs_that_run_tests_the_list_names_each_one() {
    let runners = "[runner.apps]\npath = \"tools/apps\"\n[runner.bazel]\npath = \"tools/bazel\"\n";
    let files: Vec<SpecFileText> = project().into_iter().map(|mut found| {
        if found.path == PROJECT {
            found.text = runners.to_owned();
        }
        found.text = found.text.replace("@unit", "@bazel");
        if found.path == PARTIAL {
            found.text = found.text.replace("Feature: Partial refunds", "@bazel\nFeature: Partial refunds");
        }
        found
    }).collect();
    let mut app = scenario(files);
    walk(&mut app, Key::Check);
    press(&mut app, KeyCode::Enter);
    let pick = sheet(&app).pick.as_ref().expect("the list is open");
    let tests: Vec<(&str, bool)> = pick.items.iter().take(2).map(|item| (item.label.as_str(), item.current)).collect();
    assert_eq!(tests, [("Con tests automáticos (apps)", false), ("Con tests automáticos (bazel)", true)]);
    let screen = rendered(&mut app, 160, 45);
    assert!(screen.contains("● Con tests automáticos (bazel)  (de la spec)"), "{screen}");
    press(&mut app, KeyCode::Up);
    press(&mut app, KeyCode::Enter);
    let written = file_text(&app, PARTIAL);
    assert!(written.contains("@bazel\nFeature: Partial refunds"), "what the spec says stays: {written}");
    assert!(written.contains("  @apps\n  Scenario: Refund part of an order"), "{written}");
}

// spec: task-specs-screen/spec-sheet/a-decision-is-chosen-by-its-title
#[test]
fn a_decision_is_chosen_by_its_title() {
    let mut app = scenario(project());
    walk(&mut app, Key::AddRest);
    press(&mut app, KeyCode::Enter);
    type_text(&mut app, "left");
    let pick = sheet(&app).pick.as_ref().expect("the list is open");
    let listed: Vec<&str> = pick.shown().into_iter().map(|at| pick.items[at].label.as_str()).collect();
    assert_eq!(listed, ["Never more than what is left"]);
    let screen = rendered(&mut app, 160, 45);
    assert!(screen.contains("Never more than what is left") && !screen.contains("Keep the ledger"), "{screen}");
    press(&mut app, KeyCode::Enter);
    assert!(file_text(&app, PARTIAL).contains("@unit @decision:never-more-than-what-is-left\n  Scenario: Refund part"), "{}", file_text(&app, PARTIAL));
    let screen = rendered(&mut app, 160, 45);
    assert!(screen.contains("• Never more than what is left"), "{screen}");
}

// spec: task-specs-screen/spec-sheet/changing-the-title-renames-the-element
#[test]
fn changing_the_title_renames_the_element() {
    let under_title = |app: &mut App, said: &str| {
        let screen = rendered(app, 160, 45);
        let rows = panel_of(&screen, "Título");
        assert_eq!(row_of(&rows, said), 2, "{screen}");
    };
    for (title, said) in [
        ("Two refunds at the same time", None),
        ("Refund part of an order", Some("Aquí ya hay otro con ese nombre")),
        ("···", Some("Un nombre necesita al menos una letra o un número")),
    ] {
        let mut app = scenario_of(project(), ": Two refunds at once");
        erase(&mut app);
        type_text(&mut app, title);
        press(&mut app, KeyCode::Tab);
        release(&mut app);
        assert_eq!(sheet(&app).title, title);
        match said {
            None => {
                assert!(file_text(&app, PARTIAL).contains("Scenario: Two refunds at the same time"), "{}", file_text(&app, PARTIAL));
                assert!(file_text(&app, RECEIPTS).contains("[[partial-refunds/two-refunds-at-the-same-time]]"), "{}", file_text(&app, RECEIPTS));
                let renamed = (file_text(&app, PARTIAL), file_text(&app, RECEIPTS));
                control(&mut app, 'z');
                assert_eq!((file_text(&app, PARTIAL).as_str(), file_text(&app, RECEIPTS).as_str()), (PARTIAL_TEXT, RECEIPTS_TEXT));
                assert_eq!(sheet(&app).title, "Two refunds at once");
                control(&mut app, 'y');
                assert_eq!((file_text(&app, PARTIAL), file_text(&app, RECEIPTS)), renamed);
            }
            Some(said) => {
                under_title(&mut app, said);
                press(&mut app, KeyCode::Tab);
                press(&mut app, KeyCode::BackTab);
                under_title(&mut app, said);
                assert_eq!(file_text(&app, PARTIAL), PARTIAL_TEXT);
                assert_eq!(file_text(&app, RECEIPTS), RECEIPTS_TEXT);
                for _ in 0..=title.chars().count() + ": Two refunds at once".len() {
                    app.on_key(KeyEvent::new(KeyCode::Char('z'), KeyModifiers::CONTROL));
                }
                release(&mut app);
                let screen = rendered(&mut app, 160, 45);
                assert!(sheet(&app).title == "Two refunds at once" && !screen.contains(said), "{screen}");
            }
        }
    }

    let decision = Node { id: "decision:billing/never-more-than-what-is-left", kind: "decision", title: "Never more than what is left", mark: "changed" };
    let mut app = open(Lang::Es, &decision, DECISION, 1, project());
    press(&mut app, KeyCode::End);
    type_text(&mut app, "x");
    assert_eq!(sheet(&app).title, "Never more than what is left");
    assert_eq!(file_text(&app, DECISION), DECISION_TEXT);
    under_title(&mut app, "Esta decisión ya estaba en el proyecto: para cambiarla, sustitúyela");
}

// spec: task-specs-screen/spec-sheet/what-the-sheet-does-not-write-is-shown-and-stays
#[test]
fn what_the_sheet_does_not_write_is_shown_and_stays() {
    let rich = "@spec:billing.partial-refunds
Feature: Partial refunds

  @unit @wip
  Scenario: Refund part of an order
    ```mermaid
    flowchart LR
      order --> refund
    ```
    Crosses: \"billing/api/refund\"
    Assets: specs/billing/refund-flow.mmd
    Given a paid order
    # Paid with a card.
    And a shop that is open
    When 10 EUR are refunded
    Then the customer receives 10 EUR
";
    let mut files = project();
    files[0] = file(PARTIAL, rich);
    let mut app = scenario(files);
    let at = step(&app, "a shop that is open");
    walk(&mut app, at);
    press(&mut app, KeyCode::End);
    type_text(&mut app, " today");
    alt(&mut app, KeyCode::Up);
    let screen = rendered(&mut app, 160, 70);
    let rows = panel_of(&screen, "Título");
    let extras = rows[row_of(&rows, "También tiene")..].join("\n");
    for wanted in ["un diagrama", "el diagrama «refund-flow.mmd»", "billing/api/refund", "@wip", "# Paid with a card.", "c pide el cambio al agente; F2 lo abre como texto"] {
        assert!(extras.contains(wanted), "{wanted}:\n{screen}");
    }
    let expected = rich.replace(
        "    Given a paid order\n    # Paid with a card.\n    And a shop that is open\n",
        "    # Paid with a card.\n    Given a shop that is open today\n    And a paid order\n",
    );
    assert_eq!(file_text(&app, PARTIAL), expected);
}

// spec: task-specs-screen/spec-sheet/only-what-was-written-changes-in-the-file
#[test]
fn only_what_was_written_changes_in_the_file() {
    let mut app = scenario(project());
    let at = step(&app, "10 EUR are refunded");
    walk(&mut app, at);
    press(&mut app, KeyCode::Home);
    press(&mut app, KeyCode::Delete);
    press(&mut app, KeyCode::Delete);
    type_text(&mut app, "15");
    press(&mut app, KeyCode::Esc);
    let requests = sent(&app);
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0]["input"]["fields"]["path"], PARTIAL);
    assert_eq!(requests[0]["input"]["fields"]["text"], PARTIAL_TEXT.replace("When 10 EUR are refunded", "When 15 EUR are refunded"));
}

// spec: task-specs-screen/spec-sheet/the-text-of-the-file-is-one-key-away
#[test]
fn the_text_of_the_file_is_one_key_away() {
    let mut app = scenario(project());
    let at = step(&app, "the customer receives 10 EUR");
    walk(&mut app, at);
    press(&mut app, KeyCode::End);
    press(&mut app, KeyCode::Enter);
    type_text(&mut app, "by card");
    press(&mut app, KeyCode::F(2));
    assert!(app.spec.editor.as_ref().is_some_and(|editor| editor.sheet.is_none()));
    let (row, col) = cursor(&app);
    assert_eq!(line(&app, row), "    And by card");
    assert_eq!(col, line(&app, row).chars().count());
    type_text(&mut app, " today");
    press(&mut app, KeyCode::F(2));
    let key = sheet(&app).key;
    assert_eq!(sheet(&app).value(key).as_deref(), Some("by card today"));
    assert_eq!(sheet(&app).col, "by card today".len());
    for _ in 0..10 {
        control(&mut app, 'z');
    }
    assert_eq!(text(&app), PARTIAL_TEXT);
}

// spec: task-specs-screen/spec-sheet/the-text-that-cannot-be-read-does-not-go-back-to-the-sheet
#[test]
fn the_text_that_cannot_be_read_does_not_go_back_to_the_sheet() {
    let mut app = scenario(project());
    let at = step(&app, "20 EUR are left to refund");
    walk(&mut app, at);
    press(&mut app, KeyCode::F(2));
    press(&mut app, KeyCode::End);
    press(&mut app, KeyCode::Enter);
    type_text(&mut app, "nonsense");
    press(&mut app, KeyCode::F(2));
    release(&mut app);
    assert!(app.spec.editor.as_ref().is_some_and(|editor| editor.sheet.is_none()), "the text stays");
    assert_eq!(path(&app), PARTIAL);
    assert!(line(&app, cursor(&app).0).contains("nonsense"), "{}", text(&app));
    let screen = rendered(&mut app, 160, 45);
    assert!(screen.contains("Corrige esta línea para volver a la ficha"), "{screen}");
    assert!(screen.lines().any(|row| row.contains('!') && row.contains("nonsense")), "its line is marked:\n{screen}");
}

fn fix_of(app: &App, said: &str) -> usize {
    let issues = app.spec.editor.as_ref().expect("the editor is open").issues();
    issues.iter().position(|issue| issue.said == said).unwrap_or_else(|| panic!("no «{said}» in {issues:?}"))
}

// spec: task-specs-screen/spec-sheet/a-problem-is-said-beside-its-field-with-a-way-out
#[test]
fn a_problem_is_said_beside_its_field_with_a_way_out() {
    let outline = "@spec:billing.partial-refunds\nFeature: Partial refunds\n\n  @unit\n  Scenario Outline: Refund part of an order\n    Given an order of <paid> EUR\n    When it is refunded\n    Then the customer receives <price>\n    And the ledger is updated\n\n    Examples:\n      | paid |\n      | 30   |\n";
    let mut priced = project();
    priced[0] = file(PARTIAL, outline);
    let twice = format!("{PARTIAL_TEXT}\n  @unit\n  Scenario: Two refunds at once\n    Given a paid order\n    When two refunds arrive\n    Then none is paid\n");
    let mut doubled = project();
    doubled[0] = file(PARTIAL, &twice);
    let title = ": Refund part of an order";
    // Each way out: its label, what is written after taking it, what the file then holds and lacks.
    type Way = (&'static str, &'static str, &'static str, Option<&'static str>);
    let cases: [(Vec<SpecFileText>, &str, &str, &str, &[Way]); 7] = [
        (with(PARTIAL, "    Then the customer receives 10 EUR\n    And 20 EUR are left to refund\n", ""), title, "Entonces", "Falta decir qué pasa al final",
            &[("Escribir el resultado", "done", "    Then done\n", None)]),
        (with(PARTIAL, "    When 10 EUR are refunded\n", ""), title, "Cuando", "Falta decir qué se hace", &[("Escribir la acción", "done", "    When done\n", None)]),
        (with(PARTIAL, SCENARIO_HEAD, BROKEN_DECISION), title, "Se apoya en", "No hay ninguna decisión con ese nombre", &[
            ("Usar «Never more than what is left»", "", "@decision:never-more-than-what-is-left\n", None),
            ("Elegir otra decisión", "Keep", "@decision:keep-the-ledger\n", Some("what-is-lef")),
            ("Quitarla", "", "Scenario: Refund part of an order", Some("@decision:")),
        ]),
        (with(PARTIAL, SCENARIO_HEAD, "  @person\n  Scenario: Refund part of an order"), title, "Qué se mira", "Falta decir en qué se fija quien lo revisa",
            &[("Escribir qué se mira", "the sum", "Criteria: the sum", None)]),
        (with(PARTIAL, SCENARIO_HEAD, "  @capture\n  Scenario: Refund part of an order\n    Criteria: the receipt"), title, "Ficheros que se miran",
            "Falta decir qué captura hay que mirar", &[("Escribir el fichero", "a.png", "Evidence: a.png", None)]),
        (priced, title, "the customer receives <price>", "No hay ninguna columna «price» en los casos", &[
            ("Añadir la columna", "", "| paid | price |", None),
            ("Quitar los signos < y >", "", "Then the customer receives price\n", Some("<price>")),
        ]),
        (doubled, ": Two refunds at once", "Título", "Aquí ya hay otro con ese nombre", &[("Cambiar el título", " again", "Scenario: Two refunds at once again", None)]),
    ];
    for (files, opened, after, said, fixes) in cases {
        for (at, (fix, typed, holds, lacks)) in fixes.iter().enumerate() {
            let mut app = scenario_of(files.clone(), opened);
            let screen = rendered(&mut app, 160, 60);
            let rows = panel_of(&screen, "Título");
            let field = row_of(&rows, after);
            // A heading starts one column in; what is under it starts further in or with the cursor.
            let next = rows[field + 1..].iter().position(|row| row.starts_with(' ') && row.chars().nth(1).is_some_and(|c| c != ' ' && c != '›'));
            let section = &rows[field..next.map_or(rows.len(), |at| field + 1 + at)];
            let message = field + row_of(section, said);
            // A step's problem is right under that step, before the others of its phase.
            if after.contains('<') {
                assert_eq!(message, field + 1, "{screen}");
            }
            assert!(rows[message + 1 + at].contains(fix), "{fix}:\n{screen}");
            let n = fix_of(&app, said);
            walk(&mut app, Key::Fix(n, at));
            press(&mut app, KeyCode::Enter);
            type_text(&mut app, typed);
            if sheet(&app).pick.is_some() {
                press(&mut app, KeyCode::Enter);
            }
            // A title is written once the cursor leaves it.
            if sheet(&app).key == Key::Title {
                press(&mut app, KeyCode::Tab);
            }
            release(&mut app);
            let written = file_text(&app, PARTIAL);
            assert!(written.contains(holds) && lacks.is_none_or(|lacks| !written.contains(lacks)), "{fix}:\n{written}");
        }
    }
}

// spec: task-specs-screen/spec-sheet/a-problem-without-words-of-its-own-is-still-said-and-can-be-put-right
#[test]
fn a_problem_without_words_of_its_own_is_still_said_and_can_be_put_right() {
    let mut app = scenario(with(PARTIAL, "10 EUR are refunded", "10 EUR are refunded for [[nobody]]"));
    let said = "`[[nobody]]` no nombra nada declarado en `billing`";
    let screen = rendered(&mut app, 160, 45);
    let at = |needle: &str| screen.find(needle).unwrap_or_else(|| panic!("lacks «{needle}»:\n{screen}"));
    assert!(at(said) < at("Verlo en el texto") && at("Verlo en el texto") < at("Título"), "{screen}");
    let n = fix_of(&app, said);
    walk(&mut app, Key::Fix(n, 0));
    press(&mut app, KeyCode::Enter);
    assert!(app.spec.editor.as_ref().is_some_and(|editor| editor.sheet.is_none()), "the text opens");
    assert!(line(&app, cursor(&app).0).contains("for [[nobody]]"), "{}", text(&app));
}

// spec: task-specs-screen/spec-sheet/taking-a-way-out-puts-the-problem-right
#[test]
fn taking_a_way_out_puts_the_problem_right() {
    let mut app = scenario(with(PARTIAL, SCENARIO_HEAD, BROKEN_DECISION));
    let screen = rendered(&mut app, 160, 45);
    assert!(screen.contains("1 cosa por arreglar"), "{screen}");
    walk(&mut app, Key::Fix(0, 0));
    press(&mut app, KeyCode::Enter);
    release(&mut app);
    assert!(file_text(&app, PARTIAL).contains("@decision:never-more-than-what-is-left\n"), "{}", file_text(&app, PARTIAL));
    let screen = rendered(&mut app, 160, 45);
    for gone in ["por arreglar", "No hay ninguna decisión", "Usar «", "Quitarla"] {
        assert!(!screen.contains(gone), "{gone}:\n{screen}");
    }
}

// spec: task-specs-screen/spec-sheet/ctrl-n-goes-to-the-next-thing-to-put-right
#[test]
fn ctrl_n_goes_to_the_next_thing_to_put_right() {
    let mut files = with(PARTIAL, "    Then the customer receives 10 EUR\n    And 20 EUR are left to refund\n", "");
    files[0].text = files[0].text.replace("    Then only one is paid\n", "");
    let mut app = scenario(files);
    control(&mut app, 'n');
    assert_eq!((sheet(&app).title.as_str(), sheet(&app).key), ("Refund part of an order", Key::Fix(0, 0)));
    control(&mut app, 'n');
    assert_eq!((sheet(&app).title.as_str(), sheet(&app).key), ("Two refunds at once", Key::Fix(0, 0)));
}

/// The sheet `a` on the spec opens with the start at `choice`, counted from 0.
fn new_scenario(choice: usize) -> App {
    let mut add = action("spec_text:t-1@1~add-spec", "Añadir", "a");
    add["presentation"] = json!("menu");
    add["options"] = json!([{"id": "scenario", "label": "Un escenario", "style": "plain",
        "input": {"kind": "text", "placeholder": "Título", "required": true, "multiline": false, "secret": false}}]);
    let mut app = map_app(Lang::Es, &SPEC, vec![edit(PARTIAL, 2), add]);
    press(&mut app, KeyCode::Char('a'));
    press(&mut app, KeyCode::Char(char::from(b'1' + choice as u8)));
    deliver(&mut app, part(0, 1, project()));
    release(&mut app);
    app
}

// spec: task-specs-screen/edits-on-the-map/adding-to-a-spec-offers-what-to-describe
#[test]
fn adding_to_a_spec_offers_what_to_describe() {
    let mut add = action("spec_text:t-1@1~add-spec", "Añadir", "a");
    add["presentation"] = json!("menu");
    add["options"] = json!([{"id": "scenario", "label": "Un escenario", "style": "plain",
        "input": {"kind": "text", "placeholder": "Título", "required": true, "multiline": false, "secret": false}}]);
    let mut app = map_app(Lang::Es, &SPEC, vec![edit(PARTIAL, 2), add]);
    press(&mut app, KeyCode::Char('a'));
    let screen = rendered(&mut app, 160, 45);
    for offered in ["Algo que funciona", "Algo que se rechaza", "Lo mismo con varios datos", "Un límite", "Algo que se mira", "En blanco"] {
        assert!(screen.contains(offered), "{offered}:\n{screen}");
    }
    assert!(!screen.contains("Un escenario") && !screen.contains("Título"), "{screen}");
    press(&mut app, KeyCode::Char('2'));
    deliver(&mut app, part(0, 1, project()));
    release(&mut app);
    assert_eq!(sheet(&app).title, "");
    assert!(sent(&app).is_empty() && app.spec.saves.is_empty());
}

// spec: task-specs-screen/spec-sheet/a-new-scenario-starts-from-what-is-to-be-described
#[test]
fn a_new_scenario_starts_from_what_is_to_be_described() {
    let starts: [&[&str]; 6] = [
        &["la situación de partida", "lo que alguien hace", "lo que consigue"],
        &["la situación en la que no se puede", "lo que alguien intenta", "se rechaza con el mensaje «…»", "todo queda como estaba"],
        &["lo que cambia en cada caso va en la tabla"],
        &["justo en el límite", "justo por encima"],
        &["lo que se ve", "en qué hay que fijarse"],
        &[],
    ];
    for (choice, hints) in starts.into_iter().enumerate() {
        let mut app = new_scenario(choice);
        assert_eq!((sheet(&app).key, sheet(&app).title.as_str()), (Key::Title, ""), "{choice}");
        let screen = rendered(&mut app, 160, 60);
        for hint in hints {
            let shown = format!("‹{hint}›");
            assert!(screen.contains(&shown), "{shown}:\n{screen}");
            assert_eq!(colour_of(&mut app, &shown, hint), DIM, "{hint}");
        }
        let element = sheet(&app).element().expect("an element");
        let cases = element.examples.as_ref().map(|examples| (examples.table.columns(), examples.table.rows.len()));
        match choice {
            2 => {
                assert_eq!(cases, Some((2, 3)));
                assert!(element.examples.iter().flat_map(|examples| &examples.table.rows).all(|row| row.cells.iter().all(String::is_empty)));
                assert!(screen.contains("Casos"), "{screen}");
            }
            3 => assert_eq!(cases.map(|(_, rows)| rows), Some(3), "a header and 2 rows"),
            4 => assert!(screen.contains("Lo revisa una persona") && screen.contains("Qué se mira"), "{screen}"),
            5 => {
                assert!(!screen.contains('‹'), "no hint:\n{screen}");
                for phase in [Phase::Given, Phase::When, Phase::Then] {
                    assert_eq!(steps(&app, phase), [""]);
                }
                for heading in ["Partiendo de", "Cuando", "Entonces"] {
                    assert!(screen.contains(heading), "{screen}");
                }
            }
            _ => assert_eq!(cases, None),
        }
    }
}

// spec: task-specs-screen/edits-on-the-map/a-new-scenario-is-written-inside-the-spec-that-was-chosen
#[test]
fn a_new_scenario_is_written_inside_the_spec_that_was_chosen() {
    let ruled = "@spec:billing.partial-refunds\nFeature: Partial refunds\n\n  Rule: Paid orders\n\n    @unit\n    Scenario: One\n      When it is refunded\n      Then it is paid back\n\n  Rule: Open orders\n\n    @unit\n    Scenario: Two\n      When it is refunded\n      Then nothing is paid\n";
    for (line, above, before) in [(2, "Partial refunds", Some("Rule: Paid orders")), (4, "Partial refunds › Paid orders", Some("Rule: Open orders")), (11, "Partial refunds › Open orders", None)] {
        let mut add = action("spec_text:t-1@1~add-spec", "Añadir", "a");
        add["presentation"] = json!("menu");
        add["options"] = json!([{"id": "scenario", "label": "Un escenario", "style": "plain",
            "input": {"kind": "text", "placeholder": "Título", "required": true, "multiline": false, "secret": false}}]);
        let mut app = map_app(Lang::Es, &SPEC, vec![edit(PARTIAL, line), add]);
        press(&mut app, KeyCode::Char('a'));
        press(&mut app, KeyCode::Char('6'));
        let mut files = project();
        files[0] = file(PARTIAL, ruled);
        deliver(&mut app, part(0, 1, files));
        release(&mut app);
        let screen = rendered(&mut app, 160, 45);
        assert!(screen.contains(&format!("billing › {above}")), "{screen}");
        assert!(!screen.contains(&format!("billing › {above} ›")), "{screen}");
        type_text(&mut app, "Three");
        let written = file_text(&app, PARTIAL);
        let added = written.find("Scenario: Three").expect("written");
        assert_eq!(before.map(|next| written.find(next).expect("the next rule") > added), before.map(|_| true), "{written}");
        let chosen = written.lines().nth(line as usize - 1).expect("the chosen spec");
        assert!(written.find(chosen).expect("the chosen spec") < added, "{written}");
    }
}

// spec: task-specs-screen/spec-sheet/hints-are-never-part-of-the-specs
#[test]
fn hints_are_never_part_of_the_specs() {
    let mut app = new_scenario(1);
    type_text(&mut app, "Refund twice");
    press(&mut app, KeyCode::Tab);
    press(&mut app, KeyCode::Tab);
    type_text(&mut app, "the same order is refunded again");
    press(&mut app, KeyCode::Tab);
    type_text(&mut app, "it is refused");
    press(&mut app, KeyCode::Esc);
    let requests = sent(&app);
    assert_eq!(requests.len(), 1);
    let expected = format!("{PARTIAL_TEXT}\n  Scenario: Refund twice\n    When the same order is refunded again\n    Then it is refused\n");
    assert_eq!(requests[0]["input"]["fields"]["text"], expected);
}

// spec: task-specs-screen/spec-sheet/a-new-sheet-left-without-writing-leaves-nothing
#[test]
fn a_new_sheet_left_without_writing_leaves_nothing() {
    let mut app = new_scenario(0);
    press(&mut app, KeyCode::Esc);
    assert!(app.spec.editor.is_none());
    assert_eq!(selected(&app), SPEC_NODE);
    assert!(sent(&app).is_empty());
    assert!(app.spec.saves.is_empty());
    let screen = rendered(&mut app, 160, 45);
    assert!(screen.contains("Partial refunds"), "{screen}");
}

// spec: task-specs-screen/spec-sheet/what-is-still-to-be-written-is-not-an-error
#[test]
fn what_is_still_to_be_written_is_not_an_error() {
    let mut app = new_scenario(0);
    type_text(&mut app, "Refund twice");
    release(&mut app);
    press(&mut app, KeyCode::Tab);
    press(&mut app, KeyCode::Tab);
    release(&mut app);
    let screen = rendered(&mut app, 160, 45);
    for hint in ["‹lo que alguien hace›", "‹lo que consigue›"] {
        assert!(screen.contains(hint), "{screen}");
    }
    assert!(!screen.contains("por arreglar"), "{screen}");
    press(&mut app, KeyCode::Tab);
    release(&mut app);
    let screen = rendered(&mut app, 160, 45);
    let rows = panel_of(&screen, "Título");
    let when = row_of(&rows, "Cuando");
    let then = row_of(&rows, "Entonces");
    assert!(rows[when..then].iter().any(|row| row.contains("Falta decir qué se hace")), "{screen}");
}

// spec: task-specs-screen/spec-sheet/what-is-added-opens-in-its-sheet
#[test]
fn what_is_added_opens_in_its_sheet() {
    let component = Node { id: "component:billing", kind: "component", title: "billing", mark: "changed" };
    let group = Node { id: "components", kind: "group", title: "Componentes", mark: "changed" };
    let input = json!({"kind": "text", "placeholder": "Título", "required": true, "multiline": false, "secret": false});
    let option = |id: &str, label: &str| json!({"id": id, "label": label, "style": "plain", "input": input});
    for (target, options, chosen, field) in [
        (&component, vec![option("spec", "Una spec"), option("decision", "Una decisión")], 0, Key::Prose(0)),
        (&component, vec![option("spec", "Una spec"), option("decision", "Una decisión")], 1, Key::Section(0, 0)),
        (&group, vec![option("component", "Un componente")], 0, Key::Prose(0)),
    ] {
        let option = options[chosen]["id"].as_str().unwrap().to_owned();
        let handle = alondra_domain_model::specs::handle(target.id);
        let mut add = action(&format!("spec_text:t-1@1~add-{handle}"), "Añadir", "a");
        add["presentation"] = json!("menu");
        add["options"] = json!(options);
        let mut app = map_app(Lang::Es, target, vec![add]);
        press(&mut app, KeyCode::Char('a'));
        if options.len() > 1 {
            press(&mut app, KeyCode::Char(char::from(b'1' + chosen as u8)));
        }
        type_text(&mut app, "Refund twice");
        press(&mut app, KeyCode::Enter);
        let request = sent(&app).pop().expect("the command is sent");

        let mut files = project();
        let texts = files.iter().map(|file| (file.path.clone(), file.text.clone())).collect();
        let done = alondra_spec_sheet::commands::run("specs", &texts, "add", &handle, &option, "Refund twice", alondra_domain_model::specs::handle)
            .expect("the daemon adds it");
        let alondra_spec_sheet::commands::Open::Editor { path: added, line: at } = done.open else { panic!("a sheet to open") };
        for (path, new) in done.changes {
            files.retain(|file| file.path != path);
            files.extend(new.map(|new| file(&path, &new)));
        }
        let reply = view_action_result(json!({"outcome": "applied", "stamp": "Added", "revision": 2, "open": {"kind": "editor", "path": added, "line": at}}));
        app.on_msg(Msg::ViewAction { request, result: reply });
        deliver(&mut app, part(0, 1, files));
        release(&mut app);
        assert_eq!(sheet(&app).title, "Refund twice", "{option}");
        assert_eq!(sheet(&app).key, field, "{option}");
        type_text(&mut app, "Written here");
        assert!(file_text(&app, sheet(&app).path.as_str()).contains("Written here"), "{option}");
    }
}

/// The preview of the edit as the daemon draws it: the map, with what changed on the scenario.
fn preview_map() -> views::View {
    let mut map = map_on(&SCENARIO, vec![]);
    for found in map["nodes"].as_array_mut().unwrap() {
        if found["id"] == SCENARIO_NODE {
            found["blocks"] = json!([
                {"type": "text", "text": "Antes: the customer receives 10 EUR"},
                {"type": "text", "text": "Ahora: the customer receives 10 EUR by card"},
            ]);
        }
    }
    map["selected"] = json!("summary");
    let mut value = plan_value(map, Lang::Es);
    value["key"] = json!(preview_key("t-1"));
    value["tabs"] = json!([]);
    let mut shown = value["sections"][1].take();
    shown.as_object_mut().unwrap().remove("tab");
    value["sections"] = json!([shown]);
    plan_view_of(value)
}

/// The preview of an edit with errors: each one by the title of its element.
fn preview_errors() -> views::View {
    let mut value = plan_value(map_on(&SCENARIO, vec![]), Lang::Es);
    value["key"] = json!(preview_key("t-1"));
    value["tabs"] = json!([]);
    value["sections"] = json!([{"id": "errors", "collapsed": false, "items": [
        {"type": "row", "id": "error:0", "icon": "history", "title": "Refund part of an order", "subtitle": "Falta decir qué se hace", "depth": 0, "struck": false},
    ]}]);
    plan_view_of(value)
}

// spec: task-specs-screen/spec-sheet/leaving-the-sheet-shows-what-was-changed
#[test]
fn leaving_the_sheet_shows_what_was_changed() {
    let mut app = scenario(project());
    press(&mut app, KeyCode::Esc);
    assert!(app.spec.editor.is_none());
    assert_eq!(selected(&app), SCENARIO_NODE);
    assert!(sent(&app).is_empty());

    let changed = || {
        let mut app = scenario(project());
        let at = step(&app, "the customer receives 10 EUR");
        walk(&mut app, at);
        press(&mut app, KeyCode::End);
        type_text(&mut app, " by card");
        app
    };
    let mut app = changed();
    press(&mut app, KeyCode::Esc);
    assert_eq!(sent(&app).len(), 1, "the edit is kept in Alondra");
    confirm(&mut app, 1);
    assert_eq!(app.view_navigation.last(), Some(&preview_key("t-1")));
    app.on_msg(Msg::ViewCard { key: preview_key("t-1"), result: Ok(preview_map()) });
    assert_eq!(selected(&app), SCENARIO_NODE);
    let screen = rendered(&mut app, 160, 45);
    assert!(screen.contains("Antes") && screen.contains("Ahora"), "{screen}");

    let mut app = scenario(project());
    let at = step(&app, "10 EUR are refunded");
    walk(&mut app, at);
    erase(&mut app);
    press(&mut app, KeyCode::Backspace);
    press(&mut app, KeyCode::Esc);
    assert_eq!(sent(&app).len(), 1);
    confirm(&mut app, 1);
    assert_eq!(app.view_navigation.last(), Some(&preview_key("t-1")));
    app.on_msg(Msg::ViewCard { key: preview_key("t-1"), result: Ok(preview_errors()) });
    let screen = rendered(&mut app, 160, 45);
    assert!(screen.contains("Refund part of an order") && screen.contains("Falta decir qué se hace"), "{screen}");

    let mut app = changed();
    press(&mut app, KeyCode::Esc);
    let screen = rendered(&mut app, 160, 45);
    assert!(app.spec.editor.is_none());
    assert_eq!(selected(&app), SCENARIO_NODE);
    assert!(screen.contains("Guardando tu edición…"), "{screen}");
    let id = app.spec.saves[0].id;
    app.on_msg(Msg::SpecSaved { id, result: Err(Delivery::Unanswered) });
    app.mac_answered();
    let requests = sent(&app);
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0], requests[1], "the text is sent again");
}

// spec: task-specs-screen/spec-sheet/writing-in-the-sheet-waits-for-nothing
#[test]
fn writing_in_the_sheet_waits_for_nothing() {
    let mut app = scenario(project());
    let at = step(&app, "10 EUR are refunded");
    walk(&mut app, at);
    press(&mut app, KeyCode::End);
    assert!(app.spec.held.is_empty());
    let words: Vec<String> = (0..40).map(|n| format!("z{n:03}")).collect();
    let typed: String = words.iter().map(|word| format!(" {word}")).collect();
    assert_eq!(typed.chars().count(), 200);
    type_text(&mut app, &typed);
    assert!(!app.spec.held.is_empty(), "the check is held");
    let screen = rendered(&mut app, 160, 45);
    for word in &words {
        assert!(screen.contains(word.as_str()), "{word}:\n{screen}");
    }
    assert!(sent(&app).is_empty());
}

// spec: task-specs-screen/spec-sheet/with-another-version-of-probata-the-sheet-still-writes
#[test]
fn with_another_version_of_probata_the_sheet_still_writes() {
    let line = line_of(&project(), PARTIAL, ": Refund part of an order");
    let mut app = map_app(Lang::Es, &SCENARIO, vec![edit(PARTIAL, line)]);
    press(&mut app, KeyCode::Char('e'));
    app.spec.editor.as_mut().expect("the editor opens").own_probata = "0.9.0";
    let mut answer = part(0, 1, with(PARTIAL, "    Then the customer receives 10 EUR\n    And 20 EUR are left to refund\n", ""));
    answer.probata = "0.9.1".into();
    deliver(&mut app, answer);
    release(&mut app);
    let _ = rendered(&mut app, 160, 45);
    let at = step(&app, "10 EUR are refunded");
    walk(&mut app, at);
    press(&mut app, KeyCode::End);
    type_text(&mut app, " now");
    assert!(file_text(&app, PARTIAL).contains("When 10 EUR are refunded now"));
    let screen = rendered(&mut app, 160, 45);
    for wanted in ["lleva otra versión de Probata", "0.9.0", "0.9.1"] {
        assert!(screen.contains(wanted), "{screen}");
    }
    assert!(!screen.contains("por arreglar") && !screen.contains("Falta decir"), "{screen}");
}

// spec: task-specs-screen/spec-sheet/every-key-of-the-sheet-can-be-found
#[test]
fn every_key_of_the_sheet_can_be_found() {
    for (lang, enters, described, space) in [
        (Lang::En, ["new line", "new row", "open the list", "add it", "put it right"], "move the line", "Space"),
        (Lang::Es, ["línea nueva", "fila nueva", "abrir la lista", "añadirlo", "arreglarlo"], "mover la línea", "Espacio"),
    ] {
        let files = with(PARTIAL, SCENARIO_HEAD, BROKEN_DECISION);
        let line = line_of(&files, PARTIAL, ": Refund part of an order");
        let mut app = open(lang, &SCENARIO, PARTIAL, line, files);
        let written = step(&app, "10 EUR are refunded");
        for (key, enter) in [written, Key::Cell(0, 1, 1), Key::Check, Key::AddStep(Phase::Given), Key::Fix(0, 0)].into_iter().zip(enters) {
            walk(&mut app, key);
            assert_eq!(super::spec_draw::footer(&app).first().cloned(), Some(("⏎".to_owned(), enter.to_owned())), "{key:?}");
            let screen = rendered(&mut app, 160, 45);
            assert!(screen.contains(enter), "{screen}");
        }
        press(&mut app, KeyCode::F(1));
        assert!(app.help);
        let help: String = draw::help_lines(&app, 94).iter().map(|line| format!("{line}\n")).collect();
        for key in ["←↑↓→", "Home / End", "PgUp / PgDn", "Tab / Shift+Tab", "Enter", "Backspace / Del", "Alt+↑↓", "Ctrl+Z / Ctrl+Y",
            "Ctrl+N", space, "F2", "Ctrl+P", "F1", "Esc", "Ctrl+C", described]
        {
            assert!(help.contains(key), "{key}:\n{help}");
        }
        press(&mut app, KeyCode::Esc);
        assert!(!app.help);
    }
}

/// The drawing of the states, as the map of the specs generates it for this machine.
const DRAWING: &str = "```mermaid
stateDiagram-v2
  state \"paid\" as n0
  state \"part-refunded\" as n1
  state \"refunded\" as n2
  [*] --> n0
  n0 --> n1 : refund-part #91;money is left after it#93;
  n1 --> n1 : refund-part #91;money is left after it#93;
  n0 --> n2 : refund-rest
  n1 --> n2 : refund-rest
  n2 --> [*]
```";

/// The panel of the sheet of the machine, tall enough to hold all of it.
fn machine_panel(app: &mut App) -> Vec<String> {
    let screen = rendered(app, 160, 120);
    panel_of(&screen, "Estados")
}

fn drawing_of(app: &mut App) -> String {
    let rows = machine_panel(app);
    rows[row_of(&rows, "Así queda")..].join("\n")
}

// spec: task-specs-screen/state-sheet/the-sheet-lists-the-states-and-what-can-happen
#[test]
fn the_sheet_lists_the_states_and_what_can_happen() {
    let mut app = machine_sheet(MACHINE_TEXT);
    let rows = machine_panel(&mut app);
    let happens = row_of(&rows, "Qué puede pasar");
    let states = &rows[..happens];
    let paid = row_of(states, "• paid");
    assert!(states[paid + 1].contains("empieza aquí"), "{rows:?}");
    let part = row_of(states, "• part refunded");
    assert!(!states[part + 1].contains("aquí"), "{rows:?}");
    let refunded = row_of(states, "• refunded");
    assert!(states[refunded + 1].contains("termina aquí"), "{rows:?}");
    let head = &rows[row_of(&rows, "Qué pasa")];
    for column in ["Desde", "Queda en", "Solo si"] {
        assert!(head.contains(column), "{head}");
    }
    assert!(row_of(&rows, "refund part ") < row_of(&rows, "refund rest"), "{rows:?}");

    let width = sheet(&app).width;
    let drawn = drawing_of(&mut app);
    for line in super::md::render(&super::md::parse(DRAWING), width - 4).lines {
        let line: String = line.spans.iter().map(|span| span.content.as_ref()).collect();
        assert!(drawn.contains(line.trim()), "lacks «{line}»:\n{drawn}");
    }
}

/// Opens the list at `key`, goes `down` rows and takes what is there.
fn choose(app: &mut App, key: Key, down: usize) {
    walk(app, key);
    press(app, KeyCode::Enter);
    for _ in 0..down {
        press(app, KeyCode::Down);
    }
    press(app, KeyCode::Enter);
}

// spec: task-specs-screen/state-sheet/the-table-is-edited-by-choosing-and-writing
#[test]
fn the_table_is_edited_by_choosing_and_writing() {
    type Does = fn(&mut App);
    let cases: [(Does, String, &str); 7] = [
        (
            |app| {
                walk(app, Key::AddState);
                press(app, KeyCode::Enter);
                type_text(app, "on hold");
            },
            MACHINE_TEXT.replace("\"refunded!\"]", "\"refunded!\", \"on-hold\"]"),
            "on-hold",
        ),
        (
            |app| choose(app, Key::State(1), 1),
            MACHINE_TEXT.replacen("\"part-refunded\", \"refunded!\"", "\"part-refunded!\", \"refunded!\"", 1),
            "part-refunded",
        ),
        (
            |app| {
                walk(app, Key::State(1));
                press(app, KeyCode::Home);
                for _ in 0..4 {
                    press(app, KeyCode::Right);
                }
                type_text(app, "ly");
            },
            MACHINE_TEXT.replace("part-refunded", "partly-refunded"),
            "partly-refunded",
        ),
        (
            |app| {
                walk(app, Key::Event(1, 1));
                press(app, KeyCode::Enter);
                press(app, KeyCode::Char(' '));
                press(app, KeyCode::Enter);
            },
            MACHINE_TEXT.replace("from = [\"paid\", \"part-refunded\"], to = \"refunded\"", "from = \"part-refunded\", to = \"refunded\""),
            "refund-rest",
        ),
        (
            |app| choose(app, Key::Event(0, 2), 1),
            MACHINE_TEXT.replace("to = \"part-refunded\", guard", "to = \"refunded\", guard"),
            "refund-part",
        ),
        (
            |app| {
                walk(app, Key::AddEvent);
                press(app, KeyCode::Enter);
                type_text(app, "cancel");
                choose(app, Key::Event(2, 2), 2);
            },
            MACHINE_TEXT.replace("to = \"refunded\" },\n]", "to = \"refunded\" },\n  { event = \"cancel\", from = \"paid\", to = \"refunded\" },\n]"),
            "cancel",
        ),
        (
            |app| {
                walk(app, Key::Event(0, 3));
                erase(app);
            },
            MACHINE_TEXT.replace(", guard = \"money is left after it\"", ""),
            "refund-part",
        ),
    ];
    for (does, expected, drawn) in cases {
        assert_ne!(expected, MACHINE_TEXT);
        let mut app = machine_sheet(MACHINE_TEXT);
        does(&mut app);
        assert_eq!(file_text(&app, MACHINE), expected);
        let drawing = drawing_of(&mut app);
        assert!(drawing.contains(drawn), "{drawn}:\n{drawing}");
        if !expected.contains("guard") {
            assert!(!drawing.contains("money is left"), "{drawing}");
        }
    }
}

// spec: task-specs-screen/state-sheet/the-lists-offer-only-the-states-there-are
#[test]
fn the_lists_offer_only_the_states_there_are() {
    let mut app = machine_sheet(MACHINE_TEXT);
    walk(&mut app, Key::Event(0, 2));
    press(&mut app, KeyCode::Enter);
    let pick = sheet(&app).pick.as_ref().expect("the list is open");
    let listed: Vec<(&str, bool)> = pick.items.iter().map(|item| (item.label.as_str(), item.current)).collect();
    assert_eq!(listed, [("paid", false), ("part refunded", true), ("refunded", false)]);
    assert_eq!(pick.sel, 1);
    let screen = rendered(&mut app, 160, 45);
    assert!(screen.contains("● part refunded"), "{screen}");
}

// spec: task-specs-screen/state-sheet/a-state-that-is-used-is-not-taken-out-by-accident
#[test]
fn a_state_that_is_used_is_not_taken_out_by_accident() {
    let mut app = machine_sheet(MACHINE_TEXT);
    choose(&mut app, Key::State(2), 2);
    let screen = rendered(&mut app, 160, 45);
    assert!(screen.contains("¿Quitar «refunded» y lo que lleva a él?"), "{screen}");
    assert_eq!(file_text(&app, MACHINE), MACHINE_TEXT, "it asks first");
    press(&mut app, KeyCode::Enter);
    let expected = MACHINE_TEXT
        .replace(", \"refunded!\"", "")
        .replace("  { event = \"refund-rest\", from = [\"paid\", \"part-refunded\"], to = \"refunded\" },\n", "");
    assert_eq!(file_text(&app, MACHINE), expected);

    let held = MACHINE_TEXT.replace("\"refunded!\"]", "\"refunded!\", \"on-hold\"]");
    let mut app = machine_sheet(&held);
    choose(&mut app, Key::State(3), 2);
    assert!(sheet(&app).confirm.is_none(), "nothing is asked");
    assert_eq!(file_text(&app, MACHINE), MACHINE_TEXT);
    control(&mut app, 'z');
    assert_eq!(file_text(&app, MACHINE), held);
}

// spec: task-specs-screen/state-sheet/what-is-wrong-with-the-states-is-said-with-a-way-out
#[test]
fn what_is_wrong_with_the_states_is_said_with_a_way_out() {
    let held = MACHINE_TEXT.replace("\"refunded!\"]", "\"refunded!\", \"on-hold\"]");
    let event = |written: &str| held.replace("to = \"refunded\" },\n]", &format!("to = \"refunded\" }},\n  {written},\n]"));
    for (machine, from, to, said, fixes) in [
        (MACHINE_TEXT.replace("\"paid*\"", "\"paid\""), "Estados", "Qué puede pasar", "Falta decir en qué estado empieza", &["Elegir el estado inicial"][..]),
        (MACHINE_TEXT.replace("to = \"refunded\" }", "to = \"refundd\" }"), "refund rest", "Así queda", "No hay ningún estado «refundd»",
            &["Usar «refunded»", "Elegir otro estado"]),
        (event("{ event = \"resume\", from = \"on-hold\", to = \"paid\" }"), "• on hold", "+ otro estado", "Nada lleva a este estado",
            &["Añadir lo que lleva a él", "Quitarlo"]),
        (event("{ event = \"hold\", from = \"paid\", to = \"on-hold\" }"), "• on hold", "+ otro estado", "De este estado no se sale",
            &["Añadir lo que lo saca de ahí", "Marcar que termina aquí"]),
    ] {
        let mut app = machine_sheet(&machine);
        let rows = machine_panel(&mut app);
        let start = row_of(&rows, from);
        let end = start + row_of(&rows[start..], to);
        let beside = &rows[start..end];
        let message = row_of(beside, said);
        for (at, fix) in fixes.iter().enumerate() {
            assert!(beside[message + 1 + at].contains(fix), "{fix}: {rows:?}");
        }
    }
}

// spec: task-specs-screen/state-sheet/comments-and-settings-of-the-file-stay
#[test]
fn comments_and_settings_of_the_file_stay() {
    let machine = format!(
        "depends = [\"ledger\"]\n\n{}\n[machine.Receipt]\nverify = [\"unit\"]\nstates = [\"asked*\", \"sent!\"]\ntransitions = [{{ event = \"send\", from = \"asked\", to = \"sent\" }}]\n",
        MACHINE_TEXT.replace("transitions = [", "# Money only goes back.\ntransitions = ["),
    );
    let mut app = machine_sheet(&machine);
    walk(&mut app, Key::Event(0, 3));
    press(&mut app, KeyCode::End);
    type_text(&mut app, "!");
    assert_eq!(file_text(&app, MACHINE), machine.replace("money is left after it", "money is left after it!"));
}
