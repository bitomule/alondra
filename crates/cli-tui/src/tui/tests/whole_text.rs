// implements: tui-task-lists
//! Whether the terminal draws a text whole: every character of it, in order, on one row or wrapped
//! onto the ones below, and nothing that says part of it was left out.
use super::*;
use ratatui::buffer::Buffer;
use ratatui::style::Color;

/// The narrowest and the widest terminal the texts are checked on.
pub(super) const WIDTHS: [u16; 2] = [80, 160];

const EDGES: &str = "│┃▌╭╮╰╯─┌┐└┘├┤┬┴┼━";
const IMAGE_CELL: char = '\u{10EEEE}';

pub(super) struct Drawn {
    rows: Vec<Vec<char>>,
    colours: Vec<Vec<Color>>,
}

impl Drawn {
    /// A wide glyph's second cell is not a space of its own, and the cells of an image hold no text.
    pub(super) fn of(buffer: &Buffer) -> Self {
        let row = |y: u16| {
            let (mut row, mut x) = (vec![], 0);
            while x < buffer.area.width {
                let cell = &buffer[(x, y)];
                let symbol = if cell.symbol().contains(IMAGE_CELL) { " " } else { cell.symbol() };
                row.extend(symbol.chars().map(|c| (c, cell.fg)));
                x += md::str_width(symbol).clamp(1, 2) as u16;
            }
            row.into_iter().unzip()
        };
        let (rows, colours) = (0..buffer.area.height).map(row).unzip();
        Self { rows, colours }
    }

    pub(super) fn screen(app: &mut App, width: u16, height: u16) -> Self {
        let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(width, height)).unwrap();
        terminal.draw(|frame| draw::draw(frame, app)).unwrap();
        Self::of(terminal.backend().buffer())
    }

    pub(super) fn text(&self) -> String {
        self.rows.iter().map(|row| row.iter().collect::<String>().trim_end().to_owned() + "\n").collect()
    }

    pub(super) fn row(&self, y: usize) -> String {
        self.rows[y].iter().collect()
    }

    /// The colours `text` is drawn in on the row `y`.
    pub(super) fn colours_of(&self, y: usize, text: &str) -> Vec<Color> {
        let text = said(text);
        let at = (0..self.rows[y].len()).find(|&x| common(&self.rows[y][x..], &text) == text.len()).unwrap_or_else(|| panic!("no «{}» in «{}»", text.iter().collect::<String>(), self.row(y)));
        let mut colours = self.colours[y][at..at + text.len()].to_vec();
        colours.dedup();
        colours
    }

    /// The rows where `text` starts and is whole. Case makes no difference: headings are in capitals.
    pub(super) fn rows_of(&self, text: &str) -> Vec<usize> {
        let text = said(text);
        assert!(!text.is_empty(), "an empty text is always whole");
        (0..self.rows.len()).filter(|&y| self.whole_from(y, &text)).collect()
    }

    pub(super) fn holds(&self, text: &str) -> bool {
        !self.rows_of(text).is_empty()
    }

    /// Where `text` starts the first time it is drawn whole.
    pub(super) fn row_of(&self, text: &str) -> usize {
        self.rows_of(text).first().copied().unwrap_or_else(|| panic!("«{text}» is not whole:\n{}", self.text()))
    }

    fn whole_from(&self, y: usize, text: &[char]) -> bool {
        let Some(row) = self.rows.get(y) else { return false };
        (0..row.len()).filter(|&x| row[x] != ' ' && (x == 0 || !row[x - 1].is_alphanumeric())).any(|x| {
            let read = common(&row[x..], text);
            let (after, rest) = (row.get(x + read), &text[read..]);
            if rest.is_empty() {
                return after.is_none_or(|c| !c.is_alphanumeric() && *c != '…');
            }
            let ended = row[x + read..].iter().take(2).all(|c| *c == ' ' || EDGES.contains(*c));
            let rest = if rest[0] == ' ' { &rest[1..] } else { rest };
            read > 0 && ended && self.whole_from(y + 1, rest)
        })
    }

    /// Fails naming every text of `texts` that is cut or missing.
    pub(super) fn assert_whole<T: AsRef<str>>(&self, moment: &str, texts: impl IntoIterator<Item = T>) {
        let cut: Vec<String> = texts.into_iter().filter(|text| !self.holds(text.as_ref())).map(|text| format!("«{}»", text.as_ref())).collect();
        assert!(cut.is_empty(), "{moment} at {} columns does not draw whole {}\n{}", self.rows.first().map_or(0, Vec::len), cut.join(", "), self.text());
    }

    pub(super) fn assert_order<T: AsRef<str>>(&self, moment: &str, texts: &[T]) {
        let mut from = 0;
        for text in texts {
            let text = text.as_ref();
            from = self.rows_of(text).into_iter().find(|row| *row >= from).unwrap_or_else(|| panic!("{moment}: «{text}» is not whole after row {from}:\n{}", self.text()));
        }
    }
}

fn common(row: &[char], text: &[char]) -> usize {
    row.iter().zip(text).take_while(|(drawn, said)| lower(**drawn) == **said).count()
}

fn lower(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

fn said(text: &str) -> Vec<char> {
    text.split_whitespace().collect::<Vec<_>>().join(" ").chars().map(lower).collect()
}

/// The texts a reader sees of some Markdown: one per paragraph, heading, list item and table cell,
/// without its signs and without its diagrams.
pub(super) fn paragraphs(markdown: &str) -> Vec<String> {
    let (mut out, mut code) = (vec![], false);
    for line in markdown.lines().map(str::trim) {
        if line.starts_with("```") {
            code = !code;
        } else if code || line.is_empty() {
            continue;
        } else if line.starts_with('|') {
            out.extend(line.split('|').map(str::trim).filter(|cell| cell.chars().any(|c| !"-: ".contains(c))).map(plain));
        } else {
            let item = line.trim_start_matches('#').trim_start_matches("- [ ]").trim_start_matches("- ").trim();
            out.push(plain(item));
        }
    }
    out
}

fn plain(text: &str) -> String {
    text.replace("**", "").replace('`', "").trim_matches('*').to_owned()
}

/// Every string a view holds under one of `names`, in the order it holds them.
pub(super) fn held(value: &serde_json::Value, names: &[&str]) -> Vec<String> {
    let mut out = vec![];
    match value {
        serde_json::Value::Object(map) => for (name, value) in map {
            match value {
                serde_json::Value::String(text) if names.contains(&name.as_str()) && !text.trim().is_empty() => out.push(text.clone()),
                value => out.extend(held(value, names)),
            }
        },
        serde_json::Value::Array(items) => out.extend(items.iter().flat_map(|item| held(item, names))),
        _ => {}
    }
    out
}

/// Fails when a key hint of the foot is cut, or when the foot holds anything but key hints.
pub(super) fn assert_keys(moment: &str, app: &App, drawn: &Drawn, width: u16) {
    let words = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
    let rows = draw::foot_lines(app, usize::from(width)).len();
    let mut foot = words(&drawn.rows[drawn.rows.len() - rows..].iter().flat_map(|row| row.iter().chain([&' '])).collect::<String>());
    let tail = [("?", tr!("help", "ayuda")), ("F1", tr!("keys", "teclas"))].map(|(key, label)| (key.to_owned(), label.to_owned()));
    let mut whole = 0;
    for (key, label) in draw::footer_keys(app).into_iter().chain(tail) {
        let hint = words(&format!("{key} {label}"));
        if let Some(at) = foot.find(&hint) {
            foot.replace_range(at..at + hint.len(), "");
            whole += 1;
        }
    }
    assert!(whole > 0 && foot.trim().is_empty(), "{moment} at {width} columns cuts a key hint: «{}» is left of the foot\n{}", foot.trim(), drawn.text());
}

fn sheet(rows: &[&str]) -> Drawn {
    let rows: Vec<Vec<char>> = rows.iter().map(|row| row.chars().collect()).collect();
    Drawn { colours: rows.iter().map(|row| vec![Color::Reset; row.len()]).collect(), rows }
}

#[test]
fn a_text_is_whole_on_one_row_or_wrapped_inside_its_pane() {
    let drawn = sheet(&["│ LIST │ Refund part of an │", "│ row  │ order today       │", "│      │ specs/billing/par │", "│      │ tial.feature      │"]);
    for text in ["List", "Refund part of an order today", "specs/billing/partial.feature", "row"] {
        assert!(drawn.holds(text), "{text}");
    }
}

#[test]
#[should_panic(expected = "the card at 29 columns does not draw whole «Refund part of an order today», «Ask»")]
fn a_cut_text_is_named() {
    sheet(&["│ LIST │ Refund part of an o│", "│ row  │ Asking      Whole  │"]).assert_whole("the card", ["Refund part of an order today", "Ask", "Whole"]);
}

#[test]
fn a_text_cut_at_any_point_is_not_whole() {
    for cut in ["Refund part of an o…", "Refund part of an…", "Refund part of an ", "Refund part of an o", "…part of an order", "Refund part of an order…"] {
        assert!(!sheet(&[cut, "another line"]).holds("Refund part of an order"), "{cut}");
    }
}
