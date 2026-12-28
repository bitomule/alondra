// implements: spec-engine-lint
use std::collections::{BTreeMap, BTreeSet};

use crate::pattern::matches;
use crate::problem::key_line;
use crate::{Component, Files, Finding, LintLimits, Project, Rule};

const DOCUMENT_EXTENSIONS: [&str; 5] = ["md", "markdown", "txt", "rst", "adoc"];

const CITED_EXTENSIONS: [&str; 18] =
    ["bazel", "bzl", "feature", "js", "json", "md", "mjs", "plist", "py", "rs", "sh", "sql", "swift", "toml", "ts", "tsv", "yaml", "yml"];

/// Each `file.ext:N` or `file.ext:N-M` of a line of text.
fn line_citations(line: &str) -> impl Iterator<Item = &str> {
    let in_path = |c: char| c.is_ascii_alphanumeric() || "_./-".contains(c);
    let digits = |text: &str| text.len() - text.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    line.match_indices(':').filter_map(move |(colon, _)| {
        let start = line[..colon].trim_end_matches(in_path).len();
        let (stem, extension) = line[start..colon].rsplit_once('.')?;
        if stem.is_empty() || !CITED_EXTENSIONS.contains(&extension) {
            return None;
        }
        let first = digits(&line[colon + 1..]);
        if first == 0 {
            return None;
        }
        let mut end = colon + 1 + first;
        if let Some(rest) = line[end..].strip_prefix('-') {
            let last = digits(rest);
            if last > 0 {
                end += 1 + last;
            }
        }
        Some(&line[start..end])
    })
}

fn read_by_a_validation(project: &Project, path: &str) -> bool {
    let specs = format!("{}/", project.settings.specs.dir.trim_end_matches('/'));
    path.starts_with(&specs)
        || project.components.iter().any(|component| {
            [&component.owns, &component.inputs, &component.data, &component.fixtures].into_iter().flatten().any(|pattern| matches(pattern, path))
        })
        || project
            .specs
            .iter()
            .flat_map(|loaded| &loaded.spec.scenarios)
            .filter_map(|scenario| scenario.judgment.as_ref()?.pattern.as_deref())
            .any(|pattern| matches(pattern, path))
}

fn line_references(project: &Project, files: &dyn Files) -> Vec<Finding> {
    let mut findings = Vec::new();
    for path in project.listed.iter().filter(|path| (is_document(path) || path.ends_with(".feature")) && read_by_a_validation(project, path)) {
        let Some(bytes) = files.read(path) else { continue };
        for (index, line) in String::from_utf8_lossy(&bytes).lines().enumerate() {
            for citation in line_citations(line) {
                findings.push(Finding {
                    rule: Rule::LineReference,
                    path: path.clone(),
                    line: index + 1,
                    subject: citation.to_owned(),
                    message: format!("{citation} cites a line, which moves with every change: cite the file and the symbol"),
                });
            }
        }
    }
    findings
}

fn file_count(count: usize) -> String {
    match count {
        1 => "1 file".to_owned(),
        count => format!("{count} files"),
    }
}

fn is_document(path: &str) -> bool {
    path.rsplit_once('.').is_some_and(|(_, extension)| DOCUMENT_EXTENSIONS.iter().any(|known| known.eq_ignore_ascii_case(extension)))
}

struct Boundaries<'a> {
    files: &'a dyn Files,
    texts: BTreeMap<String, String>,
}

impl Boundaries<'_> {
    fn text(&mut self, component: &Component) -> &str {
        let files = self.files;
        self.texts
            .entry(component.id.clone())
            .or_insert_with(|| files.read(&component.path).map(|bytes| String::from_utf8_lossy(&bytes).into_owned()).unwrap_or_default())
    }

    fn key_line(&mut self, component: &Component, key: &str) -> usize {
        key_line(self.text(component), key)
    }

    /// The line of the `id` of a suite, after the first `[[suite]]` table.
    fn suite_line(&mut self, component: &Component, suite: &str) -> usize {
        let wanted = format!("\"{suite}\"");
        let lines: Vec<&str> = self.text(component).lines().collect();
        let first_suite = lines.iter().position(|line| line.trim() == "[[suite]]").unwrap_or(0);
        lines
            .iter()
            .enumerate()
            .skip(first_suite)
            .find(|(_, line)| line.split('=').next().map(str::trim) == Some("id") && line.contains(&wanted))
            .map_or(0, |(index, _)| index + 1)
    }
}

fn owns(project: &Project, component: &Component, path: &str) -> bool {
    (component.owns_rest && project.rest.contains(path)) || component.owns.iter().any(|pattern| matches(pattern, path))
}

pub(crate) fn lint(project: &Project, files: &dyn Files, limits: &LintLimits) -> Vec<Finding> {
    let mut boundaries = Boundaries { files, texts: BTreeMap::new() };
    let mut findings = line_references(project, files);
    let owned: BTreeMap<&str, usize> = project
        .components
        .iter()
        .map(|component| (component.id.as_str(), project.listed.iter().filter(|path| owns(project, component, path)).count()))
        .collect();
    let count = |id: &str| owned.get(id).copied().unwrap_or(0);

    for component in &project.components {
        let files_owned = count(&component.id);
        if files_owned <= limits.owned_files {
            continue;
        }
        for suite in &component.suites {
            findings.push(Finding {
                rule: Rule::CatchAllSuite,
                path: component.path.clone(),
                line: boundaries.suite_line(component, &suite.id),
                subject: format!("{}/{}", component.id, suite.id),
                message: format!(
                    "the suite rests on all {} its component owns, more than {}, and names no command that lists the files its tests read",
                    file_count(files_owned),
                    limits.owned_files
                ),
            });
        }
    }

    let mut shared: BTreeMap<Vec<&str>, Vec<&str>> = BTreeMap::new();
    for path in &project.listed {
        let owners: Vec<&str> = project
            .components
            .iter()
            .filter(|component| component.owns.iter().any(|pattern| matches(pattern, path)))
            .map(|component| component.id.as_str())
            .collect();
        if owners.len() > 1 {
            shared.entry(owners).or_default().push(path);
        }
    }
    for (names, paths) in shared {
        let Some(first) = project.component(names[0]) else { continue };
        findings.push(Finding {
            rule: Rule::SharedOwnership,
            path: first.path.clone(),
            line: boundaries.key_line(first, "owns"),
            subject: names.join(", "),
            message: format!("{} own the same files ({}), such as {}", names.join(" and "), paths.len(), paths[0]),
        });
    }

    for loaded in &project.specs {
        for scenario in &loaded.spec.scenarios {
            let Some(judgment) = &scenario.judgment else { continue };
            if judgment.pattern.is_some() {
                continue;
            }
            findings.push(Finding {
                rule: Rule::WholeComponentJudgment,
                path: loaded.path.clone(),
                line: scenario.line,
                subject: format!("{}/{}", loaded.spec.id, scenario.id),
                message: format!(
                    "a judgment with no @evidence pattern rests on the whole component {} ({}): any change there asks for it again",
                    loaded.component,
                    file_count(count(&loaded.component))
                ),
            });
        }
    }

    for component in project.components.iter().filter(|component| !component.owns_rest) {
        for path in project.listed.iter().filter(|path| is_document(path)) {
            let key = if component.owns.iter().any(|pattern| matches(pattern, path)) {
                "owns"
            } else if component.inputs.iter().any(|pattern| matches(pattern, path)) {
                "inputs"
            } else {
                continue;
            };
            let Some(bytes) = files.read(path) else { continue };
            let lines = bytes.iter().filter(|byte| **byte == b'\n').count() + usize::from(bytes.last().is_some_and(|byte| *byte != b'\n'));
            if lines <= limits.document_lines {
                continue;
            }
            findings.push(Finding {
                rule: Rule::WholeDocument,
                path: component.path.clone(),
                line: boundaries.key_line(component, key),
                subject: path.clone(),
                message: format!(
                    "{path} has {lines} lines, more than {}, and {} rests on all of it: an edit anywhere in it re-opens the component's validations",
                    limits.document_lines, component.id
                ),
            });
        }
    }

    for component in &project.components {
        for dependency in &component.depends_on {
            findings.push(Finding {
                rule: Rule::WholeComponentDependency,
                path: component.path.clone(),
                line: boundaries.key_line(component, "depends_on"),
                subject: format!("{} -> {dependency}", component.id),
                message: format!(
                    "{} rests on the whole of {dependency} ({}) instead of what it uses of it",
                    component.id,
                    file_count(count(dependency))
                ),
            });
        }
    }

    for path in &project.listed {
        let named_by: BTreeSet<&str> = project
            .components
            .iter()
            .filter(|component| component.inputs.iter().any(|pattern| matches(pattern, path)))
            .map(|component| component.id.as_str())
            .collect();
        if named_by.len() < limits.shared_inputs {
            continue;
        }
        let names: Vec<&str> = named_by.into_iter().collect();
        findings.push(Finding {
            rule: Rule::UndeclaredGlobalInput,
            path: path.clone(),
            line: 0,
            subject: path.clone(),
            message: format!(
                "an input of {} components ({}): a file that re-opens that many is a global input, and global inputs are few and declared",
                names.len(),
                names.join(", ")
            ),
        });
    }

    let mut by_command: BTreeMap<&[String], Vec<(&Component, &str)>> = BTreeMap::new();
    for component in &project.components {
        for suite in &component.suites {
            by_command.entry(suite.run.as_slice()).or_default().push((component, suite.id.as_str()));
        }
    }
    for (command, mut suites) in by_command.into_iter().filter(|(_, suites)| suites.len() > 1) {
        suites.sort_by(|(a, a_suite), (b, b_suite)| (&a.id, a_suite).cmp(&(&b.id, b_suite)));
        let (first, first_suite) = suites[0];
        let names: Vec<String> = suites.iter().map(|(component, suite)| format!("{}/{suite}", component.id)).collect();
        findings.push(Finding {
            rule: Rule::SameCommand,
            path: first.path.clone(),
            line: boundaries.suite_line(first, first_suite),
            subject: names.join(", "),
            message: format!("{} suites run the same command, `{}`: give the test one suite", names.len(), command.join(" ")),
        });
    }

    findings.sort_by(|a, b| (&a.path, a.line, a.rule, &a.subject).cmp(&(&b.path, b.line, b.rule, &b.subject)));
    findings
}
