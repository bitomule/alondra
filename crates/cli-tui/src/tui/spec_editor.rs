//! The editor of a node of the map, drawn inside the map: the tree stays on the left and the right
//! side says where the node lives, explains its spec and holds the fields of its form. A scenario's
//! steps are rows in the lanes the map shows them in, so no Gherkin keyword is ever typed.
use super::palette::{ACCENT, DIM, TEXT};
use super::input::TextInput;
use super::md::{self, str_width, Block, Kind};
use alondra_view_model::{Field, FieldKind, Form, Item, MapBlock, MapKind, MapNode, SheetLaneKind, SpecMap, View};
use ratatui::layout::{Position, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;
use serde_json::{Map, Value};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lane {
    Given,
    When,
    Then,
}

impl Lane {
    const ALL: [Lane; 3] = [Lane::Given, Lane::When, Lane::Then];

    fn keyword(self) -> &'static str {
        match self {
            Lane::Given => "Given",
            Lane::When => "When",
            Lane::Then => "Then",
        }
    }

    fn of(word: &str) -> Option<Lane> {
        Lane::ALL.into_iter().find(|lane| lane.keyword() == word)
    }

    fn kind(self) -> SheetLaneKind {
        match self {
            Lane::Given => SheetLaneKind::Given,
            Lane::When => SheetLaneKind::When,
            Lane::Then => SheetLaneKind::Then,
        }
    }

    fn fallback(self) -> &'static str {
        match self {
            Lane::Given => tr!("Given", "Partiendo de"),
            Lane::When => tr!("When", "Cuando"),
            Lane::Then => tr!("Then", "Entonces"),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct StepRow {
    pub lane: Lane,
    pub text: String,
    /// The lines of a table that go with the step, kept as they were.
    pub table: Vec<String>,
}

/// The steps of a scenario as rows, and the lines after the last step that are not a step's table.
fn parse_steps(text: &str) -> (Vec<StepRow>, Vec<String>) {
    let mut rows: Vec<StepRow> = vec![];
    let mut tail = vec![];
    let mut lane = Lane::Given;
    for line in text.lines() {
        let trimmed = line.trim();
        let (word, rest) = trimmed.split_once(' ').unwrap_or((trimmed, ""));
        if tail.is_empty() && (Lane::of(word).is_some() || matches!(word, "And" | "But")) {
            lane = Lane::of(word).unwrap_or(lane);
            rows.push(StepRow { lane, text: rest.trim().to_owned(), table: vec![] });
        } else if tail.is_empty() && trimmed.starts_with('|') && !rows.is_empty() {
            rows.last_mut().expect("a step before its table").table.push(line.to_owned());
        } else if !trimmed.is_empty() || !tail.is_empty() {
            tail.push(line.to_owned());
        }
    }
    (rows, tail)
}

fn steps_text(rows: &[StepRow], tail: &[String]) -> String {
    let mut lines = vec![];
    let mut previous = None;
    for row in rows {
        let keyword = if previous == Some(row.lane) { "And" } else { row.lane.keyword() };
        previous = Some(row.lane);
        lines.push(format!("{keyword} {}", row.text));
        lines.extend(row.table.iter().cloned());
    }
    lines.extend(tail.iter().cloned());
    lines.join("\n")
}

#[derive(Clone, Debug)]
pub enum Edit {
    Text { id: String, label: String, help: Option<String>, value: String },
    Toggle { id: String, label: String, help: Option<String>, on: bool },
    Steps { id: String, label: String, help: Option<String>, rows: Vec<StepRow>, tail: Vec<String> },
    Mermaid { id: String, label: String, help: Option<String>, value: String },
    Fixed { id: String, value: Value },
}

impl Edit {
    fn id(&self) -> &str {
        match self {
            Edit::Text { id, .. } | Edit::Toggle { id, .. } | Edit::Steps { id, .. } | Edit::Mermaid { id, .. } | Edit::Fixed { id, .. } => id,
        }
    }

    fn of(field: &Field) -> Edit {
        let (id, label, help) = (field.id.clone(), field.label.clone(), field.help.clone());
        let text = field.value.as_str().unwrap_or_default().to_owned();
        match &field.kind {
            FieldKind::Text { .. } | FieldKind::Multiline { .. } | FieldKind::Lines { .. } => Edit::Text { id, label, help, value: text },
            FieldKind::Toggle => Edit::Toggle { id, label, help, on: field.value.as_bool().unwrap_or(false) },
            FieldKind::Steps { .. } => {
                let (rows, tail) = parse_steps(&text);
                Edit::Steps { id, label, help, rows, tail }
            }
            FieldKind::Mermaid { .. } => Edit::Mermaid { id, label, help, value: text },
            _ => Edit::Fixed { id, value: field.value.clone() },
        }
    }

    fn value(&self) -> Value {
        match self {
            Edit::Text { value, .. } | Edit::Mermaid { value, .. } => Value::String(value.clone()),
            Edit::Toggle { on, .. } => Value::Bool(*on),
            Edit::Steps { rows, tail, .. } => Value::String(steps_text(rows, tail)),
            Edit::Fixed { value, .. } => value.clone(),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Pos {
    Field(usize),
    Step(usize, usize),
}

pub struct Typing {
    pub input: TextInput,
    /// A row added a moment ago: leaving it empty takes it away again.
    pub fresh: bool,
}

#[derive(Clone, Copy, Debug)]
pub enum EditorKey {
    Next,
    Prev,
    Edit,
    Add,
    Remove,
    Up,
    Down,
    Toggle,
    Save,
    Leave,
}

pub struct Editor {
    /// The view of the form; what it loads from.
    pub key: String,
    pub node: String,
    /// What the editor is of when it is not the node itself: «Diagrama “Refund flow”».
    pub extra: Option<String>,
    pub title: String,
    pub submit: Option<alondra_view_model::Action>,
    pub epoch: String,
    pub fields: Vec<Edit>,
    original: Map<String, Value>,
    pub at: usize,
    pub typing: Option<Typing>,
    pub refused: Option<(String, String)>,
    lanes: Vec<(SheetLaneKind, String)>,
    top: usize,
}

impl Editor {
    pub fn loading(key: &str, node: &MapNode, extra: Option<String>) -> Editor {
        let lanes = node.blocks.iter().find_map(|block| match block {
            MapBlock::Steps { lanes } => Some(lanes.iter().map(|lane| (lane.kind, lane.label.clone())).collect()),
            _ => None,
        });
        Editor { key: key.to_owned(), node: node.id.clone(), extra, title: node.title.clone(), submit: None, epoch: String::new(), fields: vec![], original: Map::new(), at: 0, typing: None, refused: None, lanes: lanes.unwrap_or_default(), top: 0 }
    }

    pub fn loaded(&self) -> bool {
        self.submit.is_some()
    }

    /// The form arrived: its fields become what is edited.
    pub fn fill(&mut self, view: &View) -> bool {
        let Some(form) = view.sections.iter().flat_map(|section| &section.items).find_map(|item| match item {
            Item::Form(form) => Some(form),
            _ => None,
        }) else {
            return false;
        };
        self.fill_from(form, view);
        true
    }

    fn fill_from(&mut self, form: &Form, view: &View) {
        self.fields = form.fields.iter().map(Edit::of).collect();
        self.original = self.values();
        self.submit = Some(form.submit.clone());
        self.epoch = view.data_epoch.clone();
    }

    pub fn values(&self) -> Map<String, Value> {
        self.fields.iter().map(|edit| (edit.id().to_owned(), edit.value())).collect()
    }

    pub fn dirty(&self) -> bool {
        self.loaded() && self.values() != self.original
    }

    pub fn positions(&self) -> Vec<Pos> {
        let mut out = vec![];
        for (index, edit) in self.fields.iter().enumerate() {
            match edit {
                Edit::Steps { rows, .. } if !rows.is_empty() => out.extend((0..rows.len()).map(|row| Pos::Step(index, row))),
                Edit::Fixed { .. } => {}
                _ => out.push(Pos::Field(index)),
            }
        }
        out
    }

    pub fn current(&self) -> Option<Pos> {
        self.positions().get(self.at).copied()
    }

    pub fn step(&mut self, delta: isize) {
        let last = self.positions().len().saturating_sub(1) as isize;
        self.at = (self.at as isize + delta).clamp(0, last.max(0)) as usize;
    }

    fn lane_label(&self, lane: Lane) -> String {
        self.lanes.iter().find(|(kind, _)| *kind == lane.kind()).map_or_else(|| lane.fallback().to_owned(), |(_, label)| label.clone())
    }

    fn rows_of(&mut self, field: usize) -> Option<&mut Vec<StepRow>> {
        match self.fields.get_mut(field)? {
            Edit::Steps { rows, .. } => Some(rows),
            _ => None,
        }
    }

    /// `a`: a row under the selected one, in its lane, ready to be typed; on an empty list of steps, the first one.
    pub fn add(&mut self) {
        let Some(pos) = self.current() else { return };
        let (field, row, lane) = match pos {
            Pos::Step(field, row) => (field, row + 1, self.rows_of(field).and_then(|rows| rows.get(row)).map_or(Lane::Given, |step| step.lane)),
            Pos::Field(field) if matches!(self.fields[field], Edit::Steps { .. }) => (field, 0, Lane::Given),
            _ => return,
        };
        let at = self.positions().iter().position(|candidate| *candidate == pos).unwrap_or(0);
        if let Some(rows) = self.rows_of(field) {
            rows.insert(row.min(rows.len()), StepRow { lane, text: String::new(), table: vec![] });
        }
        self.at = match pos {
            Pos::Step(..) => at + 1,
            Pos::Field(_) => self.positions().iter().position(|candidate| *candidate == Pos::Step(field, 0)).unwrap_or(at),
        };
        self.typing = Some(Typing { input: TextInput::default(), fresh: true });
    }

    pub fn remove(&mut self) {
        if let Some(Pos::Step(field, row)) = self.current()
            && let Some(rows) = self.rows_of(field)
        {
            rows.remove(row);
            let last = self.positions().len().saturating_sub(1);
            self.at = self.at.min(last);
        }
    }

    /// `J` and `K`: the selected row swaps places with the one beside it in the same lane.
    pub fn shift(&mut self, down: bool) {
        let Some(Pos::Step(field, row)) = self.current() else { return };
        let Some(rows) = self.rows_of(field) else { return };
        let other = if down { row + 1 } else { row.wrapping_sub(1) };
        if other >= rows.len() || rows[other].lane != rows[row].lane {
            return;
        }
        let (a, b) = (rows[row].text.clone(), rows[other].text.clone());
        rows[row].text = b;
        rows[other].text = a;
        let tables = (rows[row].table.clone(), rows[other].table.clone());
        rows[row].table = tables.1;
        rows[other].table = tables.0;
        self.at = if down { self.at + 1 } else { self.at - 1 };
    }

    pub fn toggle(&mut self) {
        if let Some(Pos::Field(field)) = self.current()
            && let Some(Edit::Toggle { on, .. }) = self.fields.get_mut(field)
        {
            *on = !*on;
        }
    }

    pub fn begin(&mut self) {
        let text = match self.current() {
            Some(Pos::Field(field)) => match &self.fields[field] {
                Edit::Text { value, .. } | Edit::Mermaid { value, .. } => value.clone(),
                _ => return,
            },
            Some(Pos::Step(field, row)) => match self.rows_of(field).and_then(|rows| rows.get(row)) {
                Some(step) => step.text.clone(),
                None => return,
            },
            None => return,
        };
        self.typing = Some(Typing { input: TextInput::with(&text), fresh: false });
    }

    /// Enter in a text: what was typed stays in its place.
    pub fn commit(&mut self) {
        let Some(typing) = self.typing.take() else { return };
        let text = typing.input.text();
        match self.current() {
            Some(Pos::Field(field)) => match &mut self.fields[field] {
                Edit::Text { value, .. } | Edit::Mermaid { value, .. } => *value = text,
                _ => {}
            },
            Some(Pos::Step(field, row)) => {
                if let Some(step) = self.rows_of(field).and_then(|rows| rows.get_mut(row)) {
                    step.text = text.trim().to_owned();
                }
                if typing.fresh && self.text_of_row(field, row).is_some_and(str::is_empty) {
                    self.remove();
                }
            }
            None => {}
        }
    }

    fn text_of_row(&mut self, field: usize, row: usize) -> Option<&str> {
        self.rows_of(field).and_then(|rows| rows.get(row)).map(|step| step.text.as_str())
    }

    /// Esc in a text: a row added a moment ago goes away, anything else keeps what it had.
    pub fn cancel(&mut self) {
        let Some(typing) = self.typing.take() else { return };
        if typing.fresh {
            self.remove();
        }
    }

    pub fn refuse(&mut self, field: &str, message: &str) {
        self.refused = Some((field.to_owned(), message.to_owned()));
    }
}

/// `billing · posee src/billing/** › Partial refunds › Two refunds at the same time`: where the node
/// lives, from its component, what the component owns and the nodes between.
pub fn path_of(map: &SpecMap, node: &str, extra: Option<&str>) -> String {
    let mut chain: Vec<&MapNode> = vec![];
    let mut at = map.node(node);
    while let Some(found) = at {
        chain.push(found);
        at = found.parent.as_deref().and_then(|parent| map.node(parent));
    }
    chain.reverse();
    let under_a_component = chain.iter().any(|node| node.kind == MapKind::Component);
    let mut parts: Vec<String> = vec![];
    for node in chain.iter().filter(|node| node.kind != MapKind::Summary && (node.kind != MapKind::Group || !under_a_component)) {
        if node.kind == MapKind::Group && node.id == "components" {
            continue;
        }
        let owns = (node.kind == MapKind::Component).then(|| owns_of(node)).flatten();
        parts.push(match owns {
            Some(owns) => format!("{} · {owns}", node.title),
            None => node.title.clone(),
        });
    }
    parts.extend(extra.map(str::to_owned));
    parts.join(" › ")
}

fn owns_of(component: &MapNode) -> Option<String> {
    component.blocks.iter().find_map(|block| match block {
        MapBlock::Facts { items } => items.iter().find(|fact| matches!(fact.label.to_lowercase().as_str(), "owns" | "posee")).map(|fact| format!("{} {}", fact.label.to_lowercase(), fact.value.replace('`', ""))),
        _ => None,
    })
}

/// The explanation of the spec the edited node belongs to.
fn explanation_of(map: &SpecMap, node: &str) -> Option<String> {
    let mut at = map.node(node);
    while let Some(found) = at {
        if found.kind == MapKind::Spec {
            return found.blocks.iter().find_map(|block| match block {
                MapBlock::Text { text, .. } if !text.trim().is_empty() => Some(text.clone()),
                _ => None,
            });
        }
        at = found.parent.as_deref().and_then(|parent| map.node(parent));
    }
    None
}

fn wrap(text: &str, width: usize, lead: &str, style: Style) -> Vec<Line<'static>> {
    let first = vec![Span::raw(lead.to_owned())];
    let rest = vec![Span::raw(" ".repeat(str_width(lead)))];
    let mut out = vec![];
    for (n, line) in text.split('\n').enumerate() {
        let lead = if n == 0 { first.clone() } else { rest.clone() };
        out.extend(md::wrap(vec![Span::styled(line.to_owned(), style)], width, lead, rest.clone()));
    }
    out
}

pub fn draw(f: &mut Frame, editor: &mut Editor, map: &SpecMap, area: Rect) {
    let width = usize::from(area.width).saturating_sub(2);
    let mut lines: Vec<Line<'static>> = vec![];
    let path = path_of(map, &editor.node, editor.extra.as_deref());
    lines.extend(wrap(&path, width, " ", Style::new().add_modifier(Modifier::BOLD)));
    if let Some(text) = explanation_of(map, &editor.node) {
        lines.push(Line::default());
        for block in md::parse(&text) {
            lines.extend(md::render(&[block], width.saturating_sub(1)).lines.into_iter().map(|line| {
                let mut spans = vec![Span::raw(" ")];
                spans.extend(line.spans.into_iter().map(|span| Span::styled(span.content, Style::new().fg(TEXT))));
                Line::from(spans)
            }));
        }
    }
    lines.push(Line::default());
    if !editor.loaded() {
        lines.push(Line::from(Span::styled(tr!(" Loading…", " Cargando…"), Style::new().fg(DIM))));
        f.render_widget(Paragraph::new(lines), area);
        return;
    }
    let positions = editor.positions();
    let selected = positions.get(editor.at).copied();
    let mut selected_line = 0;
    let mut cursor: Option<(usize, usize)> = None;
    let typing = editor.typing.as_ref();
    let refused = editor.refused.clone();
    for (index, edit) in editor.fields.iter().enumerate() {
        let (label, help, value_lines): (String, Option<String>, Vec<(Pos, Vec<Line<'static>>)>) = match edit {
            Edit::Text { label, help, value, .. } | Edit::Mermaid { label, help, value, .. } => {
                let here = Pos::Field(index);
                let shown = match typing.filter(|_| selected == Some(here)) {
                    Some(typing) => typing.input.text(),
                    None => value.clone(),
                };
                (label.clone(), help.clone(), vec![(here, wrap(&shown, width.saturating_sub(2), "   ", Style::new()))])
            }
            Edit::Toggle { label, help, on, .. } => {
                let mark = if *on { tr!("[x] yes", "[x] sí") } else { tr!("[ ] no", "[ ] no") };
                (label.clone(), help.clone(), vec![(Pos::Field(index), vec![Line::from(Span::raw(format!("   {mark}")))])])
            }
            Edit::Steps { label, help, rows, tail, .. } => {
                let column = Lane::ALL.iter().map(|lane| str_width(&editor.lane_label(*lane))).max().unwrap_or(0);
                let mut shown = vec![];
                for (row, step) in rows.iter().enumerate() {
                    let here = Pos::Step(index, row);
                    let first = row == 0 || rows[row - 1].lane != step.lane;
                    let label = if first { editor.lane_label(step.lane) } else { String::new() };
                    let text = match typing.filter(|_| selected == Some(here)) {
                        Some(typing) => typing.input.text(),
                        None => step.text.clone(),
                    };
                    let lead = format!("   {label:<column$}  ");
                    let mut body = wrap(&text, width.saturating_sub(str_width(&lead)), &lead, Style::new());
                    for table in &step.table {
                        body.push(Line::from(Span::styled(format!("{}{table}", " ".repeat(str_width(&lead))), Style::new().fg(DIM))));
                    }
                    shown.push((here, body));
                }
                if rows.is_empty() {
                    shown.push((Pos::Field(index), vec![Line::from(Span::styled(format!("   {}", tr!("no steps · a adds one", "sin pasos · a añade uno")), Style::new().fg(DIM)))]));
                }
                for line in tail {
                    shown.push((Pos::Field(usize::MAX), vec![Line::from(Span::styled(format!("   {line}"), Style::new().fg(DIM)))]));
                }
                (label.clone(), help.clone(), shown)
            }
            Edit::Fixed { .. } => continue,
        };
        lines.push(Line::from(Span::styled(format!(" {label}"), Style::new().fg(ACCENT).add_modifier(Modifier::BOLD))));
        for (pos, body) in value_lines {
            let chosen = selected == Some(pos);
            if chosen {
                selected_line = lines.len();
            }
            for (n, mut line) in body.into_iter().enumerate() {
                if chosen {
                    if let Some(lead) = line.spans.first_mut() {
                        *lead = Span::styled("▌", Style::new().fg(ACCENT));
                    }
                    line = line.style(Style::new().bg(Color::Indexed(236)));
                    if n == 0 && editor.typing.is_some() {
                        cursor = Some((lines.len(), 0));
                    }
                }
                lines.push(line);
            }
        }
        if let Edit::Mermaid { value, .. } = edit
            && !value.trim().is_empty()
        {
            let drawn = md::render(&[Block::of_sheet(Kind::Diagram, 0, value.trim_end())], width.saturating_sub(2));
            lines.extend(drawn.lines.into_iter().map(|line| {
                let mut spans = vec![Span::raw("   ")];
                spans.extend(line.spans);
                Line::from(spans)
            }));
        }
        if let Some((_, message)) = refused.as_ref().filter(|(field, _)| field == edit.id()) {
            lines.extend(wrap(message, width, " ⚠ ", Style::new().fg(Color::Yellow)));
        } else if let Some(help) = help.filter(|_| selected.is_some_and(|pos| matches!(pos, Pos::Field(at) if at == index) || matches!(pos, Pos::Step(at, _) if at == index))) {
            lines.extend(wrap(&help, width, "   ", Style::new().fg(DIM)));
        }
    }
    if let Some((_, message)) = refused.filter(|(field, _)| !editor.fields.iter().any(|edit| edit.id() == field)) {
        lines.extend(wrap(&message, width, " ⚠ ", Style::new().fg(Color::Yellow)));
    }
    let height = usize::from(area.height);
    if selected_line < editor.top {
        editor.top = selected_line.saturating_sub(1);
    } else if selected_line + 2 >= editor.top + height {
        editor.top = (selected_line + 3).saturating_sub(height);
    }
    editor.top = editor.top.min(lines.len().saturating_sub(height));
    let top = editor.top;
    if let Some((line, _)) = cursor.filter(|(line, _)| *line >= top && *line < top + height) {
        let column = editor.typing.as_ref().map_or(0, |typing| {
            let (_, (_, column)) = typing.input.layout(usize::MAX / 2);
            column
        });
        f.set_cursor_position(Position { x: area.x + 3 + column as u16 + editor_lead(editor), y: area.y + (line - top) as u16 });
    }
    let visible: Vec<Line> = lines.into_iter().skip(top).take(height).collect();
    f.render_widget(Paragraph::new(visible), area);
}

/// The columns before the text of the selected row: its lane's name.
fn editor_lead(editor: &Editor) -> u16 {
    match editor.current() {
        Some(Pos::Step(..)) => (Lane::ALL.iter().map(|lane| str_width(&editor.lane_label(*lane))).max().unwrap_or(0) + 2) as u16,
        _ => 0,
    }
}

/// What the user saved and the daemon has not applied yet.
pub struct Saving {
    pub node: String,
    pub command: String,
    pub editor: Editor,
}

fn cells(line: &str) -> Vec<String> {
    let inner = line.trim().trim_start_matches('|').trim_end_matches('|');
    inner.split('|').map(|cell| cell.trim().to_owned()).collect()
}

impl Saving {
    /// The node as it will be once the save lands, marked as saving.
    pub fn detail(&self, node: &MapNode, graphics: bool) -> Vec<Block> {
        let mut shown = node.clone();
        let lanes: Vec<alondra_view_model::MapLane> = self.editor.fields.iter().find_map(|edit| match edit {
            Edit::Steps { rows, .. } => Some(rows),
            _ => None,
        }).map(|rows| {
            let mut lanes: Vec<alondra_view_model::MapLane> = vec![];
            for row in rows {
                let step = alondra_view_model::MapStep { text: row.text.clone(), mark: None, table: row.table.iter().map(|line| cells(line)).collect() };
                match lanes.last_mut().filter(|lane| lane.kind == row.lane.kind()) {
                    Some(lane) => lane.steps.push(step),
                    None => lanes.push(alondra_view_model::MapLane { kind: row.lane.kind(), label: self.editor.lane_label(row.lane), steps: vec![step] }),
                }
            }
            lanes
        }).unwrap_or_default();
        if let Some(Edit::Text { value, .. }) = self.editor.fields.iter().find(|edit| edit.id() == "title") {
            shown.title = value.clone();
        }
        match shown.blocks.iter_mut().find(|block| matches!(block, MapBlock::Steps { .. })) {
            Some(block) => *block = MapBlock::Steps { lanes },
            None if !lanes.is_empty() => shown.blocks.insert(0, MapBlock::Steps { lanes }),
            None => {}
        }
        shown.blocks.insert(0, MapBlock::Notice { text: format!("⟳ {}", tr!("saving…", "guardando…")), tone: alondra_view_model::Tone::Info, link: None });
        super::spec_map::detail_blocks(&shown, graphics)
    }
}

impl super::App {
    /// `e` on a node whose edit is a form: the editor opens on the right with the tree beside it.
    pub(super) fn open_editor(&mut self, key: &str, extra: Option<String>) -> bool {
        if !key.starts_with("task_specs:") || key.matches(':').count() < 2 {
            return false;
        }
        let Some(shell) = self.shell.as_mut() else { return false };
        let Some(view) = self.card_view.as_ref().filter(|view| view.key == shell.key) else { return false };
        let Some(node) = shell.map(view).and_then(|map| shell.map.node(map)) else { return false };
        shell.editor = Some(Editor::loading(key, node, extra));
        let key = key.to_owned();
        self.spawn(move |tx, target| {
            let result = crate::client::Client::for_target(target, std::time::Duration::from_secs(25)).views(&key, None).map_err(|error| format!("{error:#}"));
            let _ = tx.send(super::Msg::ViewCard { key, result });
        });
        true
    }

    /// The form of the editor arrived; true when it was the editor's.
    pub(super) fn editor_view_arrived(&mut self, key: &str, view: &View) -> bool {
        let Some(shell) = self.shell.as_mut() else { return false };
        let Some(editor) = shell.editor.as_mut().filter(|editor| editor.key == key) else { return false };
        if !editor.fill(view) {
            shell.editor = None;
            self.fail(tr!("This cannot be edited here", "Esto no se puede editar aquí"));
        }
        true
    }

    pub(super) fn editor_key(&mut self, key: EditorKey) {
        let Some(editor) = self.shell.as_mut().and_then(|shell| shell.editor.as_mut()) else { return };
        match key {
            EditorKey::Next => editor.step(1),
            EditorKey::Prev => editor.step(-1),
            EditorKey::Edit => match editor.current() {
                Some(Pos::Field(at)) if matches!(editor.fields[at], Edit::Toggle { .. }) => editor.toggle(),
                _ => editor.begin(),
            },
            EditorKey::Add => editor.add(),
            EditorKey::Remove => editor.remove(),
            EditorKey::Up => editor.shift(false),
            EditorKey::Down => editor.shift(true),
            EditorKey::Toggle => editor.toggle(),
            EditorKey::Save => self.editor_save(),
            EditorKey::Leave => self.editor_leave(),
        }
    }

    pub(super) fn editor_type_key(&mut self, key: crossterm::event::KeyEvent) {
        use crossterm::event::KeyCode;
        let Some(editor) = self.shell.as_mut().and_then(|shell| shell.editor.as_mut()) else { return };
        match key.code {
            KeyCode::Esc => editor.cancel(),
            KeyCode::Enter if !key.modifiers.intersects(crossterm::event::KeyModifiers::ALT | crossterm::event::KeyModifiers::SHIFT) => editor.commit(),
            _ => {
                if let Some(typing) = editor.typing.as_mut() {
                    typing.input.handle(key);
                }
            }
        }
    }

    fn editor_leave(&mut self) {
        let Some(editor) = self.shell.as_ref().and_then(|shell| shell.editor.as_ref()) else { return };
        if !editor.dirty() {
            self.close_editor();
            return;
        }
        let title = editor.title.clone();
        self.ask(super::Modal {
            title: trf!("Discard the changes to “{title}”?", "¿Descartar los cambios de “{title}”?"),
            body: String::new(),
            button: tr!("Discard", "Descartar").to_owned(),
            cancel: None,
            destructive: true,
            then: super::ModalThen::DiscardEditor,
        });
    }

    pub(super) fn close_editor(&mut self) {
        if let Some(shell) = self.shell.as_mut() {
            shell.editor = None;
        }
    }

    /// Saving shows the change at once, marked as saving, and sends the form; the editor comes back
    /// only if the daemon refuses.
    fn editor_save(&mut self) {
        let Some(shell) = self.shell.as_mut() else { return };
        let Some(editor) = shell.editor.take() else { return };
        let Some(submit) = editor.submit.clone() else {
            shell.editor = Some(editor);
            return;
        };
        let request = crate::client::Client::action_body(&editor.epoch, &submit.id, None, serde_json::json!({"fields": editor.values()}));
        let command = request["command_id"].as_str().unwrap_or_default().to_owned();
        let origin = super::Key(shell.key.clone());
        shell.saving = Some(Saving { node: editor.node.clone(), command, editor });
        self.submit_view_request(request, Some(super::Acting { origin, stamp: submit.stamp, hides: false, label: submit.label }));
    }

    /// The daemon answered a save: it was applied, or it was refused and the editor is open again
    /// with everything typed and the message by the field.
    pub(super) fn save_answered(&mut self, command: &str, applied: bool, field: Option<&str>, message: &str) {
        let Some(shell) = self.shell.as_mut() else { return };
        if !shell.saving.as_ref().is_some_and(|saving| saving.command == command) {
            return;
        }
        let Some(saving) = shell.saving.take() else { return };
        if !applied {
            let mut editor = saving.editor;
            editor.refuse(field.unwrap_or_default(), message);
            shell.editor = Some(editor);
        }
    }
}
