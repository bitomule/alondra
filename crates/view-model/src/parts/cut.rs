//! Where each kind of item breaks: the piece that fits, and the rest.
use super::{HOLDER, NAME, weight};
use crate::text::{tf, Lang};
use crate::{Item, MapBlock, MapDiff, MapDiffLine, MapKind, MapNode, Markdown, Row, SheetSection, SheetUnchanged, SpecMap, SpecSheet};
use alondra_domain_model::clip;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

/// The least room worth starting a text in.
const LEAST: usize = 512;
/// How far back from the limit a line without a break looks for a space.
const SPACE: usize = 4096;

/// The piece that fits and the rest, or the item whole when nothing of it fits.
type Cut = Result<(Item, Item), Box<Item>>;

pub(super) fn plain(text: String) -> Item {
    Item::Markdown(Markdown { text, truncated: false, more: None, commentable: false })
}

fn too_large(name: &str, bytes: usize, lang: Lang) -> String {
    tf!(lang, "“{name}” takes {size} KB and cannot be shown here.", "«{name}» ocupa {size} KB y no se puede mostrar aquí.",
        name = clip(name, NAME), size = bytes.div_ceil(1024))
}

pub(super) fn named(name: &str, bytes: usize, lang: Lang) -> Item {
    plain(too_large(name, bytes, lang))
}

/// `item` once every piece of it that takes over `most` bytes and has no place to break is named
/// instead: what is left can always be divided in answers that hold `most`.
pub(super) fn nameable(item: Item, most: usize, lang: Lang) -> Vec<Item> {
    if weight(&item) <= most {
        return vec![item];
    }
    match item {
        Item::Facts(mut facts) => {
            for fact in &mut facts.items {
                let bytes = weight(fact);
                if bytes > most {
                    fact.value = too_large(&fact.label, bytes, lang);
                    fact.label = clip(&fact.label, NAME);
                    fact.link = None;
                }
            }
            vec![Item::Facts(facts)]
        }
        Item::Row(row) => vec![Item::Row(named_row(row, most, lang))],
        Item::Checks(mut checks) => {
            for check in &mut checks.items { shorten(&mut check.name, most, lang); }
            vec![Item::Checks(checks)]
        }
        Item::Timeline(mut timeline) => {
            for entry in &mut timeline.entries {
                shorten(&mut entry.title, most / 2, lang);
                let bytes = weight(entry);
                if bytes > most { entry.text = Some(too_large(&entry.title, bytes, lang)); }
            }
            vec![Item::Timeline(timeline)]
        }
        Item::SpecSheet(sheet) => named_sheet(*sheet, most, lang),
        Item::SpecMap(mut map) => {
            for node in &mut map.nodes { name_in_node(node, most, lang); }
            vec![Item::SpecMap(map)]
        }
        Item::DecisionSheet(mut sheet) => {
            for section in &mut sheet.sections { shorten(&mut section.label, NAME * 4, lang); }
            vec![Item::DecisionSheet(sheet)]
        }
        item => vec![item],
    }
}

/// A title as the rest of what it heads repeats it.
fn short_title(title: &str) -> String {
    if weight(title) > HOLDER / 4 { clip(title, NAME) } else { title.to_owned() }
}

fn shorten(text: &mut String, most: usize, lang: Lang) {
    let bytes = weight(text.as_str());
    if bytes > most { *text = too_large(text, bytes, lang); }
}

fn named_row(mut row: Row, most: usize, lang: Lang) -> Row {
    let children = std::mem::take(&mut row.children);
    let bytes = weight(&row);
    if bytes > most {
        row.title = too_large(&row.title, bytes, lang);
        row.subtitle = None;
        row.badges.clear();
        row.actions.clear();
        row.worktrees.clear();
    }
    row.children = children.into_iter().map(|child| {
        let bytes = weight(&child);
        if bytes <= most { return child; }
        Row { title: too_large(&child.title, bytes, lang), subtitle: None, badges: vec![], children: vec![], actions: vec![], worktrees: vec![], ..child }
    }).collect();
    row
}

/// The long explanation of a spec reads as text before it, and each scenario too large is named after it.
fn named_sheet(mut sheet: SpecSheet, most: usize, lang: Lang) -> Vec<Item> {
    let mut before = vec![];
    let mut after = vec![];
    if weight(sheet.explanation.as_str()) > most / 4 {
        before.push(plain(std::mem::take(&mut sheet.explanation)));
    }
    if let Some(background) = sheet.background.take_if(|background| weight(background) > most / 4) {
        after.push(named(&background.label, weight(&background), lang));
    }
    sheet.parts.retain(|part| {
        let bytes = weight(part);
        if bytes > most { after.push(named(&part.title, bytes, lang)); }
        bytes <= most
    });
    let folded = sheet.unchanged.as_mut().map(|unchanged| &mut unchanged.scenarios);
    for scenarios in std::iter::once(&mut sheet.scenarios).chain(folded) {
        scenarios.retain(|scenario| {
            let bytes = weight(scenario);
            if bytes > most { after.push(named(&scenario.title, bytes, lang)); }
            bytes <= most
        });
    }
    before.into_iter().chain([Item::SpecSheet(Box::new(sheet))]).chain(after).collect()
}

fn name_in_node(node: &mut MapNode, most: usize, lang: Lang) {
    for block in &mut node.blocks {
        match block {
            MapBlock::Text { .. } => {}
            MapBlock::Facts { items } => for fact in items {
                let bytes = weight(fact);
                if bytes > most { fact.value = too_large(&fact.label, bytes, lang); }
            },
            MapBlock::Lines { lines, .. } => for line in lines {
                let bytes = weight(line);
                if bytes > most { line.text = too_large(&line.text, bytes, lang); line.detail = None; }
            },
            MapBlock::Table { rows, .. } => {
                let mut columns = None;
                for row in rows {
                    let bytes = weight(row);
                    if bytes > most - columns.unwrap_or(most / 2) { *row = vec![too_large(&row.concat(), bytes, lang)]; }
                    columns.get_or_insert(weight(row) + 1);
                }
            }
            block => {
                let bytes = weight(block);
                if bytes > most { *block = MapBlock::Text { text: too_large(&node.title, bytes, lang), mark: None }; }
            }
        }
    }
    for line in node.diff.iter_mut().flat_map(|diff| &mut diff.lines) { shorten(&mut line.text, most, lang); }
}

/// Divides `item` for the first part of a screen. A map keeps there all its elements while it can,
/// and only the detail of the heaviest ones moves; `notice` is what saying so takes on each.
pub(super) fn first(item: Item, room: usize, notice: usize) -> Cut {
    match item {
        Item::SpecMap(map) => match without_details(*map, room, notice) {
            Ok((head, tail)) => Ok((Item::SpecMap(Box::new(head)), Item::SpecMap(Box::new(tail)))),
            Err(map) => next(Item::SpecMap(map), room, false),
        },
        item => next(item, room, false),
    }
}

fn without_details(mut map: SpecMap, room: usize, notice: usize) -> Result<(SpecMap, SpecMap), Box<SpecMap>> {
    let mut bytes = weight(&map);
    let stays = |block: &MapBlock| matches!(block, MapBlock::Requested { .. });
    let mut heaviest: Vec<(usize, usize)> = map.nodes.iter().enumerate()
        .map(|(at, node)| (node.blocks.iter().filter(|block| !stays(block)).map(|block| weight(block) + 1).sum::<usize>() + node.diff.as_ref().map_or(0, weight), at)).collect();
    heaviest.sort_by_key(|(bytes, at)| (std::cmp::Reverse(*bytes), *at));
    let mut moved: Vec<usize> = vec![];
    for (detail, at) in heaviest {
        if bytes <= room || detail <= 2 * notice { break; }
        bytes = bytes - detail + 2 * notice;
        moved.push(at);
    }
    if bytes > room || moved.is_empty() { return Err(Box::new(map)); }
    let details: BTreeMap<String, MapNode> = moved.into_iter().map(|at| {
        let node = &mut map.nodes[at];
        let (kept, blocks) = std::mem::take(&mut node.blocks).into_iter().partition(|block| stays(block));
        node.blocks = kept;
        (node.id.clone(), MapNode { blocks, diff: node.diff.take(), ..heading(node) })
    }).collect();
    let tail = further_map(&map, details);
    Ok((map, tail))
}

/// An element as a part that holds only what is under it, or the rest of its detail, heads it: its
/// buttons stay where it began.
fn heading(node: &MapNode) -> MapNode {
    MapNode {
        id: node.id.clone(), parent: node.parent.clone(), kind: node.kind, title: short_title(&node.title), mark: node.mark.clone(), note: node.note.clone(),
        state: node.state.clone(), open: true, blocks: vec![], actions: vec![], diff: None, shortened: None,
    }
}

/// The elements a map holds, without the ones that only lead to them.
pub(super) fn held(map: &SpecMap) -> impl Iterator<Item = &MapNode> {
    let parents: BTreeSet<&str> = map.nodes.iter().filter_map(|node| node.parent.as_deref()).collect();
    map.nodes.iter().filter(move |node| {
        !node.blocks.is_empty() || !node.actions.is_empty() || node.diff.is_some() || node.kind != MapKind::Summary && !parents.contains(node.id.as_str())
    })
}

/// The map of a further part: `held`, under the summary and the elements that lead to each, which
/// every app starts from. It opens on what it holds, or on the summary when that is several elements.
fn further_map(map: &SpecMap, mut held: BTreeMap<String, MapNode>) -> SpecMap {
    let parents: BTreeMap<&str, Option<&str>> = map.nodes.iter().map(|node| (node.id.as_str(), node.parent.as_deref())).collect();
    let mut shown: BTreeSet<&str> = map.nodes.iter().filter(|node| node.kind == MapKind::Summary).map(|node| node.id.as_str()).collect();
    let summary = shown.first().copied();
    for id in held.keys() {
        let mut next = parents.get_key_value(id.as_str()).map(|(id, _)| *id);
        while let Some(id) = next && shown.insert(id) { next = parents.get(id).copied().flatten(); }
    }
    let first = map.nodes.iter().map(|node| &node.id).find(|id| held.contains_key(*id));
    let selected = summary.filter(|_| held.len() > 1).or(first.map(String::as_str)).unwrap_or_default().to_owned();
    let nodes = map.nodes.iter().filter(|node| shown.contains(node.id.as_str())).map(|node| held.remove(&node.id).unwrap_or_else(|| heading(node))).collect();
    SpecMap { stage: map.stage.clone(), summary: map.summary.clone(), selected, nodes, actions: vec![] }
}

/// How many of the leading `items` fit in `left`, which it takes them from.
fn leading<T: Serialize>(items: &[T], left: &mut usize) -> usize {
    items.iter().take_while(|item| {
        let bytes = weight(*item) + 1;
        let fits = bytes <= *left;
        if fits { *left -= bytes; }
        fits
    }).count()
}

/// Divides `item` where `room` ends. `alone` says the part holds nothing else, so the rest starts
/// anew even when only what heads the item fits.
pub(super) fn next(item: Item, room: usize, alone: bool) -> Cut {
    match item {
        Item::Markdown(markdown) => {
            let holder = weight(&Item::Markdown(Markdown { text: String::new(), ..markdown.clone() }));
            match text(&markdown.text, room.saturating_sub(holder)) {
                Some((head, tail)) => Ok((Item::Markdown(Markdown { text: head, ..markdown }), plain(tail))),
                None => Err(Box::new(Item::Markdown(markdown))),
            }
        }
        Item::Facts(mut facts) => {
            let mut left = room.saturating_sub(LEAST);
            let n = leading(&facts.items, &mut left);
            if n == 0 { return Err(Box::new(Item::Facts(facts))); }
            let items = facts.items.split_off(n);
            Ok((Item::Facts(facts), Item::Facts(crate::Facts { items })))
        }
        Item::Checks(mut checks) => {
            let mut left = room.saturating_sub(LEAST + weight(&checks.summary) + weight(&checks.link));
            let n = leading(&checks.items, &mut left);
            if n == 0 { return Err(Box::new(Item::Checks(checks))); }
            let items = checks.items.split_off(n);
            let link = checks.link.clone();
            Ok((Item::Checks(checks), Item::Checks(crate::Checks { summary: None, items, link })))
        }
        Item::Timeline(mut timeline) => {
            let mut left = room.saturating_sub(LEAST);
            let n = leading(&timeline.entries, &mut left);
            if n == 0 { return Err(Box::new(Item::Timeline(timeline))); }
            let entries = timeline.entries.split_off(n);
            Ok((Item::Timeline(timeline), Item::Timeline(crate::Timeline { entries })))
        }
        Item::Row(mut row) => {
            let mut children = std::mem::take(&mut row.children);
            let mut left = room.saturating_sub(weight(&row) + LEAST);
            let n = leading(&children, &mut left);
            if children.is_empty() || n == 0 && !(alone && weight(&row) <= room) || n == children.len() {
                row.children = children;
                return Err(Box::new(Item::Row(row)));
            }
            let tail = children.split_off(n);
            let rest = Row { title: short_title(&row.title), children: tail, actions: vec![], badges: vec![], worktrees: vec![], subtitle: None, folded: false, ..row.clone() };
            row.children = children;
            Ok((Item::Row(row), Item::Row(rest)))
        }
        Item::SpecSheet(sheet) => scenarios(*sheet, room, alone).map(|(head, tail)| (Item::SpecSheet(Box::new(head)), Item::SpecSheet(Box::new(tail)))).map_err(|sheet| Box::new(Item::SpecSheet(sheet))),
        Item::DecisionSheet(mut sheet) => {
            let mut sections = std::mem::take(&mut sheet.sections);
            let mut left = room.saturating_sub(weight(&sheet) + LEAST);
            let n = leading(&sections, &mut left);
            let mut tail = sections.split_off(n);
            if let Some(cut) = tail.first_mut() {
                let label = cut.label.clone();
                if let Some((head, rest)) = text(&cut.text, left.saturating_sub(weight(&label) + LEAST)) {
                    cut.text = rest;
                    sections.push(SheetSection { label, text: head });
                }
            }
            if sections.is_empty() || tail.is_empty() {
                sheet.sections = sections.into_iter().chain(tail).collect();
                return Err(Box::new(Item::DecisionSheet(sheet)));
            }
            let rest = crate::DecisionSheet { sections: tail, supersedes: None, superseded_by: None, anchor: None, edit: None, ..(*sheet).clone() };
            sheet.sections = sections;
            Ok((Item::DecisionSheet(sheet), Item::DecisionSheet(Box::new(rest))))
        }
        Item::SpecMap(map) => nodes(*map, room).map(|(head, tail)| (Item::SpecMap(Box::new(head)), Item::SpecMap(Box::new(tail)))).map_err(|map| Box::new(Item::SpecMap(map))),
        item => Err(Box::new(item)),
    }
}

fn scenarios(mut sheet: SpecSheet, room: usize, alone: bool) -> Result<(SpecSheet, SpecSheet), Box<SpecSheet>> {
    let mut parts = std::mem::take(&mut sheet.parts);
    let mut own = std::mem::take(&mut sheet.scenarios);
    let (label, mut folded) = sheet.unchanged.take().map(|unchanged| (Some(unchanged.label), unchanged.scenarios)).unwrap_or_default();
    let shell = weight(&sheet) + LEAST + weight(&label);
    let mut left = room.saturating_sub(shell);
    let more_parts = parts.split_off(leading(&parts, &mut left));
    let more_own = if more_parts.is_empty() { own.split_off(leading(&own, &mut left)) } else { std::mem::take(&mut own) };
    let more_folded = if more_parts.is_empty() && more_own.is_empty() { folded.split_off(leading(&folded, &mut left)) } else { std::mem::take(&mut folded) };
    let unchanged = |scenarios: Vec<crate::SheetScenario>| label.clone().filter(|_| !scenarios.is_empty()).map(|label| SheetUnchanged { label, scenarios });
    let nothing = parts.is_empty() && own.is_empty() && folded.is_empty();
    let whole = more_parts.is_empty() && more_own.is_empty() && more_folded.is_empty();
    if whole || nothing && !(alone && shell <= room) {
        sheet.parts = parts.into_iter().chain(more_parts).collect();
        sheet.scenarios = own.into_iter().chain(more_own).collect();
        sheet.unchanged = unchanged(folded.into_iter().chain(more_folded).collect());
        return Err(Box::new(sheet));
    }
    let rest = SpecSheet {
        id: sheet.id.clone(), spec: sheet.spec.clone(), title: short_title(&sheet.title), mark: sheet.mark.clone(), explanation: String::new(), decisions: None,
        parts: more_parts, background: None, scenarios: more_own, unchanged: unchanged(more_folded), empty: None, anchor: None, edit: None, add: vec![], actions: vec![],
    };
    sheet.parts = parts;
    sheet.scenarios = own;
    sheet.unchanged = unchanged(folded);
    Ok((sheet, rest))
}

/// Divides a map between its elements, each part with the ones that lead to what it holds.
fn nodes(map: SpecMap, room: usize) -> Result<(SpecMap, SpecMap), Box<SpecMap>> {
    let by_id: BTreeMap<&str, &MapNode> = map.nodes.iter().map(|node| (node.id.as_str(), node)).collect();
    let mut left = room.saturating_sub(weight(&(&map.stage, &map.summary, &map.selected, &map.actions)) + LEAST);
    let mut headed: BTreeSet<&str> = BTreeSet::new();
    let mut head: BTreeMap<String, MapNode> = BTreeMap::new();
    let mut tail: BTreeMap<String, MapNode> = BTreeMap::new();
    for node in map.nodes.iter().filter(|node| node.kind == MapKind::Summary) {
        headed.insert(&node.id);
        left = left.saturating_sub(weight(&heading(node)) + 1);
    }
    let mut full = false;
    for node in held(&map) {
        let mut path = vec![];
        let mut next = node.parent.as_deref();
        while let Some(id) = next && !headed.contains(id) && !path.contains(&id) {
            path.push(id);
            next = by_id.get(id).and_then(|node| node.parent.as_deref());
        }
        let leading = path.iter().filter_map(|id| by_id.get(id)).map(|node| weight(&heading(node)) + 1).sum::<usize>();
        let bytes = leading + weight(node) + 1;
        if !full && bytes <= left {
            left -= bytes;
            headed.extend(path);
            headed.insert(&node.id);
            head.insert(node.id.clone(), node.clone());
            continue;
        }
        if !full && head.is_empty() && let Ok((start, rest)) = detail(node.clone(), left.saturating_sub(leading)) {
            head.insert(node.id.clone(), start);
            tail.insert(node.id.clone(), rest);
        } else {
            tail.insert(node.id.clone(), node.clone());
        }
        full = true;
    }
    if head.is_empty() || tail.is_empty() { return Err(Box::new(map)); }
    let rest = further_map(&map, tail);
    let mut start = further_map(&map, head);
    if start.nodes.iter().any(|node| node.id == map.selected) { start.selected.clone_from(&map.selected); }
    start.actions = map.actions;
    Ok((start, rest))
}

fn detail(mut node: MapNode, room: usize) -> Result<(MapNode, MapNode), Box<MapNode>> {
    let mut blocks = std::mem::take(&mut node.blocks);
    let diff = node.diff.take();
    let mut rest = heading(&node);
    let mut left = room.saturating_sub(weight(&node) + LEAST);
    let mut tail = blocks.split_off(leading(&blocks, &mut left));
    if !tail.is_empty() {
        let first = tail.remove(0);
        match block(first, left) {
            Ok((head, more)) => {
                blocks.push(head);
                tail.insert(0, more);
            }
            Err(first) => tail.insert(0, *first),
        }
        if blocks.is_empty() {
            node.blocks = tail;
            node.diff = diff;
            return Err(Box::new(node));
        }
        node.blocks = blocks;
        rest.blocks = tail;
        rest.diff = diff;
        return Ok((node, rest));
    }
    let Some(MapDiff { label, mut lines }) = diff else {
        node.blocks = blocks;
        return Err(Box::new(node));
    };
    left = left.saturating_sub(weight(&label) + LEAST);
    let more: Vec<MapDiffLine> = lines.split_off(leading(&lines, &mut left));
    if lines.is_empty() && blocks.is_empty() || more.is_empty() {
        node.blocks = blocks;
        node.diff = Some(MapDiff { label, lines: lines.into_iter().chain(more).collect() });
        return Err(Box::new(node));
    }
    rest.diff = Some(MapDiff { label: label.clone(), lines: more });
    node.blocks = blocks;
    node.diff = (!lines.is_empty()).then_some(MapDiff { label, lines });
    Ok((node, rest))
}

fn block(block: MapBlock, room: usize) -> Result<(MapBlock, MapBlock), Box<MapBlock>> {
    let mut left = room.saturating_sub(LEAST);
    match block {
        MapBlock::Text { text: said, mark } => match text(&said, left) {
            Some((head, rest)) => Ok((MapBlock::Text { text: head, mark: mark.clone() }, MapBlock::Text { text: rest, mark })),
            None => Err(Box::new(MapBlock::Text { text: said, mark })),
        },
        MapBlock::Facts { mut items } => {
            let n = leading(&items, &mut left);
            if n == 0 { return Err(Box::new(MapBlock::Facts { items })); }
            let rest = items.split_off(n);
            Ok((MapBlock::Facts { items }, MapBlock::Facts { items: rest }))
        }
        MapBlock::Lines { label, mut lines } => {
            let n = leading(&lines, &mut left);
            if n == 0 { return Err(Box::new(MapBlock::Lines { label, lines })); }
            let rest = lines.split_off(n);
            Ok((MapBlock::Lines { label: label.clone(), lines }, MapBlock::Lines { label, lines: rest }))
        }
        MapBlock::Table { label, mut rows } => {
            let n = leading(&rows, &mut left);
            if n < 2 { return Err(Box::new(MapBlock::Table { label, rows })); }
            let columns = rows[0].clone();
            let rest = std::iter::once(columns).chain(rows.split_off(n)).collect();
            Ok((MapBlock::Table { label: label.clone(), rows }, MapBlock::Table { label, rows: rest }))
        }
        block => Err(Box::new(block)),
    }
}

/// The bytes a character takes inside a JSON text.
fn escaped(c: char) -> usize {
    match c {
        '"' | '\\' | '\n' | '\r' | '\t' | '\u{8}' | '\u{c}' => 2,
        c if (c as u32) < 0x20 => 6,
        c => c.len_utf8(),
    }
}

fn width(text: &str) -> usize {
    text.chars().map(escaped).sum()
}

/// Whether `c` is drawn on the character before it, so a break never parts them.
fn joins(c: char) -> bool {
    matches!(c as u32, 0x300..=0x36F | 0x1AB0..=0x1AFF | 0x20D0..=0x20FF | 0x200D | 0xFE00..=0xFE0F | 0x1F3FB..=0x1F3FF)
}

/// A block of code open where a text may break: the line that opens it and the one that closes it.
struct Fence<'a> {
    open: &'a str,
    close: String,
    mark: char,
    run: usize,
    /// Where its code starts.
    from: usize,
}

impl<'a> Fence<'a> {
    fn opened(line: &'a str, from: usize) -> Option<Self> {
        let bare = line.trim_start();
        let mark = bare.chars().next().filter(|mark| matches!(mark, '`' | '~'))?;
        let run = bare.chars().take_while(|c| *c == mark).count();
        if run < 3 || mark == '`' && bare[run..].contains('`') { return None; }
        let indent = &line[..line.len() - bare.len()];
        Some(Self { open: line, close: format!("{indent}{}", mark.to_string().repeat(run)), mark, run, from })
    }

    fn closes(&self, line: &str) -> bool {
        let bare = line.trim();
        bare.chars().count() >= self.run && bare.chars().all(|c| c == self.mark)
    }

    /// The bytes closing it takes at a break.
    fn cost(&self) -> usize {
        width(&self.close) + 2
    }
}

fn is_rule_of_table(line: &str) -> bool {
    let line = line.trim();
    line.contains('-') && line.contains('|') && line.chars().all(|c| matches!(c, '|' | '-' | ':' | ' ' | '\t'))
}

/// Divides a Markdown text where `room` bytes of JSON end: before a paragraph; else inside a block
/// of code or a table, which the rest opens again; else inside a line, never inside a character.
pub(super) fn text(text: &str, room: usize) -> Option<(String, String)> {
    if room < LEAST { return None; }
    let mut fence: Option<Fence<'_>> = None;
    let mut table: Option<(&str, usize)> = None;
    let mut paragraph: Option<(usize, usize)> = None;
    let mut line_break: Option<(usize, usize, String, String)> = None;
    let (mut at, mut used, mut blank) = (0, 0, false);
    let mut inside = None;
    let mut lines = text.split_inclusive('\n').peekable();
    while let Some(line) = lines.next() {
        let closing = fence.as_ref().map_or(0, Fence::cost);
        let reopened = |fence: &Option<Fence<'_>>, table: &Option<(&str, usize)>| match (fence, table) {
            (Some(fence), _) if width(fence.open) <= room / 4 => (fence.close.clone(), fence.open.to_owned()),
            (Some(fence), _) => (fence.close.clone(), format!("{}\n", fence.close)),
            (None, Some((header, _))) if width(header) <= room / 4 => (String::new(), (*header).to_owned()),
            _ => (String::new(), String::new()),
        };
        if at > 0 && used + closing <= room {
            let ends = fence.as_ref().is_some_and(|fence| at <= fence.from || fence.closes(line));
            let heads = table.as_ref().is_some_and(|(_, from)| at <= *from);
            if fence.is_none() && blank && !line.trim().is_empty() {
                paragraph = Some((at, used));
            } else if !ends && !heads {
                let (close, open) = reopened(&fence, &table);
                line_break = Some((at, used, close, open));
            }
        }
        let bytes = width(line);
        if used + bytes + closing > room {
            let (close, open) = reopened(&fence, &table);
            inside = inside_line(line, room.saturating_sub(used + closing)).map(|within| (at + within, close, if table.is_some() { String::new() } else { open }));
            break;
        }
        match &fence {
            Some(open) => if at >= open.from && open.closes(line) { fence = None; },
            None => fence = Fence::opened(line, at + line.len()),
        }
        if fence.is_some() || line.trim().is_empty() || !line.contains('|') {
            table = None;
        } else if table.is_none() && let Some(rule) = lines.peek().filter(|rule| is_rule_of_table(rule)) {
            let end = at + line.len() + rule.len();
            table = Some((&text[at..end], end));
        }
        used += bytes;
        at += line.len();
        blank = line.trim().is_empty();
    }
    let most = room / 2;
    let paragraph_cut = |at: usize| (text[..at].trim_end_matches(['\n', '\r']).to_owned(), text[at..].to_owned());
    let closed = |at: usize, close: String, open: String| {
        let mut head = text[..at].to_owned();
        if !close.is_empty() {
            if !head.ends_with('\n') { head.push('\n'); }
            head.push_str(&close);
        }
        (head, format!("{open}{}", &text[at..]))
    };
    match (paragraph, line_break, inside) {
        (Some((at, used)), _, _) if used >= most => Some(paragraph_cut(at)),
        (_, Some((at, used, close, open)), _) if used >= most => Some(closed(at, close, open)),
        (_, _, Some((at, close, open))) if at > 0 => Some(closed(at, close, open)),
        (Some((at, _)), _, _) => Some(paragraph_cut(at)),
        (_, Some((at, _, close, open)), _) => Some(closed(at, close, open)),
        _ => None,
    }
}

/// How many bytes of `line` fit in `room`, up to the last space near the limit when there is one.
/// Only a letter that takes more than a whole answer is parted from its marks.
fn inside_line(line: &str, room: usize) -> Option<usize> {
    let mut used = 0;
    let (mut end, mut fits, mut space) = (0, 0, None);
    let mut after_joiner = false;
    for (at, c) in line.char_indices() {
        if at > 0 && !joins(c) && !after_joiner {
            end = at;
            if line[..at].ends_with([' ', '\t']) { space = Some(at); }
        }
        fits = at;
        used += escaped(c);
        if used > room { break; }
        after_joiner = c == '\u{200D}';
    }
    if end == 0 && room >= LEAST { end = fits; }
    let end = space.filter(|space| end - space <= SPACE).unwrap_or(end);
    (end > 0).then_some(end)
}
