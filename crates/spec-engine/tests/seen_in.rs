use alondra_spec_engine::{Code, Kind, Place, Project, State, read_spec, write_spec};
use serde_json::{Value, json};

use crate::support::{
    BOUNDARY_PATH, REFUNDS_PATH, Tree, billing, boundary_keys, codes, line_of, problems, project, record_everything, state,
    test_file,
};

const SHOWN: &str = "billing.refunds/shown";

fn with_scenario(tree: &mut Tree, tags: &str, id: &str) {
    let text = tree.text(REFUNDS_PATH);
    tree.put(REFUNDS_PATH, &format!("{text}\n  @id:{id} {tags}\n  Scenario: The refund {id}\n    Given a refunded order\n    Then the refund is {id}\n"));
}

fn tag_feature(tree: &mut Tree, tag: &str) {
    tree.edit(REFUNDS_PATH, "@spec:billing.refunds\n", &format!("@spec:billing.refunds\n{tag}\n"));
}

fn add_suite(tree: &mut Tree, id: &str, place: Option<&str>) {
    let text = tree.text(BOUNDARY_PATH);
    let place = place.map(|place| format!("seen_in = \"{place}\"\n")).unwrap_or_default();
    tree.put(
        BOUNDARY_PATH,
        &format!("{text}\n[[suite]]\nid = \"{id}\"\nrun = [\"bazelisk\", \"test\", \"//crates/billing:{id}\"]\ntests = [\"crates/billing/{id}/**/*.rs\"]\n{place}"),
    );
}

fn place_of(project: &Project, subject: &str) -> Place {
    let (spec_id, scenario_id) = subject.split_once('/').unwrap();
    let loaded = project.specs().iter().find(|loaded| loaded.spec.id == spec_id).unwrap();
    let scenario = loaded.spec.scenarios.iter().find(|scenario| scenario.id == scenario_id).unwrap();
    scenario.place(&loaded.spec)
}

fn suite_place(project: &Project, suite: &str) -> Place {
    project.components()[0].suites.iter().find(|found| found.id == suite).unwrap().seen_in
}

// spec: spec-engine.seen-in/tag-names-the-place
#[test]
fn a_scenario_is_seen_in_the_place_it_names() {
    for (tag, place) in [("@seen-in:test", Place::Test), ("@seen-in:snapshot", Place::Snapshot), ("@seen-in:app", Place::App)] {
        let mut tree = billing();
        with_scenario(&mut tree, tag, "shown");

        assert_eq!(place_of(&project(&tree), SHOWN), place, "{tag}");
    }
}

// spec: spec-engine.seen-in/unknown-place-is-a-problem
#[test]
fn a_place_the_engine_does_not_know_is_an_unknown_tag() {
    let mut tree = billing();
    with_scenario(&mut tree, "@seen-in:browser", "shown");

    let found = problems(&tree);

    assert_eq!(codes(&found), [Code::UnknownTag], "{found:#?}");
    assert_eq!((found[0].path.as_str(), found[0].line), (REFUNDS_PATH, line_of(&tree.text(REFUNDS_PATH), "@seen-in:browser")));
}

// spec: spec-engine.seen-in/feature-place-is-the-default
#[test]
fn the_place_of_the_feature_is_the_place_of_a_scenario_that_names_none() {
    let mut tree = billing();
    tag_feature(&mut tree, "@seen-in:snapshot");
    with_scenario(&mut tree, "@seen-in:app", "shown");
    with_scenario(&mut tree, "", "plain");

    let loaded = project(&tree);

    assert_eq!(place_of(&loaded, SHOWN), Place::App);
    assert_eq!(place_of(&loaded, "billing.refunds/plain"), Place::Snapshot);
}

// spec: spec-engine.seen-in/suite-declares-its-place
#[test]
fn a_suite_looks_where_it_says_and_at_test_when_it_says_nothing() {
    let mut tree = billing();
    add_suite(&mut tree, "render", Some("snapshot"));
    add_suite(&mut tree, "e2e", Some("app"));

    let loaded = project(&tree);

    assert_eq!(suite_place(&loaded, "unit"), Place::Test);
    assert_eq!(suite_place(&loaded, "render"), Place::Snapshot);
    assert_eq!(suite_place(&loaded, "e2e"), Place::App);
}

// spec: spec-engine.seen-in/unknown-suite-place-is-a-problem
#[test]
fn a_suite_with_a_place_the_engine_does_not_know_is_an_invalid_boundary() {
    let mut tree = billing();
    tree.edit(BOUNDARY_PATH, "tests = [\"crates/billing/tests/**/*.rs\"]\n", "tests = [\"crates/billing/tests/**/*.rs\"]\nseen_in = \"browser\"\n");

    let found = problems(&tree);

    assert_eq!(codes(&found), [Code::InvalidBoundary], "{found:#?}");
    assert_eq!((found[0].path.as_str(), found[0].line), (BOUNDARY_PATH, line_of(&tree.text(BOUNDARY_PATH), "seen_in")));
}

// spec: spec-engine.seen-in/screens-need-a-place
#[test]
fn a_component_with_screens_needs_the_place_of_every_scenario() {
    let mut tree = billing();
    boundary_keys(&mut tree, "billing", "screens = [\"task-detail\"]\n");
    tree.edit(REFUNDS_PATH, "@id:full\n", "@id:full @seen-in:app\n");
    tree.edit(REFUNDS_PATH, "@id:partial\n", "@id:partial @seen-in:test\n");

    let found = problems(&tree);

    assert_eq!(codes(&found), [Code::SeenInRequired], "{found:#?}");
    let line = line_of(&tree.text(REFUNDS_PATH), "Scenario: Billing uses no other component");
    assert_eq!((found[0].path.as_str(), found[0].line), (REFUNDS_PATH, line));

    tag_feature(&mut tree, "@seen-in:test");
    project(&tree);
}

// spec: spec-engine.seen-in/invalid-screen-id-is-a-problem
#[test]
fn a_screen_that_is_not_an_identifier_is_an_invalid_identifier() {
    let mut tree = billing();
    boundary_keys(&mut tree, "billing", "screens = [\"Task Detail\"]\n");
    tag_feature(&mut tree, "@seen-in:app");

    let found = problems(&tree);

    assert_eq!(codes(&found), [Code::InvalidIdentifier], "{found:#?}");
    assert_eq!((found[0].path.as_str(), found[0].line), (BOUNDARY_PATH, line_of(&tree.text(BOUNDARY_PATH), "screens")));
}

// spec: spec-engine.seen-in/no-screens-no-place-needed
#[test]
fn a_component_without_screens_loads_and_its_scenarios_are_seen_in_test() {
    let tree = billing();

    let loaded = project(&tree);

    assert!(loaded.components()[0].screens.is_empty());
    assert_eq!(place_of(&loaded, "billing.refunds/full"), Place::Test);
}

// spec: spec-engine.seen-in/proof-below-the-place
#[test]
fn a_scenario_proved_only_by_suites_below_its_place_is_seen_below() {
    let rows: [(&str, &[&str], State); 5] = [
        ("snapshot", &["unit"], State::SeenBelow),
        ("snapshot", &["unit", "render"], State::Valid),
        ("snapshot", &["e2e"], State::Valid),
        ("app", &["render"], State::SeenBelow),
        ("test", &["unit"], State::Valid),
    ];
    for (place, suites, expected) in rows {
        let mut tree = billing();
        add_suite(&mut tree, "render", Some("snapshot"));
        add_suite(&mut tree, "e2e", Some("app"));
        with_scenario(&mut tree, &format!("@seen-in:{place}"), "shown");
        for suite in suites {
            let folder = if *suite == "unit" { "tests" } else { suite };
            tree.put(&format!("crates/billing/{folder}/shown.rs"), &test_file(SHOWN, "shows_the_refund"));
        }
        record_everything(&mut tree);

        let report = project(&tree).report(None);

        assert_eq!(state(&report, SHOWN, Kind::Adequate), State::Valid, "{place} {suites:?}");
        assert_eq!(state(&report, SHOWN, Kind::Passes), expected, "{place} {suites:?}");
    }
}

// spec: spec-engine.seen-in/judgment-reaches-its-place
#[test]
fn a_judgment_counts_at_the_places_its_evidence_can_see() {
    let rows = [
        ("app", "@judged:capture", State::Valid),
        ("app", "@judged:video", State::Valid),
        ("snapshot", "@judged", State::SeenBelow),
        ("test", "@judged", State::Valid),
    ];
    for (place, judgment, expected) in rows {
        let mut tree = billing();
        with_scenario(&mut tree, &format!("{judgment} @seen-in:{place}"), "shown");
        record_everything(&mut tree);

        let loaded = project(&tree);
        let report = loaded.report(None);

        assert!(loaded.recorded(SHOWN, Kind::Judged).is_some(), "{place} {judgment}: the judgment was recorded met");
        assert_eq!(state(&report, SHOWN, Kind::Judged), expected, "{place} {judgment}");
    }
}

// spec: spec-engine.seen-in/report-names-the-places
#[test]
fn the_report_names_the_place_a_scenario_needs_and_where_its_suites_look() {
    let mut tree = billing().with("crates/billing/tests/shown.rs", &test_file(SHOWN, "shows_the_refund"));
    with_scenario(&mut tree, "@seen-in:app", "shown");
    record_everything(&mut tree);

    let json: Value = serde_json::from_str(&project(&tree).report(None).to_json()).unwrap();

    let item = json["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["subject"] == SHOWN && item["kind"] == "passes")
        .unwrap_or_else(|| panic!("no passes item for {SHOWN}: {json:#}"));
    assert_eq!(item["state"], "seen_below");
    assert_eq!(item["seen_in"], "app");
    assert_eq!(item["suites"], json!([{"id": "unit", "seen_in": "test"}]));
}

// spec: spec-engine.seen-in/place-left-out-of-fingerprints
#[test]
fn naming_a_place_leaves_every_fingerprint_as_it_was() {
    let mut tree = billing().with("crates/billing/tests/shown.rs", &test_file(SHOWN, "shows_the_refund"));
    with_scenario(&mut tree, "@judged:capture", "shown");
    record_everything(&mut tree);
    let before = project(&tree);
    let fingerprints = |loaded: &Project| [Kind::Adequate, Kind::Judged].map(|kind| loaded.fingerprint(SHOWN, kind).unwrap());
    let recorded = [Kind::Adequate, Kind::Judged].map(|kind| before.recorded(SHOWN, kind).unwrap().inputs);
    assert_eq!(fingerprints(&before), recorded);

    tree.edit(REFUNDS_PATH, "@id:shown @judged:capture", "@id:shown @judged:capture @seen-in:snapshot");
    let after = project(&tree);

    assert_eq!(place_of(&after, SHOWN), Place::Snapshot);
    assert_eq!(fingerprints(&after), fingerprints(&before));
    let report = after.report(None);
    assert_eq!(state(&report, SHOWN, Kind::Adequate), State::Valid);
    assert_eq!(state(&report, SHOWN, Kind::Judged), State::Valid);
}

// spec: spec-engine.seen-in/listed-with-its-place
#[test]
fn the_listing_gives_the_screens_the_place_of_each_suite_and_of_each_scenario() {
    let mut tree = billing();
    boundary_keys(&mut tree, "billing", "screens = [\"task-detail\"]\n");
    add_suite(&mut tree, "render", Some("snapshot"));
    tag_feature(&mut tree, "@seen-in:test");
    with_scenario(&mut tree, "@seen-in:app", "shown");

    let json: Value = serde_json::from_str(&project(&tree).listing()).unwrap();

    let component = &json["components"][0];
    assert_eq!(component["screens"], json!(["task-detail"]));
    let render = component["suites"].as_array().unwrap().iter().find(|suite| suite["id"] == "render").unwrap();
    assert_eq!(render["seen_in"], "snapshot");
    let scenario = json["specs"][0]["scenarios"].as_array().unwrap().iter().find(|scenario| scenario["id"] == "shown").unwrap();
    assert_eq!(scenario["seen_in"], "app");
}

// spec: spec-engine.seen-in/canonical-order
#[test]
fn the_place_is_written_after_the_evidence_of_a_scenario_and_after_the_decisions_of_a_spec() {
    let text = "@spec:billing.screen\n@seen-in:snapshot\n@decision:keep-ledger\nFeature: The billing screen\n\n  @boundary:surface @seen-in:app @evidence:shots/*.png @judged:capture @id:shown\n  Scenario: Shown\n    Given a refund\n    Then it is shown\n";

    let written = write_spec(&read_spec("specs/billing/screen.feature", text.as_bytes()).unwrap());

    let lines: Vec<&str> = written.lines().collect();
    assert_eq!(lines[..3], ["@spec:billing.screen", "@decision:keep-ledger", "@seen-in:snapshot"]);
    let tags = lines.iter().find(|line| line.trim_start().starts_with("@id:")).unwrap().trim();
    assert_eq!(tags, "@id:shown @judged:capture @evidence:shots/*.png @seen-in:app @boundary:surface");
}
