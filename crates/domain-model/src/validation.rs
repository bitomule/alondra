// implements: validation-rounds
//! The validation of a task with specs: the implementer says its work is ready, a new agent in the
//! validator's role runs every check the spec engine still lists for it and records what each
//! found, and only then does the work reach the user. Alondra counts only what that validator
//! recorded, each at the fingerprint Alondra itself read of the commit it validates.
use crate::{InteractionId, Revision};
use serde::{Deserialize, Serialize};

/// How many rounds in a row the validator may send the work back before the user decides.
pub const MAX_VALIDATION_ROUNDS: u8 = 3;
/// The most records a task keeps of checks it recorded again since at another fingerprint; the
/// oldest go first. The latest record of each check is always kept: the delivery asks for it.
pub const MAX_SUPERSEDED_RECORDS: usize = 1024;
/// The most rounds a task keeps; the oldest go first.
pub const MAX_KEPT_ROUNDS: usize = 16;
/// The most deliveries whose validation a task keeps for their cards.
pub const MAX_DELIVERED: usize = 8;
/// The longest text of a verdict's reasoning, the nearest wrong behaviour or a round's findings.
pub const MAX_VALIDATION_TEXT: usize = 4000;
/// The longest output of a run Alondra keeps: its end.
pub const MAX_VALIDATION_OUTPUT: usize = 8000;
/// The most files a round lists outside the task's components.
pub const MAX_SCOPE_FILES: usize = 200;

/// What a validation checks, as the spec engine names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ValidationKind {
    /// A suite of a component ran and passed: `<component>/<suite>`.
    Suite,
    /// The tests that declare a scenario check it: `<spec>/<scenario>`, a judgment.
    Adequate,
    /// A scenario marked as a judgment holds, on its evidence: a judgment.
    Judged,
    /// A section of reference prose is still true: a judgment.
    Reference,
    /// A test of a rule Probata reads passed: `<component>/<rule> [<method>]`.
    Check,
    /// The rules under a parent rule Probata reads add up to it: a judgment.
    Composition,
    /// A rule Probata reads holds, on its evidence, as only a person can say: the user's judgment.
    Person,
}

impl ValidationKind {
    pub const ALL: [ValidationKind; 7] = [Self::Suite, Self::Adequate, Self::Judged, Self::Reference, Self::Check, Self::Composition, Self::Person];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Suite => "suite",
            Self::Adequate => "adequate",
            Self::Judged => "judged",
            Self::Reference => "reference",
            Self::Check => "check",
            Self::Composition => "composition",
            Self::Person => "person",
        }
    }

    pub fn parse(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.as_str() == word)
    }

    /// A judgment is someone's verdict, never a fact a run showed.
    pub fn judgment(self) -> bool {
        !self.run()
    }

    /// Tests a command runs give its result.
    pub fn run(self) -> bool {
        matches!(self, Self::Suite | Self::Check)
    }

    /// What Alondra's own engine calls it; none for what only Probata lists.
    pub fn engine(self) -> Option<crate::specs::engine::Kind> {
        use crate::specs::engine::Kind;
        match self {
            Self::Suite => Some(Kind::Suite),
            Self::Adequate => Some(Kind::Adequate),
            Self::Judged => Some(Kind::Judged),
            Self::Reference => Some(Kind::Reference),
            Self::Check | Self::Composition | Self::Person => None,
        }
    }

    /// Whether its subject is a scenario or a rule, whose second failure stops a blind third try.
    fn scenario(self) -> bool {
        matches!(self, Self::Adequate | Self::Judged | Self::Composition | Self::Person)
    }

    pub fn of_engine(kind: crate::specs::engine::Kind) -> Option<Self> {
        use crate::specs::engine::Kind;
        match kind {
            Kind::Suite => Some(Self::Suite),
            Kind::Adequate => Some(Self::Adequate),
            Kind::Judged => Some(Self::Judged),
            Kind::Reference => Some(Self::Reference),
            Kind::Passes => None,
        }
    }
}

/// What the validator found: the check holds, it does not, or it could not be run at all.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ValidationVerdict {
    Met,
    Unmet,
    /// It could not run (a tool missing, its time ran out): never a failure, never valid.
    Incomplete,
}

impl ValidationVerdict {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Met => "met",
            Self::Unmet => "unmet",
            Self::Incomplete => "incomplete",
        }
    }

    pub fn parse(word: &str) -> Option<Self> {
        [Self::Met, Self::Unmet, Self::Incomplete].into_iter().find(|verdict| verdict.as_str() == word)
    }
}

/// Where one validation of a round stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ValidationState {
    /// The validator owes it.
    Running,
    Met,
    Unmet,
    /// It could not run, or its validator ended before recording it: it runs again.
    Incomplete,
}

impl ValidationState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Met => "met",
            Self::Unmet => "unmet",
            Self::Incomplete => "incomplete",
        }
    }
}

/// One thing the spec engine lists as not validated on the commit a round validates, at the
/// fingerprint Alondra read of it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ValidationItem {
    pub subject: String,
    pub kind: ValidationKind,
    pub inputs: String,
}

impl ValidationItem {
    /// Nothing can be recorded for it, as for a rule no test names: it has no fingerprint.
    pub fn unrecordable(&self) -> bool {
        self.inputs.is_empty()
    }
}

/// What the validator says of one validation in a list of results: the fields of a single
/// record. Alondra fills `inputs` with the fingerprint it reads of the subject.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ValidationResult {
    pub subject: String,
    #[serde(rename = "check")]
    pub kind: ValidationKind,
    pub verdict: ValidationVerdict,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nearest_wrong: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub evidence: Vec<String>,
    #[serde(default)]
    pub inputs: String,
}

// implements: validation-verdicts/rejected-test/the-guide-says-what-is-recorded
/// What a validator of a project Probata reads does with the tests of the work.
pub const READ_THE_TESTS: &str = "Read each test the work adds or changes and compare it with its rule. Never record that a test passed: Probata's ledger says it, and one that proves its rule needs no record. \
    Record one that does not prove its rule as check unmet with its reasoning. A test the round lists passes but was rejected before: judge it again, met or unmet with its reasoning.";

/// The most results one call of record_validation holds.
pub const MAX_VALIDATION_RESULTS: usize = 100;

/// One validation of a round and where it stands.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoundItem {
    pub subject: String,
    pub kind: ValidationKind,
    pub inputs: String,
    pub state: ValidationState,
    /// Why it is incomplete.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// A test a validator of the task found not to prove its rule: its pass in Probata's ledger is
    /// not enough until it is judged met.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub rejected: bool,
}

impl RoundItem {
    pub fn pending(item: &ValidationItem, rejected: bool) -> Self {
        Self { subject: item.subject.clone(), kind: item.kind, inputs: item.inputs.clone(), state: ValidationState::Running, reason: None, rejected }
    }

    /// Whether its validator still has to record it. The pass of a test Probata reads comes from
    /// its ledger, so a round waits for one only when it was rejected.
    pub fn owed(&self) -> bool {
        matches!(self.state, ValidationState::Running | ValidationState::Incomplete) && (self.kind != ValidationKind::Check || self.rejected)
    }

    /// Whether it keeps the round from being met.
    pub fn left(&self) -> bool {
        self.owed() || self.state == ValidationState::Unmet
    }

    /// Whether a checklist that cites `rule` as `<spec>/<scenario>` names it: a check Probata lists
    /// also says the method that proves the rule (`billing/part [unit]`).
    pub fn cites(&self, rule: &str) -> bool {
        self.kind != ValidationKind::Suite && self.subject.split_once(" [").map_or(self.subject.as_str(), |(named, _)| named) == rule
    }
}

/// What the validator recorded of one validation, at the fingerprint Alondra read.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ValidationRecord {
    pub subject: String,
    pub kind: ValidationKind,
    pub inputs: String,
    pub verdict: ValidationVerdict,
    pub round: u32,
    /// The execution of the validator that recorded it.
    pub generation: u64,
    /// A judge's reasoning, or why it is incomplete.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning: Option<String>,
    /// For a test that checks its scenario: the nearest wrong behaviour it would still accept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nearest_wrong: Option<String>,
    /// The end of what a run printed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
    /// Attachment ids of the captures or videos a judgment looked at.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub evidence: Vec<String>,
    pub revision: Revision,
}

/// Where a round of validation stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RoundState {
    /// The implementer said its work is ready: a validator takes the task over.
    Requested,
    /// A validator works on it.
    Validating,
    /// Its validator ended before it finished: the next validator carries on with what is left.
    Interrupted,
    /// The validator sent the work back with its findings.
    Failed,
    /// The validator delivered it.
    Delivered,
    /// Every validation of it is met, and its validator handed the work back because something
    /// outside the specs keeps it from being delivered, said in its findings.
    Blocked,
    /// The user's edit of the specs was applied while it was open: it ends without a verdict.
    Stopped,
}

impl RoundState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Requested => "requested",
            Self::Validating => "validating",
            Self::Interrupted => "interrupted",
            Self::Failed => "failed",
            Self::Delivered => "delivered",
            Self::Blocked => "blocked",
            Self::Stopped => "stopped",
        }
    }

    pub fn open(self) -> bool {
        matches!(self, Self::Requested | Self::Validating | Self::Interrupted)
    }
}

/// One round: the commit the implementer said is ready, what the engine listed for it, and what
/// the validator made of each.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ValidationRound {
    pub number: u32,
    /// The commit it validates: the implementer's, or one the PR received after the delivery.
    pub head: String,
    /// The commit the implementer handed over; between it and the delivered commit only the ledger
    /// may change, whoever made the commits in between.
    pub implemented: String,
    /// The pull request it validates, whose worktree Alondra reads it in. Rounds stored by an
    /// earlier version, and those opened before the commit had one, name none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pr: Option<crate::PrId>,
    pub items: Vec<RoundItem>,
    /// What the implementer says it decided without asking, for the delivery of this round.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub own_decisions: Option<Vec<crate::OwnDecision>>,
    /// Files the branch changed outside the components of the task's specs.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scope: Vec<String>,
    pub state: RoundState,
    /// The execution of the validator working on it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub generation: Option<u64>,
    /// Why the validator sent the work back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub findings: Option<String>,
    /// A validator already ended before finishing it once: the next end is the stuck task's path.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub retried: bool,
    /// The second validator could not run it either, and the work went back to an implementer
    /// instead of to the user: the task does that once.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub returned: bool,
}

impl ValidationRound {
    pub fn item_mut(&mut self, subject: &str, kind: ValidationKind) -> Option<&mut RoundItem> {
        self.items.iter_mut().find(|item| item.subject == subject && item.kind == kind)
    }

    /// Every validation the round owes and its validator has not recorded.
    pub fn owed(&self) -> impl Iterator<Item = &RoundItem> {
        self.items.iter().filter(|item| item.owed())
    }
}

/// One test that declares a scenario, as the delivery shows it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeclaringTest {
    pub path: String,
    pub line: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The suites whose `tests` hold it, `<component>/<suite>`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub suites: Vec<String>,
}

/// One scenario as the delivery shows it: its text, the engine's state of each validation and the
/// tests that declare it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeliveredScenario {
    /// `<spec>/<scenario>`.
    pub id: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<String>,
    /// The engine's state of each of its validations on the delivered commit: `passes`,
    /// `adequate`, `judged`, each as the engine words it (`valid`, `stale`, `uncovered`…).
    pub states: Vec<(String, String)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tests: Vec<DeclaringTest>,
    /// How it is judged when it is a judgment: `judged`, `capture` or `video`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub judged: Option<String>,
    /// What the validator said of each of its judgments on the delivered commit.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub verdicts: Vec<DeliveredVerdict>,
}

/// A judgment the validator recorded, as the delivery shows it: always labelled a judgment.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeliveredVerdict {
    pub kind: ValidationKind,
    pub verdict: ValidationVerdict,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nearest_wrong: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub evidence: Vec<String>,
    /// The evidence as Alondra read it from the delivered commit. A delivery recorded before
    /// Alondra kept it has none, and its evidence is not available.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub captures: Vec<DeliveredCapture>,
}

/// One file of a judgment's evidence on the delivered commit.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeliveredCapture {
    pub path: String,
    /// The copy Alondra keeps; none when the commit holds no PNG or JPEG there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<crate::StoredImage>,
}

/// A suite of a component and how it ran on the delivered commit.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeliveredSuite {
    /// `<component>/<suite>`.
    pub id: String,
    /// The engine's state of it on the delivered commit.
    pub state: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verdict: Option<ValidationVerdict>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
}

/// One spec the delivered work touches.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeliveredSpec {
    pub id: String,
    pub path: String,
    pub title: String,
    pub scenarios: Vec<DeliveredScenario>,
    /// The feature file on the delivered commit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// The feature file where the branch leaves its base; none for a new spec.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
    /// The diagrams and mockups it cites, on the delivered commit and on its base.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub parts: std::collections::BTreeMap<String, crate::SpecContent>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub base_parts: std::collections::BTreeMap<String, crate::SpecContent>,
    /// The title of each decision it cites, by identifier.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub decisions: std::collections::BTreeMap<String, String>,
}

/// One section of reference prose the branch changed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeliveredSection {
    pub id: String,
    pub path: String,
    pub text: String,
}

/// What a validator's delivery showed of its specs, read by Alondra from the delivered commit when
/// the delivery passed the gate. A card shows it as it was then.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeliveredValidation {
    pub delivery: InteractionId,
    pub head: String,
    pub specs: Vec<DeliveredSpec>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub suites: Vec<DeliveredSuite>,
    /// Files the branch changed outside the components of the task's specs: only what a delivery
    /// recorded before every changed file had to be covered holds.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub outside: Vec<String>,
    /// How many files the branch changed that the project's specs ignore.
    #[serde(default, skip_serializing_if = "is_zero_count")]
    pub ignored: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sections: Vec<DeliveredSection>,
    /// What Probata read of the delivered commit, with the state of each scenario.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub probata: Option<Box<crate::ProbataMap>>,
}

/// Everything a task knows of its validation.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskValidation {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rounds: Vec<ValidationRound>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub records: Vec<ValidationRecord>,
    /// Rounds the validator sent back since the user last decided how the task goes on.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub failed: u8,
    /// The card that asks the user how the task goes on after the last round failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exhausted: Option<InteractionId>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub delivered: Vec<DeliveredValidation>,
    /// What Alondra read of the commits the task delivers or is about to deliver.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub readings: Vec<crate::delivery_validation::CommitReading>,
    /// The deliveries the user chose to review as they are, without their validation.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub waived: Vec<InteractionId>,
    /// The cards that asked the user to judge a rule, and what each answer was worth.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub judgment_cards: Vec<crate::person_judgment::AskedJudgment>,
}

fn is_zero_count(count: &u32) -> bool {
    *count == 0
}

fn is_zero(value: &u8) -> bool {
    *value == 0
}

impl TaskValidation {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    pub fn current(&self) -> Option<&ValidationRound> {
        self.rounds.last()
    }

    pub fn current_mut(&mut self) -> Option<&mut ValidationRound> {
        self.rounds.last_mut()
    }

    /// The round a validator works on now, if one is open.
    pub fn open_round(&self) -> Option<&ValidationRound> {
        self.current().filter(|round| round.state.open())
    }

    /// What the validator recorded for exactly this subject, kind and fingerprint.
    pub fn record(&self, subject: &str, kind: ValidationKind, inputs: &str) -> Option<&ValidationRecord> {
        self.records.iter().rev().find(|record| record.subject == subject && record.kind == kind && record.inputs == inputs)
    }

    /// The tests Probata reads that a validator rejected and none has judged met since, at any
    /// fingerprint.
    pub fn rejected_tests(&self) -> Vec<&str> {
        let mut seen = std::collections::BTreeSet::new();
        self.records.iter().rev()
            .filter(|record| record.kind == ValidationKind::Check && record.verdict != ValidationVerdict::Incomplete && seen.insert(record.subject.as_str()))
            .filter(|record| record.verdict == ValidationVerdict::Unmet)
            .map(|record| record.subject.as_str()).collect()
    }

    pub fn rejects(&self, subject: &str) -> bool {
        self.rejected_tests().contains(&subject)
    }

    /// `items` as a new round of the task lists them.
    pub fn listed(&self, items: &[ValidationItem]) -> Vec<RoundItem> {
        let rejected = self.rejected_tests();
        items.iter().map(|item| RoundItem::pending(item, item.kind == ValidationKind::Check && rejected.contains(&item.subject.as_str()))).collect()
    }

    pub fn delivered(&self, delivery: &InteractionId) -> Option<&DeliveredValidation> {
        self.delivered.iter().find(|delivered| delivered.delivery == *delivery)
    }

    /// What the implementer of `pr` last said it decided without asking. A round handed over
    /// before its commit reached the pull request names none, and speaks of it too.
    pub fn said_of(&self, pr: Option<&crate::PrId>) -> Option<Vec<crate::OwnDecision>> {
        self.rounds.iter().rev().find(|round| round.pr.is_none() || round.pr.as_ref() == pr)?.own_decisions.clone()
    }

    pub fn push_round(&mut self, round: ValidationRound) {
        self.rounds.push(round);
        let over = self.rounds.len().saturating_sub(MAX_KEPT_ROUNDS);
        self.rounds.drain(..over);
    }

    pub fn push_record(&mut self, record: ValidationRecord) {
        self.records.retain(|old| !(old.subject == record.subject && old.kind == record.kind && old.inputs == record.inputs));
        self.records.push(record);
        if self.records.len() > MAX_SUPERSEDED_RECORDS {
            self.drop_superseded_records();
        }
    }

    fn drop_superseded_records(&mut self) {
        let mut latest = std::collections::HashSet::new();
        let superseded: Vec<bool> = self.records.iter().rev().map(|record| !latest.insert((record.subject.as_str(), record.kind))).collect();
        let mut over = superseded.iter().filter(|superseded| **superseded).count().saturating_sub(MAX_SUPERSEDED_RECORDS);
        let mut superseded = superseded.into_iter().rev();
        self.records.retain(|_| {
            let goes = superseded.next().unwrap_or_default() && over > 0;
            over -= usize::from(goes);
            !goes
        });
    }

    pub fn push_delivered(&mut self, delivered: DeliveredValidation) {
        self.delivered.retain(|old| old.delivery != delivered.delivery);
        self.delivered.push(delivered);
        let over = self.delivered.len().saturating_sub(MAX_DELIVERED);
        self.delivered.drain(..over);
    }

    /// What the metrics report counts of each round: a scenario is checked by its tests and by a
    /// judgment, and only a round its validator failed was sent back.
    pub fn round_facts(&self) -> Vec<alondra_core::metrics::fold::RoundFacts> {
        self.rounds.iter().map(|round| {
            let unmet = round.items.iter().filter(|item| item.state == ValidationState::Unmet);
            alondra_core::metrics::fold::RoundFacts {
                sent_back: round.state == RoundState::Failed,
                failing_suite: unmet.clone().any(|item| item.kind.run()),
                unmet_scenarios: unmet.filter(|item| item.kind.scenario())
                    .map(|item| item.subject.clone()).collect(),
            }
        }).collect()
    }

    /// The validator ended before it finished its round: what it owed is incomplete, what it
    /// recorded stays.
    pub fn interrupted(&mut self, reason: &str) -> bool {
        let Some(round) = self.current_mut().filter(|round| round.state == RoundState::Validating) else { return false };
        round.state = RoundState::Interrupted;
        for item in round.items.iter_mut().filter(|item| item.state == ValidationState::Running) {
            item.state = ValidationState::Incomplete;
            item.reason = Some(reason.to_owned());
        }
        true
    }
}

/// A scenario a validator found unmet in the last round of a task, which failed, and in an earlier
/// failed round: trying a third way blind wastes another round.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepeatedFailure {
    /// `<spec>/<scenario>`.
    pub subject: String,
    /// The failed rounds where it was unmet, oldest first.
    pub rounds: Vec<u32>,
}

impl RepeatedFailure {
    /// Its rounds as a reader says them: "1 and 2", "1, 2 and 3".
    pub fn rounds_text(&self) -> String {
        let numbers: Vec<String> = self.rounds.iter().map(u32::to_string).collect();
        match numbers.split_last() {
            Some((last, rest)) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
            _ => numbers.join(""),
        }
    }
}

fn unmet_scenario(round: &ValidationRound, subject: &str) -> bool {
    round.items.iter().any(|item| item.subject == subject && item.kind.scenario() && item.state == ValidationState::Unmet)
}

/// The scenarios unmet in the last round of `validation`, when it failed, that an earlier failed
/// round also found unmet.
fn repeated(validation: &TaskValidation) -> Vec<RepeatedFailure> {
    let Some(last) = validation.current().filter(|round| round.state == RoundState::Failed) else { return vec![] };
    let mut found: Vec<RepeatedFailure> = vec![];
    for item in last.items.iter().filter(|item| unmet_scenario(last, &item.subject)) {
        if found.iter().any(|seen| seen.subject == item.subject) {
            continue;
        }
        let rounds: Vec<u32> = validation.rounds.iter().filter(|round| round.state == RoundState::Failed && unmet_scenario(round, &item.subject)).map(|round| round.number).collect();
        if rounds.len() >= 2 {
            found.push(RepeatedFailure { subject: item.subject.clone(), rounds });
        }
    }
    found
}

impl crate::DomainState {
    /// The scenarios that hold the next round of `task_id` back: unmet in two failed rounds, the
    /// later one its last, while since that round ended its agent neither asked for a change of
    /// specs the user decided (approved or not) nor asked the user a question the user answered.
    /// It reads only what every round keeps, so rounds saved by an earlier build count the same.
    pub fn repeated_failures(&self, task_id: &crate::TaskId) -> Vec<RepeatedFailure> {
        let Some(task) = self.tasks.get(task_id) else { return vec![] };
        let found = repeated(&task.validation);
        if found.is_empty() {
            return found;
        }
        let last = task.validation.current().expect("a repeated failure has a last round").number;
        let ended = task.validation.records.iter().filter(|record| record.round == last).map(|record| record.revision).max().unwrap_or_default();
        let after = |card: &crate::InteractionId| self.interactions.get(card).is_some_and(|card| card.order > ended);
        let decided_change = task.specs.amendments.iter()
            .any(|amendment| matches!(amendment.state, crate::AmendmentState::Approved | crate::AmendmentState::Rejected) && amendment.card.as_ref().is_some_and(after));
        let answered = self.interactions.values().any(|card| {
            card.scope == crate::Scope::Task { task_id: task_id.clone() }
                && matches!(card.author, crate::Author::Agent { .. })
                && card.recipient == crate::Recipient::User
                && matches!(card.payload, crate::InteractionPayload::Question { answer: Some(_), .. })
                && card.order > ended
        });
        if decided_change || answered { vec![] } else { found }
    }
}

/// The end of `text`, at most `limit` characters.
pub fn tail(text: &str, limit: usize) -> String {
    let count = text.chars().count();
    if count <= limit {
        return text.to_owned();
    }
    text.chars().skip(count - limit).collect()
}

impl crate::DomainState {
    /// A new execution of the task started: a validator takes the round that waits for one, and
    /// what an earlier validator could not finish is owed again.
    pub fn validation_admitted(&mut self, task_id: &crate::TaskId, generation: u64) {
        let Some(task) = self.tasks.get_mut(task_id) else { return };
        if task.stages.role() != Some(crate::ExecutionRole::Validator) {
            return;
        }
        let awaited = |round: &&mut ValidationRound| matches!(round.state, RoundState::Requested | RoundState::Interrupted)
            || (round.state == RoundState::Validating && round.generation.is_none());
        let Some(round) = task.validation.current_mut().filter(awaited) else { return };
        round.state = RoundState::Validating;
        round.generation = Some(generation);
        for item in round.items.iter_mut().filter(|item| item.state == ValidationState::Incomplete) {
            item.state = ValidationState::Running;
            item.reason = None;
        }
    }

    /// The validator's host came back: it carries on with what it still owes.
    pub fn validator_retaken(&mut self, task_id: &crate::TaskId, generation: u64) {
        self.validation_admitted(task_id, generation);
    }

    /// The validator's host was lost: what it recorded stays, what it owed is incomplete, and the
    /// task follows the path of any lost host.
    pub fn validator_lost(&mut self, task_id: &crate::TaskId) {
        let Some(task) = self.tasks.get_mut(task_id) else { return };
        if task.stages.role() == Some(crate::ExecutionRole::Validator) {
            task.validation.interrupted("validator_lost");
        }
    }
}
