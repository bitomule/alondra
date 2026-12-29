// implements: task-specs-screen
//! The editor of the spec files of a Probata project. It opens one file of a task over the screen,
//! checks, completes and explains with the Probata library on the text it holds, and sends Alondra
//! the files that changed when the user leaves or asks for the preview. Writing sends nothing.
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use alondra_view_model::action_id::{ActionId, Verb};
use alondra_view_model::probata_words;
use alondra_view_model::spec_editor::{files_key, preview_key, SpecFileText, SpecFilesPart, SpecOpen, PROBATA_VERSION};
use alondra_view_model::VIEWS_PROTOCOL;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use probata::diag::Pos;
use probata::model::Model;
use ratatui::layout::Rect;
use serde_json::{json, Value};
use tui_textarea::{CursorMove, TextArea};

use super::spec_check::{CheckJob, Checked, Problem};
use super::{App, Flow, Msg};
use crate::client::{Client, Delivery};

/// A larger file is only read.
pub(super) const EDITABLE_BYTES: usize = 128 * 1024;
const UNDO_STEPS: usize = 10_000;
const TAB_STOP: usize = 4;
pub(super) const LIST_ROWS: usize = 8;

/// What the terminal keeps about the edits of spec files: the editor on screen and the texts Alondra
/// has not confirmed, which outlive it.
#[derive(Default)]
pub(super) struct Specs {
    pub editor: Option<Box<Editor>>,
    pub saves: Vec<Save>,
    pub conflict: Option<Conflict>,
    /// The user quit while a save was on its way: the app closes once it is confirmed.
    pub quit_after_saving: bool,
    preview_after_saving: Option<String>,
    /// The version of each task's edit, as Alondra last said.
    versions: HashMap<String, Option<u64>>,
    /// What was written in the box of a command on its way, by command id.
    typed: HashMap<String, Typed>,
    /// The node the preview of a task opens on.
    pub open_node: Option<(String, String)>,
    next: u64,
    #[cfg(test)]
    pub held: Vec<CheckJob>,
    #[cfg(not(test))]
    worker: Option<std::sync::mpsc::Sender<CheckJob>>,
}

/// One file to save.
pub(super) struct Save {
    pub id: u64,
    pub task: String,
    epoch: String,
    pub path: String,
    pub text: String,
    /// The text the editor started from, to tell whether another terminal saved the same file.
    base: String,
    from: String,
    request: Option<Value>,
    pub sending: bool,
    pub failed: bool,
    pub failed_once: bool,
    refused: bool,
}

pub(super) struct Conflict {
    pub save: u64,
    pub path: String,
    other: String,
    other_from: String,
}

pub(super) struct Typed {
    action_id: String,
    label: String,
    epoch: String,
    option_id: Option<String>,
    text: String,
}

pub(super) struct SpecFile {
    pub path: String,
    pub buffer: TextArea<'static>,
    loaded: String,
    from: String,
    pub edited: bool,
    pub stale: bool,
    pub removed: bool,
    pub too_large: bool,
    pub changed: bool,
}

impl SpecFile {
    pub(super) fn text(&self) -> String {
        self.buffer.lines().join("\n")
    }

    pub(super) fn line(&self, row: usize) -> &str {
        self.buffer.lines().get(row).map_or("", String::as_str)
    }

    pub(super) fn cursor(&self) -> (usize, usize) {
        self.buffer.cursor()
    }

    fn jump(&mut self, row: usize, col: usize) {
        let clamp = |at: usize| u16::try_from(at).unwrap_or(u16::MAX);
        self.buffer.move_cursor(CursorMove::Jump(clamp(row), clamp(col)));
    }

    fn length(&self, row: usize) -> usize {
        self.line(row).chars().count()
    }

    fn before_cursor(&self) -> String {
        let (row, col) = self.cursor();
        self.line(row).chars().take(col).collect()
    }
}

pub(super) struct Completions {
    pub items: Vec<(String, String)>,
    pub row: usize,
    pub start: usize,
    pub sel: usize,
}

pub(super) struct Picker {
    pub query: String,
    pub sel: usize,
}

pub(super) struct Find {
    pub query: String,
    origin: (usize, usize),
}

pub(super) struct Editor {
    /// Which opening this is, so an answer meant for an earlier one is left.
    pub open: u64,
    pub task: String,
    epoch: String,
    pub files: Vec<SpecFile>,
    pub current: Option<usize>,
    wanted: (String, u32, bool),
    pub parts: Option<usize>,
    arrived: usize,
    pub probata: String,
    /// The version of Probata this terminal links.
    pub(super) own_probata: &'static str,
    task_over: bool,
    back: Vec<(String, usize, usize)>,
    pub completions: Option<Completions>,
    pub picker: Option<Picker>,
    pub find: Option<Find>,
    generation: u64,
    checked: u64,
    checking: bool,
    pub problems: Vec<Problem>,
    model: Option<Arc<Model>>,
    pub explanation: Option<String>,
    pub note: Option<String>,
    pub top: usize,
    pub left: usize,
    /// Where the last frame drew the text, without its line numbers.
    pub area: Rect,
}

/// The column on screen of the character `col` of `line`, with tabs to the next stop.
pub(super) fn column(line: &str, col: usize) -> usize {
    line.chars().take(col).fold(0, |at, c| at + width(c, at))
}

pub(super) fn width(c: char, at: usize) -> usize {
    match c {
        '\t' => TAB_STOP - at % TAB_STOP,
        c if c.is_control() => 0,
        c => super::md::char_width(c),
    }
}

fn column_to_char(line: &str, wanted: usize) -> usize {
    let mut at = 0;
    for (index, c) in line.chars().enumerate() {
        at += width(c, at);
        if at > wanted {
            return index;
        }
    }
    line.chars().count()
}

/// Where what is being written starts, which a completion replaces.
fn completion_start(before: &str) -> usize {
    let count = |text: &str| text.chars().count();
    if let Some(open) = before.rfind("[[").filter(|open| before.rfind("]]").is_none_or(|close| close < *open)) {
        return count(&before[..open + 2]);
    }
    let trimmed = before.trim_start();
    if trimmed.starts_with('@') {
        return before.rfind(|c: char| c.is_whitespace() || c == '@' || c == ':').map_or(0, |at| count(&before[..=at]));
    }
    if let Some((key, typed)) = before.split_once(':') {
        return count(key) + 1 + typed.chars().take_while(|c| c.is_whitespace()).count();
    }
    count(before) - count(trimmed)
}

fn lower(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

/// A completion with what it is, or its name alone when that has no text in the user's language.
pub(super) fn described(label: String, detail: &str) -> (String, String) {
    (label, probata_words::completion(detail, crate::i18n::lang()).unwrap_or_default())
}

pub(super) fn explained(markdown: &str) -> String {
    probata_words::explanation(markdown, crate::i18n::lang()).map_or_else(
        || tr!("Probata has no explanation of this name", "Probata no tiene una explicación en español de este nombre").to_owned(),
        |markdown| plain_markdown(&markdown))
}

fn plain_markdown(text: &str) -> String {
    text.replace("**", "").replace('`', "").lines().filter(|line| !line.trim().is_empty()).collect::<Vec<_>>().join(" · ")
}

impl Editor {
    fn new(open: u64, task: &str, epoch: &str, path: &str, line: u32, at_end: bool) -> Self {
        Editor {
            open, task: task.to_owned(), epoch: epoch.to_owned(), files: vec![], current: None, wanted: (path.to_owned(), line, at_end),
            parts: None, arrived: 0, probata: PROBATA_VERSION.to_owned(), own_probata: PROBATA_VERSION, task_over: false, back: vec![], completions: None, picker: None,
            find: None, generation: 1, checked: 0, checking: false, problems: vec![], model: None, explanation: None, note: None,
            top: 0, left: 0, area: Rect::default(),
        }
    }

    pub(super) fn file(&self) -> Option<&SpecFile> {
        self.files.get(self.current?)
    }

    fn file_mut(&mut self) -> Option<&mut SpecFile> {
        self.files.get_mut(self.current?)
    }

    pub(super) fn wanted_path(&self) -> &str {
        &self.wanted.0
    }

    pub(super) fn complete(&self) -> bool {
        self.parts.is_some_and(|parts| self.arrived >= parts)
    }

    pub(super) fn other_probata(&self) -> bool {
        self.probata != self.own_probata
    }

    pub(super) fn task_over(&self) -> bool {
        self.task_over
    }

    pub(super) fn read_only(&self) -> bool {
        self.task_over || self.file().is_none_or(|file| file.too_large)
    }

    /// The files the list of Ctrl+O shows, the edited ones first.
    pub(super) fn listed(&self, pending: &[Save]) -> Vec<(usize, bool)> {
        let query = self.picker.as_ref().map(|picker| picker.query.to_lowercase()).unwrap_or_default();
        let edited = |file: &SpecFile| file.edited || file.changed || pending.iter().any(|save| save.task == self.task && save.path == file.path);
        let mut listed: Vec<(usize, bool)> = self.files.iter().enumerate()
            .filter(|(_, file)| file.path.to_lowercase().contains(&query))
            .map(|(index, file)| (index, edited(file)))
            .collect();
        listed.sort_by(|a, b| (!a.1, &self.files[a.0].path).cmp(&(!b.1, &self.files[b.0].path)));
        listed
    }

    fn position(&self, path: &str) -> Option<usize> {
        self.files.iter().position(|file| file.path == path)
    }

    fn show(&mut self, index: usize) {
        self.current = Some(index);
        self.completions = None;
        self.find = None;
        self.top = 0;
        self.left = 0;
    }

    fn go_to(&mut self, line: u32, at_end: bool) {
        let Some(file) = self.file_mut() else { return };
        let row = (line.max(1) as usize - 1).min(file.buffer.lines().len() - 1);
        let col = if at_end { file.length(row) } else { file.line(row).chars().take_while(|c| c.is_whitespace()).count() };
        file.jump(row, col);
    }

    fn open_wanted(&mut self) {
        if self.current.is_some() {
            return;
        }
        let (path, line, at_end) = self.wanted.clone();
        match self.position(&path) {
            Some(index) => {
                self.show(index);
                self.go_to(line, at_end);
            }
            None if self.complete() && !self.files.is_empty() => self.show(0),
            None => {}
        }
    }

    fn changed(&mut self) {
        if let Some(file) = self.file_mut() {
            file.changed = file.text() != file.loaded;
        }
        self.generation += 1;
    }

    /// The count of problems shows only once every part arrived.
    pub(super) fn problems_shown(&self) -> &[Problem] {
        if self.complete() && !self.other_probata() { &self.problems } else { &[] }
    }

    fn completions_at_cursor(&self) -> Vec<(String, String)> {
        let (Some(model), Some(file)) = (self.model.as_ref().filter(|_| !self.other_probata()), self.file()) else { return vec![] };
        let (row, col) = file.cursor();
        probata::editor::completions(model, Path::new(&file.path), &file.text(), Pos { line: row as u32 + 1, col: col as u32 + 1 })
            .into_iter().map(|found| described(found.label, &found.detail)).collect()
    }

    fn symbol_at_cursor(&self) -> Option<probata::editor::Symbol> {
        let (model, file) = (self.model.as_ref().filter(|_| !self.other_probata())?, self.file()?);
        let (row, col) = file.cursor();
        probata::editor::symbol(model, Path::new(&file.path), &file.text(), Pos { line: row as u32 + 1, col: col as u32 + 1 })
    }

    fn open_completions(&mut self, asked: bool) {
        let items = self.completions_at_cursor();
        let Some(file) = self.file() else { return };
        if items.is_empty() {
            if asked {
                self.note = Some(tr!("There is nothing to complete here", "Aquí no hay nada que completar").into());
            }
            return;
        }
        let (row, _) = file.cursor();
        let start = completion_start(&file.before_cursor());
        self.completions = Some(Completions { items, row, start, sel: 0 });
        self.narrow_completions();
    }

    /// The offered ones that hold what is written since the list opened.
    pub(super) fn matching(&self) -> Vec<&(String, String)> {
        let (Some(list), Some(file)) = (self.completions.as_ref(), self.file()) else { return vec![] };
        let typed: String = file.before_cursor().chars().skip(list.start).collect::<String>().to_lowercase();
        list.items.iter().filter(|(label, _)| label.to_lowercase().contains(&typed)).collect()
    }

    fn narrow_completions(&mut self) {
        let Some(file) = self.file() else { return };
        let (row, col) = file.cursor();
        let count = self.matching().len();
        let Some(list) = self.completions.as_mut() else { return };
        if row != list.row || col < list.start || count == 0 {
            self.completions = None;
        } else {
            list.sel = list.sel.min(count - 1);
        }
    }

    fn accept_completion(&mut self) {
        let Some(sel) = self.completions.as_ref().map(|list| list.sel) else { return };
        let Some(label) = self.matching().get(sel).map(|(label, _)| label.clone()) else { return };
        let Some(list) = self.completions.take() else { return };
        let Some(file) = self.file_mut() else { return };
        let (row, col) = file.cursor();
        file.jump(row, list.start);
        file.buffer.delete_str(col - list.start);
        file.buffer.insert_str(&label);
        self.changed();
        if label.ends_with(':') {
            self.open_completions(false);
        }
    }

    fn explain(&mut self) {
        self.explanation = self.symbol_at_cursor().map(|symbol| explained(&symbol.markdown));
    }

    fn definition(&mut self) {
        let Some(declared) = self.symbol_at_cursor().and_then(|symbol| symbol.definition) else { return };
        let Some(file) = self.file() else { return };
        let (path, (row, col)) = (file.path.clone(), file.cursor());
        let Some(index) = self.position(&declared.file) else { return };
        self.back.push((path, row, col));
        self.show(index);
        self.go_to(declared.line, false);
    }

    fn go_back(&mut self) {
        let Some((path, row, col)) = self.back.pop() else { return };
        let Some(index) = self.position(&path) else { return };
        self.show(index);
        if let Some(file) = self.file_mut() {
            file.jump(row, col);
        }
    }

    fn next_problem(&mut self) {
        let Some(file) = self.file() else { return };
        let here = (file.path.clone(), file.cursor().0 as u32 + 1);
        let problems = self.problems_shown();
        let Some(next) = problems.iter().find(|problem| (&problem.path, problem.line) > (&here.0, here.1)).or_else(|| problems.first()).cloned() else { return };
        if let Some(index) = self.position(&next.path) {
            if self.current != Some(index) {
                self.show(index);
            }
            self.go_to(next.line, false);
        }
    }

    /// The next place of what Ctrl+F looks for, from `row` and `col` on and around the file.
    fn search(&mut self, row: usize, col: usize) {
        let Some(query) = self.find.as_ref().map(|find| find.query.chars().map(lower).collect::<Vec<_>>()) else { return };
        let Some(file) = self.file_mut().filter(|_| !query.is_empty()) else { return };
        let rows = file.buffer.lines().len();
        for step in 0..=rows {
            let at = (row + step) % rows;
            let line: Vec<char> = file.line(at).chars().map(lower).collect();
            let from = if step == 0 { col } else { 0 };
            if let Some(found) = (from..line.len()).find(|start| line[*start..].starts_with(&query)) {
                file.jump(at, found);
                return;
            }
        }
    }

    fn delete_line(&mut self) -> bool {
        let Some(file) = self.file_mut() else { return false };
        let (row, col) = file.cursor();
        let (rows, length) = (file.buffer.lines().len(), file.length(row));
        let removed = if row + 1 < rows {
            file.jump(row, 0);
            file.buffer.delete_str(length + 1)
        } else if row > 0 {
            let above = file.length(row - 1);
            file.jump(row - 1, above);
            file.buffer.delete_str(length + 1)
        } else {
            file.jump(row, 0);
            file.buffer.delete_str(length)
        };
        let row = row.min(file.buffer.lines().len() - 1);
        let col = col.min(file.length(row));
        file.jump(row, col);
        removed
    }

    fn new_line(&mut self) {
        let Some(file) = self.file_mut() else { return };
        let indent: String = file.before_cursor().chars().take_while(|c| *c == ' ' || *c == '\t').collect();
        file.buffer.insert_str(format!("\n{indent}"));
    }

    fn step(&mut self, key: KeyEvent) {
        let page = usize::from(self.area.height).max(2) - 1;
        let control = key.modifiers.contains(KeyModifiers::CONTROL);
        let Some(file) = self.file_mut() else { return };
        let (row, col) = file.cursor();
        let last = file.buffer.lines().len() - 1;
        let vertical = |file: &SpecFile, to: usize| (to, column_to_char(file.line(to), column(file.line(row), col)));
        let (row, col) = match key.code {
            KeyCode::Left if col > 0 => (row, col - 1),
            KeyCode::Left if row > 0 => (row - 1, file.length(row - 1)),
            KeyCode::Right if col < file.length(row) => (row, col + 1),
            KeyCode::Right if row < last => (row + 1, 0),
            KeyCode::Up if row > 0 => vertical(file, row - 1),
            KeyCode::Down if row < last => vertical(file, row + 1),
            KeyCode::PageUp => vertical(file, row.saturating_sub(page)),
            KeyCode::PageDown => vertical(file, (row + page).min(last)),
            KeyCode::Home if control => (0, 0),
            KeyCode::Home => (row, 0),
            KeyCode::End if control => (last, file.length(last)),
            KeyCode::End => (row, file.length(row)),
            _ => return,
        };
        file.jump(row, col);
    }

    /// The keys that write in the file or move through it.
    fn write(&mut self, key: KeyEvent) {
        let control = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        let read_only = self.read_only();
        let changed = match key.code {
            KeyCode::Left | KeyCode::Right | KeyCode::Up | KeyCode::Down | KeyCode::PageUp | KeyCode::PageDown | KeyCode::Home | KeyCode::End => {
                self.step(key);
                false
            }
            _ if read_only => false,
            KeyCode::Char('z') if control => self.file_mut().is_some_and(|file| file.buffer.undo()),
            KeyCode::Char('y') if control => self.file_mut().is_some_and(|file| file.buffer.redo()),
            KeyCode::Char('k') if control => self.delete_line(),
            KeyCode::Enter => {
                self.new_line();
                true
            }
            KeyCode::Tab => self.file_mut().is_some_and(|file| file.buffer.insert_str("  ")),
            KeyCode::Backspace => self.file_mut().is_some_and(|file| file.buffer.delete_char()),
            KeyCode::Delete => self.file_mut().is_some_and(|file| file.buffer.delete_next_char()),
            KeyCode::Char(c) if control == alt => {
                if let Some(file) = self.file_mut() {
                    file.buffer.insert_char(c);
                }
                true
            }
            _ => false,
        };
        if !changed {
            return;
        }
        self.changed();
        let KeyCode::Char(c) = key.code else { return };
        let before = self.file().map(SpecFile::before_cursor).unwrap_or_default();
        if control == alt && (c == '@' || (c == ':' && before.trim_start().starts_with('@')) || (c == '[' && before.ends_with("[["))) {
            self.completions = None;
            self.open_completions(false);
        }
    }

    fn paste(&mut self, text: &str) {
        if let Some(picker) = self.picker.as_mut() {
            picker.query.push_str(&super::md::one_line(text));
            return;
        }
        if self.read_only() {
            return;
        }
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        let Some(file) = self.file_mut() else { return };
        if file.buffer.insert_str(text) {
            self.changed();
        }
    }

    fn take(&mut self, file: SpecFileText, pending: Option<&str>) {
        if self.position(&file.path).is_some() {
            return;
        }
        let text = pending.map_or(file.text, str::to_owned);
        let mut buffer = TextArea::new(text.split('\n').map(str::to_owned).collect());
        buffer.set_max_histories(UNDO_STEPS);
        buffer.set_undo_coalescing(true);
        self.files.push(SpecFile {
            path: file.path, too_large: text.len() > EDITABLE_BYTES, buffer, loaded: text, from: file.from,
            edited: file.edited || pending.is_some(), stale: file.stale, removed: file.removed && pending.is_none(), changed: false,
        });
    }
}

fn part_of(client: &Client, task: &str, part: usize, focus: &str, lang: &str) -> Result<SpecFilesPart, String> {
    let query = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("protocol", &VIEWS_PROTOCOL.to_string())
        .append_pair("client", "tui")
        .append_pair("lang", lang)
        .append_pair("capabilities", "spec_editor")
        .append_pair("focus", focus)
        .finish();
    let path = format!("/views/{}?{query}", crate::routes::urlencode(&files_key(task, part)));
    client.get::<SpecFilesPart>(&path).map_err(|error| format!("{error:#}"))
}

fn lang() -> &'static str {
    match crate::i18n::lang() {
        crate::i18n::Lang::Es => "es",
        crate::i18n::Lang::En => "en",
    }
}

impl App {
    /// Opens the editor on a file of a task at a line, and asks Alondra for the spec files.
    pub(super) fn open_spec_editor(&mut self, task: &str, path: &str, line: u32, at_end: bool) {
        self.spec.next += 1;
        let open = self.spec.next;
        let epoch = self.view_data_epoch.clone().unwrap_or_default();
        let epoch = self.card_view.as_ref().map_or(epoch, |view| view.data_epoch.clone());
        self.spec.editor = Some(Box::new(Editor::new(open, task, &epoch, path, line, at_end)));
        self.card_menu = None;
        self.help = false;
        self.asked(&files_key(task, 0));
        let (task, focus, lang) = (task.to_owned(), path.to_owned(), lang());
        self.spawn(move |tx, target| {
            let client = Client::for_target(target, Duration::from_secs(25));
            let mut part = 0;
            loop {
                let result = part_of(&client, &task, part, &focus, lang);
                let parts = result.as_ref().map_or(0, |files| files.parts);
                if tx.send(Msg::SpecPart { open, result: result.map(Box::new) }).is_err() {
                    return;
                }
                part += 1;
                if part >= parts {
                    return;
                }
            }
        });
    }

    pub(super) fn spec_part(&mut self, open: u64, result: Result<Box<SpecFilesPart>, String>) {
        let Some(editor) = self.spec.editor.as_mut().filter(|editor| editor.open == open) else { return };
        let part = match result {
            Ok(part) => *part,
            Err(error) => {
                editor.note = Some(error);
                return;
            }
        };
        if part.part == 0 {
            editor.epoch = part.data_epoch.clone();
            editor.probata = part.probata.clone();
            editor.task_over = part.read_only;
            editor.parts = Some(part.parts);
            if !self.spec.saves.iter().any(|save| save.task == editor.task) {
                self.spec.versions.insert(editor.task.clone(), part.edit_version);
            }
        }
        for file in part.files {
            let pending = self.spec.saves.iter().rev().find(|save| save.task == editor.task && save.path == file.path);
            editor.take(file, pending.map(|save| save.text.as_str()));
        }
        editor.arrived += 1;
        editor.open_wanted();
        editor.explain();
        self.check_specs();
    }

    /// Starts a check of the latest text when none runs: one at a time, and none while the text has
    /// not changed.
    fn check_specs(&mut self) {
        let Some(editor) = self.spec.editor.as_mut() else { return };
        if editor.checking || editor.checked == editor.generation || !editor.complete() || editor.other_probata() {
            return;
        }
        editor.checking = true;
        let sources = editor.files.iter().filter(|file| !file.removed || file.changed).map(|file| (file.path.clone(), file.text())).collect();
        let job = CheckJob { open: editor.open, generation: editor.generation, sources };
        #[cfg(test)]
        self.spec.held.push(job);
        #[cfg(not(test))]
        {
            let tx = self.tx.clone();
            let worker = self.spec.worker.get_or_insert_with(|| {
                super::spec_check::worker(move |checked| {
                    let _ = tx.send(Msg::SpecChecked(Box::new(checked)));
                })
            });
            let _ = worker.send(job);
        }
    }

    pub(super) fn spec_checked(&mut self, checked: Checked) {
        let Some(editor) = self.spec.editor.as_mut().filter(|editor| editor.open == checked.open) else { return };
        editor.checking = false;
        if checked.generation == editor.generation {
            editor.checked = checked.generation;
            editor.problems = checked.problems;
            let knows = |model: &Model, path: &str| model.components.values().any(|component| component.files.iter().any(|file| file == path));
            let lost = editor.file().is_some_and(|file| {
                !knows(&checked.model, &file.path) && editor.model.as_ref().is_some_and(|model| knows(model, &file.path))
            });
            if !lost {
                editor.model = Some(checked.model);
            }
            editor.explain();
        }
        self.check_specs();
    }

    pub(super) fn spec_editor_key(&mut self, key: KeyEvent) -> Flow {
        let control = key.modifiers.contains(KeyModifiers::CONTROL);
        if control && key.code == KeyCode::Char('c') {
            self.help = false;
            self.leave_spec_editor();
            return Flow::Quit;
        }
        if self.help {
            self.help_key(key);
            return Flow::Go;
        }
        if key.code == KeyCode::F(1) {
            self.help = true;
            self.help_scroll = 0;
            return Flow::Go;
        }
        let Some(editor) = self.spec.editor.as_mut() else { return Flow::Go };
        editor.note = None;
        if editor.picker.is_some() {
            self.picker_key(key);
            return Flow::Go;
        }
        if editor.completions.is_some() {
            let count = editor.matching().len();
            match key.code {
                KeyCode::Up | KeyCode::Down => {
                    if let Some(list) = editor.completions.as_mut() {
                        list.sel = if key.code == KeyCode::Up { list.sel.saturating_sub(1) } else { (list.sel + 1).min(count.saturating_sub(1)) };
                    }
                    return Flow::Go;
                }
                KeyCode::Enter | KeyCode::Tab => {
                    editor.accept_completion();
                    editor.explain();
                    self.check_specs();
                    return Flow::Go;
                }
                KeyCode::Esc => {
                    editor.completions = None;
                    return Flow::Go;
                }
                _ => {}
            }
        }
        if editor.find.is_some() {
            let Some(file) = editor.file() else { return Flow::Go };
            let (row, col) = file.cursor();
            let Some(find) = editor.find.as_mut() else { return Flow::Go };
            let origin = find.origin;
            match key.code {
                KeyCode::Esc => editor.find = None,
                KeyCode::Enter => editor.search(row, col + 1),
                KeyCode::Backspace => {
                    find.query.pop();
                    editor.search(origin.0, origin.1);
                }
                KeyCode::Char(c) if !control => {
                    find.query.push(c);
                    editor.search(origin.0, origin.1);
                }
                _ => editor.find = None,
            }
            editor.explain();
            return Flow::Go;
        }
        match key.code {
            KeyCode::Esc => {
                self.leave_spec_editor();
                return Flow::Go;
            }
            KeyCode::Char('p') if control => {
                self.preview_spec_edit();
                return Flow::Go;
            }
            KeyCode::Char('o') if control => editor.picker = Some(Picker { query: String::new(), sel: 0 }),
            KeyCode::Char('f') if control => {
                editor.completions = None;
                editor.find = editor.file().map(|file| Find { query: String::new(), origin: file.cursor() });
            }
            KeyCode::Char(' ') if control => editor.open_completions(true),
            KeyCode::Null => editor.open_completions(true),
            KeyCode::Char('g') if control => editor.definition(),
            KeyCode::Char('b') if control => editor.go_back(),
            KeyCode::Char('n') if control => editor.next_problem(),
            _ => {
                editor.write(key);
                editor.narrow_completions();
            }
        }
        editor.explain();
        self.check_specs();
        Flow::Go
    }

    fn picker_key(&mut self, key: KeyEvent) {
        let Some(editor) = self.spec.editor.as_mut() else { return };
        let listed = editor.listed(&self.spec.saves);
        let Some(picker) = editor.picker.as_mut() else { return };
        match key.code {
            KeyCode::Esc => editor.picker = None,
            KeyCode::Up => picker.sel = picker.sel.saturating_sub(1),
            KeyCode::Down => picker.sel = (picker.sel + 1).min(listed.len().saturating_sub(1)),
            KeyCode::Enter => {
                let chosen = listed.get(picker.sel).map(|(index, _)| *index);
                editor.picker = None;
                if let Some(index) = chosen {
                    editor.show(index);
                }
            }
            KeyCode::Backspace => {
                picker.query.pop();
                picker.sel = 0;
            }
            KeyCode::Char(c) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
                picker.query.push(c);
                picker.sel = 0;
            }
            _ => {}
        }
        editor.explain();
    }

    pub(super) fn spec_paste(&mut self, text: &str) {
        let Some(editor) = self.spec.editor.as_mut() else { return };
        if let Some(find) = editor.find.as_mut() {
            find.query.push_str(&super::md::one_line(text));
            return;
        }
        editor.completions = None;
        editor.paste(text);
        editor.explain();
        self.check_specs();
    }

    pub(super) fn spec_mouse(&mut self, event: MouseEvent) {
        let Some(editor) = self.spec.editor.as_mut() else { return };
        let area = editor.area;
        let (top, left) = (editor.top, editor.left);
        match event.kind {
            MouseEventKind::Down(MouseButton::Left)
                if (area.left()..area.right()).contains(&event.column) && (area.top()..area.bottom()).contains(&event.row) =>
            {
                editor.completions = None;
                if let Some(file) = editor.file_mut() {
                    let row = (top + usize::from(event.row - area.y)).min(file.buffer.lines().len() - 1);
                    let col = column_to_char(file.line(row), left + usize::from(event.column - area.x));
                    file.jump(row, col);
                }
            }
            MouseEventKind::ScrollUp | MouseEventKind::ScrollDown => {
                let code = if event.kind == MouseEventKind::ScrollUp { KeyCode::Up } else { KeyCode::Down };
                for _ in 0..3 {
                    editor.step(KeyEvent::new(code, KeyModifiers::NONE));
                }
            }
            _ => return,
        }
        editor.explain();
    }

    /// Closes the editor and sends Alondra the files that changed.
    pub(super) fn leave_spec_editor(&mut self) {
        let Some(editor) = self.spec.editor.take() else { return };
        for file in editor.files.iter().filter(|file| file.changed) {
            let text = file.text();
            let queued = self.spec.saves.iter_mut().find(|save| save.task == editor.task && save.path == file.path && !save.sending);
            match queued {
                Some(save) => {
                    save.text = text;
                    save.request = None;
                    save.failed = false;
                    save.refused = false;
                }
                None => {
                    self.spec.next += 1;
                    self.spec.saves.push(Save {
                        id: self.spec.next, task: editor.task.clone(), epoch: editor.epoch.clone(), path: file.path.clone(), text,
                        base: file.loaded.clone(), from: file.from.clone(), request: None, sending: false, failed: false, failed_once: false, refused: false,
                    });
                }
            }
        }
        self.send_spec_save();
    }

    fn preview_spec_edit(&mut self) {
        let Some(task) = self.spec.editor.as_ref().map(|editor| editor.task.clone()) else { return };
        self.leave_spec_editor();
        if self.spec.saves.is_empty() {
            self.open_spec_preview(&task);
        } else {
            self.spec.preview_after_saving = Some(task);
        }
    }

    pub(super) fn open_spec_preview(&mut self, task: &str) {
        let key = preview_key(task);
        self.spec.editor = None;
        self.close_reading();
        if self.view_navigation.last() == Some(&key) {
            self.card_view = None;
            self.card_view_asked = None;
            self.load_selected_view();
            self.sync_open_views();
        } else {
            self.navigate_view(&key);
        }
    }

    /// Sends the first file that waits, one at a time: each save is made over the version the one
    /// before left.
    fn send_spec_save(&mut self) {
        if self.spec.conflict.is_some() || self.spec.saves.iter().any(|save| save.sending) {
            return;
        }
        let versions = &self.spec.versions;
        let Some(save) = self.spec.saves.iter_mut().find(|save| !save.failed && !save.refused) else { return };
        if save.request.is_none() {
            let version = versions.get(&save.task).copied().flatten().unwrap_or(0);
            let Ok(action) = ActionId::new(Verb::SpecText, save.task.clone(), version, Some("save".into())) else { return };
            let input = json!({"fields": {"path": save.path, "text": save.text, "from": save.from, "removed": false}});
            save.request = Some(Client::action_body(&save.epoch, &action.to_string(), None, input));
        }
        let Some(request) = save.request.clone() else { return };
        save.sending = true;
        let id = save.id;
        #[cfg(test)]
        self.posted.borrow_mut().push(("/actions".into(), request.clone()));
        self.spawn(move |tx, target| {
            let result = Client::for_target(target, super::optimistic::ATTEMPT_TIMEOUT)
                .post("/actions", &request)
                .map_err(|error| crate::client::delivery(&error));
            let _ = tx.send(Msg::SpecSaved { id, result });
        });
    }

    pub(super) fn spec_saved(&mut self, id: u64, result: Result<Value, Delivery>) {
        let Some(at) = self.spec.saves.iter().position(|save| save.id == id) else { return };
        self.spec.saves[at].sending = false;
        match result {
            Ok(value) if value["outcome"] == "applied" => {
                let save = self.spec.saves.remove(at);
                self.spec.versions.insert(save.task, value["edit_version"].as_u64());
                self.send_spec_save();
                if self.spec.saves.is_empty()
                    && let Some(task) = self.spec.preview_after_saving.take()
                {
                    self.open_spec_preview(&task);
                }
            }
            Ok(value) if value["code"] == "stale_edit" => {
                self.spec.saves[at].request = None;
                self.read_current(at);
            }
            Ok(value) => {
                self.spec.saves[at].refused = true;
                self.spec.saves[at].failed_once = true;
                self.spec.preview_after_saving = None;
                let message = value["message"].as_str().unwrap_or_else(|| tr!("Your edit could not be saved", "No se pudo guardar tu edición")).to_owned();
                self.fail(message);
                self.send_spec_save();
            }
            Err(_) => self.save_failed(at),
        }
    }

    fn save_failed(&mut self, at: usize) {
        let save = &mut self.spec.saves[at];
        save.sending = false;
        save.failed = true;
        save.failed_once = true;
        self.spec.preview_after_saving = None;
        self.notice(tr!(
            "Your edit of the specs is not saved yet: it is kept and sent again when your Mac answers",
            "Tu edición de las specs aún no se ha guardado: se conserva y se envía cuando tu Mac responda"
        ));
    }

    /// Another terminal changed the edit: reads what it holds of this file now.
    fn read_current(&mut self, at: usize) {
        let save = &mut self.spec.saves[at];
        save.sending = true;
        let (id, task, path, lang) = (save.id, save.task.clone(), save.path.clone(), lang());
        self.asked(&files_key(&task, 0));
        self.spawn(move |tx, target| {
            let client = Client::for_target(target, Duration::from_secs(25));
            let result = part_of(&client, &task, 0, &path, lang).map(Box::new);
            let _ = tx.send(Msg::SpecCurrent { id, result });
        });
    }

    pub(super) fn spec_current(&mut self, id: u64, result: Result<Box<SpecFilesPart>, String>) {
        let Some(at) = self.spec.saves.iter().position(|save| save.id == id) else { return };
        let Ok(part) = result else {
            self.save_failed(at);
            return;
        };
        let save = &mut self.spec.saves[at];
        save.sending = false;
        self.spec.versions.insert(save.task.clone(), part.edit_version);
        let Some(other) = part.files.into_iter().find(|file| file.path == save.path) else {
            self.send_spec_save();
            return;
        };
        if other.text == save.text {
            self.spec.saves.remove(at);
        } else if other.text != save.base {
            self.spec.conflict = Some(Conflict { save: id, path: save.path.clone(), other: other.text, other_from: other.from });
            return;
        }
        self.send_spec_save();
    }

    /// `1` keeps the text of this terminal and `2` the other one.
    pub(super) fn conflict_key(&mut self, key: KeyEvent) -> Flow {
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
            return Flow::Quit;
        }
        let KeyCode::Char(choice @ ('1' | '2')) = key.code else { return Flow::Go };
        let Some(conflict) = self.spec.conflict.take() else { return Flow::Go };
        let Some(at) = self.spec.saves.iter().position(|save| save.id == conflict.save) else { return Flow::Go };
        if choice == '1' {
            let save = &mut self.spec.saves[at];
            save.base = conflict.other;
            save.from = conflict.other_from;
            save.request = None;
        } else {
            let save = self.spec.saves.remove(at);
            if let Some(editor) = self.spec.editor.as_mut().filter(|editor| editor.task == save.task)
                && let Some(index) = editor.position(&save.path)
            {
                let file = &mut editor.files[index];
                file.buffer.set_lines(conflict.other.split('\n').map(str::to_owned).collect(), file.buffer.cursor());
                file.loaded = conflict.other;
                file.from = conflict.other_from;
                file.changed = false;
                editor.generation += 1;
                self.check_specs();
            }
        }
        self.send_spec_save();
        Flow::Go
    }

    /// The Mac answered: the saves it did not confirm go out again.
    pub(super) fn retry_spec_saves(&mut self) {
        if self.spec.saves.iter().any(|save| save.failed) {
            self.spec.saves.iter_mut().for_each(|save| save.failed = false);
            self.send_spec_save();
        }
    }

    /// What was written for a command of the editor is kept until Alondra takes it.
    pub(super) fn keep_typed(&mut self, request: &Value, label: &str) {
        let (Some(command), Some(action_id), Some(text)) = (request["command_id"].as_str(), request["action_id"].as_str(), request["input"]["text"].as_str()) else { return };
        if !ActionId::parse(action_id).is_ok_and(|action| action.verb == Verb::SpecText) {
            return;
        }
        self.spec.typed.insert(command.to_owned(), Typed {
            action_id: action_id.to_owned(), label: label.to_owned(), text: text.to_owned(),
            epoch: request["data_epoch"].as_str().unwrap_or_default().to_owned(),
            option_id: request["option_id"].as_str().map(str::to_owned),
        });
    }

    /// A command that was refused leaves its box open with what was written.
    pub(super) fn answer_typed(&mut self, command: &str, refused: bool) {
        let Some(typed) = self.spec.typed.remove(command) else { return };
        if !refused || self.composer.is_some() {
            return;
        }
        let target = super::Target::ViewAction {
            action_id: typed.action_id, label: typed.label, data_epoch: typed.epoch, option_id: typed.option_id,
            required: true, allow_attachments: false, acting: None, review: None, secret: false, fields: Default::default(),
        };
        self.compose(target, &typed.text);
    }

    /// Once the edit is applied or discarded there is no preview of it left to show.
    pub(super) fn leave_spec_preview(&mut self, action_id: &str) {
        let Ok(action) = ActionId::parse(action_id) else { return };
        let ends_the_edit = action.verb == Verb::SpecDiscard || action.verb == Verb::SpecText && action.extra.as_deref() == Some("apply");
        if !ends_the_edit || self.view_navigation.last() != Some(&preview_key(&action.subject)) {
            return;
        }
        self.close_reading();
        self.view_navigation.pop();
        self.restore_settings_after_view();
        self.card_view = None;
        self.card_view_asked = None;
        self.load_selected_view();
        self.sync_open_views();
    }

    /// Opens what a command of a map node asks for once the edit holds it.
    pub(super) fn follow_spec_open(&mut self, action_id: &str, open: SpecOpen) {
        let Ok(action) = ActionId::parse(action_id) else { return };
        match open {
            SpecOpen::Editor { path, line } => self.open_spec_editor(&action.subject, &path, line, true),
            SpecOpen::Preview { node } => {
                self.spec.open_node = Some((preview_key(&action.subject), node));
                self.open_spec_preview(&action.subject);
            }
        }
    }
}
