//! The spec commands on a project whose specs the Probata library reads (`engine = 'probata'`).

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

use alondra_spec_engine::Settings;
use anyhow::Result;
use probata::api::Validation;
use probata::verify::JudgeArgs;
use serde_json::{Value, json};

use crate::{CLEAN, PENDING, RecordJudge, RecordKind, RecordVerdict, SETTINGS_PATH, SpecCmd, UNREADABLE, commit_ledger};

/// The release of Probata this build links, as `Cargo.lock` pins it.
pub const PROBATA_VERSION: &str = "0.4.3";
const LEDGER: &str = ".probata/ledger";
const NOT_AVAILABLE: &str = "not_available_for_engine";

pub(crate) fn run(root: &Path, settings: &Settings, command: SpecCmd, json: bool, out: &mut dyn Write) -> Result<i32> {
    let refused = |name: &str| (name.to_owned(), json);
    let (name, json) = match command {
        SpecCmd::Validate { junit: None, .. } => return validate(root, settings, json, out),
        SpecCmd::Run { component, suite: None, commit } => return run_pending(root, settings, component.as_deref(), commit, out),
        SpecCmd::Record { evidence, .. } if !evidence.is_empty() => {
            writeln!(out, "evidence_from_the_rule: Probata takes the evidence of a judgment from the rule's `evidence:` patterns; record it without --evidence")?;
            return Ok(UNREADABLE);
        }
        SpecCmd::Record { subject, kind, verdict, reasoning, nearest_wrong, method, by, .. } => {
            let kind = match kind {
                RecordKind::Adequate => "adequate",
                RecordKind::Composition => "composition",
                RecordKind::Judged => "judgment",
                RecordKind::Reference => return not_available("record --kind reference", json, out),
            };
            return record(root, settings, Judgment { subject, kind, verdict, reasoning, nearest_wrong, method, by }, out);
        }
        SpecCmd::Validate { .. } => refused("validate --junit"),
        SpecCmd::Run { .. } => refused("run --suite"),
        SpecCmd::Lint { .. } => refused("lint"),
        SpecCmd::Replay { .. } => refused("replay"),
        SpecCmd::Packet { .. } => refused("packet"),
        SpecCmd::List => refused("list"),
        SpecCmd::MergeLedger { .. } | SpecCmd::RegisterMergeDriver { .. } => return Ok(CLEAN),
    };
    not_available(&name, json, out)
}

fn not_available(name: &str, json: bool, out: &mut dyn Write) -> Result<i32> {
    let message = format!("`{name}` belongs to Alondra's own spec engine; the specs of this project are read by probata");
    unreadable(json, vec![problem(NOT_AVAILABLE, SETTINGS_PATH, 0, &message)], out)
}

/// The join of two versions of a Probata ledger file, written over ours.
pub(crate) fn merge_ledger(ours: &Path, theirs: &Path, out: &mut dyn Write) -> Result<i32> {
    let read = |path: &Path| std::fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()));
    match read(ours).and_then(|ours_text| read(theirs).and_then(|theirs_text| probata::api::merge_ledger(&ours_text, &theirs_text).map(|joined| (ours_text, joined)))) {
        Ok((ours_text, joined)) => {
            if joined != ours_text {
                std::fs::write(ours, joined)?;
            }
            Ok(CLEAN)
        }
        Err(error) => {
            writeln!(out, "{error}")?;
            Ok(PENDING)
        }
    }
}

fn workspace(root: &Path, settings: &Settings) -> Result<probata::Workspace, Vec<Value>> {
    let specs = root.join(&settings.specs.dir);
    let workspace = probata::read(&probata::Source::Folder, &[specs], root)
        .map_err(|error| vec![problem("unreadable_specs", &settings.specs.dir, 0, &error)])?;
    let errors: Vec<Value> = workspace.errors().map(|found| problem(found.code, &relative(root, &found.file), found.pos.line as usize, &found.message)).collect();
    match errors.is_empty() {
        true => Ok(workspace),
        false => Err(errors),
    }
}

fn validate(root: &Path, settings: &Settings, json: bool, out: &mut dyn Write) -> Result<i32> {
    let items = match workspace(root, settings).and_then(|workspace| workspace.validate(root, Validation::List).map(|validated| validated.items).map_err(|error| vec![problem("unreadable_specs", ".", 0, &error)])) {
        Ok(items) => items,
        Err(problems) => return unreadable(json, problems, out),
    };
    let status = if items.is_empty() { "clean" } else { "pending" };
    match json {
        true => writeln!(out, "{}", serde_json::to_string_pretty(&json!({ "engine": engine(), "status": status, "items": items }))?)?,
        false => {
            for item in &items {
                let method = item.method.as_deref().map(|method| format!(" [{method}]")).unwrap_or_default();
                writeln!(out, "{:<9}  {:<9}  {}{method}", item.state, item.kind, item.subject)?;
            }
            if items.is_empty() {
                writeln!(out, "clean: nothing left to validate")?;
            }
        }
    }
    Ok(if items.is_empty() { CLEAN } else { PENDING })
}

fn run_pending(root: &Path, settings: &Settings, component: Option<&str>, commit: bool, out: &mut dyn Write) -> Result<i32> {
    let workspace = match workspace(root, settings) {
        Ok(workspace) => workspace,
        Err(problems) => return unreadable(false, problems, out),
    };
    if let Some(component) = component.filter(|component| !workspace.model.components.contains_key(*component)) {
        writeln!(out, "No component `{component}` in the specs of this project")?;
        return Ok(UNREADABLE);
    }
    let before = ledger_files(root);
    let verified = match workspace.validate(root, Validation::Run { all: false, component, report: None }) {
        Ok(verified) => verified,
        Err(error) => {
            writeln!(out, "{error}")?;
            return Ok(UNREADABLE);
        }
    };
    for run in &verified.runs {
        writeln!(out, "{} {}  {}", if run.passed { "✓" } else { "✗" }, run.file, run.detail)?;
    }
    let after = ledger_files(root);
    let written: Vec<String> = after.iter().filter(|(path, bytes)| before.get(*path) != Some(bytes)).map(|(path, _)| path.clone()).collect();
    let code = if verified.runs.iter().all(|run| run.passed) { CLEAN } else { PENDING };
    match commit && !written.is_empty() {
        true => match commit_ledger(root, &written, out)? {
            CLEAN => Ok(code),
            failed => Ok(failed),
        },
        false => Ok(code),
    }
}

/// A judgment `alondra spec record` hands to Probata.
struct Judgment {
    subject: String,
    /// Probata's name of the kind: adequate, composition or judgment.
    kind: &'static str,
    verdict: RecordVerdict,
    reasoning: Option<String>,
    nearest_wrong: Option<String>,
    method: Option<String>,
    by: Option<RecordJudge>,
}

fn record(root: &Path, settings: &Settings, judgment: Judgment, out: &mut dyn Write) -> Result<i32> {
    let workspace = match workspace(root, settings) {
        Ok(workspace) => workspace,
        Err(problems) => return unreadable(false, problems, out),
    };
    let Judgment { subject, kind, verdict, reasoning, nearest_wrong, method, by } = judgment;
    let Some(reasoning) = reasoning else {
        writeln!(out, "A judgment on a probata project needs --reasoning")?;
        return Ok(UNREADABLE);
    };
    let verdict = match verdict {
        RecordVerdict::Met => "met",
        RecordVerdict::Unmet => "unmet",
    };
    let by = by.map(|by| match by {
        RecordJudge::Agent => "agent".to_owned(),
        RecordJudge::Person => "person".to_owned(),
    });
    let args = JudgeArgs { reference: subject, kind: kind.to_owned(), verdict: verdict.to_owned(), reasoning, nearest_wrong, method, by };
    match workspace.judge(root, &args) {
        Ok(written) => {
            writeln!(out, "Recorded {}", relative(root, &written.display().to_string()))?;
            Ok(CLEAN)
        }
        Err(error) => {
            writeln!(out, "{error}")?;
            Ok(UNREADABLE)
        }
    }
}

/// Marks the Probata ledger for the merge driver in the repository's `.gitattributes`, once.
pub(crate) fn declare_merge_driver(root: &Path) -> Result<()> {
    let line = format!("{LEDGER}/** merge=alondra-ledger");
    let path = root.join(".gitattributes");
    let held = match std::fs::read_to_string(&path) {
        Ok(held) => held,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(error) => return Err(error.into()),
    };
    if held.lines().any(|held| held.trim() == line) {
        return Ok(());
    }
    let separator = if held.is_empty() || held.ends_with('\n') { "" } else { "\n" };
    std::fs::write(&path, format!("{held}{separator}{line}\n"))?;
    Ok(())
}

/// Every file of the ledger with its bytes, by its path from the root.
fn ledger_files(root: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut files = BTreeMap::new();
    let mut folders: Vec<PathBuf> = vec![root.join(LEDGER)];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
            let path = entry.path();
            match path.is_dir() {
                true => folders.push(path),
                false => {
                    if let (Ok(bytes), Ok(name)) = (std::fs::read(&path), path.strip_prefix(root)) {
                        files.insert(name.display().to_string(), bytes);
                    }
                }
            }
        }
    }
    files
}

fn engine() -> Value {
    json!({ "name": "probata", "version": PROBATA_VERSION })
}

fn problem(code: &str, path: &str, line: usize, message: &str) -> Value {
    json!({ "code": code, "path": path, "line": line, "message": message })
}

fn unreadable(json: bool, problems: Vec<Value>, out: &mut dyn Write) -> Result<i32> {
    match json {
        true => writeln!(out, "{}", serde_json::to_string_pretty(&json!({ "engine": engine(), "status": "unreadable", "problems": problems, "items": [] }))?)?,
        false => {
            for found in &problems {
                writeln!(out, "{}:{}: {}: {}", found["path"].as_str().unwrap_or(""), found["line"], found["code"].as_str().unwrap_or(""), found["message"].as_str().unwrap_or(""))?;
            }
        }
    }
    Ok(UNREADABLE)
}

fn relative(root: &Path, file: &str) -> String {
    let path = Path::new(file);
    let canonical = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    canonical.strip_prefix(&root).map(|path| path.display().to_string()).unwrap_or_else(|_| file.to_owned())
}
