//! What Alondra reads of a commit of a task with git and the spec engine, for the guard of its
//! delivery: facts only. The domain decides with them (`alondra_domain_model::delivery_validation`).
use crate::spec_worktrees::SpecWorktrees;
use alondra_domain_model::delivery_validation::{CommitReading, LedgerEntry, SpecFileChange, MAX_READING_PROBLEMS, MAX_UNCOVERED};
use alondra_domain_model::specs::{self, engine, Files, SpecFiles, SpecMode};
use alondra_domain_model::validation::{MAX_ROUND_ITEMS, MAX_SCOPE_FILES};
use alondra_domain_model::{DomainState, PrId, Task, TaskId, ValidationItem, ValidationKind, ValidationVerdict};
use std::collections::BTreeMap;
use std::path::Path;

/// The project the spec engine reads in `files`: `None` when it does not use specs.
pub fn load(files: &dyn Files) -> Result<Option<engine::Project>, Vec<engine::Problem>> {
    match specs::mode(files) {
        Ok((SpecMode::Off, _)) => Ok(None),
        Ok(_) => engine::load(files).map(Some),
        Err(problem) => Err(vec![engine::Problem { path: problem.path, line: problem.line, code: engine::Code::InvalidSettings, message: problem.message }]),
    }
}

pub fn problems_text(problems: &[engine::Problem]) -> String {
    problems.iter().take(10).map(|p| format!("{}:{}: {}", p.path, p.line, p.message)).collect::<Vec<_>>().join("; ")
}

/// What the engine lists as not validated, each at the fingerprint Alondra reads.
pub fn owed_items(project: &engine::Project, report: &engine::Report) -> Vec<ValidationItem> {
    report.items.iter()
        .filter(|item| item.state != engine::State::Valid)
        .filter_map(|item| {
            let kind = ValidationKind::of_engine(item.kind)?;
            Some(ValidationItem { subject: item.subject.clone(), kind, inputs: project.fingerprint(&item.subject, item.kind)? })
        })
        .collect()
}

/// For each item the engine lists whose ledger entry exists, the fingerprint the ledger expected
/// and the one Alondra found in the commit, so a refusal says what differs.
pub fn fingerprint_notes(project: &engine::Project, items: &[ValidationItem]) -> Vec<String> {
    items.iter().filter_map(|item| {
        let recorded = project.recorded(&item.subject, item.kind.engine())?;
        (recorded.inputs != item.inputs).then(|| format!("{} ({}): the ledger expects {}, the commit has {}", item.subject, item.kind.as_str(), recorded.inputs, item.inputs))
    }).collect()
}

/// The ledger entries of `project` that differ from those of `before`, its base: what the branch
/// recorded, which a delivery needs a validator to have recorded in Alondra.
pub fn branch_ledger(project: &engine::Project, report: &engine::Report, before: Option<&engine::Project>) -> Vec<LedgerEntry> {
    let mut seen = std::collections::BTreeSet::new();
    let mut ledger = vec![];
    for item in &report.items {
        let Some(kind) = ValidationKind::of_engine(item.kind) else { continue };
        if !seen.insert((item.subject.clone(), kind)) {
            continue;
        }
        let Some(now) = project.recorded(&item.subject, item.kind) else { continue };
        if before.and_then(|before| before.recorded(&item.subject, item.kind)).as_ref() == Some(&now) {
            continue;
        }
        let verdict = match now.verdict {
            None | Some(engine::Verdict::Met) => ValidationVerdict::Met,
            Some(engine::Verdict::Unmet) => ValidationVerdict::Unmet,
        };
        ledger.push(LedgerEntry { subject: item.subject.clone(), kind, inputs: now.inputs, verdict });
    }
    ledger
}

/// The files of the ledger the branch changed (`branch`) that match nothing the specs hold: a
/// delivery refuses them, and nobody can validate them.
pub fn stray_ledger(project: &engine::Project, report: &engine::Report, branch: &[String]) -> Vec<String> {
    let ledger = ledger_dir(project);
    report.leftover.iter().filter(|path| path.starts_with(&ledger) && branch.contains(path)).take(MAX_SCOPE_FILES).cloned().collect()
}

/// Where `musts` records the checks of the repository's done-check. A validator commits it after
/// the spec ledger: the ledger changes the inputs of a check that reads it, so the check stays
/// pending until its own record is committed too.
pub const DONE_CHECK_LEDGER: &str = ".musts/ledger/";

/// The paths a validator may not change after the commit it received: anything outside the
/// ledger directories given (the specs' ledger and the done-check's).
pub fn outside_ledgers(paths: Vec<String>, ledgers: &[String]) -> Vec<String> {
    paths.into_iter().filter(|path| !ledgers.iter().any(|dir| path.starts_with(dir.as_str()))).collect()
}

pub fn ledger_dir(project: &engine::Project) -> String {
    format!("{}/ledger/", project.settings().specs.dir.trim_end_matches('/'))
}

/// The files of `changed` that no boundary names and no ignore pattern matches, in path order.
pub fn uncovered_paths(project: &engine::Project, changed: &[String]) -> Vec<String> {
    let mut paths: Vec<String> = changed.iter().filter(|path| project.classify(path) == engine::Coverage::Uncovered).cloned().collect();
    paths.sort();
    paths.dedup();
    paths
}

fn empty(commit: &str, worktree: bool) -> CommitReading {
    CommitReading { commit: commit.to_owned(), worktree, specs: true, owed: vec![], problems: vec![], ledger: vec![], stray: vec![], since: None, changed: vec![], base: None, tip: None, pr_base: None, default_branch: None, checkout: None, spec_changes: vec![], uncovered: vec![], uncovered_count: 0 }
}

/// A reading that says why Alondra could not read `commit`: a fact like any other, which never
/// lets a delivery through.
pub fn unreadable(commit: &str, why: &str) -> CommitReading {
    CommitReading { problems: vec![format!("Alondra could not read commit {commit}: {why}")], ..empty(commit, false) }
}

/// The reading of a pull request of another repository than the task's worktree: nothing of it is
/// read with this repository's specs.
fn another_repository(commit: &str, checkout: Option<String>) -> CommitReading {
    CommitReading { specs: false, checkout, ..empty(commit, false) }
}

/// What Alondra reads of `commit` in the repository at `root` for `task`, whose branch may hold
/// `allowed` otherwise than its base. A commit whose base cannot be read is not read: what it says
/// of specs is never taken without comparing it with its base. A pull request's commit is compared
/// with where it leaves `tip`, the commit GitHub reports its base branch at, never with what the
/// repository's own references say; the worktree's, read for a delivery without a pull request,
/// with the repository's default branch.
pub fn read_commit(port: &dyn SpecWorktrees, root: &Path, task: &Task, commit: &str, github: Option<&GitHubBase>, allowed: &SpecFiles) -> Result<CommitReading, String> {
    let mut reading = empty(commit, github.is_none());
    reading.checkout = port.github_repository(root);
    let files = port.commit(root, commit)?;
    let mut tip = None;
    let base_commit = match github {
        Some(github) => {
            tip = Some(port.commit(root, &github.tip)?);
            reading.tip = Some(github.tip.clone());
            reading.pr_base = Some(github.branch.clone());
            reading.default_branch = Some(github.default_branch.clone());
            port.merge_base(root, commit, &github.tip)?
        }
        None => port.base_commit(root, commit)?,
    };
    let base = port.commit(root, &base_commit)?;
    reading.base = Some(base_commit.clone());
    match specs::drift(&*files, &*base, allowed) {
        Ok(found) => reading.spec_changes = found.into_iter().take(MAX_SCOPE_FILES).map(|drift| SpecFileChange { path: drift.path, approved: drift.approved }).collect(),
        Err(problem) => reading.problems.push(format!("alondra.toml cannot be read: {}", problem.located())),
    }
    let project = match load(&*files) {
        Ok(Some(project)) => project,
        Ok(None) => return Ok(CommitReading { specs: false, ..reading }),
        Err(problems) => {
            reading.problems.extend(problems.iter().take(MAX_READING_PROBLEMS).map(|p| format!("{}:{}: {}", p.path, p.line, p.message)));
            reading.problems.truncate(MAX_READING_PROBLEMS);
            return Ok(reading);
        }
    };
    let report = project.report(None);
    reading.owed = owed_items(&project, &report).into_iter().take(MAX_ROUND_ITEMS).collect();
    reading.problems.extend(fingerprint_notes(&project, &reading.owed));
    reading.problems.extend(report.problems.iter().map(|p| format!("{}:{}: {}", p.path, p.line, p.message)));
    reading.problems.truncate(MAX_READING_PROBLEMS);
    let before = load(&*base).ok().flatten();
    reading.ledger = branch_ledger(&project, &report, before.as_ref());
    reading.ledger.truncate(MAX_ROUND_ITEMS);
    let ledger = ledger_dir(&project);
    let branch = port.changed(root, &base_commit, commit)?;
    let uncovered = uncovered_paths(&project, &branch);
    reading.uncovered_count = uncovered.len() as u32;
    reading.uncovered = uncovered.into_iter().take(MAX_UNCOVERED).collect();
    reading.stray = stray_ledger(&project, &report, &branch);
    if let Some(round) = task.validation.current() {
        reading.since = Some(round.implemented.clone());
        let changed = outside_ledgers(port.changed(root, &round.implemented, commit)?, &[ledger.clone(), DONE_CHECK_LEDGER.to_owned()]);
        let changed = match (github, &tip) {
            (Some(github), Some(tip)) => not_from_base(port, root, &round.implemented, (&github.tip, &**tip), &*files, changed)?,
            _ => changed,
        };
        reading.changed = changed.into_iter().take(MAX_SCOPE_FILES).collect();
    }
    Ok(reading)
}

/// The files `commit` changed since `implemented`, the commit the implementer handed over, outside
/// the ledgers `ledgers` and the files that came from the base at `tip` when it is known.
pub fn changed_since_handed(port: &dyn SpecWorktrees, root: &Path, implemented: &str, commit: &str, tip: Option<&str>, ledgers: &[String]) -> Result<Vec<String>, String> {
    let changed = outside_ledgers(port.changed(root, implemented, commit)?, ledgers);
    let Some(tip) = tip.filter(|_| !changed.is_empty()) else { return Ok(changed) };
    let (base, files) = (port.commit(root, tip)?, port.commit(root, commit)?);
    not_from_base(port, root, implemented, (tip, &*base), &*files, changed)
}

/// The paths of `changed` that did not come from the base: a path came from it when the commit the
/// implementer handed over had it as at its fork from the base, and `files` has it as the base's
/// tip `tip` has it.
fn not_from_base(port: &dyn SpecWorktrees, root: &Path, implemented: &str, (tip, base): (&str, &dyn Files), files: &dyn Files, changed: Vec<String>) -> Result<Vec<String>, String> {
    if changed.is_empty() {
        return Ok(changed);
    }
    let fork = port.merge_base(root, implemented, tip)?;
    let (handed, forked) = (port.commit(root, implemented)?, port.commit(root, &fork)?);
    Ok(changed.into_iter().filter(|path| handed.digest(path) != forked.digest(path) || files.digest(path) != base.digest(path)).collect())
}

/// What Alondra reads before a delivery of `task_id` in stages: the commit each of its open pull
/// requests is at, against the commit GitHub reports its base branch at (`tips`, by pull request),
/// and the commit its worktree is at for a delivery without one. A commit of its own repository it
/// cannot read refuses the delivery; a pull request of another one is not read.
/// What GitHub reports of a pull request's base: the branch it targets, the commit that branch is
/// at, and the repository's default branch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitHubBase {
    pub branch: String,
    pub tip: String,
    pub default_branch: String,
}

pub fn read_delivery(port: &dyn SpecWorktrees, state: &DomainState, task_id: &TaskId, tips: &BTreeMap<PrId, GitHubBase>) -> Result<Vec<CommitReading>, String> {
    let Some(task) = state.tasks.get(task_id) else { return Ok(vec![]) };
    let gated = task.gated() || task.validates_itself();
    let Some(root) = port.own(state, task_id) else {
        return if !gated || state.open_prs(task).next().is_none() { Ok(vec![]) } else { Err("the task's worktree is gone, so its pull request cannot be read".into()) };
    };
    let allowed = state.allowed_specs(task);
    let mut readings = vec![];
    let checkout = port.github_repository(&root);
    for pr in state.open_prs(task) {
        if pr.outside(checkout.as_deref()) {
            readings.push(another_repository(&pr.head, checkout.clone()));
            continue;
        }
        let read = tips.get(&pr.id).ok_or_else(|| format!("GitHub did not report the base branch of pull request {}#{}, so its commit cannot be compared with it", pr.repository, pr.number))
            .and_then(|tip| read_commit(port, &root, task, &pr.head, Some(tip), &allowed).map_err(|why| format!(
                "the commit {} of pull request {}#{} cannot be read in the task's worktree ({why})",
                pr.head, pr.repository, pr.number)));
        match read {
            Ok(reading) => readings.push(reading),
            Err(why) if gated => return Err(why),
            Err(_) => {}
        }
    }
    if gated {
        readings.push(read_commit(port, &root, task, &port.head_commit(&root)?, None, &allowed)?);
    }
    Ok(readings)
}

/// What Alondra reads for a delivery it holds for `task_id`: each commit of its open pull requests
/// it has not read yet, against the commit GitHub reports its base branch at, or why it cannot.
/// A pull request GitHub did not answer for (`tips` has none) is not read: that says nothing about
/// the commit, so nothing is recorded and the next round reads it again.
pub fn read_held(port: &dyn SpecWorktrees, state: &DomainState, task_id: &TaskId, tips: &BTreeMap<PrId, GitHubBase>) -> Vec<CommitReading> {
    let Some(task) = state.tasks.get(task_id) else { return vec![] };
    let root = port.own(state, task_id);
    let allowed = state.allowed_specs(task);
    let checkout = root.as_deref().and_then(|root| port.github_repository(root));
    let mut readings: Vec<CommitReading> = state.open_prs(task).filter(|pr| task.validation.reading_of(&pr.head, false).is_none()).filter_map(|pr| {
        if pr.outside(checkout.as_deref()) {
            return Some(another_repository(&pr.head, checkout.clone()));
        }
        let tip = tips.get(&pr.id)?;
        let Some(root) = &root else { return Some(unreadable(&pr.head, "the task has no worktree left to read it in")) };
        Some(read_commit(port, root, task, &pr.head, Some(tip), &allowed).unwrap_or_else(|why| unreadable(&pr.head, &why)))
    }).collect();
    if let Some(root) = &root
        && state.open_prs(task).all(|pr| pr.outside(checkout.as_deref()))
        && let Ok(commit) = port.head_commit(root)
        && task.validation.reading_of(&commit, true).is_none()
    {
        readings.push(read_commit(port, root, task, &commit, None, &allowed).unwrap_or_else(|why| unreadable(&commit, &why)));
    }
    readings
}
