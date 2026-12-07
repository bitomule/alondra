use alondra_spec_engine::{Code, Coverage, Kind, State};

use crate::support::{
    BOUNDARY_PATH, SETTINGS, Tree, add_component, billing, boundary_keys, line_of, problem, problem_with, project, state, test_file,
};

const LEGACY_PATH: &str = "specs/legacy/boundary.toml";
const TOOL: &str = "tools/report.py";

/// A component with one suite, `all`, whose boundary starts with `keys`, and the spec its
/// promises need.
fn add_boundary(tree: &mut Tree, id: &str, keys: &str) {
    tree.put(
        &format!("specs/{id}/boundary.toml"),
        &format!("id = \"{id}\"\n{keys}\n[[suite]]\nid = \"all\"\nrun = [\"true\"]\ntests = [\"checks/{id}/**\"]\n"),
    );
    tree.put(
        &format!("specs/{id}/core.feature"),
        &format!(
            "@spec:{id}.core\nFeature: The {id} component\n\n  @id:stands-alone @boundary:dependencies\n  Scenario: It names no dependency\n    Given the {id} component\n    Then it names no dependency\n"
        ),
    );
    tree.put(&format!("checks/{id}/alone.rs"), &test_file(&format!("{id}.core/stands-alone"), "stands_alone"));
}

fn add_rest(tree: &mut Tree, id: &str) {
    add_boundary(tree, id, "owns_rest = true\n");
}

fn billing_and_rest() -> Tree {
    let mut tree = billing().with(TOOL, "print()\n");
    add_rest(&mut tree, "legacy");
    tree
}

fn rest_alone() -> Tree {
    let mut tree = Tree::new().with("alondra.toml", SETTINGS).with(TOOL, "print()\n");
    add_rest(&mut tree, "legacy");
    tree
}

fn covered_by(component: &str) -> Coverage {
    Coverage::Covered { component: Some(component.to_string()) }
}

fn suite_of(tree: &Tree, subject: &str) -> String {
    project(tree).fingerprint(subject, Kind::Suite).unwrap()
}

// spec: spec-engine.rest-owner/rest-file-is-covered-by-it
#[test]
fn a_file_no_other_component_owns_is_covered_by_the_rest_owner() {
    let loaded = project(&billing_and_rest());

    assert_eq!(loaded.classify(TOOL), covered_by("legacy"));
    assert_eq!(loaded.classify("crates/billing/src/lib.rs"), covered_by("billing"));
}

// spec: spec-engine.rest-owner/named-but-not-owned-is-rest
#[test]
fn a_file_another_component_only_names_is_part_of_the_rest() {
    let mut tree = rest_alone().with("crates/billing/src/lib.rs", "pub fn refund() {}\n").with("docs/review.md", "Review\n");
    add_boundary(&mut tree, "review", "owns = [\"docs/review.md\"]\ninputs = [\"crates/billing/src/**\"]\n");

    assert_eq!(project(&tree).classify("crates/billing/src/lib.rs"), covered_by("legacy"));
}

// spec: spec-engine.rest-owner/spec-files-are-never-rest
#[test]
fn the_files_of_the_specs_and_their_ledger_are_never_rest() {
    let loaded = project(&billing_and_rest());

    for path in ["specs/billing/refunds.feature", "specs/ledger/billing/suites/unit.toml", "docs/decisions/refunds.md", "alondra.toml"] {
        assert_eq!(loaded.classify(path), Coverage::Covered { component: None }, "{path}");
    }
}

// spec: spec-engine.rest-owner/recording-keeps-the-rest-valid
#[test]
fn recording_a_run_of_the_rest_owner_keeps_it_valid() {
    let mut tree = billing_and_rest();
    let entry = project(&tree).suite_passed("legacy", "all").unwrap();

    tree.apply(&entry);

    assert_eq!(state(&project(&tree).report(None), "legacy/all", Kind::Suite), State::Valid);
}

// spec: spec-engine.rest-owner/ignored-stays-ignored
#[test]
fn an_ignored_file_stays_out_of_the_rest() {
    let mut tree = rest_alone().with("Cargo.lock", "one\n");
    tree.edit("alondra.toml", "[specs]\nenabled = true\n", "[specs]\nenabled = true\nignore = [\"Cargo.lock\"]\n");
    let before = suite_of(&tree, "legacy/all");

    assert_eq!(project(&tree).classify("Cargo.lock"), Coverage::Ignored);
    tree.put("Cargo.lock", "two\n");

    assert_eq!(suite_of(&tree, "legacy/all"), before);
}

// spec: spec-engine.rest-owner/rest-file-changes-only-the-rest
#[test]
fn editing_a_file_of_the_rest_changes_only_the_rest() {
    let mut tree = billing_and_rest();
    let (unit, all) = (suite_of(&tree, "billing/unit"), suite_of(&tree, "legacy/all"));

    tree.put(TOOL, "print(1)\n");

    assert_ne!(suite_of(&tree, "legacy/all"), all);
    assert_eq!(suite_of(&tree, "billing/unit"), unit);
}

// spec: spec-engine.rest-owner/other-component-leaves-the-rest
#[test]
fn editing_a_file_of_a_component_the_rest_owner_does_not_name_leaves_the_rest_valid() {
    let mut tree = billing_and_rest();
    tree.edit(LEGACY_PATH, "owns_rest = true\n", "owns_rest = true\ndepends_on = []\n");
    let (unit, all) = (suite_of(&tree, "billing/unit"), suite_of(&tree, "legacy/all"));

    tree.put("crates/billing/src/lib.rs", "pub fn refund() { todo!() }\n");

    assert_ne!(suite_of(&tree, "billing/unit"), unit);
    assert_eq!(suite_of(&tree, "legacy/all"), all);
}

// spec: spec-engine.rest-owner/any-component-changes-the-rest
#[test]
fn editing_a_file_of_a_component_the_rest_owner_names_changes_the_rest() {
    let mut tree = billing_and_rest();
    tree.edit(LEGACY_PATH, "owns_rest = true\n", "owns_rest = true\ndepends_on = [\"billing\"]\n");
    let (unit, all) = (suite_of(&tree, "billing/unit"), suite_of(&tree, "legacy/all"));

    tree.put("crates/billing/src/lib.rs", "pub fn refund() { todo!() }\n");

    assert_ne!(suite_of(&tree, "legacy/all"), all);
    assert_ne!(suite_of(&tree, "billing/unit"), unit);
}

// spec: spec-engine.rest-owner/new-file-changes-the-rest
#[test]
fn adding_a_file_nobody_owns_changes_the_rest_until_it_is_removed() {
    let mut tree = rest_alone();
    let first = suite_of(&tree, "legacy/all");

    tree.put("tools/new.py", "print()\n");
    assert_ne!(suite_of(&tree, "legacy/all"), first);

    tree.remove("tools/new.py");
    assert_eq!(suite_of(&tree, "legacy/all"), first);
}

// spec: spec-engine.rest-owner/carving-out-a-component
#[test]
fn a_new_component_takes_its_files_out_of_the_rest() {
    let mut tree = rest_alone();
    assert_eq!(project(&tree).classify(TOOL), covered_by("legacy"));
    let boundary = tree.text(LEGACY_PATH);

    add_boundary(&mut tree, "reports", "owns = [\"tools/report.py\"]\n");

    assert_eq!(project(&tree).classify(TOOL), covered_by("reports"));
    assert_eq!(tree.text(LEGACY_PATH), boundary);
}

// spec: spec-engine.rest-owner/rest-owner-with-no-patterns
#[test]
fn a_rest_owner_needs_no_patterns_of_its_own() {
    let listing: serde_json::Value = serde_json::from_str(&project(&rest_alone()).listing()).unwrap();

    let legacy = &listing["components"][0];
    assert_eq!(legacy["id"], "legacy");
    assert_eq!(legacy["owns_rest"], true);
    assert_eq!(legacy["owns"], serde_json::json!([]));
}

// spec: spec-engine.rest-owner/neither-owns-nor-rest-is-a-problem
#[test]
fn a_boundary_that_owns_nothing_is_refused() {
    for keys in ["", "owns_rest = false\n"] {
        let mut tree = rest_alone();
        tree.edit(LEGACY_PATH, "owns_rest = true\n", keys);

        let found = problem(&tree);

        assert_eq!((found.code, found.path.as_str()), (Code::InvalidBoundary, LEGACY_PATH), "{keys:?}");
    }
}

// spec: spec-engine.rest-owner/owns-rest-is-a-boolean
#[test]
fn owns_rest_takes_only_true_or_false() {
    let mut tree = rest_alone();
    tree.edit(LEGACY_PATH, "owns_rest = true", "owns_rest = \"yes\"");

    let found = problem_with(&tree, Code::InvalidBoundary);

    assert_eq!(found.path, LEGACY_PATH);
    assert_eq!(found.line, line_of(&tree.text(LEGACY_PATH), "owns_rest"));
}

// spec: spec-engine.rest-owner/second-rest-owner-is-a-problem
#[test]
fn a_second_rest_owner_is_refused() {
    let mut tree = rest_alone();
    add_rest(&mut tree, "misc");

    let found = problem_with(&tree, Code::DuplicateRestOwner);

    assert_eq!(found.path, "specs/misc/boundary.toml");
    assert_eq!(found.line, line_of(&tree.text("specs/misc/boundary.toml"), "owns_rest"));
    assert_eq!(found.code.as_str(), "duplicate_rest_owner");
}

// spec: spec-engine.rest-owner/component-may-depend-on-the-rest
#[test]
fn a_component_may_depend_on_the_rest_owner() {
    let mut tree = billing_and_rest();
    tree.edit(LEGACY_PATH, "owns_rest = true\n", "owns_rest = true\ndepends_on = []\n");
    boundary_keys(&mut tree, "billing", "depends_on = [\"legacy\"]\n");
    let (unit, all) = (suite_of(&tree, "billing/unit"), suite_of(&tree, "legacy/all"));

    tree.put(TOOL, "print(1)\n");

    assert_ne!(suite_of(&tree, "legacy/all"), all);
    assert_ne!(suite_of(&tree, "billing/unit"), unit);
}

// spec: spec-engine.rest-owner/depending-on-the-rest-is-a-cycle
#[test]
fn the_rest_owner_and_a_component_that_name_each_other_make_one_cycle() {
    let mut tree = billing_and_rest();
    tree.edit(LEGACY_PATH, "owns_rest = true\n", "owns_rest = true\ndepends_on = [\"billing\"]\n");
    boundary_keys(&mut tree, "billing", "depends_on = [\"legacy\"]\n");

    let found = problem(&tree);

    assert_eq!((found.code, found.path.as_str()), (Code::DependencyCycle, BOUNDARY_PATH));
    assert!(found.message.contains("billing, legacy"), "{}", found.message);
}

// spec: spec-engine.rest-owner/rest-regenerates-only-its-patterns
#[test]
fn a_rest_owner_cannot_regenerate_the_rest() {
    let mut tree = rest_alone();
    tree.edit(LEGACY_PATH, "owns_rest = true\n", "owns_rest = true\nregenerates = [\"tools/**\"]\n");

    let found = problem(&tree);

    assert_eq!((found.code, found.path.as_str()), (Code::RegeneratesOutsideOwns, LEGACY_PATH));
}

// spec: spec-engine.rest-owner/rest-reads-each-file-once
#[test]
fn a_large_project_with_a_rest_owner_reads_each_file_once() {
    let mut tree = rest_alone();
    for index in 0..30 {
        add_component(&mut tree, &format!("part{index:02}"), "");
    }
    let present = alondra_spec_engine::Files::paths(&tree).len();
    for index in present..20_000 {
        tree.put(&format!("tools/generated/file{index}.py"), "print()\n");
    }
    assert_eq!(alondra_spec_engine::Files::paths(&tree).len(), 20_000);
    tree.forget_reads();

    project(&tree).report(None);

    let reads = tree.reads();
    let repeated: Vec<_> = reads.iter().filter(|(_, count)| **count > 1).collect();
    assert!(repeated.is_empty(), "{repeated:?}");
    assert!(reads.contains_key("tools/generated/file19999.py"));
}
