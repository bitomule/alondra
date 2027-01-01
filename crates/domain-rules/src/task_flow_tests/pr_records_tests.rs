use super::*;

// spec: pr-records/round-of-a-closed-pr/round-ends
#[test]
fn the_round_of_a_pull_request_closed_without_merging_ends_and_holds_no_later_delivery() {
    let mut s = approved();
    let first = registers(&mut s, "a", 4, C1);
    ends(&mut s, &first, PrState::Merged);
    let closed = registers(&mut s, "a", 8, HEAD);
    must(&mut s, node("a"), ready());
    assert_eq!(the(&s, "t").validation.current().unwrap().state, RoundState::Validating);

    ends(&mut s, &closed, PrState::Closed);

    let round = the(&s, "t").validation.current().cloned().unwrap();
    assert_eq!(round.state, RoundState::Blocked);
    assert!(round.findings.as_deref().is_some_and(|findings| findings.contains("owner/repo#8")), "{:?}", round.findings);
    must(&mut s, Actor::System, reading(vec![]));
    let presented = exec(&mut s, node("a"), present_checked("result-1", FULL));
    assert!(presented.is_ok(), "{:?}", presented.err());
    assert_aggregate_rules(&s);
}

// spec: pr-records/round-of-a-closed-pr/the-round-on-an-earlier-commit-of-the-last-open-pull-request-ends-too
#[test]
fn the_round_on_an_earlier_commit_of_the_last_open_pull_request_ends_when_it_closes() {
    let mut s = approved();
    let closed = registers(&mut s, "a", 8, HEAD);
    must(&mut s, node("a"), ready());
    s.pull_requests.get_mut(&closed).unwrap().head = C2.into();
    ends(&mut s, &closed, PrState::Closed);
    let round = the(&s, "t").validation.current().cloned().unwrap();
    assert_eq!(round.state, RoundState::Blocked);
    assert!(round.findings.as_deref().is_some_and(|findings| findings.contains("owner/repo#8")), "{:?}", round.findings);
}

// spec: pr-records/round-of-a-closed-pr/validator-hands-back
#[test]
fn a_validator_of_a_closed_pull_request_hands_the_work_to_an_implementer() {
    let mut s = staged_validating();
    let merged = hosted_pr_id("github.com", "owner/repo", 4);
    let mut first = s.pull_requests[&PrId::from("pr")].clone();
    (first.id, first.number, first.state, first.head, first.merged_head) = (merged.clone(), 4, PrState::Merged, C2.into(), Some(C2.into()));
    s.pull_requests.insert(merged.clone(), first);
    s.tasks.get_mut(&TaskId::from("t")).unwrap().later_prs.push(merged);

    ends(&mut s, &"pr".into(), PrState::Closed);

    assert_eq!(the(&s, "t").validation.current().unwrap().state, RoundState::Blocked);
    let owed = handover(&s).expect("a new implementer takes over");
    assert_eq!((owed.to, owed.cause), (ExecutionRole::Implementer, HandoverCause::ValidationBlocked { round: 1 }));
}

// spec: pr-records/round-of-a-closed-pr/validator-hands-back
#[test]
fn a_round_whose_validator_has_not_started_ends_and_brings_an_implementer_instead() {
    let mut s = implementing();
    must(&mut s, node("b"), Command::RegisterPr { task_id: "t".into(), pr_id: "pr".into(), host: "github.com".into(), repository: "owner/repo".into(),
        number: 1, head: C1.into(), base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None });
    must(&mut s, node("b"), Command::ReadyForValidation { pull_request: None, task_id: "t".into(), head: C1.into(), items: round_items(), scope: vec![], unpassed: vec![], own_decisions: None, language: None });
    assert_eq!(the(&s, "t").validation.current().unwrap().state, RoundState::Requested);

    ends(&mut s, &"pr".into(), PrState::Closed);

    assert_eq!(the(&s, "t").validation.current().unwrap().state, RoundState::Blocked);
    assert_eq!(handover(&s).expect("a new implementer takes over").to, ExecutionRole::Implementer);
}

// spec: pr-records/round-of-a-closed-pr/round-ends
#[test]
fn the_round_that_names_a_pull_request_ends_when_it_closes_though_another_stays_open() {
    let mut s = approved();
    registers(&mut s, "a", 8, C2);
    let closed = registers(&mut s, "a", 9, C1);
    let Command::ReadyForValidation { task_id, head, items, scope, unpassed, .. } = ready() else { unreachable!() };
    must(&mut s, node("a"), Command::ReadyForValidation { pull_request: Some("owner/repo#9".into()), task_id, head, items, scope, unpassed, own_decisions: None, language: None });

    ends(&mut s, &closed, PrState::Closed);

    let round = the(&s, "t").validation.current().cloned().unwrap();
    assert_eq!((round.pr, round.state), (Some(closed), RoundState::Blocked));
}

// spec: pr-records/round-of-a-closed-pr/another-round-goes-on
#[test]
fn closing_another_pull_request_leaves_the_round_open() {
    let mut s = approved();
    registers(&mut s, "a", 8, HEAD);
    let other = registers(&mut s, "a", 9, C2);
    must(&mut s, node("a"), ready());
    ends(&mut s, &other, PrState::Closed);
    let round = the(&s, "t").validation.current().cloned().unwrap();
    assert_eq!((round.state, round.head.as_str()), (RoundState::Validating, HEAD));
}
