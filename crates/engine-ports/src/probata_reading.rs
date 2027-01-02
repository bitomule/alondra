// implements: probata-delivery
//! What the Probata library reads of a commit of a task, in words of Alondra's own: the engine
//! that links the library answers with these, and nothing else of Alondra knows it.

use alondra_domain_model::delivery_validation::SharedLedger;
use alondra_domain_model::{ValidationItem, ValidationKind};
use std::collections::{BTreeMap, BTreeSet};

/// What Probata reads of one commit.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProbataReading {
    /// Every check of the project, valid ones included, in Probata's order.
    pub checks: Vec<ProbataCheck>,
    /// Why Probata cannot read the specs; then it lists no check.
    pub problems: Vec<ProbataProblem>,
    pub rules: Vec<ProbataRule>,
    /// The files the branch changed that no rule, exemption nor check names, in path order.
    pub uncovered: Vec<String>,
    /// Why the ledger `origin` holds could not be read: the states are then the clone's alone.
    pub ledger_unread: Option<String>,
}

impl ProbataReading {
    /// What is not validated on the commit, reminders left out. A check nothing can be recorded
    /// for, because no test names it or nothing runs it, has no fingerprint.
    pub fn owed(&self) -> Vec<ValidationItem> {
        self.checks.iter().filter(|check| check.owed()).filter_map(ProbataCheck::item).collect()
    }

    /// The tests a validator of `task` rejected that the commit still has, valid in the ledger or not.
    pub fn rejected(&self, task: &alondra_domain_model::Task) -> Vec<ValidationItem> {
        task.validation.rejected_tests().into_iter().filter_map(|subject| self.item(subject))
            .filter(|item| item.kind == ValidationKind::Check && !item.unrecordable()).collect()
    }

    /// The fingerprint of the check `subject` when a result of `kind` can be recorded for it.
    pub fn fingerprint(&self, subject: &str, kind: ValidationKind) -> Option<String> {
        self.item(subject).filter(|item| item.kind == kind && !item.unrecordable()).map(|item| item.inputs)
    }

    /// The validation Alondra records of the check `subject`.
    pub fn item(&self, subject: &str) -> Option<ValidationItem> {
        self.checks.iter().find(|check| check.subject == subject)?.item()
    }

    /// The checks of the rules a test has to name, or whose method nothing runs.
    pub fn untested(&self) -> Vec<String> {
        self.named(|check| matches!(check.kind, ProbataKind::Untested | ProbataKind::Unrun))
    }

    /// The runs that are not green at the commit and the tests that failed in them or cannot run.
    pub fn not_passed(&self) -> Vec<String> {
        self.named(|check| matches!(check.kind, ProbataKind::Run | ProbataKind::Test) && check.owed())
    }

    /// The judgments owed that Probata gives no fingerprint, because something they read is
    /// missing: nothing can be recorded for them.
    pub fn unrecordable(&self) -> Vec<String> {
        self.named(|check| check.kind == ProbataKind::Judgment && check.owed() && check.fingerprint.is_none())
    }

    pub fn shared_ledger(&self) -> SharedLedger {
        let unshared = self.named(|check| check.kind != ProbataKind::Manual && check.state == ProbataState::Valid && check.shared == Some(false));
        SharedLedger { unshared, unread: self.ledger_unread.clone() }
    }

    pub fn problems_text(&self) -> String {
        self.problems.iter().take(10).map(ProbataProblem::located).collect::<Vec<_>>().join("; ")
    }

    fn named(&self, wanted: impl Fn(&ProbataCheck) -> bool) -> Vec<String> {
        self.checks.iter().filter(|check| wanted(check)).map(|check| check.subject.clone()).collect()
    }
}

/// Which components the files a commit changed belong to.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProbataChanges {
    pub changed: BTreeSet<String>,
    /// The other components each component's judgments rest on.
    pub rests: BTreeMap<String, BTreeSet<String>>,
    /// A changed file that says how every check runs.
    pub everything: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProbataCheck {
    /// `component/rule [method]`; for a run, `complete` or the runner it is apart for.
    pub subject: String,
    /// The rule it checks, `component/rule`; for a run, its subject.
    pub rule: String,
    pub kind: ProbataKind,
    pub state: ProbataState,
    /// What its result is recorded at; none while nothing can be recorded.
    pub fingerprint: Option<String>,
    /// A person gives its verdict, never an agent.
    pub by_person: bool,
    /// The files of the commit a judgment looks at.
    pub evidence: Vec<String>,
    /// Whether the ledger of `origin` holds a result at the fingerprint; none without `origin`.
    pub shared: Option<bool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProbataKind {
    /// One run of every test of the project, or of the tests of a runner that declares its inputs:
    /// every rule with a test in it is proved when it is green at the content of the commit.
    Run,
    /// A test that failed in its run, or cannot run.
    Test,
    /// A method of the rule no test names.
    Untested,
    /// A method whose tests have no runner.
    Unrun,
    /// A judgment of an agent or a person.
    Judgment,
    /// A reminder, which nothing waits for.
    Manual,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProbataState {
    Valid,
    Unmet,
    /// Nothing recorded at the fingerprint: never, for something else, or a run cut short.
    Pending,
    /// A test proved once its run, which is owed in its place, is green.
    Waiting,
}

impl ProbataCheck {
    /// Whether something still has to be validated before the work is delivered.
    pub fn owed(&self) -> bool {
        self.kind != ProbataKind::Manual && !matches!(self.state, ProbataState::Valid | ProbataState::Waiting)
    }

    /// The validation Alondra records of it; a reminder has none.
    fn item(&self) -> Option<ValidationItem> {
        let kind = match self.kind {
            ProbataKind::Run | ProbataKind::Test | ProbataKind::Untested | ProbataKind::Unrun => ValidationKind::Check,
            ProbataKind::Judgment if self.by_person => ValidationKind::Person,
            ProbataKind::Judgment => ValidationKind::Judged,
            ProbataKind::Manual => return None,
        };
        Some(ValidationItem { subject: self.subject.clone(), kind, inputs: self.fingerprint.clone().unwrap_or_default() })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProbataProblem {
    pub path: String,
    pub line: usize,
    pub code: String,
    pub message: String,
}

impl ProbataProblem {
    pub fn located(&self) -> String {
        format!("{}:{}: {}", self.path, self.line, self.message)
    }
}

/// A rule of the specs as a card shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProbataRule {
    /// `component/rule`.
    pub id: String,
    pub path: String,
    pub title: String,
    pub steps: Vec<String>,
    /// What a judge checks the rule against, when it says so.
    pub criteria: Option<String>,
    /// The tests that name it, each a path and a line.
    pub tests: Vec<(String, usize)>,
}

/// Spec files over a commit: each path from the root, with its text or `None` to remove it.
pub type ProbataOver = Vec<(String, Option<String>)>;

/// What to read to keep a task's Probata map.
#[derive(Clone, Debug, Default)]
pub struct ProbataMapAsk {
    /// The commit whose specs, with `proposed` over them, the map shows.
    pub head: String,
    pub proposed: ProbataOver,
    /// The commit they are compared with, with `base_over` over it.
    pub base: String,
    pub base_over: ProbataOver,
    /// Whether to read the states of `head`, which the worktree then has to be at.
    pub states: bool,
}

/// What Probata reads of the components a change touches.
#[derive(Clone, Debug, Default)]
pub struct ProbataMapRead {
    pub views: serde_json::Value,
    pub graph: Vec<serde_json::Value>,
    pub events: Vec<serde_json::Value>,
    pub links: Vec<serde_json::Value>,
    pub impact: Option<alondra_domain_model::ProbataImpact>,
    /// Each diagram or mockup the scenarios list, with its bytes when `head` or `proposed` hold it.
    pub assets: Vec<(String, Option<Vec<u8>>)>,
    pub files: Vec<alondra_domain_model::ProbataFile>,
    pub rest: Vec<alondra_domain_model::specs::RestComponent>,
}

/// Why a commit was not read: nothing of it is known.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProbataUnread {
    /// The worktree holds work that is in no commit.
    NotClean(Vec<String>),
    /// The worktree is at another commit, `head`.
    NotCheckedOut { head: String },
    /// git or the library could not read it.
    Failed(String),
}

impl std::fmt::Display for ProbataUnread {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotClean(paths) => write!(f, "the task's worktree has changes in no commit: {}", paths.iter().take(20).cloned().collect::<Vec<_>>().join(", ")),
            Self::NotCheckedOut { head } => write!(f, "the task's worktree is at commit {head}"),
            Self::Failed(why) => f.write_str(why),
        }
    }
}
