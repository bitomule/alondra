use super::*;

// spec: validation-verdicts/repeated-failure/refused-after-two-failed-rounds [unit]
#[test]
fn the_same_scenario_unmet_in_two_rounds_holds_the_next_round_back() {
    let mut s = failed_twice(PART, PART, |_| {});

    let refused = ready_again(&mut s, "i3").unwrap_err();

    assert_eq!(refused.code, "repeated_failure");
    for wanted in [PART, "rounds 1 and 2", "request_spec_change", "ask"] {
        assert!(refused.message.contains(wanted), "the refusal names «{wanted}»: {}", refused.message);
    }
    assert_eq!(the(&s, "t").validation.rounds.len(), 2);
}

// spec: validation-verdicts/repeated-failure/decided-spec-change-lets-it-through [unit]
#[test]
fn a_change_of_specs_the_user_decided_lets_the_work_go_back() {
    for option in [APPROVE, REJECT] {
        let mut s = decided_change(option);

        ready_again(&mut s, "i4").unwrap_or_else(|refused| panic!("{option}: {refused:?}"));

        let round = the(&s, "t").validation.current().cloned().unwrap();
        assert_eq!((round.number, round.state), (3, RoundState::Requested), "{option}");
    }
}

// spec: validation-verdicts/repeated-failure/answered-question-lets-it-through [unit]
#[test]
fn an_answer_of_the_user_lets_the_work_go_back() {
    let mut s = failed_twice(PART, PART, |_| {});
    ask_user(&mut s, "i3", "q-after");
    answer(&mut s, "q-after".into(), "ok", Some("Test it through the domain")).unwrap();

    ready_again(&mut s, "i3").unwrap();

    assert_eq!(the(&s, "t").validation.current().unwrap().number, 3);
}

// spec: validation-verdicts/repeated-failure/unanswered-question-holds [unit]
#[test]
fn a_question_the_user_has_not_answered_yet_does_not() {
    let mut s = failed_twice(PART, PART, |_| {});
    ask_user(&mut s, "i3", "q-open");

    let refused = ready_again(&mut s, "i3").unwrap_err();

    assert_eq!(refused.code, "repeated_failure");
    assert!(refused.message.contains(PART), "{}", refused.message);
}

// spec: validation-verdicts/repeated-failure/answer-before-the-second-failure-does-not-count [unit]
#[test]
fn an_answer_given_before_the_second_failure_does_not_count() {
    let mut s = failed_twice(PART, PART, |s| {
        ask_user(s, "i2", "q-before");
        answer(s, "q-before".into(), "ok", None).unwrap();
    });

    let refused = ready_again(&mut s, "i3").unwrap_err();

    assert_eq!(refused.code, "repeated_failure");
    assert!(refused.message.contains(PART), "{}", refused.message);
}

// spec: validation-verdicts/repeated-failure/different-scenarios-do-not-add-up [unit]
#[test]
fn two_different_scenarios_that_each_failed_once_do_not_hold_the_round() {
    let mut s = failed_twice(PART, FULL, |_| {});

    ready_again(&mut s, "i3").unwrap();

    assert_eq!(the(&s, "t").validation.current().unwrap().number, 3);
}

// spec: validation-verdicts/repeated-failure/rounds-saved-before-count [unit]
#[test]
fn rounds_saved_by_an_earlier_build_count_the_same() {
    let mut s = failed_twice(PART, PART, |_| {});
    let adequate = format!("sha256:{PART}-adequate");
    let suite = format!("sha256:{UNIT}-suite");
    let items = serde_json::json!([
        { "subject": PART, "kind": "adequate", "inputs": adequate, "state": "unmet" },
        { "subject": UNIT, "kind": "suite", "inputs": suite, "state": "met" },
    ]);
    let ended = the(&s, "t").validation.records.iter().filter(|record| record.round == 2).map(|record| record.revision).max().expect("round 2 recorded");
    let record = |subject: &str, kind: &str, inputs: &str, verdict: &str, round: u32, generation: u64, revision: u64| serde_json::json!(
        { "subject": subject, "kind": kind, "inputs": inputs, "verdict": verdict, "round": round, "generation": generation, "revision": revision });
    let column = serde_json::json!({
        "rounds": [
            { "number": 1, "head": C1, "implemented": C1, "items": items, "state": "failed", "generation": 3, "findings": "Not met" },
            { "number": 2, "head": C2, "implemented": C2, "items": items, "state": "failed", "generation": 5, "findings": "Not met" },
        ],
        "records": [
            record(PART, "adequate", &adequate, "unmet", 2, 5, ended), record(UNIT, "suite", &suite, "met", 2, 5, ended),
        ],
        "failed": 2,
    });
    s.tasks.get_mut(&TaskId::from("t")).unwrap().validation = serde_json::from_value(column).expect("the validation column as an earlier build stored it");
    let mut started: DomainState = serde_json::from_value(serde_json::to_value(&s).unwrap()).expect("the state Alondra loads when it starts");

    let refused = ready_again(&mut started, "i3").unwrap_err();

    assert_eq!(refused.code, "repeated_failure");
    assert!(refused.message.contains(PART), "{}", refused.message);
}

// spec: validation-verdicts/person-judgment/an-agent-cannot-judge-it [unit]
#[test]
fn the_verdict_of_an_agent_is_refused_for_what_a_person_judges() {
    let mut s = probata_validating();
    let result = |subject: &str, kind: ValidationKind| ValidationResult { subject: subject.into(), kind, verdict: ValidationVerdict::Met, reasoning: Some("It looks right".into()),
        nearest_wrong: None, output: None, evidence: vec![], inputs: item(subject, kind).inputs };
    for command in [judged(LOOK, ValidationKind::Person, ValidationVerdict::Met),
        Command::RecordValidations { task_id: "t".into(), results: vec![result(LEFT, ValidationKind::Check), result(LOOK, ValidationKind::Person)], listed: None, head: None }] {
        let refused = exec(&mut s, node("c"), command).unwrap_err();
        assert_eq!(refused.code, "person_judges");
        assert!(refused.message.contains("ask") && refused.message.contains(&format!("judges \"{LOOK}\"")), "{}", refused.message);
    }
    assert_eq!((state_of(&s, LOOK), state_of(&s, LEFT)), (ValidationState::Running, ValidationState::Running), "nothing of either call is recorded");
}

// spec: validation-verdicts/person-judgment/the-answer-is-the-record [unit]
#[test]
fn the_option_the_user_presses_is_the_record_of_the_validation() {
    for (option, verdict, state) in [("holds", ValidationVerdict::Met, ValidationState::Met), ("does_not_hold", ValidationVerdict::Unmet, ValidationState::Unmet)] {
        let mut s = asked();
        let card = &s.interactions[&InteractionId::from("judge-1")];
        assert_eq!((card.recipient.clone(), card.card.title.as_deref()), (Recipient::User, Some("The refund screen shows what is left")));

        answer(&mut s, "judge-1".into(), option, Some("The total is cut")).unwrap();

        assert_eq!(state_of(&s, LOOK), state);
        let inputs = item(LOOK, ValidationKind::Person).inputs;
        let record = validation(&s).record(LOOK, ValidationKind::Person, &inputs).expect("the answer is recorded");
        assert_eq!((record.verdict, record.reasoning.as_deref()), (verdict, Some("The total is cut")));
        let told = told_of(&s, "judge-1");
        assert!(told.contains("judged by the user"), "{told}");
        assert!(told.contains("writes it to the ledger itself") && !told.contains("alondra spec"), "{told}");
        assert_aggregate_rules(&s);
    }
}

// spec: validation-verdicts/person-judgment/words-alone-record-nothing [unit]
#[test]
fn words_without_an_option_record_nothing() {
    let mut s = asked();

    answer(&mut s, "judge-1".into(), "", Some("Which phone is this?")).unwrap();

    assert_eq!(state_of(&s, LOOK), ValidationState::Running);
    assert!(validation(&s).records.is_empty());
    let InteractionPayload::Question { answer: Some(given), .. } = &s.interactions[&InteractionId::from("judge-1")].payload else { panic!("answered") };
    assert_eq!(given.inputs[ANSWER_TEXT], InputValue::Text("Which phone is this?".into()), "the agent gets the words");
    assert!(told_of(&s, "judge-1").contains("still pending"));
    must(&mut s, node("c"), ask_judgment("judge-2", LOOK, true));
}

// spec: validation-verdicts/person-judgment/an-answer-about-an-older-commit [unit]
#[test]
fn an_answer_about_an_older_capture_records_nothing_in_the_new_round() {
    let mut s = asked();
    must(&mut s, node("c"), judged(REVIEW, ValidationKind::Judged, ValidationVerdict::Unmet));
    must(&mut s, node("c"), Command::EndValidation { task_id: "t".into(), findings: "The refunded amount is wrong".into() });
    next_stage(&mut s, "i", 4);
    let changed = ValidationItem { inputs: "sha256:another-capture".into(), ..item(LOOK, ValidationKind::Person) };
    must(&mut s, node("i"), ready_with(C2, vec![item(REVIEW, ValidationKind::Judged), changed], &[]));
    next_stage(&mut s, "v", 5);

    answer(&mut s, "judge-1".into(), "holds", None).unwrap();

    assert_eq!(state_of(&s, LOOK), ValidationState::Running);
    assert!(validation(&s).records.iter().all(|record| record.kind != ValidationKind::Person));
    assert!(told_of(&s, "judge-1").contains("about an earlier version"), "{}", told_of(&s, "judge-1"));
}

// spec: validation-verdicts/person-judgment/only-what-a-person-judges [unit]
#[test]
fn a_card_judges_only_a_pending_check_that_asks_for_a_person() {
    let mut s = probata_validating();
    let before = s.interactions.len();
    for (check, read) in [(LEFT, true), ("billing/no-such-rule [look]", false)] {
        let refused = exec(&mut s, node("c"), ask_judgment("judge-1", check, read)).unwrap_err();
        assert_eq!(refused.code, "not_a_person_judgment");
        assert!(refused.message.contains(check), "{}", refused.message);
    }
    assert_eq!(s.interactions.len(), before, "no card is created");
    must(&mut s, node("c"), ask_judgment("judge-1", LOOK, true));
    answer(&mut s, "judge-1".into(), "holds", None).unwrap();
    assert_eq!(exec(&mut s, node("c"), ask_judgment("judge-2", LOOK, true)).unwrap_err().code, "not_a_person_judgment", "it is judged already");
}

// spec: validation-verdicts/rejected-test/nobody-records-a-pass [unit]
#[test]
fn the_pass_of_a_test_is_never_recorded() {
    let mut s = passing_test_validating();
    let review = ValidationResult { subject: REVIEW.into(), kind: ValidationKind::Judged, verdict: ValidationVerdict::Met, reasoning: Some("It shows what is left".into()),
        nearest_wrong: None, output: None, evidence: vec![], inputs: item(REVIEW, ValidationKind::Judged).inputs };
    let passed = ValidationResult { subject: LEFT.into(), kind: ValidationKind::Check, inputs: item(LEFT, ValidationKind::Check).inputs, ..review.clone() };
    for (command, code) in [
        (of_the_test(ValidationVerdict::Met, Some("It passed")), "pass_from_the_ledger"),
        (of_the_test(ValidationVerdict::Incomplete, Some("It did not run")), "pass_from_the_ledger"),
        (Command::RecordValidations { task_id: "t".into(), results: vec![review, passed], listed: None, head: None }, "invalid_batch"),
    ] {
        let refused = exec(&mut s, node("c"), command).unwrap_err();
        assert_eq!(refused.code, code);
        let told = format!("{} {}", refused.code, refused.message);
        for said in [LEFT, "pass_from_the_ledger", "comes from Probata's ledger", "Record only a test that does not prove its rule, as unmet"] {
            assert!(told.contains(said), "«{said}»: {told}");
        }
        assert!(validation(&s).records.is_empty(), "{:?}", validation(&s).records);
        assert_eq!(state_of(&s, REVIEW), ValidationState::Running);
    }
}

// spec: validation-verdicts/rejected-test/a-rejection-says-why [unit]
#[test]
fn a_test_is_not_rejected_without_saying_why() {
    let mut s = passing_test_validating();

    let refused = exec(&mut s, node("c"), of_the_test(ValidationVerdict::Unmet, None)).unwrap_err();

    assert_eq!((refused.code.as_str(), refused.subject.as_deref()), ("invalid_input", Some("reasoning")));
    assert!(validation(&s).records.is_empty());
}

// spec: validation-verdicts/rejected-test/a-rejected-test-sends-the-work-back [unit]
#[test]
fn a_rejected_test_the_round_did_not_list_sends_the_work_back() {
    let mut s = passing_test_validating();
    must(&mut s, node("c"), judged(REVIEW, ValidationKind::Judged, ValidationVerdict::Met));

    must(&mut s, node("c"), of_the_test(ValidationVerdict::Unmet, Some(WHOLE_ORDER)));

    assert_eq!(state_of(&s, LEFT), ValidationState::Unmet);
    let refused = exec(&mut s, node("c"), present_pr("result-1", C1)).unwrap_err();
    assert_eq!(refused.code, "validation_unmet");
    assert!(refused.message.contains(LEFT), "{}", refused.message);
    must(&mut s, node("c"), ends_round("The test is too weak"));
    assert_eq!(validation(&s).current().unwrap().state, RoundState::Failed);
    let failing = crate::spec_card::failing(validation(&s), 1, alondra_core::text::Lang::En);
    assert!(failing.contains(LEFT) && failing.contains("does not prove its rule") && failing.contains(WHOLE_ORDER), "{failing}");
    assert_aggregate_rules(&s);
}

// spec: validation-verdicts/rejected-test/a-rejected-test-sends-the-work-back [unit]
#[test]
fn the_agent_that_rejects_a_test_of_its_own_work_is_told_why() {
    let mut s = own_passing_test_validating();
    must(&mut s, node("a"), of_the_test(ValidationVerdict::Unmet, Some(WHOLE_ORDER)));
    let refused = exec(&mut s, node("a"), present_unstaged_pr("result-1")).unwrap_err();
    assert_eq!(refused.code, "validation_unmet");
    assert!(refused.message.contains(LEFT), "{}", refused.message);

    must(&mut s, node("a"), ends_round("The test is too weak"));

    assert_eq!(validation(&s).current().unwrap().state, RoundState::Failed);
    let told = told(&s);
    assert!(told.iter().any(|told| told.contains(LEFT) && told.contains(WHOLE_ORDER)), "{told:?}");
}

// spec: validation-verdicts/rejected-test/a-rejected-test-is-listed-again [unit]
#[test]
fn the_next_round_waits_for_the_rejected_test() {
    for commit in [C1, C2] {
        let mut s = passing_test_validating();
        must(&mut s, node("c"), judged(REVIEW, ValidationKind::Judged, ValidationVerdict::Met));
        must(&mut s, node("c"), of_the_test(ValidationVerdict::Unmet, Some(WHOLE_ORDER)));
        must(&mut s, node("c"), ends_round("The test is too weak"));
        next_stage(&mut s, "i", 4);

        must(&mut s, node("i"), ready_with(commit, vec![item(LEFT, ValidationKind::Check)], &[]));

        let round = validation(&s).current().unwrap();
        assert_eq!((round.number, round.head.as_str()), (2, commit));
        assert_eq!(round.owed().map(|item| item.subject.as_str()).collect::<Vec<_>>(), [LEFT]);
    }
}

// spec: validation-verdicts/rejected-test/a-rejected-test-holds-the-delivery [unit]
#[test]
fn a_rejected_test_holds_the_delivery_although_the_commit_read_clean_before() {
    let mut s = own_passing_test_validating();
    must(&mut s, node("a"), of_the_test(ValidationVerdict::Unmet, Some(WHOLE_ORDER)));
    must(&mut s, node("a"), ends_round("The test is too weak"));

    let refused = exec(&mut s, node("a"), present_unstaged_pr("result-1")).unwrap_err();

    assert_eq!(refused.code, "validation_required");
    assert!(refused.message.contains(LEFT) && refused.message.contains("ready_for_validation") && refused.message.contains("was rejected"), "{}", refused.message);
    assert!(validation(&s).awaits_reading(HEAD), "Alondra reads the commit again before it delivers by itself");
}

// spec: validation-verdicts/rejected-test/judged-good-with-its-reasoning [unit]
#[test]
fn a_rejected_test_is_judged_good_only_with_its_reasoning() {
    for later_round in [true, false] {
        let mut s = own_passing_test_validating();
        must(&mut s, node("a"), of_the_test(ValidationVerdict::Unmet, Some(WHOLE_ORDER)));
        if later_round {
            must(&mut s, node("a"), ends_round("The test is too weak"));
            must(&mut s, node("a"), ready_with(HEAD, vec![item(LEFT, ValidationKind::Check)], &[]));
        }

        let refused = exec(&mut s, node("a"), of_the_test(ValidationVerdict::Met, None)).unwrap_err();
        assert_eq!((refused.code.as_str(), refused.subject.as_deref()), ("invalid_input", Some("reasoning")));
        must(&mut s, node("a"), of_the_test(ValidationVerdict::Met, Some("It now refunds more than what is left")));

        assert_eq!(state_of(&s, LEFT), ValidationState::Met);
        assert!(validation(&s).rejected_tests().is_empty(), "the next round does not list it");
        must(&mut s, node("a"), present_unstaged_pr("result-1"));
        assert_eq!(the(&s, "t").final_presentation, Some("result-1".into()));
        assert_aggregate_rules(&s);
    }
}

// spec: validation-verdicts/rejected-test/a-round-of-an-earlier-version [unit]
#[test]
fn a_round_stored_with_its_tests_pending_waits_only_for_their_pass_in_the_ledger() {
    let validating = || {
        let mut s = implementing();
        must(&mut s, node("b"), Command::RegisterPr { task_id: "t".into(), pr_id: "pr".into(), host: "github.com".into(), repository: "owner/repo".into(),
            number: 1, head: C1.into(), base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None });
        must(&mut s, node("b"), ready_with(C1, vec![item(LEFT, ValidationKind::Check), item(REVIEW, ValidationKind::Judged)], &[]));
        next_stage(&mut s, "c", 3);
        let stored = serde_json::to_value(&s).unwrap();
        assert!(!stored["tasks"]["t"]["validation"].to_string().contains("rejected"), "as 0.3.105 stored it");
        let mut s: DomainState = serde_json::from_value(stored).expect("the state stored by 0.3.105 still reads");
        assert_eq!(state_of(&s, LEFT), ValidationState::Running);
        must(&mut s, node("c"), judged(REVIEW, ValidationKind::Judged, ValidationVerdict::Met));
        s
    };

    let mut passed = validating();
    must(&mut passed, Actor::System, probata_reading(C1, vec![]));
    must(&mut passed, node("c"), present_pr("result-1", C1));

    let mut without = validating();
    must(&mut without, Actor::System, probata_reading(C1, vec![item(LEFT, ValidationKind::Check)]));
    let refused = exec(&mut without, node("c"), present_pr("result-1", C1)).unwrap_err();
    assert_eq!(refused.code, "validation_pending");
    assert!(refused.message.contains(LEFT) && refused.message.contains("spec_run"), "{}", refused.message);
}
