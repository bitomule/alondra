use super::*;

// spec: task-cancel/cancel/cancel-in-validation [unit]
#[test]
fn the_orchestrators_cancel_of_a_staged_task_in_validation_ends_it_and_closes_its_pull_request() {
    let mut s = in_validation();
    let cards = user_cards(&s);
    let outcome = cancel_t(&mut s).unwrap();
    closes_the_pr(&s);
    assert!(outcome.effect.iter().any(|line| line == CLOSED_LINE), "{:?}", outcome.effect);
    assert!(the(&s, "t").wrap_up.close_cancelled, "Alondra closes the validator's node");
    assert!(outcome.effects.iter().any(|effect| matches!(effect, DomainEffect::NotifyAgent { agent_id, .. } if agent_id.0 == "c")), "{:?}", outcome.effects);
    assert_eq!(the(&s, "t").stages.handover, None, "no validator is owed");
    assert_eq!(user_cards(&s), cards, "no card reaches the user");
}

// spec: task-cancel/cancel/validated-pr-closed [unit]
#[test]
fn an_open_pull_request_already_validated_is_closed_and_never_delivered_by_a_cancel() {
    let mut s = validated();
    cancel_t(&mut s).unwrap();
    closes_the_pr(&s);
    assert_eq!(delivery_cards(&s), 0);
}

// spec: task-cancel/cancel/owed-change-dropped [unit]
#[test]
fn a_cancel_drops_the_change_of_role_the_task_owes_or_started() {
    for started in [false, true] {
        let mut s = owes_validator();
        if started {
            begin(&mut s, "stage-3").unwrap();
        }
        let before = runs(&s);
        cancel_t(&mut s).unwrap();
        let t = the(&s, "t");
        assert_eq!((t.stages.handover, t.pending_selection), (None, None), "started: {started}");
        assert_eq!(begin(&mut s, "stage-4").unwrap_err().code, "task_ending", "Alondra starts no change of role");
        assert_eq!(runs(&s), before);
    }
}

// spec: task-cancel/cancel/second-cancel-refused [unit]
#[test]
fn a_second_cancel_while_the_node_closes_is_refused_and_changes_nothing() {
    let mut s = in_validation();
    cancel_t(&mut s).unwrap();
    let cancelled = s.clone();
    assert_eq!(cancel_t(&mut s).unwrap_err().code, "task_not_active");
    assert_eq!(s, cancelled);
}

// spec: task-cancel/cancel/delivered-pr-refused [unit]
#[test]
fn a_cancel_of_a_task_whose_pull_request_waits_for_the_user_is_refused() {
    let mut s = delivered_staged();
    let delivered = s.clone();
    assert_eq!(cancel_t(&mut s).unwrap_err().code, "open_pr_delivered");
    assert_eq!(s, delivered);
}

// spec: task-cancel/cancel/unanswered-user-message-refused [unit]
#[test]
fn a_cancel_with_a_message_of_the_user_unanswered_is_refused() {
    let mut s = in_validation();
    must(&mut s, Actor::System, Command::TellNode { task_id: "t".into(), text: "Check the partial refunds too".into(), from_user: true, answers: None });
    let told = s.clone();
    assert_eq!(cancel_t(&mut s).unwrap_err().code, "pending_user_message");
    assert_eq!(s, told, "no change of role is owed that was not before");
}

// spec: task-cancel/cancel/stored-delivery-cancelled [unit]
#[test]
fn a_close_an_older_version_left_delivering_is_cancelled() {
    let mut s = in_validation();
    s.tasks.get_mut(&TaskId::from("t")).unwrap().open_pr = Some(OpenPrPending::Deliver { result: Some("The validator was closed".into()), unvalidated: false });
    let stored = serde_json::to_value(&s).unwrap();
    let mut read: DomainState = serde_json::from_value(stored).expect("the state stored by 0.3.72 still reads");
    cancel_t(&mut read).unwrap();
    closes_the_pr(&read);
}

// spec: task-cancel/cancel/stall-close-in-validation [unit]
#[test]
fn closing_the_case_of_a_stopped_validator_is_refused_and_changes_nothing() {
    let mut s = in_validation();
    let case = stall(&mut s, 3, "turn-v");
    let before = s.clone();
    let refused = exec(&mut s, orchestrator(), Command::SettleStall { case_id: case.clone(), task_id: "t".into(),
        outcome: StallOutcome::Close { result: "The validator cannot run the suites".into() } }).unwrap_err();
    assert_eq!(refused.code, "stall_never_closes");
    assert!(refused.message.contains("cancel_task"), "it says a task is cancelled on purpose: {}", refused.message);
    assert_eq!(s, before, "the task, its pull request and the case are unchanged");
}

// spec: task-cancel/cancel/alondra-closes-past-limit [unit]
#[test]
fn past_the_limit_of_stops_alondra_cancels_nothing_and_the_task_waits_for_the_user() {
    let (s, card) = validator_stopped_past_the_limit();
    let t = the(&s, "t");
    assert!(!t.over() && t.ending.is_none(), "the task is not cancelled");
    assert_eq!((t.open_pr.clone(), t.final_presentation.clone(), delivery_cards(&s)), (None, None, 0), "the pull request is neither closed nor delivered");
    assert_eq!(s.pull_requests[&PrId::from(PR)].state, PrState::Open);
    assert!(s.host_releasable(&"t".into()), "the validator rests on the card, so its host ends");
    assert_eq!((t.stages.handover.clone(), t.pending_selection.clone()), (None, None), "no change of role is owed and no new agent starts");
    assert_eq!(s.interactions.values().filter(|i| i.recipient == Recipient::User && s.open(i)).map(|i| i.id.clone()).collect::<Vec<_>>(), [card.clone()],
        "one card for the user");
    assert_eq!(options(&s, &card), [STOPPED_GO_ON, STOPPED_REVIEW_AS_IS, STOPPED_CANCEL]);
    let body = &s.interactions[&card].card.content.as_ref().expect("what it lacks").body;
    assert!(body.contains("has recorded no result") && body.contains(LAST_WORDS), "{body}");

    let mut stored = in_validation();
    let case = stall(&mut stored, 3, "turn-v");
    stored.tasks.get_mut(&TaskId::from("t")).unwrap().stalls = STALL_ATTEMPTS + 1;
    must(&mut stored, Actor::System, Command::SettleStall { case_id: case.clone(), task_id: "t".into(), outcome: StallOutcome::Unsettled });
    assert!(matches!(last(&stored, "t"), LifecycleRecord::Answered { text: Some(text), .. } if text == UNSETTLED_INSTRUCT),
        "a case an older version opened past the limit cancels nothing either: the node goes on, and its next stop waits for the user");
    assert!(!the(&stored, "t").over() && the(&stored, "t").open_pr.is_none());
}

// spec: task-cancel/cancel/stall-close-after-delivery [unit]
#[test]
fn a_node_that_stops_past_the_limit_while_its_delivery_waits_leaves_that_card_alone() {
    let mut s = delivered_staged();
    let delivery = the(&s, "t").final_presentation.clone().expect("the delivery card");
    must(&mut s, Actor::System, Command::TellNode { task_id: "t".into(), text: "Check the base of your pull request".into(), from_user: true, answers: None });
    start_turn(&mut s, 3, "turn-d");
    s.tasks.get_mut(&TaskId::from("t")).unwrap().stalls = STALL_ATTEMPTS;
    let cards = user_cards(&s);
    let case = stall(&mut s, 3, "turn-d");
    must(&mut s, Actor::System, Command::SettleStall { case_id: case.clone(), task_id: "t".into(), outcome: StallOutcome::Unsettled });
    assert!(!s.open(&s.interactions[&case]), "Alondra settled its last case");
    let t = the(&s, "t");
    assert_eq!((t.ending, t.open_pr.clone(), t.final_presentation.as_ref()), (None, None, Some(&delivery)));
    assert!(s.open(&s.interactions[&delivery]), "the delivery still waits for the user");
    assert_eq!(user_cards(&s), cards, "no other card is raised");
}
