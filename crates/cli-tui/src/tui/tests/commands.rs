//! The command line in the terminal, the suite of the component `tui-commands`.
use super::screens::{app_on, build, rendered};
use super::*;
use alondra_domain_model::DomainState;
use alondra_views::LiveSnapshot;
use crate::i18n::Lang;

fn tui(lang: Lang) -> App {
    let domain = DomainState::new("commands");
    let mut app = app_on(Screen::Inbox, build(&domain, &LiveSnapshot::default(), "tasks"));
    crate::i18n::set_for_this_thread(lang);
    app.screen = Screen::Inbox;
    app
}

fn press(app: &mut App, code: KeyCode) {
    app.on_key(KeyEvent::new(code, KeyModifiers::NONE));
}

/// Types `:name` and presses Enter.
fn command(app: &mut App, name: &str) {
    for c in std::iter::once(':').chain(name.chars()) {
        press(app, KeyCode::Char(c));
    }
    press(app, KeyCode::Enter);
}

fn shows(app: &App, screen: &str) -> bool {
    match screen {
        "Bandeja" | "Inbox" => app.screen == Screen::Inbox,
        "Tareas" | "Tasks" => app.screen == Screen::Tasks,
        "Ajustes" => app.mcp_servers.is_some(),
        "Métricas" => app.metrics.is_some(),
        "Informe" => app.composer.as_ref().is_some_and(|composer| matches!(composer.target, Target::ReportDescription { .. })),
        other => panic!("no screen {other}"),
    }
}

// spec: tui-commands/names/both-names-open-the-screen [unit]
#[test]
fn the_spanish_and_the_english_name_open_the_same_screen() {
    for (lang, name, screen) in [
        (Lang::Es, "bandeja", "Bandeja"),
        (Lang::Es, "tareas", "Tareas"),
        (Lang::Es, "ajustes", "Ajustes"),
        (Lang::Es, "métricas", "Métricas"),
        (Lang::Es, "informe", "Informe"),
        (Lang::Es, "inbox", "Bandeja"),
        (Lang::Es, "tasks", "Tareas"),
        (Lang::En, "inbox", "Inbox"),
        (Lang::En, "tareas", "Tasks"),
    ] {
        let mut app = tui(lang);
        if matches!(screen, "Bandeja" | "Inbox") {
            app.screen = Screen::Tasks;
        }
        command(&mut app, name);
        assert!(shows(&app, screen), ":{name} in {lang:?}");
        assert!(app.flash.as_ref().is_none_or(|flash| flash.kind != FlashKind::Error), ":{name} was refused");
    }
}

// spec: tui-commands/names/help-in-one-language [unit]
#[test]
fn the_help_lists_the_commands_of_one_language() {
    for (lang, entry) in [
        (Lang::Es, "línea de órdenes: :q :bandeja :tareas :ajustes :métricas :informe :<número>"),
        (Lang::En, "command line: :q :inbox :tasks :settings :metrics :report :<number>"),
    ] {
        let mut app = tui(lang);
        app.help = true;
        let help = rendered(&mut app, 200, 80);
        assert!(help.contains(entry), "{help}");
    }
}

const BOUNDARY: &str = include_str!("../../../../../specs/tui-commands/boundary.toml");

// spec: tui-commands/boundary/depends-on-no-component [unit]
#[test]
fn the_command_line_depends_on_no_other_component() {
    let listed: Vec<&str> = BOUNDARY.lines().filter_map(|line| line.strip_prefix("depends_on")).map(|rest| rest.trim_start().trim_start_matches('=').trim()).collect();
    assert_eq!(listed, ["[]"]);
}
