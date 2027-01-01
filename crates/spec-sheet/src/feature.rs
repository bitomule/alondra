// implements: task-specs-screen
//! One element of a `.feature` file as a sheet writes it: a feature, rule or scenario read line by
//! line, so that a half written one opens too. What is not changed is written back byte for byte.

pub const JUDGMENTS: [&str; 4] = ["agent", "person", "capture", "video"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// The `Feature:` or a `Rule:`: a spec.
    Spec,
    Scenario,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Phase {
    Given,
    When,
    Then,
}

impl Phase {
    pub fn keyword(self) -> &'static str {
        match self {
            Self::Given => "Given",
            Self::When => "When",
            Self::Then => "Then",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TableRow {
    /// Comments and blank lines above the row.
    lead: Vec<String>,
    raw: Option<String>,
    pub cells: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Table {
    pub rows: Vec<TableRow>,
    indent: String,
}

impl Table {
    pub fn columns(&self) -> usize {
        self.rows.first().map_or(0, |row| row.cells.len())
    }

    /// An empty table of `columns` by `rows`, its header included.
    pub fn empty(columns: usize, rows: usize, indent: &str) -> Table {
        let row = TableRow { lead: vec![], raw: None, cells: vec![String::new(); columns] };
        Table { rows: vec![row; rows], indent: indent.to_owned() }
    }

    pub fn insert_row(&mut self, at: usize) {
        let columns = self.columns();
        let at = at.min(self.rows.len());
        self.rows.insert(at, TableRow { lead: vec![], raw: None, cells: vec![String::new(); columns] });
        self.realign();
    }

    pub fn set_cell(&mut self, row: usize, column: usize, text: String) {
        if let Some(cell) = self.rows.get_mut(row).and_then(|row| row.cells.get_mut(column)) {
            *cell = text;
            self.realign();
        }
    }

    /// A new column, named in the header and empty in every case.
    pub fn add_column(&mut self, name: &str) {
        if self.rows.is_empty() {
            self.rows.push(TableRow { lead: vec![], raw: None, cells: vec![] });
            self.rows.push(TableRow { lead: vec![], raw: None, cells: vec![] });
        }
        for (at, row) in self.rows.iter_mut().enumerate() {
            row.cells.push(if at == 0 { name.to_owned() } else { String::new() });
        }
        self.realign();
    }

    /// A changed table is written again with its columns aligned.
    fn realign(&mut self) {
        self.rows.iter_mut().for_each(|row| row.raw = None);
    }

    fn render(&self, eol: &str, out: &mut String) {
        let written: Vec<Vec<String>> = self.rows.iter().map(|row| row.cells.iter().map(|cell| escaped(cell)).collect()).collect();
        let mut widths = vec![0; written.iter().map(Vec::len).max().unwrap_or(0)];
        for cells in &written {
            for (at, cell) in cells.iter().enumerate() {
                widths[at] = widths[at].max(cell.chars().count());
            }
        }
        for (row, cells) in self.rows.iter().zip(&written) {
            row.lead.iter().for_each(|line| out.push_str(line));
            match &row.raw {
                Some(raw) => out.push_str(raw),
                None => {
                    out.push_str(&self.indent);
                    out.push('|');
                    for (cell, width) in cells.iter().zip(&widths) {
                        let pad = width.saturating_sub(cell.chars().count());
                        out.push_str(&format!(" {cell}{} |", " ".repeat(pad)));
                    }
                    out.push_str(eol);
                }
            }
        }
    }
}

fn cells(line: &str) -> Vec<String> {
    let inner = line.trim().trim_start_matches('|');
    let escaped_end = inner.strip_suffix('|').is_some_and(|before| (before.len() - before.trim_end_matches('\\').len()) % 2 == 1);
    let inner = inner.strip_suffix('|').filter(|_| !escaped_end).unwrap_or(inner);
    let mut cells = vec![String::new()];
    let mut signs = inner.chars().peekable();
    while let Some(sign) = signs.next() {
        let cell = cells.last_mut().expect("never empty");
        match sign {
            '|' => cells.push(String::new()),
            '\\' => match signs.next_if(|next| matches!(next, '\\' | '|' | 'n')) {
                Some('n') => cell.push('\n'),
                Some(next) => cell.push(next),
                None => cell.push(sign),
            },
            _ => cell.push(sign),
        }
    }
    cells.iter().map(|cell| cell.trim_matches([' ', '\t']).to_owned()).collect()
}

fn escaped(cell: &str) -> String {
    cell.replace('\\', "\\\\").replace('|', "\\|").replace('\n', "\\n")
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    lead: Vec<String>,
    pub phase: Phase,
    raw: Option<String>,
    keyword: String,
    pub text: String,
    /// The text and keyword the line was read with.
    read: Option<(String, String)>,
    pub table: Option<Table>,
}

impl Step {
    pub fn new(phase: Phase, text: impl Into<String>) -> Step {
        Step { lead: vec![], phase, raw: None, keyword: String::new(), text: text.into(), read: None, table: None }
    }

    pub fn comments(&self) -> impl Iterator<Item = &str> {
        self.lead.iter().map(|line| line.trim()).filter(|line| line.starts_with('#'))
    }

    fn written(&self) -> bool {
        !self.text.trim().is_empty() || self.table.is_some()
    }
}

/// A line of the description of an element: prose, a fence of a diagram, a comment or a `Key: value`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    raw: Option<String>,
    pub key: Option<String>,
    pub value: String,
    /// Inside a fenced block: a diagram, not prose.
    pub fenced: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Examples {
    lead: Vec<String>,
    title: Option<String>,
    pub table: Table,
}

impl Examples {
    /// A table just offered, with nothing in it yet, is not in the file.
    fn written(&self) -> bool {
        self.title.is_some() || self.table.rows.iter().any(|row| row.cells.iter().any(|cell| !cell.is_empty()))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Element {
    pub kind: Kind,
    pub outline: bool,
    prefix: String,
    /// Comments and blank lines above the title, and its lines of tags.
    before: Vec<String>,
    title_raw: Option<String>,
    keyword: String,
    pub title: String,
    pub notes: Vec<Note>,
    /// The `Background:` line of a spec, with what is above it.
    background: Option<(Vec<String>, String)>,
    pub steps: Vec<Step>,
    pub examples: Option<Examples>,
    /// The column whose header is empty while its name is written over, and the name the steps
    /// still call it by.
    renaming: Option<(usize, String)>,
    /// Blank and comment lines after the last thing.
    tail: Vec<String>,
    suffix: String,
    indent: String,
    eol: String,
}

const DESCRIPTION_KEYS: [&str; 8] = ["rests on", "applies to", "criteria", "crosses", "assets", "evidence", "when", "then"];

fn description_key(line: &str) -> Option<(String, String)> {
    let (key, value) = line.split_once(':')?;
    let key = key.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
    DESCRIPTION_KEYS.contains(&key.as_str()).then(|| (key, value.trim().to_owned()))
}

fn title_keyword(line: &str) -> Option<(&'static str, &str)> {
    let line = line.trim_start();
    ["Feature:", "Rule:", "Scenario Outline:", "Scenario Template:", "Scenario:", "Example:", "Background:"]
        .into_iter().find_map(|keyword| line.strip_prefix(keyword).map(|rest| (keyword, rest.trim())))
}

fn step_keyword(line: &str) -> Option<(&str, &str)> {
    let line = line.trim_start();
    ["Given", "When", "Then", "And", "But", "*"].into_iter().find_map(|keyword| {
        let rest = line.strip_prefix(keyword)?;
        let rest_trimmed = rest.trim_end_matches(['\r', '\n']);
        (rest_trimmed.is_empty() || rest.starts_with(' ') || rest.starts_with('\t'))
            .then(|| (keyword, rest_trimmed.trim()))
    })
}

fn indent_of(line: &str) -> String {
    line.chars().take_while(|c| *c == ' ' || *c == '\t').collect()
}

fn fence(line: &str) -> Option<&'static str> {
    let line = line.trim_start();
    ["```", "\"\"\""].into_iter().find(|mark| line.starts_with(mark))
}

/// The lines, counted from 0, that hold a title, outside any fence.
fn titles(lines: &[&str]) -> Vec<usize> {
    let mut open: Option<&str> = None;
    let mut found = vec![];
    for (at, line) in lines.iter().enumerate() {
        match (open, fence(line)) {
            (Some(mark), Some(now)) if mark == now => open = None,
            (None, Some(now)) => open = Some(now),
            (None, None) if title_keyword(line).is_some() => found.push(at),
            _ => {}
        }
    }
    found
}

/// The first line, counted from 0, of what is above the title at `at`: its tags and comments.
fn block_start(lines: &[&str], at: usize) -> usize {
    at - lines[..at].iter().rev().take_while(|line| line.trim_start().starts_with(['@', '#'])).count()
}

/// The titles of the features, rules and scenarios of `text`, with their line counted from 1.
pub fn outline(text: &str) -> Vec<(u32, Kind, String)> {
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    titles(&lines).into_iter().filter_map(|at| {
        let (keyword, title) = title_keyword(lines[at])?;
        let kind = match keyword {
            "Feature:" | "Rule:" => Kind::Spec,
            "Background:" => return None,
            _ => Kind::Scenario,
        };
        Some((at as u32 + 1, kind, title.to_owned()))
    }).collect()
}

/// The specs the element on `line` is inside, outermost first: the feature, and the rule when there
/// is one.
pub fn above(text: &str, line: u32) -> Vec<(u32, String)> {
    let mut specs: Vec<(u32, String)> = outline(text).into_iter().filter(|(at, kind, _)| *at < line && *kind == Kind::Spec)
        .map(|(at, _, title)| (at, title)).collect();
    if specs.len() > 2 {
        specs.drain(1..specs.len() - 1);
    }
    specs
}

impl Element {
    /// The element whose title is on `line`, counted from 1.
    pub fn open(text: &str, line: u32) -> Option<Element> {
        let lines: Vec<&str> = text.split_inclusive('\n').collect();
        let all = titles(&lines);
        let at = (line as usize).checked_sub(1)?;
        let position = all.iter().position(|title| *title == at)?;
        let (keyword, title) = title_keyword(lines[at])?;
        let kind = match keyword {
            "Feature:" | "Rule:" => Kind::Spec,
            "Background:" => return None,
            _ => Kind::Scenario,
        };
        // A spec takes in its background; the next element starts above its own title.
        let mut next = position + 1;
        let background_at = (kind == Kind::Spec).then(|| all.get(next).copied()).flatten()
            .filter(|title| title_keyword(lines[*title]).is_some_and(|(keyword, _)| keyword == "Background:"));
        if background_at.is_some() {
            next += 1;
        }
        let start = block_start(&lines, at);
        let end = all.get(next).map_or(lines.len(), |title| block_start(&lines, *title));
        let eol = if text.contains("\r\n") { "\r\n" } else { "\n" };
        let mut element = Element {
            kind, outline: keyword.starts_with("Scenario O") || keyword.starts_with("Scenario T"),
            prefix: lines[..start].concat(),
            before: lines[start..at].iter().map(|line| (*line).to_owned()).collect(),
            title_raw: Some(lines[at].to_owned()), keyword: keyword.to_owned(), title: title.to_owned(),
            notes: vec![], background: None, steps: vec![], examples: None, renaming: None, tail: vec![],
            suffix: lines[end..].concat(), indent: indent_of(lines[at]), eol: eol.to_owned(),
        };
        element.read(&lines[at + 1..end]);
        Some(element)
    }

    fn read(&mut self, lines: &[&str]) {
        let mut pending: Vec<String> = vec![];
        let mut phase = Phase::Given;
        let mut fenced: Option<&str> = None;
        let mut in_examples = false;
        for line in lines {
            let trimmed = line.trim();
            let started = !self.steps.is_empty() || self.background.is_some() || self.examples.is_some();
            if let Some(mark) = fenced {
                if fence(line) == Some(mark) {
                    fenced = None;
                }
                self.notes.push(Note { raw: Some((*line).to_owned()), key: None, value: trimmed.to_owned(), fenced: true });
                continue;
            }
            if let Some(mark) = fence(line).filter(|_| !started) {
                self.drain(&mut pending);
                fenced = Some(mark);
                self.notes.push(Note { raw: Some((*line).to_owned()), key: None, value: trimmed.to_owned(), fenced: true });
                continue;
            }
            if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with('@') {
                pending.push((*line).to_owned());
                continue;
            }
            if let Some((keyword, _)) = title_keyword(line) {
                if keyword == "Background:" {
                    let mut lead = std::mem::take(&mut pending);
                    if self.steps.is_empty() {
                        lead = lead.into_iter().collect();
                    }
                    self.background = Some((lead, (*line).to_owned()));
                    continue;
                }
            }
            if trimmed.starts_with("Examples:") || trimmed.starts_with("Scenarios:") {
                in_examples = true;
                self.examples = Some(Examples { lead: std::mem::take(&mut pending), title: Some((*line).to_owned()), table: Table { rows: vec![], indent: format!("{}  ", indent_of(line)) } });
                continue;
            }
            if trimmed.starts_with('|') {
                let row = TableRow { lead: std::mem::take(&mut pending), raw: Some((*line).to_owned()), cells: cells(trimmed) };
                if in_examples {
                    if let Some(examples) = self.examples.as_mut() {
                        if examples.table.rows.is_empty() {
                            examples.table.indent = indent_of(line);
                        }
                        examples.table.rows.push(row);
                    }
                } else if let Some(step) = self.steps.last_mut() {
                    let table = step.table.get_or_insert_with(|| Table { rows: vec![], indent: indent_of(line) });
                    table.rows.push(row);
                } else {
                    pending = row.lead;
                    pending.push((*line).to_owned());
                }
                continue;
            }
            // A feature or rule has steps only in its background: before it such a line is prose.
            let has_steps = self.kind == Kind::Scenario || self.background.is_some();
            if let Some((keyword, text)) = step_keyword(line).filter(|_| has_steps) {
                phase = match keyword {
                    "Given" => Phase::Given,
                    "When" => Phase::When,
                    "Then" => Phase::Then,
                    _ => phase,
                };
                self.steps.push(Step {
                    lead: std::mem::take(&mut pending), phase, raw: Some((*line).to_owned()), keyword: keyword.to_owned(),
                    text: text.to_owned(), read: Some((keyword.to_owned(), text.to_owned())), table: None,
                });
                continue;
            }
            self.drain(&mut pending);
            let (key, value) = match description_key(trimmed) {
                Some((key, value)) => (Some(key), value),
                None => (None, trimmed.to_owned()),
            };
            self.notes.push(Note { raw: Some((*line).to_owned()), key, value, fenced: false });
        }
        self.tail = pending;
    }

    /// Comments and blank lines between two lines of a description are lines of it.
    fn drain(&mut self, pending: &mut Vec<String>) {
        for line in pending.drain(..) {
            let value = line.trim().to_owned();
            self.notes.push(Note { raw: Some(line), key: None, value, fenced: false });
        }
    }

    pub fn step_indent(&self) -> String {
        self.steps.iter().find_map(|step| step.raw.as_deref().map(indent_of)).unwrap_or_else(|| format!("{}  ", self.indent))
    }

    pub fn set_title(&mut self, title: &str) {
        if title != self.title {
            self.title = title.to_owned();
            self.title_raw = None;
        }
    }

    /// The steps of `phase`, by their place among all the steps.
    pub fn steps_of(&self, phase: Phase) -> Vec<usize> {
        (0..self.steps.len()).filter(|at| self.steps[*at].phase == phase).collect()
    }

    /// Puts an empty step of `phase` after its `after`th one, or at the end of the phase, and says
    /// where it is among all the steps.
    pub fn add_step(&mut self, phase: Phase, after: Option<usize>) -> usize {
        let mine = self.steps_of(phase);
        let at = match after.and_then(|after| mine.get(after)) {
            Some(at) => at + 1,
            None => mine.last().map_or_else(|| self.steps.iter().position(|step| step.phase > phase).unwrap_or(self.steps.len()), |at| at + 1),
        };
        self.steps.insert(at, Step::new(phase, ""));
        at
    }

    /// Moves a step one place up or down within its phase, with its comments and table.
    pub fn move_step(&mut self, at: usize, down: bool) -> Option<usize> {
        let other = if down { at + 1 } else { at.checked_sub(1)? };
        if self.steps.get(other)?.phase != self.steps.get(at)?.phase {
            return None;
        }
        self.steps.swap(at, other);
        Some(other)
    }

    /// The values of the lines `key: value` of the description.
    pub fn values(&self, key: &str) -> Vec<&str> {
        self.notes.iter().filter(|note| note.key.as_deref() == Some(key)).map(|note| note.value.as_str()).collect()
    }

    /// Writes the lines of `key`: the ones that stay keep their bytes, and new ones go after them.
    pub fn set_values(&mut self, key: &str, values: &[String]) {
        let mut values = values.iter();
        let mut last = None;
        let mut at = 0;
        while at < self.notes.len() {
            if self.notes[at].key.as_deref() != Some(key) {
                at += 1;
                continue;
            }
            match values.next() {
                Some(value) => {
                    if self.notes[at].value != *value {
                        self.notes[at].value = value.clone();
                        self.notes[at].raw = None;
                    }
                    last = Some(at);
                    at += 1;
                }
                None => {
                    self.notes.remove(at);
                }
            }
        }
        let mut at = last.map_or_else(|| self.description_end(), |last| last + 1);
        for value in values {
            self.notes.insert(at, Note { raw: None, key: Some(key.to_owned()), value: value.clone(), fenced: false });
            at += 1;
        }
    }

    /// Before the blank lines that end the description.
    fn description_end(&self) -> usize {
        self.notes.len() - self.notes.iter().rev().take_while(|note| note.key.is_none() && note.value.is_empty()).count()
    }

    /// The prose of the description, one text per line.
    pub fn prose(&self) -> Vec<String> {
        self.notes.iter().filter(|note| note.key.is_none() && !note.fenced && !note.value.starts_with('#'))
            .map(|note| note.value.clone()).skip_while(String::is_empty).collect::<Vec<_>>()
            .into_iter().rev().skip_while(|line| line.is_empty()).collect::<Vec<_>>().into_iter().rev().collect()
    }

    /// Writes the prose where it was, or above the keys.
    pub fn set_prose(&mut self, lines: &[String]) {
        if lines == self.prose().as_slice() {
            return;
        }
        let is_prose = |note: &Note| note.key.is_none() && !note.fenced && !note.value.starts_with('#');
        let first = self.notes.iter().position(|note| is_prose(note) && !note.value.is_empty()).unwrap_or(0);
        let old: Vec<Note> = std::mem::take(&mut self.notes);
        let mut kept = vec![];
        let mut at = None;
        let mut spare: std::collections::VecDeque<Note> = old.iter().filter(|note| is_prose(note)).cloned().collect();
        for (index, note) in old.into_iter().enumerate() {
            if !is_prose(&note) {
                kept.push(note);
            } else if index >= first && at.is_none() {
                at = Some(kept.len());
            }
        }
        let new = lines.iter().map(|line| match spare.iter().position(|note| note.value == *line) {
            Some(found) => spare.remove(found).expect("found"),
            None => Note { raw: None, key: None, value: line.clone(), fenced: false },
        });
        let at = at.unwrap_or(0);
        let new: Vec<Note> = new.collect();
        kept.splice(at..at, new);
        self.notes = kept;
    }

    /// The tags of the lines above the title.
    pub fn tags(&self) -> Vec<String> {
        self.before.iter().filter(|line| line.trim_start().starts_with('@'))
            .flat_map(|line| line.split_whitespace().take_while(|word| !word.starts_with('#')).map(str::to_owned).collect::<Vec<_>>())
            .collect()
    }

    /// Takes out the tags `drop` names and writes `add` after the ones left, only in the lines the
    /// change is about.
    pub fn retag(&mut self, drop: impl Fn(&str) -> bool, add: &[String]) {
        let eol = self.eol.clone();
        for line in &mut self.before {
            if !line.trim_start().starts_with('@') || !line.split_whitespace().any(&drop) {
                continue;
            }
            let kept: Vec<&str> = line.split_whitespace().filter(|word| !drop(word)).collect();
            *line = if kept.is_empty() { String::new() } else { format!("{}{}{eol}", indent_of(line), kept.join(" ")) };
        }
        self.before.retain(|line| !line.is_empty());
        let add: Vec<&String> = add.iter().filter(|tag| !self.tags().contains(tag)).collect();
        if add.is_empty() {
            return;
        }
        let add = add.iter().map(|tag| tag.as_str()).collect::<Vec<_>>().join(" ");
        match self.before.iter().rposition(|line| line.trim_start().starts_with('@')) {
            Some(at) => {
                let line = &self.before[at];
                self.before[at] = format!("{} {add}{eol}", line.trim_end());
            }
            None => self.before.push(format!("{}{add}{eol}", self.indent)),
        }
    }

    pub fn comments_above(&self) -> impl Iterator<Item = &str> {
        self.before.iter().chain(&self.tail).map(|line| line.trim()).filter(|line| line.starts_with('#'))
    }

    /// The placeholders `<name>` of the steps and their tables.
    pub fn placeholders(&self) -> Vec<String> {
        let mut found: Vec<String> = vec![];
        let texts = self.steps.iter().flat_map(|step| {
            std::iter::once(step.text.as_str()).chain(step.table.iter().flat_map(|table| table.rows.iter().flat_map(|row| row.cells.iter().map(String::as_str))))
        });
        for text in texts {
            for name in placeholders_of(text) {
                if !found.iter().any(|other| other == name) {
                    found.push(name.to_owned());
                }
            }
        }
        found
    }

    /// Renames a column of the cases, and it in every step.
    pub fn rename_column(&mut self, column: usize, name: &str) {
        let Some(header) = self.examples.as_ref().and_then(|examples| examples.table.rows.first()).and_then(|row| row.cells.get(column)).cloned() else { return };
        let old = match self.renaming.take() {
            Some((at, old)) if at == column && header.is_empty() => old,
            _ => header,
        };
        if let Some(examples) = self.examples.as_mut() {
            examples.table.set_cell(0, column, name.to_owned());
        }
        if name.is_empty() {
            self.renaming = Some((column, old));
            return;
        }
        if old.is_empty() {
            return;
        }
        let (from, to) = (format!("<{old}>"), format!("<{name}>"));
        for step in &mut self.steps {
            step.text = step.text.replace(&from, &to);
            if let Some(table) = step.table.as_mut() {
                let cells: Vec<(usize, usize, String)> = table.rows.iter().enumerate().flat_map(|(row, cells)| {
                    cells.cells.iter().enumerate().filter(|(_, cell)| cell.contains(&from)).map(move |(at, cell)| (row, at, cell.clone()))
                }).collect();
                for (row, at, cell) in cells {
                    table.set_cell(row, at, cell.replace(&from, &to));
                }
            }
        }
    }

    /// The `Examples:` table, made empty with `columns` and `rows` cases when there is none.
    pub fn cases(&mut self, columns: usize, rows: usize) -> &mut Table {
        let indent = self.indent.clone();
        if !self.outline && self.kind == Kind::Scenario {
            self.outline = true;
            self.keyword = "Scenario Outline:".into();
            self.title_raw = None;
        }
        &mut self.examples.get_or_insert_with(|| Examples { lead: vec![], title: None, table: Table::empty(columns, rows + 1, &format!("{indent}    ")) }).table
    }

    /// The whole file with this element in it. A step left empty is not written.
    pub fn render(&self) -> String {
        let eol = self.eol.as_str();
        let mut out = self.prefix.clone();
        self.before.iter().for_each(|line| out.push_str(line));
        match &self.title_raw {
            Some(raw) => out.push_str(raw),
            None => {
                let keyword = match self.examples.as_ref().filter(|examples| !examples.written()) {
                    Some(_) if self.keyword == "Scenario Outline:" => "Scenario:",
                    _ => self.keyword.as_str(),
                };
                out.push_str(&format!("{}{keyword} {}{eol}", self.indent, self.title));
            }
        }
        for note in &self.notes {
            match &note.raw {
                Some(raw) => out.push_str(raw),
                None => match &note.key {
                    Some(key) if note.value.is_empty() => {
                        let _ = key;
                    }
                    Some(key) => out.push_str(&format!("{}{}: {}{eol}", self.step_indent(), capitalized(key), note.value)),
                    None if note.value.is_empty() => out.push_str(eol),
                    None => out.push_str(&format!("{}{}{eol}", self.indent.clone() + "  ", note.value)),
                },
            }
        }
        if self.kind == Kind::Spec && self.steps.iter().any(Step::written) {
            match &self.background {
                Some((lead, title)) => {
                    lead.iter().for_each(|line| out.push_str(line));
                    out.push_str(title);
                }
                None => out.push_str(&format!("{eol}{}  Background:{eol}", self.indent)),
            }
        } else if let Some((lead, title)) = self.background.as_ref().filter(|_| self.steps.is_empty()) {
            lead.iter().for_each(|line| out.push_str(line));
            out.push_str(title);
        }
        let indent = if self.kind == Kind::Spec && self.background.is_none() { format!("{}    ", self.indent) } else { self.step_indent() };
        let mut previous = None;
        for step in self.steps.iter().filter(|step| step.written()) {
            step.lead.iter().for_each(|line| out.push_str(line));
            let first = previous != Some(step.phase);
            previous = Some(step.phase);
            let keyword = match step.keyword.as_str() {
                _ if first => step.phase.keyword(),
                "But" => "But",
                "*" => "*",
                _ => "And",
            };
            let unchanged = step.read.as_ref().is_some_and(|(read_keyword, text)| read_keyword == keyword && *text == step.text);
            match &step.raw {
                Some(raw) if unchanged => out.push_str(raw),
                _ => out.push_str(&format!("{indent}{keyword} {}{eol}", step.text)),
            }
            if let Some(table) = &step.table {
                table.render(eol, &mut out);
            }
        }
        if let Some(examples) = self.examples.as_ref().filter(|examples| examples.written()) {
            examples.lead.iter().for_each(|line| out.push_str(line));
            match &examples.title {
                Some(title) => out.push_str(title),
                None => out.push_str(&format!("{eol}{}  Examples:{eol}", self.indent)),
            }
            examples.table.render(eol, &mut out);
        }
        self.tail.iter().for_each(|line| out.push_str(line));
        if !self.suffix.is_empty() {
            if !out.ends_with('\n') {
                out.push_str(eol);
            }
            out.push_str(&self.suffix);
        }
        out
    }
}

fn capitalized(key: &str) -> String {
    let mut chars = key.chars();
    chars.next().map(|first| first.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

/// The names `<name>` of `text`, as Probata reads them.
pub fn placeholders_of(text: &str) -> impl Iterator<Item = &str> {
    text.split('<').skip(1).filter_map(|part| part.split_once('>').map(|(name, _)| name))
        .filter(|name| !name.is_empty() && !name.contains(char::is_whitespace))
}

/// A new empty scenario, a blank line apart, at the end of the spec whose title is on `spec`: before
/// the next rule, or at the end of the file. Returns the file and the line of its title.
pub fn append_scenario(text: &str, spec: u32, title: &str) -> (String, u32) {
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let is = |at: usize, wanted: &str| title_keyword(lines[at]).is_some_and(|(keyword, _)| keyword == wanted);
    let all = titles(&lines);
    let from = (spec as usize).saturating_sub(1);
    let next = all.iter().copied().find(|at| *at > from && is(*at, "Rule:"));
    let end = next.map_or(lines.len(), |at| block_start(&lines, at));
    let indent = all.iter().copied().filter(|at| *at > from && *at < end && !is(*at, "Rule:") && !is(*at, "Background:")).last()
        .map(|at| indent_of(lines[at]))
        .unwrap_or_else(|| format!("{}  ", lines.get(from).map_or_else(String::new, |line| indent_of(line))));
    let eol = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let mut out = lines[..end].concat();
    if !out.ends_with('\n') {
        out.push_str(eol);
    }
    if !out.lines().last().is_some_and(|line| line.trim().is_empty()) {
        out.push_str(eol);
    }
    let line = out.lines().count() as u32 + 1;
    out.push_str(&format!("{indent}Scenario: {title}{eol}"));
    if end < lines.len() {
        out.push_str(eol);
        out.push_str(&lines[end..].concat());
    }
    (out, line)
}
