use super::*;

// spec: delivered-prs/other-repository-prs/blocked-train-is-delivered [unit]
#[test]
fn the_pull_request_another_task_cannot_take_is_delivered_by_the_task_that_owns_it() {
    let mut s = train();
    assert_eq!(register_for_t2(&mut s).unwrap_err().code, "pr_owned_by_other_task");
    must(&mut s, Actor::System, train_reading(APP_HEAD, None, true, vec![]));
    must(&mut s, Actor::System, train_reading(LIB_HEAD, Some("owner/lib"), false, vec![]));

    present_train(&mut s).unwrap_or_else(|refused| panic!("refused with {}: {}", refused.code, refused.message));

    assert_eq!(the(&s, "t").final_presentation, Some("train".into()));
    let mut cards = pr_cards(&s);
    cards.sort();
    let mut expected = vec![app_pr(), lib_pr()];
    expected.sort();
    assert_eq!(cards, expected, "one card for each pull request");
}

// spec: delivered-prs/own-stack/whole-stack [unit]
#[test]
fn a_task_in_stages_delivers_the_whole_stack_with_one_card_for_each() {
    let mut s = own_stack();
    must(&mut s, Actor::System, stacked_reading(LIB_HEAD, "parser", vec![]));
    present_stacked(&mut s, &[(5, APP_HEAD), (6, LIB_HEAD)], first_point()).unwrap_or_else(|refused| panic!("refused with {}: {}", refused.code, refused.message));
    let mut cards = pr_cards(&s);
    cards.sort();
    assert_eq!(cards, [app_pr(), hosted_pr_id("github.com", "owner/app", 6)]);
}

// spec: delivered-prs/own-stack/registered-on-its-own-branch [unit]
#[test]
fn a_pull_request_on_the_branch_of_another_one_of_the_task_is_registered() {
    let mut s = own_stack();
    register_stacked(&mut s, 7, HEAD, "formatter", "printer").unwrap_or_else(|refused| panic!("refused with {}: {}", refused.code, refused.message));
    assert_eq!(s.pull_requests[&hosted_pr_id("github.com", "owner/app", 7)].task_id, TaskId::from("t"));
}

// spec: delivered-prs/own-stack/another-branch-is-refused [unit]
#[test]
fn a_pull_request_on_any_other_branch_is_still_refused() {
    let mut s = own_stack();
    must(&mut s, Actor::System, Command::RegisterAgent { agent_id: "c".into(), name: "c".into(), at: 0 });
    task(&mut s, "t2", Some("c"));
    must(&mut s, node("c"), Command::RegisterPr {
        task_id: "t2".into(), pr_id: hosted_pr_id("github.com", "owner/app", 9), host: "github.com".into(), repository: "owner/app".into(),
        number: 9, head: BASE.into(), base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: Some("theirs".into()), worktree: None
    });
    for branch in ["unknown", "theirs"] {
        assert_eq!(register_stacked(&mut s, 7, HEAD, "formatter", branch).unwrap_err().code, "pr_base_unexpected", "{branch}");
    }
    s.pull_requests.get_mut(&hosted_pr_id("github.com", "owner/app", 6)).unwrap().state = PrState::Closed;
    assert_eq!(register_stacked(&mut s, 7, HEAD, "formatter", "printer").unwrap_err().code, "pr_base_unexpected", "closed without merging");
}

// spec: delivered-prs/own-stack/only-the-lowest [unit]
#[test]
fn a_task_in_stages_delivers_only_the_lowest_with_the_one_above_not_even_read() {
    let mut s = own_stack();
    present_stacked(&mut s, &[(5, APP_HEAD)], vec![]).unwrap_or_else(|refused| panic!("refused with {}: {}", refused.code, refused.message));
    let InteractionPayload::Delivery { targets, .. } = &s.interactions[&"stack".into()].payload else { panic!("a delivery") };
    assert_eq!(*targets, [DeliveryTarget::PullRequest { pr_id: app_pr(), head: APP_HEAD.into() }], "and the points of the plan left to the one above stay pending");
    assert_eq!(ReadIndex::build(&s).cards().len(), 1, "one card, for owner/app#5");
    let mut s = own_stack();
    assert_eq!(present_stacked(&mut s, &[(5, "")], first_point()).unwrap_err().code, "validation_unread", "asked for all, the one above has to be read");
}

// spec: delivered-prs/other-repository-prs/refusal-names-the-owner [unit]
#[test]
fn registering_a_pull_request_a_live_task_owns_names_that_task() {
    let mut s = train();
    s.tasks.get_mut(&TaskId::from("t")).unwrap().title = "Replace the spec engine".into();

    let refused = register_for_t2(&mut s).unwrap_err();

    assert_eq!(refused.code, "pr_owned_by_other_task");
    assert!(refused.message.contains("«Replace the spec engine»") && refused.message.contains("delivers it"), "{}", refused.message);
    assert_eq!(s.pull_requests[&lib_pr()].task_id, TaskId::from("t"));
}

// spec: delivered-prs/other-repository-prs/worktree-named-at-registration [unit]
// spec: delivered-prs/other-repository-prs/worktree-named-at-registration-2 [unit]
#[test]
fn registering_a_pull_request_with_the_worktree_the_node_made_records_it_as_the_tasks() {
    let mut s = train();
    assert!(!the(&s, "t").worktrees.contains_key(LIB_WORKTREE));

    register_lib_with_worktree(&mut s, LIB_WORKTREE).unwrap_or_else(|refused| panic!("refused with {}: {}", refused.code, refused.message));

    assert_eq!(s.pull_requests[&lib_pr()].task_id, TaskId::from("t"));
    let recorded = &the(&s, "t").worktrees[LIB_WORKTREE];
    assert_eq!((recorded.origin, recorded.branch.as_deref(), recorded.end), (WorktreeOrigin::Entered, Some("parse-config"), None));
    assert!(the(&s, "t").open_worktrees().any(|(path, _)| path == LIB_WORKTREE), "the delivery reads the task's open worktrees");

    must(&mut s, Actor::System, train_reading(APP_HEAD, None, true, vec![]));
    must(&mut s, Actor::System, train_reading(LIB_HEAD, Some("owner/lib"), false, vec![]));
    present_train(&mut s).unwrap_or_else(|refused| panic!("refused with {}: {}", refused.code, refused.message));
    assert_eq!(pr_cards(&s).iter().filter(|pr| **pr == lib_pr()).count(), 1, "one card for owner/lib#2");
}

// spec: delivered-prs/other-repository-prs/closed-pull-request-worktree-not-read [unit]
#[test]
fn a_worktree_of_another_repository_whose_pull_request_closed_stays_the_tasks_and_the_delivery_goes_on_without_it() {
    let mut s = train();
    register_lib_with_worktree(&mut s, LIB_WORKTREE).unwrap_or_else(|refused| panic!("refused with {}: {}", refused.code, refused.message));
    must(&mut s, Actor::System, Command::ObservePrState { pr_id: lib_pr(), head: LIB_HEAD.into(), base: "main".into(), state: PrState::Closed, merged_head: None });
    must(&mut s, Actor::System, train_reading(APP_HEAD, None, true, vec![]));

    let targets = vec![DeliveryTarget::PullRequest { pr_id: app_pr(), head: APP_HEAD.into() }];
    exec(&mut s, node("b"), Command::PresentResult {
        attachments: vec![], task_id: "t".into(), interaction_id: "app-only".into(), body: "The caller".into(),
        card: CardSpec::delivery("Review the result", &targets, true), targets, is_final: true, nothing_to_review: false,
        checklist: vec![ChecklistMark { item: "1".into(), evidence: vec![Evidence { kind: EvidenceKind::Scenario, value: "billing.partial/part".into(), detail: None }] }],
    }).unwrap_or_else(|refused| panic!("refused with {}: {}", refused.code, refused.message));

    assert_eq!(the(&s, "t").final_presentation, Some("app-only".into()));
    assert!(the(&s, "t").open_worktrees().any(|(path, _)| path == LIB_WORKTREE), "it stays the task's until the task closes");
}

// spec: delivered-prs/other-repository-prs/named-worktree-refused [unit]
#[test]
fn a_named_worktree_another_task_holds_is_refused_and_nothing_changes() {
    let mut s = train();
    s.tasks.get_mut(&TaskId::from("t2")).unwrap().worktrees.insert(LIB_WORKTREE.into(), TaskWorktree {
        origin: WorktreeOrigin::Entered, branch: None, discard: false, end: None });
    let before = s.clone();

    let refused = register_lib_with_worktree(&mut s, LIB_WORKTREE).unwrap_err();

    assert_eq!(refused.code, "pr_worktree_refused");
    assert!(refused.message.contains("task t2 holds it"), "{}", refused.message);
    assert_eq!(s, before, "neither the pull request nor any worktree changed");
    assert_eq!(register_lib_with_worktree(&mut s, "worktrees/lib/t").unwrap_err().code, "pr_worktree_refused", "a relative path is refused too");
}

// spec: delivered-prs/other-repository-prs/other-repository-with-specs-passes [unit]
#[test]
fn a_pull_request_of_another_repository_whose_suites_passed_is_delivered() {
    let mut s = train();
    must(&mut s, Actor::System, train_reading(APP_HEAD, None, true, vec![]));
    must(&mut s, Actor::System, train_reading(LIB_HEAD, Some("owner/lib"), true, vec![]));

    present_train(&mut s).unwrap_or_else(|refused| panic!("refused with {}: {}", refused.code, refused.message));

    assert_eq!(the(&s, "t").final_presentation, Some("train".into()));
}

// spec: delivered-prs/other-repository-prs/other-repository-with-specs-not-passed [unit]
#[test]
fn a_pull_request_of_another_repository_whose_suites_did_not_pass_is_refused() {
    let mut s = train();
    must(&mut s, Actor::System, train_reading(APP_HEAD, None, true, vec![]));
    must(&mut s, Actor::System, train_reading(LIB_HEAD, Some("owner/lib"), true, vec![item("lib/unit", ValidationKind::Suite)]));

    let refused = present_train(&mut s).unwrap_err();

    assert_eq!(refused.code, "suites_not_passed");
    assert!(refused.message.contains("owner/lib#2") && refused.message.contains("lib/unit"), "{}", refused.message);
    assert_eq!(the(&s, "t").final_presentation, None);
    assert!(pr_cards(&s).is_empty(), "no card is created");
}

// spec: delivered-prs/other-repository-prs/other-repository-with-specs-judgment-owed [unit]
#[test]
fn a_pull_request_of_another_repository_with_a_judgment_not_recorded_is_refused() {
    let mut s = train();
    must(&mut s, Actor::System, train_reading(APP_HEAD, None, true, vec![]));
    must(&mut s, Actor::System, train_reading(LIB_HEAD, Some("owner/lib"), true, vec![item("lib/looks-right", ValidationKind::Judged)]));

    let refused = present_train(&mut s).unwrap_err();

    assert_eq!(refused.code, "validation_pending");
    assert!(refused.message.contains("owner/lib#2") && refused.message.contains("lib/looks-right"), "{}", refused.message);
    assert_eq!(the(&s, "t").final_presentation, None);
    assert!(pr_cards(&s).is_empty(), "no card is created");
}

// spec: delivered-prs/other-repository-prs/own-repository-unchanged [unit]
#[test]
fn the_pull_request_of_the_tasks_own_repository_still_needs_its_suites() {
    let mut s = train();
    must(&mut s, Actor::System, train_reading(APP_HEAD, None, true, vec![item("app/unit", ValidationKind::Suite)]));
    must(&mut s, Actor::System, train_reading(LIB_HEAD, Some("owner/lib"), false, vec![]));

    let refused = present_train(&mut s).unwrap_err();

    assert_eq!(refused.code, "suites_not_passed");
    assert!(refused.message.contains("owner/app#5") && refused.message.contains("app/unit"), "{}", refused.message);
}
