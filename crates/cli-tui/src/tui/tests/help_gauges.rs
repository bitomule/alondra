//! The help shows each of the Mac's bars with its name, its reading and what it measures.

use alondra_view_model::{Gauge, Level};

use super::keyhints::on;
use super::*;

fn gauge(id: &str, label: &str, value: f64, text: &str) -> Gauge {
    Gauge { id: id.into(), label: label.into(), value, text: text.into(), detail: None, level: Level::Calm, parts: vec![], neutral: false }
}

fn mac() -> Vec<Gauge> {
    vec![gauge("memory", "RAM", 0.75, "75%"), gauge("cpu", "CPU", 0.50, "50%"), gauge("disk", "Disk", 1.0, "23 GB free")]
}

fn with_gauges(gauges: Vec<Gauge>, lang: crate::i18n::Lang) -> App {
    let mut app = on(Screen::Inbox, "home-tui.json");
    crate::i18n::set_for_this_thread(lang);
    app.view_status.as_mut().unwrap().gauges = gauges;
    app
}

/// The help's lines in a terminal 120 columns wide, with their runs of spaces made one.
fn help(app: &App) -> Vec<String> {
    draw::help_lines(app, 94).iter()
        .map(|line| line.to_string().split_whitespace().collect::<Vec<_>>().join(" "))
        .collect()
}

fn at(lines: &[String], line: &str) -> usize {
    lines.iter().position(|said| said == line).unwrap_or_else(|| panic!("no line «{line}» in {lines:#?}"))
}

// spec: tui-help-gauges/bars/name-bar-and-reading [unit]
#[test]
fn each_bar_of_the_mac_has_its_name_its_bar_and_its_reading() {
    let app = with_gauges(mac(), crate::i18n::Lang::En);
    let lines = help(&app);
    let ram = at(&lines, "RAM ▰▰▰▱ 75%");
    let cpu = at(&lines, "CPU ▰▰▱▱ 50%");
    let disk = at(&lines, "Disk ▰▰▰▰ 23 GB free");
    assert!(ram < cpu && cpu < disk);
    assert!(lines[ram + 1].starts_with("the Mac's memory"));
    assert!(lines[cpu + 1].starts_with("the Mac's CPU"));
    assert!(lines[disk + 1].starts_with("free space"));
    for line in super::help_gauges::lines(&mac(), 94) {
        assert!(line.width() <= 94, "{line}");
    }
    for line in super::help_gauges::lines(&mac(), 40) {
        assert!(line.width() <= 40, "{line}");
    }
}

// spec: tui-help-gauges/bars/says-when-the-header-shows-them [unit]
#[test]
fn the_section_says_the_header_needs_a_wide_terminal() {
    let cases = [
        (crate::i18n::Lang::En, "The Mac now (the header shows these bars when the terminal is wide enough)"),
        (crate::i18n::Lang::Es, "El Mac ahora (la cabecera muestra estas barras si el terminal es ancho)"),
    ];
    for (lang, title) in cases {
        at(&help(&with_gauges(mac(), lang)), title);
    }
}

// spec: tui-help-gauges/bars/follows-the-status [unit]
#[test]
fn the_help_reads_what_the_status_reads_now() {
    let mut app = with_gauges(mac(), crate::i18n::Lang::En);
    app.help = true;
    at(&help(&app), "RAM ▰▰▰▱ 75%");
    app.view_status.as_mut().unwrap().gauges[0] = gauge("memory", "RAM", 0.90, "90%");
    at(&help(&app), "RAM ▰▰▰▰ 90%");
    let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(120, 60)).unwrap();
    terminal.draw(|frame| draw::draw(frame, &mut app)).unwrap();
    let screen: String = terminal.backend().buffer().content().iter().map(|cell| cell.symbol()).collect();
    assert!(screen.contains("▰▰▰▰ 90%"), "{screen}");
}

// spec: tui-help-gauges/bars/no-readings [unit]
#[test]
fn with_no_bar_of_the_mac_there_is_no_section_for_them() {
    let lines = help(&with_gauges(vec![], crate::i18n::Lang::En));
    assert!(at(&lines, "This screen") < at(&lines, "In the header"));
    assert!(at(&lines, "In the header") < at(&lines, "Always"));
    for line in &lines {
        for absent in ["The Mac now", "RAM", "CPU", "Disk"] {
            assert!(!line.contains(absent), "{absent}: {line}");
        }
    }
}

const TUI_HELP_GAUGES_BOUNDARY: &str = include_str!("../../../../../specs/tui-help-gauges/boundary.toml");

// spec: tui-help-gauges/boundary/depends-on-no-component [unit]
#[test]
fn the_helps_bars_depend_on_no_other_component() {
    let listed: Vec<&str> = TUI_HELP_GAUGES_BOUNDARY.lines().filter_map(|line| line.strip_prefix("depends_on")).map(|rest| rest.trim_start().trim_start_matches('=').trim()).collect();
    assert_eq!(listed, ["[]"], "the help's bars");
}
