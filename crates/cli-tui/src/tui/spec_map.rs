// implements: task-specs-screen
//! The map of a task's specs as the terminal draws it: the stage and the summary line over a tree
//! of components, specs and scenarios on the left and the detail of the selected node on the right.
//! The daemon decides every count, word, mark and action; this only draws the map and moves through
//! it, so moving never asks the daemon for anything.
use super::draw::panel;
use super::palette::{ACCENT, DIM, TEXT};
use super::input::TextInput;
use super::md::{self, str_width, truncate, Block, Kind, Target, TargetKind};
use super::pictures::Host;
use super::{sheet, App};
use alondra_view_model::{Item, MapBlock, MapDiff, MapDiffKind, MapKind, MapMark, MapNode, Notice, SheetChange, SheetLine, SheetPartKind, SpecMap, View};
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;
use std::collections::{BTreeSet, HashMap};

/// Columns from which the tree and the detail share the screen; below it they take turns.
pub const WIDE: u16 = 100;

pub struct MapFind {
    pub input: TextInput,
    pub editing: bool,
}

#[derive(Default)]
pub struct MapState {
    pub selected: String,
    /// The ids from the root to the selected node's parent, as the last map held them.
    ancestors: Vec<String>,
    opened: BTreeSet<String>,
    closed: BTreeSet<String>,
    pub scroll: usize,
    pub detail_h: usize,
    pub detail_total: usize,
    tree_top: usize,
    /// Below `WIDE` columns: the detail is on screen instead of the tree.
    pub reading: bool,
    /// The detail shows the diff of the selected node instead of its spec.
    pub diff: bool,
    /// Whether the last frame had room for the tree and the detail together.
    pub wide: bool,
    pub find: Option<MapFind>,
}

/// A card with tabs opened from the Inbox: which tab is on screen and where the map stands.
pub struct Shell {
    pub key: String,
    pub tab: usize,
    pub map: MapState,
    /// Where the reader of the other tab stood when the user left it.
    pub reader_cursor: usize,
}

impl Shell {
    pub fn tab_id(&self, view: Option<&View>) -> Option<String> {
        view?.tabs.get(self.tab).map(|tab| tab.id.clone())
    }

    pub fn tab_title(&self, view: &View) -> String {
        view.tabs.get(self.tab).map(|tab| tab.title.clone()).unwrap_or_else(|| "Specs".to_owned())
    }

    /// The map on screen: the tab holds one, and it is not the reader's turn.
    pub fn map<'a>(&self, view: &'a View) -> Option<&'a SpecMap> {
        let tab = self.tab_id(Some(view));
        map_of(view, tab.as_deref())
    }
}

/// What a preview says over its map: why the edit cannot be applied, with where to go about it.
pub fn spec_edit_notice(view: &View) -> Option<&Notice> {
    view.sections.iter().filter(|section| section.id == "spec_edit").flat_map(|section| &section.items).find_map(|item| match item {
        Item::Notice(notice) => Some(notice),
        _ => None,
    })
}

/// The map of the tab `tab` of a view, or the map of a view without tabs.
pub fn map_of<'a>(view: &'a View, tab: Option<&str>) -> Option<&'a SpecMap> {
    view.sections.iter().filter(|section| tab.is_none() || section.tab.is_none() || section.tab.as_deref() == tab).flat_map(|section| &section.items).find_map(|item| match item {
        Item::SpecMap(map) => Some(map.as_ref()),
        _ => None,
    })
}

fn children<'a>(map: &'a SpecMap, id: &'a str) -> impl Iterator<Item = &'a MapNode> {
    map.nodes.iter().filter(move |node| node.parent.as_deref() == Some(id))
}

pub fn expandable(map: &SpecMap, node: &MapNode) -> bool {
    children(map, &node.id).next().is_some()
}

impl MapState {
    pub fn new(map: &SpecMap) -> Self {
        let mut state = MapState { selected: map.selected.clone(), ..Default::default() };
        state.settle(map);
        state
    }

    pub fn is_open(&self, node: &MapNode) -> bool {
        !self.closed.contains(&node.id) && (self.opened.contains(&node.id) || node.open)
    }

    /// The nodes the tree shows, with their depth, in the order the daemon listed them.
    pub fn rows<'a>(&self, map: &'a SpecMap) -> Vec<(&'a MapNode, usize)> {
        let mut depth: HashMap<&str, Option<usize>> = HashMap::new();
        let mut rows = vec![];
        for node in &map.nodes {
            let shown = match node.parent.as_deref() {
                None => Some(0),
                Some(parent) => depth.get(parent).copied().flatten().zip(map.node(parent)).filter(|(_, parent)| self.is_open(parent)).map(|(depth, _)| depth + 1),
            };
            depth.insert(&node.id, shown);
            if let Some(shown) = shown {
                rows.push((node, shown));
            }
        }
        rows
    }

    pub fn node<'a>(&self, map: &'a SpecMap) -> Option<&'a MapNode> {
        map.node(&self.selected)
    }

    fn remember_ancestors(&mut self, map: &SpecMap) {
        let mut chain = vec![];
        let mut at = map.node(&self.selected).and_then(|node| node.parent.clone());
        while let Some(id) = at {
            at = map.node(&id).and_then(|node| node.parent.clone());
            chain.push(id);
        }
        chain.reverse();
        self.ancestors = chain;
    }

    fn reveal(&mut self, map: &SpecMap) {
        let ids: Vec<String> = self.ancestors.clone();
        for id in ids {
            if map.node(&id).is_some() {
                self.closed.remove(&id);
                self.opened.insert(id);
            }
        }
    }

    /// Keeps the selection on a node of `map`: the same one, or the nearest it still has above.
    pub fn settle(&mut self, map: &SpecMap) {
        if map.node(&self.selected).is_none() {
            let nearest = self.ancestors.iter().rev().find(|id| map.node(id).is_some()).cloned();
            self.selected = nearest.or_else(|| map.node(&map.selected).map(|node| node.id.clone())).or_else(|| map.nodes.first().map(|node| node.id.clone())).unwrap_or_default();
            self.scroll = 0;
            self.diff = false;
        }
        self.remember_ancestors(map);
    }

    fn select(&mut self, map: &SpecMap, id: &str) {
        if self.selected != id {
            self.selected = id.to_owned();
            self.scroll = 0;
            self.diff = false;
        }
        self.remember_ancestors(map);
    }

    pub fn step(&mut self, map: &SpecMap, delta: isize) {
        let rows = self.rows(map);
        let at = rows.iter().position(|(node, _)| node.id == self.selected).unwrap_or(0) as isize;
        let to = (at + delta).clamp(0, rows.len().saturating_sub(1) as isize) as usize;
        if let Some((node, _)) = rows.get(to) {
            let id = node.id.clone();
            self.select(map, &id);
        }
    }

    pub fn first(&mut self, map: &SpecMap) {
        self.step(map, isize::MIN / 2);
    }

    pub fn last(&mut self, map: &SpecMap) {
        self.step(map, isize::MAX / 2);
    }

    /// `l`: opens the selected node, or goes into it when it is open.
    pub fn into(&mut self, map: &SpecMap) {
        let Some(node) = self.node(map) else { return };
        if !expandable(map, node) {
            return;
        }
        if self.is_open(node) {
            self.step(map, 1);
        } else {
            let id = node.id.clone();
            self.closed.remove(&id);
            self.opened.insert(id);
        }
    }

    /// `h`: closes the selected node when it is open, or goes up to its parent.
    pub fn out(&mut self, map: &SpecMap) {
        let Some(node) = self.node(map) else { return };
        if expandable(map, node) && self.is_open(node) {
            let id = node.id.clone();
            self.opened.remove(&id);
            self.closed.insert(id);
        } else if let Some(parent) = node.parent.clone() {
            self.select(map, &parent);
        }
    }

    /// Enter on a wide screen: opens what is closed; on a node with nothing to open it shows its detail.
    pub fn enter(&mut self, map: &SpecMap) -> bool {
        let Some(node) = self.node(map) else { return false };
        if expandable(map, node) && !self.is_open(node) {
            self.into(map);
            return false;
        }
        true
    }

    fn matches(&self, map: &SpecMap) -> Vec<String> {
        let query = self.query().to_lowercase();
        if query.is_empty() {
            return vec![];
        }
        map.nodes.iter().filter(|node| !matches!(node.kind, MapKind::Group) && node.title.to_lowercase().contains(&query)).map(|node| node.id.clone()).collect()
    }

    pub fn query(&self) -> String {
        self.find.as_ref().map(|find| find.input.text()).unwrap_or_default()
    }

    pub fn find_none(&self, map: &SpecMap) -> bool {
        !self.query().is_empty() && self.matches(map).is_empty()
    }

    fn show_node(&mut self, map: &SpecMap, id: &str) {
        self.select(map, id);
        self.reveal(map);
    }

    /// The first node whose title holds what was typed, from the top.
    pub fn search(&mut self, map: &SpecMap) {
        if let Some(id) = self.matches(map).first().cloned() {
            self.show_node(map, &id);
        }
    }

    /// The next node whose title holds the text, after the selected one and starting over at the end.
    pub fn search_next(&mut self, map: &SpecMap) {
        let found = self.matches(map);
        let after = map.nodes.iter().position(|node| node.id == self.selected).unwrap_or(0);
        let next = found.iter().find(|id| map.nodes.iter().position(|node| &node.id == *id).is_some_and(|at| at > after)).or_else(|| found.first()).cloned();
        if let Some(id) = next {
            self.show_node(map, &id);
        }
    }

    /// «billing › Partial refunds»: the titles above the selected node and its own, without the groups.
    pub fn path(&self, map: &SpecMap) -> String {
        let mut titles: Vec<&str> = self.ancestors.iter().filter_map(|id| map.node(id)).filter(|node| node.kind != MapKind::Group).map(|node| node.title.as_str()).collect();
        titles.extend(self.node(map).filter(|node| node.kind != MapKind::Group).map(|node| node.title.as_str()));
        titles.join(" › ")
    }
}

fn mark_text(mark: &MapMark) -> String {
    format!("{} {}", mark.symbol, mark.word)
}

/// The mark in one word, for a row with no room for its counts.
fn short_mark(mark: &MapMark) -> String {
    let word = match mark.change {
        SheetChange::New => tr!("new", "nuevo"),
        SheetChange::Changed => tr!("changed", "cambiado"),
        SheetChange::Removed => tr!("removed", "eliminado"),
        SheetChange::Unchanged => tr!("unchanged", "sin cambios"),
    };
    format!("{} {word}", mark.symbol)
}

fn mark_color(mark: &MapMark) -> Color {
    match mark.change {
        SheetChange::New => Color::Green,
        SheetChange::Changed => Color::Yellow,
        SheetChange::Removed => Color::Red,
        SheetChange::Unchanged => DIM,
    }
}

fn state_span(state: &SheetLine) -> Span<'static> {
    Span::styled(format!("{} {}", sheet::glyph(state.icon), state.text), Style::new().fg(sheet::color(state.tone)))
}

/// One line of the tree: the fold mark, the title, and on the right how the node changed in words.
fn tree_line(map: &SpecMap, state: &MapState, node: &MapNode, depth: usize, selected: bool, width: usize) -> Line<'static> {
    let bar = Span::styled(if selected { "▌" } else { " " }, Style::new().fg(ACCENT));
    let fold = match (expandable(map, node), state.is_open(node)) {
        (true, true) => "▾ ",
        (true, false) => "▸ ",
        _ => "  ",
    };
    let mut groups: Vec<(u8, Vec<Span<'static>>)> = vec![];
    if let Some(line) = &node.state {
        groups.push((1, vec![state_span(line)]));
    }
    if let Some(mark) = &node.mark {
        groups.push((0, vec![Span::styled(mark_text(mark), Style::new().fg(mark_color(mark)))]));
    }
    if let Some(note) = node.note.as_ref().filter(|note| !note.is_empty()) {
        groups.push((2, vec![Span::styled(note.clone(), Style::new().fg(DIM))]));
    }
    if node.blocks.iter().any(|block| matches!(block, MapBlock::Requested { .. })) {
        groups.push((0, vec![Span::styled(tr!("✎ requested", "✎ pedido"), Style::new().fg(ACCENT))]));
    }
    let used: usize = 1 + 2 * depth + str_width(fold);
    let title = if node.kind == MapKind::Group { node.title.to_uppercase() } else { node.title.clone() };
    let title = md::one_line(&title);
    let joined = |groups: &[(u8, Vec<Span<'static>>)]| -> Vec<Span<'static>> {
        let mut right = vec![];
        for (_, spans) in groups {
            if !right.is_empty() {
                right.push(Span::raw("  "));
            }
            right.extend(spans.iter().cloned());
        }
        right
    };
    let width_of = |right: &[Span<'static>]| right.iter().map(Span::width).sum::<usize>() + usize::from(!right.is_empty());
    while width.saturating_sub(used + width_of(&joined(&groups)) + 1) < str_width(&title) && groups.iter().any(|(priority, _)| *priority > 0) {
        let last = groups.iter().enumerate().max_by_key(|(_, (priority, _))| *priority).map(|(at, _)| at).unwrap_or(0);
        groups.remove(last);
    }
    if let Some(mark) = node.mark.as_ref().filter(|_| width.saturating_sub(used + width_of(&joined(&groups)) + 1) < str_width(&title)) {
        let whole = mark_text(mark);
        if let Some(span) = groups.iter_mut().flat_map(|(_, spans)| spans).find(|span| span.content == whole.as_str()) {
            span.content = short_mark(mark).into();
        }
    }
    let right = joined(&groups);
    let right_width = width_of(&right);
    let room = width.saturating_sub(used + right_width + 1).max(6);
    let title = truncate(&title, room);
    let title_style = if selected || node.kind == MapKind::Group { Style::new().add_modifier(Modifier::BOLD) } else { Style::new() };
    let gap = width.saturating_sub(used + str_width(&title) + right_width).max(1);
    let mut spans = vec![bar, Span::raw(" ".repeat(2 * depth)), Span::styled(fold, Style::new().fg(DIM)), Span::styled(title, title_style)];
    if !right.is_empty() {
        spans.push(Span::raw(" ".repeat(gap)));
        spans.extend(right);
    }
    Line::from(spans)
}

fn markdown(out: &mut Vec<Block>, text: &str, depth: usize) {
    for mut block in md::parse(text) {
        block.depth += depth;
        out.push(block);
    }
}

fn note(out: &mut Vec<Block>, color: Color, depth: usize, text: &str) {
    out.push(Block::of_sheet(Kind::Toned(color), depth, text));
}

fn mockup(out: &mut Vec<Block>, part: &alondra_view_model::SheetPart, graphics: bool) {
    let Some(picture) = &part.picture else {
        out.extend(sheet::part_blocks(part, 1));
        return;
    };
    let size = if picture.width > 0 { format!(" {}×{}", picture.width, picture.height) } else { String::new() };
    let mark = part.mark.as_ref().map(|mark| format!(" · {}", mark.label)).unwrap_or_default();
    let line = format!("▣ {}{size}{mark}", part.title);
    let target = Target { kind: TargetKind::Image, url: picture.url.clone(), label: part.title.clone() };
    if graphics {
        out.push(Block::of_sheet(Kind::Toned(ACCENT), 1, &line).opening(target.clone()));
        out.push(Block::of_sheet(Kind::Image { shown: md::Shown::Written, attached: None }, 1, &format!("📷 {}", part.title)).opening(target));
    } else {
        out.push(Block::of_sheet(Kind::Toned(ACCENT), 1, &format!("{line} · {}", tr!("o opens it", "o la abre"))).opening(target));
    }
}

fn lanes(out: &mut Vec<Block>, lanes: &[alondra_view_model::MapLane]) {
    let column = lanes.iter().map(|lane| str_width(&lane.label)).max().unwrap_or(0) as u16;
    for lane in lanes {
        match &lane.before {
            Some(before) => {
                note(out, DIM, 1, &format!("{} · {}", lane.label, before.label));
                steps(out, "", column, &before.steps);
                note(out, ACCENT, 1, &format!("{} · {}", lane.label, before.now));
                steps(out, "", column, &lane.steps);
            }
            None => steps(out, &lane.label, column, &lane.steps),
        }
    }
}

/// The steps of a lane, its label beside the first one, each with its table under it.
fn steps(out: &mut Vec<Block>, label: &str, column: u16, steps: &[alondra_view_model::MapStep]) {
    for (n, step) in steps.iter().enumerate() {
        let label = if n == 0 { label.to_owned() } else { String::new() };
        let text = match step.mark.as_ref().filter(|mark| mark.change != SheetChange::Unchanged) {
            Some(mark) => format!("{} {}", mark.symbol, step.text),
            None => step.text.clone(),
        };
        out.push(Block::of_sheet(Kind::Lane { label, width: column }, 1, &text));
        table(out, &step.table, 1 + usize::from(column + 2).div_ceil(2));
    }
}

fn table(out: &mut Vec<Block>, rows: &[Vec<String>], depth: usize) {
    for (row, cells) in rows.iter().enumerate() {
        out.push(Block::row(row == 0 && rows.len() > 1, cells, depth));
    }
}

/// The widest a mark can be to go beside the title of a detail; a longer one goes under it.
const LONG_MARK: usize = 40;

/// The detail of a node as the blocks the reader's renderer draws.
pub fn detail_blocks(node: &MapNode, graphics: bool) -> Vec<Block> {
    let mut out = vec![];
    let long = node.mark.as_ref().filter(|mark| str_width(&mark.word) > LONG_MARK);
    let right = [long.map(short_mark).or_else(|| node.mark.as_ref().map(mark_text)), node.note.clone()].into_iter().flatten().filter(|part| !part.is_empty()).collect::<Vec<_>>().join("  ");
    out.push(Block::of_sheet(Kind::Frame { right: Some(right) }, 0, &node.title));
    if let Some(mark) = long {
        note(&mut out, mark_color(mark), 1, &mark_text(mark));
    }
    if let Some(state) = &node.state {
        note(&mut out, sheet::color(state.tone), 1, &format!("{} {}", sheet::glyph(state.icon), state.text));
    }
    for block in &node.blocks {
        match block {
            MapBlock::Notice { text, tone, .. } => note(&mut out, sheet::color(*tone), 1, text),
            MapBlock::Facts { items } => {
                for fact in items {
                    let mark = fact.mark.as_ref().map(|mark| format!("  {}", mark_text(mark))).unwrap_or_default();
                    markdown(&mut out, &format!("{}: {}{mark}", fact.label, fact.value), 1);
                }
            }
            MapBlock::Text { text, .. } => markdown(&mut out, text, 1),
            MapBlock::Diagram { title, code, mark, origin, list } => {
                let mark = mark.as_ref().map(|mark| format!("  {}", mark_text(mark))).unwrap_or_default();
                note(&mut out, Color::Cyan, 1, &format!("◇ {title}{mark}"));
                let kind = if list.is_empty() { Kind::Diagram } else { Kind::Listed(list.clone()) };
                out.push(Block::of_sheet(kind, 1, code.trim_end()));
                if let Some(origin) = origin {
                    note(&mut out, DIM, 1, origin);
                }
            }
            MapBlock::Mockup { part } if part.kind == SheetPartKind::Mockup => mockup(&mut out, part, graphics),
            MapBlock::Mockup { part } => out.extend(sheet::part_blocks(part, 1)),
            MapBlock::Lines { label, lines } => {
                if let Some(label) = label {
                    note(&mut out, DIM, 1, label);
                }
                for line in lines {
                    let mut text = format!("• {}", line.text);
                    if let Some(state) = &line.state {
                        text.push_str(&format!(" · {} {}", sheet::glyph(state.icon), state.text));
                    }
                    if let Some(mark) = &line.mark {
                        text.push_str(&format!("  {}", mark_text(mark)));
                    }
                    if let Some(detail) = &line.detail {
                        text.push_str(&format!(" — {detail}"));
                    }
                    note(&mut out, Color::Reset, 1, &text);
                }
            }
            MapBlock::Steps { lanes: rows } => lanes(&mut out, rows),
            MapBlock::Table { label, rows } => {
                note(&mut out, DIM, 1, label);
                table(&mut out, rows, 1);
            }
            MapBlock::Result { result } => out.extend(sheet::result_blocks(result, 1)),
            MapBlock::Requested { label, text, orphaned, .. } => {
                note(&mut out, ACCENT, 1, &format!("✎ {label}"));
                markdown(&mut out, text, 2);
                if *orphaned {
                    note(&mut out, Color::Yellow, 2, tr!("Its element is no longer in the plan", "Su elemento ya no está en el plan"));
                }
            }
            MapBlock::Unknown => {}
        }
    }
    out.push(Block::of_sheet(Kind::Frame { right: None }, 0, ""));
    out
}

/// What the Inbox shows of a plan's specs: the summary line and a line per component and spec.
pub fn folded_lines(map: &SpecMap, width: usize) -> Vec<Line<'static>> {
    let mut lines = vec![Line::from(Span::styled("Specs", Style::new().fg(ACCENT).add_modifier(Modifier::BOLD)))];
    lines.extend(md::wrap(vec![Span::raw(map.summary.clone())], width, vec![], vec![]));
    for node in map.nodes.iter().filter(|node| matches!(node.kind, MapKind::Component | MapKind::Spec)) {
        let indent = if node.kind == MapKind::Spec { "  " } else { "" };
        let mut spans = vec![Span::raw(format!("{indent}{}", node.title))];
        if let Some(mark) = &node.mark {
            spans.push(Span::styled(format!("  {}", mark_text(mark)), Style::new().fg(mark_color(mark))));
        }
        if let Some(note) = &node.note {
            spans.push(Span::styled(format!(" · {note}"), Style::new().fg(DIM)));
        }
        lines.push(Line::from(spans));
    }
    lines.push(Line::from(Span::styled(tr!("⏎ opens the specs", "⏎ abre las specs"), Style::new().fg(DIM))));
    lines
}

fn draw_tree(f: &mut Frame, map: &SpecMap, state: &mut MapState, area: Rect, focused: bool) {
    let rows = state.rows(map);
    let at = rows.iter().position(|(node, _)| node.id == state.selected).unwrap_or(0);
    let height = usize::from(area.height);
    if at < state.tree_top {
        state.tree_top = at;
    } else if at >= state.tree_top + height {
        state.tree_top = at + 1 - height;
    }
    state.tree_top = state.tree_top.min(rows.len().saturating_sub(height));
    let width = usize::from(area.width);
    let lines: Vec<Line> = rows.iter().enumerate().skip(state.tree_top).take(height).map(|(index, (node, depth))| {
        let mut line = tree_line(map, state, node, *depth, index == at, width);
        if index == at && focused {
            line = line.style(Style::new().fg(Color::Indexed(254)).bg(Color::Indexed(236)));
        }
        line
    }).collect();
    f.render_widget(Paragraph::new(lines), area);
}

/// The lines of a diff, each one and every row it wraps to starting with its symbol.
fn diff_lines(diff: &MapDiff, width: usize) -> Vec<Line<'static>> {
    diff.lines.iter().flat_map(|line| {
        let color = match line.kind {
            MapDiffKind::Added => Color::Green,
            MapDiffKind::Removed => Color::Red,
            MapDiffKind::Context => Color::Reset,
            _ => DIM,
        };
        let style = Style::new().fg(color);
        md::hard_wrap(&line.text.replace('\t', "    "), width, Span::styled(format!("{} ", line.symbol), style), style)
    }).collect()
}

/// The row «Spec   Diff» over the detail of a node that holds a diff; returns the room left under it.
fn draw_diff_tabs(f: &mut Frame, diff: &MapDiff, shown: bool, area: Rect) -> Rect {
    let [tabs, rest] = Layout::vertical([Constraint::Length(1), Constraint::Min(1)]).areas(area);
    let style = |current: bool| if current { Style::new().fg(ACCENT).add_modifier(Modifier::BOLD | Modifier::UNDERLINED) } else { Style::new().fg(DIM) };
    f.render_widget(Paragraph::new(Line::from(vec![Span::raw(" "), Span::styled("Spec", style(!shown)), Span::raw("   "), Span::styled(diff.label.clone(), style(shown))])), tabs);
    rest
}

fn draw_more(f: &mut Frame, state: &MapState, area: Rect) {
    if state.detail_total > state.detail_h && state.scroll + state.detail_h < state.detail_total {
        let hint = Line::from(Span::styled(tr!(" ↓ more ", " ↓ más "), Style::new().fg(DIM)));
        f.render_widget(Paragraph::new(hint).right_aligned(), Rect { y: area.bottom().saturating_sub(1), height: 1, ..area });
    }
}

fn draw_detail(f: &mut Frame, app: &mut App, map: &SpecMap, mut area: Rect) {
    let Some(shell) = app.shell.as_mut() else { return };
    let state = &mut shell.map;
    let Some(node) = state.node(map) else { return };
    if let Some(diff) = &node.diff {
        area = draw_diff_tabs(f, diff, state.diff, area);
        if state.diff {
            let lines = diff_lines(diff, usize::from(area.width).saturating_sub(2));
            state.detail_h = usize::from(area.height);
            state.detail_total = lines.len();
            state.scroll = state.scroll.min(state.detail_total.saturating_sub(state.detail_h));
            let visible: Vec<Line> = lines.into_iter().skip(state.scroll).take(state.detail_h).map(|line| {
                let mut spans = vec![Span::raw(" ")];
                spans.extend(line.spans);
                Line::from(spans)
            }).collect();
            f.render_widget(Paragraph::new(visible), area);
            draw_more(f, state, area);
            return;
        }
    }
    let mut blocks = detail_blocks(node, app.pictures.graphics());
    let width = usize::from(area.width).saturating_sub(2);
    app.pictures.arrange(&mut blocks, width, Host::Detail);
    let rendered = md::render_linked(&blocks, width);
    let places = md::places(&blocks, &rendered.ranges);
    state.detail_h = usize::from(area.height);
    state.detail_total = rendered.lines.len();
    state.scroll = state.scroll.min(state.detail_total.saturating_sub(state.detail_h));
    let visible: Vec<Line> = rendered.lines.into_iter().skip(state.scroll).take(state.detail_h).map(|line| {
        let mut spans = vec![Span::raw(" ")];
        spans.extend(line.spans);
        Line::from(spans)
    }).collect();
    f.render_widget(Paragraph::new(visible), area);
    md::hyperlinks(f.buffer_mut(), area, &blocks, app.hyperlinks);
    app.pictures.draw(f, &places, state.scroll, Rect { x: area.x + 1, width: width as u16, ..area }.intersection(area));
    draw_more(f, state, area);
}

pub(super) fn draw_map(f: &mut Frame, app: &mut App, area: Rect) {
    let Some(shell) = app.shell.as_ref() else { return };
    let tab = shell.tab_id(app.card_view.as_ref());
    let Some(view) = app.card_view.as_ref().filter(|view| view.key == shell.key) else {
        f.render_widget(Paragraph::new(Line::from(Span::styled(tr!("Loading…", "Cargando…"), Style::new().fg(DIM)))).block(panel(Line::from(" Specs "), true)), area);
        return;
    };
    let Some(map) = map_of(view, tab.as_deref()).cloned() else {
        f.render_widget(panel(Line::from(" Specs "), true), area);
        return;
    };
    let title = match view.title.as_deref().filter(|title| !title.is_empty()) {
        Some(title) => format!(" {} · {title} ", shell.tab_title(view)),
        None => format!(" {} ", shell.tab_title(view)),
    };
    let block = panel(Line::from(title), true);
    let inner = block.clone().inner(area);
    f.render_widget(block, area);
    let width = usize::from(inner.width).saturating_sub(2);
    let summary = md::wrap(vec![Span::raw(map.summary.clone())], width, vec![Span::raw(" ")], vec![Span::raw(" ")]);
    let mut summary: Vec<Line> = summary.into_iter().take(2).collect();
    if let Some(notice) = spec_edit_notice(view) {
        summary.extend(md::wrap(vec![Span::styled(notice.text.clone(), Style::new().fg(sheet::color(notice.tone)))], width, vec![Span::raw(" ")], vec![Span::raw(" ")]));
    }
    let find_bar = app.shell.as_ref().is_some_and(|shell| shell.map.find.is_some());
    let [head, rest] = Layout::vertical([Constraint::Length(1 + summary.len() as u16 + u16::from(find_bar)), Constraint::Min(1)]).areas(inner);
    let mut head_lines = vec![Line::from(vec![Span::raw(" "), Span::styled(map.stage.clone(), Style::new().add_modifier(Modifier::BOLD))])];
    head_lines.extend(summary);
    if let Some(shell) = app.shell.as_ref().filter(|shell| shell.map.find.is_some()) {
        let find = shell.map.find.as_ref().expect("find is set");
        let query = find.input.text();
        let status = if shell.map.find_none(&map) {
            trf!("No results for “{query}”", "Sin resultados para “{query}”")
        } else if find.editing {
            tr!("⏎ keeps the selection · n next", "⏎ deja la selección · n siguiente").to_owned()
        } else {
            tr!("n next · Esc ends the search", "n siguiente · Esc termina la búsqueda").to_owned()
        };
        head_lines.push(Line::from(vec![Span::styled(" / ", Style::new().fg(ACCENT).bold()), Span::raw(query), Span::styled(format!("   {status}"), Style::new().fg(DIM))]));
    }
    f.render_widget(Paragraph::new(head_lines), head);
    let wide = inner.width >= WIDE;
    if let Some(shell) = app.shell.as_mut() {
        shell.map.wide = wide;
    }
    let reading = app.shell.as_ref().is_some_and(|shell| shell.map.reading);
    let sheet = app.spec.editor.as_ref().is_some_and(|editor| editor.sheet.is_some());
    if sheet && !wide {
        super::spec_draw::draw_sheet(f, app, rest);
    } else if wide {
        let left = (u32::from(rest.width) * 2 / 5).clamp(44, 64) as u16;
        let [tree, divider, detail] = Layout::horizontal([Constraint::Length(left), Constraint::Length(1), Constraint::Min(20)]).areas(rest);
        if let Some(shell) = app.shell.as_mut() {
            draw_tree(f, &map, &mut shell.map, tree, true);
        }
        let edge: Vec<Line> = (0..divider.height).map(|_| Line::from(Span::styled("│", Style::new().fg(DIM)))).collect();
        f.render_widget(Paragraph::new(edge), divider);
        if sheet {
            super::spec_draw::draw_sheet(f, app, detail);
        } else {
            draw_detail(f, app, &map, detail);
        }
    } else if reading {
        let path = app.shell.as_ref().map(|shell| shell.map.path(&map)).unwrap_or_default();
        let [line, detail] = Layout::vertical([Constraint::Length(1), Constraint::Min(1)]).areas(rest);
        f.render_widget(Paragraph::new(Line::from(vec![Span::raw(" "), Span::styled(truncate(&path, usize::from(line.width).saturating_sub(2)), Style::new().fg(TEXT))])), line);
        draw_detail(f, app, &map, detail);
    } else if let Some(shell) = app.shell.as_mut() {
        draw_tree(f, &map, &mut shell.map, rest, true);
    }
}

/// The tabs of the card on screen in a row of their own, the current one underlined.
fn draw_tabs(f: &mut Frame, view: Option<&View>, current: usize, area: Rect) {
    let mut spans = vec![Span::raw(" ")];
    for (index, tab) in view.map(|view| view.tabs.as_slice()).unwrap_or_default().iter().enumerate() {
        if index > 0 {
            spans.push(Span::raw("   "));
        }
        let style = if index == current { Style::new().fg(ACCENT).add_modifier(Modifier::BOLD | Modifier::UNDERLINED) } else { Style::new().fg(DIM) };
        spans.push(Span::styled(tab.title.clone(), style));
    }
    f.render_widget(Paragraph::new(Line::from(spans)), area);
}

/// A card with tabs: the row of tabs over what the current tab shows.
pub(super) fn draw_shell(f: &mut Frame, app: &mut App, area: Rect) {
    let current = app.shell.as_ref().map_or(0, |shell| shell.tab);
    let view = app.card_view.as_ref().filter(|view| app.shell.as_ref().is_some_and(|shell| shell.key == view.key));
    let tabbed = view.is_some_and(|view| !view.tabs.is_empty());
    let [tabs, rest] = Layout::vertical([Constraint::Length(u16::from(tabbed)), Constraint::Min(1)]).areas(area);
    draw_tabs(f, view, current, tabs);
    let (rest, menu) = match &app.card_menu {
        Some(menu) => {
            let lines = super::view_render::menu_lines(menu, (rest.height / 2).saturating_sub(2) as usize);
            let [body, below] = Layout::vertical([Constraint::Min(1), Constraint::Length(lines.len() as u16 + 2)]).areas(rest);
            (body, Some((lines, below)))
        }
        None => (rest, None),
    };
    if app.reader.is_some() {
        super::draw::draw_reader(f, app, rest);
    } else {
        draw_map(f, app, rest);
    }
    if let Some((lines, below)) = menu {
        let block = super::draw::panel(Line::default(), true);
        let inner = block.inner(below);
        f.render_widget(block, below);
        f.render_widget(Paragraph::new(lines), inner);
    }
}

/// What a key does to the map.
#[derive(Clone, Copy)]
pub enum MapMove {
    Motion(super::keys::Motion),
    Into,
    Out,
    Enter,
    Next,
    Diff,
}

/// Whether the detail of `node` holds something `o` opens.
pub fn detail_opens(node: &MapNode) -> bool {
    detail_blocks(node, false).iter().any(|block| block.targets.iter().any(Target::openable))
}

impl App {
    pub(super) fn map_move(&mut self, how: MapMove) {
        use super::keys::Motion;
        let Some(shell) = self.shell.as_mut() else { return };
        let Some(view) = self.card_view.as_ref().filter(|view| view.key == shell.key) else { return };
        let Some(map) = shell.map(view) else { return };
        let state = &mut shell.map;
        let reading = state.reading && !state.wide;
        match how {
            MapMove::Motion(Motion::Down) if !reading => state.step(map, 1),
            MapMove::Motion(Motion::Up) if !reading => state.step(map, -1),
            MapMove::Motion(Motion::Top) if !reading => state.first(map),
            MapMove::Motion(Motion::Bottom) if !reading => state.last(map),
            MapMove::Motion(motion) => {
                let page = state.detail_h.max(2) as isize;
                let delta = match motion {
                    Motion::Down => 1,
                    Motion::Up => -1,
                    Motion::HalfDown => page / 2,
                    Motion::HalfUp => -(page / 2),
                    Motion::PageDown => page,
                    Motion::PageUp => -page,
                    Motion::Top => isize::MIN / 2,
                    Motion::Bottom => isize::MAX / 2,
                };
                state.scroll = state.scroll.saturating_add_signed(delta).min(state.detail_total.saturating_sub(state.detail_h));
            }
            MapMove::Into => state.into(map),
            MapMove::Out => state.out(map),
            MapMove::Enter => {
                if !state.wide {
                    state.reading = true;
                } else {
                    state.enter(map);
                }
            }
            MapMove::Next => state.search_next(map),
            MapMove::Diff => {
                state.diff = !state.diff;
                state.scroll = 0;
            }
        }
    }

    /// Esc: ends the search, then goes from the detail back to the tree, then leaves the card.
    pub(super) fn map_back(&mut self) {
        let Some(shell) = self.shell.as_mut() else { return };
        if shell.map.find.is_some() {
            shell.map.find = None;
        } else if shell.map.reading && !shell.map.wide {
            shell.map.reading = false;
        } else {
            let key = shell.key.clone();
            self.close_reading();
            if self.view_navigation.last() == Some(&key) {
                self.view_navigation.pop();
                self.restore_settings_after_view();
                self.card_view = None;
                self.card_view_asked = None;
                self.load_selected_view();
                self.sync_open_views();
            }
        }
    }

    pub(super) fn map_find_start(&mut self) {
        if let Some(shell) = self.shell.as_mut() {
            shell.map.find = Some(MapFind { input: TextInput::default(), editing: true });
        }
    }

    /// A key typed in the search line: it selects the first node whose title holds what is typed.
    pub(super) fn map_find_key(&mut self, key: crossterm::event::KeyEvent) {
        use crossterm::event::KeyCode;
        let Some(shell) = self.shell.as_mut() else { return };
        let Some(find) = shell.map.find.as_mut() else { return };
        match key.code {
            KeyCode::Esc => shell.map.find = None,
            KeyCode::Enter => {
                find.editing = false;
                if find.input.text().is_empty() {
                    shell.map.find = None;
                }
            }
            _ => {
                if find.input.handle(key)
                    && let Some(view) = self.card_view.as_ref().filter(|view| view.key == shell.key)
                    && let Some(map) = shell.map(view)
                {
                    shell.map.search(map);
                }
            }
        }
    }

    pub(super) fn map_open_mockup(&mut self) {
        let Some(shell) = self.shell.as_ref() else { return };
        let Some(view) = self.card_view.as_ref().filter(|view| view.key == shell.key) else { return };
        let Some(node) = shell.map(view).and_then(|map| shell.map.node(map)) else { return };
        let target = detail_blocks(node, false).into_iter().find_map(|block| block.targets.into_iter().find(Target::openable));
        if let Some(target) = target {
            self.open_target(&target);
        }
    }

    /// A map that arrived for the card on screen: the selection stays where it was when it can, and
    /// a view that is only a map opens as one.
    pub(super) fn shell_view_arrived(&mut self) {
        if let (Some(shell), Some(view)) = (self.shell.as_mut(), self.card_view.as_ref())
            && shell.key == view.key
        {
            if let Some(map) = shell.map(view) {
                shell.map.settle(map);
            }
            return;
        }
        let navigated = self.view_navigation.last().cloned();
        let Some(view) = self.card_view.clone().filter(|view| view.tabs.is_empty() && Some(&view.key) == navigated.as_ref() && map_of(view, None).is_some()) else { return };
        self.open_shell(view);
        self.select_opened_node();
    }

    /// The node a command of the map asked its preview to open on.
    fn select_opened_node(&mut self) {
        let Some(view) = self.card_view.as_ref() else { return };
        let Some(shell) = self.shell.as_mut().filter(|shell| shell.key == view.key) else { return };
        if self.spec.open_node.as_ref().is_none_or(|(key, _)| *key != view.key) {
            return;
        }
        let Some((_, node)) = self.spec.open_node.take() else { return };
        let Some(map) = shell.map(view) else { return };
        if map.node(&node).is_some() {
            shell.map.select(map, &node);
            shell.map.reveal(map);
        }
    }
}

/// An action of the whole map as it works on `node`: a large map holds once the commands of the
/// nodes that do not repeat them, and each works only on those of them that admit it.
pub fn on_node(action: &alondra_view_model::Action, map: &SpecMap, node: &MapNode) -> Option<alondra_view_model::Action> {
    use alondra_view_model::{Link, LocalLink, SHORTENED_TITLE};
    let mut action = action.clone();
    if let Some(Link::Local { local: LocalLink::SpecEditor { path, line, .. } }) = &mut action.link
        && path.is_empty()
    {
        let place = map.place(node)?;
        *path = place.path;
        *line = place.line;
    } else if let Some(op) = shared_op(&action) {
        node.shortened.as_ref()?;
        let adds = node.kind.admits(&op)?;
        action.options.retain(|option| adds.contains(&option.id.as_str()));
        if let Some(confirm) = &mut action.confirm {
            confirm.title = confirm.title.replace(SHORTENED_TITLE, &node.title);
        }
        action.description = action.description.map(|said| said.replace(SHORTENED_TITLE, &node.title));
    }
    Some(action)
}

/// The command an action does on whichever node is selected, when it is one the map holds once.
fn shared_op(action: &alondra_view_model::Action) -> Option<String> {
    use alondra_view_model::action_id::{ActionId, Verb};
    let id = ActionId::parse(&action.id).ok().filter(|id| id.verb == Verb::SpecText)?;
    let (op, target) = id.extra.as_deref()?.split_once('-')?;
    (target == alondra_view_model::SHORTENED_TARGET).then(|| op.to_owned())
}

/// Whether an action goes to the daemon for whichever node is selected.
pub fn on_selected(action: &alondra_view_model::Action) -> bool {
    shared_op(action).is_some()
}

/// The action that asks for a change (`ask`) or sends the ones waiting (`send`): a map's own, or the
/// one a card without a map holds.
pub fn map_action(view: &View, extra: &str) -> Option<alondra_view_model::Action> {
    use alondra_view_model::action_id::{ActionId, Verb};
    view.sections.iter().flat_map(|section| &section.items).find_map(|item| {
        let actions = match item {
            Item::SpecMap(map) => &map.actions,
            Item::Actions(bar) => &bar.actions,
            _ => return None,
        };
        actions.iter().find(|action| ActionId::parse(&action.id).is_ok_and(|id| id.verb == Verb::RequestedChange && id.extra.as_deref() == Some(extra))).cloned()
    })
}

impl App {
    /// `c` on a passage of the card's text asks for a change on it, kept with the others the map holds.
    pub(super) fn request_change_on_passage(&mut self) -> bool {
        let Some(reader) = self.reader.as_ref() else { return false };
        let Some(view) = self.card_view.as_ref().filter(|view| view.key == reader.key.0) else { return false };
        let Some(block) = reader.blocks.get(reader.cursor).filter(|block| block.commentable()) else { return false };
        let Some(ask) = map_action(view, "ask") else { return false };
        let quote = block.quote();
        let fields = [("element".to_owned(), alondra_domain_model::RequestedChange::passage_element(&quote)), ("title".to_owned(), md::clip(&quote, 80))].into();
        let origin = self.sel.clone().unwrap_or_else(|| super::Key(view.key.clone()));
        let target = super::Target::ViewAction {
            action_id: ask.id.clone(),
            label: ask.label.clone(),
            data_epoch: view.data_epoch.clone(),
            option_id: None,
            required: true,
            allow_attachments: false,
            acting: Some(super::Acting { origin, stamp: ask.stamp.clone(), hides: false, label: ask.label.clone() }),
            review: None,
            secret: false,
            fields,
        };
        self.compose(target, "");
        true
    }
}
