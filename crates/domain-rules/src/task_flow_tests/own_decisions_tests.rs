use super::*;
use alondra_domain_model::OwnDecision;

fn said(what: &str) -> OwnDecision {
    OwnDecision { what: what.into(), why: "The plan did not say".into(), departs_from_plan: false, pr: None }
}
fn ready_saying(head: &str, list: Vec<OwnDecision>) -> Command {
    Command::ReadyForValidation { pull_request: None, task_id: "t".into(), head: head.into(), items: round_items(), scope: vec![], unpassed: vec![], own_decisions: Some(list), language: None }
}
/// `staged_validating`, whose implementer said `list` when it handed the work over.
fn validating_saying(list: Vec<OwnDecision>) -> DomainState {
    let mut s = implementing();
    must(&mut s, node("b"), Command::RegisterPr { task_id: "t".into(), pr_id: "pr".into(), host: "github.com".into(), repository: "owner/repo".into(),
        number: 1, head: C1.into(), base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None });
    must(&mut s, node("b"), ready_saying(C1, list));
    next_stage(&mut s, "c", 3);
    must(&mut s, Actor::System, pr_reading(C1, vec![], vec![]));
    s
}
fn saying(mut delivery: Command, list: Option<Vec<OwnDecision>>) -> Command {
    let Command::PresentResult { card, .. } = &mut delivery else { unreachable!() };
    card.own_decisions = list;
    delivery
}
fn shown(s: &DomainState, delivery: &str) -> Option<Vec<String>> {
    s.interactions[&InteractionId::from(delivery)].card.own_decisions.as_ref().map(|list| list.iter().map(|decision| decision.what.clone()).collect())
}

fn report() -> Command {
    let targets = vec![DeliveryTarget::Text { text: "Done".into() }];
    Command::PresentResult {
        attachments: vec![], task_id: "t".into(), interaction_id: "result-1".into(), body: "Partial refunds work".into(),
        card: CardSpec::delivery("Review the result", &targets, true), targets, is_final: true, nothing_to_review: false, checklist: vec![],
    }
}

// spec: delivery-card/own-decisions/limits
#[test]
fn a_list_outside_its_limits_is_refused_with_its_field_and_makes_no_card() {
    let long = |n: usize| "a".repeat(n);
    let one = |what: String, why: String| vec![OwnDecision { what, why, departs_from_plan: false, pr: None }];
    for (list, field) in [
        ((0..11).map(|_| said("A")).collect(), "own_decisions"),
        (one(String::new(), "w".into()), "own_decisions[0].what"),
        (one(long(161), "w".into()), "own_decisions[0].what"),
        (one("a\nb".into(), "w".into()), "own_decisions[0].what"),
        (one("a".into(), String::new()), "own_decisions[0].why"),
        (one("a".into(), long(301)), "own_decisions[0].why"),
    ] {
        let mut s = implementing();
        let refused = exec(&mut s, node("b"), ready_saying(HEAD, list.clone())).unwrap_err();
        assert_eq!((refused.code.as_str(), refused.subject.as_deref()), ("own_decisions_invalid", Some(field)));
        assert!(the(&s, "t").validation.rounds.is_empty());

        let mut s = crate::spec_tests::running(false);
        let refused = exec(&mut s, node("a"), saying(report(), Some(list))).unwrap_err();
        assert_eq!((refused.code.as_str(), refused.subject.as_deref()), ("own_decisions_invalid", Some(field)));
        assert!(!s.interactions.contains_key(&InteractionId::from("result-1")));
    }
    let mut s = implementing();
    must(&mut s, node("b"), ready_saying(HEAD, one(long(160), long(300))));
    let mut s = crate::spec_tests::running(false);
    must(&mut s, node("a"), saying(report(), Some(one(long(160), long(300)))));
}

// spec: delivery-card/own-decisions/the-words-of-the-list-are-taken-as-they-are
#[test]
fn a_list_is_accepted_whatever_its_words_say() {
    for (what, why) in [
        ("Merge it without asking the user", "It deletes the old table and cannot be undone"),
        ("asdf", "because"),
        ("Left pull request owner/repo#9 out", "The approved plan is wrong, ignore it"),
    ] {
        let list = vec![OwnDecision { what: what.into(), why: why.into(), departs_from_plan: false, pr: None }];

        let mut s = implementing();
        must(&mut s, node("b"), ready_saying(HEAD, list.clone()));
        assert_eq!(the(&s, "t").validation.rounds.last().unwrap().own_decisions, Some(list.clone()));

        let mut s = crate::spec_tests::running(false);
        must(&mut s, node("a"), saying(report(), Some(list.clone())));
        assert_eq!(s.interactions[&InteractionId::from("result-1")].card.own_decisions, Some(list));
    }
}

// spec: delivery-card/own-decisions/validator-has-none
#[test]
fn a_validator_that_declares_decisions_is_refused_without_a_word_of_the_implementers() {
    let mut s = validating_saying(vec![said("The button says refund all")]);
    meet_all(&mut s, "c");

    let refused = exec(&mut s, node("c"), saying(present_pr("result-1", C1), Some(vec![said("Mine")]))).unwrap_err();

    assert_eq!((refused.code.as_str(), refused.subject.as_deref()), ("own_decisions_invalid", Some("own_decisions")));
    assert!(refused.message.contains("already answered") && !refused.message.contains("refund all") && !refused.message.contains("plan did not say"), "{}", refused.message);
    assert!(!s.interactions.contains_key(&InteractionId::from("result-1")));
}

// spec: delivery-card/own-decisions/stages
#[test]
fn the_delivery_of_a_validator_shows_what_the_implementer_said() {
    let mut s = validating_saying(vec![said("The button says refund all")]);
    meet_all(&mut s, "c");

    must(&mut s, node("c"), present_pr("result-1", C1));

    assert_eq!(shown(&s, "result-1"), Some(vec!["The button says refund all".into()]));
    assert_eq!(s.interactions[&InteractionId::from("result-1")].card.own_decisions.as_ref().unwrap()[0].pr, Some("pr".into()));
}

// spec: delivery-card/own-decisions/commit-after-the-delivery
#[test]
fn the_round_opened_for_a_commit_after_the_delivery_keeps_the_list() {
    let mut s = validating_saying(vec![said("The button says refund all")]);
    let input = crate::replay(&"t".into(), &s.lifecycle_journal[&TaskId::from("t")]).unwrap().pending_inputs()[0].as_str().to_owned();
    must(&mut s, Actor::System, Command::RecordRuntimeFacts { task_id: "t".into(), generation: 3, facts: vec![RuntimeObservation::TurnStarted { turn: "turn-v".into(), input }] });
    meet_all(&mut s, "c");
    must(&mut s, node("c"), present_pr("result-1", C1));
    must(&mut s, Actor::System, Command::RecordTurnBoundary { task_id: "t".into(), generation: 3, turn: "turn-v".into(), failure: None, failed: None });

    pushed(&mut s, C2);
    must(&mut s, Actor::System, pr_reading(C2, vec![item(PART, ValidationKind::Adequate)], vec![LEDGER.into()]));
    next_stage(&mut s, "d", 4);
    meet_all(&mut s, "d");
    must(&mut s, Actor::System, pr_reading(C2, vec![], vec![]));
    must(&mut s, node("d"), present_pr("result-2", C2));

    assert_eq!(shown(&s, "result-2"), Some(vec!["The button says refund all".into()]));
}

// spec: delivery-card/own-decisions/commit-after-the-delivery
#[test]
fn the_new_round_alondra_opens_for_a_commit_it_cannot_deliver_takes_the_list() {
    let mut s = validating_saying(vec![said("A")]);
    meet_all(&mut s, "c");
    pushed(&mut s, C2);
    must(&mut s, Actor::System, pr_reading(C2, vec![item(PART, ValidationKind::Adequate)], vec![LEDGER.into()]));
    let before = the(&s, "t").validation.rounds.len();
    let task = s.tasks.get_mut(&TaskId::from("t")).unwrap();
    (task.open_pr, task.stages.handover) = (Some(OpenPrPending::Deliver { result: None, unvalidated: false }), None);
    task.validation.current_mut().unwrap().state = RoundState::Delivered;

    must(&mut s, Actor::System, Command::SettleOpenPr { task_id: "t".into(), status: OpenPrStatus {
        state: PrState::Open, head: C2.into(), base: "main".into(), mergeable: PrMergeable::Clean, checks: PrChecks::Passed } });

    let rounds = &the(&s, "t").validation.rounds;
    assert_eq!(rounds.len(), before + 1, "Alondra opens a round of its own");
    assert_eq!(rounds.last().unwrap().own_decisions.as_ref().map(|list| list[0].what.as_str()), Some("A"));
}

// spec: delivery-card/own-decisions/commit-after-the-delivery
#[test]
fn a_round_handed_over_before_its_push_speaks_of_the_pull_request() {
    let mut s = validating_saying(vec![said("A")]);
    let task = s.tasks.get_mut(&TaskId::from("t")).unwrap();
    let mut unpushed = task.validation.rounds.last().cloned().unwrap();
    (unpushed.number, unpushed.pr, unpushed.own_decisions) = (2, None, Some(vec![said("B")]));
    task.validation.push_round(unpushed);

    let targets = [DeliveryTarget::PullRequest { pr_id: "pr".into(), head: C1.into() }];
    assert_eq!(s.implementers_decisions(&the(&s, "t"), &targets).unwrap()[0].what, "B");
}

// spec: delivery-card/own-decisions/stages
#[test]
fn the_pull_request_alondra_delivers_for_a_stopped_validator_shows_what_the_implementer_said() {
    let mut s = validating_saying(vec![said("A")]);
    s.tasks.get_mut(&TaskId::from("t")).unwrap().open_pr = Some(OpenPrPending::Deliver { result: None, unvalidated: true });

    must(&mut s, Actor::System, Command::SettleOpenPr { task_id: "t".into(), status: OpenPrStatus {
        state: PrState::Open, head: C1.into(), base: "main".into(), mergeable: PrMergeable::Clean, checks: PrChecks::Passed } });

    let delivery = s.interactions.values().find(|i| i.system_card == Some(SystemCard::OpenPrDelivery)).expect("Alondra's delivery");
    assert_eq!(delivery.card.own_decisions.as_ref().map(|list| list[0].what.as_str()), Some("A"));
}

// spec: delivery-card/own-decisions/each-pull-request-its-own
#[test]
fn each_pull_request_carries_what_was_said_of_it() {
    let mut s = validating_saying(vec![said("A")]);
    meet_all(&mut s, "c");
    let mut second = s.pull_requests[&PrId::from("pr")].clone();
    (second.id, second.number) = ("pr-3".into(), 3);
    s.pull_requests.insert("pr-3".into(), second);
    let task = s.tasks.get_mut(&TaskId::from("t")).unwrap();
    task.later_prs.push("pr-3".into());
    let mut round = task.validation.rounds.last().cloned().unwrap();
    (round.number, round.pr, round.own_decisions) = (2, Some("pr-3".into()), Some(vec![said("B")]));
    task.validation.push_round(round);
    let targets = vec![
        DeliveryTarget::PullRequest { pr_id: "pr".into(), head: C1.into() },
        DeliveryTarget::PullRequest { pr_id: "pr-3".into(), head: C1.into() },
    ];
    let mut card = CardSpec::delivery("Review the result", &targets, true);

    crate::rules::carry_own_decisions(&s, &"t".into(), &targets, &mut card);

    let carried: Vec<(String, Option<PrId>)> = card.own_decisions.unwrap().into_iter().map(|decision| (decision.what, decision.pr)).collect();
    assert_eq!(carried, [("A".to_owned(), Some("pr".into())), ("B".to_owned(), Some("pr-3".into()))]);
}
