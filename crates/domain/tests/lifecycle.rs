use alondra_domain::*;
use alondra_foundation::{AgentId, InteractionId, TaskId};

mod support;
use support::*;

#[test]
fn historical_completion_after_release_remains_replayable() {
    let mut task = running();
    apply(&mut task, Event::Tell { input: input("late-message"), answers: None });
    apply(&mut task, Event::Present { delivery: "delivery".into() });
    fact(&mut task, RuntimeFact::TurnEnded {
        turn: turn("root"), unheard_card: "unused".into(), wake: None, awaits: None, stalled: false,
    });
    apply(&mut task, Event::ExecutionReleased { input: input("release") });
    apply(&mut task, Event::Accept { delivery: "delivery".into(), merge: None });
    assert_eq!(task.pending_inputs(), [&input("late-message")]);
    // Existing journals may contain this sequence; new completion decisions are guarded in core.
    apply(&mut task, Event::Finish {
        intent: FinishIntent::Complete, cleanup: operation("cleanup"), post_merge: None,
    });
    assert!(task.pending_inputs().is_empty());
}

#[test]
fn last_child_completion_waits_for_its_correlated_root_continuation() {
    let mut task = running();
    fact(
        &mut task,
        RuntimeFact::WorkStarted {
            turn: turn("root"),
            work: work("child"),
        },
    );
    fact(
        &mut task,
        RuntimeFact::TurnEnded {
            turn: turn("root"),
            unheard_card: "unused".into(),
            wake: None,
            awaits: None,
            stalled: false,
        },
    );
    assert_eq!(task.activity(), ActivityView::OwnWork);
    assert!(task.holds_slot(), "work of its own keeps its process and its memory");
    assert!(task.cards().is_empty());
    fact(
        &mut task,
        RuntimeFact::WorkEnded {
            work: work("child"),
            continuation: continuation("wake"),
        },
    );
    assert_eq!(task.activity(), ActivityView::Continuation);
    assert!(task.holds_slot());
    assert!(task.cards().is_empty());
    fact(
        &mut task,
        RuntimeFact::TurnStarted {
            turn: turn("resumed"),
            trigger: Trigger::OwnedContinuation(continuation("wake")),
        },
    );
    fact(
        &mut task,
        RuntimeFact::TurnEnded {
            turn: turn("resumed"),
            unheard_card: "unheard".into(),
            wake: None,
            awaits: None,
            stalled: false,
        },
    );
    assert_eq!(
        task.cards(),
        vec![(&InteractionId::from("unheard"), WaitReason::Unheard)]
    );
    assert!(!task.holds_slot());
}

#[test]
fn a_human_permission_and_owned_background_work_coexist_and_only_a_working_turn_takes_the_slot() {
    let mut task = running();
    fact(
        &mut task,
        RuntimeFact::WorkStarted {
            turn: turn("root"),
            work: work("child"),
        },
    );
    let callback = CallbackId::new("permission-callback").unwrap();
    fact(
        &mut task,
        RuntimeFact::Ask {
            card: "permission".into(),
            callback: callback.clone(),
            reason: WaitReason::Permission,
        },
    );
    fact(
        &mut task,
        RuntimeFact::TurnEnded {
            turn: turn("root"),
            unheard_card: "unused".into(),
            wake: None,
            awaits: None,
            stalled: false,
        },
    );
    assert_eq!(task.activity(), ActivityView::OwnWork);
    assert!(task.holds_slot(), "work of its own keeps its process and its memory");
    assert_eq!(
        task.cards(),
        vec![(&InteractionId::from("permission"), WaitReason::Permission)]
    );
    apply(
        &mut task,
        Event::Decide {
            card: "permission".into(),
            decision: Decision::Allow,
        },
    );
    assert!(!task.holds_slot(), "the answer has not reached its turn: it waits for a slot instead of holding one");
    assert!(task.waits_for_slot());
    fact(
        &mut task,
        RuntimeFact::CallbackSettled {
            callback,
            continuation: continuation("callback-wake"),
        },
    );
    fact(
        &mut task,
        RuntimeFact::TurnStarted {
            turn: turn("second"),
            trigger: Trigger::OwnedContinuation(continuation("callback-wake")),
        },
    );
    assert!(task.holds_slot());
    assert_eq!(task.activity(), ActivityView::Working);
}

#[test]
fn delivered_work_can_continue_and_acceptance_waits_for_the_exact_merge() {
    let mut task = running();
    apply(
        &mut task,
        Event::Present {
            delivery: "delivery".into(),
        },
    );
    assert_eq!(task.phase(), TaskPhase::Delivered);
    assert!(task.holds_slot());
    apply(
        &mut task,
        Event::Accept {
            delivery: "delivery".into(),
            merge: Some(operation("merge")),
        },
    );
    let before = format!("{task:?}");
    assert_eq!(
        task.apply(
            task.revision(),
            Event::Finish {
                intent: FinishIntent::Complete,
                cleanup: operation("cleanup"),
                post_merge: None
            }
        ),
        Err(Refusal::InvalidState)
    );
    assert_eq!(format!("{task:?}"), before);
    assert_eq!(
        task.apply(
            task.revision(),
            Event::MergeObserved {
                operation: operation("wrong")
            }
        ),
        Err(Refusal::CorrelationMismatch)
    );
    apply(
        &mut task,
        Event::MergeObserved {
            operation: operation("merge"),
        },
    );
    apply(
        &mut task,
        Event::Finish {
            intent: FinishIntent::Complete,
            cleanup: operation("cleanup"),
            post_merge: Some(operation("post-merge")),
        },
    );
    assert_eq!(task.phase(), TaskPhase::Finishing);
    assert!(
        task.drain()
            .any(|item| *item == DrainObligation::PostMerge(operation("post-merge")))
    );
}

#[test]
fn cancellation_is_not_terminal_until_process_children_callbacks_and_cleanup_are_drained() {
    let mut task = running();
    fact(
        &mut task,
        RuntimeFact::WorkStarted {
            turn: turn("root"),
            work: work("child"),
        },
    );
    let callback = CallbackId::new("held").unwrap();
    fact(
        &mut task,
        RuntimeFact::Ask {
            card: "permission".into(),
            callback: callback.clone(),
            reason: WaitReason::Permission,
        },
    );
    apply(
        &mut task,
        Event::Finish {
            intent: FinishIntent::Cancel,
            cleanup: operation("cleanup"),
            post_merge: None,
        },
    );
    let obligations = task.drain().cloned().collect::<Vec<_>>();
    assert_eq!(obligations.len(), 4);
    assert_eq!(task.phase(), TaskPhase::Finishing);
    apply(
        &mut task,
        Event::DrainObserved {
            obligation: DrainObligation::Execution(InstanceId::new("instance").unwrap()),
        },
    );
    assert!(task.holds_slot());
    apply(
        &mut task,
        Event::DrainObserved {
            obligation: DrainObligation::Work(work("child")),
        },
    );
    assert!(!task.holds_slot());
    apply(
        &mut task,
        Event::DrainObserved {
            obligation: DrainObligation::Callback(callback),
        },
    );
    assert_eq!(task.phase(), TaskPhase::Finishing);
    apply(
        &mut task,
        Event::DrainObserved {
            obligation: DrainObligation::Cleanup(operation("cleanup")),
        },
    );
    assert_eq!(task.phase(), TaskPhase::Cancelled);
    assert!(task.execution().is_none());
    assert_eq!(task.activity(), ActivityView::None);
    assert!(!task.holds_slot());
}

#[test]
fn connection_loss_does_not_prove_exit_or_allow_a_replacement() {
    let mut task = running();
    fact(
        &mut task,
        RuntimeFact::ConnectionLost {
            problem_card: "recovery".into(),
        },
    );
    assert_eq!(task.resource(), Some(ResourceEvidence::ObservationPending));
    assert!(task.holds_slot());
    let before = format!("{task:?}");
    assert_eq!(
        task.apply(
            task.revision(),
            Event::RetireReleasedExecution {
                problem_card: "recovery".into(),
                input: input("retry")
            }
        ),
        Err(Refusal::InvalidState)
    );
    assert_eq!(format!("{task:?}"), before);
    fact(
        &mut task,
        RuntimeFact::ResourceReleased {
            problem_card: "recovery".into(),
        },
    );
    assert!(!task.holds_slot());
    let old = task.execution().unwrap().clone();
    apply(
        &mut task,
        Event::RetireReleasedExecution {
            problem_card: "recovery".into(),
            input: input("retry"),
        },
    );
    admit(&mut task, "second-instance");
    assert_eq!(task.execution().unwrap().generation(), old.generation() + 1);
    assert_eq!(
        task.apply(
            task.revision(),
            Event::Runtime {
                stamp: old,
                cursor: 5,
                fact: RuntimeFact::Notification
            }
        ),
        Err(Refusal::StaleExecution)
    );
}

#[test]
fn an_already_exited_process_is_not_relaunched_to_finish_its_task() {
    let mut task = running();
    apply(
        &mut task,
        Event::Present {
            delivery: "delivery".into(),
        },
    );
    apply(
        &mut task,
        Event::Accept {
            delivery: "delivery".into(),
            merge: None,
        },
    );
    fact(
        &mut task,
        RuntimeFact::ResourceReleased {
            problem_card: "recovery".into(),
        },
    );
    apply(
        &mut task,
        Event::Finish {
            intent: FinishIntent::Complete,
            cleanup: operation("cleanup"),
            post_merge: None,
        },
    );
    assert_eq!(task.drain().count(), 1);
    apply(
        &mut task,
        Event::DrainObserved {
            obligation: DrainObligation::Cleanup(operation("cleanup")),
        },
    );
    assert_eq!(task.phase(), TaskPhase::Completed);
    assert!(task.execution().is_none());
}

#[test]
fn duplicate_gap_wrong_generation_and_wrong_revision_are_atomic_rejections() {
    let mut task = running();
    let stamp = task.execution().unwrap().clone();
    let before = format!("{task:?}");
    assert_eq!(
        task.apply(
            task.revision(),
            Event::Runtime {
                stamp: stamp.clone(),
                cursor: 2,
                fact: RuntimeFact::Notification
            }
        ),
        Err(Refusal::DuplicateFact)
    );
    assert_eq!(
        task.apply(
            task.revision(),
            Event::Runtime {
                stamp,
                cursor: 4,
                fact: RuntimeFact::Notification
            }
        ),
        Err(Refusal::CursorGap)
    );
    assert_eq!(
        task.apply(
            0,
            Event::Present {
                delivery: "delivery".into()
            }
        ),
        Err(Refusal::StaleRevision)
    );
    assert_eq!(format!("{task:?}"), before);
}

#[test]
fn reopen_requires_a_terminal_task_and_uses_a_new_execution_generation() {
    let mut task = running();
    let old = task.execution().unwrap().clone();
    assert_eq!(
        task.apply(
            task.revision(),
            Event::Reopen {
                input: input("reopen")
            }
        ),
        Err(Refusal::InvalidState)
    );
    apply(
        &mut task,
        Event::Finish {
            intent: FinishIntent::Cancel,
            cleanup: operation("cleanup"),
            post_merge: None,
        },
    );
    let remaining = task.drain().cloned().collect::<Vec<_>>();
    for obligation in remaining {
        apply(&mut task, Event::DrainObserved { obligation });
    }
    apply(
        &mut task,
        Event::Reopen {
            input: input("reopen"),
        },
    );
    assert!(task.execution().is_none());
    admit(&mut task, "new-instance");
    assert!(task.execution().unwrap().generation() > old.generation());
}

#[test]
fn a_released_execution_queues_the_task_again_with_what_it_had_not_consumed() {
    let mut task = TaskLifecycle::planned(TaskId::from("task"), input("initial")).unwrap();
    admit(&mut task, "instance");
    apply(
        &mut task,
        Event::ExecutionReleased {
            input: input("requeue"),
        },
    );
    assert_eq!(task.phase(), TaskPhase::InProgress);
    assert!(task.execution().is_none());
    assert_eq!(task.pending_inputs(), vec![&input("initial")], "the launch input was never consumed");
    assert!(!task.holds_slot());

    let mut task = running();
    apply(
        &mut task,
        Event::ExecutionReleased {
            input: input("requeue"),
        },
    );
    assert_eq!(task.pending_inputs(), vec![&input("requeue")]);
    admit(&mut task, "second");
    assert_eq!(task.execution().unwrap().generation(), 2);

    let mut task = running();
    apply(&mut task, Event::Present { delivery: "delivery".into() });
    apply(&mut task, Event::ExecutionReleased { input: input("requeue") });
    assert_eq!(task.pending_inputs(), vec![&input("requeue")], "a new execution would start with it");
    apply(&mut task, Event::Accept { delivery: "delivery".into(), merge: None });
    apply(&mut task, Event::Finish { intent: FinishIntent::Complete, cleanup: operation("cleanup"), post_merge: None });
    assert_eq!(task.drain().cloned().collect::<Vec<_>>(), vec![DrainObligation::Cleanup(operation("cleanup"))],
        "with no execution to take it, a continuation input does not hold back completion");
    let mut task = running();
    apply(&mut task, Event::Present { delivery: "delivery".into() });
    apply(&mut task, Event::HandBack { delivery: "delivery".into(), input: input("changes") });
    apply(&mut task, Event::Present { delivery: "again".into() });
    apply(&mut task, Event::Accept { delivery: "again".into(), merge: None });
    assert_eq!(
        task.apply(task.revision(), Event::Finish { intent: FinishIntent::Complete, cleanup: operation("cleanup"), post_merge: None }),
        Err(Refusal::InvalidState),
        "an execution that never took the user's changes cannot complete"
    );

    let mut task = running();
    fact(
        &mut task,
        RuntimeFact::WorkStarted {
            turn: turn("root"),
            work: work("background"),
        },
    );
    assert_eq!(
        task.apply(
            task.revision(),
            Event::ExecutionReleased {
                input: input("requeue")
            }
        ),
        Err(Refusal::InvalidState),
        "work it still owns cannot be released in silence"
    );
    assert_eq!(task.activity(), ActivityView::Working);

    let mut task = running();
    apply(
        &mut task,
        Event::Finish {
            intent: FinishIntent::Cancel,
            cleanup: operation("cleanup"),
            post_merge: None,
        },
    );
    assert_eq!(
        task.apply(
            task.revision(),
            Event::ExecutionReleased {
                input: input("requeue")
            }
        ),
        Err(Refusal::InvalidState),
        "a finishing task drains its execution instead"
    );
}

#[test]
fn empty_or_self_dependencies_and_empty_identities_are_rejected() {
    assert_eq!(InputId::new("  "), Err(IdentityError::EmptyIdentity));
    assert_eq!(
        TaskLifecycle::planned(TaskId::from(""), input("initial")),
        Err(Refusal::EmptyIdentity)
    );
    let mut task = TaskLifecycle::planned(TaskId::from("task"), input("initial")).unwrap();
    assert_eq!(
        task.apply(
            task.revision(),
            Event::WaitForDependencies {
                dependencies: vec![]
            }
        ),
        Err(Refusal::EmptyObligation)
    );
    assert_eq!(
        task.apply(
            task.revision(),
            Event::WaitForDependencies {
                dependencies: vec![TaskId::from("task")]
            }
        ),
        Err(Refusal::SelfDependency)
    );
    apply(
        &mut task,
        Event::WaitForDependencies {
            dependencies: vec![TaskId::from("dependency")],
        },
    );
    assert!(task.execution().is_none());
    assert_eq!(try_admit(&mut task), Err(Refusal::AwaitsTasks));
    apply(&mut task, Event::DependenciesLanded);
    admit(&mut task, "instance");
}

#[test]
fn concurrent_callbacks_are_answered_independently_and_survive_a_delivery() {
    let mut task = running();
    fact(
        &mut task,
        RuntimeFact::WorkStarted {
            turn: turn("root"),
            work: work("child"),
        },
    );
    for id in ["first", "second"] {
        fact(
            &mut task,
            RuntimeFact::Ask {
                card: id.into(),
                callback: CallbackId::new(id).unwrap(),
                reason: WaitReason::Permission,
            },
        );
    }
    apply(
        &mut task,
        Event::Present {
            delivery: "result".into(),
        },
    );
    assert_eq!(task.cards().len(), 2);
    assert!(task.holds_slot());
    apply(
        &mut task,
        Event::Decide {
            card: "second".into(),
            decision: Decision::Allow,
        },
    );
    assert_eq!(
        task.cards(),
        vec![(&InteractionId::from("first"), WaitReason::Permission)]
    );
    fact(
        &mut task,
        RuntimeFact::CallbackSettled {
            callback: CallbackId::new("second").unwrap(),
            continuation: continuation("second-wake"),
        },
    );
    assert_eq!(task.delivery(), Some(&InteractionId::from("result")));
    assert!(task.holds_slot());
}

#[test]
fn completion_cannot_erase_an_unanswered_business_question() {
    let mut task = running();
    apply(
        &mut task,
        Event::Present {
            delivery: "result".into(),
        },
    );
    apply(
        &mut task,
        Event::Ask {
            card: "question".into(),
        },
    );
    apply(
        &mut task,
        Event::Accept {
            delivery: "result".into(),
            merge: None,
        },
    );
    let before = format!("{task:?}");
    assert_eq!(
        task.apply(
            task.revision(),
            Event::Finish {
                intent: FinishIntent::Complete,
                cleanup: operation("cleanup"),
                post_merge: None
            }
        ),
        Err(Refusal::InvalidState)
    );
    assert_eq!(format!("{task:?}"), before);
    assert_eq!(
        task.cards(),
        vec![(&InteractionId::from("question"), WaitReason::Question)]
    );
}

#[test]
fn process_exit_preserves_permissions_and_adds_an_actionable_recovery_obligation() {
    let mut task = running();
    let callback = CallbackId::new("permission").unwrap();
    fact(
        &mut task,
        RuntimeFact::Ask {
            card: "permission".into(),
            callback: callback.clone(),
            reason: WaitReason::Permission,
        },
    );
    fact(
        &mut task,
        RuntimeFact::ResourceReleased {
            problem_card: "recovery".into(),
        },
    );
    assert_eq!(task.cards().len(), 2);
    assert_eq!(
        task.apply(
            task.revision(),
            Event::RetireReleasedExecution {
                problem_card: "recovery".into(),
                input: input("retry")
            }
        ),
        Err(Refusal::InvalidState)
    );
    fact(
        &mut task,
        RuntimeFact::CallbackAborted {
            callback,
            unheard_card: "unused".into(),
        },
    );
    assert_eq!(
        task.cards(),
        vec![(&InteractionId::from("recovery"), WaitReason::Recovery)]
    );
    apply(
        &mut task,
        Event::RetireReleasedExecution {
            problem_card: "recovery".into(),
            input: input("retry"),
        },
    );
    assert!(task.execution().is_none());
}

#[test]
fn aborting_the_last_callback_does_not_leave_an_open_task_silently_resting() {
    let mut task = running();
    let callback = CallbackId::new("permission").unwrap();
    fact(
        &mut task,
        RuntimeFact::Ask {
            card: "permission".into(),
            callback: callback.clone(),
            reason: WaitReason::Permission,
        },
    );
    fact(
        &mut task,
        RuntimeFact::TurnEnded {
            turn: turn("root"),
            unheard_card: "unused".into(),
            wake: None,
            awaits: None,
            stalled: false,
        },
    );
    fact(
        &mut task,
        RuntimeFact::CallbackAborted {
            callback,
            unheard_card: "unheard".into(),
        },
    );
    assert_eq!(
        task.cards(),
        vec![(&InteractionId::from("unheard"), WaitReason::Unheard)]
    );
    assert!(!task.holds_slot());
}

#[test]
fn implementation_and_changes_requested_stages_survive_queueing_and_recovery() {
    let mut task = running();
    apply(&mut task, Event::PlanApproved);
    assert_eq!(task.stage(), Some(WorkStage::Implement));
    fact(
        &mut task,
        RuntimeFact::ResourceReleased {
            problem_card: "recovery".into(),
        },
    );
    apply(
        &mut task,
        Event::RetireReleasedExecution {
            problem_card: "recovery".into(),
            input: input("retry"),
        },
    );
    admit(&mut task, "second");
    assert_eq!(task.stage(), Some(WorkStage::Implement));
    fact(&mut task, RuntimeFact::ResourceAvailable);
    fact(
        &mut task,
        RuntimeFact::TurnStarted {
            turn: turn("second"),
            trigger: Trigger::Input(input("retry")),
        },
    );
    apply(
        &mut task,
        Event::Present {
            delivery: "result".into(),
        },
    );
    fact(
        &mut task,
        RuntimeFact::TurnEnded {
            turn: turn("second"),
            unheard_card: "unused".into(),
            wake: None,
            awaits: None,
            stalled: false,
        },
    );
    apply(
        &mut task,
        Event::HandBack {
            delivery: "result".into(),
            input: input("changes"),
        },
    );
    assert_eq!(task.stage(), Some(WorkStage::ChangesRequested));
}

#[test]
fn pause_blocks_new_admission_and_cannot_be_answered_as_an_ordinary_question() {
    let mut task = TaskLifecycle::planned(TaskId::from("task"), input("initial")).unwrap();
    apply(
        &mut task,
        Event::Pause {
            card: "pause".into(),
            owner: Owner::User,
        },
    );
    assert_eq!(
        task.apply(
            task.revision(),
            Event::Answer {
                card: "pause".into(),
                input: input("bypass")
            }
        ),
        Err(Refusal::InvalidState)
    );
    assert_eq!(
        task.apply(
            task.revision(),
            Event::Admit {
                node: "node".into(),
                conversation: ConversationId::new("conversation").unwrap(),
                instance: InstanceId::new("instance").unwrap(),
                host: HostId::new("host").unwrap()
            }
        ),
        Err(Refusal::InvalidState)
    );
    apply(
        &mut task,
        Event::Resume {
            card: "pause".into(),
            input: input("resume"),
        },
    );
    admit(&mut task, "instance");
}

#[test]
fn a_turn_that_ends_with_nothing_running_waits_on_the_user_who_is_asked_how_it_goes_on() {
    let mut task = running();
    assert_eq!(task.live(), Some(LiveState::Working(Worker::Turn)));
    fact(&mut task, RuntimeFact::TurnEnded { turn: turn("root"), unheard_card: "unheard".into(), wake: None, awaits: None, stalled: false });
    assert_eq!(task.live(), Several::new([InteractionId::from("unheard")]).map(LiveState::WaitingUser));
}

fn ended(task: &mut TaskLifecycle, root: &str, wake: Option<&str>, awaits: Option<Await>) {
    fact(task, RuntimeFact::TurnEnded { turn: turn(root), unheard_card: InteractionId::from(format!("unheard-{root}")), wake: wake.map(input), awaits, stalled: false });
}
fn started(task: &mut TaskLifecycle, root: &str, by: &str) {
    fact(task, RuntimeFact::TurnStarted { turn: turn(root), trigger: Trigger::Input(input(by)) });
}

#[test]
fn an_empty_turn_is_handed_back_three_times_and_then_goes_to_the_orchestrator() {
    let mut task = running();
    stalled(&mut task, "root", Some("wake-1"));
    assert!(task.cards().is_empty(), "the first empty turn asks nobody");
    assert_eq!(task.pending_inputs(), vec![&input("wake-1")], "it hands the node back its turn with what happened");
    assert_eq!(task.live(), Some(LiveState::Working(Worker::Alondra(Step::Delivering))));
    for n in 2..=EMPTY_TURN_WAKES {
        let (root, wake) = (format!("woken-{}", n - 1), format!("wake-{n}"));
        started(&mut task, &root, &format!("wake-{}", n - 1));
        stalled(&mut task, &root, Some(&wake));
        assert!(task.cards().is_empty(), "empty turn {n} still asks nobody");
        assert_eq!(task.pending_inputs(), vec![&input(&wake)]);
    }
    assert_eq!(task.empty_turns(), EMPTY_TURN_WAKES);
    started(&mut task, "woken-3", "wake-3");
    stalled(&mut task, "woken-3", Some("wake-4"));
    assert!(task.pending_inputs().is_empty(), "a fourth wake in a row is never sent");
    let case = InteractionId::from("stalled-woken-3");
    assert_eq!(task.cards(), [(&case, WaitReason::Unheard)]);
    assert_eq!(task.card_owner(&case), Some(Owner::Orchestrator), "the fourth empty turn is the orchestrator's case");
}

#[test]
fn progress_resets_the_count_of_empty_turns() {
    let mut task = running();
    stalled(&mut task, "root", Some("wake-1"));
    started(&mut task, "woken-1", "wake-1");
    stalled(&mut task, "woken-1", Some("wake-2"));
    assert_eq!(task.empty_turns(), 2);
    started(&mut task, "woken-2", "wake-2");
    fact(&mut task, RuntimeFact::Ask { card: "permission".into(), callback: CallbackId::new("permission").unwrap(), reason: WaitReason::Permission });
    apply(&mut task, Event::Decide { card: "permission".into(), decision: Decision::Allow });
    fact(&mut task, RuntimeFact::CallbackSettled { callback: CallbackId::new("permission").unwrap(), continuation: continuation("allowed") });
    fact(&mut task, RuntimeFact::ContinuationConsumed { continuation: continuation("allowed") });
    stalled(&mut task, "woken-2", Some("wake-3"));
    assert_eq!(task.empty_turns(), 1, "the node's card starts the count again");
    assert_eq!(task.pending_inputs(), vec![&input("wake-3")]);
}

#[test]
fn any_new_fact_between_two_empty_turns_counts_from_zero_again() {
    let user_told = |task: &mut TaskLifecycle| {
        started(task, "woken", "wake");
        apply(task, Event::Tell { input: input("told"), answers: None });
        fact(task, RuntimeFact::InputConsumed { input: input("told") });
    };
    let own_work = |task: &mut TaskLifecycle| {
        started(task, "woken", "wake");
        fact(task, RuntimeFact::WorkStarted { turn: turn("woken"), work: work("child") });
        fact(task, RuntimeFact::WorkEnded { work: work("child"), continuation: continuation("child-done") });
        fact(task, RuntimeFact::ContinuationConsumed { continuation: continuation("child-done") });
    };
    let asked = |task: &mut TaskLifecycle| {
        started(task, "woken", "wake");
        fact(task, RuntimeFact::Ask { card: "permission".into(), callback: CallbackId::new("permission").unwrap(), reason: WaitReason::Permission });
        apply(task, Event::Decide { card: "permission".into(), decision: Decision::Allow });
        fact(task, RuntimeFact::CallbackSettled { callback: CallbackId::new("permission").unwrap(), continuation: continuation("allowed") });
        fact(task, RuntimeFact::ContinuationConsumed { continuation: continuation("allowed") });
    };
    let cases: [(&str, &dyn Fn(&mut TaskLifecycle), &str); 3] = [("told", &user_told, "woken"), ("own work", &own_work, "woken"), ("a card", &asked, "woken")];
    for (between, step, root) in cases {
        let mut task = running();
        ended(&mut task, "root", Some("wake"), None);
        step(&mut task);
        ended(&mut task, root, Some("wake-again"), None);
        assert!(task.cards().is_empty(), "{between}: the user is not asked yet");
        assert!(task.pending_inputs().contains(&&input("wake-again")), "{between}: the node is woken again");
    }
}

#[test]
fn a_turn_recorded_before_wakes_existed_asks_the_user_at_once() {
    let mut task = running();
    ended(&mut task, "root", None, None);
    assert_eq!(task.live(), Several::new([InteractionId::from("unheard-root")]).map(LiveState::WaitingUser));
}

#[test]
fn a_wake_the_turn_end_does_not_need_is_ignored() {
    let mut task = running();
    fact(&mut task, RuntimeFact::WorkStarted { turn: turn("root"), work: work("child") });
    fact(&mut task, RuntimeFact::TurnEnded { turn: turn("root"), unheard_card: "unheard".into(), wake: Some(input("wake")), awaits: None, stalled: false });
    assert_eq!(task.activity(), ActivityView::OwnWork, "work of its own explains the turn");
    assert!(task.pending_inputs().is_empty(), "nothing wakes the node");
    assert!(task.cards().is_empty());
}

fn stalled(task: &mut TaskLifecycle, root: &str, wake: Option<&str>) {
    fact(task, RuntimeFact::TurnEnded { turn: turn(root), unheard_card: InteractionId::from(format!("stalled-{root}")), wake: wake.map(input), awaits: None, stalled: true });
}

/// `EMPTY_TURN_WAKES` turns in a row that end empty, each handed back to the node, and the turn
/// the last wake starts, "woken", still running.
fn handed_back_until_the_limit(task: &mut TaskLifecycle) {
    stalled(task, "root", Some("wake-1"));
    for n in 1..EMPTY_TURN_WAKES {
        started(task, &format!("woken-{n}"), &format!("wake-{n}"));
        stalled(task, &format!("woken-{n}"), Some(&format!("wake-{}", n + 1)));
    }
    started(task, "woken", &format!("wake-{EMPTY_TURN_WAKES}"));
}

/// A node that stops is Alondra's to fix: the first empty turns wake it, and the next one waits on
/// the orchestrator, never on the user, until something tells the node how it goes on.
#[test]
fn an_empty_turn_past_the_wakes_waits_on_the_orchestrator_never_on_the_user() {
    let mut task = running();
    stalled(&mut task, "root", Some("wake"));
    assert_eq!(task.pending_inputs(), vec![&input("wake")], "the first stop wakes the node");
    let mut task = running();
    handed_back_until_the_limit(&mut task);
    stalled(&mut task, "woken", None);
    assert_eq!(task.cards(), [(&InteractionId::from("stalled-woken"), WaitReason::Unheard)]);
    assert_eq!(task.live(), Some(LiveState::Working(Worker::Alondra(Step::Answering))), "the orchestrator settles it");
    assert!(!task.holds_slot(), "nothing runs while the orchestrator settles it");
    apply(&mut task, Event::Answer { card: "stalled-woken".into(), input: input("instruction") });
    assert_eq!(task.pending_inputs(), vec![&input("instruction")], "its instruction reaches the node");
}

#[test]
fn a_delivery_ends_the_case_of_a_stopped_node() {
    let mut task = running();
    handed_back_until_the_limit(&mut task);
    stalled(&mut task, "woken", None);
    apply(&mut task, Event::Present { delivery: "result".into() });
    assert!(task.cards().is_empty(), "the orchestrator no longer settles anything: {:?}", task.cards());
    assert_eq!(task.live(), Several::new([InteractionId::from("result")]).map(LiveState::WaitingUser), "the delivery waits for the user's review");
}

/// t-duo-parcel, 25 October: its node presented its PR and went on working, and the task read
/// «Delivered» beside a node at work. With its delivery open, a turn that runs, the one that
/// presented it too, or the wake that starts one, is work; once nothing runs it waits for the review.
#[test]
fn a_delivery_under_review_is_work_while_a_turn_runs_and_waits_for_the_user_once_none_does() {
    let mut task = running();
    apply(&mut task, Event::Present { delivery: "result".into() });
    let review = Several::new([InteractionId::from("result")]).map(LiveState::WaitingUser);
    assert_eq!(task.working_on_delivery(), Some(Worker::Turn), "the turn that presented it goes on");
    fact(&mut task, RuntimeFact::WorkStarted { turn: turn("root"), work: work("tests") });
    ended(&mut task, "root", None, None);
    assert_eq!((task.working_on_delivery(), task.live()), (None, review.clone()), "work left running after the turn is no turn");
    fact(&mut task, RuntimeFact::WorkEnded { work: work("tests"), continuation: continuation("done") });
    assert_eq!(task.working_on_delivery(), Some(Worker::Alondra(Step::Waking)), "the wake starts a turn");
    fact(&mut task, RuntimeFact::TurnStarted { turn: turn("woken"), trigger: Trigger::OwnedContinuation(continuation("done")) });
    assert_eq!(task.working_on_delivery(), Some(Worker::Turn));
    ended(&mut task, "woken", None, None);
    assert_eq!((task.working_on_delivery(), task.live()), (None, review.clone()), "nothing runs: it waits for the review");
    apply(&mut task, Event::Tell { input: input("told"), answers: None });
    assert_eq!(task.working_on_delivery(), Some(Worker::Alondra(Step::Delivering)));
    started(&mut task, "told", "told");
    assert_eq!(task.working_on_delivery(), Some(Worker::Turn));
    ended(&mut task, "told", None, None);
    assert_eq!((task.working_on_delivery(), task.live()), (None, review));
}

#[test]
fn a_lapsed_wait_with_nothing_told_waits_on_the_orchestrator_once_the_node_was_woken() {
    let mut task = running();
    handed_back_until_the_limit(&mut task);
    fact(&mut task, RuntimeFact::TurnEnded { turn: turn("woken"), unheard_card: "stalled-woken".into(), wake: None, awaits: Some(Await::Orchestrator("question".into())), stalled: true });
    apply(&mut task, Event::AwaitEnded { unheard_card: "stalled-woken".into(), wake: None, stalled: true });
    assert_eq!(task.live(), Some(LiveState::Working(Worker::Alondra(Step::Answering))));
    apply(&mut task, Event::Tell { input: input("told"), answers: None });
    assert_eq!(task.live(), Some(LiveState::Working(Worker::Alondra(Step::Delivering))), "the user's word answers the case too");
}

#[test]
fn a_stopped_host_keeps_the_instruction_queued_behind_its_turn() {
    let mut task = running();
    apply(&mut task, Event::Tell { input: input("next-instruction"), answers: None });
    fact(&mut task, RuntimeFact::HostStopped { unheard_card: card("stopped") });
    assert!(task.cards().is_empty());
    assert_eq!(task.pending_inputs(), [&input("next-instruction")]);
    assert_eq!(task.live(), Some(LiveState::Working(Worker::Alondra(Step::Delivering))));
}

#[test]
fn a_turn_that_ends_on_a_recorded_wait_is_that_wait_until_its_input_arrives() {
    for (awaits, live) in [
        (Await::Instruction, Some(LiveState::Paused)),
        (Await::User("question".into()), Several::new([InteractionId::from("question")]).map(LiveState::WaitingUser)),
        (Await::Orchestrator("message".into()), Some(LiveState::Working(Worker::Alondra(Step::Answering)))),
        (Await::Machine, Some(LiveState::WaitingCapacity(Capacity::Machine))),
        (Await::Github, Some(LiveState::WaitingCapacity(Capacity::Github))),
        (Await::Tasks(Several::new([TaskId::from("dependency")]).unwrap()), Several::new([TaskId::from("dependency")]).map(LiveState::WaitingTask)),
    ] {
        let mut task = running();
        ended(&mut task, "root", None, Some(awaits.clone()));
        assert!(task.cards().is_empty(), "{awaits:?}: no card asks how it goes on");
        assert_eq!(task.live(), live, "{awaits:?}");
        assert!(!task.holds_slot(), "{awaits:?}: nothing runs");
        apply(&mut task, Event::Tell { input: input("answer"), answers: None });
        assert_eq!(task.awaits(), None, "{awaits:?}: the input that ends the wait moves it on");
        assert_eq!(task.live(), Some(LiveState::Working(Worker::Alondra(Step::Delivering))), "{awaits:?}");
    }
    let mut task = running();
    let stamp = task.execution().unwrap().clone();
    let cursor = task.cursor().unwrap() + 1;
    let fact = RuntimeFact::TurnEnded { turn: turn("root"), unheard_card: "unheard".into(), wake: None, awaits: Some(Await::Tasks(Several::new([TaskId::from("task")]).unwrap())), stalled: false };
    assert_eq!(task.apply(task.revision(), Event::Runtime { stamp, cursor, fact }), Err(Refusal::SelfDependency));
}

#[test]
fn a_pause_waits_on_who_it_names() {
    for (owner, live) in [
        (Owner::User, Several::new([InteractionId::from("pause")]).map(LiveState::WaitingUser)),
        (Owner::Capacity(Capacity::Machine), Some(LiveState::WaitingCapacity(Capacity::Machine))),
        (Owner::Capacity(Capacity::Usage), Some(LiveState::WaitingCapacity(Capacity::Usage))),
        (Owner::Capacity(Capacity::ClaudeApi), Some(LiveState::WaitingCapacity(Capacity::ClaudeApi))),
    ] {
        let mut task = running();
        apply(&mut task, Event::Pause { card: "pause".into(), owner });
        assert_eq!(task.live(), live, "{owner:?}");
    }
    let mut task = running();
    assert_eq!(task.apply(task.revision(), Event::Pause { card: "pause".into(), owner: Owner::Capacity(Capacity::Gate) }), Err(Refusal::InvalidState), "the gate holds a task only before it starts");
}

/// A pause the node took mid-turn holds the turn's end too: the turn ends on the pause, not on a
/// card that asks how the task goes on, and the pause ends without a new input only once what the
/// task goes on with already waits for its node.
#[test]
fn a_pause_ends_without_a_new_input_only_once_the_task_has_something_to_go_on_with() {
    let mut task = running();
    apply(&mut task, Event::Pause { card: "pause".into(), owner: Owner::Capacity(Capacity::Machine) });
    fact(&mut task, RuntimeFact::TurnEnded { turn: turn("root"), unheard_card: "unheard".into(), wake: None, awaits: None, stalled: false });
    assert_eq!(task.live(), Some(LiveState::WaitingCapacity(Capacity::Machine)));
    assert!(!task.holds_slot(), "a resting execution on a pause takes no slot");
    assert_eq!(task.apply(task.revision(), Event::EndPause { card: "pause".into() }), Err(Refusal::InvalidState),
        "nothing tells the resting node how it goes on");
    apply(&mut task, Event::Tell { input: input("go-on"), answers: None });
    assert_eq!(task.live(), Some(LiveState::WaitingCapacity(Capacity::Machine)), "what it was told waits for the pause to end");
    apply(&mut task, Event::EndPause { card: "pause".into() });
    assert_eq!(task.live(), Some(LiveState::Working(Worker::Alondra(Step::Delivering))));
    assert_eq!(task.apply(task.revision(), Event::EndPause { card: "pause".into() }), Err(Refusal::InvalidState), "no pause holds it any more");

    let mut task = running();
    apply(&mut task, Event::Pause { card: "pause".into(), owner: Owner::User });
    apply(&mut task, Event::Tell { input: input("resume"), answers: None });
    fact(&mut task, RuntimeFact::TurnEnded { turn: turn("root"), unheard_card: "unheard".into(), wake: None, awaits: None, stalled: false });
    assert_eq!(task.activity(), ActivityView::Resting, "what it was told inside its turn waits for the pause to end");
    apply(&mut task, Event::EndPause { card: "pause".into() });
    assert_eq!(task.live(), Some(LiveState::Working(Worker::Alondra(Step::Delivering))), "the pause's end hands it what it was told");
}

/// 26 Oct, t-alpha-report-1-local: the turn that read the notification of the node's background
/// work never reached Alondra, so its continuation still waited. The next turn, which «sigue»
/// started, ended with that continuation waiting again, nothing woke the node, and the task stayed
/// at work with nothing working for it for three hours.
#[test]
fn a_turn_takes_up_the_notifications_waiting_as_it_starts_and_its_empty_end_wakes_the_node() {
    let mut task = running();
    fact(&mut task, RuntimeFact::WorkStarted { turn: turn("root"), work: work("child") });
    fact(&mut task, RuntimeFact::TurnEnded { turn: turn("root"), unheard_card: "unheard".into(), wake: None, awaits: None, stalled: false });
    fact(&mut task, RuntimeFact::WorkEnded { work: work("child"), continuation: continuation("wake") });
    assert_eq!(task.activity(), ActivityView::Continuation);
    apply(&mut task, Event::Tell { input: input("told"), answers: None });
    fact(&mut task, RuntimeFact::TurnStarted { turn: turn("told"), trigger: Trigger::Input(input("told")) });
    fact(&mut task, RuntimeFact::TurnEnded { turn: turn("told"), unheard_card: "unheard-told".into(), wake: Some(input("wake")), awaits: None, stalled: false });
    assert_eq!(task.pending_inputs(), vec![&input("wake")], "the empty turn wakes the node");
    assert_eq!(task.activity(), ActivityView::Starting);
    assert!(task.cards().is_empty(), "nobody is asked yet");
}

/// Codex reports reading a finished child's continuation after the turn that reads it has started;
/// that turn already took it, so the report is accepted, and a second report of it changes nothing.
#[test]
fn a_provider_reporting_the_continuation_its_turn_took_is_accepted_and_a_repeated_report_changes_nothing() {
    let mut task = running();
    fact(&mut task, RuntimeFact::WorkStarted { turn: turn("root"), work: work("child") });
    fact(&mut task, RuntimeFact::TurnEnded { turn: turn("root"), unheard_card: "unheard".into(), wake: None, awaits: None, stalled: false });
    fact(&mut task, RuntimeFact::WorkEnded { work: work("child"), continuation: continuation("child-done") });
    apply(&mut task, Event::Tell { input: input("told"), answers: None });
    fact(&mut task, RuntimeFact::TurnStarted { turn: turn("told"), trigger: Trigger::Input(input("told")) });
    fact(&mut task, RuntimeFact::ContinuationConsumed { continuation: continuation("child-done") });
    let read = (task.activity(), task.turn().cloned(), task.pending_inputs().len());
    fact(&mut task, RuntimeFact::ContinuationConsumed { continuation: continuation("child-done") });
    assert_eq!((task.activity(), task.turn().cloned(), task.pending_inputs().len()), read, "a continuation is read once");
    fact(&mut task, RuntimeFact::TurnEnded { turn: turn("told"), unheard_card: "unheard-told".into(), wake: None, awaits: None, stalled: false });
    assert_eq!(task.activity(), ActivityView::Resting);
}

/// A journal recorded before turns took up their notifications replays as it was recorded: a turn
/// started with two notifications waiting and ended without a wake leaves them waiting, and the
/// session ending then resumes the node (t-85fa650b… on 26 October; 0.3.8 refused its revision 60).
#[test]
fn a_turn_that_ends_without_a_wake_leaves_the_notifications_it_found_waiting() {
    let mut task = running();
    fact(&mut task, RuntimeFact::WorkStarted { turn: turn("root"), work: work("first") });
    fact(&mut task, RuntimeFact::WorkStarted { turn: turn("root"), work: work("second") });
    fact(&mut task, RuntimeFact::TurnEnded { turn: turn("root"), unheard_card: "unheard".into(), wake: None, awaits: None, stalled: false });
    fact(&mut task, RuntimeFact::WorkEnded { work: work("first"), continuation: continuation("first-done") });
    fact(&mut task, RuntimeFact::WorkEnded { work: work("second"), continuation: continuation("second-done") });
    apply(&mut task, Event::Tell { input: input("told"), answers: None });
    fact(&mut task, RuntimeFact::TurnStarted { turn: turn("told"), trigger: Trigger::Input(input("told")) });
    fact(&mut task, RuntimeFact::TurnEnded { turn: turn("told"), unheard_card: "unheard-told".into(), wake: None, awaits: None, stalled: false });
    assert_eq!(task.activity(), ActivityView::Continuation);
    fact(&mut task, RuntimeFact::HostEnded { unheard_card: card("session-ended"), resume: Some(input("resumed")), stalled: false, by_alondra: false });
    assert_eq!(task.pending_inputs(), vec![&input("resumed")]);
}

fn resting() -> TaskLifecycle {
    let mut task = running();
    ended(&mut task, "root", None, Some(Await::Instruction));
    task
}

#[test]
fn a_resting_execution_closes_its_host_and_nothing_else_of_the_task_changes() {
    let mut task = resting();
    let (phase, activity, resource, live) = (task.phase(), task.activity(), task.resource(), task.live());
    assert!(task.can_release_host());
    apply(&mut task, Event::HostReleased);
    assert!(task.host_released());
    assert!(!task.can_release_host(), "it has no host left to close");
    assert_eq!((task.phase(), task.activity(), task.resource(), task.live()), (phase, activity, resource, live));
    assert_eq!(task.cards(), vec![], "a closed host needs nobody's attention");
}

#[test]
fn an_input_to_a_released_session_waits_for_the_host_that_resumes_it() {
    let mut task = resting();
    apply(&mut task, Event::HostReleased);
    apply(&mut task, Event::Tell { input: input("told"), answers: None });
    assert_eq!(task.pending_inputs(), vec![&input("told")]);
    assert!(task.host_released(), "the input alone brings no host back");
    assert!(task.waits_for_slot(), "its turn waits for a slot like any other");
    assert!(task.cards().is_empty());
    assert!(!task.holds_slot(), "waiting for a slot takes none");
    apply(&mut task, Event::HostRetaken);
    assert!(!task.host_released());
    assert!(task.holds_slot(), "the node at work counts again");
    assert_eq!(task.pending_inputs(), vec![&input("told")], "the host that resumes takes it");
    assert_eq!(task.apply(task.revision(), Event::HostRetaken), Err(Refusal::InvalidState), "only a released session is taken back");
}

#[test]
fn a_host_with_anything_of_the_task_in_it_stays() {
    let refused = |mut task: TaskLifecycle, why: &str| {
        assert!(!task.can_release_host(), "{why}");
        assert_eq!(task.apply(task.revision(), Event::HostReleased), Err(Refusal::InvalidState), "{why}");
    };
    refused(running(), "a turn runs");
    let mut owned = running();
    fact(&mut owned, RuntimeFact::WorkStarted { turn: turn("root"), work: work("command") });
    ended(&mut owned, "root", None, None);
    assert_eq!(owned.activity(), ActivityView::OwnWork);
    refused(owned, "its own work runs after its turn");
    let mut told = resting();
    apply(&mut told, Event::Tell { input: input("told"), answers: None });
    refused(told, "an input waits");
    let mut asked = running();
    fact(&mut asked, RuntimeFact::Ask { card: InteractionId::from("permission"), callback: CallbackId::new("callback").unwrap(), reason: WaitReason::Permission });
    ended(&mut asked, "root", None, Some(Await::Instruction));
    refused(asked, "a callback only its host can answer is open");
}

/// 21 November: 75 nodes the user paused kept their hosts for days with nothing in them. What a
/// paused node goes on with waits in its task for the pause's end, so its host closes as a resting
/// one's does, and the pause's end hands it to the host that resumes the session.
#[test]
fn a_node_resting_on_a_pause_closes_its_host_and_the_end_of_the_pause_brings_one_back() {
    let mut task = running();
    apply(&mut task, Event::Pause { card: "pause".into(), owner: Owner::User });
    assert!(!task.can_release_host(), "the turn the pause cut is still open");
    apply(&mut task, Event::Tell { input: input("resume"), answers: None });
    ended(&mut task, "root", None, None);
    assert!(task.can_release_host(), "what it goes on with waits for the pause, not for its host");
    apply(&mut task, Event::HostReleased);
    assert!(task.host_released() && !task.waits_for_slot(), "the pause holds it: {task:?}");
    apply(&mut task, Event::EndPause { card: "pause".into() });
    assert!(task.waits_for_slot(), "its turn waits for a slot like any other");
    assert!(task.host_released(), "the end of the pause alone brings no host back");
    apply(&mut task, Event::HostRetaken);
    assert_eq!(task.pending_inputs(), vec![&input("resume")], "the host that resumes takes it");

    let mut told = resting();
    apply(&mut told, Event::Tell { input: input("told"), answers: None });
    apply(&mut told, Event::Pause { card: "pause".into(), owner: Owner::User });
    assert!(told.can_release_host(), "the input it was told waits for the pause too");
    fact(&mut told, RuntimeFact::InputHeld { input: input("told") });
    assert!(!told.can_release_host(), "an input its host holds keeps it");
}


use proptest::prelude::*;
proptest! {
    #![proptest_config(ProptestConfig {
        cases: 256,
        failure_persistence: None,
        rng_seed: proptest::test_runner::RngSeed::Fixed(0xa10d_a),
        ..ProptestConfig::default()
    })]
    #[test]
    fn every_live_task_is_in_one_owned_state(started in any::<bool>(), actions in prop::collection::vec(0u8..72, 1..160)) {
        let mut task = if started { running() } else { TaskLifecycle::planned(TaskId::from("task"), input("initial")).unwrap() };
        for action in actions {
            let Some(event) = arbitrary_event(&task, action) else { continue };
            let _ = task.apply(task.revision(), event);
            if task.can_release_host() {
                prop_assert!(task.activity() == ActivityView::Resting || (task.held_by_pause() && task.activity() == ActivityView::Starting),
                    "only a resting execution, or one a pause holds before its next input, closes its host: {:?}", task);
                prop_assert!((task.pending_inputs().is_empty() || task.held_by_pause()) && (task.post_merge().is_none() || task.in_review()), "nothing waits on its host, and work after a merge that has not happened is not running: {:?}", task);
            }
            let live = task.live();
            if matches!(task.phase(), TaskPhase::Unstarted | TaskPhase::Completed | TaskPhase::Cancelled) {
                prop_assert_eq!(live, None, "only a live task has a state: {:?}", task);
                continue;
            }
            let Some(live) = live else {
                return Err(TestCaseError::fail(format!("a live task waits on nobody: {task:?}")));
            };
            let cards: Vec<(InteractionId, WaitReason)> = task.cards().into_iter().map(|(card, reason)| (card.clone(), reason)).collect();
            match live {
                LiveState::Paused => prop_assert!(task.awaits() == Some(&Await::Instruction)),
                LiveState::RunningCommands => prop_assert!(task.awaits() == Some(&Await::Commands), "its node handed Alondra commands to run: {:?}", task),
                LiveState::WaitingUser(waiting) => for card in waiting.iter() {
                    prop_assert!(task.delivery() == Some(card) || cards.iter().any(|(held, _)| held == card) || task.awaits() == Some(&Await::User(card.clone())),
                        "the user is asked by a card the task holds or the question its node asked: {:?} in {:?}", card, task);
                },
                LiveState::WaitingTask(tasks) => for dependency in tasks.iter() {
                    prop_assert!(task.dependencies().contains(&dependency) || matches!(task.awaits(), Some(Await::Tasks(awaited)) if awaited.iter().any(|t| t == dependency)),
                        "it waits on a task it depends on: {:?}", task);
                },
                LiveState::WaitingCapacity(Capacity::Gate) => prop_assert!(task.execution().is_none() && !task.pending_inputs().is_empty(),
                    "the gate holds a task that waits to start: {:?}", task),
                LiveState::WaitingCapacity(Capacity::Machine) => prop_assert!(task.awaits() == Some(&Await::Machine) || cards.iter().any(|(_, reason)| *reason == WaitReason::Pause),
                    "a node that waits for the machine said so, or the gate paused it: {:?}", task),
                LiveState::WaitingCapacity(Capacity::Github) => prop_assert!(task.awaits() == Some(&Await::Github), "its delivery waits for GitHub to answer: {:?}", task),
                LiveState::WaitingCapacity(_) => prop_assert!(cards.iter().any(|(_, reason)| *reason == WaitReason::Pause), "capacity holds it through a pause: {:?}", task),
                LiveState::Working(Worker::Turn) => prop_assert!(task.turn().is_some(), "a turn runs: {:?}", task),
                LiveState::Working(Worker::OwnWork) => prop_assert!(task.activity() == ActivityView::OwnWork || task.drain().any(|o| matches!(o, DrainObligation::Work(_))), "its own work runs: {:?}", task),
                LiveState::Working(Worker::AfterMerge) => prop_assert!(task.post_merge().is_some(), "it runs what it declared for after the merge: {:?}", task),
                LiveState::Working(Worker::Alondra(_)) => {}
            }
        }
    }

    /// No turn that ends empty is left without its wake or its card, and the node is never woken
    /// more than `EMPTY_TURN_WAKES` times in a row: past them there is a fact other than the wakes'
    /// own turns.
    #[test]
    fn every_empty_turn_wakes_the_node_up_to_three_times_and_then_asks_the_user(started in any::<bool>(), actions in prop::collection::vec(prop_oneof![
        3 => prop::sample::select(vec![2u8, 3, 4, 6, 7, 17, 23, 36, 37, 38, 46, 47, 48, 49, 50, 52, 53]),
        1 => 0u8..56,
    ], 1..160)) {
        let mut task = if started { running() } else { TaskLifecycle::planned(TaskId::from("task"), input("initial")).unwrap() };
        let mut woke = 0;
        for action in actions {
            let Some(event) = arbitrary_event(&task, action) else { continue };
            let wake = match &event {
                Event::Runtime { fact: RuntimeFact::TurnEnded { wake: Some(wake), awaits: None, .. }, .. } => Some(wake.clone()),
                _ => None,
            };
            let pending_before: Vec<InputId> = task.pending_inputs().into_iter().cloned().collect();
            let waking = !pending_before.is_empty();
            let quiet = matches!(&event, Event::Runtime { fact: RuntimeFact::TurnStarted { trigger: Trigger::Input(by), .. }, .. } if by.as_str().starts_with("wake"))
                || matches!(&event, Event::RequestControl { .. } | Event::Runtime { fact: RuntimeFact::Notification | RuntimeFact::InterruptAccepted { .. } | RuntimeFact::ResourceAvailable, .. });
            let executing = task.phase() == TaskPhase::InProgress && task.cards().is_empty() && task.dependencies().is_empty();
            if task.apply(task.revision(), event).is_err() { continue }
            let Some(wake) = wake else {
                if !quiet { woke = 0; }
                continue;
            };
            let woken = task.pending_inputs().contains(&&wake) && !pending_before.contains(&wake);
            let explained = matches!(task.activity(), ActivityView::OwnWork | ActivityView::Continuation);
            prop_assert!(woken || waking || explained || !task.cards().is_empty() || !task.dependencies().is_empty() || task.phase() != TaskPhase::InProgress, "an accepted end that names a wake sends it, unless a wake is already on its way, the turn left work or a notification, the task waits on other tasks or is delivered, or someone is asked: {:?}", task);
            if woken {
                prop_assert!(woke < EMPTY_TURN_WAKES, "a node woken {} times in a row is not woken again before anything new: {:?}", woke, task);
            }
            if executing && task.activity() == ActivityView::Resting {
                prop_assert!(!task.cards().is_empty(), "an empty turn nobody wakes asks the user: {:?}", task);
            }
            woke = if woken { woke + 1 } else { 0 };
        }
    }

    /// A node that stops never puts a card in front of the user: whatever happens around its stops
    /// (wakes, waits that lapse, instructions, host ends, pauses, model changes), a stop's card is
    /// the orchestrator's, and the task never waits on the user for it.
    #[test]
    fn a_stop_never_waits_on_the_user(started in any::<bool>(), actions in prop::collection::vec(prop_oneof![
        4 => prop::sample::select(vec![2u8, 3, 4, 17, 23, 26, 44, 45, 47, 53, 57, 58, 59, 60, 61, 62, 63, 64, 65, 66]),
        1 => 0u8..72,
    ], 1..200)) {
        let mut task = if started { running() } else { TaskLifecycle::planned(TaskId::from("task"), input("initial")).unwrap() };
        let mut stops = std::collections::BTreeSet::new();
        for action in actions {
            let Some(event) = arbitrary_event(&task, action) else { continue };
            let stop = match &event {
                Event::Runtime { fact: RuntimeFact::TurnEnded { unheard_card, stalled: true, .. }, .. }
                | Event::AwaitEnded { unheard_card, stalled: true, .. } => Some(unheard_card.clone()),
                Event::Unfinished { unheard_card, .. } => Some(unheard_card.clone()),
                _ => None,
            };
            if task.apply(task.revision(), event).is_err() { continue }
            stops.extend(stop);
            if let Some(LiveState::WaitingUser(cards)) = task.live() {
                prop_assert!(cards.iter().all(|card| !stops.contains(card)), "a stop waits on the user: {:?}", task);
            }
        }
    }

    /// No history leaves a task in progress with no turn, no work of its node's own, no input on
    /// its way, no delivery and no wait someone owns. A continuation waiting when a turn starts is
    /// read by that turn; it stays the node's own only when the turn ends neither waking the node
    /// nor waiting on anything, as journals recorded before this rule did.
    #[test]
    fn no_task_in_progress_is_left_without_a_turn_work_a_delivery_or_an_owned_wait(started in any::<bool>(), actions in prop::collection::vec(prop_oneof![
        3 => prop::sample::select(vec![2u8, 3, 4, 5, 6, 7, 17, 36, 37, 38, 46, 47, 49, 56, 57, 58, 60, 65]),
        1 => 0u8..72,
    ], 1..160)) {
        let mut task = if started { running() } else { TaskLifecycle::planned(TaskId::from("task"), input("initial")).unwrap() };
        let (mut fresh, mut callback_waits) = (false, false);
        for action in actions {
            let Some(event) = arbitrary_event(&task, action) else { continue };
            let observed = event.clone();
            let before = task.activity();
            let before_turn = task.turn().cloned();
            if task.apply(task.revision(), event).is_err() { continue }
            match observed {
                Event::Runtime { fact: RuntimeFact::TurnStarted { turn, .. }, .. } if before_turn.as_ref() == Some(&turn) => {}
                Event::Runtime { fact: RuntimeFact::TurnStarted { .. }, .. } => fresh = callback_waits || matches!(before, ActivityView::Continuation | ActivityView::OwnWork) && fresh,
                Event::Runtime { fact: RuntimeFact::WorkEnded { .. }, .. } => fresh = true,
                Event::Decide { .. } | Event::Runtime { fact: RuntimeFact::CallbackSettled { .. } | RuntimeFact::AnsweredByPolicy { .. }, .. } => (fresh, callback_waits) = (true, true),
                _ => {}
            }
            if task.phase() != TaskPhase::InProgress { continue }
            let activity = task.activity();
            let owned = task.turn().is_some()
                || matches!(activity, ActivityView::OwnWork | ActivityView::Starting)
                || (activity == ActivityView::Continuation && fresh)
                || !task.pending_inputs().is_empty()
                || !task.cards().is_empty()
                || !task.dependencies().is_empty()
                || task.awaits().is_some();
            prop_assert!(owned, "nothing works for the task and nobody owns its wait: {:?}", task);
        }
    }

    #[test]
    fn arbitrary_histories_preserve_terminal_exclusion_and_atomic_rejections(started in any::<bool>(), actions in prop::collection::vec(0u8..72, 1..160)) {
        let mut task = if started { running() } else { TaskLifecycle::planned(TaskId::from("task"), input("initial")).unwrap() };
        for action in actions {
            let event = arbitrary_event(&task, action);
            let Some(event) = event else { continue };
            let host_ended = matches!(event, Event::Runtime { fact: RuntimeFact::HostEnded { .. }, .. });
            let open = matches!(task.activity(), ActivityView::Working | ActivityView::OwnWork | ActivityView::Continuation);
            let users = task.phase() == TaskPhase::InProgress
                || task.phase() != TaskPhase::Finishing && matches!(event, Event::Runtime { fact: RuntimeFact::HostEnded { resume: Some(_), .. }, .. });
            let revision = task.revision();
            let control = matches!(event, Event::RequestControl { .. });
            let before = format!("{task:?}");
            let observed = (task.phase(), task.activity(), task.cursor(), task.turn().cloned(), task.cards().len(), task.pending_inputs().len(), task.holds_slot());
            let moved = matches!(event, Event::MoveCard { .. });
            if task.apply(task.revision(), event).is_err() { prop_assert_eq!(format!("{task:?}"), before); }
            else if moved { prop_assert_eq!((task.phase(), task.activity(), task.cursor(), task.turn().cloned(), task.cards().len(), task.pending_inputs().len(), task.holds_slot()), observed); }
            else if control { prop_assert_eq!((task.phase(), task.activity(), task.cursor(), task.turn().cloned(), task.cards().len(), task.pending_inputs().len(), task.holds_slot()), observed); }
            if matches!(task.phase(), TaskPhase::Completed | TaskPhase::Cancelled) {
                prop_assert!(task.execution().is_none());
                prop_assert!(!task.holds_slot());
                prop_assert_eq!(task.activity(), ActivityView::None);
                prop_assert_eq!(task.drain().count(), 0);
            }
            if task.phase() == TaskPhase::Finishing { prop_assert!(task.drain().count() > 0); }
            if task.activity() == ActivityView::OwnWork && task.resource() == Some(ResourceEvidence::Available) && !task.answer_goes_on() { prop_assert!(task.holds_slot(), "a turn that ended on its own work keeps its slot once its host is seen: {:?}", task); }
            if host_ended && open && users && task.revision() != revision {
                prop_assert!(!task.pending_inputs().is_empty() || !task.cards().is_empty() || !task.dependencies().is_empty(),
                    "a session its host's end cut gets an input or a card when the user waits on it or a resumed session is told to go on: {:?}", task);
            }
            if task.phase() == TaskPhase::InProgress && task.activity() == ActivityView::Resting { prop_assert!(!task.cards().is_empty() || !task.dependencies().is_empty() || task.awaits().is_some()); }
            if let Some(stamp) = task.execution() { prop_assert_eq!(stamp.task(), task.task()); }
            prop_assert_eq!(task.turn_stop().is_some(), task.turn().is_some());
        }
    }

    /// A task never holds a slot while an answer of the user's waits for one to reach its turn.
    #[test]
    fn a_task_never_holds_a_slot_while_it_waits_for_one(started in any::<bool>(), actions in prop::collection::vec(prop_oneof![
        3 => prop::sample::select(vec![1u8, 2, 3, 4, 5, 6, 7, 15, 17, 29, 30, 36, 37, 44, 45, 69]),
        1 => 0u8..74,
    ], 1..160)) {
        let mut task = if started { running() } else { TaskLifecycle::planned(TaskId::from("task"), input("initial")).unwrap() };
        for action in actions {
            let Some(event) = arbitrary_event(&task, action) else { continue };
            let _ = task.apply(task.revision(), event);
            prop_assert!(!(task.answer_goes_on() && task.holds_slot()), "an answer waits for a slot while its turn holds one: {:?}", task);
        }
    }
}

#[test]
fn abort_after_answer_replaces_the_last_callback_wake_with_an_actionable_card() {
    let mut task = running();
    let callback = CallbackId::new("permission").unwrap();
    fact(
        &mut task,
        RuntimeFact::Ask {
            card: "permission".into(),
            callback: callback.clone(),
            reason: WaitReason::Permission,
        },
    );
    fact(
        &mut task,
        RuntimeFact::TurnEnded {
            turn: turn("root"),
            unheard_card: "unused".into(),
            wake: None,
            awaits: None,
            stalled: false,
        },
    );
    apply(
        &mut task,
        Event::Decide {
            card: "permission".into(),
            decision: Decision::Allow,
        },
    );
    assert_eq!(task.activity(), ActivityView::Continuation);
    fact(
        &mut task,
        RuntimeFact::CallbackAborted {
            callback,
            unheard_card: "unheard".into(),
        },
    );
    assert_eq!(
        task.cards(),
        vec![(&InteractionId::from("unheard"), WaitReason::Unheard)]
    );
    assert_eq!(task.activity(), ActivityView::Resting);
    assert!(!task.holds_slot());
}

#[test]
fn callbacks_can_settle_in_reverse_answer_order_without_losing_either_wake() {
    let mut task = running();
    for id in ["first", "second"] {
        fact(
            &mut task,
            RuntimeFact::Ask {
                card: id.into(),
                callback: CallbackId::new(id).unwrap(),
                reason: WaitReason::Permission,
            },
        );
    }
    fact(
        &mut task,
        RuntimeFact::TurnEnded {
            turn: turn("root"),
            unheard_card: "unused".into(),
            wake: None,
            awaits: None,
            stalled: false,
        },
    );
    for id in ["first", "second"] {
        apply(
            &mut task,
            Event::Decide {
                card: id.into(),
                decision: Decision::Allow,
            },
        );
    }
    fact(
        &mut task,
        RuntimeFact::CallbackSettled {
            callback: CallbackId::new("second").unwrap(),
            continuation: continuation("second-wake"),
        },
    );
    fact(
        &mut task,
        RuntimeFact::CallbackAborted {
            callback: CallbackId::new("first").unwrap(),
            unheard_card: "unused".into(),
        },
    );
    assert!(task.cards().is_empty());
    assert_eq!(task.activity(), ActivityView::Continuation);
    fact(
        &mut task,
        RuntimeFact::TurnStarted {
            turn: turn("resumed"),
            trigger: Trigger::OwnedContinuation(continuation("second-wake")),
        },
    );
    fact(
        &mut task,
        RuntimeFact::TurnEnded {
            turn: turn("resumed"),
            unheard_card: "unheard".into(),
            wake: None,
            awaits: None,
            stalled: false,
        },
    );
    assert_eq!(
        task.cards(),
        vec![(&InteractionId::from("unheard"), WaitReason::Unheard)]
    );
}

#[test]
fn a_permission_from_an_old_execution_cannot_attach_to_its_replacement() {
    let mut task = running();
    let old = task.execution().unwrap().clone();
    fact(
        &mut task,
        RuntimeFact::ResourceReleased {
            problem_card: "recovery".into(),
        },
    );
    apply(
        &mut task,
        Event::RetireReleasedExecution {
            problem_card: "recovery".into(),
            input: input("retry"),
        },
    );
    admit(&mut task, "replacement");
    fact(&mut task, RuntimeFact::ResourceAvailable);
    fact(
        &mut task,
        RuntimeFact::TurnStarted {
            turn: turn("replacement"),
            trigger: Trigger::Input(input("retry")),
        },
    );
    fact(&mut task, RuntimeFact::Notification);
    let before = format!("{task:?}");
    let result = task.apply(
        task.revision(),
        Event::Runtime {
            stamp: old,
            cursor: 4,
            fact: RuntimeFact::Ask {
                card: "obsolete-permission".into(),
                callback: CallbackId::new("obsolete").unwrap(),
                reason: WaitReason::Permission,
            },
        },
    );
    assert_eq!(result, Err(Refusal::StaleExecution));
    assert_eq!(format!("{task:?}"), before);
    assert!(task.cards().is_empty());
}

#[test]
fn dependency_wait_survives_permission_exit_and_replacement_retirement() {
    let mut task = running();
    apply(
        &mut task,
        Event::WaitForDependencies {
            dependencies: vec!["upstream".into()],
        },
    );
    let callback = CallbackId::new("permission").unwrap();
    fact(
        &mut task,
        RuntimeFact::Ask {
            card: "permission".into(),
            callback: callback.clone(),
            reason: WaitReason::Permission,
        },
    );
    fact(
        &mut task,
        RuntimeFact::ResourceReleased {
            problem_card: "recovery".into(),
        },
    );
    assert_eq!(task.dependencies(), vec![&TaskId::from("upstream")]);
    fact(
        &mut task,
        RuntimeFact::CallbackAborted {
            callback,
            unheard_card: "unused".into(),
        },
    );
    apply(
        &mut task,
        Event::RetireReleasedExecution {
            problem_card: "recovery".into(),
            input: input("retry"),
        },
    );
    assert_eq!(task.dependencies(), vec![&TaskId::from("upstream")]);
    assert!(task.execution().is_none());
    assert_eq!(
        task.apply(
            task.revision(),
            Event::Admit {
                node: "node".into(),
                conversation: ConversationId::new("conversation").unwrap(),
                instance: InstanceId::new("replacement").unwrap(),
                host: HostId::new("host").unwrap()
            }
        ),
        Err(Refusal::InvalidState)
    );
    apply(
        &mut task,
        Event::DependenciesResolved {
            input: input("resolved"),
        },
    );
    admit(&mut task, "replacement");
}

#[test]
fn a_blocked_delivery_keeps_its_work_and_cannot_be_accepted_before_unblocking() {
    let mut task = running();
    apply(
        &mut task,
        Event::WaitForDependencies {
            dependencies: vec!["upstream".into()],
        },
    );
    apply(
        &mut task,
        Event::Present {
            delivery: "result".into(),
        },
    );
    assert_eq!(task.dependencies(), vec![&TaskId::from("upstream")]);
    assert!(task.holds_slot());
    assert_eq!(
        task.apply(
            task.revision(),
            Event::Accept {
                delivery: "result".into(),
                merge: None
            }
        ),
        Err(Refusal::InvalidState)
    );
    apply(
        &mut task,
        Event::DeliveryUnblocked {
            delivery: "result".into(),
        },
    );
    assert!(task.dependencies().is_empty());
    apply(
        &mut task,
        Event::Accept {
            delivery: "result".into(),
            merge: None,
        },
    );
}

#[test]
fn exit_does_not_resolve_an_accepted_external_effect_or_allow_replay() {
    let mut task = running();
    fact(
        &mut task,
        RuntimeFact::EffectAccepted {
            operation: operation("external"),
        },
    );
    fact(
        &mut task,
        RuntimeFact::ResourceReleased {
            problem_card: "recovery".into(),
        },
    );
    assert_eq!(
        task.apply(
            task.revision(),
            Event::RetireReleasedExecution {
                problem_card: "recovery".into(),
                input: input("retry")
            }
        ),
        Err(Refusal::InvalidState)
    );
    apply(
        &mut task,
        Event::Finish {
            intent: FinishIntent::Cancel,
            cleanup: operation("cleanup"),
            post_merge: None,
        },
    );
    apply(
        &mut task,
        Event::DrainObserved {
            obligation: DrainObligation::Cleanup(operation("cleanup")),
        },
    );
    assert_eq!(task.phase(), TaskPhase::Finishing);
    assert!(
        task.drain()
            .any(|item| *item == DrainObligation::ExternalEffect(operation("external")))
    );
    apply(
        &mut task,
        Event::DrainObserved {
            obligation: DrainObligation::ExternalEffect(operation("external")),
        },
    );
    assert_eq!(task.phase(), TaskPhase::Cancelled);
}

#[test]
fn distinct_connection_and_exit_cards_are_retired_together_without_stranding_recovery() {
    let mut task = running();
    fact(
        &mut task,
        RuntimeFact::ConnectionLost {
            problem_card: "connection".into(),
        },
    );
    fact(
        &mut task,
        RuntimeFact::ResourceReleased {
            problem_card: "exit".into(),
        },
    );
    apply(
        &mut task,
        Event::RetireReleasedExecution {
            problem_card: "exit".into(),
            input: input("retry"),
        },
    );
    assert!(task.cards().is_empty());
    admit(&mut task, "replacement");
}

#[test]
fn repeated_pause_cannot_create_two_mutually_blocking_resume_cards() {
    let mut task = running();
    apply(
        &mut task,
        Event::Pause {
            card: "pause-a".into(),
            owner: Owner::User,
        },
    );
    assert_eq!(
        task.apply(
            task.revision(),
            Event::Pause {
                card: "pause-b".into(),
                owner: Owner::Capacity(Capacity::Usage),
            }
        ),
        Err(Refusal::DuplicateObligation)
    );
    fact(
        &mut task,
        RuntimeFact::TurnEnded {
            turn: turn("root"),
            unheard_card: "unused".into(),
            wake: None,
            awaits: None,
            stalled: false,
        },
    );
    apply(
        &mut task,
        Event::Resume {
            card: "pause-a".into(),
            input: input("resume"),
        },
    );
    assert!(task.cards().is_empty());
    assert_eq!(task.activity(), ActivityView::Starting);
}

#[test]
fn a_hand_back_while_work_runs_keeps_the_reply_until_its_consumption() {
    let mut task = running();
    fact(
        &mut task,
        RuntimeFact::WorkStarted {
            turn: turn("root"),
            work: work("child"),
        },
    );
    apply(
        &mut task,
        Event::Present {
            delivery: "result".into(),
        },
    );
    apply(
        &mut task,
        Event::HandBack {
            delivery: "result".into(),
            input: input("changes"),
        },
    );
    assert_eq!(task.stage(), Some(WorkStage::ChangesRequested));
    assert_eq!(task.pending_inputs(), vec![&input("changes")]);
    assert!(task.holds_slot());
    fact(
        &mut task,
        RuntimeFact::InputConsumed {
            input: input("changes"),
        },
    );
    assert!(task.pending_inputs().is_empty());
    assert!(task.holds_slot());
}

#[test]
fn answering_two_prelaunch_questions_preserves_initial_input_and_both_answers() {
    let mut task = TaskLifecycle::planned("task".into(), input("initial")).unwrap();
    for card in ["a", "b"] {
        apply(&mut task, Event::Ask { card: card.into() });
    }
    apply(
        &mut task,
        Event::Answer {
            card: "a".into(),
            input: input("answer-a"),
        },
    );
    apply(
        &mut task,
        Event::Answer {
            card: "b".into(),
            input: input("answer-b"),
        },
    );
    assert_eq!(
        task.pending_inputs(),
        vec![&input("initial"), &input("answer-a"), &input("answer-b")]
    );
    admit(&mut task, "instance");
    fact(&mut task, RuntimeFact::ResourceAvailable);
    fact(
        &mut task,
        RuntimeFact::TurnStarted {
            turn: turn("root"),
            trigger: Trigger::Input(input("initial")),
        },
    );
    assert_eq!(
        task.pending_inputs(),
        vec![&input("answer-a"), &input("answer-b")]
    );
}

#[test]
fn dependency_resolution_and_multiple_answers_keep_their_input_order() {
    let mut task = TaskLifecycle::planned("task".into(), input("initial")).unwrap();
    apply(
        &mut task,
        Event::WaitForDependencies {
            dependencies: vec!["upstream".into()],
        },
    );
    apply(
        &mut task,
        Event::Ask {
            card: "question".into(),
        },
    );
    apply(
        &mut task,
        Event::DependenciesResolved {
            input: input("dependency-resolved"),
        },
    );
    assert!(task.dependencies().is_empty());
    assert_eq!(
        task.pending_inputs(),
        vec![&input("initial"), &input("dependency-resolved")]
    );
    apply(
        &mut task,
        Event::Answer {
            card: "question".into(),
            input: input("answer"),
        },
    );
    assert_eq!(
        task.pending_inputs(),
        vec![
            &input("initial"),
            &input("dependency-resolved"),
            &input("answer")
        ]
    );
}

#[test]
fn drain_evidence_updates_process_activity_and_slot_projections_together() {
    let mut task = running();
    apply(
        &mut task,
        Event::Finish {
            intent: FinishIntent::Cancel,
            cleanup: operation("cleanup"),
            post_merge: None,
        },
    );
    apply(
        &mut task,
        Event::DrainObserved {
            obligation: DrainObligation::Execution(InstanceId::new("instance").unwrap()),
        },
    );
    assert_eq!(task.phase(), TaskPhase::Finishing);
    assert_eq!(task.resource(), Some(ResourceEvidence::Released));
    assert_eq!(task.activity(), ActivityView::Resting);
    assert!(!task.holds_slot());
}

#[test]
fn retirement_preserves_its_input_behind_a_dependency_until_later_consumption() {
    let mut task = running();
    apply(
        &mut task,
        Event::WaitForDependencies {
            dependencies: vec!["upstream".into()],
        },
    );
    fact(
        &mut task,
        RuntimeFact::ResourceReleased {
            problem_card: "recovery".into(),
        },
    );
    apply(
        &mut task,
        Event::RetireReleasedExecution {
            problem_card: "recovery".into(),
            input: input("retry"),
        },
    );
    assert_eq!(task.pending_inputs(), vec![&input("retry")]);
    apply(
        &mut task,
        Event::DependenciesResolved {
            input: input("resolved"),
        },
    );
    assert_eq!(
        task.pending_inputs(),
        vec![&input("retry"), &input("resolved")]
    );
    admit(&mut task, "replacement");
    fact(&mut task, RuntimeFact::ResourceAvailable);
    fact(
        &mut task,
        RuntimeFact::TurnStarted {
            turn: turn("replacement"),
            trigger: Trigger::Input(input("retry")),
        },
    );
    fact(
        &mut task,
        RuntimeFact::InputConsumed {
            input: input("resolved"),
        },
    );
    assert!(task.pending_inputs().is_empty());
}

#[test]
fn a_delivery_survives_exit_retirement_and_hand_back_without_losing_input() {
    let mut task = running();
    apply(
        &mut task,
        Event::Present {
            delivery: "result".into(),
        },
    );
    fact(
        &mut task,
        RuntimeFact::ResourceReleased {
            problem_card: "recovery".into(),
        },
    );
    apply(
        &mut task,
        Event::RetireReleasedExecution {
            problem_card: "recovery".into(),
            input: input("retry"),
        },
    );
    assert_eq!(task.delivery(), Some(&InteractionId::from("result")));
    assert_eq!(task.pending_inputs(), vec![&input("retry")]);
    apply(
        &mut task,
        Event::HandBack {
            delivery: "result".into(),
            input: input("changes"),
        },
    );
    assert_eq!(
        task.pending_inputs(),
        vec![&input("retry"), &input("changes")]
    );
    admit(&mut task, "replacement");
}

#[test]
fn callback_abort_promotes_a_waiting_business_input_instead_of_inventing_unheard() {
    let mut task = running();
    let callback = CallbackId::new("permission").unwrap();
    fact(
        &mut task,
        RuntimeFact::Ask {
            card: "permission".into(),
            callback: callback.clone(),
            reason: WaitReason::Permission,
        },
    );
    fact(
        &mut task,
        RuntimeFact::TurnEnded {
            turn: turn("root"),
            unheard_card: "unused".into(),
            wake: None,
            awaits: None,
            stalled: false,
        },
    );
    apply(
        &mut task,
        Event::Decide {
            card: "permission".into(),
            decision: Decision::Allow,
        },
    );
    apply(
        &mut task,
        Event::Ask {
            card: "question".into(),
        },
    );
    apply(
        &mut task,
        Event::Answer {
            card: "question".into(),
            input: input("business"),
        },
    );
    fact(
        &mut task,
        RuntimeFact::CallbackAborted {
            callback,
            unheard_card: "unused".into(),
        },
    );
    assert!(task.cards().is_empty());
    assert_eq!(task.activity(), ActivityView::Starting);
    assert_eq!(task.pending_inputs(), vec![&input("business")]);
    fact(
        &mut task,
        RuntimeFact::TurnStarted {
            turn: turn("business"),
            trigger: Trigger::Input(input("business")),
        },
    );
    assert!(task.pending_inputs().is_empty());
}

#[test]
fn admission_reserves_a_slot_without_claiming_a_running_process() {
    let mut task = TaskLifecycle::planned("task".into(), input("initial")).unwrap();
    admit(&mut task, "instance");
    assert_eq!(task.resource(), Some(ResourceEvidence::Reserved));
    assert!(task.holds_slot());
    fact(&mut task, RuntimeFact::ResourceAvailable);
    assert_eq!(task.resource(), Some(ResourceEvidence::Available));
}

#[test]
fn a_delivered_question_can_be_answered_and_consumed_after_exit_recovery() {
    let mut task = running();
    apply(
        &mut task,
        Event::Ask {
            card: "question".into(),
        },
    );
    apply(
        &mut task,
        Event::Present {
            delivery: "result".into(),
        },
    );
    fact(
        &mut task,
        RuntimeFact::ResourceReleased {
            problem_card: "recovery".into(),
        },
    );
    apply(
        &mut task,
        Event::RetireReleasedExecution {
            problem_card: "recovery".into(),
            input: input("retry"),
        },
    );
    apply(
        &mut task,
        Event::Answer {
            card: "question".into(),
            input: input("answer"),
        },
    );
    assert_eq!(task.delivery(), Some(&InteractionId::from("result")));
    assert_eq!(
        task.pending_inputs(),
        vec![&input("retry"), &input("answer")]
    );
    admit(&mut task, "replacement");
    fact(&mut task, RuntimeFact::ResourceAvailable);
    fact(
        &mut task,
        RuntimeFact::TurnStarted {
            turn: turn("replacement"),
            trigger: Trigger::Input(input("retry")),
        },
    );
    fact(
        &mut task,
        RuntimeFact::InputConsumed {
            input: input("answer"),
        },
    );
    assert_eq!(task.delivery(), Some(&InteractionId::from("result")));
    assert!(task.pending_inputs().is_empty());
}

#[test]
fn an_actual_dependency_is_a_continuation_after_an_empty_turn() {
    let mut task = TaskLifecycle::planned("task".into(), input("initial")).unwrap();
    admit(&mut task, "instance");
    apply(
        &mut task,
        Event::WaitForDependencies {
            dependencies: vec!["upstream".into()],
        },
    );
    fact(&mut task, RuntimeFact::ResourceAvailable);
    fact(
        &mut task,
        RuntimeFact::TurnStarted {
            turn: turn("root"),
            trigger: Trigger::Input(input("initial")),
        },
    );
    fact(
        &mut task,
        RuntimeFact::TurnEnded {
            turn: turn("root"),
            unheard_card: "unused".into(),
            wake: None,
            awaits: None,
            stalled: false,
        },
    );
    assert_eq!(task.activity(), ActivityView::Resting);
    assert_eq!(task.dependencies(), vec![&TaskId::from("upstream")]);
    assert!(!task.holds_slot());
    assert!(task.cards().is_empty());
    assert_eq!(task.resource(), Some(ResourceEvidence::Available));
    apply(
        &mut task,
        Event::DependenciesResolved {
            input: input("resolved"),
        },
    );
    assert_eq!(task.pending_inputs(), vec![&input("resolved")]);
    assert_eq!(task.activity(), ActivityView::Starting);
}

#[test]
fn exit_before_input_consumption_cannot_discard_the_initial_input_on_retirement() {
    for initialized in [false, true] {
        let mut task = TaskLifecycle::planned("task".into(), input("initial")).unwrap();
        admit(&mut task, "instance");
        if initialized {
            fact(&mut task, RuntimeFact::ResourceAvailable);
        }
        fact(
            &mut task,
            RuntimeFact::ResourceReleased {
                problem_card: "recovery".into(),
            },
        );
        let before = format!("{task:?}");
        assert_eq!(
            task.apply(
                task.revision(),
                Event::RetireReleasedExecution {
                    problem_card: "recovery".into(),
                    input: input("retry")
                }
            ),
            Err(Refusal::InvalidState)
        );
        assert_eq!(format!("{task:?}"), before);
        assert_eq!(task.pending_inputs(), vec![&input("initial")]);
        assert_eq!(
            task.cards(),
            vec![(&InteractionId::from("recovery"), WaitReason::Recovery)]
        );
    }
}

fn hold(task: &mut TaskLifecycle, review: &str) {
    apply(task, Event::HoldForPlanReview { review: review.into() });
}
fn settle(task: &mut TaskLifecycle, review: &str, outcome: PlanReviewOutcome) -> Result<(), Refusal> {
    let plan_revision = task.plan_revision();
    task.apply(task.revision(), Event::PlanReviewSettled { review: review.into(), plan_revision, outcome })
}
fn try_admit(task: &mut TaskLifecycle) -> Result<(), Refusal> {
    task.apply(task.revision(), Event::Admit {
        node: AgentId::from("node"), conversation: ConversationId::new("conversation").unwrap(),
        instance: InstanceId::new("instance").unwrap(), host: HostId::new("host").unwrap(),
    })
}

#[test]
fn a_held_task_is_not_admitted_and_the_end_of_its_wait_does_not_release_it() {
    let mut task = TaskLifecycle::planned(TaskId::from("phase-c"), input("initial")).unwrap();
    apply(&mut task, Event::WaitForDependencies { dependencies: vec![TaskId::from("phase-b")] });
    hold(&mut task, "decision-512");
    assert_eq!(task.plan_reviews(), [(&InteractionId::from("decision-512"), 0)]);
    assert_eq!(task.obligation().map(|owed| (owed.party, owed.owed)), Some((Party::Alondra, Owed::Answer)), "the review is owed before the wait");
    apply(&mut task, Event::DependenciesLanded);
    assert_eq!(try_admit(&mut task), Err(Refusal::PlanReviewPending));
    settle(&mut task, "decision-512", PlanReviewOutcome::PlanChanged).unwrap();
    assert_eq!(task.plan_revision(), 1, "the new plan is the one it starts with");
    try_admit(&mut task).unwrap();
}

fn owed(task: &TaskLifecycle) -> Option<(Party, Owed)> {
    task.obligation().map(|owed| (owed.party, owed.owed))
}

/// A task no node took waits for the tasks it depends on in its own state: it owes them, takes no
/// node, keeps what it is told, follows a change of what it waits for, and starts as it would
/// have once they land.
#[test]
fn an_unstarted_task_waits_for_its_tasks_in_its_own_state_until_they_land() {
    let mut task = TaskLifecycle::planned(TaskId::from("phase-b"), input("initial")).unwrap();
    assert_eq!(owed(&task), Some((Party::Capacity(Capacity::Gate), Owed::Room(Capacity::Gate))));
    apply(&mut task, Event::WaitForDependencies { dependencies: vec![TaskId::from("phase-a")] });
    assert_eq!(task.phase(), TaskPhase::Unstarted);
    assert!(task.unadmitted());
    assert_eq!(task.dependencies(), vec![&TaskId::from("phase-a")]);
    assert_eq!(owed(&task), Some((Party::Tasks, Owed::Tasks)));
    assert_eq!(try_admit(&mut task), Err(Refusal::AwaitsTasks));
    apply(&mut task, Event::Tell { input: input("told"), answers: None });
    assert_eq!(
        task.apply(task.revision(), Event::WaitForDependencies { dependencies: vec![TaskId::from("phase-a")] }),
        Err(Refusal::DuplicateObligation),
        "the same wait is not recorded twice"
    );
    apply(&mut task, Event::WaitForDependencies { dependencies: vec![TaskId::from("phase-a"), TaskId::from("review")] });
    assert_eq!(task.dependencies(), vec![&TaskId::from("phase-a"), &TaskId::from("review")]);
    apply(&mut task, Event::DependenciesLanded);
    assert_eq!(task.phase(), TaskPhase::Unstarted);
    assert!(task.dependencies().is_empty());
    assert_eq!(task.pending_inputs(), vec![&input("initial"), &input("told")]);
    assert_eq!(owed(&task), Some((Party::Capacity(Capacity::Gate), Owed::Room(Capacity::Gate))));
    assert_eq!(task.apply(task.revision(), Event::DependenciesLanded), Err(Refusal::InvalidState), "nothing is left to land");
    try_admit(&mut task).unwrap();
}

/// A reopened task waits the same way, and starts again at the stage it was reopened at.
#[test]
fn a_reopened_task_waits_for_its_tasks_and_starts_again_where_it_was() {
    let mut task = TaskLifecycle::planned(TaskId::from("task"), input("initial")).unwrap();
    apply(&mut task, Event::Finish { intent: FinishIntent::Cancel, cleanup: operation("cleanup"), post_merge: None });
    apply(&mut task, Event::DrainObserved { obligation: DrainObligation::Cleanup(operation("cleanup")) });
    apply(&mut task, Event::Reopen { input: input("again") });
    apply(&mut task, Event::WaitForDependencies { dependencies: vec![TaskId::from("upstream")] });
    assert_eq!(task.phase(), TaskPhase::InProgress);
    assert_eq!(task.stage(), Some(WorkStage::Implement));
    assert_eq!(owed(&task), Some((Party::Tasks, Owed::Tasks)));
    apply(&mut task, Event::DependenciesLanded);
    assert_eq!(task.stage(), Some(WorkStage::Implement));
    assert_eq!(task.pending_inputs(), vec![&input("again")]);
    try_admit(&mut task).unwrap();
}

/// Cancelling a waiting task ends it like any unstarted one, and a card asked meanwhile keeps the
/// wait: it ends with the card answered and the tasks landed, in either order.
#[test]
fn a_waiting_task_is_cancelled_or_asked_without_losing_its_wait() {
    let mut cancelled = TaskLifecycle::planned(TaskId::from("task"), input("initial")).unwrap();
    apply(&mut cancelled, Event::WaitForDependencies { dependencies: vec![TaskId::from("upstream")] });
    apply(&mut cancelled, Event::Finish { intent: FinishIntent::Cancel, cleanup: operation("cleanup"), post_merge: None });
    assert!(cancelled.dependencies().is_empty());
    apply(&mut cancelled, Event::DrainObserved { obligation: DrainObligation::Cleanup(operation("cleanup")) });
    assert_eq!(cancelled.phase(), TaskPhase::Cancelled);

    let mut asked = TaskLifecycle::planned(TaskId::from("task"), input("initial")).unwrap();
    apply(&mut asked, Event::WaitForDependencies { dependencies: vec![TaskId::from("upstream")] });
    apply(&mut asked, Event::Ask { card: "question".into() });
    assert!(asked.unadmitted());
    assert_eq!(asked.dependencies(), vec![&TaskId::from("upstream")]);
    apply(&mut asked, Event::Answer { card: "question".into(), input: input("answer") });
    assert_eq!(owed(&asked), Some((Party::Tasks, Owed::Tasks)));
    apply(&mut asked, Event::DependenciesLanded);
    assert_eq!(asked.pending_inputs(), vec![&input("initial"), &input("answer")]);
    try_admit(&mut asked).unwrap();
}

#[test]
fn only_a_settlement_of_that_review_at_the_current_plan_releases_it() {
    let mut task = TaskLifecycle::planned(TaskId::from("phase-d"), input("initial")).unwrap();
    hold(&mut task, "first");
    hold(&mut task, "second");
    assert_eq!(task.apply(task.revision(), Event::HoldForPlanReview { review: "first".into() }), Err(Refusal::DuplicateObligation));
    assert_eq!(settle(&mut task, "unknown", PlanReviewOutcome::Unchanged), Err(Refusal::UnknownObligation));
    settle(&mut task, "first", PlanReviewOutcome::PlanChanged).unwrap();
    let stale = task.apply(task.revision(), Event::PlanReviewSettled { review: "second".into(), plan_revision: 0, outcome: PlanReviewOutcome::Unchanged });
    assert_eq!(stale, Err(Refusal::StaleRevision), "a review of the old plan does not release a hold on the new one");
    assert_eq!(try_admit(&mut task), Err(Refusal::PlanReviewPending));
    settle(&mut task, "second", PlanReviewOutcome::Unchanged).unwrap();
    try_admit(&mut task).unwrap();
    assert_eq!(task.apply(task.revision(), Event::HoldForPlanReview { review: "late".into() }), Err(Refusal::InvalidState),
        "a task that started is not held: its node already works");
}

#[test]
fn a_hold_survives_cancelling_and_reopening_the_task() {
    let mut task = TaskLifecycle::planned(TaskId::from("phase-e"), input("initial")).unwrap();
    hold(&mut task, "decision-512");
    apply(&mut task, Event::Finish { intent: FinishIntent::Cancel, cleanup: operation("cleanup"), post_merge: None });
    let remaining: Vec<DrainObligation> = task.drain().cloned().collect();
    for obligation in remaining {
        apply(&mut task, Event::DrainObserved { obligation });
    }
    assert_eq!(task.phase(), TaskPhase::Cancelled);
    apply(&mut task, Event::Reopen { input: input("again") });
    assert_eq!(try_admit(&mut task), Err(Refusal::PlanReviewPending), "its plan still predates the decision");
    settle(&mut task, "decision-512", PlanReviewOutcome::KeptByUser).unwrap();
    try_admit(&mut task).unwrap();
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 256,
        failure_persistence: None,
        rng_seed: proptest::test_runner::RngSeed::Fixed(0x91a_4),
        ..ProptestConfig::default()
    })]
    #[test]
    fn no_history_admits_a_held_task_and_only_its_own_settlement_releases_it(actions in prop::collection::vec(0u8..13, 1..80)) {
        let mut task = TaskLifecycle::planned(TaskId::from("task"), input("initial")).unwrap();
        let reviews = ["first", "second"];
        for action in actions {
            let plan_revision = task.plan_revision();
            let event = match action {
                0 | 1 => Event::HoldForPlanReview { review: reviews[action as usize].into() },
                2 => Event::PlanReviewSettled { review: "first".into(), plan_revision, outcome: PlanReviewOutcome::Unchanged },
                3 => Event::PlanReviewSettled { review: "second".into(), plan_revision, outcome: PlanReviewOutcome::PlanChanged },
                4 => Event::PlanReviewSettled { review: "first".into(), plan_revision: plan_revision.wrapping_sub(1), outcome: PlanReviewOutcome::KeptByUser },
                5 => Event::Admit { node: "node".into(), conversation: ConversationId::new("conversation").unwrap(), instance: InstanceId::new("instance").unwrap(), host: HostId::new("host").unwrap() },
                6 => Event::WaitForDependencies { dependencies: vec![TaskId::from("dependency")] },
                7 => Event::DependenciesResolved { input: input("dependencies") },
                8 => Event::Finish { intent: FinishIntent::Cancel, cleanup: operation("cleanup"), post_merge: None },
                9 => match task.drain().next().cloned() { Some(obligation) => Event::DrainObserved { obligation }, None => continue },
                10 => Event::Reopen { input: input("again") },
                11 => Event::DependenciesLanded,
                _ => Event::Pause { card: "pause".into(), owner: Owner::User },
            };
            let before = format!("{task:?}");
            let held: Vec<InteractionId> = task.plan_reviews().into_iter().map(|(review, _)| review.clone()).collect();
            let admitting = matches!(event, Event::Admit { .. });
            let settling = match &event { Event::PlanReviewSettled { review, .. } => Some(review.clone()), _ => None };
            match task.apply(task.revision(), event) {
                Err(_) => prop_assert_eq!(format!("{task:?}"), before),
                Ok(()) => {
                    prop_assert!(!(admitting && !held.is_empty()), "a held task was admitted");
                    let now: Vec<InteractionId> = task.plan_reviews().into_iter().map(|(review, _)| review.clone()).collect();
                    for released in held.iter().filter(|review| !now.contains(review)) {
                        prop_assert_eq!(Some(released), settling.as_ref(), "a hold went without its own settlement");
                    }
                }
            }
        }
    }
}

#[test]
fn work_after_the_merge_is_owed_from_its_declaration_and_only_a_fact_ends_it() {
    let mut task = running();
    apply(&mut task, Event::PostMergeDeclared { operation: operation("release") });
    assert_eq!(task.post_merge(), Some(&operation("release")));
    assert_eq!(
        task.apply(task.revision(), Event::PostMergeDeclared { operation: operation("again") }),
        Err(Refusal::DuplicateObligation)
    );
    apply(
        &mut task,
        Event::Finish {
            intent: FinishIntent::Cancel,
            cleanup: operation("cleanup"),
            post_merge: None,
        },
    );
    assert!(task.drain().any(|obligation| *obligation == DrainObligation::PostMerge(operation("release"))));
    assert_eq!(
        task.apply(
            task.revision(),
            Event::DrainObserved { obligation: DrainObligation::PostMerge(operation("release")) }
        ),
        Err(Refusal::DrainWithoutFact),
        "no drain ends work after the merge without the fact that ended it"
    );
    for obligation in [
        DrainObligation::Execution(InstanceId::new("instance").unwrap()),
        DrainObligation::Cleanup(operation("cleanup")),
    ] {
        apply(&mut task, Event::DrainObserved { obligation });
    }
    assert_eq!(task.phase(), TaskPhase::Finishing, "the ending still owes the work after the merge");
    apply(
        &mut task,
        Event::PostMergeEnded { operation: operation("release"), fact: PostMergeFact::UserDecision },
    );
    assert_eq!(task.phase(), TaskPhase::Cancelled);
    assert_eq!(task.post_merge(), None);
}

fn card(value: &str) -> InteractionId {
    InteractionId::from(value)
}
fn waiting_for_the_next_input() -> TaskLifecycle {
    let mut task = running();
    fact(&mut task, RuntimeFact::TurnEnded { turn: turn("root"), unheard_card: card("turn-card"), wake: None, awaits: None, stalled: false });
    apply(&mut task, Event::Answer { card: card("turn-card"), input: input("next") });
    assert_eq!(task.pending_inputs(), [&input("next")]);
    task
}

#[test]
fn a_host_that_ends_mid_turn_ends_its_turn_and_work_and_the_task_asks_how_to_go_on() {
    let mut task = running();
    fact(&mut task, RuntimeFact::WorkStarted { turn: turn("root"), work: work("background") });
    fact(&mut task, RuntimeFact::HostEnded { unheard_card: card("session-ended"), resume: None, stalled: false, by_alondra: false });
    assert_eq!(task.activity(), ActivityView::Resting);
    assert!(!task.holds_slot(), "nothing of the ended host runs any more");
    assert_eq!(task.cards(), [(&card("session-ended"), WaitReason::Unheard)]);
}

#[test]
fn work_an_ended_host_reports_late_leaves_the_task_waiting_on_the_orchestrators_case() {
    let mut task = running();
    fact(&mut task, RuntimeFact::HostEnded { unheard_card: card("stalled"), resume: None, stalled: true, by_alondra: true });
    fact(&mut task, RuntimeFact::WorkStarted { turn: turn("root"), work: work("late") });
    assert_eq!(task.activity(), ActivityView::Resting, "the work ended with its host");
    assert_eq!(task.cards(), [(&card("stalled"), WaitReason::Unheard)]);
    assert_eq!(task.card_owner(&card("stalled")), Some(Owner::Orchestrator));
}

#[test]
fn a_host_that_ends_mid_turn_and_is_replaced_goes_on_with_its_resume_input_instead_of_a_card() {
    let mut task = running();
    fact(&mut task, RuntimeFact::WorkStarted { turn: turn("root"), work: work("background") });
    fact(&mut task, RuntimeFact::HostEnded { unheard_card: card("session-ended"), resume: Some(input("go-on")), stalled: false, by_alondra: false });
    assert!(task.cards().is_empty(), "no card asks the user");
    assert_eq!(task.pending_inputs(), [&input("go-on")]);
    assert_eq!(task.activity(), ActivityView::Starting, "the resumed session is told to go on");
}

#[test]
fn a_resume_input_with_nothing_to_explain_is_ignored() {
    let mut task = running();
    fact(&mut task, RuntimeFact::TurnEnded { turn: turn("root"), unheard_card: card("turn-card"), wake: None, awaits: None, stalled: false });
    fact(&mut task, RuntimeFact::HostEnded { unheard_card: card("session-ended"), resume: Some(input("go-on")), stalled: false, by_alondra: false });
    assert!(task.pending_inputs().is_empty(), "the task already waits on its card: nothing to go on with");
    assert_eq!(task.cards(), [(&card("turn-card"), WaitReason::Unheard)]);
}

#[test]
fn a_doubtful_input_the_resumed_session_gets_again_is_settled_without_a_card() {
    let mut task = waiting_for_the_next_input();
    fact(&mut task, RuntimeFact::HostEnded { unheard_card: card("session-ended"), resume: None, stalled: false, by_alondra: false });
    apply(&mut task, Event::ResendDoubtful { input: input("next"), resend: input("again") });
    assert_eq!(task.pending_inputs(), [&input("again")]);
    assert!(task.settled(&input("next")) && task.doubts().is_empty() && task.cards().is_empty());
}

#[test]
fn a_host_that_ends_while_its_task_waits_on_a_card_adds_no_second_card() {
    let mut task = running();
    fact(&mut task, RuntimeFact::TurnEnded { turn: turn("root"), unheard_card: card("turn-card"), wake: None, awaits: None, stalled: false });
    fact(&mut task, RuntimeFact::HostEnded { unheard_card: card("session-ended"), resume: None, stalled: false, by_alondra: false });
    assert_eq!(task.cards(), [(&card("turn-card"), WaitReason::Unheard)]);
}

#[test]
fn a_doubtful_input_holds_the_task_until_the_user_sends_it_again_in_its_place() {
    let mut task = waiting_for_the_next_input();
    fact(&mut task, RuntimeFact::HostEnded { unheard_card: card("session-ended"), resume: None, stalled: false, by_alondra: false });
    assert!(task.cards().is_empty(), "the input still explains the next step");
    apply(&mut task, Event::DoubtHandoff { card: card("doubt"), input: input("next") });
    assert_eq!(task.cards(), [(&card("doubt"), WaitReason::Doubt)]);
    assert_eq!(
        task.apply(task.revision(), Event::Answer { card: card("doubt"), input: input("other") }),
        Err(Refusal::InvalidState),
        "only settling answers a doubt"
    );
    apply(&mut task, Event::SettleHandoff { card: card("doubt"), resend: Some(input("again")), unheard_card: card("unheard") });
    assert_eq!(task.pending_inputs(), [&input("again")]);
    assert!(task.settled(&input("next")) && task.doubts().is_empty() && task.cards().is_empty());
    assert_eq!(task.activity(), ActivityView::Starting);
}

#[test]
fn a_doubtful_input_taken_as_received_leaves_the_queue_unconsumed_and_the_task_asks_how_to_go_on() {
    let mut task = waiting_for_the_next_input();
    fact(&mut task, RuntimeFact::HostEnded { unheard_card: card("session-ended"), resume: None, stalled: false, by_alondra: false });
    apply(&mut task, Event::DoubtHandoff { card: card("doubt"), input: input("next") });
    apply(&mut task, Event::SettleHandoff { card: card("doubt"), resend: None, unheard_card: card("unheard") });
    assert!(task.pending_inputs().is_empty());
    assert!(task.settled(&input("next")));
    assert_eq!(task.cards(), [(&card("unheard"), WaitReason::Unheard)]);
}

#[test]
fn cancelling_settles_every_open_doubt() {
    let mut task = waiting_for_the_next_input();
    fact(&mut task, RuntimeFact::HostEnded { unheard_card: card("session-ended"), resume: None, stalled: false, by_alondra: false });
    apply(&mut task, Event::DoubtHandoff { card: card("doubt"), input: input("next") });
    apply(&mut task, Event::Finish { intent: FinishIntent::Cancel, cleanup: operation("cleanup"), post_merge: None });
    assert!(task.settled(&input("next")) && task.doubts().is_empty());
}

#[test]
fn a_launch_input_can_be_sent_again_but_never_taken_as_received() {
    let mut task = TaskLifecycle::planned(TaskId::from("task"), input("initial")).unwrap();
    admit(&mut task, "instance");
    fact(&mut task, RuntimeFact::HostEnded { unheard_card: card("session-ended"), resume: None, stalled: false, by_alondra: false });
    apply(&mut task, Event::DoubtHandoff { card: card("doubt"), input: input("initial") });
    assert_eq!(
        task.apply(task.revision(), Event::SettleHandoff { card: card("doubt"), resend: None, unheard_card: card("unheard") }),
        Err(Refusal::InvalidState)
    );
    apply(&mut task, Event::SettleHandoff { card: card("doubt"), resend: Some(input("again")), unheard_card: card("unheard") });
    assert_eq!(task.pending_inputs(), [&input("again")]);
}

#[test]
fn an_input_the_ended_host_never_took_is_sent_again_in_its_place_without_asking() {
    let mut task = waiting_for_the_next_input();
    fact(&mut task, RuntimeFact::HostEnded { unheard_card: card("session-ended"), resume: None, stalled: false, by_alondra: false });
    apply(&mut task, Event::ResendUntaken { input: input("next"), resend: input("again") });
    assert_eq!(task.pending_inputs(), [&input("again")]);
    assert!(task.cards().is_empty());
    assert_eq!(
        task.apply(task.revision(), Event::ResendUntaken { input: input("missing"), resend: input("other") }),
        Err(Refusal::UnknownObligation)
    );
}

fn control(task: &mut TaskLifecycle, id: &str, kind: Control) -> Result<(), Refusal> {
    task.apply(task.revision(), Event::RequestControl { control: operation(id), kind })
}

#[test]
fn a_control_is_recorded_on_the_running_execution_and_changes_nothing_else() {
    let mut task = running();
    assert_eq!(task.turn(), Some(&turn("root")));
    let before = (task.phase(), task.activity(), task.cursor(), task.pending_inputs().len(), task.holds_slot());
    for (id, kind) in [
        ("interrupt", Control::Interrupt { turn: Some(turn("root")) }),
        ("model", Control::SetModel { model: "claude-opus-4-1".into() }),
        ("mode", Control::SetPermissionMode { mode: PermissionMode::Plan }),
        ("mcp", Control::ReadMcpStatus),
        ("reconnect", Control::ReconnectMcp { server: "linear".into() }),
        ("sign-in", Control::StartMcpSignIn { server: "claude.ai Gmail".into() }),
    ] {
        let revision = task.revision();
        control(&mut task, id, kind).unwrap();
        assert_eq!(task.revision(), revision + 1);
        assert_eq!((task.phase(), task.activity(), task.cursor(), task.pending_inputs().len(), task.holds_slot()), before);
        assert_eq!(task.turn(), Some(&turn("root")));
    }
}

#[test]
fn an_interrupt_names_exactly_what_runs_and_a_model_or_mcp_server_must_be_a_name() {
    let mut task = running();
    assert_eq!(control(&mut task, "other", Control::Interrupt { turn: Some(turn("other")) }), Err(Refusal::CorrelationMismatch));
    assert_eq!(control(&mut task, "none", Control::Interrupt { turn: None }), Err(Refusal::CorrelationMismatch));
    for model in ["", "   ", "line\nbreak", "tab\tbed", &"m".repeat(129)] {
        assert_eq!(control(&mut task, "model", Control::SetModel { model: model.into() }), Err(Refusal::InvalidModel), "{model:?}");
    }
    control(&mut task, "longest", Control::SetModel { model: "m".repeat(128) }).unwrap();
    for server in ["", "   ", "line\nbreak", &"s".repeat(257)] {
        assert_eq!(control(&mut task, "reconnect", Control::ReconnectMcp { server: server.into() }), Err(Refusal::InvalidMcpServer), "{server:?}");
        assert_eq!(control(&mut task, "sign-in", Control::StartMcpSignIn { server: server.into() }), Err(Refusal::InvalidMcpServer), "{server:?}");
    }
    fact(&mut task, RuntimeFact::WorkStarted { turn: turn("root"), work: work("child") });
    fact(&mut task, RuntimeFact::TurnEnded { turn: turn("root"), unheard_card: "unused".into(), wake: None, awaits: None, stalled: false });
    assert_eq!(task.activity(), ActivityView::OwnWork);
    assert_eq!(task.turn(), None);
    assert_eq!(control(&mut task, "ended", Control::Interrupt { turn: Some(turn("root")) }), Err(Refusal::CorrelationMismatch));
    control(&mut task, "own-work", Control::Interrupt { turn: None }).unwrap();
}

// What holds Claude while no root turn is open is interrupted without naming a turn: the wait for
// background work to wake it, or input it was handed and has not taken. Nothing else changes.
#[test]
fn an_execution_waiting_for_its_background_work_or_its_input_is_interrupted_without_a_turn() {
    let mut handed = TaskLifecycle::planned(TaskId::from("task"), input("initial")).unwrap();
    admit(&mut handed, "instance");
    fact(&mut handed, RuntimeFact::ResourceAvailable);
    let mut waking = running();
    fact(&mut waking, RuntimeFact::WorkStarted { turn: turn("root"), work: work("child") });
    fact(&mut waking, RuntimeFact::TurnEnded { turn: turn("root"), unheard_card: "unused".into(), wake: None, awaits: None, stalled: false });
    fact(&mut waking, RuntimeFact::WorkEnded { work: work("child"), continuation: continuation("wake") });
    for (name, mut task, activity) in [("handed", handed, ActivityView::Starting), ("waking", waking, ActivityView::Continuation)] {
        assert_eq!(task.activity(), activity, "{name}");
        assert_eq!(control(&mut task, "named", Control::Interrupt { turn: Some(turn("root")) }), Err(Refusal::CorrelationMismatch), "{name}: no turn is open");
        let before = (task.phase(), task.activity(), task.cursor(), task.pending_inputs().len(), task.holds_slot());
        control(&mut task, "interrupt", Control::Interrupt { turn: None }).unwrap();
        assert_eq!((task.phase(), task.activity(), task.cursor(), task.pending_inputs().len(), task.holds_slot()), before, "{name}");
    }
}

#[test]
fn a_turn_is_forced_to_stop_only_after_claude_accepted_its_interrupt_and_only_once() {
    let mut task = running();
    assert_eq!(task.turn_stop(), Some(TurnStop::Running));
    assert_eq!(control(&mut task, "early", Control::ForceStop { turn: turn("root") }), Err(Refusal::InvalidState), "an interrupt comes first");
    fact(&mut task, RuntimeFact::InterruptAccepted { turn: turn("other") });
    assert_eq!(task.turn_stop(), Some(TurnStop::InterruptAccepted), "the provider interrupts the one turn it runs");
    fact(&mut task, RuntimeFact::InterruptAccepted { turn: turn("root") });
    assert_eq!(task.turn_stop(), Some(TurnStop::InterruptAccepted));
    assert_eq!(task.activity(), ActivityView::Working, "the turn goes on");
    assert_eq!(control(&mut task, "other", Control::ForceStop { turn: turn("other") }), Err(Refusal::CorrelationMismatch));
    control(&mut task, "force", Control::ForceStop { turn: turn("root") }).unwrap();
    assert_eq!(task.turn_stop(), Some(TurnStop::ForceRequested));
    assert_eq!(control(&mut task, "again", Control::ForceStop { turn: turn("root") }), Err(Refusal::DuplicateObligation));
    fact(&mut task, RuntimeFact::HostEnded { unheard_card: "stopped".into(), resume: None, stalled: false, by_alondra: false });
    assert_eq!(task.turn_stop(), None, "Claude's exit ends the turn");
    assert_eq!(task.cards().len(), 1);
}

#[test]
fn a_control_needs_an_available_execution_of_an_open_task() {
    let mut task = TaskLifecycle::planned(TaskId::from("task"), input("initial")).unwrap();
    assert_eq!(control(&mut task, "unstarted", Control::ReadMcpStatus), Err(Refusal::InvalidState));
    admit(&mut task, "instance");
    assert_eq!(control(&mut task, "reserved", Control::ReadMcpStatus), Err(Refusal::InvalidState));
    let mut task = running();
    fact(&mut task, RuntimeFact::TurnEnded { turn: turn("root"), unheard_card: "unheard".into(), wake: None, awaits: None, stalled: false });
    assert_eq!(task.activity(), ActivityView::Resting);
    assert_eq!(control(&mut task, "resting", Control::Interrupt { turn: None }), Err(Refusal::InvalidState), "nothing runs to interrupt");
    control(&mut task, "resting-mode", Control::SetPermissionMode { mode: PermissionMode::DontAsk }).unwrap();
    fact(&mut task, RuntimeFact::ConnectionLost { problem_card: "recovery".into() });
    assert_eq!(control(&mut task, "lost", Control::ReadMcpStatus), Err(Refusal::InvalidState));
    let mut task = running();
    apply(&mut task, Event::Finish { intent: FinishIntent::Cancel, cleanup: operation("cleanup"), post_merge: None });
    let before = format!("{task:?}");
    assert_eq!(control(&mut task, "finishing", Control::Interrupt { turn: Some(turn("root")) }), Err(Refusal::InvalidState));
    assert_eq!(format!("{task:?}"), before);
}

#[test]
fn compacting_queues_its_input_on_a_resting_execution_and_keeps_every_card() {
    let mut task = running();
    assert_eq!(task.apply(task.revision(), Event::Compact { input: input("busy") }), Err(Refusal::InvalidState), "a turn runs");
    fact(&mut task, RuntimeFact::TurnEnded { turn: turn("root"), unheard_card: "unheard".into(), wake: None, awaits: None, stalled: false });
    assert_eq!(task.cards(), vec![(&InteractionId::from("unheard"), WaitReason::Unheard)]);
    apply(&mut task, Event::Compact { input: input("compact") });
    assert_eq!(task.pending_inputs(), vec![&input("compact")]);
    assert_eq!(task.cards(), vec![(&InteractionId::from("unheard"), WaitReason::Unheard)]);
    assert_eq!(task.apply(task.revision(), Event::Compact { input: input("again") }), Err(Refusal::InvalidState), "its input is already pending");
    fact(&mut task, RuntimeFact::TurnStarted { turn: turn("compaction"), trigger: Trigger::Input(input("compact")) });
    fact(&mut task, RuntimeFact::TurnEnded { turn: turn("compaction"), unheard_card: "second".into(), wake: None, awaits: None, stalled: false });
    assert_eq!(task.activity(), ActivityView::Resting);
    assert_eq!(task.cards(), vec![(&InteractionId::from("unheard"), WaitReason::Unheard)], "no new card");
    assert!(task.pending_inputs().is_empty());

    let mut delivered = running();
    apply(&mut delivered, Event::Present { delivery: "delivery".into() });
    fact(&mut delivered, RuntimeFact::TurnEnded { turn: turn("root"), unheard_card: "unused".into(), wake: None, awaits: None, stalled: false });
    apply(&mut delivered, Event::Compact { input: input("compact") });
    assert_eq!(delivered.phase(), TaskPhase::Delivered);
    assert_eq!(delivered.delivery(), Some(&InteractionId::from("delivery")));

    let mut paused = running();
    fact(&mut paused, RuntimeFact::TurnEnded { turn: turn("root"), unheard_card: "unheard".into(), wake: None, awaits: None, stalled: false });
    apply(&mut paused, Event::Pause { card: "pause".into(), owner: Owner::User });
    assert_eq!(paused.apply(paused.revision(), Event::Compact { input: input("compact") }), Err(Refusal::InvalidState));
    let mut unstarted = TaskLifecycle::planned(TaskId::from("task"), input("initial")).unwrap();
    apply(&mut unstarted, Event::Ask { card: "question".into() });
    assert_eq!(unstarted.apply(unstarted.revision(), Event::Compact { input: input("compact") }), Err(Refusal::InvalidState), "no execution to compact");
}

fn asked(task: &mut TaskLifecycle, card: &str, epoch: u64, reason: WaitReason) -> CallbackId {
    let callback = decision_callback(task.generation(), epoch);
    fact(task, RuntimeFact::Ask { card: card.into(), callback: callback.clone(), reason });
    callback
}

#[test]
fn a_decision_callback_names_its_epoch_and_nothing_else() {
    assert_eq!(decision_epoch(3, &decision_callback(3, 42)), Some(42));
    assert_eq!(decision_epoch(4, &decision_callback(3, 42)), None);
    assert_eq!(decision_epoch(3, &CallbackId::new("decision-3-042").unwrap()), None);
    assert_eq!(decision_epoch(3, &CallbackId::new("decision-3-").unwrap()), None);
    assert_eq!(decision_epoch(3, &CallbackId::new("permission").unwrap()), None);
    assert_eq!(decision_continuation(3, 42).as_str(), decision_callback(3, 42).as_str());
}

/// Every reply to every kind of card: a callback is only decided, a plain card only answered,
/// and a decision answers only what its card asks.
#[test]
fn replies_to_cards_follow_one_table() {
    #[derive(Clone, Copy, Debug)]
    enum Held {
        Plain,
        Permission,
        Question,
    }
    let replies: Vec<(&str, Box<dyn Fn(&str) -> Event>)> = vec![
        ("answer", Box::new(|card: &str| Event::Answer { card: card.into(), input: input("reply") })),
        ("allow", Box::new(|card: &str| Event::Decide { card: card.into(), decision: Decision::Allow })),
        ("answers", Box::new(|card: &str| Event::Decide { card: card.into(), decision: Decision::Answers { answers: vec!["Yes".into()] } })),
        ("no answers", Box::new(|card: &str| Event::Decide { card: card.into(), decision: Decision::Answers { answers: vec![] } })),
        ("deny", Box::new(|card: &str| Event::Decide { card: card.into(), decision: Decision::Deny { message: "No".into() } })),
        ("blank deny", Box::new(|card: &str| Event::Decide { card: card.into(), decision: Decision::Deny { message: " ".into() } })),
        ("accept", Box::new(|card: &str| Event::Decide { card: card.into(), decision: Decision::Accept { text: String::new(), content: None } })),
        ("decline", Box::new(|card: &str| Event::Decide { card: card.into(), decision: Decision::Decline })),
    ];
    let expected = |held: Held, reply: &str| -> Result<(), Refusal> {
        match (held, reply) {
            (_, "no answers" | "blank deny") => Err(Refusal::InvalidDecision),
            (Held::Plain, "answer") => Ok(()),
            (Held::Plain, _) => Err(Refusal::InvalidState),
            (Held::Permission | Held::Question, "answer") => Err(Refusal::InvalidState),
            (Held::Permission, "allow" | "deny") => Ok(()),
            (Held::Permission, _) => Err(Refusal::InvalidDecision),
            (Held::Question, "answers" | "deny" | "accept" | "decline") => Ok(()),
            (Held::Question, _) => Err(Refusal::InvalidDecision),
        }
    };
    for held in [Held::Plain, Held::Permission, Held::Question] {
        for (name, reply) in &replies {
            let mut task = running();
            let callback = match held {
                Held::Plain => {
                    apply(&mut task, Event::Ask { card: "card".into() });
                    None
                }
                Held::Permission => Some(asked(&mut task, "card", 7, WaitReason::Permission)),
                Held::Question => Some(asked(&mut task, "card", 7, WaitReason::Question)),
            };
            let before = format!("{task:?}");
            let outcome = task.apply(task.revision(), reply("card"));
            assert_eq!(outcome, expected(held, name), "{name} on a {held:?} card");
            match outcome {
                Ok(()) => {
                    assert!(task.cards().is_empty(), "{name} on a {held:?} card leaves it");
                    if let Some(callback) = &callback {
                        assert_eq!(task.callback(callback), Some(CallbackView::Answered));
                        assert!(task.pending_inputs().is_empty(), "a decision queues no input");
                    }
                }
                Err(_) => assert_eq!(format!("{task:?}"), before, "{name} on a {held:?} card changed it"),
            }
        }
    }
}

#[test]
fn a_callback_awaiting_its_answer_moves_to_another_card_and_nothing_else_moves() {
    let mut task = running();
    let callback = asked(&mut task, "q1", 5, WaitReason::Question);
    apply(&mut task, Event::Ask { card: "plain".into() });
    let move_card = |from: &str, to: &str| Event::MoveCard { from: from.into(), to: to.into() };
    for (event, refusal) in [
        (move_card("absent", "q2"), Refusal::CorrelationMismatch),
        (move_card("q1", "q1"), Refusal::DuplicateObligation),
        (move_card("q1", "plain"), Refusal::DuplicateObligation),
        (move_card("q1", " "), Refusal::EmptyIdentity),
        (move_card("plain", "q2"), Refusal::InvalidState),
    ] {
        let before = format!("{task:?}");
        assert_eq!(task.apply(task.revision(), event.clone()), Err(refusal), "{event:?}");
        assert_eq!(format!("{task:?}"), before, "{event:?} changed the task");
    }
    apply(&mut task, move_card("q1", "q2"));
    assert_eq!(
        task.cards(),
        vec![(&InteractionId::from("plain"), WaitReason::Question), (&InteractionId::from("q2"), WaitReason::Question)]
    );
    assert_eq!(task.card_callback(&"q2".into()), Some(&callback));
    assert_eq!(task.card_callback(&"q1".into()), None);
    assert_eq!(task.callback(&callback), Some(CallbackView::AwaitingAnswer));
    let answers = Decision::Answers { answers: vec!["Yes".into(), "No".into()] };
    assert_eq!(
        task.apply(task.revision(), Event::Decide { card: "q1".into(), decision: answers.clone() }),
        Err(Refusal::CorrelationMismatch),
        "the card it moved from decides nothing"
    );
    apply(&mut task, Event::Decide { card: "q2".into(), decision: answers });
    assert_eq!(task.callback(&callback), Some(CallbackView::Answered));
    assert_eq!(task.apply(task.revision(), move_card("q2", "q3")), Err(Refusal::CorrelationMismatch), "a decided card moves nowhere");
}

#[test]
fn a_decided_callback_settles_inside_the_turn_that_asked_it() {
    let mut task = running();
    let callback = asked(&mut task, "decision", 5, WaitReason::Permission);
    assert_eq!(task.callback(&callback), Some(CallbackView::AwaitingAnswer));
    assert_eq!(task.card_callback(&"decision".into()), Some(&callback));
    assert_eq!(task.cards(), vec![(&InteractionId::from("decision"), WaitReason::Permission)]);
    apply(&mut task, Event::Decide { card: "decision".into(), decision: Decision::Allow });
    assert_eq!(task.callback(&callback), Some(CallbackView::Answered));
    assert_eq!(task.card_callback(&"decision".into()), None);
    assert_eq!(task.activity(), ActivityView::Working);
    assert_eq!(
        task.apply(task.revision(), Event::Decide { card: "decision".into(), decision: Decision::Allow }),
        Err(Refusal::InvalidState),
        "a decided card is decided once"
    );
    let continuation = decision_continuation(task.generation(), 5);
    fact(&mut task, RuntimeFact::CallbackSettled { callback: callback.clone(), continuation: continuation.clone() });
    fact(&mut task, RuntimeFact::ContinuationConsumed { continuation });
    assert_eq!(task.callback(&callback), None);
    fact(&mut task, RuntimeFact::TurnEnded { turn: turn("root"), unheard_card: "unheard".into(), wake: None, awaits: None, stalled: false });
    assert_eq!(task.activity(), ActivityView::Resting);
    assert_eq!(task.cards(), vec![(&InteractionId::from("unheard"), WaitReason::Unheard)]);
}

#[test]
fn an_aborted_callback_takes_its_card_and_refuses_a_late_decision() {
    let mut task = running();
    let callback = asked(&mut task, "decision", 5, WaitReason::Question);
    fact(&mut task, RuntimeFact::CallbackAborted { callback: callback.clone(), unheard_card: "cancelled".into() });
    assert!(task.cards().is_empty(), "the turn that asked still runs: nothing else is required");
    assert_eq!(task.callback(&callback), None);
    assert_eq!(
        task.apply(task.revision(), Event::Decide { card: "decision".into(), decision: Decision::Answers { answers: vec!["Yes".into()] } }),
        Err(Refusal::InvalidState)
    );
    fact(&mut task, RuntimeFact::TurnEnded { turn: turn("root"), unheard_card: "unheard".into(), wake: None, awaits: None, stalled: false });
    assert_eq!(task.cards(), vec![(&InteractionId::from("unheard"), WaitReason::Unheard)]);
}

#[test]
fn a_policy_decision_opens_its_callback_answered_without_a_card() {
    let mut task = running();
    let callback = decision_callback(task.generation(), 9);
    fact(&mut task, RuntimeFact::AnsweredByPolicy { callback: callback.clone(), decision: Decision::Allow });
    assert!(task.cards().is_empty());
    assert_eq!(task.callback(&callback), Some(CallbackView::Answered));
    assert_eq!(task.activity(), ActivityView::Working);
    for repeated in [
        RuntimeFact::AnsweredByPolicy { callback: callback.clone(), decision: Decision::Allow },
        RuntimeFact::Ask { card: "again".into(), callback: callback.clone(), reason: WaitReason::Permission },
    ] {
        let before = (task.activity(), task.callback(&callback), task.cards().len());
        fact(&mut task, repeated);
        assert_eq!((task.activity(), task.callback(&callback), task.cards().len()), before, "a repeated callback changes nothing");
    }
    let stamp = task.execution().unwrap().clone();
    let cursor = task.cursor().unwrap() + 1;
    let before = format!("{task:?}");
    let empty_denial = RuntimeFact::AnsweredByPolicy { callback: decision_callback(1, 10), decision: Decision::Deny { message: "".into() } };
    assert!(task.apply(task.revision(), Event::Runtime { stamp, cursor, fact: empty_denial }).is_err());
    assert_eq!(format!("{task:?}"), before);
    let continuation = decision_continuation(task.generation(), 9);
    fact(&mut task, RuntimeFact::CallbackSettled { callback: callback.clone(), continuation: continuation.clone() });
    fact(&mut task, RuntimeFact::ContinuationConsumed { continuation });
    assert_eq!(task.callback(&callback), None);
    assert_eq!(task.activity(), ActivityView::Working);
}

/// A subagent hands its report back after the turn ended and Claude takes it up by itself: the
/// task sees it working, the card that asked how it goes on no longer holds, and a message that
/// waited joins that turn.
#[test]
fn a_turn_claude_opens_by_itself_takes_the_place_of_the_card_and_of_a_waiting_message() {
    let mut rested = running();
    fact(&mut rested, RuntimeFact::TurnEnded { turn: turn("root"), unheard_card: card("turn-card"), wake: None, awaits: None, stalled: false });
    assert_eq!(rested.cards(), [(&card("turn-card"), WaitReason::Unheard)]);
    fact(&mut rested, RuntimeFact::TurnStarted { turn: turn("own"), trigger: Trigger::Unprompted });
    assert!(rested.cards().is_empty(), "Claude goes on by itself");
    assert_eq!(rested.activity(), ActivityView::Working);
    fact(&mut rested, RuntimeFact::TurnEnded { turn: turn("own"), unheard_card: card("own-card"), wake: None, awaits: None, stalled: false });
    assert_eq!(rested.cards(), [(&card("own-card"), WaitReason::Unheard)], "its end asks again how it goes on");

    let mut told = running();
    fact(&mut told, RuntimeFact::TurnEnded { turn: turn("root"), unheard_card: card("turn-card"), wake: None, awaits: None, stalled: false });
    apply(&mut told, Event::Tell { input: input("told"), answers: None });
    fact(&mut told, RuntimeFact::TurnStarted { turn: turn("own"), trigger: Trigger::Unprompted });
    assert_eq!((told.activity(), told.pending_inputs()), (ActivityView::Working, vec![&input("told")]));
    fact(&mut told, RuntimeFact::InputConsumed { input: input("told") });
    assert!(told.pending_inputs().is_empty(), "the message joins the turn Claude opened");

    let mut asking = running();
    fact(&mut asking, RuntimeFact::TurnEnded { turn: turn("root"), unheard_card: card("turn-card"), wake: None, awaits: None, stalled: false });
    apply(&mut asking, Event::Ask { card: card("question") });
    fact(&mut asking, RuntimeFact::TurnStarted { turn: turn("own"), trigger: Trigger::Unprompted });
    assert_eq!(asking.cards(), [(&card("question"), WaitReason::Question)], "a question the node asked still waits on its answer");

    let mut working = running();
    fact(&mut working, RuntimeFact::TurnStarted { turn: turn("own"), trigger: Trigger::Unprompted });
    assert_eq!((working.activity(), working.turn()), (ActivityView::Working, Some(&turn("own"))),
        "Claude runs one root turn at a time: the one it opens is the one that runs");
}

/// Claude asks from a turn the task did not see start while what it was told waits for it: the
/// node of 2026-10-21, whose plan Alondra refused while a message waited behind its own turn.
#[test]
fn a_decision_asked_while_what_the_node_was_told_waits_settles_and_the_message_still_starts_its_turn() {
    let told = || {
        let mut task = running();
        fact(&mut task, RuntimeFact::TurnEnded { turn: turn("root"), unheard_card: card("turn-card"), wake: None, awaits: None, stalled: false });
        apply(&mut task, Event::Tell { input: input("told"), answers: None });
        assert_eq!(task.activity(), ActivityView::Starting);
        task
    };
    let refused = Decision::Deny { message: "your plan's checklist holds at most 40 points".into() };
    let mut policy = told();
    let callback = decision_callback(policy.generation(), 7);
    fact(&mut policy, RuntimeFact::AnsweredByPolicy { callback: callback.clone(), decision: refused });
    assert_eq!(policy.callback(&callback), Some(CallbackView::Answered));
    assert!(policy.cards().is_empty());
    let continuation = decision_continuation(policy.generation(), 7);
    fact(&mut policy, RuntimeFact::CallbackSettled { callback: callback.clone(), continuation });
    assert_eq!(policy.callback(&callback), None);
    assert_eq!((policy.activity(), policy.pending_inputs()), (ActivityView::Starting, vec![&input("told")]), "the message still waits for its turn");
    fact(&mut policy, RuntimeFact::TurnStarted { turn: turn("told"), trigger: Trigger::Input(input("told")) });
    assert_eq!(policy.activity(), ActivityView::Working);

    let mut asked = told();
    let callback = decision_callback(asked.generation(), 8);
    fact(&mut asked, RuntimeFact::Ask { card: card("plan"), callback: callback.clone(), reason: WaitReason::Permission });
    assert_eq!(asked.cards(), [(&card("plan"), WaitReason::Permission)]);
    apply(&mut asked, Event::Decide { card: card("plan"), decision: Decision::Allow });
    assert!(asked.cards().is_empty());
    let continuation = decision_continuation(asked.generation(), 8);
    fact(&mut asked, RuntimeFact::CallbackSettled { callback, continuation });
    fact(&mut asked, RuntimeFact::TurnStarted { turn: turn("told"), trigger: Trigger::Input(input("told")) });
    assert_eq!(asked.activity(), ActivityView::Working);

    let mut aborted = told();
    let callback = decision_callback(aborted.generation(), 9);
    fact(&mut aborted, RuntimeFact::Ask { card: card("plan"), callback: callback.clone(), reason: WaitReason::Permission });
    fact(&mut aborted, RuntimeFact::CallbackAborted { callback, unheard_card: card("unheard") });
    assert!(aborted.cards().is_empty(), "the message that waits explains what comes next");
    assert_eq!(aborted.pending_inputs(), [&input("told")]);
}

#[test]
fn a_policy_decision_without_an_available_execution_changes_nothing_but_its_cursor() {
    let mut task = running();
    fact(&mut task, RuntimeFact::ConnectionLost { problem_card: "recovery".into() });
    let before = (task.activity(), task.cards().len(), task.pending_inputs().len());
    let cursor = task.cursor().unwrap() + 1;
    fact(&mut task, RuntimeFact::AnsweredByPolicy { callback: decision_callback(1, 3), decision: Decision::Allow });
    assert_eq!(task.cursor(), Some(cursor));
    assert_eq!((task.activity(), task.cards().len(), task.pending_inputs().len()), before);
}

#[test]
fn a_replacement_settles_the_card_an_ended_host_left_but_never_an_open_question() {
    let mut task = running();
    fact(&mut task, RuntimeFact::HostEnded { unheard_card: card("session-ended"), resume: None, stalled: false, by_alondra: false });
    apply(&mut task, Event::ExecutionReleased { input: input("replace") });
    admit(&mut task, "replacement");
    assert!(task.cards().is_empty(), "the new execution is how the task goes on");
    assert_eq!(task.activity(), ActivityView::Starting);
    assert_eq!(task.generation(), 2);

    let mut asked = running();
    apply(&mut asked, Event::Ask { card: card("question") });
    fact(&mut asked, RuntimeFact::TurnEnded { turn: turn("root"), unheard_card: card("turn-card"), wake: None, awaits: None, stalled: false });
    fact(&mut asked, RuntimeFact::HostEnded { unheard_card: card("session-ended"), resume: None, stalled: false, by_alondra: false });
    apply(&mut asked, Event::ExecutionReleased { input: input("replace") });
    let admitted = asked.apply(asked.revision(), Event::Admit {
        node: AgentId::from("node"),
        conversation: ConversationId::new("conversation").unwrap(),
        instance: InstanceId::new("replacement").unwrap(),
        host: HostId::new("host").unwrap(),
    });
    assert_eq!(admitted, Err(Refusal::InvalidState), "a question the user has not answered still holds the task");
}

#[test]
fn what_someone_tells_the_node_joins_the_running_turn_or_waits_for_the_next_host() {
    let mut task = running();
    apply(&mut task, Event::Tell { input: input("told"), answers: None });
    assert_eq!(task.pending_inputs(), [&input("told")], "it waits in the inbox of the turn that runs");
    assert_eq!(task.apply(task.revision(), Event::Tell { input: input("told"), answers: None }), Err(Refusal::DuplicateObligation), "told once");
    fact(&mut task, RuntimeFact::InputConsumed { input: input("told") });
    assert!(task.pending_inputs().is_empty(), "and that same turn takes it");

    let mut ended = running();
    fact(&mut ended, RuntimeFact::TurnEnded { turn: turn("root"), unheard_card: card("turn-card"), wake: None, awaits: None, stalled: false });
    fact(&mut ended, RuntimeFact::HostEnded { unheard_card: card("session-ended"), resume: None, stalled: false, by_alondra: false });
    apply(&mut ended, Event::Tell { input: input("later"), answers: None });
    assert_eq!(ended.pending_inputs(), [&input("later")], "it waits for the host that resumes the session");

    let mut cancelled = running();
    apply(&mut cancelled, Event::Finish { intent: FinishIntent::Cancel, cleanup: operation("cleanup"), post_merge: None });
    apply(&mut cancelled, Event::Tell { input: input("clean"), answers: None });
    assert_eq!(cancelled.pending_inputs(), [&input("clean")], "a cancelled task's node can still be told to settle its worktrees");
}

#[test]
fn what_the_node_is_told_answers_the_card_that_asked_how_it_goes_on_but_never_a_question() {
    let mut rested = running();
    fact(&mut rested, RuntimeFact::TurnEnded { turn: turn("root"), unheard_card: card("turn-card"), wake: None, awaits: None, stalled: false });
    assert_eq!(rested.cards(), [(&card("turn-card"), WaitReason::Unheard)]);
    apply(&mut rested, Event::Tell { input: input("deliver"), answers: None });
    assert!(rested.cards().is_empty(), "being told how to go on is the answer the card waited for");
    assert_eq!(rested.pending_inputs(), [&input("deliver")]);
    assert_eq!(rested.activity(), ActivityView::Starting, "the node takes it in its next turn");

    let mut gone = running();
    fact(&mut gone, RuntimeFact::TurnEnded { turn: turn("root"), unheard_card: card("turn-card"), wake: None, awaits: None, stalled: false });
    fact(&mut gone, RuntimeFact::HostEnded { unheard_card: card("session-ended"), resume: None, stalled: false, by_alondra: false });
    apply(&mut gone, Event::Tell { input: input("later"), answers: None });
    assert!(gone.cards().is_empty());
    assert_eq!(gone.pending_inputs(), [&input("later")], "it waits for the host that resumes the session");

    let mut asking = running();
    apply(&mut asking, Event::Ask { card: card("question") });
    apply(&mut asking, Event::Tell { input: input("aside"), answers: None });
    assert_eq!(asking.cards(), [(&card("question"), WaitReason::Question)], "a question the node asked still waits on its answer");
    assert_eq!(asking.pending_inputs(), [&input("aside")]);
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 256,
        failure_persistence: None,
        rng_seed: proptest::test_runner::RngSeed::Fixed(0x1a9b_7),
        ..ProptestConfig::default()
    })]
    /// What lets a replay look up only the inputs each event names: an input becomes pending only
    /// through an event that names it, and `is_pending` answers what `pending_inputs` lists.
    #[test]
    fn an_input_becomes_pending_only_through_the_event_that_names_it(actions in prop::collection::vec((0u8..30, 0u8..6), 1..200)) {
        let pool: Vec<InputId> = ["initial", "a", "b", "c", "d", "e"].iter().map(|name| input(name)).collect();
        let mut task = TaskLifecycle::planned(TaskId::from("task"), input("initial")).unwrap();
        for (action, pick) in actions {
            let named = pool[usize::from(pick)].clone();
            let runtime = |fact| task.execution().cloned().map(|stamp| Event::Runtime { stamp, cursor: task.cursor().unwrap() + 1, fact });
            let first = task.pending_inputs().first().map(|input| (*input).clone()).unwrap_or_else(|| named.clone());
            let event = match action {
                0 => Some(Event::Admit { node: "node".into(), conversation: ConversationId::new("conversation").unwrap(), instance: InstanceId::new("instance").unwrap(), host: HostId::new("host").unwrap() }),
                1 => runtime(RuntimeFact::ResourceAvailable),
                2 => runtime(RuntimeFact::TurnStarted { turn: turn("root"), trigger: Trigger::Input(first) }),
                3 => runtime(RuntimeFact::InputConsumed { input: first }),
                4 => runtime(RuntimeFact::TurnEnded { turn: turn("root"), unheard_card: "unheard".into(), wake: None, awaits: None, stalled: false }),
                5..=8 => Some(Event::Tell { input: named, answers: None }),
                9 => Some(Event::ExecutionReleased { input: named }),
                10 => runtime(RuntimeFact::HostEnded { unheard_card: "ended".into(), resume: None, stalled: false, by_alondra: false }),
                11 => Some(Event::DoubtHandoff { card: "doubt".into(), input: named }),
                12 => Some(Event::SettleHandoff { card: "doubt".into(), resend: Some(named), unheard_card: "settled".into() }),
                13 => Some(Event::SettleHandoff { card: "doubt".into(), resend: None, unheard_card: "settled".into() }),
                14 => Some(Event::ResendUntaken { input: first, resend: named }),
                15 => runtime(RuntimeFact::ResourceReleased { problem_card: "recovery".into() }),
                16 => Some(Event::RetireReleasedExecution { problem_card: "recovery".into(), input: named }),
                17 => Some(Event::WaitForDependencies { dependencies: vec![TaskId::from("dependency")] }),
                18 => Some(Event::DependenciesResolved { input: named }),
                19 => Some(Event::Pause { card: "pause".into(), owner: Owner::User }),
                20 => Some(Event::Resume { card: "pause".into(), input: named }),
                21 => Some(Event::Present { delivery: "result".into() }),
                22 => Some(Event::HandBack { delivery: "result".into(), input: named }),
                23 => Some(Event::Finish { intent: FinishIntent::Cancel, cleanup: operation("cleanup"), post_merge: None }),
                24 => Some(Event::Reopen { input: named }),
                25 => runtime(RuntimeFact::HostEnded { unheard_card: "ended".into(), resume: Some(named), stalled: false, by_alondra: false }),
                26 => Some(Event::ResendDoubtful { input: first, resend: named }),
                27 => Some(Event::ExecutionLeftForReview),
                28 => Some(Event::DependenciesLanded),
                _ => Some(Event::Compact { input: named }),
            };
            let Some(event) = event else { continue };
            let before: Vec<InputId> = task.pending_inputs().into_iter().cloned().collect();
            let debug = format!("{task:?}");
            let names: Vec<InputId> = event.inputs().into_iter().cloned().collect();
            if task.apply(task.revision(), event).is_err() {
                prop_assert_eq!(format!("{task:?}"), debug, "a refused event leaves no trace");
                continue;
            }
            for pending in task.pending_inputs() {
                prop_assert!(before.contains(pending) || names.contains(pending), "{:?} became pending through an event that does not name it", pending);
            }
            for candidate in &pool {
                prop_assert_eq!(task.is_pending(candidate), task.pending_inputs().contains(&candidate));
            }
        }
    }
}

#[test]
fn advancing_leaves_the_aggregate_it_started_from_as_it_was() {
    let planned = || TaskLifecycle::planned(TaskId::from("task"), input("initial")).unwrap();
    let admission = || Event::Admit {
        node: AgentId::from("node"),
        conversation: ConversationId::new("conversation").unwrap(),
        instance: InstanceId::new("instance").unwrap(),
        host: HostId::new("host").unwrap(),
    };
    let task = planned();
    let next = task.advanced(task.revision(), admission()).unwrap();
    assert_eq!(task, planned(), "the aggregate a reader still holds is unchanged");
    let mut applied = planned();
    admit(&mut applied, "instance");
    assert_eq!(next, applied, "advancing reaches what applying reaches");
    assert_eq!(task.advanced(task.revision() + 1, admission()), Err(Refusal::StaleRevision));
    assert!(next.advanced(next.revision(), admission()).is_err(), "a second admission of the same execution is refused");
}

/// A task whose node declared work after the merge, with its delivery accepted and merged and the
/// root turn still running that work.
fn merged_with_work_after_it() -> TaskLifecycle {
    let mut task = running();
    apply(&mut task, Event::PostMergeDeclared { operation: operation("release") });
    apply(&mut task, Event::Present { delivery: "delivery".into() });
    apply(&mut task, Event::Accept { delivery: "delivery".into(), merge: Some(operation("merge")) });
    apply(&mut task, Event::MergeObserved { operation: operation("merge") });
    assert!(task.accepted());
    task
}

#[test]
fn a_host_that_ends_during_the_work_after_the_merge_asks_the_user_how_it_goes_on() {
    let mut task = merged_with_work_after_it();
    fact(&mut task, RuntimeFact::HostEnded { unheard_card: card("session-ended"), resume: None, stalled: false, by_alondra: false });
    assert_eq!(task.phase(), TaskPhase::Delivered);
    assert_eq!(task.activity(), ActivityView::Resting);
    assert_eq!(task.cards(), [(&card("session-ended"), WaitReason::Unheard)], "the ended session can no longer say the work ended");

    let mut task = merged_with_work_after_it();
    fact(&mut task, RuntimeFact::TurnEnded { turn: turn("root"), unheard_card: card("turn-card"), wake: None, awaits: None, stalled: false });
    assert!(task.cards().is_empty(), "a resting node may still say the work ended");
    fact(&mut task, RuntimeFact::HostEnded { unheard_card: card("session-ended"), resume: None, stalled: false, by_alondra: false });
    assert_eq!(task.cards(), [(&card("session-ended"), WaitReason::Unheard)], "once its session ends it cannot");
}

#[test]
fn a_resumed_session_goes_on_with_the_work_after_the_merge_without_a_card() {
    let mut task = merged_with_work_after_it();
    fact(&mut task, RuntimeFact::HostEnded { unheard_card: card("session-ended"), resume: Some(input("resumed")), stalled: false, by_alondra: false });
    assert!(task.cards().is_empty());
    assert_eq!(task.pending_inputs(), [&input("resumed")]);
    assert_eq!(task.phase(), TaskPhase::Delivered);
}

#[test]
fn ending_the_work_after_the_merge_or_telling_the_node_settles_the_card_of_its_ended_session() {
    let mut task = merged_with_work_after_it();
    fact(&mut task, RuntimeFact::HostEnded { unheard_card: card("session-ended"), resume: None, stalled: false, by_alondra: false });
    apply(&mut task, Event::PostMergeEnded { operation: operation("release"), fact: PostMergeFact::UserDecision });
    assert!(task.cards().is_empty());
    assert_eq!(task.post_merge(), None);

    let mut task = merged_with_work_after_it();
    fact(&mut task, RuntimeFact::HostEnded { unheard_card: card("session-ended"), resume: None, stalled: false, by_alondra: false });
    apply(&mut task, Event::Tell { input: input("told"), answers: None });
    assert!(task.cards().is_empty());
    assert_eq!(task.pending_inputs(), [&input("told")]);
}

/// A delivery the user answered with a reply: the node works on it in a turn of its own, which
/// left a background shell running when it ended.
fn answering_a_reply_with_background_work() -> TaskLifecycle {
    let mut task = running();
    apply(&mut task, Event::Present { delivery: "delivery".into() });
    fact(&mut task, RuntimeFact::TurnEnded { turn: turn("root"), unheard_card: card("turn-card"), wake: None, awaits: None, stalled: false });
    assert!(task.cards().is_empty() && task.activity() == ActivityView::Resting, "the delivery waits on the user");
    apply(&mut task, Event::Tell { input: input("reply"), answers: None });
    fact(&mut task, RuntimeFact::TurnStarted { turn: turn("reply"), trigger: Trigger::Input(input("reply")) });
    fact(&mut task, RuntimeFact::WorkStarted { turn: turn("reply"), work: work("snapshots") });
    fact(&mut task, RuntimeFact::TurnEnded { turn: turn("reply"), unheard_card: card("reply-card"), wake: None, awaits: None, stalled: false });
    assert_eq!((task.phase(), task.activity()), (TaskPhase::Delivered, ActivityView::OwnWork));
    task
}

#[test]
fn a_host_that_ends_while_the_node_works_on_the_users_reply_resumes_its_session() {
    let mut task = answering_a_reply_with_background_work();
    fact(&mut task, RuntimeFact::HostEnded { unheard_card: card("session-ended"), resume: Some(input("resumed")), stalled: false, by_alondra: false });
    assert_eq!(task.phase(), TaskPhase::Delivered);
    assert!(task.cards().is_empty(), "no card asks the user");
    assert_eq!(task.pending_inputs(), [&input("resumed")], "the resumed session is told to go on");
    assert_eq!(task.activity(), ActivityView::Starting);
}

#[test]
fn a_host_that_ends_while_the_node_works_on_the_users_reply_without_a_resume_leaves_the_delivery_standing() {
    let mut task = answering_a_reply_with_background_work();
    fact(&mut task, RuntimeFact::HostEnded { unheard_card: card("session-ended"), resume: None, stalled: false, by_alondra: false });
    assert_eq!((task.phase(), task.activity()), (TaskPhase::Delivered, ActivityView::Resting));
    assert!(task.cards().is_empty() && task.pending_inputs().is_empty(), "the delivery the user decides on is what stands");
}

#[test]
fn a_host_that_ends_on_a_delivery_at_rest_leaves_it_waiting_for_the_user() {
    let mut task = running();
    apply(&mut task, Event::Present { delivery: "delivery".into() });
    fact(&mut task, RuntimeFact::TurnEnded { turn: turn("root"), unheard_card: card("turn-card"), wake: None, awaits: None, stalled: false });
    fact(&mut task, RuntimeFact::HostEnded { unheard_card: card("session-ended"), resume: Some(input("resumed")), stalled: false, by_alondra: false });
    assert!(task.cards().is_empty() && task.pending_inputs().is_empty(), "nothing was cut: the delivery still waits on the user");
}

#[test]
fn a_host_that_ends_on_a_delivery_that_owes_nothing_after_the_merge_asks_nothing() {
    let mut task = running();
    apply(&mut task, Event::Present { delivery: "delivery".into() });
    apply(&mut task, Event::Accept { delivery: "delivery".into(), merge: None });
    fact(&mut task, RuntimeFact::HostEnded { unheard_card: card("session-ended"), resume: None, stalled: false, by_alondra: false });
    assert!(task.cards().is_empty());
}

fn delivered_over(cards: &[Event]) -> TaskLifecycle {
    let mut task = running();
    fact(&mut task, RuntimeFact::TurnEnded { turn: turn("root"), unheard_card: "unheard".into(), wake: None, awaits: None, stalled: false });
    for card in cards {
        apply(&mut task, card.clone());
    }
    apply(&mut task, Event::Present { delivery: "result".into() });
    task
}
fn held(task: &TaskLifecycle) -> Vec<InteractionId> {
    task.cards().into_iter().map(|(card, _)| card.clone()).collect()
}

#[test]
fn a_hand_back_tells_the_session_how_it_goes_on_when_its_turn_ended_unheard() {
    let mut task = delivered_over(&[]);
    assert_eq!(held(&task), vec![InteractionId::from("unheard")]);
    apply(&mut task, Event::HandBack { delivery: "result".into(), input: input("changes") });
    assert!(task.cards().is_empty());
    assert_eq!(task.stage(), Some(WorkStage::ChangesRequested));
    assert_eq!(task.pending_inputs(), vec![&input("changes")]);
}

#[test]
fn a_hand_back_keeps_the_questions_that_still_wait_and_queues_the_changes() {
    let mut task = delivered_over(&[Event::Ask { card: "question".into() }]);
    apply(&mut task, Event::HandBack { delivery: "result".into(), input: input("changes") });
    assert_eq!(held(&task), vec![InteractionId::from("question")]);
    assert_eq!(task.phase(), TaskPhase::InProgress);
    assert_eq!(task.stage(), Some(WorkStage::ChangesRequested));
    assert_eq!(task.pending_inputs(), vec![&input("changes")]);
}


#[test]
fn retry_answer_before_native_readiness_preserves_original_mission_and_never_claims_availability(){
    let mut task=TaskLifecycle::planned("task".into(),input("original-mission")).unwrap();admit(&mut task,"instance");apply(&mut task,Event::Ask{card:"retry".into()});apply(&mut task,Event::Answer{card:"retry".into(),input:input("user-retry")});
    assert_eq!(task.resource(),Some(ResourceEvidence::Reserved));assert_eq!(task.pending_inputs().iter().map(|input|input.as_str()).collect::<Vec<_>>(),["original-mission","user-retry"]);assert!(task.turn().is_none());
    let mut started_first=TaskLifecycle::planned("task".into(),input("original-mission")).unwrap();admit(&mut started_first,"instance");apply(&mut started_first,Event::Ask{card:"retry".into()});apply(&mut started_first,Event::Answer{card:"retry".into(),input:input("user-retry")});
    fact(&mut started_first,RuntimeFact::TurnStarted{turn:turn("before-readiness"),trigger:Trigger::Input(input("original-mission"))});
    assert_eq!(started_first.resource(),Some(ResourceEvidence::Available),"a turn the provider started proves its resource is up");assert_eq!(started_first.pending_inputs().iter().map(|input|input.as_str()).collect::<Vec<_>>(),["user-retry"]);
    fact(&mut task,RuntimeFact::ResourceAvailable);fact(&mut task,RuntimeFact::TurnStarted{turn:turn("actual"),trigger:Trigger::Input(input("original-mission"))});assert_eq!(task.pending_inputs().iter().map(|input|input.as_str()).collect::<Vec<_>>(),["user-retry"]);
}


#[test]
fn a_host_move_may_ignore_only_the_named_answered_callbacks() {
    let old = CallbackId::new("superseded-plan").unwrap();
    let allowed = std::collections::BTreeSet::from([old.clone()]);
    let active = || {
        let mut active = running();
        fact(&mut active, RuntimeFact::Ask { card: "old-plan".into(), callback: old.clone(), reason: WaitReason::Permission });
        apply(&mut active, Event::Decide { card: "old-plan".into(), decision: Decision::Deny { message: "superseded".into() } });
        active
    };
    assert!(!active().quiescent_except_callbacks(&allowed), "a root turn still runs");
    let end = || RuntimeFact::TurnEnded { turn: turn("root"), unheard_card: "unused".into(), wake: None, awaits: None, stalled: false };
    let idle = || {
        let mut idle = active();
        fact(&mut idle, end());
        idle
    };
    assert!(idle().quiescent_except_callbacks(&allowed));
    assert!(!idle().quiescent_except_callbacks(&std::collections::BTreeSet::new()));
    let mut another_plan = idle();
    fact(&mut another_plan, RuntimeFact::Ask { card: "current-plan".into(), callback: CallbackId::new("current-plan").unwrap(), reason: WaitReason::Permission });
    assert!(!another_plan.quiescent_except_callbacks(&allowed), "the current plan still needs an answer");
    apply(&mut another_plan, Event::Decide { card: "current-plan".into(), decision: Decision::Allow });
    assert!(!another_plan.quiescent_except_callbacks(&allowed), "the current plan's answer still needs delivery");
    for name in ["native-child", "native-command"] {
        let mut background = active();
        fact(&mut background, RuntimeFact::WorkStarted { turn: turn("root"), work: work(name) });
        fact(&mut background, end());
        assert!(!background.quiescent_except_callbacks(&allowed), "native work still runs");
        fact(&mut background, RuntimeFact::WorkEnded { work: work(name), continuation: continuation("native-notification") });
        assert!(!background.quiescent_except_callbacks(&allowed), "a real owned continuation remains");
        fact(&mut background, RuntimeFact::TurnStarted { turn: turn("notified"), trigger: Trigger::OwnedContinuation(continuation("native-notification")) });
        assert!(!background.quiescent_except_callbacks(&allowed), "the turn reading the continuation still runs");
        fact(&mut background, RuntimeFact::TurnEnded { turn: turn("notified"), unheard_card: "unused".into(), wake: None, awaits: None, stalled: false });
        assert!(background.quiescent_except_callbacks(&allowed));
    }
    let mut input_pending = idle();
    apply(&mut input_pending, Event::Tell { input: input("queued"), answers: None });
    assert!(!input_pending.quiescent_except_callbacks(&allowed), "a queued input remains");
    let mut effect_pending = idle();
    fact(&mut effect_pending, RuntimeFact::EffectAccepted { operation: operation("native-effect") });
    assert!(!effect_pending.quiescent_except_callbacks(&allowed), "a native effect remains");
}

/// A delivery whose node ended its turn resting.
fn resting_delivery() -> TaskLifecycle {
    let mut task = running();
    apply(&mut task, Event::Present { delivery: "result".into() });
    stalled(&mut task, "root", None);
    assert_eq!((task.phase(), task.activity()), (TaskPhase::Delivered, ActivityView::Resting));
    task
}
fn unfinished(task: &mut TaskLifecycle, wake: Option<&str>) -> Result<(), Refusal> {
    task.apply(task.revision(), Event::Unfinished { unheard_card: "stalled-owed".into(), wake: wake.map(input), stalled: true })
}

/// beta-go, 3 November: the node presented, asked the user, was told the answer and rested on
/// it for two hours. The step it owes wakes it up to three times; resting again waits on the
/// orchestrator, never on the user, who still sees only the delivery.
#[test]
fn unfinished_wakes_a_resting_delivery_up_to_three_times_then_waits_on_the_orchestrator() {
    let mut task = resting_delivery();
    let review = Several::new([InteractionId::from("result")]).map(LiveState::WaitingUser);
    unfinished(&mut task, Some("owed")).unwrap();
    assert_eq!(task.pending_inputs(), vec![&input("owed")], "the node is woken with the step it owes");
    assert!(task.cards().is_empty());
    started(&mut task, "woken", "owed");
    stalled(&mut task, "woken", None);
    for n in 2..=EMPTY_TURN_WAKES {
        let (owed, turn) = (format!("owed-{n}"), format!("woken-{n}"));
        unfinished(&mut task, Some(&owed)).unwrap();
        started(&mut task, &turn, &owed);
        stalled(&mut task, &turn, None);
    }
    unfinished(&mut task, Some("owed-again")).unwrap();
    assert_eq!(task.cards(), [(&InteractionId::from("stalled-owed"), WaitReason::Unheard)]);
    assert!(task.pending_inputs().is_empty());
    assert_eq!(task.live(), review, "the user sees only the delivery");
    assert_eq!(unfinished(&mut task, None), Err(Refusal::InvalidState), "one case at a time");
    apply(&mut task, Event::Answer { card: "stalled-owed".into(), input: input("instruction") });
    assert_eq!(task.pending_inputs(), vec![&input("instruction")], "the orchestrator's instruction reaches the node");
    assert_eq!(task.phase(), TaskPhase::Delivered, "the delivery stays");
}

#[test]
fn unfinished_is_refused_outside_a_resting_delivery() {
    let mut working = running();
    apply(&mut working, Event::Present { delivery: "result".into() });
    assert_eq!(unfinished(&mut working, Some("owed")), Err(Refusal::InvalidState), "a turn still runs");
    let mut in_progress = running();
    stalled(&mut in_progress, "root", None);
    assert_eq!(unfinished(&mut in_progress, None), Err(Refusal::InvalidState), "nothing is delivered");
    let mut told = resting_delivery();
    apply(&mut told, Event::Tell { input: input("told"), answers: None });
    assert_eq!(unfinished(&mut told, Some("owed")), Err(Refusal::InvalidState), "something already reaches the node");
    let mut woken = resting_delivery();
    unfinished(&mut woken, Some("owed")).unwrap();
    assert_eq!(unfinished(&mut woken, Some("owed")), Err(Refusal::InvalidState), "the wake already waits");
    let mut planned = TaskLifecycle::planned(TaskId::from("task"), input("initial")).unwrap();
    assert_eq!(unfinished(&mut planned, None), Err(Refusal::InvalidState));
}

/// What the provider itself runs, folded from the facts it reported: its root turn and its work.
#[derive(Default)]
struct Provider {
    turn: Option<TurnId>,
    work: std::collections::BTreeSet<WorkId>,
    fresh: u32,
}
impl Provider {
    fn fresh(&mut self, kind: &str) -> String {
        self.fresh += 1;
        format!("{kind}-{}", self.fresh)
    }
    /// The fact of `action` the provider reports next, as it would, whatever the journal expects.
    fn report(&mut self, task: &TaskLifecycle, action: u8, pick: usize) -> Option<RuntimeFact> {
        let pick_from = |items: Vec<String>| (!items.is_empty()).then(|| items[pick % items.len()].clone());
        Some(match action {
            0 => {
                let trigger = match pick % 3 {
                    0 => Trigger::Input(task.pending_inputs().first().map(|input| (*input).clone()).unwrap_or_else(|| input(&self.fresh("told")))),
                    1 => Trigger::OwnedContinuation(continuation(&self.fresh("notified"))),
                    _ => Trigger::Unprompted,
                };
                let started = turn(&self.fresh("turn"));
                self.turn = Some(started.clone());
                RuntimeFact::TurnStarted { turn: started, trigger }
            }
            1 => {
                let running = self.turn.clone().unwrap_or_else(|| turn(&self.fresh("turn")));
                let started = work(&self.fresh("work"));
                self.turn = Some(running.clone());
                self.work.insert(started.clone());
                RuntimeFact::WorkStarted { turn: running, work: started }
            }
            2 => {
                let ended = pick_from(self.work.iter().map(|work| work.as_str().to_owned()).collect()).unwrap_or_else(|| self.fresh("work"));
                self.work.remove(&work(&ended));
                RuntimeFact::WorkEnded { work: work(&ended), continuation: continuation(&self.fresh("notified")) }
            }
            3 => RuntimeFact::ContinuationConsumed { continuation: continuation(&self.fresh("notified")) },
            4 => {
                let ended = self.turn.take()?;
                RuntimeFact::TurnEnded { turn: ended, unheard_card: InteractionId::from(self.fresh("unheard").as_str()), wake: None, awaits: None, stalled: pick % 2 == 0 }
            }
            _ => return None,
        })
    }
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 512,
        failure_persistence: None,
        rng_seed: proptest::test_runner::RngSeed::Fixed(0xfac7),
        ..ProptestConfig::default()
    })]
    /// 2026-11-10: the journal refused the facts its providers reported whenever they did not come
    /// in the order it expected (a turn Claude started with an input still in the inbox, work of a
    /// turn it never saw start, the end of that turn), and the daemon left them out. Tasks then read
    /// «Trabajando» or «Esperando a que Claude empiece» for hours with an idle node. Whatever order
    /// the provider reports its turns and work in, and whatever the task is told meanwhile, every
    /// fact is taken, and the task works exactly while the provider runs a turn.
    #[test]
    fn the_task_works_exactly_while_its_provider_runs_a_turn(actions in prop::collection::vec((0u8..6, any::<usize>()), 1..120)) {
        let mut task = running();
        let mut provider = Provider { turn: task.turn().cloned(), ..Provider::default() };
        for (action, pick) in actions {
            if action == 5 {
                let told = input(&provider.fresh("told"));
                let told = task.apply(task.revision(), Event::Tell { input: told, answers: None });
                prop_assert!(told.is_ok(), "{:?}", told);
                continue;
            }
            let Some(reported) = provider.report(&task, action, pick) else { continue };
            let stamp = task.execution().unwrap().clone();
            let cursor = task.cursor().unwrap() + 1;
            let taken = task.apply(task.revision(), Event::Runtime { stamp, cursor, fact: reported.clone() });
            prop_assert!(taken.is_ok(), "{:?} was refused ({:?}): {:?}", reported, taken, task);
            prop_assert_eq!(task.activity() == ActivityView::Working, provider.turn.is_some(), "after {:?}: {:?}", reported, task);
            if provider.turn.is_some() {
                prop_assert_eq!(task.turn(), provider.turn.as_ref());
            }
            if task.activity() == ActivityView::OwnWork {
                prop_assert!(!provider.work.is_empty(), "work of its own with none running: {:?}", task);
            }
        }
    }
}

#[test]
fn what_a_task_no_node_started_is_told_waits_in_order_for_the_node_that_starts_it() {
    let mut task = TaskLifecycle::planned(TaskId::from("task"), input("initial")).unwrap();
    apply(&mut task, Event::Tell { input: input("first"), answers: None });
    apply(&mut task, Event::Tell { input: input("second"), answers: None });
    assert_eq!(task.execution(), None, "telling a task starts no node");
    assert_eq!(task.pending_inputs(), [&input("initial"), &input("first"), &input("second")]);
    assert_eq!((task.phase(), task.live()), (TaskPhase::Unstarted, None), "it is still a task no node started");
    assert_eq!(task.apply(task.revision(), Event::Tell { input: input("first"), answers: None }), Err(Refusal::DuplicateObligation));
    admit(&mut task, "instance");
    fact(&mut task, RuntimeFact::ResourceAvailable);
    started(&mut task, "root", "initial");
    assert_eq!(task.pending_inputs(), [&input("first"), &input("second")], "the node starts with its plan, then what it was told");
    fact(&mut task, RuntimeFact::InputConsumed { input: input("first") });
    fact(&mut task, RuntimeFact::InputConsumed { input: input("second") });
    assert!(task.pending_inputs().is_empty(), "each message reaches the node once");
}

/// A task whose node waits to be handed its input, as Alondra sees it when the node has no host.
fn delivering() -> TaskLifecycle {
    let mut task = TaskLifecycle::planned(TaskId::from("task"), input("initial")).unwrap();
    admit(&mut task, "instance");
    fact(&mut task, RuntimeFact::ResourceAvailable);
    task
}

#[test]
fn a_takeover_its_host_never_answered_is_refused_and_the_same_input_goes_to_a_fresh_host() {
    let mut task = delivering();
    assert_eq!(task.activity(), ActivityView::Starting);
    fact(&mut task, RuntimeFact::TakenOver);
    assert_eq!(task.takeover(), Takeover::Pending);
    fact(&mut task, RuntimeFact::HostEnded { unheard_card: "ended".into(), resume: None, stalled: false, by_alondra: false });
    assert_eq!(task.takeover(), Takeover::Pending, "the end of the host is Alondra's own reading, not an answer");
    let stamp = task.execution().unwrap().clone();
    let cursor = task.cursor().unwrap() + 1;
    assert_eq!(task.apply(task.revision(), Event::Runtime { stamp, cursor, fact: RuntimeFact::TakenOver }), Err(Refusal::RepeatedTakeover));
    fact(&mut task, RuntimeFact::TakeoverUnanswered);
    assert_eq!(task.takeover(), Takeover::Unanswered);
    assert_eq!(task.pending_inputs(), [&input("initial")], "the input waits as it was, once");
    assert!(task.cards().is_empty(), "nobody is asked about a host that showed nothing");
    fact(&mut task, RuntimeFact::TakenOver);
    started(&mut task, "root", "initial");
    assert_eq!((task.takeover(), task.activity()), (Takeover::None, ActivityView::Working));
}

#[test]
fn an_unanswered_takeover_needs_one_first() {
    let mut task = delivering();
    let stamp = task.execution().unwrap().clone();
    let cursor = task.cursor().unwrap() + 1;
    assert_eq!(task.apply(task.revision(), Event::Runtime { stamp, cursor, fact: RuntimeFact::TakeoverUnanswered }), Err(Refusal::InvalidState));
}

/// What Alondra's look at a task no host of its own holds goes on with: a node at work, about to
/// start, or with a notification to take up, unless the user holds it on a pause, a pause holds it
/// after it was taken over (the end of the pause takes it over), or the task is ending, which its
/// drain owns.
fn taken_over_by_alondra(task: &TaskLifecycle) -> bool {
    !matches!(task.phase(), TaskPhase::Finishing | TaskPhase::Completed | TaskPhase::Cancelled)
        && task.execution().is_some()
        && matches!(task.activity(), ActivityView::Working | ActivityView::OwnWork | ActivityView::Starting | ActivityView::Continuation)
        && !task.cards().into_iter().any(|(card, reason)| reason == WaitReason::Pause
            && (task.card_owner(card) == Some(Owner::User) || task.takeover() != Takeover::None))
}

/// What a look of the daemon can change: never the revision or the cursor alone.
fn shape(task: &TaskLifecycle) -> String {
    format!("{:?} {:?} {:?} {:?} {:?} {:?} {:?}", task.phase(), task.activity(), task.takeover(), task.turn(), task.pending_inputs(), task.cards(), task.live())
}

/// A fresh host takes what the execution waits for: the input it was handed, or, in place of a
/// host still at work that showed nothing, the session it resumes. When it cannot, the takeover
/// failed, as one whose host's end the task cannot take does: the task holds on the user's card,
/// or on the pause that holds it already, whose end takes it over.
fn fresh_host_takes_over(task: &mut TaskLifecycle, look: usize) -> Result<(), Refusal> {
    let runtime = |task: &mut TaskLifecycle, fact| {
        let stamp = task.execution().unwrap().clone();
        let cursor = task.cursor().unwrap() + 1;
        task.apply(task.revision(), Event::Runtime { stamp, cursor, fact })
    };
    if matches!(task.resource(), Some(ResourceEvidence::ObservationPending | ResourceEvidence::Released)) {
        return Err(Refusal::InvalidState);
    }
    if task.activity() != ActivityView::Starting {
        let resume = input(&format!("resumed-{look}"));
        runtime(task, RuntimeFact::HostEnded { unheard_card: format!("ended-{look}").as_str().into(), resume: Some(resume), stalled: false, by_alondra: false })
            .or_else(|_| runtime(task, RuntimeFact::HostEnded { unheard_card: format!("ended-{look}").as_str().into(), resume: None, stalled: false, by_alondra: false }))?;
    }
    if task.resource() == Some(ResourceEvidence::Reserved) {
        runtime(task, RuntimeFact::ResourceAvailable)?;
    }
    match task.pending_inputs().first().map(|input| (*input).clone()) {
        Some(handed) if task.activity() == ActivityView::Starting => {
            runtime(task, RuntimeFact::TurnStarted { turn: turn(&format!("fresh-{look}")), trigger: Trigger::Input(handed) })?;
            if task.turn().is_some() { Ok(()) } else { Err(Refusal::InvalidState) }
        }
        _ => Ok(()),
    }
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 512,
        failure_persistence: None,
        rng_seed: proptest::test_runner::RngSeed::Fixed(0x7a_ce),
        ..ProptestConfig::default()
    })]
    /// From any state a task reaches, with nothing from outside and every host Alondra adopts
    /// showing nothing, each look of Alondra changes the task, never asks anyone about it, and
    /// within two looks the task runs a turn of a fresh host, waits on its owner, or ended.
    #[test]
    fn a_task_no_host_holds_reaches_a_live_turn_or_its_owner_and_no_takeover_repeats_unchanged(
        started in any::<bool>(),
        actions in prop::collection::vec(prop_oneof![1 => Just(72u8), 1 => Just(73u8), 8 => 0u8..72], 1..160),
    ) {
        let mut task = if started { running() } else { TaskLifecycle::planned(TaskId::from("task"), input("initial")).unwrap() };
        for action in actions {
            if let Some(event) = arbitrary_event(&task, action) {
                let _ = task.apply(task.revision(), event);
            }
        }
        let mut live_turn = false;
        let mut held = false;
        for look in 0..2 {
            if !taken_over_by_alondra(&task) || live_turn || held {
                break;
            }
            let before = shape(&task);
            let cards = task.cards().len();
            let earlier = task.takeover();
            let stamp = task.execution().unwrap().clone();
            let cursor = task.cursor().unwrap() + 1;
            let fresh = match task.apply(task.revision(), Event::Runtime { stamp, cursor, fact: RuntimeFact::TakenOver }) {
                Ok(()) => earlier == Takeover::Unanswered,
                Err(Refusal::RepeatedTakeover) => {
                    for fact in [RuntimeFact::TakeoverUnanswered, RuntimeFact::TakenOver] {
                        let stamp = task.execution().unwrap().clone();
                        let cursor = task.cursor().unwrap() + 1;
                        let taken = task.apply(task.revision(), Event::Runtime { stamp, cursor, fact });
                        prop_assert!(taken.is_ok(), "an unanswered takeover goes to a fresh host ({:?}): {:?}", taken, task);
                    }
                    true
                }
                Err(refusal) => return Err(TestCaseError::fail(format!("the takeover was refused ({refusal:?}): {task:?}"))),
            };
            if fresh {
                if fresh_host_takes_over(&mut task, look).is_err() {
                    held = task.cards().into_iter().any(|(_, reason)| reason == WaitReason::Pause);
                    if !held {
                        let lost = task.apply(task.revision(), Event::Pause { card: "host-lost".into(), owner: Owner::User });
                        prop_assert!(lost.is_ok(), "a takeover that fails holds the task on the user's card ({:?}): {:?}", lost, task);
                    }
                }
                live_turn = task.turn().is_some();
            }
            prop_assert_ne!(shape(&task), before, "a look of Alondra changed nothing: {:?}", task);
            prop_assert!(cards > 0 || task.cards().is_empty(), "a look of Alondra asked someone: {:?}", task);
        }
        prop_assert!(!taken_over_by_alondra(&task) || live_turn || held,
            "two looks left the task with no host and no turn: {:?}", task);
    }
}

/// A provider fact the aggregate has no use for, or that came in an order it did not expect, is
/// taken all the same; only what is not a fact of this execution (another execution, a repeat, a
/// gap) or not a fact at all (an empty id, a task that waits on itself, an ask that is no question
/// or permission) is refused.
fn provider_fact(task: &TaskLifecycle, kind: u8, pick: u8, fresh: u32) -> RuntimeFact {
    let inputs = ["initial", "told", "wake", "wake-again", "resumed", "changes", "next"];
    let turns = ["root", "woken", "told", "own"];
    let pool = |values: &[&str]| values[usize::from(pick) % values.len()].to_owned();
    let some_input = || match task.pending_inputs().first() {
        Some(pending) if pick % 3 == 0 => (*pending).clone(),
        _ => input(&pool(&inputs)),
    };
    let some_turn = || match task.turn() {
        Some(running) if pick % 3 == 0 => running.clone(),
        _ => turn(&pool(&turns)),
    };
    let callback = CallbackId::new(pool(&["first", "second", "asked", "policy"])).unwrap();
    let fresh_card = InteractionId::from(format!("fact-card-{fresh}").as_str());
    let awaits = match pick % 6 {
        0 => Some(Await::User(fresh_card.clone())),
        1 => Some(Await::Orchestrator(fresh_card.clone())),
        2 => Some(Await::Tasks(Several::new([TaskId::from("dependency")]).unwrap())),
        3 => Some(Await::Machine),
        4 => Some(Await::Github),
        _ => None,
    };
    match kind % 18 {
        0 => RuntimeFact::Ask { card: fresh_card, callback, reason: if pick % 2 == 0 { WaitReason::Question } else { WaitReason::Permission } },
        1 => RuntimeFact::ResourceAvailable,
        2 => RuntimeFact::TurnStarted {
            turn: some_turn(),
            trigger: match pick % 3 {
                0 => Trigger::Input(some_input()),
                1 => Trigger::OwnedContinuation(continuation(&pool(&["wake", "callback-wake", "notified"]))),
                _ => Trigger::Unprompted,
            },
        },
        3 => RuntimeFact::InputConsumed { input: some_input() },
        4 => RuntimeFact::InputDropped { input: some_input(), card: fresh_card },
        5 => RuntimeFact::WorkStarted { turn: some_turn(), work: work(&pool(&["child", "other"])) },
        6 => RuntimeFact::WorkEnded { work: work(&pool(&["child", "other"])), continuation: continuation(&pool(&["wake", "notified"])) },
        7 => RuntimeFact::ContinuationConsumed { continuation: continuation(&pool(&["wake", "callback-wake", "notified"])) },
        8 => RuntimeFact::TurnEnded {
            turn: some_turn(),
            unheard_card: fresh_card,
            wake: (pick % 2 == 0).then(|| input(&format!("fact-wake-{fresh}"))).or_else(|| (pick % 7 == 1).then(some_input)),
            awaits,
            stalled: pick % 4 == 1,
        },
        9 => RuntimeFact::CallbackSettled { callback, continuation: continuation(&pool(&["callback-wake", "wake"])) },
        10 => RuntimeFact::CallbackAborted { callback, unheard_card: fresh_card },
        11 => RuntimeFact::AnsweredByPolicy { callback, decision: Decision::Allow },
        12 => RuntimeFact::EffectAccepted { operation: operation(&pool(&["effect", "other-effect"])) },
        13 => RuntimeFact::InterruptAccepted { turn: some_turn() },
        14 => RuntimeFact::EffectObserved { operation: operation(&pool(&["effect", "other-effect"])) },
        15 => RuntimeFact::Notification,
        16 => RuntimeFact::HostStopped { unheard_card: fresh_card },
        _ => RuntimeFact::HostEnded { unheard_card: fresh_card, resume: (pick % 2 == 0).then(some_input), stalled: false, by_alondra: pick % 3 == 0 },
    }
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 512,
        failure_persistence: None,
        rng_seed: proptest::test_runner::RngSeed::Fixed(0xfac7_5),
        ..ProptestConfig::default()
    })]
    #[test]
    fn any_provider_fact_about_the_current_execution_is_accepted(
        started in any::<bool>(),
        actions in prop::collection::vec(0u8..74, 1..120),
        facts in prop::collection::vec((any::<u8>(), any::<u8>()), 1..12),
    ) {
        let mut task = if started { running() } else { TaskLifecycle::planned(TaskId::from("task"), input("initial")).unwrap() };
        for action in actions {
            if let Some(event) = arbitrary_event(&task, action) {
                let _ = task.apply(task.revision(), event);
            }
        }
        for (fresh, (kind, pick)) in facts.into_iter().enumerate() {
            let Some(stamp) = task.execution().cloned() else { break };
            let cursor = task.cursor().unwrap() + 1;
            let reported = provider_fact(&task, kind, pick, fresh as u32);
            let before = format!("{task:?}");
            let taken = task.apply(task.revision(), Event::Runtime { stamp, cursor, fact: reported.clone() });
            prop_assert!(taken.is_ok(), "{:?} was refused ({:?}): {}", reported, taken, before);
            prop_assert_eq!(task.cursor(), Some(cursor));
        }
    }
}

#[test]
fn an_input_consumed_outside_a_turn_opens_the_turn_it_proves() {
    let mut task = running();
    fact(&mut task, RuntimeFact::TurnEnded { turn: turn("root"), unheard_card: card("turn-card"), wake: None, awaits: None, stalled: false });
    apply(&mut task, Event::Tell { input: input("told"), answers: None });
    fact(&mut task, RuntimeFact::InputConsumed { input: input("told") });
    assert_eq!(task.activity(), ActivityView::Working);
    assert!(task.pending_inputs().is_empty());
    assert!(task.cards().is_empty(), "the node went on with what it was told");
}

#[test]
fn a_turn_end_nobody_saw_start_ends_the_turn() {
    let mut task = waiting_for_the_next_input();
    fact(&mut task, RuntimeFact::TurnEnded { turn: turn("unseen"), unheard_card: card("unseen-card"), wake: None, awaits: None, stalled: false });
    assert_eq!(task.pending_inputs(), [&input("next")], "the input the turn did not take still waits");
    assert_eq!(task.activity(), ActivityView::Starting);
}

/// 2026-11-10 13:54: after several doubtful inputs were sent again, the head of the task's queue
/// was not the input Codex took next. Codex started a turn with each of two later inputs and ended
/// it; the journal refused both starts as the wrong input and then the end as outside a turn, and
/// never saw the turns its host ran. Each is taken as the provider reports it.
#[test]
fn turns_the_provider_starts_with_inputs_behind_the_head_of_the_queue_are_taken() {
    let mut task = running();
    fact(&mut task, RuntimeFact::TurnEnded { turn: turn("root"), unheard_card: card("turn-card"), wake: None, awaits: None, stalled: false });
    apply(&mut task, Event::Tell { input: input("resent"), answers: None });
    apply(&mut task, Event::Tell { input: input("first"), answers: None });
    apply(&mut task, Event::Tell { input: input("second"), answers: None });
    assert_eq!(task.pending_inputs(), [&input("resent"), &input("first"), &input("second")]);
    fact(&mut task, RuntimeFact::TurnStarted { turn: turn("codex-1"), trigger: Trigger::Input(input("first")) });
    fact(&mut task, RuntimeFact::InputConsumed { input: input("second") });
    assert_eq!(task.turn(), Some(&turn("codex-1")));
    fact(&mut task, RuntimeFact::TurnEnded { turn: turn("codex-1"), unheard_card: card("codex-1-card"), wake: None, awaits: None, stalled: false });
    fact(&mut task, RuntimeFact::InputConsumed { input: input("resent") });
    assert_eq!(task.activity(), ActivityView::Working, "the input it consumed proves a turn runs");
    fact(&mut task, RuntimeFact::TurnEnded { turn: turn("codex-2"), unheard_card: card("codex-2-card"), wake: None, awaits: None, stalled: false });
    assert!(task.pending_inputs().is_empty(), "every input the provider took left the queue");
    assert_eq!(task.cards(), [(&card("codex-2-card"), WaitReason::Unheard)]);
}

/// 11 November, 00:21: a permission answered inside an open turn waited three hours for a slot while
/// it still counted as working. Until the answer reaches its turn, the turn takes no slot and waits
/// for one.
#[test]
fn a_turn_whose_answer_has_not_reached_it_takes_no_slot() {
    let mut task = running();
    let callback = CallbackId::new("permission-callback").unwrap();
    fact(&mut task, RuntimeFact::Ask { card: "permission".into(), callback: callback.clone(), reason: WaitReason::Permission });
    apply(&mut task, Event::Decide { card: "permission".into(), decision: Decision::Allow });
    assert!(!task.holds_slot(), "the answer has not reached its turn");
    assert!(task.waits_for_slot());
    assert_eq!(task.obligation().map(|obligation| obligation.owed), Some(Owed::HandDecision));
    fact(&mut task, RuntimeFact::CallbackSettled { callback, continuation: continuation("allowed") });
    assert!(task.holds_slot(), "the answer reached its turn, which works again");
    assert!(!task.waits_for_slot());
}


#[test]
fn retiring_recovery_preserves_the_session_inputs_and_other_decisions() {
    let mut task = resting_delivery();
    apply(&mut task, Event::Pause { card: "recovery".into(), owner: Owner::User });
    apply(&mut task, Event::Tell { input: input("queued"), answers: None });
    apply(&mut task, Event::Ask { card: "question".into() });
    let pending = task.pending_inputs().into_iter().cloned().collect::<Vec<_>>();
    let activity = task.activity();
    let execution = task.execution().cloned();
    let delivery = task.delivery().cloned();
    apply(&mut task, Event::RecoveryEnded { card: "recovery".into() });
    assert_eq!(task.pending_inputs().into_iter().cloned().collect::<Vec<_>>(), pending);
    assert_eq!(task.activity(), activity);
    assert_eq!(task.execution(), execution.as_ref());
    assert_eq!(task.delivery(), delivery.as_ref());
    assert_eq!(held(&task), [InteractionId::from("question")]);
    let revision = task.revision();
    assert_eq!(task.apply(revision, Event::RecoveryEnded { card: "recovery".into() }), Err(Refusal::CorrelationMismatch));
    assert_eq!(task.revision(), revision);

}

#[test]
fn recovery_retirement_cannot_end_a_question_capacity_pause_or_callback() {
    let mut tasks = vec![];
    let mut question = running();
    apply(&mut question, Event::Present { delivery: "result".into() });
    apply(&mut question, Event::Ask { card: "held".into() });
    tasks.push(question);
    let mut capacity = running();
    apply(&mut capacity, Event::Present { delivery: "result".into() });
    apply(&mut capacity, Event::Pause { card: "held".into(), owner: Owner::Capacity(Capacity::Usage) });
    tasks.push(capacity);
    let mut callback = running();
    apply(&mut callback, Event::Present { delivery: "result".into() });
    fact(&mut callback, RuntimeFact::Ask { card: "held".into(), callback: CallbackId::new("permission").unwrap(), reason: WaitReason::Permission });
    tasks.push(callback);
    let mut unfinished = running();
    apply(&mut unfinished, Event::Pause { card: "held".into(), owner: Owner::User });
    tasks.push(unfinished);
    for mut task in tasks {
        let cards = task.cards().into_iter().map(|(id, reason)| (id.clone(), reason)).collect::<Vec<_>>();
        let revision = task.revision();
        assert_eq!(task.apply(revision, Event::RecoveryEnded { card: "held".into() }), Err(Refusal::InvalidState));
        assert_eq!(task.revision(), revision);
        assert_eq!(task.cards().into_iter().map(|(id, reason)| (id.clone(), reason)).collect::<Vec<_>>(), cards);
    }
}

#[test]
fn retiring_an_orchestrators_unheard_decision_preserves_the_other_decisions() {
    let mut task = resting_delivery();
    apply(&mut task, Event::Unfinished {
        unheard_card: "unheard".into(), wake: None, stalled: true,
    });
    apply(&mut task, Event::Ask { card: "question".into() });
    assert_eq!(task.card_owner(&"unheard".into()), Some(Owner::Orchestrator));
    assert_eq!(task.cards(), [
        (&InteractionId::from("question"), WaitReason::Question),
        (&InteractionId::from("unheard"), WaitReason::Unheard),
    ]);
    let pending = task.pending_inputs().into_iter().cloned().collect::<Vec<_>>();
    let activity = task.activity();
    let execution = task.execution().cloned();
    let delivery = task.delivery().cloned();
    apply(&mut task, Event::RecoveryEnded { card: "unheard".into() });
    assert_eq!(held(&task), [InteractionId::from("question")]);
    assert_eq!(task.pending_inputs().into_iter().cloned().collect::<Vec<_>>(), pending);
    assert_eq!(task.activity(), activity);
    assert_eq!(task.execution(), execution.as_ref());
    assert_eq!(task.delivery(), delivery.as_ref());
}
