use super::*;

// spec: node-calls/spec-tools/the-spec-tools-work-in-another-worktree-of-the-task [unit]
// spec: node-calls/spec-tools/the-spec-tools-refuse-a-folder-that-is-not-of-the-task [unit]
#[tokio::test]
async fn spec_validate_reads_only_the_worktrees_of_the_task() {
    let (fixture, root) = working(json!({})).await;
    let (site, stranger) = (fixture.home.join("site"), fixture.home.join("other"));
    std::fs::create_dir_all(site.join(".git")).unwrap();
    std::fs::create_dir_all(&stranger).unwrap();
    let (site, stranger) = (site.to_str().unwrap(), stranger.to_str().unwrap());
    execute(&fixture, Actor::System, Command::RecordTaskWorktree { task_id: TASK.into(), path: site.into(),
        origin: alondra_domain_model::WorktreeOrigin::Task, branch: None });

    let (_, own) = spec_worktree(&fixture, None).await;
    assert!(own.to_string().contains(root.to_str().unwrap()), "{own}");
    let (status, other) = spec_worktree(&fixture, Some(site)).await;
    assert!(status == StatusCode::OK && other.to_string().contains(site), "{other}");

    let (status, refused) = spec_worktree(&fixture, Some(stranger)).await;
    assert!(status != StatusCode::OK && refused.to_string().contains("unknown_worktree"), "{refused}");
}
