use super::*;

// spec: merged-delivery/merged-delivery/new-pr-after-merge-goes-back-to-work [unit]
#[test]
fn a_pull_request_registered_after_the_delivery_merged_takes_the_task_back_to_work() {
    let mut s = merged_delivery();
    register_second(&mut s);
    let t = the(&s, "t");
    assert_eq!((t.state, t.final_presentation), (TaskState::Running, None));
    let said = handed_back(&s);
    assert!(matches!(said.as_slice(), [Some(text)] if text.contains("Pull request example/repo#8 was registered after example/repo#7 was merged")), "{said:?}");
    assert_eq!(shown_deliveries(&s), Vec::<InteractionId>::new());
}

// spec: merged-delivery/merged-delivery/new-pr-after-merge-wakes [unit]
#[test]
fn a_node_that_stops_without_presenting_the_pull_request_it_registered_after_the_merge_is_woken() {
    let mut s = merged_delivery();
    register_second(&mut s);
    end_empty(&mut s, 1);
    assert!(wake_text(&s).contains(UNPRESENTED_SECOND), "{}", wake_text(&s));
    assert!(!s.interactions.values().any(is_stall_case), "no stall case is opened");
}

// spec: merged-delivery/merged-delivery/new-pr-after-merge-presented [unit]
#[test]
fn the_pull_request_registered_after_the_merge_once_presented_reaches_the_user() {
    let mut s = merged_delivery();
    register_second(&mut s);
    present_second(&mut s);
    assert_eq!(the(&s, "t").state, TaskState::ForYourReview);
    assert_eq!(shown_deliveries(&s), vec![InteractionId::from("second")]);
    let InteractionPayload::Delivery { targets, .. } = &s.interactions[&InteractionId::from("second")].payload else { panic!("a delivery") };
    assert_eq!(targets, &vec![DeliveryTarget::PullRequest { pr_id: SECOND_PR.into(), head: SECOND_HEAD.into() }]);
}

// spec: merged-delivery/merged-delivery/real-case-own-round-after-merge [unit]
#[test]
fn a_node_that_registered_a_pull_request_after_the_merge_and_left_its_own_round_open_is_told_to_finish_it() {
    let mut s = own_round_delivered(true);
    must(&mut s, Actor::System, Command::ObservePrState {
        pr_id: PR.into(), head: HEAD.into(), base: "main".into(), state: PrState::Merged, merged_head: Some(HEAD.into()),
    });
    register_second(&mut s);
    must(&mut s, Actor::System, legacy_reading(SECOND_HEAD, vec![item(LEGACY, ValidationKind::Adequate)]));
    must(&mut s, node("a"), own_round(SECOND_HEAD));
    assert_eq!(the(&s, "t").validation.open_round().map(|round| round.number), Some(2));
    end_empty(&mut s, 1);
    assert_eq!(the(&s, "t").state, TaskState::Running);
    assert!(wake_text(&s).contains("You validate round 2 of task t and have recorded no result: record each one with record_validation, then deliver or send the work back with end_validation."), "{}", wake_text(&s));
}

// spec: merged-delivery/merged-delivery/stuck-unpresented-pr-at-start [unit]
#[test]
fn a_task_an_older_version_left_in_review_with_an_unpresented_pull_request_is_set_right_at_start() {
    let mut s = as_0_3_90_left_it(delivered_and_resting(true));
    assert!(s.unseen_merged_reviews().contains(&"t".into()), "the daemon's start looks at it");
    daemon_starts(&mut s);
    assert_eq!(the(&s, "t").state, TaskState::Running);
    let said = handed_back(&s);
    assert!(matches!(said.as_slice(), [Some(text)] if text.contains(UNPRESENTED_SECOND)), "{said:?}");
    assert_eq!(s.lifecycle_of(&"t".into()).unwrap().pending_inputs().len(), 1, "the node is woken");
}

// spec: merged-delivery/merged-delivery/stuck-own-round-at-start [unit]
#[test]
fn a_task_an_older_version_left_in_review_with_its_own_round_open_is_set_right_at_start() {
    let mut s = own_round_delivered(false);
    must(&mut s, Actor::System, Command::RecordTurnBoundary { task_id: "t".into(), generation: 1, turn: "turn-1".into(), failure: None, failed: None });
    let mut s = as_0_3_90_left_it(s);
    must(&mut s, Actor::System, legacy_reading(SECOND_HEAD, vec![item(LEGACY, ValidationKind::Adequate)]));
    must(&mut s, node("a"), own_round(SECOND_HEAD));
    assert_eq!((the(&s, "t").state, the(&s, "t").validation.open_round().map(|round| round.number)), (TaskState::ForYourReview, Some(2)));
    daemon_starts(&mut s);
    assert_eq!(the(&s, "t").state, TaskState::Running);
    let said = handed_back(&s);
    assert!(matches!(said.as_slice(), [Some(text)] if text.contains("You validate round 2 of task t and have recorded no result: record each one with record_validation, then deliver or send the work back with end_validation.")), "{said:?}");
}

// spec: merged-delivery/merged-delivery/two-starts-wake-once [unit]
#[test]
fn two_starts_in_a_row_wake_the_node_once() {
    let mut s = as_0_3_90_left_it(delivered_and_resting(true));
    daemon_starts(&mut s);
    daemon_starts(&mut s);
    assert_eq!(handed_back(&s).len(), 1);
    assert_eq!(s.lifecycle_of(&"t".into()).unwrap().pending_inputs().len(), 1, "exactly one wake is queued");
}

// spec: merged-delivery/merged-delivery/woken-at-start-stops-again [unit]
#[test]
fn a_node_woken_at_start_that_stops_again_is_handled_like_any_other_stop() {
    let mut s = as_0_3_90_left_it(delivered_and_resting(true));
    daemon_starts(&mut s);
    end_empty(&mut s, 1);
    assert!(wake_text(&s).contains(UNPRESENTED_SECOND), "{}", wake_text(&s));
    assert_eq!(s.lifecycle_of(&"t".into()).unwrap().empty_turns(), 1, "the stop counts toward the limit");
    assert_eq!(the(&s, "t").state, TaskState::Running);
}

// spec: merged-delivery/merged-delivery/merged-delivery-at-start-untouched [unit]
#[test]
fn a_task_in_review_whose_delivery_card_the_inbox_shows_is_not_touched_at_start() {
    let mut s = delivered_and_resting(false);
    assert_eq!(shown_deliveries(&s), vec![InteractionId::from("final")]);
    let journal = s.lifecycle_journal[&TaskId::from("t")].len();
    daemon_starts(&mut s);
    assert_eq!(the(&s, "t").state, TaskState::ForYourReview);
    assert_eq!(s.lifecycle_journal[&TaskId::from("t")].len(), journal, "its node gets no wake");
}

// spec: merged-delivery/merged-delivery/what-merged-work-lacks-goes-to-an-implementer-without-a-card [unit]
#[test]
fn a_validator_that_finds_merged_work_lacks_something_sends_it_to_a_new_implementer_without_a_card() {
    let mut s = validated_and_merged();
    let cards = s.interactions.len();

    must(&mut s, node("c"), end_with(UNTESTED));

    let t = the(&s, "t");
    assert_eq!((t.state, t.final_presentation.clone()), (TaskState::Running, None));
    let round = t.validation.current().unwrap();
    assert_eq!((round.state, round.findings.as_deref()), (RoundState::Blocked, Some(UNTESTED)));
    let owed = t.stages.handover.clone().expect("a new implementer takes it");
    assert_eq!((owed.to, owed.cause), (ExecutionRole::Implementer, HandoverCause::ValidationBlocked { round: 1 }));
    assert_eq!((s.interactions.len(), waiting_for_the_user(&s), t.validation.exhausted.clone()), (cards, Vec::<String>::new(), None), "no card asks the user");
    let said = handed_back(&s);
    assert!(matches!(said.as_slice(), [Some(text)] if text.starts_with(&stage_input(ExecutionRole::Implementer)) && text.contains("«Prove the last point»")), "{said:?}");
    assert_eq!(t.wrap_up.post_merge_work, None);
    assert_aggregate_rules(&s);
    assert_eq!(exec(&mut s, node("c"), end_with(UNTESTED)).unwrap_err().code, "no_validation", "it is handed over once");
    next_stage(&mut s, "i", 4);
    assert_eq!(the(&s, "t").stages.role(), Some(ExecutionRole::Implementer));
}

// spec: merged-delivery/merged-delivery/what-merged-work-lacks-goes-to-an-implementer-without-a-card [unit]
#[test]
fn the_new_implementer_takes_merged_work_to_another_pull_request_that_is_validated_again() {
    let mut s = validated_and_merged();
    must(&mut s, node("c"), end_with(UNTESTED));
    next_stage(&mut s, "i", 4);
    registers(&mut s, "i", 2, C2);

    must(&mut s, node("i"), Command::ReadyForValidation { pull_request: None, task_id: "t".into(), head: C2.into(), items: round_items(), scope: vec![], unpassed: vec![] });

    let t = the(&s, "t");
    assert_eq!(t.validation.current().map(|round| (round.number, round.state)), Some((2, RoundState::Requested)));
    assert_eq!(t.stages.handover.map(|owed| owed.to), Some(ExecutionRole::Validator));
}

// spec: merged-delivery/merged-delivery/a-check-that-fails-after-the-merge-is-recorded-and-goes-with-the-findings [unit]
#[test]
fn a_check_found_not_met_after_the_merge_is_recorded_holds_a_new_result_and_goes_back() {
    let mut s = validated_and_merged();
    let mut failed = judged(UNIT, ValidationKind::Suite, ValidationVerdict::Unmet);
    if let Command::RecordValidation { inputs, head, .. } = &mut failed { (*inputs, *head) = ("sha256:on-main".into(), Some(C2.into())); }

    must(&mut s, node("c"), failed);

    let t = the(&s, "t");
    assert_eq!(t.validation.record(UNIT, ValidationKind::Suite, "sha256:on-main").map(|record| record.verdict), Some(ValidationVerdict::Unmet));
    assert!(matches!(s.delivery_check(&"t".into(), &[DeliveryTarget::PullRequest { pr_id: "pr".into(), head: C1.into() }]), DeliveryCheck::Unmet(items) if items == [format!("{UNIT} (suite)")]));
    must(&mut s, node("c"), end_with(UNTESTED));
    let t = the(&s, "t");
    assert_eq!(t.validation.current().unwrap().state, RoundState::Failed);
    assert_eq!(t.stages.handover.map(|owed| (owed.to, owed.cause)), Some((ExecutionRole::Implementer, HandoverCause::ValidationFailed { round: 1 })));
    assert_eq!((t.state, waiting_for_the_user(&s)), (TaskState::Running, vec![]));
    assert_aggregate_rules(&s);
}

// spec: merged-delivery/merged-delivery/a-check-that-fails-after-the-merge-is-recorded-and-goes-with-the-findings [unit]
#[test]
fn a_check_the_delivered_round_never_listed_is_listed_once_found_not_met_after_the_merge() {
    let mut s = validated_and_merged();
    must(&mut s, node("c"), judged("billing/slow", ValidationKind::Suite, ValidationVerdict::Unmet));
    let round = the(&s, "t").validation.current().unwrap().clone();
    assert!(round.items.iter().any(|item| item.subject == "billing/slow" && item.state == ValidationState::Unmet), "{:?}", round.items);
}

// spec: merged-delivery/merged-delivery/what-merged-work-lacks-goes-to-an-implementer-without-a-card [unit]
#[test]
fn a_round_open_when_someone_merged_its_pull_request_ends_with_an_implementer_and_no_card() {
    let mut s = staged_validating();
    merge_first(&mut s);
    s.tasks.get_mut(&TaskId::from("t")).unwrap().validation.failed = crate::validation::MAX_VALIDATION_ROUNDS;
    must(&mut s, node("c"), judged(UNIT, ValidationKind::Suite, ValidationVerdict::Unmet));
    must(&mut s, node("c"), end_with(UNTESTED));
    let t = the(&s, "t");
    assert_eq!(t.stages.handover.map(|owed| owed.to), Some(ExecutionRole::Implementer));
    assert_eq!((t.validation.exhausted, waiting_for_the_user(&s)), (None, vec![]));
}

// spec: merged-delivery/merged-delivery/what-merged-work-lacks-goes-to-an-implementer-without-a-card [unit]
#[test]
fn a_delivered_round_whose_pull_request_is_still_open_cannot_be_ended() {
    let mut s = staged_validating();
    meet_all(&mut s, "c");
    must(&mut s, Actor::System, pr_reading(C1, vec![], vec![]));
    must(&mut s, node("c"), present_pr("result-1", C1));
    assert_eq!(exec(&mut s, node("c"), end_with(UNTESTED)).unwrap_err().code, "no_validation");
}
