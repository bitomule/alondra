// implements: task-specs-screen
//! The terminal's editor of spec files, driven by keys over an invented Probata project. The check
//! of the text is held until a test releases it, and nothing reaches a daemon.
use super::screens::rendered;
use super::spec_colors::{line_styles, Kind, Open, COMMENT, KEY, KEYWORD, QUOTE, REFERENCE, TABLE, TAG};
use super::spec_editor::EDITABLE_BYTES;
use super::spec_map_tests::{action, go_to, opened, plan_map, plan_value, plan_view_of, press, selected, type_text};
use super::*;
use crate::i18n::Lang;
use alondra_spec_help::Offer;
use alondra_view_model as views;
use alondra_view_model::spec_editor::{preview_key, SpecFileText, PROBATA_VERSION};
use alondra_view_model::VIEWS_PROTOCOL;
use ratatui::style::{Color, Modifier};
use serde_json::json;

const PROJECT: &str = "specs/probata.toml";
const REFUNDS: &str = "specs/billing/refunds.feature";
const RECEIPTS: &str = "specs/billing/receipts.feature";
const DECISION: &str = "specs/billing/adr/hold-payments.md";

const PROJECT_TEXT: &str = "# What runs the tests of the project.\n[runner.unit]\npath = \"tools/unit\"\n";
const REFUNDS_TEXT: &str = "@spec:billing.refunds
Feature: Refunds
  A paid order can be refunded.

  @unit @id:full @decision:hold-payments
  Scenario: Refund in full
    Given a paid order
    When it is refunded
    Then the buyer gets the money

  @unit @id:part
  Scenario: Part of an order
    Given a paid order
    When part of it is refunded
    Then the buyer gets that part

  @unit @id:two
  Scenario: Two refunds
    Given a paid order
    When two refunds arrive
    Then only one is paid
";
const RECEIPTS_TEXT: &str = "@spec:billing.receipts
Feature: Receipts
  Every refund has a receipt.

  @unit @id:sent
  Scenario: A receipt is sent
    Given a refunded order
    When the refund is paid
    Then a receipt is sent
";
const DECISION_TEXT: &str = "---\ntitle: Hold the payment\n---\n## Context\n\nThe shop holds it.\n";

fn file(path: &str, text: &str) -> SpecFileText {
    SpecFileText { path: path.into(), text: text.into(), from: format!("from-{path}"), edited: false, stale: false, removed: false }
}

fn project() -> Vec<SpecFileText> {
    vec![file(REFUNDS, REFUNDS_TEXT), file(PROJECT, PROJECT_TEXT), file(RECEIPTS, RECEIPTS_TEXT), file(DECISION, DECISION_TEXT)]
}

fn part(part: usize, parts: usize, files: Vec<SpecFileText>) -> SpecFilesPart {
    SpecFilesPart {
        protocol: VIEWS_PROTOCOL, data_epoch: "epoch".into(), task: "t-1".into(), part, parts, edit_version: None,
        probata: PROBATA_VERSION.into(), specs_dir: "specs".into(), read_only: false, files,
    }
}

fn deliver(app: &mut App, files: SpecFilesPart) {
    let open = app.spec.editor.as_ref().expect("the editor is open").open;
    app.on_msg(Msg::SpecPart { open, result: Ok(Box::new(files)) });
}

fn release(app: &mut App) {
    while !app.spec.held.is_empty() {
        for job in std::mem::take(&mut app.spec.held) {
            app.on_msg(Msg::SpecChecked(Box::new(job.run())));
        }
    }
}

/// The editor on `path` at `line`, opened from the map of a plan that waits, with the whole project
/// read and checked.
fn editing_with(lang: Lang, path: &str, line: u32, at_end: bool, files: Vec<SpecFileText>) -> App {
    let mut app = opened(lang);
    app.open_spec_editor("t-1", path, line, at_end);
    deliver(&mut app, part(0, 1, files));
    release(&mut app);
    app
}

fn editing(line: u32, at_end: bool) -> App {
    let app = editing_with(Lang::En, REFUNDS, line, at_end, project());
    assert!(app.spec.editor.as_ref().unwrap().problems.is_empty(), "the fixture is a sound project: {:?}", app.spec.editor.as_ref().unwrap().problems);
    app
}

fn control(app: &mut App, key: char) -> Flow {
    app.on_key(KeyEvent::new(KeyCode::Char(key), KeyModifiers::CONTROL))
}

fn path(app: &App) -> String {
    app.spec.editor.as_ref().and_then(|editor| editor.file()).map(|file| file.path.clone()).expect("a file is on screen")
}

fn text(app: &App) -> String {
    app.spec.editor.as_ref().and_then(|editor| editor.file()).map(|file| file.text()).expect("a file is on screen")
}

fn line(app: &App, row: usize) -> String {
    text(app).split('\n').nth(row).unwrap_or_default().to_owned()
}

fn cursor(app: &App) -> (usize, usize) {
    app.spec.editor.as_ref().and_then(|editor| editor.file()).map(|file| file.cursor()).expect("a file is on screen")
}

fn offered(app: &App) -> Vec<String> {
    let editor = app.spec.editor.as_ref().unwrap();
    editor.matching().iter().map(|offer| offer.label.clone()).collect()
}

fn problems(app: &App) -> Vec<(String, u32)> {
    app.spec.editor.as_ref().unwrap().problems_shown().iter().map(|problem| (problem.path.clone(), problem.line)).collect()
}

fn requests(app: &App) -> usize {
    app.spawned.borrow().len() + app.posted.borrow().len()
}

fn sent(app: &App) -> Vec<Value> {
    app.posted.borrow().iter().map(|(_, request)| request.clone()).collect()
}

fn confirm(app: &mut App, version: u64) {
    let id = app.spec.saves.iter().find(|save| save.sending).expect("a save is on its way").id;
    app.on_msg(Msg::SpecSaved { id, result: Ok(json!({"outcome": "applied", "stamp": "Saved", "revision": version, "edit_version": version})) });
}

// spec: task-specs-screen/spec-editor/announces-the-editor
#[test]
fn the_terminal_announces_the_editor_beside_the_map() {
    let service: views::Service = serde_json::from_value(json!({"version": "1", "views_protocol": {"min": 1, "max": 1}, "capabilities": ["probata_map", "spec_editor"]})).unwrap();
    let announced = crate::client::announced_capabilities(Some(&service)).query();
    for capability in ["probata_map", "spec_editor"] {
        assert!(announced.split(',').any(|name| name == capability), "{announced}");
    }
}

// spec: task-specs-screen/spec-editor/opens-the-text-of-the-task
#[test]
fn each_file_opens_with_the_text_alondra_sends_for_it() {
    let mut edited = file(RECEIPTS, "Feature: Edited by the user\n");
    edited.edited = true;
    let files = vec![file(REFUNDS, REFUNDS_TEXT), file(PROJECT, "[runner.proposed]\n"), edited];
    for (wanted, shown) in [(REFUNDS, "Scenario: Refund in full"), (PROJECT, "[runner.proposed]"), (RECEIPTS, "Feature: Edited by the user")] {
        let mut app = editing_with(Lang::En, wanted, 1, false, files.clone());
        assert_eq!(path(&app), wanted);
        let screen = rendered(&mut app, 100, 40);
        assert!(screen.contains(shown), "{screen}");
    }
}

// spec: task-specs-screen/spec-editor/a-large-project-opens
#[test]
fn the_user_writes_as_soon_as_the_first_part_arrives_and_problems_wait_for_the_last() {
    let mut app = opened(Lang::En);
    app.open_spec_editor("t-1", REFUNDS, 8, true);
    let broken = REFUNDS_TEXT.replace("    Then the buyer gets the money\n", "");
    deliver(&mut app, part(0, 2, vec![file(REFUNDS, &broken)]));
    type_text(&mut app, " today");
    assert_eq!(line(&app, 7), "    When it is refunded today");
    assert!(app.spec.held.is_empty(), "nothing is checked before the whole project is here");
    assert!(problems(&app).is_empty());
    let screen = rendered(&mut app, 160, 45);
    assert!(screen.contains("loading the project"), "{screen}");

    deliver(&mut app, part(1, 2, vec![file(PROJECT, PROJECT_TEXT), file(RECEIPTS, RECEIPTS_TEXT), file(DECISION, DECISION_TEXT)]));
    release(&mut app);
    assert_eq!(problems(&app), [(REFUNDS.to_owned(), 6)]);
}

// spec: task-specs-screen/spec-editor/colours
#[test]
fn each_piece_of_a_file_has_a_colour_of_its_own_and_the_text_is_the_files() {
    fn colour(kind: Kind, source: &str, at_line: &str, piece: &str) -> Option<Color> {
        let mut open = Open::default();
        for line in source.lines() {
            let styles = line_styles(kind, line, &mut open);
            assert_eq!(styles.len(), line.chars().count());
            if line.contains(at_line) {
                return styles[line[..line.find(piece).unwrap()].chars().count()].fg;
            }
        }
        panic!("no line holds {at_line}");
    }
    let feature = "@unit\nFeature: Refunds\n  # A note.\n  Scenario: Full\n    Rests on: hold-payments\n    Given a \"paid\" order of [[part]]\n      | amount |\n";
    let pieces = [
        ("@unit", "@unit", TAG), ("Feature:", "Feature:", KEYWORD), ("Rests on:", "Rests on:", KEY), ("amount", "|", TABLE),
        ("Given", "\"paid\"", QUOTE), ("Given", "[[part]]", REFERENCE), ("# A note", "#", COMMENT),
    ];
    for (at_line, piece, wanted) in pieces {
        assert_eq!(colour(Kind::Feature, feature, at_line, piece), Some(wanted), "{piece}");
    }
    let mut distinct: Vec<String> = pieces.iter().map(|(_, _, colour)| format!("{colour:?}")).collect();
    distinct.sort();
    distinct.dedup();
    assert_eq!(distinct.len(), pieces.len());
    let toml = "# A comment.\n[runner.unit]\npath = \"tools/unit\"\n";
    for (at_line, piece, wanted) in [("# A", "#", COMMENT), ("[runner", "[", TAG), ("path", "path", KEY), ("path", "\"tools", QUOTE)] {
        assert_eq!(colour(Kind::Toml, toml, at_line, piece), Some(wanted), "{piece}");
    }
    for (at_line, piece, wanted) in [("---", "---", TAG), ("title", "title", KEY), ("title", "Hold", TAG), ("## Context", "##", KEYWORD)] {
        assert_eq!(colour(Kind::Decision, DECISION_TEXT, at_line, piece), Some(wanted), "{piece}");
    }

    for (wanted, source) in [(REFUNDS, REFUNDS_TEXT), (PROJECT, PROJECT_TEXT), (DECISION, DECISION_TEXT)] {
        let mut app = editing_with(Lang::En, wanted, 1, false, project());
        let screen = rendered(&mut app, 100, 40);
        for line in source.lines() {
            assert!(screen.contains(line.trim_end()), "lacks «{line}»:\n{screen}");
        }
    }
}

// spec: task-specs-screen/spec-editor/writing
#[test]
fn the_editor_writes_as_an_editor_does() {
    let mut app = editing(7, true);
    press(&mut app, KeyCode::Enter);
    type_text(&mut app, "And");
    assert_eq!(line(&app, 7), "    And");

    let mut app = editing(7, true);
    press(&mut app, KeyCode::Enter);
    let copied = "one \"quoted\"\n\ttwo 'single'\nthree\t\"tabbed\"";
    app.on_paste(copied);
    assert!(text(&app).contains(copied), "{}", text(&app));

    let mut app = editing(7, true);
    type_text(&mut app, "refund");
    control(&mut app, 'k');
    let after = text(&app);
    control(&mut app, 'z');
    control(&mut app, 'z');
    assert_eq!(text(&app), REFUNDS_TEXT);
    control(&mut app, 'y');
    control(&mut app, 'y');
    assert_eq!(text(&app), after);

    let mut app = editing(7, false);
    rendered(&mut app, 100, 20);
    let start = cursor(&app);
    for (key, moved) in [(KeyCode::Right, (start.0, start.1 + 1)), (KeyCode::Left, start), (KeyCode::Down, (start.0 + 1, start.1)),
        (KeyCode::Up, start), (KeyCode::Home, (start.0, 0)), (KeyCode::End, (start.0, "    Given a paid order".len()))]
    {
        press(&mut app, key);
        assert_eq!(cursor(&app), moved, "{key:?}");
    }
    press(&mut app, KeyCode::PageDown);
    assert!(cursor(&app).0 > start.0 + 1);
    press(&mut app, KeyCode::PageUp);
    assert_eq!(cursor(&app).0, start.0);
    assert_eq!(text(&app), REFUNDS_TEXT);

    let mut app = editing(7, false);
    control(&mut app, 'f');
    type_text(&mut app, "refunded");
    assert_eq!(cursor(&app).0, 7);
    press(&mut app, KeyCode::Enter);
    assert_eq!(cursor(&app).0, 13);
    assert_eq!(text(&app), REFUNDS_TEXT);

    let mut app = editing(7, true);
    press(&mut app, KeyCode::Char('q'));
    assert_eq!(line(&app, 6), "    Given a paid orderq");
}

// spec: task-specs-screen/spec-editor/problems-as-you-write
#[test]
fn a_problem_shows_on_its_line_and_ctrl_n_goes_to_the_next_one() {
    for (lang, count) in [(Lang::En, "1 error"), (Lang::Es, "1 error")] {
        let mut app = editing_with(lang, REFUNDS, 9, false, project());
        control(&mut app, 'k');
        release(&mut app);
        assert_eq!(problems(&app), [(REFUNDS.to_owned(), 6)]);
        control(&mut app, 'n');
        assert_eq!(cursor(&app).0, 5);
        let message = app.spec.editor.as_ref().unwrap().problems[0].said(crate::i18n::lang());
        let screen = rendered(&mut app, 160, 45);
        assert!(screen.contains(count), "{screen}");
        assert!(screen.lines().any(|row| row.contains("!") && row.contains("Scenario: Refund in full")), "{screen}");
        assert!(screen.contains(&format!("! {message}")), "{screen}");
    }

    let mut app = editing(9, false);
    control(&mut app, 'k');
    control(&mut app, 'o');
    type_text(&mut app, "receipts");
    press(&mut app, KeyCode::Enter);
    app.on_key(KeyEvent::new(KeyCode::End, KeyModifiers::CONTROL));
    press(&mut app, KeyCode::Up);
    control(&mut app, 'k');
    release(&mut app);
    assert_eq!(problems(&app).len(), 2, "{:?}", problems(&app));
    control(&mut app, 'n');
    let first = path(&app);
    control(&mut app, 'n');
    let second = path(&app);
    assert_ne!(first, second, "Ctrl+N reaches the problem of the other file");

    let mut app = editing(9, false);
    control(&mut app, 'k');
    release(&mut app);
    press(&mut app, KeyCode::Up);
    press(&mut app, KeyCode::End);
    press(&mut app, KeyCode::Enter);
    type_text(&mut app, "Then the buyer gets the money");
    release(&mut app);
    assert!(problems(&app).is_empty(), "{:?}", problems(&app));
    let screen = rendered(&mut app, 160, 45);
    assert!(!screen.contains("1 error"), "{screen}");
}

// spec: task-specs-screen/spec-editor/problems-in-every-kind-of-file
#[test]
fn a_problem_also_shows_in_a_toml_file_and_in_a_decision() {
    const COMPONENT: &str = "specs/billing/refunds.toml";
    let mut files = project();
    files.push(file(COMPONENT, "# What billing rests on.\n"));
    for (path, at, mistake, names) in [
        (PROJECT, 1, "surprise = true", "surprise"),
        (COMPONENT, 1, "depends = [\"nobody\"]", "nobody"),
        (DECISION, 2, "supersedes: nobody", "nobody"),
    ] {
        for lang in [Lang::En, Lang::Es] {
            let mut app = editing_with(lang, path, at, true, files.clone());
            assert!(problems(&app).is_empty(), "{path}: {:?}", problems(&app));
            app.on_paste(&format!("\n{mistake}"));
            assert_eq!(line(&app, at as usize), mistake, "{path}");
            release(&mut app);

            assert_eq!(problems(&app), [(path.to_owned(), at + 1)], "{path}");
            let message = app.spec.editor.as_ref().unwrap().problems[0].said(lang);
            assert!(message.contains(names), "{path}: {message}");
            assert_eq!(cursor(&app).0, at as usize, "{path}: the cursor is on the line it wrote");
            let screen = rendered(&mut app, 200, 45);
            assert!(screen.contains("1 error"), "{path}: {screen}");
            assert!(screen.lines().any(|row| row.contains('!') && row.contains(mistake)), "{path}: {screen}");
            assert!(screen.contains(&format!("! {message}")), "{path}: {message}\n{screen}");
        }
    }
}

// spec: task-specs-screen/spec-editor/one-check-per-change
#[test]
fn writing_never_waits_for_a_check_and_only_the_latest_text_is_checked_after_it() {
    let mut app = editing(9, false);
    control(&mut app, 'k');
    assert_eq!(app.spec.held.len(), 1);
    press(&mut app, KeyCode::Up);
    press(&mut app, KeyCode::End);
    press(&mut app, KeyCode::Enter);
    let written = format!("Then the buyer gets {}", "x".repeat(80));
    assert_eq!(written.chars().count(), 100);
    type_text(&mut app, &written);
    assert_eq!(app.spec.held.len(), 1, "one check at a time");
    let screen = rendered(&mut app, 160, 45);
    assert!(screen.contains(&written), "{screen}");

    let old = app.spec.held.pop().unwrap();
    app.on_msg(Msg::SpecChecked(Box::new(old.run())));
    assert!(problems(&app).is_empty(), "what the old text had is not shown: {:?}", problems(&app));
    assert_eq!(app.spec.held.len(), 1);
    assert!(app.spec.held[0].sources.iter().any(|(path, text)| path == REFUNDS && text.contains(&written)));
    release(&mut app);
    for key in [KeyCode::Up, KeyCode::Down, KeyCode::Left, KeyCode::Home, KeyCode::End] {
        press(&mut app, key);
    }
    assert!(app.spec.held.is_empty(), "moving the cursor checks nothing");
}

// spec: task-specs-screen/spec-editor/no-message-per-key
#[test]
fn writing_completing_explaining_and_going_to_a_definition_send_nothing() {
    let mut app = editing(10, false);
    let before = requests(&app);
    type_text(&mut app, "@ca");
    press(&mut app, KeyCode::Enter);
    type_text(&mut app, &" words".repeat(34));
    for _ in 0..5 {
        press(&mut app, KeyCode::Up);
    }
    press(&mut app, KeyCode::End);
    release(&mut app);
    control(&mut app, 'g');
    assert_eq!(path(&app), DECISION);
    control(&mut app, 'b');
    assert_eq!(requests(&app), before);
}

// spec: task-specs-screen/spec-editor/completion
#[test]
fn the_editor_offers_what_probata_says_can_go_there() {
    let mut app = editing(10, false);
    type_text(&mut app, "@");
    let all = offered(&app);
    for wanted in ["unit", "capture", "decision:", "id:", "spec:"] {
        assert!(all.iter().any(|label| label == wanted), "{all:?}");
    }
    let screen = rendered(&mut app, 100, 30);
    assert!(screen.contains("runs the tests"), "{screen}");
    type_text(&mut app, "capt");
    assert_eq!(offered(&app), ["capture"]);
    press(&mut app, KeyCode::Enter);
    assert_eq!(line(&app, 9), "@capture");
    assert!(app.spec.editor.as_ref().unwrap().completions.is_none());

    let mut app = editing(10, false);
    type_text(&mut app, "@capt");
    press(&mut app, KeyCode::Tab);
    assert_eq!(line(&app, 9), "@capture");

    let mut app = editing(10, false);
    type_text(&mut app, "@decision:");
    assert_eq!(offered(&app), ["hold-payments"]);
    let screen = rendered(&mut app, 100, 30);
    assert!(screen.contains("Hold the payment"), "{screen}");
    press(&mut app, KeyCode::Esc);
    assert!(app.spec.editor.as_ref().is_some_and(|editor| editor.completions.is_none()), "Esc closes the list only");
    assert_eq!(line(&app, 9), "@decision:");

    let mut app = editing(7, true);
    type_text(&mut app, " [[");
    let all = offered(&app);
    assert!(all.iter().any(|label| label == "refunds/full"), "{all:?}");
}

// spec: task-specs-screen/spec-editor/completion-on-request
#[test]
fn ctrl_space_offers_the_keys_of_a_description_or_says_there_is_nothing() {
    let mut app = editing(6, true);
    press(&mut app, KeyCode::Enter);
    control(&mut app, ' ');
    let all = offered(&app);
    assert!(all.iter().any(|label| label == "Rests on:"), "{all:?}");

    let mut app = editing_with(Lang::En, PROJECT, 1, false, project());
    control(&mut app, ' ');
    let screen = rendered(&mut app, 100, 30);
    assert!(screen.contains("There is nothing to complete here"), "{screen}");
}

// spec: task-specs-screen/spec-editor/explanation
#[test]
fn the_decision_under_the_cursor_is_explained() {
    let mut app = editing(5, true);
    let screen = rendered(&mut app, 100, 30);
    for wanted in ["ADR billing/hold-payments (accepted)", "Hold the payment"] {
        assert!(screen.contains(wanted), "{screen}");
    }
}

// spec: task-specs-screen/spec-editor/words-of-probata
#[test]
fn what_probata_says_is_shown_in_the_language_of_the_terminal() {
    const PARTIAL: &str = "specs/billing/partial-refunds.feature";
    let part_without_then = "@spec:billing.partial-refunds\nFeature: Partial refunds\n\n  @unit @id:part\n  Scenario: Part of an order\n    Given a paid order\n    When part of it is refunded\n";
    let mut files = project();
    files.push(file(PARTIAL, part_without_then));
    for (lang, keys, runner, keyword, problem, decision) in [
        (Lang::Es, "Ctrl+Z deshacer", "ejecuta las pruebas", "palabra clave", "! a la regla `partial-refunds/part` le falta un `then`",
            "Decisión billing/hold-payments (aceptada) · Hold the payment"),
        (Lang::En, "Ctrl+Z undo", "runs the tests", "keyword", "! rule `partial-refunds/part` needs a `then`",
            "ADR billing/hold-payments (accepted) · Hold the payment"),
    ] {
        let mut app = editing_with(lang, REFUNDS, 10, false, files.clone());
        type_text(&mut app, "@");
        let screen = rendered(&mut app, 100, 30);
        for (label, said) in [("unit", runner), ("decision:", keyword)] {
            assert!(screen.lines().any(|line| line.contains(&format!("{label}  {said}"))), "{label}: {screen}");
        }
        press(&mut app, KeyCode::Esc);
        assert!(rendered(&mut app, 160, 45).contains(keys));

        let mut app = editing_with(lang, PARTIAL, 5, false, files.clone());
        let screen = rendered(&mut app, 160, 45);
        assert!(screen.contains(problem) && screen.contains(keys), "{screen}");

        let mut app = editing_with(lang, REFUNDS, 5, true, files.clone());
        let screen = rendered(&mut app, 160, 45);
        assert!(screen.contains(decision) && screen.contains(keys), "{screen}");
    }
}

// spec: task-specs-screen/spec-editor/sentence-without-spanish
#[test]
fn a_sentence_without_its_spanish_is_never_shown_in_english() {
    let mut app = editing_with(Lang::Es, REFUNDS, 9, false, project());
    control(&mut app, 'k');
    release(&mut app);
    control(&mut app, 'n');
    app.spec.editor.as_mut().unwrap().problems[0].message = "a sentence of a later Probata".into();
    let screen = rendered(&mut app, 160, 45);
    assert!(screen.contains("! Probata señala un error en esta línea (P113)") && !screen.contains("later Probata"), "{screen}");
    assert_eq!(problems(&app), [(REFUNDS.to_owned(), 6)]);

    let mut app = editing_with(Lang::Es, REFUNDS, 10, false, project());
    type_text(&mut app, "@");
    app.spec.editor.as_mut().unwrap().completions.as_mut().unwrap().items = vec![Offer::new("unit".into(), "a kind of a later Probata", Lang::Es)];
    let screen = rendered(&mut app, 100, 30);
    assert!(screen.contains("unit") && !screen.contains("later Probata"), "{screen}");
    press(&mut app, KeyCode::Enter);
    assert_eq!(line(&app, 9).trim(), "@unit");

    let mut app = editing_with(Lang::Es, REFUNDS, 5, true, project());
    app.spec.editor.as_mut().unwrap().explanation = Some(super::spec_editor::explained(alondra_spec_help::words::explanation("**novelty** `billing/hold-payments`", Lang::Es)));
    let screen = rendered(&mut app, 160, 45);
    assert!(screen.contains("Probata no tiene una explicación en español de este nombre"), "{screen}");
    control(&mut app, 'g');
    assert_eq!(path(&app), DECISION);
}

/// The projects the terminal, the Mac and the iPhone are tested with.
#[derive(serde::Deserialize)]
struct SharedProjects {
    project: Vec<SharedFile>,
    /// Each is one file laid over the project that leaves something wrong in it.
    broken: Vec<SharedFile>,
    /// Texts of a file of the project, each with ▮ where the cursor is.
    cursors: Vec<SharedFile>,
}

#[derive(Clone, serde::Deserialize)]
struct SharedFile {
    path: String,
    text: String,
}

/// The first line of each shared file: the spec it belongs to.
const SHARED_MARK: &str = "// implements: spec-help\n";

fn shared(name: &str) -> String {
    let path = super::parity::views_fixtures("").join("../spec-help").join(name);
    let text = std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    text.strip_prefix(SHARED_MARK).unwrap_or_else(|| panic!("{} does not name its spec", path.display())).to_owned()
}

impl SharedProjects {
    fn read() -> Self {
        serde_json::from_str(&shared("projects.json5")).unwrap()
    }

    fn broken_by(&self, broken: &SharedFile) -> Vec<SpecFileText> {
        let mut files = self.project.clone();
        match files.iter_mut().find(|file| file.path == broken.path) {
            Some(file) => file.text.clone_from(&broken.text),
            None => files.push(broken.clone()),
        }
        files.iter().map(|shared| file(&shared.path, &shared.text)).collect()
    }

    fn sound(&self) -> Vec<SpecFileText> {
        self.project.iter().map(|shared| file(&shared.path, &shared.text)).collect()
    }
}

/// What the terminal's editor says of the shared projects, in the form of `said.json5`.
fn said_by_the_terminal(shared: &SharedProjects, lang: Lang) -> Value {
    let problems: Vec<Value> = shared.broken.iter().map(|broken| {
        let app = editing_with(lang, &broken.path, 1, false, shared.broken_by(broken));
        let editor = app.spec.editor.as_ref().unwrap();
        editor.problems_shown().iter().map(|problem| json!({
            "path": problem.path, "line": problem.line, "code": problem.code, "message": problem.said(lang), "element": problem.element,
        })).collect()
    }).collect();
    let mut app = editing_with(lang, REFUNDS, 1, false, shared.sound());
    let editor = app.spec.editor.as_mut().unwrap();
    let (offers, names): (Vec<Value>, Vec<Value>) = shared.cursors.iter().map(|at| {
        let (before, after) = at.text.split_once('▮').expect("the cursor is in the text");
        let (row, line) = before.split('\n').enumerate().last().unwrap();
        let text = format!("{before}{after}");
        editor.take(file(&at.path, ""), None);
        let index = editor.files.iter().position(|file| file.path == at.path).unwrap();
        editor.files[index].buffer = tui_textarea::TextArea::new(text.split('\n').map(str::to_owned).collect());
        editor.show(index);
        editor.files[index].jump(row, line.chars().count());
        (json!(editor.completions_at_cursor()), json!(editor.name_at_cursor()))
    }).unzip();
    json!({ "problems": problems, "offers": offers, "names": names })
}

// spec: spec-help/what-it-says/the-apps-find-the-problems-the-terminal-finds
// spec: spec-help/what-it-says/the-apps-offer-what-the-terminal-offers
// spec: spec-help/what-it-says/a-name-is-explained-and-leads-to-where-it-is-declared
// spec: spec-help/what-it-says/the-help-says-which-probata-it-carries
#[test]
fn the_terminal_says_what_the_apps_are_tested_with() {
    let projects = SharedProjects::read();
    let said = json!({
        "about": "What the terminal, the Mac and the iPhone say of projects.json5.",
        "probata": PROBATA_VERSION,
        "en": said_by_the_terminal(&projects, Lang::En),
        "es": said_by_the_terminal(&projects, Lang::Es),
    });
    let expected: Value = serde_json::from_str(&shared("said.json5")).unwrap();
    if said != expected {
        let outputs = std::env::var("TEST_UNDECLARED_OUTPUTS_DIR").expect("bazel test sets it");
        std::fs::write(std::path::Path::new(&outputs).join("said.json5"), format!("{SHARED_MARK}{said:#}\n")).unwrap();
        panic!("the terminal says something else than fixtures/spec-help/said.json5: what it says is in the test outputs");
    }
}

// spec: task-specs-screen/spec-editor/every-sentence-of-probata
#[test]
fn what_the_linked_probata_really_says_has_its_spanish() {
    let mut said = std::collections::BTreeSet::new();
    let projects = SharedProjects::read();
    for broken in &projects.broken {
        let mut sources: Vec<(String, String)> = projects.broken_by(broken).into_iter().map(|file| (file.path, file.text)).collect();
        sources.sort();
        let (_, found) = probata::analyze(&sources);
        for problem in &found {
            assert!(alondra_spec_help::words::known_problem(&problem.message).is_some(), "{}: {}", problem.code, problem.message);
        }
        said.extend(found.into_iter().map(|problem| problem.message));
    }
    assert!(said.len() > 60, "only {} different sentences", said.len());
    assert_eq!(alondra_spec_help::PROBATA_VERSION, PROBATA_VERSION, "read the sentences of the new Probata again");

    let (model, _) = probata::analyze(&project().into_iter().map(|file| (file.path, file.text)).collect::<Vec<_>>());
    let at = |line, col| probata::diag::Pos { line, col };
    let path = std::path::Path::new(REFUNDS);
    for (text, line, col) in [("Feature: A\n\n  @", 3, 4), ("Feature: A\n\n  @decision:", 3, 13), ("Feature: A\n\n  @spec:", 3, 9), ("Feature: A\n\n  Scenario: B\n    ", 4, 5), ("Feature: A\n\n  Scenario: B\n    When [[", 4, 12)] {
        let offered = probata::editor::completions(&model, path, text, at(line, col));
        assert!(!offered.is_empty(), "{text}");
        for found in offered {
            assert!(alondra_spec_help::words::completion(&found.detail, Lang::Es).is_some(), "{}", found.detail);
        }
    }
    for (line, col) in [(5, 5), (5, 25)] {
        let symbol = probata::editor::symbol(&model, path, REFUNDS_TEXT, at(line, col)).expect("a name is there");
        assert!(alondra_spec_help::words::explanation(&symbol.markdown, Lang::Es).is_some(), "{}", symbol.markdown);
    }
}

// spec: task-specs-screen/spec-editor/definition
#[test]
fn ctrl_g_goes_to_the_definition_and_ctrl_b_comes_back() {
    let mut app = editing(7, true);
    type_text(&mut app, "!");
    press(&mut app, KeyCode::Up);
    press(&mut app, KeyCode::Up);
    press(&mut app, KeyCode::End);
    let (here, changed) = (cursor(&app), text(&app));
    control(&mut app, 'g');
    assert_eq!((path(&app).as_str(), cursor(&app).0), (DECISION, 0));
    control(&mut app, 'b');
    assert_eq!((path(&app).as_str(), cursor(&app), text(&app)), (REFUNDS, here, changed));
}

// spec: task-specs-screen/spec-editor/any-file
#[test]
fn ctrl_o_opens_any_spec_file_with_the_edited_ones_first() {
    let mut app = editing(7, true);
    type_text(&mut app, "!");
    control(&mut app, 'o');
    let listed: Vec<usize> = {
        let editor = app.spec.editor.as_ref().unwrap();
        editor.listed(&app.spec.saves).iter().map(|(index, _)| *index).collect()
    };
    assert_eq!(listed.len(), 4);
    assert_eq!(app.spec.editor.as_ref().unwrap().files[listed[0]].path, REFUNDS);
    let screen = rendered(&mut app, 100, 30);
    for wanted in [PROJECT, RECEIPTS, DECISION, "● edited"] {
        assert!(screen.contains(wanted), "{screen}");
    }
    type_text(&mut app, "recei");
    press(&mut app, KeyCode::Enter);
    assert_eq!(path(&app), RECEIPTS);
    control(&mut app, 'o');
    type_text(&mut app, "refunds");
    press(&mut app, KeyCode::Enter);
    assert!(text(&app).contains("a paid order!"));
}

// spec: task-specs-screen/spec-editor/too-large
#[test]
fn a_file_over_128_kib_is_only_read() {
    let large = format!("{}{}", format!("{}\n", "#".repeat(99)).repeat(1310), "#".repeat(73));
    assert_eq!(large.len(), EDITABLE_BYTES + 1);
    let mut app = editing_with(Lang::Es, RECEIPTS, 1, false, vec![file(RECEIPTS, &large)]);
    app.on_key(KeyEvent::new(KeyCode::End, KeyModifiers::CONTROL));
    type_text(&mut app, "x");
    app.on_paste("y");
    control(&mut app, 'k');
    assert_eq!(text(&app), large);
    let screen = rendered(&mut app, 160, 45);
    assert!(screen.contains("Este fichero pasa de 128 KiB: aquí solo se puede leer"), "{screen}");
    assert!(screen.contains("1311 "), "{screen}");
}

// spec: task-specs-screen/spec-editor/leaving-saves
#[test]
fn leaving_sends_the_changed_files_and_nothing_else() {
    for leaves in ["esc", "preview", "quit"] {
        let mut app = editing(7, true);
        type_text(&mut app, "!");
        control(&mut app, 'o');
        type_text(&mut app, "receipts");
        press(&mut app, KeyCode::Enter);
        type_text(&mut app, "?");
        let flow = match leaves {
            "esc" => app.on_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)),
            "preview" => control(&mut app, 'p'),
            _ => control(&mut app, 'c'),
        };
        assert!(app.spec.editor.is_none(), "{leaves}");
        assert_eq!(matches!(flow, Flow::Quit), leaves == "quit");

        app.open_spec_editor("t-1", REFUNDS, 1, false);
        deliver(&mut app, part(0, 1, project()));
        assert!(text(&app).contains("a paid order!"), "{leaves}: the text waiting to be saved is shown");
        press(&mut app, KeyCode::Esc);

        let (_tx, rx) = mpsc::sync_channel(1);
        let mut macs = vec![(app, rx)];
        if leaves == "quit" {
            assert!(!quits(&mut macs, 0), "the app waits for the saves");
        }
        confirm(&mut macs[0].0, 1);
        confirm(&mut macs[0].0, 2);
        if leaves == "quit" {
            assert!(finishes_quit(&mut macs, 0));
        }
        let app = &macs[0].0;
        let saved: Vec<(String, String)> = sent(app).iter().map(|request| (
            request["action_id"].as_str().unwrap_or_default().to_owned(),
            request["input"]["fields"]["path"].as_str().unwrap_or_default().to_owned(),
        )).collect();
        assert_eq!(saved.len(), 2, "{leaves}: {saved:?}");
        assert!(saved[0].0.starts_with("spec_text:t-1@0") && saved[1].0.starts_with("spec_text:t-1@1"), "{saved:?}");
        assert_eq!([saved[0].1.as_str(), saved[1].1.as_str()], [REFUNDS, RECEIPTS]);
        assert!(app.spec.saves.is_empty());
        assert_eq!(app.view_navigation.last() == Some(&preview_key("t-1")), leaves == "preview", "{leaves}");
    }
}

// spec: task-specs-screen/spec-editor/nothing-changed
#[test]
fn leaving_without_changes_saves_nothing() {
    let mut app = editing(7, true);
    let before = requests(&app);
    type_text(&mut app, "refund");
    control(&mut app, 'z');
    press(&mut app, KeyCode::Esc);
    assert!(app.spec.editor.is_none());
    assert!(app.spec.saves.is_empty());
    assert_eq!(requests(&app), before);
}

// spec: task-specs-screen/spec-editor/save-that-does-not-arrive
#[test]
fn a_save_that_does_not_arrive_is_kept_sent_again_and_asked_about_on_quit() {
    let mut app = editing_with(Lang::Es, REFUNDS, 7, true, project());
    type_text(&mut app, "!");
    press(&mut app, KeyCode::Esc);
    let screen = rendered(&mut app, 160, 40);
    assert!(screen.contains("COMPONENTES"), "the map shows at once:\n{screen}");
    let id = app.spec.saves[0].id;
    app.on_msg(Msg::SpecSaved { id, result: Err(Delivery::Unanswered) });
    assert!(app.spec.saves[0].text.contains("a paid order!"));

    let (_tx, rx) = mpsc::sync_channel(1);
    let mut macs = vec![(app, rx)];
    assert!(!quits(&mut macs, 0));
    let app = &mut macs[0].0;
    assert_eq!(app.modal.as_ref().map(|modal| modal.body.as_str()), Some("Tu edición no se ha guardado. ¿Salir y perderla?"));
    app.modal = None;
    app.mac_answered();
    let requests = sent(app);
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0], requests[1], "the same command goes again");
}

// spec: task-specs-screen/spec-editor/changed-in-another-terminal
#[test]
fn a_save_over_an_edit_of_another_terminal_asks_which_text_to_keep() {
    for choice in ['1', '2'] {
        let mut app = editing_with(Lang::Es, REFUNDS, 7, true, project());
        type_text(&mut app, "!");
        press(&mut app, KeyCode::Esc);
        let id = app.spec.saves[0].id;
        app.on_msg(Msg::SpecSaved { id, result: Ok(json!({"outcome": "rejected", "field": "text", "code": "stale_edit", "message": "stale"})) });
        let mut current = part(0, 1, vec![file(REFUNDS, "Feature: From the other terminal\n")]);
        current.edit_version = Some(4);
        current.files[0].from = "their-from".into();
        app.on_msg(Msg::SpecCurrent { id, result: Ok(Box::new(current)) });
        let screen = rendered(&mut app, 100, 30);
        for wanted in ["Has cambiado esta edición en otra terminal", "Quedarme con este texto", "Quedarme con el otro"] {
            assert!(screen.contains(wanted), "{screen}");
        }
        press(&mut app, KeyCode::Char(choice));
        assert!(app.spec.conflict.is_none());
        let requests = sent(&app);
        if choice == '1' {
            assert_eq!(requests.len(), 2);
            assert!(requests[1]["action_id"].as_str().is_some_and(|id| id.starts_with("spec_text:t-1@4")), "{}", requests[1]);
            assert!(requests[1]["input"]["fields"]["text"].as_str().is_some_and(|text| text.contains("a paid order!")));
            assert_eq!(requests[1]["input"]["fields"]["from"], "their-from");
        } else {
            assert_eq!(requests.len(), 1, "the other text stays in the edit");
            assert!(app.spec.saves.is_empty());
        }
    }
}

// spec: task-specs-screen/spec-editor/specs-changed-meanwhile
#[test]
fn the_editor_says_that_the_original_changed_and_still_writes() {
    let mut stale = file(REFUNDS, REFUNDS_TEXT);
    stale.edited = true;
    stale.stale = true;
    let mut app = editing_with(Lang::Es, REFUNDS, 7, true, vec![stale]);
    type_text(&mut app, "!");
    assert!(text(&app).contains("a paid order!"));
    let screen = rendered(&mut app, 160, 45);
    assert!(screen.contains("El original ha cambiado desde que empezaste: esta edición no se puede aplicar"), "{screen}");
}

// spec: task-specs-screen/spec-editor/another-probata
#[test]
fn with_another_version_of_probata_the_editor_only_writes_and_colours() {
    for daemon in ["0.9.0", "0.9.1"] {
        let same = daemon == "0.9.0";
        let mut app = opened(Lang::Es);
        app.open_spec_editor("t-1", REFUNDS, 10, false);
        app.spec.editor.as_mut().expect("the editor opens").own_probata = "0.9.0";
        let mut files = project();
        files[0].text = REFUNDS_TEXT.replace("    Then only one is paid\n", "");
        let mut answer = part(0, 1, files);
        answer.probata = daemon.into();
        deliver(&mut app, answer);
        release(&mut app);
        type_text(&mut app, "@");
        release(&mut app);
        assert_eq!(!offered(&app).is_empty(), same, "{daemon}");
        assert_eq!(!problems(&app).is_empty(), same, "{daemon}");
        let screen = rendered(&mut app, 160, 45);
        let notice = format!("Esta terminal lleva otra versión de Probata (0.9.0; Alondra, {daemon}): los errores se verán en la vista previa");
        assert_eq!(screen.contains(&notice), !same, "{screen}");
    }
}

// spec: task-specs-screen/spec-editor/keys-in-the-help
#[test]
fn f1_lists_every_key_of_the_editor_and_comes_back_to_the_same_place() {
    for lang in [Lang::En, Lang::Es] {
        let mut app = editing_with(lang, REFUNDS, 7, true, project());
        let here = cursor(&app);
        press(&mut app, KeyCode::F(1));
        let help: String = draw::help_lines(&app, 94).iter().map(|line| format!("{line}\n")).collect();
        for key in ["←↑↓→", "Home / End", "Ctrl+Home / End", "PgUp / PgDn", "Enter", "Tab", "Backspace / Del", "Ctrl+K", "Ctrl+Z / Ctrl+Y",
            "Ctrl+F", "Ctrl+Space", "↑↓ Enter Tab", "Ctrl+G / Ctrl+B", "Ctrl+N", "Ctrl+O", "Ctrl+P", "F1", "Esc", "Ctrl+C"]
        {
            assert!(help.contains(key), "{key}:\n{help}");
        }
        for (_, label) in super::spec_draw::keys() {
            assert!(help.contains(label), "{label}:\n{help}");
        }
        press(&mut app, KeyCode::Esc);
        assert!(!app.help);
        assert_eq!((path(&app).as_str(), cursor(&app)), (REFUNDS, here));
    }
}

// spec: task-specs-screen/spec-editor/narrow
#[test]
fn the_editor_fits_the_terminal_with_problems_a_long_line_and_a_list_open() {
    let broken = REFUNDS_TEXT
        .replace("    Then the buyer gets the money\n", "")
        .replace("    Then the buyer gets that part\n", "")
        .replace("    Then only one is paid\n", "")
        .replacen("    When it is refunded", &format!("{:x<200}", "    When it is refunded "), 1);
    for (width, height) in [(160, 45), (80, 24)] {
        let mut app = editing_with(Lang::En, REFUNDS, 6, true, {
            let mut files = project();
            files[0].text = broken.clone();
            files
        });
        assert_eq!(problems(&app).len(), 3, "{:?}", problems(&app));
        type_text(&mut app, " [[");
        assert!(offered(&app).contains(&"refunds/full".to_owned()), "{:?}", offered(&app));
        let said = format!("! {}", app.spec.editor.as_ref().unwrap().problems[0].said(crate::i18n::lang()));
        assert!(said.contains("needs a `then`"), "{said}");
        let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(width, height)).unwrap();
        terminal.draw(|frame| draw::draw(frame, &mut app)).unwrap();
        let buffer = terminal.backend().buffer();
        let rows: Vec<String> = (0..height).map(|y| (0..width).map(|x| buffer[(x, y)].symbol()).collect()).collect();
        let screen = rows.join("\n");
        let line = "! 6   Scenario: Refund in full [[";
        let (y, row) = rows.iter().enumerate().find(|(_, row)| row.contains(line)).unwrap_or_else(|| panic!("{screen}"));
        let after = row[..row.find(line).unwrap() + line.len()].chars().count() as u16;
        let reversed: Vec<u16> = (0..width).filter(|x| buffer[(*x, y as u16)].modifier.contains(Modifier::REVERSED)).collect();
        assert_eq!(reversed, [after], "the cursor is seen right after what was typed at {width}x{height}:\n{screen}");
        let keys = "↑↓ choose   ⏎/Tab write it   Esc close the list   F1 keys";
        for wanted in ["refunds/full  rule", "3 errors", keys, said.as_str()] {
            assert!(screen.contains(wanted), "lacks «{wanted}» at {width}x{height}:\n{screen}");
        }

        let grid: Vec<Vec<char>> = rows.iter().map(|row| row.chars().collect()).collect();
        let slice = |row: usize, from: usize, to: usize| grid[row][from..=to].iter().collect::<String>();
        let edge = usize::from(width) - 1;
        let framed = |text: &str| format!("│{:<room$}│", text.chars().take(edge - 1).collect::<String>(), room = edge - 1);

        let top = y + 1;
        let left = (1..edge).find(|x| grid[top][*x] == '╭').unwrap_or_else(|| panic!("no list at {width}x{height}:\n{screen}"));
        let right = (left..edge).find(|x| grid[top][*x] == '╮').unwrap_or_else(|| panic!("the top of the list is cut at {width}x{height}:\n{screen}"));
        let bottom = (top..rows.len()).find(|row| grid[*row][left] == '╰').unwrap_or_else(|| panic!("no end of the list at {width}x{height}:\n{screen}"));
        let inside = right - left - 1;
        assert_eq!(slice(top, left, right), format!("╭{}╮", "─".repeat(inside)), "{screen}");
        assert_eq!(slice(bottom, left, right), format!("╰{}╯", "─".repeat(inside)), "{screen}");
        assert!((top + 1..bottom).contains(&(y + 2)), "the long line runs under the list at {width}x{height}:\n{screen}");
        let list = app.spec.editor.as_ref().unwrap().matching();
        assert!(bottom - top - 1 <= list.len(), "{screen}");
        for (index, Offer { label, detail: kind }) in list.iter().take(bottom - top - 1).enumerate() {
            let entry = format!("{}{label}  {kind}", if index == 0 { "▌" } else { " " });
            assert_eq!(slice(top + 1 + index, left, right), format!("│{entry:<inside$}│"), "row {index} of the list holds only its entry at {width}x{height}:\n{screen}");
        }

        let message = rows.iter().position(|row| row.contains(&said)).unwrap();
        assert!(bottom < message, "the list leaves the message free at {width}x{height}:\n{screen}");
        assert_eq!(rows[y - 6], framed(&format!(" {REFUNDS} · changed, not saved · ! 3 errors")), "{screen}");
        let content = text(&app);
        let lines: Vec<&str> = content.split('\n').collect();
        assert_eq!(lines[7].chars().count(), 200);
        let broken_lines: Vec<u32> = problems(&app).iter().map(|(_, line)| *line).collect();
        for row in y - 5..message {
            let number = row + 6 - y;
            let expected = lines.get(number - 1).map_or_else(|| framed(""), |line| {
                framed(&format!("{}{number:>2} {line}", if broken_lines.contains(&(number as u32)) { "!" } else { " " }))
            });
            for (x, wanted) in expected.chars().enumerate() {
                if (top..=bottom).contains(&row) && (left..=right).contains(&x) {
                    continue;
                }
                assert_eq!(grid[row][x], wanted, "line {number} holds only its text at column {x} at {width}x{height}:\n{screen}");
            }
        }
        assert_eq!(rows[message], framed(&format!(" {said}")), "{screen}");
        assert_eq!(rows.iter().find(|row| row.contains(keys)).unwrap().trim(), keys, "{screen}");
    }
}

// spec: task-specs-screen/edits-on-the-map/add-inside
#[test]
fn a_command_that_asks_to_open_the_editor_opens_it_at_the_end_of_that_line() {
    let mut app = opened(Lang::En);
    let request = json!({"command_id": "views:1", "action_id": "spec_text:t-1@0~add"});
    let reply = view_action_result(json!({"outcome": "applied", "stamp": "Added", "open": {"kind": "editor", "path": REFUNDS, "line": 6}}));
    app.on_msg(Msg::ViewAction { request, result: reply });
    deliver(&mut app, part(0, 1, project()));
    assert_eq!((path(&app).as_str(), cursor(&app)), (REFUNDS, (5, "  Scenario: Refund in full".len())));
}

// spec: task-specs-screen/edits-on-the-map/rename-refused
#[test]
fn a_refused_name_stays_in_its_box() {
    let mut map = plan_map(Lang::En);
    let mut rename = action("spec_text:t-1@1~rename", "Rename", "R");
    rename["input"] = json!({"kind": "text", "placeholder": "Title", "required": true, "multiline": false, "secret": false});
    for node in map["nodes"].as_array_mut().unwrap().iter_mut().filter(|node| node["id"] == "summary") {
        node["actions"] = json!([rename.clone()]);
    }
    let mut app = super::screens::card_screen(plan_view_of(plan_value(map, Lang::En)), Lang::En);
    press(&mut app, KeyCode::Enter);
    press(&mut app, KeyCode::Char('R'));
    type_text(&mut app, "Refunds");
    press(&mut app, KeyCode::Enter);
    let request = sent(&app).pop().expect("the name is sent");
    let reply = view_action_result(json!({"outcome": "rejected", "field": "text", "code": "name_taken", "message": "Another one here already has that name"}));
    app.on_msg(Msg::ViewAction { request, result: reply });
    assert_eq!(app.composer.as_ref().map(|composer| composer.input.text()), Some("Refunds".to_owned()));
}

// spec: task-specs-screen/edits-on-the-map/delivery-with-requested-changes-too
#[test]
fn a_choice_with_a_second_question_sends_only_the_answer_to_it() {
    let mut value = plan_value(plan_map(Lang::Es), Lang::Es);
    let approve = &mut value["sections"][0]["items"][0]["actions"][0];
    approve.as_object_mut().unwrap().remove("option_id");
    approve["presentation"] = json!("menu");
    approve["description"] = json!("Tienes una edición de las specs sin aplicar");
    approve["options"] = json!([{"id": "drop_edit", "label": "Hacer merge y descartarla", "style": "plain", "input": {"kind": "none"},
        "then": {"title": "Tienes 3 cambios pedidos sin enviar", "options": [{"id": "drop_both", "label": "Hacer merge y descartarlos", "style": "plain", "input": {"kind": "none"}}]}}]);
    let mut app = super::screens::card_screen(plan_view_of(value), Lang::Es);
    press(&mut app, KeyCode::Enter);
    press(&mut app, KeyCode::Char('1'));
    assert_eq!(app.card_menu.as_ref().map(|menu| menu.title.as_str()), Some("Tienes 3 cambios pedidos sin enviar"));
    assert!(app.posted.borrow().is_empty(), "nothing is sent yet");
    press(&mut app, KeyCode::Char('1'));
    let requests = sent(&app);
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0]["option_id"], "drop_both");

    press(&mut app, KeyCode::Enter);
    press(&mut app, KeyCode::Char('1'));
    press(&mut app, KeyCode::Esc);
    assert!(app.card_menu.is_none());
    assert_eq!(sent(&app).len(), 1, "Esc on the second question sends nothing");
}

// spec: task-specs-screen/edits-on-the-map/edited-by-the-user
#[test]
fn the_card_read_whole_says_over_the_summary_that_the_user_edited_the_specs() {
    let mut value = plan_value(plan_map(Lang::Es), Lang::Es);
    let edited = "Has editado estas specs después de este resumen";
    let summary = json!({"id": "summary", "collapsed": false, "items": [
        {"type": "notice", "text": edited, "tone": "info"},
        {"type": "markdown", "text": "Se puede devolver parte de un pedido", "truncated": false, "commentable": true},
    ]});
    let sections = value["sections"].as_array_mut().unwrap();
    sections.truncate(1);
    sections.push(summary);
    value.as_object_mut().unwrap().remove("tabs");
    let mut app = super::screens::card_screen(plan_view_of(value), Lang::Es);
    press(&mut app, KeyCode::Enter);
    for (width, height) in [(160, 45), (80, 24)] {
        let screen = rendered(&mut app, width, height);
        let at = |text: &str| screen.find(text).unwrap_or_else(|| panic!("lacks «{text}» at {width}x{height}:\n{screen}"));
        assert!(at(edited) < at("Se puede devolver parte de un pedido"), "{screen}");
    }
}

// spec: task-specs-screen/edits-on-the-map/preview
#[test]
fn applying_or_discarding_leaves_the_preview() {
    for action in ["spec_text:t-1@3~apply", "spec_discard:t-1@3"] {
        let mut app = opened(Lang::En);
        app.navigate_view(&preview_key("t-1"));
        let request = Client::action_body("epoch", action, None, json!({}));
        let reply = view_action_result(json!({"outcome": "applied", "stamp": "Done", "revision": 4}));
        app.on_msg(Msg::ViewAction { request, result: reply });
        assert_ne!(app.view_navigation.last(), Some(&preview_key("t-1")), "{action}");
    }
}

const PARTIAL: &str = "spec:billing.partial";
const TWO: &str = "scenario:billing.partial/two";
const KEPT: &str = "decision:keep-ledger";
const LEDGER: &str = "component:ledger";
const EDITS: [&str; 5] = ["Editar", "Añadir", "Renombrar", "Sustituir", "Quitar"];

/// A shortened map in Spanish: what stays the same and the files hold no action, the map holds
/// them once. It opens on `selected`.
fn shortened_on(selected: &str) -> App {
    let mut map = plan_map(Lang::Es);
    let file = format!("file:{REFUNDS}");
    for node in map["nodes"].as_array_mut().unwrap() {
        if node["kind"] == "file" {
            node["id"] = json!(file);
            node["title"] = json!(REFUNDS);
        }
        node["open"] = json!(true);
        let place = match node["id"].as_str().unwrap() {
            PARTIAL => json!([REFUNDS, 2]),
            TWO => json!(["", 6]),
            KEPT => json!([DECISION, 1]),
            LEDGER => json!([RECEIPTS, 1]),
            id if id == file => json!([REFUNDS, 1]),
            _ => continue,
        };
        node["actions"] = json!([]);
        node["blocks"] = json!([]);
        node["shortened"] = place;
    }
    map["selected"] = json!(selected);
    let title = json!({"kind": "text", "placeholder": "Título", "required": true, "multiline": false, "secret": false});
    let mut edit = action("", "Editar", "e");
    edit["link"] = json!({"kind": "local", "local": {"kind": "spec_editor", "task": "t-1", "path": "", "line": 0}});
    let mut add = action("spec_text:t-1@1~add-shortened", "Añadir", "a");
    add["presentation"] = json!("menu");
    add["options"] = json!([("scenario", "Un escenario"), ("spec", "Una spec"), ("decision", "Una decisión")].map(|(id, label)| json!({"id": id, "label": label, "style": "plain", "input": title})));
    let mut rename = action("spec_text:t-1@1~rename-shortened", "Renombrar", "R");
    rename["input"] = title.clone();
    let mut replace = action("spec_text:t-1@1~replace-shortened", "Sustituir", "R");
    replace["input"] = title;
    let mut out = action("spec_text:t-1@1~out-shortened", "Quitar", "x");
    out["confirm"] = json!({"title": "¿Quitar «{title}» de las specs?", "message": "", "button": "Quitar"});
    map["actions"].as_array_mut().unwrap().extend([edit, add, rename, replace, out]);
    let mut app = super::screens::card_screen(plan_view_of(plan_value(map, Lang::Es)), Lang::Es);
    press(&mut app, KeyCode::Enter);
    app
}

/// What the only request the terminal sent asks for, about which element and with which words.
fn asked(app: &App) -> [Value; 4] {
    let requests = sent(app);
    let [request] = &requests[..] else { panic!("one request: {requests:?}") };
    [&request["action_id"], &request["option_id"], &request["input"]["fields"]["element"], &request["input"]["text"]].map(Clone::clone)
}

// spec: task-specs-screen/large-maps/edited-on-a-moved-scenario
#[test]
fn what_a_large_map_shortened_is_edited_from_the_map() {
    let file = format!("file:{REFUNDS}");
    for (id, place) in [(TWO, (REFUNDS, 5)), (file.as_str(), (REFUNDS, 0))] {
        let mut app = shortened_on(id);
        press(&mut app, KeyCode::Char('e'));
        deliver(&mut app, part(0, 1, project()));
        assert_eq!((path(&app).as_str(), cursor(&app).0), place, "{id}");
    }

    for (id, key, title, wanted) in [
        (TWO, 'R', "Two refunds at once", json!(["spec_text:t-1@1~rename-shortened", null, TWO, "Two refunds at once"])),
        (KEPT, 'R', "Hold it for a day", json!(["spec_text:t-1@1~replace-shortened", null, KEPT, "Hold it for a day"])),
        (PARTIAL, 'a', "Refund twice", json!(["spec_text:t-1@1~add-shortened", "scenario", PARTIAL, "Refund twice"])),
        (LEDGER, 'a', "Refund twice", json!(["spec_text:t-1@1~add-shortened", "spec", LEDGER, "Refund twice"])),
    ] {
        let mut app = shortened_on(id);
        press(&mut app, KeyCode::Char(key));
        if id == LEDGER {
            let screen = rendered(&mut app, 160, 45);
            assert!(screen.contains("Una spec") && screen.contains("Una decisión") && !screen.contains("Un escenario"), "{screen}");
            press(&mut app, KeyCode::Char('1'));
        }
        type_text(&mut app, title);
        press(&mut app, KeyCode::Enter);
        assert_eq!(json!(asked(&app)), wanted, "{id}");
    }

    let mut app = shortened_on(TWO);
    press(&mut app, KeyCode::Char('x'));
    assert_eq!(app.modal.as_ref().map(|modal| modal.title.as_str()), Some("¿Quitar «Two refunds at the same time» de las specs?"));
    assert!(sent(&app).is_empty(), "it asks first");
    press(&mut app, KeyCode::Enter);
    assert_eq!(json!(asked(&app)[..3]), json!(["spec_text:t-1@1~out-shortened", null, TWO]));
}

/// The preview the daemon builds for the edit, a view that is only a map: `node` is marked as
/// `change` and the summary is the one selected when nothing asks for another.
fn preview_with(node: &str, change: Value) -> views::View {
    let mut map = plan_map(Lang::Es);
    map["nodes"].as_array_mut().unwrap().iter_mut().find(|found| found["id"] == node).expect("the preview holds the node")["mark"] = change;
    let mut value = plan_value(map, Lang::Es);
    value["key"] = json!(preview_key("t-1"));
    value["tabs"] = json!([]);
    let mut shown = value["sections"][1].take();
    shown.as_object_mut().unwrap().remove("tab");
    value["sections"] = json!([shown]);
    plan_view_of(value)
}

// spec: task-specs-screen/edits-on-the-map/rename
// spec: task-specs-screen/edits-on-the-map/take-out
// spec: task-specs-screen/large-maps/edited-on-a-moved-scenario
#[test]
fn renaming_or_taking_out_opens_the_preview_on_that_node() {
    let renamed = json!({"change": "changed", "symbol": "~", "word": "cambiado"});
    let removed = json!({"change": "removed", "symbol": "−", "word": "eliminado"});
    let whole_on_two = || {
        let mut map = plan_map(Lang::Es);
        let mut rename = action("spec_text:t-1@1~rename-two", "Renombrar", "R");
        rename["input"] = json!({"kind": "text", "placeholder": "Título", "required": true, "multiline": false, "secret": false});
        let mut out = action("spec_text:t-1@1~out-two", "Quitar", "x");
        out["confirm"] = json!({"title": "¿Quitar?", "message": "", "button": "Quitar"});
        map["nodes"].as_array_mut().unwrap().iter_mut().find(|node| node["id"] == TWO).unwrap()["actions"] = json!([rename, out]);
        map["selected"] = json!(TWO);
        let mut app = super::screens::card_screen(plan_view_of(plan_value(map, Lang::Es)), Lang::Es);
        press(&mut app, KeyCode::Enter);
        app
    };
    for (shortened, key, change) in [(false, 'R', &renamed), (false, 'x', &removed), (true, 'R', &renamed), (true, 'x', &removed)] {
        let mut app = if shortened { shortened_on(TWO) } else { whole_on_two() };
        press(&mut app, KeyCode::Char(key));
        if key == 'R' {
            type_text(&mut app, "Two refunds at once");
        }
        press(&mut app, KeyCode::Enter);
        let request = sent(&app).pop().expect("the command is sent");
        let command = request["action_id"].as_str().unwrap().to_owned();
        let reply = view_action_result(json!({"outcome": "applied", "stamp": "Hecho", "revision": 2, "open": {"kind": "preview", "node": TWO}}));
        app.on_msg(Msg::ViewAction { request, result: reply });
        assert_eq!(app.view_navigation.last(), Some(&preview_key("t-1")), "{command}");

        app.on_msg(Msg::ViewCard { key: preview_key("t-1"), result: Ok(preview_with(TWO, change.clone())) });
        assert_eq!(app.shell.as_ref().map(|shell| shell.key.clone()), Some(preview_key("t-1")), "{command}");
        assert_eq!(selected(&app), TWO, "{command}");
        let screen = rendered(&mut app, 160, 45);
        assert!(screen.contains("┌ Two refunds at the same time"), "{command} shows that node:\n{screen}");
    }
}

// spec: task-specs-screen/large-maps/edit-keys-of-each-element
#[test]
fn the_row_of_keys_offers_what_the_selected_element_admits() {
    let file = format!("file:{REFUNDS}");
    for (id, wanted) in [
        (TWO, &["Editar", "Renombrar", "Quitar"][..]),
        (PARTIAL, &["Editar", "Añadir", "Renombrar", "Quitar"]),
        (KEPT, &["Editar", "Sustituir"]),
        (file.as_str(), &["Editar"]),
        (LEDGER, &["Editar", "Añadir", "Renombrar", "Quitar"]),
    ] {
        let mut app = shortened_on(id);
        let screen = rendered(&mut app, 260, 45);
        assert_eq!(EDITS.into_iter().filter(|label| screen.contains(label)).collect::<Vec<_>>(), wanted, "{id}: {screen}");
    }
}

// spec: task-specs-screen/large-maps/edit-only-what-was-shortened
#[test]
fn the_actions_held_once_work_only_on_what_does_not_repeat_them() {
    let mut app = shortened_on("summary");
    let screen = rendered(&mut app, 260, 45);
    assert!(EDITS.iter().all(|label| !screen.contains(label)), "{screen}");
    for key in ['e', 'a', 'R', 'x'] {
        press(&mut app, KeyCode::Char(key));
    }
    assert!(app.spec.editor.is_none() && app.modal.is_none() && app.composer.is_none() && app.card_menu.is_none());
    assert!(sent(&app).is_empty());
}

fn screen_of(name: &str, lang: Lang) -> views::View {
    super::whole_screens::view_of(&super::whole_screens::served(name, if lang == Lang::Es { "es" } else { "en" }))
}

/// Each moment of an edit in turn, with the texts it must hold and the pairs that must share a row.
fn each_moment(lang: Lang, mut see: impl FnMut(&str, &mut App, Vec<String>, Vec<[String; 2]>)) {
    let words = |en: &str, es: &str| if lang == Lang::Es { es.to_owned() } else { en.to_owned() };
    let unsaved = words("changed, not saved", "cambiado, sin guardar");

    let mut app = editing_with(lang, REFUNDS, 9, false, project());
    control(&mut app, 'k');
    release(&mut app);
    control(&mut app, 'n');
    let message = app.spec.editor.as_ref().unwrap().problems[0].said(crate::i18n::lang());
    let missing = words("rule `refunds/full` needs a `then`", "a la regla `refunds/full` le falta un `then`");
    assert_eq!(message, missing);
    see("a problem", &mut app, vec![format!("{REFUNDS} · {unsaved} · ! 1 error"), format!("! {message}")], vec![["! 6 ".into(), "Scenario: Refund in full".into()]]);

    let mut app = editing_with(lang, REFUNDS, 10, false, project());
    type_text(&mut app, "@");
    let mut offers: Vec<[String; 2]> = app.spec.editor.as_ref().unwrap().matching().iter().map(|offer| [offer.label.clone(), format!("{}  {}", offer.label, offer.detail)]).collect();
    assert!(offers.iter().any(|[_, said]| *said == words("unit  runs the tests", "unit  ejecuta las pruebas")), "{offers:?}");
    offers.truncate(4);
    see("the completions", &mut app, vec![format!("{REFUNDS} · {unsaved}"), words("↑↓ choose", "↑↓ elegir"), words("⏎/Tab write it", "⏎/Tab escribirlo"), words("Esc close the list", "Esc cerrar la lista")], offers);

    let mut app = editing_with(lang, REFUNDS, 5, true, project());
    see("an explanation", &mut app, vec![REFUNDS.into(), words("ADR billing/hold-payments (accepted) · Hold the payment", "Decisión billing/hold-payments (aceptada) · Hold the payment")], vec![]);

    let preview = screen_of("specs edited", lang);
    let map = spec_map::map_of(&preview, None).unwrap().clone();
    let mut app = super::screens::card_screen(preview.clone(), lang);
    app.open_shell(preview);
    let marks = map.nodes.iter().filter(|node| node.id.starts_with("scenario:billing/refunds/") || node.id.starts_with("spec:billing/partial")).map(|node| node.mark.as_ref().unwrap());
    let marks: Vec<String> = marks.map(|mark| format!("{} {}", mark.symbol, mark.word)).collect();
    assert_eq!(marks, [words("~ changed", "~ cambiado"), words("− removed", "− eliminado"), words("+ new", "+ nueva")]);
    see("the preview", &mut app, vec![words("Your edit, not applied", "Tu edición, sin aplicar"), map.summary.clone(), words("p Apply", "p Aplicar"), marks[0].clone()], ["Refund in full", "Refund in part", "Partial refunds"].map(str::to_owned).into_iter().zip(marks.clone()).map(<[String; 2]>::from).collect());

    let mut app = super::screens::card_screen(screen_of("plan with its specs edited", lang), lang);
    press(&mut app, KeyCode::Enter);
    see("the card of the plan", &mut app, vec![words("You edited these specs after this summary", "Has editado estas specs después de este resumen"), "Refunds can be partial".into()], vec![]);
}

// spec: task-specs-screen/spec-editor/reads-well
#[test]
fn each_moment_of_an_edit_is_drawn_whole_and_in_the_language_of_the_user() {
    for lang in [Lang::En, Lang::Es] {
        for (width, height) in [(160, 45), (80, 24)] {
            each_moment(lang, |moment, app, texts, rows| {
                let drawn = super::whole_text::Drawn::screen(app, width, height);
                drawn.assert_whole(moment, &texts);
                for [one, other] in rows {
                    assert!(drawn.text().lines().any(|row| row.contains(&one) && row.contains(&other)), "{moment} at {width} columns lacks «{one}» with «{other}»:\n{}", drawn.text());
                }
                super::whole_text::assert_keys(moment, app, &drawn, width);
            });
        }
    }
}
