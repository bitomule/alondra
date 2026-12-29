// implements: spec-cli
//! `alondra spec migrate --back <commit>`: the specs of a migrated tree back in the form of
//! Alondra's own engine. A file the migration wrote and nobody changed since gets the bytes it
//! had before the migration; what changed or appeared after the migration is converted back
//! (method tags out, judged tags back, marks in the old form, ADRs back among the decisions) and
//! reported, since the rules the migration split or reworded cannot be told apart from new ones.

use std::collections::{BTreeMap, BTreeSet};

use alondra_spec_engine::Files;
use serde_json::{Value, json};

use crate::migrate::{ALL_TESTS, Block, VIDEO, CAPTURE, Migration, PROBATA_TOML, AGENT, SURFACE_BOUNDARY, SURFACE_OPERATION, BAZEL, blocks, tag_id};

const METHODS: [&str; 5] = [BAZEL, ALL_TESTS, AGENT, CAPTURE, VIDEO];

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
    let renamed: BTreeMap<String, String> = forward
        .report
        .decisions
        .iter()
        .filter_map(|entry| Some((entry["renamed"].as_str()?.to_owned(), entry["id"].as_str()?.to_owned())))
        .collect();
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
            Some(current) if path.ends_with(".feature") => {
                let (Ok(now_text), Ok(forward_text)) = (std::str::from_utf8(&current), std::str::from_utf8(written)) else { continue };
                let before_text = before.read(path).map(|bytes| String::from_utf8_lossy(&bytes).into_owned()).unwrap_or_default();
                let (restored, kept) = feature_restore(&before_text, forward_text, now_text);
                out.writes.insert(path.clone(), restored.into_bytes());
                if !kept.is_empty() {
                    out.converted.push(json!({ "path": path, "why": "changed since the migration: what changed after it is converted, a rule it split and someone changed stays split", "rules": kept }));
                }
            }
            Some(current) => convert(path, &current, before, specs_dir, decisions_dir, today, &renamed, &mut out, "changed since the migration"),
            None => out.converted.push(json!({ "path": path, "why": "removed since the migration: left as it is" })),
        }
    }
    for path in &forward.removes {
        if !now_paths.contains(path)
            && !out.writes.contains_key(path)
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
        convert(path, &current, before, specs_dir, decisions_dir, today, &renamed, &mut out, "written after the migration");
    }
    if !renamed.is_empty() {
        for (path, bytes) in out.writes.iter_mut() {
            if path.ends_with(".feature")
                && let Ok(text) = std::str::from_utf8(bytes)
            {
                *bytes = decisions_renamed_back(text, &renamed).into_bytes();
            }
        }
    }
    out
}

fn decisions_renamed_back(text: &str, renamed: &BTreeMap<String, String>) -> String {
    let mut out: String = text
        .lines()
        .map(|line| {
            line.split(' ')
                .map(|word| match word.strip_prefix("@decision:").and_then(|name| renamed.get(name)) {
                    Some(id) => format!("@decision:{id}"),
                    None => word.to_owned(),
                })
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect::<Vec<_>>()
        .join("\n");
    if text.ends_with('\n') {
        out.push('\n');
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn convert(path: &str, bytes: &[u8], before: &dyn Files, specs_dir: &str, decisions_dir: &str, today: &str, renamed: &BTreeMap<String, String>, out: &mut Back, why: &str) {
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
        let name = path.rsplit('/').next().unwrap_or(path).trim_end_matches(".md");
        let id = renamed.get(name).map(String::as_str).unwrap_or(name);
        let target = format!("{decisions_dir}/{id}.md");
        let decision = match before.read(&target) {
            Some(original) => with_body(&String::from_utf8_lossy(&original), text).into_bytes(),
            None => decision_back(id, text, today).into_bytes(),
        };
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
        let mut only_numbered = false;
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
                only_numbered = numbered;
                while words.peek().is_some_and(|next| next.starts_with('[')) {
                    let method = words.next().unwrap_or_default();
                    if method.ends_with(']') {
                        continue;
                    }
                    for more in words.by_ref() {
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
            if !only_numbered {
                out.push_str(line);
            }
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
                AGENT => kept.push("@judged".to_owned()),
                CAPTURE | VIDEO => {
                    kept.push(format!("@judged:{}", if name == CAPTURE { "capture" } else { "video" }));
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

fn block_text(block: &Block<'_>) -> String {
    let mut text: String = block.tags.concat();
    text.push_str(block.head.unwrap_or(""));
    text.push_str(&block.body.concat());
    text
}

/// Each scenario of the migrated feature `now` that is as the migration wrote it gets its text
/// from before the migration; the rest is converted. Returns the text and the rules converted.
pub(crate) fn feature_restore(before: &str, forward: &str, now: &str) -> (String, Vec<String>) {
    let before_blocks = blocks(before);
    let before_ids: BTreeSet<String> = before_blocks.iter().filter_map(|block| tag_id(&block.tags)).collect();
    let base = |block: &Block<'_>, position: usize| -> String {
        match tag_id(&block.tags) {
            Some(id) if before_ids.contains(&id) => id,
            Some(id) => id.rsplit_once('-').filter(|(_, n)| n.parse::<u32>().is_ok()).map(|(base, _)| base.to_owned()).unwrap_or(id),
            None => format!("#{position}"),
        }
    };
    let grouped = |text: &str| -> Vec<(String, String)> {
        let mut groups: Vec<(String, String)> = vec![];
        for (position, block) in blocks(text).iter().enumerate() {
            let key = base(block, position);
            match groups.last_mut() {
                Some((last, body)) if *last == key && !key.starts_with('#') => body.push_str(&block_text(block)),
                _ => groups.push((key, block_text(block))),
            }
        }
        groups
    };
    let before_groups = grouped(before);
    let originals: BTreeMap<String, String> = before_groups.iter().cloned().collect();
    let migrated: BTreeMap<String, String> = grouped(forward).into_iter().collect();
    let now_groups = grouped(now);
    let present: BTreeSet<&String> = now_groups.iter().map(|(key, _)| key).collect();
    let mut emitted: Vec<String> = vec![];
    let mut kept = vec![];
    for (key, text) in &now_groups {
        let restored = match (migrated.get(key), originals.get(key)) {
            (Some(written), Some(original)) if written.trim_end() == text.trim_end() => original.clone(),
            _ => {
                if !key.starts_with('#') {
                    kept.push(key.clone());
                }
                feature_back(text)
            }
        };
        emitted.push(restored);
        let follows = before_groups.iter().position(|(original, _)| original == key).map(|at| &before_groups[at + 1..]).unwrap_or(&[]);
        for (_, original) in follows.iter().take_while(|(removed, _)| !migrated.contains_key(removed) && !present.contains(removed)) {
            emitted.push(original.clone());
        }
    }
    let out = emitted.iter().map(|text| text.trim_end()).filter(|text| !text.is_empty()).collect::<Vec<_>>().join("\n\n") + "\n";
    (out, kept)
}

fn split_header(text: &str) -> (&str, &str) {
    for fence in ["+++", "---"] {
        if let Some((header, body)) = text.strip_prefix(&format!("{fence}\n")).and_then(|rest| rest.split_once(&format!("\n{fence}\n"))) {
            return (header, body);
        }
    }
    ("", text)
}

/// The decision as it was before the migration, with the text its ADR has now.
fn with_body(original: &str, adr: &str) -> String {
    let (header, _) = split_header(original);
    format!("+++\n{header}\n+++\n\n{}", split_header(adr).1.trim_start_matches('\n'))
}

/// A decision in the form of Alondra's engine, from an ADR written after the migration.
fn decision_back(id: &str, text: &str, today: &str) -> String {
    let (header, body) = split_header(text);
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
