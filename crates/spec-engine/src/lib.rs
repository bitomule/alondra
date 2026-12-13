//! Reads specs, boundaries, decisions and reference prose from the files its caller hands it, and
//! says what is validated and what is missing. It never touches the disk, the network, the clock
//! or another program (`docs/architecture/specs.md`).

mod boundary;
mod decision;
mod explain;
mod feature;
mod fingerprint;
mod ident;
mod ledger;
mod lint;
mod listing;
mod markers;
mod packet;
mod part;
mod pattern;
mod problem;
mod project;
mod reference;
mod report;
mod results;
mod settings;

use std::collections::BTreeMap;

/// The committed files of a repository, as the caller sees them. Paths are relative to the root,
/// with `/` between segments.
pub trait Files {
    fn paths(&self) -> Vec<String>;
    fn read(&self, path: &str) -> Option<Vec<u8>>;
    /// The SHA-256 of a file the engine only fingerprints, in lowercase hexadecimal: a caller that
    /// knows it already need not hand over the bytes.
    fn digest(&self, path: &str) -> Option<String> {
        self.read(path).map(|bytes| fingerprint::hex(&bytes))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub code: Code,
    pub path: String,
    /// 0 when the problem is about the whole file.
    pub line: usize,
    pub message: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Code {
    BoundaryWithoutScenario,
    ComponentIdMismatch,
    DecisionIdMismatch,
    DecisionNotAccepted,
    DependencyCycle,
    DuplicateRestOwner,
    DuplicateScenarioId,
    DuplicateSectionId,
    DuplicateSpecId,
    DuplicateSuiteId,
    EvidenceRequired,
    EvidenceWithoutCapture,
    InvalidBoundary,
    InvalidDecision,
    InvalidIdentifier,
    InvalidLedger,
    InvalidMarker,
    InvalidPart,
    InvalidResults,
    InvalidSettings,
    InvalidUtf8,
    LedgerInsideComponent,
    MarkerOutsideComponent,
    MissingPart,
    MissingScenarioId,
    MissingSection,
    MissingSpecTag,
    NotJudged,
    OrphanMarker,
    PartOutsideComponent,
    PathOutsideRepository,
    RegeneratesOutsideOwns,
    SectionExplainsNothing,
    SeenInRequired,
    SpecWithoutComponent,
    SupersessionMismatch,
    TooLarge,
    TooManyParts,
    TooManyScenarios,
    UncitedPart,
    UnknownComponent,
    UnknownDecision,
    UnknownReferenceTarget,
    UnknownSubject,
    UnknownSuite,
    UnknownTag,
    UnreadableFile,
    UnsupportedFormat,
    UnsupportedSyntax,
}

impl Code {
    /// The name written in reports: the variant in snake case, such as `missing_spec_tag`.
    pub fn as_str(self) -> &'static str {
        match self {
            Code::BoundaryWithoutScenario => "boundary_without_scenario",
            Code::ComponentIdMismatch => "component_id_mismatch",
            Code::DecisionIdMismatch => "decision_id_mismatch",
            Code::DecisionNotAccepted => "decision_not_accepted",
            Code::DependencyCycle => "dependency_cycle",
            Code::DuplicateRestOwner => "duplicate_rest_owner",
            Code::DuplicateScenarioId => "duplicate_scenario_id",
            Code::DuplicateSectionId => "duplicate_section_id",
            Code::DuplicateSpecId => "duplicate_spec_id",
            Code::DuplicateSuiteId => "duplicate_suite_id",
            Code::EvidenceRequired => "evidence_required",
            Code::EvidenceWithoutCapture => "evidence_without_capture",
            Code::InvalidBoundary => "invalid_boundary",
            Code::InvalidDecision => "invalid_decision",
            Code::InvalidIdentifier => "invalid_identifier",
            Code::InvalidLedger => "invalid_ledger",
            Code::InvalidMarker => "invalid_marker",
            Code::InvalidPart => "invalid_part",
            Code::InvalidResults => "invalid_results",
            Code::InvalidSettings => "invalid_settings",
            Code::InvalidUtf8 => "invalid_utf8",
            Code::LedgerInsideComponent => "ledger_inside_component",
            Code::MarkerOutsideComponent => "marker_outside_component",
            Code::MissingPart => "missing_part",
            Code::MissingScenarioId => "missing_scenario_id",
            Code::MissingSection => "missing_section",
            Code::MissingSpecTag => "missing_spec_tag",
            Code::NotJudged => "not_judged",
            Code::OrphanMarker => "orphan_marker",
            Code::PartOutsideComponent => "part_outside_component",
            Code::PathOutsideRepository => "path_outside_repository",
            Code::RegeneratesOutsideOwns => "regenerates_outside_owns",
            Code::SectionExplainsNothing => "section_explains_nothing",
            Code::SeenInRequired => "seen_in_required",
            Code::SpecWithoutComponent => "spec_without_component",
            Code::SupersessionMismatch => "supersession_mismatch",
            Code::TooLarge => "too_large",
            Code::TooManyParts => "too_many_parts",
            Code::TooManyScenarios => "too_many_scenarios",
            Code::UncitedPart => "uncited_part",
            Code::UnknownComponent => "unknown_component",
            Code::UnknownDecision => "unknown_decision",
            Code::UnknownReferenceTarget => "unknown_reference_target",
            Code::UnknownSubject => "unknown_subject",
            Code::UnknownSuite => "unknown_suite",
            Code::UnknownTag => "unknown_tag",
            Code::UnreadableFile => "unreadable_file",
            Code::UnsupportedFormat => "unsupported_format",
            Code::UnsupportedSyntax => "unsupported_syntax",
        }
    }
}

/// Which ledger a project reads and its spec commands write: one fingerprint per entry for
/// `format = 1`, the last 8 for `format = 2`. The engine reads both whatever the project declares.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    One,
    Two,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    pub format: Format,
    pub specs: SpecsSettings,
    pub decisions: FolderSettings,
    pub reference: FolderSettings,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpecsSettings {
    pub enabled: bool,
    pub committed: bool,
    pub dir: String,
    /// Patterns of the files nobody writes by hand, which no spec has to cover.
    pub ignore: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderSettings {
    pub enabled: bool,
    pub dir: String,
}

/// The settings of a project from the bytes of its `alondra.toml`, or `None` when it has none.
pub fn read_settings(bytes: Option<&[u8]>) -> Result<Settings, Vec<Problem>> {
    settings::read(bytes)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spec {
    pub id: String,
    pub decisions: Vec<String>,
    pub title: String,
    pub description: Vec<String>,
    pub background: Vec<Step>,
    /// The files its `@diagram:` tags name, relative to the folder of the feature file.
    pub diagrams: Vec<String>,
    /// The files its `@mockup:` tags name, relative to the folder of the feature file.
    pub mockups: Vec<String>,
    /// The place of every scenario that names none.
    pub seen_in: Option<Place>,
    pub scenarios: Vec<Scenario>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scenario {
    pub id: String,
    pub title: String,
    /// The line of its `Scenario:` keyword, from 1; 0 for a scenario that was not read from a file.
    pub line: usize,
    pub outline: bool,
    pub judgment: Option<Judgment>,
    pub promise: Option<Promise>,
    pub seen_in: Option<Place>,
    pub reserved: bool,
    pub diagrams: Vec<String>,
    pub mockups: Vec<String>,
    pub steps: Vec<Step>,
    /// The rows of its `Examples:` table, header first; empty when it has none.
    pub examples: Vec<Vec<String>>,
}

impl Scenario {
    /// Where it can be seen: its own place, else the place of its spec, else `test`.
    pub fn place(&self, spec: &Spec) -> Place {
        self.seen_in.or(spec.seen_in).unwrap_or(Place::Test)
    }
}

/// Where a behaviour can be seen, lowest first: a proof from one place counts for that place and
/// every place below it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Place {
    Test,
    Snapshot,
    App,
}

impl Place {
    pub fn as_str(self) -> &'static str {
        match self {
            Place::Test => "test",
            Place::Snapshot => "snapshot",
            Place::App => "app",
        }
    }

    pub fn parse(word: &str) -> Option<Place> {
        match word {
            "test" => Some(Place::Test),
            "snapshot" => Some(Place::Snapshot),
            "app" => Some(Place::App),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Judgment {
    pub evidence: EvidenceKind,
    pub pattern: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EvidenceKind {
    None,
    Capture,
    Video,
}

impl EvidenceKind {
    pub fn as_str(self) -> &'static str {
        match self {
            EvidenceKind::None => "none",
            EvidenceKind::Capture => "capture",
            EvidenceKind::Video => "video",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Promise {
    Surface,
    Data,
    Dependencies,
}

impl Promise {
    pub fn as_str(self) -> &'static str {
        match self {
            Promise::Surface => "surface",
            Promise::Data => "data",
            Promise::Dependencies => "dependencies",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub keyword: Keyword,
    pub text: String,
    pub doc: Option<String>,
    pub table: Vec<Vec<String>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Keyword {
    Given,
    When,
    Then,
    And,
    But,
}

impl Keyword {
    pub fn as_str(self) -> &'static str {
        match self {
            Keyword::Given => "Given",
            Keyword::When => "When",
            Keyword::Then => "Then",
            Keyword::And => "And",
            Keyword::But => "But",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PartKind {
    Diagram,
    Mockup,
}

impl PartKind {
    pub fn as_str(self) -> &'static str {
        match self {
            PartKind::Diagram => "diagram",
            PartKind::Mockup => "mockup",
        }
    }
}

/// A file a spec cites next to its feature file, as read from its bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    /// From the root of the repository.
    pub path: String,
    pub fingerprint: String,
    pub bytes: usize,
    pub content: PartContent,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PartContent {
    /// Mermaid text.
    Diagram { text: String },
    /// A PNG or JPEG image, in pixels.
    Mockup { width: u32, height: u32 },
}

impl Part {
    pub fn kind(&self) -> PartKind {
        match self.content {
            PartContent::Diagram { .. } => PartKind::Diagram,
            PartContent::Mockup { .. } => PartKind::Mockup,
        }
    }
}

/// A diagram or a mockup from its bytes. The problem names `path`.
pub fn read_part(path: &str, kind: PartKind, bytes: &[u8]) -> Result<Part, Problem> {
    part::read(path, kind, bytes)
}

/// The path from the root of the repository of the file a tag of the feature at `feature` names.
pub fn part_path(feature: &str, file: &str) -> String {
    part::path_of(feature, file)
}

/// A spec from the bytes of a `.feature` file. Two equal specs may differ in the `line` of their
/// scenarios: comparing specs ignores nothing, so compare what `write_spec` gives when lines differ.
pub fn read_spec(path: &str, bytes: &[u8]) -> Result<Spec, Vec<Problem>> {
    feature::read(path, bytes).map(|read| read.spec)
}

/// The canonical text of a spec, ending in a line break.
pub fn write_spec(spec: &Spec) -> String {
    feature::write(spec)
}

/// Two versions of the ledger entry at `path` joined into one, written in `format`: the newest
/// fingerprint of each side in turn, ours first, each once, as many per kind as the format keeps;
/// where both judged one fingerprint, "unmet" wins. `invalid_ledger` when either side cannot be
/// read, naming that side.
pub fn join_entries(path: &str, format: Format, ours: &[u8], theirs: &[u8]) -> Result<Vec<u8>, Problem> {
    ledger::join(path, format, ours, theirs)
}

/// The digest `Files::digest` gives for these bytes, for a caller that keeps digests of its own.
pub fn content_digest(bytes: &[u8]) -> String {
    fingerprint::hex(bytes)
}

/// Whether a path pattern (`*` inside one segment, `**` across segments) matches a path.
pub fn matches(pattern: &str, path: &str) -> bool {
    pattern::matches(pattern, path)
}

/// Which kind of evidence a file is, from the extension of its name.
pub fn evidence_kind(name: &str) -> EvidenceKind {
    match name.rsplit_once('.').map(|(_, extension)| extension) {
        Some("png" | "jpg" | "jpeg" | "webp") => EvidenceKind::Capture,
        Some("mov" | "mp4" | "webm") => EvidenceKind::Video,
        _ => EvidenceKind::None,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Component {
    pub id: String,
    /// The path of its boundary file.
    pub path: String,
    pub owns: Vec<String>,
    /// Whether it also owns every listed file no other component owns, outside the files of the
    /// specs and the ignored ones.
    pub owns_rest: bool,
    pub regenerates: Vec<String>,
    pub inputs: Vec<String>,
    pub depends_on: Vec<String>,
    pub data: Vec<String>,
    pub fixtures: Vec<String>,
    pub surface: Option<String>,
    /// The ids of the screens its scenarios show; with any, every scenario names its place.
    pub screens: Vec<String>,
    pub suites: Vec<Suite>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suite {
    pub id: String,
    pub run: Vec<String>,
    pub tests: Vec<String>,
    pub results: Option<String>,
    pub timeout_minutes: u32,
    /// Where its tests look.
    pub seen_in: Place,
}

/// What the specs say of a path a branch changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Coverage {
    /// A component's boundary names it, a component owns the rest it is part of, or it is one of the files of the specs themselves, which
    /// no component owns.
    Covered { component: Option<String> },
    /// No boundary names it and an ignore pattern of the settings matches it.
    Ignored,
    /// No spec says what it does.
    Uncovered,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadedSpec {
    pub path: String,
    pub component: String,
    pub spec: Spec,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decision {
    pub id: String,
    pub path: String,
    pub title: String,
    pub status: Status,
    pub date: String,
    pub supersedes: Vec<String>,
    pub superseded_by: Option<String>,
    pub context: String,
    pub decision: String,
    pub consequences: String,
    pub confirmation: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Proposed,
    Accepted,
    Rejected,
    Superseded,
    Deprecated,
}

impl Status {
    pub fn as_str(self) -> &'static str {
        match self {
            Status::Proposed => "proposed",
            Status::Accepted => "accepted",
            Status::Rejected => "rejected",
            Status::Superseded => "superseded",
            Status::Deprecated => "deprecated",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Section {
    pub id: String,
    pub path: String,
    /// The line of its heading, from 1.
    pub line: usize,
    pub heading: String,
    /// The heading and every line up to the next section, without the comment line.
    pub text: String,
    pub explains: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Marker {
    pub path: String,
    pub line: usize,
    /// `<spec>/<scenario>`.
    pub scenario: String,
    /// The name of the test function under the marker, when one is found.
    pub test: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    Suite,
    Passes,
    Adequate,
    Judged,
    Reference,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Suite => "suite",
            Kind::Passes => "passes",
            Kind::Adequate => "adequate",
            Kind::Judged => "judged",
            Kind::Reference => "reference",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Valid,
    Missing,
    Stale,
    Unmet,
    Failed,
    Uncovered,
    /// Proved only by suites or a judgment that look below the place of the scenario.
    SeenBelow,
}

impl State {
    pub fn as_str(self) -> &'static str {
        match self {
            State::Valid => "valid",
            State::Missing => "missing",
            State::Stale => "stale",
            State::Unmet => "unmet",
            State::Failed => "failed",
            State::Uncovered => "uncovered",
            State::SeenBelow => "seen_below",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Met,
    Unmet,
}

impl Verdict {
    pub fn as_str(self) -> &'static str {
        match self {
            Verdict::Met => "met",
            Verdict::Unmet => "unmet",
        }
    }
}

/// An evidence file handed over with a judgment: its name and its bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Evidence {
    pub name: String,
    pub bytes: Vec<u8>,
}

/// What the ledger holds for one subject and kind of validation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recorded {
    pub inputs: String,
    /// `None` for a suite, which is only recorded when it passed.
    pub verdict: Option<Verdict>,
    /// The fingerprints of the evidence handed over with a judgment.
    pub evidence: Vec<String>,
}

/// A ledger file for the caller to write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub path: String,
    pub bytes: Vec<u8>,
}

/// One command of a plan, for the caller to run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    pub component: String,
    pub suite: String,
    pub arguments: Vec<String>,
    pub timeout_minutes: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    pub status: ReportStatus,
    pub items: Vec<Item>,
    /// Ledger files of subjects that no longer exist, in path order.
    pub leftover: Vec<String>,
    pub problems: Vec<Problem>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReportStatus {
    Clean,
    Pending,
    Unreadable,
}

impl ReportStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            ReportStatus::Clean => "clean",
            ReportStatus::Pending => "pending",
            ReportStatus::Unreadable => "unreadable",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    /// `<spec>/<scenario>`, `<component>/<suite>` or the id of a reference section.
    pub subject: String,
    /// Empty for a reference section.
    pub component: String,
    pub kind: Kind,
    pub state: State,
    /// For `SeenBelow`: the place the scenario needs and the suites that prove it, each with
    /// where it looks.
    pub seen_below: Option<SeenBelow>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeenBelow {
    pub seen_in: Place,
    /// `(suite id, where it looks)`, empty for a judgment.
    pub suites: Vec<(String, Place)>,
}

impl Report {
    /// The report of a project that did not load.
    pub fn unreadable(mut problems: Vec<Problem>) -> Report {
        problem::sort(&mut problems);
        Report { status: ReportStatus::Unreadable, items: Vec::new(), leftover: Vec::new(), problems }
    }

    /// The report as JSON, indented with two spaces, without a final line break.
    pub fn to_json(&self) -> String {
        report::to_json(self)
    }
}

/// What an input of a validation is to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Role {
    /// A file its component owns.
    Owned,
    /// A file its component names in `inputs`.
    Input,
    /// A file of the rest, owned by the component that owns the rest.
    Rest,
    /// A file of a component it depends on, or a dependency that came or went.
    Dependency,
    /// The id of a suite or an argument of its command.
    SuiteCommand,
    /// A pattern of a suite's `tests`.
    SuitePattern,
    /// A file a suite's `tests` match.
    SuiteTest,
    /// The canonical text of the scenario.
    Scenario,
    /// The background of its spec.
    Background,
    /// The title or a description line of its spec.
    SpecHeader,
    /// A diagram or mockup of its spec.
    SpecPart,
    /// A diagram or mockup of the scenario.
    ScenarioPart,
    /// A whole file with a test that declares the scenario.
    TestFile,
    /// The text of a test that declares the scenario, as `<path>#<test>`.
    TestFunction,
    /// A file an `@evidence` pattern matches.
    Evidence,
    /// The text of a reference section.
    SectionText,
    /// A spec, boundary or decision a reference section explains.
    Explained,
}

impl Role {
    pub fn as_str(self) -> &'static str {
        match self {
            Role::Owned => "owned",
            Role::Input => "input",
            Role::Rest => "rest",
            Role::Dependency => "dependency",
            Role::SuiteCommand => "suite_command",
            Role::SuitePattern => "suite_pattern",
            Role::SuiteTest => "suite_test",
            Role::Scenario => "scenario",
            Role::Background => "background",
            Role::SpecHeader => "spec_header",
            Role::SpecPart => "spec_part",
            Role::ScenarioPart => "scenario_part",
            Role::TestFile => "test_file",
            Role::TestFunction => "test_function",
            Role::Evidence => "evidence",
            Role::SectionText => "section_text",
            Role::Explained => "explained",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Change {
    Added,
    Removed,
    Changed,
}

impl Change {
    pub fn as_str(self) -> &'static str {
        match self {
            Change::Added => "added",
            Change::Removed => "removed",
            Change::Changed => "changed",
        }
    }
}

/// An input of a validation that one version of a project has and the other has not, or holds
/// with other contents.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputChange {
    pub role: Role,
    /// A path, `<path>#<test>`, a scenario, spec, section or component id, or a suite's argument.
    pub name: String,
    /// The component whose fingerprint brings it in, when it comes through one.
    pub through: Option<String>,
    pub change: Change,
}

/// Whether a change re-opened a validation by changing what it is about: a suite's command and
/// test files; a scenario's text, background, pictures and the test functions that declare it; a
/// judgment's scenario, pictures and evidence; a section's text and what it explains. Anything
/// else is collateral.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reach {
    Direct,
    Collateral,
}

impl Reach {
    pub fn as_str(self) -> &'static str {
        match self {
            Reach::Direct => "direct",
            Reach::Collateral => "collateral",
        }
    }
}

/// A validation whose fingerprint differs between two versions of a project, or whether a scenario
/// passes when a suite that holds one of its tests was re-opened (`Kind::Passes`, with no changes of
/// its own and the reach of the most direct of those suites).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reopened {
    pub subject: String,
    /// Empty for a reference section.
    pub component: String,
    pub kind: Kind,
    pub reach: Reach,
    pub changes: Vec<InputChange>,
}

/// How the merged tree differs from one side for a validation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergeSide {
    pub reach: Reach,
    pub changes: Vec<InputChange>,
}

/// A rule of how specs keep validations from colliding, which `lint` checks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Rule {
    /// A suite whose component owns more files than the limit and that names nothing narrower to rest on.
    CatchAllSuite,
    /// Files that the `owns` of two or more components match.
    SharedOwnership,
    /// A judgment with no `@evidence` pattern, which rests on its whole component.
    WholeComponentJudgment,
    /// A document longer than the limit that a component owns or names as an input whole.
    WholeDocument,
    /// A `depends_on` that rests on the whole of the other component.
    WholeComponentDependency,
    /// A file that the `inputs` of at least as many components as the limit name.
    UndeclaredGlobalInput,
    /// Suites whose commands are exactly the same list of arguments.
    SameCommand,
    /// A document a validation reads that cites a line of a file.
    LineReference,
}

impl Rule {
    pub fn as_str(self) -> &'static str {
        match self {
            Rule::CatchAllSuite => "catch_all_suite",
            Rule::SharedOwnership => "shared_ownership",
            Rule::WholeComponentJudgment => "whole_component_judgment",
            Rule::WholeDocument => "whole_document",
            Rule::WholeComponentDependency => "whole_component_dependency",
            Rule::UndeclaredGlobalInput => "undeclared_global_input",
            Rule::SameCommand => "same_command",
            Rule::LineReference => "line_reference",
        }
    }
}

/// What `lint` found against a rule, at a file and a line (0 for the whole file).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub rule: Rule,
    pub path: String,
    pub line: usize,
    /// The suite, scenario, document, pair of components or file it is about.
    pub subject: String,
    pub message: String,
}

/// The sizes past which `lint` reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LintLimits {
    /// The files a component may own before its suites are catch-alls.
    pub owned_files: usize,
    /// The lines a document may have before resting on it whole is reported.
    pub document_lines: usize,
    /// The components whose `inputs` may name one file before it is a global input.
    pub shared_inputs: usize,
}

impl Default for LintLimits {
    fn default() -> LintLimits {
        LintLimits { owned_files: 300, document_lines: 1000, shared_inputs: 3 }
    }
}

/// A validation whose fingerprint in a merged tree differs from at least one side.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergeReopened {
    pub subject: String,
    pub component: String,
    pub kind: Kind,
    /// How it differs from our side; `None` when it is the same there or ours has no such validation.
    pub ours: Option<MergeSide>,
    pub theirs: Option<MergeSide>,
    pub in_ours: bool,
    pub in_theirs: bool,
}

impl MergeReopened {
    /// Whether no side holds the merged fingerprint, so a validation recorded on either side
    /// does not cover the merge.
    pub fn reopened(&self) -> bool {
        (self.ours.is_some() || !self.in_ours) && (self.theirs.is_some() || !self.in_theirs)
    }

    /// Direct when the merge changed what it is about against every side that holds it: only then
    /// would a validation scoped to its subject be re-opened.
    pub fn reach(&self) -> Reach {
        match self.ours.iter().chain(self.theirs.iter()).all(|side| side.reach == Reach::Direct) {
            true => Reach::Direct,
            false => Reach::Collateral,
        }
    }
}

/// The validations whose fingerprint differs from `before` to `after`, each with the inputs that
/// changed and whether it was re-opened directly or collaterally.
pub fn reopened(before: &Project, after: &Project) -> Vec<Reopened> {
    explain::reopened(before, after)
}

/// The validations of a merged tree whose fingerprint differs from our side, their side or both.
pub fn reopened_by_merge(ours: &Project, theirs: &Project, merged: &Project) -> Vec<MergeReopened> {
    explain::reopened_by_merge(ours, theirs, merged)
}

/// The results of a test run, read from JUnit XML.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TestResults {
    cases: Vec<(String, bool)>,
}

impl TestResults {
    /// Whether a test of that name passed: at least one case is that test, and every case that is
    /// that test passed. A case is the test when its name is the test, or ends in `::` or `.`
    /// followed by it.
    pub fn passed(&self, test: &str) -> bool {
        let qualified = format!("::{test}");
        let dotted = format!(".{test}");
        let mut matching = self
            .cases
            .iter()
            .filter(|(case, _)| case == test || case.ends_with(&qualified) || case.ends_with(&dotted))
            .peekable();
        matching.peek().is_some() && matching.all(|(_, passed)| *passed)
    }
}

/// The results of a test run from JUnit XML of at most 16777216 bytes.
pub fn read_results(bytes: &[u8]) -> Result<TestResults, Problem> {
    results::read(bytes).map(|cases| TestResults { cases })
}

/// A project read in full: everything needed to report, plan, record and build packets without
/// reading a file again.
#[derive(Debug, Clone)]
pub struct Project {
    settings: Settings,
    components: Vec<Component>,
    specs: Vec<LoadedSpec>,
    decisions: Vec<Decision>,
    sections: Vec<Section>,
    markers: Vec<Marker>,
    /// The hash of the text of the test under each marker, by the path and line of the marker.
    marked_tests: BTreeMap<(String, usize), String>,
    parts: BTreeMap<String, Part>,
    rest: std::collections::BTreeSet<String>,
    listed: Vec<String>,
    hashes: BTreeMap<String, String>,
    component_fingerprints: BTreeMap<String, String>,
    ledger: BTreeMap<String, ledger::LedgerFile>,
    leftover: Vec<String>,
}

pub fn load(files: &dyn Files) -> Result<Project, Vec<Problem>> {
    project::load(files)
}

impl Project {
    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    /// Whether the specs cover, ignore or leave uncovered a path from the root of the repository.
    pub fn classify(&self, path: &str) -> Coverage {
        project::classify(self, path)
    }

    pub fn components(&self) -> &[Component] {
        &self.components
    }

    pub fn specs(&self) -> &[LoadedSpec] {
        &self.specs
    }

    pub fn decisions(&self) -> &[Decision] {
        &self.decisions
    }

    pub fn sections(&self) -> &[Section] {
        &self.sections
    }

    pub fn markers(&self) -> &[Marker] {
        &self.markers
    }

    /// The part at a path from the root of the repository, when a spec cites it.
    pub fn part(&self, path: &str) -> Option<&Part> {
        self.parts.get(path)
    }

    /// The current fingerprint of a subject for a kind of validation: `Suite` of
    /// `<component>/<suite>`, `Adequate` or `Judged` of `<spec>/<scenario>`, `Reference` of a section.
    pub fn fingerprint(&self, subject: &str, kind: Kind) -> Option<String> {
        fingerprint::of(self, subject, kind)
    }

    /// The inputs of a validation that differ between `before` and this version, components opened
    /// into the files whose change reached them; `None` when either version has no such validation.
    pub fn why(&self, before: &Project, subject: &str, kind: Kind) -> Option<Vec<InputChange>> {
        explain::why(before, self, subject, kind)
    }

    /// The path of the ledger file that holds a subject's records of a kind.
    pub fn ledger_path(&self, subject: &str, kind: Kind) -> Option<String> {
        ledger::entry_path(self, subject, kind)
    }

    /// Where the boundaries and specs make validations collide: suites, judgments, documents,
    /// dependencies and inputs that re-open more than their subject, past the given limits.
    pub fn lint(&self, files: &dyn Files, limits: &LintLimits) -> Vec<Finding> {
        lint::lint(self, files, limits)
    }

    /// The newest record the ledger holds for a subject and a kind (`Suite`, `Adequate`, `Judged`
    /// or `Reference`).
    pub fn recorded(&self, subject: &str, kind: Kind) -> Option<Recorded> {
        ledger::lookup(self, subject, kind).first().cloned()
    }

    /// Every record the ledger holds for a subject and a kind, newest first.
    pub fn records(&self, subject: &str, kind: Kind) -> Vec<Recorded> {
        ledger::lookup(self, subject, kind).to_vec()
    }

    pub fn report(&self, results: Option<&TestResults>) -> Report {
        report::build(self, results)
    }

    pub fn plan(&self, component: &str, suite: Option<&str>) -> Result<Vec<Run>, Problem> {
        ledger::plan(self, component, suite)
    }

    pub fn suite_passed(&self, component: &str, suite: &str) -> Result<Entry, Problem> {
        ledger::suite_passed(self, component, suite)
    }

    /// The ledger entry of a verdict of kind `Adequate` or `Judged` on a scenario, or `Reference`
    /// on a section, keeping what the entry already holds.
    pub fn verdict(&self, subject: &str, kind: Kind, verdict: Verdict, evidence: &[Evidence]) -> Result<Entry, Problem> {
        ledger::verdict(self, subject, kind, verdict, evidence)
    }

    pub fn packet(&self, component: &str) -> Result<String, Problem> {
        packet::build(self, component)
    }

    /// Everything the project holds, as JSON, for a caller that shows it.
    pub fn listing(&self) -> String {
        listing::build(self)
    }
}
