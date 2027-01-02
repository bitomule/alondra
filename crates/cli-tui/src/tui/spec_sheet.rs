// implements: task-specs-screen
//! The sheet of an element of the specs: its fields by name, written over the text of its file. The
//! sheet keeps no text of its own: each change writes the file the text view shows.
use std::path::Path;

use alondra_domain_model::specs::handle;
use alondra_spec_sheet::decision::Decision;
use alondra_spec_sheet::feature::{self, Element, Kind, Phase, JUDGMENTS};
use alondra_spec_sheet::machine::{self, Event, Machine, State};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use alondra_spec_help::Problem;
use super::spec_editor::Editor;

/// What `e` or a command opens a sheet on.
#[derive(Clone, Debug)]
pub(super) struct Wanted {
    pub what: What,
    pub line: u32,
    /// A decision the project already had keeps its title.
    pub locked: bool,
    pub start: Option<Start>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum What {
    /// The feature, rule or scenario at the line.
    Element,
    Decision,
    Machine,
    Settings,
    Component,
    /// Whatever the file and line hold.
    Any,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Start {
    Works,
    Rejected,
    Varied,
    Limit,
    Seen,
    Blank,
}

impl Start {
    pub const ALL: [Start; 6] = [Start::Works, Start::Rejected, Start::Varied, Start::Limit, Start::Seen, Start::Blank];

    pub fn label(self) -> &'static str {
        match self {
            Self::Works => tr!("Something that works", "Algo que funciona"),
            Self::Rejected => tr!("Something that is refused", "Algo que se rechaza"),
            Self::Varied => tr!("The same with several values", "Lo mismo con varios datos"),
            Self::Limit => tr!("A limit", "Un límite"),
            Self::Seen => tr!("Something that is looked at", "Algo que se mira"),
            Self::Blank => tr!("Blank", "En blanco"),
        }
    }

    pub fn hint(self, phase: Phase, at: usize) -> &'static str {
        match (self, phase, at) {
            (Self::Works, Phase::Given, 0) => tr!("the situation it starts from", "la situación de partida"),
            (Self::Works, Phase::When, 0) => tr!("what someone does", "lo que alguien hace"),
            (Self::Works, Phase::Then, 0) => tr!("what they get", "lo que consigue"),
            (Self::Rejected, Phase::Given, 0) => tr!("the situation in which it cannot be done", "la situación en la que no se puede"),
            (Self::Rejected, Phase::When, 0) => tr!("what someone tries", "lo que alguien intenta"),
            (Self::Rejected, Phase::Then, 0) => tr!("it is refused with the message “…”", "se rechaza con el mensaje «…»"),
            (Self::Rejected, Phase::Then, 1) => tr!("everything stays as it was", "todo queda como estaba"),
            (Self::Varied, Phase::Given, 0) => tr!("what changes in each case goes in the table", "lo que cambia en cada caso va en la tabla"),
            (Self::Seen, Phase::Then, 0) => tr!("what is seen", "lo que se ve"),
            _ => "",
        }
    }

    fn steps(self, phase: Phase) -> usize {
        match (self, phase) {
            (Self::Rejected, Phase::Then) => 2,
            _ => 1,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Key {
    Title,
    Prose(usize),
    Step(usize),
    Cell(usize, usize, usize),
    AddStep(Phase),
    Check,
    Criteria(usize),
    AddCriteria,
    Evidence(usize),
    AddEvidence,
    Rest(usize),
    AddRest,
    Case(usize, usize),
    Section(usize, usize),
    State(usize),
    AddState,
    Event(usize, usize),
    AddEvent,
    Fix(usize, usize),
}

impl Key {
    /// The field the key belongs to, so Tab goes to the next one. A step's is that of its phase,
    /// which only the sheet knows.
    fn field(self) -> u16 {
        match self {
            Self::Title => 0,
            Self::Prose(_) => 1,
            Self::Step(_) | Self::Cell(..) | Self::AddStep(_) => 2,
            Self::Case(..) => 6,
            Self::Check => 7,
            Self::Criteria(_) | Self::AddCriteria => 8,
            Self::Evidence(_) | Self::AddEvidence => 9,
            Self::Rest(_) | Self::AddRest => 10,
            Self::Section(section, _) => 20 + section as u16,
            Self::State(_) | Self::AddState => 11,
            Self::Event(..) | Self::AddEvent => 12,
            Self::Fix(..) => 13,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Fix {
    Focus(Key),
    Write(Phase),
    AddCriteria,
    AddEvidence,
    UseDecision(usize, String),
    ChooseDecision(usize),
    DropDecision(usize),
    AddColumn(String),
    DropBrackets(String),
    PickInitial,
    UseState(usize, String),
    PickTo(usize),
    AddEventTo(String),
    AddEventFrom(String),
    RemoveState(usize),
    MarkFinal(usize),
    ViewText(u32),
}

/// Something to put right, said beside its field.
#[derive(Clone, Debug)]
pub(super) struct Issue {
    pub at: Option<Key>,
    pub field: u16,
    pub said: String,
    pub fixes: Vec<(String, Fix)>,
}

pub(super) enum Doc {
    Element(Box<Element>),
    Decision(Box<Decision>),
    Machine(Box<Machine>),
}

#[derive(Clone, Debug)]
pub(super) struct Choice {
    pub label: String,
    pub note: String,
    pub value: String,
    pub current: bool,
    pub marked: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Ask {
    Check,
    Rest(Option<usize>),
    From(usize),
    To(usize),
    Initial,
    State(usize),
}

pub(super) struct Pick {
    pub ask: Ask,
    pub title: &'static str,
    pub items: Vec<Choice>,
    pub sel: usize,
    pub query: String,
    pub multi: bool,
}

impl Pick {
    pub fn shown(&self) -> Vec<usize> {
        let query = self.query.to_lowercase();
        (0..self.items.len()).filter(|at| self.items[*at].label.to_lowercase().contains(&query)).collect()
    }
}

/// What a step of the history puts back.
pub struct Restored {
    pub path: String,
    pub text: String,
    pub title: String,
    pub others: Vec<(String, Option<String>)>,
}

#[derive(Clone)]
struct Snapshot {
    text: String,
    /// The title as written, which the text of an existing element only holds once it renamed it.
    title: String,
    key: Key,
    col: usize,
    path: String,
    /// The other files a rename wrote, as they were; none for a file that did not exist.
    others: Vec<(String, Option<String>)>,
}

pub(super) struct Sheet {
    pub path: String,
    pub doc: Doc,
    pub key: Key,
    pub col: usize,
    pub pick: Option<Pick>,
    /// The state about to be taken out, asked first.
    pub confirm: Option<usize>,
    pub locked: bool,
    pub start: Option<Start>,
    /// A sheet of something new, which is written only once something is.
    pub new: bool,
    original: String,
    /// The title the element had, which a change renames from.
    title_was: String,
    pub title: String,
    pub name_error: Option<String>,
    pub cell_error: bool,
    pub left: Vec<u16>,
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    /// The last change, so that writing on in one place is one step back.
    coalescing: Option<Key>,
    /// The components a fix may offer: their decisions by id and title.
    pub decisions: Vec<(String, String)>,
    pub runners: Vec<String>,
    pub component: String,
    /// What the spec above already says of how it is checked.
    pub inherited: Vec<String>,
    pub top: usize,
    /// The columns of the last drawing, which Up and Down move by.
    pub width: usize,
    pub rows: Vec<Row>,
    /// Which element of the file it is, by its place among their titles.
    index: usize,
}

/// A row of the last drawing that holds a place of the cursor.
#[derive(Clone, Copy, Debug)]
pub(super) struct Row {
    pub key: Key,
    pub from: usize,
    pub to: usize,
    pub x: usize,
    pub y: usize,
}

fn kebab(name: &str) -> String {
    probata::rules::slug(name)
}

pub(super) fn spaced(name: &str) -> String {
    name.replace('-', " ")
}

fn chars(text: &str) -> usize {
    text.chars().count()
}

fn spliced(text: &str, at: usize, cut: usize, add: &str) -> String {
    let mut out: String = text.chars().take(at).collect();
    out.push_str(add);
    out.extend(text.chars().skip(at + cut));
    out
}

/// What a sheet holds, or why the file opens as text instead.
pub(super) fn open(path: &str, text: &str, wanted: &Wanted, unreadable: bool) -> Result<Sheet, String> {
    if wanted.what == What::Settings {
        return Err(tr!("The settings of the project are edited as text", "Los ajustes del proyecto se editan como texto").into());
    }
    if wanted.what == What::Component {
        return Err(tr!("A component is edited as text; its specs and decisions have a sheet", "Un componente se edita como texto; sus specs y decisiones tienen ficha").into());
    }
    let language = text.lines().next().and_then(|line| line.trim_start().strip_prefix("# language:")).map(str::trim);
    if path.ends_with(".feature") && language.is_some_and(|language| language != "en") {
        return Err(tr!("Specs with keywords in another language are edited as text", "Las specs con las palabras clave en otro idioma se editan como texto").into());
    }
    if unreadable {
        return Err(tr!("This file has an error that keeps it from being read: correct it here", "Este fichero tiene un error que impide leerlo: corrígelo aquí").into());
    }
    let mut wanted = wanted.clone();
    if path.ends_with(".feature") {
        wanted.line += text.lines().skip(wanted.line.saturating_sub(1) as usize).take_while(|line| above_a_title(line)).count() as u32;
    }
    let none = || tr!("This has no sheet: it is edited as text", "Esto no tiene ficha: se edita como texto").to_owned();
    let doc = if path.ends_with(".md") {
        Doc::Decision(Box::new(Decision::open(text)))
    } else if path.ends_with(".toml") {
        let id = machine::id_at(text, wanted.line).ok_or_else(|| tr!("The settings of the project are edited as text", "Los ajustes del proyecto se editan como texto").to_owned())?;
        Doc::Machine(Box::new(Machine::open(text, &id).ok_or_else(none)?))
    } else {
        let all = feature::outline(text);
        let line = all.iter().rev().find(|(line, ..)| *line <= wanted.line).or_else(|| all.first()).map(|(line, ..)| *line).ok_or_else(none)?;
        Doc::Element(Box::new(Element::open(text, line).ok_or_else(none)?))
    };
    Ok(Sheet::over(path, text, doc, &wanted))
}

impl Sheet {
    fn over(path: &str, text: &str, doc: Doc, wanted: &Wanted) -> Sheet {
        let title = match &doc {
            Doc::Element(element) => element.title.clone(),
            Doc::Decision(decision) => decision.title.clone(),
            Doc::Machine(machine) => machine.id.clone(),
        };
        let mut sheet = Sheet {
            path: path.to_owned(), doc, key: Key::Title, col: chars(&title), pick: None, confirm: None, locked: wanted.locked, start: wanted.start,
            new: wanted.start.is_some(), original: text.to_owned(), title_was: title.clone(), title, name_error: None, cell_error: false,
            left: vec![], undo: vec![], redo: vec![], coalescing: None, decisions: vec![], runners: vec![], component: String::new(),
            inherited: vec![], top: 0, width: 80, rows: vec![], index: 0,
        };
        if let Doc::Element(_) = sheet.doc {
            let line = feature::outline(text).into_iter().rev().find(|(line, ..)| *line <= wanted.line);
            sheet.index = line.and_then(|(line, ..)| feature::outline(text).iter().position(|(other, ..)| *other == line)).unwrap_or(0);
        }
        if matches!(sheet.doc, Doc::Machine(_)) {
            sheet.key = Key::State(0);
            sheet.col = 0;
        }
        sheet
    }

    /// Where the element's title is in `text`: the outline entry it was opened as.
    pub fn title_line_in(&self, text: &str) -> u32 {
        feature::outline(text).get(self.index).map_or(1, |(line, ..)| *line)
    }

    /// A step back to the text as it was before what was written in the text view.
    pub fn remember_text(&mut self, text: String) {
        self.undo.push(Snapshot { path: self.path.clone(), others: vec![], text, title: self.title.clone(), key: self.key, col: self.col });
        self.redo.clear();
        self.coalescing = None;
    }

    /// The line and column, counted from 0, of the cursor in the text of the sheet.
    pub fn marked_position(&self) -> Option<(usize, usize)> {
        const MARK: char = '\u{1}';
        let value = self.value(self.key)?;
        let mut other = self.clone_doc();
        other.set(self.key, spliced(&value, self.col.min(chars(&value)), 0, &MARK.to_string()));
        let text = other.text();
        text.lines().enumerate().find_map(|(row, line)| line.chars().position(|c| c == MARK).map(|col| (row, col)))
    }

    /// Puts the cursor on the field that holds the place `cursor` of `text`.
    pub fn place_at(&mut self, text: &str, line: u32, (row, col): (usize, usize)) {
        const MARK: char = '\u{1}';
        let marked: String = text.split_inclusive('\n').enumerate().map(|(at, whole)| {
            if at != row {
                return whole.to_owned();
            }
            let split = whole.char_indices().nth(col).map_or_else(|| whole.trim_end_matches(['\r', '\n']).len(), |(at, _)| at);
            format!("{}{MARK}{}", &whole[..split], &whole[split..])
        }).collect();
        let mut probe = self.clone_doc();
        probe.reread(&marked, line);
        let places = probe.places(&[]);
        for key in places {
            if let Some(value) = probe.value(key)
                && let Some(at) = value.chars().position(|c| c == MARK)
            {
                self.key = key;
                self.col = at;
                return;
            }
        }
    }

    fn clone_doc(&self) -> Sheet {
        let doc = match &self.doc {
            Doc::Element(element) => Doc::Element(element.clone()),
            Doc::Decision(decision) => Doc::Decision(decision.clone()),
            Doc::Machine(machine) => Doc::Machine(machine.clone()),
        };
        Sheet {
            path: self.path.clone(), doc, key: self.key, col: self.col, pick: None, confirm: None, locked: self.locked, start: self.start,
            new: self.new, original: self.original.clone(), title_was: self.title_was.clone(), title: self.title.clone(), name_error: None,
            cell_error: false, left: vec![], undo: vec![], redo: vec![], coalescing: None, decisions: self.decisions.clone(), runners: self.runners.clone(),
            component: self.component.clone(), inherited: self.inherited.clone(), top: 0, width: self.width, rows: vec![], index: self.index,
        }
    }

    pub fn field_of(&self, key: Key) -> u16 {
        match (self.element(), key) {
            (Some(element), Key::Step(at) | Key::Cell(at, ..)) => element.steps.get(at).map_or(2, |step| step_field(step.phase)),
            (_, Key::AddStep(phase)) => step_field(phase),
            _ => key.field(),
        }
    }

    /// The text a new sheet leaves in the file while nothing is written.
    pub fn original_text(&mut self, original: &str) {
        self.original = original.to_owned();
    }

    pub fn element(&self) -> Option<&Element> {
        match &self.doc {
            Doc::Element(element) => Some(element),
            _ => None,
        }
    }

    /// What the file holds with the sheet as it is, or the text it opened with while a new one has
    /// nothing written.
    pub fn text(&self) -> String {
        if self.new && !self.written() {
            return self.original.clone();
        }
        match &self.doc {
            Doc::Element(element) => element.render(),
            Doc::Decision(decision) => decision.render(),
            Doc::Machine(machine) => machine.render(),
        }
    }

    fn written(&self) -> bool {
        match &self.doc {
            Doc::Element(element) => {
                !element.title.trim().is_empty() || element.steps.iter().any(|step| !step.text.trim().is_empty())
            }
            _ => true,
        }
    }

    /// The text of the place the cursor writes in; none for a list or a way out.
    pub fn value(&self, key: Key) -> Option<String> {
        match (&self.doc, key) {
            (_, Key::Title) if !matches!(self.doc, Doc::Machine(_)) => Some(self.title.clone()),
            (Doc::Element(element), Key::Prose(at)) => Some(element.prose().get(at).cloned().unwrap_or_default()),
            (Doc::Element(element), Key::Step(at)) => element.steps.get(at).map(|step| step.text.clone()),
            (Doc::Element(element), Key::Cell(step, row, column)) => element.steps.get(step)?.table.as_ref()?.rows.get(row)?.cells.get(column).cloned(),
            (Doc::Element(element), Key::Case(row, column)) => element.examples.as_ref()?.table.rows.get(row)?.cells.get(column).cloned(),
            (Doc::Element(element), Key::Criteria(at)) => element.values("criteria").get(at).map(|value| (*value).to_owned()),
            (Doc::Element(element), Key::Evidence(at)) => element.values("evidence").get(at).map(|value| (*value).to_owned()),
            (Doc::Decision(decision), Key::Section(section, line)) => decision.sections.get(section).map(|section| section.lines.get(line).cloned().unwrap_or_default()),
            (Doc::Machine(machine), Key::State(at)) => machine.states.get(at).map(|state| spaced(&state.name)),
            (Doc::Machine(machine), Key::Event(at, 0)) => machine.events.get(at).map(|event| spaced(&event.name)),
            (Doc::Machine(machine), Key::Event(at, 3)) => machine.events.get(at).map(|event| event.guard.clone()),
            _ => None,
        }
    }

    fn set(&mut self, key: Key, text: String) {
        match (&mut self.doc, key) {
            (_, Key::Title) => {
                self.title = text;
                self.name_error = None;
                if self.new {
                    if let Doc::Element(element) = &mut self.doc {
                        element.set_title(self.title.trim());
                    }
                }
            }
            (Doc::Element(element), Key::Prose(at)) => {
                let mut lines = element.prose();
                if lines.len() <= at {
                    lines.resize(at + 1, String::new());
                }
                lines[at] = text;
                element.set_prose(&lines);
            }
            (Doc::Element(element), Key::Step(at)) => {
                if let Some(step) = element.steps.get_mut(at) {
                    step.text = text;
                }
            }
            (Doc::Element(element), Key::Cell(step, row, column)) => {
                if let Some(table) = element.steps.get_mut(step).and_then(|step| step.table.as_mut()) {
                    table.set_cell(row, column, text);
                }
            }
            (Doc::Element(element), Key::Case(0, column)) => element.rename_column(column, &text),
            (Doc::Element(element), Key::Case(row, column)) => {
                if let Some(examples) = element.examples.as_mut() {
                    examples.table.set_cell(row, column, text);
                }
            }
            (Doc::Element(element), Key::Criteria(at)) => set_listed(element, "criteria", at, text),
            (Doc::Element(element), Key::Evidence(at)) => set_listed(element, "evidence", at, text),
            (Doc::Decision(decision), Key::Section(section, line)) => {
                if let Some(section) = decision.sections.get_mut(section) {
                    if section.lines.len() <= line {
                        section.lines.resize(line + 1, String::new());
                    }
                    section.lines[line] = text;
                }
            }
            (Doc::Machine(machine), Key::State(at)) => {
                let name = text.clone();
                let slug = kebab(&name);
                if !slug.is_empty() && at < machine.states.len() {
                    let trailing = if name.ends_with(' ') { "-" } else { "" };
                    machine.rename_state(at, &format!("{slug}{trailing}"));
                }
            }
            (Doc::Machine(machine), Key::Event(at, column)) => {
                if let Some(event) = machine.events.get_mut(at) {
                    match column {
                        0 => {
                            let slug = kebab(&text);
                            let trailing = if text.ends_with(' ') { "-" } else { "" };
                            event.name = format!("{slug}{trailing}");
                        }
                        3 => event.guard = text,
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }

    /// Every place of the cursor, from the top.
    pub fn places(&self, issues: &[Issue]) -> Vec<Key> {
        let mut places = vec![];
        let fixes = |places: &mut Vec<Key>, field: u16| {
            for (n, issue) in issues.iter().enumerate().filter(|(_, issue)| issue.field == field) {
                places.extend((0..issue.fixes.len()).map(|at| Key::Fix(n, at)));
            }
        };
        if !matches!(self.doc, Doc::Machine(_)) {
            places.extend((0..).zip(issues).filter(|(_, issue)| issue.field == u16::MAX).flat_map(|(n, issue)| (0..issue.fixes.len()).map(move |at| Key::Fix(n, at))));
            places.push(Key::Title);
            fixes(&mut places, 0);
        }
        match &self.doc {
            Doc::Element(element) => {
                if element.kind == Kind::Spec {
                    places.extend((0..element.prose().len().max(1)).map(Key::Prose));
                    fixes(&mut places, 1);
                }
                let phases: &[Phase] = if element.kind == Kind::Spec { &[Phase::Given] } else { &[Phase::Given, Phase::When, Phase::Then] };
                for phase in phases {
                    for at in element.steps_of(*phase) {
                        places.push(Key::Step(at));
                        if let Some(table) = &element.steps[at].table {
                            for row in 0..table.rows.len() {
                                places.extend((0..table.columns()).map(|column| Key::Cell(at, row, column)));
                            }
                        }
                        for (n, issue) in issues.iter().enumerate().filter(|(_, issue)| issue.at == Some(Key::Step(at))) {
                            places.extend((0..issue.fixes.len()).map(|fix| Key::Fix(n, fix)));
                        }
                    }
                    if *phase != Phase::When || element.steps_of(*phase).is_empty() {
                        places.push(Key::AddStep(*phase));
                    }
                    for (n, issue) in issues.iter().enumerate().filter(|(_, issue)| issue.field == step_field(*phase) && !matches!(issue.at, Some(Key::Step(_)))) {
                        places.extend((0..issue.fixes.len()).map(|fix| Key::Fix(n, fix)));
                    }
                }
                if let Some(examples) = &element.examples {
                    for row in 0..examples.table.rows.len() {
                        places.extend((0..examples.table.columns()).map(|column| Key::Case(row, column)));
                    }
                    fixes(&mut places, 6);
                }
                if element.kind == Kind::Scenario {
                    places.push(Key::Check);
                    fixes(&mut places, 7);
                    if self.judged() {
                        places.extend((0..element.values("criteria").len()).map(Key::Criteria));
                        places.push(Key::AddCriteria);
                        fixes(&mut places, 8);
                    }
                    if self.looks_at_files() {
                        places.extend((0..element.values("evidence").len()).map(Key::Evidence));
                        places.push(Key::AddEvidence);
                        fixes(&mut places, 9);
                    }
                }
                places.extend((0..self.rests().len()).map(Key::Rest));
                places.push(Key::AddRest);
                fixes(&mut places, 10);
            }
            Doc::Decision(decision) => {
                for (n, section) in decision.sections.iter().enumerate() {
                    places.extend((0..section.lines.len().max(1)).map(|line| Key::Section(n, line)));
                }
            }
            Doc::Machine(machine) => {
                for at in 0..machine.states.len() {
                    places.push(Key::State(at));
                    for (n, issue) in issues.iter().enumerate().filter(|(_, issue)| issue.at == Some(Key::State(at))) {
                        places.extend((0..issue.fixes.len()).map(|fix| Key::Fix(n, fix)));
                    }
                }
                places.push(Key::AddState);
                for (n, issue) in issues.iter().enumerate().filter(|(_, issue)| issue.field == 11 && !matches!(issue.at, Some(Key::State(_)))) {
                    places.extend((0..issue.fixes.len()).map(|fix| Key::Fix(n, fix)));
                }
                for at in 0..machine.events.len() {
                    places.extend((0..4).map(|column| Key::Event(at, column)));
                }
                places.push(Key::AddEvent);
                fixes(&mut places, 12);
            }
        }
        places
    }

    pub fn check_tags(&self) -> Vec<String> {
        let Some(element) = self.element() else { return vec![] };
        element.tags().iter().map(|tag| tag.trim_start_matches('@').to_owned())
            .filter(|tag| JUDGMENTS.contains(&tag.as_str()) || self.runners.contains(tag)).collect()
    }

    pub fn judgment(&self) -> Option<String> {
        self.check_tags().into_iter().chain(self.inherited.clone()).find(|tag| JUDGMENTS.contains(&tag.as_str()))
    }

    pub fn judged(&self) -> bool {
        self.judgment().is_some()
    }

    pub fn looks_at_files(&self) -> bool {
        self.judgment().is_some_and(|tag| tag == "capture" || tag == "video")
    }

    /// The decisions the element rests on, as written.
    pub fn rests(&self) -> Vec<String> {
        let Some(element) = self.element() else { return vec![] };
        element.tags().iter().filter_map(|tag| tag.strip_prefix("@decision:").map(str::to_owned))
            .chain(element.values("rests on").into_iter().flat_map(|value| value.split(',')).map(|item| item.trim().trim_matches(['[', ']', '"', '\'']).to_owned()))
            .filter(|item| !item.is_empty()).collect()
    }

    pub fn decision_title(&self, reference: &str) -> Option<String> {
        self.decisions.iter().find(|(id, _)| id == reference).map(|(_, title)| title.clone())
    }

    fn set_rest(&mut self, at: Option<usize>, value: Option<&str>) {
        let rests = self.rests();
        let Doc::Element(element) = &mut self.doc else { return };
        if let Some(old) = at.and_then(|at| rests.get(at)) {
            let tag = format!("@decision:{old}");
            if element.tags().contains(&tag) {
                element.retag(|word| word == tag, &value.map(|value| format!("@decision:{value}")).into_iter().collect::<Vec<_>>());
            } else {
                let lines: Vec<String> = element.values("rests on").iter().filter_map(|line| {
                    let items: Vec<String> = line.split(',').map(str::trim).filter_map(|item| match (item == old, value) {
                        (true, Some(new)) => Some(new.to_owned()),
                        (true, None) => None,
                        (false, _) => Some(item.to_owned()),
                    }).collect();
                    (!items.is_empty()).then(|| items.join(", "))
                }).collect();
                element.set_values("rests on", &lines);
            }
        } else if let Some(value) = value {
            element.retag(|_| false, &[format!("@decision:{value}")]);
        }
    }

    /// What the sheet does not write and keeps.
    pub fn extras(&self) -> Vec<String> {
        let Some(element) = self.element() else { return vec![] };
        let mut extras = vec![];
        if element.notes.iter().any(|note| note.fenced) {
            extras.push(tr!("a diagram", "un diagrama").to_owned());
        }
        for path in element.values("assets").into_iter().flat_map(|value| value.split(',')).map(str::trim).filter(|path| !path.is_empty()) {
            let name = path.rsplit('/').next().unwrap_or(path);
            extras.push(if name.ends_with(".mmd") { trf!("the diagram “{name}”", "el diagrama «{name}»") } else { trf!("the mockup “{name}”", "el mockup «{name}»") });
        }
        for value in element.values("crosses") {
            extras.push(trf!("a crossing: {value}", "un cruce de frontera: {value}"));
        }
        for tag in element.tags() {
            let name = tag.trim_start_matches('@');
            if !JUDGMENTS.contains(&name) && !self.runners.iter().any(|runner| runner == name) && !name.starts_with("id:") && !name.starts_with("decision:") && !name.starts_with("spec:") {
                extras.push(trf!("the tag {tag}", "la etiqueta {tag}"));
            }
        }
        let comments = element.comments_above().map(str::to_owned)
            .chain(element.notes.iter().filter(|note| note.value.starts_with('#')).map(|note| note.value.clone()))
            .chain(element.steps.iter().flat_map(|step| step.comments().map(str::to_owned)));
        for comment in comments {
            extras.push(trf!("the comment {comment}", "el comentario {comment}"));
        }
        extras
    }

    fn check_choices(&self) -> Vec<Choice> {
        let current = self.check_tags();
        let inherited = |tag: &str| self.inherited.iter().any(|other| other == tag);
        let mut choices = vec![];
        let note = |tag: &str| if inherited(tag) { tr!("from the spec", "de la spec").to_owned() } else { String::new() };
        let judgment = self.judgment();
        let runners = if self.runners.len() > 1 { self.runners.clone() } else { vec![self.runners.first().cloned().unwrap_or_default()] };
        let several = self.runners.len() > 1;
        for runner in runners {
            let label = tr!("With automatic tests", "Con tests automáticos");
            let label = if several { format!("{label} ({runner})") } else { label.to_owned() };
            let current = judgment.is_none() && (!several || current.contains(&runner) || inherited(&runner));
            choices.push(Choice { label, note: note(&runner), value: format!("tests:{runner}"), current, marked: false });
        }
        for (tag, label) in [
            ("agent", tr!("An agent reviews it", "Lo revisa un agente")), ("person", tr!("A person reviews it", "Lo revisa una persona")),
            ("capture", tr!("It is seen in a capture", "Se ve en una captura")), ("video", tr!("It is seen in a video", "Se ve en un vídeo")),
        ] {
            choices.push(Choice { label: label.to_owned(), note: note(tag), value: tag.to_owned(), current: judgment.as_deref() == Some(tag), marked: false });
        }
        choices
    }

    fn open_pick(&mut self, ask: Ask) {
        let states = |machine: &Machine, chosen: &[String]| machine.states.iter().map(|state| Choice {
            label: spaced(&state.name), note: String::new(), value: state.name.clone(),
            current: chosen.first() == Some(&state.name), marked: chosen.contains(&state.name),
        }).collect::<Vec<_>>();
        let (title, items, multi) = match (&self.doc, ask) {
            (_, Ask::Check) => (tr!("How it is checked", "Cómo se comprueba"), self.check_choices(), false),
            (_, Ask::Rest(at)) => {
                let rests = self.rests();
                let items = self.decisions.iter().map(|(id, title)| Choice {
                    label: title.clone(), note: String::new(), value: id.clone(),
                    current: at.and_then(|at| rests.get(at)) == Some(id), marked: false,
                }).collect();
                (tr!("Which decision it rests on", "En qué decisión se apoya"), items, false)
            }
            (Doc::Machine(machine), Ask::From(at)) => (tr!("From", "Desde"), states(machine, &machine.events.get(at).map(|event| event.from.clone()).unwrap_or_default()), true),
            (Doc::Machine(machine), Ask::To(at)) => (tr!("It ends in", "Queda en"), states(machine, &machine.events.get(at).map(|event| vec![event.to.clone()]).unwrap_or_default()), false),
            (Doc::Machine(machine), Ask::Initial) => (tr!("Where it starts", "Dónde empieza"), states(machine, &[]), false),
            (Doc::Machine(machine), Ask::State(at)) => {
                let Some(state) = machine.states.get(at) else { return };
                let item = |label: &str, value: &str, marked: bool| Choice { label: label.to_owned(), note: String::new(), value: value.to_owned(), current: false, marked };
                (tr!("This state", "Este estado"), vec![
                    item(tr!("Starts here", "Empieza aquí"), "initial", state.initial),
                    item(tr!("Ends here", "Termina aquí"), "final", state.is_final),
                    item(tr!("Take it out", "Quitarlo"), "remove", false),
                ], false)
            }
            _ => return,
        };
        let sel = items.iter().position(|item| item.current).unwrap_or(0);
        self.pick = Some(Pick { ask, title, items, sel, query: String::new(), multi });
    }

    fn choose(&mut self, ask: Ask, value: &str) {
        match ask {
            Ask::Check => {
                let tag = value.strip_prefix("tests:").unwrap_or(value).to_owned();
                let runners = self.runners.clone();
                let tests = value.starts_with("tests:");
                let several = runners.len() > 1;
                let Doc::Element(element) = &mut self.doc else { return };
                let add = if tests && !several { vec![] } else { vec![format!("@{tag}")] };
                element.retag(|word| {
                    let name = word.trim_start_matches('@');
                    JUDGMENTS.contains(&name) || (several || !tests) && runners.iter().any(|runner| runner == name) && !add.iter().any(|add| add == word)
                }, &add);
                if tests {
                    element.set_values("criteria", &[]);
                    element.set_values("evidence", &[]);
                }
                if JUDGMENTS.contains(&value) && element.values("criteria").is_empty() {
                    element.set_values("criteria", &[String::new()]);
                    self.key = Key::Criteria(0);
                    self.col = 0;
                }
            }
            Ask::Rest(at) => self.set_rest(at, Some(value)),
            Ask::From(at) => {
                let Doc::Machine(machine) = &mut self.doc else { return };
                let order: Vec<String> = machine.states.iter().map(|state| state.name.clone()).collect();
                let Some(event) = machine.events.get_mut(at) else { return };
                match event.from.iter().position(|from| from == value) {
                    Some(found) if event.from.len() > 1 => {
                        event.from.remove(found);
                    }
                    Some(_) => {}
                    None => {
                        event.from.push(value.to_owned());
                        event.from.sort_by_key(|from| order.iter().position(|name| name == from));
                    }
                }
            }
            Ask::To(at) => {
                if let Doc::Machine(machine) = &mut self.doc
                    && let Some(event) = machine.events.get_mut(at)
                {
                    event.to = value.to_owned();
                }
            }
            Ask::Initial => {
                if let Doc::Machine(machine) = &mut self.doc {
                    machine.states.iter_mut().for_each(|state| state.initial = state.name == value);
                }
            }
            Ask::State(at) => {
                let Doc::Machine(machine) = &mut self.doc else { return };
                match value {
                    "initial" => {
                        if let Some(state) = machine.states.get_mut(at) {
                            state.initial = !state.initial;
                        }
                    }
                    "final" => {
                        if let Some(state) = machine.states.get_mut(at) {
                            state.is_final = !state.is_final;
                        }
                    }
                    _ => self.remove_state(at),
                }
            }
        }
    }

    fn remove_state(&mut self, at: usize) {
        let Doc::Machine(machine) = &mut self.doc else { return };
        if at >= machine.states.len() {
            return;
        }
        if machine.used(at) {
            self.confirm = Some(at);
        } else {
            machine.remove_state(at);
            self.key = Key::State(at.saturating_sub(1));
            self.col = 0;
        }
    }

    fn state_key(&mut self) {
        let value = self.value(self.key);
        self.col = self.col.min(value.map_or(0, |value| chars(&value)));
    }

    /// Where the cursor goes when its place is gone.
    pub fn settle(&mut self, issues: &[Issue]) {
        let places = self.places(issues);
        if !places.contains(&self.key) {
            let field = self.field_of(self.key);
            self.key = places.iter().copied().find(|key| self.field_of(*key) == field).or_else(|| places.first().copied()).unwrap_or(Key::Title);
            self.col = self.value(self.key).map_or(0, |value| chars(&value));
        }
        self.state_key();
    }

    fn go(&mut self, key: Key, end: bool) {
        if self.field_of(key) != self.field_of(self.key) {
            self.left.push(self.field_of(self.key));
            self.coalescing = None;
        }
        self.key = key;
        self.col = if end { self.value(key).map_or(0, |value| chars(&value)) } else { 0 };
        self.cell_error = false;
    }

    fn step_to(&mut self, issues: &[Issue], down: bool) {
        let places = self.places(issues);
        let Some(at) = places.iter().position(|key| *key == self.key) else { return };
        let to = if down { places.get(at + 1) } else { at.checked_sub(1).and_then(|at| places.get(at)) };
        if let Some(to) = to.copied() {
            self.go(to, true);
        }
    }

    fn vertical(&mut self, issues: &[Issue], down: bool) {
        let at = self.rows.iter().position(|row| row.key == self.key && self.col >= row.from && self.col <= row.to);
        let Some(at) = at else { return self.step_to(issues, down) };
        let here = self.rows[at];
        let x = here.x + self.col - here.from;
        let next: Option<usize> = if down { self.rows.iter().filter(|row| row.y > here.y).map(|row| row.y).min() } else { self.rows.iter().filter(|row| row.y < here.y).map(|row| row.y).max() };
        let Some(y) = next else { return };
        let target = self.rows.iter().filter(|row| row.y == y).min_by_key(|row| {
            if x < row.x { row.x - x } else { x.saturating_sub(row.x + (row.to - row.from)) }
        }).copied();
        if let Some(row) = target {
            self.go(row.key, false);
            self.col = row.from + x.saturating_sub(row.x).min(row.to - row.from);
        }
    }

    fn tab(&mut self, issues: &[Issue], back: bool) {
        let places = self.places(issues);
        let Some(at) = places.iter().position(|key| *key == self.key) else { return };
        if let Key::Cell(step, row, column) = self.key {
            let next = places.iter().skip(at + 1).find(|key| matches!(key, Key::Cell(s, ..) if *s == step)).copied();
            if let (false, Some(next)) = (back, next) {
                let _ = (row, column);
                return self.go(next, false);
            }
        }
        let field = self.field_of(self.key);
        let found = if back {
            let previous = places[..at].iter().rev().find(|key| self.field_of(**key) != field).copied();
            previous.map(|key| places.iter().copied().find(|other| self.field_of(*other) == self.field_of(key)).unwrap_or(key))
        } else {
            places[at..].iter().find(|key| self.field_of(**key) != field).copied()
        };
        if let Some(key) = found {
            self.go(key, true);
        }
    }

    /// Enter: a new line, a new row, a list to choose from or a way out.
    fn enter(&mut self, issues: &[Issue]) -> Entered {
        let key = self.key;
        match key {
            Key::Fix(issue, fix) => {
                let Some((_, fix)) = issues.get(issue).and_then(|issue| issue.fixes.get(fix)) else { return Entered::Nothing };
                return self.apply(fix.clone());
            }
            Key::Check => self.open_pick(Ask::Check),
            Key::Rest(at) => self.open_pick(Ask::Rest(Some(at))),
            Key::AddRest => self.open_pick(Ask::Rest(None)),
            Key::State(at) => self.open_pick(Ask::State(at)),
            Key::Event(at, 1) => self.open_pick(Ask::From(at)),
            Key::Event(at, 2) => self.open_pick(Ask::To(at)),
            Key::Event(..) => self.step_to(issues, true),
            Key::Title => self.step_to(issues, true),
            Key::Prose(at) => {
                if let Doc::Element(element) = &mut self.doc {
                    let mut lines = element.prose();
                    lines.resize(lines.len().max(at + 1), String::new());
                    let rest: String = lines[at].chars().skip(self.col).collect();
                    lines[at] = lines[at].chars().take(self.col).collect();
                    lines.insert(at + 1, rest);
                    element.set_prose(&lines);
                }
                self.go(Key::Prose(at + 1), false);
                return Entered::Changed;
            }
            Key::Step(at) => {
                if let Doc::Element(element) = &mut self.doc {
                    let Some(step) = element.steps.get(at) else { return Entered::Nothing };
                    let phase = step.phase;
                    let rest: String = step.text.chars().skip(self.col).collect();
                    let head: String = step.text.chars().take(self.col).collect();
                    let among = element.steps_of(phase).iter().position(|other| *other == at).unwrap_or(0);
                    element.steps[at].text = head;
                    let new = element.add_step(phase, Some(among));
                    element.steps[new].text = rest;
                    self.go(Key::Step(new), false);
                    return Entered::Changed;
                }
            }
            Key::AddStep(phase) => return self.apply(Fix::Write(phase)),
            Key::Cell(step, row, _) => {
                if let Doc::Element(element) = &mut self.doc
                    && let Some(table) = element.steps.get_mut(step).and_then(|step| step.table.as_mut())
                {
                    table.insert_row(row + 1);
                    self.go(Key::Cell(step, row + 1, 0), false);
                    return Entered::Changed;
                }
            }
            Key::Case(row, _) => {
                if let Doc::Element(element) = &mut self.doc
                    && let Some(examples) = element.examples.as_mut()
                {
                    examples.table.insert_row(row + 1);
                    self.go(Key::Case(row + 1, 0), false);
                    return Entered::Changed;
                }
            }
            Key::Criteria(at) => return self.new_listed("criteria", at + 1),
            Key::AddCriteria => return self.apply(Fix::AddCriteria),
            Key::Evidence(at) => return self.new_listed("evidence", at + 1),
            Key::AddEvidence => return self.apply(Fix::AddEvidence),
            Key::Section(section, line) => {
                if let Doc::Decision(decision) = &mut self.doc
                    && let Some(found) = decision.sections.get_mut(section)
                {
                    found.lines.resize(found.lines.len().max(line + 1), String::new());
                    let rest: String = found.lines[line].chars().skip(self.col).collect();
                    found.lines[line] = found.lines[line].chars().take(self.col).collect();
                    found.lines.insert(line + 1, rest);
                    self.go(Key::Section(section, line + 1), false);
                    return Entered::Changed;
                }
            }
            Key::AddState => {
                if let Doc::Machine(machine) = &mut self.doc {
                    machine.states.push(State { name: String::new(), initial: false, is_final: false });
                    let at = machine.states.len() - 1;
                    self.go(Key::State(at), false);
                }
            }
            Key::AddEvent => return self.apply(Fix::AddEventFrom(String::new())),
        }
        Entered::Nothing
    }

    fn new_listed(&mut self, key: &str, at: usize) -> Entered {
        let Doc::Element(element) = &mut self.doc else { return Entered::Nothing };
        let mut values: Vec<String> = element.values(key).iter().map(|value| (*value).to_owned()).collect();
        let at = at.min(values.len());
        values.insert(at, String::new());
        element.set_values(key, &values);
        let place = if key == "criteria" { Key::Criteria(at) } else { Key::Evidence(at) };
        self.go(place, false);
        Entered::Changed
    }

    pub fn apply(&mut self, fix: Fix) -> Entered {
        match fix {
            Fix::Focus(key) => self.go(key, true),
            Fix::ViewText(line) => return Entered::Text(line),
            Fix::Write(phase) => {
                let Doc::Element(element) = &mut self.doc else { return Entered::Nothing };
                let empty = element.steps_of(phase).into_iter().find(|at| element.steps[*at].text.is_empty());
                let at = empty.unwrap_or_else(|| element.add_step(phase, None));
                self.go(Key::Step(at), true);
                return Entered::Changed;
            }
            Fix::AddCriteria => {
                let end = self.element().map_or(0, |element| element.values("criteria").len());
                return self.new_listed("criteria", end);
            }
            Fix::AddEvidence => {
                let end = self.element().map_or(0, |element| element.values("evidence").len());
                return self.new_listed("evidence", end);
            }
            Fix::UseDecision(at, id) => {
                self.set_rest(Some(at), Some(&id));
                return Entered::Changed;
            }
            Fix::ChooseDecision(at) => self.open_pick(Ask::Rest(Some(at))),
            Fix::DropDecision(at) => {
                self.set_rest(Some(at), None);
                return Entered::Changed;
            }
            Fix::AddColumn(name) => {
                if let Doc::Element(element) = &mut self.doc {
                    let indent = "      ".to_owned();
                    let table = match element.examples.as_mut() {
                        Some(examples) => &mut examples.table,
                        None => element.cases(0, 1),
                    };
                    let _ = indent;
                    table.add_column(&name);
                    return Entered::Changed;
                }
            }
            Fix::DropBrackets(name) => {
                if let Doc::Element(element) = &mut self.doc {
                    let from = format!("<{name}>");
                    for step in &mut element.steps {
                        step.text = step.text.replace(&from, &name);
                    }
                    return Entered::Changed;
                }
            }
            Fix::PickInitial => self.open_pick(Ask::Initial),
            Fix::PickTo(at) => self.open_pick(Ask::To(at)),
            Fix::UseState(at, name) => {
                self.choose(Ask::To(at), &name);
                return Entered::Changed;
            }
            Fix::AddEventTo(to) | Fix::AddEventFrom(to) if matches!(self.doc, Doc::Machine(_)) => {
                let Doc::Machine(machine) = &mut self.doc else { return Entered::Nothing };
                let first = machine.states.first().map(|state| state.name.clone()).unwrap_or_default();
                let from = if to.is_empty() { first.clone() } else { to.clone() };
                let event = Event { name: String::new(), from: vec![from], to: if to.is_empty() { first } else { to }, guard: String::new() };
                machine.events.push(event);
                let at = machine.events.len() - 1;
                self.go(Key::Event(at, 0), false);
                return Entered::Changed;
            }
            Fix::RemoveState(at) => {
                self.remove_state(at);
                return Entered::Changed;
            }
            Fix::MarkFinal(at) => {
                if let Doc::Machine(machine) = &mut self.doc
                    && let Some(state) = machine.states.get_mut(at)
                {
                    state.is_final = true;
                    return Entered::Changed;
                }
            }
            _ => {}
        }
        Entered::Nothing
    }

    /// Backspace at the start of an empty line takes it out and goes to the end of the one above.
    fn backspace_line(&mut self, issues: &[Issue]) -> Entered {
        let key = self.key;
        let places = self.places(issues);
        let above = places.iter().position(|other| *other == key).and_then(|at| at.checked_sub(1)).map(|at| places[at]);
        match (&mut self.doc, key) {
            (Doc::Element(element), Key::Step(at)) => {
                if element.steps.get(at).is_some_and(|step| step.table.is_some()) {
                    return Entered::Nothing;
                }
                element.steps.remove(at);
            }
            (Doc::Element(element), Key::Criteria(at) | Key::Evidence(at)) => {
                let name = if matches!(key, Key::Criteria(_)) { "criteria" } else { "evidence" };
                let mut values: Vec<String> = element.values(name).iter().map(|value| (*value).to_owned()).collect();
                if at < values.len() {
                    values.remove(at);
                }
                element.set_values(name, &values);
            }
            (Doc::Element(element), Key::Prose(at)) => {
                let mut lines = element.prose();
                if at >= lines.len() || lines.len() < 2 {
                    return Entered::Nothing;
                }
                lines.remove(at);
                element.set_prose(&lines);
            }
            (Doc::Decision(decision), Key::Section(section, line)) => {
                let Some(found) = decision.sections.get_mut(section).filter(|found| found.lines.len() > line && found.lines.len() > 1) else { return Entered::Nothing };
                found.lines.remove(line);
            }
            (Doc::Machine(_), Key::State(at)) => {
                self.remove_state(at);
                return Entered::Changed;
            }
            (Doc::Machine(machine), Key::Event(at, 0)) => {
                if at < machine.events.len() {
                    machine.events.remove(at);
                }
            }
            _ => return Entered::Nothing,
        }
        if let Some(above) = above {
            self.go(above, true);
        }
        Entered::Changed
    }

    fn move_line(&mut self, down: bool) -> Entered {
        let Doc::Element(element) = &mut self.doc else { return Entered::Nothing };
        let Key::Step(at) = self.key else { return Entered::Nothing };
        match element.move_step(at, down) {
            Some(to) => {
                self.key = Key::Step(to);
                Entered::Changed
            }
            None => Entered::Nothing,
        }
    }

    fn write(&mut self, typed: &str) -> Entered {
        let Some(value) = self.value(self.key) else { return Entered::Nothing };
        if matches!(self.key, Key::Cell(..) | Key::Case(..)) && typed.contains('|') {
            self.cell_error = true;
            return Entered::Nothing;
        }
        if self.key == Key::Title && self.locked {
            self.name_error = Some(tr!("This decision was already in the project: to change it, supersede it", "Esta decisión ya estaba en el proyecto: para cambiarla, sustitúyela").into());
            return Entered::Nothing;
        }
        self.cell_error = false;
        let col = self.col.min(chars(&value));
        let next = spliced(&value, col, 0, typed);
        self.set(self.key, next);
        self.col = col + chars(typed);
        Entered::Changed
    }

    fn delete(&mut self, issues: &[Issue], back: bool) -> Entered {
        let Some(value) = self.value(self.key) else {
            return if back { self.backspace_line(issues) } else { Entered::Nothing };
        };
        if back && value.is_empty() {
            return self.backspace_line(issues);
        }
        if self.key == Key::Title && self.locked {
            return Entered::Nothing;
        }
        let at = if back { self.col.checked_sub(1) } else { (self.col < chars(&value)).then_some(self.col) };
        let Some(at) = at else { return Entered::Nothing };
        self.set(self.key, spliced(&value, at, 1, ""));
        self.col = at;
        Entered::Changed
    }

    /// Several lines pasted in a line of a list become lines of it.
    pub fn paste(&mut self, issues: &[Issue], text: &str) -> Entered {
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        let mut lines = text.split('\n').map(str::trim).filter(|line| !line.is_empty()).peekable();
        let Some(first) = lines.next() else { return Entered::Nothing };
        if lines.peek().is_none() || !matches!(self.key, Key::Step(_) | Key::Prose(_) | Key::Criteria(_) | Key::Evidence(_) | Key::Section(..)) {
            return self.write(&super::md::one_line(&text));
        }
        let mut outcome = self.write(first);
        for line in lines {
            self.col = self.value(self.key).map_or(0, |value| chars(&value));
            if matches!(self.enter(issues), Entered::Changed) {
                outcome = self.write(line);
            }
        }
        outcome
    }

    /// Keeps the text to go back to before a change. Writing on in one place is one step.
    pub fn remember(&mut self, typed: bool) {
        let same = typed && self.coalescing == Some(self.key);
        if !same {
            self.undo.push(Snapshot { path: self.path.clone(), others: vec![], text: self.text(), title: self.title.clone(), key: self.key, col: self.col });
            self.redo.clear();
        }
        self.coalescing = typed.then_some(self.key);
    }

    /// Keeps the files as they were before a rename, under the old name, as one step: what was
    /// typed in the title goes with it.
    pub fn remember_rename(&mut self, others: Vec<(String, Option<String>)>) {
        while self.undo.last().is_some_and(|step| step.key == Key::Title && step.others.is_empty() && step.path == self.path) {
            self.undo.pop();
        }
        let mut old = self.clone_doc();
        old.set(Key::Title, self.title_was.clone());
        self.undo.push(Snapshot { path: self.path.clone(), others, text: old.text(), title: self.title_was.clone(), key: Key::Title, col: chars(&self.title_was) });
        self.redo.clear();
        self.coalescing = None;
    }

    /// The files and the title as they were before the last change, or after the one undone.
    /// `state` is what a file holds now.
    pub fn back(&mut self, redo: bool, state: &dyn Fn(&str) -> Option<String>) -> Option<Restored> {
        let (text, title, path) = (self.text(), self.title.clone(), self.path.clone());
        let (key, col) = (self.key, self.col);
        let (from, to) = if redo { (&mut self.redo, &mut self.undo) } else { (&mut self.undo, &mut self.redo) };
        let found = from.pop()?;
        let others = found.others.iter().map(|(other, _)| other).chain([&found.path]).filter(|other| **other != path)
            .map(|other| (other.clone(), state(other))).collect();
        to.push(Snapshot { path, others, text, title, key, col });
        self.key = found.key;
        self.col = found.col;
        self.coalescing = None;
        self.name_error = None;
        Some(Restored { path: found.path, text: found.text, title: found.title, others: found.others })
    }

    /// Reads the file again, after the text view or a command wrote it. The history stays.
    pub fn reread(&mut self, text: &str, line: u32) {
        let doc = match &self.doc {
            Doc::Element(_) => Element::open(text, line).map(|element| Doc::Element(Box::new(element))),
            Doc::Decision(_) => Some(Doc::Decision(Box::new(Decision::open(text)))),
            Doc::Machine(machine) => Machine::open(text, &machine.id).map(|machine| Doc::Machine(Box::new(machine))),
        };
        let Some(doc) = doc else { return };
        self.doc = doc;
        self.title = match &self.doc {
            Doc::Element(element) => element.title.clone(),
            Doc::Decision(decision) => decision.title.clone(),
            Doc::Machine(machine) => machine.id.clone(),
        };
        self.title_was = self.title.clone();
        self.new = false;
        self.coalescing = None;
    }

    pub fn renamed(&self) -> Option<&str> {
        (!self.new && !matches!(self.doc, Doc::Machine(_)) && self.title.trim() != self.title_was).then(|| self.title.trim())
    }

    /// The handle of the command that renames this element.
    pub fn handle(&self, rule: Option<&str>) -> Option<String> {
        match &self.doc {
            Doc::Element(element) => {
                let kind = if element.kind == Kind::Spec { "spec" } else { "scenario" };
                Some(handle(&format!("{kind}:{}/{}", self.component, rule?)))
            }
            Doc::Decision(_) => Some(handle(&format!("decision:{}/{}", self.component, Path::new(&self.path).file_stem()?.to_str()?))),
            Doc::Machine(_) => None,
        }
    }

    /// Every key the sheet answers to.
    pub fn key_event(&mut self, key: KeyEvent, issues: &[Issue]) -> Entered {
        let control = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        if let Some(at) = self.confirm.take() {
            if key.code == KeyCode::Enter && let Doc::Machine(machine) = &mut self.doc {
                self.remember(false);
                if let Doc::Machine(machine) = &mut self.doc {
                    machine.remove_state(at);
                }
                self.key = Key::State(0);
                self.col = 0;
                return Entered::Changed;
            }
            return Entered::Nothing;
        }
        if let Some(pick) = self.pick.as_mut() {
            let shown = pick.shown();
            match key.code {
                KeyCode::Esc => self.pick = None,
                KeyCode::Up => pick.sel = pick.sel.saturating_sub(1),
                KeyCode::Down => pick.sel = (pick.sel + 1).min(shown.len().saturating_sub(1)),
                KeyCode::Char(' ') if pick.multi => {
                    let found = shown.get(pick.sel).map(|at| (pick.ask, pick.items[*at].value.clone()));
                    if let Some((ask, value)) = found {
                        self.remember(false);
                        self.choose(ask, &value);
                        let sel = self.pick.as_ref().map_or(0, |pick| pick.sel);
                        self.open_pick(ask);
                        if let Some(pick) = self.pick.as_mut() {
                            pick.sel = sel;
                        }
                        return Entered::Changed;
                    }
                }
                KeyCode::Enter => {
                    let found = (!pick.multi).then(|| shown.get(pick.sel).map(|at| (pick.ask, pick.items[*at].value.clone()))).flatten();
                    self.pick = None;
                    if let Some((ask, value)) = found {
                        self.remember(false);
                        self.choose(ask, &value);
                        return Entered::Changed;
                    }
                }
                KeyCode::Backspace => {
                    pick.query.pop();
                    pick.sel = 0;
                }
                KeyCode::Char(c) if !control => {
                    pick.query.push(c);
                    pick.sel = 0;
                }
                _ => {}
            }
            return Entered::Nothing;
        }
        self.name_error = self.name_error.take().filter(|_| self.key == Key::Title || self.renamed().is_some());
        match key.code {
            KeyCode::Up if alt => self.changing(false, |sheet| sheet.move_line(false)),
            KeyCode::Down if alt => self.changing(false, |sheet| sheet.move_line(true)),
            KeyCode::Up => {
                self.vertical(issues, false);
                Entered::Nothing
            }
            KeyCode::Down => {
                self.vertical(issues, true);
                Entered::Nothing
            }
            KeyCode::PageUp | KeyCode::PageDown => {
                (0..8).for_each(|_| self.vertical(issues, key.code == KeyCode::PageDown));
                Entered::Nothing
            }
            KeyCode::Left => {
                if self.col > 0 {
                    self.col -= 1;
                } else {
                    self.step_to(issues, false);
                }
                Entered::Nothing
            }
            KeyCode::Right => {
                if self.col < self.value(self.key).map_or(0, |value| chars(&value)) {
                    self.col += 1;
                } else {
                    self.step_to(issues, true);
                    self.col = 0;
                }
                Entered::Nothing
            }
            KeyCode::Home => {
                self.col = 0;
                Entered::Nothing
            }
            KeyCode::End => {
                self.col = self.value(self.key).map_or(0, |value| chars(&value));
                Entered::Nothing
            }
            KeyCode::Tab => {
                self.tab(issues, false);
                Entered::Nothing
            }
            KeyCode::BackTab => {
                self.tab(issues, true);
                Entered::Nothing
            }
            KeyCode::Enter => self.changing(false, |sheet| sheet.enter(issues)),
            KeyCode::Backspace => {
                let typed = self.value(self.key).is_some_and(|value| !value.is_empty());
                self.changing(typed, |sheet| sheet.delete(issues, true))
            }
            KeyCode::Delete => self.changing(true, |sheet| sheet.delete(issues, false)),
            KeyCode::Char(c) if control == alt => self.changing(true, |sheet| sheet.write(c.encode_utf8(&mut [0; 4]))),
            _ => Entered::Nothing,
        }
    }

    /// Remembers the text as it is, then makes a change; nothing is remembered when nothing changed.
    fn changing(&mut self, typed: bool, change: impl FnOnce(&mut Sheet) -> Entered) -> Entered {
        let before = (self.text(), self.key, self.col, self.coalescing, self.title.clone());
        let outcome = change(self);
        if matches!(outcome, Entered::Changed) {
            let same = typed && before.3 == Some(self.key);
            if !same {
                self.undo.push(Snapshot { path: self.path.clone(), others: vec![], text: before.0, title: before.4, key: before.1, col: before.2 });
                self.redo.clear();
            }
            self.coalescing = typed.then_some(self.key);
        }
        outcome
    }

    /// The first time the sheet of a new scenario is shown: its empty fields.
    pub fn prepare(&mut self) {
        let Some(start) = self.start else { return };
        let Doc::Element(element) = &mut self.doc else { return };
        for phase in [Phase::Given, Phase::When, Phase::Then] {
            for _ in 0..start.steps(phase) {
                element.add_step(phase, None);
            }
        }
        match start {
            Start::Varied => {
                element.cases(2, 2);
            }
            Start::Limit => {
                element.cases(1, 2);
            }
            Start::Seen => element.retag(|_| false, &["@person".to_owned()]),
            _ => {}
        }
        if start == Start::Seen {
            element.set_values("criteria", &[String::new()]);
        }
        self.key = Key::Title;
        self.col = 0;
    }

    /// The text of the problems Probata has on this element, placed beside their field.
    pub fn issues(&self, problems: &[Problem], warnings: &[Problem], editor_lines: (u32, u32)) -> Vec<Issue> {
        super::spec_issues::of(self, problems, warnings, editor_lines)
    }
}

fn set_listed(element: &mut Element, key: &str, at: usize, text: String) {
    let mut values: Vec<String> = element.values(key).iter().map(|value| (*value).to_owned()).collect();
    if values.len() <= at {
        values.resize(at + 1, String::new());
    }
    values[at] = text;
    element.set_values(key, &values);
}

pub(super) fn step_field(phase: Phase) -> u16 {
    match phase {
        Phase::Given => 2,
        Phase::When => 3,
        Phase::Then => 4,
    }
}

pub(super) enum Entered {
    Nothing,
    Changed,
    /// Open the text of the file on this line.
    Text(u32),
}

/// A line of tags or a comment, which belongs to the title under it.
fn above_a_title(line: &str) -> bool {
    line.trim_start().starts_with(['@', '#'])
}

/// Where the element of a sheet is in the file, counted from 1: the first line, its tags included,
/// and the last.
pub(super) fn lines_of(text: &str, title_line: u32) -> (u32, u32) {
    let lines: Vec<&str> = text.lines().collect();
    let start = |title: u32| {
        let above = &lines[..(title.saturating_sub(1) as usize).min(lines.len())];
        title - above.iter().rev().take_while(|line| above_a_title(line)).count() as u32
    };
    let all = feature::outline(text);
    let next = all.iter().find(|(line, ..)| *line > title_line).map_or(u32::MAX, |(line, ..)| start(*line));
    (start(title_line), next.saturating_sub(1))
}

/// What the sheet of the editor on screen needs from the checked project.
pub(super) fn describe(editor: &Editor, sheet: &mut Sheet) {
    let Some(model) = editor.model() else { return };
    let component = model.components.iter().find(|(_, component)| {
        component.files.iter().chain(component.decisions.iter().map(|decision| &decision.loc.file)).any(|file| *file == sheet.path)
    });
    let Some((id, component)) = component else { return };
    sheet.component = id.clone();
    sheet.decisions = component.decisions.iter().map(|decision| (decision.id.clone(), decision.title.clone()))
        .chain(model.components.iter().filter(|(other, _)| *other != id).flat_map(|(other, component)| {
            component.decisions.iter().map(move |decision| (format!("{other}/{}", decision.id), decision.title.clone()))
        })).collect();
    sheet.runners = model.declared.keys().cloned().collect();
}
