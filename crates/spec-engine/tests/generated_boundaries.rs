use alondra_spec_engine::{Code, Kind, State};

use crate::support::{SETTINGS, Tree, billing, line_of, problems, project, state};

const GENERATED_PATH: &str = "specs/pkg-crates-billing/boundary.toml";

const GENERATED: &str = r#"id = "pkg-crates-billing"
generated = "make spec-components"
owns = ["crates/billing/**"]

[[suite]]
id = "tests"
run = ["bazelisk", "test", "//crates/billing:all"]
"#;

fn generated() -> Tree {
    Tree::new()
        .with("alondra.toml", SETTINGS)
        .with(GENERATED_PATH, GENERATED)
        .with("crates/billing/src/lib.rs", "pub fn refund() {}\n")
}

// spec: spec-engine.generated-boundaries/generated-needs-no-boundary-scenario
#[test]
fn a_generated_boundary_needs_no_feature_file() {
    let report = project(&generated()).report(None);

    assert_eq!(state(&report, "pkg-crates-billing/tests", Kind::Suite), State::Missing);
}

// spec: spec-engine.generated-boundaries/written-by-hand-still-needs-it
#[test]
fn a_boundary_written_by_hand_still_needs_its_boundary_scenario() {
    let mut tree = billing();
    tree.remove("specs/billing/refunds.feature");

    let found = problems(&tree);

    assert!(
        found.iter().any(|problem| problem.code == Code::BoundaryWithoutScenario && problem.path == "specs/billing/boundary.toml"),
        "{found:#?}"
    );
}

// spec: spec-engine.generated-boundaries/generated-is-a-command
#[test]
fn generated_must_be_a_command() {
    let mut tree = generated().with("crates/ledger/src/lib.rs", "pub fn post() {}\n");
    tree.edit(GENERATED_PATH, "generated = \"make spec-components\"", "generated = true");
    let ledger = GENERATED.replace("pkg-crates-billing", "pkg-crates-ledger").replace("billing", "ledger").replace(
        "generated = \"make spec-components\"",
        "generated = \"\"",
    );
    tree.put("specs/pkg-crates-ledger/boundary.toml", &ledger);

    let found = problems(&tree);

    let invalid: Vec<(&str, usize)> =
        found.iter().filter(|problem| problem.code == Code::InvalidBoundary).map(|problem| (problem.path.as_str(), problem.line)).collect();
    assert_eq!(
        invalid,
        [
            (GENERATED_PATH, line_of(&tree.text(GENERATED_PATH), "generated")),
            ("specs/pkg-crates-ledger/boundary.toml", line_of(&ledger, "generated")),
        ],
        "{found:#?}"
    );
}

// spec: spec-engine.generated-boundaries/listing-names-the-generator
#[test]
fn the_listing_names_the_command_of_a_generated_boundary() {
    let mut tree = billing();
    tree.put(GENERATED_PATH, GENERATED);

    let listing: serde_json::Value = serde_json::from_str(&project(&tree).listing()).unwrap();

    let generated_by = |id: &str| {
        let component = listing["components"].as_array().unwrap().iter().find(|component| component["id"] == id).unwrap();
        component["generated"].clone()
    };
    assert_eq!(generated_by("pkg-crates-billing"), "make spec-components");
    assert_eq!(generated_by("billing"), serde_json::Value::Null);
}
