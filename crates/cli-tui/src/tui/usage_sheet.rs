// implements: account-usage
//! The usage readout in the terminal: its mark in the header and the screen `u` opens
//! (`specs/account-usage/`).

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Clear, Paragraph, Wrap};

use super::draw::{BAR_CELLS, more_hint, panel};
use super::palette::{DIM, TEXT};
use super::{App, View};
use alondra_view_model::{Gauge, GaugePart, Level};

pub(super) const USAGE: &str = "usage";

/// A reading with no state to colour is grey, whatever its level says.
fn usage_color(level: Level, neutral: bool) -> Color {
    if neutral {
        return DIM;
    }
    match level {
        Level::Calm => Color::Green,
        Level::Warm => Color::Yellow,
        Level::Hot => Color::LightRed,
    }
}

/// `● Claude: over pace`: the colour and the word of the most serious thing among the accounts.
pub(super) fn usage_badge(gauge: &Gauge) -> Vec<Span<'static>> {
    let hot = gauge.level == Level::Hot;
    vec![
        Span::styled("● ", Style::new().fg(usage_color(gauge.level, gauge.neutral))),
        Span::styled(format!("{}: ", gauge.label), Style::new().fg(TEXT)),
        Span::styled(gauge.text.clone(), if hot { Style::new().fg(Color::LightRed).add_modifier(Modifier::BOLD) } else { Style::new().fg(TEXT) }),
    ]
}

/// What is left of the week in the part's colour; with no figure, an empty grey bar.
fn bar(part: &GaugePart) -> [Span<'static>; 2] {
    let filled = if part.unmeasured { 0 } else { (part.value.clamp(0.0, 1.0) * BAR_CELLS as f64).round() as usize };
    [
        Span::styled("▰".repeat(filled), Style::new().fg(usage_color(part.level, part.neutral))),
        Span::styled("▱".repeat(BAR_CELLS - filled), Style::new().fg(DIM)),
    ]
}

fn legend() -> [Line<'static>; 2] {
    let key = |color: Color, text: &'static str| [Span::styled("● ", Style::new().fg(color)), Span::styled(text, Style::new().fg(DIM))];
    [
        Line::from_iter([
            key(Color::Green, tr!("with room   ", "con margen   ")),
            key(Color::Yellow, tr!("over pace, running low or an account stopped", "por encima del ritmo, queda poco o una cuenta parada")),
        ].into_iter().flatten()),
        Line::from_iter([
            key(Color::LightRed, tr!("no room: new work waits   ", "sin margen: el trabajo nuevo espera   ")),
            key(DIM, tr!("no data", "sin dato")),
        ].into_iter().flatten()),
    ]
}

pub(super) fn usage_sheet_lines(gauge: &Gauge) -> Vec<Line<'static>> {
    let mut lines = vec![Line::from(usage_badge(gauge))];
    if let Some(detail) = &gauge.detail {
        lines.push(Line::from(detail.clone()).fg(TEXT));
    }
    let mut group: Option<&str> = None;
    for part in &gauge.parts {
        if part.group.as_deref() != group {
            group = part.group.as_deref();
            lines.push(Line::default());
            lines.push(Line::from(group.unwrap_or_default().to_owned()).bold());
        }
        let [filled, empty] = bar(part);
        lines.push(Line::from(vec![
            Span::styled("  ● ", Style::new().fg(usage_color(part.level, part.neutral))),
            Span::styled(format!("{}  ", part.label), Style::new().bold()),
            filled,
            empty,
            Span::styled(format!(" {}", part.text), Style::new().fg(TEXT)),
        ]));
        let said = if part.lines.is_empty() { part.detail.iter().cloned().collect() } else { part.lines.clone() };
        lines.extend(said.into_iter().map(|line| Line::from(format!("    {line}")).fg(DIM)));
    }
    lines.push(Line::default());
    lines.extend(legend());
    lines
}

pub(super) fn draw_usage_sheet(f: &mut Frame, app: &mut App) {
    let Some(gauge) = app.view_status.as_ref().and_then(|status| status.gauges.iter().find(|gauge| gauge.id == USAGE)) else {
        app.usage_sheet = false;
        return;
    };
    let lines = usage_sheet_lines(gauge);
    let area = f.area();
    let w = 96.min(area.width.saturating_sub(2));
    let inner = usize::from(w.saturating_sub(2)).max(1);
    let total: usize = lines.iter().map(|line| line.width().div_ceil(inner).max(1)).sum();
    let h = (total as u16 + 2).min(area.height.saturating_sub(2));
    let r = Rect { x: area.x + (area.width - w) / 2, y: area.y + (area.height - h) / 2, width: w, height: h };
    let view_h = h.saturating_sub(2) as usize;
    app.usage_view = View { h: view_h, total, shown: true };
    app.usage_scroll = app.usage_scroll.min(total.saturating_sub(view_h));
    let mut block = panel(Line::from(tr!(" Usage · any key closes ", " Uso · cualquier tecla cierra ").bold()), true);
    if let Some(hint) = more_hint(app.usage_scroll, view_h, lines.len()) {
        block = block.title_bottom(hint);
    }
    f.render_widget(Clear, r);
    f.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }).scroll((app.usage_scroll as u16, 0)).block(block), r);
}

#[cfg(test)]
#[path = "usage_sheet_tests.rs"]
mod tests;
