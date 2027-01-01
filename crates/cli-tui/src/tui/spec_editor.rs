// implements: task-specs-screen
//! The editor of the spec files of a Probata project. It opens one file of a task over the screen,
//! checks, completes and explains with the Probata library on the text it holds, and sends Alondra
//! the files that changed when the user leaves or asks for the preview. Writing sends nothing.
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use alondra_spec_help::{Checked as CheckedSpecs, Name, Offer, Problem};
use alondra_view_model::action_id::{ActionId, Verb};
use alondra_view_model::spec_editor::{files_key, preview_key, SpecFileText, SpecFilesPart, SpecOpen, PROBATA_VERSION};
use alondra_view_model::VIEWS_PROTOCOL;
use probata::model::Model;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::Rect;
use serde_json::{json, Value};
use tui_textarea::{CursorMove, TextArea};

use super::spec_check::{CheckJob, Checked};
use super::spec_sheet::{self, Entered, Issue, Key, Sheet, Wanted, What};
use alondra_spec_sheet::commands;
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
    removed: bool,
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

    pub(super) fn jump(&mut self, row: usize, col: usize) {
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
    pub items: Vec<Offer>,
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
    specs: Option<Arc<CheckedSpecs>>,
    pub explanation: Option<String>,
    pub note: Option<String>,
    pub top: usize,
    pub left: usize,
    /// Where the last frame drew the text, without its line numbers.
    pub area: Rect,
    pub sheet: Option<Box<Sheet>>,
    /// The sheet the file opens as once it arrives.
    wanted_sheet: Option<Wanted>,
    /// The sheet of something just added starts on the field after its title.
    after_title: bool,
    /// The sheet whose text view is open, to go back to with F2.
    behind: Option<Box<Sheet>>,
    /// Why this file has no sheet, said over its text.
    pub reason: Option<String>,
    pub warnings: Vec<Problem>,
    specs_dir: String,
    /// The text of the file when its text view opened from a sheet.
    text_was: Option<String>,
    /// The problem whose sheet Ctrl+N is going to.
    next: Option<u32>,
    /// The element the preview opens on.
    pub node: Option<String>,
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

pub(super) fn explained(explanation: Option<String>) -> String {
    explanation.map_or_else(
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
            find: None, generation: 1, checked: 0, checking: false, problems: vec![], specs: None, explanation: None, note: None,
            top: 0, left: 0, area: Rect::default(), sheet: None, wanted_sheet: None, after_title: false, behind: None, reason: None, warnings: vec![],
            specs_dir: "specs".into(), text_was: None, next: None, node: None,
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

    pub(super) fn show(&mut self, index: usize) {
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
        if self.current.is_some() {
            self.open_sheet();
        }
    }

    /// The component and the spec the sheet belongs to.
    pub(super) fn breadcrumbs(&self) -> String {
        let Some(sheet) = self.sheet.as_deref() else { return String::new() };
        let text = sheet.element().map(alondra_spec_sheet::feature::Element::render).unwrap_or_default();
        let line = sheet.title_line_in(&text);
        let mut parts = vec![sheet.component.clone()];
        if sheet.element().is_some() {
            parts.extend(alondra_spec_sheet::feature::above(&text, line).into_iter().map(|(_, title)| title));
        }
        parts.retain(|part| !part.is_empty());
        parts.join(" › ")
    }

    pub(super) fn model(&self) -> Option<&Model> {
        self.specs.as_deref().map(CheckedSpecs::model)
    }

    /// Whether Probata cannot read the file at all, which leaves it to the text view.
    fn unreadable(path: &str, text: &str) -> Option<u32> {
        if path.ends_with(".md") {
            return None;
        }
        let (_, diagnostics) = probata::analyze(&[(path.to_owned(), text.to_owned())]);
        diagnostics.into_iter().find(|found| found.file == path && matches!(found.code, "G001" | "P001" | "P002" | "G011"))
            .map(|found| alondra_spec_help::unreadable_line(path, text, found.pos.line.max(1)))
    }

    fn open_sheet(&mut self) {
        let Some(wanted) = self.wanted_sheet.take() else { return };
        let Some(file) = self.file() else { return };
        let (path, mut text) = (file.path.clone(), file.text());
        let mut wanted = wanted;
        if wanted.start.is_some() {
            let original = text.clone();
            let (appended, line) = alondra_spec_sheet::feature::append_scenario(&text, wanted.line, "");
            wanted.line = line;
            text = appended;
            return self.open_new_sheet(&path, &original, &text, wanted);
        }
        match spec_sheet::open(&path, &text, &wanted, Self::unreadable(&path, &text).is_some()) {
            Ok(mut sheet) => {
                sheet.prepare();
                if std::mem::take(&mut self.after_title)
                    && let Some(key) = sheet.places(&[]).get(1).copied()
                {
                    sheet.key = key;
                    sheet.col = sheet.value(key).map_or(0, |value| value.chars().count());
                }
                self.sheet = Some(Box::new(sheet));
                self.describe_sheet();
                if let Some(line) = self.next.take() {
                    self.go_to_issue(line);
                }
            }
            Err(reason) => self.reason = Some(reason),
        }
    }

    /// A sheet of something new: the file is written only once something is.
    fn open_new_sheet(&mut self, path: &str, original: &str, appended: &str, wanted: Wanted) {
        let Ok(mut sheet) = spec_sheet::open(path, appended, &wanted, false) else { return };
        sheet.original_text(original);
        sheet.prepare();
        self.sheet = Some(Box::new(sheet));
        self.describe_sheet();
    }

    pub(super) fn describe_sheet(&mut self) {
        let Some(mut sheet) = self.sheet.take() else { return };
        spec_sheet::describe(self, &mut sheet);
        sheet.inherited = self.inherited(&sheet);
        self.sheet = Some(sheet);
    }

    /// The tags of the features above the element, which it is proven by too.
    fn inherited(&self, sheet: &Sheet) -> Vec<String> {
        let Some(element) = sheet.element() else { return vec![] };
        if element.kind == alondra_spec_sheet::feature::Kind::Spec {
            return vec![];
        }
        let text = element.render();
        let line = sheet.title_line_in(&text);
        alondra_spec_sheet::feature::above(&text, line).into_iter()
            .filter_map(|(at, _)| alondra_spec_sheet::feature::Element::open(&text, at))
            .flat_map(|element| element.tags().into_iter().map(|tag| tag.trim_start_matches('@').to_owned()))
            .collect()
    }

    /// What is to be put right in the sheet on screen.
    pub(super) fn issues(&self) -> Vec<Issue> {
        let Some(sheet) = self.sheet.as_deref() else { return vec![] };
        if !self.complete() || self.other_probata() {
            return vec![];
        }
        let text = self.file().map(SpecFile::text).unwrap_or_default();
        sheet.issues(&self.problems, &self.warnings, spec_sheet::lines_of(&text, sheet.title_line_in(&text)))
    }

    /// Writes the sheet's text in the file it is over.
    fn write_sheet(&mut self) {
        let Some(sheet) = self.sheet.as_deref() else { return };
        let (path, text) = (sheet.path.clone(), sheet.text());
        let Some(at) = self.position(&path) else { return };
        let file = &mut self.files[at];
        if file.text() == text {
            return;
        }
        file.buffer = buffer_of(&text);
        file.changed = text != file.loaded;
        self.generation += 1;
    }

    /// Puts back the files and the sheet as a step of the history holds them.
    fn restore(&mut self, found: spec_sheet::Restored) {
        for (path, text) in std::iter::once((found.path.clone(), Some(found.text.clone()))).chain(found.others) {
            let at = self.position(&path);
            match (at, text) {
                (Some(at), Some(text)) => {
                    let file = &mut self.files[at];
                    file.removed = false;
                    file.changed = text != file.loaded;
                    file.buffer = buffer_of(&text);
                }
                (Some(at), None) => {
                    let file = &mut self.files[at];
                    file.removed = true;
                    file.changed = !file.loaded.is_empty();
                    file.buffer = buffer_of("");
                }
                (None, _) => {}
            }
        }
        self.current = self.position(&found.path);
        self.generation += 1;
        let Some(sheet) = self.sheet.as_mut() else { return };
        sheet.path = found.path;
        let line = sheet.title_line_in(&found.text);
        let cursor = (sheet.key, sheet.col);
        sheet.reread(&found.text, line);
        sheet.title = found.title;
        (sheet.key, sheet.col) = cursor;
    }

    fn go_to_issue(&mut self, line: u32) {
        let issues = self.issues();
        let Some(sheet) = self.sheet.as_mut() else { return };
        let _ = line;
        if let Some(n) = issues.iter().position(|issue| !issue.fixes.is_empty()) {
            sheet.key = Key::Fix(n, 0);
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

    pub(super) fn completions_at_cursor(&self) -> Vec<Offer> {
        let (Some(specs), Some(file)) = (self.specs.as_ref().filter(|_| !self.other_probata()), self.file()) else { return vec![] };
        let (row, col) = file.cursor();
        specs.offers(&file.path, &file.text(), row as u32 + 1, col as u32 + 1, crate::i18n::lang())
    }

    pub(super) fn name_at_cursor(&self) -> Option<Name> {
        let (specs, file) = (self.specs.as_ref().filter(|_| !self.other_probata())?, self.file()?);
        let (row, col) = file.cursor();
        specs.name(&file.path, &file.text(), row as u32 + 1, col as u32 + 1, crate::i18n::lang())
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
    pub(super) fn matching(&self) -> Vec<&Offer> {
        let (Some(list), Some(file)) = (self.completions.as_ref(), self.file()) else { return vec![] };
        let typed: String = file.before_cursor().chars().skip(list.start).collect::<String>().to_lowercase();
        list.items.iter().filter(|offer| offer.label.to_lowercase().contains(&typed)).collect()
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
        let Some(label) = self.matching().get(sel).map(|offer| offer.label.clone()) else { return };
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
        self.explanation = self.name_at_cursor().map(|name| explained(name.explanation));
    }

    fn definition(&mut self) {
        let Some(declared) = self.name_at_cursor().and_then(|name| name.declared) else { return };
        let Some(file) = self.file() else { return };
        let (path, (row, col)) = (file.path.clone(), file.cursor());
        let Some(index) = self.position(&declared.path) else { return };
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

    pub(super) fn take(&mut self, file: SpecFileText, pending: Option<&str>) {
        if self.position(&file.path).is_some() {
            return;
        }
        let text = pending.map_or(file.text, str::to_owned);
        let buffer = buffer_of(&text);
        self.files.push(SpecFile {
            path: file.path, too_large: text.len() > EDITABLE_BYTES, buffer, loaded: text, from: file.from,
            edited: file.edited || pending.is_some(), stale: file.stale, removed: file.removed && pending.is_none(), changed: false,
        });
    }
}

fn buffer_of(text: &str) -> TextArea<'static> {
    let mut buffer = TextArea::new(text.split('\n').map(str::to_owned).collect());
    buffer.set_max_histories(UNDO_STEPS);
    buffer.set_undo_coalescing(true);
    buffer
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
            editor.specs_dir = part.specs_dir.clone();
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
        let sources = editor.files.iter().filter(|file| !file.removed || (file.changed && !file.text().is_empty())).map(|file| (file.path.clone(), file.text())).collect();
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
            editor.problems = checked.specs.problems().to_vec();
            editor.warnings = checked.specs.warnings().to_vec();
            let lost = editor.file().is_some_and(|file| {
                !checked.specs.knows(&file.path) && editor.specs.as_ref().is_some_and(|specs| specs.knows(&file.path))
            });
            if !lost {
                editor.specs = Some(checked.specs);
            }
            editor.explain();
            editor.describe_sheet();
            let issues = editor.issues();
            if let Some(sheet) = editor.sheet.as_mut() {
                sheet.settle(&issues);
            }
        }
        self.check_specs();
    }

    /// Opens the sheet of what `e` or a command is on.
    pub(super) fn open_spec_sheet(&mut self, task: &str, path: &str, wanted: Wanted) {
        self.open_spec_editor(task, path, wanted.line, false);
        if let Some(editor) = self.spec.editor.as_mut() {
            editor.wanted_sheet = Some(wanted);
        }
    }

    fn sheet_key(&mut self, key: KeyEvent) -> Flow {
        let control = key.modifiers.contains(KeyModifiers::CONTROL);
        let Some(editor) = self.spec.editor.as_mut() else { return Flow::Go };
        let issues = editor.issues();
        let busy = editor.sheet.as_ref().is_some_and(|sheet| sheet.pick.is_some() || sheet.confirm.is_some());
        if !busy {
            match key.code {
                KeyCode::Esc => {
                    self.leave_sheet();
                    return Flow::Go;
                }
                KeyCode::Char('p') if control => {
                    self.leave_sheet();
                    if let Some(task) = self.spec.preview_after_saving.clone().filter(|_| self.spec.saves.is_empty()) {
                        self.spec.preview_after_saving = None;
                        self.open_spec_preview(&task);
                    }
                    return Flow::Go;
                }
                KeyCode::F(2) => {
                    self.text_of_sheet();
                    return Flow::Go;
                }
                KeyCode::Char('n') if control => {
                    self.next_issue();
                    return Flow::Go;
                }
                KeyCode::Char('z' | 'y') if control => {
                    let Some(editor) = self.spec.editor.as_mut() else { return Flow::Go };
                    let Some(sheet) = editor.sheet.as_mut() else { return Flow::Go };
                    let state = |path: &str| editor.files.iter().find(|file| file.path == path && !file.removed).map(SpecFile::text);
                    if let Some(found) = sheet.back(key.code == KeyCode::Char('y'), &state) {
                        editor.restore(found);
                        self.check_specs();
                    }
                    return Flow::Go;
                }
                _ => {}
            }
        }
        let Some(editor) = self.spec.editor.as_mut() else { return Flow::Go };
        if editor.read_only() {
            return Flow::Go;
        }
        let was = editor.sheet.as_ref().map(|sheet| sheet.field_of(sheet.key));
        let entered = editor.sheet.as_mut().map(|sheet| sheet.key_event(key, &issues));
        self.after_sheet(entered, was);
        Flow::Go
    }

    fn after_sheet(&mut self, entered: Option<Entered>, was: Option<u16>) {
        let Some(editor) = self.spec.editor.as_mut() else { return };
        match entered {
            Some(Entered::Changed) => editor.write_sheet(),
            Some(Entered::Text(line)) => {
                self.text_of_sheet();
                if let Some(editor) = self.spec.editor.as_mut() {
                    editor.go_to(line, false);
                }
                return;
            }
            _ => {}
        }
        let left_title = was == Some(0) && editor.sheet.as_ref().is_some_and(|sheet| sheet.field_of(sheet.key) != 0);
        if left_title {
            self.commit_title();
        }
        if let Some(editor) = self.spec.editor.as_mut() {
            editor.describe_sheet();
            let issues = editor.issues();
            if let Some(sheet) = editor.sheet.as_mut() {
                sheet.settle(&issues);
            }
        }
        self.check_specs();
    }

    /// A title written over an existing element renames it, with everything that cites it.
    fn commit_title(&mut self) {
        let Some(editor) = self.spec.editor.as_mut() else { return };
        let Some(sheet) = editor.sheet.as_ref() else { return };
        let Some(title) = sheet.renamed().map(str::to_owned) else { return };
        let text = editor.file().map(SpecFile::text).unwrap_or_default();
        let line = sheet.title_line_in(&text);
        let rule = editor.model().and_then(|model| model.components.get(&sheet.component)).and_then(|component| {
            component.rules.iter().find(|rule| rule.loc.file == sheet.path && rule.loc.line == line).map(|rule| rule.id.clone())
        });
        let Some(handle) = sheet.handle(rule.as_deref()) else { return };
        let texts: std::collections::BTreeMap<String, String> = editor.files.iter().filter(|file| !file.removed).map(|file| (file.path.clone(), file.text())).collect();
        let done = commands::run(&editor.specs_dir, &texts, "rename", &handle, "", &title, alondra_domain_model::specs::handle);
        let Some(sheet) = editor.sheet.as_mut() else { return };
        match done {
            Ok(done) => {
                let others = done.changes.keys().filter(|path| **path != sheet.path)
                    .map(|path| (path.clone(), editor.files.iter().find(|file| &file.path == path && !file.removed).map(SpecFile::text)))
                    .collect();
                sheet.remember_rename(others);
                let mut moved = None;
                for (path, new) in done.changes {
                    match (editor.files.iter().position(|file| file.path == path), new) {
                        (Some(at), Some(new)) => {
                            let file = &mut editor.files[at];
                            file.changed = new != file.loaded;
                            file.removed = false;
                            file.buffer = buffer_of(&new);
                        }
                        (Some(at), None) => {
                            let file = &mut editor.files[at];
                            file.removed = true;
                            file.changed = true;
                            file.buffer = buffer_of("");
                        }
                        (None, Some(new)) => {
                            moved = Some(path.clone());
                            editor.files.push(SpecFile {
                                path, buffer: buffer_of(&new), loaded: String::new(), from: String::new(), edited: false, stale: false,
                                removed: false, too_large: false, changed: true,
                            });
                        }
                        (None, None) => {}
                    }
                }
                editor.generation += 1;
                if let Some(path) = moved
                    && let Some(sheet) = editor.sheet.as_mut().filter(|sheet| sheet.path.ends_with(".md"))
                {
                    sheet.path = path.clone();
                    editor.current = editor.position(&path);
                }
                let text = editor.file().map(SpecFile::text).unwrap_or_default();
                if let Some(sheet) = editor.sheet.as_mut() {
                    let key = (sheet.key, sheet.col);
                    sheet.reread(&text, line);
                    (sheet.key, sheet.col) = key;
                }
                let node = sheet_node(editor);
                editor.node = node;
            }
            Err(refused) => {
                sheet.name_error = Some(match refused {
                    commands::Refused::Taken => tr!("Another one here already has that name", "Aquí ya hay otro con ese nombre").to_owned(),
                    refused => refused.message(crate::i18n::lang()).to_owned(),
                });
            }
        }
    }

    /// F2: the file as text, with the cursor where the sheet had it.
    fn text_of_sheet(&mut self) {
        let Some(editor) = self.spec.editor.as_mut() else { return };
        let Some(sheet) = editor.sheet.take() else { return };
        let marked = sheet.marked_position();
        let at = editor.position(&sheet.path);
        editor.text_was = at.map(|at| editor.files[at].text());
        editor.current = at;
        if let (Some((row, col)), Some(at)) = (marked, at) {
            editor.files[at].jump(row, col);
        }
        editor.behind = Some(sheet);
        editor.completions = None;
        editor.explain();
    }

    /// F2 again: back to the sheet, with what was written in the text.
    fn sheet_of_text(&mut self) {
        let Some(editor) = self.spec.editor.as_mut() else { return };
        let Some(file) = editor.file() else { return };
        let (path, text, cursor) = (file.path.clone(), file.text(), file.cursor());
        if editor.behind.is_none() {
            return;
        }
        if let Some(line) = Editor::unreadable(&path, &text) {
            editor.note = Some(tr!("Correct this line to go back to the sheet", "Corrige esta línea para volver a la ficha").into());
            editor.go_to(line, false);
            return;
        }
        let Some(mut sheet) = editor.behind.take() else { return };
        if let Some(was) = editor.text_was.take().filter(|was| *was != text) {
            sheet.remember_text(was);
        }
        let line = sheet.title_line_in(&text);
        sheet.reread(&text, line);
        sheet.place_at(&text, line, cursor);
        editor.completions = None;
        editor.find = None;
        editor.sheet = Some(sheet);
        editor.describe_sheet();
        self.check_specs();
    }

    fn next_issue(&mut self) {
        let Some(editor) = self.spec.editor.as_mut() else { return };
        let issues = editor.issues();
        let Some(sheet) = editor.sheet.as_mut() else { return };
        let here = match sheet.key {
            Key::Fix(n, _) => n + 1,
            _ => 0,
        };
        if let Some(n) = (here..issues.len()).find(|n| !issues[*n].fixes.is_empty()) {
            sheet.key = Key::Fix(n, 0);
            return;
        }
        let path = sheet.path.clone();
        let text = editor.file().map(SpecFile::text).unwrap_or_default();
        let (from, to) = spec_sheet::lines_of(&text, editor.sheet.as_ref().map_or(1, |sheet| sheet.title_line_in(&text)));
        let other = editor.problems.iter().find(|problem| problem.path > path || (problem.path == path && problem.line > to))
            .or_else(|| editor.problems.iter().find(|problem| problem.path != path || problem.line < from))
            .map(|problem| (problem.path.clone(), problem.line));
        let Some((path, line)) = other else {
            if let Some(sheet) = editor.sheet.as_mut()
                && let Some(n) = issues.iter().position(|issue| !issue.fixes.is_empty())
            {
                sheet.key = Key::Fix(n, 0);
            }
            return;
        };
        editor.sheet = None;
        editor.next = Some(line);
        editor.wanted_sheet = Some(Wanted { what: What::Any, line, locked: false, start: None });
        if let Some(index) = editor.position(&path) {
            editor.show(index);
        }
        editor.open_sheet();
    }

    /// Esc in a sheet: nothing written goes back where it came from; a change is saved and shown.
    fn leave_sheet(&mut self) {
        self.commit_title();
        let Some(editor) = self.spec.editor.as_mut() else { return };
        let changed = editor.files.iter().any(|file| file.changed);
        let task = editor.task.clone();
        let node = editor.node.clone().or_else(|| sheet_node(editor));
        self.leave_spec_editor();
        if changed {
            if let Some(node) = node {
                self.spec.open_node = Some((preview_key(&task), node));
            }
            self.spec.preview_after_saving = Some(task.clone());
            self.pending(tr!("Saving your edit…", "Guardando tu edición…"));
            if self.spec.saves.is_empty() {
                self.spec.preview_after_saving = None;
                self.open_spec_preview(&task);
            }
        }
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
        if self.spec.editor.as_ref().is_some_and(|editor| editor.sheet.is_some()) {
            return self.sheet_key(key);
        }
        if key.code == KeyCode::F(2) && self.spec.editor.as_ref().is_some_and(|editor| editor.behind.is_some()) {
            self.sheet_of_text();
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
        if editor.sheet.is_some() {
            let issues = editor.issues();
            let was = editor.sheet.as_ref().map(|sheet| sheet.field_of(sheet.key));
            let entered = editor.sheet.as_mut().map(|sheet| {
                sheet.remember(false);
                sheet.paste(&issues, text)
            });
            self.after_sheet(entered, was);
            return;
        }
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
        let Some(editor) = self.spec.editor.as_mut().filter(|editor| editor.sheet.is_none()) else { return };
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
            let text = if file.removed { String::new() } else { file.text() };
            let queued = self.spec.saves.iter_mut().find(|save| save.task == editor.task && save.path == file.path && !save.sending);
            match queued {
                Some(save) => {
                    save.text = text;
                    save.removed = file.removed;
                    save.request = None;
                    save.failed = false;
                    save.refused = false;
                }
                None => {
                    self.spec.next += 1;
                    self.spec.saves.push(Save {
                        id: self.spec.next, task: editor.task.clone(), epoch: editor.epoch.clone(), path: file.path.clone(), text,
                        base: file.loaded.clone(), from: file.from.clone(), request: None, sending: false, failed: false, failed_once: false, refused: false, removed: file.removed,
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
            let mut input = json!({"fields": {"path": save.path, "text": save.text, "removed": save.removed}});
            if !save.from.is_empty() {
                input["fields"]["from"] = json!(save.from);
            }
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
            SpecOpen::Editor { path, line } => {
                let added = action.extra.as_deref().is_some_and(|extra| extra.starts_with("add"));
                self.open_spec_sheet(&action.subject, &path, Wanted { what: What::Any, line, locked: false, start: None });
                if let Some(editor) = self.spec.editor.as_mut() {
                    editor.after_title = added;
                }
            }
            SpecOpen::Preview { node } => {
                self.spec.open_node = Some((preview_key(&action.subject), node));
                self.open_spec_preview(&action.subject);
            }
        }
    }
}

/// The node of the map of the specs the sheet is of.
fn sheet_node(editor: &Editor) -> Option<String> {
    let sheet = editor.sheet.as_deref()?;
    let element = sheet.element()?;
    let text = editor.file()?.text();
    let line = sheet.title_line_in(&text);
    let component = editor.model()?.components.get(&sheet.component)?;
    let rule = component.rules.iter().find(|rule| rule.loc.file == sheet.path && rule.loc.line == line)?;
    let kind = if element.kind == alondra_spec_sheet::feature::Kind::Spec { "spec" } else { "scenario" };
    Some(format!("{kind}:{}/{}", sheet.component, rule.id))
}
