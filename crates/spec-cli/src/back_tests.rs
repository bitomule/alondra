use super::{back, marks_back};
use crate::migrate::tests::{Memory, migrated, project, text, with_a_decision_named_like_a_rule};

fn applied(now: &Memory, back: &super::Back) -> Memory {
    let mut files = now.0.clone();
    for path in &back.removes {
        files.remove(path);
    }
    for (path, bytes) in &back.writes {
        files.insert(path.clone(), bytes.clone());
    }
    Memory(files)
}

// spec: spec-cli/migrate-back/unchanged-bytes-back
#[test]
fn going_back_from_an_unchanged_migration_gives_every_file_its_bytes_again() {
    let before = project();
    let (forward, after) = migrated(&before);

    let gone_back = applied(&after, &back(&before, &forward, &after, "specs", "docs/decisions", "2026-12-17"));

    let differs: Vec<&String> = before.0.keys().chain(gone_back.0.keys()).filter(|path| before.0.get(*path) != gone_back.0.get(*path)).collect();
    assert!(differs.is_empty(), "{differs:?}");
}

// spec: spec-cli/migrate-back/later-rule-old-form
#[test]
fn a_rule_written_after_the_migration_goes_back_to_the_old_form() {
    let before = project();
    let (forward, mut after) = migrated(&before);
    let refunds = text(&after, "specs/billing/refunds.feature");
    after.0.insert(
        "specs/billing/refunds.feature".to_owned(),
        format!("{refunds}\n  @id:late @bazel\n  Scenario: A late refund\n    Given a paid order\n    When it is refunded late\n    Then the customer is refunded\n").into_bytes(),
    );
    after.0.insert("crates/billing/tests/late.rs".to_owned(), b"// spec: billing/refunds/late\n#[test]\nfn late() {}\n".to_vec());

    let undone = back(&before, &forward, &after, "specs", "docs/decisions", "2026-12-17");
    let gone_back = applied(&after, &undone);

    let refunds = text(&gone_back, "specs/billing/refunds.feature");
    assert!(refunds.contains("  @id:late\n  Scenario: A late refund\n"), "{refunds}");
    assert!(refunds.contains("  @id:looks-right @judged\n"), "{refunds}");
    assert!(!refunds.contains("@bazel"), "{refunds}");
    assert_eq!(text(&gone_back, "crates/billing/tests/late.rs"), "// spec: billing.refunds/late\n#[test]\nfn late() {}\n");
    assert!(refunds.contains("    When the order is refunded again\n"), "{refunds}");
    assert!(!refunds.contains("twice-2"), "{refunds}");
    let original = text(&before, "specs/billing/refunds.feature");
    assert_eq!(refunds, format!("{original}\n  @id:late\n  Scenario: A late refund\n    Given a paid order\n    When it is refunded late\n    Then the customer is refunded\n"));
    assert!(undone.converted.iter().any(|entry| entry["path"] == "specs/billing/refunds.feature" && entry["rules"] == serde_json::json!(["late"])));
}

// spec: spec-cli/migrate-back/later-judged-rule-old-form
#[test]
fn a_judged_rule_written_after_the_migration_goes_back_to_the_old_form() {
    let before = project();
    let (forward, mut after) = migrated(&before);
    let path = "specs/billing/refunds.feature";
    let refunds = text(&after, path);
    after.0.insert(path.to_owned(), format!("{refunds}\n  @id:neat @agent\n  Scenario: The list of refunds is neat\n    Criteria: every amount is aligned\n    Given two refunds\n    When they are listed\n    Then the list reads well\n").into_bytes());

    let undone = back(&before, &forward, &after, "specs", "docs/decisions", "2026-12-17");

    let refunds = text(&applied(&after, &undone), path);
    assert!(refunds.ends_with("\n  @id:neat @judged\n  Scenario: The list of refunds is neat\n    Given two refunds\n    When they are listed\n    Then the list reads well\n"), "{refunds}");
    assert!(!refunds.contains("@agent") && !refunds.contains("Criteria:"), "{refunds}");
    assert!(undone.converted.iter().any(|entry| entry["path"] == path && entry["rules"] == serde_json::json!(["neat"])), "{:?}", undone.converted);
}

// spec: spec-cli/migrate-back/later-decision-back
#[test]
fn a_decision_written_after_the_migration_goes_back_among_the_decisions() {
    let before = project();
    let (forward, mut after) = migrated(&before);
    after.0.insert("specs/shop/adr/pay-once.md".to_owned(), b"+++\ntitle = \"A cart is paid once\"\ncomponent = \"shop\"\n+++\n\n## Context\n\nTwo clicks.\n".to_vec());

    let gone_back = applied(&after, &back(&before, &forward, &after, "specs", "docs/decisions", "2026-12-17"));

    assert!(!gone_back.0.contains_key("specs/shop/adr/pay-once.md"));
    assert_eq!(
        text(&gone_back, "docs/decisions/pay-once.md"),
        "+++\nid = \"pay-once\"\ntitle = \"A cart is paid once\"\nstatus = \"accepted\"\ndate = \"2026-12-17\"\nsupersedes = []\nsuperseded_by = \"\"\n+++\n\n## Context\n\nTwo clicks.\n"
    );
}

// spec: spec-cli/migrate-back/marks-back
#[test]
fn marks_go_back_to_the_old_form_and_implements_lines_leave() {
    let text = "// implements: billing\n// spec: billing/refunds/twice\n// spec: billing/refunds/twice-2\n# spec: legacy/all-tests/runs-every-test\nlet spec: Spec = x;\n";

    assert_eq!(marks_back(text), "// spec: billing.refunds/twice\n# spec: legacy.all-tests/runs-every-test\nlet spec: Spec = x;\n");
}

// spec: spec-cli/migrate-back/renamed-decision-back
#[test]
fn a_renamed_decision_goes_back_with_its_name_and_its_later_text() {
    let before = with_a_decision_named_like_a_rule();
    let (forward, mut after) = migrated(&before);
    let cart = text(&after, "specs/shop/cart.feature");
    after.0.insert("specs/shop/cart.feature".to_owned(), format!("{cart}\n  @id:empty @unit\n  Scenario: An empty cart\n    Given an empty cart\n    When it is paid\n    Then nothing is charged\n").into_bytes());
    let adr = text(&after, "specs/shop/adr/cart-decision.md");
    after.0.insert("specs/shop/adr/cart-decision.md".to_owned(), format!("{adr}\nIt was asked twice.\n").into_bytes());

    let gone_back = applied(&after, &back(&before, &forward, &after, "specs", "docs/decisions", "2026-12-17"));

    assert!(text(&gone_back, "specs/shop/cart.feature").starts_with("@spec:shop.cart\n@decision:cart\n"));
    let decision = text(&gone_back, "docs/decisions/cart.md");
    let original = text(&before, "docs/decisions/cart.md");
    let header = &original[..original.find("\n+++\n").expect("a header") + 5];
    assert!(header.contains("date = \"2026-11-01\""), "{header}");
    assert!(decision.starts_with(header), "{decision}");
    assert!(decision.ends_with("A test.\n\nIt was asked twice.\n"), "{decision}");
    assert!(!gone_back.0.contains_key("specs/shop/adr/cart-decision.md"));
    assert!(!gone_back.0.contains_key("docs/decisions/cart-decision.md"));
}
