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
    if reads_the_worktree_for_actions(command) {
        let Some(port) = domain.ports().spec_worktrees() else { return Ok(()) };
        return stamp_actions(&*port, &domain.state(), command);
    }
    if !matches!(command, Command::ReadyForValidation { .. } | Command::RecordValidation { .. } | Command::RecordValidations { .. } | Command::AskJudgment { .. }) {
        return Ok(());
    }
    let state = domain.state();
    let Some(port) = domain.ports().spec_worktrees() else { return Ok(()) };
    stamp_judgment(&*port, readings, &HomeImages::new(domain.home()), &state, command, tips)?;
    stamp_with(&*port, readings, &state, command, tips)
}

/// Whether `command` needs the commit of the task's worktree for the buttons of a delivery.
pub(crate) fn reads_the_worktree_for_actions(command: &Command) -> bool {
    matches!(command, Command::PresentResult { card, .. } if card.actions.is_some()) || matches!(command, Command::ReportAction { .. })
}

/// Fills in the commit a delivery with buttons delivers, and the state of the worktree when a
/// press is reported, in place of whatever the sender put there.
pub(crate) fn stamp_actions(port: &dyn SpecWorktrees, state: &DomainState, command: &mut Command) -> Result<(), DomainError> {
    match command {
        Command::PresentResult { task_id, card, .. } => {
            let root = port.own(state, task_id);
            let Some(offer) = card.actions.as_deref_mut() else { return Ok(()) };
            offer.commit = root.and_then(|root| port.head_commit(&root).ok());
        }
        Command::ReportAction { task_id, head, dirty, .. } => {
            *head = None;
            *dirty = false;
            let Some(root) = port.own(state, task_id) else { return Ok(()) };
            *head = Some(port.head_commit(&root).map_err(unreadable)?);
            *dirty = !port.uncommitted(&root).map_err(unreadable)?.is_empty();
        }
        _ => {}
    }
    Ok(())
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
        Command::ReadyForValidation { task_id, pull_request, head, items, scope, unpassed, .. } => {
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
                    *scope = found.uncovered.clone();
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
            "No test proves these rules: {}. Mark the test that proves each with a `spec: <component>/<rule>` comment, \
             and tag the rule with the extension or runner that runs it when the project has several, before asking for validation.", untested.join(", "))));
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
            "No round of validation opened: these tests hold no pass at their current fingerprint on {commit}. Call spec_run on this commit and then ready_for_validation again: \
             spec_run shares the results, so there is nothing to commit. A test that fails has no pass, and a file it rests on that changed after its run leaves it stale.\n{}",
            left.iter().map(|check| format!("- {check}")).collect::<Vec<_>>().join("\n"))));
    }
    Ok(())
}

/// The worktree the pull request `pr` its agent names is validated in, or why it cannot be.
fn named_root(port: &dyn SpecWorktrees, state: &DomainState, task: &Task, own: &std::path::Path, pr: &alondra_domain_model::PullRequest) -> Result<PathBuf, DomainError> {
    let named = format!("{}#{}", pr.repository, pr.number);
    if !spec_reading::of_own_repository(port, own, pr) {
        return Err(DomainError::new("pr_of_other_repository", format!(
            "No round of validation opened: {named} is of another repository than this task's, and a round validates the task's own. Call spec_run with `worktree` set to the task's worktree of {}, \
             and write each judgment there with `probata judge`: the delivery reads them there.", pr.repository)));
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
            Ok(map) => shown.probata = Some(map.into()),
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
mod tests;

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

    // spec: spec-decisions/approval-notice/approved-before-handover-started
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
