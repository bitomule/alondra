use super::*;

// spec: spec-proposals/specs-from-the-worktree/read-from-the-worktree
#[tokio::test]
async fn a_text_named_by_its_source_is_read_from_the_worktree_by_both_tools() {
    let (fixture, root) = working(json!({})).await;
    call(&fixture, proposing(vec![sourced(SPEC, DRAFT)])).unwrap();
    assert_eq!(drafted(&fixture, SPEC), Some(CHANGED.into()));
    assert!(!root.join(SPEC).exists(), "nothing is written when proposing");

    approve(&fixture);
    let written = task(&fixture).specs.due().iter().map(|(path, text)| (path.clone(), specs::fingerprint(text.as_ref()))).collect();
    execute(&fixture, Actor::System, Command::RecordSpecsWritten { task_id: TASK.into(), written });
    execute(&fixture, Actor::Agent { agent_id: "agent-a".into() }, Command::RequestSpecChange { task_id: TASK.into(), reason: "Refunds give back 30 EUR".into() });
    let again = CHANGED.replace("20 EUR", "30 EUR");
    write(&root, DRAFT, again.as_bytes());
    call(&fixture, amending(vec![sourced(SPEC, DRAFT)])).unwrap();
    let asked = task(&fixture).specs.amendments.into_iter().next().unwrap();
    assert_eq!(asked.files[SPEC], Some(again.as_str().into()), "{asked:?}");
    assert!(!root.join(SPEC).exists());
}

// spec: spec-proposals/specs-from-the-worktree/same-path
#[tokio::test]
async fn the_source_may_be_the_spec_file_itself() {
    let (fixture, root) = working(json!({})).await;
    write(&root, SPEC, CHANGED.as_bytes());
    call(&fixture, proposing(vec![sourced(SPEC, SPEC)])).unwrap();
    assert_eq!(drafted(&fixture, SPEC), Some(CHANGED.into()));
    let check = task(&fixture).specs.draft.unwrap().check;
    assert_eq!(check.before[SPEC], Some(COMMITTED.into()));
}

// spec: spec-proposals/specs-from-the-worktree/kept-when-proposed
#[tokio::test]
async fn what_the_user_approves_is_the_text_read_when_it_was_proposed() {
    for deleted in [false, true] {
        let (fixture, root) = working(json!({})).await;
        call(&fixture, proposing(vec![sourced(SPEC, DRAFT)])).unwrap();
        if deleted {
            std::fs::remove_file(root.join(DRAFT)).unwrap();
        } else {
            write(&root, DRAFT, b"Feature: Another\n");
        }
        approve(&fixture);
        let specs = task(&fixture).specs;
        assert_eq!(specs.approved.as_ref().unwrap().files[SPEC], Some(CHANGED.into()), "deleted: {deleted}");
        assert_eq!(specs.due().into_iter().find(|(path, _)| path == SPEC).unwrap().1, Some(CHANGED.into()), "what Alondra writes");
    }
}

// spec: spec-proposals/specs-from-the-worktree/mixed-call
#[tokio::test]
async fn one_call_mixes_sources_texts_removals_and_mockups() {
    let (fixture, root) = working(json!({})).await;
    write(&root, "shots/sheet.png", &png());
    let text = "Feature: Invoices\n\n  @unit\n  Scenario: Both\n    Then both are added\n";
    call(&fixture, proposing(vec![
        sourced(SPEC, DRAFT),
        SpecFile::of("specs/billing/invoices.feature".into(), Some(text.into())),
        SpecFile::of("specs/billing/old.feature".into(), None),
        sourced("specs/billing/sheet.png", "shots/sheet.png"),
    ])).unwrap();
    assert_eq!(drafted(&fixture, SPEC), Some(CHANGED.into()));
    assert_eq!(drafted(&fixture, "specs/billing/invoices.feature"), Some(text.into()));
    assert_eq!(drafted(&fixture, "specs/billing/old.feature"), None);
    assert!(matches!(drafted(&fixture, "specs/billing/sheet.png"), Some(SpecContent::Mockup(_))));
}

// spec: spec-proposals/specs-from-the-worktree/a-diagram-named-by-its-source-is-read-as-text
#[tokio::test]
async fn a_diagram_named_by_its_source_is_read_as_text() {
    let (fixture, root) = working(json!({})).await;
    let diagram = "flowchart LR\n  order --> refund\n";
    write(&root, "draft/refund-flow.mmd", diagram.as_bytes());
    call(&fixture, proposing(vec![sourced(SPEC, DRAFT), sourced("specs/billing/refund-flow.mmd", "draft/refund-flow.mmd")])).unwrap();
    assert_eq!(drafted(&fixture, "specs/billing/refund-flow.mmd"), Some(SpecContent::Text(diagram.into())));
}
