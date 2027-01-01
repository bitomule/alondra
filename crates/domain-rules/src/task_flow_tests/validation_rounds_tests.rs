use super::*;

// spec: validation-rounds/blocked-delivery/met-round-hands-back
#[test]
fn a_validator_whose_round_is_all_met_hands_the_work_back_to_an_implementer() {
    let mut s = staged_validating();
    meet_all(&mut s, "c");
    must(&mut s, node("c"), Command::EndValidation { task_id: "t".into(), findings: CONFLICT.into() });
    let task = the(&s, "t");
    let round = task.validation.current().unwrap();
    assert_eq!((round.number, round.state.as_str(), round.findings.as_deref()), (1, "blocked", Some(CONFLICT)));
    for item in round_items() {
        assert_eq!(task.validation.record(&item.subject, item.kind, &item.inputs).map(|record| record.verdict), Some(ValidationVerdict::Met), "{} stays met", item.subject);
    }
    let handover = task.stages.handover.clone().expect("an implementer takes the work");
    assert_eq!((handover.to, handover.cause), (ExecutionRole::Implementer, HandoverCause::ValidationBlocked { round: 1 }));
    assert_eq!(task.validation.failed, 0);
}

// spec: validation-rounds/blocked-delivery/unrun-twice-returns-to-the-implementer
#[test]
fn work_two_validators_could_not_run_all_of_goes_to_an_implementer_without_a_card() {
    let mut s = staged_validating();
    must(&mut s, node("c"), judged(PART, ValidationKind::Adequate, ValidationVerdict::Met));
    must(&mut s, node("c"), judged(UNIT, ValidationKind::Suite, ValidationVerdict::Incomplete));
    must(&mut s, node("c"), Command::EndValidation { task_id: "t".into(), findings: "the repository's checks fail".into() });
    next_stage(&mut s, "d", 4);
    must(&mut s, node("d"), Command::EndValidation { task_id: "t".into(), findings: "the repository's checks still fail".into() });
    let task = the(&s, "t");
    assert_eq!(task.validation.current().unwrap().state.as_str(), "blocked");
    let handover = task.stages.handover.clone().expect("an implementer takes the work");
    assert_eq!((handover.to, handover.cause), (ExecutionRole::Implementer, HandoverCause::ValidationBlocked { round: 1 }));
    assert_eq!((task.validation.failed, task.validation.exhausted.clone()), (0, None));
    assert!(!s.interactions.keys().any(|id| id.0.ends_with("-stuck")), "no card asks the user");
}

// spec: validation-rounds/blocked-delivery/answer-twice
#[test]
fn a_second_end_of_a_blocked_round_is_refused() {
    let mut s = staged_validating();
    block(&mut s, "c");
    let before = the(&s, "t").stages.handover.clone();
    let told_implementer = |s: &DomainState| told(s).iter().filter(|text| **text == stage_input(ExecutionRole::Implementer)).count();
    let handed = told_implementer(&s);
    let again = exec(&mut s, node("c"), Command::EndValidation { task_id: "t".into(), findings: CONFLICT.into() }).unwrap_err();
    assert_eq!(again.code, "no_validation");
    assert_eq!(the(&s, "t").stages.handover, before, "the one handover stays as it was");
    assert_eq!(before.map(|handover| (handover.to, handover.cause)), Some((ExecutionRole::Implementer, HandoverCause::ValidationBlocked { round: 1 })));
    assert_eq!(told_implementer(&s), handed, "the refused end hands nothing over again");
}

// spec: validation-rounds/blocked-delivery/delivers-without-new-validator
#[test]
fn work_whose_validations_still_hold_after_the_update_is_delivered_by_the_implementer() {
    let mut s = staged_validating();
    block(&mut s, "c");
    next_stage(&mut s, "i", 4);
    assert_eq!(the(&s, "t").stages.role(), Some(ExecutionRole::Implementer));
    pushed(&mut s, C2);
    must(&mut s, Actor::System, pr_reading(C2, vec![], vec![LIB.into()]));
    must(&mut s, node("i"), present_pr("result-1", C2));
    assert_eq!(the(&s, "t").final_presentation, Some("result-1".into()), "the delivery is accepted");
    assert_eq!(the(&s, "t").validation.rounds.len(), 1, "no new round of validation");
}

// spec: validation-rounds/blocked-delivery/validates-only-what-changed
#[test]
fn after_the_update_only_what_the_spec_engine_lists_is_validated_again() {
    let mut s = staged_validating();
    block(&mut s, "c");
    next_stage(&mut s, "i", 4);
    let changed = ValidationItem { inputs: "sha256:unit-after-c2".into(), ..item(UNIT, ValidationKind::Suite) };
    must(&mut s, node("i"), Command::ReadyForValidation { pull_request: None, task_id: "t".into(), head: C2.into(), items: vec![changed.clone()], scope: vec![], unpassed: vec![], own_decisions: None, language: None });
    let task = the(&s, "t");
    let round = task.validation.current().unwrap();
    assert_eq!((round.number, round.head.as_str()), (2, C2));
    assert_eq!(round.items.iter().map(|item| (item.subject.as_str(), item.kind, item.inputs.as_str())).collect::<Vec<_>>(), [(UNIT, ValidationKind::Suite, changed.inputs.as_str())]);
    let handover = task.stages.handover.expect("a validator takes it");
    assert_eq!((handover.to, handover.cause), (ExecutionRole::Validator, HandoverCause::ReadyForValidation { round: 2 }));
}

// spec: validation-rounds/blocked-delivery/blocked-not-counted
#[test]
fn blocked_rounds_do_not_count_toward_the_limit_of_failed_rounds() {
    let mut s = staged_validating();
    block(&mut s, "c");
    let mut generation = 3;
    for round in 2..=4u32 {
        generation += 1;
        next_stage(&mut s, &format!("i{round}"), generation);
        must(&mut s, node(&format!("i{round}")), Command::ReadyForValidation { pull_request: None, task_id: "t".into(), head: C1.into(), items: round_items(), scope: vec![], unpassed: vec![], own_decisions: None, language: None });
        generation += 1;
        next_stage(&mut s, &format!("v{round}"), generation);
        if round < 4 {
            block(&mut s, &format!("v{round}"));
        }
    }
    let states: Vec<&str> = the(&s, "t").validation.rounds.iter().map(|round| round.state.as_str()).collect();
    assert_eq!(states, ["blocked", "blocked", "blocked", "validating"]);
    must(&mut s, node("v4"), judged(PART, ValidationKind::Adequate, ValidationVerdict::Unmet));
    must(&mut s, node("v4"), judged(UNIT, ValidationKind::Suite, ValidationVerdict::Met));
    must(&mut s, node("v4"), Command::EndValidation { task_id: "t".into(), findings: "A refund of zero is accepted".into() });
    let task = the(&s, "t");
    assert_eq!(task.validation.current().unwrap().state, RoundState::Failed);
    assert_eq!(task.validation.failed, 1);
    assert_eq!(task.validation.exhausted, None, "no card asks the user how the task goes on");
    let handover = task.stages.handover.expect("an implementer takes the work");
    assert_eq!((handover.to, handover.cause), (ExecutionRole::Implementer, HandoverCause::ValidationFailed { round: 4 }));
}

// spec: validation-rounds/blocked-delivery/without-stages
#[test]
fn the_agent_of_a_task_without_stages_fixes_what_blocks_its_own_delivery() {
    let mut s = approved();
    must(&mut s, node("a"), ready());
    must(&mut s, node("a"), record(ValidationVerdict::Met));
    must(&mut s, node("a"), Command::EndValidation { task_id: "t".into(), findings: "The pull request conflicts with main".into() });
    assert_eq!(the(&s, "t").validation.current().unwrap().state, RoundState::Blocked);
    let said = told(&s);
    let last = said.last().expect("the agent is told how to go on");
    let steps = ["Fix what blocks the delivery", "commit and push", "then call ready_for_validation", "When it answers nothing_to_validate, deliver with present_result"];
    for step in steps {
        assert!(last.contains(step), "it is told «{step}»: {last}");
    }
    assert_eq!((the(&s, "t").stages.handover, runs(&s)), (None, 1), "the task has no handover");
}

// spec: validation-rounds/blocked-delivery/open-round-refusal-names-the-exit
#[test]
fn the_agent_of_a_task_without_stages_that_changed_its_work_during_its_round_is_told_the_way_out() {
    let mut s = approved();
    must(&mut s, node("a"), ready());
    must(&mut s, node("a"), record(ValidationVerdict::Met));
    let fixed = Command::ReadyForValidation { pull_request: None, task_id: "t".into(), head: C2.into(), items: vec![item(FULL, ValidationKind::Adequate)], scope: vec![], unpassed: vec![], own_decisions: None, language: None };
    let refused = exec(&mut s, node("a"), fixed.clone()).unwrap_err();
    assert_eq!(refused.code, "validation_open");
    for wanted in ["If you changed your work after the commit this round validates, for a reason outside your specs",
        "end the round with end_validation saying what changed and why", "then call ready_for_validation on your new commit"] {
        assert!(refused.message.contains(wanted), "the refusal says «{wanted}»: {}", refused.message);
    }
    must(&mut s, node("a"), Command::EndValidation { task_id: "t".into(), findings: "The base branch removed a crate the build named; fixed in c2".into() });
    must(&mut s, node("a"), fixed);
    let round = the(&s, "t").validation.current().cloned().unwrap();
    assert_eq!((round.number, round.head.as_str(), round.state), (2, C2, RoundState::Validating), "the way out it names is accepted");
}

// spec: validation-rounds/blocked-delivery/a-valid-entry-needs-no-validation
#[test]
fn a_valid_ledger_entry_no_validator_recorded_needs_no_validation() {
    let mut s = approved();
    let full = item(FULL, ValidationKind::Adequate);
    let unit_c1 = ValidationItem { subject: UNIT.into(), kind: ValidationKind::Suite, inputs: "sha256:unit-c1".into() };
    must(&mut s, node("a"), Command::ReadyForValidation { pull_request: None, task_id: "t".into(), head: C1.into(), items: vec![full, unit_c1.clone()], scope: vec![], unpassed: vec![], own_decisions: None, language: None });
    must(&mut s, node("a"), record(ValidationVerdict::Met));
    must(&mut s, node("a"), Command::RecordValidation {
        task_id: "t".into(), subject: UNIT.into(), check: ValidationKind::Suite, verdict: ValidationVerdict::Met, reasoning: None, nearest_wrong: None,
        output: Some("test result: ok".into()), evidence: vec![], inputs: unit_c1.inputs.clone(), listed: None, head: None,
    });
    must(&mut s, node("a"), Command::EndValidation { task_id: "t".into(), findings: "The build is broken on this commit".into() });
    assert_eq!(the(&s, "t").validation.current().unwrap().state, RoundState::Blocked);
    must(&mut s, Actor::System, nothing_listed_at(C2, None));
    assert_eq!(the(&s, "t").validation.record(UNIT, ValidationKind::Suite, "sha256:unit-c2").map(|record| record.verdict), None, "no validator recorded billing/unit at its fingerprint on c2");

    let refused = exec(&mut s, node("a"), Command::ReadyForValidation { pull_request: None, task_id: "t".into(), head: C2.into(), items: vec![], scope: vec![], unpassed: vec![], own_decisions: None, language: None }).unwrap_err();

    assert_eq!(refused.code, "nothing_to_validate");
    assert_eq!(the(&s, "t").validation.rounds.len(), 1, "no round opens");
    must(&mut s, node("a"), present_marked("result-1"));
    assert_eq!(the(&s, "t").final_presentation, Some("result-1".into()), "the delivery at c2 is accepted");
}

// spec: validation-rounds/blocked-delivery/round-and-delivery-agree
#[test]
fn recording_what_a_round_lists_lets_its_delivery_through() {
    let mut s = approved();
    must(&mut s, node("a"), Command::ReadyForValidation { pull_request: None, task_id: "t".into(), head: C1.into(), items: vec![item(FULL, ValidationKind::Adequate)], scope: vec![], unpassed: vec![], own_decisions: None, language: None });
    must(&mut s, node("a"), record(ValidationVerdict::Met));
    must(&mut s, node("a"), Command::EndValidation { task_id: "t".into(), findings: "The build is broken on this commit".into() });
    let unit = ValidationItem { subject: UNIT.into(), kind: ValidationKind::Suite, inputs: "sha256:unit-c2".into() };
    must(&mut s, node("a"), Command::ReadyForValidation { pull_request: None, task_id: "t".into(), head: C2.into(), items: vec![unit.clone()], scope: vec![], unpassed: vec![], own_decisions: None, language: None });
    let round = the(&s, "t").validation.current().cloned().unwrap();
    assert_eq!((round.number, round.head.as_str(), round.state), (2, C2, RoundState::Validating));
    assert_eq!(round.items.iter().map(|item| (item.subject.as_str(), item.kind, item.inputs.as_str())).collect::<Vec<_>>(), [(UNIT, ValidationKind::Suite, "sha256:unit-c2")]);

    must(&mut s, node("a"), Command::RecordValidation {
        task_id: "t".into(), subject: UNIT.into(), check: ValidationKind::Suite, verdict: ValidationVerdict::Met, reasoning: None, nearest_wrong: None,
        output: Some("test result: ok".into()), evidence: vec![], inputs: unit.inputs.clone(), listed: None, head: None,
    });
    let c3 = "c3c3c3c3c3c3c3c3c3c3c3c3c3c3c3c3c3c3c3c3";
    must(&mut s, Actor::System, nothing_listed_at(c3, Some(C2)));
    must(&mut s, node("a"), present_marked("result-1"));

    assert_eq!(the(&s, "t").final_presentation, Some("result-1".into()), "the delivery at c3, which adds the ledger entry, is accepted");
}

// spec: validation-rounds/blocked-delivery/conflict-refusal-names-the-exit
#[test]
fn the_refusal_of_a_validators_conflicting_pull_request_names_the_exit() {
    let mut s = staged_validating();
    meet_all(&mut s, "c");
    let mut implementer = s.clone();
    implementer.tasks.get_mut(&TaskId::from("t")).unwrap().stages.runs.retain(|run| run.role != Some(ExecutionRole::Validator));
    let theirs = presentation_conflicts(&implementer, &"t".into(), "https://github.com/owner/repo/pull/1", "main");
    assert!(theirs.message.contains("rebase") && !theirs.message.contains("end_validation"), "anyone but the validator updates its branch: {}", theirs.message);
    let refusal = presentation_conflicts(&s, &"t".into(), "https://github.com/owner/repo/pull/1", "main");
    assert_eq!(refusal.code, "pr_conflicts", "the result is refused with pr_conflicts");
    let refused = refusal.message;
    for wanted in ["conflicts with its base branch main", "End your round with end_validation", "saying in your findings what blocks the delivery",
        "every validation you recorded stays recorded", "an implementer resolves the conflicts", "never rebases"] {
        assert!(refused.contains(wanted), "the refusal says «{wanted}»: {refused}");
    }
    assert!(!refused.contains("git rebase") && !refused.contains("git merge"), "{refused}");
    assert_eq!(the(&s, "t").validation.current().unwrap().state, RoundState::Validating, "the refusal leaves the round open for end_validation");
    must(&mut s, node("c"), Command::EndValidation { task_id: "t".into(), findings: CONFLICT.into() });
    assert_eq!(the(&s, "t").validation.current().unwrap().state, RoundState::Blocked, "the exit it names is accepted");
}

// spec: validation-rounds/blocked-delivery/changed-refusal-names-the-exit
#[test]
fn the_refusal_of_a_validators_own_changes_names_the_exit() {
    let mut s = staged_validating();
    meet_all(&mut s, "c");
    pushed(&mut s, C2);
    must(&mut s, Actor::System, pr_reading(C2, vec![], vec![LIB.into()]));
    let refused = exec(&mut s, node("c"), present_pr("result-1", C2)).unwrap_err();
    assert_eq!(refused.code, "changed_after_validation");
    for wanted in [LIB, "take those changes out", &format!("only the ledger differs from {C1}"), "end your round with end_validation", "lies outside your specs"] {
        assert!(refused.message.contains(wanted), "the refusal says «{wanted}»: {}", refused.message);
    }
    assert_eq!(the(&s, "t").final_presentation, None);
}

// spec: validation-rounds/validation-ways-out/answered-card-does-not-hold
#[test]
fn a_card_the_user_already_answered_does_not_refuse_the_next_end_of_the_round() {
    let mut s = validating();
    s.tasks.get_mut(&TaskId::from("t")).unwrap().validation.current_mut().unwrap().returned = true;
    must(&mut s, node("c"), Command::EndValidation { task_id: "t".into(), findings: "bazelisk is not installed".into() });
    hand_over(&mut s, "d", 4);
    must(&mut s, node("d"), Command::EndValidation { task_id: "t".into(), findings: "bazelisk is still missing".into() });
    let card = validation(&s).exhausted.clone().expect("the stuck task asks the user");
    answer(&mut s, card, VALIDATE_AGAIN, None).unwrap();
    hand_over(&mut s, "e", 5);
    must(&mut s, node("e"), Command::EndValidation { task_id: "t".into(), findings: "bazelisk is missing again".into() });
    assert_eq!(handover(&s).unwrap().cause, HandoverCause::ValidatorRetry { round: 1 });
    hand_over(&mut s, "f", 6);
    let cards = s.interactions.len();
    let findings = "The suite needs a database this Mac lacks";
    must(&mut s, node("f"), Command::EndValidation { task_id: "t".into(), findings: findings.into() });
    let round = validation(&s).current().unwrap();
    assert_eq!((round.number, round.state, round.findings.as_deref()), (1, RoundState::Blocked, Some(findings)));
    let next = handover(&s).unwrap();
    assert_eq!((next.to, next.cause), (ExecutionRole::Implementer, HandoverCause::ValidationBlocked { round: 1 }));
    assert_eq!((s.interactions.len(), validation(&s).exhausted.clone()), (cards, None), "no new card asks the user how the task goes on");
    assert_aggregate_rules(&s);
}

// spec: validation-rounds/validation-ways-out/a-round-waits-while-its-card-has-no-answer
#[test]
fn a_round_waits_while_its_card_has_no_answer() {
    let mut s = validating();
    s.tasks.get_mut(&TaskId::from("t")).unwrap().validation.current_mut().unwrap().returned = true;
    must(&mut s, node("c"), Command::EndValidation { task_id: "t".into(), findings: "bazelisk is not installed".into() });
    hand_over(&mut s, "d", 4);
    must(&mut s, node("d"), Command::EndValidation { task_id: "t".into(), findings: "bazelisk is still missing".into() });
    let card = validation(&s).exhausted.clone().expect("the card asks the user");
    let cards = s.interactions.len();

    let again = exec(&mut s, node("d"), Command::EndValidation { task_id: "t".into(), findings: "bazelisk is missing again".into() });

    assert!(again.is_err(), "the round is held until the user answers");
    assert_eq!((validation(&s).exhausted.clone(), s.interactions.len()), (Some(card.clone()), cards));
    assert!(s.open(&s.interactions[&card]), "the card still waits for the user");
    assert_eq!(handover(&s), None, "no agent takes the work");
    assert_aggregate_rules(&s);
}

// spec: validation-rounds/validation-ways-out/follows-a-merge-of-the-base
#[test]
fn a_record_read_on_the_commit_the_round_follows_moves_the_round_there_and_keeps_what_was_handed_over() {
    let mut s = validating();
    let mut followed = super::super::validation_tests::record("billing/unit", ValidationKind::Suite, ValidationVerdict::Met);
    if let Command::RecordValidation { head, .. } = &mut followed { *head = Some(VALIDATED_ELSEWHERE.into()); }
    must(&mut s, node("c"), followed);
    let round = validation(&s).current().unwrap();
    assert_eq!((round.head.as_str(), round.implemented.as_str()), (VALIDATED_ELSEWHERE, HEAD));
    assert_aggregate_rules(&s);
}

// spec: validation-rounds/validation-ways-out/own-round-left-unfinished
#[test]
fn a_round_its_own_agent_ended_unfinished_does_not_hold_the_delivery() {
    let mut s = approved();
    must(&mut s, node("a"), ready());
    must(&mut s, node("a"), Command::EndValidation { task_id: "t".into(), findings: "The suite needs a database this Mac lacks".into() });
    assert_eq!(the(&s, "t").validation.current().unwrap().state, RoundState::Interrupted);
    assert_eq!(exec(&mut s, node("a"), ready_with_nothing()).unwrap_err().code, "nothing_to_validate");
    assert_eq!(exec(&mut s, node("a"), Command::EndValidation { task_id: "t".into(), findings: "Nothing left".into() }).unwrap_err().code, "no_validation");
    must(&mut s, Actor::System, reading(vec![]));

    let presented = exec(&mut s, node("a"), present_checked("result-1", FULL));

    assert!(presented.is_ok(), "nothing is left to validate and no validator will take the round: {:?}", presented.err());
    assert_eq!(the(&s, "t").final_presentation, Some("result-1".into()));
    assert_aggregate_rules(&s);
}

// spec: validation-rounds/validation-ways-out/used-delivery-id
#[test]
fn a_delivery_sent_with_the_id_of_a_stored_card_is_refused_at_once_not_as_unread() {
    let mut s = approved();
    must(&mut s, Actor::System, reading(vec![]));
    must(&mut s, node("a"), present_checked("result-1", FULL));
    must(&mut s, node("a"), Command::Withdraw { interaction_id: "result-1".into() });
    s.tasks.get_mut(&TaskId::from("t")).unwrap().validation.readings.clear();

    let refused = exec(&mut s, node("a"), present_checked("result-1", FULL)).unwrap_err();

    assert_eq!((refused.code.as_str(), refused.subject.as_deref()), ("invalid_input", Some("interaction_id")), "{refused:?}");
    assert!(refused.message.contains("result-1") && refused.message.contains("interaction_id you have not used"), "{}", refused.message);
}

// spec: validation-rounds/validation-ways-out/a-delivery-sent-with-the-id-of-a-card-that-still-waits-is-refused-at-once
#[test]
fn a_delivery_sent_with_the_id_of_a_card_that_still_waits_is_refused_at_once() {
    let mut s = approved();
    must(&mut s, Actor::System, reading(vec![]));
    must(&mut s, node("a"), present_checked("result-1", FULL));
    s.tasks.get_mut(&TaskId::from("t")).unwrap().validation.readings.clear();
    let waiting = s.interactions[&"result-1".into()].clone();

    let refused = exec(&mut s, node("a"), present_checked("result-1", FULL)).unwrap_err();

    assert_eq!((refused.code.as_str(), refused.subject.as_deref()), ("invalid_input", Some("interaction_id")), "{refused:?}");
    assert!(refused.message.contains("result-1") && refused.message.contains("interaction_id you have not used"), "{}", refused.message);
    assert_eq!(s.interactions[&"result-1".into()], waiting, "the delivery that waits stays as it was");
    assert_eq!(the(&s, "t").final_presentation, Some("result-1".into()));
}

// spec: validation-rounds/validation-ways-out/round-no-validator-takes
#[test]
fn a_stored_round_whose_validator_never_started_does_not_hold_the_implementers_delivery() {
    let mut s = super::super::spec_tests::implementing();
    must(&mut s, node("b"), Command::ReadyForValidation { pull_request: None, task_id: "t".into(), head: HEAD.into(), items: vec![item(PART, ValidationKind::Adequate)], scope: vec![], unpassed: vec![], own_decisions: None, language: None });
    assert_eq!(the(&s, "t").validation.current().unwrap().state, RoundState::Requested);
    s.tasks.get_mut(&TaskId::from("t")).unwrap().stages.handover = None;
    let mut started: DomainState = serde_json::from_value(serde_json::to_value(&s).unwrap()).expect("the state Alondra loads when it starts");
    must(&mut started, Actor::System, reading(vec![]));

    let presented = exec(&mut started, node("b"), present_checked("result-1", PART));

    assert!(presented.is_ok(), "no validator is coming for the round: {:?}", presented.err());
    assert_eq!(the(&started, "t").final_presentation, Some("result-1".into()));
}

// spec: validation-rounds/validation-ways-out/coming-validator-holds
#[test]
fn a_round_a_validator_is_coming_for_still_holds_the_implementers_delivery() {
    let mut s = super::super::spec_tests::implementing();
    must(&mut s, node("b"), Command::ReadyForValidation { pull_request: None, task_id: "t".into(), head: HEAD.into(), items: vec![item(PART, ValidationKind::Adequate)], scope: vec![], unpassed: vec![], own_decisions: None, language: None });
    must(&mut s, Actor::System, reading(vec![]));

    let refused = exec(&mut s, node("b"), present_checked("result-1", PART)).unwrap_err();

    assert_eq!(refused.code, "validation_open");
}

const UPDATED_HEAD: &str = "9999999999999999999999999999999999999999";

/// What Alondra read of the head its own update left pull request 7 at.
fn updated_head_owing(owed: Vec<ValidationItem>) -> Command {
    Command::RecordCommitReading { task_id: "t".into(), reading: CommitReading {
        commit: UPDATED_HEAD.into(), worktree: false, specs: true, owed, problems: vec![], since: Some(HEAD.into()), changed: vec![],
        base: Some(HEAD.into()), tip: Some(HEAD.into()), pr_base: Some("main".into()), default_branch: Some("main".into()), spec_changes: vec![], uncovered: vec![], uncovered_count: 0, rejected: vec![], repository: None, merged: None, shared_ledger: None } }
}

/// The user accepted what the validator delivered, and Alondra brought its pull request up to date.
fn accepted_then_updated() -> DomainState {
    let mut s = delivered_staged();
    must(&mut s, user(), Command::AuthorizeMerge { authorization_id: "go".into(), presentation_id: "validated".into(), pr_id: PR.into(),
        expected_head: PR_HEAD.into(), method: MergeMethod::Squash, despite_pending_message: false });
    must(&mut s, Actor::System, Command::RecordBranchRefresh { pr_id: PR.into(), from_head: PR_HEAD.into(), to_head: UPDATED_HEAD.into() });
    must(&mut s, Actor::System, Command::ObservePrState { pr_id: PR.into(), head: UPDATED_HEAD.into(), base: "main".into(), state: PrState::Open, merged_head: None });
    must(&mut s, Actor::System, Command::SettleBranchRefresh { pr_id: PR.into() });
    s
}

fn acceptance_stands(s: &DomainState) -> bool {
    s.merge_authorizations[&AuthorizationId::from("go")].valid
}

// spec: validation-rounds/validation-ways-out/accepted-commit-that-owes-goes-to-an-implementer
#[test]
fn an_accepted_commit_alondra_updated_that_owes_validations_goes_to_an_implementer() {
    let mut s = accepted_then_updated();
    let owed = staged_item("billing.partial/part", ValidationKind::Adequate);

    must(&mut s, Actor::System, updated_head_owing(vec![owed]));

    let task = the(&s, "t");
    let handover = task.stages.handover.clone().expect("someone who can finish it takes the work");
    assert_eq!((handover.to, handover.cause), (ExecutionRole::Implementer, HandoverCause::WorkReturned));
    assert!(task.final_presentation.is_none() && s.interactions[&InteractionId::from("validated")].withdrawn, "the delivery is not left standing on work that is owed");
    assert!(!s.lifecycle_of(&"t".into()).unwrap().pending_inputs().is_empty(), "the change of role has an input to start with");
    assert_aggregate_rules(&s);
    next_stage(&mut s, "d", 4);
    must(&mut s, node("d"), Command::ReadyForValidation { pull_request: None, task_id: "t".into(), head: UPDATED_HEAD.into(),
        items: vec![staged_item("billing.partial/part", ValidationKind::Adequate)], scope: vec![], unpassed: vec![], own_decisions: None, language: None });
    assert_eq!(the(&s, "t").stages.handover.map(|handover| handover.to), Some(ExecutionRole::Validator));
}

// spec: validation-rounds/validation-ways-out/accepted-commit-that-owes-nothing-wakes-nobody
#[test]
fn an_accepted_commit_alondra_updated_that_owes_nothing_wakes_nobody() {
    let mut s = accepted_then_updated();
    let told = s.lifecycle_of(&"t".into()).unwrap().pending_inputs().len();

    must(&mut s, Actor::System, updated_head_owing(vec![]));

    assert!(the(&s, "t").stages.handover.is_none() && acceptance_stands(&s));
    assert_eq!(s.lifecycle_of(&"t".into()).unwrap().pending_inputs().len(), told);
}

// spec: validation-rounds/validation-ways-out/accepted-commit-that-owes-only-tests-stays
#[test]
fn an_accepted_commit_alondra_updated_that_owes_only_tests_stays_for_alondra_to_run_them() {
    let mut s = accepted_then_updated();

    must(&mut s, Actor::System, updated_head_owing(vec![staged_item("billing/refund-in-part [unit]", ValidationKind::Check)]));

    assert!(the(&s, "t").stages.handover.is_none() && acceptance_stands(&s));
    assert_aggregate_rules(&s);
}

// spec: task-waits/wait-is-a-dependency/accepted-merge-stands
#[test]
fn a_dependency_added_to_a_task_whose_merge_the_user_accepted_leaves_the_acceptance_standing() {
    let mut s = accepted_then_updated();
    task(&mut s, "fix", None);

    must(&mut s, orchestrator(), Command::SetDependencies { task_id: "t".into(), dependencies: ["fix".into()].into(), stack: None, reason: Some("It fixes main".into()) });

    assert_eq!(the(&s, "t").dependencies, BTreeSet::from(["fix".into()]));
    let InteractionPayload::Delivery { acceptance: Some(acceptance), .. } = &s.interactions[&InteractionId::from("validated")].payload else { panic!("an accepted delivery") };
    assert!(acceptance.valid && acceptance_stands(&s));
    assert_eq!(s.merge_authorizations[&AuthorizationId::from("go")].lapse, None);
    assert_aggregate_rules(&s);
}
