// implements: spec-proposals
//! The specs of a task: what its author proposes with the plan, the exact set the user approves
//! with it, and every later change, which waits for the user too. Alondra reads them with the spec
//! engine over the files of the task's worktree, and compares what the branch holds with what the
//! user approved by the content of each file, never by what an agent says.
use crate::probata_map::KeptMap;
use crate::{InteractionId, Revision};
pub use alondra_spec_engine as engine;
pub use alondra_spec_engine::Files;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

/// The most files one proposal, amendment or decision changes.
pub const MAX_SPEC_FILES: usize = 256;
/// The most bytes the texts of one change add up to.
pub const MAX_SPEC_TEXT_BYTES: usize = 2 * 1024 * 1024;
/// The most bytes of one file, the engine's own limit for a feature file or a decision.
pub const MAX_SPEC_FILE_BYTES: usize = 262_144;
/// The longest reason an implementer gives for a change of spec.
pub const MAX_SPEC_REASON: usize = 4000;
/// The most files one edit of the user changes.
pub const MAX_EDIT_FILES: usize = 64;
/// The most bytes of one file the user edits.
pub const MAX_EDITED_FILE_BYTES: usize = 131_072;
/// The project's settings file, at the root of its repository.
pub const SETTINGS_PATH: &str = "alondra.toml";

/// Files a change writes, by path relative to the repository: what each holds, or `None` to remove
/// it.
pub type SpecFiles = BTreeMap<String, Option<SpecContent>>;

pub use crate::spec_parts::{citations, content_of, decision_titles, mockup_name, KeptImages, NoImages, SpecContent, StoredImage, MAX_MOCKUP_BYTES};

/// How much design a change of behaviour gets: no new specs, a light round, or the full one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpecLevel {
    None,
    #[default]
    Light,
    Full,
}

impl SpecLevel {
    pub const ALL: [SpecLevel; 3] = [Self::None, Self::Light, Self::Full];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Light => "light",
            Self::Full => "full",
        }
    }

    pub fn parse(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|level| level.as_str() == word)
    }
}

/// What the project's settings say of its specs, as the task's worktree holds them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpecMode {
    /// No settings file, or specs not enabled: nothing about specs applies.
    #[default]
    Off,
    /// Specs are committed in the repository.
    Committed,
    /// Specs live in Alondra while the task lasts and are never committed.
    Uncommitted,
    /// The settings cannot be read: never taken as off.
    Unreadable,
}

impl SpecMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Committed => "committed",
            Self::Uncommitted => "uncommitted",
            Self::Unreadable => "unreadable",
        }
    }
}

/// One thing the engine could not read, with the file and line it is about (0 for a whole file).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpecProblem {
    pub path: String,
    #[serde(default)]
    pub line: usize,
    pub code: String,
    pub message: String,
}

impl SpecProblem {
    pub fn new(code: &str, path: &str, line: usize, message: impl Into<String>) -> Self {
        Self { path: path.into(), line, code: code.into(), message: message.into() }
    }

    fn from_engine(problem: &engine::Problem) -> Self {
        Self::new(problem.code.as_str(), &problem.path, problem.line, problem.message.clone())
    }

    /// `path:line: message`, or `path: message` for a whole file.
    pub fn located(&self) -> String {
        match self.line {
            0 => format!("{}: {}", self.path, self.message),
            line => format!("{}:{line}: {}", self.path, self.message),
        }
    }
}

/// Where the project keeps its specs, decisions and reference prose.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpecDirs {
    pub specs: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decisions: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference: Option<String>,
    /// Probata reads the specs: each file is shown as its text, and no ledger lives among them.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub probata: bool,
}

impl Default for SpecDirs {
    fn default() -> Self {
        Self { specs: "specs".into(), decisions: None, reference: None, probata: false }
    }
}

impl SpecDirs {
    fn of(settings: &engine::Settings) -> Self {
        Self {
            specs: settings.specs.dir.clone(),
            decisions: settings.decisions.enabled.then(|| settings.decisions.dir.clone()),
            reference: settings.reference.enabled.then(|| settings.reference.dir.clone()),
            probata: settings.specs.engine == engine::Engine::Probata,
        }
    }

    fn ledger(&self, path: &str) -> bool {
        !self.probata && path.starts_with(&format!("{}/ledger/", self.specs))
    }

    /// What `path` is to the specs of the project; `None` for a file that is not one of them.
    pub fn kind(&self, path: &str) -> Option<SpecFileKind> {
        if path == SETTINGS_PATH {
            return Some(SpecFileKind::Settings);
        }
        if self.ledger(path) {
            return None;
        }
        if let Some(inside) = path.strip_prefix(&format!("{}/", self.specs)) {
            return Some(if self.probata {
                SpecFileKind::Other
            } else if inside.ends_with(".feature") {
                SpecFileKind::Spec
            } else if inside.ends_with("/boundary.toml") {
                SpecFileKind::Boundary
            } else {
                SpecFileKind::Other
            });
        }
        let under = |dir: &Option<String>| dir.as_ref().is_some_and(|dir| path.starts_with(&format!("{dir}/")) && path.ends_with(".md"));
        if under(&self.decisions) {
            return Some(SpecFileKind::Decision);
        }
        if under(&self.reference) {
            return Some(SpecFileKind::Reference);
        }
        None
    }

    /// Whether the user may edit `path`: a file Probata reads as specs.
    pub fn editable(&self, path: &str) -> bool {
        path_problem(path).is_none() && path.strip_prefix(&format!("{}/", self.specs)).is_some_and(|inside| {
            inside.ends_with(".feature") || inside.ends_with(".toml") || (inside.ends_with(".md") && parent(inside).rsplit('/').next() == Some("adr"))
        })
    }

    /// Whether a change to `path` needs the user's approval: every spec file but the reference
    /// prose, whose changes are reviewed with the delivery.
    pub fn guarded(&self, path: &str) -> bool {
        self.kind(path).is_some_and(|kind| kind != SpecFileKind::Reference)
    }

    /// The file a new spec of `component` with identifier `id` goes to.
    pub fn spec_path(&self, component: &str, id: &str) -> String {
        let name = id.strip_prefix(&format!("{component}.")).unwrap_or(id);
        format!("{}/{component}/{name}.feature", self.specs)
    }

    pub fn decision_path(&self, id: &str) -> Option<String> {
        self.decisions.as_ref().map(|dir| format!("{dir}/{id}.md"))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpecFileKind {
    Settings,
    Spec,
    Boundary,
    Decision,
    Reference,
    /// Another file of a component's folder, such as the snapshot of its public surface.
    Other,
}

/// What Alondra read of a set of spec changes over the task's worktree.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpecCheck {
    pub mode: SpecMode,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub problems: Vec<SpecProblem>,
    /// What each changed file holds in the worktree now: `None` when it does not exist.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub before: SpecFiles,
    #[serde(default)]
    pub dirs: SpecDirs,
    /// Every diagram and mockup the changed specs cite, as the worktree holds it with the change
    /// over it, by path from the root.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub parts: BTreeMap<String, SpecContent>,
    /// The cited parts a spec the change does not touch cites too: an edit never removes them.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub shared: BTreeSet<String>,
    /// The title of each decision the changed specs cite, by identifier.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub decisions: BTreeMap<String, String>,
    /// Each component the changed specs touch, by identifier, as the worktree holds it with the
    /// change over it.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub kept: BTreeMap<String, KeptComponent>,
    /// The components the change does not touch, with their specs.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rest: Vec<RestComponent>,
    /// What Probata reads of the change, which its card shows; only in projects it reads.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub probata: Option<KeptMap>,
    /// What Probata reads of every change the task approves once this one is, when that is
    /// compared with something else than the change is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub probata_joined: Option<KeptMap>,
}

/// The most other specs of one component a task keeps.
pub const MAX_KEPT_SPECS: usize = 50;

/// A component a task's specs touch: its boundary and what its other specs are.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeptComponent {
    /// The path of its boundary file.
    pub path: String,
    /// What its boundary file holds.
    pub boundary: String,
    /// The first specs of the component the change does not touch, by identifier.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub specs: Vec<KeptSpec>,
    /// How many more specs the component has that are not kept.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub more: usize,
}

fn is_zero(value: &usize) -> bool { *value == 0 }

/// A component a task's specs do not touch.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RestComponent {
    pub id: String,
    pub specs: Vec<KeptSpec>,
}

/// A spec of a component that the change leaves as it is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeptSpec {
    pub id: String,
    pub path: String,
    pub title: String,
    pub scenarios: usize,
}

fn kept_spec(loaded: &engine::LoadedSpec) -> KeptSpec {
    KeptSpec { id: loaded.spec.id.clone(), path: loaded.path.clone(), title: loaded.spec.title.clone(), scenarios: loaded.spec.scenarios.len() }
}

fn parent(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(dir, _)| dir)
}

fn rest_components(project: &engine::Project, kept: &BTreeMap<String, KeptComponent>) -> Vec<RestComponent> {
    let mut rest: Vec<RestComponent> = project.components().iter().filter(|component| !kept.contains_key(&component.id))
        .map(|component| {
            let mut specs: Vec<KeptSpec> = project.specs().iter().filter(|loaded| loaded.component == component.id).map(kept_spec).collect();
            specs.sort_by(|a, b| a.id.cmp(&b.id));
            RestComponent { id: component.id.clone(), specs }
        })
        .collect();
    rest.sort_by(|a, b| a.id.cmp(&b.id));
    rest
}

fn kept_components(project: &engine::Project, read: &dyn Files, changes: &SpecFiles, dirs: &SpecDirs) -> BTreeMap<String, KeptComponent> {
    let touched: BTreeSet<&str> = changes.keys()
        .filter(|path| matches!(dirs.kind(path), Some(SpecFileKind::Spec | SpecFileKind::Boundary)))
        .map(|path| parent(path)).collect();
    let mut kept = BTreeMap::new();
    for component in project.components().iter().filter(|component| touched.contains(parent(&component.path))) {
        let boundary = read.read(&component.path).map(|bytes| String::from_utf8_lossy(&bytes).into_owned()).unwrap_or_default();
        let mut others: Vec<KeptSpec> = project.specs().iter()
            .filter(|loaded| loaded.component == component.id && !changes.contains_key(&loaded.path))
            .map(kept_spec)
            .collect();
        others.sort_by(|a, b| a.id.cmp(&b.id));
        let more = others.len().saturating_sub(MAX_KEPT_SPECS);
        others.truncate(MAX_KEPT_SPECS);
        kept.insert(component.id.clone(), KeptComponent { path: component.path.clone(), boundary, specs: others, more });
    }
    kept
}

impl SpecCheck {
    pub fn unreadable(problem: SpecProblem) -> Self {
        Self { mode: SpecMode::Unreadable, problems: vec![problem], ..Self::default() }
    }

    pub fn clean(&self) -> bool {
        self.problems.is_empty() && matches!(self.mode, SpecMode::Committed | SpecMode::Uncommitted)
    }

    /// Every problem, one per line.
    pub fn summary(&self) -> String {
        self.problems.iter().map(SpecProblem::located).collect::<Vec<_>>().join("\n")
    }
}

/// One file of a proposal, as an agent sends it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpecFile {
    pub path: String,
    /// The whole new text; absent, with no `source`, to remove the file.
    #[serde(default)]
    pub text: Option<String>,
    /// For a mockup: a PNG or JPEG file of the task's worktree Alondra reads and keeps.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// The mockup Alondra keeps. Alondra fills it from `source`; what an agent sends is replaced.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mockup: Option<StoredImage>,
}

impl SpecFile {
    pub fn content(&self) -> Option<SpecContent> {
        self.mockup.clone().map(SpecContent::Mockup).or_else(|| self.text.clone().map(SpecContent::Text))
    }

    /// The file of a change as a command carries it.
    pub fn of(path: String, content: Option<SpecContent>) -> Self {
        let (text, mockup) = match content {
            Some(SpecContent::Text(text)) => (Some(text), None),
            Some(SpecContent::Mockup(image)) => (None, Some(image)),
            None => (None, None),
        };
        Self { path, text, source: None, mockup }
    }
}

/// The author's proposal for the plan, as the user edits it on the plan's card.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpecDraft {
    pub level: SpecLevel,
    pub files: SpecFiles,
    pub check: SpecCheck,
    pub revision: Revision,
    /// What the proposal means for a person, as its author wrote it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<crate::spec_summary::SpecSummary>,
    /// The user edited it on the card since the author proposed it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub edited: bool,
}

/// The specs the user approved, with the plan and every change approved since.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApprovedSpecs {
    /// The card whose approval fixed them: the plan's, or a decision's when the task had no plan.
    pub card: InteractionId,
    pub revision: Revision,
    pub level: SpecLevel,
    pub mode: SpecMode,
    pub files: SpecFiles,
    /// What each approved file held on the base branch before the proposal: the text the task's
    /// own change to it is compared against.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub before: SpecFiles,
    #[serde(default)]
    pub dirs: SpecDirs,
    /// The cited diagrams and mockups of the approved specs, as approved.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub parts: BTreeMap<String, SpecContent>,
    /// The approved files Alondra has still to write into the worktree.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub unwritten: BTreeSet<String>,
    /// The components the approved specs touch, as they were kept when approved.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub kept: BTreeMap<String, KeptComponent>,
    /// The components the approved specs do not touch, as they were when last proposed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rest: Vec<RestComponent>,
    /// What Probata read of the approved specs when they were approved.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub probata: Option<KeptMap>,
    /// The rules of earlier readings: a later one reads only the components its change touches.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub named: BTreeSet<String>,
}

impl ApprovedSpecs {
    /// Whether Probata read the rule `name` in the specs the user approved for the task.
    pub fn names_rule(&self, name: &str) -> bool {
        self.named.contains(name) || self.probata.iter().any(|map| map.read().rule_names().any(|(rule, removed)| rule == name && !removed))
    }

    /// The files Alondra still writes: the committed ones not yet in the worktree.
    pub fn due(&self) -> SpecFiles {
        if self.mode != SpecMode::Committed {
            return SpecFiles::new();
        }
        self.unwritten.iter().filter_map(|path| self.files.get(path).map(|text| (path.clone(), text.clone()))).collect()
    }

    /// The changes the branch may hold for the user's approval to stand: every approved file in a
    /// committed project, and only the settings in one whose specs live in Alondra.
    pub fn allowed(&self) -> SpecFiles {
        self.files.iter().filter(|(path, _)| self.mode == SpecMode::Committed || *path == SETTINGS_PATH)
            .map(|(path, text)| (path.clone(), text.clone())).collect()
    }

    /// What of `allowed` to read over `head`: each approved change over the text `head` holds. A
    /// file `head` holds with its change is left out, and so is one a commit of `merged`, the pull
    /// requests of the task already merged, held with it: what `head` holds then came after it. A
    /// `head` that still holds the text from before the change gets it either way. A change that
    /// clashes with the lines of `head` is read whole, as it was approved.
    pub fn over(&self, head: &dyn Files, merged: &[Box<dyn Files + Send + Sync>], images: &dyn KeptImages) -> SpecFiles {
        self.allowed().into_iter().filter_map(|(path, approved)| {
            let before = self.before.get(&path);
            let held = content_of(head, &path, images);
            let already = |held: &Option<SpecContent>| holds_change(&approved, before, held);
            if already(&held) || (before != Some(&held) && merged.iter().any(|commit| already(&content_of(&**commit, &path, images)))) {
                return None;
            }
            let read = before.and_then(|before| changed_over(before, &approved, &held)).unwrap_or(approved);
            Some((path, read))
        }).collect()
    }

    /// `base` is what the base branch held of each file when the change was read: what each file
    /// held before this approval, and what the delivery is compared against from now on.
    pub fn merge(&mut self, files: &SpecFiles, check: &SpecCheck, base: &SpecFiles) {
        self.parts.extend(check.parts.iter().map(|(path, part)| (path.clone(), part.clone())));
        self.kept.extend(check.kept.iter().map(|(id, kept)| (id.clone(), kept.clone())));
        if let Some(read) = check.probata_joined.as_ref().or(check.probata.as_ref()) {
            if let Some(replaced) = self.probata.replace(read.clone()) {
                self.named.extend(replaced.read().rule_names().filter(|(_, removed)| !removed).map(|(rule, _)| rule.to_owned()));
            }
            for (rule, _) in read.read().rule_names().filter(|(_, removed)| *removed) {
                self.named.remove(rule);
            }
        }
        for (path, text) in files {
            self.before.insert(path.clone(), base.get(path).cloned().flatten());
            self.files.insert(path.clone(), text.clone());
            self.unwritten.insert(path.clone());
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AmendmentState {
    /// The implementer asked for it; the author has still to draft it.
    Requested,
    /// The author drafted it; the user decides on its card.
    Proposed,
    Approved,
    Rejected,
}

/// A change to the approved specs while the task is implemented.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpecAmendment {
    pub id: String,
    /// Why the implementer asked for it, in its words.
    pub reason: String,
    pub state: AmendmentState,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub files: SpecFiles,
    /// What each file it changes held before: the approved content, else the base branch's.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub before: SpecFiles,
    /// What Alondra read of the change: its parts and directories.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub check: Option<Box<SpecCheck>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card: Option<InteractionId>,
    /// What the user wrote when deciding, word for word.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub words: Option<String>,
    /// What the change means for a person, as its author wrote it; changes stored before
    /// summaries existed have none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<crate::spec_summary::SpecSummary>,
    /// The user made this change by editing the specs: there is no card to decide it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by_user: Option<UserChange>,
}

/// What an edit of the user that was applied to approved specs changed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserChange {
    pub user_id: String,
    /// The scenarios changed, renamed and added, in English, for the agent of the task.
    pub changes: String,
}

impl UserChange {
    /// What the agent of the task is told of it.
    pub fn told(&self) -> String {
        format!("The user edited the specs. {} The code, its tests and their marks must follow.", self.changes)
    }
}

/// The user's edit of a task's specs that is not applied yet.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserSpecEdit {
    /// Changes with every save, so two clients never write over each other.
    pub version: Revision,
    pub files: BTreeMap<String, EditedFile>,
    pub user_id: String,
    /// When it was last saved, in milliseconds since the Unix epoch.
    pub saved_at: u64,
    /// What Alondra read of the task's specs with the edit over them when it was last saved, which
    /// its preview draws.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub check: Option<Box<SpecCheck>>,
}

impl UserSpecEdit {
    /// The edit as a change of files.
    pub fn changes(&self) -> SpecFiles {
        self.files.iter().map(|(path, file)| (path.clone(), (!file.removed).then(|| SpecContent::Text(file.text.clone())))).collect()
    }
}

/// One file of the user's edit.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EditedFile {
    /// The whole new text.
    pub text: String,
    /// The fingerprint of the text the user started from.
    pub from: String,
    /// The edit takes the file out; `text` is then empty.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub removed: bool,
}

/// One file as a client saves it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SavedSpecFile {
    pub path: String,
    pub text: String,
    /// The fingerprint of the text the user started from; the one the edit already holds, or else
    /// that of the task's specs, when the client does not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub removed: bool,
}

/// Why the user's edit cannot be applied while the task is where it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SpecEditBlock {
    /// A change of the specs the agent proposed waits on this card.
    ProposedChange(Option<crate::InteractionId>),
    DraftingChange,
    PlanChanging,
    Merging,
}

impl crate::DomainState {
    pub fn spec_edit_block(&self, task_id: &crate::TaskId) -> Option<SpecEditBlock> {
        let specs = &self.tasks.get(task_id)?.specs;
        let proposed = specs.amendments.iter().filter(|a| a.state == AmendmentState::Proposed)
            .find(|a| a.card.as_ref().and_then(|card| self.interactions.get(card)).is_some_and(|card| self.open(card)));
        if let Some(amendment) = proposed {
            return Some(SpecEditBlock::ProposedChange(amendment.card.clone()));
        }
        if specs.requested().is_some() {
            return Some(SpecEditBlock::DraftingChange);
        }
        if specs.approved.is_none() && specs.draft.is_some() && self.open_plan_card(task_id).is_none() {
            return Some(SpecEditBlock::PlanChanging);
        }
        let merging = self.merge_authorizations.values().any(|a| {
            a.task_id == *task_id
                && matches!(a.attempt, crate::MergeAttemptState::Claimed | crate::MergeAttemptState::Uncertain)
                && self.pull_requests.get(&a.pr_id).is_some_and(|pr| pr.state == crate::PrState::Open && pr.head == a.head)
        });
        merging.then_some(SpecEditBlock::Merging)
    }
}

/// What Alondra reads for a command on the user's edit; whatever the sender puts there is replaced.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EditReading {
    /// What the task's specs hold of each file of the command now, `None` for one they do not have.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub held: BTreeMap<String, Option<String>>,
    /// To apply: what Alondra reads of the task's specs with the edit over them.
    #[serde(default)]
    pub check: SpecCheck,
}

/// The scenarios a change of specs changed, renamed, added and removed, as Probata marks them
/// in `check`; the files it writes when Probata marks none.
pub fn edit_changes(check: &SpecCheck, files: &SpecFiles) -> String {
    let map = check.probata.as_ref().map(KeptMap::read);
    let mut rules: Vec<&serde_json::Value> = map.iter().flat_map(|map| map.rules())
        .filter(|rule| rule["change"].as_str().is_some_and(|change| change != "unchanged"))
        .collect();
    if rules.iter().any(|rule| !rule["parent"].is_null()) {
        rules.retain(|rule| !rule["parent"].is_null());
    }
    let text = |value: &serde_json::Value| value.as_str().unwrap_or_default().to_owned();
    let named = |rule: &serde_json::Value| format!("«{}» ({})", text(&rule["title"]), text(&rule["ref"]));
    let renamed = |rule: &serde_json::Value| {
        let was = &rule["was"];
        let title = was["title"].as_str().unwrap_or_else(|| rule["title"].as_str().unwrap_or_default());
        format!("«{title}» ({}) is now {}", text(&was["ref"]), named(rule))
    };
    let mut said = vec![];
    for (label, marks) in [("Changed", &["changed"][..]), ("Renamed", &["renamed", "moved"]), ("Added", &["new"]), ("Removed", &["removed"])] {
        let found: Vec<String> = rules.iter().filter(|rule| marks.contains(&rule["change"].as_str().unwrap_or_default()))
            .map(|rule| if label == "Renamed" { renamed(rule) } else { named(rule) }).collect();
        if !found.is_empty() {
            said.push(format!("{label}: {}.", found.join(", ")));
        }
    }
    if said.is_empty() {
        return format!("Changed files: {}.", files.keys().cloned().collect::<Vec<_>>().join(", "));
    }
    said.join(" ")
}

/// A lasting decision proposed on a card of its own, waiting for the user.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProposedDecision {
    pub id: String,
    pub title: String,
    pub card: InteractionId,
    /// The decision's file and the ones of the decisions it supersedes, as written once accepted.
    pub files: SpecFiles,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub before: SpecFiles,
    #[serde(default)]
    pub dirs: SpecDirs,
    pub mode: SpecMode,
    /// What Probata reads of the decision, which its card draws; only in projects it reads.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub probata: Option<KeptMap>,
    /// What the decision means for a person, as its author wrote it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<crate::spec_summary::SpecSummary>,
    /// The same read with the specs the user had approved, which the task keeps once the decision
    /// is accepted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub probata_joined: Option<KeptMap>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DecisionVerdict {
    Accepted,
    Rejected,
}

/// The user's answer on a lasting decision, kept in Alondra with their words.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DecisionAnswer {
    pub id: String,
    pub verdict: DecisionVerdict,
    pub card: InteractionId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub words: Option<String>,
    pub revision: Revision,
    /// What Probata read of the decision when it was proposed, to draw it once the worktree is gone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub probata: Option<crate::KeptMap>,
}

/// The most amendments and decision answers a task keeps; the oldest settled go first.
pub const MAX_SPEC_HISTORY: usize = 64;

/// What a task knows of its specs. A task in a project without specs has none of it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskSpecs {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub draft: Option<SpecDraft>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approved: Option<ApprovedSpecs>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub amendments: Vec<SpecAmendment>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub proposed_decisions: Vec<ProposedDecision>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub decisions: Vec<DecisionAnswer>,
    /// Why the settings of the task's worktree cannot be read, when Alondra last found they could
    /// not: nothing about the task's specs is approved or delivered until they can.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings: Option<SpecProblem>,
    /// What the user asked the agent to change on its plan or delivery, waiting to be sent.
    #[serde(default, skip_serializing_if = "crate::requested_changes::RequestedChanges::is_empty")]
    pub requested: crate::requested_changes::RequestedChanges,
    /// The user's edit of the specs that is not applied yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edit: Option<UserSpecEdit>,
    /// Why the last try to write the approved files into the worktree failed, until one works.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub write_failure: Option<String>,
}

impl TaskSpecs {
    /// Alondra owes the worktree approved files and nothing says it cannot write them.
    pub fn being_written(&self) -> bool {
        self.write_failure.is_none() && !self.due().is_empty()
    }

    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// The summary of the specs proposed with a plan: how that plan opens.
    pub fn opening(&self) -> Option<&crate::spec_summary::SpecSummary> {
        self.draft.as_ref().filter(|draft| !draft.files.is_empty())?.summary.as_ref()
    }

    pub fn amendment(&self, id: &str) -> Option<&SpecAmendment> {
        self.amendments.iter().find(|amendment| amendment.id == id)
    }

    /// The amendment the implementer asked for that the author has not drafted yet.
    pub fn requested(&self) -> Option<&SpecAmendment> {
        self.amendments.iter().find(|amendment| amendment.state == AmendmentState::Requested)
    }

    /// Where the task keeps its specs, as its waiting proposal or else its approved specs say.
    pub fn dirs(&self) -> Option<&SpecDirs> {
        self.draft.as_ref().map(|draft| &draft.check.dirs).filter(|dirs| dirs.probata)
            .or_else(|| self.approved.as_ref().map(|approved| &approved.dirs))
            .or_else(|| self.draft.as_ref().map(|draft| &draft.check.dirs))
    }

    /// The approved files Alondra has still to write into the worktree.
    pub fn due(&self) -> SpecFiles {
        self.approved.as_ref().map(ApprovedSpecs::due).unwrap_or_default()
    }

    pub fn approve(&mut self, card: &InteractionId, revision: Revision, level: SpecLevel, files: &SpecFiles, check: &SpecCheck) {
        let approved = self.approved.get_or_insert_with(|| ApprovedSpecs {
            card: card.clone(), revision, level, mode: check.mode, files: SpecFiles::new(), before: BTreeMap::new(), dirs: check.dirs.clone(), parts: BTreeMap::new(), unwritten: BTreeSet::new(), kept: BTreeMap::new(), rest: vec![], probata: None, named: BTreeSet::new(),
        });
        if !check.rest.is_empty() {
            approved.rest = check.rest.clone();
        }
        approved.merge(files, check, &check.before);
        self.write_failure = None;
    }

    pub fn answered(&mut self, answer: DecisionAnswer) {
        self.decisions.retain(|known| known.id != answer.id || known.card != answer.card);
        self.decisions.push(answer);
        let over = self.decisions.len().saturating_sub(MAX_SPEC_HISTORY);
        self.decisions.drain(..over);
    }

    pub fn amended(&mut self, amendment: SpecAmendment) {
        self.amendments.push(amendment);
        while self.amendments.len() > MAX_SPEC_HISTORY {
            let Some(settled) = self.amendments.iter().position(|a| matches!(a.state, AmendmentState::Approved | AmendmentState::Rejected)) else { break };
            self.amendments.remove(settled);
        }
    }

    /// Records that Alondra wrote `written` (path and fingerprint of what it wrote): a path leaves
    /// the files to write only when what was written is still what is approved for it.
    pub fn written(&mut self, written: &BTreeMap<String, String>) -> Vec<String> {
        let Some(approved) = self.approved.as_mut() else { return vec![] };
        let done: Vec<String> = approved.unwritten.iter()
            .filter(|path| written.get(*path).is_some_and(|print| approved.files.get(*path).is_some_and(|content| *print == fingerprint(content.as_ref()))))
            .cloned().collect();
        for path in &done {
            approved.unwritten.remove(path);
        }
        if approved.due().is_empty() {
            self.write_failure = None;
        }
        done
    }
}

/// The fingerprint of what a file holds; the same for any absent file.
pub fn fingerprint(content: Option<&SpecContent>) -> String {
    match content {
        Some(SpecContent::Text(text)) => fingerprint_of(Some(text.as_bytes())),
        Some(SpecContent::Mockup(image)) => image.fingerprint.clone(),
        None => fingerprint_of(None),
    }
}

/// `sha256:` and the hexadecimal SHA-256 of a file's bytes; the same for any absent file.
pub fn fingerprint_of(bytes: Option<&[u8]>) -> String {
    match bytes {
        Some(bytes) => format!("sha256:{:x}", Sha256::digest(bytes)),
        None => "absent".into(),
    }
}

/// Why `path` cannot name a file of the repository, if it cannot: it must be relative, with `/`
/// between plain segments.
pub fn path_problem(path: &str) -> Option<&'static str> {
    if path.is_empty() {
        Some("the path is empty")
    } else if path.starts_with('/') || path.contains('\\') || path.contains(':') {
        Some("the path must be relative to the repository, with / between folders")
    } else if path.split('/').any(|segment| segment.is_empty() || segment == "." || segment == "..") {
        Some("the path must stay inside the repository: no empty, . or .. folders")
    } else if path.chars().any(char::is_control) {
        Some("the path holds a control character")
    } else {
        None
    }
}

fn text_total<'a>(texts: impl Iterator<Item = &'a str>) -> Result<(), String> {
    if texts.map(str::len).sum::<usize>() > MAX_SPEC_TEXT_BYTES {
        return Err(format!("The texts of a proposal add up to at most {MAX_SPEC_TEXT_BYTES} bytes"));
    }
    Ok(())
}

/// The files of a proposal, checked for what the domain can tell without the worktree: how many,
/// how large, and whether each path names a file of the repository. The error names the field.
pub fn proposal(level: SpecLevel, files: &[SpecFile]) -> Result<SpecFiles, (String, String)> {
    if files.len() > MAX_SPEC_FILES {
        return Err(("files".into(), format!("A proposal changes at most {MAX_SPEC_FILES} files")));
    }
    text_total(files.iter().filter_map(|file| file.text.as_deref())).map_err(|why| ("files".into(), why))?;
    let mut out = SpecFiles::new();
    for (index, file) in files.iter().enumerate() {
        if let Some(problem) = path_problem(&file.path) {
            return Err((format!("files[{index}].path"), format!("{}: {problem}", file.path)));
        }
        if file.text.as_ref().is_some_and(|text| text.len() > MAX_SPEC_FILE_BYTES) {
            return Err((format!("files[{index}].text"), format!("{} is larger than {MAX_SPEC_FILE_BYTES} bytes", file.path)));
        }
        if file.source.is_some() && file.text.is_some() {
            return Err((format!("files[{index}].source"), format!("{} has both text and source: send one", file.path)));
        }
        if file.source.is_some() && file.mockup.is_none() {
            return Err((format!("files[{index}].source"), format!("Alondra could not read {} for {}", file.source.as_deref().unwrap_or_default(), file.path)));
        }
        if out.insert(file.path.clone(), file.content()).is_some() {
            return Err((format!("files[{index}].path"), format!("{} appears twice", file.path)));
        }
    }
    if out.is_empty() && level != SpecLevel::None {
        return Err(("files".into(), "A light or full proposal changes at least one spec file; with no new specs, the level is none".into()));
    }
    Ok(out)
}

/// The repository's files with a set of changes over them; the bytes of a mockup come from the
/// copies Alondra keeps.
pub struct Overlay<'a> {
    pub base: &'a dyn Files,
    pub changes: &'a SpecFiles,
    pub images: &'a dyn KeptImages,
}

impl Files for Overlay<'_> {
    fn paths(&self) -> Vec<String> {
        let mut paths: BTreeSet<String> = self.base.paths().into_iter().filter(|path| !matches!(self.changes.get(path), Some(None))).collect();
        paths.extend(self.changes.iter().filter(|(_, content)| content.is_some()).map(|(path, _)| path.clone()));
        paths.into_iter().collect()
    }

    fn read(&self, path: &str) -> Option<Vec<u8>> {
        match self.changes.get(path) {
            Some(content) => match content.as_ref()? {
                SpecContent::Text(text) => Some(text.clone().into_bytes()),
                SpecContent::Mockup(image) => self.images.read(image),
            },
            None => self.base.read(path),
        }
    }

    fn digest(&self, path: &str) -> Option<String> {
        match self.changes.get(path) {
            Some(_) => self.read(path).map(|bytes| format!("{:x}", Sha256::digest(bytes))),
            None => self.base.digest(path),
        }
    }
}

fn text_of(files: &dyn Files, path: &str) -> Option<String> {
    files.read(path).and_then(|bytes| String::from_utf8(bytes).ok())
}

fn settings_of(files: &dyn Files) -> Result<engine::Settings, Vec<SpecProblem>> {
    let listed = files.paths().iter().any(|path| path == SETTINGS_PATH);
    let bytes = files.read(SETTINGS_PATH);
    if listed && bytes.is_none() {
        return Err(vec![SpecProblem::new("unreadable_file", SETTINGS_PATH, 0, "the settings file cannot be read")]);
    }
    engine::read_settings(bytes.as_deref()).map_err(|problems| problems.iter().map(SpecProblem::from_engine).collect())
}

/// The decisions a set of changes proposes, as they are once the user accepts them.
pub fn accepted(files: &SpecFiles, dirs: &SpecDirs) -> SpecFiles {
    files.iter().map(|(path, content)| {
        let content = match (dirs.kind(path), content) {
            (Some(SpecFileKind::Decision), Some(SpecContent::Text(text))) if frontmatter(text, "status").as_deref() == Some("proposed") =>
                Some(SpecContent::Text(set_frontmatter(text, "status", "accepted"))),
            _ => content.clone(),
        };
        (path.clone(), content)
    }).collect()
}

/// What the engine reads of the worktree `base` with `changes` over it. Proposed decisions are
/// read as accepted, as they are once approved, so a spec may cite one of its own proposal. What
/// Probata finds in the specs it reads is the caller's to add: this only checks where they go.
pub fn check(base: &dyn Files, changes: &SpecFiles, images: &dyn KeptImages) -> SpecCheck {
    check_with_approved(base, changes, &SpecFiles::new(), images)
}

/// `check` for a task whose user already approved `approved`: the change may also retire one of
/// those files, sent without content, from a folder the settings no longer keep specs in.
pub fn check_with_approved(base: &dyn Files, changes: &SpecFiles, approved: &SpecFiles, images: &dyn KeptImages) -> SpecCheck {
    let before: SpecFiles = changes.keys().map(|path| (path.clone(), content_of(base, path, images))).collect();
    let overlay = Overlay { base, changes, images };
    let settings = match settings_of(&overlay) {
        Ok(settings) => settings,
        Err(problems) => return SpecCheck { mode: SpecMode::Unreadable, problems, before, ..SpecCheck::default() },
    };
    let dirs = SpecDirs::of(&settings);
    if !settings.specs.enabled {
        return SpecCheck { mode: SpecMode::Off, before, dirs, ..SpecCheck::default() };
    }
    let mode = if settings.specs.committed { SpecMode::Committed } else { SpecMode::Uncommitted };
    let mut problems: Vec<SpecProblem> = changes.iter().filter_map(|(path, content)| {
        if let Some(problem) = path_problem(path) {
            return Some(SpecProblem::new("path_outside_repository", path, 0, problem));
        }
        match dirs.kind(path) {
            Some(SpecFileKind::Decision | SpecFileKind::Reference | SpecFileKind::Spec | SpecFileKind::Boundary | SpecFileKind::Settings | SpecFileKind::Other) => None,
            None if approved.contains_key(path) && content.is_none() => None,
            None => Some(SpecProblem::new("path_outside_specs", path, 0, format!(
                "a proposal only changes {SETTINGS_PATH}, files under {}/ (not its ledger){}{}{}",
                dirs.specs,
                dirs.decisions.as_ref().map(|dir| format!(", decisions under {dir}/")).unwrap_or_default(),
                dirs.reference.as_ref().map(|dir| format!(", reference prose under {dir}/")).unwrap_or_default(),
                if approved.contains_key(path) { "; this task approved this file before, so it can only be retired: send it without text" } else { "" }))),
        }
    }).collect();
    if dirs.probata {
        return SpecCheck { mode, problems, before, dirs, ..SpecCheck::default() };
    }
    let promoted = accepted(changes, &dirs);
    let read = Overlay { base, changes: &promoted, images };
    let mut kept = BTreeMap::new();
    let mut rest = vec![];
    match engine::load(&read) {
        Ok(project) => {
            kept = kept_components(&project, &read, changes, &dirs);
            rest = rest_components(&project, &kept);
        }
        Err(found) => problems.extend(found.iter().map(SpecProblem::from_engine)),
    }
    problems.sort_by(|a, b| (&a.path, a.line, &a.code).cmp(&(&b.path, b.line, &b.code)));
    problems.dedup();
    let (parts, shared) = crate::spec_parts::cited_parts(&read, base, changes, &dirs, images);
    let decisions = crate::spec_parts::decision_titles(&read, changes.keys().filter(|path| dirs.kind(path) == Some(SpecFileKind::Spec)).map(String::as_str), &dirs);
    SpecCheck { mode, problems, before, dirs, parts, shared, decisions, kept, rest, probata: None, probata_joined: None }
}

/// Why the settings file `bytes` (`None` when there is none) cannot be read, if it cannot.
pub fn settings_problem(bytes: Option<&[u8]>) -> Option<SpecProblem> {
    engine::read_settings(bytes).err().and_then(|problems| problems.first().map(SpecProblem::from_engine))
}

/// Whether the settings of `files` hand its specs to the Probata library.
pub fn read_by_probata(files: &dyn Files) -> bool {
    settings_of(files).is_ok_and(|settings| settings.specs.engine == engine::Engine::Probata)
}

/// What the settings of `files` say of its specs, and why they cannot be read when they cannot.
pub fn mode(files: &dyn Files) -> Result<(SpecMode, SpecDirs), SpecProblem> {
    match settings_of(files) {
        Ok(settings) => Ok((
            match (settings.specs.enabled, settings.specs.committed) {
                (false, _) => SpecMode::Off,
                (true, true) => SpecMode::Committed,
                (true, false) => SpecMode::Uncommitted,
            },
            SpecDirs::of(&settings),
        )),
        Err(mut problems) => Err(problems.remove(0)),
    }
}

/// A spec file the branch holds unlike what the user approved.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpecDrift {
    pub path: String,
    /// True when the user approved a change to it, and the branch holds another.
    pub approved: bool,
}

/// Why an approved spec file is not accepted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LineReason {
    /// The branch does not hold the file as the base branch's text with the approved change over it.
    NotAsApproved,
    /// The base branch changed the approved lines, or a file the task removes, to something else.
    ChangedOnBase,
}

/// An approved spec file the branch does not hold as the change the user approved says.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LineDrift {
    pub path: String,
    pub reason: LineReason,
    /// The lines that differ, as far as there are lines to name.
    pub lines: Vec<String>,
}

const NAMED_LINES: usize = 6;
const NAMED_LINE_WIDTH: usize = 80;
const MAX_DIFF_CELLS: usize = 16_000_000;

impl LineDrift {
    /// What a refusal says about the file, naming its lines and why.
    pub fn described(&self) -> String {
        let why = match self.reason {
            LineReason::NotAsApproved => "it is not the base branch's text with the approved change over it",
            LineReason::ChangedOnBase => "the base branch changed those lines since they were approved; a change of specs approves them again",
        };
        format!("{} ({why})", self.named())
    }

    /// The file and its lines.
    pub fn named(&self) -> String {
        let named: Vec<String> = self.lines.iter().take(NAMED_LINES).map(|line| {
            let shown: String = line.chars().take(NAMED_LINE_WIDTH).collect();
            format!("«{shown}{}»", if shown.len() < line.len() { "…" } else { "" })
        }).collect();
        let lines = if named.is_empty() { String::new() } else { format!(", lines {}{}", named.join(", "), if self.lines.len() > NAMED_LINES { " and more" } else { "" }) };
        format!("{}{lines}", self.path)
    }
}

/// A change to a run of lines: it replaces `before[start..end]` with `lines`.
struct Hunk<'a> {
    start: usize,
    end: usize,
    lines: Vec<&'a str>,
}

impl PartialEq for Hunk<'_> {
    fn eq(&self, other: &Self) -> bool {
        (self.start, self.end, &self.lines) == (other.start, other.end, &other.lines)
    }
}

fn lines_of(text: &str) -> Vec<&str> {
    text.split_inclusive('\n').collect()
}

/// The hunks that turn `from` into `to`, by their longest common run of lines. `None` when the
/// files are too long to compare.
fn hunks<'a>(from: &[&str], to: &[&'a str]) -> Option<Vec<Hunk<'a>>> {
    let prefix = from.iter().zip(to).take_while(|(a, b)| a == b).count();
    let suffix = from[prefix..].iter().rev().zip(to[prefix..].iter().rev()).take_while(|(a, b)| a == b).count();
    let (a, b) = (&from[prefix..from.len() - suffix], &to[prefix..to.len() - suffix]);
    if (a.len() + 1).saturating_mul(b.len() + 1) > MAX_DIFF_CELLS {
        return None;
    }
    let width = b.len() + 1;
    let mut common = vec![0u32; (a.len() + 1) * width];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            common[i * width + j] = if a[i] == b[j] { common[(i + 1) * width + j + 1] + 1 } else { common[(i + 1) * width + j].max(common[i * width + j + 1]) };
        }
    }
    let (mut found, mut open): (Vec<Hunk>, Option<Hunk>) = (vec![], None);
    let (mut i, mut j) = (0, 0);
    while i < a.len() || j < b.len() {
        if i < a.len() && j < b.len() && a[i] == b[j] {
            found.extend(open.take());
            (i, j) = (i + 1, j + 1);
            continue;
        }
        let hunk = open.get_or_insert(Hunk { start: prefix + i, end: prefix + i, lines: vec![] });
        if j >= b.len() || (i < a.len() && common[(i + 1) * width + j] >= common[i * width + j + 1]) {
            i += 1;
            hunk.end = prefix + i;
        } else {
            hunk.lines.push(b[j]);
            j += 1;
        }
    }
    found.extend(open);
    Some(found)
}

/// What `before` becomes with both changes over it, the way git merges text: or, when the two
/// change lines that touch, the lines they clash over.
fn merge_lines<'a>(before: &'a str, approved: &'a str, current: &'a str) -> Option<Result<String, Vec<String>>> {
    let base = lines_of(before);
    let (approved, current) = (hunks(&base, &lines_of(approved))?, hunks(&base, &lines_of(current))?);
    let (mut merged, mut position, mut clash): (Vec<&str>, usize, Vec<String>) = (vec![], 0, vec![]);
    let (mut ours, mut theirs) = (approved.iter().peekable(), current.iter().peekable());
    let mut apply = |hunk: &Hunk<'a>, merged: &mut Vec<&'a str>| {
        merged.extend(&base[position..hunk.start]);
        merged.extend(&hunk.lines);
        position = hunk.end;
    };
    loop {
        match (ours.peek().copied(), theirs.peek().copied()) {
            (None, None) => break,
            (Some(hunk), None) => { apply(hunk, &mut merged); ours.next(); }
            (None, Some(hunk)) => { apply(hunk, &mut merged); theirs.next(); }
            (Some(a), Some(b)) if a == b => { apply(a, &mut merged); ours.next(); theirs.next(); }
            (Some(a), Some(b)) if a.start <= b.end && b.start <= a.end => {
                let named = |hunk: &Hunk<'a>| -> Vec<&'a str> { if hunk.lines.is_empty() { base[hunk.start..hunk.end].to_vec() } else { hunk.lines.clone() } };
                clash.extend(named(a).into_iter().chain(named(b)).map(|line| line.trim().to_owned()).filter(|line| !line.is_empty()));
                if a.end <= b.end { ours.next(); } else { theirs.next(); }
            }
            (Some(a), Some(b)) if a.end < b.start => { apply(a, &mut merged); ours.next(); }
            (Some(_), Some(b)) => { apply(b, &mut merged); theirs.next(); }
        }
    }
    merged.extend(&base[position..]);
    clash.dedup();
    Some(if clash.is_empty() { Ok(merged.concat()) } else { Err(clash) })
}

/// The lines of `held` that are not in `wanted`, then those of `wanted` that `held` lacks.
fn differing_lines(wanted: &str, held: &str) -> Vec<String> {
    let (wanted, held) = (lines_of(wanted), lines_of(held));
    let Some(found) = hunks(&wanted, &held) else { return vec![] };
    found.iter().flat_map(|hunk| {
        let lines: Vec<&str> = hunk.lines.iter().copied().chain(wanted[hunk.start..hunk.end].iter().copied()).collect();
        lines.into_iter().map(|line| line.trim().to_owned()).filter(|line| !line.is_empty())
    }).collect()
}

/// What an approved spec file must hold: the base branch's text with the approved change over it.
enum Expected {
    File(Option<String>),
    Clash(Vec<String>),
}

fn content_text(content: Option<&SpecContent>) -> Option<Option<String>> {
    match content {
        Some(SpecContent::Text(text)) => Some(Some(text.clone())),
        None => Some(None),
        Some(SpecContent::Mockup(_)) => None,
    }
}

/// What `current`, the base branch's file, becomes with the change from `before` to `approved`
/// over it. `None` when the files cannot be merged as text.
fn expected_file(before: Option<&str>, approved: Option<&str>, current: Option<&str>) -> Option<Expected> {
    if current == approved || current == before {
        return Some(Expected::File(approved.map(str::to_owned)));
    }
    if approved == before {
        return Some(Expected::File(current.map(str::to_owned)));
    }
    let (Some(before), Some(approved), Some(current)) = (before, approved, current) else { return Some(Expected::Clash(vec![])) };
    Some(match merge_lines(before, approved, current)? {
        Ok(merged) => Expected::File(Some(merged)),
        Err(clash) => Expected::Clash(clash),
    })
}

/// `held` with the change from `before` to `approved` over it. `None` when they clash or cannot be
/// merged as text.
fn changed_over(before: &Option<SpecContent>, approved: &Option<SpecContent>, held: &Option<SpecContent>) -> Option<Option<SpecContent>> {
    let [before, approved, held] = [before, approved, held].map(|content| content_text(content.as_ref()));
    match expected_file(before?.as_deref(), approved?.as_deref(), held?.as_deref())? {
        Expected::File(text) => Some(text.map(SpecContent::Text)),
        Expected::Clash(_) => None,
    }
}

/// Whether `held` has the change from `before` to `approved`: it is the approved file, or the
/// change over it leaves it as it is.
fn holds_change(approved: &Option<SpecContent>, before: Option<&Option<SpecContent>>, held: &Option<SpecContent>) -> bool {
    held == approved || before.is_some_and(|before| changed_over(before, approved, held).as_ref() == Some(held))
}

/// The text of `path` in `files`: `None` when it holds bytes that are not text.
fn read_text(files: &dyn Files, path: &str) -> Option<Option<SpecContent>> {
    match files.read(path) {
        None => Some(None),
        Some(bytes) => String::from_utf8(bytes).ok().map(|text| Some(SpecContent::Text(text))),
    }
}

/// Whether `files` holds the change the user approved to `path`.
pub fn carries_change(files: &dyn Files, path: &str, approved: &Option<SpecContent>, before: Option<&Option<SpecContent>>) -> bool {
    fingerprint_of(files.read(path).as_deref()) == fingerprint(approved.as_ref())
        || read_text(files, path).is_some_and(|held| holds_change(approved, before, &held))
}

/// Whether the change the user approved to `path` still applies over the file `base` holds. One
/// whose earlier text was not kept is taken to.
pub fn change_applies(base: &dyn Files, path: &str, approved: &Option<SpecContent>, before: Option<&Option<SpecContent>>) -> bool {
    let Some(before) = before else { return true };
    fingerprint_of(base.read(path).as_deref()) == fingerprint(before.as_ref())
        || read_text(base, path).is_some_and(|held| changed_over(before, approved, &held).is_some())
}

/// The approved files of `drift` that `head` holds exactly as `base` does: it does not touch them,
/// so it holds no change of its own to them.
pub fn untouched(head: &dyn Files, base: &dyn Files, drift: &[SpecDrift]) -> BTreeSet<String> {
    drift.iter().filter(|file| file.approved && head.read(&file.path) == base.read(&file.path)).map(|file| file.path.clone()).collect()
}

/// How the approved file `path` that `head` holds differs from the change the user approved to it
/// over the base branch's, given what it held before the proposal. `None` when it cannot be
/// compared as text, so it is compared whole.
fn line_drift(path: &str, head: &dyn Files, base: &dyn Files, approved: Option<&SpecContent>, before: Option<&SpecContent>) -> Option<Option<LineDrift>> {
    let read = |files: &dyn Files| files.read(path).map(|bytes| String::from_utf8(bytes).ok()).map_or(Some(None), |text| text.map(Some));
    let (now, current) = (read(head)?, read(base)?);
    let (approved, before) = (content_text(approved)?, content_text(before)?);
    let drift = |reason, lines| Some(Some(LineDrift { path: path.to_owned(), reason, lines }));
    match expected_file(before.as_deref(), approved.as_deref(), current.as_deref())? {
        Expected::Clash(lines) => drift(LineReason::ChangedOnBase, lines),
        Expected::File(wanted) if wanted == now => Some(None),
        Expected::File(wanted) => {
            let lines = wanted.as_deref().zip(now.as_deref()).map(|(wanted, held)| differing_lines(wanted, held)).unwrap_or_default();
            drift(LineReason::NotAsApproved, lines)
        }
    }
}

/// The spec files `head` changed from `base` without the user's approval, and the approved ones
/// it does not hold as approved. Reference prose and the ledger are never compared: the first is
/// reviewed with the delivery, the second is written by the validation. Nor is a decision `head`
/// deletes from a folder its settings, held as approved, no longer keep. `Err` when the settings
/// of `head` cannot be read.
pub fn drift(head: &dyn Files, base: &dyn Files, allowed: &SpecFiles) -> Result<Vec<SpecDrift>, SpecProblem> {
    drift_by_lines(head, base, allowed, &SpecFiles::new()).map(|(files, _)| files)
}

/// `drift`, comparing an approved file by the lines the task changed when `before` says what it
/// held before the proposal: it must be the base branch's text with the approved change over it.
/// The files that are not are listed with their lines.
pub fn drift_by_lines(head: &dyn Files, base: &dyn Files, allowed: &SpecFiles, before: &SpecFiles) -> Result<(Vec<SpecDrift>, Vec<LineDrift>), SpecProblem> {
    let (head_mode, dirs) = mode(head)?;
    let base_dirs = mode(base).map(|(_, dirs)| dirs).unwrap_or_else(|_| dirs.clone());
    let base_mode = mode(base).map(|(mode, _)| mode).unwrap_or(SpecMode::Unreadable);
    if head_mode == SpecMode::Off && base_mode == SpecMode::Off && !allowed.contains_key(SETTINGS_PATH) {
        return Ok((vec![], vec![]));
    }
    let ledger = |path: &str| dirs.ledger(path) || base_dirs.ledger(path);
    let guarded = |path: &str| !ledger(path) && (dirs.guarded(path) || base_dirs.guarded(path));
    let mut paths: BTreeSet<String> = head.paths().into_iter().chain(base.paths()).filter(|path| guarded(path)).collect();
    paths.extend(allowed.keys().cloned());
    let mut found = vec![];
    let mut lines = vec![];
    for path in paths {
        let now = head.read(&path);
        match allowed.get(&path) {
            Some(approved) => {
                let by_lines = before.get(&path).and_then(|earlier| line_drift(&path, head, base, approved.as_ref(), earlier.as_ref()));
                match by_lines {
                    Some(None) => {}
                    Some(Some(drifted)) => {
                        found.push(SpecDrift { path, approved: true });
                        lines.push(drifted);
                    }
                    None if fingerprint_of(now.as_deref()) != fingerprint(approved.as_ref()) => found.push(SpecDrift { path, approved: true }),
                    None => {}
                }
            }
            None => {
                if now != base.read(&path) {
                    found.push(SpecDrift { path, approved: false });
                }
            }
        }
    }
    if allowed.contains_key(SETTINGS_PATH) && !found.iter().any(|drift| drift.path == SETTINGS_PATH) {
        found.retain(|drift| {
            drift.approved || head.read(&drift.path).is_some() || dirs.guarded(&drift.path) || base_dirs.kind(&drift.path) != Some(SpecFileKind::Decision)
        });
    }
    Ok((found, lines))
}

/// The value of `key` in the `+++` header of a decision, unquoted.
pub fn frontmatter(text: &str, key: &str) -> Option<String> {
    let header = header_lines(text)?;
    header.iter().find_map(|line| {
        let (name, value) = line.split_once('=')?;
        (name.trim() == key).then(|| value.trim().trim_matches('"').to_owned())
    })
}

fn header_lines(text: &str) -> Option<Vec<&str>> {
    let mut lines = text.lines();
    if lines.next()?.trim_end() != "+++" {
        return None;
    }
    let header: Vec<&str> = lines.take_while(|line| line.trim_end() != "+++").collect();
    Some(header)
}

/// `text` with `key` set to the string `value` in its `+++` header, added before the header's
/// end when it has none.
pub fn set_frontmatter(text: &str, key: &str, value: &str) -> String {
    let quoted = toml_string(value);
    let mut out = Vec::new();
    let mut lines = text.split_inclusive('\n');
    let mut in_header = false;
    let mut done = false;
    let mut first = true;
    for line in lines.by_ref() {
        let bare = line.trim_end();
        if first {
            first = false;
            in_header = bare == "+++";
            out.push(line.to_owned());
            continue;
        }
        if in_header && bare == "+++" {
            if !done {
                out.push(format!("{key} = {quoted}\n"));
                done = true;
            }
            in_header = false;
            out.push(line.to_owned());
            continue;
        }
        if in_header && line.split_once('=').is_some_and(|(name, _)| name.trim() == key) {
            out.push(format!("{key} = {quoted}\n"));
            done = true;
            continue;
        }
        out.push(line.to_owned());
    }
    out.concat()
}

fn toml_string(value: &str) -> String {
    toml::Value::String(value.to_owned()).to_string()
}

/// A lasting decision, as a person writes it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DecisionFields {
    pub id: String,
    pub title: String,
    pub context: String,
    pub decision: String,
    pub consequences: String,
    pub confirmation: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub supersedes: Vec<String>,
}

const DECISION_SECTIONS: [&str; 4] = ["Context", "Decision", "Consequences", "Confirmation"];

/// The file of a decision with `status`, dated `date`.
pub fn decision_text(fields: &DecisionFields, status: &str, date: &str) -> String {
    let supersedes = toml::Value::Array(fields.supersedes.iter().map(|id| toml::Value::String(id.clone())).collect()).to_string();
    let sections = [&fields.context, &fields.decision, &fields.consequences, &fields.confirmation];
    let body: Vec<String> = DECISION_SECTIONS.iter().zip(sections).map(|(name, text)| format!("## {name}\n\n{}\n", text.trim())).collect();
    format!(
        "+++\nid = {}\ntitle = {}\nstatus = {}\ndate = {}\nsupersedes = {supersedes}\nsuperseded_by = \"\"\n+++\n\n{}",
        toml_string(&fields.id), toml_string(fields.title.trim()), toml_string(status), toml_string(date), body.join("\n"),
    )
}

/// The fields of a decision's file, as far as they can be read.
pub fn decision_fields(text: &str) -> DecisionFields {
    let header = header_lines(text).unwrap_or_default();
    let close = if header.is_empty() && !text.starts_with("+++") { 0 } else { header.len() + 2 };
    let mut sections: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    let mut current = None;
    for line in text.lines().skip(close) {
        match line.trim_end().strip_prefix("## ") {
            Some(name) if DECISION_SECTIONS.contains(&name.trim()) => current = Some(name.trim()),
            Some(_) => current = None,
            None => if let Some(name) = current { sections.entry(name).or_default().push(line) },
        }
    }
    let section = |name: &str| sections.get(name).map(|lines| lines.join("\n").trim().to_owned()).unwrap_or_default();
    let supersedes = header.iter().find_map(|line| {
        let (name, value) = line.split_once('=')?;
        (name.trim() == "supersedes").then(|| toml::from_str::<toml::Table>(&format!("v = {}", value.trim())).ok())?
    }).and_then(|table| table.get("v").and_then(|value| value.as_array()).map(|ids| ids.iter().filter_map(|id| id.as_str().map(str::to_owned)).collect()))
        .unwrap_or_default();
    DecisionFields {
        id: frontmatter(text, "id").unwrap_or_default(),
        title: frontmatter(text, "title").unwrap_or_default(),
        context: section("Context"),
        decision: section("Decision"),
        consequences: section("Consequences"),
        confirmation: section("Confirmation"),
        supersedes,
    }
}

/// The decision record of a component Probata reads: its status follows from the records that
/// supersede it, so it is not written.
fn decision_record(component: &str, fields: &DecisionFields) -> String {
    let sections = [&fields.context, &fields.decision, &fields.consequences, &fields.confirmation];
    let body: Vec<String> = DECISION_SECTIONS.iter().zip(sections).map(|(name, text)| format!("## {name}\n\n{}\n", text.trim())).collect();
    let supersedes = fields.supersedes.first().map(|old| format!("supersedes = {}\n", toml_string(old))).unwrap_or_default();
    format!("+++\ntitle = {}\ncomponent = {}\n{supersedes}+++\n\n{}", toml_string(fields.title.trim()), toml_string(component), body.join("\n"))
}

/// The component and the name of the decision `id` of a project Probata reads.
pub fn decision_component(id: &str) -> Option<(&str, &str)> {
    id.split_once('/')
}

/// The record `fields` writes in a project Probata reads: `component/decision` goes to the `adr`
/// folder of the component, which `folder` is, `None` when there is no such component. The one it
/// supersedes is only named, never written again.
pub fn decision_record_files(fields: &DecisionFields, folder: Option<&str>, base: &dyn Files) -> Result<SpecFiles, (String, String)> {
    let refused = |field: &str, message: String| Err((format!("decision.{field}"), message));
    let Some((component, name)) = decision_component(&fields.id) else {
        return refused("id", format!("In this project a decision belongs to a component: write its id as component/{}", fields.id));
    };
    if let Some(problem) = identifier_problem(component).or_else(|| identifier_problem(name)) {
        return refused("id", problem.into());
    }
    let Some(folder) = folder else {
        return refused("id", format!("There is no component {component} in the specs of the task's commit"));
    };
    if fields.supersedes.len() > 1 {
        return refused("supersedes", "A decision replaces at most one: propose another for each of the others".into());
    }
    let path = format!("{folder}/adr/{name}.md");
    if base.read(&path).is_some() {
        return refused("id", format!("The decision {} already exists: choose another id, and name it in supersedes to replace it", fields.id));
    }
    let own = format!("{component}/");
    let supersedes = fields.supersedes.iter().map(|old| old.strip_prefix(&own).unwrap_or(old).to_owned()).collect();
    let fields = DecisionFields { supersedes, ..fields.clone() };
    Ok([(path, Some(SpecContent::Text(decision_record(component, &fields))))].into())
}

/// The files a lasting decision writes once accepted: its own, and every decision it supersedes
/// marked as superseded by it. `base` is the worktree the superseded ones are read from.
pub fn decision_files(fields: &DecisionFields, date: &str, dirs: &SpecDirs, base: &dyn Files) -> Result<SpecFiles, (String, String)> {
    let Some(path) = dirs.decision_path(&fields.id) else {
        return Err(("decision".into(), "This project does not keep decisions: its alondra.toml has no [decisions] enabled".into()));
    };
    if let Some(problem) = identifier_problem(&fields.id) {
        return Err(("decision.id".into(), problem.into()));
    }
    let mut files = SpecFiles::new();
    files.insert(path, Some(SpecContent::Text(decision_text(fields, "proposed", date))));
    for old in &fields.supersedes {
        let Some(old_path) = dirs.decision_path(old) else { continue };
        let Some(text) = text_of(base, &old_path) else {
            return Err(("decision.supersedes".into(), format!("There is no decision {old} at {old_path} to supersede")));
        };
        let text = set_frontmatter(&set_frontmatter(&text, "status", "superseded"), "superseded_by", &fields.id);
        files.insert(old_path, Some(SpecContent::Text(text)));
    }
    Ok(files)
}

/// Why `id` cannot identify a spec, scenario or decision: lowercase letters, digits, dots and
/// hyphens, starting with a letter or a digit.
pub fn identifier_problem(id: &str) -> Option<&'static str> {
    let valid = id.chars().next().is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        && id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '.' || c == '-');
    (!valid).then_some("An identifier uses lowercase letters, digits, dots and hyphens, and starts with a letter or a digit")
}

/// One change the user makes on the plan's card to the proposal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SpecEdit {
    Level(SpecLevel),
    /// A new spec of `component` when `path` is `None`; else the title and explanation of one.
    PutSpec { path: Option<String>, component: String, id: String, title: String, explanation: String },
    RemoveSpec { path: String },
    /// A new scenario when `scenario` is `None`; else the scenario of that identifier.
    PutScenario { path: String, scenario: Option<String>, id: String, title: String, steps: String, judged: bool },
    RemoveScenario { path: String, scenario: String },
    /// A diagram of the spec at `path`, or of one of its scenarios: a new one when `part` is
    /// `None`, else the one that file name cites.
    PutDiagram { path: String, scenario: Option<String>, part: Option<String>, name: String, code: String },
    /// A mockup, added or put in place of the one `part` names.
    PutMockup { path: String, scenario: Option<String>, part: Option<String>, name: String, image: StoredImage },
    RemovePart { path: String, scenario: Option<String>, kind: engine::PartKind, part: String },
    PutDecision { path: Option<String>, fields: DecisionFields, date: String },
    RemoveDecision { path: String },
}

/// Why an edit cannot be made, with the field of the form it is about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpecEditError {
    pub field: String,
    pub message: String,
}

fn edit_error(field: &str, message: impl Into<String>) -> SpecEditError {
    SpecEditError { field: field.into(), message: message.into() }
}

fn draft_text<'a>(draft: &'a SpecDraft, path: &str) -> Result<&'a str, SpecEditError> {
    match draft.files.get(path) {
        Some(Some(SpecContent::Text(text))) => Ok(text),
        _ => Err(edit_error("path", format!("{path} is not a file of this proposal"))),
    }
}

fn read_draft_spec(draft: &SpecDraft, path: &str) -> Result<engine::Spec, SpecEditError> {
    let text = draft_text(draft, path)?;
    engine::read_spec(path, text.as_bytes()).map_err(|problems| edit_error("path", problems.first().map_or_else(String::new, |p| p.message.clone())))
}

/// The body of a scenario as the form edits it: its steps, tables, doc strings and examples, one
/// level of indentation less than in its file.
pub fn scenario_body(scenario: &engine::Scenario) -> String {
    let spec = engine::Spec { id: "x".into(), decisions: vec![], title: "x".into(), description: vec![], background: vec![], diagrams: vec![], mockups: vec![], scenarios: vec![engine::Scenario { judgment: None, promise: None, reserved: false, ..scenario.clone() }] };
    let text = engine::write_spec(&spec);
    let mut lines = text.lines().skip_while(|line| !line.trim_start().starts_with("Scenario")).skip(1);
    let body: Vec<String> = lines.by_ref().map(|line| line.strip_prefix("    ").unwrap_or(line.trim_start()).to_owned()).collect();
    body.join("\n").trim_end().to_owned()
}

/// What a `boundary.toml` says, as data: its lists and its suites, in the order they are read.
pub fn boundary_facts(text: &str) -> Vec<(&'static str, Vec<String>)> {
    let Ok(table) = toml::from_str::<toml::Table>(text) else { return vec![] };
    let list = |key: &str| table.get(key).and_then(toml::Value::as_array)
        .map(|values| values.iter().filter_map(toml::Value::as_str).map(str::to_owned).collect::<Vec<_>>()).unwrap_or_default();
    let mut facts: Vec<(&'static str, Vec<String>)> = ["owns", "regenerates", "inputs", "depends_on", "data"].into_iter()
        .map(|key| (key, list(key))).collect();
    facts.push(("surface", table.get("surface").and_then(toml::Value::as_str).map(str::to_owned).into_iter().collect()));
    let suites = table.get("suite").and_then(toml::Value::as_array).map(|suites| suites.iter().filter_map(|suite| {
        let id = suite.get("id")?.as_str()?;
        let run = suite.get("run")?.as_array()?.iter().filter_map(toml::Value::as_str).collect::<Vec<_>>().join(" ");
        Some(format!("{id}: {run}"))
    }).collect()).unwrap_or_default();
    facts.push(("suites", suites));
    facts.retain(|(_, values)| !values.is_empty());
    facts
}

/// The steps every scenario of a spec starts with, as text.
pub fn background_body(spec: &engine::Spec) -> String {
    spec.background.iter().map(|step| {
        let mut lines = vec![format!("{} {}", step.keyword.as_str(), step.text)];
        lines.extend(step.table.iter().map(|row| row.join(" | ")));
        lines.extend(step.doc.clone());
        lines.join("\n")
    }).collect::<Vec<_>>().join("\n")
}

fn parse_scenario(id: &str, title: &str, steps: &str) -> Result<engine::Scenario, SpecEditError> {
    let outline = steps.lines().any(|line| line.trim() == "Examples:");
    let keyword = if outline { "Scenario Outline" } else { "Scenario" };
    let body: Vec<String> = steps.lines().map(|line| format!("    {line}")).collect();
    let text = format!("@spec:x\nFeature: x\n\n  @id:{id}\n  {keyword}: {}\n{}\n", title.trim(), body.join("\n"));
    let spec = engine::read_spec("scenario", text.as_bytes()).map_err(|problems| {
        let problem = problems.first();
        let field = match problem.map(|p| p.line) {
            Some(5) => "title",
            Some(line) if line > 5 => "steps",
            _ => "id",
        };
        let message = match problem {
            Some(p) if p.line > 5 => format!("Line {}: {}", p.line - 5, p.message),
            Some(p) => p.message.clone(),
            None => "The scenario cannot be read".into(),
        };
        edit_error(field, message)
    })?;
    let scenario = spec.scenarios.into_iter().next().ok_or_else(|| edit_error("steps", "The scenario cannot be read"))?;
    if scenario.steps.is_empty() {
        return Err(edit_error("steps", "A scenario has at least one step: Given, When or Then"));
    }
    Ok(scenario)
}

/// The proposal with `edit` made, or why it cannot be made. Every file it writes is read back by
/// the engine, so an edit never leaves a spec it cannot read.
pub fn edited(draft: &SpecDraft, edit: &SpecEdit) -> Result<(SpecLevel, SpecFiles), SpecEditError> {
    let mut files = draft.files.clone();
    let mut level = draft.level;
    let removes = |files: &mut SpecFiles, path: &str| {
        files.remove(path);
    };
    let put = |files: &mut SpecFiles, path: &str, text: String| {
        files.insert(path.to_owned(), Some(SpecContent::Text(text)));
    };
    match edit {
        SpecEdit::Level(new) => level = *new,
        SpecEdit::PutSpec { path, component, id, title, explanation } => {
            if title.trim().is_empty() {
                return Err(edit_error("title", "A spec has a title"));
            }
            if let Some(problem) = identifier_problem(id) {
                return Err(edit_error("id", problem));
            }
            let description: Vec<String> = explanation.lines().map(|line| line.trim().to_owned()).filter(|line| !line.is_empty()).collect();
            let (path, spec) = match path {
                Some(path) => {
                    let mut spec = read_draft_spec(draft, path)?;
                    spec.id = id.clone();
                    spec.title = title.trim().to_owned();
                    spec.description = description;
                    (path.clone(), spec)
                }
                None => {
                    if let Some(problem) = identifier_problem(component) {
                        return Err(edit_error("component", problem));
                    }
                    let path = draft.check.dirs.spec_path(component, id);
                    if draft.files.get(&path).is_some_and(Option::is_some) || draft.check.before.get(&path).is_some_and(Option::is_some) {
                        return Err(edit_error("id", format!("{path} already exists")));
                    }
                    (path, engine::Spec { id: id.clone(), decisions: vec![], title: title.trim().to_owned(), description, background: vec![], diagrams: vec![], mockups: vec![], scenarios: vec![] })
                }
            };
            let text = engine::write_spec(&spec);
            engine::read_spec(&path, text.as_bytes()).map_err(|problems| edit_error("explanation", problems.first().map_or_else(String::new, |p| p.message.clone())))?;
            put(&mut files, &path, text);
        }
        SpecEdit::RemoveSpec { path } => {
            let spec = read_draft_spec(draft, path)?;
            removes(&mut files, path);
            crate::spec_parts::withdraw(&mut files, draft, path, &spec);
        }
        SpecEdit::PutScenario { path, scenario, id, title, steps, judged } => {
            if let Some(problem) = identifier_problem(id) {
                return Err(edit_error("id", problem));
            }
            if title.trim().is_empty() {
                return Err(edit_error("title", "A scenario has a title"));
            }
            let mut spec = read_draft_spec(draft, path)?;
            let mut made = parse_scenario(id, title, steps)?;
            let others = spec.scenarios.iter().filter(|known| Some(&known.id) != scenario.as_ref());
            if others.clone().any(|known| known.id == *id) {
                return Err(edit_error("id", format!("The spec already has a scenario {id}")));
            }
            match scenario {
                Some(old) => {
                    let known = spec.scenarios.iter_mut().find(|known| known.id == *old).ok_or_else(|| edit_error("scenario", format!("The spec has no scenario {old}")))?;
                    made.promise = known.promise;
                    made.reserved = known.reserved;
                    made.diagrams = std::mem::take(&mut known.diagrams);
                    made.mockups = std::mem::take(&mut known.mockups);
                    made.judgment = match (*judged, known.judgment.take()) {
                        (false, _) => None,
                        (true, Some(kept)) => Some(kept),
                        (true, None) => Some(engine::Judgment { evidence: engine::EvidenceKind::None, pattern: None }),
                    };
                    *known = made;
                }
                None => {
                    made.judgment = judged.then_some(engine::Judgment { evidence: engine::EvidenceKind::None, pattern: None });
                    spec.scenarios.push(made);
                }
            }
            let text = engine::write_spec(&spec);
            engine::read_spec(path, text.as_bytes()).map_err(|problems| edit_error("steps", problems.first().map_or_else(String::new, |p| p.message.clone())))?;
            put(&mut files, path, text);
        }
        SpecEdit::RemoveScenario { path, scenario } => {
            let mut spec = read_draft_spec(draft, path)?;
            let was = spec.clone();
            spec.scenarios.retain(|known| known.id != *scenario);
            if spec.scenarios.len() == was.scenarios.len() {
                return Err(edit_error("scenario", format!("The spec has no scenario {scenario}")));
            }
            put(&mut files, path, engine::write_spec(&spec));
            crate::spec_parts::drop_uncited(&mut files, draft, path, &was, &spec);
        }
        SpecEdit::PutDiagram { path, scenario, part, name, code } => {
            let was = read_draft_spec(draft, path)?;
            let name = crate::spec_parts::file_name(name, engine::PartKind::Diagram, None).map_err(|why| edit_error("name", why))?;
            let mut text = code.replace("\r\n", "\n");
            if !text.ends_with('\n') {
                text.push('\n');
            }
            let full = engine::part_path(path, &name);
            engine::read_part(&full, engine::PartKind::Diagram, text.as_bytes()).map_err(|problem| edit_error("code", problem.message))?;
            crate::spec_parts::put(&mut files, draft, path, &was, crate::spec_parts::Put {
                scenario: scenario.as_deref(), replaces: part.as_deref(), kind: engine::PartKind::Diagram, name: &name, content: SpecContent::Text(text),
            })?;
        }
        SpecEdit::PutMockup { path, scenario, part, name, image } => {
            let was = read_draft_spec(draft, path)?;
            let name = crate::spec_parts::file_name(name, engine::PartKind::Mockup, Some(image)).map_err(|why| edit_error("name", why))?;
            crate::spec_parts::put(&mut files, draft, path, &was, crate::spec_parts::Put {
                scenario: scenario.as_deref(), replaces: part.as_deref(), kind: engine::PartKind::Mockup, name: &name, content: SpecContent::Mockup(image.clone()),
            })?;
        }
        SpecEdit::RemovePart { path, scenario, kind, part } => {
            let was = read_draft_spec(draft, path)?;
            let mut spec = was.clone();
            if !crate::spec_parts::uncite(&mut spec, scenario.as_deref(), *kind, part) {
                return Err(edit_error("name", format!("The spec no longer cites {part}")));
            }
            put(&mut files, path, engine::write_spec(&spec));
            crate::spec_parts::drop_uncited(&mut files, draft, path, &was, &spec);
        }
        SpecEdit::PutDecision { path, fields, date } => {
            if let Some(problem) = identifier_problem(&fields.id) {
                return Err(edit_error("id", problem));
            }
            for (name, text) in [("title", &fields.title), ("context", &fields.context), ("decision", &fields.decision), ("consequences", &fields.consequences), ("confirmation", &fields.confirmation)] {
                if text.trim().is_empty() {
                    return Err(edit_error(name, "Every part of a decision is written"));
                }
            }
            let target = draft.check.dirs.decision_path(&fields.id).ok_or_else(|| edit_error("id", "This project does not keep decisions: its alondra.toml has no [decisions] enabled"))?;
            match path {
                Some(path) => {
                    draft_text(draft, path)?;
                    if *path != target {
                        removes(&mut files, path);
                    }
                }
                None => {
                    if files.get(&target).is_some_and(Option::is_some) || draft.check.before.get(&target).is_some_and(Option::is_some) {
                        return Err(edit_error("id", format!("{target} already exists")));
                    }
                }
            }
            put(&mut files, &target, decision_text(fields, "proposed", date));
        }
        SpecEdit::RemoveDecision { path } => {
            draft_text(draft, path)?;
            removes(&mut files, path);
        }
    }
    if files.len() > MAX_SPEC_FILES {
        return Err(edit_error("files", format!("A proposal changes at most {MAX_SPEC_FILES} files")));
    }
    text_total(files.values().filter_map(|content| content.as_ref()?.text())).map_err(|why| edit_error("files", why))?;
    Ok((level, files))
}

/// The decisions a proposal holds, by identifier, read from their files.
pub fn draft_decisions(files: &SpecFiles, dirs: &SpecDirs) -> Vec<(String, DecisionFields)> {
    files.iter().filter(|(path, _)| dirs.kind(path) == Some(SpecFileKind::Decision))
        .filter_map(|(path, content)| content.as_ref()?.text().map(|text| (path.clone(), decision_fields(text))))
        .collect()
}

/// The new decisions `before` proposes that `after` no longer holds: the user took them out. A
/// decision the project already had keeps its file and its status.
pub fn removed_decisions(before: &SpecDraft, after: &SpecFiles) -> Vec<String> {
    draft_decisions(&before.files, &before.check.dirs).into_iter()
        .filter(|(path, _)| !matches!(after.get(path), Some(Some(_))) && before.check.before.get(path).is_none_or(Option::is_none))
        .map(|(_, fields)| fields.id)
        .filter(|id| !id.is_empty())
        .collect()
}

/// The UTC calendar date of `millis` since the Unix epoch, as `YYYY-MM-DD`.
pub fn date_of(millis: i64) -> String {
    let days = millis.div_euclid(86_400_000);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

/// The short name an edit screen gives a file or a scenario of a proposal.
pub fn handle(text: &str) -> String {
    fingerprint_of(Some(text.as_bytes())).chars().skip("sha256:".len()).take(12).collect()
}

/// The edit that takes out of `draft` what the extra of an action names: `rmsc-<handle>`,
/// `rmspec-<handle>` or `rmdec-<handle>`.
pub fn removal(draft: &SpecDraft, extra: &str) -> Option<SpecEdit> {
    let (op, h) = extra.split_once('-')?;
    let file = || file_of(draft, h).map(str::to_owned);
    match op {
        "rmsc" => scenario_of(draft, h).map(|(path, scenario)| SpecEdit::RemoveScenario { path, scenario }),
        "rmspec" => file().map(|path| SpecEdit::RemoveSpec { path }),
        "rmdec" => file().map(|path| SpecEdit::RemoveDecision { path }),
        _ => None,
    }
}

pub fn scenario_handle(path: &str, id: &str) -> String {
    handle(&format!("{path}#{id}"))
}

/// The path of the file of `draft` with handle `h`.
pub fn file_of<'a>(draft: &'a SpecDraft, h: &str) -> Option<&'a str> {
    draft.files.keys().find(|path| handle(path) == h).map(String::as_str)
}

/// What the proposal holds at `path`, or what the project does for a part it does not change.
pub fn part_content<'a>(draft: &'a SpecDraft, path: &str) -> Option<&'a SpecContent> {
    match draft.files.get(path) {
        Some(content) => content.as_ref(),
        None => draft.check.parts.get(path),
    }
}

/// The file name of the part with handle `h` that a spec, or one of its scenarios, cites.
pub fn part_of(draft: &SpecDraft, path: &str, scenario: Option<&str>, kind: engine::PartKind, h: &str) -> Option<String> {
    let text = draft.files.get(path)?.as_ref()?.text()?;
    let spec = engine::read_spec(path, text.as_bytes()).ok()?;
    let (diagrams, mockups) = match scenario {
        None => (spec.diagrams, spec.mockups),
        Some(id) => spec.scenarios.into_iter().find(|known| known.id == id).map(|known| (known.diagrams, known.mockups))?,
    };
    let cited = match kind {
        engine::PartKind::Diagram => diagrams,
        engine::PartKind::Mockup => mockups,
    };
    cited.into_iter().find(|file| handle(file) == h)
}

/// The specs, scenarios and decisions a proposal holds, as the map names them:
/// `spec:<spec>`, `scenario:<spec>/<scenario>` and `decision:<id>`.
pub fn draft_elements(draft: &SpecDraft) -> std::collections::BTreeSet<String> {
    let mut found = std::collections::BTreeSet::new();
    for (path, content) in &draft.files {
        let Some(text) = content.as_ref().and_then(SpecContent::text) else { continue };
        match draft.check.dirs.kind(path) {
            Some(SpecFileKind::Decision) => {
                found.insert(format!("decision:{}", decision_fields(text).id));
            }
            _ => {
                let Ok(spec) = engine::read_spec(path, text.as_bytes()) else { continue };
                found.extend(spec.scenarios.iter().map(|scenario| format!("scenario:{}/{}", spec.id, scenario.id)));
                found.insert(format!("spec:{}", spec.id));
            }
        }
    }
    found.extend(draft.check.rest.iter().flat_map(|component| &component.specs).map(|spec| format!("spec:{}", spec.id)));
    found
}

/// The path and identifier of the scenario of `draft` with handle `h`.
pub fn scenario_of(draft: &SpecDraft, h: &str) -> Option<(String, String)> {
    draft.files.iter().filter_map(|(path, content)| Some((path, content.as_ref()?.text()?)))
        .filter_map(|(path, text)| engine::read_spec(path, text.as_bytes()).ok().map(|spec| (path, spec)))
        .find_map(|(path, spec)| spec.scenarios.iter().find(|scenario| scenario_handle(path, &scenario.id) == h).map(|scenario| (path.clone(), scenario.id.clone())))
}
