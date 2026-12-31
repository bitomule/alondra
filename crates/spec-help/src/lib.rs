// implements: spec-help
//! What Probata knows of the specs of a project while someone changes them, in the user's language:
//! the terminal and the apps ask it here, so neither says something else. It works on texts: it
//! reads no file of the project.
use std::path::Path;

use alondra_language::Lang;
use probata::diag::{Pos, Severity};
use probata::model::{Loc, Model};
use serde::Serialize;
use serde_json::Value;

pub mod words;

/// A runner package that is not installed. Whoever checks here reads no file of the project, so it
/// cannot tell; the preview, which does, says it.
const PACKAGE_NOT_INSTALLED: &str = "P119";

/// The version of the Probata this holds.
pub const PROBATA_VERSION: &str = words::SENTENCES_OF;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    pub path: String,
    pub line: u32,
    pub code: String,
    /// What Probata says, in English.
    pub message: String,
    /// The rule, machine, decision, term or boundary it belongs to, as `component/name`.
    pub element: Option<String>,
}

impl Problem {
    pub fn said(&self, lang: Lang) -> String {
        words::problem(&self.code, &self.message, lang)
    }
}

/// Something that can be written, with what it is in the user's language, or nothing when it has no
/// words in it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Offer {
    pub label: String,
    pub detail: String,
}

impl Offer {
    pub fn new(label: String, detail: &str, lang: Lang) -> Self {
        Offer { label, detail: words::completion(detail, lang).unwrap_or_default() }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Place {
    pub path: String,
    pub line: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Name {
    /// Markdown, or none when it has no words in the user's language.
    pub explanation: Option<String>,
    /// None for what no file declares.
    pub declared: Option<Place>,
}

/// A project whose specs were checked.
#[derive(Debug)]
pub struct Checked {
    model: Model,
    problems: Vec<Problem>,
    warnings: Vec<Problem>,
}

impl Checked {
    pub fn of(sources: &[(String, String)]) -> Self {
        let (model, diagnostics) = probata::analyze(sources);
        let said = |found: probata::diag::Diagnostic| {
            let text = sources.iter().find(|(path, _)| *path == found.file).map_or("", |(_, text)| text);
            let line = found.pos.line.max(1);
            let line = if found.code == "G001" { unreadable_line(&found.file, text, line) } else { line };
            let element = element_at(&model, &found.file, declaration_after_tags(text, line));
            Problem { path: found.file, line, code: found.code.to_owned(), message: found.message, element }
        };
        let (warnings, errors): (Vec<_>, Vec<_>) = diagnostics.into_iter().partition(|found| found.severity != Severity::Error);
        let mut problems: Vec<Problem> = errors.into_iter().filter(|found| found.code != PACKAGE_NOT_INSTALLED).map(said).collect();
        problems.sort_by(|a, b| (&a.path, a.line).cmp(&(&b.path, b.line)));
        let warnings = warnings.into_iter().filter(|found| matches!(found.code, "W104" | "W105")).map(said).collect();
        Checked { model, problems, warnings }
    }

    pub fn problems(&self) -> &[Problem] {
        &self.problems
    }

    /// States nothing leads to or leaves.
    pub fn warnings(&self) -> &[Problem] {
        &self.warnings
    }

    pub fn model(&self) -> &Model {
        &self.model
    }

    /// Whether `path` declares something: one that cannot be read does not.
    pub fn knows(&self, path: &str) -> bool {
        self.model.components.values().any(|component| component.files.iter().any(|file| file == path))
    }

    /// What can be written at a line and a column of `text`, both from one and in characters.
    pub fn offers(&self, path: &str, text: &str, line: u32, col: u32, lang: Lang) -> Vec<Offer> {
        probata::editor::completions(&self.model, Path::new(path), text, Pos { line, col })
            .into_iter().map(|found| Offer::new(found.label, &found.detail, lang)).collect()
    }

    /// The name at a line and a column of `text`, both from one and in characters.
    pub fn name(&self, path: &str, text: &str, line: u32, col: u32, lang: Lang) -> Option<Name> {
        let symbol = probata::editor::symbol(&self.model, Path::new(path), text, Pos { line, col })?;
        Some(Name {
            explanation: words::explanation(&symbol.markdown, lang),
            declared: symbol.definition.map(|at| Place { path: at.file, line: at.line }),
        })
    }

    /// The components, rules, machines and decisions of the project, as Probata's graph gives them.
    pub fn elements(&self) -> Result<Value, String> {
        probata::graph::graph(&self.model, None, None)
    }
}

/// The line from which a `.feature` cannot be read: the one after the longest start of the file
/// that can. `reported`, Gherkin's own, stands when no start holding the feature can be read.
pub fn unreadable_line(path: &str, text: &str, reported: u32) -> u32 {
    if !path.ends_with(".feature") {
        return reported;
    }
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let Some(feature) = lines.iter().position(|line| line.trim_start().starts_with("Feature:")) else { return reported };
    let readable = |count: &usize| {
        let (_, found) = probata::analyze(&[(path.to_owned(), lines[..*count].concat())]);
        !found.iter().any(|found| found.file == path && found.code == "G001")
    };
    let Some(read) = (feature + 1..lines.len()).rev().find(readable) else { return reported };
    let skipped = lines[read..].iter().take_while(|line| {
        let line = line.trim();
        line.is_empty() || line.starts_with(['#', '@'])
    });
    (read + skipped.count() + 1) as u32
}

/// The tags over a scenario belong to it: a problem on one is looked up on the line they lead to.
fn declaration_after_tags(text: &str, line: u32) -> u32 {
    let tags = text.lines().skip(line as usize - 1).take_while(|text| text.trim_start().starts_with('@')).count();
    line + tags as u32
}

/// The last element `path` declares at or before `line`.
fn element_at(model: &Model, path: &str, line: u32) -> Option<String> {
    model.components.values()
        .flat_map(|component| {
            let named = move |id: &str, loc: &Loc| (loc.file == path && loc.line <= line).then(|| (loc.line, format!("{}/{id}", component.id)));
            component.rules.iter().filter_map(move |rule| named(&rule.id, &rule.loc))
                .chain(component.machines.iter().filter_map(move |machine| named(&machine.id, &machine.loc)))
                .chain(component.decisions.iter().filter_map(move |decision| named(&decision.id, &decision.loc)))
                .chain(component.terms.iter().filter_map(move |term| named(&term.id, &term.loc)))
                .chain(component.boundaries.iter().filter_map(move |boundary| named(&boundary.id, &boundary.loc)))
        })
        .max_by_key(|(line, _)| *line)
        .map(|(_, reference)| reference)
}
