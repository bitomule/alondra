// implements: tui-help-gauges
//! The Mac's bars in the help: the header draws them only in a wide terminal, sometimes without
//! their names, so the help shows each with its name, its bar, what it reads now and what it
//! measures.

use alondra_view_model::Gauge;
use ratatui::style::{Style, Stylize};
use ratatui::text::{Line, Span};

use super::draw::gauge_bar;
use super::palette::{ACCENT, DIM, TEXT};
use super::usage_sheet::USAGE;

const NAME_WIDTH: usize = 16;

/// What the bar `id` measures; none for one this TUI does not know, which shows its reading alone.
fn meaning(id: &str) -> Option<&'static str> {
    match id {
        "memory" => Some(tr!("the Mac's memory in use", "memoria del Mac en uso")),
        "cpu" => Some(tr!(
            "the Mac's CPU in use; red when the load is too high to trust the readings",
            "CPU del Mac en uso; en rojo si la carga es tan alta que las lecturas no son fiables"
        )),
        "disk" => Some(tr!(
            "free space on the Mac's disk, or on a full disk builds write to; red when nearly full",
            "espacio libre en el disco del Mac, o en uno de compilación lleno; en rojo si casi lo está"
        )),
        _ => None,
    }
}

/// The section of the Mac's bars, no line wider than `width`; empty without any bar.
pub(super) fn lines(gauges: &[Gauge], width: usize) -> Vec<Line<'static>> {
    let mac: Vec<&Gauge> = gauges.iter().filter(|gauge| gauge.id != USAGE).collect();
    if mac.is_empty() {
        return vec![];
    }
    let wrapped = |text: String, style: Style, indent: usize| {
        let lead = vec![Span::raw(" ".repeat(indent))];
        super::md::wrap(vec![Span::styled(text, style)], width.saturating_sub(indent), lead.clone(), lead)
    };
    let under = NAME_WIDTH + 2;
    let mut lines = wrapped(
        tr!("The Mac now (the header shows these bars when the terminal is wide enough)",
            "El Mac ahora (la cabecera muestra estas barras si el terminal es ancho)").to_owned(),
        Style::new().fg(ACCENT).bold(),
        1,
    );
    for gauge in mac {
        let mut reading = vec![Span::raw("  "), Span::styled(format!("{:<NAME_WIDTH$}", gauge.label), Style::new().bold())];
        reading.extend(gauge_bar(gauge));
        lines.push(Line::from(reading));
        if let Some(meaning) = meaning(&gauge.id) {
            lines.extend(wrapped(meaning.to_owned(), Style::new().fg(TEXT), under));
        }
        let parts = gauge.parts.iter().map(|part| {
            let detail = part.detail.as_deref().map(|detail| format!(" · {detail}")).unwrap_or_default();
            format!("{}: {}{detail}", part.label, part.text)
        });
        for said in gauge.detail.iter().cloned().chain(parts) {
            lines.extend(wrapped(said, Style::new().fg(DIM), under));
        }
    }
    lines.push(Line::default());
    lines
}
