//! What Alondra reads of a task's worktree for its validation: what the spec engine lists as not
//! validated when the implementer says the work is ready, the fingerprint of each thing the
//! validator records, the reading of each commit a delivery carries, and what the delivery's card
//! shows of its specs. Everything is read from git's objects of a commit, never from what an agent
//! says; the decisions are the domain's (`alondra_domain_model::delivery_validation`).
use alondra_engine_ports::Runtime;
use alondra_engine_ports::probata_reading::{ProbataKind, ProbataMapAsk, ProbataReading, ProbataState, ProbataUnread};
use alondra_engine_ports::spec_reading::{self, load, owed_items, problems_text};
use alondra_domain_model::specs::{self, engine, Files, KeptImages, SpecFiles};
use alondra_domain_model::DeliveredCapture;
use alondra_domain_model::person_judgment::JudgedRule;
use alondra_engine_ports::kept_images::HomeImages;
use alondra_domain_model::{
    Command, CommitReading, DeclaringTest, DeliveredScenario, DeliveredSection, DeliveredSpec, DeliveredSuite, DeliveredValidation, DeliveredVerdict, DomainError, DomainState,
    DeliveryTarget, Interaction, InteractionId, InteractionPayload, RoundState, Scope, SystemCard, Task, TaskId, ValidationKind,
};
use alondra_engine_ports::spec_worktrees::SpecWorktrees;
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;

fn unreadable(error: impl std::fmt::Display) -> DomainError {
    DomainError::new("worktree_unreadable", format!(
        "Alondra could not read the task's worktree with git to check its specs: {error}. Fix what git says and send the same call again."))
}

/// The refusal of a delivery whose commits Alondra could not read.
pub(crate) fn delivery_unreadable(why: &str) -> DomainError {
    let mut error = DomainError::new("worktree_unreadable", format!(
        "Nothing was presented: Alondra could not read the task's worktree to check its validation: {why}. Fix what it says and present the result again."));
    error.subject = Some("is_final".into());
    error
}

/// The refusal of a delivery whose commits Alondra could not read: the task has no worktree of the
/// repository of one of its pull requests, or git could not read one of them.
pub(crate) fn delivery_not_read(unread: &spec_reading::DeliveryUnread) -> DomainError {
    let (pr, repository) = match unread {
        spec_reading::DeliveryUnread::NoWorktreeOf { pr, repository } => (pr, repository),
        spec_reading::DeliveryUnread::NotClean(paths) => return in_worktree(not_clean("worktree_not_clean", "Nothing was presented", paths)),
        spec_reading::DeliveryUnread::NotCheckedOut { commit, head } => return in_worktree(not_checked_out("Nothing was presented", commit, head)),
        spec_reading::DeliveryUnread::NoWorktreeAt(missing) => return in_worktree(no_worktree_at(missing)),
        spec_reading::DeliveryUnread::Commit(why) => return delivery_unreadable(why),
    };
    let mut error = DomainError::new("pr_repository_unreadable", format!(
        "Nothing was presented: pull request {pr} is of the repository {repository}, and the task needs a worktree of {repository} to deliver it: Alondra reads \
         its commit there, and asks its suites to pass when that commit turns specs on. If you made a worktree of {repository} yourself, at the pull request's branch, \
         register {pr} again with register_pr and that worktree's absolute path in worktree (and the pull request's branch in branch); \
         otherwise open one (a subagent with an isolated worktree in a checkout of {repository}). Then present the result again."));
    error.subject = Some("is_final".into());
    error
}

fn in_worktree(mut refused: DomainError) -> DomainError {
    refused.subject = Some("is_final".into());
    refused
}

/// Probata reads the files of the worktree, and `paths` of it are in no commit.
fn not_clean(code: &str, nothing: &str, paths: &[String]) -> DomainError {
    DomainError::new(code, format!(
        "{nothing}: the specs of this project are read in your worktree at the commit they are validated on, and these files of it are in no commit: {}. \
         Commit each one, or remove it if it should not be kept, and send the same call again.", paths.iter().take(20).cloned().collect::<Vec<_>>().join(", ")))
}

fn not_checked_out(nothing: &str, commit: &str, head: &str) -> DomainError {
    DomainError::new("commit_not_checked_out", format!(
        "{nothing}: the specs of this project are read in your worktree, which is at commit {head} and not at {commit}. Check out {commit} there and send the same call again."))
}

fn no_worktree_at(missing: &[spec_reading::PrCommit]) -> DomainError {
    DomainError::new("commit_not_checked_out", format!(
        "Nothing was presented: the task delivers several pull requests of one repository, and the specs of each are read in a worktree at its commit. No worktree of the task is at the commit of: {}. \
         For each one, add a worktree with `git worktree add <path> <its branch>` and register it again with register_pr, that absolute path in worktree and its branch in branch. \
         Leave the worktrees the task already has at the commits they are at. Then present the result again.",
        missing.iter().map(ToString::to_string).collect::<Vec<_>>().join("; ")))
}

fn not_read(commit: &str, unread: &ProbataUnread) -> DomainError {
    match unread {
        ProbataUnread::NotClean(paths) => not_clean("uncommitted_work", "Nothing was recorded", paths),
        ProbataUnread::NotCheckedOut { head } => not_checked_out("Nothing was recorded", commit, head),
        ProbataUnread::Failed(why) => unreadable(why),
    }
}

/// The refusal of a delivery whose commits Alondra was still reading when the time ran out. The
/// read goes on and keeps what it read, so the same call again finds most of it done: this is a
/// wait, never a verdict on the worktree.
pub(crate) fn delivery_read_timed_out(limit: std::time::Duration) -> DomainError {
    let mut error = DomainError::new("worktree_check_timed_out", format!(
        "Nothing was presented yet: reading the task's delivered commits with git took more than {} s. Send the same present_result again, \
         with the same interaction_id: it does not duplicate the card, and the second reading starts from what the first one read.",
        limit.as_secs()));
    error.subject = Some("is_final".into());
    error
}

/// The components the task's work is about: those its approved specs belong to, and those
/// whose validations a round listed; every component when it names none.
fn task_components(project: &engine::Project, task: &Task) -> BTreeSet<String> {
    let approved: BTreeSet<&str> = task.specs.approved.iter().flat_map(|approved| approved.files.keys()).map(String::as_str).collect();
    let mut named: BTreeSet<String> = project.specs().iter().filter(|spec| approved.contains(spec.path.as_str())).map(|spec| spec.component.clone()).collect();
    for item in task.validation.rounds.iter().flat_map(|round| &round.items) {
        if let Some(spec) = project.specs().iter().find(|spec| item.subject.split('/').next() == Some(spec.spec.id.as_str())) {
            named.insert(spec.component.clone());
        }
        if item.kind == ValidationKind::Suite && let Some(component) = item.subject.split('/').next() {
            named.insert(component.to_owned());
        }
    }
    if named.is_empty() {
        named = project.components().iter().map(|component| component.id.clone()).collect();
    }
    named
}

/// The files of `changed` that belong to none of the task's components nor to the specs themselves:
/// those the spec engine classifies as another component's or as nobody's, and that no component of
/// the task owns or names as an input.
fn outside(project: &engine::Project, task: &Task, changed: &[String]) -> Vec<String> {
    let names = task_components(project, task);
    let named_by_the_task = |path: &str| {
        project.components().iter().filter(|component| names.contains(&component.id))
            .any(|component| component.owns.iter().chain(&component.inputs).any(|pattern| engine::matches(pattern, path)))
    };
    let classified_inside = |path: &str| match project.classify(path) {
        engine::Coverage::Covered { component: None } => true,
        engine::Coverage::Covered { component: Some(component) } => names.contains(&component),
        _ => false,
    };
    changed.iter().filter(|path| !classified_inside(path) && !named_by_the_task(path)).cloned().collect()
}

/// Fills in a validation command what Alondra reads of the task's worktree, in place of whatever
/// its sender put there.
/// `tips` are the base branches GitHub reports for the task's open pull requests, as a delivery
/// reads them; without them the ledger is compared with the repository's own references.
pub(crate) fn stamp(domain: &dyn Runtime, readings: &CommitReadings, command: &mut Command, tips: &Tips) -> Result<(), DomainError> {
    if names_a_worktree(command) {
        use crate::locks::Poisonable as _;
        let Some(port) = domain.ports().spec_worktrees() else { return Ok(()) };
        let rules = domain.store().lock_or_exit("the domain store").protected().clone();
        let registrable = |path: &std::path::Path| rules.registrable(path).map_err(|why| why.to_string());
        return stamp_named_worktree(&*port, &registrable, &domain.state(), command);
    }
    if !matches!(command, Command::ReadyForValidation { .. } | Command::RecordValidation { .. } | Command::RecordValidations { .. } | Command::AskJudgment { .. }) {
        return Ok(());
    }
    let state = domain.state();
    let Some(port) = domain.ports().spec_worktrees() else { return Ok(()) };
    stamp_judgment(&*port, readings, &HomeImages::new(domain.home()), &state, command, tips)?;
    stamp_with(&*port, readings, &state, command, tips)
}

/// Fills in the question of a judgment the rule Probata reads of the commit the round validates,
/// with its evidence, in place of whatever its sender put there. Nothing is filled for a check no
/// person judges, and the domain refuses that question.
pub(crate) fn stamp_judgment(port: &dyn SpecWorktrees, readings: &CommitReadings, images: &dyn KeptImages, state: &DomainState, command: &mut Command, tips: &Tips) -> Result<(), DomainError> {
    let Command::AskJudgment { scope, judges, asked, head, .. } = command else { return Ok(()) };
    *asked = None;
    *head = None;
    let Scope::Task { task_id } = scope else { return Ok(()) };
    let state = state.with_details_for(task_id)?;
    let Some(task) = state.tasks.get(task_id) else { return Ok(()) };
    let Some(round) = task.validation.current().filter(|round| round.state == RoundState::Validating) else { return Ok(()) };
    let Some(root) = round_root(port, &state, task, round) else { return Ok(()) };
    let follows = followed(port, readings, &root, &state, task, round, tips);
    let at = follows.clone().unwrap_or_else(|| round.head.clone());
    let EngineReading::Probata = &*readings.read(port, &root, &at).map_err(unreadable)? else { return Ok(()) };
    let found = port.probata(&root, &at, None).map_err(|unread| not_read(&at, &unread))?;
    let files = port.commit(&root, &at).map_err(unreadable)?;
    *asked = judged_rule(&found, &*files, images, judges.trim());
    *head = follows;
    Ok(())
}

fn judged_rule(found: &ProbataReading, files: &dyn Files, images: &dyn KeptImages, subject: &str) -> Option<JudgedRule> {
    let item = found.item(subject).filter(|item| item.kind == ValidationKind::Person && !item.unrecordable())?;
    let check = found.checks.iter().find(|check| check.subject == subject)?;
    let rule = found.rules.iter().find(|rule| rule.id == check.rule)?;
    Some(JudgedRule {
        subject: item.subject,
        inputs: item.inputs,
        title: rule.title.clone(),
        steps: rule.steps.clone(),
        criteria: rule.criteria.clone(),
        evidence: captures(&check.evidence, files, images, MAX_KEPT_CAPTURES),
    })
}

/// The first `most` files of a judgment's evidence, each with the copy Alondra keeps of its image.
fn captures(evidence: &[String], files: &dyn Files, images: &dyn KeptImages, most: usize) -> Vec<DeliveredCapture> {
    evidence.iter().take(most).map(|path| DeliveredCapture { path: path.clone(), image: files.read(path).and_then(|bytes| images.keep(&bytes)) }).collect()
}

/// Whether `command` registers a pull request naming the task's worktree of its repository.
pub(crate) fn names_a_worktree(command: &Command) -> bool {
    matches!(command, Command::RegisterPr { worktree: Some(_), .. } | Command::RunSpecs { worktree: Some(_), .. })
}

fn worktree_refused(path: &str, why: &str) -> DomainError {
    let mut error = DomainError::new("pr_worktree_refused", format!(
        "Nothing was registered: {path} cannot be this task's worktree of the pull request's repository: {why}. \
         Give the path of the worktree you made of that repository, with the pull request's branch checked out, and its branch in branch."));
    error.subject = Some("worktree".into());
    error
}

/// Checks with git the worktree a node names when it registers a pull request, and puts its
/// canonical path in the command: git lists it as a linked worktree, it pushes to the pull
/// request's repository and it has the pull request's branch checked out. Whether another task
/// holds it is the domain's to say.
pub(crate) fn stamp_named_worktree(port: &dyn SpecWorktrees, registrable: &dyn Fn(&std::path::Path) -> Result<(), String>, state: &DomainState, command: &mut Command) -> Result<(), DomainError> {
    if let Command::RunSpecs { worktree: Some(path), .. } = command {
        if let Ok(top) = port.top_of(std::path::Path::new(path.as_str())) {
            *path = top.display().to_string();
        }
        return Ok(());
    }
    let Command::RegisterPr { repository, branch, worktree: Some(path), task_id, .. } = command else { return Ok(()) };
    let given = path.clone();
    let refused = |why: &str| Err(worktree_refused(&given, why));
    let Some(branch) = branch.as_deref().filter(|branch| !branch.is_empty()) else {
        return refused("the branch of the pull request is needed to check it: send it in branch");
    };
    if !given.starts_with('/') {
        return refused("it is not an absolute path");
    }
    if let Err(why) = registrable(std::path::Path::new(&given)) {
        return refused(&format!("git does not list it as a worktree ({why})"));
    }
    let canonical = match port.top_of(std::path::Path::new(&given)) {
        Ok(top) => top,
        Err(why) => return refused(&format!("it cannot be read ({why})")),
    };
    match port.is_main_checkout(&canonical) {
        Ok(false) => {}
        Ok(true) => return refused("it is the main checkout of its repository, never a task's worktree"),
        Err(why) => return refused(&format!("git cannot read it ({why})")),
    }
    let wanted = alondra_domain_model::normalize_pr_repository(repository);
    match port.origin(&canonical).map(|origin| alondra_domain_model::normalize_pr_repository(&origin)) {
        Some(origin) if origin == wanted => {}
        Some(origin) => return refused(&format!("it pushes to {origin}, not to {wanted}")),
        None => return refused(&format!("it has no origin that pushes to {wanted}")),
    }
    match port.checked_out_branch(&canonical) {
        Some(checked) if checked == branch => {}
        Some(checked) => return refused(&format!("it has {checked} checked out, not {branch}")),
        None => return refused(&format!("it has no branch checked out, not {branch}")),
    }
    let canonical = canonical.display().to_string();
    if let Some(holder) = state.worktree_held_by_other(&canonical, task_id) {
        return refused(&format!("task {} holds it", holder.0));
    }
    *path = canonical;
    Ok(())
}

pub(crate) type Tips = std::collections::BTreeMap<alondra_domain_model::PrId, spec_reading::GitHubBase>;

/// How many commits' readings stay in memory.
const KEPT_READINGS: usize = 8;

/// What the spec engine read of one commit's files: its project and its report on it, `None` when
/// the commit does not use specs, or that Probata reads them, whose results change without a commit.
pub(crate) enum EngineReading {
    Alondra(Result<Option<(engine::Project, engine::Report)>, Vec<engine::Problem>>),
    Probata,
}

impl EngineReading {
    fn of(files: &dyn Files) -> Self {
        if spec_reading::uses_probata(files) {
            return Self::Probata;
        }
        Self::Alondra(load(files).map(|project| project.map(|project| {
            let report = project.report(None);
            (project, report)
        })))
    }

    fn project(&self) -> Option<&engine::Project> {
        match self {
            Self::Alondra(Ok(Some((project, _)))) => Some(project),
            _ => None,
        }
    }
}

type Slot = Arc<std::sync::Mutex<Option<Arc<EngineReading>>>>;

/// The readings of the last commits a validation needed. A commit never changes, so one reading
/// of it serves every call; a call that needs a commit another call is reading waits for that
/// reading. A reading git could not finish is not kept.
#[derive(Default)]
pub struct CommitReadings(
    std::sync::Mutex<std::collections::VecDeque<(String, Slot)>>,
    #[cfg(test)] std::sync::Mutex<Option<std::sync::mpsc::Sender<String>>>,
);

impl CommitReadings {
    fn slot(&self, commit: &str) -> Slot {
        let mut kept = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let entry = match kept.iter().position(|(sha, _)| sha == commit) {
            Some(at) => kept.remove(at).expect("found above"),
            None => (commit.to_owned(), Slot::default()),
        };
        let slot = entry.1.clone();
        kept.push_back(entry);
        while kept.len() > KEPT_READINGS {
            kept.pop_front();
        }
        slot
    }

    fn read(&self, port: &dyn SpecWorktrees, root: &std::path::Path, commit: &str) -> Result<Arc<EngineReading>, String> {
        let slot = self.slot(commit);
        let mut held = match slot.try_lock() {
            Ok(held) => held,
            Err(std::sync::TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) => {
                self.waits(commit);
                slot.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            }
        };
        if let Some(reading) = &*held {
            return Ok(reading.clone());
        }
        let files = port.commit(root, commit)?;
        let reading = Arc::new(EngineReading::of(&*files));
        *held = Some(reading.clone());
        Ok(reading)
    }

    #[cfg(test)]
    fn waits(&self, commit: &str) {
        if let Some(told) = &*self.1.lock().unwrap() {
            let _ = told.send(format!("waits for the reading of {commit}"));
        }
    }

    #[cfg(not(test))]
    fn waits(&self, _: &str) {}
}

pub(crate) fn stamp_with(port: &dyn SpecWorktrees, readings: &CommitReadings, state: &DomainState, command: &mut Command, tips: &Tips) -> Result<(), DomainError> {
    let whole = match &*command {
        Command::ReadyForValidation { task_id, .. } | Command::RecordValidation { task_id, .. } | Command::RecordValidations { task_id, .. } => state.with_details_for(task_id)?,
        _ => std::borrow::Cow::Borrowed(state),
    };
    let state: &DomainState = &whole;
    match command {
        Command::ReadyForValidation { task_id, pull_request, head, items, scope, unpassed } => {
            head.clear();
            items.clear();
            scope.clear();
            unpassed.clear();
            let Some(root) = port.own(state, task_id) else { return Ok(()) };
            let Some(task) = state.tasks.get(task_id) else { return Ok(()) };
            let named = pull_request.as_deref().map(|named| state.open_pr_named(task, named)).transpose()?;
            let root = match named {
                Some(pr) => named_root(port, state, task, &root, pr)?,
                None => root,
            };
            if let Some(message) = state.unwritten_specs(task_id) {
                return Err(DomainError::new("specs_unwritten", message));
            }
            let left = port.uncommitted(&root).map_err(unreadable)?;
            if !left.is_empty() {
                return Err(DomainError::new("uncommitted_work", format!(
                    "Commit your work first: a validator checks a commit, and these files are not in one: {}", left.iter().take(20).cloned().collect::<Vec<_>>().join(", "))));
            }
            let commit = port.head_commit(&root).map_err(unreadable)?;
            if let Some(pr) = spec_reading::merged_in(port, state, task, &root, &commit) {
                return Err(DomainError::new("nothing_to_validate", format!(
                    "No round of validation opened: pull request {}#{} already merged {commit}, the commit your worktree is at, so nothing in it is left to validate. \
                     If your work is done, deliver with present_result. If it still lacks something, start a branch from the updated default branch, commit it there, \
                     open and register its pull request, and call ready_for_validation again.", pr.repository, pr.number)));
            }
            let reading = readings.read(port, &root, &commit).map_err(unreadable)?;
            let (project, report) = match &*reading {
                EngineReading::Probata => {
                    let base = branch_base(port, &root, state, task, &commit, named, tips)?;
                    let found = port.probata(&root, &commit, base.as_deref()).map_err(|unread| not_read(&commit, &unread))?;
                    ready_with_probata(&commit, &found)?;
                    *items = found.owed();
                    items.extend(found.rejected(task));
                    *scope = found.uncovered;
                    *head = commit;
                    return Ok(());
                }
                EngineReading::Alondra(Ok(Some((project, report)))) => (project, report),
                EngineReading::Alondra(Ok(None)) => return Err(DomainError::new("specs_disabled", "This project does not use specs: deliver with present_result as usual")),
                EngineReading::Alondra(Err(problems)) => return Err(DomainError::new("specs_unreadable", format!("The spec engine cannot read your commit: {}", problems_text(problems)))),
            };
            let uncovered: Vec<String> = report.items.iter().filter(|item| item.state == engine::State::Uncovered).map(|item| item.subject.clone()).collect();
            if !uncovered.is_empty() {
                return Err(DomainError::new("specs_uncovered", format!(
                    "No test declares these scenarios, and they are not judgments: {}. Mark the test that checks each with a `spec: <spec>/<scenario>` comment above it before asking for validation.",
                    uncovered.join(", "))));
            }
            let base = branch_base(port, &root, state, task, &commit, named, tips)?;
            let changed = base.as_ref().and_then(|base| port.changed(&root, base, &commit).ok());
            *head = commit.clone();
            *unpassed = report.items.iter().filter(|item| item.kind == engine::Kind::Suite && item.state != engine::State::Valid).map(|item| item.subject.clone()).collect();
            *items = owed_items(project, report);
            if let Some(changed) = changed {
                *scope = outside(project, task, &changed);
            }
        }
        Command::RecordValidation { task_id, subject, check: kind, inputs, listed, head, .. } => {
            inputs.clear();
            let mut fingerprints = |of: Fingerprints<'_>| *inputs = of(subject.trim(), *kind).unwrap_or_default();
            stamp_reading(port, readings, state, task_id, tips, &mut fingerprints, listed, head)?;
        }
        Command::RecordValidations { task_id, results, listed, head } => {
            results.iter_mut().for_each(|result| result.inputs.clear());
            let mut fingerprints = |of: Fingerprints<'_>| for result in results.iter_mut() {
                result.inputs = of(result.subject.trim(), result.kind).unwrap_or_default();
            };
            stamp_reading(port, readings, state, task_id, tips, &mut fingerprints, listed, head)?;
        }
        _ => {}
    }
    Ok(())
}

/// The fingerprint a reading gives a subject and a kind of validation.
type Fingerprints<'a> = &'a dyn Fn(&str, ValidationKind) -> Option<String>;

/// Why a commit Probata reads opens no round: its specs cannot be read, a rule has no test, or a
/// test has not passed.
fn ready_with_probata(commit: &str, found: &ProbataReading) -> Result<(), DomainError> {
    if !found.problems.is_empty() {
        return Err(DomainError::new("specs_unreadable", format!("Probata cannot read your commit: {}", found.problems_text())));
    }
    let untested = found.untested();
    if !untested.is_empty() {
        return Err(DomainError::new("specs_uncovered", format!(
            "No test proves these rules with the method they ask for: {}. Mark the test that proves each with a `spec: <component>/<rule> [<method>]` comment, \
             and declare the method's runner in probata.toml if it has none, before asking for validation.", untested.join(", "))));
    }
    let unrecordable = found.unrecordable();
    if !unrecordable.is_empty() {
        return Err(DomainError::new("check_unrecordable", format!(
            "No round of validation opened: nothing can be recorded for these checks because a file they read is missing or unreadable (an evidence file that matches nothing, a missing asset or code): {}. \
             Restore what they read, commit, and call ready_for_validation again.", unrecordable.join(", "))));
    }
    let left = found.not_passed();
    if !left.is_empty() {
        return Err(DomainError::new("suites_not_passed", format!(
            "No round of validation opened: these tests hold no pass at their current fingerprint on {commit}. Run `alondra spec run` on this commit and call ready_for_validation again: \
             the command shares the results, so there is nothing to commit. A test that fails has no pass, and a file it rests on that changed after its run leaves it stale.\n{}",
            left.iter().map(|check| format!("- {check}")).collect::<Vec<_>>().join("\n"))));
    }
    Ok(())
}

/// The worktree the pull request `pr` its agent names is validated in, or why it cannot be.
fn named_root(port: &dyn SpecWorktrees, state: &DomainState, task: &Task, own: &std::path::Path, pr: &alondra_domain_model::PullRequest) -> Result<PathBuf, DomainError> {
    let named = format!("{}#{}", pr.repository, pr.number);
    if !spec_reading::of_own_repository(port, own, pr) {
        return Err(DomainError::new("pr_of_other_repository", format!(
            "No round of validation opened: {named} is of another repository than this task's, and a round validates the task's own. In the task's worktree of {}, \
             run `alondra spec run` and write each judgment with `alondra spec record`: the delivery reads them there.", pr.repository)));
    }
    spec_reading::worktree_of_pr(port, state, &task.id, own, pr).ok_or_else(|| DomainError::new("commit_not_checked_out", format!(
        "No round of validation opened: no worktree of this task has the branch of {named} checked out{}. Add one with `git worktree add <path> <its branch>`, register {named} again \
         with register_pr, that absolute path in worktree and its branch in branch, and call ready_for_validation again. Leave the main worktree on its branch.",
        pr.branch.as_deref().map(|branch| format!(" ({branch})")).unwrap_or_default())))
}

/// Where the commit `round` validates is read: the worktree of its pull request, or the task's own
/// when it names none or none is on it.
fn round_root(port: &dyn SpecWorktrees, state: &DomainState, task: &Task, round: &alondra_domain_model::ValidationRound) -> Option<PathBuf> {
    let own = port.own(state, &task.id)?;
    let pr = round.pr.as_ref().and_then(|id| state.pull_requests.get(id));
    Some(pr.and_then(|pr| spec_reading::worktree_of_pr(port, state, &task.id, &own, pr)).unwrap_or(own))
}

/// Where Alondra writes the judgment the user gave of `asked`: the worktree of the last round that
/// listed it as the card showed it, or the task's own when none did.
pub(crate) fn judged_root(port: &dyn SpecWorktrees, state: &DomainState, task: &Task, asked: &alondra_domain_model::person_judgment::AskedJudgment) -> Option<PathBuf> {
    match task.validation.rounds.iter().rev().find(|round| round.lists_judgment(&asked.subject, &asked.inputs)) {
        Some(round) => round_root(port, state, task, round),
        None => port.own(state, &task.id),
    }
}

/// The worktree the open round of `task_id` is validated in when it is not the task's own: its
/// agent runs, judges and writes the ledger there.
pub(crate) fn elsewhere(domain: &dyn Runtime, task_id: &TaskId) -> Option<PathBuf> {
    let port = domain.ports().spec_worktrees()?;
    let state = domain.state();
    elsewhere_with(&*port, &state, state.tasks.get(task_id)?)
}

fn elsewhere_with(port: &dyn SpecWorktrees, state: &DomainState, task: &Task) -> Option<PathBuf> {
    let round = state.merged_work_round(task).or_else(|| task.validation.current().filter(|round| round.state.open()))?;
    round_root(port, state, task, round).filter(|root| port.own(state, &task.id).as_ref() != Some(root))
}

/// Reads the commit the open round validates once, or the one the worktree is at when the round
/// says what merged work lacks, and gives `fingerprints` those of that
/// reading so every result of a call takes its fingerprint from the same reading.
#[allow(clippy::too_many_arguments)]
fn stamp_reading(port: &dyn SpecWorktrees, readings: &CommitReadings, state: &DomainState, task_id: &TaskId, tips: &Tips,
    fingerprints: &mut dyn FnMut(Fingerprints<'_>), listed: &mut Option<Vec<alondra_domain_model::ValidationItem>>, head: &mut Option<String>) -> Result<(), DomainError> {
    *listed = None;
    *head = None;
    let Some(task) = state.tasks.get(task_id) else { return Ok(()) };
    let merged = state.merged_work_round(task);
    let Some(round) = merged.or_else(|| task.validation.current().filter(|round| round.state == RoundState::Validating)) else { return Ok(()) };
    let Some(root) = round_root(port, state, task, round) else { return Ok(()) };
    let follows = match merged {
        Some(_) => Some(port.head_commit(&root).map_err(unreadable)?),
        None => followed(port, readings, &root, state, task, round, tips),
    };
    let at = follows.clone().unwrap_or_else(|| round.head.clone());
    let reading = readings.read(port, &root, &at).map_err(unreadable)?;
    if let EngineReading::Probata = &*reading {
        let found = port.probata(&root, &at, None).map_err(|unread| not_read(&at, &unread))?;
        fingerprints(&|subject, kind| found.fingerprint(subject, kind));
        *head = follows;
        return Ok(());
    }
    if let EngineReading::Alondra(Ok(Some((project, report)))) = &*reading {
        fingerprints(&|subject, kind| project.fingerprint(subject, kind.engine()?));
        if follows.is_some() {
            *head = follows;
            return Ok(());
        }
        *listed = Some(owed_items(project, report));
    }
    Ok(())
}

/// The commit the validator's worktree is on when the round follows it there: it brought in files
/// from the base, and differs from the commit the implementer handed over only by those and by the
/// ledgers, as the delivery compares them. A commit that only adds the ledger is not followed. What
/// is owed there is not read: its ledger may already hold the round's entries, so the round keeps
/// its items and each takes the fingerprint recorded on that commit. `None` keeps the round's
/// commit, also when anything cannot be read.
fn followed(port: &dyn SpecWorktrees, readings: &CommitReadings, root: &std::path::Path, state: &DomainState, task: &Task, round: &alondra_domain_model::ValidationRound, tips: &Tips) -> Option<String> {
    let commit = port.head_commit(root).ok().filter(|commit| *commit != round.implemented)?;
    let ledgers: Vec<String> = match &*readings.read(port, root, &commit).ok()? {
        EngineReading::Probata => vec![spec_reading::DONE_CHECK_LEDGER.to_owned()],
        read => vec![spec_reading::ledger_dir(read.project()?), spec_reading::DONE_CHECK_LEDGER.to_owned()],
    };
    let own = round.pr.as_ref().and_then(|id| state.pull_requests.get(id))
        .or_else(|| state.open_prs(task).find(|pr| spec_reading::of_own_repository(port, root, pr)));
    let tip = match own.and_then(|pr| tips.get(&pr.id)) {
        Some(github) => github.tip.clone(),
        None => port.base_commit(root, &commit).ok()?,
    };
    let brought = !spec_reading::changed_since_handed(port, root, &round.implemented, &commit, None, &ledgers).ok()?.is_empty();
    let own = spec_reading::changed_since_handed(port, root, &round.implemented, &commit, Some(&tip), &ledgers).ok()?;
    (brought && own.is_empty()).then_some(commit)
}

/// The commit the files the branch changed are counted from, as the delivery of `commit` counts them. With
/// an open pull request, where `commit` leaves the tip GitHub reports for that pull request's base
/// branch; until Alondra has that tip, where it leaves the head of the open pull request it is
/// stacked on when it targets that task's branch, and the default branch otherwise. Without one,
/// the delivery reads the worktree, so where `commit` leaves the repository's default branch.
/// A tip GitHub reports that this worktree lacks is fetched; when it still shares no history with
/// `commit`, the answer is a refusal, never a missing base, which would count every file as changed.
fn branch_base(port: &dyn SpecWorktrees, root: &std::path::Path, state: &DomainState, task: &Task, commit: &str, named: Option<&alondra_domain_model::PullRequest>, tips: &Tips) -> Result<Option<String>, DomainError> {
    let open: Vec<&alondra_domain_model::PullRequest> = state.open_prs(task).filter(|pr| spec_reading::of_own_repository(port, root, pr)).collect();
    let Some(pr) = named.or_else(|| open.iter().find(|pr| pr.head == commit).or(open.first()).copied()) else {
        return Ok(port.base_commit(root, commit).ok());
    };
    if let Some(github) = tips.get(&pr.id) {
        let found = port.commit(root, &github.tip).map_err(|why| why.to_string()).and_then(|_| port.merge_base(root, commit, &github.tip));
        return found.map(Some).map_err(|why| DomainError::new("base_missing", format!(
            "Alondra could not compare your commit with {} ({}): {why}. Bring it in with `git fetch origin {}` (then rebase on it) and call again.", github.branch, github.tip, github.branch)));
    }
    let upstream = task.stack.as_ref()
        .filter(|stack| state.tasks.get(&stack.upstream_task).is_some_and(|up| up.worktrees.values().any(|worktree| worktree.branch.as_deref() == Some(pr.base.as_str()))))
        .and_then(|stack| state.pull_requests.get(&stack.pr_id))
        .filter(|up| up.state == alondra_domain_model::PrState::Open);
    Ok(match upstream {
        Some(up) => port.merge_base(root, commit, &up.head).ok(),
        None => port.base_commit(root, commit).ok(),
    })
}

/// What Alondra reads before a final delivery of `task_id`: the commits it carries, for the
/// domain's guard to decide on.
pub(crate) fn read_delivery(domain: &dyn Runtime, state: &DomainState, task_id: &TaskId, targets: &[DeliveryTarget], tips: &std::collections::BTreeMap<alondra_domain_model::PrId, spec_reading::GitHubBase>) -> Result<Vec<CommitReading>, spec_reading::DeliveryUnread> {
    let Some(port) = domain.ports().spec_worktrees() else { return Ok(vec![]) };
    spec_reading::read_delivery(&*port, state, task_id, targets, tips)
}

/// What the delivery `delivery` of `task_id` shows of its specs, read from the commit it
/// delivers. A commit that cannot be read never stops the delivery: the log says why.
pub(crate) fn delivered(domain: &dyn Runtime, state: &DomainState, task_id: &TaskId, delivery: &InteractionId) -> Option<DeliveredValidation> {
    let port = domain.ports().spec_worktrees()?;
    delivered_with(&*port, &HomeImages::new(domain.home()), state, task_id, delivery)
        .unwrap_or_else(|why| {
            log!("{}", not_kept(task_id, delivery, &why));
            None
        })
}

fn not_kept(task_id: &TaskId, delivery: &InteractionId, why: &str) -> String {
    format!("{delivery} of {task_id}: what it shows of its specs could not be read for its card: {why}")
}

/// What a delivery of a gated task shows, whoever presents it; `None` when there is nothing to
/// show of it.
pub(crate) fn delivered_with(port: &dyn SpecWorktrees, images: &dyn KeptImages, state: &DomainState, task_id: &TaskId, delivery: &InteractionId) -> Result<Option<DeliveredValidation>, String> {
    let whole = state.with_details_for(task_id).map_err(|error| error.message)?;
    let state: &DomainState = &whole;
    let Some(task) = state.tasks.get(task_id).filter(|task| task.gated()) else { return Ok(None) };
    let Some(root) = port.own(state, task_id) else {
        return if task.validation.rounds.is_empty() { Ok(None) } else { Err("the task has no worktree".into()) };
    };
    let own = |pr: &&alondra_domain_model::PullRequest| task.validation.reading_of(&pr.head, false).is_none_or(|reading| reading.repository.is_none());
    let head = match state.open_prs(task).find(own) {
        Some(pr) => pr.head.clone(),
        None => port.head_commit(&root)?,
    };
    let merged = merged_commit(port, state, task, &root, &head);
    let head = merged.as_ref().map_or(head, |(merged, _)| merged.clone());
    let root = spec_reading::worktree_at(port, state, task_id, &root, &head);
    let base = match merged.and_then(|(_, base)| base) {
        Some(base) => base,
        None => port.base_commit(&root, &head)?,
    };
    shown_at(port, images, state, task, delivery, &Commit { root, head, base })
}

/// The commit a pull request of `task` merged with `commit` in its history, and the base Alondra
/// read for it when it was delivered: a worktree left at an earlier commit shows what was merged,
/// never a draft of it.
fn merged_commit(port: &dyn SpecWorktrees, state: &DomainState, task: &Task, root: &std::path::Path, commit: &str) -> Option<(String, Option<String>)> {
    let merged = spec_reading::merged_in(port, state, task, root, commit)?.merged_head.clone()?;
    let base = task.validation.reading_of(&merged, false).and_then(|reading| reading.base.clone());
    Some((merged, base))
}

/// A delivered commit, where to read it and the commit it is compared with.
struct Commit {
    root: PathBuf,
    head: String,
    base: String,
}

fn shown_at(port: &dyn SpecWorktrees, images: &dyn KeptImages, state: &DomainState, task: &Task, delivery: &InteractionId, commit: &Commit) -> Result<Option<DeliveredValidation>, String> {
    let Commit { root, head, base } = commit;
    let files = port.commit(root, head)?;
    if spec_reading::uses_probata(&*files) {
        let found = port.probata(root, head, Some(base)).map_err(|unread| unread.to_string())?;
        if !found.problems.is_empty() {
            return Err(found.problems_text());
        }
        let mut shown = shown_by_probata(&found, &*files, images, state, task, delivery, head);
        if task.validation.rounds.is_empty() && shown.specs.is_empty() {
            return Ok(None);
        }
        let ask = ProbataMapAsk { head: head.clone(), base: base.clone(), states: true, ..Default::default() };
        match crate::spec_checks::read_map(port, images, root, &ask, &SpecFiles::new(), &SpecFiles::new()) {
            Ok(map) => shown.probata = Some(Box::new(map)),
            Err(error) => return Err(error.message),
        }
        return Ok(Some(shown));
    }
    let Some(project) = load(&*files).map_err(|problems| problems_text(&problems))? else { return Ok(None) };
    let report = project.report(None);
    let changed = port.changed(root, base, head)?;
    let base_files = port.commit(root, base)?;
    let mut shown = snapshot(&project, &report, state, &task.id, delivery, head, &changed);
    if task.validation.rounds.is_empty() && shown.specs.iter().all(|spec| spec.scenarios.is_empty()) {
        return Ok(None);
    }
    keep_shown(&mut shown, &*files, &*base_files, images);
    let titles: std::collections::BTreeMap<&str, &str> = project.decisions().iter().map(|decision| (decision.id.as_str(), decision.title.as_str())).collect();
    for spec in &mut shown.specs {
        let cited = project.specs().iter().find(|loaded| loaded.path == spec.path).into_iter().flat_map(|loaded| &loaded.spec.decisions);
        spec.decisions = cited.filter_map(|id| Some((id.clone(), titles.get(id.as_str())?.to_string()))).collect();
    }
    Ok(Some(shown))
}

/// What the delivery's card shows of specs Probata reads: each spec file with a rule the user
/// approved or a round listed, and each of its rules with its checks, its tests and what was judged
/// of it.
fn shown_by_probata(found: &ProbataReading, files: &dyn Files, images: &dyn KeptImages, state: &DomainState, task: &Task, delivery: &InteractionId, head: &str) -> DeliveredValidation {
    let listed: BTreeSet<&str> = task.validation.rounds.iter().flat_map(|round| &round.items).map(|item| item.subject.as_str()).collect();
    let touched: BTreeSet<&str> = found.checks.iter().filter(|check| listed.contains(check.subject.as_str())).map(|check| check.rule.as_str()).collect();
    let approved = |path: &str| task.specs.approved.as_ref().is_some_and(|approved| approved.files.contains_key(path));
    let mut specs: Vec<DeliveredSpec> = vec![];
    let mut kept = 0;
    let shown: BTreeSet<&str> = found.rules.iter().filter(|rule| approved(&rule.path) || touched.contains(rule.id.as_str())).map(|rule| rule.path.as_str()).collect();
    for rule in found.rules.iter().filter(|rule| shown.contains(rule.path.as_str())) {
        let checks: Vec<_> = found.checks.iter().filter(|check| check.rule == rule.id && check.kind != ProbataKind::Manual).collect();
        let method = |subject: &str| subject.strip_prefix(&rule.id).map(|rest| rest.trim().trim_matches(['[', ']']).to_owned()).unwrap_or_default();
        let states = checks.iter().map(|check| (match check.kind {
            ProbataKind::Composition => "composition".to_owned(),
            ProbataKind::Judgment => format!("judged:{}", method(&check.subject)),
            _ => format!("check:{}", method(&check.subject)),
        }, match (check.state, check.kind) {
            (ProbataState::Valid, _) => "valid",
            (ProbataState::Unmet, _) => "unmet",
            (ProbataState::Pending, ProbataKind::Untested) => "uncovered",
            (ProbataState::Pending, _) => "missing",
        }.to_owned())).collect();
        let judgments: Vec<_> = checks.iter().filter(|check| check.kind == ProbataKind::Judgment).collect();
        let verdicts = checks.iter().filter_map(|check| {
            let item = found.item(&check.subject).filter(|item| item.kind.judgment())?;
            let record = state.validation_record(&task.id, &item.subject, item.kind, &item.inputs)?;
            let evidence = if record.evidence.is_empty() { &check.evidence } else { &record.evidence };
            let captures = captures(evidence, files, images, MAX_KEPT_CAPTURES - kept);
            kept += captures.len();
            Some(DeliveredVerdict { kind: item.kind, verdict: record.verdict, reasoning: record.reasoning.clone(), nearest_wrong: None, evidence: evidence.clone(), captures })
        }).collect();
        let scenario = DeliveredScenario {
            id: rule.id.clone(),
            title: rule.title.clone(),
            steps: rule.steps.clone(),
            states,
            tests: rule.tests.iter().map(|(path, line)| DeclaringTest { path: path.clone(), line: *line, name: None, suites: vec![] }).collect(),
            judged: (!judgments.is_empty()).then(|| if judgments.iter().any(|check| !check.evidence.is_empty()) { "capture" } else { "judged" }.to_owned()),
            verdicts,
        };
        match specs.iter_mut().find(|spec| spec.path == rule.path) {
            Some(spec) => spec.scenarios.push(scenario),
            None => {
                let component = rule.id.split('/').next().unwrap_or_default().to_owned();
                let id = if specs.iter().any(|spec| spec.id == component) { rule.path.clone() } else { component.clone() };
                specs.push(DeliveredSpec { id, path: rule.path.clone(), title: component, scenarios: vec![scenario], source: None, base: None, parts: Default::default(), base_parts: Default::default(), decisions: Default::default() });
            }
        }
    }
    DeliveredValidation { delivery: delivery.clone(), head: head.to_owned(), specs, suites: vec![], outside: vec![], ignored: 0, sections: vec![], probata: None }
}

/// The standing deliveries whose card has nothing of their specs to show although there is
/// something: of a task that had a validation round, or one Alondra presented itself.
fn without_evidence(state: &DomainState) -> impl Iterator<Item = (&Task, &Interaction)> {
    state.tasks.values().filter_map(|task| lacking(state, task))
}

fn lacking<'a>(state: &'a DomainState, task: &'a Task) -> Option<(&'a Task, &'a Interaction)> {
    let delivery = state.interactions.get(task.final_presentation.as_ref()?)?;
    let missing = task.gated()
        && !delivery.withdrawn
        && matches!(delivery.payload, InteractionPayload::Delivery { is_final: true, .. })
        && (!task.validation.rounds.is_empty() || presented_by_alondra(delivery))
        && task.validation.delivered(&delivery.id).is_none();
    missing.then_some((task, delivery))
}

fn presented_by_alondra(delivery: &Interaction) -> bool {
    delivery.system_card == Some(SystemCard::OpenPrDelivery)
}

/// The evidence of a delivery already stored, read from the commit it delivered and compared with
/// the base Alondra read for it then, joined with the validations saved for its task.
fn recovered(port: &dyn SpecWorktrees, images: &dyn KeptImages, state: &DomainState, task: &Task, delivery: &Interaction) -> Result<Option<DeliveredValidation>, String> {
    let InteractionPayload::Delivery { targets, .. } = &delivery.payload else { return Ok(None) };
    let pull_request = targets.iter().find_map(|target| match target {
        DeliveryTarget::PullRequest { head, .. } => Some(head.as_str()),
        _ => None,
    });
    let reading = match pull_request {
        Some(head) => task.validation.reading_of(head, false),
        None => task.validation.readings.iter().rev().find(|reading| reading.worktree),
    }.ok_or("Alondra keeps no reading of the delivered commit")?;
    if !reading.specs {
        return Ok(None);
    }
    let base = reading.base.clone().ok_or("the reading of the delivered commit has no base")?;
    let root = port.repository(state, &task.id).ok_or("neither the task's worktree nor its repository is on this Mac")?;
    let merged = reading.merged.as_ref().and_then(|_| merged_commit(port, state, task, &root, &reading.commit));
    let (head, base) = match merged {
        Some((head, delivered_base)) => (head, delivered_base.unwrap_or(base)),
        None => (reading.commit.clone(), base),
    };
    shown_at(port, images, state, task, &delivery.id, &Commit { root, head, base })
}

/// The deliveries without their evidence a pass has to read: every one when Alondra starts,
/// afterwards the ones Alondra presents itself, each once while it runs.
fn due<'a>(state: &'a DomainState, starting: bool, tried: &'a BTreeSet<InteractionId>) -> impl Iterator<Item = (&'a Task, &'a Interaction)> {
    without_evidence(state).filter(move |(_, delivery)| (starting || presented_by_alondra(delivery)) && !tried.contains(&delivery.id))
}

/// What a pass does with a delivery it read.
enum Kept {
    Evidence(DeliveredValidation),
    Nothing,
    /// The log line that names the delivery and why it could not be read.
    Unreadable(String),
}

fn kept(task_id: &TaskId, delivery: &InteractionId, read: Result<Option<DeliveredValidation>, String>) -> Kept {
    match read {
        Ok(Some(validation)) => Kept::Evidence(validation),
        Ok(None) => Kept::Nothing,
        Err(why) => Kept::Unreadable(not_kept(task_id, delivery, &why)),
    }
}

fn recover_pass(port: &dyn SpecWorktrees, images: &dyn KeptImages, state: &DomainState, starting: bool, tried: &mut BTreeSet<InteractionId>) -> Vec<(TaskId, InteractionId, Result<Option<DeliveredValidation>, String>)> {
    let mut read: Vec<_> = due(state, starting, tried)
        .map(|(task, delivery)| (task.id.clone(), delivery.id.clone(), recovered(port, images, state, task, delivery)))
        .collect();
    if starting {
        read.extend(released_without_evidence(state).into_iter().map(|(task_id, delivery, whole)| {
            let read = whole.and_then(|whole| {
                let (task, card) = lacking(&whole, &whole.tasks[&task_id]).expect("only tasks lacking their evidence are kept");
                recovered(port, images, &whole, task, card)
            });
            (task_id, delivery, read)
        }));
    }
    tried.extend(read.iter().map(|(_, delivery, _)| delivery.clone()));
    read
}

/// The ended tasks whose details are on disk only and whose delivery lacks its evidence, each
/// with its delivery and the state that holds its details back in memory.
fn released_without_evidence(state: &DomainState) -> Vec<(TaskId, InteractionId, Result<DomainState, String>)> {
    state.ended_details.released()
        .filter_map(|task_id| Some((task_id, state.tasks.get(task_id)?.final_presentation.clone()?)))
        .filter_map(|(task_id, delivery)| match state.with_details_of([task_id]) {
            Ok(whole) => whole.tasks.get(task_id).and_then(|task| lacking(&whole, task)).is_some()
                .then(|| (task_id.clone(), delivery, Ok(whole.into_owned()))),
            Err(error) => Some((task_id.clone(), delivery, Err(error.message))),
        })
        .collect()
}

/// Whether a pass over the deliveries without their evidence is due: always when Alondra starts,
/// because the deliveries of ended tasks whose details are on disk only are found by reading them
/// back; afterwards when one in memory is due.
fn pass_due(state: &DomainState, starting: bool, tried: &BTreeSet<InteractionId>) -> bool {
    starting || due(state, starting, tried).next().is_some()
}

/// Keeps the evidence of every delivery that lacks it, from when Alondra starts.
pub async fn keep_missing_evidence(domain: Arc<dyn Runtime>) {
    let mut changed = domain.subscribe();
    let mut tried = BTreeSet::new();
    let mut starting = true;
    loop {
        if pass_due(&domain.state(), starting, &tried) {
            let reading = domain.clone();
            let mut passed = std::mem::take(&mut tried);
            let pass = alondra_core::clock::spawn_blocking_unwatched(move || {
                let Some(port) = reading.ports().spec_worktrees() else { return passed };
                let images = HomeImages::new(reading.home());
                for (task_id, delivery, read) in recover_pass(&*port, &images, &reading.state(), starting, &mut passed) {
                    match kept(&task_id, &delivery, read) {
                        Kept::Evidence(validation) => record_delivered(&*reading, &task_id, &delivery, validation),
                        Kept::Nothing => {}
                        Kept::Unreadable(said) => log!("{said}"),
                    }
                }
                passed
            });
            match pass.await {
                Ok(passed) => tried = passed,
                Err(error) => {
                    log!("the pass over the deliveries without their evidence stopped: {error}");
                    return;
                }
            }
        }
        starting = false;
        if changed.changed().await.is_err() {
            return;
        }
    }
}

/// The most bytes of evidence one delivery keeps.
const MAX_KEPT_CAPTURES: usize = 128;

/// Adds what the card draws of the delivered commit: each spec's file and parts, on it and on its
/// base, and a copy of each capture a judgment rests on.
fn keep_shown(shown: &mut DeliveredValidation, head: &dyn Files, base: &dyn Files, images: &dyn KeptImages) {
    let text = |files: &dyn Files, path: &str| files.read(path).and_then(|bytes| String::from_utf8(bytes).ok());
    let parts = |files: &dyn Files, path: &str, source: Option<&str>| {
        let spec = source.and_then(|source| engine::read_spec(path, source.as_bytes()).ok());
        spec.map(|spec| specs::citations(path, &spec)).unwrap_or_default().into_iter()
            .filter_map(|part| specs::content_of(files, &part, images).map(|content| (part, content)))
            .collect()
    };
    let paths = head.paths();
    let mut kept = 0;
    for spec in &mut shown.specs {
        spec.source = text(head, &spec.path);
        spec.base = text(base, &spec.path);
        spec.parts = parts(head, &spec.path, spec.source.as_deref());
        spec.base_parts = parts(base, &spec.path, spec.base.as_deref());
        let read = spec.source.as_deref().and_then(|source| engine::read_spec(&spec.path, source.as_bytes()).ok());
        for scenario in &mut spec.scenarios {
            let pattern = read.as_ref().and_then(|read| read.scenarios.iter().find(|known| scenario.id.rsplit('/').next() == Some(known.id.as_str())))
                .and_then(|known| known.judgment.as_ref()?.pattern.clone());
            for verdict in scenario.verdicts.iter_mut().filter(|verdict| verdict.kind == ValidationKind::Judged) {
                let looked: Vec<String> = match (&verdict.evidence[..], &pattern) {
                    ([], Some(pattern)) => paths.iter().filter(|path| engine::matches(pattern, path)).take(MAX_KEPT_CAPTURES).cloned().collect(),
                    (evidence, _) => evidence.to_vec(),
                };
                for path in looked {
                    if kept == MAX_KEPT_CAPTURES {
                        break;
                    }
                    kept += 1;
                    let image = head.read(&path).and_then(|bytes| images.keep(&bytes));
                    verdict.captures.push(DeliveredCapture { path, image });
                }
            }
        }
    }
}

/// What the delivery's card shows of its specs: each spec the task's work is about, each scenario
/// with the engine's state of its validations, the tests that declare it and what the validator
/// said of its judgments; the suites; the files outside its components; the reference it changed.
fn snapshot(project: &engine::Project, report: &engine::Report, state: &DomainState, task_id: &TaskId, delivery: &InteractionId, head: &str, changed: &[String]) -> DeliveredValidation {
    let task = &state.tasks[task_id];
    let names = task_components(project, task);
    let state_of = |subject: &str, kind: engine::Kind| report.items.iter().find(|item| item.subject == subject && item.kind == kind).map(|item| item.state.as_str().to_owned());
    let mut suites = vec![];
    for component in project.components().iter().filter(|component| names.contains(&component.id)) {
        for suite in &component.suites {
            let id = format!("{}/{}", component.id, suite.id);
            let record = project.fingerprint(&id, engine::Kind::Suite).and_then(|inputs| state.validation_record(task_id, &id, ValidationKind::Suite, &inputs));
            suites.push(DeliveredSuite { state: state_of(&id, engine::Kind::Suite).unwrap_or_else(|| "valid".into()), verdict: record.map(|r| r.verdict), output: record.and_then(|r| r.output.clone()), id });
        }
    }
    let specs = project.specs().iter().filter(|spec| names.contains(&spec.component)).map(|loaded| {
        let scenarios = loaded.spec.scenarios.iter().map(|scenario| {
            let id = format!("{}/{}", loaded.spec.id, scenario.id);
            let states = [engine::Kind::Passes, engine::Kind::Adequate, engine::Kind::Judged].into_iter()
                .filter_map(|kind| state_of(&id, kind).map(|state| (kind.as_str().to_owned(), state)))
                .collect();
            let component = project.components().iter().find(|c| c.id == loaded.component);
            let tests = project.markers().iter().filter(|marker| marker.scenario == id).map(|marker| DeclaringTest {
                path: marker.path.clone(),
                line: marker.line,
                name: marker.test.clone(),
                suites: component.into_iter().flat_map(|c| c.suites.iter().filter(|s| s.tests.iter().any(|pattern| engine::matches(pattern, &marker.path))).map(move |s| format!("{}/{}", c.id, s.id))).collect(),
            }).collect();
            let verdicts = [ValidationKind::Adequate, ValidationKind::Judged].into_iter().filter_map(|kind| {
                let inputs = project.fingerprint(&id, kind.engine()?)?;
                let record = state.validation_record(task_id, &id, kind, &inputs)?;
                Some(DeliveredVerdict { kind, verdict: record.verdict, reasoning: record.reasoning.clone(), nearest_wrong: record.nearest_wrong.clone(), evidence: record.evidence.clone(), captures: vec![] })
            }).collect();
            DeliveredScenario {
                title: scenario.title.clone(),
                steps: scenario.steps.iter().map(|step| format!("{} {}", step.keyword.as_str(), step.text)).collect(),
                states,
                tests,
                judged: scenario.judgment.as_ref().map(|judgment| match judgment.evidence {
                    engine::EvidenceKind::None => "judged".to_owned(),
                    other => other.as_str().to_owned(),
                }),
                verdicts,
                id,
            }
        }).collect();
        DeliveredSpec { id: loaded.spec.id.clone(), path: loaded.path.clone(), title: loaded.spec.title.clone(), scenarios, source: None, base: None, parts: Default::default(), base_parts: Default::default(), decisions: Default::default() }
    }).collect();
    let sections = project.sections().iter().filter(|section| changed.contains(&section.path))
        .map(|section| DeliveredSection { id: section.id.clone(), path: section.path.clone(), text: section.text.clone() })
        .collect();
    let ignored = changed.iter().filter(|path| project.classify(path) == engine::Coverage::Ignored).count() as u32;
    DeliveredValidation { delivery: delivery.clone(), head: head.to_owned(), specs, suites, outside: vec![], ignored, sections, probata: None }
}

/// Keeps what Alondra read of a commit of the task, for the domain's guard of its delivery.
/// A reading the task already holds changes nothing, so the revision stays where it was: the id
/// names the reading itself, or the next reading of the same commit at that revision (the
/// worktree's after the pull request's, or a new base) would reuse the first one's id. A refusal
/// is the journal's, never a worktree git could not read.
pub(crate) fn record_reading(domain: &dyn Runtime, task_id: &TaskId, reading: CommitReading) -> Result<(), DomainError> {
    use alondra_engine_ports::journal::IntoDomainError as _;
    use sha2::Digest as _;
    let state = domain.state();
    let digest = sha2::Sha256::digest(serde_json::to_vec(&reading).map_err(|_| DomainError::new("invalid_input", "A reading Alondra could not encode"))?);
    let digest: String = digest[..12].iter().map(|byte| format!("{byte:02x}")).collect();
    let envelope = alondra_domain_model::CommandEnvelope {
        protocol_version: alondra_domain_model::PROTOCOL_VERSION,
        data_epoch: state.data_epoch.clone(),
        command_id: format!("commit-reading-{}-{}-{}-{digest}", task_id.0, reading.commit, state.revision).into(),
        expected_revision: state.revision,
        command: Command::RecordCommitReading { task_id: task_id.clone(), reading },
    };
    domain.execute_as_system(envelope.clone()).map(|_| ()).map_err(|error| error.into_domain_error(&envelope))
}

/// Keeps what the validator's delivery showed of its specs for its card. A card without it says
/// its evidence is not available, so a failure here never stops the delivery.
pub(crate) fn record_delivered(domain: &dyn Runtime, task_id: &TaskId, delivery: &InteractionId, validation: DeliveredValidation) {
    let state = domain.state();
    let envelope = alondra_domain_model::CommandEnvelope {
        protocol_version: alondra_domain_model::PROTOCOL_VERSION,
        data_epoch: state.data_epoch.clone(),
        command_id: format!("delivered-validation-{}", delivery.0).into(),
        expected_revision: state.revision,
        command: Command::RecordDeliveredValidation { task_id: task_id.clone(), validation },
    };
    if let Err(error) = domain.execute_as_system(envelope) {
        log!("{delivery}: its validation could not be kept for its card: {error}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alondra_domain_model::validation::RoundItem;
    use alondra_domain_model::{AmendmentState, Author, CardKind, CardSpec, Deliverer, DeliveryCheck, ExecutionRole, PullRequest, Recipient, SpecFiles, TaskRun, TaskState, ValidationRecord, ValidationRound, ValidationState, ValidationVerdict};
    use alondra_domain_model::specs::{Files, NoImages};
    use alondra_domain_model::{DeliveredScenario, DeliveredSpec, DeliveredVerdict};
    use alondra_engine_ports::spec_worktrees::FileBytes;
    use alondra_engine_ports::spec_worktrees::SpecSource;
    use std::path::Path;
    use std::collections::{BTreeMap, BTreeSet};
    use std::path::PathBuf;
    use std::sync::Mutex;

    #[test]
    fn a_read_that_ran_out_of_time_is_a_wait_to_send_again_never_an_unreadable_worktree() {
        let refused = delivery_read_timed_out(std::time::Duration::from_secs(60));
        assert_eq!(refused.code, "worktree_check_timed_out");
        assert!(refused.message.contains("same interaction_id"), "{}", refused.message);
    }

    const SETTINGS: &str = "format = 1\n\n[specs]\nenabled = true\n";
    const BOUNDARY: &str = "id = \"billing\"\nowns = [\"crates/billing/**\"]\n\n[[suite]]\nid = \"unit\"\nrun = [\"true\"]\ntests = [\"crates/billing/tests/*.rs\"]\n";
    const FEATURE: &str = "@spec:billing.partial\nFeature: Partial refunds\n\n  @id:part\n  Scenario: Part of an order\n    Given a paid order of 30 EUR\n    When 10 EUR are refunded\n    Then the customer receives 10 EUR\n\n  @id:alone @boundary:dependencies\n  Scenario: Billing uses no other component\n    Given the billing crate\n    When its dependencies are listed\n    Then none is another component\n";
    const TESTS: &str = "// spec: billing.partial/part\n#[test]\nfn part() { assert_eq!(refund(30, 10), 10); }\n\n// spec: billing.partial/alone\n#[test]\nfn alone() { assert!(dependencies().is_empty()); }\n";

    #[derive(Clone)]
    struct Tree(BTreeMap<String, Vec<u8>>);
    impl Files for Tree {
        fn paths(&self) -> Vec<String> { self.0.keys().cloned().collect() }
        fn read(&self, path: &str) -> Option<Vec<u8>> { self.0.get(path).cloned() }
    }
    impl Tree {
        fn with(&self, path: &str, text: &str) -> Tree {
            let mut next = self.clone();
            next.0.insert(path.into(), text.as_bytes().to_vec());
            next
        }
        fn with_bytes(&self, path: &str, bytes: Vec<u8>) -> Tree {
            let mut next = self.clone();
            next.0.insert(path.into(), bytes);
            next
        }
    }

    /// A repository as git would show it: named commits, the checked out one and the base.
    struct Repo {
        commits: Mutex<BTreeMap<String, Tree>>,
        head: Mutex<String>,
        dirty: Mutex<Vec<String>>,
        gone: Mutex<bool>,
        no_base: Mutex<bool>,
        own_base: Mutex<bool>,
        /// How many times each commit's files were read.
        reads: Mutex<BTreeMap<String, usize>>,
        /// Commits git fails to read.
        failing: Mutex<BTreeSet<String>>,
        /// Told each time git starts reading a commit; the first read then waits for the gate.
        entered: Mutex<Option<std::sync::mpsc::Sender<String>>>,
        gate: Mutex<Option<std::sync::mpsc::Receiver<()>>>,
        /// The best common ancestor of a commit and a base's tip, where the history is not linear.
        forks: Mutex<BTreeMap<(String, String), String>>,
        /// The repository each worktree pushes to, by its folder; the task's own is `/worktree`.
        origins: Mutex<BTreeMap<PathBuf, String>>,
        /// The commits only the worktree of another repository has, by commit.
        homes: Mutex<BTreeMap<String, PathBuf>>,
        /// What Probata reads of each commit against its base. Without a base, as Probata does, no
        /// file is left uncovered.
        probata: Mutex<BTreeMap<String, ProbataReading>>,
        /// The base each reading of Probata was compared with.
        compared: Mutex<Vec<Option<String>>>,
        /// What Probata finds wrong in a proposal over the commit checked out.
        proposal: Mutex<Option<ReadProposal>>,
        /// The branch each worktree has checked out, by its folder.
        branches: Mutex<BTreeMap<PathBuf, String>>,
        /// The folders that are the main checkout of their repository.
        mains: Mutex<BTreeSet<PathBuf>>,
        /// The commit checked out in a worktree other than the task's own, and its base, by folder.
        checkouts: Mutex<BTreeMap<PathBuf, (String, String)>>,
    }
    type ReadProposal = fn(&Tree, &SpecFiles) -> Vec<alondra_engine_ports::probata_reading::ProbataProblem>;
    impl Repo {
        fn new(base: Tree) -> Repo {
            Repo { commits: Mutex::new(BTreeMap::from([(sha('0'), base)])), head: Mutex::new(sha('0')), dirty: Mutex::new(vec![]), gone: Mutex::new(false), no_base: Mutex::new(false), own_base: Mutex::new(false),
                reads: Mutex::default(), failing: Mutex::default(), entered: Mutex::default(), gate: Mutex::default(), forks: Mutex::default(),
                origins: Mutex::default(), homes: Mutex::default(), probata: Mutex::default(), compared: Mutex::default(), proposal: Mutex::default(),
                branches: Mutex::default(), mains: Mutex::default(), checkouts: Mutex::default() }
        }
        fn read_as(&self, commit: &str, found: ProbataReading) {
            self.probata.lock().unwrap().insert(commit.to_owned(), found);
        }
        fn reads(&self, commit: &str) -> usize {
            self.reads.lock().unwrap().get(commit).copied().unwrap_or(0)
        }
        fn commit(&self, name: char, tree: Tree) -> String {
            self.commits.lock().unwrap().insert(sha(name), tree);
            *self.head.lock().unwrap() = sha(name);
            sha(name)
        }
        fn check_out(&self, commit: &str) {
            *self.head.lock().unwrap() = commit.to_owned();
        }
        fn tree(&self, commit: &str) -> Tree {
            self.commits.lock().unwrap()[commit].clone()
        }
    }
    fn sha(name: char) -> String {
        name.to_string().repeat(40)
    }
    impl SpecWorktrees for Repo {
        fn own(&self, _: &DomainState, _: &TaskId) -> Option<PathBuf> { (!*self.gone.lock().unwrap()).then(|| PathBuf::from("/worktree")) }
        fn repository(&self, _: &DomainState, _: &TaskId) -> Option<PathBuf> { Some(PathBuf::from("/repository")) }
        fn all(&self, _: &DomainState, _: &TaskId) -> Vec<PathBuf> {
            let mut all = vec![PathBuf::from("/worktree")];
            all.extend(self.origins.lock().unwrap().keys().filter(|root| *root != Path::new("/worktree")).cloned());
            all
        }
        fn origin(&self, root: &Path) -> Option<String> { self.origins.lock().unwrap().get(root).cloned() }
        fn checked_out_branch(&self, root: &Path) -> Option<String> { self.branches.lock().unwrap().get(root).cloned() }
        fn is_main_checkout(&self, root: &Path) -> Result<bool, String> { Ok(self.mains.lock().unwrap().contains(root)) }
        fn top_of(&self, path: &Path) -> Result<PathBuf, String> { Ok(path.components().collect()) }
        fn head(&self, root: &Path) -> Result<SpecSource, String> {
            let checked_out = self.checkouts.lock().unwrap().get(root).map(|(head, _)| head.clone());
            Ok(Box::new(self.tree(&checked_out.unwrap_or_else(|| self.head.lock().unwrap().clone()))))
        }
        fn base(&self, root: &Path) -> Result<SpecSource, String> {
            let checked_out = self.checkouts.lock().unwrap().get(root).map(|(_, base)| base.clone());
            Ok(Box::new(self.tree(&checked_out.unwrap_or_else(|| sha('0')))))
        }
        fn head_commit(&self, root: &Path) -> Result<String, String> {
            let checked_out = self.checkouts.lock().unwrap().get(root).map(|(head, _)| head.clone());
            Ok(checked_out.unwrap_or_else(|| self.head.lock().unwrap().clone()))
        }
        fn commit(&self, root: &Path, commit: &str) -> Result<SpecSource, String> {
            if self.homes.lock().unwrap().get(commit).is_some_and(|home| home != root) {
                return Err(format!("no commit {commit} in {}", root.display()));
            }
            *self.reads.lock().unwrap().entry(commit.to_owned()).or_default() += 1;
            if let Some(entered) = &*self.entered.lock().unwrap() {
                let _ = entered.send(format!("git reads {commit}"));
            }
            let gate = self.gate.lock().unwrap().take();
            if let Some(gate) = gate {
                gate.recv().unwrap();
            }
            if self.failing.lock().unwrap().contains(commit) {
                return Err(format!("git could not read {commit}"));
            }
            self.commits.lock().unwrap().get(commit).cloned().map(|tree| Box::new(tree) as SpecSource).ok_or_else(|| format!("no commit {commit}"))
        }
        fn base_commit(&self, _: &Path, commit: &str) -> Result<String, String> {
            if *self.no_base.lock().unwrap() { return Err("the repository has no default branch to compare with".into()) }
            Ok(if *self.own_base.lock().unwrap() { commit.to_owned() } else { sha('0') })
        }
        fn merge_base(&self, _: &Path, commit: &str, tip: &str) -> Result<String, String> {
            if let Some(fork) = self.forks.lock().unwrap().get(&(commit.to_owned(), tip.to_owned())) { Ok(fork.clone()) }
            else if tip == sha('0') { Ok(sha('0')) }
            else if self.commits.lock().unwrap().contains_key(tip) { Ok(tip.to_owned()) }
            else { Err(format!("no common history with {tip}")) }
        }
        fn changed(&self, _: &Path, from: &str, to: &str) -> Result<Vec<String>, String> {
            let (from, to) = (self.tree(from).0, self.tree(to).0);
            let paths: BTreeSet<&String> = from.keys().chain(to.keys()).collect();
            Ok(paths.into_iter().filter(|path| from.get(*path) != to.get(*path)).cloned().collect())
        }
        fn uncommitted(&self, _: &Path) -> Result<Vec<String>, String> { Ok(self.dirty.lock().unwrap().clone()) }
        fn probata(&self, root: &Path, commit: &str, base: Option<&str>) -> Result<ProbataReading, ProbataUnread> {
            let dirty = self.dirty.lock().unwrap().clone();
            if !dirty.is_empty() {
                return Err(ProbataUnread::NotClean(dirty));
            }
            let head = self.head_commit(root).unwrap();
            if head != commit {
                return Err(ProbataUnread::NotCheckedOut { head });
            }
            self.compared.lock().unwrap().push(base.map(str::to_owned));
            let mut found = self.probata.lock().unwrap().get(commit).cloned().ok_or_else(|| ProbataUnread::Failed(format!("Probata read nothing of {commit}")))?;
            if base.is_none() {
                found.uncovered.clear();
            }
            Ok(found)
        }
        fn probata_proposal(&self, _: &Path, changes: &SpecFiles) -> Result<Vec<alondra_engine_ports::probata_reading::ProbataProblem>, String> {
            let head = self.tree(&self.head.lock().unwrap().clone());
            Ok(self.proposal.lock().unwrap().map(|read| read(&head, changes)).unwrap_or_default())
        }
        fn probata_map(&self, _: &Path, ask: &ProbataMapAsk) -> Result<alondra_engine_ports::probata_reading::ProbataMapRead, String> {
            let paths = |over: &[(String, Option<String>)]| over.iter().map(|(path, _)| path.clone()).collect::<Vec<_>>();
            Ok(alondra_engine_ports::probata_reading::ProbataMapRead {
                views: serde_json::json!({ "head": ask.head, "proposed": paths(&ask.proposed), "base": ask.base, "base_over": paths(&ask.base_over), "states": ask.states }),
                ..Default::default()
            })
        }
        fn settings(&self, _: &Path) -> Result<Option<Vec<u8>>, String> { Ok(None) }
        fn file(&self, _: &Path, path: &str, _: usize) -> Result<Vec<u8>, String> { Err(format!("{path} is not read here")) }
        fn write(&self, _: &Path, _: &FileBytes) -> Result<BTreeMap<String, String>, String> { Ok(BTreeMap::new()) }
    }

    #[test]
    fn a_delivery_keeps_what_its_card_draws_and_a_copy_of_each_capture_a_judgment_rests_on() {
        let home = crate::test_support::Directory::new();
        home.create_subdirectory("files");
        let images = HomeImages::new(&home);
        let png = [&b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR"[..], &390u32.to_be_bytes(), &844u32.to_be_bytes(), &[8, 6, 0, 0, 0]].concat();
        let feature = "@spec:billing.partial\n@diagram:flow.mmd\nFeature: Partial refunds\n\n  @id:shown @judged:capture @evidence:captures/*.png\n  Scenario: The sheet shows what is left\n    Then it shows 20 EUR\n";
        let head = base().with("specs/billing/shown.feature", feature).with("specs/billing/flow.mmd", "flowchart LR\n  A --> B\n")
            .with_bytes("captures/sheet.png", png).with("captures/notes.png", "not an image");
        let verdict = |evidence: Vec<String>| DeliveredVerdict { kind: ValidationKind::Judged, verdict: ValidationVerdict::Met, reasoning: None, nearest_wrong: None, evidence, captures: vec![] };
        let scenario = |evidence: Vec<String>| DeliveredScenario { id: "billing.partial/shown".into(), title: "The sheet shows what is left".into(), steps: vec![], states: vec![], tests: vec![], judged: Some("capture".into()), verdicts: vec![verdict(evidence)] };
        let shown = |evidence: Vec<String>| {
            let mut shown = DeliveredValidation { specs: vec![DeliveredSpec { id: "billing.partial".into(), path: "specs/billing/shown.feature".into(), title: "Partial refunds".into(),
                scenarios: vec![scenario(evidence)], source: None, base: None, parts: Default::default(), base_parts: Default::default(), decisions: Default::default() }], ..DeliveredValidation::default() };
            keep_shown(&mut shown, &head, &base(), &images);
            shown.specs.remove(0)
        };
        let spec = shown(vec!["captures/sheet.png".into(), "captures/notes.png".into(), "captures/gone.png".into()]);
        assert_eq!((spec.source.as_deref(), spec.base), (Some(feature), None), "a new spec has no base");
        assert!(spec.parts["specs/billing/flow.mmd"].text().is_some_and(|text| text.starts_with("flowchart")));
        let captures = &spec.scenarios[0].verdicts[0].captures;
        assert_eq!(captures.iter().map(|capture| (capture.path.as_str(), capture.image.as_ref().map(|image| (image.width, image.height)))).collect::<Vec<_>>(),
            [("captures/sheet.png", Some((390, 844))), ("captures/notes.png", None), ("captures/gone.png", None)]);
        let kept = captures[0].image.clone().unwrap();
        assert!(home.join(&kept.file).is_file() && images.read(&kept).is_some(), "the copy is downloadable from Alondra's files");
        let unnamed = shown(vec![]);
        assert_eq!(unnamed.scenarios[0].verdicts[0].captures.len(), 2, "with no path named, the captures are the ones @evidence matches");
    }

    fn shown_of(repo: &Repo, state: &DomainState) -> DeliveredValidation {
        delivered_with(repo, &NoImages, state, &"t".into(), &delivery()).unwrap().expect("its card shows the specs")
    }

    fn assert_shows_what_was_validated(shown: &DeliveredValidation) {
        let scenarios: Vec<_> = shown.specs.iter().flat_map(|spec| &spec.scenarios).collect();
        assert_eq!(scenarios.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["billing.partial/part", "billing.partial/alone"]);
        for scenario in scenarios {
            assert!(!scenario.states.is_empty() && scenario.states.iter().all(|(_, state)| state == "valid"), "{:?}", scenario.states);
            assert_eq!(scenario.verdicts.iter().map(|v| (v.verdict, v.reasoning.as_deref())).collect::<Vec<_>>(), [(ValidationVerdict::Met, Some("Checked"))]);
        }
    }

    /// The task of `validated`, in the hands of an implementer after the validator's round was
    /// blocked.
    fn blocked_then_implementer(repo: &Repo, head: &str) -> DomainState {
        let mut state = validated(repo, head, true);
        let task = state.tasks.get_mut(&TaskId::from("t")).unwrap();
        task.stages.runs.push(TaskRun { generation: 4, agent: "i".into(), role: Some(ExecutionRole::Implementer), provider: Default::default(), account: None, model: None, reported: None });
        task.validation.rounds[0].state = RoundState::Blocked;
        state
    }

    /// `state` with its pull request at `head`, read as the daemon reads it before a delivery, and
    /// the final delivery `id` of it standing.
    fn presented(repo: &Repo, state: DomainState, head: &str, id: &str) -> DomainState {
        let mut state = with_pr(state, "ana/app", 1, head);
        let task_id = TaskId::from("t");
        let tips = state.open_prs(&state.tasks[&task_id]).map(|pr| (pr.id.clone(), github_base(&pr.base, sha('0')))).collect();
        let readings = spec_reading::read_delivery(repo, &state, &task_id, &[], &tips).unwrap();
        let targets = state.open_prs(&state.tasks[&task_id]).map(|pr| DeliveryTarget::PullRequest { pr_id: pr.id.clone(), head: pr.head.clone() }).collect();
        let id = InteractionId(id.into());
        state.interactions.insert(id.clone(), Interaction {
            attachments: vec![], id: id.clone(), scope: alondra_domain_model::Scope::Task { task_id: task_id.clone() }, author: Author::System, recipient: Recipient::User,
            body: "Done".into(), blocking: false, subject: None, payload: InteractionPayload::Delivery { targets, is_final: true, acceptance: None, feedback: vec![] },
            revision: 1, order: 1, withdrawn: false, card: CardSpec::new(CardKind::Review, String::from("Refunds")), clarification: None, snoozed_until: None,
            resurfaced_at_revision: None, system_card: None, shortened: false,
        });
        let task = state.tasks.get_mut(&task_id).unwrap();
        task.final_presentation = Some(id);
        for reading in readings {
            task.validation.push_reading(reading);
        }
        state
    }

    // spec: task-flow/delivery-evidence/every-deliverer [unit]
    #[test]
    fn whoever_presents_a_validated_delivery_its_card_keeps_what_was_validated() {
        let repo = Repo::new(base());
        let head = implemented(&repo);
        let validator = validated(&repo, &head, true);
        let implementer = blocked_then_implementer(&repo, &head);
        let mut itself = validated(&repo, &head, true);
        let task = itself.tasks.get_mut(&TaskId::from("t")).unwrap();
        task.stages = Default::default();
        task.specs.approved = Some(serde_json::from_value(serde_json::json!({ "card": "plan", "revision": 1, "level": "light", "mode": "committed", "files": {} })).expect("approved specs as stored"));
        repo.commit('2', ledger_for(&repo, &head));
        repo.commit('3', repo.tree(&sha('2')).with("version.bzl", "VERSION = \"2\"\n"));

        for state in [validator, implementer.clone(), itself] {
            assert_shows_what_was_validated(&shown_of(&repo, &state));
        }

        let mut by_alondra = presented(&repo, implementer, &sha('3'), "alondra-delivers");
        by_alondra.interactions.get_mut(&InteractionId("alondra-delivers".into())).unwrap().system_card = Some(SystemCard::OpenPrDelivery);
        let mut tried = BTreeSet::new();
        let kept = recover_pass(&repo, &NoImages, &by_alondra, false, &mut tried);
        assert_shows_what_was_validated(kept[0].2.as_ref().unwrap().as_ref().expect("Alondra's own delivery keeps it too"));
        assert!(recover_pass(&repo, &NoImages, &by_alondra, false, &mut tried).is_empty(), "each is tried once while Alondra runs");
    }

    // spec: task-flow/delivery-evidence/recovered-from-saved-validations [unit]
    #[test]
    fn a_delivery_stored_without_its_evidence_gets_it_back_once_its_worktree_is_gone() {
        let repo = Repo::new(base());
        let head = implemented(&repo);
        let state = blocked_then_implementer(&repo, &head);
        let delivered_commit = repo.commit('2', ledger_for(&repo, &head).with("specs/billing/notes.feature", NOTES));
        let mut state = presented(&repo, state, &delivered_commit, "result-1");
        let records = &mut state.tasks.get_mut(&TaskId::from("t")).unwrap().validation.records;
        for subject in ["billing.partial/part", "billing.partial/alone"] {
            records.push(ValidationRecord { subject: subject.into(), kind: ValidationKind::Adequate, inputs: "sha256:an-older-commit".into(), verdict: ValidationVerdict::Unmet, round: 2, generation: 5,
                reasoning: Some("Saved at another fingerprint".into()), nearest_wrong: None, output: None, evidence: vec![], revision: 2 });
        }
        *repo.gone.lock().unwrap() = true;
        *repo.no_base.lock().unwrap() = true;
        let state = merged_and_released(state);

        assert!(pass_due(&state, true, &BTreeSet::new()) && !pass_due(&state, false, &BTreeSet::new()), "a pass runs when Alondra starts, though nothing in memory lacks its evidence");
        assert!(recover_pass(&repo, &NoImages, &state, false, &mut BTreeSet::new()).is_empty(), "a node's delivery is recovered only when Alondra starts");
        let recovered = recover_pass(&repo, &NoImages, &state, true, &mut BTreeSet::new());

        let [(task, id, Ok(Some(shown)))] = &recovered[..] else { panic!("{recovered:?}") };
        assert_eq!((task.0.as_str(), id, shown.head.as_str()), ("t", &delivery(), delivered_commit.as_str()));
        let bases: Vec<(&str, Option<&str>)> = shown.specs.iter().map(|spec| (spec.id.as_str(), spec.base.as_deref())).collect();
        assert_eq!(bases, [("billing.notes", None), ("billing.partial", Some(FEATURE))], "compared with the base of the reading, where the notes spec does not exist yet");
        let mut validated = shown.clone();
        validated.specs.retain(|spec| spec.id == "billing.partial");
        assert_shows_what_was_validated(&validated);
    }

    /// The details a done task let go of, as the store keeps them.
    struct KeptDetails(BTreeMap<TaskId, alondra_domain_model::TaskDetails>);

    impl alondra_domain_model::DetailsSource for KeptDetails {
        fn read(&self, task: &TaskId) -> Result<alondra_domain_model::TaskDetails, alondra_domain_model::DomainError> {
            self.0.get(task).cloned().ok_or_else(|| alondra_domain_model::DomainError::new("task_details", "the database cannot be read"))
        }
        fn tasks_of_cards(&self, cards: &[InteractionId]) -> Result<BTreeSet<TaskId>, alondra_domain_model::DomainError> {
            Ok(self.0.iter().filter(|(_, details)| details.cards.iter().any(|card| cards.contains(&card.id))).map(|(task, _)| task.clone()).collect())
        }
    }

    /// `state` once task t's pull request merged, it was archived and, as when Alondra starts, its
    /// cards, validation, specs and stages are on disk only.
    fn merged_and_released(state: DomainState) -> DomainState {
        released(state, true)
    }

    /// `state` with task t merged, archived and released, its details kept by a store that reads
    /// them back, or by one that cannot be read.
    fn released(mut state: DomainState, readable: bool) -> DomainState {
        let task_id = TaskId::from("t");
        let task = state.tasks.get_mut(&task_id).unwrap();
        task.state = TaskState::Done;
        task.archived = true;
        let task = &state.tasks[&task_id];
        let cards = state.interactions.values().filter(|card| card.scope == (alondra_domain_model::Scope::Task { task_id: task_id.clone() })).cloned().collect();
        let details = alondra_domain_model::TaskDetails { cards, stages: task.stages.clone(), specs: task.specs.clone(), validation: task.validation.clone() };
        let kept = if readable { BTreeMap::from([(task_id.clone(), details)]) } else { BTreeMap::new() };
        state.ended_details.read_from(Arc::new(KeptDetails(kept)));
        state.release_ended_details(None);
        assert!(state.ended_details.is_released(&task_id) && !state.tasks[&task_id].gated() && !state.interactions.contains_key(&delivery()), "its details left memory");
        state
    }

    const NOTES: &str = "@spec:billing.notes\nFeature: Refund notes\n\n  @id:noted\n  Scenario: A refund is noted\n    Then the note names the amount\n";

    // spec: task-flow/delivery-evidence/kept-once [unit]
    #[test]
    fn a_delivery_whose_evidence_is_kept_is_never_read_again() {
        let repo = Repo::new(base());
        let head = implemented(&repo);
        let state = blocked_then_implementer(&repo, &head);
        let delivered_commit = repo.commit('2', ledger_for(&repo, &head));
        let mut state = presented(&repo, state, &delivered_commit, "result-1");
        let kept = DeliveredValidation { delivery: delivery(), head: delivered_commit, ..Default::default() };
        state.tasks.get_mut(&TaskId::from("t")).unwrap().validation.push_delivered(kept);
        repo.commits.lock().unwrap().clear();
        let on_disk = merged_and_released(state.clone());

        assert!(recover_pass(&repo, &NoImages, &state, true, &mut BTreeSet::new()).is_empty());
        assert!(recover_pass(&repo, &NoImages, &on_disk, true, &mut BTreeSet::new()).is_empty(), "the kept evidence of a task whose details are on disk only is not read again");
    }

    // spec: task-flow/delivery-evidence/unreadable-delivery [unit]
    #[test]
    fn a_commit_that_cannot_be_read_says_which_delivery_and_why_and_keeps_nothing() {
        let repo = Repo::new(base());
        let head = implemented(&repo);
        let state = blocked_then_implementer(&repo, &head);
        let delivered_commit = repo.commit('2', ledger_for(&repo, &head));
        let state = presented(&repo, state, &delivered_commit, "result-1");
        repo.commits.lock().unwrap().remove(&delivered_commit);
        let on_disk = merged_and_released(state.clone());
        let unreadable_details = released(state.clone(), false);

        for state in [&state, &on_disk] {
            let recovered = recover_pass(&repo, &NoImages, state, true, &mut BTreeSet::new());

            let [(task, id, read)] = &recovered[..] else { panic!("{recovered:?}") };
            let Kept::Unreadable(said) = kept(task, id, read.clone()) else { panic!("{read:?} is kept") };
            assert!(said.starts_with("result-1 of t: ") && said.ends_with(&format!("no commit {delivered_commit}")), "{said}");
            assert_eq!(state.tasks[&TaskId::from("t")].final_presentation.as_ref(), Some(&delivery()), "the delivery stays as it was presented");
        }
        let recovered = recover_pass(&repo, &NoImages, &unreadable_details, true, &mut BTreeSet::new());
        let [(task, id, read)] = &recovered[..] else { panic!("{recovered:?}") };
        let Kept::Unreadable(said) = kept(task, id, read.clone()) else { panic!("{read:?} is kept") };
        assert!(said.starts_with("result-1 of t: ") && said.ends_with("the database cannot be read"), "{said}");
    }

    // spec: task-flow/specs-without-stages/refusal-names-the-way-out [unit]
    #[test]
    fn the_delivery_of_a_task_without_stages_that_changed_a_spec_is_refused_with_the_way_out() {
        const REFUNDS: &str = "specs/billing/refunds.feature";
        let repo = Repo::new(base());
        repo.commit('1', repo.tree(&sha('0')).with(REFUNDS, &FEATURE.replace("billing.partial", "billing.refunds")));
        let mut unstaged = task(ExecutionRole::Implementer);
        unstaged.stages = Default::default();
        assert!(unstaged.specs.approved.is_none() && !unstaged.stages.staged);

        let refused = crate::spec_checks::delivery_refusal_with(&repo, &state_with(unstaged), &"t".into(), &[]).expect("refused");
        assert_eq!(refused.code, "specs_differ");
        for wanted in [REFUNDS, "propose_specs", "present a plan"] {
            assert!(refused.message.contains(wanted), "the refusal says «{wanted}»: {}", refused.message);
        }

        let staged = crate::spec_checks::delivery_refusal_with(&repo, &state_with(task(ExecutionRole::Implementer)), &"t".into(), &[]).expect("refused");
        assert_eq!(staged.code, "specs_differ");
        assert!(!staged.message.contains("propose_specs"), "an implementer of a staged task asks for a change instead: {}", staged.message);
    }

    #[test]
    fn a_task_that_never_had_a_round_and_touches_no_scenario_keeps_nothing() {
        let repo = Repo::new(Tree(BTreeMap::new()).with("alondra.toml", SETTINGS).with("src/lib.rs", "x\n"));
        assert_eq!(delivered_with(&repo, &NoImages, &state_with(task(ExecutionRole::Implementer)), &"t".into(), &delivery()), Ok(None));
    }

    fn base() -> Tree {
        Tree(BTreeMap::new()).with("alondra.toml", SETTINGS).with("specs/billing/boundary.toml", BOUNDARY)
            .with("specs/billing/partial.feature", FEATURE).with("crates/billing/tests/refunds.rs", TESTS)
            .with("crates/billing/src/lib.rs", "pub fn refund() {}\n")
    }

    /// The implementer's commit: the code changed, so every validation of billing is owed.
    fn implemented(repo: &Repo) -> String {
        let tree = repo.tree(&sha('0')).with("crates/billing/src/lib.rs", "pub fn refund(paid: u32, part: u32) -> u32 { part.min(paid) }\n");
        repo.commit('1', tree)
    }

    /// The ledger the engine writes for every owed validation on `commit`, met.
    fn ledger_for(repo: &Repo, commit: &str) -> Tree {
        let tree = repo.tree(commit);
        let project = engine::load(&tree).unwrap();
        let mut entries = vec![project.suite_passed("billing", "unit").unwrap()];
        for scenario in ["billing.partial/part", "billing.partial/alone"] {
            entries.push(project.verdict(scenario, engine::Kind::Adequate, engine::Verdict::Met, &[]).unwrap());
        }
        entries.into_iter().fold(tree, |tree, entry| tree.with_bytes(&entry.path, entry.bytes))
    }

    fn task(role: ExecutionRole) -> Task {
        let mut task: Task = serde_json::from_value(serde_json::json!({
            "id": "t", "request_id": "r", "agent_id": "c", "title": "Refund part of an order", "state": "running", "revision": 1,
            "started": true, "review_prs": false, "created_revision": 0, "pending_user_inputs": [], "final_presentation": null, "pr_id": null,
            "dependencies": [], "stack": null, "documents": {}, "archived": false, "model": null,
        })).expect("a task as it is stored");
        task.state = TaskState::Running;
        task.stages.staged = true;
        task.stages.runs.push(TaskRun { generation: 3, agent: "c".into(), role: Some(role), provider: Default::default(), account: None, model: None, reported: None });
        task
    }

    fn state_with(task: Task) -> DomainState {
        let mut state = DomainState::new("epoch");
        state.tasks.insert("t".into(), task);
        state
    }

    /// A validator's task, its round on `head` with what the engine lists there, and a record of
    /// each at its fingerprint when `recorded`.
    fn validated(repo: &Repo, head: &str, recorded: bool) -> DomainState {
        let mut task = task(ExecutionRole::Validator);
        let project = engine::load(&repo.tree(head)).unwrap();
        let items: Vec<RoundItem> = project.report(None).items.iter().filter(|item| item.state != engine::State::Valid)
            .filter_map(|item| Some(RoundItem { subject: item.subject.clone(), kind: ValidationKind::of_engine(item.kind)?, inputs: project.fingerprint(&item.subject, item.kind)?, state: ValidationState::Met, reason: None, rejected: false }))
            .collect();
        if recorded {
            for item in &items {
                task.validation.records.push(ValidationRecord { subject: item.subject.clone(), kind: item.kind, inputs: item.inputs.clone(), verdict: ValidationVerdict::Met, round: 1, generation: 3,
                    reasoning: Some("Checked".into()), nearest_wrong: None, output: None, evidence: vec![], revision: 1 });
            }
        }
        task.validation.rounds.push(ValidationRound { number: 1, head: head.into(), implemented: head.into(), pr: None, items, scope: vec![], state: RoundState::Validating, generation: Some(3), findings: None, retried: false, returned: false });
        state_with(task)
    }

    /// The task's pull request in `repository`, open at `head`.
    fn with_pr(mut state: DomainState, repository: &str, number: u64, head: &str) -> DomainState {
        let id = alondra_domain_model::PrId(format!("github.com/{repository}#{number}"));
        let pr = PullRequest {
            id: id.clone(), task_id: "t".into(), host: "github.com".into(), repository: repository.into(), number, head: head.into(), base: "main".into(),
            state: alondra_domain_model::PrState::Open, merged_head: None, allowed_methods: vec![], review: None, aliases: Default::default(), address_read_at: 0,
            identity: Default::default(), tracking: Default::default(), missing: None, relocation_asked_at: None, branch: None,
        };
        let task = state.tasks.get_mut(&TaskId::from("t")).unwrap();
        if task.pr_id.is_none() { task.pr_id = Some(id.clone()) } else { task.later_prs.push(id.clone()) }
        state.pull_requests.insert(id, pr);
        state
    }

    fn github_base(branch: &str, tip: String) -> spec_reading::GitHubBase {
        spec_reading::GitHubBase { branch: branch.into(), tip, default_branch: "main".into() }
    }

    fn delivery() -> InteractionId {
        InteractionId("result-1".into())
    }

    const REST_BOUNDARY: &str = "id = \"legacy\"\nowns_rest = true\ndepends_on = []\n\n[[suite]]\nid = \"all-tests\"\nrun = [\"true\"]\ntests = [\"tools/tests/*.py\"]\n";
    const REST_FEATURE: &str = "@spec:legacy.boundary\nFeature: The rest\n\n  @id:alone @boundary:dependencies\n  Scenario: The rest names no dependency\n    Given the boundary of legacy\n    When it is read\n    Then it names none\n";
    const REST_TESTS: &str = "# spec: legacy.boundary/alone\ndef test_alone():\n    pass\n";

    /// A repository whose component `billing` owns `crates/billing/**` and also names
    /// `billing_inputs`, beside the component `legacy`, which owns the rest.
    fn with_a_rest_owner(billing_inputs: &str) -> Repo {
        Repo::new(base()
            .with("specs/billing/boundary.toml", &BOUNDARY.replace("\n\n[[suite]]", &format!("\ninputs = [{billing_inputs}]\n\n[[suite]]")))
            .with("specs/legacy/boundary.toml", REST_BOUNDARY)
            .with("specs/legacy/boundary.feature", REST_FEATURE)
            .with("tools/tests/test_rest.py", REST_TESTS))
    }

    /// A task whose validation lists the suites `subjects`.
    fn validating(subjects: &[&str]) -> Task {
        let mut task = task(ExecutionRole::Implementer);
        let items = subjects.iter().map(|subject| RoundItem { subject: (*subject).into(), kind: ValidationKind::Suite, inputs: Default::default(), state: ValidationState::Met, reason: None, rejected: false }).collect();
        task.validation.rounds.push(ValidationRound { number: 1, head: sha('0'), implemented: sha('0'), pr: None, items, scope: vec![], state: RoundState::Validating, generation: Some(3), findings: None, retried: false, returned: false });
        task
    }

    /// What the validator is told when `task` is handed over with a branch that changed `paths`.
    fn told_outside(repo: &Repo, task: Task, paths: &[(&str, String)]) -> Vec<String> {
        let tree = paths.iter().fold(repo.tree(&sha('0')), |tree, (path, text)| tree.with(path, text));
        repo.commit('1', tree);
        let mut command = Command::ReadyForValidation { pull_request: None, task_id: "t".into(), head: String::new(), items: vec![], scope: vec!["an agent's guess".into()], unpassed: vec![] };
        stamp_with(repo, &CommitReadings::default(), &state_with(task), &mut command, &Tips::new()).expect("the work is handed over");
        let Command::ReadyForValidation { scope, .. } = command else { unreachable!() };
        scope
    }

    fn edited(paths: &[&'static str]) -> Vec<(&'static str, String)> {
        paths.iter().map(|path| (*path, "# changed\n".to_owned())).collect()
    }

    // spec: task-flow/files-outside-the-task/rest-file-inside-when-the-rest-is-the-tasks [unit]
    #[test]
    fn a_file_of_the_rest_is_inside_a_task_of_the_rest_owner() {
        let repo = with_a_rest_owner("");

        let told = told_outside(&repo, validating(&["legacy/all-tests"]), &edited(&["tools/report.py", "crates/billing/src/lib.rs"]));

        assert_eq!(told, ["crates/billing/src/lib.rs"]);
    }

    // spec: task-flow/files-outside-the-task/rest-file-outside-for-another-component [unit]
    #[test]
    fn a_file_of_the_rest_is_outside_a_task_of_another_component() {
        let repo = with_a_rest_owner("");
        let mut task = validating(&["billing/unit"]);
        task.specs.approved = Some(serde_json::from_value(serde_json::json!({
            "card": "plan", "revision": 0, "level": "full", "mode": "committed", "files": { "specs/billing/partial.feature": null },
        })).expect("approved specs as they are stored"));

        let told = told_outside(&repo, task, &edited(&["tools/report.py", "crates/billing/src/lib.rs"]));

        assert_eq!(told, ["tools/report.py"]);
    }

    // spec: task-flow/files-outside-the-task/input-of-the-task-is-inside [unit]
    #[test]
    fn a_file_a_component_of_the_task_names_as_an_input_is_inside() {
        let named = with_a_rest_owner("\"Cargo.toml\"");
        let unnamed = with_a_rest_owner("");

        assert_eq!(told_outside(&named, validating(&["billing/unit"]), &edited(&["Cargo.toml"])), Vec::<String>::new());
        assert_eq!(told_outside(&unnamed, validating(&["billing/unit"]), &edited(&["Cargo.toml"])), ["Cargo.toml"], "only naming it puts it inside");
    }

    // spec: task-flow/files-outside-the-task/spec-files-are-inside [unit]
    #[test]
    fn the_files_of_the_specs_are_inside_every_task() {
        let repo = with_a_rest_owner("");
        let refunds = FEATURE.replace("billing.partial", "billing.refunds");
        let tests = format!("{TESTS}\n// spec: billing.refunds/part\n#[test]\nfn refunds_part() {{}}\n\n// spec: billing.refunds/alone\n#[test]\nfn refunds_alone() {{}}\n");
        let entry = engine::load(&repo.tree(&sha('0'))).unwrap().suite_passed("billing", "unit").unwrap();
        assert_eq!(entry.path, "specs/ledger/billing/suites/unit.toml");
        let specs_changed = [("specs/billing/refunds.feature", refunds), (
            "specs/ledger/billing/suites/unit.toml", String::from_utf8(entry.bytes).unwrap()),
            ("alondra.toml", format!("{SETTINGS}# changed\n"))];
        let marked = ("crates/billing/tests/refunds.rs", tests);

        let told = told_outside(&repo, validating(&["billing/unit"]), &[&specs_changed[..], &[marked.clone()]].concat());
        assert_eq!(told, Vec::<String>::new());

        let told = told_outside(&repo, validating(&["billing/unit"]), &[&specs_changed[..], &[marked], &edited(&["tools/report.py"])].concat());
        assert_eq!(told, ["tools/report.py"], "the list is filled by the same hand-over");
    }

    #[test]
    fn ready_for_validation_lists_what_the_engine_owes_on_the_commit_at_the_fingerprints_alondra_read() {
        let repo = Repo::new(base());
        let head = implemented(&repo);
        let state = state_with(task(ExecutionRole::Implementer));
        let mut command = Command::ReadyForValidation { pull_request: None, task_id: "t".into(), head: "an agent's guess".into(), items: vec![], scope: vec![], unpassed: vec![] };
        repo.dirty.lock().unwrap().push("crates/billing/src/lib.rs".into());
        assert_eq!(stamp_with(&repo, &CommitReadings::default(), &state, &mut command, &Tips::new()).unwrap_err().code, "uncommitted_work", "a validator checks a commit");
        repo.dirty.lock().unwrap().clear();
        stamp_with(&repo, &CommitReadings::default(), &state, &mut command, &Tips::new()).unwrap();
        let Command::ReadyForValidation { head: stamped, items, .. } = &command else { unreachable!() };
        assert_eq!(*stamped, head);
        let project = engine::load(&repo.tree(&head)).unwrap();
        let listed: Vec<(&str, ValidationKind)> = items.iter().map(|item| (item.subject.as_str(), item.kind)).collect();
        assert_eq!(listed, [("billing.partial/alone", ValidationKind::Adequate), ("billing.partial/part", ValidationKind::Adequate), ("billing/unit", ValidationKind::Suite)]);
        assert!(items.iter().all(|item| Some(item.inputs.clone()) == project.fingerprint(&item.subject, item.kind.engine().unwrap())));
    }

    /// What `ready_for_validation` on the head of `repo` is stamped with: the suites without a pass
    /// and the items it lists.
    fn stamped(repo: &Repo) -> (Vec<String>, Vec<(String, ValidationKind)>) {
        let mut command = Command::ReadyForValidation { pull_request: None, task_id: "t".into(), head: String::new(), items: vec![], scope: vec![], unpassed: vec!["an agent's guess".into()] };
        stamp_with(repo, &CommitReadings::default(), &state_with(task(ExecutionRole::Implementer)), &mut command, &Tips::new()).unwrap();
        let Command::ReadyForValidation { unpassed, items, .. } = command else { unreachable!() };
        (unpassed, items.into_iter().map(|item| (item.subject, item.kind)).collect())
    }

    /// The entry `alondra spec run billing --suite unit` writes on `commit`, committed as `name`.
    fn suite_run(repo: &Repo, commit: &str, name: char) -> String {
        let tree = repo.tree(commit);
        let entry = engine::load(&tree).unwrap().suite_passed("billing", "unit").unwrap();
        repo.commit(name, tree.with_bytes(&entry.path, entry.bytes))
    }

    // spec: task-flow/suites-before-validation/refused-while-a-suite-has-no-pass [unit]
    #[test]
    fn a_commit_without_a_pass_of_a_suite_is_stamped_with_that_suite() {
        let repo = Repo::new(base());
        implemented(&repo);

        let (unpassed, _) = stamped(&repo);

        assert_eq!(unpassed, ["billing/unit"]);
    }

    // spec: task-flow/suites-before-validation/every-suite-named-at-once [unit]
    #[test]
    fn a_commit_is_stamped_with_every_suite_without_a_pass_at_once() {
        let two_suites = format!("{BOUNDARY}\n[[suite]]\nid = \"wide\"\nrun = [\"true\"]\ntests = [\"crates/billing/wide/*.rs\"]\n");
        let repo = Repo::new(base().with("specs/billing/boundary.toml", &two_suites).with("crates/billing/wide/all.rs", "#[test]\nfn all() {}\n"));
        let c1 = implemented(&repo);

        assert_eq!(stamped(&repo).0, ["billing/unit", "billing/wide"]);
        suite_run(&repo, &c1, '2');
        assert_eq!(stamped(&repo).0, ["billing/wide"]);
    }

    // spec: task-flow/suites-before-validation/stale-run-is-refused [unit]
    #[test]
    fn a_pass_recorded_before_a_file_of_the_suite_changed_does_not_count() {
        let repo = Repo::new(base());
        let c1 = implemented(&repo);
        let ran = suite_run(&repo, &c1, '2');
        assert_eq!(stamped(&repo).0, Vec::<String>::new(), "the run counts on the commit it ran on");
        let changed = repo.tree(&ran).with("crates/billing/tests/refunds.rs", &format!("{TESTS}\n// one more check\n"));
        repo.commit('3', changed);

        let (unpassed, _) = stamped(&repo);

        assert_eq!(unpassed, ["billing/unit"]);
    }

    // spec: task-flow/suites-before-validation/accepted-with-every-suite-passed [unit]
    #[test]
    fn a_commit_with_every_suite_passed_opens_a_round_of_only_what_is_not_valid() {
        let repo = Repo::new(base());
        let c1 = implemented(&repo);
        suite_run(&repo, &c1, '2');

        let (unpassed, items) = stamped(&repo);

        assert_eq!(unpassed, Vec::<String>::new());
        assert_eq!(items, [("billing.partial/alone".to_owned(), ValidationKind::Adequate), ("billing.partial/part".to_owned(), ValidationKind::Adequate)],
            "the passed suite is valid and is not listed again");
    }

    // spec: task-flow/approval-notice/refused-while-unwritten [unit]
    #[test]
    fn ready_for_validation_waits_until_the_approved_files_are_written() {
        let repo = Repo::new(base());
        implemented(&repo);
        let mut task = task(ExecutionRole::Implementer);
        let files = SpecFiles::from([("specs/billing/partial.feature".to_owned(), Some(FEATURE.into()))]);
        task.specs.approve(&InteractionId("spec-amendment-t-a1".into()), 1, alondra_domain_model::SpecLevel::Light, &files, &alondra_domain_model::SpecCheck { mode: alondra_domain_model::SpecMode::Committed, ..Default::default() });
        assert!(!task.specs.due().is_empty(), "the approved file is owed to the worktree");
        let state = state_with(task);
        let mut command = Command::ReadyForValidation { pull_request: None, task_id: "t".into(), head: String::new(), items: vec![], scope: vec![], unpassed: vec![] };
        let refused = stamp_with(&repo, &CommitReadings::default(), &state, &mut command, &Tips::new()).unwrap_err();
        assert_eq!(refused.code, "specs_unwritten");
        assert!(refused.message.contains("specs/billing/partial.feature") && refused.message.contains("End your turn"), "{}", refused.message);
    }

    /// A task without stages whose round 1 on the implemented commit ended blocked with its
    /// judgments recorded but not its suite, and a commit whose ledger holds every entry, the
    /// suite's included, which no validator recorded.
    fn suite_written_outside_a_round(repo: &Repo) -> (DomainState, String) {
        let head = implemented(repo);
        let mut state = validated(repo, &head, true);
        let task = state.tasks.get_mut(&TaskId::from("t")).unwrap();
        task.stages = Default::default();
        task.specs.approved = Some(serde_json::from_value(serde_json::json!({ "card": "plan", "revision": 1, "level": "light", "mode": "committed", "files": {} })).expect("approved specs as stored"));
        task.validation.records.retain(|record| record.subject != "billing/unit");
        task.validation.rounds[0].state = RoundState::Blocked;
        let written = repo.commit('2', ledger_for(repo, &head));
        (state, written)
    }

    fn record_suite(command_inputs: &str) -> Command {
        Command::RecordValidation { task_id: "t".into(), subject: "billing/unit".into(), check: ValidationKind::Suite, verdict: ValidationVerdict::Met, reasoning: None, nearest_wrong: None,
            output: None, evidence: vec![], inputs: command_inputs.into(), listed: None, head: None }
    }

    // spec: task-flow/blocked-delivery/a-valid-entry-needs-no-validation [unit]
    #[test]
    fn a_valid_ledger_entry_no_validator_recorded_needs_no_validation() {
        let repo = Repo::new(base());
        let (state, written) = suite_written_outside_a_round(&repo);
        let task = &state.tasks[&TaskId::from("t")];
        assert!(task.validates_itself() && !task.stages.staged, "a task without stages");
        assert!(task.validation.records.iter().all(|record| record.subject != "billing/unit"), "no validator recorded the suite");
        assert!(engine::load(&repo.tree(&written)).unwrap().report(None).items.iter().all(|item| item.state == engine::State::Valid), "the spec engine lists nothing on it");

        assert_eq!(named(&listed(&repo, &state, &Tips::new())), Vec::<String>::new(), "asking for validation lists nothing, which the domain refuses with nothing_to_validate");
        assert_eq!(check(&repo, state), Ok(DeliveryCheck::Validated), "the delivery at that commit is accepted");
    }

    const GONE: &str = "specs/ledger/billing/suites/gone.toml";

    // spec: task-flow/blocked-delivery/a-stray-ledger-file-blocks-nothing [unit]
    #[test]
    fn a_ledger_file_no_check_explains_blocks_nothing() {
        let repo = Repo::new(base());
        let (state, written) = suite_written_outside_a_round(&repo);
        let stray = repo.commit('3', repo.tree(&written).with(GONE, "inputs = \"sha256:e809ffef434a53f15e55052aa8357c84a409d716298abc5e68fa535ccf04bec3\"\n"));
        let report = engine::load(&repo.tree(&stray)).unwrap().report(None);
        assert_eq!(report.leftover, [GONE], "no item of the spec engine explains it");
        assert!(report.items.iter().all(|item| item.state == engine::State::Valid), "the spec engine lists nothing on it");

        assert_eq!(named(&listed(&repo, &state, &Tips::new())), Vec::<String>::new(), "asking for validation lists nothing, which the domain refuses with nothing_to_validate");
        assert_eq!(check(&repo, state), Ok(DeliveryCheck::Validated), "the delivery at that commit is accepted");
    }

    /// A task stacked on the open pull request of task `up`, whose branch is `t-up`, at `upstream`.
    fn stacked_on(mut state: DomainState, upstream: &str) -> DomainState {
        let upstream_id = alondra_domain_model::PrId("github.com/owner/repo#1".into());
        state.pull_requests.insert(upstream_id.clone(), PullRequest {
            id: upstream_id.clone(), task_id: "up".into(), host: "github.com".into(), repository: "owner/repo".into(), number: 1, head: upstream.into(), base: "main".into(),
            state: alondra_domain_model::PrState::Open, merged_head: None, allowed_methods: vec![], review: None, aliases: Default::default(), address_read_at: 0,
            identity: Default::default(), tracking: Default::default(), missing: None, relocation_asked_at: None, branch: None,
        });
        let mut up = task(ExecutionRole::Implementer);
        up.id = "up".into();
        up.worktrees.insert("/worktrees/up".into(), alondra_domain_model::TaskWorktree { origin: alondra_domain_model::WorktreeOrigin::Task, branch: Some("t-up".into()), discard: false, end: None });
        state.tasks.insert("up".into(), up);
        state.tasks.get_mut(&TaskId::from("t")).unwrap().stack = Some(alondra_domain_model::StackDependency {
            upstream_task: "up".into(), presentation_id: InteractionId("up-result".into()), pr_id: upstream_id, head: upstream.into() });
        state
    }

    fn listed(repo: &Repo, state: &DomainState, tips: &Tips) -> Vec<alondra_domain_model::ValidationItem> {
        let mut command = Command::ReadyForValidation { pull_request: None, task_id: "t".into(), head: String::new(), items: vec![], scope: vec![], unpassed: vec![] };
        stamp_with(repo, &CommitReadings::default(), state, &mut command, tips).unwrap();
        let Command::ReadyForValidation { items, .. } = command else { unreachable!() };
        items
    }

    #[test]
    fn a_stacked_task_lists_nothing_the_ledger_of_its_commit_holds_valid_whatever_its_base() {
        let repo = Repo::new(base());
        let head = implemented(&repo);
        let upstream = repo.commit('2', ledger_for(&repo, &head));
        let own = repo.commit('3', repo.tree(&upstream).with("README.md", "Refunds\n"));
        let state = stacked_on(state_with(task(ExecutionRole::Implementer)), &upstream);
        assert_eq!(check(&repo, state.clone()), Ok(DeliveryCheck::Validated), "the upstream's entries are valid on its worktree's commit");
        assert_eq!(named(&listed(&repo, &state, &Tips::new())), Vec::<String>::new(), "with no pull request of its own");
        let mut targeting_upstream = with_pr(state, "owner/repo", 2, &own);
        targeting_upstream.pull_requests.get_mut(&alondra_domain_model::PrId("github.com/owner/repo#2".into())).unwrap().base = "t-up".into();
        assert_eq!(named(&listed(&repo, &targeting_upstream, &Tips::new())), Vec::<String>::new(), "with its pull request on the upstream's branch");
    }

    // spec: task-flow/blocked-delivery/base-missing-is-refused [unit]
    #[test]
    fn a_tip_of_the_base_the_worktree_lacks_is_refused_and_opens_no_round() {
        let repo = Repo::new(base());
        let head = implemented(&repo);
        let state = with_pr(state_with(task(ExecutionRole::Implementer)), "owner/repo", 2, &head);
        let id = alondra_domain_model::PrId("github.com/owner/repo#2".into());
        let mut command = Command::ReadyForValidation { pull_request: None, task_id: "t".into(), head: String::new(), items: vec![], scope: vec![], unpassed: vec![] };
        let refused = stamp_with(&repo, &CommitReadings::default(), &state, &mut command, &Tips::from([(id, github_base("main", sha('9')))])).unwrap_err();
        assert_eq!(refused.code, "base_missing");
        assert!(refused.message.contains("git fetch origin main"), "{}", refused.message);
        assert!(refused.message.contains("rebase"), "{}", refused.message);
        let Command::ReadyForValidation { head, items, .. } = &command else { unreachable!() };
        assert_eq!((head.clone(), named(items)), (String::new(), Vec::<String>::new()), "the command carries no commit and nothing to validate, so no round opens");
    }

    #[test]
    fn a_stacked_task_whose_pull_request_targets_the_default_branch_lists_nothing_its_ledger_holds_valid() {
        let repo = Repo::new(base().with("alondra.toml", &format!("{SETTINGS}ignore = [\"README.md\"]\n")));
        let head = implemented(&repo);
        let upstream = repo.commit('2', ledger_for(&repo, &head));
        let own = repo.commit('3', repo.tree(&upstream).with("README.md", "Refunds\n"));
        let state = with_pr(stacked_on(state_with(task(ExecutionRole::Implementer)), &upstream), "owner/repo", 2, &own);
        let own_id = alondra_domain_model::PrId("github.com/owner/repo#2".into());
        assert_eq!(check(&repo, state.clone()), Ok(DeliveryCheck::Validated), "the upstream's entries are valid on the commit of its pull request");
        assert_eq!(named(&listed(&repo, &state, &Tips::from([(own_id.clone(), github_base("main", sha('0')))]))), Vec::<String>::new());
        assert_eq!(named(&listed(&repo, &state, &Tips::new())), Vec::<String>::new());
        assert_eq!(named(&listed(&repo, &state, &Tips::from([(own_id, github_base("t-up", upstream.clone()))]))), Vec::<String>::new());
    }

    /// `billing` implemented in the repository `owner/app`.
    fn in_app() -> Repo {
        let repo = Repo::new(base());
        repo.origins.lock().unwrap().insert(PathBuf::from("/worktree"), "owner/app".into());
        implemented(&repo);
        repo
    }

    // spec: task-flow/other-repository/validation-ignores-another-repository [unit]
    #[test]
    fn a_pull_request_of_another_repository_never_gives_the_base() {
        let repo = in_app();
        let state = state_with(task(ExecutionRole::Implementer));
        let alone = listed(&repo, &state, &Tips::new());
        let other = with_pr(state, "owner/tool", 1, &sha('7'));
        let id = alondra_domain_model::PrId("github.com/owner/tool#1".into());
        assert_eq!(listed(&repo, &other, &Tips::from([(id, github_base("main", sha('9')))])), alone);
    }

    // spec: task-flow/other-repository/own-pull-request-gives-the-base [unit]
    #[test]
    fn the_base_comes_from_the_pull_request_of_the_tasks_own_repository() {
        let repo = in_app();
        let state = with_pr(with_pr(state_with(task(ExecutionRole::Implementer)), "owner/tool", 1, &sha('7')), "owner/app", 2, &sha('6'));
        let tips = Tips::from([
            (alondra_domain_model::PrId("github.com/owner/tool#1".into()), github_base("main", sha('9'))),
            (alondra_domain_model::PrId("github.com/owner/app#2".into()), github_base("main", sha('8'))),
        ]);
        let mut command = Command::ReadyForValidation { pull_request: None, task_id: "t".into(), head: String::new(), items: vec![], scope: vec![], unpassed: vec![] };
        let refused = stamp_with(&repo, &CommitReadings::default(), &state, &mut command, &tips).unwrap_err();
        assert!(refused.message.contains(&sha('8')) && !refused.message.contains(&sha('9')), "{}", refused.message);
    }

    // spec: task-flow/blocked-delivery/round-and-delivery-agree [unit]
    #[test]
    fn recording_what_the_round_lists_lets_its_delivery_through() {
        let repo = Repo::new(base());
        let c1 = implemented(&repo);
        let project = engine::load(&repo.tree(&c1)).unwrap();
        let judged = ["billing.partial/part", "billing.partial/alone"].map(|scenario| project.verdict(scenario, engine::Kind::Adequate, engine::Verdict::Met, &[]).unwrap());
        let c2 = repo.commit('2', judged.into_iter().fold(repo.tree(&c1), |tree, entry| tree.with_bytes(&entry.path, entry.bytes)));
        let mut state = state_with(task(ExecutionRole::Implementer));
        let task = state.tasks.get_mut(&TaskId::from("t")).unwrap();
        task.stages = Default::default();
        task.specs.approved = Some(serde_json::from_value(serde_json::json!({ "card": "plan", "revision": 1, "level": "light", "mode": "committed", "files": {} })).expect("approved specs as stored"));
        let items = listed(&repo, &state, &Tips::new());
        assert_eq!(named(&items), ["billing/unit suite"], "the spec engine lists only the suite as not valid on c2");
        assert_eq!(Some(items[0].inputs.clone()), engine::load(&repo.tree(&c2)).unwrap().fingerprint("billing/unit", engine::Kind::Suite));
        let task = state.tasks.get_mut(&TaskId::from("t")).unwrap();
        task.validation.rounds.push(ValidationRound { number: 2, head: c2.clone(), implemented: c2.clone(), pr: None,
            items: items.iter().map(|item| RoundItem { subject: item.subject.clone(), kind: item.kind, inputs: item.inputs.clone(), state: ValidationState::Running, reason: None, rejected: false }).collect(),
            scope: vec![], state: RoundState::Validating, generation: None, findings: None, retried: false, returned: false });
        let mut record = record_suite("an agent's guess");
        stamp_with(&repo, &CommitReadings::default(), &state, &mut record, &Tips::new()).unwrap();
        let Command::RecordValidation { inputs, listed: on_c2, .. } = &record else { unreachable!() };
        assert_eq!(*inputs, items[0].inputs, "recorded at the round's commit");
        assert_eq!(on_c2.as_deref(), Some(items.as_slice()));
        let task = state.tasks.get_mut(&TaskId::from("t")).unwrap();
        task.validation.push_record(ValidationRecord { subject: "billing/unit".into(), kind: ValidationKind::Suite, inputs: inputs.clone(),
            verdict: ValidationVerdict::Met, round: 2, generation: 3, reasoning: None, nearest_wrong: None, output: None, evidence: vec![], revision: 2 });
        task.validation.current_mut().unwrap().items[0].state = ValidationState::Met;
        let c3 = suite_run(&repo, &c2, '3');

        assert_eq!(check(&repo, with_pr(state, "ana/app", 1, &c3)), Ok(DeliveryCheck::Validated), "the pull request at c3, which adds the suite's entry, is delivered");
    }

    fn record(subject: &str, kind: ValidationKind) -> Command {
        Command::RecordValidation { task_id: "t".into(), subject: subject.into(), check: kind, verdict: ValidationVerdict::Met, reasoning: Some("Checked".into()), nearest_wrong: None,
            output: None, evidence: vec![], inputs: String::new(), listed: None, head: None }
    }

    fn recorded_inputs(command: &Command) -> &str {
        let Command::RecordValidation { inputs, .. } = command else { unreachable!() };
        inputs
    }

    // spec: task-flow/round-readings/one-reading-per-round [unit]
    #[test]
    fn a_round_reads_each_of_its_commits_once_however_many_validations_it_records() {
        let repo = Repo::new(base());
        let head = implemented(&repo);
        let readings = CommitReadings::default();
        let mut ready = Command::ReadyForValidation { pull_request: None, task_id: "t".into(), head: String::new(), items: vec![], scope: vec![], unpassed: vec![] };
        stamp_with(&repo, &readings, &state_with(task(ExecutionRole::Implementer)), &mut ready, &Tips::new()).unwrap();
        let state = validated(&repo, &head, false);
        let project = engine::load(&repo.tree(&head)).unwrap();
        let five = [("billing/unit", ValidationKind::Suite), ("billing.partial/part", ValidationKind::Adequate), ("billing.partial/alone", ValidationKind::Adequate),
            ("billing/unit", ValidationKind::Suite), ("billing.partial/part", ValidationKind::Adequate)];
        for (subject, kind) in five {
            let mut command = record(subject, kind);
            stamp_with(&repo, &readings, &state, &mut command, &Tips::new()).unwrap();
            assert_eq!(Some(recorded_inputs(&command).to_owned()), project.fingerprint(subject, kind.engine().unwrap()), "{subject} is recorded at its fingerprint on the round's commit");
        }
        assert_eq!(repo.reads(&head), 1, "the round's commit is read once");
        assert!(repo.reads(&sha('0')) <= 1, "its base is read at most once: {}", repo.reads(&sha('0')));
    }

    // spec: task-flow/round-readings/simultaneous-calls-share-a-reading [unit]
    #[tokio::test(flavor = "multi_thread")]
    async fn two_records_that_need_the_rounds_commit_at_once_share_one_reading() {
        let repo = std::sync::Arc::new(Repo::new(base()));
        let head = implemented(&repo);
        let state = std::sync::Arc::new(validated(&repo, &head, false));
        let readings = std::sync::Arc::new(CommitReadings::default());
        let (told, events) = std::sync::mpsc::channel();
        let (release, gate) = std::sync::mpsc::channel();
        *repo.entered.lock().unwrap() = Some(told.clone());
        *readings.1.lock().unwrap() = Some(told);
        *repo.gate.lock().unwrap() = Some(gate);
        let stamped = |subject: &'static str, kind: ValidationKind| {
            let (repo, readings, state) = (repo.clone(), readings.clone(), state.clone());
            alondra_core::clock::spawn_blocking(move || {
                let mut command = record(subject, kind);
                stamp_with(&*repo, &readings, &state, &mut command, &Tips::new()).map(|()| command)
            })
        };
        let first = stamped("billing/unit", ValidationKind::Suite);
        assert_eq!(events.recv().unwrap(), format!("git reads {head}"));
        let second = stamped("billing.partial/part", ValidationKind::Adequate);
        assert_eq!(events.recv().unwrap(), format!("waits for the reading of {head}"), "the second record arrived while git was still reading for the first");
        release.send(()).unwrap();
        let (unit, part) = (first.await.unwrap().unwrap(), second.await.unwrap().unwrap());
        assert!(!recorded_inputs(&unit).is_empty() && !recorded_inputs(&part).is_empty());
        assert_eq!(repo.reads(&head), 1, "the second record waited for the first one's reading");
    }

    // spec: task-flow/round-readings/failed-reading-is-tried-again [unit]
    #[test]
    fn a_reading_git_could_not_finish_is_tried_again_by_the_next_call() {
        let repo = Repo::new(base());
        let head = implemented(&repo);
        let state = validated(&repo, &head, false);
        let readings = CommitReadings::default();
        repo.failing.lock().unwrap().insert(head.clone());
        let refused = stamp_with(&repo, &readings, &state, &mut record("billing/unit", ValidationKind::Suite), &Tips::new()).unwrap_err();
        assert_eq!(refused.code, "worktree_unreadable");
        repo.failing.lock().unwrap().clear();
        let mut again = record("billing/unit", ValidationKind::Suite);
        stamp_with(&repo, &readings, &state, &mut again, &Tips::new()).unwrap();
        assert!(!recorded_inputs(&again).is_empty());
        assert_eq!(repo.reads(&head), 2, "git read it again");
    }

    // spec: task-flow/round-readings/kept-readings-are-bounded [unit]
    #[test]
    fn the_readings_of_the_last_eight_commits_are_kept() {
        let repo = Repo::new(base());
        let readings = CommitReadings::default();
        let commits: Vec<String> = ('1'..='9').map(|name| repo.commit(name, repo.tree(&sha('0')).with("README.md", &name.to_string()))).collect();
        for commit in &commits {
            readings.read(&repo, Path::new("/worktree"), commit).unwrap();
        }
        for commit in &commits[1..] {
            readings.read(&repo, Path::new("/worktree"), commit).unwrap();
            assert_eq!(repo.reads(commit), 1, "{commit} is one of the last eight and is still kept");
        }
        readings.read(&repo, Path::new("/worktree"), &commits[0]).unwrap();
        assert_eq!(repo.reads(&commits[0]), 2, "the first of nine was no longer kept");
        readings.read(&repo, Path::new("/worktree"), &commits[8]).unwrap();
        assert_eq!(repo.reads(&commits[8]), 1, "the newest is still kept after the first came back");
    }

    /// What the domain's guard says of a final delivery of the task after Alondra read it as the
    /// daemon does: the commit of each open pull request and the worktree's.
    fn check(repo: &Repo, mut state: DomainState) -> Result<DeliveryCheck, String> {
        let task_id = TaskId::from("t");
        let tips = state.open_prs(&state.tasks[&task_id]).map(|pr| (pr.id.clone(), github_base(&pr.base, sha('0')))).collect();
        let readings = spec_reading::read_delivery(repo, &state, &task_id, &[], &tips).map_err(|unread| unread.to_string())?;
        let task = state.tasks.get_mut(&task_id).unwrap();
        for reading in readings {
            task.validation.push_reading(reading);
        }
        let targets: Vec<DeliveryTarget> = state.open_prs(&state.tasks[&task_id]).map(|pr| DeliveryTarget::PullRequest { pr_id: pr.id.clone(), head: pr.head.clone() }).collect();
        Ok(state.delivery_check(&task_id, &targets))
    }

    fn named(items: &[alondra_domain_model::ValidationItem]) -> Vec<String> {
        items.iter().map(|item| format!("{} {}", item.subject, item.kind.as_str())).collect()
    }

    /// The task, with its pull request at the commit that adds `files` to the base, in a project whose
    /// base is `base`.
    fn changing(base: Tree, files: &[(String, &str)], staged: bool) -> (Repo, DomainState) {
        let repo = Repo::new(base);
        let tree = files.iter().fold(repo.tree(&sha('0')), |tree, (path, text)| tree.with(path, text));
        let head = repo.commit('1', tree);
        repo.check_out(&sha('0'));
        let mut task = task(ExecutionRole::Implementer);
        task.stages.staged = staged;
        (repo, with_pr(state_with(task), "ana/app", 1, &head))
    }

    fn file(path: &str) -> (String, &'static str) {
        (path.to_owned(), "x\n")
    }

    // spec: task-flow/uncovered-files/uncovered-refused [unit]
    // spec: task-flow/uncovered-files/every-task-of-the-project [unit]
    #[test]
    fn a_commit_that_changes_a_file_no_component_names_is_read_with_it_uncovered_in_every_kind_of_task() {
        for staged in [true, false] {
            let (repo, state) = changing(base(), &[file("crates/billing/src/lib.rs"), file("tools/report.py")], staged);

            assert_eq!(check(&repo, state), Ok(DeliveryCheck::FilesWithoutSpec { paths: vec!["tools/report.py".into()], total: 1 }), "staged {staged}");
        }
    }

    const REFUNDS: &str = "specs/billing/refunds.feature";
    const REFUNDS_FEATURE: &str = "@spec:billing.refunds\nFeature: Refunds in two steps\n\n  @id:two\n  Scenario: A refund in two steps\n    Given a paid order of 30 EUR\n    When 10 EUR and then 5 EUR are refunded\n    Then the customer receives 15 EUR\n";

    /// What the daemon answers a final delivery of the task: the refusal of its specs first, then
    /// the domain's guard over what Alondra read; nothing when it is presented.
    fn presenting(repo: &Repo, state: DomainState) -> Result<(), DomainError> {
        let task_id = TaskId::from("t");
        if let Some(refused) = crate::spec_checks::delivery_refusal_with(repo, &state, &task_id, &[]) {
            return Err(refused);
        }
        let deliverer = Deliverer::of(&state.tasks[&task_id]);
        check(repo, state).expect("the delivery is read").refusal_to(deliverer).map_or(Ok(()), Err)
    }

    /// The ledger the engine writes for every validation it lists on `commit`, met.
    fn ledger_of_everything_owed(repo: &Repo, commit: &str) -> Tree {
        let tree = repo.tree(commit);
        let project = engine::load(&tree).unwrap();
        project.report(None).items.iter().filter(|item| item.state != engine::State::Valid)
            .filter_map(|item| match item.kind {
                engine::Kind::Suite => item.subject.split_once('/').map(|(component, suite)| project.suite_passed(component, suite).unwrap()),
                engine::Kind::Adequate | engine::Kind::Judged | engine::Kind::Reference => Some(project.verdict(&item.subject, item.kind, engine::Verdict::Met, &[]).unwrap()),
                engine::Kind::Passes => None,
            })
            .fold(tree, |tree, entry| tree.with_bytes(&entry.path, entry.bytes))
    }

    // spec: task-flow/uncovered-files/covered-by-another-component [unit]
    #[test]
    fn a_file_another_component_owns_is_covered() {
        let accounts = |text: &str| text.replace("billing", "accounts");
        let repo = Repo::new(base().with("specs/accounts/boundary.toml", &accounts(BOUNDARY)).with("specs/accounts/partial.feature", &accounts(FEATURE))
            .with("crates/accounts/tests/refunds.rs", &accounts(TESTS)));
        let about_billing = repo.tree(&sha('0')).with("crates/billing/src/lib.rs", "pub fn refund(paid: u32, part: u32) -> u32 { part.min(paid) }\n");
        let implemented = repo.commit('1', about_billing.clone().with("crates/accounts/src/lib.rs", "pub fn balance() -> u32 { 0 }\n"));
        let validated_state = validated(&repo, &implemented, true);
        assert!(validated_state.tasks[&TaskId::from("t")].validation.current().unwrap().items.iter().any(|item| item.subject == "accounts/unit"), "the file is read as the accounts component's");
        let delivered = repo.commit('2', ledger_of_everything_owed(&repo, &implemented));
        let state = with_pr(validated_state, "ana/app", 12, &delivered);
        repo.check_out(&sha('0'));

        assert_eq!(presenting(&repo, state), Ok(()), "every validation it lists is recorded, so the delivery is presented");

        let uncovered = repo.commit('3', about_billing.with("tools/report.py", "x\n"));
        let mut implementer = task(ExecutionRole::Implementer);
        implementer.stages.staged = false;
        let refused = presenting(&repo, with_pr(state_with(implementer), "ana/app", 12, &uncovered)).unwrap_err();
        assert_eq!(refused.code, "files_without_spec", "a file no component owns still holds it: {}", refused.message);
    }

    // spec: task-flow/spec-decision-wait/no-delivery-while-waiting [unit]
    // spec: task-flow/spec-decision-wait/no-delivery-while-waiting-2 [unit]
    #[test]
    fn a_delivery_whose_branch_holds_the_drafted_change_waits_for_the_users_decision() {
        let repo = Repo::new(base());
        let head = repo.commit('1', repo.tree(&sha('0')).with(REFUNDS, REFUNDS_FEATURE));
        let waiting = |state: AmendmentState| {
            let mut task = task(ExecutionRole::Implementer);
            task.stages.staged = false;
            task.stages.runs.clear();
            task.specs.approved = Some(serde_json::from_value(serde_json::json!({ "card": "plan", "revision": 1, "level": "light", "mode": "committed", "files": {} })).expect("approved specs as stored"));
            task.specs.amendments.push(alondra_domain_model::SpecAmendment { id: "a1".into(), reason: "Refund in two steps".into(), state,
                files: SpecFiles::from([(REFUNDS.to_owned(), Some(alondra_domain_model::specs::SpecContent::Text(REFUNDS_FEATURE.to_owned())))]), before: BTreeMap::new(), check: None, card: None, words: None, summary: None, by_user: None });
            with_pr(state_with(task), "ana/app", 7, &head)
        };

        let refused = presenting(&repo, waiting(AmendmentState::Proposed)).unwrap_err();

        assert_eq!(refused.code, "spec_change_open", "never specs_differ while the drafted change waits: {}", refused.message);
        assert_eq!(presenting(&repo, waiting(AmendmentState::Rejected)).unwrap_err().code, "specs_differ", "once rejected, its files are a change nobody approved");
    }

    // spec: task-flow/uncovered-files/ignored-files-pass-and-count [unit]
    #[test]
    fn files_the_settings_ignore_pass_and_are_counted_without_being_named() {
        let ignoring = base().with("alondra.toml", &format!("{SETTINGS}ignore = [\".musts/**\"]\n"));
        let ledger: Vec<(String, &str)> = (0..530).map(|n| file(&format!(".musts/ledger/{n}.json"))).collect();
        let repo = Repo::new(ignoring);
        let tree = ledger.iter().fold(repo.tree(&sha('0')).with("crates/billing/src/lib.rs", "pub fn refund(paid: u32, part: u32) -> u32 { part.min(paid) }\n"), |tree, (path, text)| tree.with(path, text));
        let implemented = repo.commit('1', tree);
        let validated_state = validated(&repo, &implemented, true);
        let delivered = repo.commit('2', ledger_of_everything_owed(&repo, &implemented));
        let state = with_pr(validated_state, "ana/app", 12, &delivered);
        repo.check_out(&sha('0'));

        assert_eq!(presenting(&repo, state.clone()), Ok(()), "ignored files are not files without a spec, so the delivery is presented");
        let shown = shown_of(&repo, &state);
        assert_eq!((shown.ignored, shown.outside), (530, vec![]));
    }

    // spec: task-flow/uncovered-files/project-without-specs [unit]
    // spec: task-flow/specs-without-stages/project-without-specs-unchanged [unit]
    #[test]
    fn a_project_without_settings_has_no_file_without_a_spec() {
        let (repo, state) = changing(Tree(BTreeMap::new()).with("README.md", "x\n"), &[file("tools/report.py")], false);
        let task_id = TaskId::from("t");
        let tips = state.open_prs(&state.tasks[&task_id]).map(|pr| (pr.id.clone(), github_base(&pr.base, sha('0')))).collect();
        let readings = spec_reading::read_delivery(&repo, &state, &task_id, &[], &tips).unwrap();

        assert!(!readings.is_empty() && readings.iter().all(|reading| !reading.specs && reading.owed.is_empty() && reading.problems.is_empty()), "{readings:?}");
        assert_eq!(check(&repo, state), Ok(DeliveryCheck::NotGated));
    }

    // spec: task-flow/specs-without-stages/unvalidated-legacy-refused [unit]
    #[test]
    fn a_pull_request_commit_alondra_cannot_read_refuses_a_task_that_already_reads_as_a_project_with_specs() {
        let (repo, mut state) = changing(base(), &[file("crates/billing/src/lib.rs")], false);
        let task_id = TaskId::from("t");
        let tips: BTreeMap<_, _> = state.open_prs(&state.tasks[&task_id]).map(|pr| (pr.id.clone(), github_base(&pr.base, sha('0')))).collect();
        assert_eq!(spec_reading::read_delivery(&repo, &state, &task_id, &[], &tips).map(|readings| readings.len()), Ok(1), "its pull request's commit is read");
        let task = state.tasks.get_mut(&task_id).unwrap();
        task.validation.push_reading(alondra_domain_model::CommitReading { commit: sha('1'), worktree: false, specs: true, owed: vec![], problems: vec![], since: None, changed: vec![], base: None, tip: None, pr_base: Some("main".into()), default_branch: Some("main".into()), spec_changes: vec![], uncovered: vec![], uncovered_count: 0, rejected: vec![], repository: None, merged: None, shared_ledger: None });
        let pr = state.pull_requests.find_mut(|_, _| true).unwrap();
        pr.head = sha('9');

        let refused = spec_reading::read_delivery(&repo, &state, &task_id, &[], &tips).unwrap_err().to_string();
        assert!(refused.contains("cannot be read"), "{refused}");
    }

    // spec: task-flow/uncovered-files/many-uncovered [unit]
    #[test]
    fn many_uncovered_files_are_kept_by_count_and_named_twenty_at_a_time() {
        let files: Vec<(String, &str)> = (0..45).map(|n| file(&format!("tools/file-{n:02}.py"))).collect();
        let (repo, state) = changing(base(), &files, false);

        let held = check(&repo, state).unwrap();

        let DeliveryCheck::FilesWithoutSpec { paths, total } = &held else { panic!("{held:?}") };
        assert_eq!((paths.len(), *total), (45, 45));
        let said = held.refusal(None).unwrap();
        assert_eq!(said.code, "files_without_spec");
        assert!(said.message.contains(&paths[..20].join(", ")) && said.message.contains("and 25 more") && !said.message.contains("file-20.py"), "{}", said.message);
    }

    #[test]
    fn a_validators_delivery_passes_when_every_ledger_entry_is_one_it_recorded_and_only_the_ledger_changed() {
        let repo = Repo::new(base());
        let head = implemented(&repo);
        let state = validated(&repo, &head, true);
        repo.commit('2', ledger_for(&repo, &head));
        assert_eq!(check(&repo, state.clone()), Ok(DeliveryCheck::Validated));
        let shown = shown_of(&repo, &state);
        let scenarios: Vec<&str> = shown.specs.iter().flat_map(|spec| &spec.scenarios).map(|scenario| scenario.id.as_str()).collect();
        assert_eq!(scenarios, ["billing.partial/part", "billing.partial/alone"]);
        let part = &shown.specs[0].scenarios[0];
        assert!(part.states.iter().all(|(_, state)| state == "valid"));
        assert_eq!((part.tests[0].path.as_str(), part.tests[0].line, part.tests[0].suites.clone()), ("crates/billing/tests/refunds.rs", 1, vec!["billing/unit".to_owned()]));
        assert_eq!(part.verdicts[0].verdict, ValidationVerdict::Met);
        assert!(shown.outside.is_empty());
    }

    #[test]
    fn a_validators_delivery_may_also_carry_the_ledger_the_done_check_records_but_nothing_else() {
        let repo = Repo::new(base());
        let head = implemented(&repo);
        let state = validated(&repo, &head, true);
        repo.commit('2', ledger_for(&repo, &head));
        let done_check = ledger_for(&repo, &head).with(".musts/ledger/root%2Fbazel-test-root", "inputs = \"sha256:11\"\n");
        repo.commit('3', done_check.clone());
        assert_eq!(check(&repo, state.clone()), Ok(DeliveryCheck::Validated), "the check's own record, committed after the spec ledger, is not a change of the work");
        repo.commit('4', done_check.with("README.md", "Refunds\n"));
        assert_eq!(check(&repo, state), Ok(DeliveryCheck::ChangedAfterValidation { since: head, paths: vec!["README.md".into()] }), "any other file still refuses it");
    }

    #[test]
    fn only_the_ledger_of_the_specs_and_the_one_of_the_done_check_are_left_out_of_what_a_validator_changed() {
        let paths = ["crates/billing/src/lib.rs", "specs/ledger/billing/suites/unit.toml", ".musts/ledger/root%2Fbazel-test-root", ".musts/state.sqlite", "specs/ledger-notes.md"].map(String::from).to_vec();
        assert_eq!(spec_reading::outside_ledgers(paths, &["specs/ledger/".to_owned(), spec_reading::DONE_CHECK_LEDGER.to_owned()]), ["crates/billing/src/lib.rs", ".musts/state.sqlite", "specs/ledger-notes.md"]);
    }

    #[test]
    fn the_card_of_a_continuations_delivery_shows_what_the_validator_of_its_original_recorded() {
        let repo = Repo::new(base());
        let head = implemented(&repo);
        let mut state = validated(&repo, &head, true);
        let mut original = state.tasks.remove(&TaskId::from("t")).unwrap();
        original.id = "t-original".into();
        original.state = TaskState::Cancelled;
        let mut continuation = task(ExecutionRole::Validator);
        continuation.continues = Some(original.id.clone());
        state.tasks.insert(original.id.clone(), original);
        state.tasks.insert("t".into(), continuation);
        repo.commit('2', ledger_for(&repo, &head));
        let shown = shown_of(&repo, &state);
        assert_eq!(shown.suites.iter().map(|suite| (suite.id.as_str(), suite.verdict)).collect::<Vec<_>>(), [("billing/unit", Some(ValidationVerdict::Met))]);
        let verdicts: Vec<(&str, Option<&str>)> = shown.specs.iter().flat_map(|spec| &spec.scenarios)
            .flat_map(|scenario| scenario.verdicts.iter().map(move |verdict| (scenario.id.as_str(), verdict.reasoning.as_deref()))).collect();
        assert_eq!(verdicts, [("billing.partial/part", Some("Checked")), ("billing.partial/alone", Some("Checked"))]);
    }

    #[test]
    fn a_ledger_written_by_hand_counts_like_any_other() {
        let repo = Repo::new(base());
        let head = implemented(&repo);
        let state = validated(&repo, &head, false);
        assert!(state.tasks[&TaskId::from("t")].validation.records.is_empty(), "no validator recorded anything");
        repo.commit('2', ledger_for(&repo, &head));
        assert_eq!(check(&repo, state), Ok(DeliveryCheck::Validated));
    }

    #[test]
    fn a_test_weakened_after_its_judgment_leaves_the_delivery_not_validated() {
        let repo = Repo::new(base());
        let head = implemented(&repo);
        let state = validated(&repo, &head, true);
        let weakened = ledger_for(&repo, &head).with("crates/billing/tests/refunds.rs", &TESTS.replace("assert_eq!(refund(30, 10), 10);", ""));
        repo.commit('2', weakened);
        let Ok(DeliveryCheck::Listed { items, .. }) = check(&repo, state) else { panic!("the weakened test owes its judgment again") };
        assert!(named(&items).contains(&"billing.partial/part adequate".to_owned()), "{items:?}");
    }

    #[test]
    fn anything_but_the_ledger_changed_after_the_validated_commit_is_refused() {
        let repo = Repo::new(base());
        let head = implemented(&repo);
        let state = validated(&repo, &head, true);
        repo.commit('2', ledger_for(&repo, &head).with("README.md", "Refunds\n"));
        assert_eq!(check(&repo, state), Ok(DeliveryCheck::ChangedAfterValidation { since: head.clone(), paths: vec!["README.md".into()] }));
    }

    #[test]
    fn the_implementer_cannot_deliver_while_something_is_owed_and_delivers_as_today_when_nothing_is() {
        let repo = Repo::new(base());
        implemented(&repo);
        let state = state_with(task(ExecutionRole::Implementer));
        let owed = check(&repo, state.clone()).unwrap();
        assert_eq!(owed.refusal(Some(ExecutionRole::Implementer)).unwrap().code, "validation_required");
        let unchanged = Repo::new(ledger_for(&Repo::new(base()), &sha('0')));
        assert_eq!(check(&unchanged, state), Ok(DeliveryCheck::Validated));
    }

    #[test]
    fn a_refusal_for_a_stale_suite_says_the_fingerprint_the_ledger_expected_and_the_one_found() {
        let repo = Repo::new(ledger_for(&Repo::new(base()), &sha('0')));
        let expected = engine::load(&repo.tree(&sha('0'))).unwrap().recorded("billing/unit", engine::Kind::Suite).unwrap().inputs;
        let changed = repo.tree(&sha('0')).with("crates/billing/src/lib.rs", "pub fn refund() { /* changed */ }\n");
        repo.commit('1', changed);
        let found = engine::load(&repo.tree(&sha('1'))).unwrap().fingerprint("billing/unit", engine::Kind::Suite).unwrap();
        let refusal = check(&repo, state_with(task(ExecutionRole::Implementer))).unwrap().refusal(Some(ExecutionRole::Implementer)).unwrap();
        let line = format!("billing/unit (suite): the ledger expects {expected}, the commit has {found}");
        assert!(refusal.message.contains(&line), "{}", refusal.message);
    }

    #[test]
    fn a_project_without_specs_is_never_gated() {
        let repo = Repo::new(Tree(BTreeMap::new()).with("src/lib.rs", "fn main() {}\n"));
        assert_eq!(check(&repo, state_with(task(ExecutionRole::Implementer))), Ok(DeliveryCheck::NotGated));
    }

    #[test]
    fn an_implementer_cannot_deliver_while_a_change_of_the_specs_is_open() {
        let unchanged = Repo::new(ledger_for(&Repo::new(base()), &sha('0')));
        let mut task = task(ExecutionRole::Implementer);
        task.specs.amendments.push(alondra_domain_model::SpecAmendment { id: "a1".into(), reason: "Refund in two steps".into(), state: alondra_domain_model::AmendmentState::Requested,
            files: SpecFiles::new(), before: BTreeMap::new(), check: None, card: None, words: None, summary: None, by_user: None });
        assert_eq!(check(&unchanged, state_with(task)), Ok(DeliveryCheck::SpecChangeOpen));
    }

    #[test]
    fn the_guard_reads_the_commit_of_the_delivered_pull_request_not_the_one_checked_out() {
        let repo = Repo::new(base());
        let head = implemented(&repo);
        let validated_commit = repo.commit('2', ledger_for(&repo, &head));
        let code = repo.tree(&validated_commit).with("crates/billing/src/lib.rs", "pub fn refund(paid: u32, _: u32) -> u32 { paid }\n");
        let pushed = repo.commit('3', code);
        repo.check_out(&validated_commit);
        let state = with_pr(validated(&repo, &head, true), "ana/app", 1, &pushed);
        assert!(!check(&repo, state).unwrap().admits(), "the pull request carries code no validator checked");
        let unknown = with_pr(validated(&repo, &head, true), "ana/site", 2, &sha('9'));
        assert!(check(&repo, unknown).is_err(), "a pull request whose commit Alondra cannot read is refused, whatever a remote says");

        repo.check_out(&sha('0'));
        let implementer = with_pr(state_with(task(ExecutionRole::Implementer)), "ana/app", 1, &head);
        let owed = check(&repo, implementer).unwrap();
        assert_eq!(owed.refusal(Some(ExecutionRole::Implementer)).unwrap().code, "suites_not_passed", "checking out main does not hide the pull request");
    }

    // spec: task-flow/uncovered-files/ignoring-needs-approval [unit]
    #[test]
    fn a_branch_that_adds_an_ignore_pattern_is_refused_as_a_change_of_specs() {
        let repo = Repo::new(base());
        let ignoring = repo.tree(&sha('0')).with("alondra.toml", &format!("{SETTINGS}ignore = [\"tools/**\"]\n"))
            .with("tools/release.py", "print(1)\n");
        let head = repo.commit('1', ignoring);
        repo.check_out(&sha('0'));
        let state = with_pr(state_with(task(ExecutionRole::Implementer)), "ana/app", 1, &head);
        let refused = check(&repo, state).unwrap();
        assert_eq!(refused, DeliveryCheck::SpecsDiffer { unapproved: vec!["alondra.toml in pull request ana/app#1".into()], other: vec![], missing: vec![] });
        let refusal = refused.refusal(Some(ExecutionRole::Implementer)).unwrap();
        assert_eq!(refusal.code, "specs_differ");
        assert!(refusal.message.contains("alondra.toml"), "{}", refusal.message);
    }

    #[test]
    fn a_branch_that_turns_specs_off_is_refused_on_its_pull_requests_commit() {
        let repo = Repo::new(base());
        let off = repo.tree(&sha('0')).with("alondra.toml", "format = 1\n\n[specs]\nenabled = false\n")
            .with("crates/billing/src/lib.rs", "pub fn refund(paid: u32, _: u32) -> u32 { paid }\n");
        let head = repo.commit('1', off);
        repo.check_out(&sha('0'));
        let state = with_pr(state_with(task(ExecutionRole::Implementer)), "ana/app", 1, &head);
        let refused = check(&repo, state).unwrap();
        assert_eq!(refused, DeliveryCheck::SpecsDiffer { unapproved: vec!["alondra.toml in pull request ana/app#1".into()], other: vec![], missing: vec![] });
        assert_eq!(refused.refusal(Some(ExecutionRole::Implementer)).unwrap().code, "specs_differ");
    }

    // spec: task-flow/uncovered-files/ignoring-needs-approval [unit]
    #[test]
    fn a_branch_that_adds_an_ignore_pattern_the_user_never_approved_is_refused_as_a_change_of_specs() {
        let repo = Repo::new(base());
        let ignoring = repo.tree(&sha('0')).with("alondra.toml", &format!("{SETTINGS}ignore = [\"tools/**\"]\n"))
            .with("tools/report.py", "print('report')\n");
        let head = repo.commit('1', ignoring);
        repo.check_out(&sha('0'));
        let state = with_pr(state_with(task(ExecutionRole::Implementer)), "ana/app", 1, &head);
        let refused = check(&repo, state).unwrap();
        assert_eq!(refused, DeliveryCheck::SpecsDiffer { unapproved: vec!["alondra.toml in pull request ana/app#1".into()], other: vec![], missing: vec![] });
        let refusal = refused.refusal(Some(ExecutionRole::Implementer)).unwrap();
        assert_eq!(refusal.code, "specs_differ");
        assert!(refusal.message.contains("alondra.toml"), "{}", refusal.message);
    }

    #[test]
    fn a_pull_requests_commit_is_compared_with_the_base_github_reports_never_with_the_repositorys_references() {
        let repo = Repo::new(base());
        let off = repo.tree(&sha('0')).with("alondra.toml", "format = 1\n\n[specs]\nenabled = false\n")
            .with("crates/billing/src/lib.rs", "pub fn refund(paid: u32, _: u32) -> u32 { paid }\n");
        let head = repo.commit('1', off);
        *repo.own_base.lock().unwrap() = true;
        let state = with_pr(state_with(task(ExecutionRole::Implementer)), "ana/app", 1, &head);
        assert_eq!(check(&repo, state).unwrap(), DeliveryCheck::SpecsDiffer { unapproved: vec!["alondra.toml in pull request ana/app#1".into()], other: vec![], missing: vec![] },
            "the local default branch pointed at the commit itself changes nothing");
    }

    #[test]
    fn a_commit_that_turns_specs_off_is_never_taken_without_comparing_it_with_its_base() {
        let repo = Repo::new(base());
        let off = repo.tree(&sha('0')).with("alondra.toml", "format = 1\n\n[specs]\nenabled = false\n")
            .with("crates/billing/src/lib.rs", "pub fn refund(paid: u32, _: u32) -> u32 { paid }\n");
        let head = repo.commit('1', off);
        let state = with_pr(state_with(task(ExecutionRole::Implementer)), "ana/app", 1, &head);
        let tips = state.open_prs(&state.tasks[&TaskId::from("t")]).map(|pr| (pr.id.clone(), github_base(&pr.base, sha('8')))).collect();
        let refused = spec_reading::read_delivery(&repo, &state, &"t".into(), &[], &tips).unwrap_err().to_string();
        assert!(refused.contains("ana/app#1") && refused.contains("cannot be read"), "{refused}");
        assert!(spec_reading::read_delivery(&repo, &state, &"t".into(), &[], &Default::default()).unwrap_err().to_string().contains("did not report the base branch"));
        *repo.no_base.lock().unwrap() = true;
        assert!(spec_reading::read_delivery(&repo, &state_with(task(ExecutionRole::Implementer)), &"t".into(), &[], &Default::default()).is_err(), "a worktree commit whose base cannot be read is not read");
    }

    /// A task in stages of `owner/app` whose only pull request is `owner/lib#2`, at a commit holding
    /// `tree` that only a worktree of `owner/lib` has; the task holds that worktree when `held`.
    fn other_repository(tree: Tree, held: bool) -> (Repo, DomainState) {
        let repo = Repo::new(base());
        implemented(&repo);
        repo.origins.lock().unwrap().insert(PathBuf::from("/worktree"), "owner/app".into());
        if held {
            repo.origins.lock().unwrap().insert(PathBuf::from("/lib"), "owner/lib".into());
        }
        repo.commits.lock().unwrap().insert(sha('a'), tree);
        repo.homes.lock().unwrap().insert(sha('a'), PathBuf::from("/lib"));
        (repo, with_pr(state_with(task(ExecutionRole::Implementer)), "owner/lib", 2, &sha('a')))
    }

    fn read_as_delivered(repo: &Repo, state: &DomainState) -> Result<Vec<CommitReading>, DomainError> {
        let tips: BTreeMap<_, _> = state.open_prs(&state.tasks[&TaskId::from("t")]).map(|pr| (pr.id.clone(), github_base(&pr.base, sha('0')))).collect();
        spec_reading::read_delivery(repo, state, &"t".into(), &[], &tips).map_err(|unread| delivery_not_read(&unread))
    }

    // spec: task-flow/other-repository-prs/blocked-train-is-delivered [unit]
    #[test]
    fn a_task_in_stages_delivers_its_pull_request_of_another_repository_read_in_its_worktree_of_it() {
        let (repo, state) = other_repository(Tree(BTreeMap::new()).with("src/parser.rs", "pub fn parse() {}\n"), true);
        let readings = read_as_delivered(&repo, &state).unwrap_or_else(|refused| panic!("refused with {}: {}", refused.code, refused.message));
        let lib = readings.iter().find(|reading| reading.commit == sha('a')).expect("the pull request's commit is read");
        assert_eq!((lib.repository.as_deref(), lib.specs), (Some("owner/lib"), false), "read in the worktree of owner/lib, which has no specs");
        assert_eq!(check(&repo, state), Ok(DeliveryCheck::NotGated), "nothing more is asked of a repository without specs");
    }

    const APPROVED_OWNS: &str = "owns = [\"crates/billing/**\", \"crates/refunds/**\"]\n";
    const MAIN_TESTS: &str = "tests = [\"crates/billing/tests/*.rs\", \"crates/billing/tests/more/*.rs\"]\n";
    const BOUNDARY_PATH: &str = "specs/billing/boundary.toml";

    fn boundary(owns: Option<&str>, tests: Option<&str>) -> String {
        let mut text = BOUNDARY.to_owned();
        if let Some(owns) = owns { text = text.replace("owns = [\"crates/billing/**\"]\n", owns) }
        if let Some(tests) = tests { text = text.replace("tests = [\"crates/billing/tests/*.rs\"]\n", tests) }
        text
    }

    /// A task whose approved specs add a line to the owns list of the billing boundary, from what
    /// the base branch held when it was proposed.
    fn approving_boundary() -> DomainState {
        let mut task = task(ExecutionRole::Implementer);
        let text = |text: String| Some(alondra_domain_model::specs::SpecContent::Text(text));
        let files = SpecFiles::from([(BOUNDARY_PATH.to_owned(), text(boundary(Some(APPROVED_OWNS), None)))]);
        let check = alondra_domain_model::SpecCheck { mode: alondra_domain_model::SpecMode::Committed, before: SpecFiles::from([(BOUNDARY_PATH.to_owned(), text(BOUNDARY.to_owned()))]), ..Default::default() };
        task.specs.approve(&InteractionId("plan-t".into()), 1, alondra_domain_model::SpecLevel::Light, &files, &check);
        state_with(task)
    }

    /// What Alondra reads of the pull request's commit holding `tree`, merged with main at `moved`,
    /// a commit where main added a line to the tests list of the billing boundary.
    fn read_merged(tree: impl Fn(&Repo, &str) -> Tree) -> Vec<alondra_domain_model::SpecFileChange> {
        let repo = Repo::new(base());
        let moved = repo.commit('5', repo.tree(&sha('0')).with(BOUNDARY_PATH, &boundary(None, Some(MAIN_TESTS))));
        let merged = repo.commit('6', tree(&repo, &moved));
        repo.forks.lock().unwrap().insert((merged.clone(), moved.clone()), moved.clone());
        let state = approving_boundary();
        let task = &state.tasks[&TaskId::from("t")];
        spec_reading::read_commit(&repo, Path::new("/worktree"), &spec_reading::ApprovedFiles::new(&repo, &state, task, Path::new("/worktree")), &merged, Some(&github_base("main", moved)))
            .unwrap().spec_changes
    }

    // spec: task-flow/approved-reference-sections/pull-request-merged-main-cleanly [unit]
    #[test]
    fn a_pull_request_that_merged_main_cleanly_holds_the_approved_boundary_as_approved() {
        let changes = read_merged(|repo, moved| repo.tree(moved).with(BOUNDARY_PATH, &boundary(Some(APPROVED_OWNS), Some(MAIN_TESTS))));
        assert_eq!(changes, [], "main's line with the approved one over it is what the approval allows");
    }

    // spec: task-flow/approved-reference-sections/pull-request-edited-after-merge [unit]
    // spec: task-flow/approved-reference-sections/unapproved-change-by-the-task [unit]
    #[test]
    fn a_pull_request_that_edits_the_approved_boundary_after_merging_main_or_another_spec_is_read_with_them_changed() {
        let edited = "owns = [\"crates/billing/**\", \"crates/refunds/**\", \"crates/credits/**\"]\n";
        let changes = read_merged(|repo, moved| repo.tree(moved).with(BOUNDARY_PATH, &boundary(Some(edited), Some(MAIN_TESTS)))
            .with("specs/billing/partial.feature", &FEATURE.replace("10 EUR are refunded", "12 EUR are refunded")));
        let found: Vec<(&str, bool)> = changes.iter().map(|change| (change.path.as_str(), change.approved)).collect();
        assert_eq!(found, [(BOUNDARY_PATH, true), ("specs/billing/partial.feature", false)]);
    }

    /// The task's own worktree holding the approved boundary as approved, and a worktree of
    /// `owner/lib` with specs of its own, changed from its base and without the billing boundary.
    fn with_lib_worktree() -> (Repo, DomainState) {
        let repo = Repo::new(base());
        let lib_base = Tree(BTreeMap::new()).with("alondra.toml", SETTINGS).with("specs/parser/grammar.feature", "Feature: Grammar\n");
        repo.commits.lock().unwrap().insert(sha('k'), lib_base.clone());
        repo.commits.lock().unwrap().insert(sha('l'), lib_base.with("specs/parser/grammar.feature", "Feature: Grammar of the config\n"));
        repo.checkouts.lock().unwrap().insert(PathBuf::from("/lib"), (sha('l'), sha('k')));
        repo.origins.lock().unwrap().insert(PathBuf::from("/worktree"), "owner/app".into());
        repo.origins.lock().unwrap().insert(PathBuf::from("/lib"), "owner/lib".into());
        repo.commit('1', repo.tree(&sha('0')).with(BOUNDARY_PATH, &boundary(Some(APPROVED_OWNS), None)));
        (repo, approving_boundary())
    }

    // spec: task-flow/other-repository-prs/approved-specs-only-in-own-repository [unit]
    #[test]
    fn the_approved_specs_are_compared_only_with_the_worktrees_of_the_tasks_own_repository() {
        let (repo, state) = with_lib_worktree();
        let refused = crate::spec_checks::delivery_refusal_with(&repo, &state, &"t".into(), &[]).map(|refused| refused.message);
        assert_eq!(refused, None, "neither the boundary owner/lib lacks nor owner/lib's own spec counts");

        let unapproved = |repo: &Repo, name: char| {
            let tree = repo.tree(&sha('1')).with("specs/billing/partial.feature", &FEATURE.replace("10 EUR are refunded", "12 EUR are refunded"));
            repo.commits.lock().unwrap().insert(sha(name), tree);
            sha(name)
        };
        let subagent = PathBuf::from("/subagent");
        repo.origins.lock().unwrap().insert(subagent.clone(), "owner/app".into());
        repo.checkouts.lock().unwrap().insert(subagent.clone(), (unapproved(&repo, '2'), sha('0')));
        let refused = crate::spec_checks::delivery_refusal_with(&repo, &state, &"t".into(), &[]).expect("another worktree of owner/app is still compared");
        assert_eq!(refused.code, "specs_differ");
        assert!(refused.message.contains("specs/billing/partial.feature") && !refused.message.contains("grammar"), "{}", refused.message);

        repo.checkouts.lock().unwrap().remove(&subagent);
        repo.origins.lock().unwrap().remove(&subagent);
        let own = unapproved(&repo, '3');
        repo.check_out(&own);
        let refused = crate::spec_checks::delivery_refusal_with(&repo, &state, &"t".into(), &[]).expect("the own worktree is still compared");
        assert!(refused.message.contains("specs/billing/partial.feature") && !refused.message.contains("grammar"), "{}", refused.message);
    }

    /// A task in stages that approved each `(path, before, approved)`.
    fn approving(files: &[(&str, &str, &str)]) -> DomainState {
        let text = |text: &str| Some(alondra_domain_model::specs::SpecContent::Text(text.to_owned()));
        let approved = files.iter().map(|(path, _, approved)| ((*path).to_owned(), text(approved))).collect::<SpecFiles>();
        let before = files.iter().map(|(path, before, _)| ((*path).to_owned(), text(before))).collect::<SpecFiles>();
        let check = alondra_domain_model::SpecCheck { mode: alondra_domain_model::SpecMode::Committed, before, ..Default::default() };
        let mut task = task(ExecutionRole::Implementer);
        task.specs.approve(&InteractionId("plan-t".into()), 1, alondra_domain_model::SpecLevel::Light, &approved, &check);
        state_with(task)
    }

    fn numbered(number: u64) -> alondra_domain_model::PrId {
        alondra_domain_model::PrId(format!("github.com/ana/app#{number}"))
    }

    fn ended(mut state: DomainState, number: u64, as_: alondra_domain_model::PrState) -> DomainState {
        let pr = state.pull_requests.get_mut(&numbered(number)).unwrap();
        pr.state = as_;
        pr.merged_head = (as_ == alondra_domain_model::PrState::Merged).then(|| pr.head.clone());
        state
    }

    fn in_stack(mut state: DomainState, number: u64, branch: &str, base: &str) -> DomainState {
        let pr = state.pull_requests.get_mut(&numbered(number)).unwrap();
        (pr.branch, pr.base) = (Some(branch.into()), base.into());
        state
    }

    /// What the specs and the bases of a final delivery of `targets` refuse, the worktree at `head`
    /// leaving its base at `base` and GitHub reporting each open pull request's base branch at `tips`.
    fn refused_presenting(repo: &Repo, mut state: DomainState, targets: &[DeliveryTarget], (head, base): (&str, &str), tips: &[(u64, &str)]) -> Option<(String, String)> {
        let task_id = TaskId::from("t");
        repo.origins.lock().unwrap().insert("/worktree".into(), "ana/app".into());
        repo.checkouts.lock().unwrap().insert("/worktree".into(), (head.into(), base.into()));
        *repo.own_base.lock().unwrap() = head == base;
        if let Some(refused) = crate::spec_checks::delivery_refusal_with(repo, &state, &task_id, targets) {
            return Some((refused.code, refused.message));
        }
        let tips = tips.iter().map(|(number, tip)| (numbered(*number), github_base(&state.pull_requests[&numbered(*number)].base, (*tip).into()))).collect();
        for reading in spec_reading::read_delivery(repo, &state, &task_id, targets, &tips).expect("the delivery is read") {
            state.tasks.get_mut(&task_id).unwrap().validation.push_reading(reading);
        }
        let delivered = state.with_open_prs(&task_id, targets);
        let refused = state.delivery_check(&task_id, &delivered).refusal(Some(ExecutionRole::Implementer))?;
        ["specs_differ", "pr_base_unexpected", "validation_unread"].contains(&refused.code.as_str()).then_some((refused.code, refused.message))
    }

    /// `refused_presenting` every open pull request of the task, or a text when it has none.
    fn refused_for_its_specs(repo: &Repo, state: DomainState, worktree: (&str, &str), tips: &[(u64, &str)]) -> Option<(String, String)> {
        let open: Vec<DeliveryTarget> = state.open_prs(&state.tasks[&TaskId::from("t")]).map(|pr| DeliveryTarget::PullRequest { pr_id: pr.id.clone(), head: pr.head.clone() }).collect();
        let targets = if open.is_empty() { vec![DeliveryTarget::Text { text: "Done".into() }] } else { open };
        refused_presenting(repo, state, &targets, worktree, tips)
    }

    const CODE: &str = "crates/billing/src/lib.rs";

    /// Pull request #5 holding `first` in the billing boundary and #6, whose worktree is checked
    /// out, holding `second`; `None` leaves it as main has it. The approved change adds a line to it.
    fn two_pull_requests(first: Option<&str>, second: Option<&str>) -> Option<(String, String)> {
        let repo = Repo::new(base());
        let holding = |digit: char, text: Option<&str>| {
            let tree = repo.tree(&sha('0')).with(CODE, &format!("pub fn part_{digit}() {{}}\n"));
            repo.commit(digit, match text { Some(text) => tree.with(BOUNDARY_PATH, text), None => tree })
        };
        let (five, six) = (holding('1', first), holding('2', second));
        let state = with_pr(with_pr(approving(&[(BOUNDARY_PATH, BOUNDARY, &boundary(Some(APPROVED_OWNS), None))]), "ana/app", 5, &five), "ana/app", 6, &six);
        refused_for_its_specs(&repo, state, (&five, &sha('0')), &[(5, &sha('0')), (6, &sha('0'))])
    }

    // spec: task-flow/approved-specs-across-prs/only-one-needs-the-file [unit]
    #[test]
    fn an_approved_file_is_asked_only_of_the_pull_request_that_carries_it() {
        let approved = boundary(Some(APPROVED_OWNS), None);
        assert_eq!(two_pull_requests(Some(&approved), None), None);
        assert_eq!(two_pull_requests(None, Some(&approved)), None, "whichever carries it");
    }

    // spec: task-flow/approved-specs-across-prs/no-pull-request-carries-it [unit]
    #[test]
    fn an_approved_file_no_pull_request_carries_is_refused_while_it_still_applies() {
        let (code, message) = two_pull_requests(None, None).expect("refused");
        assert_eq!(code, "specs_differ");
        assert!(message.contains("no pull request of this task carries") && message.contains(BOUNDARY_PATH), "{message}");
    }

    // spec: task-flow/approved-specs-across-prs/refusal-names-the-pull-request [unit]
    #[test]
    fn the_refusal_names_the_pull_request_whose_file_nobody_approved() {
        let approved = boundary(Some(APPROVED_OWNS), None);
        let unapproved = boundary(Some("owns = [\"crates/billing/**\", \"crates/credits/**\"]\n"), None);
        let (code, message) = two_pull_requests(Some(&approved), Some(&unapproved)).expect("refused");
        assert_eq!(code, "specs_differ");
        assert!(message.contains(&format!("{BOUNDARY_PATH} in pull request ana/app#6")), "{message}");
        assert!(!message.contains("ana/app#5"), "{message}");
        let (_, message) = two_pull_requests(Some(&unapproved), Some(&approved)).expect("refused in the worktree too");
        assert!(message.contains("crates/credits") && message.contains("in pull request ana/app#5") && !message.contains("ana/app#6"), "{message}");
    }

    /// The approved line, merged with pull request #5, that main changed afterwards.
    fn merged_then_changed_on_main() -> (Repo, DomainState, String) {
        let repo = Repo::new(base());
        let approved = boundary(Some(APPROVED_OWNS), None);
        let merged = repo.commit('1', repo.tree(&sha('0')).with(BOUNDARY_PATH, &approved));
        let main = repo.commit('5', repo.tree(&sha('0')).with(BOUNDARY_PATH, &boundary(Some("owns = [\"crates/billing/**\", \"crates/refunds/mod.rs\"]\n"), None)));
        let state = with_pr(approving(&[(BOUNDARY_PATH, BOUNDARY, &approved)]), "ana/app", 5, &merged);
        (repo, ended(state, 5, alondra_domain_model::PrState::Merged), main)
    }

    // spec: task-flow/approved-specs-across-prs/merged-then-changed-on-main [unit]
    #[test]
    fn an_approved_file_a_pull_request_of_the_task_merged_is_not_asked_again_once_main_changed_it() {
        let (repo, state, main) = merged_then_changed_on_main();
        let head = repo.commit('6', repo.tree(&main).with(CODE, "pub fn other() {}\n"));
        let state = with_pr(state, "ana/app", 6, &head);
        assert_eq!(refused_for_its_specs(&repo, state, (&head, &main), &[(6, &main)]), None);
    }

    /// The approved line merged with pull request #5 and reverted on main since: it applies again.
    fn merged_then_reverted_on_main() -> (Repo, DomainState, String) {
        let (repo, state, _) = merged_then_changed_on_main();
        let main = repo.commit('4', repo.tree(&sha('0')).with(CODE, "pub fn moved_on() {}\n"));
        (repo, state, main)
    }

    // spec: task-flow/approved-specs-across-prs/merged-then-changed-on-main [unit]
    #[test]
    fn an_approved_file_merged_and_then_reverted_on_main_is_not_asked_again() {
        let (repo, state, main) = merged_then_reverted_on_main();
        let head = repo.commit('6', repo.tree(&main).with(CODE, "pub fn other() {}\n"));
        let state = with_pr(state, "ana/app", 6, &head);
        assert_eq!(refused_for_its_specs(&repo, state, (&head, &main), &[(6, &main)]), None);
    }

    #[test]
    fn an_approved_file_the_task_below_merged_is_not_asked_of_the_one_stacked_on_it() {
        let (repo, mut state, main) = merged_then_reverted_on_main();
        let mut below = state.tasks[&TaskId::from("t")].clone();
        below.id = "below".into();
        let task = state.tasks.get_mut(&TaskId::from("t")).unwrap();
        (task.specs.approved, task.pr_id) = (None, None);
        task.stack = Some(alondra_domain_model::StackDependency { upstream_task: "below".into(), presentation_id: "result-below".into(), pr_id: numbered(5), head: sha('1') });
        state.pull_requests.get_mut(&numbered(5)).unwrap().task_id = "below".into();
        state.tasks.insert("below".into(), below);
        let head = repo.commit('6', repo.tree(&main).with(CODE, "pub fn other() {}\n"));
        let state = with_pr(state, "ana/app", 6, &head);
        assert_eq!(refused_for_its_specs(&repo, state, (&head, &main), &[(6, &main)]), None);
    }

    // spec: task-flow/approved-specs-across-prs/result-without-pull-request [unit]
    #[test]
    fn a_text_result_after_the_merge_owes_no_approved_file() {
        let (repo, state, main) = merged_then_changed_on_main();
        assert_eq!(refused_for_its_specs(&repo, state, (&main, &main), &[]), None);
        let (repo, mut state, main) = merged_then_reverted_on_main();
        state.pull_requests.get_mut(&numbered(5)).unwrap().merged_head = Some(sha('9'));
        assert_eq!(refused_for_its_specs(&repo, state, (&main, &main), &[]), None, "nor when the merged commit can no longer be read");
    }

    /// Pull request #5, merged at commit 2 with the approved line of the billing boundary, and commit
    /// 1 of its history, which holds another line there and is what the task's worktree is at. The
    /// engine lists the suite of billing as not validated on both.
    fn at_a_merged_commit() -> (Repo, DomainState, String, String) {
        let repo = Repo::new(base());
        let approved = boundary(Some(APPROVED_OWNS), None);
        let earlier = repo.commit('1', repo.tree(&sha('0')).with(BOUNDARY_PATH, &boundary(Some("owns = [\"crates/billing/**\", \"crates/refunds/mod.rs\"]\n"), None)));
        let merged = repo.commit('2', repo.tree(&earlier).with(BOUNDARY_PATH, &approved));
        repo.forks.lock().unwrap().insert((earlier.clone(), merged.clone()), earlier.clone());
        repo.check_out(&earlier);
        let state = ended(with_pr(approving(&[(BOUNDARY_PATH, BOUNDARY, &approved)]), "ana/app", 5, &merged), 5, alondra_domain_model::PrState::Merged);
        (repo, state, earlier, merged)
    }

    /// What the daemon answers a text presented as the final result with the worktree at `head`,
    /// which leaves main at commit 0.
    fn presenting_text(repo: &Repo, state: DomainState, head: &str) -> Result<(), DomainError> {
        repo.origins.lock().unwrap().insert("/worktree".into(), "ana/app".into());
        repo.checkouts.lock().unwrap().insert("/worktree".into(), (head.into(), sha('0')));
        presenting(repo, state)
    }

    // spec: task-flow/merged-delivery/a-result-on-work-already-merged-is-not-asked-for-its-specs-again [unit]
    #[test]
    fn a_text_result_on_a_commit_its_pull_request_merged_is_presented_without_its_specs_or_its_checks() {
        let (repo, state, earlier, _) = at_a_merged_commit();
        let owed: Vec<String> = owed_items(&engine::load(&repo.tree(&earlier)).unwrap(), &engine::load(&repo.tree(&earlier)).unwrap().report(None)).into_iter().map(|item| item.subject).collect();
        assert!(owed.contains(&"billing/unit".to_owned()), "the engine lists the suite there: {owed:?}");

        assert_eq!(presenting_text(&repo, state, &earlier), Ok(()));
    }

    // spec: task-flow/merged-delivery/a-result-on-work-already-merged-is-not-asked-for-its-specs-again [unit]
    #[test]
    fn a_task_that_continues_another_is_not_asked_for_what_the_first_one_merged() {
        let (repo, mut state, earlier, _) = at_a_merged_commit();
        let mut first = state.tasks[&TaskId::from("t")].clone();
        first.id = "first".into();
        state.pull_requests.get_mut(&numbered(5)).unwrap().task_id = "first".into();
        state.tasks.insert("first".into(), first);
        let task = state.tasks.get_mut(&TaskId::from("t")).unwrap();
        (task.pr_id, task.continues) = (None, Some("first".into()));

        assert_eq!(presenting_text(&repo, state, &earlier), Ok(()));
    }

    #[test]
    fn a_result_is_compared_when_git_cannot_read_the_merged_commit_or_nothing_merged() {
        let (repo, state, earlier, merged) = at_a_merged_commit();
        let closed = ended(state.clone(), 5, alondra_domain_model::PrState::Closed);
        assert_eq!(presenting_text(&repo, closed, &earlier).unwrap_err().code, "specs_differ", "closed without merging");
        repo.failing.lock().unwrap().insert(merged);
        assert_eq!(presenting_text(&repo, state, &earlier).unwrap_err().code, "specs_differ", "the merged commit is unread");
    }

    // spec: task-flow/delivery-evidence/every-deliverer [unit]
    #[test]
    fn a_result_on_an_earlier_commit_of_the_merged_history_shows_what_was_merged() {
        let repo = Repo::new(base());
        let draft = repo.commit('4', repo.tree(&sha('0')).with(CODE, "pub fn refund_draft() {}\n"));
        let head = implemented(&repo);
        let merged = repo.commit('2', ledger_for(&repo, &head));
        repo.forks.lock().unwrap().insert((draft.clone(), merged.clone()), draft.clone());
        repo.check_out(&draft);
        let state = ended(with_pr(validated(&repo, &head, true), "ana/app", 5, &merged), 5, alondra_domain_model::PrState::Merged);

        let shown = shown_of(&repo, &state);

        assert_eq!(shown.head, merged);
        assert_shows_what_was_validated(&shown);
    }

    // spec: task-flow/merged-delivery/a-spec-change-nobody-approved-on-top-of-merged-work-is-refused [unit]
    #[test]
    fn a_spec_change_on_top_of_the_merged_commit_that_nobody_approved_is_refused() {
        let (repo, state, _, merged) = at_a_merged_commit();
        let on_top = repo.commit('3', repo.tree(&merged).with(PARTIAL, &FEATURE.replace("10 EUR are refunded", "12 EUR are refunded")));

        let refused = presenting_text(&repo, state.clone(), &on_top).unwrap_err();

        assert_eq!(refused.code, "specs_differ");
        assert!(refused.message.contains(PARTIAL) && !refused.message.contains(BOUNDARY_PATH), "only the file nobody approved: {}", refused.message);
        let task_id = TaskId::from("t");
        let mut read = state;
        for reading in spec_reading::read_delivery(&repo, &read, &task_id, &[], &BTreeMap::new()).expect("read") {
            read.tasks.get_mut(&task_id).unwrap().validation.push_reading(reading);
        }
        let by_the_domain = read.delivery_check(&task_id, &[DeliveryTarget::Text { text: "Done".into() }]);
        assert!(matches!(&by_the_domain, DeliveryCheck::SpecsDiffer { unapproved, .. } if *unapproved == [PARTIAL]), "{by_the_domain:?}");
    }

    // spec: task-flow/merged-delivery/no-round-opens-on-a-commit-already-merged [unit]
    #[test]
    fn asking_for_validation_of_a_commit_already_merged_names_its_pull_request_and_opens_no_round() {
        let (repo, _, earlier, merged) = at_a_merged_commit();
        let state = ended(with_pr(state_with(task(ExecutionRole::Implementer)), "ana/app", 5, &merged), 5, alondra_domain_model::PrState::Merged);
        let mut command = Command::ReadyForValidation { pull_request: None, task_id: "t".into(), head: String::new(), items: vec![], scope: vec![], unpassed: vec![] };

        let refused = stamp_with(&repo, &CommitReadings::default(), &state, &mut command, &Tips::new()).unwrap_err();

        assert_eq!(refused.code, "nothing_to_validate");
        assert!(refused.message.contains("ana/app#5") && refused.message.contains(&earlier), "{}", refused.message);
        assert!(matches!(&command, Command::ReadyForValidation { head, items, .. } if head.is_empty() && items.is_empty()), "nothing opens a round");
        let ahead = repo.commit('3', repo.tree(&merged).with(CODE, "pub fn refund_after_midnight() {}\n"));
        stamp_with(&repo, &CommitReadings::default(), &state, &mut command, &Tips::new()).expect("work on top of the merged commit is validated");
        assert!(matches!(&command, Command::ReadyForValidation { head, .. } if *head == ahead));
    }

    // spec: task-flow/merged-delivery/a-round-left-open-on-merged-work-holds-the-result-only-for-what-it-found-not-met [unit]
    #[test]
    fn an_open_round_on_a_merged_commit_holds_the_result_only_for_what_is_not_met() {
        for (recorded, outcome) in [(ValidationState::Running, None), (ValidationState::Incomplete, None), (ValidationState::Unmet, Some("validation_unmet"))] {
            let (repo, _, earlier, merged) = at_a_merged_commit();
            let mut state = ended(with_pr(validated(&repo, &earlier, false), "ana/app", 5, &merged), 5, alondra_domain_model::PrState::Merged);
            let round = state.tasks.get_mut(&TaskId::from("t")).unwrap().validation.current_mut().unwrap();
            round.items.retain(|item| item.subject == "billing/unit");
            assert_eq!(round.items.len(), 1);
            round.items[0].state = recorded;

            let refused = presenting_text(&repo, state, &earlier).err();

            assert_eq!(refused.as_ref().map(|refused| refused.code.as_str()), outcome, "{recorded:?}: {refused:?}");
        }
    }

    // spec: task-flow/merged-delivery/a-check-that-fails-after-the-merge-is-recorded-and-goes-with-the-findings [unit]
    #[test]
    fn a_result_recorded_after_the_merge_takes_the_fingerprint_of_the_commit_the_worktree_is_at() {
        let repo = Repo::new(base());
        let merged = implemented(&repo);
        let mut state = ended(with_pr(validated(&repo, &merged, true), "ana/app", 5, &merged), 5, alondra_domain_model::PrState::Merged);
        state.tasks.get_mut(&TaskId::from("t")).unwrap().validation.current_mut().unwrap().state = RoundState::Delivered;
        let main = repo.commit('5', repo.tree(&merged).with(CODE, "pub fn refund_on_main() {}\n"));
        let mut command = Command::RecordValidation { task_id: "t".into(), subject: "billing/unit".into(), check: ValidationKind::Suite, verdict: ValidationVerdict::Unmet,
            reasoning: None, nearest_wrong: None, output: Some("1 failed".into()), evidence: vec![], inputs: "an agent's guess".into(), listed: None, head: None };

        stamp_with(&repo, &CommitReadings::default(), &state, &mut command, &Tips::new()).unwrap();

        let fingerprint = |commit: &str| engine::load(&repo.tree(commit)).unwrap().fingerprint("billing/unit", engine::Kind::Suite).unwrap();
        assert_ne!(fingerprint(&main), fingerprint(&merged));
        let Command::RecordValidation { inputs, head, .. } = command else { unreachable!() };
        assert_eq!((inputs, head), (fingerprint(&main), Some(main)));
    }

    #[test]
    fn a_text_result_of_a_task_that_merged_nothing_owes_its_approved_files() {
        let repo = Repo::new(base());
        let state = approving(&[(BOUNDARY_PATH, BOUNDARY, &boundary(Some(APPROVED_OWNS), None))]);
        let (code, message) = refused_for_its_specs(&repo, state, (&sha('0'), &sha('0')), &[]).expect("refused");
        assert!(code == "specs_differ" && message.contains(BOUNDARY_PATH), "{message}");
    }

    // spec: task-flow/approved-specs-across-prs/approval-without-object [unit]
    #[test]
    fn an_approval_whose_lines_main_removed_is_not_asked() {
        let listed = "[runner.speed]\ntimeout = \"30min\"\ntargets = [\n  \"//a:a\",\n]\n";
        let approved = "[runner.speed]\ntimeout = \"30min\"\ntargets = [\n  \"//a:a\",\n  \"//b:b\",\n]\n";
        const PAGE: &str = "specs/billing/runners.feature";
        let repo = Repo::new(base().with(PAGE, listed));
        let main = repo.commit('5', repo.tree(&sha('0')).with(PAGE, "[runner.speed]\ntimeout = \"30min\"\n"));
        let head = repo.commit('6', repo.tree(&main).with(CODE, "pub fn other() {}\n"));
        let state = with_pr(approving(&[(PAGE, listed, approved)]), "ana/app", 6, &head);
        assert_eq!(refused_for_its_specs(&repo, state, (&head, &main), &[(6, &main)]), None);
    }

    const PARTIAL: &str = "specs/billing/partial.feature";

    /// Pull request #1, on the branch `parser`, with the first approved file, and #2 above it, on
    /// the branch `printer`, with both.
    fn stack() -> (Repo, DomainState) {
        let repo = Repo::new(base());
        let owns = boundary(Some(APPROVED_OWNS), None);
        let partial = FEATURE.replace("10 EUR are refunded", "12 EUR are refunded");
        assert_ne!(partial, FEATURE);
        let low = repo.commit('1', repo.tree(&sha('0')).with(BOUNDARY_PATH, &owns));
        let high = repo.commit('2', repo.tree(&low).with(PARTIAL, &partial));
        let state = approving(&[(BOUNDARY_PATH, BOUNDARY, &owns), (PARTIAL, FEATURE, &partial)]);
        let state = with_pr(with_pr(state, "ana/app", 1, &low), "ana/app", 2, &high);
        (repo, in_stack(in_stack(state, 1, "parser", "main"), 2, "printer", "parser"))
    }

    fn at(number: u64, digit: char) -> DeliveryTarget {
        DeliveryTarget::PullRequest { pr_id: numbered(number), head: sha(digit) }
    }

    // spec: task-flow/own-stack/whole-stack [unit]
    #[test]
    fn a_whole_stack_of_the_tasks_own_pull_requests_is_compared_each_with_the_one_below() {
        let (repo, state) = stack();
        assert_eq!(refused_for_its_specs(&repo, state, (&sha('2'), &sha('0')), &[(1, &sha('0')), (2, &sha('1'))]), None);
    }

    // spec: task-flow/own-stack/only-the-lowest [unit]
    #[test]
    fn the_lowest_of_a_stack_is_delivered_without_reading_the_one_above() {
        let (repo, state) = stack();
        let readings = spec_reading::read_delivery(&repo, &state, &"t".into(), &[at(1, '1')], &BTreeMap::from([(numbered(1), github_base("main", sha('0')))]));
        assert_eq!(readings.expect("the one above is not read").iter().filter(|reading| !reading.worktree).map(|reading| reading.commit.clone()).collect::<Vec<_>>(), [sha('1')]);
        assert_eq!(refused_presenting(&repo, state, &[at(1, '1')], (&sha('1'), &sha('0')), &[(1, &sha('0'))]), None);
    }

    // spec: task-flow/own-stack/only-the-lowest [unit]
    #[test]
    fn a_worktree_on_the_pull_request_left_out_is_not_compared() {
        let (repo, mut state) = stack();
        let unfinished = repo.commit('3', repo.tree(&sha('2')).with("alondra.toml", &format!("{SETTINGS}ignore = [\"tools/**\"]\n")));
        state.pull_requests.get_mut(&numbered(2)).unwrap().head = unfinished.clone();
        repo.branches.lock().unwrap().insert("/worktree".into(), "printer".into());
        let tips = [(1, &*sha('0')), (2, &*sha('1'))];
        assert_eq!(refused_presenting(&repo, state.clone(), &[at(1, '1')], (&unfinished, &sha('0')), &tips), None);
        let (code, message) = refused_presenting(&repo, state, &[at(1, '1'), at(2, '3')], (&unfinished, &sha('0')), &tips).expect("delivered, it is");
        assert!(code == "specs_differ" && message.contains("ana/app#2") && !message.contains("ana/app#1"), "{message}");
    }

    // spec: task-flow/own-stack/the-one-above-closed [unit]
    #[test]
    fn the_lowest_is_delivered_without_the_specs_of_the_one_above_closed_without_merging() {
        let (repo, state) = stack();
        let state = ended(state, 2, alondra_domain_model::PrState::Closed);
        assert_eq!(refused_for_its_specs(&repo, state, (&sha('1'), &sha('0')), &[(1, &sha('0'))]), None);
    }

    // spec: task-flow/other-repository-prs/closed-pull-request-worktree-not-read [unit]
    #[test]
    fn the_worktree_of_a_pull_request_of_another_repository_closed_without_merging_is_not_read() {
        let (repo, state) = with_lib_worktree();
        let mut state = with_pr(with_pr(state, "owner/app", 5, &sha('1')), "owner/lib", 2, &sha('l'));
        state.pull_requests.get_mut(&alondra_domain_model::PrId("github.com/owner/lib#2".into())).unwrap().state = alondra_domain_model::PrState::Closed;

        assert_eq!(crate::spec_checks::delivery_refusal_with(&repo, &state, &"t".into(), &[]).map(|refused| refused.message), None);
        let readings = read_as_delivered(&repo, &state).unwrap_or_else(|refused| panic!("refused with {}: {}", refused.code, refused.message));
        assert!(readings.iter().all(|reading| reading.repository.is_none() && reading.commit != sha('l')), "{readings:?}");
        assert_eq!(repo.reads(&sha('l')), 0, "its commit is never read");
    }

    // spec: task-flow/other-repository-prs/no-worktree-of-that-repository [unit]
    #[test]
    fn a_pull_request_of_a_repository_the_task_has_no_worktree_of_is_refused_naming_what_it_needs() {
        let (repo, state) = other_repository(Tree(BTreeMap::new()).with("src/parser.rs", "pub fn parse() {}\n"), false);
        let refused = read_as_delivered(&repo, &state).unwrap_err();
        assert_eq!(refused.code, "pr_repository_unreadable");
        assert!(refused.message.contains("owner/lib#2") && refused.message.contains("needs a worktree of owner/lib"), "{}", refused.message);
        assert!(refused.message.contains("register owner/lib#2 again with register_pr and that worktree's absolute path in worktree"), "{}", refused.message);
        assert_eq!(repo.reads(&sha('a')), 0, "its commit is never read in the task's own worktree");
    }

    /// A worktree of `owner/lib` on `parse-config` in a folder of its own, and the command that
    /// registers `owner/lib#2` for the task naming it.
    fn named_worktree() -> (PathBuf, Repo, Command) {
        let top = PathBuf::from("/worktrees/lib/t");
        let repo = Repo::new(base());
        repo.origins.lock().unwrap().insert(top.clone(), "owner/lib".into());
        repo.branches.lock().unwrap().insert(top.clone(), "parse-config".into());
        let command = Command::RegisterPr {
            task_id: "t".into(), pr_id: alondra_domain_model::PrId("github.com/owner/lib#2".into()), host: "github.com".into(), repository: "owner/lib".into(),
            number: 2, head: sha('a'), base: "main".into(), allowed_methods: vec![alondra_domain_model::MergeMethod::Squash],
            branch: Some("parse-config".into()), worktree: Some("/worktrees/lib/t/.".into()),
        };
        (top, repo, command)
    }

    fn git_lists(_: &Path) -> Result<(), String> { Ok(()) }

    fn named_refusal(repo: &Repo, state: &DomainState, registrable: &dyn Fn(&Path) -> Result<(), String>, mut command: Command) -> String {
        let before = command.clone();
        let refused = stamp_named_worktree(repo, registrable, state, &mut command).expect_err("the worktree is refused");
        assert_eq!((refused.code.as_str(), refused.subject.as_deref()), ("pr_worktree_refused", Some("worktree")));
        assert_eq!(command, before, "a refused command is left as it was");
        refused.message
    }

    // spec: task-flow/other-repository-prs/worktree-named-at-registration [unit]
    // spec: task-flow/other-repository-prs/worktree-named-at-registration-2 [unit]
    #[test]
    fn a_worktree_of_the_pull_requests_repository_on_its_branch_is_taken_with_its_canonical_path() {
        let (top, repo, mut command) = named_worktree();
        stamp_named_worktree(&repo, &git_lists, &state_with(task(ExecutionRole::Implementer)), &mut command).unwrap();
        let Command::RegisterPr { worktree, .. } = command else { unreachable!() };
        assert_eq!(worktree.as_deref(), Some(top.display().to_string().as_str()));
    }

    // spec: task-flow/other-repository-prs/named-worktree-refused [unit]
    #[test]
    fn a_worktree_that_is_not_the_pull_requests_is_refused_saying_why() {
        let state = state_with(task(ExecutionRole::Implementer));
        let (top, repo, command) = named_worktree();
        repo.origins.lock().unwrap().insert(top.clone(), "owner/other".into());
        assert!(named_refusal(&repo, &state, &git_lists, command).contains("it pushes to owner/other, not to owner/lib"));

        let (top, repo, command) = named_worktree();
        repo.branches.lock().unwrap().insert(top.clone(), "main".into());
        assert!(named_refusal(&repo, &state, &git_lists, command).contains("it has main checked out, not parse-config"));

        let (top, repo, command) = named_worktree();
        repo.mains.lock().unwrap().insert(top.clone());
        assert!(named_refusal(&repo, &state, &git_lists, command).contains("it is the main checkout of its repository"));

        let (top, repo, command) = named_worktree();
        let mut held = state.clone();
        let mut other = task(ExecutionRole::Implementer);
        other.id = "t2".into();
        other.worktrees.insert(top.display().to_string(), alondra_domain_model::TaskWorktree {
            origin: alondra_domain_model::WorktreeOrigin::Entered, branch: None, discard: false, end: None });
        held.tasks.insert("t2".into(), other);
        assert!(named_refusal(&repo, &held, &git_lists, command).contains("task t2 holds it"));

        let (_, repo, command) = named_worktree();
        let unlisted = |_: &Path| Err("git does not list it among the worktrees of its repository".to_owned());
        assert!(named_refusal(&repo, &state, &unlisted, command).contains("git does not list it as a worktree"));

        let (_, repo, mut command) = named_worktree();
        if let Command::RegisterPr { branch, .. } = &mut command { *branch = None }
        assert!(named_refusal(&repo, &state, &git_lists, command).contains("the branch of the pull request is needed to check it"));
    }

    // spec: task-flow/other-repository-prs/other-repository-with-specs-not-passed [unit]
    #[test]
    fn a_pull_request_of_another_repository_with_specs_is_refused_until_its_suites_passed() {
        let (repo, state) = other_repository(base(), true);
        assert_eq!(check(&repo, state), Ok(DeliveryCheck::SuitesNotPassed { pr: "owner/lib#2".into(), suites: vec!["billing/unit".into()], shared_ledger: false }),
            "its suites are asked first");
    }

    // spec: task-flow/other-repository-prs/other-repository-with-specs-passes [unit]
    #[test]
    fn a_pull_request_of_another_repository_with_specs_is_delivered_once_its_suites_passed() {
        let (repo, state) = other_repository(base(), true);
        let passed = ledger_for(&repo, &sha('a'));
        repo.commits.lock().unwrap().insert(sha('a'), passed);
        assert_eq!(check(&repo, state), Ok(DeliveryCheck::Validated));
    }

    #[test]
    fn a_validator_never_delivers_code_of_its_own_even_after_its_round_moved_to_that_commit() {
        let repo = Repo::new(base());
        let handed_over = implemented(&repo);
        let own_code = repo.commit('3', repo.tree(&handed_over).with("crates/billing/src/lib.rs", "pub fn refund(paid: u32, _: u32) -> u32 { paid }\n"));
        let mut state = validated(&repo, &own_code, true);
        state.tasks.get_mut(&TaskId::from("t")).unwrap().validation.rounds[0].implemented = handed_over.clone();
        repo.commit('4', ledger_for(&repo, &own_code));
        assert_eq!(check(&repo, state), Ok(DeliveryCheck::ChangedAfterValidation { since: handed_over, paths: vec!["crates/billing/src/lib.rs".into()] }));
    }

    const CATALOG: &str = "crates/catalog/src/lib.rs";

    /// The commit `c1` the implementer handed over, forked from `main` at the base commit, and the
    /// commit `b2` main moved to, which changed only the catalog.
    fn base_moved_on(repo: &Repo) -> (String, String) {
        let handed_over = implemented(repo);
        let moved = repo.commit('5', repo.tree(&sha('0')).with(CATALOG, "pub fn list() {}\n"));
        repo.forks.lock().unwrap().insert((handed_over.clone(), moved.clone()), sha('0'));
        (handed_over, moved)
    }

    /// What Alondra reads as changed after validation on `commit`, against main at `tip`, for the
    /// round that validated `handed_over`.
    fn changed_after_validation(repo: &Repo, handed_over: &str, commit: &str, tip: &str) -> Vec<String> {
        let state = validated(repo, handed_over, true);
        let task = &state.tasks[&TaskId::from("t")];
        let reading = spec_reading::read_commit(repo, Path::new("/worktree"), &spec_reading::ApprovedFiles::new(repo, &state, task, Path::new("/worktree")), commit, Some(&github_base("main", tip.to_owned()))).unwrap();
        reading.changed
    }

    // spec: task-flow/changes-from-the-base/base-files-do-not-count [unit]
    #[test]
    fn a_file_brought_in_from_the_base_does_not_count_as_changed_after_validation() {
        let repo = Repo::new(base());
        let (handed_over, moved) = base_moved_on(&repo);
        let merged = repo.commit('6', repo.tree(&handed_over).with(CATALOG, "pub fn list() {}\n"));
        assert_eq!(changed_after_validation(&repo, &handed_over, &merged, &moved), Vec::<String>::new());
    }

    // spec: task-flow/changes-from-the-base/own-changes-still-count [unit]
    #[test]
    fn a_base_file_the_task_then_changes_still_counts_as_changed_after_validation() {
        let repo = Repo::new(base());
        let (handed_over, moved) = base_moved_on(&repo);
        let merged = repo.commit('6', repo.tree(&handed_over).with(CATALOG, "pub fn list() { sorted() }\n"));
        assert_eq!(changed_after_validation(&repo, &handed_over, &merged, &moved), [CATALOG]);
    }

    // spec: task-flow/changes-from-the-base/reverting-to-the-base-still-counts [unit]
    #[test]
    fn a_task_file_set_back_to_the_bases_text_still_counts_as_changed_after_validation() {
        let repo = Repo::new(base());
        let (handed_over, moved) = base_moved_on(&repo);
        let merged = repo.commit('6', repo.tree(&moved));
        assert_eq!(changed_after_validation(&repo, &handed_over, &merged, &moved), ["crates/billing/src/lib.rs"]);
    }

    #[test]
    fn a_commit_the_branch_was_rebased_away_from_does_not_count_as_changed_after_validation() {
        let repo = Repo::new(base());
        let (handed_over, moved) = base_moved_on(&repo);
        let rebased = repo.commit('6', repo.tree(&moved).with("crates/billing/src/lib.rs", "pub fn refund(paid: u32, _: u32) -> u32 { paid }\n"));
        repo.forks.lock().unwrap().insert((rebased.clone(), handed_over.clone()), sha('0'));
        assert_eq!(changed_after_validation(&repo, &handed_over, &rebased, &moved), Vec::<String>::new());
    }

    const MONEY: &str = "crates/billing/src/money.rs";

    /// Main moved from the base commit to `b2`, which changed the billing crate and with it the
    /// fingerprint of its suite; the task's pull request is open at `handed_over`.
    fn billing_moved_on(repo: &Repo, handed_over: &str) -> (DomainState, Tips) {
        let moved = repo.commit('5', repo.tree(&sha('0')).with(MONEY, "pub fn cents(amount: u32) -> u32 { amount * 100 }\n"));
        repo.forks.lock().unwrap().insert((handed_over.to_owned(), moved.clone()), sha('0'));
        let state = with_pr(validated(repo, handed_over, false), "owner/repo", 7, handed_over);
        let tips = state.open_prs(&state.tasks[&TaskId::from("t")]).map(|pr| (pr.id.clone(), github_base("main", moved.clone()))).collect();
        (state, tips)
    }

    fn suite_inputs(repo: &Repo, commit: &str) -> String {
        engine::load(&repo.tree(commit)).unwrap().fingerprint("billing/unit", engine::Kind::Suite).unwrap()
    }

    fn recorded_at(repo: &Repo, state: &DomainState, tips: &Tips) -> (String, Option<String>) {
        let mut command = record("billing/unit", ValidationKind::Suite);
        stamp_with(repo, &CommitReadings::default(), state, &mut command, tips).unwrap();
        let Command::RecordValidation { inputs, head, .. } = command else { unreachable!() };
        (inputs, head)
    }

    // spec: task-flow/validation-ways-out/follows-a-merge-of-the-base [unit]
    #[test]
    fn a_record_follows_the_worktree_to_a_commit_that_only_brings_in_its_base() {
        let repo = Repo::new(base());
        let handed_over = implemented(&repo);
        let (state, tips) = billing_moved_on(&repo, &handed_over);
        let merged = repo.commit('6', repo.tree(&handed_over).with(MONEY, "pub fn cents(amount: u32) -> u32 { amount * 100 }\n"));
        assert_ne!(suite_inputs(&repo, &merged), suite_inputs(&repo, &handed_over), "main changed the suite's fingerprint");
        assert_eq!(recorded_at(&repo, &state, &tips), (suite_inputs(&repo, &merged), Some(merged)));
    }

    // spec: task-flow/validation-ways-out/own-change-is-not-followed [unit]
    #[test]
    fn a_record_keeps_the_rounds_commit_when_the_worktree_changed_code_of_its_own() {
        let repo = Repo::new(base());
        let handed_over = implemented(&repo);
        let (state, tips) = billing_moved_on(&repo, &handed_over);
        repo.commit('6', repo.tree(&handed_over).with(MONEY, "pub fn cents(amount: u32) -> u32 { amount * 100 }\n")
            .with("crates/billing/src/lib.rs", "pub fn refund(paid: u32, _: u32) -> u32 { paid }\n"));
        assert_eq!(recorded_at(&repo, &state, &tips), (suite_inputs(&repo, &handed_over), None));
    }

    #[test]
    fn a_pull_request_whose_worktree_is_gone_cannot_be_read() {
        let repo = Repo::new(base());
        let head = implemented(&repo);
        *repo.gone.lock().unwrap() = true;
        let state = with_pr(state_with(task(ExecutionRole::Implementer)), "ana/app", 1, &head);
        assert!(check(&repo, state).is_err());
        assert_eq!(check(&repo, state_with(task(ExecutionRole::Implementer))), Ok(DeliveryCheck::NotGated), "no worktree and no pull request deliver no commit");
    }

    /// What a final delivery of a pull request at `sha('a')` reads: the pull request's commit
    /// against the base GitHub reports at `tip`, then the same commit at the task's worktree.
    fn delivery_readings(tip: char) -> [CommitReading; 2] {
        readings_of('a', tip, &[])
    }

    /// The same delivery of `commit`, as a daemon that kept the ledger files its branch changed,
    /// `stored`, wrote it: a reading now ignores what it kept of the ledger.
    fn readings_of(commit: char, tip: char, stored: &[&str]) -> [CommitReading; 2] {
        let ledger: Vec<serde_json::Value> = stored.iter().map(|_| serde_json::json!({ "subject": "billing/unit", "kind": "suite", "inputs": "sha256:unit", "verdict": "met" })).collect();
        let reading = |worktree: bool, tip: Option<String>| serde_json::from_value(serde_json::json!({
            "commit": sha(commit), "worktree": worktree, "specs": true, "ledger": ledger, "stray": stored, "base": sha('b'), "tip": tip,
        })).expect("a reading as the daemon writes it");
        [reading(false, Some(sha(tip))), reading(true, None)]
    }

    /// A task without stages reads only its pull request at its first delivery; once that reading
    /// says the project uses specs, the task validates itself and every next delivery also reads
    /// the worktree's commit. The pull request's reading, already the task's last, changes nothing,
    /// so the worktree's reading of the same commit comes at the same revision.
    #[test]
    fn a_final_delivery_presented_again_records_its_readings_again_whatever_changed_since() {
        use crate::engine_tests::engine_fixtures::owner::{Slice, TASK};
        let slice = Slice::new();
        let domain: &dyn Runtime = &*slice.domain;
        let task = TaskId::from(TASK);
        let [of_pr, _] = delivery_readings('c');
        record_reading(domain, &task, of_pr).unwrap();
        for (attempt, tip) in [(1, 'c'), (2, 'c'), (3, 'd'), (4, 'd')] {
            for reading in delivery_readings(tip) {
                record_reading(domain, &task, reading).unwrap_or_else(|error| panic!("attempt {attempt}: {error}"));
            }
            let state = domain.state();
            let held = &state.tasks[&task].validation;
            assert_eq!(held.reading_of(&sha('a'), false).and_then(|reading| reading.tip.clone()), Some(sha(tip)), "attempt {attempt}");
            assert!(held.reading_of(&sha('a'), true).is_some(), "attempt {attempt}");
        }
    }

    /// Alondra updates the branch of a delivered task with its base and takes the base's ledger
    /// files: the commit delivered before showed the branch's own ledger changes, and Alondra
    /// reads the updated commit's pull request on its own. The next delivery reads that pull
    /// request again, a reading the task already holds, and then the worktree's at the same revision.
    #[test]
    fn a_delivery_after_its_branch_takes_the_bases_ledger_records_its_readings_again() {
        use crate::engine_tests::engine_fixtures::owner::{Slice, TASK};
        let slice = Slice::new();
        let domain: &dyn Runtime = &*slice.domain;
        let task = TaskId::from(TASK);
        for reading in readings_of('a', 'c', &["specs/ledger/task-flow/suites/views.toml"]) {
            record_reading(domain, &task, reading).unwrap();
        }
        let [updated, _] = readings_of('e', 'd', &[]);
        record_reading(domain, &task, updated).unwrap();
        for attempt in 1..=2 {
            for reading in readings_of('e', 'd', &[]) {
                record_reading(domain, &task, reading).unwrap_or_else(|error| panic!("attempt {attempt}: {error}"));
            }
            let state = domain.state();
            let held = &state.tasks[&task].validation;
            for worktree in [false, true] {
                let kept = held.reading_of(&sha('e'), worktree).unwrap_or_else(|| panic!("attempt {attempt}: no reading"));
                assert_eq!(kept.base, Some(sha('b')), "attempt {attempt}");
            }
        }
    }

    #[test]
    fn a_reading_the_journal_refuses_says_why_and_never_that_the_worktree_is_unreadable() {
        let slice = crate::engine_tests::engine_fixtures::owner::Slice::new();
        let [reading, _] = delivery_readings('c');
        let refused = record_reading(&*slice.domain, &TaskId::from("t-gone"), reading).unwrap_err();
        assert_eq!(refused.code, "not_found", "{refused}");
    }

    /// What Alondra does with a task of a project whose specs Probata reads. The readings are the
    /// ones the engine gives, as its own tests check them.
    mod probata {
        use super::*;
        use super::super::approval_packet::{answer_change, approve_plan, authoring, hand_over, implementing, implementing_with, must, node, started, user, written, TASK};
        use crate::spec_checks;
        use alondra_core::text::Lang;
        use alondra_domain_model::person_judgment::JudgedRule;
        use alondra_domain_model::specs::{DecisionFields, Overlay, SpecDirs, SpecFile, SpecLevel, SpecMode};
        use alondra_domain_model::{CommandEnvelope, PROTOCOL_VERSION};
        use alondra_domain_rules::Apply as _;
        use alondra_engine_ports::probata_reading::{ProbataCheck, ProbataProblem, ProbataRule};

        const BY_PROBATA: &str = "format = 2\n\n[specs]\nenabled = true\nengine = 'probata'\nignore = ['Cargo.lock']\n";
        const METHODS: &str = "[method.unit]\n\n[runner.unit]\npath = 'tools/runner.sh'\n";
        const BILLING: &str = "specs/billing/billing.feature";
        const REFUNDS: &str = "Feature: Billing\n\n  @unit @review\n  Scenario: Refund what is left\n    Given a paid order of 30 EUR with 18 EUR refunded\n    When the rest is refunded\n    Then the customer receives 12 EUR\n";
        const TEST_FILE: &str = "tests/refund_test.rs";
        const LEFT: &str = "billing/refund-what-is-left [unit]";
        const REVIEW: &str = "billing/refund-what-is-left [review]";
        const FULL: &str = "billing/refund-in-full [unit]";
        const LOOK: &str = "billing/refund-screen [look]";
        const CAPTURE: &str = "captures/refund.png";

        fn project() -> Tree {
            Tree(BTreeMap::new()).with("alondra.toml", BY_PROBATA).with("specs/probata.toml", METHODS).with(BILLING, REFUNDS)
                .with("src/billing/refund.rs", "pub fn refund() {}\n").with("Cargo.lock", "version = 4\n")
        }

        /// A check at its fingerprint, whose result `origin` holds once it has one.
        fn one(subject: &str, kind: ProbataKind, state: ProbataState) -> ProbataCheck {
            ProbataCheck { subject: subject.into(), rule: subject.split(" [").next().unwrap().into(), kind, state, fingerprint: Some(format!("sha256:{subject}")),
                by_person: subject == LOOK, evidence: vec![], shared: Some(state == ProbataState::Valid) }
        }

        fn left(state: ProbataState) -> ProbataCheck { one(LEFT, ProbataKind::Test, state) }
        fn review(state: ProbataState) -> ProbataCheck { one(REVIEW, ProbataKind::Judgment, state) }
        fn look(state: ProbataState) -> ProbataCheck {
            ProbataCheck { evidence: vec![CAPTURE.into()], ..one(LOOK, ProbataKind::Judgment, state) }
        }

        fn of(checks: Vec<ProbataCheck>) -> ProbataReading {
            ProbataReading { checks, ..Default::default() }
        }

        fn all_valid() -> ProbataReading {
            of(vec![left(ProbataState::Valid), review(ProbataState::Valid)])
        }

        /// The project with the commit `1` of the task, which adds the test of the rule, read as `found`.
        fn at_c1(found: ProbataReading) -> (Repo, String) {
            let repo = Repo::new(project());
            let c1 = repo.commit('1', project().with(TEST_FILE, "fn refunds_what_is_left() {}\n"));
            repo.read_as(&c1, found);
            (repo, c1)
        }

        fn ready(repo: &Repo, state: &DomainState) -> Result<(String, Vec<alondra_domain_model::ValidationItem>), DomainError> {
            let mut command = Command::ReadyForValidation { pull_request: None, task_id: "t".into(), head: String::new(), items: vec![], scope: vec![], unpassed: vec![] };
            stamp_with(repo, &CommitReadings::default(), state, &mut command, &Tips::new())?;
            let Command::ReadyForValidation { head, mut items, .. } = command else { unreachable!() };
            items.sort_by(|a, b| a.subject.cmp(&b.subject));
            Ok((head, items))
        }

        fn refused_ready(found: ProbataReading) -> DomainError {
            let (repo, _) = at_c1(found);
            ready(&repo, &state_with(task(ExecutionRole::Implementer))).unwrap_err()
        }

        /// A validator's task whose round at `head` lists every check of `found`, each recorded met
        /// unless it is one of `pending`.
        fn round_at(head: &str, found: &ProbataReading, pending: &[&str]) -> DomainState {
            let mut task = task(ExecutionRole::Validator);
            let listed: Vec<_> = found.checks.iter().filter_map(|check| found.item(&check.subject)).collect();
            for item in listed.iter().filter(|item| !pending.contains(&item.subject.as_str())) {
                task.validation.records.push(recorded(&item.subject, item.kind, &item.inputs));
            }
            let items = listed.into_iter().map(|item| RoundItem { state: if pending.contains(&item.subject.as_str()) { ValidationState::Running } else { ValidationState::Met },
                subject: item.subject, kind: item.kind, inputs: item.inputs, reason: None, rejected: false }).collect();
            task.validation.rounds.push(ValidationRound { number: 1, head: head.into(), implemented: head.into(), pr: None, items, scope: vec![], state: RoundState::Validating, generation: Some(3), findings: None, retried: false, returned: false });
            state_with(task)
        }

        fn recorded(subject: &str, kind: ValidationKind, inputs: &str) -> ValidationRecord {
            ValidationRecord { subject: subject.into(), kind, inputs: inputs.into(), verdict: ValidationVerdict::Met, round: 1, generation: 3, reasoning: Some("The refund screen shows what is left".into()),
                nearest_wrong: None, output: None, evidence: vec![], revision: 1 }
        }

        /// What the validator is answered when it presents its pull request at `head`.
        fn deliver(repo: &Repo, state: DomainState, head: &str) -> Result<(), DomainError> {
            presenting(repo, with_pr(state, "ana/app", 12, head))
        }

        fn assert_refused(refused: Result<(), DomainError>, code: &str, names: &[&str]) {
            let refused = refused.expect_err("the delivery is refused");
            assert_eq!(refused.code, code, "{}", refused.message);
            for name in names {
                assert!(refused.message.contains(name), "the refusal says «{name}»: {}", refused.message);
            }
        }

        // spec: task-flow/probata-delivery/a-round-lists-its-checks [unit]
        #[test]
        fn a_round_lists_what_the_ledger_does_not_hold_valid_on_the_commit() {
            let shared_by_another_task = one(FULL, ProbataKind::Test, ProbataState::Valid);
            let (repo, c1) = at_c1(of(vec![left(ProbataState::Valid), shared_by_another_task, review(ProbataState::Pending)]));

            let (head, items) = ready(&repo, &state_with(task(ExecutionRole::Implementer))).unwrap();

            assert_eq!(head, c1);
            assert_eq!(named(&items), [format!("{REVIEW} judged")]);
            assert_eq!(items[0].inputs, format!("sha256:{REVIEW}"), "at the fingerprint Alondra read of c1");
        }

        /// More checks than the 1612 a pull request that touched a file every test reads left here.
        fn every_check_of_a_large_project() -> ProbataReading {
            of((0..2100).map(|n| one(&format!("billing/rule-{n} [unit]"), ProbataKind::Test, ProbataState::Valid)).chain([review(ProbataState::Valid)]).collect())
        }

        // spec: task-flow/probata-delivery/a-result-counts-whoever-recorded-it [unit]
        #[test]
        fn a_valid_result_counts_whoever_recorded_it() {
            let (repo, c1) = at_c1(all_valid());
            let state = state_with(task(ExecutionRole::Implementer));
            assert!(state.tasks[&TaskId::from("t")].validation.records.is_empty(), "no validator of the task recorded either result");

            let (head, items) = ready(&repo, &state).unwrap();

            assert_eq!((head, named(&items)), (c1.clone(), Vec::<String>::new()), "Probata lists nothing on c1, which the domain refuses with nothing_to_validate, and no round opens");
            assert_eq!(deliver(&repo, state, &c1), Ok(()), "the pull request at c1 is presented as the final result");
        }

        const TWICE: &str = "billing/refund-twice [review]";
        const TWICE_SCENARIO: &str = "\n  @review\n  Scenario: Refund twice\n    Given a paid order of 30 EUR with 30 EUR refunded\n    When it is refunded again\n    Then nothing is refunded\n";
        const TWICE_CODE: &str = concat!("// ", "implements: billing/refund-twice\npub fn refund_twice() {}\n");

        // spec: task-flow/probata-delivery/another-tasks-results-count [unit]
        #[test]
        fn results_other_tasks_recorded_count_for_a_branch_that_adds_a_rule_of_its_own() {
            let twice = |state: ProbataState| one(TWICE, ProbataKind::Judgment, state);
            let mut found = every_check_of_a_large_project();
            found.checks.push(twice(ProbataState::Pending));
            let repo = Repo::new(project());
            let feature = format!("{REFUNDS}{TWICE_SCENARIO}");
            let c1 = repo.commit('1', project().with(BILLING, &feature).with("src/twice.rs", TWICE_CODE));
            repo.read_as(&c1, found.clone());
            let mut state = state_with(task(ExecutionRole::Implementer));
            approve_twice(&mut state, &feature);

            let (head, items) = ready(&repo, &state).unwrap();

            assert_eq!((head, named(&items)), (c1.clone(), vec![format!("{TWICE} judged")]));
            let mut validated = round_at(&c1, &of(vec![twice(ProbataState::Valid)]), &[]);
            approve_twice(&mut validated, &feature);
            *found.checks.last_mut().unwrap() = twice(ProbataState::Valid);
            repo.read_as(&c1, found);
            assert_eq!(deliver(&repo, validated, &c1), Ok(()), "once it is recorded as met, the pull request at c1 is presented");
        }

        /// The user approved the feature the branch holds, with the scenario it adds.
        fn approve_twice(state: &mut DomainState, feature: &str) {
            let task = state.tasks.get_mut(&TaskId::from("t")).unwrap();
            let files = [(BILLING.to_owned(), Some(feature.into()))].into();
            let before = BTreeMap::from([(BILLING.to_owned(), Some(REFUNDS.to_owned().into()))]);
            task.specs.approve(&"plan".into(), 1, SpecLevel::Light, &files, &alondra_domain_model::SpecCheck { before, ..by_probata() });
            task.specs.approved.as_mut().unwrap().unwritten.clear();
        }

        // spec: task-flow/probata-delivery/the-composition-of-a-parent-is-listed [unit]
        #[test]
        fn a_round_lists_the_composition_of_a_parent_rule() {
            let child = |subject: &str| one(subject, ProbataKind::Test, ProbataState::Valid);
            let (repo, _) = at_c1(of(vec![child(FULL), child("billing/refund-in-part [unit]"), one("billing/refunds", ProbataKind::Composition, ProbataState::Pending)]));

            let (_, items) = ready(&repo, &state_with(task(ExecutionRole::Implementer))).unwrap();

            assert_eq!(named(&items), ["billing/refunds composition"]);
        }

        // spec: task-flow/probata-delivery/tests-pass-first [unit]
        #[test]
        fn a_test_without_a_pass_holds_the_round_back() {
            let refused = refused_ready(of(vec![left(ProbataState::Pending), review(ProbataState::Pending)]));

            assert_refused(Err(refused), "suites_not_passed", &[LEFT, "`alondra spec run`", "shares the results", "nothing to commit"]);
        }

        // spec: task-flow/probata-delivery/a-check-without-fingerprint [unit]
        #[test]
        fn a_judgment_that_reads_something_missing_holds_the_round_back_by_name() {
            let unfingerprinted = ProbataCheck { fingerprint: None, shared: None, ..review(ProbataState::Pending) };
            let refused = refused_ready(of(vec![left(ProbataState::Valid), unfingerprinted]));

            assert_refused(Err(refused), "check_unrecordable", &[REVIEW, "is missing or unreadable", "call ready_for_validation again"]);
        }

        // spec: task-flow/probata-delivery/a-rule-without-its-test [unit]
        #[test]
        fn a_rule_no_test_names_holds_the_round_back() {
            let refused = refused_ready(of(vec![ProbataCheck { fingerprint: None, ..one(LEFT, ProbataKind::Untested, ProbataState::Pending) }, review(ProbataState::Pending)]));

            assert_refused(Err(refused), "specs_uncovered", &[LEFT]);
        }

        // spec: task-flow/probata-delivery/unreadable-is-never-without-specs [unit]
        #[test]
        fn specs_probata_cannot_read_are_never_a_project_without_specs() {
            let refused = refused_ready(ProbataReading { problems: vec![ProbataProblem { path: BILLING.into(), line: 5, message: "The scenario has a When and no Then".into() }], ..Default::default() });

            assert_refused(Err(refused), "specs_unreadable", &["specs/billing/billing.feature:5"]);
        }

        // spec: task-flow/probata-delivery/a-manual-reminder-never-blocks [unit]
        #[test]
        fn a_manual_reminder_holds_neither_the_round_nor_the_delivery() {
            let mut found = all_valid();
            found.checks.push(ProbataCheck { fingerprint: None, shared: None, ..one("billing/refund-what-is-left [manual]", ProbataKind::Manual, ProbataState::Pending) });
            let (repo, c1) = at_c1(found.clone());

            assert_eq!(named(&ready(&repo, &state_with(task(ExecutionRole::Implementer))).unwrap().1), Vec::<String>::new(), "every other check is valid and the reminder is not listed");
            assert_eq!(deliver(&repo, round_at(&c1, &found, &[]), &c1), Ok(()));
        }

        // spec: task-flow/probata-delivery/delivered-with-everything-validated [unit]
        #[test]
        fn a_commit_with_everything_recorded_and_shared_is_delivered_as_it_is() {
            let (repo, c1) = at_c1(all_valid());

            assert_eq!(deliver(&repo, round_at(&c1, &all_valid(), &[]), &c1), Ok(()), "presented at the commit the round validated, with none after it");
        }

        /// The task in `role` whose round at `c1` rejected the test of the rule and ended as failed.
        fn after_rejecting(role: ExecutionRole, c1: &str) -> DomainState {
            let mut state = round_at(c1, &all_valid(), &[]);
            let task = state.tasks.get_mut(&TaskId::from("t")).unwrap();
            task.stages.runs.last_mut().unwrap().role = Some(role);
            let round = task.validation.current_mut().unwrap();
            round.state = RoundState::Failed;
            for item in round.items.iter_mut().filter(|item| item.subject == LEFT) {
                (item.state, item.rejected) = (ValidationState::Unmet, true);
            }
            let rejected = ValidationRecord { verdict: ValidationVerdict::Unmet, ..recorded(LEFT, ValidationKind::Check, &format!("sha256:{LEFT}")) };
            task.validation.push_record(rejected);
            state
        }

        // spec: task-flow/rejected-test/a-rejected-test-is-listed-again [unit]
        #[test]
        fn a_rejected_test_is_listed_again_although_the_ledger_holds_its_pass() {
            let (repo, c1) = at_c1(all_valid());
            let state = after_rejecting(ExecutionRole::Implementer, &c1);
            let listed = |repo: &Repo| ready(repo, &state).unwrap();

            let (head, items) = listed(&repo);
            assert_eq!((head, named(&items)), (c1.clone(), vec![format!("{LEFT} check")]));

            let c2 = repo.commit('2', repo.tree(&c1).with(TEST_FILE, "fn refunds_more_than_what_is_left() {}\n"));
            repo.read_as(&c2, of(vec![ProbataCheck { fingerprint: Some("sha256:changed".into()), ..left(ProbataState::Valid) }, review(ProbataState::Valid)]));
            let (head, items) = listed(&repo);
            assert_eq!((head, named(&items), items[0].inputs.as_str()), (c2, vec![format!("{LEFT} check")], "sha256:changed"));
        }

        // spec: task-flow/rejected-test/a-rejected-test-holds-the-delivery [unit]
        #[test]
        fn a_rejected_test_holds_the_delivery_of_its_implementer() {
            let (repo, c1) = at_c1(all_valid());

            assert_refused(deliver(&repo, after_rejecting(ExecutionRole::Implementer, &c1), &c1), "validation_required", &[LEFT, "ready_for_validation"]);
        }

        // spec: task-flow/rejected-test/a-removed-test-is-not-asked [unit]
        #[test]
        fn a_rejected_test_whose_rule_is_gone_is_no_longer_asked() {
            let (repo, c1) = at_c1(all_valid());
            let c2 = repo.commit('2', repo.tree(&c1).with(TEST_FILE, "fn refunds_in_full() {}\n"));
            repo.read_as(&c2, of(vec![one(FULL, ProbataKind::Test, ProbataState::Valid)]));
            let state = after_rejecting(ExecutionRole::Implementer, &c1);

            assert_eq!(named(&ready(&repo, &state).unwrap().1), Vec::<String>::new(), "which the domain refuses with nothing_to_validate");
            assert_eq!(deliver(&repo, state, &c2), Ok(()));
        }

        // spec: task-flow/probata-delivery/the-card-shows-the-rules [unit]
        #[test]
        fn the_delivery_keeps_each_rule_with_its_steps_its_test_and_what_was_judged() {
            let mut found = all_valid();
            found.rules = vec![ProbataRule { id: "billing/refund-what-is-left".into(), path: BILLING.into(), title: "Refund what is left".into(), steps: vec!["When the rest is refunded".into()],
                criteria: None, tests: vec![(TEST_FILE.into(), 1)] }];
            let (repo, c1) = at_c1(found.clone());

            let shown = shown_of(&repo, &with_pr(round_at(&c1, &found, &[]), "ana/app", 12, &c1));

            let [spec] = &shown.specs[..] else { panic!("one file is shown: {shown:?}") };
            assert_eq!((spec.id.as_str(), spec.path.as_str()), ("billing", BILLING));
            let [rule] = &spec.scenarios[..] else { panic!("one rule is shown: {shown:?}") };
            assert_eq!((rule.title.as_str(), rule.steps.as_slice()), ("Refund what is left", &["When the rest is refunded".to_owned()][..]));
            assert_eq!(rule.states, [("check:unit".to_owned(), "valid".to_owned()), ("judged:review".to_owned(), "valid".to_owned())]);
            assert_eq!(rule.tests.iter().map(|test| test.path.as_str()).collect::<Vec<_>>(), [TEST_FILE], "the test that proves it");
            assert_eq!(rule.verdicts.iter().map(|verdict| (verdict.kind, verdict.reasoning.as_deref())).collect::<Vec<_>>(), [(ValidationKind::Judged, Some("The refund screen shows what is left"))]);
        }

        // spec: task-flow/probata-delivery/blocked-deliveries [unit]
        #[test]
        fn a_validators_delivery_is_refused_with_its_reason() {
            let elsewhere = of(vec![left(ProbataState::Unmet), review(ProbataState::Valid)]);
            let (repo, c1) = at_c1(elsewhere);
            assert_refused(deliver(&repo, round_at(&c1, &all_valid(), &[]), &c1), "validation_pending", &[LEFT]);

            let unmarked = of(vec![ProbataCheck { fingerprint: None, ..one(LEFT, ProbataKind::Untested, ProbataState::Pending) }, review(ProbataState::Valid)]);
            let stale = of(vec![ProbataCheck { fingerprint: Some("sha256:changed".into()), ..left(ProbataState::Pending) }, review(ProbataState::Valid)]);
            let uncovered = ProbataReading { uncovered: vec!["tools/report.py".into()], ..all_valid() };
            for (path, text, found, code, named) in [
                (TEST_FILE, "fn refunds() {}\n", unmarked, "validation_pending", LEFT),
                ("src/billing/refund.rs", "pub fn refund(_: u32) {}\n", stale, "validation_pending", LEFT),
                ("Cargo.lock", "version = 5\n", all_valid(), "changed_after_validation", "Cargo.lock"),
                ("tools/report.py", "print(1)\n", uncovered, "files_without_spec", "tools/report.py"),
                ("alondra.toml", SETTINGS, all_valid(), "specs_differ", "alondra.toml"),
            ] {
                let (repo, c1) = at_c1(all_valid());
                let c2 = repo.commit('2', repo.tree(&c1).with(path, text));
                repo.read_as(&c2, found);
                assert_refused(deliver(&repo, round_at(&c1, &all_valid(), &[]), &c2), code, &[named]);
                assert!(repo.compared.lock().unwrap().iter().all(|base| *base == Some(sha('0'))), "the pull request is read against its base: {:?}", repo.compared.lock().unwrap());
            }
        }

        // spec: task-flow/probata-delivery/a-judgment-never-recorded [unit]
        #[test]
        fn a_judgment_never_recorded_holds_the_delivery_by_name() {
            let found = of(vec![left(ProbataState::Valid), review(ProbataState::Pending)]);
            let (repo, c1) = at_c1(found.clone());

            let refused = deliver(&repo, round_at(&c1, &found, &[REVIEW]), &c1);

            assert!(!refused.as_ref().unwrap_err().message.contains(LEFT), "the test is recorded: {refused:?}");
            assert_refused(refused, "validation_pending", &[REVIEW]);
        }

        /// The two ways the worktree is not exactly at `c1`, each with what its refusal names.
        fn away_from(repo: &Repo, c1: &str) -> [(fn(&Repo), String); 2] {
            repo.forks.lock().unwrap().insert((sha('0'), c1.to_owned()), sha('0'));
            [(|repo| repo.dirty.lock().unwrap().push(TEST_FILE.into()), TEST_FILE.into()),
             (|repo| { repo.dirty.lock().unwrap().clear(); repo.check_out(&sha('0')) }, sha('0'))]
        }

        // spec: task-flow/probata-delivery/recorded-at-the-commit-of-the-round [unit]
        #[test]
        fn a_verdict_is_recorded_only_with_the_worktree_at_the_validated_commit() {
            let found = of(vec![left(ProbataState::Valid), review(ProbataState::Pending)]);
            let (repo, c1) = at_c1(found.clone());
            repo.read_as(&sha('0'), Default::default());
            let state = round_at(&c1, &found, &[REVIEW]);
            let recording = |repo: &Repo| {
                let mut command = record(REVIEW, ValidationKind::Judged);
                stamp_with(repo, &CommitReadings::default(), &state, &mut command, &Tips::new()).map(|()| command)
            };
            assert_eq!(recorded_inputs(&recording(&repo).unwrap()), format!("sha256:{REVIEW}"));

            for ((leave, names), code) in away_from(&repo, &c1).into_iter().zip(["uncommitted_work", "commit_not_checked_out"]) {
                leave(&repo);
                assert_refused(recording(&repo).map(|_| ()), code, &[&names]);
            }
            assert!(state.tasks[&TaskId::from("t")].validation.current().unwrap().owed().any(|item| item.subject == REVIEW), "still pending");
        }

        // spec: task-flow/probata-delivery/delivered-from-its-worktree [unit]
        #[test]
        fn a_pull_request_is_delivered_only_with_the_worktree_at_its_commit() {
            let (repo, c1) = at_c1(all_valid());
            let state = with_pr(round_at(&c1, &all_valid(), &[]), "ana/app", 12, &c1);

            for ((leave, names), code) in away_from(&repo, &c1).into_iter().zip(["worktree_not_clean", "commit_not_checked_out"]) {
                leave(&repo);
                assert_refused(read_as_delivered(&repo, &state).map(|_| ()), code, &[&names]);
            }

            repo.check_out(&c1);
            assert_eq!(presenting(&repo, state), Ok(()), "what the round recorded still counts once the worktree is back");
        }

        /// A task whose own worktree is at `c1`, with `ana/app#12` at `c1` and `ana/app#13` at `c2`.
        fn two_pull_requests() -> (Repo, DomainState, String, String) {
            let (repo, c1) = at_c1(all_valid());
            let c2 = repo.commit('2', project().with("tests/other_refund_test.rs", "fn refunds_again() {}\n"));
            repo.read_as(&c2, all_valid());
            repo.forks.lock().unwrap().insert((c2.clone(), c1.clone()), sha('0'));
            repo.origins.lock().unwrap().insert(PathBuf::from("/worktree"), "ana/app".into());
            repo.check_out(&c1);
            let state = with_pr(with_pr(round_at(&c1, &all_valid(), &[]), "ana/app", 12, &c1), "ana/app", 13, &c2);
            (repo, state, c1, c2)
        }

        // spec: task-flow/probata-delivery/each-pull-request-in-its-worktree [unit]
        #[test]
        fn two_pull_requests_of_one_repository_are_each_read_in_the_worktree_at_their_commit() {
            let (repo, state, c1, c2) = two_pull_requests();
            let second = PathBuf::from("/second");
            repo.origins.lock().unwrap().insert(second.clone(), "ana/app".into());

            for (own, other) in [(&c1, &c2), (&c2, &c1)] {
                repo.check_out(own);
                repo.checkouts.lock().unwrap().insert(second.clone(), (other.clone(), sha('0')));
                assert_eq!(presenting(&repo, state.clone()), Ok(()));
                assert_eq!(shown_of(&repo, &state).head, c1, "its card shows the first pull request's specs from the worktree at its commit");
            }
        }

        // spec: task-flow/probata-delivery/a-worktree-for-each-pull-request [unit]
        #[test]
        fn a_pull_request_without_a_worktree_at_its_commit_asks_for_one_and_never_to_switch() {
            let (repo, state, c1, c2) = two_pull_requests();

            for (own, missing, pr, kept) in [(&c1, &c2, "ana/app#13", "ana/app#12"), (&c2, &c1, "ana/app#12", "ana/app#13")] {
                repo.check_out(own);
                let refused = read_as_delivered(&repo, &state).map(|_| ()).unwrap_err();
                assert!(!refused.message.contains("Check out"), "{}", refused.message);
                assert!(!refused.message.contains(kept), "{}", refused.message);
                assert_refused(Err(refused), "commit_not_checked_out", &[pr, missing, "git worktree add", "register_pr", "worktree", "branch"]);
            }
        }

        // spec: task-flow/probata-delivery/results-not-in-origin [unit]
        #[test]
        fn results_that_did_not_reach_origin_hold_the_delivery() {
            let mut found = all_valid();
            found.checks.iter_mut().for_each(|check| check.shared = Some(false));
            let (repo, c1) = at_c1(found);

            assert_refused(deliver(&repo, round_at(&c1, &all_valid(), &[]), &c1), "ledger_not_shared", &[LEFT, REVIEW, "`alondra spec run`", "shares them again", "ask the user"]);
        }

        /// A task without stages, validating its own work, presents the head the merge queue made of its
        /// pull request, read as `found`.
        fn presented_at_the_updated_head(found: ProbataReading) -> Result<(), DomainError> {
            let (repo, head) = at_c1(found);
            let mut state = round_at(&head, &all_valid(), &[]);
            state.tasks.get_mut(&TaskId::from("t")).unwrap().stages = Default::default();
            deliver(&repo, state, &head)
        }

        // spec: branch-update/presented-pr/presenting-again-is-delivered [unit]
        #[test]
        fn the_updated_head_is_delivered_once_the_judgment_asked_for_is_recorded() {
            assert_eq!(presented_at_the_updated_head(all_valid()), Ok(()));
        }

        // spec: branch-update/presented-pr/recorded-judgment-with-more-listed-refused [unit]
        #[test]
        fn the_updated_head_is_refused_naming_only_what_is_left_after_the_judgment_asked_for() {
            let refused = presented_at_the_updated_head(of(vec![left(ProbataState::Unmet), review(ProbataState::Valid)]));

            assert!(!refused.as_ref().unwrap_err().message.contains(REVIEW), "{refused:?}");
            assert_refused(refused, "validation_pending", &[LEFT]);
        }

        // spec: branch-update/presented-pr/expired-are-listed [unit]
        #[test]
        fn a_judgment_that_expired_in_the_update_and_was_not_recorded_again_is_named() {
            let refused = presented_at_the_updated_head(of(vec![left(ProbataState::Valid), review(ProbataState::Pending)]));

            assert!(!refused.as_ref().unwrap_err().message.contains(LEFT), "{refused:?}");
            assert_refused(refused, "validation_pending", &[REVIEW]);
        }

        // spec: task-flow/probata-delivery/origin-cannot-be-read [unit]
        #[test]
        fn a_ledger_origin_does_not_give_holds_the_delivery_and_keeps_what_was_recorded() {
            let (repo, c1) = at_c1(ProbataReading { ledger_unread: Some("the connection timed out".into()), ..all_valid() });
            let state = round_at(&c1, &all_valid(), &[]);

            assert_refused(deliver(&repo, state.clone(), &c1), "ledger_unread", &["the connection timed out", "Present the result again"]);

            repo.read_as(&c1, all_valid());
            assert_eq!(deliver(&repo, state, &c1), Ok(()));
        }

        // spec: task-flow/probata-delivery/a-new-engine-the-user-approved [unit]
        #[test]
        fn a_branch_that_moves_the_project_to_probata_is_read_by_probata() {
            let repo = Repo::new(base());
            let c1 = repo.commit('1', base().with("alondra.toml", BY_PROBATA).with("specs/probata.toml", METHODS).with(BILLING, REFUNDS));
            repo.read_as(&c1, of(vec![left(ProbataState::Valid), review(ProbataState::Pending), one(FULL, ProbataKind::Test, ProbataState::Valid)]));
            let mut moved = task(ExecutionRole::Implementer);
            let files = [("alondra.toml", BY_PROBATA), ("specs/probata.toml", METHODS), (BILLING, REFUNDS)].map(|(path, text)| (path.to_owned(), Some(text.into()))).into();
            let before = BTreeMap::from([("alondra.toml".to_owned(), Some(String::from_utf8(base().0["alondra.toml"].clone()).unwrap().into()))]);
            moved.specs.approve(&"plan".into(), 1, SpecLevel::Light, &files, &alondra_domain_model::SpecCheck { before, ..by_probata() });
            moved.specs.approved.as_mut().unwrap().unwritten.clear();
            let state = state_with(moved);

            let (_, items) = ready(&repo, &state).unwrap();

            assert_eq!(named(&items), [format!("{REVIEW} judged")], "the checks Probata reads of the commit and finds without a valid result, none that holds one");
            assert_eq!(*repo.compared.lock().unwrap(), [Some(sha('0'))], "the files the branch changed are counted from the commit its own engine read");
            assert_eq!(spec_checks::delivery_refusal_with(&repo, &state, &"t".into(), &[]), None, "the settings and the specs are the approved ones");
        }

        fn by_probata() -> alondra_domain_model::SpecCheck {
            alondra_domain_model::SpecCheck { mode: SpecMode::Committed, dirs: SpecDirs { specs: "specs".into(), probata: true, ..Default::default() }, ..Default::default() }
        }

        const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\x01\x86\0\0\x03\x4c\x08\x06\0\0\0";

        fn asking(judges: &str) -> Command {
            Command::AskJudgment { interaction_id: "judge-1".into(), scope: Scope::Task { task_id: "t".into() }, judges: judges.into(), blocking: true, why: String::new(), language: None, replaces: None,
                asked: Some(JudgedRule { subject: judges.into(), title: "An agent's words".into(), ..Default::default() }), head: None }
        }

        fn screen_at_c1() -> (Repo, String, ProbataReading) {
            let mut found = of(vec![left(ProbataState::Valid), look(ProbataState::Pending)]);
            found.rules = vec![ProbataRule { id: "billing/refund-screen".into(), path: BILLING.into(), title: "The refund screen shows what is left".into(), steps: vec!["Then it shows 12 EUR".into()],
                criteria: Some("The whole amount is readable".into()), tests: vec![] }];
            let repo = Repo::new(project());
            let c1 = repo.commit('1', project().with_bytes(CAPTURE, PNG.to_vec()));
            repo.read_as(&c1, found.clone());
            (repo, c1, found)
        }

        // spec: task-flow/person-judgment/the-card-holds-the-rule-and-its-evidence [unit]
        #[test]
        fn the_card_of_a_persons_judgment_holds_the_rule_and_the_capture_of_the_commit() {
            let home = crate::test_support::Directory::new();
            home.create_subdirectory("files");
            let (repo, c1, found) = screen_at_c1();
            let state = round_at(&c1, &found, &[LOOK]);
            let asked_of = |judges: &str| {
                let mut command = asking(judges);
                stamp_judgment(&repo, &CommitReadings::default(), &HomeImages::new(&home), &state, &mut command, &Tips::new()).unwrap();
                let Command::AskJudgment { asked, .. } = command else { unreachable!() };
                asked
            };

            let asked = asked_of(LOOK).expect("Alondra reads the rule");

            assert_eq!(asked.inputs, format!("sha256:{LOOK}"));
            let image = asked.evidence[0].image.as_ref().expect("the image is kept");
            for (lang, options) in [(Lang::En, ["It holds", "It does not hold"]), (Lang::Es, ["Se cumple", "No se cumple"])] {
                let card = asked.card("", lang);
                assert_eq!(card.title.as_deref(), Some("The refund screen shows what is left"));
                let shown = serde_json::to_string(&card).unwrap();
                for wanted in ["Then it shows 12 EUR", "The whole amount is readable", CAPTURE, &image.route()] {
                    assert!(shown.contains(wanted), "the card shows «{wanted}»: {shown}");
                }
                assert_eq!(JudgedRule::options(lang).into_iter().map(|option| option.label).collect::<Vec<_>>(), options);
            }
            assert_eq!((asked_of(LEFT), asked_of("billing/no-such-rule [look]")), (None, None), "what an agent says of a check no person judges is never kept");
        }

        // spec: task-flow/person-judgment/the-delivery-waits [unit]
        #[test]
        fn the_delivery_waits_for_the_judgment_of_the_user() {
            let (repo, c1, found) = screen_at_c1();

            assert_refused(deliver(&repo, round_at(&c1, &found, &[LOOK]), &c1), "validation_pending", &[LOOK]);
        }

        // spec: task-flow/person-judgment/a-changed-screen-is-judged-again [unit]
        #[test]
        fn a_judgment_counts_only_for_the_capture_the_user_saw() {
            let (repo, c1, found) = screen_at_c1();
            let mut state = round_at(&c1, &found, &[]);
            state.tasks.get_mut(&TaskId::from("t")).unwrap().validation.rounds[0].state = RoundState::Blocked;
            let judged = of(vec![left(ProbataState::Valid), look(ProbataState::Valid)]);
            repo.read_as(&c1, judged);
            assert_eq!(named(&ready(&repo, &state).unwrap().1), Vec::<String>::new(), "what the user judged holds on the same commit");
            let c2 = repo.commit('2', repo.tree(&c1).with_bytes(CAPTURE, [PNG, b"another"].concat()));
            repo.read_as(&c2, of(vec![left(ProbataState::Valid), ProbataCheck { fingerprint: Some("sha256:another".into()), ..look(ProbataState::Pending) }]));

            let (head, items) = ready(&repo, &state).unwrap();

            assert_eq!((head, named(&items), items[0].inputs.as_str()), (c2, vec![format!("{LOOK} person")], "sha256:another"));
        }

        fn proposing(repo: &Repo, state: &mut DomainState, agent: &str, files: &[(&str, &str)], amendment: bool) -> Result<(), DomainError> {
            sending(repo, state, agent, files.iter().map(|(path, text)| SpecFile::of((*path).into(), Some((*text).into()))).collect(), amendment)
        }

        fn sending(repo: &Repo, state: &mut DomainState, agent: &str, files: Vec<SpecFile>, amendment: bool) -> Result<(), DomainError> {
            let changes = specs::proposal(SpecLevel::Light, &files).unwrap();
            let compared = if amendment { spec_checks::Compared::WithTheApproved } else { spec_checks::Compared::WithTheBase };
            let check = spec_checks::with_probata_map(repo, &NoImages, state, &TASK.into(), &changes, compared, spec_checks::read_with(repo, &NoImages, state, &TASK.into(), &changes)?)?;
            let command = if amendment { Command::ProposeAmendment { task_id: TASK.into(), amendment_id: "a1".into(), files, check, summary: serde_json::from_value(serde_json::json!({ "headline": "Refunds give back what is left", "why": "A refund never gives back more than the order cost", "language": "en", "blocks": [{ "kind": "text", "text": "A refund can be partial" }] })).ok() } } else { Command::ProposeSpecs { task_id: TASK.into(), level: SpecLevel::Light, files, check, summary: Some(alondra_domain_model::spec_summary::SpecSummary::plain("Refunds give back what is left")) } };
            let envelope = CommandEnvelope { protocol_version: PROTOCOL_VERSION, data_epoch: state.data_epoch.clone(), command_id: "c-proposal".into(), expected_revision: state.revision, command };
            state.execute(&node(agent), &envelope).map(|_| ())
        }

        // spec: task-flow/probata-proposals/a-proposal-probata-reads [unit]
        #[test]
        fn a_proposal_probata_reads_is_kept_exactly_as_it_was_sent() {
            let repo = Repo::new(project());
            let mut s = authoring();
            proposing(&repo, &mut s, "a", &[(BILLING, REFUNDS)], false).unwrap();
            assert_eq!(s.tasks[&TaskId::from(TASK)].specs.draft.as_ref().unwrap().files, SpecFiles::from([(BILLING.to_owned(), Some(REFUNDS.into()))]));

            let mut s = implementing();
            must(&mut s, node("i2"), Command::RequestSpecChange { task_id: TASK.into(), reason: "A refund of zero is not covered".into() });
            hand_over(&mut s, "a3", 3);
            proposing(&repo, &mut s, "a3", &[(BILLING, REFUNDS)], true).unwrap();
            assert_eq!(s.tasks[&TaskId::from(TASK)].specs.amendments[0].files, SpecFiles::from([(BILLING.to_owned(), Some(REFUNDS.into()))]));
        }

        // spec: task-specs-screen/edits-on-the-map/preview [unit]
        #[test]
        fn the_preview_of_an_edit_is_compared_with_the_specs_as_the_plan_left_them() {
            const RECEIPTS: &str = "specs/billing/receipts.feature";
            let repo = Repo::new(project());
            let mut s = authoring();
            proposing(&repo, &mut s, "a", &[(BILLING, REFUNDS)], false).unwrap();
            let edit = SpecFiles::from([(RECEIPTS.to_owned(), Some("Feature: Receipts\n".into()))]);

            let check = spec_checks::preview_check_with(&repo, &NoImages, &s, &TASK.into(), &edit).unwrap();

            let views = check.probata.expect("a map of the edit").views;
            assert_eq!(views["base_over"], serde_json::json!([BILLING]), "what the plan already changed is on the compared side: {views}");
            assert_eq!(views["proposed"], serde_json::json!([BILLING, RECEIPTS]), "{views}");
        }

        // spec: task-flow/probata-map/kept-with-the-proposal [unit]
        // spec: task-flow/probata-map/approved-change-joins [unit]
        #[test]
        fn a_proposal_keeps_what_probata_reads_of_it_against_what_its_card_compares_with() {
            let repo = Repo::new(project());
            let mut s = authoring();
            proposing(&repo, &mut s, "a", &[(BILLING, REFUNDS)], false).unwrap();
            let draft = s.tasks[&TaskId::from(TASK)].specs.draft.as_ref().unwrap();
            let plan = &draft.check.probata.as_ref().expect("the plan keeps Probata's reading").views;
            assert_eq!((&plan["base"], &plan["proposed"], &plan["base_over"], &plan["states"]), (&serde_json::json!(sha('0')), &serde_json::json!([BILLING]), &serde_json::json!([]), &serde_json::json!(false)));
            assert_eq!(draft.check.probata_joined, None);

            let mut s = implementing();
            must(&mut s, node("i2"), Command::RequestSpecChange { task_id: TASK.into(), reason: "A refund of zero is not covered".into() });
            hand_over(&mut s, "a3", 3);
            proposing(&repo, &mut s, "a3", &[(BILLING, REFUNDS)], true).unwrap();
            let amendment = s.tasks[&TaskId::from(TASK)].specs.amendments[0].check.as_deref().unwrap();
            let shown = &amendment.probata.as_ref().unwrap().views;
            let joined = &amendment.probata_joined.as_ref().unwrap().views;
            assert_eq!(shown["base"], shown["head"], "the change is marked against the specs the user approved: {shown}");
            assert_eq!(joined["base"], sha('0'), "what the task keeps once approved, against where the branch left its base: {joined}");

            answer_change(&mut s, "approve");
            let approved = s.tasks[&TaskId::from(TASK)].specs.approved.as_ref().expect("the change joins what was approved");
            let kept = &approved.probata.as_ref().expect("the task keeps Probata's reading").views;
            assert_eq!(kept["base"], sha('0'), "what the task keeps is compared against where the branch left its base: {kept}");
        }

        // spec: task-flow/probata-map/kept-with-the-delivery [unit]
        #[test]
        fn a_delivery_keeps_what_probata_reads_of_its_commit_with_the_states() {
            let (repo, c1) = at_c1(all_valid());
            let state = with_pr(round_at(&c1, &all_valid(), &[]), "ana/app", 12, &c1);

            let shown = super::super::delivered_with(&repo, &alondra_domain_model::specs::NoImages, &state, &"t".into(), &delivery()).unwrap().expect("its card shows the specs");

            let kept = shown.probata.expect("the delivery keeps Probata's reading");
            assert_eq!(kept.commit.as_deref(), Some(c1.as_str()));
            assert_eq!((&kept.views["head"], &kept.views["base"], &kept.views["states"]), (&serde_json::json!(c1), &serde_json::json!(sha('0')), &serde_json::json!(true)));
        }

        // spec: task-flow/probata-proposals/a-proposal-with-errors [unit]
        #[test]
        fn a_proposal_with_errors_is_refused_with_every_one_of_them() {
            let repo = Repo::new(project());
            *repo.proposal.lock().unwrap() = Some(|_, _| [(5, "The scenario has a When and no Then"), (11, "A Then takes no data table")]
                .map(|(line, message)| ProbataProblem { path: BILLING.into(), line, message: message.into() }).into());
            let mut s = authoring();

            let refused = proposing(&repo, &mut s, "a", &[(BILLING, "Feature: Billing\n")], false);

            assert_refused(refused, "specs_unreadable", &["specs/billing/billing.feature:5", "The scenario has a When and no Then", "specs/billing/billing.feature:11", "A Then takes no data table"]);
            assert_eq!(s.tasks[&TaskId::from(TASK)].specs.draft, None);
        }

        // spec: task-flow/probata-proposals/read-over-the-commit [unit]
        #[test]
        fn a_proposal_is_read_together_with_what_the_commit_has() {
            const SHIPPING: &str = "specs/shipping/shipping.toml";
            let repo = Repo::new(Tree(BTreeMap::new()).with("alondra.toml", BY_PROBATA).with("specs/probata.toml", METHODS).with("specs/shipping/shipping.feature", "Feature: Shipping\n"));
            *repo.proposal.lock().unwrap() = Some(|commit, changes| {
                assert!(commit.read("specs/shipping/shipping.feature").is_some() && changes.contains_key(SHIPPING), "Probata reads the commit and the whole proposal");
                if changes.contains_key(BILLING) { vec![] } else { vec![ProbataProblem { path: SHIPPING.into(), line: 1, message: "billing is not a component".into() }] }
            });
            let depends = (SHIPPING, "depends = ['billing']\n");

            assert_refused(proposing(&repo, &mut authoring(), "a", &[depends], false), "specs_unreadable", &[SHIPPING, "billing is not a component"]);
            assert_eq!(proposing(&repo, &mut authoring(), "a", &[depends, (BILLING, REFUNDS)], false), Ok(()));
        }

        const DECISION: &str = "docs/decisions/keep-refunds.md";
        const KEPT: &str = "---\nid: keep-refunds\nstatus: accepted\n---\n\n# Keep refunds\n";

        /// A task that approved `DECISION` before its project moved to Probata, which keeps no
        /// specs there, with the change of specs `a1` waiting for the author `a3` to draft it.
        fn approved_before_probata() -> (Repo, DomainState) {
            let repo = Repo::new(project());
            let mut s = implementing_with(DECISION, KEPT);
            must(&mut s, node("i2"), Command::RequestSpecChange { task_id: TASK.into(), reason: "The project keeps no decisions there any more".into() });
            hand_over(&mut s, "a3", 3);
            (repo, s)
        }

        fn retiring(repo: &Repo, s: &mut DomainState, path: &str) -> Result<(), DomainError> {
            sending(repo, s, "a3", vec![SpecFile::of(path.into(), None)], true)
        }

        fn delivered(repo: &Repo, s: &DomainState) -> Result<(), DomainError> {
            spec_checks::delivery_refusal_with(repo, s, &TASK.into(), &[]).map_or(Ok(()), Err)
        }

        fn approved_file(s: &DomainState, path: &str) -> Option<specs::SpecContent> {
            s.tasks[&TaskId::from(TASK)].specs.approved.as_ref().unwrap().files[path].clone()
        }

        // spec: task-flow/probata-proposals/an-approved-file-outside-the-folders-is-retired [unit]
        #[test]
        fn an_approved_file_outside_the_spec_folders_is_retired_once_the_user_approves_it() {
            let (repo, mut s) = approved_before_probata();

            assert_eq!(retiring(&repo, &mut s, DECISION), Ok(()));
            assert_eq!(s.tasks[&TaskId::from(TASK)].specs.amendments[0].state, AmendmentState::Proposed);
            assert_eq!(approved_file(&s, DECISION), Some(KEPT.into()), "nothing is retired before the user answers");
            answer_change(&mut s, "approve");
            written(&mut s);

            assert_eq!(approved_file(&s, DECISION), None);
            assert_eq!(delivered(&repo, &s), Ok(()));
        }

        // spec: task-flow/probata-proposals/a-refused-retirement-changes-nothing [unit]
        #[test]
        fn an_approved_file_the_user_does_not_retire_is_still_delivered_as_approved() {
            let (repo, mut s) = approved_before_probata();

            retiring(&repo, &mut s, DECISION).unwrap();
            answer_change(&mut s, "reject");

            assert_eq!(approved_file(&s, DECISION), Some(KEPT.into()));
            assert_refused(delivered(&repo, &s), "specs_differ", &[DECISION]);
        }

        // spec: task-flow/probata-proposals/outside-the-folders-only-an-approved-file-is-retired [unit]
        #[test]
        fn a_file_never_approved_outside_the_spec_folders_is_not_retired() {
            const OTHER: &str = "docs/decisions/other.md";
            let (repo, mut s) = approved_before_probata();
            let cards = s.interactions.len();

            assert_refused(retiring(&repo, &mut s, OTHER), "specs_unreadable", &[OTHER]);

            assert_eq!(s.tasks[&TaskId::from(TASK)].specs.amendments[0].state, AmendmentState::Requested);
            assert_eq!(s.interactions.len(), cards);
        }

        // spec: task-flow/probata-proposals/outside-the-folders-an-approved-file-takes-no-text [unit]
        #[test]
        fn an_approved_file_outside_the_spec_folders_takes_no_new_text() {
            let (repo, mut s) = approved_before_probata();

            let refused = proposing(&repo, &mut s, "a3", &[(DECISION, "# Keep refunds for a year\n")], true);

            assert_refused(refused, "specs_unreadable", &[DECISION, "it can only be retired: send it without text"]);
        }

        const PROBATA: &str = "specs/probata.toml";
        const SCREEN: &str = "\n[method.screen]\n";
        const SPEED: &str = "[method.speed]\n\n";

        /// A task whose user approved the method `screen` in `PROBATA`, with a change of specs its
        /// author `a3` has to draft, in a worktree up to date with a `main` that holds `methods`.
        fn approved_a_method(methods: &str) -> (Repo, DomainState) {
            let repo = Repo::new(project());
            let mut s = authoring();
            proposing(&repo, &mut s, "a", &[(PROBATA, &format!("{METHODS}{SCREEN}"))], false).unwrap();
            approve_plan(&mut s);
            written(&mut s);
            hand_over(&mut s, "i2", 2);
            must(&mut s, node("i2"), Command::RequestSpecChange { task_id: TASK.into(), reason: "A refund of zero is not covered".into() });
            hand_over(&mut s, "a3", 3);
            let main = repo.commit('2', project().with(PROBATA, methods));
            repo.checkouts.lock().unwrap().insert("/worktree".into(), (main.clone(), main));
            (repo, s)
        }

        /// The pull request of the task with the approved method, merged.
        fn merged_with_the_method(repo: &Repo, s: &mut DomainState) {
            let head = sha('1');
            repo.commits.lock().unwrap().insert(head.clone(), project().with(PROBATA, &format!("{METHODS}{SCREEN}")));
            let id = alondra_domain_model::PrId("github.com/ana/app#12".into());
            let state = alondra_domain_model::PrState::Merged;
            s.pull_requests.insert(id.clone(), PullRequest::registered(id.clone(), TASK.into(), "github.com".into(), "ana/app".into(), 12, head.clone(), "main".into(), state, Some(head), vec![alondra_domain_model::MergeMethod::Squash]));
            s.tasks.get_mut(&TaskId::from(TASK)).unwrap().pr_id = Some(id);
        }

        /// The text of `PROBATA` that Probata reads when `a3` proposes only `BILLING`.
        fn methods_read(repo: &Repo, s: &mut DomainState) -> String {
            *repo.proposal.lock().unwrap() = Some(|commit, changes| {
                let read = Overlay { base: commit, changes, images: &NoImages }.read(PROBATA).unwrap();
                vec![ProbataProblem { path: PROBATA.into(), line: 1, message: String::from_utf8(read).unwrap() }]
            });
            let changes = SpecFiles::from([(BILLING.to_owned(), Some(REFUNDS.into()))]);
            let read = spec_checks::read_with(repo, &NoImages, s, &TASK.into(), &changes).unwrap().problems.remove(0).message;
            *repo.proposal.lock().unwrap() = None;
            assert_eq!(proposing(repo, s, "a3", &[(BILLING, REFUNDS)], true), Ok(()));
            read
        }

        // spec: task-flow/probata-proposals/approved-and-merged-is-read-from-main [unit]
        #[test]
        fn an_approved_file_already_merged_is_read_as_main_has_it_now() {
            for main in [format!("{METHODS}{SCREEN}{SPEED}"), format!("{METHODS}\n{SPEED}")] {
                let (repo, mut s) = approved_a_method(&main);
                merged_with_the_method(&repo, &mut s);

                assert_eq!(methods_read(&repo, &mut s), main);
            }
        }

        // spec: task-flow/probata-proposals/approved-and-not-merged-is-still-applied [unit]
        #[test]
        fn an_approved_file_not_merged_yet_is_applied_over_what_main_added() {
            let (repo, mut s) = approved_a_method(&format!("{SPEED}{METHODS}"));

            assert_eq!(methods_read(&repo, &mut s), format!("{SPEED}{METHODS}{SCREEN}"));
        }

        const OLD_RECORD: &str = "specs/billing/adr/refund-everything.md";
        const RECORD: &str = "specs/billing/adr/refund-what-is-left.md";

        fn deciding(id: &str, supersedes: &[&str]) -> DecisionFields {
            DecisionFields { id: id.into(), title: "Refund what is left".into(), context: "Orders grew".into(), decision: "Give back what is left".into(), consequences: "Partial refunds".into(),
                confirmation: "A test refunds twice".into(), supersedes: supersedes.iter().map(|old| (*old).to_owned()).collect() }
        }

        fn with_an_old_decision() -> Tree {
            project().with(OLD_RECORD, "+++\ntitle = \"Refund everything\"\ncomponent = \"billing\"\n+++\n")
        }

        /// The task of an author whose `decision`, over a commit that holds an older one, the user
        /// answered with `option`.
        fn decided(decision: DecisionFields, option: &str) -> DomainState {
            let repo = Repo::new(with_an_old_decision());
            let mut s = authoring();
            let head = repo.tree(&sha('0'));
            let (_, dirs) = specs::mode(&head).unwrap();
            let files = spec_checks::decision_files(&head, &dirs, &decision).unwrap();
            let read = spec_checks::read_with(&repo, &NoImages, &s, &TASK.into(), &files).unwrap();
            let check = spec_checks::with_probata_map(&repo, &NoImages, &s, &TASK.into(), &files, spec_checks::Compared::WithTheBase, read).unwrap();
            let summary = serde_json::from_value(serde_json::json!({ "headline": "Refunds give back what is left", "why": "Orders grew", "language": "en", "blocks": [{ "kind": "text", "text": "A refund can be partial" }] })).ok();
            must(&mut s, node("a"), Command::ProposeDecision { task_id: TASK.into(), decision, files, check, summary });
            let card = s.tasks[&TaskId::from(TASK)].specs.proposed_decisions[0].card.clone();
            assert!(!card.0.contains('/'), "a card's id is one segment of a path: {card}");
            must(&mut s, user(), Command::AnswerQuestion { attachments: vec![], interaction_id: card, option_id: option.into(), inputs: Default::default() });
            s
        }

        // spec: task-flow/probata-proposals/a-decision-is-an-adr [unit]
        #[test]
        fn an_accepted_decision_is_written_as_a_record_of_its_component() {
            let accepted = decided(deciding("billing/refund-what-is-left", &[]), alondra_domain_model::spec_card::APPROVE);
            let due = accepted.tasks[&TaskId::from(TASK)].specs.due();
            assert_eq!(due.keys().collect::<Vec<_>>(), [RECORD]);
            let text = due[RECORD].as_ref().and_then(specs::SpecContent::text).unwrap();
            for wanted in ["title = \"Refund what is left\"", "component = \"billing\"", "## Context\n\nOrders grew", "## Decision\n\nGive back what is left", "## Consequences\n\nPartial refunds", "## Confirmation\n\nA test refunds twice"] {
                assert!(text.contains(wanted), "it lacks «{wanted}»: {text}");
            }

            let rejected = decided(deciding("billing/refund-what-is-left", &[]), alondra_domain_model::spec_card::REJECT);
            assert!(rejected.tasks[&TaskId::from(TASK)].specs.due().is_empty(), "a rejected decision writes no file");
        }

        #[test]
        fn an_accepted_decision_joins_the_map_the_task_keeps() {
            let accepted = decided(deciding("billing/refund-what-is-left", &[]), alondra_domain_model::spec_card::APPROVE);
            let approved = accepted.tasks[&TaskId::from(TASK)].specs.approved.as_ref().unwrap();
            let kept = &approved.probata.as_ref().expect("the task keeps Probata's reading").views;
            assert_eq!((&kept["proposed"], &kept["base"]), (&serde_json::json!([RECORD]), &serde_json::json!(sha('0'))));
        }

        #[test]
        fn a_decision_proposed_before_its_map_was_kept_is_still_read() {
            let stored = serde_json::json!({ "id": "keep-refunds", "title": "Keep refunds", "card": "spec-decision-t-keep-refunds", "files": {}, "mode": "committed" });
            let read: alondra_domain_model::specs::ProposedDecision = serde_json::from_value(stored).unwrap();
            assert_eq!((read.id.as_str(), read.probata), ("keep-refunds", None));
        }

        // spec: task-flow/probata-proposals/a-superseded-decision-keeps-its-text [unit]
        #[test]
        fn a_decision_that_replaces_another_leaves_the_old_one_as_it_was() {
            let accepted = decided(deciding("billing/refund-what-is-left", &["billing/refund-everything"]), alondra_domain_model::spec_card::APPROVE);
            let due = accepted.tasks[&TaskId::from(TASK)].specs.due();
            assert_eq!(due.keys().collect::<Vec<_>>(), [RECORD], "the old file is not written");
            assert!(due[RECORD].as_ref().and_then(specs::SpecContent::text).unwrap().contains("supersedes = \"refund-everything\""));
        }

        // spec: task-flow/probata-proposals/a-decision-names-its-component [unit]
        #[test]
        fn a_decision_that_cannot_be_a_record_is_refused_naming_its_field() {
            let head = with_an_old_decision();
            let (_, dirs) = specs::mode(&head).unwrap();
            for (decision, field) in [
                (deciding("refund-what-is-left", &[]), "decision.id"),
                (deciding("parking/refund-what-is-left", &[]), "decision.id"),
                (deciding("billing/refund-everything", &[]), "decision.id"),
                (deciding("billing/refund-what-is-left", &["refund-everything", "refund-nothing"]), "decision.supersedes"),
            ] {
                let refused = spec_checks::decision_files(&head, &dirs, &decision).unwrap_err();
                assert_eq!((refused.code.as_str(), refused.subject.as_deref()), ("invalid_input", Some(field)), "{decision:?}");
            }
        }

        #[test]
        fn a_record_goes_beside_the_specs_of_a_component_not_named_after_its_folder() {
            let head = project().with("specs/orders/parcels.feature", "Feature: Parcels\n");
            let (_, dirs) = specs::mode(&head).unwrap();
            let files = spec_checks::decision_files(&head, &dirs, &deciding("parcels/refund-what-is-left", &[])).unwrap();
            assert_eq!(files.keys().collect::<Vec<_>>(), ["specs/orders/adr/refund-what-is-left.md"]);
        }

        // spec: task-flow/probata-proposals/approved-files-are-delivered-as-approved [unit]
        #[test]
        fn the_approved_files_are_the_ones_delivered() {
            let start = Tree(BTreeMap::new()).with("alondra.toml", BY_PROBATA).with("specs/probata.toml", METHODS);
            let repo = Repo::new(start.clone());
            let mut s = authoring();
            proposing(&repo, &mut s, "a", &[(BILLING, REFUNDS)], false).unwrap();
            approve_plan(&mut s);
            written(&mut s);
            repo.commit('1', start.with(BILLING, REFUNDS));
            assert_eq!(spec_checks::delivery_refusal_with(&repo, &s, &TASK.into(), &[]), None, "delivered as approved");

            repo.commit('2', start.with(BILLING, &format!("{REFUNDS}\n  @unit\n  Scenario: Refund in full\n    When everything is refunded\n    Then the customer receives 30 EUR\n")));

            assert_refused(spec_checks::delivery_refusal_with(&repo, &s, &TASK.into(), &[]).map_or(Ok(()), Err), "specs_differ", &[BILLING]);
        }

        /// Each pull request of a task without stages, validated in the worktree on its branch.
        mod round_of_a_pull_request {
            use super::*;
            use alondra_domain_model::{Actor, CardSpec, ChecklistMark, Evidence, EvidenceKind, MergeMethod, PrId};

            const OWN: &str = "/worktree";
            const SECOND: &str = "/second";
            const PARSER: &str = "owner/app#5";
            const PRINTER: &str = "owner/app#6";
            const IN_FULL: &str = "billing/refund-in-full [review]";

            fn in_full(state: ProbataState) -> ProbataCheck { one(IN_FULL, ProbataKind::Judgment, state) }

            fn id(named: &str) -> PrId { PrId(format!("github.com/{named}")) }

            /// `found`, each fingerprint taken on `commit`.
            fn on(commit: &str, mut found: ProbataReading) -> ProbataReading {
                for check in &mut found.checks {
                    check.fingerprint = Some(format!("sha256:{}@{commit}", check.subject));
                }
                found
            }

            /// `owner/app#5` goes from `parser` to `main` at `c1`, in the task's main worktree, and
            /// `owner/app#6` from `printer` to `parser` at `c2`, in its second one.
            struct Stacked { repo: Repo, state: DomainState, c1: String, c2: String }

            impl Stacked {
                fn new() -> Stacked {
                    let (repo, c1) = at_c1(ProbataReading::default());
                    let c2 = repo.commit('2', repo.tree(&c1).with("src/billing/printer.rs", "pub fn print() {}\n"));
                    repo.check_out(&c1);
                    repo.forks.lock().unwrap().insert((c1.clone(), c2.clone()), c1.clone());
                    repo.origins.lock().unwrap().extend([(OWN.into(), "owner/app".into()), (SECOND.into(), "owner/app".into())]);
                    repo.branches.lock().unwrap().extend([(OWN.into(), "parser".into()), (SECOND.into(), "printer".into())]);
                    repo.checkouts.lock().unwrap().insert(SECOND.into(), (c2.clone(), sha('0')));
                    let mut state = started(false);
                    must(&mut state, node("a"), Command::ProposeSpecs { task_id: TASK.into(), level: SpecLevel::Light, files: vec![SpecFile::of(BILLING.into(), Some(REFUNDS.into()))],
                        check: by_probata(), summary: Some(alondra_domain_model::spec_summary::SpecSummary::plain("Refunds give back what is left")) });
                    approve_plan(&mut state);
                    written(&mut state);
                    let mut stacked = Stacked { repo, state, c1: c1.clone(), c2: c2.clone() };
                    stacked.reads(ProbataState::Pending);
                    stacked.registers("owner/app", 5, &c1, "parser", "main");
                    stacked.registers("owner/app", 6, &c2, "printer", "parser");
                    stacked
                }

                /// Probata reads the judgment of the rule as `state` on both commits.
                fn reads(&self, state: ProbataState) {
                    for commit in [&self.c1, &self.c2] {
                        self.repo.read_as(commit, on(commit, of(vec![left(ProbataState::Valid), review(state)])));
                    }
                }

                fn registers(&mut self, repository: &str, number: u64, head: &str, branch: &str, base: &str) {
                    must(&mut self.state, node("a"), Command::RegisterPr { task_id: TASK.into(), pr_id: id(&format!("{repository}#{number}")), host: "github.com".into(), repository: repository.into(),
                        number, head: head.into(), base: base.into(), allowed_methods: vec![MergeMethod::Squash], branch: Some(branch.into()), worktree: None });
                }

                fn tips(&self) -> Tips {
                    [(id(PARSER), github_base("main", sha('0'))), (id(PRINTER), github_base("parser", self.c1.clone()))].into()
                }

                /// The agent sends `command`, which Alondra stamps with what it reads and then runs.
                fn sends(&mut self, mut command: Command) -> Result<(), DomainError> {
                    stamp_with(&self.repo, &CommitReadings::default(), &self.state, &mut command, &self.tips())?;
                    let envelope = CommandEnvelope { protocol_version: PROTOCOL_VERSION, data_epoch: self.state.data_epoch.clone(), command_id: format!("sent-{}", self.state.revision).into(),
                        expected_revision: self.state.revision, command };
                    self.state.execute(&node("a"), &envelope).map(drop)
                }

                fn ready(&mut self, named: &str) -> Result<(), DomainError> {
                    self.sends(Command::ReadyForValidation { pull_request: Some(named.into()), task_id: TASK.into(), head: String::new(), items: vec![], scope: vec![], unpassed: vec![] })
                }

                fn judges(&mut self, subject: &str, verdict: ValidationVerdict) -> Result<(), DomainError> {
                    self.sends(Command::RecordValidation { task_id: TASK.into(), subject: subject.into(), check: ValidationKind::Judged, verdict, reasoning: Some("It gives back 12 EUR".into()),
                        nearest_wrong: None, output: None, evidence: vec![], inputs: String::new(), listed: None, head: None })
                }

                fn validates(&mut self, named: &str) {
                    self.ready(named).unwrap_or_else(|refused| panic!("{named}: {}", refused.message));
                    self.judges(REVIEW, ValidationVerdict::Met).unwrap_or_else(|refused| panic!("{named}: {}", refused.message));
                }

                /// The agent presents both pull requests as the final result, which Alondra reads first.
                fn presents(&mut self) -> Result<(), DomainError> {
                    let task_id = TaskId::from(TASK);
                    let targets: Vec<DeliveryTarget> = [(PARSER, &self.c1), (PRINTER, &self.c2)].into_iter()
                        .map(|(named, head)| DeliveryTarget::PullRequest { pr_id: id(named), head: head.clone() }).collect();
                    if let Some(refused) = spec_checks::delivery_refusal_with(&self.repo, &self.state, &task_id, &targets) {
                        return Err(refused);
                    }
                    for reading in spec_reading::read_delivery(&self.repo, &self.state, &task_id, &targets, &self.tips()).map_err(|unread| delivery_not_read(&unread))? {
                        must(&mut self.state, Actor::System, Command::RecordCommitReading { task_id: task_id.clone(), reading });
                    }
                    let checklist = vec![ChecklistMark { item: "1".into(), evidence: vec![Evidence { kind: EvidenceKind::Scenario, value: "billing/refund-what-is-left".into(), detail: None }] }];
                    self.sends(Command::PresentResult { attachments: vec![], task_id, interaction_id: "result-1".into(), body: "Partial refunds work".into(),
                        card: CardSpec::delivery("Review the result", &targets, true), targets, is_final: true, nothing_to_review: false, checklist })
                }

                fn rounds(&self) -> &[ValidationRound] {
                    &self.state.tasks[&TaskId::from(TASK)].validation.rounds
                }

                fn last(&self) -> &ValidationRound {
                    self.rounds().last().expect("a round")
                }

                /// The fingerprints `subject` was recorded at, in order.
                fn recorded_at(&self, subject: &str) -> Vec<&str> {
                    self.state.tasks[&TaskId::from(TASK)].validation.records.iter().filter(|record| record.subject == subject).map(|record| record.inputs.as_str()).collect()
                }

                fn elsewhere(&self) -> Option<PathBuf> {
                    elsewhere_with(&self.repo, &self.state, &self.state.tasks[&TaskId::from(TASK)])
                }

                fn assert_main_worktree_unmoved(&self) {
                    assert_eq!(self.repo.head_commit(Path::new(OWN)).unwrap(), self.c1, "the main worktree is still at c1");
                }
            }

            #[test]
            fn two_pull_requests_of_a_task_are_validated_and_delivered_without_moving_its_main_worktree() {
                let mut task = Stacked::new();

                task.validates(PARSER);
                task.validates(PRINTER);
                task.reads(ProbataState::Valid);

                assert_eq!(task.presents(), Ok(()));
                assert_eq!(task.state.tasks[&TaskId::from(TASK)].final_presentation, Some("result-1".into()));
                let validated: Vec<_> = task.rounds().iter().map(|round| (round.pr.clone(), round.head.clone())).collect();
                assert_eq!(validated, [(Some(id(PARSER)), task.c1.clone()), (Some(id(PRINTER)), task.c2.clone())]);
                task.assert_main_worktree_unmoved();
            }

            // spec: task-flow/round-of-a-pull-request/the-round-of-the-named-pull-request-opens-on-the-commit-of-its-worktree [unit]
            #[test]
            fn the_round_of_the_named_pull_request_opens_on_the_commit_of_its_worktree() {
                let mut task = Stacked::new();

                task.ready(PRINTER).unwrap();

                let round = task.last();
                assert_eq!((round.pr.as_ref(), round.head.as_str(), round.state), (Some(&id(PRINTER)), task.c2.as_str(), RoundState::Validating));
                let listed: Vec<_> = round.items.iter().map(|item| (item.subject.clone(), item.inputs.clone())).collect();
                assert_eq!(listed, [(REVIEW.to_owned(), format!("sha256:{REVIEW}@{}", task.c2))]);
                assert_eq!(task.repo.compared.lock().unwrap().last(), Some(&Some(task.c1.clone())), "read against the branch it targets");
                task.assert_main_worktree_unmoved();
            }

            // spec: task-flow/round-of-a-pull-request/a-result-is-read-and-written-from-the-worktree-of-its-round [unit]
            #[test]
            fn a_result_is_read_and_written_from_the_worktree_of_its_round() {
                let mut task = Stacked::new();
                task.ready(PRINTER).unwrap();

                task.judges(REVIEW, ValidationVerdict::Met).unwrap();

                assert_eq!(task.recorded_at(REVIEW), [format!("sha256:{REVIEW}@{}", task.c2)]);
                assert_eq!(task.elsewhere(), Some(SECOND.into()), "its ledger entry is written from there");
                task.assert_main_worktree_unmoved();
            }

            #[test]
            fn a_round_of_the_main_worktrees_pull_request_is_written_from_the_nodes_own_folder() {
                let mut task = Stacked::new();
                task.ready(PARSER).unwrap();
                assert_eq!(task.elsewhere(), None);
            }

            // spec: task-flow/round-of-a-pull-request/a-round-with-every-check-met-gives-way-to-the-round-of-another-pull-request [unit]
            #[test]
            fn a_round_with_every_check_met_gives_way_to_the_round_of_another_pull_request() {
                let mut task = Stacked::new();
                task.validates(PARSER);

                task.ready(PRINTER).unwrap();

                let [first, second] = task.rounds() else { panic!("two rounds: {:?}", task.rounds()) };
                assert_eq!((first.number, first.state.as_str(), first.items[0].state), (1, "blocked", ValidationState::Met));
                assert_eq!(task.recorded_at(REVIEW), [format!("sha256:{REVIEW}@{}", task.c1)], "its result is kept");
                assert_eq!((second.number, second.state, second.pr.as_ref(), second.head.as_str()), (2, RoundState::Validating, Some(&id(PRINTER)), task.c2.as_str()));
            }

            // spec: task-flow/round-of-a-pull-request/a-round-with-something-left-does-not-give-way [unit]
            #[test]
            fn a_round_with_something_left_does_not_give_way() {
                for verdict in [None, Some(ValidationVerdict::Unmet)] {
                    let mut task = Stacked::new();
                    task.repo.read_as(&task.c1, on(&task.c1, of(vec![left(ProbataState::Valid), review(ProbataState::Pending), in_full(ProbataState::Pending)])));
                    task.validates(PARSER);
                    if let Some(verdict) = verdict {
                        task.judges(IN_FULL, verdict).unwrap();
                    }

                    let refused = task.ready(PRINTER);

                    assert!(refused.as_ref().is_err_and(|refused| !refused.message.contains(REVIEW)), "it names only what is left: {refused:?}");
                    assert_refused(refused, "validation_open", &[IN_FULL]);
                    assert_eq!((task.rounds().len(), task.last().state, task.last().head.as_str()), (1, RoundState::Validating, task.c1.as_str()));
                }
            }

            // spec: task-flow/round-of-a-pull-request/both-pull-requests-are-delivered-together-whichever-was-validated-last [unit]
            #[test]
            fn both_pull_requests_are_delivered_together_whichever_was_validated_last() {
                for order in [[PARSER, PRINTER], [PRINTER, PARSER]] {
                    let mut task = Stacked::new();
                    for named in order {
                        task.validates(named);
                    }
                    task.reads(ProbataState::Valid);

                    assert_eq!(task.presents(), Ok(()), "{} was validated last", order[1]);
                }
            }

            #[test]
            fn a_file_changed_after_the_round_of_its_pull_request_still_holds_the_delivery() {
                for order in [[PARSER, PRINTER], [PRINTER, PARSER]] {
                    let mut task = Stacked::new();
                    for named in order {
                        task.validates(named);
                    }
                    let c3 = sha('3');
                    let later = task.repo.tree(&task.c2).with("Cargo.lock", "version = 5\n");
                    task.repo.commits.lock().unwrap().insert(c3.clone(), later);
                    task.repo.checkouts.lock().unwrap().insert(SECOND.into(), (c3.clone(), sha('0')));
                    task.repo.forks.lock().unwrap().insert((task.c1.clone(), c3.clone()), task.c1.clone());
                    must(&mut task.state, Actor::System, Command::ObservePrState { pr_id: id(PRINTER), head: c3.clone(), base: "parser".into(), state: alondra_domain_model::PrState::Open, merged_head: None });
                    task.c2 = c3;
                    task.reads(ProbataState::Valid);

                    assert_refused(task.presents(), "changed_after_validation", &["Cargo.lock"]);
                }
            }

            // spec: task-flow/round-of-a-pull-request/a-pull-request-the-task-cannot-validate-is-refused-and-opens-no-round [unit]
            #[test]
            fn a_pull_request_the_task_cannot_validate_is_refused_and_opens_no_round() {
                let mut task = Stacked::new();
                task.registers("owner/lib", 2, &sha('a'), "parse", "main");
                task.repo.branches.lock().unwrap().insert(SECOND.into(), "another".into());
                task.repo.checkouts.lock().unwrap().insert(SECOND.into(), (sha('0'), sha('0')));

                for (named, code) in [("owner/app#9", "pr_not_open"), ("owner/lib#2", "pr_of_other_repository"), (PRINTER, "commit_not_checked_out")] {
                    assert_refused(task.ready(named), code, &[named]);
                    assert!(task.rounds().is_empty(), "no round opens for {named}");
                }
            }

            // spec: task-flow/round-of-a-pull-request/a-round-stored-before-rounds-named-their-pull-request-still-reads [unit]
            #[test]
            fn a_round_stored_before_rounds_named_their_pull_request_still_reads() {
                let mut task = Stacked::new();
                task.ready(PARSER).unwrap();
                let mut stored = serde_json::to_value(task.last()).unwrap();
                assert!(stored.as_object_mut().unwrap().remove("pr").is_some(), "the round names its pull request: {stored}");
                let read: ValidationRound = serde_json::from_value(stored).expect("a round stored without its pull request");
                assert_eq!(read.pr, None);
                *task.state.tasks.get_mut(&TaskId::from(TASK)).unwrap().validation.rounds.last_mut().unwrap() = read;

                task.judges(REVIEW, ValidationVerdict::Met).unwrap();

                assert_eq!(task.recorded_at(REVIEW), [format!("sha256:{REVIEW}@{}", task.c1)]);
                assert_eq!(task.elsewhere(), None, "read in the main worktree");
            }
        }
    }
}

/// The packet a new implementer starts from, after the task's own commands: the rules decide what
/// the task holds and the packet says it.
#[cfg(test)]
mod approval_packet {
    use alondra_core::accounts::{AccountKey, Provider};
    use alondra_core::model_selection::{ModelKey, ModelProfile, ModelSelection, PendingTaskSelection, TaskSelection};
    use alondra_domain_model::*;
    use alondra_domain_rules::Apply as _;
    use std::collections::{BTreeMap, BTreeSet};

    pub(super) const TASK: &str = "t-refund";
    const WORKTREE: &str = "/Users/ana/work/refunds";
    const PARTIAL_PATH: &str = "specs/billing/partial.feature";
    const PARTIAL: &str = "@spec:billing.partial\nFeature: Partial refunds\n\n  @id:part\n  Scenario: Part of an order\n    Given a paid order of 30 EUR\n    When 10 EUR are refunded\n    Then the customer receives 10 EUR\n";

    pub(super) fn must(s: &mut DomainState, actor: Actor, command: Command) {
        let shown = format!("{command:?}");
        s.seed_mergeable_for(&command);
        let envelope = CommandEnvelope { protocol_version: PROTOCOL_VERSION, data_epoch: s.data_epoch.clone(), command_id: format!("c-{}", s.revision).into(),
            expected_revision: s.revision, command };
        if let Err(error) = s.execute(&actor, &envelope) {
            panic!("{shown} was refused: {error}");
        }
    }

    pub(super) fn node(agent: &str) -> Actor {
        Actor::Agent { agent_id: agent.into() }
    }

    pub(super) fn user() -> Actor {
        Actor::User { user_id: "u".into() }
    }

    fn admit(s: &mut DomainState, agent: &str, generation: u64) {
        must(s, Actor::System, Command::RegisterAgent { agent_id: agent.into(), name: agent.into(), at: 0 });
        must(s, Actor::System, Command::AdmitExecution { provider: Default::default(), task_id: TASK.into(), agent_id: agent.into(),
            conversation: format!("conversation-{generation}"), instance: format!("instance-{generation}"), host: "sdk-host".into(),
            model: None, account: None, leaves_limit: None });
        if generation > 1 {
            let selection = s.tasks[&TaskId::from(TASK)].selection.clone();
            must(s, Actor::System, Command::AbortTaskSelection { task_id: TASK.into(), selection, refused: None });
        }
    }

    pub(super) fn hand_over(s: &mut DomainState, agent: &str, generation: u64) {
        let expected_selection = s.task_selection_stamp(&TaskId::from(TASK)).unwrap();
        let pending = PendingTaskSelection { account: AccountKey::native(Provider::Claude),
            model: ModelSelection { model: ModelKey { provider: Provider::Claude, model: "sonnet".into() }, reasoning_effort: None, catalog_revision: "catalog".into() },
            reason: "The next role takes the task over".into() };
        must(s, Actor::System, Command::BeginStageHandover { task_id: TASK.into(), expected_selection, transition: format!("stage-{generation}"), pending, trial_arm: None });
        must(s, Actor::System, Command::RecordHostEnded { task_id: TASK.into(), generation: generation - 1, resumes: false, ended_work: vec![], by_alondra: true, end: None });
        admit(s, agent, generation);
    }

    pub(super) fn written(s: &mut DomainState) {
        let due = s.tasks[&TaskId::from(TASK)].specs.due();
        let written = due.iter().map(|(path, content)| (path.clone(), specs::fingerprint(content.as_ref()))).collect();
        must(s, Actor::System, Command::RecordSpecsWritten { task_id: TASK.into(), written });
    }

    fn told(s: &DomainState) -> usize {
        s.lifecycle_journal.get(&TaskId::from(TASK)).map_or(0, |journal| journal.iter().filter(|record| matches!(record, LifecycleRecord::Told { .. })).count())
    }

    /// A task in stages whose author `a` has proposed nothing yet.
    pub(super) fn authoring() -> DomainState {
        started(true)
    }

    /// A task, in stages or not, whose first agent `a` has done nothing yet.
    pub(super) fn started(staged: bool) -> DomainState {
        let mut s = DomainState::new("epoch");
        must(&mut s, user(), Command::CreateRequest { request_id: "r".into(), body: "Let customers get part of an order refunded".into(), auto_merge: false, maintenance: false, message: false });
        must(&mut s, Actor::Orchestrator { generation: 0 }, Command::TitleRequest { request_id: "r".into(), title: "Refunds".into() });
        must(&mut s, Actor::Orchestrator { generation: 0 }, Command::CreateTask { priority: Default::default(), task_id: TASK.into(), request_id: "r".into(),
            title: "Refund part of an order".into(), agent_id: None, review_prs: false, dependencies: BTreeSet::new(), stack: None,
            launch: Some(LaunchPlan::new("node", WORKTREE)), plan_items: None, continues: None });
        let selections = if staged { TaskStages::role_selections(&TaskSelection::automatic(ModelProfile::Implementation)) } else { BTreeMap::new() };
        must(&mut s, Actor::System, Command::RecordTaskStages { task_id: TASK.into(), staged, reason: "Its size".into(), selections });
        admit(&mut s, "a", 1);
        s
    }

    /// A task in stages whose implementer `i2` works on the plan and specs the user approved.
    pub(super) fn implementing() -> DomainState {
        implementing_with(PARTIAL_PATH, PARTIAL)
    }

    /// `implementing`, whose user approved `text` for the file `path`.
    pub(super) fn implementing_with(path: &str, text: &str) -> DomainState {
        let mut s = authoring();
        must(&mut s, node("a"), Command::ProposeSpecs { task_id: TASK.into(), level: SpecLevel::Light, files: vec![SpecFile::of(path.into(), Some(text.into()))],
            check: SpecCheck { mode: SpecMode::Committed, ..Default::default() }, summary: Some(alondra_domain_model::spec_summary::SpecSummary::plain("Refunds give back what is left")) });
        approve_plan(&mut s);
        written(&mut s);
        hand_over(&mut s, "i2", 2);
        s
    }

    /// The author `a` presents the plan of what it proposed and the user approves it.
    pub(super) fn approve_plan(s: &mut DomainState) {
        let plan = "# Refund part of an order\n\n- [ ] Refund any amount up to what is left";
        let card = CardSpec::new(CardKind::Review, "Review the plan").content(ContentKind::Plan, plan);
        must(s, Actor::System, Command::RecordDecisionRequest { task_id: TASK.into(), generation: 1, epoch: 7, hold: Hold::Plan, tool: Some("plan".into()), input: serde_json::json!({}),
            mcp_server: None, prompt: DecisionPrompt::Card { body: plan.into(), options: Hold::Plan.options_offering(false), card } });
        must(s, user(), Command::AnswerQuestion { attachments: vec![], interaction_id: decision_card_id(&TaskId::from(TASK), 1, 7), option_id: Hold::APPROVE.into(), inputs: BTreeMap::new() });
        must(s, Actor::System, Command::RecordDecisionSettled { task_id: TASK.into(), generation: 1, epoch: 7 });
    }

    /// The user answers the card of the change of specs `a1` with `option`.
    pub(super) fn answer_change(s: &mut DomainState, option: &str) {
        must(s, user(), Command::AnswerQuestion { attachments: vec![], interaction_id: InteractionId(format!("spec-amendment-{TASK}-a1")), option_id: option.into(), inputs: BTreeMap::new() });
    }

    // spec: task-flow/approval-notice/approved-before-handover-started [unit]
    #[test]
    fn a_change_approved_before_its_change_of_role_starts_is_told_by_the_new_implementers_packet() {
        let mut s = implementing();
        must(&mut s, node("i2"), Command::RequestSpecChange { task_id: TASK.into(), reason: "A refund of zero is not covered".into() });
        hand_over(&mut s, "a3", 3);
        let zero = format!("{PARTIAL}\n  @id:zero\n  Scenario: Nothing to refund\n    Given a paid order of 30 EUR\n    When 0 EUR are refunded\n    Then the refund is refused\n");
        must(&mut s, node("a3"), Command::ProposeAmendment { task_id: TASK.into(), amendment_id: "a1".into(),
            files: vec![SpecFile::of(PARTIAL_PATH.into(), Some(zero.as_str().into()))], check: SpecCheck { mode: SpecMode::Committed, ..Default::default() },
            summary: serde_json::from_value(serde_json::json!({ "headline": "Refunds give back what is left", "why": "A refund never gives back more than the order cost", "language": "en", "blocks": [{ "kind": "text", "text": "A refund can be partial" }] })).ok() });
        assert!(s.tasks[&TaskId::from(TASK)].stages.handover.as_ref().is_some_and(|handover| handover.to == ExecutionRole::Implementer && handover.transition.is_none()),
            "the change of role to the implementer has not started");
        let before = told(&s);

        let inputs = BTreeMap::from([(ANSWER_TEXT.to_owned(), InputValue::Text("Yes, refuse zero".into()))]);
        must(&mut s, user(), Command::AnswerQuestion { attachments: vec![], interaction_id: InteractionId(format!("spec-amendment-{TASK}-a1")), option_id: "approve".into(), inputs });
        written(&mut s);

        assert_eq!(told(&s), before, "no message about the change is queued: the packet says it");
        hand_over(&mut s, "i4", 4);
        let task = &s.tasks[&TaskId::from(TASK)];
        let packet = alondra_engine_kernel_api::stage_packet::stage_packet(&s, task, ExecutionRole::Implementer, WORKTREE, Some("refunds"), "/Users/ana/.alondra/files/tasks/t-refund").unwrap();
        let approved = packet.lines().find(|line| line.starts_with("- a1 ")).unwrap_or_else(|| panic!("no line for a1: {packet}"));
        assert!(approved.contains("approved") && approved.contains("Yes, refuse zero") && approved.contains("Its files are in the worktree") && approved.contains(PARTIAL_PATH), "{approved}");
        assert_eq!(told(&s), before, "nor once the new implementer started");
    }
}
