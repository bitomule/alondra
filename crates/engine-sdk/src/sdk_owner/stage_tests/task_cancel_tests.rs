use super::*;

// spec: task-cancel/cancel/started-change-aborted [unit]
#[tokio::test]
async fn a_cancel_aborts_a_change_of_role_in_any_phase_before_the_new_agent_is_admitted() {
    for reached in [Phase::Requested, Phase::Draining, Phase::SourceFenced, Phase::ContextReady] {
        let slice = Slice::new();
        let task: TaskId = TASK.into();
        let (driver, author) = approved_author(&slice);
        assert!(request_stage(&slice.domain));
        match reached {
            Phase::Requested => drop(driver),
            Phase::Draining => {
                drop(driver);
                gate(&slice.domain, 0);
                assert_eq!(look(&slice.domain).await.unwrap(), Phase::Draining, "the author has not ended its turn");
            }
            _ => {
                let mut changes = Changes::of(&slice.domain);
                slice.domain.add_sdk_owner(Owner::spawn(driver));
                changes.until("the author's rest", || rests(&slice.domain)).await;
                died_after(&slice, reached).await;
            }
        }
        assert_eq!(stage_steps(&slice).last().map(String::as_str), Some(reached.key()));
        cancel(&slice, &format!("cancel-{}", reached.key()));
        gate(&slice.domain, 6);
        assert_eq!(look(&slice.domain).await.unwrap(), Phase::Aborted, "at {reached:?}");
        assert_eq!(stage_steps(&slice).last().map(String::as_str), Some("aborted"));
        assert_eq!(admissions(&slice.domain), 1, "no agent is admitted after the cancel at {reached:?}");
        let state = slice.domain.state().unwrap();
        let held = &state.tasks[&task];
        assert_eq!((held.agent_id.as_ref(), held.wrap_up.close_cancelled), (Some(&author), true), "the author's node is the one Alondra closes");
        assert!(matches!(reached, Phase::Requested | Phase::Draining) || ended_since_admitted(&slice.domain), "the author's host already ended");
        assert_eq!(held.stages.handover, None);
        assert!(!request_stage(&slice.domain), "no change of role starts again");
        slice.domain.stop_sdk_owners();
    }
}

// spec: task-cancel/cancel/admitted-agent-stopped [unit]
#[tokio::test]
async fn a_cancel_after_the_new_agent_was_admitted_closes_the_new_agent() {
    let slice = Slice::new();
    let task: TaskId = TASK.into();
    let author = handing_over(&slice).await;
    gate(&slice.domain, 0);
    stopped_at(&slice, &slice.domain, Phase::ContextReady).await;
    gate(&slice.domain, 6);
    let home = slice.domain.home().to_path_buf();
    crate::admission::pass(&*slice.domain, &home).await.unwrap();
    assert_eq!(look(&slice.domain).await.unwrap(), Phase::TargetAdmitted);
    let admitted = slice.domain.state().unwrap().tasks[&task].agent_id.clone().expect("the new agent");
    assert_ne!(admitted, author);
    let outcome = cancel(&slice, "cancel-admitted");
    let state = slice.domain.state().unwrap();
    assert_eq!(state.tasks[&task].ending, Some(alondra_domain_model::TaskEnding::Cancelling));
    assert_eq!((state.tasks[&task].agent_id.as_ref(), state.tasks[&task].wrap_up.close_cancelled), (Some(&admitted), true), "Alondra closes the new agent");
    assert!(outcome.effects.iter().any(|effect| matches!(effect, alondra_domain_model::DomainEffect::NotifyAgent { agent_id, .. } if *agent_id == admitted)), "{:?}", outcome.effects);
    assert_eq!(admissions(&slice.domain), 2);
    slice.domain.stop_sdk_owners();
}

// spec: task-cancel/cancel/restart-keeps-cancel [unit]
#[tokio::test]
async fn a_cancel_before_a_restart_still_aborts_the_change_of_role_once_alondra_resumes_it() {
    let slice = Slice::new();
    handing_over(&slice).await;
    died_after(&slice, Phase::ContextReady).await;
    cancel(&slice, "cancel-before-restart");
    slice.domain.stop_sdk_owners();
    slice.domain.selection_changes().die();
    let domain = slice.restart();
    ready(&slice, &domain);
    assert_eq!(look(&domain).await.unwrap(), Phase::Aborted);
    assert_eq!(stage_steps(&slice).last().map(String::as_str), Some("aborted"));
    assert_eq!(admissions(&domain), 1, "no agent is admitted after the restart");
    domain.stop_sdk_owners();
}
