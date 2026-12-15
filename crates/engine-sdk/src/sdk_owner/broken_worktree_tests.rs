//! What a launch does when the task's folder is there and is no longer a worktree, and when the one
//! Alondra released cannot come back yet.
use super::*;
use alondra_domain_model::{WorktreeEnd, WorktreeOrigin};
use alondra_engine_doubles::worktrees::testing;

// spec: task-close.broken-worktree/open-record-starts-anew
#[tokio::test(flavor = "multi_thread")]
async fn a_broken_folder_is_made_whole_and_the_task_goes_on_in_a_new_session_without_a_card() {
    let mut slice = Slice::new();
    let directory = task_worktree(&slice);
    let session = resting_in(&mut slice, &directory).await;
    testing::only_holds(&directory, ".bazel-links/bazel-bin");
    assert!(told(&slice).await.is_none(), "no card stops the task");
    slice.domain.stop_sdk_owners();
    assert!(directory.join(".git").is_file());
    assert!(directory.join(".bazel-links/bazel-bin").is_file());
    started_a_new_session(&slice, &session);
    assert_eq!(fresh_session(&slice), Some(FreshSessionCause::WorktreeRecreatedFromBranch));
}

// spec: task-close.broken-worktree/released-folder-full-disk-waits
#[tokio::test(flavor = "multi_thread")]
async fn a_released_folder_that_cannot_come_back_for_want_of_disk_waits_for_room_without_a_card() {
    let mut slice = Slice::new();
    let directory = task_worktree(&slice);
    let task = TaskId::from(TASK);
    let path = directory.to_str().unwrap().to_owned();
    slice.domain.execute_system_command(Command::RecordTaskWorktree { task_id: task.clone(), path: path.clone(), origin: WorktreeOrigin::Task, branch: None }).unwrap();
    resting_in(&mut slice, &directory).await;
    assert_eq!(slice.domain.engine().release_idle_worktrees(&task).await.unwrap().0, 1);
    assert_eq!(slice.domain.state().unwrap().tasks[&task].worktrees[&path].end, Some(WorktreeEnd::ReleasedWhileIdle));
    testing::recreating_fails(&directory, Some("fatal: No space left on device"));
    tell(&slice, TASK, TOLD).await;
    let mut changed = slice.domain.subscribe();
    while !slice.domain.sdk_owners().waiting_for_space.lock().unwrap().contains(&task) {
        assert!(open_card(&slice.domain, HOST_LOST_PREFIX).is_none(), "a full disk is no card");
        let _ = tokio::time::timeout(std::time::Duration::from_millis(20), changed.changed()).await;
    }
    assert!(open_card(&slice.domain, HOST_LOST_PREFIX).is_none(), "a full disk is no card");
    testing::recreating_fails(&directory, None);
    retake_waiting_for_space(&*slice.domain);
    assert!(settled(&slice).await.is_none());
    slice.domain.stop_sdk_owners();
    assert!(directory.join(".git").is_file(), "the folder is made once there is room");
}

// spec: task-close.broken-worktree/released-folder-made-again-by-a-program
#[tokio::test(flavor = "multi_thread")]
async fn the_takeover_of_a_task_that_lost_its_host_makes_whole_its_released_folder_that_a_build_made_again() {
    let mut slice = Slice::new();
    let directory = task_worktree(&slice);
    let task = TaskId::from(TASK);
    let path = directory.to_str().unwrap().to_owned();
    slice.domain.execute_system_command(Command::RecordTaskWorktree { task_id: task.clone(), path: path.clone(), origin: WorktreeOrigin::Task, branch: None }).unwrap();
    let session = resting_in(&mut slice, &directory).await;
    assert_eq!(slice.domain.engine().release_idle_worktrees(&task).await.unwrap().0, 1);
    testing::only_holds(&directory, ".bazel-links/bazel-bin");
    slice.domain.stop_sdk_owners();
    slice.domain = slice.restart();
    enable(&slice);
    let driver = adopt(slice.domain.clone(), &slice.backend, TASK.into(), Some(&slice.plugin)).unwrap_or_else(|Failed { why, .. }| panic!("the execution was not taken over: {why}"));
    assert!(directory.join(".git").is_file(), "the folder is a worktree before the host resumes");
    assert!(directory.join(".bazel-links/bazel-bin").is_file());
    assert_eq!(slice.domain.state().unwrap().tasks[&task].worktrees[&path].end, None);
    slice.domain.add_sdk_owner(Owner::spawn(driver));
    assert!(told(&slice).await.is_none(), "no card stops the task");
    slice.domain.stop_sdk_owners();
    let starts = slice.starts();
    assert_eq!(starts.last().unwrap()["resume"].as_str(), Some(session.as_str()), "{starts:?}");
}
