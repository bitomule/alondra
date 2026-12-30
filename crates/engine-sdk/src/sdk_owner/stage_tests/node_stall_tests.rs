use super::*;

// spec: node-stall/interrupt/sdk-agent
#[cfg(feature = "whole-engine")]
#[tokio::test]
async fn the_validator_of_a_staged_task_is_interrupted_through_alondra() {
    let slice = Slice::new();
    let task: TaskId = TASK.into();
    let (driver, _) = approved_author(&slice);
    assert!(request_stage(&slice.domain), "the approval owes the implementer");
    let mut changes = Changes::of(&slice.domain);
    slice.domain.add_sdk_owner(Owner::spawn(driver));
    changes.until("the author's rest", || rests(&slice.domain)).await;
    handed_over_nth(&slice, 1).await;
    let items = vec![ValidationItem { subject: "billing.partial/part".into(), kind: ValidationKind::Adequate, inputs: "sha256:part".into() }];
    slice.hosts.model().set_turns(alondra_claude_host_model::Turns::Played);
    slice.run(&assigned(&slice), "ready", Command::ReadyForValidation { pull_request: None, task_id: task.clone(), head: HEAD.into(), items, scope: vec![], unpassed: vec![], own_decisions: None, language: None });
    assert!(request_stage(&slice.domain), "a validator takes over");
    handed_over_nth(&slice, 2).await;
    assert_eq!(slice.domain.state().unwrap().tasks[&task].stages.role(), Some(ExecutionRole::Validator));
    let Actor::Agent { agent_id: validator } = assigned(&slice) else { unreachable!() };
    let mut changes = Changes::of(&slice.domain);
    changes.until("the validator's turn", || Slice::lifecycle(&*slice.domain).turn().is_some()).await;
    let turn = Slice::lifecycle(&*slice.domain).turn().cloned();
    let before = subtypes(&slice.controls()).iter().filter(|subtype| **subtype == "interrupt").count();

    let body = serde_json::from_value(serde_json::json!({"node": validator.0})).unwrap();
    assert_eq!(alondra_daemon_engine::domain_orchestrator_tools::interrupt(&*slice.domain, body).unwrap(), serde_json::json!({"interrupted": validator.0}));
    changes.until("the end of the validator's turn", || Slice::lifecycle(&*slice.domain).turn().cloned() != turn).await;
    assert_eq!(subtypes(&slice.controls()).iter().filter(|subtype| **subtype == "interrupt").count(), before + 1, "the validator's host is told to interrupt its turn");
    assert_eq!(slice.domain.state().unwrap().tasks[&task].agent_id.as_ref(), Some(&validator), "the validator keeps the task");
    slice.domain.stop_sdk_owners();
}
