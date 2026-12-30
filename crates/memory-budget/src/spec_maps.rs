// implements: daemon-memory
//! What the spec maps of open tasks take: the scenario of `specs/daemon-memory/spec-maps.feature`
//! about memory.
use crate::allocation::kept_by;
use crate::home::{Home, SMALL, Shape};
use crate::runtime::open;
use alondra_domain_model::{ApprovedSpecs, ProbataMap, SpecLevel, SpecMode, TaskSpecs};
use rusqlite::{Connection, params};
use serde_json::json;

const MAP_BYTES: usize = 1024 * 1024;

/// A map of 1 MB of text, of the many small values a map of real specs holds.
fn map() -> ProbataMap {
    let rules: Vec<_> = (0..).map(|n| json!({ "view": "rule", "ref": format!("billing/refunds/rule-{n}"), "change": "new", "title": "Refund what is left", "steps": [{ "keyword": "Then", "text": "the buyer gets it" }] }))
        .scan(0, |bytes, rule| {
            *bytes += rule.to_string().len() + 1;
            (*bytes <= MAP_BYTES).then_some(rule)
        }).collect();
    ProbataMap { views: json!({ "views": rules }), ..ProbataMap::default() }
}

fn home_with(map: Option<ProbataMap>) -> Home {
    let home = Home::built(&Shape { tasks: 20, running: 1, ended_events: 60, busiest_events: 3, running_events: 2, cards: 0, validations: 0, outputs: 0, ..SMALL });
    let approved = ApprovedSpecs { card: "i-1".into(), revision: Default::default(), level: SpecLevel::Light, mode: SpecMode::Committed, files: Default::default(), before: Default::default(), dirs: Default::default(), parts: Default::default(), unwritten: Default::default(), kept: Default::default(), rest: vec![], probata: map.map(Into::into), named: Default::default() };
    let specs = serde_json::to_string(&TaskSpecs { approved: Some(approved), ..TaskSpecs::default() }).unwrap();
    Connection::open(home.database()).unwrap().execute("INSERT INTO task_specs(task_id,specs) VALUES('running-0',?1)", params![specs]).unwrap();
    home
}

fn kept_by_opening(home: &Home) -> i64 {
    let (runtime, kept) = kept_by(|| open(home));
    drop(runtime);
    kept
}

// spec: daemon-memory/spec-maps/an-open-task-holds-its-spec-map-in-little-more-than-its-text
#[test]
fn an_open_task_holds_its_spec_map_in_little_more_than_its_text() {
    let (without, with) = (home_with(None), home_with(Some(map())));
    let grown = kept_by_opening(&with) - kept_by_opening(&without);
    assert!(grown <= 1_310_720, "the map of 1 MB of text takes {} KB", grown / 1024);
}
