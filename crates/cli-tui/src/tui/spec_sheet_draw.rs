// implements: task-specs-screen
//! How a sheet is drawn: its fields by their name, what is to be put right beside each one, and the
//! places of the cursor, which the sheet moves by.
use alondra_spec_sheet::feature::{Kind, Phase};
use ratatui::layout::{Position, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use super::md::{self, str_width, truncate};
use super::palette::{ACCENT, DIM, TEXT};
use super::spec_colors::TABLE;
use super::spec_sheet::{spaced, step_field, Doc, Issue, Key, Pick, Row, Sheet, Start};

struct Page<'a> {
    sheet: &'a Sheet,
    issues: &'a [Issue],
    width: usize,
    lines: Vec<Line<'static>>,
    rows: Vec<Row>,
    cursor: Option<(usize, usize)>,
}

/// What each character of a line is, for the columns of the cases it names.
#[derive(Clone, Copy, PartialEq)]
enum Sign {
    Text,
    /// The `<` and `>` around a column, which the sheet does not show.
    Hidden,
    Column,
}

fn signs(value: &str, columns: &[String]) -> Vec<Sign> {
    let mut found = vec![Sign::Text; value.chars().count()];
    for column in columns.iter().filter(|column| !column.is_empty()) {
        let written = format!("<{column}>");
        for (byte, _) in value.match_indices(&written) {
            let at = value[..byte].chars().count();
            let end = at + written.chars().count() - 1;
            found[at..=end].fill(Sign::Column);
            found[at] = Sign::Hidden;
            found[end] = Sign::Hidden;
        }
    }
    found
}

/// The pieces of `text`, by characters, that fit a row of `width` columns each.
fn wrapped(text: &str, width: usize) -> Vec<(usize, usize)> {
    let chars: Vec<char> = text.chars().collect();
    let mut rows = vec![];
    let mut from = 0;
    while from < chars.len() {
        let mut used = 0;
        let mut to = from;
        while to < chars.len() && used + md::char_width(chars[to]) <= width.max(2) {
            used += md::char_width(chars[to]);
            to += 1;
        }
        if to < chars.len()
            && let Some(space) = chars[from..to].iter().rposition(|c| *c == ' ')
            && space > 0
        {
            to = from + space + 1;
        }
        let to = to.max(from + 1);
        rows.push((from, to));
        from = to;
    }
    if rows.is_empty() {
        rows.push((0, 0));
    }
    rows
}

impl Page<'_> {
    fn blank(&mut self) {
        self.lines.push(Line::default());
    }

    fn heading(&mut self, text: &str) {
        self.lines.push(Line::from(Span::styled(format!(" {text}"), Style::new().fg(TEXT).add_modifier(Modifier::BOLD))));
    }

    fn note(&mut self, text: &str, style: Style) {
        for (from, to) in wrapped(text, self.width.saturating_sub(4)) {
            let piece: String = text.chars().skip(from).take(to - from).collect();
            self.lines.push(Line::from(Span::styled(format!("   {piece}"), style)));
        }
    }

    fn signs(&self, key: Key, value: &str) -> Vec<Sign> {
        let columns = match (key, self.sheet.element().and_then(|element| element.examples.as_ref())) {
            (Key::Step(_), Some(examples)) => examples.table.rows.first().map(|row| row.cells.clone()).unwrap_or_default(),
            _ => vec![],
        };
        signs(value, &columns)
    }

    /// A place the cursor writes in, in as many rows as it takes.
    fn input(&mut self, key: Key, prefix: &str, hint: &str, style: Style) {
        let value = self.sheet.value(key).unwrap_or_default();
        let indent = str_width(prefix) + 3;
        let marker = if key == self.sheet.key { "›" } else { " " };
        let space = self.width.saturating_sub(indent + 1);
        if value.is_empty() {
            let hint = if hint.is_empty() { String::new() } else { truncate(&format!("‹{hint}›"), space) };
            let y = self.lines.len();
            self.lines.push(Line::from(vec![Span::styled(format!(" {marker}{prefix} "), Style::new().fg(ACCENT)), Span::styled(hint, Style::new().fg(DIM))]));
            self.place(Row { key, from: 0, to: 0, x: indent, y });
            return;
        }
        let signs = self.signs(key, &value);
        for (n, (from, to)) in wrapped(&value, space).into_iter().enumerate() {
            let lead = if n == 0 { format!(" {marker}{prefix} ") } else { " ".repeat(indent) };
            let y = self.lines.len();
            let mut pieces: Vec<(String, Sign)> = vec![];
            for (c, sign) in value.chars().zip(&signs).skip(from).take(to - from).filter(|(_, sign)| **sign != Sign::Hidden) {
                match pieces.last_mut() {
                    Some((piece, same)) if same == sign => piece.push(c),
                    _ => pieces.push((c.to_string(), *sign)),
                }
            }
            let mut spans = vec![Span::styled(lead, Style::new().fg(ACCENT))];
            spans.extend(pieces.into_iter().map(|(piece, sign)| Span::styled(piece, if sign == Sign::Column { style.fg(TABLE) } else { style })));
            self.lines.push(Line::from(spans));
            let last = to >= value.chars().count();
            self.place(Row { key, from, to: if last { to } else { to - 1 }, x: indent, y });
        }
    }

    fn place(&mut self, row: Row) {
        if row.key == self.sheet.key && self.sheet.col >= row.from && self.sheet.col <= row.to {
            let text = self.sheet.value(row.key).unwrap_or_default();
            let signs = self.signs(row.key, &text);
            let before = text.chars().zip(signs).skip(row.from).take(self.sheet.col - row.from).filter(|(_, sign)| *sign != Sign::Hidden);
            let width = str_width(&before.map(|(c, _)| c).collect::<String>());
            self.cursor = Some((row.x + width, row.y));
        }
        self.rows.push(row);
    }

    /// A line that is not written in: a list to choose from, a `+` or a way out.
    fn button(&mut self, key: Key, prefix: &str, text: &str, style: Style) {
        let selected = key == self.sheet.key;
        let marker = if selected { "›" } else { " " };
        let y = self.lines.len();
        let style = if selected { style.add_modifier(Modifier::BOLD | Modifier::UNDERLINED) } else { style };
        let text = truncate(text, self.width.saturating_sub(str_width(prefix) + 4));
        self.lines.push(Line::from(vec![Span::styled(format!(" {marker}{prefix} "), Style::new().fg(ACCENT)), Span::styled(text, style)]));
        self.place(Row { key, from: 0, to: 0, x: str_width(prefix) + 3, y });
    }

    fn problems(&mut self, field: u16) {
        self.problems_where(|issue| issue.field == field);
    }

    fn problems_where(&mut self, mine: impl Fn(&Issue) -> bool) {
        for (n, issue) in self.issues.iter().enumerate().filter(|(_, issue)| mine(issue)) {
            self.note(&format!("⚠ {}", issue.said), Style::new().fg(Color::Yellow));
            for (at, (label, _)) in issue.fixes.iter().enumerate() {
                self.button(Key::Fix(n, at), "  →", label, Style::new().fg(TEXT));
            }
        }
    }

    fn table(&mut self, rows: &[Vec<String>], key: impl Fn(usize, usize) -> Option<Key>) {
        let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
        if columns == 0 {
            return;
        }
        let room = (self.width.saturating_sub(6 + columns * 3) / columns).max(3);
        // The cell being written needs a place for the cursor after its last character.
        let taken = |row: usize, column: usize| rows[row].get(column).map_or(0, |cell| str_width(cell)) + usize::from(key(row, column) == Some(self.sheet.key));
        let widths: Vec<usize> = (0..columns).map(|at| (0..rows.len()).map(|row| taken(row, at)).max().unwrap_or(0).clamp(3, room)).collect();
        for (at, row) in rows.iter().enumerate() {
            let y = self.lines.len();
            let mut spans = vec![Span::raw("     ")];
            let mut x = 5;
            let mut written_here = false;
            for (column, width) in widths.iter().enumerate() {
                let cell = row.get(column).map(String::as_str).unwrap_or_default();
                let key = key(at, column);
                let selected = key == Some(self.sheet.key);
                written_here |= selected;
                let skip = if selected { self.sheet.col.saturating_sub(width.saturating_sub(1)) } else { 0 };
                let shown: String = if selected { cell.chars().skip(skip).take(*width).collect() } else { truncate(cell, *width) };
                let pad = " ".repeat(width.saturating_sub(str_width(&shown)));
                let head = if matches!(key, Some(Key::Case(..))) { TABLE } else { TEXT };
                let style = if selected { Style::new().add_modifier(Modifier::UNDERLINED | Modifier::BOLD) } else if at == 0 { Style::new().fg(head).add_modifier(Modifier::BOLD) } else { Style::new().fg(TEXT) };
                if selected {
                    let width = str_width(&shown.chars().take(self.sheet.col - skip).collect::<String>());
                    self.cursor = Some((x + width, y));
                }
                spans.push(Span::styled(shown, style));
                spans.push(Span::styled(format!("{pad} │ "), Style::new().fg(DIM)));
                if let Some(key) = key {
                    self.rows.push(Row { key, from: skip, to: cell.chars().count(), x, y });
                }
                x += width + 3;
            }
            self.lines.push(Line::from(spans));
            if written_here && self.sheet.cell_error {
                self.note(tr!("A cell cannot hold bars", "Una celda no puede llevar barras"), Style::new().fg(Color::Yellow));
            }
        }
    }
}

fn label_of(phase: Phase, spec: bool) -> &'static str {
    match phase {
        Phase::Given if spec => tr!("Background", "De fondo"),
        Phase::Given => tr!("Starting from", "Partiendo de"),
        Phase::When => tr!("When", "Cuando"),
        Phase::Then => tr!("Then", "Entonces"),
    }
}

fn more(phase: Phase) -> &'static str {
    match phase {
        Phase::Given => tr!("+ another condition", "+ otra condición"),
        Phase::When => tr!("+ an action", "+ una acción"),
        Phase::Then => tr!("+ another result", "+ otro resultado"),
    }
}

fn element_page(page: &mut Page<'_>) {
    let sheet = page.sheet;
    let Some(element) = sheet.element() else { return };
    let spec = element.kind == Kind::Spec;
    if spec {
        page.heading(tr!("Explanation", "Explicación"));
        for at in 0..element.prose().len().max(1) {
            page.input(Key::Prose(at), "", tr!("what this spec is about", "de qué trata esta spec"), Style::new().fg(TEXT));
        }
        page.problems(1);
        page.blank();
    }
    let phases: &[Phase] = if spec { &[Phase::Given] } else { &[Phase::Given, Phase::When, Phase::Then] };
    for phase in phases {
        page.heading(label_of(*phase, spec));
        for (among, at) in element.steps_of(*phase).into_iter().enumerate() {
            let step = &element.steps[at];
            let hint = sheet.start.map_or("", |start| start.hint(*phase, among));
            let hint = if hint.is_empty() && sheet.start == Some(Start::Limit) { "" } else { hint };
            page.input(Key::Step(at), "•", hint, Style::new().fg(TEXT));
            if let Some(table) = &step.table {
                let rows: Vec<Vec<String>> = table.rows.iter().map(|row| row.cells.clone()).collect();
                page.table(&rows, |row, column| Some(Key::Cell(at, row, column)));
            }
            page.problems_where(|issue| issue.at == Some(Key::Step(at)));
        }
        if *phase != Phase::When || element.steps_of(*phase).is_empty() {
            page.button(Key::AddStep(*phase), "", more(*phase), Style::new().fg(DIM));
        }
        page.problems_where(|issue| issue.field == step_field(*phase) && !matches!(issue.at, Some(Key::Step(_))));
        page.blank();
    }
    if let Some(examples) = &element.examples {
        page.heading(tr!("Cases", "Casos"));
        let rows: Vec<Vec<String>> = examples.table.rows.iter().map(|row| row.cells.clone()).collect();
        page.table(&rows, |row, column| Some(Key::Case(row, column)));
        if sheet.start == Some(Start::Limit) {
            for hint in [tr!("just at the limit", "justo en el límite"), tr!("just over it", "justo por encima")] {
                page.note(&format!("‹{hint}›"), Style::new().fg(DIM));
            }
        }
        if sheet.start == Some(Start::Varied) {
            page.note(&format!("‹{}›", Start::Varied.hint(Phase::Given, 0)), Style::new().fg(DIM));
        }
        page.problems(6);
        page.blank();
    }
    if !spec {
        page.heading(tr!("How it is checked", "Cómo se comprueba"));
        let current = check_label(sheet);
        page.button(Key::Check, "", &format!("{current} ▾"), Style::new().fg(TEXT));
        page.problems(7);
        page.blank();
        if sheet.judged() {
            page.heading(tr!("What to look at", "Qué se mira"));
            for at in 0..element.values("criteria").len() {
                page.input(Key::Criteria(at), "•", tr!("what to pay attention to", "en qué hay que fijarse"), Style::new().fg(TEXT));
            }
            page.button(Key::AddCriteria, "", tr!("+ something else to look at", "+ otra cosa que mirar"), Style::new().fg(DIM));
            page.problems(8);
            page.blank();
        }
        if sheet.looks_at_files() {
            page.heading(tr!("Files to look at", "Ficheros que se miran"));
            for at in 0..element.values("evidence").len() {
                page.input(Key::Evidence(at), "•", tr!("a path or pattern", "una ruta o patrón"), Style::new().fg(TEXT));
            }
            page.button(Key::AddEvidence, "", tr!("+ another file", "+ otro fichero"), Style::new().fg(DIM));
            page.problems(9);
            page.blank();
        }
    }
    page.heading(tr!("Rests on", "Se apoya en"));
    for (at, rest) in sheet.rests().into_iter().enumerate() {
        let title = sheet.decision_title(&rest).unwrap_or(rest);
        page.button(Key::Rest(at), "•", &title, Style::new().fg(TEXT));
    }
    page.button(Key::AddRest, "", tr!("+ another decision", "+ otra decisión"), Style::new().fg(DIM));
    page.problems(10);
    let extras = sheet.extras();
    if !extras.is_empty() {
        page.blank();
        page.heading(tr!("It also has", "También tiene"));
        for extra in extras {
            page.note(&format!("· {extra}"), Style::new().fg(TEXT));
        }
        page.note(tr!("c asks the agent for the change; F2 opens it as text", "c pide el cambio al agente; F2 lo abre como texto"), Style::new().fg(DIM));
    }
}

fn check_label(sheet: &Sheet) -> String {
    let judgment = sheet.judgment();
    match judgment.as_deref() {
        Some("agent") => tr!("An agent reviews it", "Lo revisa un agente").to_owned(),
        Some("person") => tr!("A person reviews it", "Lo revisa una persona").to_owned(),
        Some("capture") => tr!("It is seen in a capture", "Se ve en una captura").to_owned(),
        Some("video") => tr!("It is seen in a video", "Se ve en un vídeo").to_owned(),
        _ => {
            let label = tr!("With automatic tests", "Con tests automáticos");
            let runner = sheet.check_tags().into_iter().chain(sheet.inherited.clone()).find(|tag| sheet.runners.contains(tag));
            match runner.filter(|_| sheet.runners.len() > 1) {
                Some(runner) => format!("{label} ({runner})"),
                None => label.to_owned(),
            }
        }
    }
}

fn machine_page(page: &mut Page<'_>) {
    let Doc::Machine(machine) = &page.sheet.doc else { return };
    page.heading(tr!("States", "Estados"));
    for (at, state) in machine.states.iter().enumerate() {
        page.input(Key::State(at), "•", tr!("a state", "un estado"), Style::new().fg(TEXT));
        let marks: Vec<&str> = [state.initial.then(|| tr!("starts here", "empieza aquí")), state.is_final.then(|| tr!("ends here", "termina aquí"))].into_iter().flatten().collect();
        if !marks.is_empty() {
            page.note(&format!("  {}", marks.join(" · ")), Style::new().fg(DIM));
        }
        page.problems_where(|issue| issue.at == Some(Key::State(at)));
    }
    page.button(Key::AddState, "", tr!("+ another state", "+ otro estado"), Style::new().fg(DIM));
    page.problems_where(|issue| issue.field == 11 && !matches!(issue.at, Some(Key::State(_))));
    page.blank();
    page.heading(tr!("What can happen", "Qué puede pasar"));
    let head = [tr!("What happens", "Qué pasa"), tr!("From", "Desde"), tr!("Ends in", "Queda en"), tr!("Only if", "Solo si")];
    let rows: Vec<Vec<String>> = std::iter::once(head.map(str::to_owned).to_vec()).chain(machine.events.iter().map(|event| {
        vec![spaced(&event.name), event.from.iter().map(|from| spaced(from)).collect::<Vec<_>>().join(", "), spaced(&event.to), event.guard.clone()]
    })).collect();
    page.table(&rows, |row, column| (row > 0).then(|| Key::Event(row - 1, column)));
    page.button(Key::AddEvent, "", tr!("+ another thing that can happen", "+ otra cosa que puede pasar"), Style::new().fg(DIM));
    page.problems(12);
    page.blank();
    page.heading(tr!("It ends up like this", "Así queda"));
    let code = format!("```mermaid\n{}\n```", machine.diagram());
    let blocks = md::parse(&code);
    for line in md::render(&blocks, page.width.saturating_sub(4)).lines {
        let mut spans = vec![Span::raw("   ")];
        spans.extend(line.spans);
        page.lines.push(Line::from(spans));
    }
}

fn pick_lines(pick: &Pick, width: usize) -> Vec<Line<'static>> {
    let mut lines = vec![Line::from(Span::styled(format!(" {}", pick.title), Style::new().add_modifier(Modifier::BOLD)))];
    if !pick.query.is_empty() {
        lines.push(Line::from(format!("   / {}", pick.query)));
    }
    let shown = pick.shown();
    for (row, at) in shown.iter().enumerate() {
        let item = &pick.items[*at];
        let marker = if row == pick.sel { "›" } else { " " };
        let mark = if pick.multi { if item.marked { "[x] " } else { "[ ] " } } else if item.current || item.marked { "● " } else { "  " };
        let note = if item.note.is_empty() { String::new() } else { format!("  ({})", item.note) };
        let style = if row == pick.sel { Style::new().add_modifier(Modifier::BOLD) } else { Style::new().fg(TEXT) };
        lines.push(Line::from(Span::styled(truncate(&format!(" {marker} {mark}{}{note}", item.label), width.saturating_sub(1)), style)));
    }
    lines
}

/// Draws the sheet in `area`, keeping the place of the cursor on screen.
pub(super) fn draw(f: &mut Frame, sheet: &mut Sheet, issues: &[Issue], notice: Option<&str>, breadcrumbs: &str, area: Rect) {
    if area.height == 0 || area.width < 8 {
        return;
    }
    let width = usize::from(area.width);
    let count = issues.len();
    let right = match count {
        0 => String::new(),
        1 => tr!("1 thing to put right", "1 cosa por arreglar").to_owned(),
        n => trf!("{n} things to put right", "{n} cosas por arreglar"),
    };
    let left = truncate(breadcrumbs, width.saturating_sub(str_width(&right) + 3));
    let pad = " ".repeat(width.saturating_sub(str_width(&left) + str_width(&right) + 2));
    let head = Line::from(vec![Span::styled(format!(" {left}{pad}"), Style::new().fg(DIM)), Span::styled(right, Style::new().fg(Color::Yellow))]);
    f.render_widget(Paragraph::new(head), Rect { height: 1, ..area });
    let body = Rect { y: area.y + 1, height: area.height.saturating_sub(1), ..area };
    let mut page = Page { sheet, issues, width, lines: vec![], rows: vec![], cursor: None };
    if let Some(notice) = notice {
        page.note(notice, Style::new().fg(Color::Yellow));
    }
    page.problems(u16::MAX);
    if !matches!(sheet.doc, Doc::Machine(_)) {
        page.heading(tr!("Title", "Título"));
        let hint = if sheet.start == Some(Start::Blank) { "" } else { tr!("a title", "un título") };
        page.input(Key::Title, "", hint, Style::new().fg(TEXT).add_modifier(Modifier::BOLD));
        if let Some(error) = &sheet.name_error {
            page.note(&format!("⚠ {error}"), Style::new().fg(Color::Yellow));
        }
        page.problems(0);
        page.blank();
    } else {
        page.heading(&spaced(&sheet.title));
        page.blank();
    }
    match &sheet.doc {
        Doc::Element(_) => element_page(&mut page),
        Doc::Decision(decision) => {
            for (n, section) in decision.sections.iter().enumerate() {
                page.heading(&section.heading);
                for line in 0..section.lines.len().max(1) {
                    page.input(Key::Section(n, line), "", "", Style::new().fg(TEXT));
                }
                page.blank();
            }
        }
        Doc::Machine(_) => machine_page(&mut page),
    }
    if let Some(at) = sheet.confirm
        && let Doc::Machine(machine) = &sheet.doc
        && let Some(state) = machine.states.get(at)
    {
        let name = spaced(&state.name);
        page.lines.insert(0, Line::from(Span::styled(trf!(" Take out “{name}” and what leads to it? ⏎ yes · Esc no", " ¿Quitar «{name}» y lo que lleva a él? ⏎ sí · Esc no"), Style::new().fg(Color::Yellow).add_modifier(Modifier::BOLD))));
        page.rows.iter_mut().for_each(|row| row.y += 1);
        page.cursor = page.cursor.map(|(x, y)| (x, y + 1));
    }
    let (lines, rows, cursor) = (page.lines, page.rows, page.cursor);
    let height = usize::from(body.height);
    let mut top = sheet.top.min(lines.len().saturating_sub(height));
    let row = rows.iter().find(|row| row.key == sheet.key).map(|row| cursor.map_or(row.y, |(_, y)| y));
    if let Some(row) = row {
        if row < top + 1 {
            top = row.saturating_sub(1);
        } else if row + 1 >= top + height {
            top = (row + 2).saturating_sub(height);
        }
    }
    if sheet.confirm.is_some() {
        top = 0;
    }
    sheet.top = top;
    sheet.width = width;
    sheet.rows = rows;
    f.render_widget(Paragraph::new(lines.into_iter().skip(top).take(height).collect::<Vec<_>>()), body);
    if let Some(pick) = &sheet.pick {
        let lines = pick_lines(pick, width);
        let tall = (lines.len() as u16).min(body.height);
        let under = Rect { y: body.y + body.height - tall, height: tall, ..body };
        f.render_widget(ratatui::widgets::Clear, under);
        f.render_widget(Paragraph::new(lines), under);
        return;
    }
    if let Some((x, y)) = cursor
        && y >= top && y < top + height && x < width
    {
        f.set_cursor_position(Position { x: body.x + x as u16, y: body.y + (y - top) as u16 });
    }
}
