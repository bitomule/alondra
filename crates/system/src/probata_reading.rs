// implements: spec-reading
//! What the Probata library reads of a commit in the worktree the task has. Probata validates a
//! folder, so the worktree has to be at that commit with nothing left to commit, before and after.
use crate::git_run::{failure, run_git};
use crate::spec_worktree::{Commit, GitSpecWorktrees};
use alondra_domain_model::specs::{self, engine, Files, SpecContent, SpecFiles};
use alondra_domain_model::{ProbataFile, ProbataImpact, ReopenedCheck, ReopenedJudgment};
use alondra_engine_ports::probata_reading::{ProbataChanges, ProbataCheck, ProbataKind, ProbataMapAsk, ProbataMapRead, ProbataOver, ProbataProblem, ProbataReading, ProbataRule, ProbataState, ProbataUnread};
use alondra_engine_ports::spec_worktrees::{PersonJudgment, SpecWorktrees};
use alondra_spec_cli::changed_files::{files_of, marks, uncovered};
use alondra_domain_model::specs::{KeptSpec, RestComponent};
use probata::{ledger, model::Model, rules, verify, Source, Workspace};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The diagnostic of a proposed file Probata would never read.
const NOT_A_SPEC: &str = "W114";
/// Probata's ledger on the remote.
const LEDGER: &str = "refs/probata/ledger";
/// How long each call to the remote may take: the reading runs inside the loop that watches GitHub.
const LEDGER_FETCH_LIMIT: Duration = Duration::from_secs(30);

pub(crate) fn read(root: &Path, commit: &str, base: Option<&str>) -> Result<ProbataReading, ProbataUnread> {
    read_then(root, commit, base, &|| {})
}

/// Reads `commit`, calling `listed` once its checks are listed and before the worktree is looked
/// at again.
pub(crate) fn read_then(root: &Path, commit: &str, base: Option<&str>, listed: &dyn Fn()) -> Result<ProbataReading, ProbataUnread> {
    let asked = std::thread::spawn({
        let root = root.to_path_buf();
        move || ask_remote(&root, LEDGER_FETCH_LIMIT)
    });
    at_commit(root, commit)?;
    let _ledger = OpenLedger::of(root);
    let held = ledger_state(root);
    let mut reading = read_with(root, commit, base, held.clone(), listed)?;
    let ledger_unread = asked.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic))
        .and_then(|asked| bring(root, asked, LEDGER_FETCH_LIMIT)).err();
    let now = ledger_state(root);
    if now != held {
        reading = read_with(root, commit, base, now, listed)?;
    }
    Ok(ProbataReading { ledger_unread, ..reading })
}

pub(crate) fn judge_person(root: &Path, judgment: &PersonJudgment) -> Result<(), String> {
    let _ledger = OpenLedger::of(root);
    let fetched = ledger::fetch(root);
    let settings_text = std::fs::read(root.join(specs::SETTINGS_PATH)).map_err(|error| format!("{} cannot be read: {error}", specs::SETTINGS_PATH))?;
    let settings = engine::read_settings(Some(&settings_text)).map_err(|_| format!("{} cannot be read", specs::SETTINGS_PATH))?;
    let workspace = probata::read(&Source::Folder, &[root.join(&settings.specs.dir)], root)?;
    if let Some(found) = workspace.errors().next() {
        return Err(format!("Probata cannot read the specs of the worktree: {}", found.message));
    }
    let (rule, method) = judgment.subject.split_once(" [").map(|(rule, method)| (rule, method.trim_end_matches(']')))
        .ok_or_else(|| format!("{} names no method", judgment.subject))?;
    let recorded_at = |checks: Vec<verify::Check>| checks.into_iter().find(|check| check.subject == rule && check.method.as_deref() == Some(method));
    let shown = recorded_at(workspace.checks(root)?).and_then(|check| check.fingerprint);
    if shown.as_deref() != Some(judgment.inputs.as_str()) {
        return Err("the files it reads in the worktree are not the ones the card showed".into());
    }
    workspace.judge(root, &verify::JudgeArgs {
        reference: rule.to_owned(),
        kind: "judgment".into(),
        verdict: if judgment.met { "met" } else { "unmet" }.into(),
        reasoning: judgment.reasoning.clone(),
        method: Some(method.to_owned()),
        by: Some("person".into()),
        ..Default::default()
    })?;
    match recorded_at(workspace.checks(root)?).and_then(|check| check.shared) {
        Some(false) => Err(match fetched {
            Err(error) => format!("origin could not be reached: {error}"),
            Ok(_) => "it did not reach origin".into(),
        }),
        _ => Ok(()),
    }
}

/// Reads `commit` with the results of `ledger`, the refs of the clone as they are now.
fn read_with(root: &Path, commit: &str, base: Option<&str>, ledger: Option<String>, listed: &dyn Fn()) -> Result<ProbataReading, ProbataUnread> {
    let compute = || {
        let reading = of_folder(root, commit, base).map_err(ProbataUnread::Failed)?;
        listed();
        Ok(reading)
    };
    let reading = match ledger {
        Some(ledger) => kept(Key { root: root.to_path_buf(), commit: commit.to_owned(), base: base.map(str::to_owned), ledger }, compute, listed)?,
        None => compute()?,
    };
    at_commit(root, commit)?;
    Ok(reading)
}

/// What a reading of a commit rests on besides the commit: the ledger refs of the clone, which
/// hold every result recorded here and brought from the remote.
#[derive(Clone, PartialEq, Eq)]
struct Key {
    root: PathBuf,
    commit: String,
    base: Option<String>,
    ledger: String,
}

type Slot = std::sync::Arc<std::sync::Mutex<Option<ProbataReading>>>;

const KEPT_READINGS: usize = 32;

static READINGS: std::sync::Mutex<std::collections::VecDeque<(Key, Slot)>> = std::sync::Mutex::new(std::collections::VecDeque::new());

fn ledger_state(root: &Path) -> Option<String> {
    let listed = run_git(root, &["for-each-ref", "--format=%(objectname) %(refname)", "refs/probata/"], &[], LEDGER_FETCH_LIMIT).ok()?;
    listed.success.then(|| String::from_utf8_lossy(&listed.stdout).into_owned())
}

/// The reading `key` names, read once: a call that needs a reading another call is making waits
/// for it, also after the caller of that call stopped waiting, and a reading that failed is not
/// kept. The same commit, base and ledger always read the same.
fn kept(key: Key, compute: impl FnOnce() -> Result<ProbataReading, ProbataUnread>, listed: &dyn Fn()) -> Result<ProbataReading, ProbataUnread> {
    if key.base.is_none() && let Some(reading) = against_no_base(&key) {
        listed();
        return Ok(reading);
    }
    let slot = {
        let mut kept = READINGS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let entry = match kept.iter().position(|(held, _)| *held == key) {
            Some(at) => kept.remove(at).expect("found above"),
            None => (key.clone(), Slot::default()),
        };
        let slot = entry.1.clone();
        kept.push_back(entry);
        while kept.len() > KEPT_READINGS {
            kept.pop_front();
        }
        slot
    };
    let mut held = slot.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(reading) = &*held {
        listed();
        return Ok(reading.clone());
    }
    #[cfg(test)]
    computed(&key.root);
    let reading = compute()?;
    *held = Some(reading.clone());
    Ok(reading)
}

/// A reading against no base is the one against any base with no file uncovered, so a delivery
/// that asks for both reads its commit once.
fn against_no_base(key: &Key) -> Option<ProbataReading> {
    let slot = READINGS.lock().unwrap_or_else(std::sync::PoisonError::into_inner).iter().rev()
        .find(|(held, _)| held.base.is_some() && held.root == key.root && held.commit == key.commit && held.ledger == key.ledger)
        .map(|(_, slot)| slot.clone())?;
    let mut reading = slot.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()?;
    reading.uncovered.clear();
    Some(reading)
}

#[cfg(test)]
static COMPUTED: std::sync::Mutex<Vec<PathBuf>> = std::sync::Mutex::new(Vec::new());

/// The folder of each project whose checks were listed, once per listing.
#[cfg(test)]
static LISTED: std::sync::Mutex<Vec<PathBuf>> = std::sync::Mutex::new(Vec::new());

#[cfg(test)]
fn computed(root: &Path) {
    COMPUTED.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(root.to_path_buf());
}

pub(crate) fn at_commit(root: &Path, commit: &str) -> Result<(), ProbataUnread> {
    let head = GitSpecWorktrees.head_commit(root).map_err(ProbataUnread::Failed)?;
    if head != commit {
        return Err(ProbataUnread::NotCheckedOut { head });
    }
    match GitSpecWorktrees.uncommitted(root).map_err(ProbataUnread::Failed)? {
        paths if paths.is_empty() => Ok(()),
        paths => Err(ProbataUnread::NotClean(paths)),
    }
}

/// The ledger the library keeps in memory for a project, read again from git by every reading.
pub(crate) struct OpenLedger<'a>(&'a Path);

impl<'a> OpenLedger<'a> {
    pub(crate) fn of(root: &'a Path) -> Self {
        ledger::store::close(root);
        Self(root)
    }
}

impl Drop for OpenLedger<'_> {
    fn drop(&mut self) {
        ledger::store::close(self.0);
    }
}

pub(crate) fn settings(files: &dyn Files) -> Result<engine::Settings, String> {
    engine::read_settings(files.read(specs::SETTINGS_PATH).as_deref())
        .map_err(|problems| problems.first().map(|problem| problem.message.clone()).unwrap_or_else(|| format!("{} cannot be read", specs::SETTINGS_PATH)))
}

fn of_folder(root: &Path, commit: &str, base: Option<&str>) -> Result<ProbataReading, String> {
    let settings = settings(&Commit::of(root, commit)?)?;
    let folder = [root.join(&settings.specs.dir)];
    let workspace = probata::read(&Source::Folder, &folder, root)?;
    let problems = problems(root, &workspace, false);
    if !problems.is_empty() {
        return Ok(ProbataReading { problems, ..ProbataReading::default() });
    }
    let (listed, changed) = std::thread::scope(|scope| {
        let changed = scope.spawn(|| base.map_or_else(|| Ok(BTreeSet::new()), |base| GitSpecWorktrees.changed(root, base, commit).map(|paths| paths.into_iter().collect::<BTreeSet<String>>())));
        (Listed::of(root, &workspace.model), changed.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic)))
    });
    let (Listed { checks, marks }, changed) = (listed?, changed?);
    let read = || Ok(checks.iter().flat_map(files_of).map(str::to_owned).collect());
    let uncovered = uncovered(root, &workspace, &settings, &changed, read)?;
    Ok(ProbataReading {
        rules: rules_of(root, &workspace, &marks),
        uncovered,
        ledger_unread: None,
        problems,
        checks: checks.iter().map(as_check).collect::<Result<_, _>>()?,
    })
}

/// The checks of a project and the marks of its files, from one look at them.
struct Listed {
    checks: Vec<verify::Check>,
    marks: Marks,
}

/// Each reference a `spec:` mark names, with the file and line of every one.
type Marks = BTreeMap<String, BTreeSet<(String, u32)>>;

impl Listed {
    fn of(root: &Path, model: &Model) -> Result<Self, String> {
        #[cfg(test)]
        LISTED.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(root.to_path_buf());
        let mut context = verify::context_with_ledger(model, root)?;
        context.memoize_hashes();
        let checks = verify::checks(&context)?;
        Ok(Self { checks, marks: std::mem::take(&mut context.mark_lines) })
    }
}

/// What the remote answered of its ledger.
enum Asked {
    /// The clone has no remote to share a ledger with.
    NoRemote,
    /// `remote` holds the ledger at `commit`, or holds none.
    Remote { remote: String, commit: Option<String> },
}

/// Asks the remote where its ledger is, each call to it within `limit`, and moves nothing.
fn ask_remote(root: &Path, limit: Duration) -> Result<Asked, String> {
    let Some(remote) = ledger_remote(root, limit)? else { return Ok(Asked::NoRemote) };
    let unread = |why: String| ledger_unread(&remote, &why);
    let listed = run_git(root, &["ls-remote", "--exit-code", &remote, LEDGER], &[], limit).map_err(unread)?;
    let commit = match listed.code {
        Some(0) => Some(String::from_utf8_lossy(&listed.stdout).split_whitespace().next().unwrap_or_default().to_owned()),
        Some(2) => None,
        _ => return Err(unread(failure("ls-remote", &listed))),
    };
    Ok(Asked::Remote { remote, commit })
}

fn ledger_unread(remote: &str, why: &str) -> String {
    format!("could not read the ledger of {remote}: {why}")
}

/// Brings the ledger the remote answered with to the ref Probata joins with the clone's, as
/// Probata's own fetch would, unless the clone already holds that one.
fn bring(root: &Path, asked: Asked, limit: Duration) -> Result<(), String> {
    let Asked::Remote { remote, commit } = asked else { return Ok(()) };
    let unread = |why: String| ledger_unread(&remote, &why);
    let tracking = format!("refs/probata/remotes/{remote}/ledger");
    let tracked = || -> Result<Option<String>, String> {
        let found = run_git(root, &["rev-parse", "--verify", "--quiet", &tracking], &[], limit)?;
        Ok(found.success.then(|| String::from_utf8_lossy(&found.stdout).trim().to_owned()))
    };
    if tracked().map_err(unread)? == commit {
        return Ok(());
    }
    let spec = format!("+{LEDGER}:{tracking}");
    let (command, args) = match &commit {
        Some(_) => ("fetch", vec!["fetch", "--quiet", "--no-tags", "--no-recurse-submodules", "--no-write-fetch-head", &remote, &spec]),
        None => ("update-ref", vec!["update-ref", "-d", &tracking]),
    };
    let ran = run_git(root, &args, &[], limit).map_err(unread)?;
    // Another reading of the same clone may have moved the ref first.
    if ran.success || tracked().map_err(unread)? == commit {
        return Ok(());
    }
    Err(unread(failure(command, &ran)))
}

/// The remote Probata shares its ledger with: `origin`, else the only remote.
fn ledger_remote(root: &Path, limit: Duration) -> Result<Option<String>, String> {
    let listed = run_git(root, &["remote"], &[], limit)?;
    if !listed.success {
        return Err(failure("remote", &listed));
    }
    let remotes: Vec<String> = String::from_utf8_lossy(&listed.stdout).lines().map(str::to_string).collect();
    Ok(match remotes.as_slice() {
        _ if remotes.iter().any(|remote| remote == "origin") => Some("origin".to_string()),
        [only] => Some(only.clone()),
        _ => None,
    })
}

/// Every error of the specs, and every proposed file Probata would not read when `proposed`.
pub(crate) fn problems(root: &Path, workspace: &Workspace, proposed: bool) -> Vec<ProbataProblem> {
    let unread = unread_files(workspace).filter(|_| proposed);
    workspace.errors().chain(unread)
        .map(|found| ProbataProblem { path: relative(root, &found.file), line: found.pos.line as usize, code: found.code.to_owned(), message: found.message.clone() })
        .collect()
}

/// The proposed files Probata does not read, but for the diagrams: a plan may bring any of them.
// implements: probata-delivery
fn unread_files(workspace: &Workspace) -> impl Iterator<Item = &probata::diag::Diagnostic> {
    workspace.diags.iter().filter(|found| found.code == NOT_A_SPEC && !found.file.ends_with(".mmd"))
}

fn relative(root: &Path, file: &str) -> String {
    Path::new(file).strip_prefix(root).map(|path| path.display().to_string()).unwrap_or_else(|_| file.to_owned())
}

fn named(check: &verify::Check) -> String {
    match &check.method {
        Some(method) => format!("{} [{method}]", check.subject),
        None => check.subject.clone(),
    }
}

fn as_check(check: &verify::Check) -> Result<ProbataCheck, String> {
    let kind = match check.kind {
        "test" => ProbataKind::Test,
        "untested" => ProbataKind::Untested,
        "unrun" => ProbataKind::Unrun,
        "judgment" => ProbataKind::Judgment,
        "composition" => ProbataKind::Composition,
        "manual" => ProbataKind::Manual,
        other => return Err(format!("{} is a check of a kind Alondra does not know: {other}", named(check))),
    };
    let state = match check.state {
        "valid" => ProbataState::Valid,
        "unmet" => ProbataState::Unmet,
        _ => ProbataState::Pending,
    };
    Ok(ProbataCheck {
        subject: named(check),
        rule: check.subject.clone(),
        kind,
        state,
        fingerprint: check.fingerprint.clone(),
        by_person: check.by.as_deref() == Some("person"),
        evidence: check.evidence.clone(),
        shared: check.shared,
    })
}

fn rules_in(model: &Model) -> impl Iterator<Item = (String, &probata::model::Rule)> {
    model.components.values().flat_map(|component| component.rules.iter().map(move |rule| (format!("{}/{}", component.id, rule.id), rule)))
}

/// The texts of a property written as one text or as a list of them.
fn texts(value: &serde_json::Value) -> Vec<String> {
    match value {
        serde_json::Value::String(text) => vec![text.clone()],
        serde_json::Value::Array(items) => items.iter().filter_map(|item| item.as_str().map(str::to_owned)).collect(),
        _ => vec![],
    }
}

fn rules_of(root: &Path, workspace: &Workspace, marks: &Marks) -> Vec<ProbataRule> {
    let tests = |id: &str| marks.get(id).into_iter().flatten().map(|(file, line)| (file.clone(), *line as usize)).collect::<Vec<_>>();
    let scenarios = rules_in(&workspace.model).map(|(id, rule)| {
        let props = rules::props_json(&rule.props);
        let steps = [("given", "Given"), ("when", "When"), ("then", "Then")].into_iter().flat_map(|(key, word)| {
            texts(&props[key]).into_iter().enumerate().map(move |(index, text)| format!("{} {text}", if index == 0 { word } else { "And" }))
        });
        let criteria = texts(&props["criteria"]);
        ProbataRule {
            path: relative(root, &rule.loc.file),
            title: rule.title.clone(),
            steps: steps.chain(texts(&props["examples"])).collect(),
            criteria: (!criteria.is_empty()).then(|| criteria.join("\n")),
            tests: tests(&id),
            id,
        }
    });
    let events = workspace.model.components.values().flat_map(|component| component.machines.iter().map(move |machine| (component, machine))).flat_map(|(component, machine)| {
        let names: BTreeSet<&str> = machine.transitions.iter().map(|transition| transition.event.as_str()).collect();
        names.into_iter().map(move |event| (component, machine, event))
    }).map(|(component, machine, event)| {
        let id = format!("{}/{}/{event}", component.id, machine.id);
        ProbataRule {
            path: relative(root, &machine.loc.file),
            title: format!("{}: {event}", machine.id),
            steps: machine.transitions.iter().filter(|transition| transition.event == event).map(|transition| {
                let guard = transition.guard.as_ref().map(|guard| format!(" ({guard})")).unwrap_or_default();
                format!("{} → {}{guard}", transition.from.join(", "), transition.to)
            }).collect(),
            criteria: None,
            tests: tests(&id),
            id,
        }
    });
    scenarios.chain(events).collect()
}

/// The components of the files `commit` changed since it left `base`: those their marks name,
/// before or after the change; else the one of their specs folder; else those whose checks read
/// them.
// implements: merge-queue/queue
pub(crate) fn changes(root: &Path, commit: &str, base: &str) -> Result<ProbataChanges, ProbataUnread> {
    at_commit(root, commit)?;
    let _ledger = OpenLedger::of(root);
    let found = changes_of(root, commit, base).map_err(ProbataUnread::Failed)?;
    at_commit(root, commit)?;
    Ok(found)
}

fn changes_of(root: &Path, commit: &str, base: &str) -> Result<ProbataChanges, String> {
    let fork = GitSpecWorktrees.merge_base(root, commit, base)?;
    let (before, after) = (Commit::of(root, &fork)?, Commit::of(root, commit)?);
    let settings = settings(&after)?;
    let workspace = probata::read(&Source::Folder, &[root.join(&settings.specs.dir)], root)?;
    if let Some(error) = workspace.errors().next() {
        return Err(format!("the specs cannot be read: {}", error.message));
    }
    let components = &workspace.model.components;
    let mut found = ProbataChanges {
        depends: components.iter().map(|(id, component)| (id.clone(), component.depends.iter().map(|on| on.component.clone()).collect())).collect(),
        ..ProbataChanges::default()
    };
    let specs = format!("{}/", settings.specs.dir.trim_end_matches('/'));
    let component = |reference: &str| reference.split('/').next().unwrap_or(reference).to_owned();
    let mut unmarked = vec![];
    for path in GitSpecWorktrees.changed(root, &fork, commit)? {
        if settings.specs.ignore.iter().any(|pattern| engine::matches(pattern, &path)) {
            continue;
        }
        if let Some(inside) = path.strip_prefix(&specs) {
            match inside.split_once('/') {
                Some((folder, _)) if components.contains_key(folder) || after.read(&path).is_none() => {
                    found.changed.insert(folder.to_owned());
                }
                _ => unmarked.push(path),
            }
            continue;
        }
        let named: Vec<String> = [before.read(&path), after.read(&path)].into_iter()
            .flat_map(|bytes| marks(&path, bytes)).map(|(reference, _)| component(&reference)).collect();
        match named.is_empty() {
            true => unmarked.push(path),
            false => found.changed.extend(named),
        }
    }
    if !unmarked.is_empty() {
        let checks = Listed::of(root, &workspace.model)?.checks;
        for path in unmarked {
            let readers: Vec<String> = checks.iter().filter(|check| files_of(check).any(|file| file == path)).map(|check| component(&check.subject)).collect();
            found.unplaced |= readers.is_empty();
            found.changed.extend(readers);
        }
    }
    Ok(found)
}

/// Every error of the specs of the commit checked out at `root` with `changes` over them.
pub(crate) fn proposal(root: &Path, changes: &SpecFiles) -> Result<Vec<ProbataProblem>, String> {
    let settings = match changes.get(specs::SETTINGS_PATH) {
        Some(Some(SpecContent::Text(text))) => engine::read_settings(Some(text.as_bytes())).map_err(|_| format!("{} cannot be read", specs::SETTINGS_PATH))?,
        _ => settings(&Commit::of(root, "HEAD")?)?,
    };
    let folder: [PathBuf; 1] = [root.join(&settings.specs.dir)];
    let files: Vec<(String, Option<String>)> = changes.iter()
        .filter(|(path, _)| path.starts_with(&format!("{}/", settings.specs.dir)))
        .filter_map(|(path, content)| {
            let text = match content {
                Some(SpecContent::Text(text)) => Some(text.clone()),
                Some(SpecContent::Mockup(_)) => return None,
                None => None,
            };
            Some((root.join(path).display().to_string(), text))
        }).collect();
    let base = if folder[0].is_dir() { Source::Commit("HEAD") } else { Source::Folder };
    let workspace = probata::read(&Source::Proposed { base: &base, files: &files }, &folder, root)?;
    Ok(problems(root, &workspace, true))
}

/// Probata's views of the specs of the commit `rev`, checked out at `root`, with `draft` over
/// them and every item marked against that commit; the errors instead when it cannot read them.
/// Files are named from the worktree.
// implements: spec-summaries
pub(crate) fn views(root: &Path, rev: &str, draft: &[(String, Option<String>)], only: Option<&str>) -> Result<Value, String> {
    let settings = settings(&Commit::of(root, rev)?)?;
    let folder: [PathBuf; 1] = [root.join(&settings.specs.dir)];
    let specs = format!("{}/", settings.specs.dir.trim_end_matches('/'));
    let files: Vec<(String, Option<String>)> = draft.iter()
        .filter(|(path, _)| path.starts_with(&specs))
        .map(|(path, text)| (root.join(path).display().to_string(), text.clone()))
        .collect();
    let base = if folder[0].is_dir() { Source::Commit(rev) } else { Source::Folder };
    let workspace = probata::read(&Source::Proposed { base: &base, files: &files }, &folder, root)?;
    let found: Vec<Value> = workspace.errors().chain(unread_files(&workspace))
        .map(|found| json!({ "file": found.file, "line": found.pos.line, "code": found.code, "message": found.message }))
        .collect();
    let mut answer = if found.is_empty() {
        let committed = probata::changes::baseline(rev, &folder)?;
        let mut answer = probata::view::views_against(&workspace.model, only, Some(&committed), None);
        answer["problems"] = json!([]);
        answer
    } else {
        json!({ "schema": probata::view::SCHEMA, "components": [], "views": [], "problems": found })
    };
    named_from(&mut answer, &format!("{}/", root.display()));
    Ok(answer)
}

/// Takes the folder of the worktree out of every file `value` names.
fn named_from(value: &mut Value, root: &str) {
    match value {
        Value::String(text) if text.contains(root) => *text = text.replace(root, ""),
        Value::Array(items) => items.iter_mut().for_each(|item| named_from(item, root)),
        Value::Object(fields) => fields.values_mut().for_each(|field| named_from(field, root)),
        _ => {}
    }
}

/// The views of a touched component a map keeps.
const MAPPED_VIEWS: [&str; 3] = ["rule", "decision", "state-machine"];

/// The most diagrams and mockups a map keeps.
const MAP_ASSETS: usize = 64;

/// What Probata reads of the components the change `ask` names touches: their views marked against
/// its base, the states of its head when asked, their assets and every changed spec file.
// implements: probata-delivery
pub(crate) fn map(root: &Path, ask: &ProbataMapAsk) -> Result<ProbataMapRead, String> {
    let settings = settings(&Commit::of(root, &ask.head)?)?;
    let folder: [PathBuf; 1] = [root.join(&settings.specs.dir)];
    let specs = format!("{}/", settings.specs.dir.trim_end_matches('/'));
    let named = |over: &ProbataOver| -> ProbataOver {
        over.iter().filter(|(path, _)| path.starts_with(&specs)).map(|(path, text)| (root.join(path).display().to_string(), text.clone())).collect()
    };
    if ask.states {
        at_commit(root, &ask.head).map_err(|unread| unread.to_string())?;
    }
    let _ledger = ask.states.then(|| OpenLedger::of(root));
    let (proposed, base_over) = (named(&ask.proposed), named(&ask.base_over));
    let head = if folder[0].is_dir() { Source::Commit(&ask.head) } else { Source::Folder };
    let workspace = probata::read(&Source::Proposed { base: &head, files: &proposed }, &folder, root)?;
    if let Some(error) = workspace.errors().next() {
        return Err(format!("the specs cannot be read: {}", error.message));
    }
    let base = Source::Commit(&ask.base);
    let (sources, unread) = probata::sources(&Source::Proposed { base: &base, files: &base_over }, &folder)?;
    let baseline = probata::changes::Baseline::from_read(&ask.base, &sources, &unread);
    let context = match ask.states {
        true => Some(verify::context_with_ledger(&workspace.model, root)?),
        false => verify::context(&workspace.model, root).ok(),
    };
    let mut views = probata::view::views_against(&workspace.model, None, Some(&baseline), context.as_ref());
    let impact = impact_of(&mut views, context.is_some());
    let files = changed_files(root, ask, &specs)?;
    let touched = touched_components(&views, &files, &specs);
    let of_touched = |value: &Value| value["component"].as_str().is_some_and(|component| touched.contains(component));
    let rest = untouched_components(root, &views, &touched);
    let links = linked_components(&views, &touched);
    if let Some(found) = views["views"].as_array_mut() {
        found.retain(|view| MAPPED_VIEWS.iter().any(|kind| view["view"] == *kind) && of_touched(view));
    }
    if let Some(components) = views["components"].as_array_mut() {
        components.retain(|component| component["id"].as_str().is_some_and(|id| touched.contains(id)));
    }
    let (graph, events) = if let Some(context) = context.filter(|_| ask.states) {
        context.memoize_hashes();
        let mut graph = probata::graph::graph(&workspace.model, Some(&context), Some(&baseline))?;
        let mut of_graph = |key: &str| {
            let mut found: Vec<Value> = graph[key].as_array_mut().map(std::mem::take).unwrap_or_default();
            found.retain(of_touched);
            found
        };
        let (rules, events) = (of_graph("rules"), of_graph("events"));
        at_commit(root, &ask.head).map_err(|unread| unread.to_string())?;
        (rules, events)
    } else {
        (vec![], vec![])
    };
    let assets = assets_of(root, ask, &views, &files)?;
    let folder = format!("{}/", root.display());
    named_from(&mut views, &folder);
    let named = |mut found: Vec<Value>| {
        found.iter_mut().for_each(|value| named_from(value, &folder));
        found
    };
    Ok(ProbataMapRead { views, graph: named(graph), events: named(events), links: named(links), impact: Some(impact), assets, files, rest })
}

/// Takes out of `views` what Probata says the change opens again, each judgment with the title of
/// its rule: the map keeps only the rules of the components it touches, and a decision or a method
/// opens judgments in others.
fn impact_of(views: &mut Value, read: bool) -> ProbataImpact {
    let reopens = views["against"]["reopens"].take();
    if !read {
        return ProbataImpact::Unread;
    }
    let titles: BTreeMap<&str, &str> = views["views"].as_array().into_iter().flatten().filter(|view| view["view"] == "rule")
        .filter_map(|rule| Some((rule["ref"].as_str()?, rule["title"].as_str()?))).collect();
    let title = |reference: &str| titles.get(reference).copied().unwrap_or(reference).to_owned();
    let judgments = reopens["judgements"].as_array().into_iter().flatten().filter_map(|judgment| {
        let reference = judgment["ref"].as_str()?;
        let asked = match judgment["method"].as_str() {
            Some(method) => ReopenedCheck::Method { method: method.to_owned(), by_person: judgment["by"] == "person", on: judgment["on"].as_str().map(title) },
            None => ReopenedCheck::Composition,
        };
        Some(ReopenedJudgment { reference: reference.to_owned(), title: title(reference), asked })
    }).collect();
    ProbataImpact::Reopens { tests: texts(&reopens["tests"]), judgments }
}

/// What `over` or else the commit `read` holds of `path`.
fn held(over: &ProbataOver, read: &Commit, path: &str) -> Option<Vec<u8>> {
    match over.iter().rev().find(|(held, _)| held == path) {
        Some((_, text)) => text.clone().map(String::into_bytes),
        None => read.read(path),
    }
}

/// Every spec file the change adds, changes or removes, with its text and the one it had. A file
/// that is not text holds neither.
fn changed_files(root: &Path, ask: &ProbataMapAsk, specs: &str) -> Result<Vec<ProbataFile>, String> {
    let (head, base) = (Commit::of(root, &ask.head)?, Commit::of(root, &ask.base)?);
    let mut paths: BTreeSet<String> = GitSpecWorktrees.changed(root, &ask.base, &ask.head)?.into_iter().collect();
    paths.extend(ask.proposed.iter().chain(&ask.base_over).map(|(path, _)| path.clone()));
    Ok(paths.into_iter().filter(|path| path.starts_with(specs)).filter_map(|path| {
        let (now, before) = (held(&ask.proposed, &head, &path), held(&ask.base_over, &base, &path));
        if now == before {
            return None;
        }
        let text = |bytes: Option<Vec<u8>>| bytes.and_then(|bytes| String::from_utf8(bytes).ok());
        Some(ProbataFile { path, text: text(now), before: text(before) })
    }).collect())
}

/// The components the change does not touch, each with its specs and how many scenarios they have.
fn untouched_components(root: &Path, views: &Value, touched: &BTreeSet<String>) -> Vec<RestComponent> {
    let listed = |key: &str| views[key].as_array().into_iter().flatten();
    let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    let mut rest: Vec<RestComponent> = listed("components").filter_map(|component| component["id"].as_str())
        .filter(|id| !touched.contains(*id))
        .map(|id| {
            let specs = listed("views").filter(|view| view["view"] == "rule" && view["component"] == id && view["parent"].is_null())
                .map(|spec| KeptSpec {
                    id: text(&spec["ref"]),
                    path: relative(root, spec["source"]["file"].as_str().unwrap_or_default()),
                    title: text(&spec["title"]),
                    scenarios: listed("views").filter(|view| view["view"] == "rule" && view["parent"] == spec["ref"]).count(),
                })
                .collect();
            RestComponent { id: id.to_owned(), specs }
        })
        .collect();
    rest.sort_by(|a, b| a.id.cmp(&b.id));
    rest
}

/// The untouched components a touched one is linked to: by a dependency, now or before the change,
/// or by a boundary one of them provides and the other consumes.
fn linked_components(views: &Value, touched: &BTreeSet<String>) -> Vec<Value> {
    let components: Vec<&Value> = views["components"].as_array().into_iter().flatten().collect();
    let reaches = |component: &Value| -> BTreeSet<String> {
        let consumers = component["boundaries"].as_array().into_iter().flatten()
            .flat_map(|boundary| boundary["consumers"].as_array().into_iter().flatten())
            .filter_map(|consumer| consumer["component"].as_str().map(str::to_owned));
        [&component["depends"], &component["was"]["depends"]].into_iter().flat_map(texts).chain(consumers).collect()
    };
    let (of_touched, others): (Vec<&Value>, Vec<&Value>) = components.into_iter().partition(|component| component["id"].as_str().is_some_and(|id| touched.contains(id)));
    let reached: BTreeSet<String> = of_touched.into_iter().flat_map(reaches).collect();
    others.into_iter().filter(|component| component["id"].as_str().is_some_and(|id| reached.contains(id)) || !reaches(component).is_disjoint(touched)).cloned().collect()
}

/// The components with a rule, a decision or a mark of their own that changed, or with a changed
/// file in their folder.
fn touched_components(views: &Value, files: &[ProbataFile], specs: &str) -> BTreeSet<String> {
    let marked = |value: &Value| value["change"].as_str().is_some_and(|change| change != "unchanged");
    let changed = |value: &&Value| marked(value) || value["edges"].as_array().is_some_and(|edges| edges.iter().any(marked));
    let listed = |key: &str| views[key].as_array().into_iter().flatten();
    let components: BTreeSet<&str> = listed("components").filter_map(|component| component["id"].as_str()).collect();
    let mut touched: BTreeSet<String> = listed("views").filter(changed).filter_map(|view| view["component"].as_str().map(str::to_owned)).collect();
    touched.extend(listed("components").filter(changed).filter_map(|component| component["id"].as_str().map(str::to_owned)));
    touched.extend(files.iter().filter_map(|file| file.path.strip_prefix(specs)?.split_once('/').map(|(folder, _)| folder.to_owned()))
        .filter(|folder| components.contains(folder.as_str())));
    touched
}

/// The diagrams and mockups the rules of `views` list as assets.
fn listed_assets(views: &Value) -> BTreeSet<String> {
    views["views"].as_array().into_iter().flatten()
        .flat_map(|view| texts(&view["properties"]["assets"]))
        .filter(|path| !path.contains('*') && [".mmd", ".png", ".jpg", ".jpeg"].iter().any(|kind| path.ends_with(kind)))
        .collect()
}

/// The assets `views` lists and the images `files` changes, as `ask` holds them.
fn assets_of(root: &Path, ask: &ProbataMapAsk, views: &Value, files: &[ProbataFile]) -> Result<Vec<(String, Option<Vec<u8>>)>, String> {
    let head = Commit::of(root, &ask.head)?;
    let listed = listed_assets(views);
    let changed_image = files.iter().filter(|file| file.text.is_none() && file.before.is_none()).map(|file| file.path.clone());
    Ok(listed.into_iter().chain(changed_image).collect::<BTreeSet<_>>().into_iter().take(MAP_ASSETS)
        .map(|path| { let bytes = held(&ask.proposed, &head, &path); (path, bytes) })
        .collect())
}

#[cfg(test)]
#[path = "probata_reading_tests.rs"]
pub(crate) mod tests;
