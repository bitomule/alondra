// implements: edit-notice/detail
//! Everything the specs say of one file or one rule, in pages.
use super::{changes, judged, open, specs_folder};
use crate::probata_reading::OpenLedger;
use alondra_engine_ports::edit_notices::{DetailQuery, DetailRefused};
use probata::{context, verify};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::fmt::Write;
use std::path::{Path, PathBuf};

const PAGE: usize = 32 * 1024;

fn refused(code: &'static str, message: impl Into<String>) -> DetailRefused {
    DetailRefused { code, message: message.into() }
}

fn unreadable(error: String) -> DetailRefused {
    refused("specs_unreadable", format!("Probata could not read the specs: {error}"))
}

fn words(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Array(list) => list.iter().map(words).collect::<Vec<_>>().join("; "),
        Value::Object(fields) => fields.iter().filter(|(_, value)| !value.is_null()).map(|(name, value)| format!("{name}: {}", words(value))).collect::<Vec<_>>().join(", "),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

fn write_rule(text: &mut String, rule: &Value) {
    let _ = writeln!(text, "\n## {} — {}", words(&rule["ref"]), words(&rule["title"]));
    let _ = writeln!(text, "State: {}", if rule["state"].is_null() { "unknown".to_owned() } else { words(&rule["state"]) });
    let _ = writeln!(text, "Proven by: {}", words(&rule["type"]));
    if let Some(steps) = rule["properties"].as_object() {
        for (step, value) in steps {
            let _ = writeln!(text, "{step}: {}", words(value));
        }
    }
    for example in rule["examples"].as_array().into_iter().flatten() {
        let _ = writeln!(text, "Example: {}", words(example));
    }
}

/// The whole answer as text: the rules (the ones the file names first), their decisions and the
/// checks a change re-opens.
fn whole(root: &Path, scope: &context::Scope, file: Option<&str>) -> Result<(String, usize), DetailRefused> {
    let folder = specs_folder(root).map_err(unreadable)?.ok_or_else(|| refused("specs_off", "Probata does not read the specs of this project: read its files instead"))?;
    let _ledger = OpenLedger::of(root);
    let workspace = open(root, &folder).map_err(unreadable)?;
    let cx = verify::context(&workspace.model, root).map_err(unreadable)?;
    cx.memoize_hashes();
    let answer = context::context(&workspace.model, root, &workspace.files, &cx, scope).map_err(|error| match scope {
        context::Scope::Rule(reference) => refused("unknown_rule", format!("These specs have no rule {reference}: name it component/rule, as the notice or a file's detail lists them")),
        _ => unreadable(error),
    })?;
    let named = |rule: &Value| {
        let reference = rule["ref"].as_str().unwrap_or_default();
        file.is_some_and(|file| cx.marks.get(file).is_some_and(|marks| marks.contains(reference)) || cx.direct.get(reference).is_some_and(|files| probata::impact::binds(files, file)))
    };
    let components: Vec<&Value> = answer["components"].as_array().into_iter().flatten()
        .filter(|component| component["in_scope_by"].as_array().into_iter().flatten().any(|why| why.as_str() != Some("reopens")))
        .collect();
    let mut rules: Vec<&Value> = components.iter().flat_map(|component| component["rules"].as_array().into_iter().flatten()).filter(|rule| rule["type"] != "children").collect();
    rules.sort_by_key(|rule| !named(rule));
    let mut text = String::new();
    for rule in &rules {
        write_rule(&mut text, rule);
    }
    let mut told: Vec<&str> = Vec::new();
    for reference in rules.iter().flat_map(|rule| rule["rests_on"].as_array().into_iter().flatten()).filter_map(Value::as_str) {
        if !told.contains(&reference) {
            told.push(reference);
            if let Some(decision) = probata::links::find_decision(&workspace.model, reference) {
                let _ = writeln!(text, "\n## Decision {reference} — {}\n{}", decision.title, decision.body);
            }
        }
    }
    let reopens: Vec<&Value> = answer["components"].as_array().into_iter().flatten().flat_map(|component| component["reopens"].as_array().into_iter().flatten()).collect();
    let judged = file.map(|file| judged(&workspace, &cx, file)).unwrap_or_default();
    if !reopens.is_empty() || !judged.is_empty() {
        text.push_str("\n## A change re-opens\n");
        for check in reopens {
            let _ = writeln!(text, "- {} ({})", words(&check["subject"]), words(&check["state"]));
        }
        for (check, _) in judged {
            let _ = writeln!(text, "- {check} (judged)");
        }
    }
    Ok((text, rules.len()))
}

/// The longest start of `text` that ends between characters and fits a page once it is JSON.
fn page(text: &str) -> usize {
    let mut size = 512;
    for (at, character) in text.char_indices() {
        size += match character {
            '"' | '\\' | '\n' | '\r' | '\t' => 2,
            control if control < ' ' => 6,
            other => other.len_utf8(),
        };
        if size > PAGE {
            return at;
        }
    }
    text.len()
}

pub(super) fn answer(own: &Path, worktrees: &[PathBuf], query: &DetailQuery) -> Result<Value, DetailRefused> {
    let (root, file, scope) = match (&query.file, &query.rule) {
        (Some(file), None) => {
            let (root, inside) = changes::checkout_of(&own.join(file))
                .filter(|(root, _)| worktrees.iter().chain([&own.to_path_buf()]).any(|worktree| worktree.canonicalize().is_ok_and(|worktree| worktree == *root)))
                .ok_or_else(|| refused("outside_worktree", "Name a file of a worktree of your task, by its path there"))?;
            let scope = context::Scope::Paths(vec![inside.clone()]);
            (root, Some(inside), scope)
        }
        (None, Some(rule)) => (own.to_path_buf(), None, context::Scope::Rule(rule.clone())),
        _ => return Err(refused("invalid_input", "Send either file or rule")),
    };
    let (text, rules) = whole(&root, &scope, file.as_deref())?;
    if rules == 0 {
        return Ok(json!({"rules": [], "detail": "No spec covers this file."}));
    }
    let digest = format!("{:x?}", Sha256::digest(text.as_bytes())).replace(['[', ']', ',', ' '], "");
    let from = match &query.next {
        None => 0,
        Some(next) => next.split_once(':')
            .filter(|(known, _)| *known == digest)
            .and_then(|(_, at)| at.parse::<usize>().ok())
            .filter(|at| text.is_char_boundary(*at))
            .ok_or_else(|| refused("specs_changed", "The specs changed since that page: ask again from the first page, without next"))?,
    };
    let to = from + page(&text[from..]);
    let mut answer = json!({"detail": &text[from..to]});
    if to < text.len() {
        answer["next"] = json!(format!("{digest}:{to}"));
    }
    Ok(answer)
}
