//! `alondra spec migrate --back <commit>`: the specs of a migrated tree back in the form of
//! Alondra's own engine. A file the migration wrote and nobody changed since gets the bytes it
//! had before the migration; what changed or appeared after the migration is converted back
//! (method tags out, judged tags back, marks in the old form, ADRs back among the decisions) and
//! reported, since the rules the migration split or reworded cannot be told apart from new ones.

use std::collections::{BTreeMap, BTreeSet};

use alondra_spec_engine::Files;
use serde_json::{Value, json};

use crate::migrate::{ALL_TESTS, DEMO, LOOK, Migration, PROBATA_TOML, REVIEW, SURFACE_BOUNDARY, SURFACE_OPERATION, UNIT};

const METHODS: [&str; 5] = [UNIT, ALL_TESTS, REVIEW, LOOK, DEMO];

/// What going back writes and removes, and the files it converted rather than restored.
#[derive(Debug, Default)]
pub(crate) struct Back {
    pub writes: BTreeMap<String, Vec<u8>>,
    pub removes: BTreeSet<String>,
    pub converted: Vec<Value>,
}

/// `before` is the tree the migration started from, `forward` what the migration wrote on it,
/// `now` the tree to take back. `today` dates a decision written after the migration.
pub(crate) fn back(before: &dyn Files, forward: &Migration, now: &dyn Files, specs_dir: &str, decisions_dir: &str, today: &str) -> Back {
    let mut out = Back::default();
    let now_paths: BTreeSet<String> = now.paths().into_iter().collect();
    for (path, written) in &forward.writes {
        match now.read(path) {
            Some(current) if &current == written => match before.read(path) {
                Some(original) => {
                    out.writes.insert(path.clone(), original);
                }
                None => {
                    out.removes.insert(path.clone());
                }
            },
            Some(current) => convert(path, &current, before, specs_dir, decisions_dir, today, &mut out, "changed since the migration"),
            None => out.converted.push(json!({ "path": path, "why": "removed since the migration: left as it is" })),
        }
    }
    for path in &forward.removes {
        if !now_paths.contains(path)
            && let Some(original) = before.read(path)
        {
            out.writes.insert(path.clone(), original);
        }
    }
    for path in &now_paths {
        if forward.writes.contains_key(path) || out.writes.contains_key(path) {
            continue;
        }
        let Some(current) = now.read(path) else { continue };
        if before.read(path).as_ref() == Some(&current) {
            continue;
        }
        convert(path, &current, before, specs_dir, decisions_dir, today, &mut out, "written after the migration");
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn convert(path: &str, bytes: &[u8], before: &dyn Files, specs_dir: &str, decisions_dir: &str, today: &str, out: &mut Back, why: &str) {
    let Ok(text) = std::str::from_utf8(bytes) else { return };
    let in_specs = path.starts_with(&format!("{specs_dir}/"));
    if path == crate::SETTINGS_PATH {
        if let Some(original) = before.read(path) {
            out.writes.insert(path.to_owned(), original);
            out.converted.push(json!({ "path": path, "why": format!("{why}: the settings before the migration are back, merge any later change by hand") }));
        }
        return;
    }
    if in_specs && path.ends_with(".feature") {
        let converted = feature_back(text);
        if converted != text {
            out.writes.insert(path.to_owned(), converted.into_bytes());
        }
        out.converted.push(json!({ "path": path, "why": format!("{why}: a rule it split, or whose last Given it took as the action, stays as it is now") }));
        return;
    }
    if in_specs && path.ends_with(&format!("/{PROBATA_TOML}")) {
        out.removes.insert(path.to_owned());
        return;
    }
    if in_specs && path.ends_with(".toml") {
        let boundary = format!("{}/boundary.toml", path.rsplit_once('/').map(|(folder, _)| folder).unwrap_or(""));
        if let Some(original) = before.read(&boundary) {
            out.writes.insert(boundary.clone(), original);
        }
        if path != boundary {
            out.removes.insert(path.to_owned());
        }
        out.converted.push(json!({ "path": path, "why": format!("{why}: the boundary before the migration is back, merge any later change by hand") }));
        return;
    }
    if in_specs && path.contains("/adr/") && path.ends_with(".md") {
        let id = path.rsplit('/').next().unwrap_or(path).trim_end_matches(".md");
        let target = format!("{decisions_dir}/{id}.md");
        let decision = before.read(&target).unwrap_or_else(|| decision_back(id, text, today).into_bytes());
        out.writes.insert(target, decision);
        out.removes.insert(path.to_owned());
        out.converted.push(json!({ "path": path, "why": format!("{why}: back among the decisions") }));
        return;
    }
    let converted = marks_back(text);
    if converted != text {
        out.writes.insert(path.to_owned(), converted.into_bytes());
        out.converted.push(json!({ "path": path, "why": format!("{why}: marks back in the old form") }));
    }
}

fn is_comment_opener(before: &str) -> bool {
    let before = before.trim_end();
    ["//", "#", "<!--", "--", "/*", "*", ";"].iter().any(|opener| before.ends_with(opener))
}

/// The marks of a file in the old form: `spec: comp.name/id` instead of `spec: comp/name/id [m]`,
/// and no `implements:` line.
pub(crate) fn marks_back(text: &str) -> String {
    let mut out = String::new();
    for line in text.split_inclusive('\n') {
        if let Some(at) = line.find("implements:")
            && is_comment_opener(&line[..at])
            && line[..at].trim_start().len() <= 4
        {
            continue;
        }
        let Some(at) = line.find("spec:").filter(|at| is_comment_opener(&line[..*at])) else {
            out.push_str(line);
            continue;
        };
        let (head, rest) = line.split_at(at + "spec:".len());
        let mut refs = vec![];
        let mut words = rest.split_whitespace().peekable();
        let mut tail = String::new();
        while let Some(word) = words.next() {
            let parts: Vec<&str> = word.split('/').collect();
            if parts.len() == 3 && parts.iter().all(|part| !part.is_empty() && part.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.')) {
                let id = parts[2];
                let numbered = id.rsplit_once('-').is_some_and(|(_, n)| n.parse::<u32>().is_ok_and(|n| n >= 2));
                if !numbered {
                    refs.push(format!("{}.{}/{id}", parts[0], parts[1]));
                }
                while words.peek().is_some_and(|next| next.starts_with('[')) {
                    let method = words.next().unwrap_or_default();
                    if method.ends_with(']') {
                        continue;
                    }
                    while let Some(more) = words.next() {
                        if more.ends_with(']') {
                            break;
                        }
                    }
                }
            } else {
                tail = std::iter::once(word).chain(words).collect::<Vec<_>>().join(" ");
                break;
            }
        }
        if refs.is_empty() {
            out.push_str(line);
            continue;
        }
        let ending = if line.ends_with('\n') { "\n" } else { "" };
        let tail = if tail.is_empty() { String::new() } else { format!(" {tail}") };
        out.push_str(&format!("{head} {}{tail}{ending}", refs.join(" ")));
    }
    out
}

/// A feature in the old form: method tags out, judged, evidence, boundary and mockup tags back
/// from the description lines Probata reads, decisions named without their component.
pub(crate) fn feature_back(text: &str) -> String {
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let mut out = String::new();
    let mut index = 0;
    while index < lines.len() {
        let line = lines[index];
        if !line.trim_start().starts_with('@') {
            out.push_str(&line.replace("[ [", "[[").replace("] ]", "]]"));
            index += 1;
            continue;
        }
        let mut end = index;
        while end < lines.len() && lines[end].trim_start().starts_with('@') {
            end += 1;
        }
        let tags: Vec<&str> = lines[index..end].iter().flat_map(|line| line.split_whitespace()).collect();
        let head = lines.get(end).copied().unwrap_or("");
        let mut description = vec![];
        let mut after = end + 1;
        while after < lines.len() {
            let trimmed = lines[after].trim_start();
            match ["Evidence:", "Criteria:", "Crosses:", "Assets:"].iter().find(|key| trimmed.starts_with(**key)) {
                Some(key) => description.push((*key, trimmed[key.len()..].trim().to_owned())),
                None => break,
            }
            after += 1;
        }
        let evidence = description.iter().find(|(key, _)| *key == "Evidence:").map(|(_, value)| value.clone());
        let mut kept = vec![];
        for tag in &tags {
            let name = tag.trim_start_matches('@');
            match name {
                REVIEW => kept.push("@judged".to_owned()),
                LOOK | DEMO => {
                    kept.push(format!("@judged:{}", if name == LOOK { "capture" } else { "video" }));
                    if let Some(pattern) = &evidence {
                        kept.push(format!("@evidence:{pattern}"));
                    }
                }
                _ if METHODS.contains(&name) => {}
                _ => match name.strip_prefix("decision:") {
                    Some(reference) => kept.push(format!("@decision:{}", reference.rsplit('/').next().unwrap_or(reference))),
                    None => kept.push((*tag).to_owned()),
                },
            }
        }
        for (key, value) in &description {
            match *key {
                "Crosses:" if value == &format!("{SURFACE_BOUNDARY}/{SURFACE_OPERATION}") => kept.push("@boundary:surface".to_owned()),
                "Assets:" => kept.push(format!("@mockup:{}", value.rsplit('/').next().unwrap_or(value))),
                _ => {}
            }
        }
        let indent = &lines[index][..lines[index].len() - lines[index].trim_start().len()];
        let is_feature = head.trim_start().starts_with("Feature:");
        match is_feature {
            true => {
                for tag in &kept {
                    out.push_str(&format!("{indent}{tag}\n"));
                }
            }
            false if !kept.is_empty() => out.push_str(&format!("{indent}{}\n", kept.join(" "))),
            false => {}
        }
        out.push_str(head);
        index = if is_feature { end + 1 } else { after };
    }
    out
}

/// A decision in the form of Alondra's engine, from an ADR written after the migration.
fn decision_back(id: &str, text: &str, today: &str) -> String {
    let (header, body) = match text.strip_prefix("+++\n").and_then(|rest| rest.split_once("\n+++\n")) {
        Some((header, body)) => (header, body),
        None => match text.strip_prefix("---\n").and_then(|rest| rest.split_once("\n---\n")) {
            Some((header, body)) => (header, body),
            None => ("", text),
        },
    };
    let field = |name: &str| {
        header.lines().find_map(|line| {
            let (key, value) = line.split_once(['=', ':'])?;
            (key.trim() == name).then(|| value.trim().trim_matches('"').to_owned())
        })
    };
    let title = field("title").unwrap_or_else(|| id.to_owned());
    let supersedes = field("supersedes").map(|reference| format!("[\"{}\"]", reference.rsplit('/').next().unwrap_or(&reference))).unwrap_or_else(|| "[]".to_owned());
    format!(
        "+++\nid = \"{id}\"\ntitle = {}\nstatus = \"accepted\"\ndate = \"{today}\"\nsupersedes = {supersedes}\nsuperseded_by = \"\"\n+++\n\n{}",
        serde_json::to_string(&title).expect("a string serialises"),
        body.trim_start_matches('\n')
    )
}

#[cfg(test)]
#[path = "back_tests.rs"]
mod tests;
