//! The terminal suite of the component `account-usage`.
use super::*;
use crate::i18n::{self, Lang};

fn part(label: &str, value: f64, unmeasured: bool) -> GaugePart {
    GaugePart { label: label.into(), value, text: "state".into(), detail: None, level: Level::Calm, unmeasured, neutral: unmeasured, group: Some("Claude".into()), lines: vec![] }
}

fn gauge(parts: Vec<GaugePart>) -> Gauge {
    Gauge { id: USAGE.into(), label: "Claude".into(), value: 0.7, text: "with room".into(), detail: None, level: Level::Calm, parts, neutral: false }
}

/// The filled and empty cells of the row of `label`, each with its colour.
fn cells(lines: &[Line<'static>], label: &str) -> (usize, usize, Option<Color>, Option<Color>) {
    let row = lines.iter().find(|line| line.spans.get(1).is_some_and(|span| span.content.trim() == label)).unwrap();
    (row.spans[2].content.chars().count(), row.spans[3].content.chars().count(), row.spans[0].style.fg, row.spans[3].style.fg)
}

// spec: account-usage/account-row/terminal-bar [unit]
#[test]
fn in_the_terminal_a_bar_with_no_figure_is_empty_and_grey() {
    let lines = usage_sheet_lines(&gauge(vec![part("None", 0.0, true), part("Measured", 0.7, false)]));
    assert_eq!(cells(&lines, "None"), (0, BAR_CELLS, Some(DIM), Some(DIM)));
    assert_eq!(BAR_CELLS, 4);
    assert_eq!(cells(&lines, "Measured"), (3, 1, Some(Color::Green), Some(DIM)));
}

// spec: account-usage/account-row/terminal-legend [unit]
#[test]
fn the_terminals_legend_explains_every_colour() {
    for (lang, texts) in [
        (Lang::Es, ["con margen", "por encima del ritmo, queda poco o una cuenta parada", "sin margen: el trabajo nuevo espera", "sin dato"]),
        (Lang::En, ["with room", "over pace, running low or an account stopped", "no room: new work waits", "no data"]),
    ] {
        i18n::set_for_this_thread(lang);
        let lines = usage_sheet_lines(&gauge(vec![]));
        let spans: Vec<_> = lines.iter().flat_map(|line| &line.spans).collect();
        for (text, color) in texts.into_iter().zip([Color::Green, Color::Yellow, Color::LightRed, DIM]) {
            let explained = spans.windows(2).any(|pair| pair[0].content == "● " && pair[0].style.fg == Some(color) && pair[1].content.trim_end() == text);
            assert!(explained, "{text} beside a {color:?} dot: {spans:?}");
        }
        assert!(legend().iter().all(|line| line.width() <= 94), "each line of the legend fits the screen's widest panel");
    }
}

// spec: account-usage/account-row/older-daemon [unit]
#[test]
fn a_reading_that_does_not_mark_missing_figures_is_drawn_as_before() {
    let older: Gauge = serde_json::from_str(r#"{"id":"usage","label":"Claude","value":0.7,"text":"with room","level":"calm","parts":[{"label":"Measured","value":0.7,"text":"with room","level":"calm","group":"Claude"}]}"#).unwrap();
    assert_eq!(cells(&usage_sheet_lines(&older), "Measured"), (3, 1, Some(Color::Green), Some(DIM)));
}

#[test]
fn the_header_mark_of_a_reading_with_no_state_is_grey() {
    let mut unmeasured = gauge(vec![]);
    unmeasured.neutral = true;
    assert_eq!(usage_badge(&unmeasured)[0].style.fg, Some(DIM));
}
