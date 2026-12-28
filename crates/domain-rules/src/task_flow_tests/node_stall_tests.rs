use super::*;

// spec: node-stall/stall/user-goes-on [unit]
#[test]
fn the_user_lets_a_stopped_task_go_on_with_a_note() {
    let (mut s, card) = validator_stopped_past_the_limit();
    let before = runs(&s);
    choose(&mut s, &card, STOPPED_GO_ON, Some("Free space in the build cache first"));
    assert!(matches!(last(&s, "t"), LifecycleRecord::Answered { text: Some(text), .. } if text.contains("Free space in the build cache first")), "{:?}", last(&s, "t"));
    assert!(!s.lifecycle_of(&"t".into()).unwrap().pending_inputs().is_empty(), "the validator starts again with the note");
    assert_eq!((the(&s, "t").stages.role(), runs(&s)), (Some(ExecutionRole::Validator), before), "the stage it was in");
    assert_eq!(the(&s, "t").stalls, 0, "its count of stops starts again");
}

// spec: node-stall/stall/user-reviews-as-is [unit]
#[test]
fn the_user_reviews_the_pull_request_of_a_stopped_task_as_it_is() {
    let (mut s, card) = validator_stopped_past_the_limit();
    choose(&mut s, &card, STOPPED_REVIEW_AS_IS, None);
    assert_eq!(the(&s, "t").open_pr, Some(OpenPrPending::Deliver { result: Some(NOT_VALIDATED_RESULT.into()), unvalidated: true }));
    must(&mut s, Actor::System, Command::SettleOpenPr { task_id: "t".into(), status: OpenPrStatus {
        state: PrState::Open, head: PR_HEAD.into(), base: "main".into(), mergeable: PrMergeable::Clean, checks: PrChecks::Passed } });
    assert_eq!(delivery_cards(&s), 1, "the delivery card reaches the user");
    let delivery = s.interactions.values().find(|i| i.system_card == Some(SystemCard::OpenPrDelivery)).unwrap();
    assert!(delivery.card.content.as_ref().is_some_and(|content| content.body.contains("was not validated")), "{:?}", delivery.card.content);
    assert_eq!(the(&s, "t").stages.handover, None, "no validator starts");
}

// spec: node-stall/stall/user-cancels [unit]
#[test]
fn the_user_cancels_a_stopped_task_from_its_card() {
    let (mut s, card) = validator_stopped_past_the_limit();
    choose(&mut s, &card, STOPPED_CANCEL, None);
    closes_the_pr(&s);
}

// spec: node-stall/stall/wake-names-unpresented-pr [unit]
#[test]
fn a_node_that_registered_its_pull_request_and_stopped_is_told_to_present_it() {
    let mut s = with_pr();
    must(&mut s, Actor::System, Command::RecordTurnBoundary { task_id: "t".into(), generation: 1, turn: "turn-1".into(), failure: None, failed: None });
    let LifecycleRecord::TurnEnded { wake: Some(_), text: Some(text), .. } = last(&s, "t") else { panic!("woken: {:?}", last(&s, "t")) };
    assert!(text.contains("Your pull request example/repo#7 is open and not presented: present it with present_result, or ask the user with ask."), "{text}");
    assert!(!s.interactions.values().any(is_stall_case), "no stall case is opened");
}

// spec: node-stall/stall/wake-names-missing-validation [unit]
#[test]
fn a_validator_that_stopped_before_recording_is_told_to_record_its_results() {
    let (mut s, turn) = validator_with_nothing_waiting();
    must(&mut s, Actor::System, Command::RecordTurnBoundary { task_id: "t".into(), generation: 3, turn, failure: None, failed: None });
    let LifecycleRecord::TurnEnded { wake: Some(_), text: Some(text), .. } = last(&s, "t") else { panic!("woken: {:?}", last(&s, "t")) };
    assert!(text.contains("You validate round 1 of task t and have recorded no result: record each one with record_validation, then deliver or send the work back with end_validation."), "{text}");
}

// spec: node-stall/stall/wake-ignores-what-the-node-wrote [unit]
#[test]
fn the_wake_depends_on_the_tasks_state_alone() {
    let wake = |said: &str| {
        let mut s = with_pr();
        must(&mut s, Actor::System, Command::RecordLastWords { agent_id: "a".into(), text: said.into() });
        must(&mut s, Actor::System, Command::RecordTurnBoundary { task_id: "t".into(), generation: 1, turn: "turn-1".into(), failure: None, failed: None });
        let LifecycleRecord::TurnEnded { text: Some(text), .. } = last(&s, "t") else { panic!("woken: {:?}", last(&s, "t")) };
        text
    };
    assert_eq!(wake("I am done, everything is delivered"), wake("The disk is full and nothing runs"));
}

// spec: node-stall/stall/short-disk-wakes-at-once [unit]
#[test]
fn a_validator_whose_turn_ends_while_the_disk_is_short_is_woken_at_once_and_counted() {
    let s = validator_stopped_with_a_short_disk();
    let text = woken_with(&s);
    assert!(s.disk_short, "the disk is still short");
    assert!(text.contains("You validate round 1 of task t and have recorded no result"), "{text}");
    assert!(text.lines().any(|line| line == "The disk has less room than one more build needs. If that stopped you, call wait_for_machine with resource disk and end your turn. If you wait for the user, send them a card: they do not read what you write here."), "{text}");
    let lifecycle = s.lifecycle_of(&"t".into()).unwrap();
    assert_eq!((lifecycle.pending_inputs().len(), lifecycle.empty_turns()), (1, 1), "the wake waits to reach it and the stop is counted");
    assert_ne!(the(&s, "t").running_reason, Some(RunningReason::Disk));
}

// spec: node-stall/stall/room-leaves-out-the-disk-line [unit]
#[test]
fn with_room_on_the_disk_the_wake_does_not_mention_it() {
    let (mut s, turn) = validator_with_nothing_waiting();
    must(&mut s, Actor::System, Command::RecordDiskRoom { short: true });
    must(&mut s, Actor::System, Command::RecordDiskRoom { short: false });
    must(&mut s, Actor::System, Command::RecordTurnBoundary { task_id: "t".into(), generation: 3, turn, failure: None, failed: None });
    let text = woken_with(&s);
    assert!(!text.lines().any(|line| line.starts_with("The disk has less room")), "{text}");
}

// spec: node-stall/stall/short-disk-reaches-the-orchestrator [unit]
#[test]
fn a_node_that_keeps_stopping_while_the_disk_is_short_reaches_the_orchestrator() {
    let (mut s, turn) = validator_with_nothing_waiting();
    must(&mut s, Actor::System, Command::RecordDiskRoom { short: true });
    let case = stall(&mut s, 3, &turn);
    assert!(s.disk_short && s.open(&s.interactions[&case]));
    let wakes = s.lifecycle_journal[&TaskId::from("t")].iter()
        .filter(|record| matches!(record, LifecycleRecord::TurnEnded { text: Some(text), .. } if text.contains(SHORT_DISK_WAKE))).count();
    assert_eq!(wakes, usize::from(alondra_domain::EMPTY_TURN_WAKES));
}

// spec: node-stall/stall/wake-names-plan-sent-back [unit]
#[test]
fn a_node_whose_plan_was_sent_back_and_stopped_is_told_to_present_it_again() {
    let mut s = unstaged();
    start_turn(&mut s, 1, "turn-a");
    must(&mut s, Actor::System, plan_card());
    answer(&mut s, plan_id(), Hold::REQUEST_CHANGES, Some("Write it to a file first")).unwrap();
    must(&mut s, Actor::System, Command::RecordDecisionSettled { task_id: "t".into(), generation: 1, epoch: 7 });
    assert_eq!(s.empty_turn(&"t".into()), EmptyTurn::PlanSentBack);
    must(&mut s, Actor::System, Command::RecordTurnBoundary { task_id: "t".into(), generation: 1, turn: "turn-a".into(), failure: None, failed: None });
    let text = woken_with(&s);
    assert!(text.contains("The user sent your plan back with changes and has no new one in front of them: present it again through plan mode, or ask for what you need with ask."), "{text}");
    assert!(!s.interactions.values().any(is_stall_case), "no stall case is opened");
}

/// What 0.3.104 recorded when a turn ended empty with the disk short: a wait for the machine.
// spec: node-stall/stall/stored-assumed-disk-wait [unit]
#[test]
fn a_node_an_older_version_left_waiting_for_the_disk_by_assumption_is_woken_once() {
    let mut value = serde_json::to_value(validator_stopped_with_a_short_disk()).unwrap();
    let journal = value["lifecycle_journal"]["t"].as_array_mut().expect("the journal of the task");
    let ended = journal.last_mut().unwrap().as_object_mut().unwrap();
    let ended = if ended.contains_key("data") { ended["data"].as_object_mut().unwrap() } else { ended };
    ended.remove("wake");
    ended.remove("text");
    ended.insert("awaits".into(), serde_json::json!({ "on": "machine" }));
    let mut s: DomainState = serde_json::from_value(value).unwrap();
    s.derive_loaded_states();
    assert_eq!(s.lifecycle_of(&"t".into()).unwrap().awaits(), Some(&alondra_domain::Await::Machine));
    for _ in 0..3 {
        must(&mut s, Actor::System, Command::RecordDiskRoom { short: true });
    }
    let woken: Vec<String> = s.lifecycle_journal[&TaskId::from("t")].iter()
        .filter_map(|record| match record { LifecycleRecord::AwaitEnded { wake: Some(_), text, .. } => text.clone(), _ => None }).collect();
    assert_eq!(woken.len(), 1, "{woken:?}");
    assert!(woken[0].contains("You validate round 1 of task t"), "{woken:?}");
    assert_eq!(s.lifecycle_of(&"t".into()).unwrap().pending_inputs().len(), 1);
}

// spec: node-stall/stall/delivered-node-owing-nothing-is-not-paused [unit]
#[test]
fn a_node_that_delivered_and_ends_its_turn_is_not_paused_for_the_disk() {
    let mut s = delivered_staged_mid_turn();
    must(&mut s, Actor::System, Command::RecordDiskRoom { short: true });
    must(&mut s, Actor::System, Command::RecordTurnBoundary { task_id: "t".into(), generation: 3, turn: "turn-v".into(), failure: None, failed: None });
    assert!(matches!(last(&s, "t"), LifecycleRecord::TurnEnded { awaits: None, .. }), "the delivered node waits for no room: {:?}", last(&s, "t"));
    let pending = s.lifecycle_of(&"t".into()).unwrap().pending_inputs().len();
    must(&mut s, Actor::System, Command::RecordDiskRoom { short: false });
    assert!(!matches!(last(&s, "t"), LifecycleRecord::Told { text: Some(text), .. } if text == DISK_ROOM_AGAIN), "{:?}", last(&s, "t"));
    assert_eq!(s.lifecycle_of(&"t".into()).unwrap().pending_inputs().len(), pending, "nobody is told the disk has room");
}

// spec: node-stall/stall/delivery-owing-work-is-woken [unit]
#[test]
fn a_delivery_the_user_sent_back_is_woken_when_its_turn_ends_while_the_disk_is_short() {
    let mut s = world();
    sdk_turn(&mut s, "t", "a");
    deliver(&mut s, "t", "a", "result");
    must(&mut s, Actor::System, Command::RecordTurnBoundary { task_id: "t".into(), generation: 1, turn: "turn-1".into(), failure: None, failed: None });
    let instruction = Instruction::Changes;
    must(&mut s, user(), Command::SubmitFeedback { merge_failure: None, attachments: vec![], presentation_id: "result".into(),
        targets: vec![DeliveryTarget::Text { text: "Done".into() }], body: "Pass the MCP variables too".into(), instruction });
    must(&mut s, Actor::System, Command::TellNode { task_id: "t".into(), text: instruction.message("Pass the MCP variables too"), from_user: false, answers: None });
    start_turn(&mut s, 1, "turn-2");
    must(&mut s, Actor::System, Command::RecordDiskRoom { short: true });
    must(&mut s, Actor::System, Command::RecordTurnBoundary { task_id: "t".into(), generation: 1, turn: "turn-2".into(), failure: None, failed: None });
    let lifecycle = s.lifecycle_of(&"t".into()).unwrap();
    assert!(s.disk_short && lifecycle.awaits().is_none(), "{:?}", last(&s, "t"));
    assert_eq!((lifecycle.pending_inputs().len(), lifecycle.empty_turns()), (1, 1), "it is woken and the stop is counted: {:?}", last(&s, "t"));
    assert_aggregate_rules(&s);
}

// spec: node-stall/stall/wake-names-own-missing-validation [unit]
#[test]
fn the_agent_of_a_task_without_stages_that_stopped_before_recording_its_own_round_is_told_to_record_it() {
    let mut s = approved();
    must(&mut s, node("a"), ready());
    end_empty(&mut s, 1);
    assert!(wake_text(&s).contains("You validate round 1 of task t and have recorded no result: record each one with record_validation, then deliver or send the work back with end_validation."), "{}", wake_text(&s));
    assert!(!s.interactions.values().any(is_stall_case), "no stall case is opened");
}
