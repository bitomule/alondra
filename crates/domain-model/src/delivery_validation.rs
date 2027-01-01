// implements: validation-rounds
// implements: node-calls/validation-batch/guide-records-together
//! The one guard between a task in stages, or a task without stages whose specs the user approved,
//! and its delivery. Alondra reads each commit a delivery
//! carries with git and the spec engine and records what it read as a [`CommitReading`]: facts,
//! never a decision. Whatever delivers the task (its node, or Alondra delivering its open pull
//! request for it), the lifecycle records the delivery only when [`DomainState::delivery_check`]
//! says every delivered commit is read and holds a valid result of every check in its ledger,
//! whoever recorded it, and the open round, if any, is recorded.
use crate::specs::{drift_by_lines, untouched, Files, LineDrift};
use crate::validation::{RoundState, ValidationItem, ValidationRound, ValidationKind, ValidationState, MAX_SCOPE_FILES};
use crate::{AmendmentState, DeliveryTarget, DomainError, DomainState, ExecutionRole, PrState, Task, TaskId};
use serde::{Deserialize, Serialize};

/// The most commits whose reading a task keeps; the oldest go first.
pub const MAX_READINGS: usize = 16;
/// The most problems of the spec engine a reading keeps.
pub const MAX_READING_PROBLEMS: usize = 50;
/// The most uncovered files a reading keeps; it keeps their count apart.
pub const MAX_UNCOVERED: usize = 200;
/// The uncovered files a refusal names.
const NAMED_UNCOVERED: usize = 20;

/// A spec, boundary, decision or settings file a commit holds otherwise than its base or the user
/// approved it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpecFileChange {
    pub path: String,
    /// The user approved a version of it, and the commit holds another.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub approved: bool,
    /// The commit holds the approved file as its base does, and no pull request of the task carries
    /// the change the user approved.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub missing: bool,
}

/// The ledger of a project Probata reads, which lives in git outside every branch, and what
/// `origin` lacks of it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SharedLedger {
    /// The checks whose result the clone holds and `origin` does not.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unshared: Vec<String>,
    /// Why the ledger of `origin` could not be read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unread: Option<String>,
}

/// What Alondra read of one commit of a task with git and the spec engine.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommitReading {
    pub commit: String,
    /// Read at the task's worktree, for a delivery that carries no pull request.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub worktree: bool,
    /// The project uses specs on that commit.
    pub specs: bool,
    /// What the spec engine lists as not validated there, each at its fingerprint.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub owed: Vec<ValidationItem>,
    /// The tests a validator of the task rejected that Probata still reads there, whatever its
    /// ledger says of them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rejected: Vec<ValidationItem>,
    /// What keeps the spec engine from reading it clean.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub problems: Vec<String>,
    /// The commit the implementer handed over that `changed` counts from, when the task had a round.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since: Option<String>,
    /// Files other than the ledger that changed since `since`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub changed: Vec<String>,
    /// The commit's base Alondra compared it with; only a reading that says why the commit could
    /// not be read has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
    /// The commit GitHub reports the pull request's base branch at, which `base` was computed
    /// against; a commit of a pull request is never compared with what the repository's own
    /// references say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tip: Option<String>,
    /// The base branch GitHub reported for the pull request when Alondra read it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pr_base: Option<String>,
    /// The repository's default branch, as GitHub reported it then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_branch: Option<String>,
    /// Spec files the commit changed from its base without the user's approval, turning specs off
    /// included, read on the commit whatever it says of specs.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub spec_changes: Vec<SpecFileChange>,
    /// The first files the branch changed that no spec covers and no ignore pattern matches.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub uncovered: Vec<String>,
    /// How many files the branch changed that no spec covers, those kept in `uncovered` included.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub uncovered_count: u32,
    /// The repository of the pull request when it is not the task's own: the commit was read in
    /// the task's worktree of that repository, and what Probata lists as not validated there is asked of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository: Option<String>,
    /// Present when Probata reads the project's specs there: its results change without a commit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shared_ledger: Option<SharedLedger>,
    /// The pull request (`owner/repo#N`) of the task, or of one it continues, whose merge already
    /// took the commit: nothing in it is left to deliver, so nothing else of it was read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub merged: Option<String>,
}

fn is_zero(count: &u32) -> bool {
    *count == 0
}

impl CommitReading {
    /// Whether it holds no more than a task keeps of one commit. What it lists of the project's
    /// checks has no limit but the project's own: a list cut short would let a delivery through.
    pub fn bounded(&self) -> bool {
        self.changed.len() <= MAX_SCOPE_FILES && self.problems.len() <= MAX_READING_PROBLEMS && self.spec_changes.len() <= MAX_SCOPE_FILES
            && self.uncovered.len() <= MAX_UNCOVERED
    }

    /// Whether Probata lists a check nothing can be recorded for, as when the mark of its test was
    /// deleted: that is said before the file it left without a spec.
    fn lost_a_mark(&self) -> bool {
        self.owed.iter().any(ValidationItem::unrecordable)
    }

    /// Whether a result recorded since, without a new commit, can change what it says: the commit
    /// is read again before the next delivery is decided.
    pub fn may_change(&self) -> bool {
        self.shared_ledger.as_ref().is_some_and(|ledger| !self.owed.is_empty() || !self.rejected.is_empty() || !self.problems.is_empty() || !ledger.unshared.is_empty() || ledger.unread.is_some())
    }
}

impl Task {
    /// A task without stages that works in a project with specs: the agent that does its work
    /// validates it, with the same round as a task in stages, when the user approved its specs or
    /// when Alondra read a commit of it that the spec engine reads as a project with specs.
    pub fn validates_itself(&self) -> bool {
        !self.stages.staged && (self.specs.approved.is_some() || !self.validation.rounds.is_empty() || self.reads_as_project_with_specs())
    }

    fn reads_as_project_with_specs(&self) -> bool {
        self.validation.readings.iter().any(|reading| reading.specs && !reading.worktree && reading.repository.is_none())
    }

    /// Whether its deliveries pass the whole guard of its validation: a task in stages, or a task
    /// without stages whose specs the user approved.
    pub fn gated(&self) -> bool {
        self.stages.staged || self.specs.approved.is_some()
    }

    /// The open round someone is on: a validator works on it, or a change of role to one is
    /// pending. A round its own agent left unfinished in a task without stages, or one no validator
    /// will take, waits for nobody and holds no delivery.
    pub fn round_awaiting_validator(&self) -> Option<&ValidationRound> {
        let round = self.validation.open_round()?;
        let taken = if self.stages.staged {
            self.stages.role() == Some(ExecutionRole::Validator)
                || self.stages.handover.as_ref().is_some_and(|handover| handover.to == ExecutionRole::Validator)
        } else {
            round.state == RoundState::Validating
        };
        taken.then_some(round)
    }

    /// Whether a decision about its specs waits for its author or the user, which holds every
    /// delivery of a gated task before anything else is checked.
    pub fn spec_change_open(&self) -> bool {
        self.gated() && (self.validation.exhausted.is_some() || self.specs.amendments.iter().any(|a| matches!(a.state, AmendmentState::Requested | AmendmentState::Proposed)))
    }
}

/// Who presents a delivery, as its refusal speaks to them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Deliverer {
    pub role: Option<ExecutionRole>,
    pub staged: bool,
    /// The agent of a task without stages, which validates its own work.
    pub itself: bool,
    /// That agent has a round of its own open.
    pub validating: bool,
    /// Probata reads the specs of its project: no ledger is committed.
    pub shared_ledger: bool,
}

impl Deliverer {
    pub fn of(task: &Task) -> Self {
        let itself = task.validates_itself();
        let validating = itself && task.validation.current().is_some_and(|round| round.state == RoundState::Validating);
        let shared_ledger = task.validation.readings.iter().rev().find(|reading| reading.repository.is_none()).is_some_and(|reading| reading.shared_ledger.is_some());
        Self { role: task.stages.role(), staged: task.stages.staged, itself, validating, shared_ledger }
    }

    /// Whether it validates the work it delivers now.
    pub fn validates(&self) -> bool {
        self.role == Some(ExecutionRole::Validator) || self.validating
    }
}

/// What a delivery whose branch holds spec files the user did not approve, or lacks approved ones,
/// is told, by whether its task has stages.
pub fn specs_differ_text(unapproved: &[String], other: &[String], missing: &[String], staged: bool) -> String {
    let mut parts = vec![];
    if !missing.is_empty() {
        parts.push(format!(
            "no pull request of this task carries these approved spec files, whose change still applies over the base branch: {}. Commit each as approved in one of the task's pull requests, or ask for a change of specs that leaves it out",
            listed(missing)));
    }
    if unapproved.is_empty() && other.is_empty() {
        return format!("Nothing was presented: {}.", parts.join("; "));
    }
    if !unapproved.is_empty() {
        parts.push(format!("these spec files changed without the user's approval: {}", listed(unapproved)));
    }
    if !other.is_empty() {
        parts.push(format!("these approved spec files are not committed exactly as approved: {}", listed(other)));
    }
    let way_out = if staged {
        "In a project with specs only the user changes them, turning them off included: commit each file as it was on the base branch, or as Alondra wrote it when the user approved it; a change the work needs goes through request_spec_change (implementer) or a new plan."
    } else {
        "In a project with specs only the user changes them, turning them off included. To keep these changes, propose each file as your branch holds it with propose_specs and present a plan: the user approves them on the plan's card and you go on in this same task, then validate your work against them. Otherwise commit each file as it was on the base branch, or as Alondra wrote it when the user approved it."
    };
    format!("Nothing was presented: on the delivered commit {}. {way_out}", parts.join("; "))
}

/// A worktree of a task as its delivery reads it: the files of its head and those where it leaves
/// its base branch, and the pull request (`owner/repo#N`) at that head, if any.
pub struct DeliveredTree {
    pub head: Box<dyn Files + Send + Sync>,
    pub base: Box<dyn Files + Send + Sync>,
    pub pull_request: Option<String>,
}

/// `file` as a refusal names it, with the pull request that holds it when it is known.
fn held_by(file: String, pull_request: Option<&str>) -> String {
    match pull_request {
        Some(pull_request) => format!("{file} in pull request {pull_request}"),
        None => file,
    }
}

impl DomainState {
    /// Why the final delivery of `task` cannot be taken for the spec files of `trees`, if it
    /// cannot: a tree cannot be read, its settings cannot, or it changed a spec, boundary or
    /// decision the user never approved, or holds an approved one otherwise than approved. An
    /// approved file a tree holds as its base does is refused only when it is `owed`, given its path
    /// and that base.
    pub fn specs_delivery_refusal(&self, task: &Task, trees: impl IntoIterator<Item = Result<DeliveredTree, DomainError>>, owed: &dyn Fn(&str, &dyn Files) -> bool) -> Option<DomainError> {
        let allowed = self.allowed_specs(task);
        let before = self.allowed_before(task);
        let mut unapproved = vec![];
        let mut other = vec![];
        let mut missing = std::collections::BTreeSet::new();
        for tree in trees {
            let DeliveredTree { head, base, pull_request } = match tree {
                Ok(tree) => tree,
                Err(refusal) => return Some(refusal),
            };
            match drift_by_lines(&*head, &*base, &allowed, &before) {
                Err(problem) => return Some(DomainError::new("spec_settings_unreadable", format!(
                    "Nothing was presented: the project's alondra.toml cannot be read ({}). Fix it and present the result again: a broken settings file never turns specs off.",
                    problem.located()))),
                Ok((found, lines)) => {
                    let pull_request = pull_request.as_deref();
                    let untouched = untouched(&*head, &*base, &found);
                    missing.extend(untouched.iter().filter(|path| owed(path, &*base))
                        .map(|path| lines.iter().find(|line| line.path == *path).map_or_else(|| path.clone(), LineDrift::named)));
                    for drift in found {
                        if untouched.contains(&drift.path) || lines.iter().any(|line| line.path == drift.path) {
                            continue;
                        }
                        let named = held_by(drift.path, pull_request);
                        if drift.approved { other.push(named) } else { unapproved.push(named) }
                    }
                    other.extend(lines.iter().filter(|line| !untouched.contains(&line.path)).map(LineDrift::described).map(|line| held_by(line, pull_request)));
                }
            }
        }
        let missing: Vec<String> = missing.into_iter().collect();
        (!unapproved.is_empty() || !other.is_empty() || !missing.is_empty())
            .then(|| DomainError::new("specs_differ", specs_differ_text(&unapproved, &other, &missing, task.stages.staged)))
    }
}

/// What a delivery that changes files no spec covers is told.
pub fn files_without_spec_text(paths: &[String], total: u32, shared_ledger: bool) -> String {
    let named = paths.iter().take(NAMED_UNCOVERED).cloned().collect::<Vec<_>>();
    let more = (total as usize).saturating_sub(named.len());
    let rest = if more > 0 { format!(" and {more} more") } else { String::new() };
    if shared_ledger {
        return format!(
            "Nothing was presented: in a project with specs nothing changes without a spec, and these changed files are covered by none: {}{rest}. \
             Say in each one what it implements (`implements: <component>`) or which rule it tests (`spec: <component>/<rule>`) in a comment. When no rule answers for it, add it to `exempt` in its component's .toml, \
             or to `ignore` in the [specs] table of alondra.toml when nobody writes it by hand: both are changes of specs the user approves, so propose them with propose_specs and a plan (or request_spec_change in a task in stages).",
            named.join(", "));
    }
    format!(
        "Nothing was presented: in a project with specs nothing changes without a spec, and these changed files are covered by none: {}{rest}. \
         Cover each one in the boundary.toml of the component it belongs to, with the scenarios that say what it does, or, when it is generated or nobody writes it by hand, add it to `ignore` in the [specs] table of alondra.toml. \
         Both are changes of specs the user approves: propose them with propose_specs and a plan (or request_spec_change in a task in stages).",
        named.join(", "))
}

/// Why the presentation of `task_id` is refused when its pull request `url` conflicts with its base
/// branch `base`: the validator of a task in stages ends its round so an implementer resolves the
/// conflicts; anyone else updates its branch the way the user chose.
pub fn presentation_conflicts(state: &DomainState, task_id: &TaskId, url: &str, base: &str) -> DomainError {
    let validator = state.tasks.get(task_id).is_some_and(|task| task.stages.role() == Some(ExecutionRole::Validator));
    if validator {
        return DomainError::new("pr_conflicts", validator_conflicts_text(url, base));
    }
    DomainError::new("pr_conflicts", format!("GitHub reports that {url} conflicts with {base}, so nothing was presented: {how}, then present the PR again \
        with present_result and its new head. If you cannot resolve them, ask the user.", how = state.branch_update.instruction(base)))
}

/// Why the presentation is refused once Alondra brought the conflicting pull request `url` up to
/// date with `base` at `head`, resolving the derived files `taken` in conflict with `base`.
pub fn presentation_brought_up_to_date(url: &str, base: &str, head: &str, taken: &[String]) -> DomainError {
    DomainError::new("pr_branch_updated", format!("{url} conflicted with {base} only in derived files ({}), so Alondra brought its branch up to date \
        with {base} itself: the derived files in conflict were resolved with {base}, and the branch and your worktree are now at {head}. Nothing was \
        presented and there is nothing to resolve: present the PR again with present_result and head {head}. If a ledger entry no longer holds there, \
        the presentation lists it to validate again.", listed(taken)))
}

fn validator_conflicts_text(url: &str, base: &str) -> String {
    format!("The pull request {url} conflicts with its base branch {base}, so nothing was presented. A validator never resolves conflicts and never rebases: \
        every validation you recorded stays recorded at its fingerprint. End your round with end_validation, saying in your findings what blocks the delivery \
        (the conflict with {base}): an implementer resolves the conflicts, and after that only what spec_validate lists again is validated again.")
}

/// Where a delivery of a task in stages stands against its validation. Only `NotGated` and
/// `Validated` let the lifecycle record it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DeliveryCheck {
    /// The task is not in stages and validates nothing itself, or no delivered commit is of a
    /// project that uses specs.
    NotGated,
    Validated,
    /// Alondra has no current reading of these commits.
    Unread(Vec<String>),
    /// A pull request targets a base branch other than the one a task in stages delivers to: the
    /// repository's default branch, the branch of the task it is stacked on, or that of another
    /// pull request of its own.
    UnexpectedBase { number: u64, base: String, expected: Vec<String> },
    /// A delivered commit is already on its pull request's base branch: nothing in it is the
    /// task's work, and nothing in it was compared with anything.
    OnBase(Vec<String>),
    /// A delivered commit holds spec files otherwise than its base or the user approved them, each
    /// named with its pull request, or no pull request of the task carries the approved ones of
    /// `missing`.
    SpecsDiffer { unapproved: Vec<String>, other: Vec<String>, missing: Vec<String> },
    /// A delivered commit changes files no spec covers.
    FilesWithoutSpec { paths: Vec<String>, total: u32 },
    /// A decision about the specs still waits for its author or the user: a change of them, or how the
    /// task goes on once its validation could not succeed. Nothing is delivered or told to the node until then.
    SpecChangeOpen,
    /// A validator checks the work now, and someone else delivers it.
    RoundOpen,
    /// Validations of the open round its validator found not met.
    Unmet(Vec<String>),
    /// Validations of the open round its validator has not recorded.
    RoundOwed(Vec<String>),
    /// Suites that hold no pass on the commit of a delivered pull request, named `pr`
    /// (`owner/repo#N`): of the task's own repository, or of another one whose commit turns specs on.
    /// With `shared_ledger` they are tests Probata lists there.
    SuitesNotPassed { pr: String, suites: Vec<String>, shared_ledger: bool },
    /// Judgments Probata lists as not validated on the commit of a delivered pull
    /// request of another repository, named `pr` (`owner/repo#N`).
    JudgmentsNotRecorded { pr: String, items: Vec<String> },
    /// What the spec engine lists as not validated on a delivered commit, or cannot read.
    Listed { commit: String, items: Vec<ValidationItem>, problems: Vec<String> },
    /// Files other than the ledger changed after `since`, the commit the implementer handed over.
    ChangedAfterValidation { since: String, paths: Vec<String> },
    /// The ledger of `origin` could not be read, so what it holds of the delivered commit is not known.
    LedgerUnread(String),
    /// Checks whose result never reached the ledger of `origin`.
    LedgerNotShared(Vec<String>),
}

fn listed<'a>(items: impl IntoIterator<Item = &'a String>) -> String {
    items.into_iter().take(LISTED_IN_REFUSAL).cloned().collect::<Vec<_>>().join(", ")
}

const LISTED_IN_REFUSAL: usize = 20;

/// How a validator goes on in a project Probata reads.
const SHARED_WAY_OUT: &str = "spec_run runs the tests and record_validation writes each judgment to the ledger; ask the user with `ask` and `judges` for the ones a person gives. \
    Record the results of each component together in one call of record_validation with `results` and deliver again: nothing of the ledger is committed.";

/// Where a task in stages delivers, given the branches Alondra knows it may target.
pub fn bases_text(expected: &[String]) -> String {
    let known = if expected.is_empty() { "the repository's default branch".to_owned() } else { expected.join(" or ") };
    format!("{known}, or to the branch of another pull request of the same task, open or merged")
}

fn named(items: &[ValidationItem]) -> Vec<String> {
    items.iter().map(|item| format!("{} ({})", item.subject, item.kind.as_str())).collect()
}

impl DeliveryCheck {
    pub fn admits(&self) -> bool {
        matches!(self, Self::NotGated | Self::Validated)
    }

    /// Whether it is about the open round rather than a delivered commit.
    pub fn of_round(&self) -> bool {
        matches!(self, Self::RoundOpen | Self::Unmet(_) | Self::RoundOwed(_))
    }

    /// Why the delivery is refused, said to whoever delivers in `role` in a task in stages.
    pub fn refusal(&self, role: Option<ExecutionRole>) -> Option<DomainError> {
        self.refusal_to(Deliverer { role, staged: true, itself: false, validating: false, shared_ledger: false })
    }

    /// Why the delivery is refused, said to `who`.
    pub fn refusal_to(&self, who: Deliverer) -> Option<DomainError> {
        let validator = who.validates();
        let (code, message) = match self {
            Self::NotGated | Self::Validated => return None,
            Self::Unread(commits) => ("validation_unread", format!(
                "Nothing was presented: Alondra has not read the delivered commit ({}) with the spec engine yet. Present the result again: Alondra reads it first.", listed(commits))),
            Self::UnexpectedBase { number, base, expected } => ("pr_base_unexpected", format!(
                "Nothing was presented: pull request #{number} targets {base}, and a task in stages delivers to {}. Point the pull request at that branch and present it again.",
                bases_text(expected))),
            Self::OnBase(commits) => ("commit_on_base", format!(
                "Nothing was presented: the delivered commit ({}) is already on its pull request's base branch as GitHub reports it, so nothing in it is the task's work. Push the task's commits to its pull request and present it again.",
                listed(commits))),
            Self::SpecsDiffer { unapproved, other, missing } => ("specs_differ", specs_differ_text(unapproved, other, missing, who.staged)),
            Self::FilesWithoutSpec { paths, total } => ("files_without_spec", files_without_spec_text(paths, *total, who.shared_ledger)),
            Self::SpecChangeOpen => ("spec_change_open",
                "Nothing was presented: a decision about the specs still waits for its author or the user. The work is delivered once it is settled.".to_owned()),
            Self::RoundOpen => ("validation_open", "A validator checks this work now: end your turn, it delivers once every check passes".to_owned()),
            Self::Unmet(items) => ("validation_unmet", format!(
                "These validations of the round are not met: {}. Send the work back with end_validation and your findings instead of delivering it", listed(items))),
            Self::RoundOwed(items) if who.shared_ledger => ("validation_pending", format!(
                "These validations of the round are not recorded yet: {}. {SHARED_WAY_OUT}", listed(items))),
            Self::RoundOwed(items) => ("validation_pending", format!(
                "These validations of the round are not recorded yet: {}. Run each and record the results of each spec or suite together in one call of record_validation with `results` before delivering", listed(items))),
            Self::SuitesNotPassed { pr, suites, shared_ledger: true } => ("suites_not_passed", format!(
                "Nothing was presented: these runs or tests are not green on the commit of pull request {pr}: {}. Call spec_run without a component on that commit, \
                 with `worktree` when it is not your task's own, and present the result again: spec_run shares the results, so there is nothing to commit.", listed(suites))),
            Self::SuitesNotPassed { pr, suites, .. } => ("suites_not_passed", format!(
                "Nothing was presented: these suites hold no pass at their current fingerprint on the commit of pull request {pr}: {}. Call spec_run on that commit, \
                 with `worktree` when it is not your task's own: it runs every suite not validated. Commit the ledger entries it writes, push them to the pull request \
                 and present the result again. A suite that fails writes no entry.",
                listed(suites))),
            Self::JudgmentsNotRecorded { pr, items } => ("validation_pending", format!(
                "Nothing was presented: Probata lists these checks as not validated on the commit of pull request {pr}: {}. In the task's worktree of that pull request's repository, \
                 spec_run (with that `worktree`) runs the tests and `probata judge` writes each judgment to the ledger; ask the user with `ask` and `judges` for the ones a person gives. \
                 Then present the result again.", listed(items))),
            Self::Listed { items, problems, .. } if who.shared_ledger => (if validator { "validation_pending" } else { "validation_required" }, format!(
                "Nothing was presented: Probata lists what is not validated on the delivered commit ({}). {}{}", listed(named(items).iter().chain(problems)),
                if items.iter().any(|item| item.kind == ValidationKind::Check) { "A test named here that passes was rejected by a validator of this task and waits to be judged again. " } else { "" },
                match (validator, who.itself || !who.staged) {
                    (true, _) => SHARED_WAY_OUT,
                    (false, true) => "Validate the work yourself: commit it, call spec_run, then ready_for_validation, judge what it lists and deliver again.",
                    (false, false) => "In a task in stages a validator checks it: commit your work, call spec_run and then ready_for_validation.",
                })),
            Self::Listed { items, problems, .. } if (who.itself || !who.staged) && !validator => ("validation_required", format!(
                "Nothing was presented: the spec engine lists what is not validated on your commit ({}). Validate the work yourself: commit it, call ready_for_validation, then run and judge each item it lists, record the results of each spec or suite together in one call of record_validation with `results`, commit only the ledger and deliver again.",
                listed(named(items).iter().chain(problems)))),
            Self::Listed { items, problems, .. } if !validator => ("validation_required", format!(
                "Nothing was presented: the spec engine lists what is not validated on your commit ({}). In a task in stages a validator checks it: commit your work and call ready_for_validation.",
                listed(named(items).iter().chain(problems)))),
            Self::Listed { items, problems, .. } => ("validation_pending", format!(
                "Nothing was presented: spec_validate is not clean on the delivered commit ({}). Validate each, record the results of each spec or suite together in one call of record_validation with `results`, commit only the ledger and deliver again.",
                listed(named(items).iter().chain(problems)))),
            Self::ChangedAfterValidation { since, paths } => ("changed_after_validation", format!(
                "Nothing was presented: since {since}, the commit the implementer handed over, files other than the ledger changed ({}). A validator never delivers code, tests or specs it did not receive, and never rebases: take those changes out, so that only the ledger differs from {since}, and deliver again. \
                 When what blocks the delivery lies outside your specs (the pull request conflicts with its base, the repository's own checks are not clean, someone else committed code), end your round with end_validation instead, saying in your findings what blocks it: what you recorded stays recorded, and an implementer resolves it.",
                listed(paths))),
            Self::LedgerUnread(why) => ("ledger_unread", format!(
                "Nothing was presented yet: Alondra could not read the ledger of specs `origin` holds ({why}), so it does not know whether a result recorded elsewhere contradicts this delivery. \
                 What you recorded stays recorded. Present the result again; ask the user when GitHub keeps refusing it.")),
            Self::LedgerNotShared(checks) => ("ledger_not_shared", format!(
                "Nothing was presented: `origin` does not hold the results of {}, and continuous integration and the other clones read them there. Call spec_run, which shares them again, \
                 and present the result again. There is nothing to commit. When GitHub gives no permission to push refs/probata/ledger, ask the user.", listed(checks))),
        };
        let mut error = DomainError::new(code, message);
        error.subject = Some("is_final".into());
        Some(error)
    }

    /// The commit a validator checks before this delivery can go out and what it checks there,
    /// when that is what it needs.
    pub fn to_validate(&self) -> Option<(String, Vec<ValidationItem>)> {
        let (commit, mut items) = match self {
            Self::Listed { commit, items, .. } => (commit.clone(), items.clone()),
            _ => return None,
        };
        items.sort_by(|a, b| (&a.subject, a.kind, &a.inputs).cmp(&(&b.subject, b.kind, &b.inputs)));
        items.dedup();
        Some((commit, items))
    }
}

/// The validations of `round` its validator found not met.
fn unmet_of(round: &ValidationRound) -> Vec<String> {
    round.items.iter().filter(|item| item.state == ValidationState::Unmet).map(|item| format!("{} ({})", item.subject, item.kind.as_str())).collect()
}

/// The commits a delivery carries: the head of each pull request it presents, or, without one,
/// the last commit Alondra read at the task's worktree, which it reads before every final delivery.
/// A task without a worktree delivers no commit.
fn delivered_commits(task: &Task, targets: &[DeliveryTarget]) -> Vec<(String, Option<crate::PrId>)> {
    let heads: Vec<(String, Option<crate::PrId>)> = targets.iter().filter_map(|target| match target {
        DeliveryTarget::PullRequest { pr_id, head } => Some((head.clone(), Some(pr_id.clone()))),
        _ => None,
    }).collect();
    if !heads.is_empty() {
        return heads;
    }
    task.validation.readings.iter().rev().find(|reading| reading.worktree).map(|reading| (reading.commit.clone(), None)).into_iter().collect()
}

impl DomainState {
    /// The files the pull requests of a delivery change that no spec covers, as Alondra read them:
    /// in every task of a project with specs, whatever its stages.
    fn files_without_spec(task: &Task, targets: &[DeliveryTarget]) -> Option<DeliveryCheck> {
        let mut paths: Vec<String> = vec![];
        let mut total = 0;
        for target in targets {
            let DeliveryTarget::PullRequest { head, .. } = target else { continue };
            let Some(reading) = task.validation.reading_of(head, false).filter(|reading| reading.specs && reading.uncovered_count > 0 && !reading.lost_a_mark()) else { continue };
            paths.extend(reading.uncovered.iter().cloned());
            total += reading.uncovered_count;
        }
        (total > 0).then(|| {
            paths.sort();
            paths.dedup();
            DeliveryCheck::FilesWithoutSpec { paths, total }
        })
    }

    /// The suites a delivered pull request's commit holds no pass of, said to whoever delivers it:
    /// a validator of the task's own repository records them itself; of another repository, only
    /// its suites are asked, of anyone.
    fn suites_not_passed(&self, reading: &CommitReading, pr: Option<&crate::PrId>, validator: bool) -> Option<DeliveryCheck> {
        let pr = self.pull_requests.get(pr?)?;
        if validator && reading.repository.is_none() {
            return None;
        }
        let suites: Vec<String> = reading.owed.iter().filter(|item| item.kind.run()).map(|item| item.subject.clone()).collect();
        (!suites.is_empty()).then(|| DeliveryCheck::SuitesNotPassed { pr: format!("{}#{}", pr.repository, pr.number), suites, shared_ledger: reading.shared_ledger.is_some() })
    }

    /// The checks that are not tests Probata lists as not validated on the commit of a delivered
    /// pull request of another repository, said to whoever delivers it.
    fn judgments_not_recorded(&self, reading: &CommitReading, pr: Option<&crate::PrId>) -> Option<DeliveryCheck> {
        let pr = self.pull_requests.get(pr?)?;
        let items: Vec<String> = reading.owed.iter().filter(|item| !item.kind.run()).map(|item| format!("{} ({})", item.subject, item.kind.as_str())).collect();
        (!items.is_empty()).then(|| DeliveryCheck::JudgmentsNotRecorded { pr: format!("{}#{}", pr.repository, pr.number), items })
    }

    /// What a delivered commit of another repository than the task's own is refused for: its
    /// suites, anything else Probata lists as not validated there, or specs the engine cannot read.
    fn other_repository(&self, reading: &CommitReading, pr: Option<&crate::PrId>) -> Option<DeliveryCheck> {
        self.suites_not_passed(reading, pr, false).or_else(|| (!reading.problems.is_empty())
            .then(|| DeliveryCheck::Listed { commit: reading.commit.clone(), items: vec![], problems: reading.problems.clone() }))
            .or_else(|| self.judgments_not_recorded(reading, pr))
            .or_else(|| Self::not_in_origin(reading))
    }

    /// What `origin` lacks of the results of a commit Probata read.
    fn not_in_origin(reading: &CommitReading) -> Option<DeliveryCheck> {
        let ledger = reading.shared_ledger.as_ref()?;
        match &ledger.unread {
            Some(why) => Some(DeliveryCheck::LedgerUnread(why.clone())),
            None => (!ledger.unshared.is_empty()).then(|| DeliveryCheck::LedgerNotShared(ledger.unshared.clone())),
        }
    }

    /// What the spec engine lists as not validated on a pull request's commit of a task that is not
    /// gated, in a project with specs: what the repository's own check of specs would refuse.
    fn not_validated(&self, task: &Task, targets: &[DeliveryTarget]) -> Option<DeliveryCheck> {
        targets.iter().find_map(|target| {
            let DeliveryTarget::PullRequest { head, pr_id } = target else { return None };
            let Some(reading) = task.validation.reading_of(head, false) else {
                return task.validates_itself().then(|| DeliveryCheck::Unread(vec![head.clone()]));
            };
            if !reading.specs {
                return None;
            }
            if reading.repository.is_some() {
                return self.other_repository(reading, Some(pr_id));
            }
            (!reading.owed.is_empty() || !reading.problems.is_empty())
                .then(|| DeliveryCheck::Listed { commit: reading.commit.clone(), items: reading.owed.clone(), problems: reading.problems.clone() })
                .or_else(|| Self::rejected_tests(task, reading))
                .or_else(|| Self::not_in_origin(reading))
        })
    }

    /// The tests of a delivered commit a validator of the task rejected and none judged met since:
    /// unmet in the round that rejected them while it is open, and listed for the next one after.
    fn rejected_tests(task: &Task, reading: &CommitReading) -> Option<DeliveryCheck> {
        let rejected = task.validation.rejected_tests();
        let items: Vec<ValidationItem> = reading.rejected.iter().filter(|item| rejected.contains(&item.subject.as_str())).cloned().collect();
        if items.is_empty() {
            return None;
        }
        let unmet: Vec<String> = task.round_awaiting_validator().into_iter().flat_map(|round| &round.items)
            .filter(|item| item.state == ValidationState::Unmet && items.iter().any(|rejected| rejected.subject == item.subject))
            .map(|item| format!("{} ({})", item.subject, item.kind.as_str())).collect();
        Some(match unmet.is_empty() {
            true => DeliveryCheck::Listed { commit: reading.commit.clone(), items, problems: vec![] },
            false => DeliveryCheck::Unmet(unmet),
        })
    }

    /// The spec files the delivered commits hold unlike their base or the approved ones, each with
    /// the pull request of its commit, and the approved ones no pull request of the task carries.
    fn specs_differ(&self, commits: &[(String, Option<crate::PrId>)], read: &[&CommitReading]) -> Option<DeliveryCheck> {
        let (mut unapproved, mut other, mut missing) = (vec![], vec![], std::collections::BTreeSet::new());
        for reading in read {
            let pr = commits.iter().find(|(commit, _)| *commit == reading.commit).and_then(|(_, pr)| self.pull_requests.get(pr.as_ref()?));
            let pr = pr.map(|pr| format!("{}#{}", pr.repository, pr.number));
            for change in &reading.spec_changes {
                if change.missing {
                    missing.insert(change.path.clone());
                } else {
                    let list = if change.approved { &mut other } else { &mut unapproved };
                    list.push(held_by(change.path.clone(), pr.as_deref()));
                }
            }
        }
        (!unapproved.is_empty() || !other.is_empty() || !missing.is_empty())
            .then(|| DeliveryCheck::SpecsDiffer { unapproved, other, missing: missing.into_iter().collect() })
    }

    /// Where the result of a task whose commit its pull requests already merged stands: its open
    /// round holds it only for what its validator found not met.
    fn merged_work_check(task: &Task, validator: bool) -> DeliveryCheck {
        match task.round_awaiting_validator() {
            Some(_) if !validator => DeliveryCheck::RoundOpen,
            Some(round) if !unmet_of(round).is_empty() => DeliveryCheck::Unmet(unmet_of(round)),
            _ => DeliveryCheck::Validated,
        }
    }

    // implements: validation-rounds/validation-ways-out
    /// The open pull request of `task` whose commit Alondra read as owing validations while its
    /// validator, which already delivered, has no round to record them in and nobody is coming for it.
    /// Tests alone on a commit whose merge is accepted are left out: Alondra runs them itself.
    pub fn owed_without_a_round<'a>(&'a self, task: &'a Task) -> Option<(&'a crate::PullRequest, &'a CommitReading)> {
        let delivered = task.stages.staged && task.stages.role() == Some(ExecutionRole::Validator) && task.stages.handover.is_none()
            && !task.over() && task.ending.is_none() && task.validation.exhausted.is_none()
            && task.validation.current().is_some_and(|round| round.state == RoundState::Delivered);
        delivered.then(|| self.open_prs(task).find_map(|pr| {
            let merging = self.merge_authorizations.values().any(|accepted| accepted.valid && accepted.pr_id == pr.id && accepted.head == pr.head);
            task.validation.reading_of(&pr.head, false)
                .filter(|reading| reading.owed.iter().any(|item| !merging || item.kind != ValidationKind::Check))
                .map(|reading| (pr, reading))
        })).flatten()
    }

    /// The round in which the validator of `task` still says what its merged work lacks: every pull
    /// request of the task ended, one of them merged, and the round validated that work, already
    /// delivered or still open when it was merged.
    pub fn merged_work_round(&self, task: &Task) -> Option<&ValidationRound> {
        let task = self.tasks.get(&task.id)?;
        if !task.stages.staged || task.stages.role() != Some(ExecutionRole::Validator) || task.stages.handover.is_some() || task.over() || task.ending.is_some()
            || self.open_prs(task).next().is_some() || self.merged_pr(task).is_none() {
            return None;
        }
        let delivery_merged = || task.final_presentation.as_ref().and_then(|id| self.interactions.get(id)).is_some_and(|delivery| self.merged_delivery(delivery));
        let of_merged_head = |round: &ValidationRound| self.task_prs(task).filter_map(|pr| pr.merged_head.as_deref())
            .any(|merged| merged == round.head || merged == round.implemented);
        task.validation.current().filter(|round| match round.state {
            RoundState::Delivered => true,
            RoundState::Validating => delivery_merged() || of_merged_head(round),
            _ => false,
        })
    }

    /// The merged pull requests of `task`, each as `owner/repo#N`.
    pub fn merged_pr_names(&self, task: &Task) -> Vec<String> {
        self.task_prs(task).filter(|pr| pr.state == PrState::Merged).map(|pr| format!("{}#{}", pr.repository, pr.number)).collect()
    }

    /// Where a delivery of `task_id` carrying `targets` stands against its validation.
    pub fn delivery_check(&self, task_id: &TaskId, targets: &[DeliveryTarget]) -> DeliveryCheck {
        let Some(task) = self.tasks.get(task_id) else { return DeliveryCheck::NotGated };
        if !task.gated() {
            return Self::files_without_spec(task, targets).or_else(|| self.not_validated(task, targets)).unwrap_or(DeliveryCheck::NotGated);
        }
        if task.spec_change_open() {
            return DeliveryCheck::SpecChangeOpen;
        }
        let validator = Deliverer::of(task).validates();
        let commits = delivered_commits(task, targets);
        let unread: Vec<String> = commits.iter().filter(|(commit, pr)| task.validation.reading_of(commit, pr.is_none()).is_none()).map(|(commit, _)| commit.clone()).collect();
        if !unread.is_empty() {
            return DeliveryCheck::Unread(unread);
        }
        if !commits.is_empty() && commits.iter().all(|(commit, pr)| pr.is_none() && task.validation.reading_of(commit, true).is_some_and(|reading| reading.merged.is_some())) {
            return Self::merged_work_check(task, validator);
        }
        for (commit, pr) in &commits {
            let (Some(pr), Some(reading)) = (pr.as_ref().and_then(|id| self.pull_requests.get(id)), task.validation.reading_of(commit, false)) else { continue };
            if !reading.problems.is_empty() {
                continue;
            }
            if !self.read_against_its_base(reading, pr) {
                return DeliveryCheck::Unread(vec![commit.clone()]);
            }
            if reading.repository.is_some() {
                continue;
            }
            let expected = self.expected_bases(task);
            if !expected.contains(&pr.base) && !self.on_own_stack(task, &pr.host, &pr.repository, &pr.base) {
                return DeliveryCheck::UnexpectedBase { number: pr.number, base: pr.base.clone(), expected };
            }
        }
        let read: Vec<&CommitReading> = commits.iter().filter_map(|(commit, pr)| task.validation.reading_of(commit, pr.is_none())).collect();
        let compared = |reading: &CommitReading| reading.base.is_some() && (reading.worktree || reading.tip.is_some());
        let uncompared: Vec<String> = read.iter().filter(|reading| reading.problems.is_empty() && !compared(reading)).map(|reading| reading.commit.clone()).collect();
        if !uncompared.is_empty() {
            return DeliveryCheck::Unread(uncompared);
        }
        let on_base: Vec<String> = read.iter()
            .filter(|reading| !reading.worktree && reading.problems.is_empty() && reading.base.as_deref() == Some(reading.commit.as_str()))
            .map(|reading| reading.commit.clone()).collect();
        if !on_base.is_empty() {
            return DeliveryCheck::OnBase(on_base);
        }
        if let Some(check) = self.specs_differ(&commits, &read) {
            return check;
        }
        if let Some(check) = Self::files_without_spec(task, targets) {
            return check;
        }
        let readings: Vec<&CommitReading> = read.into_iter().filter(|reading| reading.specs).collect();
        let pr_of = |reading: &CommitReading| commits.iter().find(|(commit, pr)| *commit == reading.commit && pr.is_some()).and_then(|(_, pr)| pr.as_ref());
        for reading in &readings {
            if reading.repository.is_some() {
                if let Some(check) = self.other_repository(reading, pr_of(reading)) {
                    return check;
                }
                continue;
            }
            if let Some(check) = self.suites_not_passed(reading, pr_of(reading), validator) {
                return check;
            }
            if !reading.owed.is_empty() || !reading.problems.is_empty() {
                return DeliveryCheck::Listed { commit: reading.commit.clone(), items: reading.owed.clone(), problems: reading.problems.clone() };
            }
            if validator {
                let handed = self.round_handing_over(task, &reading.commit).map(|round| &round.implemented);
                if reading.since.as_ref() != handed {
                    return DeliveryCheck::Unread(vec![reading.commit.clone()]);
                }
                let already_merged = self.task_prs(task).any(|pr| pr.state == PrState::Merged);
                if let Some(since) = handed.filter(|_| !reading.changed.is_empty() && !already_merged) {
                    return DeliveryCheck::ChangedAfterValidation { since: since.clone(), paths: reading.changed.clone() };
                }
            }
        }
        if let Some(round) = task.round_awaiting_validator() {
            if !validator {
                return DeliveryCheck::RoundOpen;
            }
            let unmet = unmet_of(round);
            if !unmet.is_empty() {
                return DeliveryCheck::Unmet(unmet);
            }
            let owed: Vec<String> = round.owed().map(|item| format!("{} ({})", item.subject, item.kind.as_str())).collect();
            if !owed.is_empty() {
                return DeliveryCheck::RoundOwed(owed);
            }
        }
        if let Some(check) = readings.iter().find_map(|reading| Self::rejected_tests(task, reading).or_else(|| Self::not_in_origin(reading))) {
            return check;
        }
        if readings.is_empty() && task.round_awaiting_validator().is_none() {
            return DeliveryCheck::NotGated;
        }
        DeliveryCheck::Validated
    }

    /// Whether the user chose to review `delivery` of `task_id` as it is, without its validation.
    pub fn waived(&self, task_id: &TaskId, delivery: &crate::InteractionId) -> bool {
        self.tasks.get(task_id).is_some_and(|task| task.validation.waived.contains(delivery))
    }

    /// The guard of the lifecycle's delivery: the delivery `delivery` of `task_id` is recorded
    /// only when its validation admits it.
    pub fn delivery_admitted(&self, task_id: &TaskId, delivery: &crate::InteractionId) -> Result<(), DomainError> {
        let Some(crate::InteractionPayload::Delivery { targets, .. }) = self.interactions.get(delivery).map(|i| &i.payload) else { return Ok(()) };
        if self.waived(task_id, delivery) {
            return Ok(());
        }
        let who = self.tasks.get(task_id).map(Deliverer::of).unwrap_or_default();
        match self.delivery_check(task_id, targets).refusal_to(who) {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }
}

impl DomainState {
    /// Alondra was about to deliver the open pull request of `task_id` for its node, and `check`
    /// does not admit it: nothing reaches the user, and the work goes to whoever moves it next. An
    /// unread commit waits for Alondra to read it and is delivered then; what the spec engine lists
    /// as not valid opens a round on that commit; code nobody validated, spec files changed without
    /// approval and a commit Alondra could not read go back to the implementer; an open round goes
    /// to a new validator. A change of the specs already waits for its author or the user.
    pub fn hold_unvalidated_delivery(&mut self, task_id: &TaskId, check: DeliveryCheck, result: Option<String>, lifecycles: &mut crate::Lifecycles) -> Result<(), DomainError> {
        use crate::validation::ValidationRound;
        use crate::{HandoverCause, LifecycleRecord, OpenPrPending, StageHandover};
        let handover = |to: ExecutionRole, cause: HandoverCause| StageHandover { to, cause, transition: None, attempts: 0, refused: false };
        let pr = check.to_validate().and_then(|(commit, _)| self.open_pr_at(&self.tasks[task_id], &commit)).map(|pr| pr.id.clone());
        let targets: Vec<crate::DeliveryTarget> = pr.iter().zip(check.to_validate()).map(|(pr_id, (head, _))| crate::DeliveryTarget::PullRequest { pr_id: pr_id.clone(), head }).collect();
        let own_decisions = self.implementers_decisions(&self.tasks[task_id], &targets)
            .map(|list| list.into_iter().map(|decision| crate::OwnDecision { pr: None, ..decision }).collect());
        let task = self.tasks.get_mut(task_id).expect("the delivering task exists");
        task.open_pr = None;
        let next = match &check {
            DeliveryCheck::NotGated | DeliveryCheck::Validated => return Ok(()),
            DeliveryCheck::Unread(_) | DeliveryCheck::LedgerUnread(_) => {
                task.open_pr = Some(OpenPrPending::Deliver { result, unvalidated: false });
                return Ok(());
            }
            DeliveryCheck::SpecChangeOpen => return Ok(()),
            _ if !task.stages.staged => {
                let Some(refusal) = check.refusal_to(Deliverer::of(task)) else { return Ok(()) };
                let input = self.next_input(task_id);
                let text = format!("Alondra did not deliver your open pull request: {}", refusal.message);
                return self.decide(lifecycles, task_id, LifecycleRecord::Told { input, text: Some(text), answers: None });
            }
            DeliveryCheck::RoundOpen | DeliveryCheck::Unmet(_) | DeliveryCheck::RoundOwed(_) => {
                let round = task.validation.current().map_or(0, |round| round.number);
                handover(ExecutionRole::Validator, HandoverCause::ValidatorRetry { round })
            }
            DeliveryCheck::SuitesNotPassed { .. } | DeliveryCheck::JudgmentsNotRecorded { .. } | DeliveryCheck::ChangedAfterValidation { .. } | DeliveryCheck::SpecsDiffer { .. } | DeliveryCheck::FilesWithoutSpec { .. } | DeliveryCheck::OnBase(_) | DeliveryCheck::UnexpectedBase { .. } | DeliveryCheck::LedgerNotShared(_) => handover(ExecutionRole::Implementer, HandoverCause::DeliveryReturned),
            DeliveryCheck::Listed { items, .. } if items.is_empty() || items.iter().any(ValidationItem::unrecordable) => handover(ExecutionRole::Implementer, HandoverCause::DeliveryReturned),
            DeliveryCheck::Listed { .. } => {
                let (commit, items) = check.to_validate().expect("listed");
                let number = task.validation.rounds.last().map_or(1, |round| round.number + 1);
                task.validation.push_round(ValidationRound {
                    number, head: commit.clone(), implemented: commit, pr,
                    items: task.validation.listed(&items),
                    scope: vec![], own_decisions, state: RoundState::Requested, generation: None, findings: None, retried: false, returned: false,
                });
                handover(ExecutionRole::Validator, HandoverCause::ReadyForValidation { round: number })
            }
        };
        if task.stages.handover.is_some() {
            return Ok(());
        }
        let to = next.to;
        task.stages.handover = Some(next);
        let input = self.next_input(task_id);
        self.decide(lifecycles, task_id, LifecycleRecord::Told { input, text: Some(crate::stage_input(to)), answers: None })
    }
}

impl DomainState {
    /// The latest record a validator made of `subject`, `kind` and `inputs` for `task_id`, or for
    /// the first task along its chain of continuations that has one. The walk stops at a task that
    /// is missing or already seen, so a cycle in the stored data ends it.
    pub fn validation_record(&self, task_id: &TaskId, subject: &str, kind: ValidationKind, inputs: &str) -> Option<&crate::validation::ValidationRecord> {
        let mut seen = std::collections::BTreeSet::new();
        let mut next = Some(task_id);
        while let Some(id) = next.filter(|id| seen.insert(*id)) {
            let task = self.tasks.get(id)?;
            if let Some(record) = task.validation.record(subject, kind, inputs) {
                return Some(record);
            }
            next = task.continues.as_ref();
        }
        None
    }
}

impl DomainState {
    /// The open pull request of `task` at `commit`.
    pub fn open_pr_at(&self, task: &Task, commit: &str) -> Option<&crate::PullRequest> {
        self.open_prs(task).find(|pr| pr.head == commit)
    }

    /// The open pull request of `task` its agent names as `owner/repo#number`.
    pub fn open_pr_named(&self, task: &Task, named: &str) -> Result<&crate::PullRequest, DomainError> {
        let wanted = crate::WaitTarget::parse(named);
        self.open_prs(task)
            .find(|pr| wanted == crate::WaitTarget::PullRequest { repository: crate::normalize_pr_repository(&pr.repository), number: pr.number })
            .ok_or_else(|| {
                let open: Vec<String> = self.open_prs(task).map(|pr| format!("{}#{}", pr.repository, pr.number)).collect();
                let open = if open.is_empty() { "it has none".to_owned() } else { open.join(", ") };
                DomainError::new("pr_not_open", format!(
                    "No round of validation opened: {named} is not an open pull request of this task ({open}). Name one as owner/repo#number; \
                     one you just opened is the task's once you register it with register_pr."))
            })
    }

    /// The pull request `round` of `task` validates: the one it names or, for a round that names
    /// none, the open one at its commit.
    pub fn pr_of_round<'a>(&'a self, task: &Task, round: &'a ValidationRound) -> Option<&'a crate::PrId> {
        round.pr.as_ref().or_else(|| self.open_pr_at(task, &round.head).or_else(|| self.open_pr_at(task, &round.implemented)).map(|pr| &pr.id))
    }

    // implements: delivery-card/own-decisions/each-pull-request-its-own
    /// What was said when the work of `targets` was handed over: for each pull request the list of
    /// its last round, or of the last round of the task when no pull request is delivered.
    pub fn implementers_decisions(&self, task: &Task, targets: &[crate::DeliveryTarget]) -> Option<Vec<crate::OwnDecision>> {
        let prs: Vec<Option<&crate::PrId>> = targets.iter().filter_map(|target| match target {
            crate::DeliveryTarget::PullRequest { pr_id, .. } => Some(Some(pr_id)),
            _ => None,
        }).collect();
        let prs = if prs.is_empty() { vec![None] } else { prs };
        let mut said: Option<Vec<crate::OwnDecision>> = None;
        let mut taken = std::collections::BTreeSet::new();
        for pr in prs {
            // A round handed over before its commit reached the pull request names none.
            let round = task.validation.rounds.iter().rev().find(|round| pr.is_none() || self.pr_of_round(task, round).is_none_or(|of| Some(of) == pr));
            let Some(round) = round.filter(|round| taken.insert(round.number)) else { continue };
            if let Some(list) = round.own_decisions.as_deref() {
                let of = self.pr_of_round(task, round);
                said.get_or_insert_with(Vec::new).extend(list.iter().map(|decision| crate::OwnDecision { pr: of.cloned(), ..decision.clone() }));
            }
        }
        said
    }

    /// The round that handed `commit` over: the last one of the pull request at it, or the last
    /// one of the task when that one is of no known pull request. A pull request that had no round
    /// was handed over by none when the task's own agent validates its work; in a task in stages it
    /// is compared with the last round, so a validator's own changes never go out unseen.
    pub fn round_handing_over<'a>(&'a self, task: &'a Task, commit: &str) -> Option<&'a ValidationRound> {
        let last = task.validation.current()?;
        let (Some(pr), Some(validated)) = (self.open_pr_at(task, commit), self.pr_of_round(task, last)) else { return Some(last) };
        if *validated == pr.id {
            return Some(last);
        }
        task.validation.rounds.iter().rev().find(|round| self.pr_of_round(task, round) == Some(&pr.id)).or(task.stages.staged.then_some(last))
    }

    /// Whether `reading` still speaks of `pr`: read against its base, or against the branch of the
    /// pull request below, which has since merged into that base.
    pub fn read_against_its_base(&self, reading: &CommitReading, pr: &crate::PullRequest) -> bool {
        reading.pr_base.as_deref().is_some_and(|read| read == pr.base || self.follows_the_merge_below(pr, read, &pr.base))
    }

    /// The branches a pull request of `task`, in stages, may target: the repository's default
    /// branch as GitHub last reported it in a reading of the task, and, stacked, the branch of the
    /// task it is stacked on. Empty while Alondra has read neither.
    pub fn expected_bases(&self, task: &Task) -> Vec<String> {
        let mut expected: Vec<String> = task.validation.readings.iter().rev().find_map(|reading| reading.default_branch.clone()).into_iter().collect();
        if let Some(upstream) = task.stack.as_ref().and_then(|stack| self.tasks.get(&stack.upstream_task)) {
            expected.extend(upstream.worktrees.values().filter_map(|worktree| worktree.branch.clone()));
        }
        expected.sort();
        expected.dedup();
        expected
    }

    /// Whether `base`, in the repository `repository` of `host`, is the branch of another pull
    /// request of `task` that was not closed without merging: a task stacks its own pull requests.
    pub fn on_own_stack(&self, task: &Task, host: &str, repository: &str, base: &str) -> bool {
        let normalized = crate::normalize_pr_repository;
        self.task_prs(task).any(|pr| pr.state != PrState::Closed && pr.branch.as_deref() == Some(base)
            && pr.host == host && normalized(&pr.repository) == normalized(repository))
    }

    /// The spec files the user approved for `task`, and for the task it is stacked on: what its
    /// branch may hold otherwise than its base.
    pub fn allowed_specs(&self, task: &Task) -> crate::SpecFiles {
        let mut allowed = crate::SpecFiles::new();
        let upstream = task.stack.as_ref().and_then(|stack| self.tasks.get(&stack.upstream_task));
        for approved in upstream.into_iter().chain([task]).filter_map(|task| task.specs.approved.as_ref()) {
            allowed.extend(approved.allowed());
        }
        allowed
    }

    /// What each file approved for `task` (and the task it is stacked on) held before the
    /// proposal, as `allowed_specs` orders them.
    pub fn allowed_before(&self, task: &Task) -> crate::SpecFiles {
        let mut before = crate::SpecFiles::new();
        let upstream = task.stack.as_ref().and_then(|stack| self.tasks.get(&stack.upstream_task));
        for approved in upstream.into_iter().chain([task]).filter_map(|task| task.specs.approved.as_ref()) {
            before.extend(approved.before.iter().map(|(path, content)| (path.clone(), content.clone())));
        }
        before
    }
}

impl crate::TaskValidation {
    /// Whether `commit`, a pull request's, has to be read before its delivery is decided.
    pub fn awaits_reading(&self, commit: &str) -> bool {
        self.reading_of(commit, false).is_none_or(CommitReading::may_change)
    }

    /// Whether Alondra already read `commit`, a pull request's, and nothing is left to validate there.
    pub fn lacks_nothing_at(&self, commit: &str) -> bool {
        self.reading_of(commit, false).is_some_and(|reading| {
            reading.owed.is_empty() && reading.problems.is_empty() && reading.rejected.is_empty() && !reading.may_change()
        })
    }

    /// What Alondra read of `commit`, the latest first.
    pub fn reading(&self, commit: &str) -> Option<&CommitReading> {
        self.readings.iter().rev().find(|reading| reading.commit == commit)
    }

    /// What Alondra read of `commit` as a pull request's commit, or as the worktree's.
    pub fn reading_of(&self, commit: &str, worktree: bool) -> Option<&CommitReading> {
        self.readings.iter().rev().find(|reading| reading.commit == commit && reading.worktree == worktree)
    }

    pub fn push_reading(&mut self, reading: CommitReading) {
        self.readings.retain(|old| !(old.commit == reading.commit && old.worktree == reading.worktree));
        self.readings.push(reading);
        let over = self.readings.len().saturating_sub(MAX_READINGS);
        self.readings.drain(..over);
    }
}
