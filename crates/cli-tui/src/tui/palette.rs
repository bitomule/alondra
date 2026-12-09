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
