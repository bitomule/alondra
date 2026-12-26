// implements: task-specs-screen
//! The colours of a spec file as the editor draws it, one per character, so the text on screen is
//! the text of the file. The colours are the terminal's named ones, which follow its theme.
use ratatui::style::{Color, Modifier, Style};

pub(super) const TAG: Color = Color::Magenta;
pub(super) const KEYWORD: Color = Color::Blue;
pub(super) const KEY: Color = Color::Cyan;
pub(super) const TABLE: Color = Color::LightBlue;
pub(super) const QUOTE: Color = Color::Green;
pub(super) const REFERENCE: Color = Color::LightRed;
pub(super) const COMMENT: Color = Color::DarkGray;

const HEADERS: [&str; 8] = ["Feature:", "Rule:", "Scenario Outline:", "Scenario Template:", "Scenario:", "Examples:", "Example:", "Background:"];
const KEYS: [&str; 8] = ["Rests on:", "Applies to:", "Criteria:", "Crosses:", "Assets:", "Evidence:", "When:", "Then:"];
const STEPS: [&str; 6] = ["Given ", "When ", "Then ", "And ", "But ", "* "];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Kind {
    Feature,
    Toml,
    Decision,
}

impl Kind {
    pub(super) fn of(path: &str) -> Self {
        if path.ends_with(".feature") {
            Kind::Feature
        } else if path.ends_with(".toml") {
            Kind::Toml
        } else {
            Kind::Decision
        }
    }
}

/// What the lines above leave open: a doc string of a step, or the header of a decision.
#[derive(Clone, Copy, Default)]
pub(super) struct Open {
    quoted: bool,
    header: bool,
    seen: usize,
}

fn paint(styles: &mut [Style], from: usize, to: usize, style: Style) {
    for at in styles.iter_mut().take(to).skip(from) {
        *at = style;
    }
}

fn chars(text: &str) -> usize {
    text.chars().count()
}

/// Paints every stretch from `open` to `close`, both included.
fn between(line: &str, styles: &mut [Style], open: &str, close: &str, style: Style) {
    let mut at = 0;
    while let Some(start) = line[at..].find(open).map(|found| at + found) {
        let inside = start + open.len();
        let Some(end) = line[inside..].find(close).map(|found| inside + found + close.len()) else { return };
        paint(styles, chars(&line[..start]), chars(&line[..end]), style);
        at = end;
    }
}

pub(super) fn line_styles(kind: Kind, line: &str, open: &mut Open) -> Vec<Style> {
    let mut styles = vec![Style::new(); chars(line)];
    let trimmed = line.trim_start();
    let indent = chars(line) - chars(trimmed);
    let all = styles.len();
    let color = |color: Color| Style::new().fg(color);
    let keyword = color(KEYWORD).add_modifier(Modifier::BOLD);
    match kind {
        Kind::Feature => {
            if open.quoted || trimmed.starts_with("\"\"\"") {
                paint(&mut styles, 0, all, color(QUOTE));
                if trimmed.starts_with("\"\"\"") {
                    open.quoted = !open.quoted;
                }
            } else if trimmed.starts_with('#') {
                paint(&mut styles, 0, all, color(COMMENT));
            } else if trimmed.starts_with('@') {
                paint(&mut styles, indent, all, color(TAG));
            } else if trimmed.starts_with('|') {
                paint(&mut styles, indent, all, color(TABLE));
            } else {
                if let Some(word) = HEADERS.iter().find(|word| trimmed.starts_with(**word)) {
                    paint(&mut styles, indent, indent + chars(word), keyword);
                } else if let Some(word) = KEYS.iter().find(|word| trimmed.starts_with(**word)) {
                    paint(&mut styles, indent, indent + chars(word), color(KEY));
                } else if let Some(word) = STEPS.iter().find(|word| trimmed.starts_with(**word)) {
                    paint(&mut styles, indent, indent + chars(word.trim_end()), keyword);
                }
                between(line, &mut styles, "\"", "\"", color(QUOTE));
                between(line, &mut styles, "[[", "]]", color(REFERENCE));
            }
        }
        Kind::Toml => {
            let mut quote = None;
            let mut comment = None;
            for (at, c) in line.chars().enumerate() {
                match quote {
                    Some(open) if c == open => {
                        styles[at] = color(QUOTE);
                        quote = None;
                    }
                    Some(_) => styles[at] = color(QUOTE),
                    None if c == '"' || c == '\'' => {
                        styles[at] = color(QUOTE);
                        quote = Some(c);
                    }
                    None if c == '#' => {
                        comment = Some(at);
                        break;
                    }
                    None => {}
                }
            }
            let end = comment.unwrap_or(all);
            if trimmed.starts_with('[') {
                paint(&mut styles, indent, end, color(TAG).add_modifier(Modifier::BOLD));
            } else if !trimmed.starts_with(['#', '"']) && let Some((name, _)) = trimmed.split_once('=') {
                paint(&mut styles, indent, indent + chars(name.trim_end()), color(KEY));
            }
            if let Some(at) = comment {
                paint(&mut styles, at, all, color(COMMENT));
            }
        }
        Kind::Decision => {
            let delimiter = line.trim_end() == "---" && (open.seen == 0 || open.header);
            if delimiter {
                paint(&mut styles, 0, all, color(TAG).add_modifier(Modifier::BOLD));
                open.header = !open.header;
            } else if open.header {
                paint(&mut styles, 0, all, color(TAG));
                if let Some((name, _)) = trimmed.split_once(':') {
                    paint(&mut styles, indent, indent + chars(name) + 1, color(KEY));
                }
            } else if trimmed.starts_with('#') {
                paint(&mut styles, indent, all, keyword);
            }
        }
    }
    open.seen += 1;
    styles
}
