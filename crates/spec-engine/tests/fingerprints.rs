use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use alondra_spec_engine::{Files, Kind, State, Verdict, load};
use sha2::{Digest, Sha256};

use crate::support::{
    BOUNDARY_PATH, REFUNDS_PATH, Tree, add_component, add_contract_suite, billing, boundary_keys, fingerprints, is_fingerprint,
    project, rich, state,
};

const LIB: &str = "crates/billing/src/lib.rs";

fn of(tree: &Tree, subject: &str, kind: Kind) -> String {
    project(tree).fingerprint(subject, kind).unwrap_or_else(|| panic!("no {kind:?} fingerprint for {subject}"))
}

fn suite(tree: &Tree) -> String {
    of(tree, "billing/unit", Kind::Suite)
}

// spec: spec-engine-fingerprints/fingerprints/owned-file-changes-the-suite [unit]
#[test]
fn editing_an_owned_file_changes_the_suite() {
    let mut tree = billing();
    let before = suite(&tree);

    tree.put(LIB, "pub fn refund() { todo!() }\n");

    assert_ne!(suite(&tree), before);
}

// spec: spec-engine-fingerprints/fingerprints/input-file-changes-the-suite [unit]
#[test]
fn editing_an_input_changes_the_suite() {
    let mut tree = billing().with("Cargo.toml", "[workspace]\n");
    boundary_keys(&mut tree, "billing", "inputs = [\"Cargo.toml\"]\n");
    let before = suite(&tree);

    tree.put("Cargo.toml", "[workspace]\nmembers = []\n");

    assert_ne!(suite(&tree), before);
}

// spec: spec-engine-fingerprints/fingerprints/unrelated-file-keeps-the-suite [unit]
#[test]
fn editing_a_file_the_component_neither_owns_nor_names_keeps_the_suite() {
    let mut tree = billing().with("crates/ledger/src/lib.rs", "pub fn keep() {}\n");
    let before = suite(&tree);

    tree.put("crates/ledger/src/lib.rs", "pub fn keep() { todo!() }\n");

    assert_eq!(suite(&tree), before);
}

// spec: spec-engine-fingerprints/fingerprints/dependency-changes-the-suite [unit]
#[test]
fn editing_a_component_it_depends_on_through_another_changes_the_suite() {
    let mut tree = billing();
    add_component(&mut tree, "money", "");
    add_component(&mut tree, "accounts", "depends_on = [\"money\"]\n");
    boundary_keys(&mut tree, "billing", "depends_on = [\"accounts\"]\n");
    let before = suite(&tree);

    tree.put("crates/money/src/lib.rs", "pub fn run() { todo!() }\n");

    assert_ne!(suite(&tree), before);
}

// spec: spec-engine-fingerprints/fingerprints/command-changes-the-suite [unit]
#[test]
fn changing_a_command_changes_only_that_suite() {
    let mut tree = billing();
    add_contract_suite(&mut tree);
    let unit = suite(&tree);
    let contract = of(&tree, "billing/contract", Kind::Suite);

    tree.edit(BOUNDARY_PATH, "\"//crates/billing:test\"]", "\"//crates/billing:test\", \"--config=ci\"]");

    assert_ne!(suite(&tree), unit);
    assert_eq!(of(&tree, "billing/contract", Kind::Suite), contract);
}

// spec: spec-engine-fingerprints/fingerprints/new-file-changes-the-suite [unit]
#[test]
fn adding_an_owned_file_changes_the_suite_and_removing_it_restores_it() {
    let mut tree = billing();
    let first = suite(&tree);

    tree.put("crates/billing/src/tax.rs", "pub fn tax() {}\n");
    let added = suite(&tree);
    tree.remove("crates/billing/src/tax.rs");

    assert_ne!(added, first);
    assert_eq!(suite(&tree), first);
}

const SUITE_TESTS: &str = "tests = [\"crates/billing/tests/**/*.rs\"]";
const WIDER_TESTS: &str = "tests = [\"crates/billing/tests/**/*.rs\", \"tests/billing/*.rs\"]";
const EXTRA: &str = "tests/billing/extra.rs";

fn with_tests_outside_the_component() -> Tree {
    let mut tree = billing().with(EXTRA, "#[test]\nfn refunds_twice() {}\n");
    tree.edit(BOUNDARY_PATH, SUITE_TESTS, WIDER_TESTS);
    tree
}

// spec: spec-engine-fingerprints/fingerprints/suite-test-file-changes-the-suite [unit]
#[test]
fn editing_or_emptying_a_test_file_of_the_suite_changes_the_suite() {
    let mut tree = with_tests_outside_the_component();
    let first = suite(&tree);

    tree.put(EXTRA, "#[test]\nfn refunds_twice() {\n    assert!(false);\n}\n");
    let edited = suite(&tree);
    tree.put(EXTRA, "");
    let emptied = suite(&tree);

    assert_ne!(edited, first);
    assert_ne!(emptied, edited);
    assert_ne!(emptied, first);
}

// spec: spec-engine-fingerprints/fingerprints/new-suite-test-file-changes-the-suite [unit]
#[test]
fn adding_a_test_file_of_the_suite_or_changing_its_patterns_changes_the_suite() {
    let mut tree = with_tests_outside_the_component();
    let first = suite(&tree);

    tree.put("tests/billing/more.rs", "#[test]\nfn refunds_again() {}\n");
    let added = suite(&tree);
    tree.edit(BOUNDARY_PATH, "\"tests/billing/*.rs\"", "\"tests/billing/**/*.rs\"");

    assert_ne!(added, first);
    assert_ne!(suite(&tree), added);
}

// spec: spec-engine-fingerprints/fingerprints/scenario-text-changes-only-that-scenario [unit]
#[test]
fn rewording_a_step_changes_only_the_adequacy_of_its_scenario() {
    let mut tree = billing();
    let full = of(&tree, "billing.refunds/full", Kind::Adequate);
    let partial = of(&tree, "billing.refunds/partial", Kind::Adequate);
    let unit = suite(&tree);

    tree.edit(REFUNDS_PATH, "When the order is refunded", "When the whole order is refunded");

    assert_ne!(of(&tree, "billing.refunds/full", Kind::Adequate), full);
    assert_eq!(of(&tree, "billing.refunds/partial", Kind::Adequate), partial);
    assert_eq!(suite(&tree), unit);
}

// spec: spec-engine-fingerprints/fingerprints/spec-header-changes-every-scenario [unit]
#[test]
fn changing_the_description_or_the_background_changes_every_scenario() {
    let header = "@spec:billing.refunds\nFeature: Refunds return the money\n  A refund returns what the customer paid.\n\n  Background:\n    Given a paid order of 30 EUR\n";
    let mut base = billing();
    base.edit(REFUNDS_PATH, "@spec:billing.refunds\nFeature: Refunds return the money\n", header);

    for (from, to) in [
        ("A refund returns what the customer paid.", "A refund returns all the customer paid."),
        ("  Background:\n    Given a paid order of 30 EUR\n", "  Background:\n    Given a paid order of 40 EUR\n"),
    ] {
        let mut tree = base.clone();
        let full = of(&tree, "billing.refunds/full", Kind::Adequate);
        let partial = of(&tree, "billing.refunds/partial", Kind::Adequate);

        tree.edit(REFUNDS_PATH, from, to);

        assert_ne!(of(&tree, "billing.refunds/full", Kind::Adequate), full, "{from}");
        assert_ne!(of(&tree, "billing.refunds/partial", Kind::Adequate), partial, "{from}");
    }
}

// spec: spec-engine-fingerprints/fingerprints/test-file-changes-the-scenarios-it-declares [unit]
#[test]
fn editing_a_test_file_changes_only_the_scenarios_it_declares() {
    let mut tree = billing();
    let full = of(&tree, "billing.refunds/full", Kind::Adequate);
    let partial = of(&tree, "billing.refunds/partial", Kind::Adequate);

    tree.edit("crates/billing/tests/full.rs", "fn refunds_in_full() {}", "fn refunds_in_full() {\n    assert!(true);\n}");

    assert_ne!(of(&tree, "billing.refunds/full", Kind::Adequate), full);
    assert_eq!(of(&tree, "billing.refunds/partial", Kind::Adequate), partial);
}

const RUST_TESTS: &str = "use super::*;

// SPEC billing.refunds/full
#[test]
fn refunds_in_full(
    amount: u32,
) {
    assert_eq!(refund(30), 30);
}

// SPEC billing.refunds/partial
#[test]
fn refunds_in_part() {
    assert_eq!(refund(10), 10);
}
";

const PYTHON_TESTS: &str = "class Refunds:
    # SPEC billing.refunds/full
    def refunds_in_full(
        self,
    ):
        assert refund(30) == 30

    # SPEC billing.refunds/partial
    @pytest.mark.slow
    def refunds_in_part(self):
        assert refund(10) == 10
";

const SWIFT_TESTS: &str = "struct Refunds {
    // SPEC billing.refunds/full
    @Test func refunds_in_full() {
        #expect(refund(30) == 30)
    }

    // SPEC billing.refunds/partial
    @Test func refunds_in_part() {
        #expect(refund(10) == 10)
    }
}
";

// spec: spec-engine-fingerprints/fingerprints/only-the-marked-test-changes-its-scenario [unit]
#[test]
fn editing_one_test_of_a_file_changes_only_the_scenarios_it_declares() {
    for (path, text, (full_line, full_edit), (partial_line, partial_edit)) in [
        ("crates/billing/tests/refunds.rs", RUST_TESTS, ("refund(30), 30", "refund(31), 31"), ("refund(10), 10", "refund(11), 11")),
        ("crates/billing/tests/refunds.py", PYTHON_TESTS, ("refund(30) == 30", "refund(31) == 31"), ("refund(10) == 10", "refund(11) == 11")),
        ("crates/billing/tests/Refunds.swift", SWIFT_TESTS, ("refund(30) == 30", "refund(31) == 31"), ("refund(10) == 10", "refund(11) == 11")),
    ] {
        let mut tree = billing().with(path, &text.replace("SPEC", "spec:"));
        tree.edit(BOUNDARY_PATH, "crates/billing/tests/**/*.rs", "crates/billing/tests/**/*");
        tree.put("crates/billing/tests/full.rs", "");
        tree.put("crates/billing/tests/partial.rs", "");
        let full = of(&tree, "billing.refunds/full", Kind::Adequate);
        let partial = of(&tree, "billing.refunds/partial", Kind::Adequate);

        tree.edit(path, partial_line, partial_edit);

        assert_eq!(of(&tree, "billing.refunds/full", Kind::Adequate), full, "{path}");
        assert_ne!(of(&tree, "billing.refunds/partial", Kind::Adequate), partial, "{path}");

        tree.edit(path, full_line, full_edit);

        assert_ne!(of(&tree, "billing.refunds/full", Kind::Adequate), full, "{path}");
    }
}

// spec: spec-engine-fingerprints/fingerprints/unnamed-test-follows-its-file [unit]
#[test]
fn a_marker_above_no_named_test_follows_the_whole_file() {
    let mut tree = billing();
    tree.put("crates/billing/tests/full.rs", "// spec: billing.refunds/full\nconst CASES: [u32; 1] = [30];\n\n\n\n\n\n\n\n\n\nfn helper() -> u32 {\n    30\n}\n");
    let full = of(&tree, "billing.refunds/full", Kind::Adequate);

    tree.edit("crates/billing/tests/full.rs", "    30\n", "    31\n");

    assert_ne!(of(&tree, "billing.refunds/full", Kind::Adequate), full);
}

/// The adequacy fingerprint of "full" in `billing()` as the engine wrote it when the input of each
/// test was its whole file.
const WHOLE_FILE_FULL: &str = "sha256:64f342c6891665a759913d7be04fadc75b8a2d0bc560d6e3bec692fc5d07cf23";
const FULL_ENTRY: &str = "specs/ledger/billing/scenarios/billing.refunds/full.toml";

// spec: spec-engine-fingerprints/fingerprints/whole-file-judgment-holds-until-its-files-change [unit]
#[test]
fn an_adequacy_recorded_on_whole_files_holds_until_a_file_changes() {
    let mut tree = billing().with(FULL_ENTRY, &format!("[adequate]\ninputs = \"{WHOLE_FILE_FULL}\"\nverdict = \"met\"\n"));

    assert_eq!(state(&project(&tree).report(None), "billing.refunds/full", Kind::Adequate), State::Valid);

    tree.edit("crates/billing/tests/full.rs", "#[test]\n", "#[test]\n\n");
    let loaded = project(&tree);
    assert_eq!(state(&loaded.report(None), "billing.refunds/full", Kind::Adequate), State::Stale);

    let entry = loaded.verdict("billing.refunds/full", Kind::Adequate, Verdict::Met, &[]).unwrap();
    let written = String::from_utf8(entry.bytes).unwrap();
    assert!(written.contains(&of(&tree, "billing.refunds/full", Kind::Adequate)), "{written}");
    assert_ne!(of(&tree, "billing.refunds/full", Kind::Adequate), WHOLE_FILE_FULL);
}

// spec: spec-engine-fingerprints/fingerprints/evidence-changes-the-judgment [unit]
#[test]
fn replacing_a_capture_changes_the_judgment_and_editing_sources_does_not() {
    let mut tree = billing().with("shots/refund-full.png", "full capture").with("shots/refund-partial.png", "partial capture");
    tree.edit(REFUNDS_PATH, "@id:full\n", "@id:full @judged:capture @evidence:shots/refund*.png\n");
    let before = of(&tree, "billing.refunds/full", Kind::Judged);

    tree.put(LIB, "pub fn refund() { todo!() }\n");
    assert_eq!(of(&tree, "billing.refunds/full", Kind::Judged), before);

    tree.put("shots/refund-partial.png", "partial capture, retaken");
    assert_ne!(of(&tree, "billing.refunds/full", Kind::Judged), before);
}

// spec: spec-engine-fingerprints/fingerprints/judgment-without-evidence-follows-the-component [unit]
#[test]
fn a_judgment_without_an_evidence_pattern_follows_the_component() {
    for tag in ["@judged", "@judged:capture", "@judged:video"] {
        let mut tree = billing();
        tree.edit(REFUNDS_PATH, "@id:full\n", &format!("@id:full {tag}\n"));
        let before = of(&tree, "billing.refunds/full", Kind::Judged);

        tree.put(LIB, "pub fn refund() { todo!() }\n");

        assert_ne!(of(&tree, "billing.refunds/full", Kind::Judged), before, "{tag}");
    }
}

// spec: spec-engine-fingerprints/fingerprints/unlisted-file-never-counts [unit]
#[test]
fn a_file_the_caller_does_not_list_changes_no_fingerprint() {
    let listed = fingerprints(&project(&rich()));
    let with_unlisted = rich().unlisted("crates/billing/target/debug/out.bin", "build output");

    assert!(!listed.is_empty());
    assert_eq!(fingerprints(&project(&with_unlisted)), listed);
}

// spec: spec-engine-fingerprints/fingerprints/fingerprint-format [unit]
#[test]
fn every_fingerprint_is_sha256_and_64_lowercase_hex_digits() {
    let found = fingerprints(&project(&rich()));
    let kinds: Vec<Kind> = found.keys().map(|(_, kind)| *kind).collect();

    for kind in [Kind::Suite, Kind::Adequate, Kind::Judged, Kind::Reference] {
        assert!(kinds.contains(&kind), "no {kind:?} among {found:#?}");
    }
    for ((subject, kind), fingerprint) in &found {
        let fingerprint = fingerprint.as_deref().unwrap_or_else(|| panic!("no {kind:?} fingerprint for {subject}"));
        assert!(is_fingerprint(fingerprint), "{subject} {kind:?}: {fingerprint}");
    }
}

/// A tree whose caller knows the SHA-256 of every file and hands it instead of the bytes.
struct Hashing {
    tree: Tree,
    hashes: BTreeMap<String, String>,
    hashed: RefCell<BTreeSet<String>>,
}

impl Hashing {
    fn new(tree: &Tree) -> Hashing {
        let copy = tree.clone();
        let hashes = copy
            .paths()
            .into_iter()
            .filter_map(|path| copy.read(&path).map(|bytes| (path, format!("{:x}", Sha256::digest(bytes)))))
            .collect();
        Hashing { tree: tree.clone(), hashes, hashed: RefCell::default() }
    }
}

impl Files for Hashing {
    fn paths(&self) -> Vec<String> {
        self.tree.paths()
    }

    fn read(&self, path: &str) -> Option<Vec<u8>> {
        self.tree.read(path)
    }

    fn digest(&self, path: &str) -> Option<String> {
        self.hashed.borrow_mut().insert(path.to_string());
        self.hashes.get(path).cloned()
    }
}

// spec: spec-engine-fingerprints/fingerprints/fingerprinted-files-are-hashed-not-read [unit]
#[test]
fn a_file_the_engine_only_fingerprints_is_hashed_by_its_caller_and_never_read() {
    let tree = rich();
    let hashing = Hashing::new(&tree);

    let loaded = load(&hashing).unwrap_or_else(|problems| panic!("the project does not load: {problems:#?}"));

    assert_eq!(fingerprints(&loaded), fingerprints(&project(&tree)));
    for path in [LIB, "shots/receipt.png", "shots/refund.png"] {
        assert!(!hashing.tree.was_read(path), "{path} was read");
        assert!(hashing.hashed.borrow().contains(path), "{path} was not hashed");
    }
}
