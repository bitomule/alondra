use ratatui::style::{Color, Modifier, Style};
use ratatui::text::Span;

/// Yellow marks keys and glyphs, never a line of text.
pub(super) const ACCENT: Color = Color::Yellow;
pub(super) const DIM: Color = Color::DarkGray;
/// Content text takes the terminal's own foreground, so it reads on a light and on a dark background.
pub(super) const TEXT: Color = Color::Reset;

/// The one mark of the selected row on every screen: a bar one column wide.
pub(super) fn selection_bar(selected: bool) -> Span<'static> {
    Span::styled(if selected { "▌" } else { " " }, Style::new().fg(ACCENT))
}

/// A title of text: bold, in the terminal's own colour.
pub(super) fn title_text() -> Style {
    Style::new().fg(TEXT).add_modifier(Modifier::BOLD)
}

/// The one heading of a section on every screen: its name in capitals, dim, and how many it holds.
pub(super) fn section_label(title: &str, count: Option<u32>) -> Vec<Span<'static>> {
    let label = match count {
        Some(count) => format!("{} {count}", title.trim().to_uppercase()),
        None => title.trim().to_uppercase(),
    };
    vec![Span::styled(label, Style::new().fg(DIM))]
}
