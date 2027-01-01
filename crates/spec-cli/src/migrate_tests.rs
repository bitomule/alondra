use std::collections::BTreeMap;

use alondra_spec_engine::{Evidence, Files, Kind, Verdict, load};
use serde_json::Value;

use super::{Migration, judgments, migrate};

const SETTINGS: &str = "format = 1\n\n[specs]\nenabled = true\ndir = \"specs\"\n\n[decisions]\nenabled = true\ndir = \"docs/decisions\"\n";

const BILLING: &str = "id = \"billing\"
owns = [\"crates/billing/**\"]
inputs = [\"crates/money/**\"]
surface = \"specs/billing/surface.txt\"

[[suite]]
id = \"unit\"
run = [\"bazelisk\", \"test\", \"//crates/billing:billing_test\"]
tests = [\"crates/billing/tests/*.rs\"]
";

const SHOP: &str = "id = \"shop\"
owns = [\"crates/shop/**\"]
inputs = [\"crates/money/**\", \"crates/catalog/**\"]
depends_on = [\"billing\"]

[[suite]]
id = \"unit\"
run = [\"bazelisk\", \"test\", \"//crates/shop:shop_test\"]
tests = [\"crates/shop/tests/*.rs\"]
";

const LEGACY: &str = "id = \"legacy\"
owns_rest = true
depends_on = []

[[suite]]
id = \"all-tests\"
run = [\"bazelisk\", \"test\", \"//...\"]
tests = [\"tools/tests/*.py\"]
timeout_minutes = 240
";

const REFUNDS: &str = "@spec:billing.refunds
@decision:hold-payments
Feature: Refunds return the money

  @id:full
  Scenario: Full refund
    Given a paid order of 30 EUR
    When the order is refunded
    Then the customer receives 30 EUR

  @id:twice
  Scenario: A second refund of the same order is refused
    Given a paid order of 30 EUR
    When the order is refunded
    Then the customer receives 30 EUR
    When the order is refunded again
    Then the refund is refused with \"already refunded\"
    And the customer still has 30 EUR back

  @id:looks-right @judged
  Scenario: The receipt reads well
    Given a refunded order
    When its receipt is printed
    Then its receipt names the order and the amount

  @id:hidden-case @reserved
  Scenario: A refund in another currency
    Given a paid order of 30 USD
    When the order is refunded
    Then the customer receives 30 USD
";

const ODDITIES: &str = "@spec:billing.oddities
Feature: Scenarios Probata reads differently

  @id:no-action
  Scenario: A state that holds without an action
    Given a paid order
    And the order was refunded
    Then the order is closed

  @id:check-first
  Scenario: A check before the action
    Given a refund is planned
    Then settling the refund is refused
    When the refund is paid
    Then settling the refund is accepted

  @id:printed
  Scenario: The receipt is printed exactly
    Given a refunded order
    When its receipt is printed
    Then the receipt is
      \"\"\"
      Refund: 30 EUR

        Paid: 50 EUR
      \"\"\"

  @id:ledger-text
  Scenario Outline: A ledger entry names its tables
    Given an entry with an \"[[adequate]]\" record at \"sha256:<A>\"
    When it is read as <format>
    Then it holds one record

    Examples:
      | format |
      | one    |
";

const BILLING_BOUNDARY: &str = "@spec:billing.boundary
@decision:hold-payments
Feature: What billing offers
  Billing is reached through its public surface.

  @id:surface @boundary:surface
  Scenario: The surface is the snapshot
    Given the public surface of billing
    When it is printed
    Then it equals \"specs/billing/surface.txt\"

  @id:needs-nothing @boundary:dependencies
  Scenario: Billing depends on no component
    Given the boundary of billing
    When it is read
    Then it names no dependency
";

const SHOP_CART: &str = "@spec:shop.cart
@decision:hold-payments
Feature: The cart pays through billing

  @id:pay
  Scenario: Paying the cart charges the order
    Given a cart of 30 EUR
    When the buyer pays
    Then billing holds 30 EUR

  @id:needs-billing @boundary:dependencies
  Scenario: The shop depends on billing alone
    Given the boundary of the shop
    When it is read
    Then it names billing and nothing else
";

const LEGACY_SUITE: &str = "@spec:legacy.all-tests
Feature: The rest runs every test

  @id:runs-every-test
  Scenario: The suite is the whole repository
    Given the boundary of legacy
    When its suite is read
    Then its command is exactly \"bazelisk\", \"test\", \"//...\"

  @id:names-no-dependency @boundary:dependencies
  Scenario: The rest owner names no dependency
    Given the boundary of legacy
    When it is read
    Then it owns the rest and names no dependency
";

const DECISION: &str = "+++
id = \"hold-payments\"
title = \"Hold the buyer's payment until the item arrives\"
status = \"accepted\"
date = \"2026-12-01\"
supersedes = []
superseded_by = \"\"
+++

## Context

A buyer pays a stranger.

## Decision

The shop holds the payment until the buyer confirms the item arrived.

## Consequences

The seller waits for the money.

## Confirmation

The scenarios of \"shop.cart\".
";

pub(crate) fn project() -> Memory {
    Memory(
        [
            ("alondra.toml", SETTINGS),
            ("specs/billing/boundary.toml", BILLING),
            ("specs/billing/boundary.feature", BILLING_BOUNDARY),
            ("specs/billing/refunds.feature", REFUNDS),
            ("specs/billing/oddities.feature", ODDITIES),
            ("crates/billing/tests/oddities.rs", "// spec: billing.oddities/no-action\n// spec: billing.oddities/check-first\n// spec: billing.oddities/printed\n// spec: billing.oddities/ledger-text\n#[test]\nfn oddities() {}\n"),
            ("specs/billing/surface.txt", "pub fn refund()\n"),
            ("specs/shop/boundary.toml", SHOP),
            ("specs/shop/cart.feature", SHOP_CART),
            ("specs/legacy/boundary.toml", LEGACY),
            ("specs/legacy/all-tests.feature", LEGACY_SUITE),
            ("specs/ledger/billing/suites/unit.toml", "inputs = \"sha256:0000000000000000000000000000000000000000000000000000000000000000\"\n"),
            ("docs/decisions/hold-payments.md", DECISION),
            ("crates/billing/src/lib.rs", "//! Refunds.\npub fn refund() {}\n"),
            ("crates/billing/BUILD.bazel", "rust_library(name = \"billing\")\n"),
            ("crates/billing/receipt.png", "\u{89}PNG"),
            ("crates/money/src/lib.rs", "pub struct Money;\n"),
            ("crates/catalog/src/lib.rs", "pub struct Item;\n"),
            ("crates/shop/src/lib.rs", "pub fn pay() {}\n"),
            (
                "crates/billing/tests/refunds.rs",
                "// spec: billing.refunds/full\n#[test]\nfn full() {}\n\n// spec: billing.refunds/twice\n#[test]\nfn twice() {}\n\n// spec: billing.boundary/surface\n#[test]\nfn surface() {}\n\n// spec: billing.boundary/needs-nothing\n#[test]\nfn needs_nothing() {}\n",
            ),
            ("crates/shop/tests/cart.rs", "// spec: shop.cart/pay\n#[test]\nfn pay() {}\n\n// spec: shop.cart/needs-billing\n#[test]\nfn needs_billing() {}\n"),
            ("tools/tests/test_suite.py", "# spec: legacy.all-tests/runs-every-test\ndef test_suite():\n    pass\n\n# spec: legacy.all-tests/names-no-dependency\ndef test_boundary():\n    pass\n"),
            ("tools/release.sh", "#!/bin/sh\necho release\n"),
        ]
        .into_iter()
        .map(|(path, text)| (path.to_owned(), text.as_bytes().to_vec()))
        .collect(),
    )
}

#[derive(Clone)]
pub(crate) struct Memory(pub(crate) BTreeMap<String, Vec<u8>>);

impl Files for Memory {
    fn paths(&self) -> Vec<String> {
        self.0.keys().cloned().collect()
    }

    fn read(&self, path: &str) -> Option<Vec<u8>> {
        self.0.get(path).cloned()
    }
}

pub(crate) fn migrated(files: &Memory) -> (Migration, Memory) {
    let project = load(files).unwrap_or_else(|problems| panic!("the fixture must load: {problems:?}"));
    let migration = migrate(&project, files);
    let mut after = files.0.clone();
    for path in &migration.removes {
        after.remove(path);
    }
    for (path, bytes) in &migration.writes {
        after.insert(path.clone(), bytes.clone());
    }
    (migration, Memory(after))
}

pub(crate) fn text(files: &Memory, path: &str) -> String {
    String::from_utf8(files.0.get(path).unwrap_or_else(|| panic!("{path} is missing")).clone()).expect("utf-8")
}

fn probata_errors(files: &Memory) -> Vec<String> {
    let sources: Vec<(String, String)> = files
        .0
        .iter()
        .filter(|(path, _)| path.starts_with("specs/") && [".feature", ".toml", ".md"].iter().any(|end| path.ends_with(end)))
        .map(|(path, bytes)| (path.clone(), String::from_utf8_lossy(bytes).into_owned()))
        .collect();
    let root = crate::test_support::Directory::new();
    for (path, bytes) in files.0.iter().filter(|(path, _)| path.starts_with("extensions/")) {
        let file = root.join(path);
        std::fs::create_dir_all(file.parent().expect("a file has a folder")).expect("folder");
        std::fs::write(file, bytes).expect("write");
    }
    let (_, diagnostics) = probata::analyze_at(&sources, &root);
    diagnostics.into_iter().filter(|found| found.severity == probata::diag::Severity::Error).map(|found| format!("{} {}: {}", found.file, found.code, found.message)).collect()
}

fn reported<'a>(list: &'a [Value], path: &str) -> Option<&'a Value> {
    list.iter().find(|entry| entry["path"] == path)
}

// spec: spec-cli/migrate/reads-in-probata
#[test]
fn the_migrated_specs_read_in_probata_without_errors() {
    let (_, after) = migrated(&project());

    assert_eq!(probata_errors(&after), Vec::<String>::new());
}

// spec: spec-cli/migrate/two-actions-two-rules
#[test]
fn a_scenario_with_two_actions_becomes_two_rules_and_its_test_cites_both() {
    let (migration, after) = migrated(&project());

    let refunds = text(&after, "specs/billing/refunds.feature");
    assert!(refunds.contains("@id:twice @bazel\n  Scenario: A second refund of the same order is refused\n"), "{refunds}");
    assert!(refunds.contains("@id:twice-2 @bazel\n  Scenario: A second refund of the same order is refused (2)\n    Given a paid order of 30 EUR\n    And the order is refunded\n    And the customer receives 30 EUR\n    When the order is refunded again\n"), "{refunds}");
    let tests = text(&after, "crates/billing/tests/refunds.rs");
    assert!(tests.contains("// spec: billing/refunds/twice\n// spec: billing/refunds/twice-2\n"), "{tests}");
    assert!(migration.report.split.iter().any(|split| split["to"] == serde_json::json!(["billing/refunds/twice", "billing/refunds/twice-2"])));
}

// spec: spec-cli/migrate/reserved-leaves
#[test]
fn a_reserved_scenario_leaves_the_spec_and_is_reported() {
    let (migration, after) = migrated(&project());

    assert!(!text(&after, "specs/billing/refunds.feature").contains("hidden-case"));
    assert_eq!(migration.report.reserved, vec!["billing.refunds/hidden-case".to_owned()]);
}

// spec: spec-cli/migrate/judged-method
#[test]
fn a_judged_scenario_takes_a_judgment_method_with_its_criteria() {
    let (_, after) = migrated(&project());

    let refunds = text(&after, "specs/billing/refunds.feature");
    assert!(refunds.contains("@id:looks-right @agent\n  Scenario: The receipt reads well\n    Criteria: its receipt names the order and the amount\n"), "{refunds}");
    assert!(!text(&after, "specs/probata.toml").contains("agent"), "a judgment needs no declaration");
}

// spec: spec-cli/migrate/decision-to-most-cited
#[test]
fn a_decision_goes_to_the_component_that_cites_it_most_and_the_others_depend_on_it() {
    let (migration, after) = migrated(&project());

    let adr = text(&after, "specs/billing/adr/hold-payments.md");
    assert!(adr.starts_with("+++\ntitle = \"Hold the buyer's payment until the item arrives\"\ncomponent = \"billing\"\n+++\n\n## Context\n"), "{adr}");
    assert!(!after.0.contains_key("docs/decisions/hold-payments.md"));
    assert!(text(&after, "specs/shop/cart.feature").starts_with("@spec:shop.cart\n@decision:billing/hold-payments\n"));
    assert!(text(&after, "specs/billing/refunds.feature").starts_with("@spec:billing.refunds\n@decision:hold-payments\n"));
    assert!(text(&after, "specs/shop/cart.toml").contains("depends = [\"billing\"]"));
    assert_eq!(migration.report.decisions[0]["home"], "billing");
}

pub(crate) fn decision(id: &str, title: &str, status: &str, supersedes: &str, superseded_by: &str) -> Vec<u8> {
    format!("+++\nid = \"{id}\"\ntitle = \"{title}\"\nstatus = \"{status}\"\ndate = \"2026-11-01\"\nsupersedes = [{supersedes}]\nsuperseded_by = \"{superseded_by}\"\n+++\n\n## Context\n\n{title}.\n\n## Decision\n\n{title}.\n\n## Consequences\n\nNone.\n\n## Confirmation\n\nA test.\n").into_bytes()
}

pub(crate) fn with_a_decision_named_like_a_rule() -> Memory {
    let mut files = project();
    let cart = text(&files, "specs/shop/cart.feature").replacen("@spec:shop.cart\n", "@spec:shop.cart\n@decision:cart\n", 1);
    files.0.insert("specs/shop/cart.feature".to_owned(), cart.into_bytes());
    files.0.insert("docs/decisions/cart.md".to_owned(), decision("cart", "A cart holds one order", "accepted", "", ""));
    files
}

// spec: spec-cli/migrate/uncited-decision-follows-successor
#[test]
fn a_decision_nobody_cites_goes_with_the_decision_that_supersedes_it() {
    let mut files = project();
    let hold = text(&files, "docs/decisions/hold-payments.md").replace("supersedes = []", "supersedes = [\"pay-on-order\"]");
    files.0.insert("docs/decisions/hold-payments.md".to_owned(), hold.into_bytes());
    files.0.insert("docs/decisions/pay-on-order.md".to_owned(), decision("pay-on-order", "Take the payment with the order", "superseded", "", "hold-payments"));

    let (_, after) = migrated(&files);

    let adr = text(&after, "specs/billing/adr/pay-on-order.md");
    assert!(adr.starts_with("+++\ntitle = \"Take the payment with the order\"\ncomponent = \"billing\"\n"), "{adr}");
    assert!(adr.contains("## Context\n\nTake the payment with the order.\n"), "{adr}");
    assert!(text(&after, "specs/billing/adr/hold-payments.md").contains("supersedes = \"pay-on-order\"\n"));
    assert_eq!(probata_errors(&after), Vec::<String>::new());
}

// spec: spec-cli/migrate/decision-without-component
#[test]
fn a_decision_with_no_component_to_go_to_stays_where_it_was_and_is_reported() {
    let mut files = project();
    for path in ["specs/legacy/boundary.toml", "specs/legacy/all-tests.feature", "tools/tests/test_suite.py"] {
        files.0.remove(path);
    }
    files.0.insert("docs/decisions/use-cents.md".to_owned(), decision("use-cents", "Amounts are counted in cents", "accepted", "", ""));

    let (migration, after) = migrated(&files);

    assert!(after.0.contains_key("docs/decisions/use-cents.md"));
    assert!(!after.0.keys().any(|path| path.ends_with("/adr/use-cents.md")));
    assert!(migration.report.decisions.iter().any(|entry| entry["id"] == "use-cents" && entry["left"].is_string()));
    assert_eq!(probata_errors(&after), Vec::<String>::new());
}

// spec: spec-cli/migrate/decision-named-like-a-rule
#[test]
fn a_decision_named_like_a_rule_of_its_component_is_renamed() {
    let (migration, after) = migrated(&with_a_decision_named_like_a_rule());

    assert!(text(&after, "specs/shop/adr/cart-decision.md").contains("title = \"A cart holds one order\"\n"));
    assert!(text(&after, "specs/shop/cart.feature").contains("@decision:cart-decision\n"));
    assert!(migration.report.decisions.iter().any(|entry| entry["id"] == "cart" && entry["renamed"] == "cart-decision"));
    assert_eq!(probata_errors(&after), Vec::<String>::new());
}

// spec: spec-cli/migrate/marks-name-rule-and-method
#[test]
fn test_marks_name_the_rule_and_the_method_of_their_suite() {
    let (_, after) = migrated(&project());

    assert!(text(&after, "crates/shop/tests/cart.rs").starts_with("// spec: shop/cart/pay\n"));
    assert!(text(&after, "tools/tests/test_suite.py").starts_with("# spec: legacy/all-tests/runs-every-test\n"));
    assert!(text(&after, "specs/legacy/all-tests.feature").contains("@id:runs-every-test @all-tests\n"));
}

// spec: spec-cli/migrate/each-scenario-takes-the-tag-of-what-runs-its-tests
#[test]
fn each_scenario_takes_the_tag_of_what_runs_its_tests() {
    let (_, after) = migrated(&project());

    for (path, tags) in [("specs/shop/cart.feature", "  @id:pay @bazel"), ("specs/legacy/all-tests.feature", "  @id:runs-every-test @all-tests")] {
        let feature = text(&after, path);
        assert!(feature.lines().any(|line| line == tags), "{path}: {feature}");
    }
}

// spec: spec-cli/migrate/implements-lines
#[test]
fn each_file_one_component_claims_says_so_and_a_shared_file_stays_with_the_rest() {
    let (migration, after) = migrated(&project());

    assert_eq!(text(&after, "crates/billing/src/lib.rs"), "// implements: billing\n//! Refunds.\npub fn refund() {}\n");
    assert_eq!(text(&after, "crates/billing/BUILD.bazel"), "# implements: billing\nrust_library(name = \"billing\")\n");
    assert_eq!(text(&after, "crates/catalog/src/lib.rs"), "// implements: shop\npub struct Item;\n");
    assert_eq!(text(&after, "crates/money/src/lib.rs"), "pub struct Money;\n");
    assert_eq!(reported(&migration.report.unmarked, "crates/money/src/lib.rs").map(|entry| entry["why"].clone()), Some("shared".into()));
    assert_eq!(reported(&migration.report.unmarked, "crates/billing/receipt.png").map(|entry| entry["why"].clone()), Some("no_comment".into()));
    assert!(!text(&after, "crates/billing/tests/refunds.rs").contains("implements:"));
    assert_eq!(text(&after, "tools/release.sh"), "#!/bin/sh\necho release\n");
}

// spec: spec-cli/migrate/settings-and-ledger
#[test]
fn the_settings_turn_on_probata_and_the_ledger_and_boundaries_leave() {
    let (_, after) = migrated(&project());

    let settings = text(&after, "alondra.toml");
    assert!(settings.contains("[specs]\nengine = \"probata\"\n"), "{settings}");
    assert!(!settings.contains("[decisions]"), "{settings}");
    assert!(!after.0.keys().any(|path| path.starts_with("specs/ledger/")));
    assert!(!after.0.contains_key("specs/shop/boundary.toml"));
    assert!(!after.0.contains_key("specs/legacy/boundary.toml"));
    assert!(after.0.contains_key("specs/shop/cart.toml") && after.0.contains_key("specs/legacy/all-tests.toml"));
    let billing = text(&after, "specs/billing/boundary.toml");
    assert!(billing.contains("[boundary.surface]") && billing.contains("contract = \"specs/billing/surface.txt\""), "{billing}");
    assert!(text(&after, "specs/billing/boundary.feature").contains("    Crosses: surface/public-surface\n"));
}

// spec: spec-cli/migrate/given-as-action
#[test]
fn a_scenario_without_an_action_takes_its_last_given_as_the_action() {
    let (migration, after) = migrated(&project());

    let oddities = text(&after, "specs/billing/oddities.feature");
    assert!(oddities.contains("    Given a paid order\n    When the order was refunded\n    Then the order is closed\n"), "{oddities}");
    assert!(migration.report.edited.iter().any(|edit| edit["rule"] == "billing.oddities/no-action" && edit["edit"] == "its last Given is the action: And the order was refunded"));
}

// spec: spec-cli/migrate/check-first-own-rule
#[test]
fn a_check_before_the_action_is_a_rule_of_its_own() {
    let (_, after) = migrated(&project());

    let oddities = text(&after, "specs/billing/oddities.feature");
    assert!(oddities.contains("  @id:check-first @bazel\n  Scenario: A check before the action\n    When a refund is planned\n    Then settling the refund is refused\n\n"), "{oddities}");
    assert!(oddities.contains("  @id:check-first-2 @bazel\n  Scenario: A check before the action (2)\n    Given a refund is planned\n    And settling the refund is refused\n    When the refund is paid\n"), "{oddities}");
}

// spec: spec-cli/migrate/unread-text-rewritten
#[test]
fn what_probata_does_not_read_is_rewritten_and_reported() {
    let (migration, after) = migrated(&project());

    let oddities = text(&after, "specs/billing/oddities.feature");
    assert!(oddities.contains("an \"[ [adequate] ]\" record at \"sha256:{A}\"\n    When it is read as <format>\n"), "{oddities}");
    let edits = edits_of(&migration, "billing.oddities/ledger-text");
    assert!(edits.iter().any(|edit| edit.starts_with("text rewritten: Given an entry with an \"[[adequate]]\" record at \"sha256:<A>\" -> Given an entry with an \"[ [adequate] ]\" record at \"sha256:{A}\"")), "{edits:?}");
}

fn edits_of<'a>(migration: &'a Migration, rule: &str) -> Vec<&'a str> {
    migration.report.edited.iter().filter(|edit| edit["rule"] == rule).filter_map(|edit| edit["edit"].as_str()).collect()
}

fn replaced(path: &str, from: &str, to: &str) -> Memory {
    let mut files = project();
    let before = text(&files, path);
    assert!(before.contains(from), "{path} must hold {from}");
    files.0.insert(path.to_owned(), before.replacen(from, to, 1).into_bytes());
    files
}

// spec: spec-cli/migrate/doc-string-kept
#[test]
fn the_text_of_a_doc_string_stays_as_one_step_per_line() {
    let (migration, after) = migrated(&project());

    let oddities = text(&after, "specs/billing/oddities.feature");
    assert!(oddities.contains("    Then the receipt is\n    And line 1 is `Refund: 30 EUR`\n    And line 2 is empty\n    And line 3 is `  Paid: 50 EUR`\n\n"), "{oddities}");
    assert_eq!(edits_of(&migration, "billing.oddities/printed"), vec!["doc string written in 3 steps"]);
    assert_eq!(migration.report.unconverted, vec![]);
    assert_eq!(probata_errors(&after), Vec::<String>::new());
}

// spec: spec-cli/migrate/doc-string-kept
#[test]
fn a_doc_string_that_quotes_a_scenario_stays_in_its_own() {
    let (_, after) = migrated(&replaced("specs/billing/oddities.feature", "        Paid: 50 EUR\n", "      @id:inside\n      Scenario: Not a scenario of this spec\n"));

    let oddities = text(&after, "specs/billing/oddities.feature");
    assert!(oddities.contains("    And line 3 is `@id:inside`\n    And line 4 is `Scenario: Not a scenario of this spec`\n\n"), "{oddities}");
}

// spec: spec-cli/migrate/doc-string-kept
#[test]
fn the_doc_string_of_a_given_that_becomes_the_action_keeps_its_lines_after_it() {
    let (_, after) = migrated(&replaced("specs/billing/oddities.feature", "    And the order was refunded\n", "    And the order was refunded\n      \"\"\"\n      in cash\n      \"\"\"\n"));

    let oddities = text(&after, "specs/billing/oddities.feature");
    assert!(oddities.contains("    When the order was refunded\n    And line 1 is `in cash`\n    Then the order is closed\n"), "{oddities}");
}

// spec: spec-cli/migrate/judged-doc-string-in-criteria
#[test]
fn the_criteria_of_a_judged_scenario_hold_the_text_of_its_doc_string() {
    let step = "    Then its receipt names the order and the amount\n";
    let (_, after) = migrated(&replaced("specs/billing/refunds.feature", step, &format!("{step}      \"\"\"\n      Refund: 30 EUR\n      \"\"\"\n")));

    let refunds = text(&after, "specs/billing/refunds.feature");
    let criteria: Vec<&str> = refunds.lines().filter_map(|line| line.trim().strip_prefix("Criteria: ")).collect();
    assert_eq!(criteria, vec!["its receipt names the order and the amount", "line 1 is `Refund: 30 EUR`"]);
}

// spec: spec-cli/migrate/doc-string-not-convertible
#[test]
fn a_doc_string_that_cannot_be_kept_exactly_stops_the_migration() {
    let path = "specs/billing/oddities.feature";
    let brackets = replaced(path, "      Refund: 30 EUR\n", "      [[adequate]]\n");
    let mut placeholder = replaced(path, "      Refund: 30 EUR\n", "      Refund: <A>\n");
    let outline = text(&placeholder, path)
        .replace("Scenario: The receipt is printed exactly", "Scenario Outline: The receipt is printed exactly")
        .replace("        Paid: 50 EUR\n      \"\"\"\n", "        Paid: 50 EUR\n      \"\"\"\n\n    Examples:\n      | amount |\n      | 30     |\n");
    placeholder.0.insert(path.to_owned(), outline.into_bytes());
    let background = replaced(path, "  @id:no-action\n", "  Background:\n    Given a shop that sells\n      \"\"\"\n      shoes\n      \"\"\"\n\n  @id:no-action\n");
    let line_of = |files: &Memory, head: &str| text(files, path).lines().position(|line| line.trim_start().starts_with(head)).expect("the head") + 1;
    let printed = "billing.oddities/printed";

    for (files, dry_run, head, name, why) in [
        (&brackets, false, "Scenario: The receipt is printed", printed, "line 1 is `[[adequate]]`"),
        (&brackets, true, "Scenario: The receipt is printed", printed, "line 1 is `[[adequate]]`"),
        (&placeholder, false, "Scenario Outline: The receipt is printed", printed, "line 1 is `Refund: <A>`"),
        (&background, false, "Background:", "billing.oddities", "its Background has a doc string"),
    ] {
        let (root, paths) = on_disk(files);

        let (code, out) = migrate_command(&root, &paths, dry_run, !dry_run);

        assert_eq!(code, crate::PENDING, "{out}");
        let named = format!("{path}:{}: {name}: ", line_of(files, head));
        assert!(out.lines().any(|line| line.starts_with(&named) && line.ends_with(why)), "{named} … {why}: {out}");
        assert!(!root.join("specs/probata.toml").exists());
        for (path, bytes) in &files.0 {
            assert_eq!(&std::fs::read(root.join(path)).expect("still there"), bytes, "{path}");
        }
    }
}

const SHOTS: &str = "@spec:billing.shots
Feature: Receipts look right

  @id:printed-receipt @judged:capture @evidence:crates/billing/shots/*.png
  Scenario: The printed receipt looks like the design
    Given a refunded order
    When its receipt is printed
    Then the receipt shows the amount in bold

  @id:emailed-receipt @judged:capture @evidence:crates/billing/shots/*.png
  Scenario: The emailed receipt looks like the design
    Given a refunded order
    When its receipt is emailed
    Then the email shows the amount in bold
";

fn judged(files: &mut Memory, subject: &str, verdict: Verdict, evidence: &[Evidence]) {
    let project = load(&*files).unwrap_or_else(|problems| panic!("the fixture must load: {problems:?}"));
    let entry = project.verdict(subject, Kind::Judged, verdict, evidence).expect("a verdict entry");
    files.0.insert(entry.path, entry.bytes);
}

// spec: spec-cli/migrate/valid-capture-judgment-carries
#[test]
fn only_a_valid_met_judgment_of_a_capture_keeps_its_verdict() {
    let mut files = project();
    files.0.insert("specs/billing/shots.feature".to_owned(), SHOTS.as_bytes().to_vec());
    files.0.insert("crates/billing/shots/receipt.png".to_owned(), b"\x89PNG one".to_vec());
    let shot = [Evidence { name: "crates/billing/shots/receipt.png".to_owned(), bytes: b"\x89PNG one".to_vec() }];
    judged(&mut files, "billing.shots/printed-receipt", Verdict::Met, &shot);
    judged(&mut files, "billing.refunds/looks-right", Verdict::Met, &[]);
    let project = load(&files).expect("the fixture loads");

    let (carried, left) = judgments(&project, &migrate(&project, &files).report);

    assert_eq!(carried.iter().map(|judgment| (judgment.to.as_str(), judgment.method)).collect::<Vec<_>>(), vec![("billing/shots/printed-receipt", "capture")]);
    let why = |from: &str| left.iter().find(|entry| entry["from"] == from).map(|entry| entry["why"].as_str().unwrap_or_default().to_owned());
    assert_eq!(why("billing.shots/emailed-receipt").as_deref(), Some("never judged"));
    assert!(why("billing.refunds/looks-right").is_some_and(|why| why.contains("reads the code")));
}

// spec: spec-cli/migrate/changed-capture-not-carried
#[test]
fn a_judgment_whose_capture_changed_since_is_not_carried() {
    let mut files = project();
    files.0.insert("specs/billing/shots.feature".to_owned(), SHOTS.as_bytes().to_vec());
    files.0.insert("crates/billing/shots/receipt.png".to_owned(), b"\x89PNG one".to_vec());
    let shot = [Evidence { name: "crates/billing/shots/receipt.png".to_owned(), bytes: b"\x89PNG one".to_vec() }];
    judged(&mut files, "billing.shots/printed-receipt", Verdict::Met, &shot);
    files.0.insert("crates/billing/shots/receipt.png".to_owned(), b"\x89PNG two".to_vec());
    let project = load(&files).expect("the fixture loads");

    let (carried, left) = judgments(&project, &migrate(&project, &files).report);

    assert!(carried.is_empty(), "{carried:?}");
    assert!(left.iter().any(|entry| entry["from"] == "billing.shots/printed-receipt" && entry["why"].as_str().is_some_and(|why| why.starts_with("stale"))));
}

fn on_disk(files: &Memory) -> (crate::test_support::Directory, Vec<String>) {
    let root = crate::test_support::Directory::new();
    for (path, bytes) in &files.0 {
        let file = root.join(path);
        std::fs::create_dir_all(file.parent().expect("a file has a folder")).expect("folder");
        std::fs::write(file, bytes).expect("write");
    }
    (root, files.0.keys().cloned().collect())
}

fn migrate_command(root: &std::path::Path, paths: &[String], dry_run: bool, branch: bool) -> (i32, String) {
    let mut out = vec![];
    let command = crate::SpecCmd::Migrate { report: None, dry_run, branch, back: None };
    let code = crate::run_in(root, paths.to_vec(), command, false, &mut out).expect("the command runs");
    (code, String::from_utf8(out).expect("utf-8"))
}

// spec: spec-cli/migrate/dry-run
#[test]
fn a_dry_run_reports_the_migration_and_writes_nothing() {
    let files = project();
    let (root, paths) = on_disk(&files);

    let (code, out) = migrate_command(&root, &paths, true, false);

    assert_eq!(code, crate::CLEAN, "{out}");
    assert!(out.contains("probata_check: "), "{out}");
    for (path, bytes) in &files.0 {
        assert_eq!(&std::fs::read(root.join(path)).expect("still there"), bytes, "{path}");
    }
}

// spec: spec-cli/migrate/dry-run
#[test]
fn a_dry_run_prints_each_error_probata_finds_in_the_migrated_specs() {
    let mut files = project();
    files.0.insert("specs/billing/adr/stray.md".to_owned(), b"A note with no header.\n".to_vec());
    let (_, after) = migrated(&files);
    let expected = probata_errors(&after);
    assert!(!expected.is_empty(), "the stray decision must be an error for Probata");
    let (root, paths) = on_disk(&files);

    let (code, out) = migrate_command(&root, &paths, true, false);

    assert_eq!(code, crate::PENDING, "{out}");
    assert!(out.contains(&format!("probata_check: {}\n", expected.len())), "{out}");
    assert!(out.contains("specs/billing/adr/stray.md:"), "{out}");
    for (path, bytes) in &files.0 {
        assert_eq!(&std::fs::read(root.join(path)).expect("still there"), bytes, "{path}");
    }
}

// spec: spec-cli/migrate/dry-run
#[test]
fn a_dry_run_keeps_its_extensions_while_another_one_ends() {
    let (migration, _) = migrated(&project());
    assert!(!migration.report.installed.is_empty(), "the fixture must install extensions");
    let root = crate::test_support::Directory::new();
    std::fs::create_dir_all(&*root).expect("root");
    let checkout = crate::Checkout { root: root.canonicalize().expect("root"), paths: vec![], remembered: crate::digests::Remembered::none() };

    let kept = crate::with_extensions(&checkout, &migration, |outer| {
        crate::with_extensions(&checkout, &migration, |_| ()).expect("the other dry run");
        outer.join("extensions/bazel/probata-bazel").exists()
    })
    .expect("the dry run");

    assert!(kept, "the extensions of a dry run vanished when another dry run of the process ended");
}

// spec: spec-cli/migrate/waits-for-clean-specs
#[test]
fn the_migration_waits_for_specs_with_nothing_left_to_validate() {
    let files = project();
    let (root, paths) = on_disk(&files);

    let (code, out) = migrate_command(&root, &paths, false, false);

    assert_eq!(code, crate::PENDING, "{out}");
    assert_eq!(std::fs::read(root.join("alondra.toml")).expect("settings"), files.0["alondra.toml"]);
}

// spec: spec-cli/migrate/branch
#[test]
fn a_branch_with_validations_left_is_converted_and_they_stay_pending() {
    let files = project();
    let pending = load(&files).unwrap_or_else(|problems| panic!("the fixture must load: {problems:?}")).report(None).items.len();
    assert!(pending > 0, "the fixture must have validations left");
    let (root, paths) = on_disk(&files);

    let (code, out) = migrate_command(&root, &paths, false, true);

    assert_eq!(code, crate::CLEAN, "{out}");
    assert!(out.contains(&format!("pending_before: {pending}\n")), "{out}");
    let settings = std::fs::read_to_string(root.join("alondra.toml")).expect("settings");
    assert!(settings.contains("engine = \"probata\""), "{settings}");
    assert!(!root.join("specs/ledger/billing/suites/unit.toml").exists());
}

// spec: spec-cli/migrate/suite-targets
#[test]
fn each_marked_test_runs_the_targets_its_suite_ran() {
    for limits in [[("billing", 45), ("shop", 20)], [("billing", 20), ("shop", 45)]] {
        let mut files = project();
        for (component, minutes) in limits {
            let path = format!("specs/{component}/boundary.toml");
            let target = format!("\"//crates/{component}:{component}_test\"]\n");
            let boundary = text(&files, &path).replace(&target, &format!("{target}timeout_minutes = {minutes}\n"));
            files.0.insert(path, boundary.into_bytes());
        }
        let (_, after) = migrated(&files);
        let probata = text(&after, "specs/probata.toml");
        assert!(probata.contains("[runner.bazel]\ntimeout = \"45min\"\n"), "{limits:?}: {probata}");
    }

    let (migration, after) = migrated(&project());

    let probata = text(&after, "specs/probata.toml");
    assert!(probata.contains("  [\"crates/billing/tests/refunds.rs\", \"//crates/billing:billing_test\"],\n"), "{probata}");
    assert!(probata.contains("  [\"crates/shop/tests/cart.rs\", \"//crates/shop:shop_test\"],\n"), "{probata}");
    assert!(!probata.contains("tools/tests/test_suite.py"), "{probata}");
    assert!(probata.contains("[runner.all-tests]\ntimeout = \"240min\"\n"), "{probata}");
    assert!(migration.report.suites.iter().any(|suite| suite["suite"] == "shop/unit" && suite["targets"] == serde_json::json!(["//crates/shop:shop_test"])));
}

// spec: spec-cli/migrate/suite-targets-not-carried
#[test]
fn a_target_pattern_or_a_test_flag_of_a_suite_is_reported() {
    let mut files = project();
    let shop = text(&files, "specs/shop/boundary.toml").replace("\"//crates/shop:shop_test\"]", "\"//crates/shop/...\", \"--test_arg=cart\"]");
    files.0.insert("specs/shop/boundary.toml".to_owned(), shop.into_bytes());

    let (migration, _) = migrated(&files);

    let suite = migration.report.suites.iter().find(|suite| suite["suite"] == "shop/unit").expect("the suite is reported");
    assert_eq!(suite["patterns_not_carried"], serde_json::json!(["//crates/shop/..."]));
    assert_eq!(suite["flags_not_carried"], serde_json::json!(["--test_arg=cart"]));
}

// spec: spec-cli/migrate/installs-extensions
#[test]
fn the_migration_installs_the_extensions_its_methods_use_and_keeps_the_project_s_own() {
    let mut files = project();
    files.0.insert("extensions/all-tests/extension.json".to_owned(), b"{}".to_vec());

    let (migration, after) = migrated(&files);

    assert!(text(&after, "extensions/bazel/probata-bazel").starts_with("#!"));
    assert!(migration.executables.contains("extensions/bazel/probata-bazel"));
    assert_eq!(text(&after, "extensions/all-tests/extension.json"), "{}");
    assert_eq!(migration.report.installed, vec!["extensions/bazel".to_owned()]);
}
