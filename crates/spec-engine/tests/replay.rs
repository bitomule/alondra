use std::collections::BTreeSet;

use alondra_spec_engine::{Change, InputChange, Kind, Reach, Reopened, Role, reopened, reopened_by_merge};
use proptest::prelude::*;

use crate::support::{BOUNDARY_PATH, OVERVIEW_PATH, REFUNDS_PATH, Tree, add_component, billing, boundary_keys, fingerprints, project, rich};

const LIB: &str = "crates/billing/src/lib.rs";
const BOTH: &str = "crates/billing/tests/both.rs";
/// A test file with the tests of `full` and `partial`, written so that none of this file's own
/// lines is a marker.
fn both_tests() -> String {
    let marker = "// spec:";
    format!(
        "{marker} billing.refunds/full\n#[test]\nfn refunds_in_full() {{\n    let paid = 30;\n    assert_eq!(paid, 30);\n}}\n\n{marker} billing.refunds/partial\n#[test]\nfn refunds_in_part() {{\n    let paid = 30;\n    assert_eq!(paid - 20, 10);\n}}\n"
    )
}

fn between(before: &Tree, after: &Tree) -> Vec<Reopened> {
    reopened(&project(before), &project(after))
}

fn find<'a>(found: &'a [Reopened], subject: &str, kind: Kind) -> &'a Reopened {
    found.iter().find(|item| item.subject == subject && item.kind == kind).unwrap_or_else(|| panic!("{kind:?} of {subject} is not re-opened: {found:#?}"))
}

fn changed(role: Role, name: &str, through: Option<&str>) -> InputChange {
    InputChange { role, name: name.to_string(), through: through.map(str::to_string), change: Change::Changed }
}

fn with_both_tests() -> Tree {
    let mut tree = billing().with(BOTH, &both_tests());
    tree.remove("crates/billing/tests/full.rs");
    tree.remove("crates/billing/tests/partial.rs");
    tree
}

// spec: spec-engine-lint/replay/suite-test-file-is-direct
#[test]
fn editing_a_test_file_of_a_suite_re_opens_it_directly() {
    let before = billing();
    let mut after = before.clone();
    after.put("crates/billing/tests/full.rs", "// spec: billing.refunds/full\n#[test]\nfn refunds_in_full() { assert!(true) }\n");

    let found = between(&before, &after);

    let suite = find(&found, "billing/unit", Kind::Suite);
    assert_eq!(suite.reach, Reach::Direct);
    assert!(suite.changes.contains(&changed(Role::SuiteTest, "crates/billing/tests/full.rs", None)), "{suite:#?}");
}

// spec: spec-engine-lint/replay/suite-definition-is-direct
#[test]
fn editing_the_command_or_the_tests_of_a_suite_re_opens_it_directly() {
    for (from, to, role, name) in [
        ("\"//crates/billing:test\"]", "\"//crates/billing:test\", \"--config=ci\"]", Role::SuiteCommand, "argument --config=ci"),
        ("[\"crates/billing/tests/**/*.rs\"]", "[\"crates/billing/tests/**/*.rs\", \"crates/billing/more/*.rs\"]", Role::SuitePattern, "crates/billing/more/*.rs"),
    ] {
        let before = billing();
        let mut after = before.clone();
        after.edit(BOUNDARY_PATH, from, to);

        let found = between(&before, &after);

        let suite = find(&found, "billing/unit", Kind::Suite);
        assert_eq!(suite.reach, Reach::Direct);
        assert_eq!(suite.changes, vec![InputChange { role, name: name.to_string(), through: None, change: Change::Added }]);
    }
}

// spec: spec-engine-lint/replay/owned-file-is-collateral
#[test]
fn editing_an_owned_file_no_test_matches_re_opens_the_suite_collaterally() {
    let before = billing();
    let mut after = before.clone();
    after.put(LIB, "pub fn refund() { todo!() }\n");

    let found = between(&before, &after);

    let suite = find(&found, "billing/unit", Kind::Suite);
    assert_eq!(suite.reach, Reach::Collateral);
    assert_eq!(suite.changes, vec![changed(Role::Owned, LIB, Some("billing"))]);
}

// spec: spec-engine-lint/replay/dependency-is-collateral
#[test]
fn editing_a_file_of_a_dependency_re_opens_collaterally_through_that_component() {
    let mut before = billing();
    add_component(&mut before, "money", "");
    add_component(&mut before, "accounts", "depends_on = [\"money\"]\n");
    boundary_keys(&mut before, "billing", "depends_on = [\"accounts\"]\n");
    let mut after = before.clone();
    after.put("crates/money/src/lib.rs", "pub fn run() { todo!() }\n");

    let found = between(&before, &after);

    let suite = find(&found, "billing/unit", Kind::Suite);
    assert_eq!(suite.reach, Reach::Collateral);
    assert_eq!(suite.changes, vec![changed(Role::Dependency, "crates/money/src/lib.rs", Some("money"))]);
    assert_eq!(find(&found, "money/unit", Kind::Suite).changes, vec![changed(Role::Owned, "crates/money/src/lib.rs", Some("money"))]);
}

fn re_opened(found: &[Reopened], subject: &str, kind: Kind) -> bool {
    found.iter().any(|item| item.subject == subject && item.kind == kind)
}

// spec: spec-engine-lint/replay/test-function-is-direct
#[test]
fn editing_one_test_re_opens_its_scenario_directly_and_leaves_its_neighbour() {
    let before = with_both_tests();
    let mut after = before.clone();
    after.edit(BOTH, "assert_eq!(paid, 30);", "assert_eq!(paid, 31);");

    let found = between(&before, &after);

    let full = find(&found, "billing.refunds/full", Kind::Adequate);
    assert_eq!(full.reach, Reach::Direct);
    assert_eq!(full.changes, vec![changed(Role::TestFunction, &format!("{BOTH}#refunds_in_full"), None)]);
    assert!(!re_opened(&found, "billing.refunds/partial", Kind::Adequate), "{found:#?}");
}

// spec: spec-engine-lint/replay/test-function-is-direct
#[test]
fn editing_the_test_below_leaves_the_test_above_untouched() {
    let before = with_both_tests();
    let mut after = before.clone();
    after.edit(BOTH, "assert_eq!(paid - 20, 10);", "assert_eq!(paid - 21, 9);");

    let found = between(&before, &after);

    assert_eq!(find(&found, "billing.refunds/partial", Kind::Adequate).reach, Reach::Direct);
    assert!(!re_opened(&found, "billing.refunds/full", Kind::Adequate), "{found:#?}");
}

// spec: spec-engine-lint/replay/test-function-is-direct
#[test]
fn a_test_of_an_indented_language_ends_where_its_indentation_does() {
    let python = "# spec: billing.refunds/full\ndef test_full():\n    paid = 30\n    assert paid == 30\n\n# spec: billing.refunds/partial\ndef test_partial():\n    paid = 30\n    assert paid - 20 == 10\n";
    let mut before = with_both_tests().with("crates/billing/tests/both.py", python);
    before.edit("specs/billing/boundary.toml", "tests = [\"crates/billing/tests/**/*.rs\"]", "tests = [\"crates/billing/tests/**/*.rs\", \"crates/billing/tests/*.py\"]");
    let mut after = before.clone();
    after.edit("crates/billing/tests/both.py", "assert paid - 20 == 10", "assert paid - 21 == 9");

    let found = between(&before, &after);

    assert_eq!(find(&found, "billing.refunds/partial", Kind::Adequate).reach, Reach::Direct);
    assert!(!re_opened(&found, "billing.refunds/full", Kind::Adequate), "{found:#?}");
}

// spec: spec-engine-lint/replay/unnamed-test-file-is-direct
#[test]
fn editing_the_file_of_a_test_the_engine_cannot_name_re_opens_its_scenario_directly() {
    let loose = "crates/billing/tests/loose.rs";
    let marker = "// spec:";
    let before = with_both_tests().with(loose, &format!("{marker} billing.refunds/stands-alone\nconst PAID: u32 = 30;\n"));
    let mut after = before.clone();
    after.edit(loose, "30", "31");

    let found = between(&before, &after);

    let alone = find(&found, "billing.refunds/stands-alone", Kind::Adequate);
    assert_eq!((alone.reach, alone.changes.clone()), (Reach::Direct, vec![changed(Role::TestFile, loose, None)]));
}

// spec: spec-engine-lint/replay/scenario-text-is-direct
#[test]
fn editing_a_scenario_re_opens_its_adequacy_directly_and_leaves_its_neighbours() {
    let before = billing();
    let mut after = before.clone();
    after.edit(REFUNDS_PATH, "Then the customer receives 30 EUR", "Then the customer receives 30 EUR at once");

    let found = between(&before, &after);

    let full = find(&found, "billing.refunds/full", Kind::Adequate);
    assert_eq!(full.reach, Reach::Direct);
    assert_eq!(full.changes, vec![changed(Role::Scenario, "billing.refunds/full", None)]);
    assert!(found.iter().all(|item| item.subject != "billing.refunds/partial"), "{found:#?}");
}

const MOCKUP: &str = "specs/billing/sheet.png";

/// A picture whose header says it is `width` pixels wide.
fn picture(width: u8) -> Vec<u8> {
    let mut bytes = b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR".to_vec();
    bytes.extend([0, 0, 0, width, 0, 0, 0, 20]);
    bytes
}

// spec: spec-engine-lint/replay/background-and-picture-are-direct
#[test]
fn editing_the_background_or_a_picture_of_a_scenario_re_opens_its_adequacy_directly() {
    let mut before = billing();
    before.edit(REFUNDS_PATH, "Feature: Refunds return the money\n", "Feature: Refunds return the money\n\n  Background:\n    Given an open shop\n");
    before.edit(REFUNDS_PATH, "@id:full", "@id:full @mockup:sheet.png");
    before.put_bytes(MOCKUP, &picture(10));
    let mut by_background = before.clone();
    by_background.edit(REFUNDS_PATH, "Given an open shop", "Given a shop that opened today");
    let mut by_picture = before.clone();
    by_picture.put_bytes(MOCKUP, &picture(11));

    for (after, change) in [(by_background, changed(Role::Background, "billing.refunds", None)), (by_picture, changed(Role::ScenarioPart, MOCKUP, None))] {
        let found = between(&before, &after);
        let full = find(&found, "billing.refunds/full", Kind::Adequate);
        assert_eq!((full.reach, full.changes.clone()), (Reach::Direct, vec![change]));
    }
}

// spec: spec-engine-lint/replay/spec-title-is-collateral
#[test]
fn editing_the_title_of_a_spec_re_opens_each_adequacy_collaterally() {
    let before = billing();
    let mut after = before.clone();
    after.edit(REFUNDS_PATH, "Feature: Refunds return the money", "Feature: Refunds give the money back");

    let found = between(&before, &after);

    for scenario in ["full", "partial", "stands-alone"] {
        let item = find(&found, &format!("billing.refunds/{scenario}"), Kind::Adequate);
        assert_eq!(item.reach, Reach::Collateral);
        assert!(item.changes.iter().all(|change| change.role == Role::SpecHeader), "{item:#?}");
    }
}

const READS_WELL: &str = "
  @id:reads-well @judged
  Scenario: The receipt reads well
    Given a refunded order
    Then its receipt reads well
";

// spec: spec-engine-lint/replay/judgment-without-evidence-is-collateral
#[test]
fn a_judgment_without_evidence_is_re_opened_collaterally_by_its_component() {
    let mut before = billing();
    let text = before.text(REFUNDS_PATH);
    before.put(REFUNDS_PATH, &format!("{text}{READS_WELL}"));
    let mut after = before.clone();
    after.put(LIB, "pub fn refund() { todo!() }\n");

    let found = between(&before, &after);

    let judged = find(&found, "billing.refunds/reads-well", Kind::Judged);
    assert_eq!(judged.reach, Reach::Collateral);
    assert_eq!(judged.changes, vec![changed(Role::Owned, LIB, Some("billing"))]);
}

// spec: spec-engine-lint/replay/evidence-is-direct
#[test]
fn a_judgment_is_re_opened_directly_by_its_evidence() {
    let before = rich();
    let mut after = before.clone();
    after.put("shots/receipt.png", "another receipt capture");

    let found = between(&before, &after);

    let judged = find(&found, "billing.refunds/audited", Kind::Judged);
    assert_eq!(judged.reach, Reach::Direct);
    assert_eq!(judged.changes, vec![changed(Role::Evidence, "shots/receipt.png", None)]);
}

// spec: spec-engine-lint/replay/judged-scenario-is-direct
#[test]
fn a_judgment_is_re_opened_directly_by_the_text_and_the_pictures_of_its_scenario() {
    let mut before = rich();
    before.edit(REFUNDS_PATH, "@id:audited", "@id:audited @mockup:sheet.png");
    before.put_bytes(MOCKUP, &picture(10));
    let mut by_text = before.clone();
    by_text.edit(REFUNDS_PATH, "Then the receipt shows the refund", "Then the receipt shows the whole refund");
    let mut by_picture = before.clone();
    by_picture.put_bytes(MOCKUP, &picture(11));

    for (after, change) in [(by_text, changed(Role::Scenario, "billing.refunds/audited", None)), (by_picture, changed(Role::ScenarioPart, MOCKUP, None))] {
        let found = between(&before, &after);
        let judged = find(&found, "billing.refunds/audited", Kind::Judged);
        assert_eq!((judged.reach, judged.changes.clone()), (Reach::Direct, vec![change]));
    }
}

// spec: spec-engine-lint/replay/section-is-direct
#[test]
fn a_section_is_re_opened_directly_by_its_text_and_by_what_it_explains() {
    let before = rich();
    let mut text_edited = before.clone();
    text_edited.edit(OVERVIEW_PATH, "A refund returns what the customer paid.", "A refund returns all the customer paid.");
    let mut boundary_edited = before.clone();
    boundary_keys(&mut boundary_edited, "billing", "inputs = [\"Cargo.toml\"]\n");

    let by_text = between(&before, &text_edited);
    let by_boundary = between(&before, &boundary_edited);

    let section = find(&by_text, "billing.overview", Kind::Reference);
    assert_eq!((section.reach, section.changes.clone()), (Reach::Direct, vec![changed(Role::SectionText, "billing.overview", None)]));
    let section = find(&by_boundary, "billing.overview", Kind::Reference);
    assert_eq!((section.reach, section.changes.clone()), (Reach::Direct, vec![changed(Role::Explained, "boundary:billing", None)]));
}

// spec: spec-engine-lint/replay/merge-against-each-side
#[test]
fn a_merge_of_two_tests_of_one_file_re_opens_only_the_suite_that_holds_both() {
    let base = with_both_tests();
    let mut ours = base.clone();
    ours.edit(BOTH, "assert_eq!(paid, 30);", "assert_eq!(paid, 31);");
    let mut theirs = base.clone();
    theirs.edit(BOTH, "assert_eq!(paid - 20, 10);", "assert_eq!(paid - 21, 9);");
    let mut merged = ours.clone();
    merged.edit(BOTH, "assert_eq!(paid - 20, 10);", "assert_eq!(paid - 21, 9);");

    let found = reopened_by_merge(&project(&ours), &project(&theirs), &project(&merged));

    let open = |subject: &str, kind: Kind| found.iter().find(|item| item.subject == subject && item.kind == kind).filter(|item| item.reopened());
    for scenario in ["billing.refunds/full", "billing.refunds/partial"] {
        assert!(open(scenario, Kind::Adequate).is_none(), "{found:#?}");
    }
    let suite = open("billing/unit", Kind::Suite).expect("the suite is re-opened");
    assert_eq!(suite.ours.as_ref().map(|side| side.reach), Some(Reach::Direct));
    assert_eq!(suite.theirs.as_ref().map(|side| side.reach), Some(Reach::Direct));
    assert_eq!(suite.reach(), Reach::Direct);
}

// spec: spec-engine-lint/replay/merge-against-each-side
#[test]
fn a_merge_where_both_sides_change_one_test_re_opens_it_directly() {
    let base = with_both_tests();
    let mut ours = base.clone();
    ours.edit(BOTH, "let paid = 30;\n    assert_eq!(paid, 30);", "let paid = 31;\n    assert_eq!(paid, 30);");
    let mut theirs = base.clone();
    theirs.edit(BOTH, "assert_eq!(paid, 30);", "assert_eq!(paid, 31);");
    let mut merged = ours.clone();
    merged.edit(BOTH, "let paid = 31;\n    assert_eq!(paid, 30);", "let paid = 31;\n    assert_eq!(paid, 31);");

    let found = reopened_by_merge(&project(&ours), &project(&theirs), &project(&merged));

    let full = found.iter().find(|item| item.subject == "billing.refunds/full" && item.kind == Kind::Adequate).expect("full is re-opened");
    assert!(full.reopened());
    assert_eq!(full.reach(), Reach::Direct);
}

// spec: spec-engine-lint/replay/why-names-the-input
#[test]
fn why_names_only_the_input_that_changed() {
    let before = billing();
    let mut after = before.clone();
    after.put(LIB, "pub fn refund() { todo!() }\n");

    let why = project(&after).why(&project(&before), "billing/unit", Kind::Suite);

    assert_eq!(why, Some(vec![changed(Role::Owned, LIB, Some("billing"))]));
}

// spec: spec-engine-lint/replay/passes-follow-their-suites
#[test]
fn whether_a_scenario_passes_is_re_opened_with_the_suite_that_holds_its_test() {
    let before = billing();
    let mut by_code = before.clone();
    by_code.put(LIB, "pub fn refund() { todo!() }\n");
    let mut by_test = before.clone();
    by_test.put("crates/billing/tests/full.rs", "// spec: billing.refunds/full\n#[test]\nfn refunds_in_full() { assert!(true) }\n");

    let by_code = between(&before, &by_code);
    let by_test = between(&before, &by_test);

    for scenario in ["full", "partial", "stands-alone"] {
        assert_eq!(find(&by_code, &format!("billing.refunds/{scenario}"), Kind::Passes).reach, Reach::Collateral);
        assert_eq!(find(&by_test, &format!("billing.refunds/{scenario}"), Kind::Passes).reach, Reach::Direct);
    }
}

fn is_direct(kind: Kind, role: Role) -> bool {
    match kind {
        Kind::Suite => matches!(role, Role::SuiteCommand | Role::SuitePattern | Role::SuiteTest),
        Kind::Adequate => matches!(role, Role::Scenario | Role::Background | Role::ScenarioPart | Role::TestFunction | Role::TestFile),
        Kind::Judged => matches!(role, Role::Scenario | Role::ScenarioPart | Role::Evidence),
        Kind::Reference => matches!(role, Role::SectionText | Role::Explained),
        Kind::Passes => false,
    }
}

fn wide() -> Tree {
    let mut tree = rich();
    add_component(&mut tree, "money", "");
    add_component(&mut tree, "accounts", "depends_on = [\"money\"]\n");
    boundary_keys(&mut tree, "billing", "depends_on = [\"accounts\"]\n");
    let text = tree.text(REFUNDS_PATH);
    tree.put(REFUNDS_PATH, &format!("{text}{READS_WELL}"));
    tree.put("crates/billing/tests/full.rs", &both_tests());
    tree.remove("crates/billing/tests/partial.rs");
    tree
}

const EDITS: [(&str, &str, &str); 12] = [
    ("crates/billing/src/lib.rs", "pub fn refund() {}", "pub fn refund() { todo!() }"),
    ("crates/money/src/lib.rs", "pub fn run() {}", "pub fn run() { todo!() }"),
    ("crates/accounts/src/lib.rs", "pub fn run() {}", "pub fn run() { todo!() }"),
    ("crates/billing/tests/full.rs", "assert_eq!(paid, 30);", "assert_eq!(paid, 31);"),
    ("crates/billing/tests/full.rs", "assert_eq!(paid - 20, 10);", "assert_eq!(paid - 21, 9);"),
    (REFUNDS_PATH, "Then the customer receives 10 EUR", "Then the customer receives 10 EUR back"),
    (REFUNDS_PATH, "Feature: Refunds return the money", "Feature: Refunds give the money back"),
    (REFUNDS_PATH, "Then its receipt reads well", "Then its receipt reads clearly"),
    ("shots/refund.png", "refund capture", "another refund capture"),
    (OVERVIEW_PATH, "A refund returns what the customer paid.", "A refund returns all the customer paid."),
    ("specs/money/boundary.toml", "tests = [\"crates/money/tests/**/*.rs\"]", "tests = [\"crates/money/tests/**/*.rs\", \"crates/money/more/*.rs\"]"),
    ("crates/billing/tests/alone.rs", "fn stands_alone()", "fn stands_alone_too()"),
];

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 64,
        failure_persistence: None,
        rng_seed: proptest::test_runner::RngSeed::Fixed(0x2e9a),
        ..ProptestConfig::default()
    })]

    // spec: spec-engine-lint/replay/nothing-missed
    #[test]
    fn every_changed_fingerprint_is_listed_with_its_changed_inputs(chosen in proptest::collection::btree_set(0..EDITS.len(), 0..=EDITS.len())) {
        let before = wide();
        let mut after = before.clone();
        for index in &chosen {
            let (path, from, to) = EDITS[*index];
            after.edit(path, from, to);
        }
        let (old, new) = (project(&before), project(&after));

        let found = reopened(&old, &new);

        let old_fingerprints = fingerprints(&old);
        let expected: BTreeSet<(String, Kind)> = fingerprints(&new)
            .into_iter()
            .filter(|(key, fingerprint)| matches!(old_fingerprints.get(key), Some(old) if old.is_some() && old != fingerprint))
            .map(|(key, _)| key)
            .collect();
        let listed: BTreeSet<(String, Kind)> = found.iter().filter(|item| item.kind != Kind::Passes).map(|item| (item.subject.clone(), item.kind)).collect();
        prop_assert_eq!(listed, expected);
        for item in found.iter().filter(|item| item.kind != Kind::Passes) {
            prop_assert!(!item.changes.is_empty(), "{:?} lists no change", item);
            let direct = item.changes.iter().any(|change| is_direct(item.kind, change.role));
            prop_assert_eq!(item.reach == Reach::Direct, direct, "{:?}", item);
        }
    }
}
