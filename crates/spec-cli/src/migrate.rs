// implements: spec-cli/migrate
//! `alondra spec migrate`: the specs of Alondra's own engine rewritten as a project Probata reads.
//! The `.feature` files stay Gherkin; what changes is around them: method tags, the TOML beside
//! each component's `boundary.feature`, decisions as ADRs, the marks of tests and the
//! `implements:` marks of the code each component claims (`docs/architecture/specs.md`).

use std::collections::{BTreeMap, BTreeSet};

use alondra_spec_engine::{Component, EvidenceKind, Files, Kind, LoadedSpec, Project, Promise, Scenario, Status, Step, Verdict, matches, part_path};
use serde_json::{Value, json};

const BAZEL_TEST: &str = "bazel/test";
/// The extensions the methods of a migrated project use, installed by the migration where the
/// project has none: path, text and whether it runs.
const BAZEL_EXTENSION: [(&str, &str, bool); 3] = [
    ("extensions/bazel/extension.json", include_str!("../../../extensions/bazel/extension.json"), false),
    ("extensions/bazel/probata-bazel", include_str!("../../../extensions/bazel/probata-bazel"), true),
    ("extensions/bazel/README.md", include_str!("../../../extensions/bazel/README.md"), false),
];
const ALL_TESTS_EXTENSION: [(&str, &str, bool); 2] = [
    ("extensions/all-tests/extension.json", include_str!("../../../extensions/all-tests/extension.json"), false),
    ("extensions/all-tests/probata-all-tests", include_str!("../../../extensions/all-tests/probata-all-tests"), true),
];
const BAZEL_RUNNER: &str = "extensions/bazel/probata-bazel";
const ALL_TESTS_RUN: &str = "all-tests/run";
const ALL_TESTS_RUNNER: &str = "extensions/all-tests/probata-all-tests";
pub(crate) const PROBATA_TOML: &str = "probata.toml";
pub(crate) const UNIT: &str = "unit";
pub(crate) const ALL_TESTS: &str = "all-tests";
pub(crate) const REVIEW: &str = "review";
pub(crate) const LOOK: &str = "look";
pub(crate) const DEMO: &str = "demo";
pub(crate) const SURFACE_BOUNDARY: &str = "surface";
pub(crate) const SURFACE_OPERATION: &str = "public-surface";

/// What the migration writes, removes and reports. Nothing touches the disk until it is applied.
#[derive(Debug, Default)]
pub(crate) struct Migration {
    pub writes: BTreeMap<String, Vec<u8>>,
    pub executables: BTreeSet<String>,
    pub removes: BTreeSet<String>,
    pub report: Report,
}

#[derive(Debug, Default)]
pub(crate) struct Report {
    pub rules: Vec<Value>,
    pub split: Vec<Value>,
    pub reserved: Vec<String>,
    pub decisions: Vec<Value>,
    pub marks: Vec<Value>,
    pub implements: Vec<Value>,
    pub unmarked: Vec<Value>,
    pub two_owners: Vec<Value>,
    pub dropped: Vec<Value>,
    pub untested: Vec<String>,
    pub edited: Vec<Value>,
    pub unconverted: Vec<Unconverted>,
    pub suites: Vec<Value>,
    pub installed: Vec<String>,
}

/// A doc string whose text would not stay as it was: nothing is migrated while one is left.
#[derive(Debug, PartialEq)]
pub(crate) struct Unconverted {
    pub path: String,
    pub line: usize,
    pub subject: String,
    pub why: String,
}

impl Report {
    pub fn to_json(&self) -> Value {
        json!({
            "rules": self.rules,
            "split": self.split,
            "reserved_removed": self.reserved,
            "decisions": self.decisions,
            "marks": self.marks,
            "implements": self.implements,
            "unmarked": self.unmarked,
            "two_owners": self.two_owners,
            "dropped": self.dropped,
            "untested": self.untested,
            "edited": self.edited,
            "unconverted": self.unconverted.iter().map(|left| json!({ "path": left.path, "line": left.line, "subject": left.subject, "why": left.why })).collect::<Vec<_>>(),
            "suites": self.suites,
            "installed": self.installed,
        })
    }
}

/// Where every decision goes: the component that cites it most, else the home of the decision that
/// supersedes it, else the component that owns the rest.
struct Homes {
    of: BTreeMap<String, String>,
    names: BTreeMap<String, String>,
}

impl Homes {
    fn new(project: &Project, rest: Option<&str>) -> Self {
        let mut cited: BTreeMap<&str, BTreeMap<&str, usize>> = BTreeMap::new();
        for loaded in project.specs() {
            for decision in &loaded.spec.decisions {
                *cited.entry(decision).or_default().entry(&loaded.component).or_default() += 1;
            }
        }
        let decisions = project.decisions();
        let most_cited = |id: &str| {
            cited.get(id).and_then(|by| by.iter().max_by(|a, b| a.1.cmp(b.1).then(b.0.cmp(a.0))).map(|(component, _)| component.to_string()))
        };
        let successor = |id: &str| {
            let mut seen = BTreeSet::new();
            let mut current = id.to_owned();
            loop {
                let next = decisions.iter().find(|decision| decision.id == current).and_then(|decision| decision.superseded_by.clone()).or_else(|| {
                    decisions.iter().find(|decision| decision.supersedes.contains(&current)).map(|decision| decision.id.clone())
                })?;
                if !seen.insert(next.clone()) {
                    return None;
                }
                if let Some(home) = most_cited(&next) {
                    return Some(home);
                }
                current = next;
            }
        };
        let of: BTreeMap<String, String> = decisions
            .iter()
            .filter_map(|decision| {
                let home = most_cited(&decision.id).or_else(|| successor(&decision.id)).or_else(|| rest.map(str::to_owned))?;
                Some((decision.id.clone(), home))
            })
            .collect();
        let names = of
            .iter()
            .map(|(id, home)| {
                let taken = project.specs().iter().any(|loaded| loaded.component == *home && loaded.spec.id.split_once('.').map(|(_, name)| name) == Some(id.as_str()));
                (id.clone(), if taken { format!("{id}-decision") } else { id.clone() })
            })
            .collect();
        Self { of, names }
    }

    fn name<'a>(&'a self, id: &'a str) -> &'a str {
        self.names.get(id).map(String::as_str).unwrap_or(id)
    }

    fn reference(&self, from: &str, id: &str) -> String {
        match self.of.get(id) {
            Some(home) if home != from => format!("{home}/{}", self.name(id)),
            _ => self.name(id).to_owned(),
        }
    }
}

pub(crate) fn migrate(project: &Project, files: &dyn Files) -> Migration {
    let mut migration = Migration::default();
    let components = project.components();
    let rest = components.iter().find(|component| component.owns_rest).map(|component| component.id.clone());
    let homes = Homes::new(project, rest.as_deref());
    let mut methods = Methods::new(project, &mut migration.report);
    let mut cited: BTreeMap<String, BTreeSet<&'static str>> = BTreeMap::new();
    for marker in project.markers() {
        cited.entry(marker.scenario.clone()).or_default().insert(methods.of_test(&marker.path).unwrap_or(UNIT));
    }
    let mut depends: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut parts = BTreeSet::new();

    let mut splits: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for loaded in project.specs() {
        let Some(bytes) = files.read(&loaded.path) else { continue };
        let text = String::from_utf8_lossy(&bytes).into_owned();
        let rewritten = rewrite_feature(loaded, &text, &homes, &cited, &mut migration.report, &mut splits, &mut parts);
        for decision in &loaded.spec.decisions {
            if let Some(home) = homes.of.get(decision).filter(|home| **home != loaded.component) {
                depends.entry(loaded.component.clone()).or_default().insert(home.clone());
            }
        }
        if rewritten != text {
            migration.writes.insert(loaded.path.clone(), rewritten.into_bytes());
        }
    }

    for decision in project.decisions() {
        let Some((home, component)) = homes.of.get(&decision.id).and_then(|home| Some((home.clone(), components.iter().find(|component| component.id == *home)?))) else {
            migration.report.decisions.push(json!({ "id": decision.id, "from": decision.path, "left": "no component cites it, nor a decision that supersedes it, and no component owns the rest" }));
            continue;
        };
        let folder = folder_of(&component.path);
        let target = format!("{folder}/adr/{}.md", homes.name(&decision.id));
        let supersedes: Vec<String> = decision.supersedes.iter().filter(|id| homes.of.contains_key(*id)).map(|id| homes.reference(&home, id)).collect();
        for id in &decision.supersedes {
            if let Some(other) = homes.of.get(id).filter(|other| **other != home) {
                depends.entry(home.clone()).or_default().insert(other.clone());
            }
        }
        let body = files.read(&decision.path).map(|bytes| adr_body(&String::from_utf8_lossy(&bytes))).unwrap_or_default();
        migration.writes.insert(target.clone(), adr(&decision.title, &home, supersedes.first().map(String::as_str), &body).into_bytes());
        migration.removes.insert(decision.path.clone());
        let cited_by: BTreeSet<&str> = project.specs().iter().filter(|loaded| loaded.spec.decisions.contains(&decision.id)).map(|loaded| loaded.component.as_str()).collect();
        let mut entry = json!({ "id": decision.id, "from": decision.path, "to": target, "home": home, "cited_by": cited_by });
        if homes.name(&decision.id) != decision.id {
            entry["renamed"] = json!(homes.name(&decision.id));
        }
        if supersedes.len() > 1 {
            entry["supersedes_dropped"] = json!(supersedes[1..]);
        }
        if !matches!(decision.status, Status::Accepted | Status::Superseded) {
            entry["status"] = json!(decision.status.as_str());
        }
        migration.report.decisions.push(entry);
    }

    for component in components {
        let wanted = depends.get(&component.id).cloned().unwrap_or_default();
        let toml = component_toml(component, components, &wanted);
        let folder = folder_of(&component.path);
        let feature = project
            .specs()
            .iter()
            .filter(|loaded| loaded.component == component.id && folder_of(&loaded.path) == folder)
            .map(|loaded| loaded.path.as_str())
            .min_by_key(|path| (!path.ends_with("/boundary.feature"), *path));
        let target = match feature {
            Some(feature) => format!("{}.toml", feature.trim_end_matches(".feature")),
            None => format!("{folder}/boundary.toml"),
        };
        migration.writes.insert(target.clone(), toml.into_bytes());
        if target != component.path {
            migration.removes.insert(component.path.clone());
        }
    }

    for rule in &migration.report.rules {
        for method in rule["methods"].as_array().into_iter().flatten().filter_map(Value::as_str) {
            if let Some(known) = [UNIT, ALL_TESTS, REVIEW, LOOK, DEMO].into_iter().find(|known| *known == method) {
                methods.used.insert(known);
            }
        }
    }
    rewrite_marks(project, files, &methods, &splits, &mut migration);
    mark_implementations(project, files, &methods, &mut migration);

    let specs_dir = project.settings().specs.dir.clone();
    migration.writes.insert(format!("{specs_dir}/{PROBATA_TOML}"), probata_toml(&methods.used, &methods.targets(project), &methods.timeouts).into_bytes());
    for (method, extension) in [(UNIT, &BAZEL_EXTENSION[..]), (ALL_TESTS, &ALL_TESTS_EXTENSION[..])] {
        if !methods.timeouts.contains_key(method) || files.read(extension[0].0).is_some() {
            continue;
        }
        for (path, text, runs) in extension {
            migration.writes.insert((*path).to_owned(), text.as_bytes().to_vec());
            if *runs {
                migration.executables.insert((*path).to_owned());
            }
        }
        migration.report.installed.push(folder_of(extension[0].0).to_owned());
    }
    for path in files.paths() {
        if path.starts_with(&format!("{specs_dir}/ledger/")) {
            migration.removes.insert(path);
        }
    }
    for part in parts {
        migration.report.dropped.push(json!({ "part": part, "why": "a diagram Alondra draws from the model, or a mockup to classify" }));
    }
    if let Some(bytes) = files.read(crate::SETTINGS_PATH) {
        migration.writes.insert(crate::SETTINGS_PATH.to_owned(), probata_settings(&String::from_utf8_lossy(&bytes)).into_bytes());
    }
    for path in migration.writes.keys() {
        migration.removes.remove(path);
    }
    migration
}

fn folder_of(path: &str) -> &str {
    path.rsplit_once('/').map(|(folder, _)| folder).unwrap_or("")
}

/// Which method proves a scenario: `all-tests` for the tests of the suite that runs every test,
/// `unit` for the tests of any other suite, a judgment method for a judged scenario.
struct Methods {
    suites: Vec<(Vec<String>, &'static str)>,
    labels: Vec<(Vec<String>, Vec<String>)>,
    timeouts: BTreeMap<&'static str, u32>,
    used: BTreeSet<&'static str>,
}

fn concrete_label(argument: &str) -> bool {
    argument.starts_with("//") && argument.contains(':') && !argument.contains("...") && !argument.ends_with(":all") && !argument.ends_with(":all-targets")
}

impl Methods {
    fn new(project: &Project, report: &mut Report) -> Self {
        let mut suites = vec![];
        let mut labels = vec![];
        let mut timeouts: BTreeMap<&'static str, u32> = BTreeMap::new();
        for component in project.components() {
            for suite in &component.suites {
                let method = if suite.run.iter().any(|argument| argument == "//...") { ALL_TESTS } else { UNIT };
                suites.push((suite.tests.clone(), method));
                let timeout = timeouts.entry(method).or_default();
                *timeout = (*timeout).max(suite.timeout_minutes);
                let mut entry = json!({ "suite": format!("{}/{}", component.id, suite.id), "method": method, "run": suite.run });
                if method == UNIT {
                    let concrete: Vec<String> = suite.run.iter().filter(|argument| concrete_label(argument)).cloned().collect();
                    let patterns: Vec<&String> = suite.run.iter().filter(|argument| argument.starts_with("//") && !concrete_label(argument)).collect();
                    let flags: Vec<&String> = suite.run.iter().skip(2).filter(|argument| argument.starts_with('-')).collect();
                    if !patterns.is_empty() {
                        entry["patterns_not_carried"] = json!(patterns);
                    }
                    if !flags.is_empty() {
                        entry["flags_not_carried"] = json!(flags);
                    }
                    entry["targets"] = json!(concrete);
                    labels.push((suite.tests.clone(), concrete));
                }
                report.suites.push(entry);
            }
        }
        Self { suites, labels, timeouts, used: BTreeSet::new() }
    }

    /// Each marked test file with the concrete test targets of every suite whose tests it is part of.
    fn targets(&self, project: &Project) -> BTreeSet<(String, String)> {
        let mut rows = BTreeSet::new();
        for marker in project.markers() {
            for (tests, labels) in &self.labels {
                if tests.iter().any(|pattern| matches(pattern, &marker.path)) {
                    rows.extend(labels.iter().map(|label| (marker.path.clone(), label.clone())));
                }
            }
        }
        rows
    }

    fn of_test(&self, path: &str) -> Option<&'static str> {
        let mut found = self.suites.iter().filter(|(tests, _)| tests.iter().any(|pattern| matches(pattern, path))).map(|(_, method)| *method);
        let first = found.next()?;
        Some(if first == ALL_TESTS { found.next().unwrap_or(first) } else { first })
    }

    fn is_test(&self, path: &str) -> bool {
        self.suites.iter().any(|(tests, _)| tests.iter().any(|pattern| matches(pattern, path)))
    }
}

fn judged_method(scenario: &Scenario) -> Option<&'static str> {
    scenario.judgment.as_ref().map(|judgment| match judgment.evidence {
        EvidenceKind::None => REVIEW,
        EvidenceKind::Capture => LOOK,
        EvidenceKind::Video => DEMO,
    })
}

fn rule_reference(spec_id: &str, scenario: &str) -> String {
    let (component, name) = spec_id.split_once('.').unwrap_or((spec_id, spec_id));
    format!("{component}/{name}/{scenario}")
}

const STEP_KEYWORDS: [&str; 6] = ["Given", "When", "Then", "And", "But", "*"];

fn indent_of(line: &str) -> &str {
    &line[..line.len() - line.trim_start().len()]
}

fn first_word(line: &str) -> &str {
    line.split_whitespace().next().unwrap_or("")
}

fn is_head(line: &str) -> bool {
    let trimmed = line.trim_start();
    ["Scenario:", "Scenario Outline:", "Example:", "Feature:", "Background:"].iter().any(|head| trimmed.starts_with(head))
}

/// One block of a feature file: the tags above a head, the head, and what follows until the next
/// block's tags.
pub(crate) struct Block<'a> {
    pub tags: Vec<&'a str>,
    pub head: Option<&'a str>,
    pub body: Vec<&'a str>,
}

pub(crate) fn blocks(text: &str) -> Vec<Block<'_>> {
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let mut out = vec![];
    let mut current = Block { tags: vec![], head: None, body: vec![] };
    let mut index = 0;
    let mut fence: Option<&str> = None;
    while index < lines.len() {
        let line = lines[index];
        let trimmed = line.trim();
        if let Some(open) = fence {
            if trimmed == open {
                fence = None;
            }
            current.body.push(line);
            index += 1;
            continue;
        }
        if let Some(open) = ["\"\"\"", "```"].into_iter().find(|open| trimmed.starts_with(open)) {
            fence = Some(open);
            current.body.push(line);
            index += 1;
            continue;
        }
        let starts_tags = line.trim_start().starts_with('@');
        if starts_tags {
            let mut end = index;
            while end < lines.len() && lines[end].trim_start().starts_with('@') {
                end += 1;
            }
            if end < lines.len() && is_head(lines[end]) {
                out.push(std::mem::replace(&mut current, Block { tags: lines[index..end].to_vec(), head: Some(lines[end]), body: vec![] }));
                index = end + 1;
                continue;
            }
        }
        if is_head(line) {
            out.push(std::mem::replace(&mut current, Block { tags: vec![], head: Some(line), body: vec![] }));
        } else {
            current.body.push(line);
        }
        index += 1;
    }
    out.push(current);
    out
}

pub(crate) fn tag_id(tags: &[&str]) -> Option<String> {
    tags.iter().flat_map(|line| line.split_whitespace()).find_map(|tag| tag.strip_prefix("@id:")).map(str::to_owned)
}

#[allow(clippy::too_many_arguments)]
fn rewrite_feature(
    loaded: &LoadedSpec,
    text: &str,
    homes: &Homes,
    cited: &BTreeMap<String, BTreeSet<&'static str>>,
    report: &mut Report,
    splits: &mut BTreeMap<String, Vec<String>>,
    parts: &mut BTreeSet<String>,
) -> String {
    let mut out = String::new();
    for block in blocks(text) {
        let Some(head) = block.head else {
            out.extend(block.body);
            continue;
        };
        if head.trim_start().starts_with("Feature:") {
            out.push_str(&feature_tags(loaded, &block.tags, homes, parts));
            out.push_str(head);
            out.extend(block.body);
            continue;
        }
        if head.trim_start().starts_with("Background:") {
            if loaded.spec.background.iter().any(|step| step.doc.is_some()) {
                report.unconverted.push(Unconverted {
                    path: loaded.path.clone(),
                    line: text.lines().position(|line| line == head.trim_end_matches(['\r', '\n'])).map_or(0, |at| at + 1),
                    subject: loaded.spec.id.clone(),
                    why: "its Background has a doc string".to_owned(),
                });
            }
            out.extend(block.tags);
            out.push_str(head);
            out.extend(block.body);
            continue;
        }
        let Some(id) = tag_id(&block.tags) else {
            out.extend(block.tags);
            out.push_str(head);
            out.extend(block.body);
            continue;
        };
        let Some(scenario) = loaded.spec.scenarios.iter().find(|scenario| scenario.id == id) else {
            out.extend(block.tags);
            out.push_str(head);
            out.extend(block.body);
            continue;
        };
        let reference = rule_reference(&loaded.spec.id, &id);
        let old = format!("{}/{}", loaded.spec.id, id);
        if scenario.reserved {
            report.reserved.push(old);
            continue;
        }
        let scenario_methods = scenario_methods(scenario, cited, &old);
        if scenario_methods.is_empty() {
            report.untested.push(old.clone());
        }
        let indent = indent_of(head).to_owned();
        let tags = scenario_tags(&block.tags, &loaded.component, homes, &scenario_methods, parts, loaded);
        let mut description = vec![];
        if let Some(judgment) = &scenario.judgment {
            if let Some(pattern) = &judgment.pattern {
                description.push(format!("Evidence: {pattern}"));
            }
            let outcome = scenario.steps.iter().skip_while(|step| step.keyword.as_str() != "Then");
            for step in outcome.filter(|step| matches!(step.keyword.as_str(), "Then" | "And" | "But")) {
                description.push(format!("Criteria: {}", step.text));
                description.extend(doc_lines(step).map(|line| format!("Criteria: {line}")));
            }
        }
        for mockup in &scenario.mockups {
            description.push(format!("Assets: {}", part_path(&loaded.path, mockup)));
        }
        if matches!(scenario.promise, Some(Promise::Surface)) {
            description.push(format!("Crosses: {SURFACE_BOUNDARY}/{SURFACE_OPERATION}"));
        }
        let body = Body::read(&block.body, &examples_columns(&block.body), &scenario.steps);
        for why in &body.inexact {
            report.unconverted.push(Unconverted { path: loaded.path.clone(), line: scenario.line, subject: old.clone(), why: why.clone() });
        }
        for note in &body.notes {
            report.edited.push(json!({ "rule": old, "edit": note }));
        }
        let parts = body.parts();
        for part in &parts {
            if let Some(action) = &part.given_as_action {
                report.edited.push(json!({ "rule": old, "edit": format!("its last Given is the action: {}", action.trim()) }));
            }
        }
        let ids: Vec<String> = (1..=parts.len()).map(|n| if n == 1 { id.clone() } else { format!("{id}-{n}") }).collect();
        for (n, part_id) in ids.iter().enumerate() {
            out.push_str(&format!("{indent}{}\n", tags.replace(&format!("@id:{id}"), &format!("@id:{part_id}"))));
            let title = head.trim_end_matches('\n');
            out.push_str(&if n == 0 { format!("{title}\n") } else { format!("{title} ({})\n", n + 1) });
            for line in &description {
                out.push_str(&format!("{indent}  {line}\n"));
            }
            out.extend(body.lead.iter().cloned());
            let mut first = true;
            for earlier in &parts[..n] {
                for step in &earlier.steps {
                    out.push_str(&as_given(&step.lines[0], first));
                    out.extend(step.lines[1..].iter().filter(|line| !line.trim().is_empty()).cloned());
                    first = false;
                }
            }
            for (index, step) in parts[n].steps.iter().enumerate() {
                match index == 0 && !first && step.primary == "Given" {
                    true => out.push_str(&with_keyword(&step.lines[0], "And")),
                    false => out.push_str(&step.lines[0]),
                }
                out.extend(step.lines[1..].iter().cloned());
            }
            out.extend(body.tail.iter().cloned());
            if n + 1 < parts.len() && !out.ends_with("\n\n") {
                out.push('\n');
            }
        }
        if parts.len() > 1 {
            report.split.push(json!({ "from": old, "to": ids.iter().map(|part| rule_reference(&loaded.spec.id, part)).collect::<Vec<_>>() }));
            splits.insert(old.clone(), ids.iter().map(|part| rule_reference(&loaded.spec.id, part)).collect());
        }
        report.rules.push(json!({ "from": old, "to": reference, "methods": scenario_methods }));
    }
    out
}

fn with_keyword(step: &str, keyword: &str) -> String {
    let indent = indent_of(step);
    let trimmed = step.trim_start();
    let word = first_word(trimmed);
    match STEP_KEYWORDS.contains(&word) {
        true => format!("{indent}{keyword} {}", trimmed[word.len()..].trim_start()),
        false => step.to_owned(),
    }
}

fn as_given(step: &str, first: bool) -> String {
    with_keyword(step, if first { "Given" } else { "And" })
}

/// One step of a scenario: its line, then its table rows, the steps that hold the lines of its doc
/// string, and the blank lines that follow it.
#[derive(Clone)]
struct StepLines {
    primary: &'static str,
    lines: Vec<String>,
}

/// One rule cut from a scenario: its steps in order, a context and an action and their outcome.
struct Part {
    steps: Vec<StepLines>,
    given_as_action: Option<String>,
}

/// The body of a scenario: what comes before its first step, its steps, and its `Examples`.
/// What Probata cannot read is rewritten on the way, and each rewrite is noted.
struct Body {
    lead: Vec<String>,
    steps: Vec<StepLines>,
    tail: Vec<String>,
    notes: Vec<String>,
    inexact: Vec<String>,
}

fn doc_lines(step: &Step) -> impl Iterator<Item = String> + '_ {
    step.doc.iter().flat_map(|doc| doc.split('\n')).enumerate().map(|(index, line)| match line.is_empty() {
        true => format!("line {} is empty", index + 1),
        false => format!("line {} is `{line}`", index + 1),
    })
}

fn examples_columns(body: &[&str]) -> BTreeSet<String> {
    let mut lines = body.iter().skip_while(|line| !line.trim_start().starts_with("Examples:")).skip(1).filter(|line| line.trim_start().starts_with('|'));
    lines.next().map(|header| header.trim().trim_matches('|').split('|').map(|cell| cell.trim().to_owned()).collect()).unwrap_or_default()
}

fn primary_of(word: &str) -> Option<&'static str> {
    match word {
        "Given" => Some("Given"),
        "When" => Some("When"),
        "Then" => Some("Then"),
        "And" | "But" | "*" => Some(""),
        _ => None,
    }
}

/// A step text as Probata reads it: `[[` and `]]` are not a reference, and `<name>` names a
/// column of the examples or is plain text.
fn readable(line: &str, columns: &BTreeSet<String>) -> String {
    let mut out = line.replace("[[", "[ [").replace("]]", "] ]");
    let mut search = 0;
    while let Some(open) = out[search..].find('<').map(|at| at + search) {
        let Some(close) = out[open..].find('>').map(|at| at + open) else { break };
        let name = &out[open + 1..close];
        let plain = !name.is_empty() && !name.contains(' ') && !columns.contains(name);
        if plain && !columns.is_empty() {
            let replaced = format!("{{{name}}}");
            out.replace_range(open..=close, &replaced);
            search = open + replaced.len();
        } else {
            search = close + 1;
        }
    }
    out
}

impl Body {
    fn read(body: &[&str], columns: &BTreeSet<String>, parsed: &[Step]) -> Self {
        let mut read = Body { lead: vec![], steps: vec![], tail: vec![], notes: vec![], inexact: vec![] };
        let mut in_tail = false;
        let mut fence: Option<&str> = None;
        let mut previous = "Given";
        for &line in body {
            let trimmed = line.trim_start();
            if let Some(open) = fence {
                if trimmed.trim_end() == open {
                    fence = None;
                    read.doc(columns, parsed);
                }
                continue;
            }
            if trimmed.starts_with("Examples:") {
                in_tail = true;
            }
            if in_tail {
                read.tail.push(line.to_owned());
                continue;
            }
            if trimmed.starts_with("\"\"\"") || trimmed.starts_with("```") {
                fence = Some(&trimmed[..3]);
                continue;
            }
            let rewritten = read.text(line, columns);
            match primary_of(first_word(trimmed)) {
                Some(primary) => {
                    let primary = if primary.is_empty() { previous } else { primary };
                    previous = primary;
                    read.steps.push(StepLines { primary, lines: vec![rewritten] });
                }
                None => match read.steps.last_mut() {
                    Some(step) => step.lines.push(rewritten),
                    None => read.lead.push(rewritten),
                },
            }
        }
        read
    }

    /// The doc string of the last step read, as steps Probata reads: one per line.
    fn doc(&mut self, columns: &BTreeSet<String>, parsed: &[Step]) {
        let source = self.steps.len().checked_sub(1).and_then(|at| parsed.get(at)).filter(|step| step.doc.is_some());
        let (Some(source), Some(step)) = (source, self.steps.last_mut()) else {
            self.inexact.push("its doc string follows no step".to_owned());
            return;
        };
        let indent = indent_of(&step.lines[0]).to_owned();
        let lines: Vec<String> = doc_lines(source).collect();
        step.lines.extend(lines.iter().map(|line| format!("{indent}And {line}\n")));
        self.inexact.extend(lines.iter().filter(|line| readable(line, columns) != **line).map(|line| format!("Probata would read its doc string differently: {line}")));
        self.notes.push(format!("doc string written in {} steps", lines.len()));
    }

    fn text(&mut self, line: &str, columns: &BTreeSet<String>) -> String {
        let out = readable(line, columns);
        if out != line {
            self.notes.push(format!("text rewritten: {} -> {}", line.trim(), out.trim()));
        }
        out
    }

    /// The rules the steps make: a new one starts where a `Given` or a `When` follows a `Then`.
    /// A rule with no `When` takes its last `Given` as its action.
    fn parts(&self) -> Vec<Part> {
        let mut parts: Vec<Part> = vec![Part { steps: vec![], given_as_action: None }];
        for step in &self.steps {
            let current = parts.last().expect("one part at least");
            let after_then = current.steps.iter().any(|seen| seen.primary == "Then");
            if after_then && step.primary != "Then" {
                parts.push(Part { steps: vec![], given_as_action: None });
            }
            parts.last_mut().expect("one part at least").steps.push(step.clone());
        }
        for part in &mut parts {
            if part.steps.iter().any(|step| step.primary == "When") {
                continue;
            }
            if let Some(last_given) = part.steps.iter().rposition(|step| step.primary == "Given") {
                let step = &mut part.steps[last_given];
                part.given_as_action = Some(step.lines[0].clone());
                step.lines[0] = with_keyword(&step.lines[0], "When");
                step.primary = "When";
            }
        }
        parts
    }
}

fn scenario_methods(scenario: &Scenario, cited: &BTreeMap<String, BTreeSet<&'static str>>, subject: &str) -> Vec<&'static str> {
    match judged_method(scenario) {
        Some(method) => vec![method],
        None => cited.get(subject).map(|methods| methods.iter().copied().collect()).unwrap_or_default(),
    }
}

fn scenario_tags(tags: &[&str], component: &str, homes: &Homes, scenario_methods: &[&'static str], parts: &mut BTreeSet<String>, loaded: &LoadedSpec) -> String {
    let mut kept = vec![];
    for tag in tags.iter().flat_map(|line| line.split_whitespace()) {
        match tag.split_once(':') {
            Some(("@decision", id)) => kept.push(format!("@decision:{}", homes.reference(component, id))),
            Some(("@judged" | "@evidence" | "@boundary" | "@mockup", _)) => {}
            Some(("@diagram", file)) => {
                parts.insert(part_path(&loaded.path, file));
            }
            None if tag == "@judged" || tag == "@reserved" => {}
            _ => kept.push(tag.to_owned()),
        }
    }
    kept.extend(scenario_methods.iter().map(|method| format!("@{method}")));
    kept.join(" ")
}

fn feature_tags(loaded: &LoadedSpec, tags: &[&str], homes: &Homes, parts: &mut BTreeSet<String>) -> String {
    let mut out = String::new();
    for line in tags {
        let indent = indent_of(line);
        let mut kept = vec![];
        for tag in line.split_whitespace() {
            match tag.split_once(':') {
                Some(("@decision", id)) => kept.push(format!("@decision:{}", homes.reference(&loaded.component, id))),
                Some(("@diagram" | "@mockup", file)) => {
                    parts.insert(part_path(&loaded.path, file));
                }
                _ => kept.push(tag.to_owned()),
            }
        }
        if !kept.is_empty() {
            out.push_str(&format!("{indent}{}\n", kept.join(" ")));
        }
    }
    out
}

fn adr_body(text: &str) -> String {
    let rest = text.strip_prefix("+++").and_then(|after| after.split_once("\n+++").map(|(_, body)| body)).unwrap_or(text);
    rest.trim_start_matches('\n').to_owned()
}

fn adr(title: &str, component: &str, supersedes: Option<&str>, body: &str) -> String {
    let mut out = format!("+++\ntitle = {}\ncomponent = {}\n", toml_string(title), toml_string(component));
    if let Some(id) = supersedes {
        out.push_str(&format!("supersedes = {}\n", toml_string(id)));
    }
    out.push_str("+++\n\n");
    out.push_str(body);
    out
}

fn toml_string(text: &str) -> String {
    serde_json::to_string(text).expect("a string serialises")
}

fn toml_list(items: impl IntoIterator<Item = String>) -> String {
    format!("[{}]", items.into_iter().map(|item| toml_string(&item)).collect::<Vec<_>>().join(", "))
}

fn component_toml(component: &Component, components: &[Component], cited: &BTreeSet<String>) -> String {
    let mut depends: BTreeSet<String> = cited.clone();
    depends.extend(component.depends_on.iter().cloned());
    depends.remove(&component.id);
    let mut out = String::new();
    if !depends.is_empty() {
        out.push_str(&format!("depends = {}\n", toml_list(depends)));
    }
    if let Some(surface) = &component.surface {
        let consumers: Vec<String> = components.iter().filter(|other| other.depends_on.contains(&component.id)).map(|other| other.id.clone()).collect();
        out.push_str(&format!("\n[boundary.{SURFACE_BOUNDARY}]\ntitle = {}\n", toml_string(&format!("The public surface of {}", component.id))));
        match consumers.is_empty() {
            true => out.push_str("consumers = [{ outside = \"any crate that links it\" }]\n"),
            false => out.push_str(&format!("consumers = {}\n", toml_list(consumers))),
        }
        out.push_str(&format!("operations = [\"{SURFACE_OPERATION}\"]\ncontract = {}\n", toml_string(surface)));
        out.push_str("compatibility = \"The surface changes only with an approved change of specs; a consumer sees it in the snapshot\"\n");
    }
    out
}

fn probata_toml(used: &BTreeSet<&'static str>, targets: &BTreeSet<(String, String)>, timeouts: &BTreeMap<&'static str, u32>) -> String {
    let mut out = format!("[method.{UNIT}]\nuses = \"{BAZEL_TEST}\"\n\n[method.{ALL_TESTS}]\nuses = \"{ALL_TESTS_RUN}\"\n");
    if !targets.is_empty() || timeouts.contains_key(UNIT) {
        out.push_str(&format!("\n[runner.{UNIT}]\npath = {}\n", toml_string(BAZEL_RUNNER)));
        if let Some(minutes) = timeouts.get(UNIT) {
            out.push_str(&format!("timeout = \"{minutes}min\"\n"));
        }
        if !targets.is_empty() {
            out.push_str("targets = [\n");
            for (path, label) in targets {
                out.push_str(&format!("  [{}, {}],\n", toml_string(path), toml_string(label)));
            }
            out.push_str("]\n");
        }
    }
    if let Some(minutes) = timeouts.get(ALL_TESTS) {
        out.push_str(&format!("\n[runner.{ALL_TESTS}]\npath = {}\ntimeout = \"{minutes}min\"\n", toml_string(ALL_TESTS_RUNNER)));
    }
    for (method, judged) in [(REVIEW, "agent"), (LOOK, "capture"), (DEMO, "video")] {
        if used.contains(method) {
            out.push_str(&format!("\n[method.{method}]\njudged = \"{judged}\"\n"));
        }
    }
    out
}

fn probata_settings(text: &str) -> String {
    let mut out = String::new();
    let mut section = "";
    for line in text.split_inclusive('\n') {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            section = if trimmed == "[decisions]" { "skip" } else { "" };
            if section.is_empty() {
                out.push_str(line);
                if trimmed == "[specs]" {
                    out.push_str("engine = \"probata\"\n");
                }
            }
            continue;
        }
        if section == "skip" || trimmed.starts_with("engine") {
            continue;
        }
        out.push_str(line);
    }
    while out.ends_with("\n\n") {
        out.pop();
    }
    out
}

fn rewrite_marks(project: &Project, files: &dyn Files, methods: &Methods, splits: &BTreeMap<String, Vec<String>>, migration: &mut Migration) {
    let reserved: BTreeSet<&String> = migration.report.reserved.iter().collect();
    let mut by_path: BTreeMap<&str, Vec<_>> = BTreeMap::new();
    for marker in project.markers() {
        by_path.entry(marker.path.as_str()).or_default().push(marker);
    }
    for (path, markers) in by_path {
        let Some(bytes) = migration.writes.get(path).cloned().or_else(|| files.read(path)) else { continue };
        let text = String::from_utf8_lossy(&bytes).into_owned();
        let mut lines: Vec<String> = text.split_inclusive('\n').map(str::to_owned).collect();
        let method = methods.of_test(path).unwrap_or(UNIT);
        for marker in markers {
            let Some(line) = lines.get_mut(marker.line.saturating_sub(1)) else { continue };
            let Some((spec, scenario)) = marker.scenario.split_once('/') else { continue };
            let targets = match (reserved.contains(&marker.scenario), splits.get(&marker.scenario)) {
                (true, _) => vec![],
                (false, Some(parts)) => parts.clone(),
                (false, None) => vec![rule_reference(spec, scenario)],
            };
            if let Some(start) = line.find(&marker.scenario) {
                let one_mark_per_line = format!("\n{}", &line[..start]);
                let replacement = match targets.is_empty() {
                    true => String::from("(reserved scenario removed)"),
                    false => targets.iter().map(|target| format!("{target} [{method}]")).collect::<Vec<_>>().join(&one_mark_per_line),
                };
                line.replace_range(start..start + marker.scenario.len(), &replacement);
            }
            migration.report.marks.push(json!({ "path": path, "line": marker.line, "from": marker.scenario, "to": targets, "method": method }));
        }
        let rewritten: String = lines.concat();
        if rewritten != text {
            migration.writes.insert(path.to_owned(), rewritten.into_bytes());
        }
    }
}

/// The comment that opens an `implements:` line in a file of this name, or none when the file
/// takes no comment.
fn comment_for(path: &str, bytes: &[u8]) -> Option<(&'static str, &'static str)> {
    let name = path.rsplit('/').next().unwrap_or(path);
    let extension = name.rsplit_once('.').map(|(_, extension)| extension).unwrap_or("");
    let slashes = ["rs", "swift", "ts", "tsx", "js", "mjs", "cjs", "kt", "go", "c", "h", "m", "mm", "cpp", "java", "proto", "scss", "css"];
    let hashes = ["py", "sh", "bash", "zsh", "toml", "bazel", "bzl", "yaml", "yml", "rb", "cfg", "bazelrc", "bazelversion", "gitignore"];
    let markup = ["md", "html", "xml", "plist", "storyboard", "xib", "entitlements"];
    if slashes.contains(&extension) {
        return Some(("// ", ""));
    }
    if hashes.contains(&extension) || ["BUILD", "WORKSPACE", "Makefile", "Dockerfile", "Brewfile", "Gemfile"].contains(&name) || bytes.starts_with(b"#!") {
        return Some(("# ", ""));
    }
    if markup.contains(&extension) {
        return Some(("<!-- ", " -->"));
    }
    if ["sql", "lua"].contains(&extension) {
        return Some(("-- ", ""));
    }
    None
}

fn with_implements(text: &str, component: &str, open: &str, close: &str) -> String {
    let line = format!("{open}implements: {component}{close}\n");
    let mut offset = 0;
    if text.starts_with("#!") || text.starts_with("<?xml") {
        offset = text.find('\n').map(|end| end + 1).unwrap_or(text.len());
    } else if let Some(fence) = ["---\n", "+++\n"].iter().find(|fence| text.starts_with(**fence)) {
        if let Some(end) = text[fence.len()..].find(&format!("\n{}", fence.trim_end())) {
            offset = fence.len() + end + 1 + fence.len();
            offset = offset.min(text.len());
        }
    }
    format!("{}{line}{}", &text[..offset], &text[offset..])
}

fn mark_implementations(project: &Project, files: &dyn Files, methods: &Methods, migration: &mut Migration) {
    let specs_dir = format!("{}/", project.settings().specs.dir);
    let decisions_dir = format!("{}/", project.settings().decisions.dir);
    let components = project.components();
    for path in files.paths() {
        if path.starts_with(&specs_dir) || path.starts_with(&decisions_dir) || path == crate::SETTINGS_PATH || methods.is_test(&path) || migration.removes.contains(&path) {
            continue;
        }
        let owners: Vec<&str> = components.iter().filter(|component| component.owns.iter().any(|pattern| matches(pattern, &path))).map(|component| component.id.as_str()).collect();
        let users: Vec<&str> = components
            .iter()
            .filter(|component| {
                [&component.owns, &component.regenerates, &component.inputs, &component.data, &component.fixtures].into_iter().flatten().any(|pattern| matches(pattern, &path))
            })
            .map(|component| component.id.as_str())
            .collect();
        let component = match (owners.as_slice(), users.as_slice()) {
            ([owner], _) => *owner,
            ([_, _, ..], _) => {
                migration.report.two_owners.push(json!({ "path": path, "owners": owners }));
                continue;
            }
            ([], [only]) => *only,
            ([], []) => continue,
            ([], _) => {
                migration.report.unmarked.push(json!({ "path": path, "why": "shared", "components": users }));
                continue;
            }
        };
        let Some(bytes) = migration.writes.get(&path).cloned().or_else(|| files.read(&path)) else { continue };
        let Some((open, close)) = comment_for(&path, &bytes) else {
            migration.report.unmarked.push(json!({ "path": path, "why": "no_comment", "components": [component] }));
            continue;
        };
        let Ok(text) = String::from_utf8(bytes) else {
            migration.report.unmarked.push(json!({ "path": path, "why": "no_comment", "components": [component] }));
            continue;
        };
        if text.lines().any(|line| line.contains("implements:")) {
            continue;
        }
        migration.writes.insert(path.clone(), with_implements(&text, component, open, close).into_bytes());
        migration.report.implements.push(json!({ "path": path, "component": component }));
    }
}

/// A judgment of the old ledger Probata can hold as it is: still valid, met, and looking at what
/// the new judgment looks at.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Carried {
    pub from: String,
    pub to: String,
    pub method: &'static str,
    pub old: String,
}

/// Which judged scenarios keep their verdict in Probata, and why each of the others does not.
/// Probata's agent judgment also reads the code that implements the rule, which the old one did
/// not look at, so only a capture or a video carries.
pub(crate) fn judgments(project: &Project, report: &Report) -> (Vec<Carried>, Vec<Value>) {
    let rewritten: BTreeSet<&str> = report
        .edited
        .iter()
        .filter_map(|edit| edit["rule"].as_str())
        .chain(report.split.iter().filter_map(|split| split["from"].as_str()))
        .collect();
    let mut carried = vec![];
    let mut left = vec![];
    for loaded in project.specs() {
        for scenario in loaded.spec.scenarios.iter().filter(|scenario| scenario.judgment.is_some() && !scenario.reserved) {
            let from = format!("{}/{}", loaded.spec.id, scenario.id);
            let to = rule_reference(&loaded.spec.id, &scenario.id);
            let method = judged_method(scenario).expect("a judged scenario has a method");
            let current = project.fingerprint(&from, Kind::Judged);
            let records = project.records(&from, Kind::Judged);
            let valid = records.iter().find(|record| Some(&record.inputs) == current.as_ref());
            let why = match valid {
                None if records.is_empty() => Some("never judged"),
                None => Some("stale: what it looked at changed since it was judged"),
                Some(record) if record.verdict != Some(Verdict::Met) => Some("judged unmet"),
                Some(_) if method == REVIEW => Some("Probata's judgment also reads the code that implements the rule, which this one did not look at"),
                Some(_) if rewritten.contains(from.as_str()) => Some("the migration rewrote its text"),
                Some(_) => None,
            };
            match (why, valid) {
                (None, Some(record)) => carried.push(Carried { from, to, method, old: record.inputs.clone() }),
                (why, _) => left.push(json!({ "from": from, "to": to, "method": method, "why": why.unwrap_or_default() })),
            }
        }
    }
    (carried, left)
}

#[cfg(test)]
#[path = "migrate_tests.rs"]
pub(crate) mod tests;
