// implements: tui-copy
//! Selecting text with the mouse. The TUI captures the mouse, so the terminal no longer picks the
//! text: each panel registers the lines it drew, and a drag selects inside the panel where it
//! started, in coordinates of those lines, so the borders, the margin and the panel next to it never
//! come along and the selection survives scrolling.

use std::io::Write;

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::Line;

use super::md::{self, Join};

/// Two clicks on the same cell within this many milliseconds are a double click.
const MULTI_CLICK_MS: i64 = 400;

/// What ends a word when it is double clicked: paths, links and ids stay whole.
const WORD_BREAKS: &[char] = &['[', ']', '{', '}', '<', '>', '(', ')', '\'', '"', '`'];
const WORD_TRAILING: &[char] = &['.', ',', ';', ':', '!', '?'];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Zone {
    Reader,
    Comments,
    Detail,
    List,
    Help,
}

/// A place where the user can select text: the lines it drew and the cells they took.
#[derive(Clone, Debug)]
pub struct Region {
    pub zone: Zone,
    /// The text area, without borders or margin.
    pub rect: Rect,
    pub lines: Vec<Line<'static>>,
    /// The line shown on the first row of `rect`.
    pub top: usize,
    /// The line ranges of its blocks, when it has them.
    pub blocks: Vec<(usize, usize)>,
}

/// A place in a region's lines: the line and the screen column inside it.
pub type Point = (usize, usize);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Selection {
    pub zone: Zone,
    pub anchor: Point,
    pub head: Point,
}

#[derive(Clone, Copy, Debug)]
struct Press {
    zone: Zone,
    anchor: Point,
    count: u8,
    moved: bool,
}

#[derive(Default)]
pub struct Mouse {
    pub regions: Vec<Region>,
    pub selection: Option<Selection>,
    press: Option<Press>,
    clicks: Clicks,
}

/// Counts the clicks that follow each other on the same cell: 1, 2, 3 and back to 1.
#[derive(Default)]
struct Clicks {
    last: Option<((u16, u16), i64)>,
    count: u8,
}

impl Clicks {
    fn press(&mut self, at: (u16, u16), now_ms: i64) -> u8 {
        let again = self.last.is_some_and(|(place, when)| place == at && now_ms - when <= MULTI_CLICK_MS);
        self.count = if again && self.count < 3 { self.count + 1 } else { 1 };
        self.last = Some((at, now_ms));
        self.count
    }
}

/// The side of the region a drag went past, so the panel scrolls that way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    Above,
    Below,
}

impl Region {
    fn contains(&self, x: u16, y: u16) -> bool {
        self.rect.contains(ratatui::layout::Position { x, y })
    }

    /// The point under a cell, held inside the region.
    fn point(&self, x: u16, y: u16) -> Point {
        let row = usize::from(y.saturating_sub(self.rect.y)).min(usize::from(self.rect.height.saturating_sub(1)));
        let line = (self.top + row).min(self.lines.len().saturating_sub(1));
        let column = usize::from(x.saturating_sub(self.rect.x)).min(usize::from(self.rect.width.saturating_sub(1)));
        (line, column)
    }

    fn edge(&self, y: u16) -> Option<Edge> {
        if y < self.rect.y {
            Some(Edge::Above)
        } else if y >= self.rect.bottom() {
            Some(Edge::Below)
        } else {
            None
        }
    }

    /// The lines of the block the line belongs to, or the paragraph its wrapped lines make up.
    fn block_around(&self, line: usize) -> (usize, usize) {
        if let Some(&(start, end)) = self.blocks.iter().find(|(start, end)| line >= *start && line < *end) {
            return (start, end - 1);
        }
        let (mut start, mut end) = (line, line);
        while start > 0 && md::join_of(&self.lines[start - 1]).is_some() {
            start -= 1;
        }
        while end + 1 < self.lines.len() && md::join_of(&self.lines[end]).is_some() {
            end += 1;
        }
        (start, end)
    }
}

impl Mouse {
    pub fn region_at(&self, x: u16, y: u16) -> Option<&Region> {
        self.regions.iter().find(|region| region.contains(x, y))
    }

    fn region(&self, zone: Zone) -> Option<&Region> {
        self.regions.iter().find(|region| region.zone == zone)
    }

    /// Starts a press: a click selects nothing yet, a double click a word, a triple click a block.
    pub fn down(&mut self, x: u16, y: u16, now_ms: i64) {
        self.selection = None;
        self.press = None;
        let count = self.clicks.press((x, y), now_ms);
        let Some(region) = self.region_at(x, y) else { return };
        if region.lines.is_empty() {
            return;
        }
        let (zone, anchor) = (region.zone, region.point(x, y));
        let range = match count {
            2 => word_at(&region.lines[anchor.0], anchor.1).map(|(from, to)| ((anchor.0, from), (anchor.0, to))),
            3 => {
                let (start, end) = region.block_around(anchor.0);
                Some(((start, 0), (end, usize::MAX)))
            }
            _ => None,
        };
        self.press = Some(Press { zone, anchor, count, moved: false });
        if let Some((anchor, head)) = range {
            self.selection = Some(Selection { zone, anchor, head });
        }
    }

    /// Moves the head of the selection to the cell; says when the pointer left the region.
    pub fn drag(&mut self, x: u16, y: u16) -> Option<(Zone, Edge)> {
        let press = self.press.as_mut()?;
        let region = self.regions.iter().find(|region| region.zone == press.zone)?;
        let head = region.point(x, y);
        if head != press.anchor {
            press.moved = true;
        }
        if press.moved {
            self.selection = Some(Selection { zone: press.zone, anchor: press.anchor, head });
        }
        region.edge(y).map(|edge| (press.zone, edge))
    }

    /// Ends a press; the text to copy when it selected something.
    pub fn up(&mut self) -> Option<String> {
        let press = self.press.take()?;
        if !press.moved && press.count < 2 {
            return None;
        }
        self.selected_text()
    }

    pub fn clear(&mut self) {
        self.selection = None;
        self.press = None;
    }

    pub fn selected_text(&self) -> Option<String> {
        let selection = self.selection?;
        let region = self.region(selection.zone)?;
        let text = extract(&region.lines, selection.anchor, selection.head);
        (!text.trim().is_empty()).then_some(text)
    }

    /// Paints the selected cells in reverse video.
    pub fn paint(&self, buf: &mut Buffer) {
        let Some(selection) = self.selection else { return };
        let Some(region) = self.region(selection.zone) else { return };
        let (start, end) = ordered(selection.anchor, selection.head);
        let reversed = Style::new().add_modifier(Modifier::REVERSED);
        for y in region.rect.top()..region.rect.bottom() {
            let line = region.top + usize::from(y - region.rect.y);
            if line < start.0 || line > end.0 || line >= region.lines.len() {
                continue;
            }
            let from = if line == start.0 { start.1 } else { 0 };
            let last = columns(&region.lines[line]).last().map_or(0, |cell| cell.column + cell.width.max(1) - 1);
            let to = if line == end.0 { end.1.min(last) } else { last };
            for column in from..=to {
                let Ok(offset) = u16::try_from(column) else { break };
                let x = region.rect.x.saturating_add(offset);
                if x < region.rect.right() && buf.area.contains(ratatui::layout::Position { x, y }) {
                    buf[(x, y)].set_style(reversed);
                }
            }
        }
    }
}

fn ordered(a: Point, b: Point) -> (Point, Point) {
    if a <= b { (a, b) } else { (b, a) }
}

struct Cell {
    ch: char,
    column: usize,
    width: usize,
}

fn columns(line: &Line) -> Vec<Cell> {
    let mut out = Vec::new();
    let mut column = 0;
    for ch in line.spans.iter().flat_map(|span| span.content.chars()) {
        let width = md::char_width(ch);
        out.push(Cell { ch, column, width });
        column += width;
    }
    out
}

/// The text of a line between two screen columns, both included.
fn slice(line: &Line, from: usize, to: usize) -> String {
    let mut out = String::new();
    let mut inside = false;
    for cell in columns(line) {
        if cell.width > 0 {
            inside = cell.column + cell.width > from && cell.column <= to;
        }
        if inside {
            out.push(cell.ch);
        }
    }
    out
}

/// The text between two points, the way it was written: a line that wrapped on to the next gives
/// its text back joined, and a line that ended is a line break.
pub fn extract(lines: &[Line], a: Point, b: Point) -> String {
    let (start, end) = ordered(a, b);
    let mut out = String::new();
    for line in start.0..=end.0.min(lines.len().saturating_sub(1)) {
        let from = if line == start.0 { start.1 } else { 0 };
        let to = if line == end.0 { end.1 } else { usize::MAX };
        if line > start.0 {
            match md::join_of(&lines[line - 1]) {
                Some(Join::Space) => out.push(' '),
                Some(Join::Seamless) => {}
                None => out.push('\n'),
            }
        }
        out.push_str(slice(&lines[line], from, to).trim_end());
    }
    out.trim_end().to_owned()
}

/// The columns of the word under a column: what is not a space or a bracket or quote, without the
/// punctuation that ends a sentence, so a path, a link or an id comes whole.
pub fn word_at(line: &Line, column: usize) -> Option<(usize, usize)> {
    let cells = columns(line);
    let word_char = |cell: &Cell| !cell.ch.is_whitespace() && !WORD_BREAKS.contains(&cell.ch);
    let at = cells.iter().position(|cell| cell.column <= column && column < cell.column + cell.width.max(1))?;
    if !word_char(&cells[at]) {
        return None;
    }
    let mut first = at;
    while first > 0 && word_char(&cells[first - 1]) {
        first -= 1;
    }
    let mut last = at;
    while last + 1 < cells.len() && word_char(&cells[last + 1]) {
        last += 1;
    }
    while last > at && WORD_TRAILING.contains(&cells[last].ch) {
        last -= 1;
    }
    Some((cells[first].column, cells[last].column + cells[last].width.max(1) - 1))
}

/// Starts or stops reporting the mouse: presses, releases and drags, with SGR coordinates.
pub fn capture(on: bool) {
    if cfg!(test) {
        return;
    }
    let modes: &[u8] = if on { b"\x1b[?1000h\x1b[?1002h\x1b[?1006h" } else { b"\x1b[?1006l\x1b[?1002l\x1b[?1000l" };
    let mut out = std::io::stdout();
    let _ = out.write_all(modes);
    let _ = out.flush();
}

#[cfg(test)]
mod tests {
    use ratatui::text::Span;

    use super::*;

    fn lines(texts: &[&str]) -> Vec<Line<'static>> {
        texts.iter().map(|text| Line::from(text.to_string())).collect()
    }

    fn region(zone: Zone, rect: Rect, lines: Vec<Line<'static>>) -> Region {
        Region { zone, rect, lines, top: 0, blocks: vec![] }
    }

    #[test]
    fn clicks_count_on_the_same_cell_inside_the_interval_and_start_again_after_three() {
        let mut clicks = Clicks::default();
        assert_eq!(clicks.press((4, 2), 1_000), 1);
        assert_eq!(clicks.press((4, 2), 1_300), 2);
        assert_eq!(clicks.press((4, 2), 1_600), 3);
        assert_eq!(clicks.press((4, 2), 1_900), 1);
        assert_eq!(clicks.press((5, 2), 2_100), 1);
        assert_eq!(clicks.press((5, 2), 2_600), 1);
    }

    #[test]
    fn a_word_comes_whole_with_its_path_and_loses_the_closing_punctuation() {
        let line = Line::from("see /Users/me/t-sec-web.md, then (a/b.rs:12) now.");
        let (from, to) = word_at(&line, 8).expect("a path");
        assert_eq!(slice(&line, from, to), "/Users/me/t-sec-web.md");
        let (from, to) = word_at(&line, 35).expect("a place");
        assert_eq!(slice(&line, from, to), "a/b.rs:12");
        assert_eq!(word_at(&line, 3), None, "a space is no word");
        let (from, to) = word_at(&line, 46).expect("a word");
        assert_eq!(slice(&line, from, to), "now");
    }

    #[test]
    fn extracting_joins_the_lines_a_wrap_cut_and_keeps_the_hard_breaks() {
        let wrapped = md::wrap(
            vec![Span::raw("Report saved at /Users/me/Projects/app/t-sec-web-audit.md today")],
            24,
            vec![],
            vec![],
        );
        assert!(wrapped.len() > 2, "{wrapped:?}");
        let mut all = wrapped;
        all.push(Line::from("next paragraph"));
        assert_eq!(
            extract(&all, (0, 0), (all.len() - 2, usize::MAX)),
            "Report saved at /Users/me/Projects/app/t-sec-web-audit.md today"
        );
        assert_eq!(
            extract(&all, (0, 0), (all.len() - 1, usize::MAX)),
            "Report saved at /Users/me/Projects/app/t-sec-web-audit.md today\nnext paragraph"
        );
    }

    #[test]
    fn extracting_keeps_the_columns_asked_for_and_the_width_of_wide_characters() {
        let all = lines(&["📎 report.pdf", "second line"]);
        assert_eq!(extract(&all, (0, 3), (1, 5)), "report.pdf\nsecond");
        assert_eq!(extract(&all, (1, 5), (0, 3)), "report.pdf\nsecond", "either direction");
    }

    #[test]
    fn a_drag_selects_only_inside_the_region_where_it_began() {
        let mut mouse = Mouse::default();
        mouse.regions = vec![
            region(Zone::List, Rect::new(0, 0, 10, 3), lines(&["list one", "list two", "list three"])),
            region(Zone::Detail, Rect::new(12, 0, 20, 3), lines(&["detail one", "detail two", "detail 3"])),
        ];
        mouse.down(14, 0, 0);
        mouse.drag(40, 1);
        assert_eq!(mouse.up().as_deref(), Some("tail one\ndetail two"));
    }

    #[test]
    fn a_plain_click_selects_and_copies_nothing() {
        let mut mouse = Mouse::default();
        mouse.regions = vec![region(Zone::Detail, Rect::new(0, 0, 20, 2), lines(&["one two", "three"]))];
        mouse.down(2, 0, 0);
        assert_eq!(mouse.up(), None);
        assert_eq!(mouse.selection, None);
    }

    #[test]
    fn a_double_click_selects_the_word_and_a_triple_click_the_block() {
        let mut mouse = Mouse::default();
        let mut detail = region(Zone::Detail, Rect::new(0, 0, 30, 4), lines(&["open /tmp/a-b.md now", "", "second block"]));
        detail.blocks = vec![(0, 1), (2, 3)];
        mouse.regions = vec![detail];
        mouse.down(8, 0, 100);
        mouse.up();
        mouse.down(8, 0, 200);
        assert_eq!(mouse.up().as_deref(), Some("/tmp/a-b.md"));
        mouse.down(8, 0, 300);
        assert_eq!(mouse.up().as_deref(), Some("open /tmp/a-b.md now"));
    }

    #[test]
    fn the_selection_follows_the_lines_when_the_region_scrolls() {
        let mut mouse = Mouse::default();
        let mut detail = region(Zone::Detail, Rect::new(0, 0, 20, 2), lines(&["a", "b", "c", "d"]));
        mouse.regions = vec![detail.clone()];
        mouse.down(0, 0, 0);
        mouse.drag(0, 1);
        detail.top = 2;
        mouse.regions = vec![detail];
        mouse.drag(0, 1);
        assert_eq!(mouse.up().as_deref(), Some("a\nb\nc\nd"));
    }

    #[test]
    fn dragging_past_the_region_says_which_edge_and_stays_inside() {
        let mut mouse = Mouse::default();
        mouse.regions = vec![region(Zone::Detail, Rect::new(5, 5, 10, 2), lines(&["one", "two"]))];
        mouse.down(5, 5, 0);
        assert_eq!(mouse.drag(40, 9), Some((Zone::Detail, Edge::Below)));
        assert_eq!(mouse.selected_text().as_deref(), Some("one\ntwo"));
    }

    #[test]
    fn painting_reverses_only_the_selected_cells() {
        let mut mouse = Mouse::default();
        mouse.regions = vec![region(Zone::Detail, Rect::new(2, 0, 10, 1), lines(&["abcdef"]))];
        mouse.down(3, 0, 0);
        mouse.drag(5, 0);
        let mut buf = Buffer::empty(Rect::new(0, 0, 14, 1));
        mouse.paint(&mut buf);
        let reversed: Vec<u16> = (0..14).filter(|&x| buf[(x, 0)].modifier.contains(Modifier::REVERSED)).collect();
        assert_eq!(reversed, vec![3, 4, 5]);
    }
}
