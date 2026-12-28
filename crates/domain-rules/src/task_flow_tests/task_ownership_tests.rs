use super::*;

// spec: task-ownership/continuation/takes-open-prs [unit]
#[test]
fn a_continuation_takes_the_open_pull_requests_of_its_original_with_their_history() {
    let mut s = with_pr();
    const PLAN: &str = "# Build it\n\nThe work below changes what happens today.\n\nThe user asked for it.\n\nNothing else changes.\n\n- [ ] Build it\n";
    must(&mut s, Actor::System, Command::HoldHook {
        interaction_id: "plan".into(), task_id: "t".into(), agent_id: "a".into(), hold: Hold::Plan,
        body: PLAN.into(), options: Hold::Plan.options(),
        card: CardSpec::new(CardKind::Review, "Build it").content(ContentKind::Plan, PLAN),
    });
    must(&mut s, user(), Command::AnswerQuestion { attachments: vec![], interaction_id: "plan".into(), option_id: Hold::APPROVE.into(), inputs: Default::default() });
    let checklist = s.checklists[&TaskId::from("t")].clone();
    must(&mut s, orchestrator(), continuation("r"));
    assert_eq!(owner(&s), TaskId::from("t2"));
    assert_eq!(s.checklists.get(&TaskId::from("t2")), Some(&checklist));
    assert!(!s.checklists.contains_key(&TaskId::from("t")), "the original holds no checklist");
    assert_eq!(the(&s, "t2").pr_id, Some(PR.into()));
    assert_eq!(the(&s, "t").pr_id, None);
    let inherited = &the(&s, "t2").worktrees[WORKTREE];
    assert_eq!((inherited.origin, inherited.branch.as_deref()), (WorktreeOrigin::Inherited, Some("worktree-t")));
    assert_eq!(s.pr_task_history[&PrId::from(PR)], BTreeSet::from([TaskId::from("t"), TaskId::from("t2")]));
}

// spec: task-ownership/continuation/refused-moves-nothing [unit]
#[test]
fn a_refused_continuation_moves_nothing() {
    let mut s = with_pr();
    must(&mut s, user(), Command::CreateRequest { request_id: "h".into(), body: "Other".into(), auto_merge: false, maintenance: false, message: false });
    must(&mut s, orchestrator(), Command::TitleRequest { request_id: "h".into(), title: "Other".into() });
    let before = s.clone();
    assert_eq!(exec(&mut s, orchestrator(), continuation("h")).unwrap_err().code, "continuation_request");
    assert_eq!(owner(&s), TaskId::from("t"));
    assert_eq!(s, before);
}

// spec: task-ownership/continuation/delivery-open-is-settled-first [unit]
#[test]
fn a_continuation_waits_until_the_user_settles_the_delivery_of_its_original() {
    let mut s = with_pr();
    let targets = vec![DeliveryTarget::PullRequest { pr_id: PR.into(), head: HEAD.into() }];
    must(&mut s, node("a"), Command::PresentResult {
        attachments: vec![], task_id: "t".into(), interaction_id: "result-t".into(), body: "Done".into(),
        card: CardSpec::delivery("Review the result", &targets, true), targets, is_final: true, nothing_to_review: false, checklist: vec![],
    });
    let refused = exec(&mut s, orchestrator(), continuation("r")).unwrap_err();
    assert_eq!(refused.code, "delivery_open");
    assert_eq!(owner(&s), TaskId::from("t"));
}

// spec: task-ownership/continuation/a-merged-delivery-with-work-left-says-who-takes-what-it-lacks [unit]
#[test]
fn a_continuation_of_merged_work_is_told_the_task_itself_takes_what_it_lacks() {
    let mut s = merged_delivery();
    let refused = exec(&mut s, orchestrator(), continuation("r")).unwrap_err();
    assert_eq!(refused.code, "delivery_open");
    for wanted in ["example/repo#7 is merged", "nothing waits for the user", "t itself takes it to a new pull request"] {
        assert!(refused.message.contains(wanted), "the refusal says «{wanted}»: {}", refused.message);
    }
    assert!(!refused.message.contains("waits for the user's review"), "{}", refused.message);
}

// spec: task-ownership/continuation/cancel-by-orchestrator [unit]
#[test]
fn the_orchestrator_cancels_the_original_and_no_card_is_raised() {
    let mut s = continued();
    let outcome = cancel(&mut s, orchestrator());
    assert_eq!(the(&s, "t").state, TaskState::Cancelled);
    assert!(outcome.created_ids.is_empty(), "no card is raised: {:?}", outcome.created_ids);
    assert_eq!((owner(&s), s.pull_requests[&PrId::from(PR)].state), (TaskId::from("t2"), PrState::Open));
}

// spec: task-ownership/continuation/cancel-by-user [unit]
#[test]
fn the_user_cancels_the_original_and_its_pull_request_stays_open_with_the_continuation() {
    let mut s = continued();
    cancel(&mut s, user());
    assert_eq!(the(&s, "t").state, TaskState::Cancelled);
    assert_eq!((owner(&s), s.pull_requests[&PrId::from(PR)].state), (TaskId::from("t2"), PrState::Open));
    assert!(s.tasks.values().all(|task| !matches!(task.open_pr, Some(OpenPrPending::Close { .. }))), "nothing asks to close it on GitHub");
}

// spec: task-ownership/continuation/never-starts-again [unit]
#[test]
fn the_original_never_gets_a_new_agent_while_its_continuation_is_not_finished() {
    let mut s = continued();
    must(&mut s, node("a"), present("result-t"));
    cancel(&mut s, user());
    let launched = exec(&mut s, orchestrator(), Command::AssignTask { task_id: "t".into(), agent_id: "b".into(), model: None }).unwrap_err();
    let changes = exec(&mut s, user(), Command::SubmitFeedback {
        presentation_id: "result-t".into(), targets: vec![], body: "Do it again".into(), instruction: Instruction::Changes, attachments: vec![], merge_failure: None,
    }).unwrap_err();
    for refused in [launched, changes] {
        assert_eq!(refused.code, "task_continued");
        assert!(refused.message.contains("t2"), "it names the task that continues it: {}", refused.message);
    }
    assert_ne!(the(&s, "t").agent_id, Some("b".into()), "no new agent takes it");
    assert!(s.lifecycle_of(&"t".into()).unwrap().execution().is_none(), "nothing runs it");
}

// spec: task-ownership/continuation/running-original-cannot-take-it-back [unit]
#[test]
fn a_running_original_cannot_register_the_pull_request_again() {
    let mut s = continued();
    let refused = exec(&mut s, node("a"), Command::RegisterPr {
        task_id: "t".into(), pr_id: PR.into(), host: "github.com".into(), repository: "example/repo".into(), number: 7,
        head: HEAD.into(), base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None
    }).unwrap_err();
    assert_eq!(refused.code, "pr_owned_by_other_task");
    assert_eq!(owner(&s), TaskId::from("t2"));
}

// spec: task-ownership/continuation/sweep-sees-the-continuation [unit]
#[test]
fn the_sweep_counts_the_continuation_as_the_owner_of_the_branch_it_inherited() {
    let mut s = continued();
    cancel(&mut s, user());
    assert!(s.branch_has_live_task("worktree-t"));
    let status = OpenPrStatus { state: PrState::Open, head: HEAD.into(), base: "main".into(), mergeable: PrMergeable::Clean, checks: PrChecks::Passed };
    let before = s.clone();
    must(&mut s, Actor::System, Command::AdoptOpenPr { task_id: "t".into(), pr_id: PR.into(), branch: "worktree-t".into(), status });
    assert_eq!(s.tasks, before.tasks, "the pull request is neither adopted nor closed");
    assert_eq!((owner(&s), s.pull_requests[&PrId::from(PR)].state), (TaskId::from("t2"), PrState::Open));
}

// spec: task-ownership/continuation/older-continuation-moves-on-cancel [unit]
#[test]
fn a_continuation_an_older_version_recorded_takes_the_pull_request_when_the_original_is_cancelled() {
    for actor in [orchestrator(), user()] {
        let mut s = continued_by_an_older_version();
        assert_eq!(owner(&s), TaskId::from("t"));
        let outcome = cancel(&mut s, actor.clone());
        assert_eq!((owner(&s), s.pull_requests[&PrId::from(PR)].state), (TaskId::from("t2"), PrState::Open), "{actor:?}");
        assert_eq!(the(&s, "t").state, TaskState::Cancelled, "{actor:?}");
        assert!(outcome.created_ids.is_empty(), "{actor:?} raised {:?}", outcome.created_ids);
        assert!(the(&s, "t").open_pr.is_none(), "{actor:?}");
    }
}

// spec: task-ownership/continuation/validated-work-is-delivered [unit]
// spec: task-ownership/continuation/validated-work-is-delivered-2 [unit]
#[test]
fn work_the_original_validated_is_delivered_by_the_task_that_continues_it() {
    let mut s = approved();
    validated_task(&mut s, "t-a", None);
    continuing(&mut s, Some("t-a"));
    let ready = Command::ReadyForValidation { pull_request: None, task_id: "t".into(), head: HEAD.into(), items: vec![], scope: vec![], unpassed: vec![] };
    assert_eq!(exec(&mut s, node("a"), ready).unwrap_err().code, "nothing_to_validate");
    must(&mut s, node("a"), present_done("result-1"));
    delivered(&s);
}

// spec: task-ownership/continuation/whole-chain-counts [unit]
#[test]
fn validations_count_along_the_whole_chain_of_continuations() {
    let mut s = approved();
    validated_task(&mut s, "t-a", None);
    validated_task(&mut s, "t-b", Some("t-a"));
    s.tasks.get_mut(&TaskId::from("t-b")).unwrap().validation.records.clear();
    continuing(&mut s, Some("t-b"));
    must(&mut s, node("a"), present_done("result-1"));
    delivered(&s);
}

// spec: task-ownership/continuation/records-of-any-task-count [unit]
#[test]
fn a_valid_entry_a_task_it_does_not_continue_recorded_counts_too() {
    let mut s = approved();
    validated_task(&mut s, "t-x", None);
    assert_eq!(the(&s, "t-x").request_id, the(&s, "t").request_id, "a task of the same request");
    continuing(&mut s, None);
    must(&mut s, node("a"), present_done("result-1"));
    delivered(&s);
}

// spec: task-ownership/continuation/stored-continuation-delivers [unit]
#[test]
fn a_continuation_stored_by_version_0_3_72_delivers_what_its_original_validated() {
    let mut s = approved();
    validated_task(&mut s, "t-a", None);
    continuing(&mut s, Some("t-a"));
    let stored = serde_json::to_value(&s).unwrap();
    assert_eq!(stored["tasks"]["t"]["continues"], "t-a");
    assert!(stored["tasks"]["t"]["validation"].get("records").is_none_or(|records| records.as_array().is_some_and(Vec::is_empty)));
    assert_eq!(stored["tasks"]["t-a"]["validation"]["records"][0]["subject"], UNIT);
    let mut read: DomainState = serde_json::from_value(stored).expect("the state stored by 0.3.72 still reads");
    must(&mut read, node("a"), present_done("result-1"));
    delivered(&read);
}

// spec: task-ownership/continuation/pr-registered-after-continuation-moves-on-cancel [unit]
#[test]
fn a_pull_request_the_original_registered_after_it_was_continued_moves_on_cancel() {
    for canceller in [orchestrator(), user()] {
        let mut s = continued();
        const LATE: &str = "github.com/example/repo#9";
        must(&mut s, node("a"), Command::RegisterPr {
            task_id: "t".into(), pr_id: LATE.into(), host: "github.com".into(), repository: "example/repo".into(), number: 9,
            head: HEAD.into(), base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None
        });
        assert_eq!(s.pull_requests[&PrId::from(LATE)].task_id, TaskId::from("t"));
        let cards = user_cards(&s);
        cancel(&mut s, canceller.clone());
        assert!(the(&s, "t").cancelled(), "{canceller:?}");
        assert_eq!(user_cards(&s), cards, "{canceller:?}: no card is raised for it");
        for pr in [PR, LATE] {
            let held = &s.pull_requests[&PrId::from(pr)];
            assert_eq!((held.task_id.clone(), held.state), (TaskId::from("t2"), PrState::Open), "{canceller:?}: {pr} goes to the continuation, open");
        }
        assert_eq!(the(&s, "t").open_pr, None, "{canceller:?}: nothing closes them on GitHub");
        must(&mut s, Actor::System, Command::RegisterAgent { agent_id: "d".into(), name: "d".into(), at: 0 });
        must(&mut s, Actor::System, Command::AdmitExecution { provider: alondra_core::accounts::Provider::Claude,
            task_id: "t2".into(), agent_id: "d".into(), conversation: "conversation-t2".into(), instance: "instance-t2".into(), host: "sdk-host".into(), model: None,
            account: None, leaves_limit: None,
        });
        let registered = exec(&mut s, node("d"), Command::RegisterPr {
            task_id: "t2".into(), pr_id: LATE.into(), host: "github.com".into(), repository: "example/repo".into(), number: 9,
            head: HEAD.into(), base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None
        });
        assert!(registered.as_ref().is_ok() || registered.as_ref().is_err_and(|error| error.code == "no_effect"),
            "{canceller:?}: the agent of t2 registering it is accepted: it is already t2's: {registered:?}");
    }
}

// spec: task-ownership/continuation/no-change-of-role-while-continued [unit]
#[test]
fn a_staged_original_never_changes_role_while_a_task_continues_it() {
    let mut s = owes_validator();
    must(&mut s, orchestrator(), continuation("r"));
    let refused = begin(&mut s, "stage-3").unwrap_err();
    assert_eq!(refused.code, "task_continued");
    assert!(refused.message.contains("t2"), "{}", refused.message);
    assert_eq!(the(&s, "t").pending_selection, None);
}

// spec: task-ownership/card-owner/listed-by-the-next-session [unit]
#[test]
fn the_session_that_holds_the_task_now_lists_the_card_an_earlier_session_wrote() {
    let s = taken_over(false);
    assert_eq!(open_ids(&s, node("b"), "t"), vec!["old"]);
    assert_eq!(s.interactions[&InteractionId::from("old")].card.effective_title(), TOOLCHAIN);
    assert_eq!(open_ids(&s, node("c"), "t"), Vec::<String>::new(), "a session of another task reads none of them");
}

// spec: task-ownership/card-owner/withdrawn-then-delivered [unit]
#[test]
fn the_session_that_holds_the_task_now_withdraws_the_earlier_card_and_delivers() {
    let mut s = taken_over(false);
    let refused = exec(&mut s, node("b"), present("final")).unwrap_err();
    assert_eq!(refused.code, "unanswered_questions", "{refused}");
    assert!(refused.message.contains(TOOLCHAIN), "{refused}");

    must(&mut s, node("b"), Command::Withdraw { interaction_id: "old".into() });
    let old = &s.interactions[&InteractionId::from("old")];
    assert!(old.withdrawn && matches!(old.payload, InteractionPayload::Question { answer: None, .. }), "closed without an answer");

    must(&mut s, node("b"), present("final"));
    assert_eq!(the(&s, "t").final_presentation, Some("final".into()), "the final result waits for the user's review");
    assert_aggregate_rules(&s);
}

// spec: task-ownership/card-owner/replaced-by-the-next-session [unit]
#[test]
fn the_session_that_holds_the_task_now_replaces_the_earlier_card() {
    let mut s = taken_over(false);
    must(&mut s, node("b"), toolchain_ask("new", "t", "Keep the current toolchain?", false, Some("old")));
    assert!(!s.open(&s.interactions[&InteractionId::from("old")]), "the earlier card is closed");
    assert_eq!(open_ids(&s, node("b"), "t"), vec!["new"]);
}

// spec: task-ownership/card-owner/held-to-the-card-rules [unit]
#[test]
fn the_session_that_holds_the_task_now_is_held_to_the_rules_of_the_earlier_card() {
    let mut s = taken_over(true);
    let refused = exec(&mut s, node("b"), toolchain_ask("new", "t", "Keep the current toolchain?", true, None)).unwrap_err();
    assert_eq!(refused.code, "ask_already_open", "{refused}");

    let mut s = taken_over(true);
    let effects = must(&mut s, user(), Command::RequestClarification { interaction_id: "old".into(), reason: ClarificationReason::Unclear, text: None }).effects;
    assert!(effects.iter().any(|e| matches!(e, DomainEffect::NotifyAgent { agent_id, interaction_id: Some(card), .. } if agent_id.0 == "b" && card.0 == "old")),
        "the request reaches session b: {effects:?}");
    let refused = exec(&mut s, node("b"), toolchain_ask("new", "t", "Keep the current toolchain?", true, None)).unwrap_err();
    assert_eq!(refused.code, "clarification_pending", "{refused}");
}

// spec: task-ownership/card-owner/only-the-tasks-node [unit]
#[test]
fn only_the_node_of_the_cards_task_acts_on_a_nodes_card() {
    let mut s = taken_over(false);
    must(&mut s, orchestrator(), Command::PublishInformation {
        attachments: vec![], interaction_id: "theirs".into(), scope: Scope::Task { task_id: "t".into() }, recipient: Recipient::Agent { agent_id: "b".into() },
        body: "Which account the task uses".into(), card: CardSpec::new(CardKind::Know, "Which account?").content(ContentKind::Report, "The task's account"),
    });
    let attempts = [
        (node("c"), Command::Withdraw { interaction_id: "old".into() }, "old"),
        (node("c"), toolchain_ask("other", "t2", "Keep the current toolchain?", false, Some("old")), "old"),
        (node("b"), Command::Withdraw { interaction_id: "theirs".into() }, "theirs"),
        (orchestrator(), Command::Withdraw { interaction_id: "old".into() }, "old"),
    ];
    for (who, what, card) in attempts {
        let shown = format!("{who:?} {what:?}");
        assert_eq!(super::super::lifecycle_tests::refused_unchanged(&mut s, who, what), "forbidden", "{shown}");
        assert!(!s.interactions[&InteractionId::from(card)].withdrawn, "{card} stays open");
    }
}

// spec: task-ownership/card-owner/waits-on-the-orchestrator [unit]
#[test]
fn the_session_that_holds_the_task_now_waits_on_the_question_an_earlier_session_asked_the_orchestrator() {
    let rests_after = |blocking: bool| {
        let mut ask = toolchain_ask("old", "t", TOOLCHAIN, blocking, None);
        let Command::AskQuestion { recipient, .. } = &mut ask else { unreachable!() };
        *recipient = Recipient::Orchestrator;
        let mut s = continued_in_a_new_session(ask);
        let input = s.lifecycle_of(&"t".into()).unwrap().pending_inputs().first().expect("session b has an input to take").as_str().to_owned();
        must(&mut s, Actor::System, Command::RecordRuntimeFacts { task_id: "t".into(), generation: 2, facts: vec![
            RuntimeObservation::ResourceAvailable, RuntimeObservation::TurnStarted { turn: "turn-b".into(), input },
        ] });
        must(&mut s, Actor::System, Command::RecordTurnBoundary { task_id: "t".into(), generation: 2, turn: "turn-b".into(), failure: None, failed: None });
        s
    };
    assert_eq!(rests_after(false).lifecycle_of(&"t".into()).unwrap().awaits(), None, "a question that blocks nothing holds nobody");

    let mut s = rests_after(true);
    let lifecycle = s.lifecycle_of(&"t".into()).unwrap();
    assert_eq!(lifecycle.awaits(), Some(&alondra_domain::Await::Orchestrator("old".into())), "the task waits on the question of session a");
    assert!(lifecycle.pending_inputs().is_empty(), "session b is told nothing");

    let answered = must(&mut s, orchestrator(), Command::AnswerQuestion { attachments: vec![], interaction_id: "old".into(), option_id: "yes".into(), inputs: BTreeMap::new() });
    let notified: Vec<&str> = answered.effects.iter().filter_map(|effect| match effect {
        DomainEffect::NotifyAgent { agent_id, interaction_id: Some(card), .. } if card.0 == "old" => Some(agent_id.0.as_str()),
        _ => None,
    }).collect();
    assert_eq!(notified, ["b"], "the answer goes to session b alone, once");
    must(&mut s, Actor::System, Command::TellNode { task_id: "t".into(), text: "Go back".into(), from_user: false, answers: Some("old".into()) });
    let lifecycle = s.lifecycle_of(&"t".into()).unwrap();
    assert_eq!(lifecycle.awaits(), None, "the answer ends the wait");
    assert_eq!(lifecycle.pending_inputs().len(), 1, "it is all session b has to take");
    assert_aggregate_rules(&s);
}
