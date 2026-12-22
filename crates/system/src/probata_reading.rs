// implements: spec-reading
//! What the Probata library reads of a commit in the worktree the task has. Probata validates a
//! folder, so the worktree has to be at that commit with nothing left to commit, before and after.
use crate::spec_worktree::{Commit, GitSpecWorktrees};
use alondra_domain_model::specs::{self, engine, Files, SpecContent, SpecFiles};
use alondra_engine_ports::probata_reading::{ProbataCheck, ProbataKind, ProbataProblem, ProbataReading, ProbataRule, ProbataState, ProbataUnread};
use alondra_engine_ports::spec_worktrees::SpecWorktrees;
use probata::{coverage, diag::Severity, impact, ledger, model::Model, rules, verify, Source, Workspace};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::Duration;
use crate::branch_refresh::{failure, run_git};

/// The roles of a fingerprint's inputs whose id is the path of a file.
const FILE_ROLES: &[&str] = &["test", "implementation", "runner-input", "runner", "package", "selector", "contract", "evidence", "code"];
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

/// A reading against no base is the one against any base with every check counted as of the
/// branch and no file uncovered, so a delivery that asks for both reads its commit once.
fn against_no_base(key: &Key) -> Option<ProbataReading> {
    let slot = READINGS.lock().unwrap_or_else(std::sync::PoisonError::into_inner).iter().rev()
        .find(|(held, _)| held.base.is_some() && held.root == key.root && held.commit == key.commit && held.ledger == key.ledger)
        .map(|(_, slot)| slot.clone())?;
    let mut reading = slot.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()?;
    reading.uncovered.clear();
    reading.checks.iter_mut().for_each(|check| check.of_branch = true);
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

fn at_commit(root: &Path, commit: &str) -> Result<(), ProbataUnread> {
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
struct OpenLedger<'a>(&'a Path);

impl<'a> OpenLedger<'a> {
    fn of(root: &'a Path) -> Self {
        ledger::store::close(root);
        Self(root)
    }
}

impl Drop for OpenLedger<'_> {
    fn drop(&mut self) {
        ledger::store::close(self.0);
    }
}

fn settings(files: &dyn Files) -> Result<engine::Settings, String> {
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
    let (listed, branch) = std::thread::scope(|scope| {
        let branch = scope.spawn(|| base.map_or_else(|| Ok(Branch::default()), |base| Branch::of(root, base, commit, &folder, &workspace.model)));
        (Listed::of(root, &workspace.model), branch.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic)))
    });
    let (Listed { checks, marks }, branch) = (listed?, branch?);
    let read: BTreeSet<&str> = checks.iter().flat_map(files_of).collect();
    let uncovered = branch.changed.iter()
        .filter(|path| !read.contains(path.as_str()))
        .filter(|path| !covered(root, &workspace, &settings, path))
        .cloned().collect();
    Ok(ProbataReading {
        rules: rules_of(root, &workspace, &marks),
        uncovered,
        ledger_unread: None,
        problems,
        checks: checks.iter().map(|check| as_check(check, branch.touches(check))).collect::<Result<_, _>>()?,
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
fn problems(root: &Path, workspace: &Workspace, proposed: bool) -> Vec<ProbataProblem> {
    let unread = workspace.diags.iter().filter(|found| proposed && found.code == NOT_A_SPEC);
    workspace.errors().chain(unread)
        .map(|found| ProbataProblem { path: relative(root, &found.file), line: found.pos.line as usize, message: found.message.clone() })
        .collect()
}

fn relative(root: &Path, file: &str) -> String {
    Path::new(file).strip_prefix(root).map(|path| path.display().to_string()).unwrap_or_else(|_| file.to_owned())
}

fn files_of(check: &verify::Check) -> impl Iterator<Item = &str> {
    check.inputs.iter().filter(|input| FILE_ROLES.contains(&input.role.as_str())).map(|input| input.id.as_str())
}

fn named(check: &verify::Check) -> String {
    match &check.method {
        Some(method) => format!("{} [{method}]", check.subject),
        None => check.subject.clone(),
    }
}

fn as_check(check: &verify::Check, of_branch: bool) -> Result<ProbataCheck, String> {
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
        of_branch,
        shared: check.shared,
    })
}

/// What a branch changed, to tell its checks from those of its base.
#[derive(Default)]
struct Branch {
    changed: BTreeSet<String>,
    base: Option<Base>,
}

/// What the base says of the files as they are now, and what it read that the branch took away.
struct Base {
    /// The fingerprint its specs give each check; none when they are those of the branch, which
    /// over the same files give the same ones.
    fingerprints: Option<BTreeMap<String, Option<String>>>,
    /// Each mark of the base the branch removed: what it names, and the method of a test's.
    unmarked: Vec<(String, Option<String>)>,
    /// The checks that read a file the branch deleted by a pattern: a method's runner inputs or
    /// the evidence of a rule.
    methods: BTreeSet<String>,
    rules: BTreeSet<String>,
}

impl Branch {
    fn of(root: &Path, base: &str, commit: &str, folder: &[PathBuf], model: &Model) -> Result<Self, String> {
        let changed: BTreeSet<String> = GitSpecWorktrees.changed(root, base, commit)?.into_iter().collect();
        let base = Base::of(root, base, &changed, folder, model)?;
        Ok(Self { changed, base })
    }

    /// Whether `check` rests on something the branch changed. Every check does when the base holds
    /// no specs Probata reads.
    fn touches(&self, check: &verify::Check) -> bool {
        let Some(base) = &self.base else { return true };
        files_of(check).any(|path| self.changed.contains(path))
            || base.fingerprints.as_ref().is_some_and(|given| given.get(&named(check)) != Some(&check.fingerprint))
            || base.lost(check)
    }
}

impl Base {
    /// `folder` and `model` are where the branch keeps its specs and what they say.
    fn of(root: &Path, base: &str, changed: &BTreeSet<String>, folder: &[PathBuf], model: &Model) -> Result<Option<Self>, String> {
        let files = Commit::of(root, base)?;
        if !specs::read_by_probata(&files) {
            return Ok(None);
        }
        let own_folder = [root.join(&settings(&files)?.specs.dir)];
        let Ok((sources, unread)) = probata::sources(&Source::Commit(base), &own_folder) else { return Ok(None) };
        let same = own_folder == folder && probata::sources(&Source::Folder, folder)?.0 == sources;
        let (own_model, found) = match same {
            true => (None, vec![]),
            false => {
                let (own_model, found) = probata::analyze_at(&sources, root);
                (Some(own_model), found)
            }
        };
        if unread.iter().chain(&found).any(|found| found.severity == Severity::Error) {
            return Ok(None);
        }
        let fingerprints = match &own_model {
            Some(own_model) => {
                let Ok(listed) = Listed::of(root, own_model) else { return Ok(None) };
                Some(listed.checks.iter().map(|check| (named(check), check.fingerprint.clone())).collect())
            }
            None => None,
        };
        let model = own_model.as_ref().unwrap_or(model);
        let mut unmarked = vec![];
        for path in changed {
            let before = marks(path, files.read(path));
            let after = marks(path, std::fs::read(root.join(path)).ok());
            unmarked.extend(before.into_iter().filter(|mark| !after.contains(mark)));
        }
        let deleted: Vec<&String> = changed.iter().filter(|path| !root.join(path).exists()).collect();
        let reads = |patterns: Vec<String>| patterns.iter().any(|pattern| deleted.iter().any(|path| coverage::path_matches(pattern, path)));
        Ok(Some(Self {
            fingerprints,
            unmarked,
            methods: model.runners.iter().filter(|(_, runner)| reads(texts(&rules::props_json(&runner.settings)["inputs"]))).map(|(method, _)| method.clone()).collect(),
            rules: rules_in(model).filter(|(_, rule)| reads(texts(&rules::props_json(&rule.props)["evidence"]))).map(|(id, _)| id).collect(),
        }))
    }

    fn lost(&self, check: &verify::Check) -> bool {
        let under = |reference: &str| check.subject == reference || check.subject.strip_prefix(reference).is_some_and(|rest| rest.starts_with('/'));
        check.method.as_ref().is_some_and(|method| self.methods.contains(method) || self.rules.contains(&check.subject))
            || self.unmarked.iter().any(|(reference, method)| under(reference) && (method.is_none() || *method == check.method))
    }
}

/// What the marks of a file name: a rule and its method for a test, a component or a rule for code.
fn marks(path: &str, bytes: Option<Vec<u8>>) -> Vec<(String, Option<String>)> {
    let Some(text) = bytes.and_then(|bytes| String::from_utf8(bytes).ok()) else { return vec![] };
    let tests = coverage::scan_marks(path, &text).0.into_iter().map(|mark| (mark.reference, mark.method));
    tests.chain(impact::scan(path, &text).into_iter().map(|mark| (mark.reference, None))).collect()
}

/// Whether the project says what `path` is: a spec, a file that carries a mark, one no component
/// answers for, or one the settings ignore. A file that is gone needs no one to say it.
fn covered(root: &Path, workspace: &Workspace, settings: &engine::Settings, path: &str) -> bool {
    let specs = format!("{}/", settings.specs.dir);
    path == specs::SETTINGS_PATH
        || path.starts_with(&specs)
        || [&settings.decisions, &settings.reference].into_iter().any(|folder| folder.enabled && path.starts_with(&format!("{}/", folder.dir)))
        || settings.specs.ignore.iter().any(|pattern| engine::matches(pattern, path))
        || workspace.model.components.values().flat_map(|component| &component.exempt).any(|exempt| coverage::path_matches(&exempt.path, path))
        || std::fs::read(root.join(path)).map_or(true, |bytes| !marks(path, Some(bytes)).is_empty())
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

#[cfg(test)]
#[path = "probata_reading_tests.rs"]
mod tests;
