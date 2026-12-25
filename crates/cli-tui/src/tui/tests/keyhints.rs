// implements: tui-task-lists
//! Every key the key bar shows does what it says, and every key that does something is listed.
//! The bar, the help screen and the handler read one table (`bindings.rs`); these tests press each
//! key of each state and compare what happened with that table.

use super::bindings::{Act, Shown, same};
use super::screens::{app_on, build, busy, task_screen};
use super::*;

const QUESTION: &str = "a98d034b-249e-4487-a89b-57de38c26372";

pub(super) fn view(name: &str) -> ViewDocument {
    thread_local! {
        static PARSED: std::cell::RefCell<std::collections::HashMap<String, ViewDocument>> = Default::default();
    }
    PARSED.with(|parsed| parsed.borrow_mut().entry(name.to_owned())
        .or_insert_with(|| serde_json::from_value(super::parity::view_fixture(name)).unwrap()).clone())
}

pub(super) fn on(screen: Screen, home: &str) -> App {
    app_on(screen, view(home))
}

pub(super) fn card(app: &mut App, row: &str, name: &str) {
    app.sel = Some(Key(row.into()));
    let document = view(name);
    app.on_msg(Msg::ViewCard { key: document.key.clone(), result: Ok(document) });
}

thread_local! {
    static DRAWS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static PRESSES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn draw_text(app: &mut App) -> String {
    DRAWS.with(|draws| draws.set(draws.get() + 1));
    let backend = ratatui::backend::TestBackend::new(150, 40);
    let mut terminal = ratatui::Terminal::new(backend).unwrap();
    terminal.draw(|frame| draw::draw(frame, app)).unwrap();
    terminal.backend().buffer().content().iter().map(|cell| cell.symbol()).collect()
}

/// What the user can tell changed after a key: the screen without a refusal's flash, what was sent
/// or asked of the daemon, and where the TUI stands.
fn observed(app: &mut App) -> String {
    let flash = app.flash.take();
    let screen = draw_text(app);
    app.flash = flash;
    format!(
        "{screen}|{}|{}|{:?}|{:?}|{}|{}|{}|{}|{}|{:?}|{:?}|{:?}|{}|{}|{:?}|{}|{:?}",
        app.posted.borrow().len(),
        app.spawned.borrow().len(),
        app.sel.as_ref().map(|key| &key.0),
        app.view_navigation,
        app.composer.is_some(),
        app.reader.is_some(),
        app.modal.is_some(),
        app.card_menu.is_some(),
        app.help,
        app.open_rows,
        app.open_sections,
        app.card_view.as_ref().map(|view| &view.key),
        app.cmdline.is_some(),
        app.search.is_some(),
        app.reader.as_ref().map(|reader| (reader.cursor, reader.scroll, reader.find.is_some(), reader.picking)),
        app.schedules_open,
        (app.detail_scroll, app.list_scroll, app.focus == Pane::Detail, app.screen == Screen::Inbox, app.screen == Screen::Tasks),
    )
}

/// What a state shows once drawn and before any key: the same for every key pressed on it, so a
/// state computes it once.
fn at_rest(make: &dyn Fn() -> App) -> String {
    let mut app = make();
    let _ = draw_text(&mut app);
    observed(&mut app)
}

/// Whether `key` changed something the user can tell from `before`, other than a flash saying it
/// could not. A key reaches a screen that was already drawn, as in the terminal: the first frame
/// lays out the panes that the bar of the next one depends on.
fn works(make: &dyn Fn() -> App, before: &str, key: KeyEvent) -> bool {
    PRESSES.with(|presses| presses.set(presses.get() + 1));
    let mut app = make();
    let _ = draw_text(&mut app);
    let flow = app.on_key(key);
    let after = observed(&mut app);
    !matches!(flow, Flow::Go)
        || after != before
        || app.flash.as_ref().is_some_and(|flash| flash.kind != FlashKind::Error)
}

fn plain(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

fn universe() -> Vec<KeyEvent> {
    let mut keys: Vec<KeyEvent> = ('a'..='z')
        .chain('A'..='Z')
        .chain('0'..='9')
        .chain("/?:[]-+ .,;'\"!@#$%&*()=_<>|\\`~".chars())
        .map(|c| plain(KeyCode::Char(c)))
        .collect();
    keys.extend(
        [
            KeyCode::Enter, KeyCode::Esc, KeyCode::Tab, KeyCode::BackTab, KeyCode::Backspace, KeyCode::Left,
            KeyCode::Right, KeyCode::Up, KeyCode::Down, KeyCode::Home, KeyCode::End, KeyCode::PageUp,
            KeyCode::PageDown, KeyCode::Delete,
        ]
        .map(plain),
    );
    keys.extend(('a'..='z').filter(|c| *c != 'c').map(|c| KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL)));
    keys.push(KeyEvent::new(KeyCode::Enter, KeyModifiers::ALT));
    keys
}

/// The audit compares screens built at different moments, and a screen shows the time of day of its
/// rows, so the audit runs on a clock that does not move.
const AUDIT_EPOCH_MILLIS: i64 = 1_795_000_019_900;

/// What one state shows that does not hold, or nothing. `typing` states send letters to a text box,
/// so only their shown keys are checked.
fn audit(state: &str, make: &dyn Fn() -> App, typing: bool) -> Vec<String> {
    let clock = alondra_core::clock::VirtualRuntime::new(AUDIT_EPOCH_MILLIS).unwrap();
    let _frozen = clock.enter();
    let mut app = make();
    let _ = draw_text(&mut app);
    let table = app.bindings();
    let before = at_rest(make);
    let mut problems = Vec::new();
    if typing {
        for (hint, label) in draw::footer_keys(&app) {
            let key = match hint.as_str() {
                "⏎" => plain(KeyCode::Enter),
                "Esc" => plain(KeyCode::Esc),
                "Tab" => plain(KeyCode::Tab),
                _ => continue,
            };
            if !works(make, &before, key) {
                problems.push(format!("{state}: shows «{hint} {label}» but it does nothing"));
            }
        }
        return problems;
    }
    for (index, binding) in table.0.iter().enumerate() {
        for key in &binding.keys {
            let reached = table.0.iter().position(|other| other.keys.iter().any(|k| same(k, key)));
            if reached != Some(index) {
                problems.push(format!("{state}: «{} {}» is shadowed by another entry", binding.hint, binding.label));
            }
        }
        let worked: Vec<bool> = binding.keys.iter().map(|key| works(make, &before, *key)).collect();
        let ok = match binding.act {
            Act::Move => worked.iter().any(|worked| *worked),
            _ => worked.iter().all(|worked| *worked),
        };
        if !ok {
            problems.push(format!("{state}: shows «{} {}» but {:?} does nothing", binding.hint, binding.label,
                binding.keys.iter().zip(&worked).filter(|(_, worked)| !**worked).map(|(key, _)| key.code).collect::<Vec<_>>()));
        }
    }
    if !table.0.iter().any(|binding| binding.shown == Shown::Bar) {
        problems.push(format!("{state}: the key bar is empty"));
    }
    for key in universe() {
        if table.find(&key).is_none() && works(make, &before, key) {
            problems.push(format!("{state}: {:?} {:?} works but no help lists it", key.code, key.modifiers));
        }
    }
    let bar = draw::footer_keys(&app);
    for binding in table.0.iter().filter(|binding| binding.shown == Shown::Bar) {
        if !bar.contains(&(binding.hint.clone(), binding.label.clone())) {
            problems.push(format!("{state}: «{} {}» is missing from the key bar", binding.hint, binding.label));
        }
    }
    app.help = true;
    let help: String = draw::help_lines(&app, 94).iter().map(|line| format!("{line}\n")).collect();
    app.help = false;
    for binding in &table.0 {
        if !help.contains(&binding.label) {
            problems.push(format!("{state}: «{} {}» is missing from the help screen", binding.hint, binding.label));
        }
    }
    problems
}

type State = (&'static str, bool, Box<dyn Fn() -> App>);

const README: &str = "Intro without links.\n\nRead [the guide](https://x.y/guide).\n\n<a href=\"https://ci.x/run\"><img alt=\"build\" src=\"https://img.x/b.svg\"></a> ![shot](docs/shot.png) [notes](file:///etc/hosts)\n";

fn reader_on(parts: Vec<Part>, block_with: usize) -> App {
    let mut app = on(Screen::Inbox, "home-tui.json");
    app.reader = Some(Reader {
        header: vec![],
        key: Key("result:readme".into()),
        agent: String::new(),
        task_id: None,
        title: "README".into(),
        kind: "Result".into(),
        glyph: "✓",
        color: ratatui::style::Color::Green,
        parts,
        blocks: vec![],
        cursor: 0,
        scroll: 0,
        ranges: vec![],
        view_h: 0,
        total: 0,
        find: None,
        picking: false,
        copying: false,
        show_from: None,
        folds: Default::default(),
    });
    app.rebuild_reader();
    let reader = app.reader.as_mut().unwrap();
    reader.cursor = reader.blocks.iter().position(|block| block.targets.len() == block_with).unwrap();
    app
}

fn readme(block_with: usize) -> App {
    reader_on(vec![Part::Text(README.into())], block_with)
}

pub(super) fn reader_on_question(comment: bool) -> App {
    let mut app = on(Screen::Inbox, "home-tui.json");
    card(&mut app, QUESTION, "card-document-question-es-tui.json");
    app.open_reader();
    if comment {
        let commentable = app.reader.as_ref().unwrap().blocks.iter().position(|block| block.commentable()).unwrap();
        app.reader.as_mut().unwrap().cursor = commentable;
        app.on_key(plain(KeyCode::Char('c')));
        for c in "Split it".chars() {
            app.on_key(plain(KeyCode::Char(c)));
        }
        app.on_key(plain(KeyCode::Enter));
    }
    app
}

pub(super) fn tasks() -> App {
    let (domain, live) = busy();
    task_screen(&domain, &live, "r-3", "t-3")
}

fn states() -> Vec<State> {
    vec![
        ("inbox, question", false, Box::new(|| {
            let mut app = on(Screen::Inbox, "home-tui.json");
            card(&mut app, QUESTION, "card-document-question-es-tui.json");
            app
        })),
        ("inbox, question, detail focused", false, Box::new(|| {
            let mut app = on(Screen::Inbox, "home-tui.json");
            card(&mut app, QUESTION, "card-document-question-es-tui.json");
            app.focus = Pane::Detail;
            app
        })),
        ("inbox, its More menu", false, Box::new(|| {
            let mut app = on(Screen::Inbox, "home-tui.json");
            card(&mut app, QUESTION, "card-document-question-es-tui.json");
            app.on_key(plain(KeyCode::Char('m')));
            app
        })),
        ("inbox, a notice", false, Box::new(|| {
            let mut app = on(Screen::Inbox, "home-tui.json");
            card(&mut app, "cc2d034b-249e-4487-a89b-57de38c26372", "card-know-command-es-tui.json");
            app
        })),
        ("inbox, a delivery with a PR", false, Box::new(|| {
            let mut app = on(Screen::Inbox, "home-tui.json");
            card(&mut app, "hf-weekly-2026-09-30", "card-delivery.json");
            app
        })),
        ("inbox, empty", false, Box::new(|| {
            let domain = alondra_domain_model::DomainState::new("keys");
            app_on(Screen::Inbox, build(&domain, &Default::default(), "home"))
        })),
        ("inbox, loading", false, Box::new(|| {
            let (tx, _rx) = std::sync::mpsc::sync_channel(64);
            crate::i18n::set_for_this_thread(crate::i18n::Lang::Es);
            App::new(tx)
        })),
        ("tasks, a working task", false, Box::new(tasks)),
        ("tasks, the Finished header", false, Box::new(|| {
            let (domain, live) = busy();
            let mut app = app_on(Screen::Tasks, build(&domain, &live, "tasks"));
            app.sel = Some(Key("section:finished".into()));
            app
        })),
        ("tasks, scheduled", false, Box::new(|| {
            let mut app = on(Screen::Tasks, "tasks-tui.json");
            app.on_key(plain(KeyCode::Char('s')));
            app.on_msg(Msg::home(Ok(view("schedules-ios.json"))));
            app.reconcile();
            app
        })),
        ("tasks, searching", false, Box::new(|| {
            let mut app = on(Screen::Tasks, "tasks-tui.json");
            app.on_key(plain(KeyCode::Char('/')));
            app.on_key(plain(KeyCode::Char('x')));
            app.on_key(plain(KeyCode::Enter));
            app
        })),
        ("reader, a document question", false, Box::new(|| reader_on_question(false))),
        ("reader, a commented block", false, Box::new(|| reader_on_question(true))),
        ("reader, searching", false, Box::new(|| {
            let mut app = reader_on_question(false);
            app.on_key(plain(KeyCode::Char('/')));
            for c in "store".chars() {
                app.on_key(plain(KeyCode::Char(c)));
            }
            app.on_key(plain(KeyCode::Enter));
            app
        })),
        ("reader, a block with no link", false, Box::new(|| readme(0))),
        ("reader, a block that opens one link", false, Box::new(|| readme(1))),
        ("reader, a block that opens several things", false, Box::new(|| readme(4))),
        ("reader, picking what to open", false, Box::new(|| {
            let mut app = readme(4);
            app.on_key(plain(KeyCode::Char('v')));
            app
        })),
        ("reader, the card is gone", false, Box::new(|| {
            let mut app = reader_on_question(true);
            app.card_view = None;
            app
        })),
        ("a confirmation", false, Box::new(|| {
            let mut app = tasks();
            app.modal = Some(Modal {
                cancel: None,
                title: "Close it?".into(),
                body: String::new(),
                button: "Close".into(),
                destructive: true,
                then: ModalThen::Action {
                    action: Box::new(serde_json::from_value(serde_json::json!({"id":"close:x@1","label":"Close",
                        "style":"destructive","presentation":"button","input":{"kind":"none"},"attachments":false,
                        "enabled":true})).unwrap()),
                    option_id: None,
                    selected: Key("t-3".into()),
                    epoch: "e".into(),
                },
            });
            app
        })),
        ("the composer", true, Box::new(|| {
            let mut app = tasks();
            app.on_key(plain(KeyCode::Char('n')));
            app.on_msg(Msg::FormView { view: "new_request".into(), project: None, result: Ok(view("new-request-ios.json")) });
            for c in "Do it".chars() {
                app.on_key(plain(KeyCode::Char(c)));
            }
            app
        })),
    ]
}

fn audit_state(index: usize) {
    let (state, typing, make) = states().swap_remove(index);
    let mut app = make();
    let _ = draw_text(&mut app);
    println!("== {state}: {:?}", draw::footer_keys(&app));
    let problems = audit(state, make.as_ref(), typing);
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

macro_rules! audited_states {
    ($($name:ident: $index:expr),* $(,)?) => {
        $(
            #[test]
            fn $name() {
                audit_state($index);
            }
        )*

        #[test]
        fn every_state_has_its_own_audit() {
            assert_eq!(states().len(), [$($index),*].len(), "a state was added without its audit test");
        }
    };
}

audited_states!(
    audit_state_00: 0, audit_state_01: 1, audit_state_02: 2, audit_state_03: 3, audit_state_04: 4,
    audit_state_05: 5, audit_state_06: 6, audit_state_07: 7, audit_state_08: 8, audit_state_09: 9,
    audit_state_10: 10, audit_state_11: 11, audit_state_12: 12, audit_state_13: 13, audit_state_14: 14,
    audit_state_15: 15, audit_state_16: 16, audit_state_17: 17, audit_state_18: 18, audit_state_19: 19,
    audit_state_20: 20,
);

#[test]
fn a_state_draws_twice_for_each_key_it_presses_and_nothing_per_key_beyond_that() {
    let (state, typing, make) = states().into_iter().find(|(state, ..)| *state == "tasks, a working task").unwrap();
    let (draws, presses) = (DRAWS.with(|draws| draws.get()), PRESSES.with(|presses| presses.get()));
    let problems = audit(state, make.as_ref(), typing);
    let (draws, presses) = (DRAWS.with(|draws| draws.get()) - draws, PRESSES.with(|presses| presses.get()) - presses);
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    assert!(presses > 100, "the audit pressed only {presses} keys");
    assert!(draws <= 2 * presses + 4, "{draws} draws for {presses} key presses");
}

#[test]
fn the_reader_on_a_document_question_offers_each_key_once_and_its_digits_answer() {
    let mut app = reader_on_question(false);
    let _ = draw_text(&mut app);
    let bar = draw::footer_keys(&app);
    for (hint, _) in &bar {
        assert_eq!(bar.iter().filter(|(other, _)| other == hint).count(), 1, "{hint} twice: {bar:?}");
    }
    let labels: Vec<&str> = bar.iter().map(|(_, label)| label.as_str()).collect();
    for absent in ["Pedir aclaración", "No se entiende", "Se contradice", "Le falta contexto"] {
        assert!(!labels.contains(&absent), "{absent}: {bar:?}");
    }
    assert!(bar.contains(&("c".into(), "comentar".into())), "{bar:?}");
    assert!(bar.contains(&("r".into(), "responder".into())), "the field asks for changes: {bar:?}");
    app.on_key(plain(KeyCode::Char('1')));
    assert_eq!(app.posted.borrow().last().map(|(_, body)| body["option_id"].clone()),
        Some(serde_json::json!("clear")), "1 answers the option the bar names");
}

fn opened() -> Vec<String> {
    OPENED.with(|opened| std::mem::take(&mut *opened.borrow_mut()))
}

#[test]
fn v_offers_and_opens_only_what_the_selected_block_opens() {
    opened();
    let mut app = readme(0);
    let _ = draw_text(&mut app);
    assert!(!draw::footer_keys(&app).iter().any(|(hint, _)| hint == "o"));

    let mut app = readme(1);
    let _ = draw_text(&mut app);
    assert!(draw::footer_keys(&app).contains(&("o".into(), "abrir".into())));
    app.on_key(plain(KeyCode::Char('v')));
    assert_eq!(opened(), vec!["https://x.y/guide"]);

    app.on_key(plain(KeyCode::Char('j')));
    app.on_key(plain(KeyCode::Char('v')));
    assert!(app.reader.as_ref().unwrap().picking);
    assert!(app.flash.is_none(), "the flash of the last link would cover the list");
    assert!(opened().is_empty());
    let screen = draw_text(&mut app);
    for entry in ["1 ↗ build", "2 📷  build", "3 📷  shot", "4 ↗ notes"] {
        assert!(screen.contains(entry), "{entry} not in the list:\n{screen}");
    }
    assert_eq!(draw::footer_keys(&app).first(), Some(&("1-4".into(), "abrir".into())));
    app.on_key(plain(KeyCode::Char('2')));
    assert_eq!(opened(), vec!["https://img.x/b.svg"]);
    assert!(!app.reader.as_ref().unwrap().picking);

    for (digit, why) in [('3', "Mac que escribió"), ('4', "enlaces web y de correo")] {
        app.on_key(plain(KeyCode::Char('v')));
        app.on_key(plain(KeyCode::Char(digit)));
        assert!(opened().is_empty(), "{digit} opened something");
        let flash = app.flash.take().unwrap();
        assert!(flash.kind == FlashKind::Error && flash.text.contains(why), "{digit}: {}", flash.text);
    }
}

#[test]
fn v_on_a_stored_file_fetches_it_to_open() {
    let parts = vec![Part::File { name: "build.zip".into(), route: "/files/build.zip".into(), kind: None, size: None }];
    let mut app = reader_on(parts, 0);
    app.files.insert("/files/build.zip".into(), Ok(files::FileBody::Binary { bytes: 2048 }));
    app.rebuild_reader();
    let reader = app.reader.as_mut().unwrap();
    reader.cursor = reader.blocks.iter().position(|block| !block.targets.is_empty()).unwrap();
    let spawned = app.spawned.borrow().len();
    app.on_key(plain(KeyCode::Char('v')));
    assert_eq!(app.spawned.borrow().len(), spawned + 1);
    assert!(app.flash.as_ref().is_some_and(|flash| flash.text.contains("build.zip")));
}

// spec: node-content/terminal/attachment-opens-or-shows [unit]
#[test]
fn a_file_opens_with_its_app_or_shows_in_the_finder_as_its_line_says() {
    let video = Some(alondra_view_model::AttachmentKind::Video);
    for (name, kind, opens) in [("doc.pdf", None, true), ("clip.mov", video, true), ("build.zip", None, false), ("Notes.terminal", None, false), ("no-extension", None, false)] {
        let mut app = reader_on(vec![Part::File { name: name.into(), route: "/files/x".into(), kind, size: Some(2048) }], 0);
        crate::i18n::set_for_this_thread(crate::i18n::Lang::En);
        app.files.insert("/files/x".into(), Ok(files::FileBody::Binary { bytes: 2048 }));
        app.rebuild_reader();
        let line = app.reader.as_ref().unwrap().blocks.iter().find(|block| !block.targets.is_empty()).unwrap().plain();
        assert!(line.ends_with(if opens { "opens it with its app" } else { "shows it in the Finder" }), "{name}: {line}");

        let path = format!("/private/copy/{name}");
        assert_eq!(hand_to_mac(&path, Opening::App), opens, "{name}");
        assert_eq!(opened(), vec![if opens { path } else { format!("-R {path}") }]);
    }
}

// spec: node-content/terminal/reader-plain [unit]
#[test]
fn the_reader_draws_no_control_character_an_agent_wrote() {
    let written = "Fine\u{1b}[2J\u{1b}]0;spoof\u{7} and \u{9b}31mred";
    let mut app = reader_on(vec![Part::Text(format!("# {written}\n\n{written}\n\n- {written}\n"))], 0);
    app.reader.as_mut().unwrap().title = written.into();
    let screen = draw_text(&mut app);
    assert!(screen.contains("Fine"), "{screen}");
    assert!(!screen.chars().any(char::is_control), "{screen:?}");
}

#[test]
fn v_on_an_image_alondra_copied_fetches_it_to_open() {
    let route = format!("/files?path=files/images/{}.png", "b".repeat(64));
    let mut app = reader_on(vec![Part::Text(format!("![main screen]({route})"))], 1);
    let spawned = app.spawned.borrow().len();
    app.on_key(plain(KeyCode::Char('v')));
    assert_eq!(app.spawned.borrow().len(), spawned + 1);
    assert!(app.flash.as_ref().is_some_and(|flash| flash.text.contains("main screen")));
}

#[test]
fn the_reader_key_column_fits_its_longest_key() {
    let mut app = reader_on_question(false);
    let backend = ratatui::backend::TestBackend::new(120, 40);
    let mut terminal = ratatui::Terminal::new(backend).unwrap();
    terminal.draw(|frame| draw::draw(frame, &mut app)).unwrap();
    let buffer = terminal.backend().buffer();
    let rows: Vec<String> = (0..buffer.area.height)
        .map(|y| (0..buffer.area.width).map(|x| buffer[(x, y)].symbol()).collect())
        .collect();
    let row = rows.iter().find(|row| row.contains("Shift+C")).unwrap_or_else(|| panic!("{}", rows.join("\n")));
    let after = &row[row.find("Shift+C").unwrap() + "Shift+C".len()..];
    assert!(after.starts_with(' '), "{row}");
}

#[test]
fn a_cards_documents_are_lines_of_their_own_and_f_lists_them_to_open_one() {
    let document = view("card-documents-es-tui.json");
    let lines: Vec<String> = view_render::document_lines(&document, 100, false, false).iter().map(ToString::to_string).collect();
    assert!(lines.iter().any(|line| line == "▤ Library index design · Documento"), "{lines:#?}");
    assert!(lines.iter().any(|line| line == "▤ How other apps index a library · docs/research/competitors.md"), "{lines:#?}");
    assert!(!lines.iter().any(|line| line.contains("Indexes overnight")), "{lines:#?}");
    let menu = view_render::documents_menu(&document).expect("its documents to pick from");
    let opens: Vec<(&str, Option<&alondra_views::Link>)> = menu.entries.iter().map(|(action, _)| (action.label.as_str(), action.link.as_ref())).collect();
    assert_eq!(opens.len(), 4);
    assert_eq!(opens[2], ("How other apps index a library", Some(&alondra_views::Link::View { key: "document:result-1.file-1".into() })));
    assert!(menu.entries.iter().all(|(action, _)| action.id.is_empty()), "picking one opens it, never acts on the card");
}

#[test]
fn the_audit_builds_every_screen_at_the_same_moment() {
    let (state, typing, make) = states().into_iter().find(|(state, ..)| *state == "tasks, a working task").unwrap();
    let readings = std::cell::RefCell::new(Vec::new());
    let slow = || {
        std::thread::sleep(std::time::Duration::from_millis(1));
        readings.borrow_mut().push(alondra_core::now_millis());
        make()
    };
    let problems = audit(state, &slow, typing);
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    let readings = readings.into_inner();
    assert!(readings.windows(2).all(|pair| pair[0] == pair[1]), "the clock moved while the audit ran");
}
