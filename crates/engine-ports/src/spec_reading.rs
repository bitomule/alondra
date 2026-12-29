// implements: approved-specs
//! What Alondra reads of a commit of a task with git and the spec engine, for the guard of its
//! delivery: facts only. The domain decides with them (`alondra_domain_model::delivery_validation`).
use crate::probata_reading::{ProbataReading, ProbataUnread};
use crate::spec_worktrees::{SpecSource, SpecWorktrees};
use alondra_domain_model::delivery_validation::{CommitReading, SpecFileChange, MAX_READING_PROBLEMS, MAX_UNCOVERED};
use alondra_domain_model::specs::{self, engine, Files, SpecFiles, SpecMode};
use alondra_domain_model::validation::MAX_SCOPE_FILES;
use alondra_domain_model::{DeliveryTarget, DomainState, PrId, PrState, PullRequest, Task, TaskId, ValidationItem, ValidationKind};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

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
        let recorded = project.recorded(&item.subject, item.kind.engine()?)?;
        (recorded.inputs != item.inputs).then(|| format!("{} ({}): the ledger expects {}, the commit has {}", item.subject, item.kind.as_str(), recorded.inputs, item.inputs))
    }).collect()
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
    CommitReading { commit: commit.to_owned(), worktree, specs: true, owed: vec![], rejected: vec![], problems: vec![], since: None, changed: vec![], base: None, tip: None, pr_base: None, default_branch: None, spec_changes: vec![], uncovered: vec![], uncovered_count: 0, repository: None, shared_ledger: None, merged: None }
}

/// A reading that says why Alondra could not read `commit`: a fact like any other, which never
/// lets a delivery through.
pub fn unreadable(commit: &str, why: &str) -> CommitReading {
    CommitReading { problems: vec![format!("Alondra could not read commit {commit}: {why}")], ..empty(commit, false) }
}

/// The spec files the user approved for a task, as its commits are compared with them.
pub struct ApprovedFiles<'a> {
    port: &'a dyn SpecWorktrees,
    root: PathBuf,
    state: &'a DomainState,
    pub task: &'a Task,
    allowed: SpecFiles,
    before: SpecFiles,
    carriers: std::sync::OnceLock<Vec<SpecSource>>,
}

impl<'a> ApprovedFiles<'a> {
    /// Those of `task`, whose commits are read in the repository at `root`.
    pub fn new(port: &'a dyn SpecWorktrees, state: &'a DomainState, task: &'a Task, root: &Path) -> Self {
        Self { port, root: root.to_owned(), state, task, allowed: state.allowed_specs(task), before: state.allowed_before(task), carriers: Default::default() }
    }

    /// Whether a commit that holds the approved file `path` as `base`, its own base, does still has
    /// to carry the change: it applies there and no pull request of the task has it. A task whose
    /// pull requests all ended, one of them merged, owes nothing.
    pub fn owed(&self, path: &str, base: &dyn Files) -> bool {
        let settled = self.state.open_prs(self.task).next().is_none() && self.state.task_prs(self.task).any(|pr| pr.state == PrState::Merged);
        let Some(approved) = self.allowed.get(path).filter(|_| !settled) else { return false };
        let before = self.before.get(path);
        specs::change_applies(base, path, approved, before)
            && !self.carriers().iter().any(|commit| specs::carries_change(&**commit, path, approved, before))
    }

    /// The last commit of each pull request of the task, and of the one it is stacked on.
    fn carriers(&self) -> &[SpecSource] {
        self.carriers.get_or_init(|| {
            let upstream = self.task.stack.as_ref().and_then(|stack| self.state.tasks.get(&stack.upstream_task));
            upstream.into_iter().chain([self.task]).flat_map(|task| commits_of_prs(self.port, self.state, task, &self.root, |_| true)).collect()
        })
    }
}

/// The last commit of each pull request of `task` that `wanted` takes, in the repository at `root`,
/// those git can still read.
pub fn commits_of_prs(port: &dyn SpecWorktrees, state: &DomainState, task: &Task, root: &Path, wanted: impl Fn(PrState) -> bool) -> Vec<SpecSource> {
    state.task_prs(task).filter(|pr| wanted(pr.state) && of_own_repository(port, root, pr))
        .filter_map(|pr| port.commit(root, pr.merged_head.as_ref().unwrap_or(&pr.head)).ok())
        .collect()
}

/// The pull request of `task`, or of a task it continues, whose merge already took
/// `commit`, a commit of the repository at `root`: git finds it in the history of the commit that
/// pull request was merged at. `None` when git finds it in none, or cannot say.
pub fn merged_in<'a>(port: &dyn SpecWorktrees, state: &'a DomainState, task: &'a Task, root: &Path, commit: &str) -> Option<&'a PullRequest> {
    let mut seen = BTreeSet::new();
    let mut next = Some(task);
    while let Some(task) = next.filter(|task| seen.insert(&task.id)) {
        let holds = |merged: &str| merged == commit || (port.commit(root, merged).is_ok() && port.merge_base(root, commit, merged).is_ok_and(|fork| fork == commit));
        let took = state.task_prs(task).filter(|pr| pr.state == PrState::Merged && of_own_repository(port, root, pr))
            .find(|pr| pr.merged_head.as_deref().is_some_and(holds));
        if took.is_some() {
            return took;
        }
        next = task.continues.as_ref().and_then(|earlier| state.tasks.get(earlier));
    }
    None
}

/// What a delivery reads of `commit`, which `pr` already merged: nothing of it is compared or validated again.
fn already_merged(port: &dyn SpecWorktrees, root: &Path, commit: &str, pr: &PullRequest) -> Result<CommitReading, DeliveryUnread> {
    let files = port.commit(root, commit)?;
    Ok(CommitReading { base: Some(commit.to_owned()), shared_ledger: uses_probata(&*files).then(Default::default), merged: Some(format!("{}#{}", pr.repository, pr.number)), ..empty(commit, true) })
}

/// What Alondra reads of `commit` in the repository at `root` for the task of `approved`, whose
/// branch may hold its files otherwise than its base: each approved file compared by the change from
/// what it held before the proposal, the way the worktree's is. A commit whose base cannot be read is not read: what it says
/// of specs is never taken without comparing it with its base. A pull request's commit is compared
/// with where it leaves `tip`, the commit GitHub reports its base branch at, never with what the
/// repository's own references say; the worktree's, read for a delivery without a pull request,
/// with the repository's default branch.
pub fn read_commit(port: &dyn SpecWorktrees, root: &Path, approved: &ApprovedFiles, commit: &str, github: Option<&GitHubBase>) -> Result<CommitReading, DeliveryUnread> {
    let mut reading = empty(commit, github.is_none());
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
    reading.base = Some(base_commit.clone());
    let (by_probata, compared) = both(
        port,
        || uses_probata(&*files).then(|| port.probata(root, commit, Some(&base_commit))),
        || -> Result<_, DeliveryUnread> {
            let base = port.commit(root, &base_commit)?;
            match specs::drift_by_lines(&*files, &*base, &approved.allowed, &approved.before) {
                Ok((found, _)) => {
                    let untouched = specs::untouched(&*files, &*base, &found);
                    reading.spec_changes = found.into_iter()
                        .map(|drift| SpecFileChange { missing: untouched.contains(&drift.path), path: drift.path, approved: drift.approved })
                        .filter(|change| !change.missing || approved.owed(&change.path, &*base))
                        .take(MAX_SCOPE_FILES).collect();
                }
                Err(problem) => reading.problems.push(format!("alondra.toml cannot be read: {}", problem.located())),
            }
            Ok(())
        },
    );
    compared?;
    if let Some(found) = by_probata {
        let found = found.map_err(|unread| DeliveryUnread::of_probata(commit, unread))?;
        reading.uncovered_count = found.uncovered.len() as u32;
        reading.uncovered = found.uncovered.iter().take(MAX_UNCOVERED).cloned().collect();
        reading.rejected = found.rejected(approved.task);
        hold(&mut reading, &found, found.owed());
        since_handed(port, root, approved, &mut reading, github.zip(tip.as_deref().map(|tip| tip as &dyn Files)), &*files, &[DONE_CHECK_LEDGER.to_owned()])?;
        return Ok(reading);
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
    reading.owed = owed_items(&project, &report);
    reading.problems.extend(fingerprint_notes(&project, &reading.owed));
    reading.problems.extend(report.problems.iter().map(|p| format!("{}:{}: {}", p.path, p.line, p.message)));
    reading.problems.truncate(MAX_READING_PROBLEMS);
    let ledger = ledger_dir(&project);
    let branch = port.changed(root, &base_commit, commit)?;
    let uncovered = uncovered_paths(&project, &branch);
    reading.uncovered_count = uncovered.len() as u32;
    reading.uncovered = uncovered.into_iter().take(MAX_UNCOVERED).collect();
    since_handed(port, root, approved, &mut reading, github.zip(tip.as_deref().map(|tip| tip as &dyn Files)), &*files, &[ledger, DONE_CHECK_LEDGER.to_owned()])?;
    Ok(reading)
}

/// What `first` and `second` answer, read side by side where `port` can.
fn both<A: Send, B>(port: &dyn SpecWorktrees, first: impl FnOnce() -> A + Send, second: impl FnOnce() -> B) -> (A, B) {
    let (mut first, mut second) = (Some(first), Some(second));
    let (mut a, mut b) = (None, None);
    port.side_by_side(&mut || a = first.take().map(|read| read()), &mut || b = second.take().map(|read| read()));
    match (a, b) {
        (Some(a), Some(b)) => (a, b),
        _ => unreachable!("a port runs both readings"),
    }
}

/// Whether Probata reads the specs of a commit whose files are `files`, with specs turned on.
pub fn uses_probata(files: &dyn Files) -> bool {
    specs::read_by_probata(files) && !matches!(specs::mode(files), Ok((SpecMode::Off, _)))
}

/// What Probata lists of the commit, kept in its reading: `owed` of it, why it cannot be read and
/// what `origin` lacks.
fn hold(reading: &mut CommitReading, found: &ProbataReading, owed: Vec<ValidationItem>) {
    reading.owed = owed;
    reading.problems.extend(found.problems.iter().map(crate::probata_reading::ProbataProblem::located));
    reading.problems.truncate(MAX_READING_PROBLEMS);
    reading.shared_ledger = Some(found.shared_ledger());
}

/// Adds to the reading of a commit the files that changed since the commit the implementer of the
/// task's round handed over, outside `ledgers` and what came from the base `github` reports.
fn since_handed(port: &dyn SpecWorktrees, root: &Path, approved: &ApprovedFiles, reading: &mut CommitReading, github: Option<(&GitHubBase, &dyn Files)>, files: &dyn Files, ledgers: &[String]) -> Result<(), String> {
    let Some(round) = approved.state.round_handing_over(approved.task, &reading.commit) else { return Ok(()) };
    reading.since = Some(round.implemented.clone());
    let handed_over_is_in_history = port.merge_base(root, &reading.commit, &round.implemented).is_ok_and(|fork| fork == round.implemented);
    if !handed_over_is_in_history {
        return Ok(());
    }
    let changed = outside_ledgers(port.changed(root, &round.implemented, &reading.commit)?, ledgers);
    let changed = match github {
        Some((github, tip)) => not_from_base(port, root, &round.implemented, (&github.tip, tip), files, changed)?,
        None => changed,
    };
    reading.changed = changed.into_iter().take(MAX_SCOPE_FILES).collect();
    Ok(())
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

/// What GitHub reports of a pull request's base: the branch it targets, the commit that branch is
/// at, and the repository's default branch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitHubBase {
    pub branch: String,
    pub tip: String,
    pub default_branch: String,
}

/// Why Alondra could not read a delivery's commits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DeliveryUnread {
    /// git or the spec engine could not read one of them.
    Commit(String),
    /// The task holds no worktree of `repository`, the repository of its pull request `pr`
    /// (`owner/repo#N`), to read its commit in.
    NoWorktreeOf { pr: String, repository: String },
    /// Probata reads a commit in the task's worktree, and these files of it are in no commit.
    NotClean(Vec<String>),
    /// The task's worktree is at `head`, not at the delivered `commit` Probata has to read there.
    NotCheckedOut { commit: String, head: String },
    /// The task delivers several pull requests of one repository, and none of its worktrees is at
    /// the commit of these.
    NoWorktreeAt(Vec<PrCommit>),
}

/// A pull request (`owner/repo#N`) and the commit it is at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PrCommit {
    pub pr: String,
    pub commit: String,
}

impl std::fmt::Display for PrCommit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} at commit {}", self.pr, self.commit)
    }
}

impl DeliveryUnread {
    fn of_probata(commit: &str, unread: ProbataUnread) -> Self {
        match unread {
            ProbataUnread::NotClean(paths) => Self::NotClean(paths),
            ProbataUnread::NotCheckedOut { head } => Self::NotCheckedOut { commit: commit.to_owned(), head },
            ProbataUnread::Failed(why) => Self::Commit(why),
        }
    }

    /// The same, saying which commit could not be read when only git or the engine says why.
    fn at(self, place: impl FnOnce(&str) -> String) -> Self {
        match self {
            Self::Commit(why) => Self::Commit(place(&why)),
            other => other,
        }
    }
}

impl From<String> for DeliveryUnread {
    fn from(why: String) -> Self {
        Self::Commit(why)
    }
}

impl std::fmt::Display for DeliveryUnread {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Commit(why) => f.write_str(why),
            Self::NoWorktreeOf { pr, repository } => write!(f, "the task has no worktree of {repository} to read the commit of pull request {pr} in"),
            Self::NotClean(paths) => ProbataUnread::NotClean(paths.clone()).fmt(f),
            Self::NotCheckedOut { commit, head } => write!(f, "the task's worktree is at commit {head}, not at {commit}"),
            Self::NoWorktreeAt(missing) => write!(f, "no worktree of the task is at the commit of {}", missing.iter().map(PrCommit::to_string).collect::<Vec<_>>().join(", ")),
        }
    }
}

fn repository_at(port: &dyn SpecWorktrees, root: &Path) -> Option<String> {
    port.origin(root).map(|origin| alondra_domain_model::normalize_pr_repository(&origin))
}

/// The worktree of `task_id` in `repository` that is at `commit`, or else the first one it has
/// there, its own before the others.
fn worktree_in(port: &dyn SpecWorktrees, state: &DomainState, task_id: &TaskId, own: &Path, repository: &str, commit: &str) -> Option<PathBuf> {
    let others = port.all(state, task_id).into_iter().filter(|root| root != own);
    let held: Vec<PathBuf> = std::iter::once(own.to_path_buf()).chain(others).filter(|root| repository_at(port, root).as_deref() == Some(repository)).collect();
    let at_commit = || held.iter().find(|root| port.head_commit(root).is_ok_and(|head| head == commit));
    if held.len() > 1 { at_commit().or(held.first()).cloned() } else { held.first().cloned() }
}

/// Where `commit` of the task's own repository is read: the task's worktree that is at it, or else
/// its own.
pub fn worktree_at(port: &dyn SpecWorktrees, state: &DomainState, task_id: &TaskId, own: &Path, commit: &str) -> PathBuf {
    repository_at(port, own).and_then(|home| worktree_in(port, state, task_id, own, &home, commit)).unwrap_or_else(|| own.to_path_buf())
}

/// The worktree of `task_id` that has the branch of `pr` checked out, its own before the others, or
/// else the one at its commit; none when it has neither.
pub fn worktree_of_pr(port: &dyn SpecWorktrees, state: &DomainState, task_id: &TaskId, own: &Path, pr: &PullRequest) -> Option<PathBuf> {
    let others = port.all(state, task_id).into_iter().filter(|root| root != own);
    let held: Vec<PathBuf> = std::iter::once(own.to_path_buf()).chain(others).filter(|root| of_own_repository(port, root, pr)).collect();
    let on_branch = held.iter().find(|root| pr.branch.is_some() && port.checked_out_branch(root) == pr.branch);
    on_branch.or_else(|| held.iter().find(|root| port.head_commit(root).is_ok_and(|head| head == pr.head))).cloned()
}

/// Where the commit of `pr` is read for `task_id`: in the task's worktree of the pull request's
/// repository that is at that commit, or else in the first one it has, its own before the others,
/// each told by its `origin`. A task whose own repository is not known reads it in `own`, as before;
/// one whose repository is another and that holds no worktree of the pull request's is told so.
/// The second value says the pull request is of another repository.
fn root_of(port: &dyn SpecWorktrees, state: &DomainState, task_id: &TaskId, own: &Path, pr: &PullRequest) -> Result<(PathBuf, bool), DeliveryUnread> {
    let wanted = alondra_domain_model::normalize_pr_repository(&pr.repository);
    let home = repository_at(port, own);
    if let Some(root) = worktree_in(port, state, task_id, own, &wanted, &pr.head) {
        return Ok((root, home.as_deref() != Some(wanted.as_str())));
    }
    match home {
        None => Ok((own.to_path_buf(), false)),
        Some(_) => Err(DeliveryUnread::NoWorktreeOf { pr: format!("{}#{}", pr.repository, pr.number), repository: pr.repository.clone() }),
    }
}

/// `unread`, or what the task lacks when it cannot be met by moving a worktree: with several
/// `delivered` pull requests of the repository of `pr` that Probata reads, each one no worktree is at.
fn or_no_worktree_at(port: &dyn SpecWorktrees, state: &DomainState, task: &TaskId, delivered: &[&PullRequest], own: &Path, pr: &PullRequest, unread: DeliveryUnread) -> DeliveryUnread {
    if !matches!(unread, DeliveryUnread::NotCheckedOut { .. }) {
        return unread;
    }
    let repository = alondra_domain_model::normalize_pr_repository(&pr.repository);
    let read_there: Vec<_> = delivered.iter().copied().filter(|other| alondra_domain_model::normalize_pr_repository(&other.repository) == repository)
        .filter_map(|other| Some((other, root_of(port, state, task, own, other).ok()?.0)))
        .filter(|(other, root)| port.commit(root, &other.head).is_ok_and(|files| uses_probata(&*files))).collect();
    if read_there.iter().all(|(other, _)| other.head == pr.head) {
        return unread;
    }
    let missing: Vec<_> = read_there.into_iter().filter(|(other, root)| port.head_commit(root).is_ok_and(|head| head != other.head))
        .map(|(other, _)| PrCommit { pr: format!("{}#{}", other.repository, other.number), commit: other.head.clone() }).collect();
    if missing.is_empty() { unread } else { DeliveryUnread::NoWorktreeAt(missing) }
}

/// Whether `pr` is of the repository of the task's own worktree at `own`, as [`read_delivery`]
/// takes it; so is every pull request while that repository is not known.
pub fn of_own_repository(port: &dyn SpecWorktrees, own: &Path, pr: &PullRequest) -> bool {
    let normalized = alondra_domain_model::normalize_pr_repository;
    port.origin(own).is_none_or(|origin| normalized(&origin) == normalized(&pr.repository))
}

/// What Alondra reads of `commit`, the head of a pull request of `repository`, another repository
/// than the task's own, in the task's worktree of it at `root`: whether it turns specs on and, if
/// it does, everything the spec engine lists as not validated there.
pub fn read_other(port: &dyn SpecWorktrees, root: &Path, commit: &str, github: &GitHubBase, repository: &str) -> Result<CommitReading, DeliveryUnread> {
    let mut reading = CommitReading { repository: Some(repository.to_owned()), ..empty(commit, false) };
    let files = port.commit(root, commit)?;
    port.commit(root, &github.tip)?;
    reading.tip = Some(github.tip.clone());
    reading.pr_base = Some(github.branch.clone());
    reading.default_branch = Some(github.default_branch.clone());
    reading.base = Some(port.merge_base(root, commit, &github.tip)?);
    if uses_probata(&*files) {
        let found = port.probata(root, commit, None).map_err(|unread| DeliveryUnread::of_probata(commit, unread))?;
        hold(&mut reading, &found, found.owed());
        return Ok(reading);
    }
    let project = match load(&*files) {
        Ok(Some(project)) => project,
        Ok(None) => return Ok(CommitReading { specs: false, ..reading }),
        Err(problems) => {
            reading.problems = problems.iter().take(MAX_READING_PROBLEMS).map(|p| format!("{}:{}: {}", p.path, p.line, p.message)).collect();
            return Ok(reading);
        }
    };
    reading.owed = owed_items(&project, &project.report(None));
    Ok(reading)
}

/// What Alondra reads before a delivery of `task_id` in stages: the commit each open pull request
/// `targets` delivers is at (every open one when it names none), against the commit GitHub reports its base branch at (`tips`, by pull request),
/// and the commit its worktree is at for a delivery without one, unless a pull request already merged it. A pull request of another
/// repository is read in the task's worktree of that repository. A commit it cannot read refuses
/// the delivery: what is read never depends on a remote or a reference the agent can change.
pub fn read_delivery(port: &dyn SpecWorktrees, state: &DomainState, task_id: &TaskId, targets: &[DeliveryTarget], tips: &BTreeMap<PrId, GitHubBase>) -> Result<Vec<CommitReading>, DeliveryUnread> {
    let Some(task) = state.tasks.get(task_id) else { return Ok(vec![]) };
    let gated = task.gated() || task.validates_itself();
    let Some(root) = port.own(state, task_id) else {
        return if !gated || state.open_prs(task).next().is_none() { Ok(vec![]) } else { Err(DeliveryUnread::Commit("the task's worktree is gone, so its pull request cannot be read".into())) };
    };
    let approved = ApprovedFiles::new(port, state, task, &root);
    let left_out = state.left_out_prs(task_id, targets);
    let delivered: Vec<&PullRequest> = state.open_prs(task).filter(|pr| !left_out.contains(&pr.id)).collect();
    let (checked_out, of_prs) = both(
        port,
        || gated.then(|| {
            let head = port.head_commit(&root).map_err(DeliveryUnread::Commit)?;
            match merged_in(port, state, task, &root, &head) {
                Some(pr) => already_merged(port, &root, &head, pr),
                None => read_commit(port, &root, &approved, &head, None),
            }
        }),
        || {
            let mut readings = vec![];
            for pr in delivered.iter().copied() {
                let read = root_of(port, state, task_id, &root, pr).and_then(|(at, other)| {
                    let tip = tips.get(&pr.id).ok_or_else(|| format!("GitHub did not report the base branch of pull request {}#{}, so its commit cannot be compared with it", pr.repository, pr.number));
                    let read = tip.map_err(DeliveryUnread::Commit).and_then(|tip| if other { read_other(port, &at, &pr.head, tip, &pr.repository) } else { read_commit(port, &at, &approved, &pr.head, Some(tip)) });
                    read.map_err(|unread| unread.at(|why| format!("the commit {} of pull request {}#{} cannot be read in the task's worktree of {} ({why})", pr.head, pr.repository, pr.number, pr.repository)))
                });
                match read {
                    Ok(reading) => readings.push(reading),
                    Err(why) if gated => return Err(or_no_worktree_at(port, state, task_id, &delivered, &root, pr, why)),
                    Err(_) => {}
                }
            }
            Ok(readings)
        },
    );
    let mut readings = of_prs?;
    if let Some(checked_out) = checked_out {
        readings.push(checked_out?);
    }
    Ok(readings)
}

/// What Alondra reads for a delivery it holds for `task_id`: each commit of its open pull requests
/// it has not read yet, against the commit GitHub reports its base branch at, or why it cannot.
/// A pull request GitHub did not answer for (`tips` has none) is not read: that says nothing about
/// the commit, so nothing is recorded and the next round reads it again. One Probata read before its
/// results were complete is read again: they change without a new commit.
pub fn read_held(port: &dyn SpecWorktrees, state: &DomainState, task_id: &TaskId, tips: &BTreeMap<PrId, GitHubBase>) -> Vec<CommitReading> {
    let Some(task) = state.tasks.get(task_id) else { return vec![] };
    let root = port.own(state, task_id);
    let approved = root.as_ref().map(|root| ApprovedFiles::new(port, state, task, root));
    state.open_prs(task).filter(|pr| task.validation.awaits_reading(&pr.head)).filter_map(|pr| {
        let tip = tips.get(&pr.id)?;
        let Some((root, approved)) = root.as_ref().zip(approved.as_ref()) else { return Some(unreadable(&pr.head, "the task has no worktree left to read it in")) };
        let read = match root_of(port, state, task_id, root, pr) {
            Ok((at, true)) => read_other(port, &at, &pr.head, tip, &pr.repository),
            Ok((at, false)) => read_commit(port, &at, approved, &pr.head, Some(tip)),
            Err(why) => Err(why),
        };
        Some(read.unwrap_or_else(|unread| {
            let elsewhere = matches!(unread, DeliveryUnread::NotClean(_) | DeliveryUnread::NotCheckedOut { .. });
            CommitReading { shared_ledger: elsewhere.then(Default::default), ..unreadable(&pr.head, &unread.to_string()) }
        }))
    }).collect()
}
