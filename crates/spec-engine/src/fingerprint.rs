use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use sha2::{Digest, Sha256};

use crate::feature::{Places, write_scenario, write_steps, write_with};
use crate::part;
use crate::pattern::matches;
use crate::project::dependencies;
use crate::{Component, Kind, LoadedSpec, PartKind, Project, Role, Scenario, Section, Suite};

const PREFIX: &str = "sha256:";
const ABSENT: &str = "absent";

pub(crate) fn hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for byte in digest.iter() {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

pub(crate) fn of_bytes(bytes: &[u8]) -> String {
    format!("{PREFIX}{}", hex(bytes))
}

pub(crate) fn is_fingerprint(value: &str) -> bool {
    match value.split_once(':') {
        Some(("sha256", digits)) => digits.len() == 64 && digits.chars().all(|c| matches!(c, '0'..='9' | 'a'..='f')),
        _ => false,
    }
}

/// What brought a line into a fingerprint: an input of a known role, or the fingerprint of a
/// component, which an explanation opens into the files behind it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Origin {
    Input(Role),
    Component(String),
}

/// One line of a fingerprint as an explanation reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Line {
    pub(crate) origin: Origin,
    pub(crate) name: String,
    pub(crate) digest: String,
}

/// The text a fingerprint is the hash of: a first line naming its kind, then one line per input,
/// each value written as a JSON string so that no value can run into the next. When it keeps its
/// lines, each also says what it is, for an explanation; the hash is the same either way.
pub(crate) struct Lines {
    content: String,
    kept: Option<Vec<Line>>,
}

impl Lines {
    fn new(kind: &str, keep: bool) -> Lines {
        Lines { content: format!("{kind}\n"), kept: keep.then(Vec::new) }
    }

    /// Adds a line. Its digest for an explanation is `digest`, or else the hash of its last part.
    fn push(&mut self, parts: &[&str], origin: Origin, name: &str, digest: Option<&str>) {
        let quoted: Vec<String> = parts.iter().map(|part| serde_json::to_string(part).unwrap_or_default()).collect();
        self.content.push_str(&quoted.join(" "));
        self.content.push('\n');
        if let Some(kept) = &mut self.kept {
            let digest = match digest {
                Some(digest) => digest.to_string(),
                None => hex(parts.last().copied().unwrap_or_default().as_bytes()),
            };
            kept.push(Line { origin, name: name.to_string(), digest });
        }
    }

    fn finish(self) -> String {
        of_bytes(self.content.as_bytes())
    }

    fn into_lines(self) -> Vec<Line> {
        self.kept.unwrap_or_default()
    }
}

fn input(role: Role) -> Origin {
    Origin::Input(role)
}

fn hash<'a>(project: &'a Project, path: &str) -> &'a str {
    project.hashes.get(path).map_or(ABSENT, String::as_str)
}

pub(crate) fn components(project: &Project) -> BTreeMap<String, String> {
    let mut memo = BTreeMap::new();
    for component in &project.components {
        let mut stack = Vec::new();
        component_fingerprint(project, &component.id, &mut memo, &mut stack);
    }
    memo
}

fn component_fingerprint(
    project: &Project,
    id: &str,
    memo: &mut BTreeMap<String, String>,
    stack: &mut Vec<String>,
) -> String {
    if let Some(done) = memo.get(id) {
        return done.clone();
    }
    let Some(component) = project.components.iter().find(|component| component.id == id) else {
        return String::new();
    };
    if stack.iter().any(|open| open == id) {
        return String::new();
    }
    stack.push(id.to_string());
    let lines = component_lines(project, component, false, &mut |dependency| component_fingerprint(project, dependency, memo, stack));
    stack.pop();
    let fingerprint = lines.finish();
    memo.insert(id.to_string(), fingerprint.clone());
    fingerprint
}

fn component_lines(project: &Project, component: &Component, keep: bool, dependency_fingerprint: &mut dyn FnMut(&str) -> String) -> Lines {
    let mut lines = Lines::new("component", keep);
    for path in &project.listed {
        let role = if component.owns_rest && project.rest.contains(path) {
            Role::Rest
        } else if component.owns.iter().any(|pattern| matches(pattern, path)) {
            Role::Owned
        } else if component.inputs.iter().any(|pattern| matches(pattern, path)) {
            Role::Input
        } else {
            continue;
        };
        let digest = hash(project, path);
        lines.push(&["file", path.as_str(), digest], input(role), path, Some(digest));
    }
    for dependency in dependencies(component, &project.components) {
        let fingerprint = dependency_fingerprint(dependency);
        lines.push(&["depends", dependency, fingerprint.as_str()], Origin::Component(dependency.to_string()), dependency, Some(&fingerprint));
    }
    lines
}

/// The lines of a component's fingerprint, each dependency as the fingerprint of that component.
pub(crate) fn component_inputs(project: &Project, id: &str) -> Vec<Line> {
    let Some(component) = project.components.iter().find(|component| component.id == id) else { return Vec::new() };
    component_lines(project, component, true, &mut |dependency| component_of(project, dependency).to_string()).into_lines()
}

pub(crate) fn component_of<'a>(project: &'a Project, id: &str) -> &'a str {
    project.component_fingerprints.get(id).map_or("", String::as_str)
}

fn suite_lines(project: &Project, component: &Component, suite: &Suite, keep: bool) -> Lines {
    let mut lines = Lines::new("suite", keep);
    let fingerprint = component_of(project, &component.id);
    lines.push(&["component", component.id.as_str(), fingerprint], Origin::Component(component.id.clone()), &component.id, Some(fingerprint));
    lines.push(&["id", suite.id.as_str()], input(Role::SuiteCommand), &format!("id {}", suite.id), Some(""));
    for argument in &suite.run {
        lines.push(&["argument", argument.as_str()], input(Role::SuiteCommand), &format!("argument {argument}"), Some(""));
    }
    for pattern in &suite.tests {
        lines.push(&["tests", pattern.as_str()], input(Role::SuitePattern), pattern, Some(""));
    }
    for path in project.listed.iter().filter(|path| suite.tests.iter().any(|pattern| matches(pattern, path))) {
        let digest = hash(project, path);
        lines.push(&["test", path.as_str(), digest], input(Role::SuiteTest), path, Some(digest));
    }
    lines
}

pub(crate) fn suite(project: &Project, component: &Component, suite: &Suite) -> String {
    suite_lines(project, component, suite, false).finish()
}

fn push_parts<'a>(lines: &mut Lines, label: &str, role: Role, project: &Project, loaded: &LoadedSpec, parts: impl Iterator<Item = (PartKind, &'a str)>) {
    for (_, file) in parts {
        let path = part::path_of(&loaded.path, file);
        let digest = hash(project, &path);
        lines.push(&[label, path.as_str(), digest], input(role), &path, Some(digest));
    }
}

/// What the tests that declare a scenario are fingerprinted by.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum TestInputs {
    /// The text of each marked test the engine can name, and the whole file of any other.
    MarkedTests,
    /// The whole file of every test, as entries recorded before marked tests were read hold.
    WholeFiles,
}

fn adequate_lines(project: &Project, loaded: &LoadedSpec, scenario: &Scenario, inputs: TestInputs, keep: bool) -> Lines {
    let subject = format!("{}/{}", loaded.spec.id, scenario.id);
    let mut lines = Lines::new("adequate", keep);
    lines.push(&["scenario", write_scenario(scenario, Places::Omitted).as_str()], input(Role::Scenario), &subject, None);
    lines.push(&["title", loaded.spec.title.as_str()], input(Role::SpecHeader), "title", None);
    for line in &loaded.spec.description {
        lines.push(&["description", line.as_str()], input(Role::SpecHeader), "description", None);
    }
    lines.push(&["background", write_steps(&loaded.spec.background).as_str()], input(Role::Background), &loaded.spec.id, None);
    push_parts(&mut lines, "header-part", Role::SpecPart, project, loaded, part::of_spec(&loaded.spec));
    push_parts(&mut lines, "part", Role::ScenarioPart, project, loaded, part::of_scenario(scenario));
    let mut tests = BTreeSet::new();
    for marker in project.markers.iter().filter(|marker| marker.scenario == subject) {
        let marked = project.marked_tests.get(&(marker.path.clone(), marker.line)).filter(|_| inputs == TestInputs::MarkedTests);
        match marked {
            Some(text) => tests.insert(("marked-test", marker.path.as_str(), text.as_str(), marker.test.as_deref())),
            None => tests.insert(("test", marker.path.as_str(), hash(project, &marker.path), None)),
        };
    }
    for (label, path, text, test) in tests {
        match test {
            Some(test) => lines.push(&[label, path, text], input(Role::TestFunction), &format!("{path}#{test}"), Some(text)),
            None => lines.push(&[label, path, text], input(Role::TestFile), path, Some(text)),
        }
    }
    lines
}

pub(crate) fn adequate(project: &Project, loaded: &LoadedSpec, scenario: &Scenario) -> String {
    adequate_by(project, loaded, scenario, TestInputs::MarkedTests)
}

pub(crate) fn adequate_by(project: &Project, loaded: &LoadedSpec, scenario: &Scenario, inputs: TestInputs) -> String {
    adequate_lines(project, loaded, scenario, inputs, false).finish()
}

fn judged_lines(project: &Project, loaded: &LoadedSpec, scenario: &Scenario, keep: bool) -> Option<Lines> {
    let judgment = scenario.judgment.as_ref()?;
    let subject = format!("{}/{}", loaded.spec.id, scenario.id);
    let mut lines = Lines::new("judged", keep);
    lines.push(&["scenario", write_scenario(scenario, Places::Omitted).as_str()], input(Role::Scenario), &subject, None);
    match &judgment.pattern {
        Some(pattern) => {
            for path in project.listed.iter().filter(|path| matches(pattern, path)) {
                let digest = hash(project, path);
                lines.push(&["evidence", path.as_str(), digest], input(Role::Evidence), path, Some(digest));
            }
        }
        None => {
            let fingerprint = component_of(project, &loaded.component);
            lines.push(
                &["component", loaded.component.as_str(), fingerprint],
                Origin::Component(loaded.component.clone()),
                &loaded.component,
                Some(fingerprint),
            );
        }
    }
    push_parts(&mut lines, "part", Role::ScenarioPart, project, loaded, part::of_scenario(scenario));
    Some(lines)
}

pub(crate) fn judged(project: &Project, loaded: &LoadedSpec, scenario: &Scenario) -> Option<String> {
    judged_lines(project, loaded, scenario, false).map(Lines::finish)
}

fn reference_lines(project: &Project, section: &Section, keep: bool) -> Lines {
    let mut lines = Lines::new("reference", keep);
    lines.push(&["text", section.text.as_str()], input(Role::SectionText), &section.id, None);
    let targets: BTreeSet<&String> = section.explains.iter().collect();
    for target in targets {
        if let Some(id) = target.strip_prefix("boundary:") {
            let path = project.components.iter().find(|component| component.id == id).map_or("", |component| component.path.as_str());
            let digest = hash(project, path);
            lines.push(&["boundary", id, digest], input(Role::Explained), target, Some(digest));
        } else if let Some(id) = target.strip_prefix("decision:") {
            let path = project.decisions.iter().find(|decision| decision.id == id).map_or("", |decision| decision.path.as_str());
            let digest = hash(project, path);
            lines.push(&["decision", id, digest], input(Role::Explained), target, Some(digest));
        } else {
            let canonical = project.specs.iter().find(|loaded| loaded.spec.id == **target).map(|loaded| write_with(&loaded.spec, Places::Omitted));
            lines.push(&["spec", target.as_str(), canonical.as_deref().unwrap_or("")], input(Role::Explained), target, None);
        }
    }
    lines
}

pub(crate) fn reference(project: &Project, section: &Section) -> String {
    reference_lines(project, section, false).finish()
}

fn lines_of(project: &Project, subject: &str, kind: Kind, keep: bool) -> Option<Lines> {
    match kind {
        Kind::Suite => {
            let (component_id, suite_id) = subject.split_once('/')?;
            let component = project.components.iter().find(|component| component.id == component_id)?;
            let found = component.suites.iter().find(|suite| suite.id == suite_id)?;
            Some(suite_lines(project, component, found, keep))
        }
        Kind::Adequate => {
            let (loaded, scenario) = project.scenario(subject)?;
            Some(adequate_lines(project, loaded, scenario, TestInputs::MarkedTests, keep))
        }
        Kind::Judged => {
            let (loaded, scenario) = project.scenario(subject)?;
            judged_lines(project, loaded, scenario, keep)
        }
        Kind::Reference => {
            let section = project.sections.iter().find(|section| section.id == subject)?;
            Some(reference_lines(project, section, keep))
        }
        Kind::Passes => None,
    }
}

pub(crate) fn of(project: &Project, subject: &str, kind: Kind) -> Option<String> {
    lines_of(project, subject, kind, false).map(Lines::finish)
}

/// The lines of a validation's fingerprint, each with what brought it in.
pub(crate) fn inputs(project: &Project, subject: &str, kind: Kind) -> Option<Vec<Line>> {
    Some(lines_of(project, subject, kind, true)?.into_lines())
}
