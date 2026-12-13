use std::collections::BTreeMap;

use serde::Serialize;

use crate::fingerprint::{self, TestInputs};
use crate::ledger::lookup;
use crate::pattern::matches;
use crate::{EvidenceKind, Item, Kind, Marker, Place, Project, Recorded, Report, ReportStatus, Scenario, SeenBelow, State, Suite, TestResults, Verdict};

const FORMAT: u32 = 1;

/// Valid when the entry holds the current fingerprint, by the verdict recorded at it.
fn recorded_state(records: &[Recorded], current: &str) -> State {
    match records.iter().find(|record| record.inputs == current) {
        _ if records.is_empty() => State::Missing,
        None => State::Stale,
        Some(record) if record.verdict == Some(Verdict::Unmet) => State::Unmet,
        Some(_) => State::Valid,
    }
}

fn severity(state: State) -> u8 {
    match state {
        State::Valid => 0,
        State::Stale => 1,
        State::Missing => 2,
        State::Unmet | State::Failed | State::Uncovered | State::SeenBelow => 3,
    }
}

pub(crate) fn build(project: &Project, results: Option<&TestResults>) -> Report {
    if !project.settings.specs.enabled {
        return Report { status: ReportStatus::Clean, items: Vec::new(), leftover: Vec::new(), problems: Vec::new() };
    }
    let mut items = Vec::new();
    let mut suite_states: BTreeMap<(String, String), State> = BTreeMap::new();
    for component in &project.components {
        for suite in &component.suites {
            let subject = format!("{}/{}", component.id, suite.id);
            let current = fingerprint::suite(project, component, suite);
            let state = recorded_state(lookup(project, &subject, Kind::Suite), &current);
            suite_states.insert((component.id.clone(), suite.id.clone()), state);
            items.push(Item { subject, component: component.id.clone(), kind: Kind::Suite, state, seen_below: None });
        }
    }
    for loaded in &project.specs {
        for scenario in &loaded.spec.scenarios {
            let subject = format!("{}/{}", loaded.spec.id, scenario.id);
            let declaring: Vec<&Marker> = project.markers.iter().filter(|marker| marker.scenario == subject).collect();
            let holding = holding_suites(project, &declaring);
            let place = scenario.place(&loaded.spec);
            let reached = holding.iter().any(|(_, suite)| suite.seen_in >= place) || judgment_reaches(scenario, place);
            let below = SeenBelow {
                seen_in: place,
                suites: holding.iter().map(|(_, suite)| (suite.id.clone(), suite.seen_in)).collect(),
            };
            let item = |kind: Kind, state: State| match state {
                State::Valid if !reached => Item {
                    subject: subject.clone(),
                    component: loaded.component.clone(),
                    kind,
                    state: State::SeenBelow,
                    seen_below: Some(below.clone()),
                },
                state => Item { subject: subject.clone(), component: loaded.component.clone(), kind, state, seen_below: None },
            };
            if declaring.is_empty() {
                if scenario.judgment.is_none() {
                    items.push(item(Kind::Passes, State::Uncovered));
                }
            } else {
                items.push(item(Kind::Passes, passes(&holding, &declaring, &suite_states, results)));
                let records = lookup(project, &subject, Kind::Adequate);
                let state = match recorded_state(records, &fingerprint::adequate(project, loaded, scenario)) {
                    State::Stale => recorded_state(records, &fingerprint::adequate_by(project, loaded, scenario, TestInputs::WholeFiles)),
                    state => state,
                };
                items.push(Item { subject: subject.clone(), component: loaded.component.clone(), kind: Kind::Adequate, state, seen_below: None });
            }
            if let Some(current) = fingerprint::judged(project, loaded, scenario) {
                items.push(item(Kind::Judged, recorded_state(lookup(project, &subject, Kind::Judged), &current)));
            }
        }
    }
    for section in &project.sections {
        let current = fingerprint::reference(project, section);
        let state = recorded_state(lookup(project, &section.id, Kind::Reference), &current);
        items.push(Item { subject: section.id.clone(), component: String::new(), kind: Kind::Reference, state, seen_below: None });
    }
    items.sort_by(|a, b| (a.subject.as_str(), a.kind.as_str()).cmp(&(b.subject.as_str(), b.kind.as_str())));
    let status =
        if items.iter().all(|item| item.state == State::Valid) { ReportStatus::Clean } else { ReportStatus::Pending };
    Report { status, items, leftover: project.leftover.clone(), problems: Vec::new() }
}

/// The suites, with their component, whose tests hold a test that declares the scenario.
fn holding_suites<'a>(project: &'a Project, declaring: &[&Marker]) -> Vec<(&'a str, &'a Suite)> {
    project
        .components
        .iter()
        .flat_map(|component| component.suites.iter().map(move |suite| (component.id.as_str(), suite)))
        .filter(|(_, suite)| declaring.iter().any(|marker| suite.tests.iter().any(|pattern| matches(pattern, &marker.path))))
        .collect()
}

/// Whether the scenario's judgment can see its place: a capture or a video anywhere, a judgment
/// without either only in `test`.
fn judgment_reaches(scenario: &Scenario, place: Place) -> bool {
    scenario.judgment.as_ref().is_some_and(|judgment| judgment.evidence != EvidenceKind::None || place == Place::Test)
}

fn passes(
    holding: &[(&str, &Suite)],
    declaring: &[&Marker],
    suite_states: &BTreeMap<(String, String), State>,
    results: Option<&TestResults>,
) -> State {
    let mut worst: Option<State> = None;
    for (component, suite) in holding {
        let state = suite_states.get(&(component.to_string(), suite.id.clone())).copied().unwrap_or(State::Missing);
        worst = Some(match worst {
            Some(previous) if severity(previous) >= severity(state) => previous,
            _ => state,
        });
    }
    let state = worst.unwrap_or(State::Missing);
    if state != State::Valid {
        return state;
    }
    let failed = results.is_some_and(|results| {
        declaring.iter().any(|marker| marker.test.as_deref().is_none_or(|test| !results.passed(test)))
    });
    if failed { State::Failed } else { State::Valid }
}

#[derive(Serialize)]
struct JsonReport<'a> {
    format: u32,
    status: &'static str,
    items: Vec<JsonItem<'a>>,
    leftover: &'a [String],
    problems: Vec<JsonProblem<'a>>,
}

#[derive(Serialize)]
struct JsonItem<'a> {
    subject: &'a str,
    component: &'a str,
    kind: &'static str,
    state: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    seen_in: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    suites: Option<Vec<JsonSuitePlace<'a>>>,
}

#[derive(Serialize)]
struct JsonSuitePlace<'a> {
    id: &'a str,
    seen_in: &'static str,
}

#[derive(Serialize)]
pub(crate) struct JsonProblem<'a> {
    code: &'static str,
    path: &'a str,
    line: usize,
    message: &'a str,
}

pub(crate) fn to_json(report: &Report) -> String {
    let json = JsonReport {
        format: FORMAT,
        status: report.status.as_str(),
        items: report
            .items
            .iter()
            .map(|item| JsonItem {
                subject: &item.subject,
                component: &item.component,
                kind: item.kind.as_str(),
                state: item.state.as_str(),
                seen_in: item.seen_below.as_ref().map(|below| below.seen_in.as_str()),
                suites: item.seen_below.as_ref().map(|below| {
                    below.suites.iter().map(|(id, place)| JsonSuitePlace { id, seen_in: place.as_str() }).collect()
                }),
            })
            .collect(),
        leftover: &report.leftover,
        problems: report
            .problems
            .iter()
            .map(|found| JsonProblem { code: found.code.as_str(), path: &found.path, line: found.line, message: &found.message })
            .collect(),
    };
    serde_json::to_string_pretty(&json).unwrap_or_default()
}
