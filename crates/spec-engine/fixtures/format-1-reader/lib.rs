// implements: spec-engine
//! The reader of format 1 of the specs ledger, exactly as the engine had it before format 2
//! existed: `crates/spec-engine/src/ledger.rs` at the parent of df17271ea, its constants (lines 7
//! to 10) and lines 12 to 131. A branch made before format 2 reads its ledger with this code, so a
//! test hands it what a project of `format = 1` writes today. The helpers above the copy stand in
//! for the engine's private ones it calls; everything between the two marks is copied unchanged.
#![allow(dead_code)]

use alondra_spec_engine::{Code, Problem, Recorded, Verdict};
use serde::Deserialize;

const TOML_MAX_BYTES: usize = 65_536;

fn problem(code: Code, path: &str, line: usize, message: impl Into<String>) -> Problem {
    Problem { code, path: path.to_string(), line, message: message.into() }
}

fn too_large(path: &str, bytes: &[u8], max: usize) -> Option<Problem> {
    (bytes.len() > max)
        .then(|| problem(Code::TooLarge, path, 0, format!("the file has {} bytes, more than {max}", bytes.len())))
}

fn toml_line(source: &str, failure: &toml::de::Error) -> usize {
    match failure.span() {
        Some(span) => source.as_bytes().iter().take(span.start).filter(|byte| **byte == b'\n').count() + 1,
        None => 0,
    }
}

fn is_fingerprint(value: &str) -> bool {
    match value.split_once(':') {
        Some(("sha256", digits)) => digits.len() == 64 && digits.chars().all(|c| matches!(c, '0'..='9' | 'a'..='f')),
        _ => false,
    }
}

const EXTENSION: &str = ".toml";
const SUITES: &str = "suites";
const SCENARIOS: &str = "scenarios";
const REFERENCE: &str = "reference";

// ---- copied unchanged ----

/// What one ledger file holds.
#[derive(Debug, Clone, Default)]
pub(crate) struct LedgerFile {
    pub(crate) suite: Option<Recorded>,
    pub(crate) adequate: Option<Recorded>,
    pub(crate) judged: Option<Recorded>,
    pub(crate) reference: Option<Recorded>,
}

/// What a ledger file is about, from its path.
pub(crate) enum Subject {
    Suite { component: String, suite: String },
    Scenario { component: String, scenario: String },
    Reference { section: String },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SuiteFile {
    inputs: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ScenarioFile {
    adequate: Option<Table>,
    judged: Option<Table>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReferenceFile {
    reference: Table,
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

fn parse<T: for<'de> Deserialize<'de>>(path: &str, source: &str) -> Result<T, Problem> {
    toml::from_str(source).map_err(|failure| invalid(path, toml_line(source, &failure), failure.message().to_string()))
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

pub(crate) fn read(path: &str, subject: &Subject, bytes: &[u8]) -> Result<LedgerFile, Problem> {
    if let Some(found) = too_large(path, bytes, TOML_MAX_BYTES) {
        return Err(found);
    }
    let source = std::str::from_utf8(bytes).map_err(|_| invalid(path, 0, "the ledger file is not valid UTF-8"))?;
    let mut file = LedgerFile::default();
    match subject {
        Subject::Suite { .. } => {
            let parsed: SuiteFile = parse(path, source)?;
            checked_fingerprint(path, &parsed.inputs)?;
            file.suite = Some(Recorded { inputs: parsed.inputs, verdict: None, evidence: Vec::new() });
        }
        Subject::Scenario { .. } => {
            let parsed: ScenarioFile = parse(path, source)?;
            file.adequate = parsed.adequate.map(|table| recorded(path, table)).transpose()?;
            file.judged = parsed.judged.map(|table| recorded(path, table)).transpose()?;
        }
        Subject::Reference { .. } => {
            let parsed: ReferenceFile = parse(path, source)?;
            file.reference = Some(recorded(path, parsed.reference)?);
        }
    }
    Ok(file)
}

// ---- end of the copy ----

/// What the reader of format 1 finds in one ledger file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Read {
    pub suite: Option<Recorded>,
    pub adequate: Option<Recorded>,
    pub judged: Option<Recorded>,
    pub reference: Option<Recorded>,
}

/// The ledger file at `path`, under the specs folder `specs_dir`, as a branch made before format 2
/// reads it: `None` when its path names nothing the ledger holds.
pub fn read_entry(specs_dir: &str, path: &str, bytes: &[u8]) -> Option<Result<Read, Problem>> {
    let subject = classify(&ledger_dir(specs_dir), path)?;
    Some(read(path, &subject, bytes).map(|file| Read { suite: file.suite, adequate: file.adequate, judged: file.judged, reference: file.reference }))
}
