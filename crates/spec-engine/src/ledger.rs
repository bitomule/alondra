// implements: spec-engine-ledger
use serde::Deserialize;

use crate::fingerprint::{self, is_fingerprint, of_bytes};
use crate::problem::{TOML_MAX_BYTES, problem, toml_line, too_large};
use crate::{Code, Entry, Evidence, EvidenceKind, Format, Kind, Problem, Project, Recorded, Run, Verdict, evidence_kind};

const EXTENSION: &str = ".toml";
const SUITES: &str = "suites";
const SCENARIOS: &str = "scenarios";
const REFERENCE: &str = "reference";

/// The most fingerprints an entry of format 2 keeps for one kind of validation.
pub(crate) const KEPT: usize = 8;

/// How many fingerprints an entry of `format` keeps for one kind of validation.
fn kept(format: Format) -> usize {
    match format {
        Format::One => 1,
        Format::Two => KEPT,
    }
}

/// What one ledger file holds: for each kind, its records newest first.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct LedgerFile {
    pub(crate) suite: Vec<Recorded>,
    pub(crate) adequate: Vec<Recorded>,
    pub(crate) judged: Vec<Recorded>,
    pub(crate) reference: Vec<Recorded>,
}

/// What a ledger file is about, from its path.
pub(crate) enum Subject {
    Suite { component: String, suite: String },
    Scenario { component: String, scenario: String },
    Reference { section: String },
}

/// What a ledger file holds, from its keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shape {
    Suite,
    Scenario,
    Reference,
}

impl Subject {
    fn shape(&self) -> Shape {
        match self {
            Subject::Suite { .. } => Shape::Suite,
            Subject::Scenario { .. } => Shape::Scenario,
            Subject::Reference { .. } => Shape::Reference,
        }
    }
}

/// One value, as format 1 writes it, or a list of them, as format 2 does.
#[derive(Deserialize)]
#[serde(untagged)]
enum OneOrMany<T> {
    One(T),
    Many(Vec<T>),
}

impl<T> OneOrMany<T> {
    fn into_vec(self) -> Vec<T> {
        match self {
            OneOrMany::One(value) => vec![value],
            OneOrMany::Many(values) => values,
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AnyFile {
    inputs: Option<OneOrMany<String>>,
    adequate: Option<OneOrMany<Table>>,
    judged: Option<OneOrMany<Table>>,
    reference: Option<OneOrMany<Table>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Table {
    inputs: String,
    verdict: String,
    #[serde(default)]
    evidence: Vec<String>,
}

pub(crate) fn ledger_dir(specs_dir: &str) -> String {
    format!("{specs_dir}/ledger")
}

pub(crate) fn classify(ledger: &str, path: &str) -> Option<Subject> {
    let rest = path.strip_prefix(ledger)?.strip_prefix('/')?;
    let segments: Vec<&str> = rest.split('/').collect();
    fn named(name: &str) -> Option<String> {
        name.strip_suffix(EXTENSION).filter(|stem| !stem.is_empty()).map(str::to_string)
    }
    match segments.as_slice() {
        [folder, name] if *folder == REFERENCE => Some(Subject::Reference { section: named(name)? }),
        [component, folder, name] if *folder == SUITES => {
            Some(Subject::Suite { component: component.to_string(), suite: named(name)? })
        }
        [component, folder, spec, name] if *folder == SCENARIOS => Some(Subject::Scenario {
            component: component.to_string(),
            scenario: format!("{spec}/{}", named(name)?),
        }),
        _ => None,
    }
}

fn invalid(path: &str, line: usize, message: impl Into<String>) -> Problem {
    problem(Code::InvalidLedger, path, line, message)
}

fn checked_fingerprint(path: &str, value: &str) -> Result<(), Problem> {
    if is_fingerprint(value) {
        Ok(())
    } else {
        Err(invalid(path, 0, format!("{value:?} is not a fingerprint")))
    }
}

fn recorded(path: &str, table: Table) -> Result<Recorded, Problem> {
    checked_fingerprint(path, &table.inputs)?;
    for evidence in &table.evidence {
        checked_fingerprint(path, evidence)?;
    }
    let verdict = match table.verdict.as_str() {
        "met" => Verdict::Met,
        "unmet" => Verdict::Unmet,
        other => return Err(invalid(path, 0, format!("{other:?} is not a verdict"))),
    };
    Ok(Recorded { inputs: table.inputs, verdict: Some(verdict), evidence: table.evidence })
}

/// The values of a key, refusing one written as an empty list.
fn listed<T>(path: &str, name: &str, values: Option<OneOrMany<T>>) -> Result<Vec<T>, Problem> {
    match values.map(OneOrMany::into_vec) {
        Some(values) if values.is_empty() => Err(invalid(path, 0, format!("{name} holds no fingerprint"))),
        values => Ok(values.unwrap_or_default()),
    }
}

fn records(path: &str, name: &str, tables: Option<OneOrMany<Table>>) -> Result<Vec<Recorded>, Problem> {
    listed(path, name, tables)?.into_iter().map(|table| recorded(path, table)).collect()
}

fn checked_kind(path: &str, name: &str, records: &[Recorded]) -> Result<(), Problem> {
    if records.len() > KEPT {
        return Err(invalid(path, 0, format!("{name} holds {} fingerprints, more than {KEPT}", records.len())));
    }
    for (index, record) in records.iter().enumerate() {
        if records[..index].iter().any(|earlier| earlier.inputs == record.inputs) {
            return Err(invalid(path, 0, format!("{name} holds {:?} twice", record.inputs)));
        }
    }
    Ok(())
}

/// The problem of a file that TOML refused at a table it had already written, as releases 0.3.86 to
/// 0.3.92 left it.
fn repeated_table(path: &str, source: &str, line: usize) -> Option<Problem> {
    let mut lines = source.lines().map(str::trim);
    let earlier: Vec<&str> = lines.by_ref().take(line.checked_sub(1)?).collect();
    let header = lines.next()?;
    let name = ["adequate", "judged", REFERENCE].into_iter().find(|name| header == format!("[{name}]"))?;
    earlier.contains(&header).then(|| {
        invalid(path, line, format!("the table [{name}] is repeated: write each [{name}] header of this file as [[{name}]], which keeps every record"))
    })
}

/// Reads a ledger file of either format, and what it holds from its keys: `None` when it holds no
/// record at all.
fn parse(path: &str, bytes: &[u8]) -> Result<(Option<Shape>, LedgerFile), Problem> {
    if let Some(found) = too_large(path, bytes, TOML_MAX_BYTES) {
        return Err(found);
    }
    let source = std::str::from_utf8(bytes).map_err(|_| invalid(path, 0, "the ledger file is not valid UTF-8"))?;
    let parsed: AnyFile = toml::from_str(source).map_err(|failure| {
        let line = toml_line(source, &failure);
        repeated_table(path, source, line).unwrap_or_else(|| invalid(path, line, failure.message().to_string()))
    })?;
    let suite = listed(path, "inputs", parsed.inputs)?;
    for inputs in &suite {
        checked_fingerprint(path, inputs)?;
    }
    let file = LedgerFile {
        suite: suite.into_iter().map(|inputs| Recorded { inputs, verdict: None, evidence: Vec::new() }).collect(),
        adequate: records(path, "adequate", parsed.adequate)?,
        judged: records(path, "judged", parsed.judged)?,
        reference: records(path, "reference", parsed.reference)?,
    };
    for (name, kind) in [("inputs", &file.suite), ("adequate", &file.adequate), ("judged", &file.judged), ("reference", &file.reference)] {
        checked_kind(path, name, kind)?;
    }
    let holds = |records: &Vec<Recorded>| !records.is_empty();
    let shape = match (holds(&file.suite), holds(&file.adequate) || holds(&file.judged), holds(&file.reference)) {
        (false, false, false) => None,
        (true, false, false) => Some(Shape::Suite),
        (false, true, false) => Some(Shape::Scenario),
        (false, false, true) => Some(Shape::Reference),
        _ => return Err(invalid(path, 0, "the file mixes the records of a suite, a scenario and a reference section")),
    };
    Ok((shape, file))
}

pub(crate) fn read(path: &str, subject: &Subject, bytes: &[u8]) -> Result<LedgerFile, Problem> {
    let (shape, file) = parse(path, bytes)?;
    match (subject.shape(), shape) {
        (Shape::Scenario, None) => Ok(file),
        (expected, Some(found)) if expected == found => Ok(file),
        (Shape::Suite, _) => Err(invalid(path, 0, "the entry of a suite holds only inputs")),
        (Shape::Scenario, _) => Err(invalid(path, 0, "the entry of a scenario holds only [[adequate]] and [[judged]] records")),
        (Shape::Reference, _) => Err(invalid(path, 0, "the entry of a reference section holds only [[reference]] records")),
    }
}

/// `record` first, then the records of `earlier` at other fingerprints, keeping the newest the
/// format holds.
fn recorded_first(format: Format, record: Recorded, earlier: &[Recorded]) -> Vec<Recorded> {
    let mut records: Vec<Recorded> = earlier.iter().filter(|kept| kept.inputs != record.inputs).cloned().collect();
    records.insert(0, record);
    records.truncate(kept(format));
    records
}

fn rank(verdict: Option<Verdict>) -> u8 {
    match verdict {
        None => 0,
        Some(Verdict::Met) => 1,
        Some(Verdict::Unmet) => 2,
    }
}

/// The newest record of each side in turn, ours first, each fingerprint once, keeping the newest.
/// A fingerprint both sides recorded keeps the record whose verdict objects. Every format keeps as
/// many as format 2 does, so that a join drops nothing to fit the older one.
fn joined_kind(ours: &[Recorded], theirs: &[Recorded]) -> Vec<Recorded> {
    let mut joined: Vec<Recorded> = Vec::new();
    for index in 0..ours.len().max(theirs.len()) {
        for side in [ours, theirs] {
            let Some(record) = side.get(index) else { continue };
            match joined.iter_mut().find(|kept| kept.inputs == record.inputs) {
                Some(kept) if rank(record.verdict) > rank(kept.verdict) => *kept = record.clone(),
                Some(_) => {}
                None => joined.push(record.clone()),
            }
        }
    }
    joined.truncate(KEPT);
    joined
}

/// The bytes of one version of an entry joined with another, `path` naming the entry. A kind that
/// holds one record is written in `format`, and one that holds several as a list.
pub(crate) fn join(path: &str, format: Format, ours: &[u8], theirs: &[u8]) -> Result<Vec<u8>, Problem> {
    let side = |name: &str, bytes: &[u8]| {
        parse(path, bytes).map_err(|found| Problem { message: format!("{name}: {}", found.message), ..found })
    };
    let (our_shape, ours) = side("our version", ours)?;
    let (their_shape, theirs) = side("their version", theirs)?;
    let shape = match (our_shape, their_shape) {
        (Some(one), Some(other)) if one != other => {
            return Err(invalid(path, 0, "their version holds another kind of entry than our version"));
        }
        (one, other) => one.or(other),
    };
    let file = LedgerFile {
        suite: joined_kind(&ours.suite, &theirs.suite),
        adequate: joined_kind(&ours.adequate, &theirs.adequate),
        judged: joined_kind(&ours.judged, &theirs.judged),
        reference: joined_kind(&ours.reference, &theirs.reference),
    };
    Ok(match shape {
        Some(Shape::Suite) => suite_bytes(format, &file.suite),
        Some(Shape::Reference) => tables(format, &[(REFERENCE, &file.reference)]),
        Some(Shape::Scenario) | None => tables(format, &[("adequate", &file.adequate), ("judged", &file.judged)]),
    }
    .into_bytes())
}

/// A problem when the file holds a judgment, written without evidence, of a scenario whose
/// judgment needs some.
pub(crate) fn missing_evidence(project: &Project, path: &str, subject: &Subject, file: &LedgerFile) -> Option<Problem> {
    let Subject::Scenario { scenario, .. } = subject else { return None };
    let (_, found) = project.scenario(scenario)?;
    let needed = found.judgment.as_ref()?.evidence;
    (needed != EvidenceKind::None && file.judged.iter().any(|judged| judged.evidence.is_empty())).then(|| {
        problem(
            Code::EvidenceRequired,
            path,
            0,
            format!("{scenario} needs at least one {} file as evidence, and the judgment lists none", needed.as_str()),
        )
    })
}

pub(crate) fn subject_exists(project: &Project, subject: &Subject) -> bool {
    match subject {
        Subject::Suite { component, suite } => project
            .components
            .iter()
            .any(|found| found.id == *component && found.suites.iter().any(|candidate| candidate.id == *suite)),
        Subject::Scenario { component, scenario } => {
            project.scenario(scenario).is_some_and(|(loaded, _)| loaded.component == *component)
        }
        Subject::Reference { section } => project.sections.iter().any(|found| found.id == *section),
    }
}

fn suite_path(project: &Project, component: &str, suite: &str) -> String {
    format!("{}/{component}/{SUITES}/{suite}{EXTENSION}", ledger_dir(&project.settings.specs.dir))
}

fn scenario_path(project: &Project, component: &str, subject: &str) -> String {
    format!("{}/{component}/{SCENARIOS}/{subject}{EXTENSION}", ledger_dir(&project.settings.specs.dir))
}

fn reference_path(project: &Project, section: &str) -> String {
    format!("{}/{REFERENCE}/{section}{EXTENSION}", ledger_dir(&project.settings.specs.dir))
}

pub(crate) fn entry_path(project: &Project, subject: &str, kind: Kind) -> Option<String> {
    match kind {
        Kind::Suite => subject.split_once('/').map(|(component, suite)| suite_path(project, component, suite)),
        Kind::Adequate | Kind::Judged => {
            project.scenario(subject).map(|(loaded, _)| scenario_path(project, &loaded.component, subject))
        }
        Kind::Reference => Some(reference_path(project, subject)),
        Kind::Passes => None,
    }
}

/// The records of a subject for one kind, newest first.
pub(crate) fn lookup<'a>(project: &'a Project, subject: &str, kind: Kind) -> &'a [Recorded] {
    let found = match kind {
        Kind::Suite => subject
            .split_once('/')
            .and_then(|(component, suite)| project.ledger.get(&suite_path(project, component, suite)))
            .map(|file| &file.suite),
        Kind::Adequate | Kind::Judged => project.scenario(subject).and_then(|(loaded, _)| {
            let file = project.ledger.get(&scenario_path(project, &loaded.component, subject))?;
            Some(if kind == Kind::Adequate { &file.adequate } else { &file.judged })
        }),
        Kind::Reference => project.ledger.get(&reference_path(project, subject)).map(|file| &file.reference),
        Kind::Passes => None,
    };
    found.map(Vec::as_slice).unwrap_or_default()
}

fn unknown_component(component: &str) -> Problem {
    problem(Code::UnknownComponent, "", 0, format!("there is no component {component:?}"))
}

fn unknown_suite(component: &str, suite: &str) -> Problem {
    problem(Code::UnknownSuite, "", 0, format!("the component {component:?} has no suite {suite:?}"))
}

fn unknown_subject(subject: &str, kind: Kind) -> Problem {
    problem(Code::UnknownSubject, "", 0, format!("there is nothing to record as {} for {subject:?}", kind.as_str()))
}

pub(crate) fn plan(project: &Project, component: &str, suite: Option<&str>) -> Result<Vec<Run>, Problem> {
    let found = project.components.iter().find(|candidate| candidate.id == component).ok_or_else(|| unknown_component(component))?;
    let suites: Vec<_> = match suite {
        Some(id) => {
            let chosen = found.suites.iter().find(|candidate| candidate.id == id).ok_or_else(|| unknown_suite(component, id))?;
            vec![chosen]
        }
        None => found.suites.iter().collect(),
    };
    Ok(suites
        .into_iter()
        .map(|chosen| Run {
            component: found.id.clone(),
            suite: chosen.id.clone(),
            arguments: chosen.run.clone(),
            timeout_minutes: chosen.timeout_minutes,
        })
        .collect())
}

pub(crate) fn suite_passed(project: &Project, component: &str, suite: &str) -> Result<Entry, Problem> {
    let found = project.components.iter().find(|candidate| candidate.id == component).ok_or_else(|| unknown_component(component))?;
    let chosen = found.suites.iter().find(|candidate| candidate.id == suite).ok_or_else(|| unknown_suite(component, suite))?;
    let inputs = fingerprint::suite(project, found, chosen);
    let path = suite_path(project, component, suite);
    let earlier = project.ledger.get(&path).map(|file| file.suite.as_slice()).unwrap_or_default();
    let format = project.settings.format;
    let records = recorded_first(format, Recorded { inputs, verdict: None, evidence: Vec::new() }, earlier);
    Ok(Entry { path, bytes: suite_bytes(format, &records).into_bytes() })
}

fn suite_bytes(format: Format, records: &[Recorded]) -> String {
    let quoted: Vec<String> = records.iter().map(|record| format!("\"{}\"", record.inputs)).collect();
    match (format, quoted.as_slice()) {
        (Format::One, [only]) => format!("inputs = {only}\n"),
        _ => format!("inputs = [{}]\n", quoted.join(", ")),
    }
}

fn table(format: Format, name: &str, entry: &Recorded) -> String {
    let mut out = match format {
        Format::One => format!("[{name}]\ninputs = \"{}\"\n", entry.inputs),
        Format::Two => format!("[[{name}]]\ninputs = \"{}\"\n", entry.inputs),
    };
    if let Some(verdict) = entry.verdict {
        out.push_str(&format!("verdict = \"{}\"\n", verdict.as_str()));
    }
    if !entry.evidence.is_empty() {
        let quoted: Vec<String> = entry.evidence.iter().map(|evidence| format!("\"{evidence}\"")).collect();
        out.push_str(&format!("evidence = [{}]\n", quoted.join(", ")));
    }
    out
}

/// Every record of each kind, a blank line between records. A kind with several records is written
/// as a list whatever the format, because one table cannot be written twice.
fn tables(format: Format, kinds: &[(&str, &Vec<Recorded>)]) -> String {
    let blocks: Vec<String> = kinds
        .iter()
        .flat_map(|(name, records)| {
            let format = if records.len() > 1 { Format::Two } else { format };
            records.iter().map(move |record| table(format, name, record))
        })
        .collect();
    blocks.join("\n")
}

fn has_evidence(evidence: &[Evidence], kind: EvidenceKind) -> bool {
    evidence.iter().any(|file| evidence_kind(&file.name) == kind)
}

pub(crate) fn verdict(
    project: &Project,
    subject: &str,
    kind: Kind,
    verdict: Verdict,
    evidence: &[Evidence],
) -> Result<Entry, Problem> {
    let format = project.settings.format;
    match kind {
        Kind::Adequate | Kind::Judged => {
            let (loaded, scenario) = project.scenario(subject).ok_or_else(|| unknown_subject(subject, kind))?;
            let path = scenario_path(project, &loaded.component, subject);
            let mut file = project.ledger.get(&path).cloned().unwrap_or_default();
            if kind == Kind::Adequate {
                if !project.markers.iter().any(|marker| marker.scenario == subject) {
                    return Err(unknown_subject(subject, kind));
                }
                let inputs = fingerprint::adequate(project, loaded, scenario);
                file.adequate = recorded_first(format, Recorded { inputs, verdict: Some(verdict), evidence: Vec::new() }, &file.adequate);
            } else {
                let Some(judgment) = &scenario.judgment else {
                    return Err(problem(Code::NotJudged, "", 0, format!("{subject} is not a judgment")));
                };
                let needed = judgment.evidence;
                if needed != EvidenceKind::None && !has_evidence(evidence, needed) {
                    return Err(problem(
                        Code::EvidenceRequired,
                        "",
                        0,
                        format!("{subject} needs at least one {} file as evidence", needed.as_str()),
                    ));
                }
                let inputs = fingerprint::judged(project, loaded, scenario).unwrap_or_default();
                let fingerprints = evidence.iter().map(|file| of_bytes(&file.bytes)).collect();
                file.judged = recorded_first(format, Recorded { inputs, verdict: Some(verdict), evidence: fingerprints }, &file.judged);
            }
            Ok(Entry { path, bytes: tables(format, &[("adequate", &file.adequate), ("judged", &file.judged)]).into_bytes() })
        }
        Kind::Reference => {
            let section =
                project.sections.iter().find(|section| section.id == subject).ok_or_else(|| unknown_subject(subject, kind))?;
            let inputs = fingerprint::reference(project, section);
            let path = reference_path(project, subject);
            let earlier = project.ledger.get(&path).map(|file| file.reference.as_slice()).unwrap_or_default();
            let records = recorded_first(format, Recorded { inputs, verdict: Some(verdict), evidence: Vec::new() }, earlier);
            Ok(Entry { path, bytes: tables(format, &[(REFERENCE, &records)]).into_bytes() })
        }
        Kind::Suite | Kind::Passes => Err(unknown_subject(subject, kind)),
    }
}
