use super::*;

// spec: pr-records/round-of-a-pull-request/a-result-is-read-and-written-from-the-worktree-of-its-round [unit]
#[tokio::test]
async fn an_agent_is_told_the_worktree_of_the_pull_request_it_validates() {
    let mut fixture = Fixture::start().await;
    let git = Arc::new(SlowGit::default());
    let _released = Released(git.clone());
    fixture.approved(git.clone()).await;
    *git.second.lock().unwrap() = true;
    fixture.run_as(Actor::Agent { agent_id: "agent-a".into() }, Command::RegisterPr { task_id: TASK.into(), pr_id: "github.com/owner/app#6".into(), host: "github.com".into(), repository: "owner/app".into(),
        number: 6, head: HEAD.into(), base: "parser".into(), allowed_methods: vec![alondra_domain_model::MergeMethod::Squash], branch: Some("printer".into()), worktree: None });
    let mut ready = fixture.ready();
    ready["command"]["pull_request"] = json!("owner/app#6");

    let (status, opened) = fixture.post(&fixture.agent, &ready).await;
    assert_eq!(status, StatusCode::OK, "{opened}");
    let judged = fixture.record("billing.partial/part", "adequate");
    let (status, recorded) = fixture.post(&fixture.agent, &judged).await;

    assert_eq!(status, StatusCode::OK, "{recorded}");
    assert!(opened["notice"].as_str().is_some_and(|notice| notice.contains("in /second")), "{opened}");
    assert_eq!(recorded["worktree"], "/second", "{recorded}");
    fixture.finish().await;
}
