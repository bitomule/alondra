use super::*;

// spec: branch-update/delivered-pr/conflict-merging-would-not-resolve-is-the-nodes [unit]
// spec: branch-update/presented-pr/conflict-merging-would-not-resolve-refused [unit]
#[tokio::test]
async fn http_a_conflict_that_merging_would_not_resolve_refuses_the_presentation() {
    for (place, code) in [("release", "pr_conflicts"), (STACKED, "pr_conflicts"), ("main", "validation_required")] {
        let mut fixture = Fixture::start().await;
        let base = fixture.placed(place).await;
        let git = fixture.conflicts_in_derived_files(base);

        let (status, answer) = fixture.present_as_mcp(json!({"kind":"pull_request", "pr_id":"pr-1"})).await;

        assert_eq!((status, answer["code"].as_str()), (StatusCode::CONFLICT, Some(code)), "{place}: {answer}");
        assert!(fixture.left_as_pushed(&git), "{place}");
        fixture.finish().await;
    }
}

// spec: branch-update/delivered-pr/conflict-merging-would-not-resolve-is-the-nodes [unit]
#[tokio::test]
async fn a_conflict_that_merging_would_not_resolve_takes_the_delivery_back_to_its_node() {
    for (place, handed_back) in [("release", 1), (STACKED, 1), ("main", 0)] {
        let mut fixture = Fixture::start().await;
        let base = fixture.placed(place).await;
        fixture.github_says(base, "MERGEABLE", "CLEAN");
        fixture.producer(false, present_pr(json!({"kind":"pull_request", "pr_id":"pr-1", "head":REGISTERED}))).await;
        let git = fixture.conflicts_in_derived_files(base);

        let state = fixture.work.domain.state();
        fixture.work.details.refresh(&state, &*fixture.pr_view).await;
        fixture.work.hand_back_what_merging_leaves().await;

        assert_eq!(fixture.conflicts_handed_back("pr-delivery"), handed_back, "{place}");
        assert!(fixture.left_as_pushed(&git), "{place}");
        fixture.finish().await;
    }
}

// spec: branch-update/delivered-pr/derived-conflict-can-be-accepted [unit]
#[tokio::test]
async fn a_delivery_that_goes_back_for_its_conflict_takes_back_no_other_whose_conflict_merging_resolves() {
    let mut fixture = Fixture::start().await;
    fixture.targeting("main").await;
    fixture.github_says("main", "MERGEABLE", "CLEAN");
    fixture.producer(false, present_pr(json!({"kind":"pull_request", "pr_id":"pr-1", "head":REGISTERED}))).await;
    fixture.other_task_delivers().await;
    let code = || Planned::NotDerived { conflicted: vec!["src/lib.rs".into()] };
    fixture.conflicts("main", vec![code(), code(), only_derived()]);
    fixture.work.details.refresh(&fixture.work.domain.state(), &*fixture.pr_view).await;

    let gate = crate::push_gate::check(&fixture.work.domain.read(), Some(&fixture.work), Some("pr-delivery"), std::time::Duration::ZERO).await;

    assert_eq!(gate, crate::push_gate::Gate::Drop("pr_conflicts"));
    assert_eq!((fixture.conflicts_handed_back("pr-delivery"), fixture.conflicts_handed_back("other-delivery")), (1, 0));
    fixture.finish().await;
}
