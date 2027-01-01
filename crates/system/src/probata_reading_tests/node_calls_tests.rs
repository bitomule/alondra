use super::*;

// spec: node-calls/spec-tools/spec-validate-lists-what-is-left
// spec: node-calls/spec-tools/spec-validate-on-a-worktree-with-everything-validated
#[test]
fn what_the_tool_validates_lists_what_is_left_and_writes_nothing() {
    let project = Project::new();
    let before = tree(&project.dir);

    let report = alondra_spec_cli::validate_at(&project.root, None).unwrap();

    assert_eq!((report["status"].as_str(), report["total"].as_u64()), (Some("pending"), Some(1)), "{report}");
    let item = &report["items"][0];
    assert_eq!((item["kind"].as_str(), item["subject"].as_str(), item["state"].as_str()), (Some("run"), Some("complete"), Some("missing")), "the run of every test, in place of each test waiting for it: {report}");
    assert_eq!(tree(&project.dir), before);

    project.run();
    let report = alondra_spec_cli::validate_at(&project.root, None).unwrap();
    assert_eq!((report["status"].as_str(), report["total"].as_u64()), (Some("clean"), Some(0)), "{report}");
    assert_eq!(report["items"], serde_json::json!([]));
}

// spec: node-calls/spec-tools/spec-validate-names-what-it-cannot-read
#[test]
fn what_the_tool_cannot_read_is_named_by_file_and_line() {
    let project = Project::new();
    write(&project.root, "specs/billing/billing.feature", "Feature: Billing\n\n  @unit\n  Scenario: Refund what is left\n    When 10 EUR are refunded\n");

    let report = alondra_spec_cli::validate_at(&project.root, None).unwrap();

    assert_eq!(report["status"], "unreadable", "{report}");
    let problem = &report["problems"][0];
    assert_eq!((problem["path"].as_str(), problem["line"].as_u64()), (Some("specs/billing/billing.feature"), Some(4)), "{report}");
}

// spec: node-calls/spec-tools/spec-validate-carries-the-warnings-of-alondra-s-own-engine
#[test]
fn what_the_tool_validates_in_a_project_of_alondras_engine_carries_the_lint_warnings() {
    let dir = Directory::new();
    std::fs::create_dir_all(&*dir).unwrap();
    git(&dir, &["init", "-q", "-b", "main"]);
    write(&dir, "alondra.toml", "format = 1\n\n[specs]\nenabled = true\n");
    write(&dir, "specs/billing/boundary.toml", "id = \"billing\"\nowns = [\"src/**\"]\n");
    write(&dir, "specs/billing/refunds.feature", "@spec:billing.refunds\nFeature: Refunds return the money\n\n  @id:full @boundary:dependencies\n  Scenario: Full refund\n    Given a paid order of 30 EUR\n    When the order is refunded (src/refunds.rs:12)\n    Then the customer receives 30 EUR (src/refunds.rs:20)\n");
    commit(&dir, "Billing");

    let report = alondra_spec_cli::validate_at(&dir, None).unwrap();

    let warned: Vec<_> = report["lint"].as_array().into_iter().flatten().map(|finding| finding["subject"].as_str()).collect();
    assert_eq!(warned, [Some("src/refunds.rs:12"), Some("src/refunds.rs:20")], "{report}");
}
