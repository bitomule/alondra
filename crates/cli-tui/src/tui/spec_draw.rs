// implements: task-specs-screen
//! How the editor of spec files is drawn: the file and the state of its edit, what keeps it from
//! being written or checked, the text with its line numbers and marks, and under it what Probata
//! says about the place of the cursor.
use alondra_spec_help::Offer;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Clear, Paragraph};
use ratatui::Frame;

use super::draw::panel;
use super::md::{self, str_width, truncate};
use super::palette::{ACCENT, DIM, TEXT};
use super::spec_colors::{line_styles, Kind, Open};
use super::spec_editor::{column, width, Editor, SpecFile, LIST_ROWS};
use super::App;

const MESSAGE_ROWS: u16 = 2;

/// Every key the editor answers to, as F1 lists them.
pub(super) fn keys() -> Vec<(&'static str, &'static str)> {
    vec![
        ("←↑↓→", tr!("move the cursor", "mover el cursor")),
        ("Home / End", tr!("start or end of the line", "principio o final de la línea")),
        ("Ctrl+Home / End", tr!("start or end of the file", "principio o final del fichero")),
        ("PgUp / PgDn", tr!("a page up or down", "una página arriba o abajo")),
        ("Enter", tr!("new line with the same indent", "línea nueva con la misma sangría")),
        ("Tab", tr!("two spaces", "dos espacios")),
        ("Backspace / Del", tr!("delete", "borrar")),
        ("Ctrl+K", tr!("delete the line", "borrar la línea")),
        ("Ctrl+Z / Ctrl+Y", tr!("undo and redo", "deshacer y rehacer")),
        ("Ctrl+F", tr!("find; Enter goes to the next one", "buscar; Enter va al siguiente")),
        ("Ctrl+Space", tr!("what can be written here", "qué se puede escribir aquí")),
        ("↑↓ Enter Tab", tr!("in that list: choose and write it", "en esa lista: elegir y escribirlo")),
        ("Ctrl+G / Ctrl+B", tr!("go to the definition and back", "ir a la definición y volver")),
        ("Ctrl+N", tr!("next problem", "siguiente problema")),
        ("Ctrl+O", tr!("open another spec file", "abrir otro fichero de specs")),
        ("F2", tr!("back to the sheet", "volver a la ficha")),
        ("Ctrl+P", tr!("save and see the preview of your edit", "guardar y ver la vista previa de tu edición")),
        ("F1", tr!("these keys", "estas teclas")),
        ("Esc", tr!("close a list or a search; else save and leave", "cerrar una lista o una búsqueda; si no, guardar y salir")),
        ("Ctrl+C", tr!("save and quit Alondra", "guardar y salir de Alondra")),
    ]
}

/// The row of keys under the editor: the ones that matter now.
pub(super) fn footer(app: &App) -> Vec<(String, String)> {
    let k = |key: &str, label: &str| (key.to_owned(), label.to_owned());
    if app.spec.conflict.is_some() {
        return vec![k("1/2", tr!("choose", "elegir"))];
    }
    let Some(editor) = app.spec.editor.as_ref() else { return vec![] };
    if let Some(sheet) = editor.sheet.as_deref() {
        return sheet_footer(sheet, !editor.issues().is_empty());
    }
    if editor.picker.is_some() {
        return vec![k("↑↓", tr!("choose", "elegir")), k("⏎", tr!("open", "abrir")), k("Esc", tr!("close", "cerrar"))];
    }
    if editor.completions.is_some() {
        return vec![k("↑↓", tr!("choose", "elegir")), k("⏎/Tab", tr!("write it", "escribirlo")), k("Esc", tr!("close the list", "cerrar la lista"))];
    }
    if editor.find.is_some() {
        return vec![k("⏎", tr!("next one", "siguiente")), k("Esc", tr!("end the search", "terminar la búsqueda"))];
    }
    let mut keys = vec![k("Esc", tr!("save and back", "guardar y volver")), k("Ctrl+P", tr!("preview", "vista previa")),
        k("Ctrl+O", tr!("files", "ficheros")), k("Ctrl+F", tr!("find", "buscar")), k("Ctrl+Z", tr!("undo", "deshacer"))];
    if !editor.problems_shown().is_empty() {
        keys.push(k("Ctrl+N", tr!("next problem", "siguiente problema")));
    }
    keys
}

/// The keys of the sheet, saying what Enter does where the cursor is.
fn sheet_footer(sheet: &super::spec_sheet::Sheet, problems: bool) -> Vec<(String, String)> {
    use super::spec_sheet::Key;
    let k = |key: &str, label: &str| (key.to_owned(), label.to_owned());
    if let Some(pick) = &sheet.pick {
        let mut keys = vec![k("↑↓", tr!("choose", "elegir"))];
        if pick.multi {
            keys.push(k(tr!("Space", "Espacio"), tr!("mark", "marcar")));
            keys.push(k("⏎", tr!("done", "listo")));
        } else {
            keys.push(k("⏎", tr!("take it", "usarlo")));
        }
        keys.push(k("Esc", tr!("close", "cerrar")));
        return keys;
    }
    if sheet.confirm.is_some() {
        return vec![k("⏎", tr!("take it out", "quitar")), k("Esc", tr!("keep it", "dejarlo"))];
    }
    let enter = match sheet.key {
        Key::Cell(..) | Key::Case(..) => tr!("new row", "fila nueva"),
        Key::Check | Key::Rest(_) | Key::AddRest | Key::State(_) | Key::Event(_, 1 | 2) => tr!("open the list", "abrir la lista"),
        Key::AddStep(_) | Key::AddCriteria | Key::AddEvidence | Key::AddState | Key::AddEvent => tr!("add it", "añadirlo"),
        Key::Fix(..) => tr!("put it right", "arreglarlo"),
        Key::Title => tr!("next field", "siguiente campo"),
        _ => tr!("new line", "línea nueva"),
    };
    let mut keys = vec![k("⏎", enter), k("Tab", tr!("next field", "siguiente campo")), k("F2", tr!("text", "texto")), k("Esc", tr!("done", "listo")), k("Ctrl+Z", tr!("undo", "deshacer"))];
    if problems {
        keys.push(k("Ctrl+N", tr!("next problem", "siguiente problema")));
    }
    keys
}

/// Every key the sheet answers to, as F1 lists them.
pub(super) fn sheet_keys() -> Vec<(&'static str, &'static str)> {
    vec![
        ("←↑↓→", tr!("move the cursor", "mover el cursor")),
        ("Home / End", tr!("start or end of the line", "principio o final de la línea")),
        ("PgUp / PgDn", tr!("a page up or down", "una página arriba o abajo")),
        ("Tab / Shift+Tab", tr!("next or previous field", "campo siguiente o anterior")),
        ("Enter", tr!("new line, new row, open a list or take a way out", "línea o fila nueva, abrir una lista o arreglar")),
        ("Backspace / Del", tr!("delete; on an empty line, take it out", "borrar; en una línea vacía, quitarla")),
        ("Alt+↑↓", tr!("move the line", "mover la línea")),
        ("Ctrl+Z / Ctrl+Y", tr!("undo and redo", "deshacer y rehacer")),
        ("Ctrl+N", tr!("next thing to put right", "siguiente cosa por arreglar")),
        (tr!("Space", "Espacio"), tr!("in a list of several: mark it", "en una lista de varias: marcar")),
        ("F2", tr!("the text of the file, and back", "el texto del fichero, y volver")),
        ("Ctrl+P", tr!("save and see the preview of your edit", "guardar y ver la vista previa de tu edición")),
        ("F1", tr!("these keys", "estas teclas")),
        ("Esc", tr!("close a list; else save and leave", "cerrar una lista; si no, guardar y salir")),
        ("Ctrl+C", tr!("save and quit Alondra", "guardar y salir de Alondra")),
    ]
}

fn wrapped(text: &str, width: usize, style: Style) -> Vec<Line<'static>> {
    md::wrap(vec![Span::styled(text.to_owned(), style)], width.max(1), vec![Span::raw(" ")], vec![Span::raw(" ")])
}

fn errors(count: usize) -> String {
    match count {
        1 => tr!("1 error", "1 error").to_owned(),
        n => trf!("{n} errors", "{n} errores"),
    }
}

/// The path of the file, whether its edit differs from the specs and how many errors the project has.
fn head(editor: &Editor, app: &App, file: &SpecFile, width: usize) -> Line<'static> {
    let state = if editor.task_over() || file.too_large {
        Some(tr!("read only", "solo lectura"))
    } else if file.changed {
        Some(tr!("changed, not saved", "cambiado, sin guardar"))
    } else if app.spec.saves.iter().any(|save| save.task == editor.task && save.path == file.path) {
        Some(tr!("saving", "guardando"))
    } else if file.removed {
        Some(tr!("taken out by your edit", "quitado por tu edición"))
    } else if file.edited {
        Some(tr!("edited", "editado"))
    } else {
        None
    };
    let count = editor.problems_shown().len();
    let mut tail = vec![];
    if let Some(state) = state {
        tail.push(Span::styled(format!(" · {state}"), Style::new().fg(ACCENT)));
    }
    if count > 0 {
        tail.push(Span::styled(format!(" · ! {}", errors(count)), Style::new().fg(Color::Red).add_modifier(Modifier::BOLD)));
    } else if !editor.complete() {
        tail.push(Span::styled(format!(" · {}", tr!("loading the project…", "cargando el proyecto…")), Style::new().fg(DIM)));
    }
    let room = width.saturating_sub(2 + tail.iter().map(Span::width).sum::<usize>());
    let mut path = file.path.clone();
    if str_width(&path) > room {
        let mut chars: Vec<char> = path.chars().collect();
        while chars.len() > 1 && chars.len() + 1 > room {
            chars.remove(0);
        }
        path = format!("…{}", chars.into_iter().collect::<String>());
    }
    let mut spans = vec![Span::raw(" "), Span::styled(path, Style::new().add_modifier(Modifier::BOLD))];
    spans.extend(tail);
    Line::from(spans)
}

fn notices(editor: &Editor, file: &SpecFile, width: usize) -> Vec<Line<'static>> {
    let mut out = vec![];
    let warning = Style::new().fg(ACCENT);
    if editor.task_over() {
        out.extend(wrapped(tr!("This task has ended: its specs can only be read", "Esta tarea ha terminado: sus specs solo se pueden leer"), width, warning));
    }
    if file.too_large {
        out.extend(wrapped(tr!("This file is over 128 KiB: here it can only be read", "Este fichero pasa de 128 KiB: aquí solo se puede leer"), width, warning));
    }
    if file.stale {
        out.extend(wrapped(tr!("The original changed since you began: this edit cannot be applied", "El original ha cambiado desde que empezaste: esta edición no se puede aplicar"), width, warning));
    }
    if editor.other_probata() {
        out.extend(wrapped(&two_versions(editor), width, warning));
    }
    if let Some(reason) = &editor.reason {
        out.extend(wrapped(reason, width, warning));
    }
    out
}

fn two_versions(editor: &Editor) -> String {
    let (own, theirs) = (editor.own_probata, &editor.probata);
    trf!(
        "This terminal carries another version of Probata ({own}; Alondra, {theirs}): errors will show in the preview",
        "Esta terminal lleva otra versión de Probata ({own}; Alondra, {theirs}): los errores se verán en la vista previa"
    )
}

/// The cells of one line from the column `left` on, `room` wide, each with its colour.
fn cells(line: &str, styles: &[Style], cursor: Option<usize>, left: usize, room: usize) -> Vec<Span<'static>> {
    let mut spans: Vec<(String, Style)> = vec![];
    let mut push = |text: String, style: Style| match spans.last_mut() {
        Some((last, same)) if *same == style => last.push_str(&text),
        _ => spans.push((text, style)),
    };
    let mut at = 0;
    for (index, c) in line.chars().enumerate() {
        let wide = width(c, at);
        let end = at + wide;
        let mut style = styles.get(index).copied().unwrap_or_default();
        if cursor == Some(index) {
            style = style.add_modifier(Modifier::REVERSED);
        }
        if end > left + room {
            break;
        }
        if wide > 0 && end > left {
            let text = if c == '\t' || at < left { " ".repeat(end - at.max(left)) } else { c.to_string() };
            push(text, style);
        }
        at = end;
    }
    if cursor == Some(line.chars().count()) && at >= left && at < left + room {
        push(" ".into(), Style::new().add_modifier(Modifier::REVERSED));
    }
    spans.into_iter().map(|(text, style)| Span::styled(text, style)).collect()
}

/// Draws the text and returns where the cursor is on screen.
fn draw_text(f: &mut Frame, editor: &mut Editor, area: Rect) -> Option<(u16, u16)> {
    let Some(file) = editor.current.and_then(|index| editor.files.get(index)) else { return None };
    let lines = file.buffer.lines();
    let digits = lines.len().to_string().len();
    let gutter = (digits + 2) as u16;
    let text = Rect { x: area.x + gutter, width: area.width.saturating_sub(gutter), ..area };
    let (row, col) = file.cursor();
    let at = column(file.line(row), col);
    let (height, room) = (usize::from(text.height), usize::from(text.width));
    if row < editor.top {
        editor.top = row;
    } else if height > 0 && row >= editor.top + height {
        editor.top = row + 1 - height;
    }
    editor.top = editor.top.min(lines.len().saturating_sub(1));
    if at < editor.left {
        editor.left = at;
    } else if room > 0 && at >= editor.left + room {
        editor.left = at + 1 - room;
    }
    editor.area = text;
    let (top, left) = (editor.top, editor.left);
    let problems: Vec<usize> = editor.problems_shown().iter().filter(|problem| problem.path == file.path).map(|problem| problem.line as usize).collect();
    let kind = Kind::of(&file.path);
    let mut open = Open::default();
    let mut drawn = vec![];
    for (index, line) in lines.iter().enumerate().take(top + height) {
        let styles = line_styles(kind, line, &mut open);
        if index < top {
            continue;
        }
        let problem = problems.contains(&(index + 1));
        let number = if problem { Style::new().fg(Color::Red).add_modifier(Modifier::BOLD) } else if index == row { Style::new().fg(TEXT) } else { Style::new().fg(DIM) };
        let mut spans = vec![Span::styled(format!("{}{:>digits$} ", if problem { "!" } else { " " }, index + 1), number)];
        spans.extend(cells(line, &styles, (index == row).then_some(col), left, room));
        drawn.push(Line::from(spans));
    }
    f.render_widget(Paragraph::new(drawn), area);
    let x = text.x + u16::try_from(at.saturating_sub(left)).unwrap_or(0).min(text.width.saturating_sub(1));
    let y = text.y + u16::try_from(row.saturating_sub(top)).unwrap_or(0);
    Some((x, y))
}

/// What goes under the text: the search, a word of the editor, the problem of the line, or what
/// Probata says of the name under the cursor.
fn message(editor: &Editor, width: usize) -> Vec<Line<'static>> {
    let Some(file) = editor.file() else { return vec![] };
    if let Some(find) = &editor.find {
        let query = &find.query;
        return wrapped(&trf!("Find: {query}", "Buscar: {query}"), width, Style::new().fg(ACCENT));
    }
    if let Some(note) = &editor.note {
        return wrapped(note, width, Style::new().fg(ACCENT));
    }
    let line = file.cursor().0 as u32 + 1;
    if let Some(problem) = editor.problems_shown().iter().find(|problem| problem.path == file.path && problem.line == line) {
        return wrapped(&format!("! {}", problem.said(crate::i18n::lang())), width, Style::new().fg(Color::Red));
    }
    editor.explanation.as_ref().map_or_else(Vec::new, |text| wrapped(text, width, Style::new().fg(DIM)))
}

/// The list of what can be written, beside the cursor and never over its line.
fn draw_completions(f: &mut Frame, editor: &Editor, area: Rect, cursor: (u16, u16)) {
    let Some(list) = editor.completions.as_ref() else { return };
    let offered = editor.matching();
    let (x, y) = cursor;
    let below = area.bottom().saturating_sub(y + 1);
    let above = y.saturating_sub(area.y);
    let wanted = offered.len().min(LIST_ROWS) as u16 + 2;
    let height = wanted.min(below.max(above));
    if height < 3 {
        return;
    }
    let top = if below >= height { y + 1 } else { y - height };
    let longest = offered.iter().map(|Offer { label, detail }| str_width(label) + str_width(detail) + 2).max().unwrap_or(0);
    let wide = (longest as u16 + 4).clamp(20, 60).min(area.width);
    let rect = Rect { x: x.min(area.right().saturating_sub(wide)), y: top, width: wide, height };
    let rows = usize::from(height - 2);
    let first = (list.sel + 1).saturating_sub(rows);
    let room = usize::from(wide.saturating_sub(4));
    let lines: Vec<Line> = offered.iter().enumerate().skip(first).take(rows).map(|(index, Offer { label, detail })| {
        let label = truncate(label, room);
        let detail = truncate(detail, room.saturating_sub(str_width(&label) + 2));
        let mark = if index == list.sel { "▌" } else { " " };
        let style = if index == list.sel { Style::new().add_modifier(Modifier::BOLD) } else { Style::new() };
        Line::from(vec![Span::styled(mark, Style::new().fg(ACCENT)), Span::styled(label, style), Span::styled(format!("  {detail}"), Style::new().fg(DIM))])
    }).collect();
    f.render_widget(Clear, rect);
    f.render_widget(Paragraph::new(lines).block(panel(Line::default(), true)), rect);
}

fn draw_picker(f: &mut Frame, app: &App, editor: &Editor, area: Rect) {
    let Some(picker) = editor.picker.as_ref() else { return };
    let listed = editor.listed(&app.spec.saves);
    let rows = usize::from(area.height.saturating_sub(3));
    let first = (picker.sel + 1).saturating_sub(rows);
    let room = usize::from(area.width.saturating_sub(16));
    let mut lines = vec![Line::from(vec![Span::styled(" › ", Style::new().fg(ACCENT).bold()), Span::raw(picker.query.clone())])];
    lines.extend(listed.iter().enumerate().skip(first).take(rows).map(|(at, (index, edited))| {
        let style = if at == picker.sel { Style::new().add_modifier(Modifier::BOLD) } else { Style::new() };
        let mut spans = vec![
            Span::styled(if at == picker.sel { "▌" } else { " " }, Style::new().fg(ACCENT)),
            Span::styled(truncate(&editor.files[*index].path, room), style),
        ];
        if *edited {
            spans.push(Span::styled(format!("  ● {}", tr!("edited", "editado")), Style::new().fg(ACCENT)));
        }
        Line::from(spans)
    }));
    f.render_widget(Clear, area);
    f.render_widget(Paragraph::new(lines).block(panel(Line::from(tr!(" Open a spec file ", " Abrir un fichero de specs ")), true)), area);
}

pub(super) fn draw(f: &mut Frame, app: &mut App, area: Rect) {
    let Some(mut editor) = app.spec.editor.take() else { return };
    let block = panel(Line::from(" Specs "), true);
    let inner = block.clone().inner(area);
    f.render_widget(Clear, area);
    f.render_widget(block, area);
    let width = usize::from(inner.width);
    match editor.file() {
        Some(file) => {
            let head = head(&editor, app, file, width);
            let notices = notices(&editor, file, width.saturating_sub(1));
            let [top, warnings, text, under] = Layout::vertical([
                Constraint::Length(1),
                Constraint::Length(notices.len() as u16),
                Constraint::Min(1),
                Constraint::Length(MESSAGE_ROWS),
            ]).areas(inner);
            f.render_widget(Paragraph::new(head), top);
            f.render_widget(Paragraph::new(notices), warnings);
            let cursor = draw_text(f, &mut editor, text);
            f.render_widget(Paragraph::new(message(&editor, width.saturating_sub(1))), under);
            if let Some(cursor) = cursor {
                draw_completions(f, &editor, text, cursor);
            }
            draw_picker(f, app, &editor, text);
        }
        None => {
            let text = editor.note.clone().unwrap_or_else(|| {
                let path = editor.wanted_path();
                trf!("Loading {path}…", "Cargando {path}…")
            });
            f.render_widget(Paragraph::new(wrapped(&text, width.saturating_sub(1), Style::new().fg(DIM))), inner);
        }
    }
    app.spec.editor = Some(editor);
}

/// Draws the sheet of the editor in `area`, beside the tree of the map or over it.
pub(super) fn draw_sheet(f: &mut Frame, app: &mut App, area: Rect) {
    let Some(mut editor) = app.spec.editor.take() else { return };
    let issues = editor.issues();
    let notice = (editor.other_probata()).then(|| two_versions(&editor));
    let breadcrumbs = editor.breadcrumbs();
    if let Some(sheet) = editor.sheet.as_mut() {
        super::spec_sheet_draw::draw(f, sheet, &issues, notice.as_deref(), &breadcrumbs, area);
    }
    app.spec.editor = Some(editor);
}

/// The question of two terminals that saved the same file.
pub(super) fn draw_conflict(f: &mut Frame, app: &App, body: Rect) {
    let Some(conflict) = app.spec.conflict.as_ref() else { return };
    let wide = body.width.saturating_sub(4).min(70);
    let room = usize::from(wide.saturating_sub(2));
    let mut lines = wrapped(tr!("You changed this edit in another terminal", "Has cambiado esta edición en otra terminal"), room, Style::new().fg(ACCENT).add_modifier(Modifier::BOLD));
    lines.extend(wrapped(&conflict.path, room, Style::new().fg(DIM)));
    lines.push(Line::default());
    lines.extend(wrapped(tr!("1  Keep this text", "1  Quedarme con este texto"), room, Style::new()));
    lines.extend(wrapped(tr!("2  Keep the other one", "2  Quedarme con el otro"), room, Style::new()));
    let height = (lines.len() as u16 + 2).min(body.height);
    let rect = Rect { x: body.x + body.width.saturating_sub(wide) / 2, y: body.y + body.height.saturating_sub(height) / 2, width: wide, height };
    f.render_widget(Clear, rect);
    f.render_widget(Paragraph::new(lines).block(panel(Line::default(), true)), rect);
}
