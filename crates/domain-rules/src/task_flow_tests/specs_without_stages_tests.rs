use super::*;

// spec: specs-without-stages/specs-without-stages/nothing-added-without-specs [unit]
#[test]
fn a_project_without_specs_adds_nothing_to_the_mission() {
    let off = "format = 1\n\n[specs]\nenabled = false\n";
    for settings in [Some(off.as_bytes()), None] {
        assert_eq!(unstaged_mission("Make full refunds pay 40 EUR", false, true, settings), "Make full refunds pay 40 EUR");
    }
}

// spec: specs-without-stages/specs-without-stages/proposes-without-stages [unit]
#[test]
fn the_agent_of_a_task_without_stages_proposes_specs_and_its_next_plan_carries_them() {
    let mut s = unstaged();
    must(&mut s, node("a"), proposal(&refunds()));
    let draft = the(&s, "t").specs.draft.expect("the task holds the proposal");
    assert_eq!(draft.level, SpecLevel::Light);
    assert_eq!(crate::specs_tests::text(&draft.files, REFUNDS_PATH), Some(refunds().as_str()));
    must(&mut s, Actor::System, plan_card());
    assert_eq!(s.open_plan_card(&"t".into()).map(|card| card.id.clone()), Some(plan_id()), "the specs wait on the plan's card");
}

// spec: specs-without-stages/specs-without-stages/refusal-names-the-way-out [unit]
#[test]
fn the_refusal_of_a_task_without_stages_tells_it_to_propose_the_file_and_present_a_plan() {
    let s = unstaged();
    let check = DeliveryCheck::SpecsDiffer { unapproved: vec![REFUNDS_PATH.into()], other: vec![], missing: vec![] };
    let refused = check.refusal_to(Deliverer::of(&s.tasks[&TaskId::from("t")])).expect("refused");
    assert_eq!(refused.code, "specs_differ");
    for wanted in [REFUNDS_PATH, "propose_specs", "present a plan"] {
        assert!(refused.message.contains(wanted), "the refusal says «{wanted}»: {}", refused.message);
    }
    assert_eq!(specs_differ_text(&[REFUNDS_PATH.into()], &[], &[], false), refused.message.trim_end(), "the daemon's refusal says the same");
    let staged = check.refusal(Some(ExecutionRole::Implementer)).unwrap();
    assert!(!staged.message.contains("propose_specs"), "an implementer asks for a change instead: {}", staged.message);
}

// spec: specs-without-stages/specs-without-stages/proposes-what-it-wrote [unit]
#[test]
fn specs_a_task_without_stages_already_wrote_are_approved_in_the_same_task() {
    let mut s = unstaged();
    let tasks = s.tasks.len();
    let refused = DeliveryCheck::SpecsDiffer { unapproved: vec![REFUNDS_PATH.into()], other: vec![], missing: vec![] }.refusal_to(Deliverer::of(&the(&s, "t"))).unwrap();
    assert_eq!(refused.code, "specs_differ");
    must(&mut s, node("a"), proposal(&refunds()));
    must(&mut s, Actor::System, plan_card());
    answer(&mut s, plan_id(), Hold::APPROVE, None).unwrap();
    let approved = the(&s, "t").specs.approved.expect("approved");
    assert_eq!(crate::specs_tests::text(&approved.files, REFUNDS_PATH), Some(refunds().as_str()));
    assert_eq!((the(&s, "t").agent_id, runs(&s), s.tasks.len()), (Some("a".into()), 1, tasks), "the same agent goes on and no task was created");
}

// spec: specs-without-stages/specs-without-stages/same-agent-goes-on [unit]
#[test]
fn approving_the_plan_of_a_task_without_stages_keeps_its_agent_and_tells_it_to_commit_the_specs() {
    let mut s = proposed();
    answer(&mut s, plan_id(), Hold::APPROVE, None).unwrap();
    let approved = the(&s, "t").specs.approved.expect("approved");
    assert_eq!(approved.files.keys().cloned().collect::<Vec<_>>(), vec![REFUNDS_PATH.to_owned()], "exactly the proposed files");
    assert_eq!(the(&s, "t").stages.handover, None, "no other agent takes the task");
    must(&mut s, Actor::System, Command::RecordDecisionSettled { task_id: "t".into(), generation: 1, epoch: 7 });
    assert!(!told(&s).iter().any(|text| text.contains("Commit them")), "nothing to commit before Alondra writes the specs: {:?}", told(&s));
    let due = the(&s, "t").specs.due();
    must(&mut s, Actor::System, Command::RecordSpecsWritten { task_id: "t".into(), written: due.iter().map(|(path, text)| (path.clone(), specs::fingerprint(text.as_ref()))).collect() });
    let said = told(&s);
    assert!(said.last().is_some_and(|text| text.contains("Commit them") && text.contains(REFUNDS_PATH)), "{said:?}");
    assert_eq!(runs(&s), 1);
}

// spec: specs-without-stages/specs-without-stages/validates-itself [unit]
#[test]
fn the_agent_of_a_task_without_stages_validates_its_own_work() {
    let mut s = approved();
    must(&mut s, node("a"), ready());
    let round = the(&s, "t").validation.current().cloned().expect("a round");
    assert_eq!((round.head.as_str(), round.state, round.generation), (HEAD, RoundState::Validating, Some(1)), "the round opens with the same agent as its validator");
    assert_eq!(the(&s, "t").stages.handover, None);
    must(&mut s, node("a"), record(ValidationVerdict::Met));
    let recorded = &the(&s, "t").validation.records[0];
    assert_eq!((recorded.subject.as_str(), recorded.round, recorded.generation), (FULL, 1, 1));
    assert_eq!(the(&s, "t").validation.current().unwrap().items[0].state, ValidationState::Met);
}

// spec: specs-without-stages/specs-without-stages/unmet-comes-back-to-itself [unit]
#[test]
fn work_a_task_without_stages_finds_unmet_comes_back_to_the_same_agent() {
    let mut s = approved();
    must(&mut s, node("a"), ready());
    must(&mut s, node("a"), record(ValidationVerdict::Unmet));
    must(&mut s, node("a"), Command::EndValidation { task_id: "t".into(), findings: "A full refund still pays 30 EUR".into() });
    assert_eq!(the(&s, "t").validation.current().unwrap().state, RoundState::Failed);
    let said = told(&s);
    assert!(said.last().is_some_and(|text| text.contains(FULL) && text.contains("ready_for_validation")), "{said:?}");
    assert_eq!((the(&s, "t").stages.handover, runs(&s)), (None, 1));
}

// spec: specs-without-stages/specs-without-stages/delivery-waits-for-validation [unit]
#[test]
fn the_delivery_of_a_task_without_stages_waits_for_its_own_validation() {
    let mut s = approved();
    must(&mut s, Actor::System, reading(vec![item(FULL, ValidationKind::Adequate)]));
    let refused = exec(&mut s, node("a"), present("result-1")).unwrap_err();
    assert_eq!(refused.code, "validation_required");
    assert!(refused.message.contains("ready_for_validation") && refused.message.contains("yourself"), "{}", refused.message);
    assert_eq!(the(&s, "t").final_presentation, None);
}

// spec: specs-without-stages/specs-without-stages/no-specs-delivered-as-before [unit]
#[test]
fn a_task_without_stages_and_without_approved_specs_delivers_as_before() {
    let mut s = unstaged();
    must(&mut s, Actor::System, reading(vec![item(FULL, ValidationKind::Adequate)]));
    let presented = exec(&mut s, node("a"), present("result-1"));
    assert!(presented.is_ok(), "presented although the engine lists something, never refused with validation_required: {:?}", presented.err());
    assert_eq!(the(&s, "t").final_presentation, Some("result-1".into()));
    assert!(the(&s, "t").validation.rounds.is_empty(), "no validation round");
}

// spec: specs-without-stages/specs-without-stages/unvalidated-legacy-refused [unit]
#[test]
fn a_task_without_approved_specs_is_not_delivered_while_its_commit_lists_scenarios_as_not_validated() {
    let mut s = unstaged_with_pr(true, vec![item(LEGACY, ValidationKind::Adequate)]);
    let refused = exec(&mut s, node("a"), present_unstaged_pr("result-1")).unwrap_err();
    assert_eq!(refused.code, "validation_required");
    assert!(refused.message.contains(LEGACY) && refused.message.contains("ready_for_validation") && refused.message.contains("yourself"), "{}", refused.message);
    assert_eq!(the(&s, "t").final_presentation, None);
    assert!(the(&s, "t").specs.approved.is_none());
}

// spec: specs-without-stages/specs-without-stages/validates-without-approved-specs [unit]
#[test]
fn a_task_without_approved_specs_validates_what_the_engine_lists_itself() {
    let mut s = unstaged_with_pr(true, vec![item(LEGACY, ValidationKind::Adequate)]);
    exec(&mut s, node("a"), present_unstaged_pr("result-1")).unwrap_err();
    must(&mut s, node("a"), Command::ReadyForValidation { pull_request: None, task_id: "t".into(), head: HEAD.into(), items: vec![item(LEGACY, ValidationKind::Adequate)], scope: vec![], unpassed: vec![] });
    let round = the(&s, "t").validation.current().cloned().expect("a round");
    assert_eq!((round.head.as_str(), round.state), (HEAD, RoundState::Validating), "the same agent validates it");
    assert_eq!(the(&s, "t").stages.handover, None);
}

// spec: specs-without-stages/specs-without-stages/validates-without-approved-specs [unit]
#[test]
fn a_task_without_approved_specs_keeps_validating_itself_when_its_readings_are_gone() {
    let mut s = unstaged_with_pr(true, vec![item(LEGACY, ValidationKind::Adequate)]);
    must(&mut s, node("a"), Command::ReadyForValidation { pull_request: None, task_id: "t".into(), head: HEAD.into(), items: vec![item(LEGACY, ValidationKind::Adequate)], scope: vec![], unpassed: vec![] });
    s.tasks.get_mut(&TaskId::from("t")).unwrap().validation.readings.clear();
    assert!(the(&s, "t").validates_itself() && !the(&s, "t").gated(), "its own round keeps it validating itself");
}

// spec: specs-without-stages/specs-without-stages/validates-before-its-first-delivery [unit]
#[test]
fn a_task_without_approved_specs_validates_what_its_change_left_stale_before_its_first_delivery() {
    let mut s = unstaged();
    assert!(the(&s, "t").validation.readings.is_empty() && the(&s, "t").final_presentation.is_none(), "nothing of the task was read or presented yet");
    let stale = vec![item(LEGACY, ValidationKind::Judged), item(FULL, ValidationKind::Adequate)];
    must(&mut s, node("a"), Command::ReadyForValidation { pull_request: None, task_id: "t".into(), head: HEAD.into(), items: stale, scope: vec![], unpassed: vec![] });
    let round = the(&s, "t").validation.current().cloned().expect("a round");
    assert_eq!((round.head.as_str(), round.state, round.generation), (HEAD, RoundState::Validating, Some(1)), "the round opens with the same agent as its validator");
    assert_eq!(the(&s, "t").stages.handover, None);
    must(&mut s, node("a"), record(ValidationVerdict::Met));
    must(&mut s, node("a"), Command::RecordValidation {
        task_id: "t".into(), subject: LEGACY.into(), check: ValidationKind::Judged, verdict: ValidationVerdict::Met,
        reasoning: Some("The owned file still does what the scenario says".into()), nearest_wrong: None,
        output: None, evidence: vec![], inputs: format!("sha256:{LEGACY}-judged"), listed: None, head: None,
    });
    let task = the(&s, "t");
    let mut recorded: Vec<(&str, u32)> = task.validation.records.iter().map(|r| (r.subject.as_str(), r.round)).collect();
    recorded.sort();
    assert_eq!(recorded, vec![(FULL, 1), (LEGACY, 1)], "both are recorded in the agent's own round");
    must(&mut s, node("a"), Command::RegisterPr { task_id: "t".into(), pr_id: "pr".into(), host: "github.com".into(), repository: "owner/repo".into(),
        number: 1, head: LEDGER.into(), base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None });
    must(&mut s, Actor::System, Command::RecordCommitReading { task_id: "t".into(), reading: CommitReading {
        commit: LEDGER.into(), worktree: false, specs: true, owed: vec![], problems: vec![], since: None, changed: vec![],
        base: Some(BASE.into()), tip: Some(BASE.into()), pr_base: Some("main".into()), default_branch: Some("main".into()), spec_changes: vec![], uncovered: vec![], uncovered_count: 0, rejected: vec![], repository: None, merged: None, shared_ledger: None,
    } });
    let presented = match present_pr("result-1", LEDGER) {
        Command::PresentResult { task_id, interaction_id, body, card, targets, is_final, nothing_to_review, attachments, .. } =>
            Command::PresentResult { task_id, interaction_id, body, card, targets, is_final, nothing_to_review, attachments, checklist: vec![] },
        other => other,
    };
    must(&mut s, node("a"), presented);
    assert_eq!(the(&s, "t").final_presentation, Some("result-1".into()));
}

// spec: specs-without-stages/specs-without-stages/nothing-listed-delivers [unit]
#[test]
fn a_task_without_stages_whose_commit_lists_nothing_opens_no_round() {
    let mut s = unstaged();
    let refused = exec(&mut s, node("a"), Command::ReadyForValidation { pull_request: None, task_id: "t".into(), head: HEAD.into(), items: vec![], scope: vec![], unpassed: vec![] }).unwrap_err();
    assert_eq!(refused.code, "nothing_to_validate");
    assert!(refused.message.contains("present_result"), "{}", refused.message);
    assert!(the(&s, "t").validation.rounds.is_empty(), "no validation round");
}

// spec: specs-without-stages/specs-without-stages/record-before-round-names-the-way-in [unit]
#[test]
fn recording_before_a_round_tells_the_agent_of_a_task_without_stages_to_open_its_own() {
    let mut s = unstaged();
    let refused = exec(&mut s, node("a"), record(ValidationVerdict::Met)).unwrap_err();
    assert_eq!(refused.code, "no_validation");
    assert!(refused.message.contains("call ready_for_validation first") && refused.message.contains("task without stages") && refused.message.contains("records inside the round it opens"), "{}", refused.message);
    assert!(the(&s, "t").validation.records.is_empty());
}

// spec: specs-without-stages/specs-without-stages/staged-only-implementer [unit]
#[test]
fn in_a_task_in_stages_only_the_implementer_asks_for_validation() {
    let mut s = world();
    task(&mut s, "t", None);
    let selections = TaskStages::role_selections(&alondra_core::model_selection::TaskSelection::automatic(alondra_core::model_selection::ModelProfile::Implementation));
    must(&mut s, Actor::System, Command::RecordTaskStages { task_id: "t".into(), staged: true, reason: "Large work".into(), selections });
    admit(&mut s, "a", 1);
    assert_eq!(the(&s, "t").stages.role(), Some(ExecutionRole::Author));
    let refused = exec(&mut s, node("a"), ready()).unwrap_err();
    assert_eq!(refused.code, "role_forbids_tool");
    assert!(refused.message.contains("author") && refused.message.contains("a new agent implements it"), "{}", refused.message);
    assert!(the(&s, "t").validation.rounds.is_empty(), "no validation round");
}

// spec: specs-without-stages/specs-without-stages/unvalidated-legacy-refused [unit]
#[test]
fn what_the_engine_lists_is_validated_by_the_agent_of_any_task_without_stages() {
    let listed = DeliveryCheck::Listed { commit: HEAD.into(), items: vec![item(LEGACY, ValidationKind::Adequate)], problems: vec![] };
    for shared_ledger in [false, true] {
        let unstaged = Deliverer { role: None, staged: false, itself: false, validating: false, shared_ledger };
        let refused = listed.refusal_to(unstaged).unwrap();
        assert_eq!(refused.code, "validation_required");
        assert!(refused.message.contains("yourself") && !refused.message.contains("a validator checks it"), "{}", refused.message);
    }
    let staged = listed.refusal(Some(ExecutionRole::Implementer)).unwrap();
    assert!(staged.message.contains("a validator checks it"), "{}", staged.message);
}

// spec: specs-without-stages/specs-without-stages/unvalidated-legacy-refused [unit]
#[test]
fn a_task_without_approved_specs_is_not_delivered_on_a_commit_alondra_has_not_read() {
    let mut s = unstaged_with_pr(true, vec![]);
    let pushed = "89abcdef0123456789abcdef0123456789abcdef";
    must(&mut s, Actor::System, Command::ObservePrState { pr_id: "pr".into(), head: pushed.into(), base: "main".into(), state: PrState::Open, merged_head: None });
    let targets = vec![DeliveryTarget::PullRequest { pr_id: "pr".into(), head: pushed.into() }];
    assert_eq!(s.delivery_check(&"t".into(), &targets), DeliveryCheck::Unread(vec![pushed.into()]), "a commit of a project with specs is read before it is delivered");
}

// spec: specs-without-stages/specs-without-stages/no-specs-delivered-as-before [unit]
#[test]
fn a_task_without_approved_specs_whose_pull_request_commit_lists_nothing_delivers_as_before() {
    let mut s = unstaged_with_pr(true, vec![]);
    must(&mut s, node("a"), present_unstaged_pr("result-1"));
    assert_eq!(the(&s, "t").final_presentation, Some("result-1".into()));
    assert!(the(&s, "t").validation.rounds.is_empty(), "no validation round");
}

// spec: specs-without-stages/specs-without-stages/project-without-specs-unchanged [unit]
#[test]
fn a_project_without_specs_delivers_its_pull_request_as_before() {
    let mut s = unstaged_with_pr(false, vec![item(LEGACY, ValidationKind::Adequate)]);
    must(&mut s, node("a"), present_unstaged_pr("result-1"));
    assert_eq!(the(&s, "t").final_presentation, Some("result-1".into()));
    assert!(the(&s, "t").validation.rounds.is_empty(), "no validation round");
}

// spec: specs-without-stages/specs-without-stages/change-drafted-by-itself [unit]
#[test]
fn a_change_to_the_approved_specs_of_a_task_without_stages_is_drafted_by_its_own_agent() {
    let mut s = approved();
    must(&mut s, node("a"), Command::RequestSpecChange { task_id: "t".into(), reason: "A full refund also returns the shipping".into() });
    let said = told(&s);
    assert!(said.last().is_some_and(|text| text.contains("propose_amendment")), "{said:?}");
    assert_eq!(the(&s, "t").stages.handover, None);
    let text = refunds().replace("receives 40 EUR", "receives 45 EUR");
    let entries = [(REFUNDS_PATH, Some(text.as_str()))];
    let check = specs::check(&Mem::project(), &changes(&entries), &specs::NoImages);
    must(&mut s, node("a"), Command::ProposeAmendment { task_id: "t".into(), amendment_id: "a1".into(), files: vec![SpecFile::of(REFUNDS_PATH.into(), Some(text.as_str().into()))], check, summary: crate::specs_tests::plain_summary() });
    let card = InteractionId(format!("{AMENDMENT_PREFIX}t-a1"));
    assert!(s.interactions.get(&card).is_some_and(|card| s.open(card)), "the user decides it on the change's card");
    assert_eq!((the(&s, "t").stages.handover, runs(&s)), (None, 1));
}

// spec: specs-without-stages/specs-without-stages/old-tasks-still-read [unit]
#[test]
fn a_task_stored_before_this_change_reads_as_a_task_without_stages() {
    let s = unstaged();
    let mut stored = serde_json::to_value(the(&s, "t")).unwrap();
    for field in ["stages", "specs", "validation"] {
        stored.as_object_mut().unwrap().remove(field);
    }
    let read: Task = serde_json::from_value(stored).expect("a task stored by 0.3.72 still reads");
    assert!(!read.stages.staged && read.specs.draft.is_none() && read.specs.approved.is_none() && read.validation.rounds.is_empty());
    assert!(!read.validates_itself() && !read.gated());
}

// spec: specs-without-stages/suites-before-validation/refused-while-a-suite-has-no-pass [unit]
// spec: specs-without-stages/suites-before-validation/stale-run-is-refused [unit]
#[test]
fn a_suite_without_a_pass_on_the_commit_holds_the_round_back() {
    let mut s = implementing();

    let refused = exec(&mut s, node("b"), ready_with(C1, round_items(), &[UNIT])).unwrap_err();

    assert_eq!(refused.code, "suites_not_passed");
    assert!(refused.message.contains("\n- billing/unit"), "{}", refused.message);
    assert!(refused.message.contains("Call spec_run without a component on this commit"), "{}", refused.message);
    let task = the(&s, "t");
    assert_eq!((task.validation.rounds.len(), task.validation.failed), (0, 0));
    assert_eq!(task.stages.handover, None, "no validator takes it");
}

// spec: specs-without-stages/suites-before-validation/every-suite-named-at-once [unit]
#[test]
fn every_suite_without_a_pass_is_named_in_one_refusal() {
    let mut s = implementing();

    let refused = exec(&mut s, node("b"), ready_with(C1, round_items(), &[UNIT, "legacy/all-tests"])).unwrap_err();

    assert_eq!(refused.code, "suites_not_passed");
    for wanted in ["\n- billing/unit", "\n- legacy/all-tests", &format!("on {C1}"), "Call spec_run without a component on this commit", "it runs every suite not validated",
        "a command several suites share only once", "Commit the ledger entries it writes", "A suite that fails writes no entry"] {
        assert!(refused.message.contains(wanted), "the refusal says «{wanted}»: {}", refused.message);
    }
    assert!(!refused.message.contains("--suite"), "no command per suite: {}", refused.message);
}

// spec: specs-without-stages/suites-before-validation/accepted-with-every-suite-passed [unit]
#[test]
fn with_every_suite_passed_the_round_opens_and_still_lists_the_suite() {
    let mut s = implementing();

    must(&mut s, node("b"), ready_with(C1, round_items(), &[]));

    let round = the(&s, "t").validation.current().cloned().expect("round 1 opens");
    assert_eq!((round.number, round.head.as_str()), (1, C1));
    let listed: Vec<(&str, ValidationKind)> = round.items.iter().map(|item| (item.subject.as_str(), item.kind)).collect();
    assert_eq!(listed, [(PART, ValidationKind::Adequate), (UNIT, ValidationKind::Suite)], "the validator runs the suite again");
}

// spec: specs-without-stages/suites-before-validation/task-without-stages-too [unit]
#[test]
fn an_agent_that_validates_its_own_work_is_held_back_the_same_way() {
    let mut s = approved();

    let refused = exec(&mut s, node("a"), ready_with(HEAD, vec![item(FULL, ValidationKind::Adequate)], &[UNIT])).unwrap_err();

    assert_eq!(refused.code, "suites_not_passed");
    assert!(refused.message.contains("billing/unit"), "{}", refused.message);
    assert!(the(&s, "t").validation.rounds.is_empty());
}
