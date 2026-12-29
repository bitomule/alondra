//! Settings always says what there is of its General and Accounts parts, and reads a failed one
//! again only when something happens.

use super::keyhints::{on, view};
use super::mcp_servers::{Entry, Part};
use super::*;

fn press(app: &mut App, code: KeyCode) {
    app.on_key(KeyEvent::new(code, KeyModifiers::NONE));
}

fn drawn(app: &mut App) -> String {
    let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(120, 60)).unwrap();
    terminal.draw(|frame| draw::draw(frame, app)).unwrap();
    let buffer = terminal.backend().buffer();
    buffer.content().chunks(buffer.area.width as usize)
        .map(|row| row.iter().map(|cell| cell.symbol()).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n")
}

/// Settings opened from the Inbox, before the Mac answered anything.
fn opened(lang: crate::i18n::Lang) -> App {
    let mut app = on(Screen::Inbox, "home-tui.json");
    crate::i18n::set_for_this_thread(lang);
    press(&mut app, KeyCode::Char(','));
    app
}

fn english() -> App {
    opened(crate::i18n::Lang::En)
}

/// The accounts view with `accounts` as its rows: a name and the badge of its sign-in.
fn accounts(accounts: &[(&str, &str)]) -> ViewDocument {
    let mut document = super::parity::view_fixture("accounts-ios.json");
    let section = &mut document["sections"].as_array_mut().unwrap()[0];
    let template = section["items"][0].clone();
    section["items"] = accounts.iter().map(|(name, badge)| {
        let mut row = template.clone();
        row["id"] = json!(name);
        row["title"] = json!(name);
        row["badges"] = json!([{"text": badge, "tone": "neutral"}]);
        row
    }).collect();
    section.as_object_mut().unwrap().remove("title");
    document["sections"].as_array_mut().unwrap().truncate(1);
    serde_json::from_value(document).unwrap()
}

fn general() -> ViewDocument {
    let mut document = serde_json::to_value(accounts(&[("Merge method", "Set")])).unwrap();
    document["key"] = json!("machine");
    document["view"] = json!("machine");
    document["sections"][0]["id"] = json!("settings");
    serde_json::from_value(document).unwrap()
}

fn arrives(app: &mut App, key: &str, view: ViewDocument) {
    app.on_msg(Msg::ViewCard { key: key.into(), result: Ok(view) });
}

fn fails(app: &mut App, key: &str) {
    app.on_msg(Msg::ViewCard { key: key.into(), result: Err("connection refused".into()) });
}

/// What the screen lists up to the MCP servers: headings with `#`, rows with `-`, and what it says.
fn said(app: &App) -> Vec<String> {
    app.mcp_servers.as_ref().unwrap().entries().into_iter().map(|entry| match entry {
        Entry::Group(title) => format!("# {title}"),
        Entry::Heading(title) => format!("## {title}"),
        Entry::Note(text) => text.to_owned(),
        Entry::Row(row) => format!("- {}{}", row.title, row.badges.first().map(|badge| format!(" [{}]", badge.text)).unwrap_or_default()),
    }).take_while(|line| line != "# MCP servers" && line != "# Servidores MCP").collect()
}

fn asked(app: &App) -> usize {
    app.spawned.borrow().len()
}

/// An answer of the daemon's change feed, with `version` as that of its status.
fn feed(app: &mut App, version: Option<&str>) {
    let mut status = app.view_status.clone().expect("the home view brought the status");
    if let Some(version) = version {
        status.version = version.into();
    }
    app.on_msg(Msg::ViewFeed(Ok(crate::client::ViewsFeed {
        protocol: alondra_view_model::VIEWS_PROTOCOL, cursor: "cursor".into(), data_epoch: "epoch".into(), status,
        stale: vec![], reset: false, superseded: false, service: None,
    })));
}

fn failed_accounts() -> App {
    let mut app = english();
    arrives(&mut app, "machine", general());
    fails(&mut app, "accounts");
    app
}

const FAILED: &str = "Can't read the accounts: connection refused";
const TRYING: &str = "Can't read the accounts: connection refused. Trying again…";

fn has(app: &App, line: &str) -> bool {
    said(app).iter().any(|said| said == line)
}

fn choose_retry(app: &mut App) {
    let screen = app.mcp_servers.as_mut().unwrap();
    screen.sel = screen.rows().iter().position(|row| row.title == "Retry").expect("Retry is offered");
    press(app, KeyCode::Enter);
}

// spec: settings-screen/accounts/lists-every-account [unit]
#[test]
fn every_account_is_listed_signed_in_or_not() {
    let mut app = english();
    arrives(&mut app, "accounts", accounts(&[("Main", "Signed in"), ("Work", "Signed out")]));
    let said = said(&app);
    let from = said.iter().position(|line| line == "# Accounts").unwrap();
    assert_eq!(said[from..], ["# Accounts", "- Main [Signed in]", "- Work [Signed out]"]);
}

// spec: settings-screen/accounts/loading-from-the-first-frame [unit]
#[test]
fn both_parts_are_there_before_anything_arrived() {
    let app = english();
    assert_eq!(said(&app), ["# General", "Loading…", "# Accounts", "Loading…"]);
    let mut app = opened(crate::i18n::Lang::Es);
    assert_eq!(said(&app), ["# General", "Cargando…", "# Cuentas", "Cargando…"]);
    let screen = drawn(&mut app);
    assert!(screen.contains("GENERAL") && screen.contains("CUENTAS"), "{screen}");
}

#[test]
fn the_parts_arriving_leave_an_untouched_selection_at_the_top_and_a_moved_one_on_its_row() {
    let selected = |app: &App| app.mcp_servers.as_ref().unwrap().selected().unwrap().title.clone();
    let mut app = english();
    arrives(&mut app, "accounts", accounts(&[("Main", "Signed in")]));
    arrives(&mut app, "machine", general());
    assert_eq!(selected(&app), "Merge method");
    let mut app = english();
    arrives(&mut app, "accounts", accounts(&[("Main", "Signed in")]));
    press(&mut app, KeyCode::Char('j'));
    let row = selected(&app);
    arrives(&mut app, "machine", general());
    assert_eq!(selected(&app), row);
}

// spec: settings-screen/accounts/failed-read-says-so [unit]
#[test]
fn a_failed_read_is_said_on_its_part_with_a_way_to_retry() {
    use crate::i18n::Lang::{En, Es};
    let cases = [
        (En, "accounts", "# Accounts", FAILED, "Retry"),
        (Es, "accounts", "# Cuentas", "No se pueden leer las cuentas: connection refused", "Reintentar"),
        (En, "machine", "# General", "Can't read the general settings: connection refused", "Retry"),
        (Es, "machine", "# General", "No se pueden leer los ajustes generales: connection refused", "Reintentar"),
    ];
    for (lang, failing, heading, message, action) in cases {
        let mut app = opened(lang);
        match failing {
            "accounts" => arrives(&mut app, "machine", general()),
            _ => arrives(&mut app, "accounts", accounts(&[("Main", "Signed in")])),
        }
        fails(&mut app, failing);
        let said = said(&app);
        let at = said.iter().position(|line| line == heading).unwrap();
        assert_eq!(said[at + 1..at + 3], [message.to_owned(), format!("- {action}")], "{said:?}");
        let kept = if failing == "accounts" { "- Merge method [Set]" } else { "- Main [Signed in]" };
        assert!(said.iter().any(|line| line == kept), "{said:?}");
    }
}

// spec: settings-screen/accounts/retried-on-an-event [unit]
#[test]
fn a_push_a_reconnection_and_retry_each_read_a_failed_part_once() {
    let events: [(&str, fn(&mut App)); 3] = [
        ("a pushed change", |app| feed(app, Some("changed"))),
        ("the connection back", |app| {
            app.on_msg(Msg::Offline);
            feed(app, None);
        }),
        ("Retry", choose_retry),
    ];
    for (event, happens) in events {
        let mut app = failed_accounts();
        let before = asked(&app);
        happens(&mut app);
        assert_eq!(asked(&app), before + 1, "{event}");
        assert!(has(&app, TRYING), "{event}: {:?}", said(&app));
        assert!(!has(&app, "- Retry"), "{event}");
        arrives(&mut app, "accounts", accounts(&[("Main", "Signed in")]));
        assert!(has(&app, "- Main [Signed in]") && !has(&app, TRYING) && !has(&app, FAILED), "{event}");
    }
}

// spec: settings-screen/accounts/opening-again-reads-again [unit]
#[test]
fn opening_settings_again_reads_again() {
    let mut app = failed_accounts();
    press(&mut app, KeyCode::Esc);
    assert!(app.mcp_servers.is_none());
    let before = asked(&app);
    press(&mut app, KeyCode::Char(','));
    assert_eq!(asked(&app), before + 3, "the MCP servers, the general settings and the accounts, once each");
    assert_eq!(said(&app), ["# General", "Loading…", "# Accounts", "Loading…"]);
}

// spec: settings-screen/accounts/nothing-without-an-event [unit]
#[test]
fn without_an_event_nothing_is_asked_again() {
    let mut app = failed_accounts();
    let before = asked(&app);
    let start = alondra_core::now_millis();
    for second in (0..3_600).step_by(20) {
        feed(&mut app, None);
        app.tick_answers(start + second * 1_000);
        drawn(&mut app);
    }
    assert_eq!(asked(&app), before);
    assert!(has(&app, FAILED) && !has(&app, TRYING));
    press(&mut app, KeyCode::Esc);
    let before = asked(&app);
    feed(&mut app, Some("changed"));
    assert_eq!(asked(&app), before);
}

// spec: settings-screen/accounts/one-read-at-a-time [unit]
#[test]
fn events_during_a_read_add_no_second_one() {
    let mut app = failed_accounts();
    feed(&mut app, Some("one"));
    let reading = asked(&app);
    feed(&mut app, Some("two"));
    app.on_msg(Msg::Offline);
    feed(&mut app, None);
    assert_eq!(asked(&app), reading);
    fails(&mut app, "accounts");
    assert!(has(&app, FAILED) && !has(&app, TRYING));
    feed(&mut app, Some("three"));
    assert_eq!(asked(&app), reading + 1);
}

// spec: settings-screen/accounts/last-rows-are-kept [unit]
#[test]
fn a_failed_read_keeps_the_rows_already_shown() {
    let mut app = english();
    arrives(&mut app, "accounts", accounts(&[("Main", "Signed in")]));
    fails(&mut app, Part::Accounts.key());
    assert!(has(&app, "- Main [Signed in]") && has(&app, FAILED), "{:?}", said(&app));
}

fn quiet(app: &mut App, line: &str) {
    app.view_status.as_mut().expect("the home view brought the status").programs =
        Some(alondra_view_model::Notice { text: line.into(), tone: alondra_view_model::Tone::Info, action: None });
}

// spec: program-updates/versions/one-quiet-line [unit]
#[test]
fn the_header_says_one_quiet_line_and_an_alondra_release_takes_it() {
    for (lang, line) in [(crate::i18n::Lang::En, "Codex 0.180.0 available"), (crate::i18n::Lang::Es, "2 programas por actualizar")] {
        let mut app = on(Screen::Inbox, "home-tui.json");
        crate::i18n::set_for_this_thread(lang);
        quiet(&mut app, line);
        assert!(drawn(&mut app).contains(line));
        let release = json!({"update": {"current": "0.3.0", "latest": "0.4.0", "available": true}});
        app.on_msg(Msg::Daemon(Some(Box::new(serde_json::from_value(release).unwrap()))));
        let header = drawn(&mut app);
        assert!(header.contains("↑ 0.4.0 · alondra update") && !header.contains(line), "{header}");
    }
}

fn programs_view() -> ViewDocument {
    codex_row("0.163.0 · 0.180.0 available", Some(alondra_view_model::programs::ProgramAction::Update))
}

fn codex_row(text: &str, action: Option<alondra_view_model::programs::ProgramAction>) -> ViewDocument {
    use alondra_view_model::programs::{ProgramRow, ProgramsSnapshot};
    let read = alondra_domain_model::ReadSnapshot::build(std::sync::Arc::new(alondra_domain_model::DomainState::new("epoch")));
    let live = alondra_view_model::LiveSnapshot {
        programs: Some(ProgramsSnapshot {
            programs: vec![ProgramRow {
                program: alondra_core::program_updates::Program::Codex,
                text: text.into(),
                notes: vec![],
                action,
                versions: None,
                finished_minutes_ago: None,
            }],
            ..Default::default()
        }),
        ..Default::default()
    };
    let view = alondra_views::build("programs", alondra_views::RenderContext {
        domain: read.state(), index: read.index(), live: &live, client: alondra_view_model::Client::Tui, lang: alondra_view_model::Lang::En,
        transport: alondra_view_model::Transport::Loopback, cursor: "", rendered_at: "",
    }).unwrap();
    serde_json::from_value(serde_json::to_value(view).unwrap()).unwrap()
}

#[test]
fn a_program_row_names_its_button_without_being_selected() {
    let mut app = english();
    let screen = app.mcp_servers.as_mut().unwrap();
    screen.sel = screen.rows().iter().position(|row| row.id == "programs").expect("Settings leads to Programs");
    press(&mut app, KeyCode::Enter);
    arrives(&mut app, "programs", programs_view());
    press(&mut app, KeyCode::Char('j'));
    let shown = drawn(&mut app);
    assert!(!shown.contains("1 Update") && shown.lines().any(|line| line.trim_matches(|c: char| !c.is_alphanumeric()) == "Update"), "{shown}");
}

// spec: settings-screen/programs/only-the-row-tells-it [unit]
#[test]
fn an_accepted_update_leaves_no_notice_outside_the_row() {
    let mut app = english();
    let screen = app.mcp_servers.as_mut().unwrap();
    screen.sel = screen.rows().iter().position(|row| row.id == "programs").expect("Settings leads to Programs");
    press(&mut app, KeyCode::Enter);
    arrives(&mut app, "programs", programs_view());
    press(&mut app, KeyCode::Char('1'));
    let request = app.posted.borrow().last().unwrap().1.clone();
    let accepted = view_action_result(json!({"outcome": "applied", "message": "Updating"})).unwrap();
    app.on_msg(Msg::ViewAction { request, result: Ok(accepted) });
    assert!(app.flash.is_none(), "{}", drawn(&mut app));
}

// spec: settings-screen/programs/instant-answer [unit]
#[test]
fn pressing_update_changes_the_row_at_once_and_a_refusal_puts_it_back() {
    use alondra_view_model::programs::ProgramAction;
    for (button, said, action) in [
        ("Update", "0.163.0 · 0.180.0 available", ProgramAction::Update),
        ("Retry", "0.163.0 · Not updated: No space", ProgramAction::Retry),
    ] {
        let mut app = english();
        let screen = app.mcp_servers.as_mut().unwrap();
        screen.sel = screen.rows().iter().position(|row| row.id == "programs").expect("Settings leads to Programs");
        press(&mut app, KeyCode::Enter);
        arrives(&mut app, "programs", codex_row(said, Some(action)));
        let offers = |shown: &str| shown.lines().any(|line| line.trim_matches(|c: char| !c.is_alphabetic()) == button);
        assert!(offers(&drawn(&mut app)), "{}", drawn(&mut app));
        press(&mut app, KeyCode::Char('1'));
        let pressed = drawn(&mut app);
        assert!(pressed.contains("Preparing the update…") && !pressed.contains(said) && !offers(&pressed), "{pressed}");
        let sent = app.posted.borrow().len();
        press(&mut app, KeyCode::Char('1'));
        assert_eq!(app.posted.borrow().len(), sent, "it cannot be pressed again");

        let request = app.posted.borrow().last().unwrap().1.clone();
        let refused = view_action_result(json!({"outcome": "rejected", "message": "This action is no longer available"})).unwrap();
        app.on_msg(Msg::ViewAction { request, result: Ok(refused) });
        let back = drawn(&mut app);
        assert!(back.contains(said) && offers(&back) && !back.contains("Preparing the update…"), "{back}");
        assert_eq!(app.flash.as_ref().unwrap().text, "This action is no longer available");
    }
}

// spec: settings-screen/programs/reading-that-fails [unit]
#[test]
fn a_reading_that_failed_is_made_again_without_a_press() {
    use crate::tui::views_tests::{CardRead, daemon_at};
    for leaves in [false, true] {
        let mut app = english();
        let screen = app.mcp_servers.as_mut().unwrap();
        screen.sel = screen.rows().iter().position(|row| row.id == "programs").expect("Settings leads to Programs");
        press(&mut app, KeyCode::Enter);
        arrives(&mut app, "programs", programs_view());
        press(&mut app, KeyCode::Char('1'));
        let request = app.posted.borrow().last().unwrap().1.clone();
        let accepted = view_action_result(json!({"outcome": "applied", "message": "Updating"})).unwrap();
        app.on_msg(Msg::ViewAction { request, result: Ok(accepted) });
        fails(&mut app, "programs");
        assert!(drawn(&mut app).contains("Preparing the update…"));

        let mut newest = codex_row("0.180.0 · up to date", None);
        newest.version = "v-after".into();
        if leaves {
            press(&mut app, KeyCode::Esc);
            let asked = app.spawned.borrow().len();
            press(&mut app, KeyCode::Enter);
            assert!(app.spawned.borrow().len() > asked, "opening it reads it again");
            arrives(&mut app, "programs", newest);
        } else {
            // A change the daemon announces, and the feed it starts over once the connection is back.
            app.sync_open_views();
            let home = serde_json::from_value(crate::tui::parity::view_fixture("home-tui.json")).unwrap();
            let (client, server) = daemon_at(home, newest, CardRead::Served, 1);
            let (tx, rx) = std::sync::mpsc::sync_channel(8);
            crate::tui::view_feed::poll(&tx, &app.open_views, &app.view_tickets, &Default::default(), client, &mut None);
            assert_eq!(server.join().unwrap(), ["programs"]);
            drop(tx);
            for msg in rx {
                app.on_msg(msg);
            }
        }
        let shown = drawn(&mut app);
        assert!(shown.contains("0.180.0 · up to date") && !shown.contains("Preparing the update…"), "{shown}");
    }
}
