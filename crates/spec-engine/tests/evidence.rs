use alondra_spec_engine::{Code, Kind};

use crate::support::{REFUNDS_PATH, Tree, add_component, billing, codes, fingerprints, problems, project};

const FULL: &str = "billing.refunds/full";
const PARTIAL: &str = "billing.refunds/partial";

fn judging(pattern: &str) -> Tree {
    let mut tree = billing();
    tree.edit(REFUNDS_PATH, "@id:full\n", &format!("@id:full @judged:capture @evidence:{pattern}\n"));
    tree
}

/// The files the listing gives as the evidence of the scenario `full`.
fn evidence_of_full(tree: &Tree) -> Vec<String> {
    let listing: serde_json::Value = serde_json::from_str(&project(tree).listing()).unwrap();
    let scenario = listing["specs"][0]["scenarios"].as_array().unwrap().iter().find(|scenario| scenario["id"] == "full").unwrap().clone();
    scenario["captures"].as_array().unwrap().iter().map(|path| path.as_str().unwrap().to_string()).collect()
}

// spec: spec-engine/evidence/matches-inside-the-component-folder [unit]
#[test]
fn a_pattern_written_from_the_folder_of_the_component_names_its_captures() {
    let tree = judging("captures/*.png").with("specs/billing/captures/sheet.png", "sheet").with("specs/billing/captures/empty.png", "empty");

    assert_eq!(evidence_of_full(&tree), ["specs/billing/captures/empty.png", "specs/billing/captures/sheet.png"]);
}

// spec: spec-engine/evidence/matches-from-the-root [unit]
#[test]
fn a_pattern_written_from_the_root_keeps_its_meaning() {
    let tree = judging("apple/Snapshots/sheet*.png").with("apple/Snapshots/sheet-dark.png", "dark");

    assert_eq!(evidence_of_full(&tree), ["apple/Snapshots/sheet-dark.png"]);
}

// spec: spec-engine/evidence/both-places-are-one-list [unit]
#[test]
fn files_matched_from_both_places_are_one_list_in_order() {
    let tree = judging("captures/*.png").with("captures/root.png", "root").with("specs/billing/captures/sheet.png", "sheet");

    assert_eq!(evidence_of_full(&tree), ["captures/root.png", "specs/billing/captures/sheet.png"]);
}

// spec: spec-engine/evidence/other-component-folder-does-not-match [unit]
#[test]
fn the_folder_of_another_component_is_not_read_and_its_capture_stays_uncited() {
    let mut tree = judging("captures/*.png");
    add_component(&mut tree, "shipping", "");
    tree.put("specs/shipping/captures/sheet.png", "sheet");

    let found = problems(&tree);

    assert_eq!(codes(&found), [Code::UncitedPart]);
    assert_eq!(found[0].path, "specs/shipping/captures/sheet.png");
}

// spec: spec-engine/evidence/captures-next-to-the-spec-are-cited [unit]
#[test]
fn captures_next_to_the_spec_are_not_uncited_parts() {
    let tree = judging("captures/*.png").with("specs/billing/captures/sheet.png", "sheet");

    project(&tree);
}

// spec: spec-engine/evidence/fingerprint-follows-the-folder-capture [unit]
#[test]
fn replacing_a_capture_next_to_the_spec_asks_for_the_judgment_again() {
    let mut tree = judging("captures/*.png").with("specs/billing/captures/sheet.png", "sheet");
    tree.edit(REFUNDS_PATH, "@id:partial\n", "@id:partial @judged:capture\n");
    let before = fingerprints(&project(&tree));

    tree.put("specs/billing/captures/sheet.png", "sheet, retaken");
    let after = fingerprints(&project(&tree));

    let judged = |found: &std::collections::BTreeMap<(String, Kind), Option<String>>, subject: &str| found[&(subject.to_string(), Kind::Judged)].clone();
    assert_ne!(judged(&after, FULL), judged(&before, FULL));
    assert_eq!(judged(&after, PARTIAL), judged(&before, PARTIAL));
}
