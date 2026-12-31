use super::*;

// spec: task-ownership/continuation/no-change-of-role-while-continued
#[tokio::test]
async fn the_look_for_owed_changes_of_role_skips_a_continued_original() {
    let slice = Slice::new();
    let task: TaskId = TASK.into();
    let (driver, _) = approved_author(&slice);
    assert!(request_stage(&slice.domain), "the approval owes the implementer");
    let mut changes = Changes::of(&slice.domain);
    slice.domain.add_sdk_owner(Owner::spawn(driver));
    changes.until("the author's rest", || rests(&slice.domain)).await;
    handed_over_nth(&slice, 1).await;
    let items = vec![ValidationItem { subject: "billing.partial/part".into(), kind: ValidationKind::Adequate, inputs: "sha256:part".into() }];
    slice.run(&assigned(&slice), "ready", Command::ReadyForValidation { pull_request: None, task_id: task.clone(), head: HEAD.into(), items, scope: vec![], unpassed: vec![], own_decisions: None, language: None });
    slice.run(&orchestrator(), "continue", Command::CreateTask { priority: Default::default(), plan_items: None, continues: Some(task.clone()),
        task_id: "t-b".into(), request_id: "sdk-slice-request".into(), title: "Carry on the release notes".into(), agent_id: None, review_prs: false,
        dependencies: BTreeSet::new(), stack: None, launch: Some(LaunchPlan::new("node", slice.worktree.to_str().unwrap())) });
    let steps = stage_steps(&slice);

    crate::provider_transition::pass(&runtime(&slice.domain)).await;
    assert!(!request_stage(&slice.domain), "the original's validator is not started while t-b continues it");
    untouched_while_continued(&slice, &steps);

    slice.domain.stop_sdk_owners();
    slice.run(&system(), "release", Command::ReleaseTask { task_id: task.clone(), reason: "Its node is gone".into(), relaunch: Relaunch::ByItself, cwd: None });
    assert!(Slice::lifecycle(&*slice.domain).execution().is_none());
    crate::provider_transition::pass(&runtime(&slice.domain)).await;
    assert!(!request_stage(&slice.domain), "an original without an execution is not refused either: it is skipped");
    untouched_while_continued(&slice, &steps);
}
