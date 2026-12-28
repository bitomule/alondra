use super::*;

// spec: spec-decisions/approval-notice/approved-told-after-write [unit]
// spec: spec-decisions/approval-notice/approved-told-after-write-2 [unit]
#[test]
fn a_change_approved_while_the_implementer_works_is_told_once_its_files_are_written() {
    let (mut s, card) = drafted_change();
    handover_started(&mut s);
    admit(&mut s, "d", 4);
    let before = told(&s).len();
    answer(&mut s, card, APPROVE, Some("Yes, refuse zero")).unwrap();
    assert_eq!(told(&s).len(), before, "nothing is told before the file is written");
    write_due(&mut s);
    let said = told(&s)[before..].to_vec();
    assert_eq!(said.len(), 1, "one message: {said:?}");
    assert!(said[0].contains(ZERO), "{}", said[0]);
    assert!(said[0].contains("Yes, refuse zero") && said[0].contains(PARTIAL_PATH) && said[0].contains("Commit them exactly as they are"), "{}", said[0]);
}

// spec: spec-decisions/approval-notice/approved-after-handover-started [unit]
#[test]
fn a_change_approved_once_its_change_of_role_started_reaches_the_new_implementer_once() {
    let (mut s, card) = drafted_change();
    handover_started(&mut s);
    let before = told(&s).len();
    answer(&mut s, card, APPROVE, Some("Yes, refuse zero")).unwrap();
    write_due(&mut s);
    let said = told(&s)[before..].to_vec();
    assert_eq!(said.len(), 1, "one message: {said:?}");
    assert!(said[0].contains(ZERO), "{}", said[0]);
    assert!(said[0].contains(PARTIAL_PATH) && said[0].contains("Commit them exactly as they are"), "{}", said[0]);
    admit(&mut s, "d", 4);
    let input = s.lifecycle_journal[&TaskId::from("t")].iter().find_map(|record| match record {
        LifecycleRecord::Told { input, text: Some(text), .. } if text.contains(ZERO) => Some(input.clone()),
        _ => None,
    }).unwrap();
    let lifecycle = s.lifecycle_of(&"t".into()).unwrap();
    assert!(lifecycle.pending_inputs().iter().any(|pending| pending.as_str() == input), "the message waits for the new implementer: {:?}", lifecycle.pending_inputs());
}

// spec: spec-decisions/approval-notice/approved-before-handover-started [unit]
#[test]
fn a_change_approved_before_its_change_of_role_starts_is_told_by_the_packet_alone() {
    let (mut s, card) = drafted_change();
    let before = told(&s).len();
    answer(&mut s, card, APPROVE, Some("Yes, refuse zero")).unwrap();
    write_due(&mut s);
    assert_eq!(told(&s).len(), before, "no message: the packet of the new implementer says it");
    let specs = the(&s, "t").specs;
    let amendment = specs.amendment("a1").unwrap();
    assert_eq!((amendment.state, amendment.words.as_deref()), (AmendmentState::Approved, Some("Yes, refuse zero")), "the packet reads it approved with the user's words");
    assert!(amendment.files.contains_key(PARTIAL_PATH) && specs.approved.unwrap().unwritten.is_empty(), "and its file written");
}

// spec: spec-decisions/approval-notice/rejected-told-once [unit]
#[test]
fn a_change_rejected_while_the_implementer_works_is_told_once_with_the_users_words() {
    let (mut s, card) = drafted_change();
    handover_started(&mut s);
    admit(&mut s, "d", 4);
    answer(&mut s, card, REJECT, Some("Zero never happens")).unwrap();
    let said = told_with(&s, "Zero never happens");
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].contains("not made"), "{}", said[0]);
    assert!(the(&s, "t").specs.due().is_empty(), "nothing is owed to the worktree");
}

// spec: spec-decisions/approval-notice/rejected-after-handover-started [unit]
#[test]
fn a_change_rejected_once_its_change_of_role_started_reaches_the_new_implementer_once() {
    let (mut s, card) = drafted_change();
    handover_started(&mut s);
    answer(&mut s, card, REJECT, Some("Zero never happens")).unwrap();
    assert_eq!(told_with(&s, "Zero never happens").len(), 1, "{:?}", told(&s));
    let (mut before, card) = drafted_change();
    answer(&mut before, card, REJECT, Some("Zero never happens")).unwrap();
    assert_eq!(told_with(&before, "Zero never happens"), Vec::<String>::new(), "before the change of role starts, its packet says it");
}

// spec: spec-decisions/approval-notice/decision-after-handover-started [unit]
#[test]
fn a_lasting_decision_accepted_once_a_change_of_role_started_reaches_the_new_implementer_once() {
    let (mut s, _) = drafted_change();
    let base = Mem::project();
    let fields = DecisionFields { id: "keep-refunds".into(), title: "Refunds stay simple".into(), context: "c".into(), decision: "d".into(), consequences: "e".into(), confirmation: "f".into(), supersedes: vec![] };
    let dirs = specs::check(&base, &SpecFiles::new(), &specs::NoImages).dirs;
    let files = specs::decision_files(&fields, "2026-12-01", &dirs, &base).unwrap();
    let check = specs::check(&base, &files, &specs::NoImages);
    must(&mut s, node("c"), Command::ProposeDecision { task_id: "t".into(), decision: fields, files, check, summary: crate::specs_tests::plain_summary() });
    let card = the(&s, "t").specs.proposed_decisions[0].card.clone();
    handover_started(&mut s);
    let before = told(&s).len();
    answer(&mut s, card, APPROVE, Some("Yes, keep them simple")).unwrap();
    assert_eq!(told(&s).len(), before, "nothing is told before the file is written");
    write_due(&mut s);
    let said = told(&s)[before..].to_vec();
    assert_eq!(said.len(), 1, "one message: {said:?}");
    assert!(said[0].contains("Refunds stay simple"), "{}", said[0]);
    assert!(said[0].contains("Yes, keep them simple") && said[0].contains("docs/decisions/keep-refunds.md") && said[0].contains("Commit them exactly as they are"), "{}", said[0]);
}

// spec: spec-decisions/approval-notice/plan-approved-during-turn [unit]
// spec: spec-decisions/approval-notice/plan-approved-during-turn-2 [unit]
#[test]
fn a_plan_with_specs_approved_during_the_turn_of_a_task_without_stages_is_told_once_written() {
    let mut s = proposed();
    let before = told(&s).len();
    answer(&mut s, plan_id(), Hold::APPROVE, None).unwrap();
    must(&mut s, Actor::System, Command::RecordDecisionSettled { task_id: "t".into(), generation: 1, epoch: 7 });
    assert_eq!(told(&s).len(), before, "nothing is told before the specs are written");
    write_due(&mut s);
    let said = told(&s)[before..].to_vec();
    assert_eq!(said.len(), 1, "one message: {said:?}");
    assert!(said[0].contains(REFUNDS_PATH), "{}", said[0]);
    assert!(said[0].contains("Commit them exactly as they are"), "{}", said[0]);
}

// spec: spec-decisions/approval-notice/refused-while-unwritten [unit]
#[test]
fn validation_and_a_new_change_wait_until_the_approved_files_are_written() {
    let mut s = proposed();
    answer(&mut s, plan_id(), Hold::APPROVE, None).unwrap();
    for command in [ready(), Command::RequestSpecChange { task_id: "t".into(), reason: "Refunds also return the shipping".into() }] {
        let refused = exec(&mut s, node("a"), command).unwrap_err();
        assert_eq!(refused.code, "specs_unwritten");
        assert!(refused.message.contains(REFUNDS_PATH) && refused.message.contains("End your turn") && refused.message.contains("commit them"), "{}", refused.message);
    }
    write_due(&mut s);
    must(&mut s, node("a"), ready());
}

// spec: spec-decisions/spec-decision-wait/waits-for-the-user [unit]
#[test]
fn the_agent_of_a_task_without_stages_that_ends_its_turn_after_drafting_a_change_of_its_specs_waits_for_the_user() {
    let mut s = amending();
    let ended = turn(&mut s, 1, "turn-1");
    waits_for(&s, &ended, &amendment_card());
}

// spec: spec-decisions/spec-decision-wait/waits-for-the-user [unit]
#[test]
fn an_implementer_that_ends_its_turn_while_the_change_its_author_drafted_waits_for_the_user_waits_for_it() {
    let mut s = asked_for_a_change();
    draft(&mut s);
    begin(&mut s, "stage-3").unwrap();
    must(&mut s, Actor::System, Command::RecordHostEnded { task_id: "t".into(), generation: 3, resumes: false, ended_work: vec![], by_alondra: true, end: None });
    admit(&mut s, "d", 4);
    let ended = turn(&mut s, 4, "turn-1");
    waits_for(&s, &ended, &amendment_card());
}

// spec: spec-decisions/spec-decision-wait/author-hands-over [unit]
#[test]
fn the_author_that_ends_its_turn_after_drafting_the_change_hands_the_task_over_without_being_woken() {
    let mut s = asked_for_a_change();
    start_turn_with_every_input(&mut s, 3, "turn-1");
    draft(&mut s);
    let ended = end_turn(&mut s, 3, "turn-1");
    assert!(matches!(last(&s, "t"), LifecycleRecord::TurnEnded { wake: None, .. }), "{:?}", last(&s, "t"));
    assert!(stall_cases(&s).is_empty() && !ended.effects.iter().any(|e| matches!(e, DomainEffect::NotifyOrchestrator { .. })), "no case for the orchestrator");
    assert!(told(&s).last().is_some_and(|text| *text == stage_input(ExecutionRole::Implementer)), "only the implementer's input waits, never a reminder: {:?}", told(&s));
    assert_eq!(lifecycle(&s).pending_inputs().len(), 1, "nothing else waits for the author");
    assert_eq!(lifecycle(&s).awaits(), None, "the implementer's input waits for the next stage, so the author's turn records no wait of its own");
    assert_eq!(s.open_spec_decision(&"t".into()), Some(&amendment_card()), "the change's card is what the task waits for");
    assert_eq!(the(&s, "t").state, TaskState::NeedsYou, "the task reads as waiting for the user");
    begin(&mut s, "stage-3").unwrap();
    must(&mut s, Actor::System, Command::RecordHostEnded { task_id: "t".into(), generation: 3, resumes: false, ended_work: vec![], by_alondra: true, end: None });
    assert_eq!(the(&s, "t").state, TaskState::NeedsYou, "the handover closes the author's host and the task still waits for the user");
    assert_aggregate_rules(&s);
}

// spec: spec-decisions/spec-decision-wait/waits-for-the-user [unit]
#[test]
fn the_agent_that_ends_its_turn_after_proposing_a_decision_waits_for_the_user() {
    let mut s = approved();
    register_pr(&mut s, "a");
    let base = Mem::project();
    let fields = DecisionFields { id: "refunds-in-euros".into(), title: "Refunds are paid in euros".into(), context: "c".into(), decision: "d".into(), consequences: "e".into(), confirmation: "f".into(), supersedes: vec![] };
    let dirs = specs::check(&base, &SpecFiles::new(), &specs::NoImages).dirs;
    let files = specs::decision_files(&fields, "2026-12-01", &dirs, &base).unwrap();
    let check = specs::check(&base, &files, &specs::NoImages);
    must(&mut s, node("a"), Command::ProposeDecision { task_id: "t".into(), decision: fields, files, check, summary: crate::specs_tests::plain_summary() });
    let card = the(&s, "t").specs.proposed_decisions[0].card.clone();
    let ended = turn(&mut s, 1, "turn-1");
    waits_for(&s, &ended, &card);
}

// spec: spec-decisions/spec-decision-wait/waits-for-the-user [unit]
#[test]
fn the_agent_that_ends_its_turn_after_its_validation_ran_out_waits_for_the_user() {
    let mut s = approved();
    register_pr(&mut s, "a");
    for round in 0..crate::validation::MAX_VALIDATION_ROUNDS {
        if round == 2 {
            must(&mut s, node("a"), blocking_question("q-refund", false));
            answer(&mut s, "q-refund".into(), "ok", Some("Keep the full refund")).unwrap();
        }
        must(&mut s, node("a"), ready());
        must(&mut s, node("a"), record(ValidationVerdict::Unmet));
        must(&mut s, node("a"), Command::EndValidation { task_id: "t".into(), findings: "A full refund still pays 30 EUR".into() });
    }
    let card = the(&s, "t").validation.exhausted.clone().expect("the user decides how the task goes on");
    let ended = turn(&mut s, 1, "turn-1");
    waits_for(&s, &ended, &card);
}

// spec: spec-decisions/spec-decision-wait/decided-goes-on [unit]
#[test]
fn the_rejection_reaches_the_agent_and_it_goes_on_with_its_margin_back() {
    let mut s = waiting();
    s.tasks.get_mut(&TaskId::from("t")).unwrap().stalls = 2;
    answer(&mut s, amendment_card(), crate::spec_card::REJECT, Some("Shipping is never refunded")).unwrap();
    goes_on(&s, "Shipping is never refunded");
    assert!(told(&s).last().unwrap().contains("not made"), "{:?}", told(&s));
    assert_eq!(the(&s, "t").stalls, 0);
}

// spec: spec-decisions/spec-decision-wait/decided-goes-on [unit]
#[test]
fn the_approval_reaches_the_agent_once_its_files_are_written_and_it_goes_on_with_its_margin_back() {
    let mut s = waiting();
    s.tasks.get_mut(&TaskId::from("t")).unwrap().stalls = 2;
    let before = told(&s).len();
    answer(&mut s, amendment_card(), crate::spec_card::APPROVE, None).unwrap();
    assert_eq!(the(&s, "t").stalls, 0);
    assert!(!told(&s)[before..].iter().any(|text| text.contains("Commit them")), "nothing to commit before Alondra writes the files: {:?}", told(&s));
    let due = the(&s, "t").specs.due();
    must(&mut s, Actor::System, Command::RecordSpecsWritten { task_id: "t".into(), written: due.iter().map(|(path, text)| (path.clone(), specs::fingerprint(text.as_ref()))).collect() });
    goes_on(&s, "Commit them");
}

// spec: spec-decisions/spec-decision-wait/refused-at-origin [unit]
// spec: spec-decisions/spec-decision-wait/refused-at-origin-2 [unit]
// spec: spec-decisions/spec-decision-wait/refused-at-origin-3 [unit]
#[test]
fn while_a_change_of_the_specs_waits_no_second_card_is_sent_for_that_wait() {
    let mut s = amending();
    let cards = s.interactions.len();
    let refused = exec(&mut s, node("a"), blocking_question("again", true)).unwrap_err();
    assert_eq!(refused.code, "spec_decision_open");
    assert!(refused.message.contains("already waits for the user's decision on its specs") && refused.message.contains("blocking false"), "{}", refused.message);
    let action = Command::RequestAction {
        attachments: vec![], interaction_id: "do".into(), scope: Scope::Task { task_id: "t".into() }, recipient: Recipient::User,
        body: "Approve the change".into(), blocking: true, options: vec![QuestionOption { id: "done".into(), label: "Done".into(), description: None }],
        card: CardSpec { verify: Some("The card is answered".into()), ..CardSpec::new(CardKind::Do, "Approve the change of the specs").why("The task waits for it") },
    };
    assert_eq!(exec(&mut s, node("a"), action).unwrap_err().code, "spec_decision_open");
    let refused = exec(&mut s, orchestrator(), problem("closing")).unwrap_err();
    assert_eq!(refused.code, "spec_decision_open");
    assert!(refused.message.contains("not stopped"), "{}", refused.message);
    assert_eq!(s.interactions.len(), cards, "nothing reaches the user");
    must(&mut s, node("a"), blocking_question("other", false));
    assert!(s.open(&s.interactions[&InteractionId::from("other")]), "a question that does not block reaches the user as usual");
    assert!(s.interactions.values().all(|i| !i.withdrawn), "no card about the task is withdrawn");
    answer(&mut s, amendment_card(), crate::spec_card::REJECT, None).unwrap();
    must(&mut s, node("a"), blocking_question("after", true));
    must(&mut s, orchestrator(), problem("later"));
}

// spec: spec-decisions/spec-decision-wait/withdrawn-lapses [unit]
#[test]
fn a_card_on_the_specs_withdrawn_unanswered_wakes_the_agent_as_an_empty_turn() {
    let mut s = waiting();
    s.retire(&amendment_card());
    must(&mut s, Actor::System, Command::RecordSpecSettings { task_id: "t".into(), problem: None });
    let LifecycleRecord::AwaitEnded { wake: Some(_), text: Some(text), stalled: true, .. } = last(&s, "t") else { panic!("the agent is woken: {:?}", last(&s, "t")) };
    assert_eq!(text, EmptyTurn::UnpresentedPr { pr: "example/repo#7".into() }.wake_text());
    assert_eq!(lifecycle(&s).awaits(), None);
}

// spec: spec-decisions/spec-decision-wait/stored-duplicate [unit]
// spec: spec-decisions/spec-decision-wait/stored-duplicate-2 [unit]
#[test]
fn a_task_that_already_holds_a_question_repeating_the_wait_waits_and_goes_on_once_the_user_decides() {
    let mut s = approved();
    register_pr(&mut s, "a");
    must(&mut s, node("a"), blocking_question("again", true));
    amend(&mut s);
    let card = amendment_card();
    let ended = turn(&mut s, 1, "turn-1");
    assert!(matches!(last(&s, "t"), LifecycleRecord::TurnEnded { wake: None, awaits: Some(_), .. }), "{:?}", last(&s, "t"));
    assert!(stall_cases(&s).is_empty() && !ended.effects.iter().any(|e| matches!(e, DomainEffect::NotifyOrchestrator { .. })));
    assert_eq!(the(&s, "t").state, TaskState::NeedsYou);
    assert!(s.open(&s.interactions[&card]) && s.open(&s.interactions[&InteractionId::from("again")]), "both stay open");
    answer(&mut s, card, crate::spec_card::REJECT, Some("Shipping is never refunded")).unwrap();
    goes_on(&s, "Shipping is never refunded");
    assert!(s.open(&s.interactions[&InteractionId::from("again")]), "nothing is withdrawn");
}

// spec: spec-decisions/spec-decision-wait/no-delivery-while-waiting [unit]
// spec: spec-decisions/spec-decision-wait/no-delivery-while-waiting-2 [unit]
#[test]
fn while_a_change_of_the_specs_waits_its_open_pull_request_is_neither_delivered_nor_sent_back() {
    let mut s = waiting();
    must(&mut s, Actor::System, covering(HEAD, true, vec![], 0, vec![alondra_domain_model::SpecFileChange { path: REFUNDS_PATH.into(), approved: false, missing: false }]));
    let cards = s.interactions.len();

    let refused = exec(&mut s, node("a"), present_pull_request("result-1", PR, HEAD)).unwrap_err();
    assert_eq!(refused.code, "spec_change_open", "{}", refused.message);

    s.tasks.get_mut(&TaskId::from("t")).unwrap().open_pr = Some(OpenPrPending::Deliver { result: None, unvalidated: false });
    let status = OpenPrStatus { state: PrState::Open, head: HEAD.into(), base: "main".into(), mergeable: PrMergeable::Clean, checks: PrChecks::Passed };
    must(&mut s, Actor::System, Command::SettleOpenPr { task_id: "t".into(), status });
    assert!(the(&s, "t").final_presentation.is_none(), "Alondra delivers nothing for the agent while the change waits");
    assert_eq!(s.interactions.len(), cards, "nothing reaches the user");
    assert!(lifecycle(&s).pending_inputs().is_empty(), "the agent is told nothing: {:?}", told(&s));
    assert!(stall_cases(&s).is_empty(), "no case for the orchestrator");
    assert_eq!(lifecycle(&s).awaits(), Some(&alondra_domain::Await::User(amendment_card())), "the task still waits for the user on the change's card");
    assert_eq!(the(&s, "t").state, TaskState::NeedsYou);
    assert_aggregate_rules(&s);
}
