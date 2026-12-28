use super::*;

// spec: github-reads/delivery-reads/commits-read-alongside [unit]
#[tokio::test]
async fn http_the_commits_of_a_delivery_are_read_while_github_is_asked_whether_it_merges() {
    let mut fixture = Fixture::start().await;
    let git = Arc::new(SlowGit::default());
    fixture.registered_pr().await;
    fixture.domain.ports().provide::<dyn SpecWorktrees>(git.clone());
    fixture.pr_view.answer(Some(json!({"state":"OPEN", "headRefOid":REGISTERED, "baseRefName":"main", "baseRefOid":BASE,
        "mergeable":"MERGEABLE", "mergeStateStatus":"CLEAN"})));
    let github = Arc::new(ConflictsOnceCommitsAreRead(git, Mutex::default()));
    fixture.work.use_pr_merger(github.clone());

    let (status, refused) = fixture.present_as_mcp(json!({"kind":"pull_request", "pr_id":"pr-1"})).await;

    assert_eq!(*github.1.lock().unwrap(), Some(true), "git was reading the commit before GitHub said whether it merges");
    assert_eq!((status, refused["code"].as_str()), (StatusCode::CONFLICT, Some("pr_conflicts")), "{refused}");
    assert!(fixture.domain.state().unwrap().tasks[&"pr-task".into()].validation.readings.is_empty(), "nothing of the commit is recorded");
    fixture.finish().await;
}
