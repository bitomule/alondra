// implements: edit-notice/content
//! The words of the notice: titles only, whole ones, within a size.
use std::collections::BTreeMap;

pub(super) const LIMIT: usize = 4096;
const DECISIONS_LIMIT: usize = 1024;
const HEADER_LIMIT: usize = 1024;
const NAMED_PATHS: usize = 3;
const NAMED_PARTS: usize = 10;

#[derive(Clone, Debug, Default)]
pub(super) struct Part {
    pub component: String,
    pub rules: Vec<Rule>,
    /// Each decision its rules rest on, as `reference` and title.
    pub decisions: Vec<(String, String)>,
}

#[derive(Clone, Debug)]
pub(super) struct Rule {
    pub title: String,
    pub named: bool,
}

/// What one changed file touches.
#[derive(Clone, Debug, Default)]
pub(super) struct FileParts {
    pub parts: Vec<Part>,
    /// Each check a change to the file re-opens, by method.
    pub reopens: Vec<(String, String)>,
}

fn count(n: usize, word: &str) -> String {
    format!("{n} {word}{}", if n == 1 { "" } else { "s" })
}

fn header(files: &[String], parts: &[&Part]) -> String {
    let listed = |all: Vec<String>, limit: usize| {
        let more = all.len().saturating_sub(limit);
        let shown = all.into_iter().take(limit).collect::<Vec<_>>().join(", ");
        if more == 0 { shown } else { format!("{shown} and {more} more") }
    };
    let subject = match files {
        [one] => format!("This file ({one}) is"),
        _ => format!("These files ({}) are", listed(files.to_vec(), NAMED_PATHS)),
    };
    let components = match parts {
        [one] => format!("\"{}\": {}.", one.component, count(one.rules.len(), "rule")),
        _ => format!("{}.", listed(parts.iter().map(|part| format!("\"{}\" ({})", part.component, count(part.rules.len(), "rule"))).collect(), NAMED_PARTS)),
    };
    let header = format!("{subject} part of {components}");
    if header.len() <= HEADER_LIMIT { header } else { format!("What you changed is part of {}.", count(parts.len(), "component")) }
}

/// A heading and the lines that fit whole in `limit` bytes, then how many are left out.
fn section(heading: &str, lines: &[String], noun: &str, limit: usize) -> String {
    if lines.is_empty() {
        return String::new();
    }
    let left = |n: usize| format!("\n- … and {}", count(n, &format!("more {noun}")));
    let mut text = format!("\n{heading}");
    let spare = left(lines.len()).len();
    let mut omitted = 0;
    for (index, line) in lines.iter().enumerate() {
        let reserve = if index + 1 == lines.len() && omitted == 0 { 0 } else { spare };
        if text.len() + line.len() + 1 + reserve <= limit {
            text.push('\n');
            text.push_str(line);
        } else {
            omitted += 1;
        }
    }
    if omitted > 0 {
        text.push_str(&left(omitted));
    }
    text
}

/// The notice of `parts`, which the change of `files` touches.
pub(super) fn notice(files: &[String], parts: &[&Part], reopens: &BTreeMap<(String, String), String>) -> String {
    let header = header(files, parts);
    let mut methods: BTreeMap<&str, usize> = BTreeMap::new();
    for method in reopens.values() {
        *methods.entry(method).or_default() += 1;
    }
    let checks = if reopens.is_empty() {
        "A change re-opens no check.".to_owned()
    } else {
        let by: Vec<String> = methods.iter().rev().map(|(method, n)| format!("{n} {method}")).collect();
        format!("A change re-opens {}: {}.", count(reopens.len(), "check"), by.join(", "))
    };
    let footer = format!("\n{checks} For the detail call spec_rules with the file or a rule.");
    let mut decisions: Vec<&(String, String)> = Vec::new();
    for decision in parts.iter().flat_map(|part| &part.decisions) {
        if !decisions.iter().any(|known| known.0 == decision.0) {
            decisions.push(decision);
        }
    }
    let decisions: Vec<String> = decisions.into_iter().map(|(_, title)| format!("- {title}")).collect();
    let decisions = section("Rests on:", &decisions, "decision", DECISIONS_LIMIT);
    let several = parts.len() > 1;
    let lines: Vec<String> = [true, false].into_iter().flat_map(|named| parts.iter().flat_map(move |part| {
        part.rules.iter().filter(move |rule| rule.named == named).map(move |rule| {
            let of = if several { format!("{}: ", part.component) } else { String::new() };
            let mark = if named { " (named by the file)" } else { "" };
            format!("- {of}{}{mark}", rule.title)
        })
    })).collect();
    let rules = section("Rules:", &lines, "rule", LIMIT.saturating_sub(header.len() + decisions.len() + footer.len()));
    format!("{header}{rules}{decisions}{footer}")
}
