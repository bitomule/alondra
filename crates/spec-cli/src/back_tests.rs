use super::{back, marks_back};
use crate::migrate::tests::{Memory, migrated, project, text};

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

#[test]
fn going_back_from_an_unchanged_migration_gives_every_file_its_bytes_again() {
    let before = project();
    let (forward, after) = migrated(&before);

    let gone_back = applied(&after, &back(&before, &forward, &after, "specs", "docs/decisions", "2026-12-17"));

    let differs: Vec<&String> = before.0.keys().chain(gone_back.0.keys()).filter(|path| before.0.get(*path) != gone_back.0.get(*path)).collect();
    assert!(differs.is_empty(), "{differs:?}");
}

#[test]
fn a_rule_written_after_the_migration_goes_back_to_the_old_form() {
    let before = project();
    let (forward, mut after) = migrated(&before);
    let refunds = text(&after, "specs/billing/refunds.feature");
    after.0.insert(
        "specs/billing/refunds.feature".to_owned(),
        format!("{refunds}\n  @id:late @unit\n  Scenario: A late refund\n    Given a paid order\n    When it is refunded late\n    Then the customer is refunded\n").into_bytes(),
    );
    after.0.insert("crates/billing/tests/late.rs".to_owned(), b"// spec: billing/refunds/late [unit]\n#[test]\nfn late() {}\n".to_vec());

    let undone = back(&before, &forward, &after, "specs", "docs/decisions", "2026-12-17");
    let gone_back = applied(&after, &undone);

    let refunds = text(&gone_back, "specs/billing/refunds.feature");
    assert!(refunds.contains("  @id:late\n  Scenario: A late refund\n"), "{refunds}");
    assert!(refunds.contains("  @id:looks-right @judged\n"), "{refunds}");
    assert!(!refunds.contains("@unit"), "{refunds}");
    assert_eq!(text(&gone_back, "crates/billing/tests/late.rs"), "// spec: billing.refunds/late\n#[test]\nfn late() {}\n");
    assert!(refunds.contains("    When the order is refunded again\n"), "{refunds}");
    assert!(!refunds.contains("twice-2"), "{refunds}");
    let original = text(&before, "specs/billing/refunds.feature");
    assert_eq!(refunds, format!("{original}\n  @id:late\n  Scenario: A late refund\n    Given a paid order\n    When it is refunded late\n    Then the customer is refunded\n"));
    assert!(undone.converted.iter().any(|entry| entry["path"] == "specs/billing/refunds.feature" && entry["rules"] == serde_json::json!(["late"])));
}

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

#[test]
fn marks_go_back_to_the_old_form_and_implements_lines_leave() {
    let text = "// implements: billing\n// spec: billing/refunds/twice [unit] billing/refunds/twice-2 [unit]\n# spec: legacy/all-tests/runs-every-test [all-tests]\nlet spec: Spec = x;\n";

    assert_eq!(marks_back(text), "// spec: billing.refunds/twice\n# spec: legacy.all-tests/runs-every-test\nlet spec: Spec = x;\n");
}
