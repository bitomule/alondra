// implements: spec-cli
//! The spec commands on a project whose specs the Probata library reads (`engine = 'probata'`).

use std::collections::BTreeSet;
use std::io::Write;
use std::path::Path;

use alondra_spec_engine::Settings;
use anyhow::Result;
use probata::api::Validation;
use probata::verify::JudgeArgs;
use serde_json::{Value, json};

use crate::{changed_files, CLEAN, LedgerJudgment, PENDING, RecordJudge, RecordKind, RecordVerdict, SETTINGS_PATH, SpecCmd, UNREADABLE};

/// The release of Probata this build links, as `Cargo.lock` pins it.
pub const PROBATA_VERSION: &str = "0.8.3";
const NOT_AVAILABLE: &str = "not_available_for_engine";

pub(crate) fn run(root: &Path, settings: &Settings, command: SpecCmd, json: bool, out: &mut dyn Write) -> Result<i32> {
    let refused = |name: &str| (name.to_owned(), json);
    let (name, json) = match command {
        SpecCmd::Validate { junit: None, base, .. } => return validate(root, settings, base.as_deref(), json, out),
        SpecCmd::Run { component, suite: None, commit, .. } => return run_pending(root, settings, component.as_deref(), commit, out),
        SpecCmd::Record { evidence, .. } if !evidence.is_empty() => {
            writeln!(out, "evidence_from_the_rule: Probata takes the evidence of a judgment from the rule's `Evidence:` patterns; record it without --evidence")?;
            return Ok(UNREADABLE);
        }
        SpecCmd::Record { subject, kind, verdict, reasoning, nearest_wrong, method, by, model, .. } => {
            let kind = match kind {
                RecordKind::Adequate => "adequate",
                RecordKind::Composition => "composition",
                RecordKind::Judged => "judgment",
                RecordKind::Reference => return not_available("record --kind reference", json, out),
            };
            return Ok(record(root, settings, Judgment { subject, kind, verdict, reasoning, nearest_wrong, method, by, model }, out)?.0);
        }
        SpecCmd::Validate { .. } => refused("validate --junit"),
        SpecCmd::Run { .. } => refused("run --suite"),
        SpecCmd::Lint { .. } => refused("lint"),
        SpecCmd::Replay { .. } => refused("replay"),
        SpecCmd::Packet { .. } => refused("packet"),
        SpecCmd::List => refused("list"),
        SpecCmd::Migrate { .. } => refused("migrate"),
        SpecCmd::MergeLedger { .. } => refused("merge-ledger"),
        SpecCmd::RegisterMergeDriver { .. } => refused("register-merge-driver"),
    };
    not_available(&name, json, out)
}

/// Writes an agent's judgment from the fields Alondra lists it with. Probata takes the evidence
/// from the rule, and wants the method of `component/rule [method]` apart. False when no entry
/// was written, with why in `out`.
pub(crate) fn record_agent(root: &Path, settings: &Settings, judgment: &LedgerJudgment, out: &mut dyn Write) -> Result<bool> {
    let LedgerJudgment { subject, kind, verdict, reasoning, nearest_wrong, .. } = judgment;
    let (subject, method) = match subject.split_once(" [") {
        Some((rule, method)) => (rule, Some(method.trim_end_matches(']').to_owned())),
        None => (subject.as_str(), None),
    };
    let (kind, by) = match kind {
        RecordKind::Adequate => ("adequate", None),
        RecordKind::Composition => ("composition", None),
        RecordKind::Judged => ("judgment", Some(RecordJudge::Agent)),
        RecordKind::Reference => {
            not_available("record --kind reference", false, out)?;
            return Ok(false);
        }
    };
    let judgment = Judgment { subject: subject.to_owned(), kind, verdict: *verdict, reasoning: reasoning.clone(), nearest_wrong: nearest_wrong.clone(), method, by, model: None };
    Ok(record(root, settings, judgment, out)?.1)
}

pub(crate) fn not_available(name: &str, json: bool, out: &mut dyn Write) -> Result<i32> {
    let message = format!("`{name}` belongs to Alondra's own spec engine; the specs of this project are read by probata");
    unreadable(json, vec![problem(NOT_AVAILABLE, SETTINGS_PATH, 0, &message)], out)
}

fn workspace(root: &Path, settings: &Settings) -> Result<probata::Workspace, Vec<Value>> {
    let specs = root.join(&settings.specs.dir);
    let workspace = probata::read(&probata::Source::Folder, &[specs], root)
        .map_err(|error| vec![problem("unreadable_specs", &settings.specs.dir, 0, &error)])?;
    let errors: Vec<Value> = workspace.errors().map(|found| problem(found.code, &relative(root, &found.file), found.pos.line as usize, &found.message)).collect();
    if !errors.is_empty() {
        return Err(errors);
    }
    let silenced = exempt_marks(root, &workspace).map_err(|error| vec![problem("unreadable_specs", ".", 0, &error)])?;
    match silenced.is_empty() {
        true => Ok(workspace),
        false => Err(silenced),
    }
}

/// Probata reads no mark in an exempt file, for any component, so what such a mark names loses the
/// file without a word.
fn exempt_marks(root: &Path, workspace: &probata::Workspace) -> Result<Vec<Value>, String> {
    let components = &workspace.model.components;
    if components.values().all(|component| component.exempt.is_empty()) {
        return Ok(vec![]);
    }
    let mut problems = vec![];
    for file in changed_files::in_checkout(root)? {
        let exempting: Vec<_> = components.values().filter(|component| component.exempt.iter().any(|exempt| probata::coverage::path_matches(&exempt.path, &file))).collect();
        if exempting.is_empty() {
            continue;
        }
        let named: BTreeSet<String> = changed_files::marks(&file, std::fs::read(root.join(&file)).ok()).into_iter().map(|(name, _)| name).collect();
        if named.is_empty() {
            continue;
        }
        let named = Vec::from_iter(named).join(", ");
        problems.extend(exempting.iter().map(|component| {
            let message = format!("{file} is exempt in the component `{}`, so its marks count for no component: {named}. Take it out of `exempt` or remove the mark", component.id);
            problem("exempt_mark", &file, 0, &message)
        }));
    }
    Ok(problems)
}

/// Brings the remote's copy of the ledger before it is read, as every other reader of it does, so a
/// clone that never fetched it does not list as missing what the remote holds. A remote that cannot
/// be read costs one line on the error output and never the command; `PROBATA_OFFLINE=1` makes no call.
fn bring_remote_ledger(root: &Path) {
    match probata::ledger::store::open(root).and_then(|store| store.fetch()) {
        Ok(notes) => notes.iter().for_each(|note| eprintln!("{note}")),
        Err(error) => eprintln!("could not read the ledger of the remote: {error}"),
    }
}

fn validate(root: &Path, settings: &Settings, base: Option<&str>, json: bool, out: &mut dyn Write) -> Result<i32> {
    bring_remote_ledger(root);
    let from = match changed_files::compared_with(root, base) {
        Ok(from) => from,
        Err(why) => return unreadable(json, vec![problem("unreadable_base", ".", 0, &why)], out),
    };
    let listed = workspace(root, settings).and_then(|workspace| {
        let read = || -> Result<_, String> {
            let items = workspace.validate(root, Validation::List)?.items;
            let uncovered = from.as_deref().map_or_else(|| Ok(vec![]), |from| uncovered(root, &workspace, settings, from))?;
            Ok((items, uncovered))
        };
        read().map_err(|error| vec![problem("unreadable_specs", ".", 0, &error)])
    });
    let (items, uncovered) = match listed {
        Ok(listed) => listed,
        Err(problems) => return unreadable(json, problems, out),
    };
    let clean = items.is_empty() && uncovered.is_empty();
    let status = if clean { "clean" } else { "pending" };
    match json {
        true => {
            let mut listed = items.iter().map(serde_json::to_value).collect::<Result<Vec<_>, _>>()?;
            listed.extend(uncovered.iter().map(|path| json!({ "kind": "file", "subject": path, "state": "uncovered" })));
            writeln!(out, "{}", serde_json::to_string_pretty(&json!({ "engine": engine(), "status": status, "base": from, "items": listed }))?)?
        }
        false => {
            for item in &items {
                let method = item.method.as_deref().map(|method| format!(" [{method}]")).unwrap_or_default();
                writeln!(out, "{:<9}  {:<9}  {}{method}", item.state, item.kind, item.subject)?;
            }
            for path in &uncovered {
                writeln!(out, "{:<9}  {:<9}  {path}", "uncovered", "file")?;
            }
            if !uncovered.is_empty() {
                writeln!(out, "Every changed file needs a spec: name in each one what it implements with `implements: <component>` or what it tests with `spec: <component>/<rule> [<method>]`")?;
            }
            if from.is_none() {
                writeln!(out, "Changed files were not compared with any base: this checkout has no default branch of origin and no --base")?;
            }
            if clean {
                writeln!(out, "clean: nothing left to validate")?;
            }
        }
    }
    Ok(if clean { CLEAN } else { PENDING })
}

fn uncovered(root: &Path, workspace: &probata::Workspace, settings: &Settings, from: &str) -> Result<Vec<String>, String> {
    let read = || Ok(workspace.checks(root)?.iter().flat_map(changed_files::files_of).map(str::to_owned).collect::<BTreeSet<_>>());
    changed_files::uncovered(root, workspace, settings, &changed_files::since(root, from)?, read)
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
    for folder in &verified.retired {
        writeln!(out, "Removed {folder}: Probata no longer records adequacy")?;
    }
    if commit {
        writeln!(out, "Nothing to commit: Probata keeps the ledger of a git project in {}, outside every branch", probata::ledger::store::REF)?;
    }
    Ok(if verified.runs.iter().all(|run| run.passed) { CLEAN } else { PENDING })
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
    model: Option<String>,
}

/// The exit code of recording `judgment`, and whether the ledger got an entry.
fn record(root: &Path, settings: &Settings, judgment: Judgment, out: &mut dyn Write) -> Result<(i32, bool)> {
    let workspace = match workspace(root, settings) {
        Ok(workspace) => workspace,
        Err(problems) => return Ok((unreadable(false, problems, out)?, false)),
    };
    let Judgment { subject, kind, verdict, reasoning, nearest_wrong, method, by, model } = judgment;
    let Some(reasoning) = reasoning else {
        writeln!(out, "A judgment on a probata project needs its reasoning (--reasoning)")?;
        return Ok((UNREADABLE, false));
    };
    let verdict = match verdict {
        RecordVerdict::Met => "met",
        RecordVerdict::Unmet => "unmet",
    };
    let by = by.map(|by| match by {
        RecordJudge::Agent => "agent".to_owned(),
        RecordJudge::Person => "person".to_owned(),
    });
    let args = JudgeArgs { reference: subject, kind: kind.to_owned(), verdict: verdict.to_owned(), reasoning, nearest_wrong, method, by, model, ..Default::default() };
    match workspace.judge(root, &args) {
        Ok(judged) => match judged.recorded {
            Some(entry) => {
                writeln!(out, "Recorded {entry}")?;
                Ok((CLEAN, true))
            }
            None => {
                writeln!(out, "{} {}: checked now and not recorded; nothing waits for this judgment", judged.reference, judged.verdict)?;
                Ok((if judged.verdict == "met" { CLEAN } else { PENDING }, false))
            }
        },
        Err(error) => {
            writeln!(out, "{error}")?;
            Ok((UNREADABLE, false))
        }
    }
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
