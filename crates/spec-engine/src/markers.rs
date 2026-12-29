// implements: spec-engine-links
use std::collections::BTreeMap;

use crate::fingerprint;
use crate::ident::split_subject;
use crate::problem::problem;
use crate::{Code, Marker, Problem};

const MARKER_TOKEN: &str = "spec:";
const SEARCH_LINES: usize = 8;

enum Found<'a> {
    Valid(&'a str),
    Invalid,
}

/// What follows a comment opener on a line, when the line is a comment.
fn comment(line: &str) -> Option<&str> {
    let rest = line.trim_start();
    rest.strip_prefix("///").or_else(|| rest.strip_prefix("//")).or_else(|| rest.strip_prefix('#'))
}

fn marker(line: &str) -> Option<Found<'_>> {
    let mut words = comment(line)?.split_whitespace();
    if words.next() != Some(MARKER_TOKEN) {
        return None;
    }
    let (Some(scenario), None) = (words.next(), words.next()) else {
        return Some(Found::Invalid);
    };
    Some(if split_subject(scenario).is_some() { Found::Valid(scenario) } else { Found::Invalid })
}

/// The markers of a file, its problems, and the hash of the text of the test under each marker
/// that names one, by the line of the marker.
pub(crate) struct Read {
    pub(crate) markers: Vec<Marker>,
    pub(crate) problems: Vec<Problem>,
    pub(crate) tests: BTreeMap<usize, String>,
}

pub(crate) fn read(path: &str, source: &str) -> Read {
    let lines: Vec<&str> = source.lines().collect();
    let mut markers = Vec::new();
    let mut problems = Vec::new();
    let mut tests = BTreeMap::new();
    let mut index = 0;
    while index < lines.len() {
        if marker(lines[index]).is_none() {
            index += 1;
            continue;
        }
        let start = index;
        while index < lines.len() && marker(lines[index]).is_some() {
            index += 1;
        }
        let declaration = lines[index..]
            .iter()
            .take(SEARCH_LINES)
            .enumerate()
            .find_map(|(offset, line)| declared_test(line).map(|name| (index + offset, name)));
        let test = declaration.as_ref().map(|(_, name)| name.clone());
        let text = declaration.map(|(at, _)| fingerprint::of_bytes(test_text(&lines, index, at).as_bytes()));
        for (offset, line) in lines[start..index].iter().enumerate() {
            match marker(line) {
                Some(Found::Valid(scenario)) => {
                    if let Some(text) = &text {
                        tests.insert(start + offset + 1, text.clone());
                    }
                    markers.push(Marker {
                        path: path.to_string(),
                        line: start + offset + 1,
                        scenario: scenario.to_string(),
                        test: test.clone(),
                    })
                }
                _ => problems.push(problem(
                    Code::InvalidMarker,
                    path,
                    start + offset + 1,
                    "a marker names one scenario as <spec>/<scenario>",
                )),
            }
        }
    }
    Read { markers, problems, tests }
}

fn indentation(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

/// The lines of a test: from the first line under its markers, through its declaration, to the
/// last line indented deeper than the declaration and the line that closes it at its own depth.
/// A line at the declaration's depth that closes a bracket and opens another (`) {`, `):`) carries
/// on, so a signature over several lines is one test.
fn test_text(lines: &[&str], from: usize, declaration: usize) -> String {
    let depth = indentation(lines[declaration]);
    let mut end = declaration + 1;
    while end < lines.len() {
        let line = lines[end];
        let trimmed = line.trim();
        if trimmed.is_empty() || indentation(line) > depth {
            end += 1;
            continue;
        }
        if indentation(line) == depth && trimmed.starts_with(['}', ')', ']']) {
            end += 1;
            if trimmed.ends_with(['{', '(', '[', ':']) {
                continue;
            }
        }
        break;
    }
    let mut text = lines[from..end].to_vec();
    while text.last().is_some_and(|line| line.trim().is_empty()) {
        text.pop();
    }
    text.join("\n")
}

fn is_name_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '$'
}

/// The name of the test a line declares: `fn`, `func` or `def` followed by a name and `(`, or the
/// first quoted text of a `test(` or `it(` call.
fn declared_test(line: &str) -> Option<String> {
    let words: Vec<&str> = line.split_whitespace().collect();
    for pair in words.windows(2) {
        if matches!(pair[0], "fn" | "func" | "def") {
            let name: String = pair[1].chars().take_while(|c| is_name_char(*c)).collect();
            let after = pair[1][name.len()..].chars().next();
            if !name.is_empty() && matches!(after, Some('(' | '<')) {
                return Some(name);
            }
        }
    }
    call_name(line, "test(").or_else(|| call_name(line, "it("))
}

fn call_name(line: &str, call: &str) -> Option<String> {
    let mut from = 0;
    while let Some(offset) = line[from..].find(call) {
        let start = from + offset;
        let preceded = line[..start].chars().next_back();
        from = start + call.len();
        if preceded.is_some_and(|c| is_name_char(c) || c == '.') {
            continue;
        }
        let rest = line[from..].trim_start();
        let quote = rest.chars().next().filter(|c| matches!(c, '\'' | '\u{22}'))?;
        let quoted = &rest[quote.len_utf8()..];
        let end = quoted.find(quote)?;
        return Some(quoted[..end].to_string());
    }
    None
}
