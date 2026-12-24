//! What a launch does when the task's folder is there and is no longer a worktree, and when the one
//! Alondra released cannot come back yet.
use super::*;
use alondra_domain_model::{WorktreeEnd, WorktreeOrigin};
use alondra_engine_doubles::worktrees::testing;

// spec: task-close/broken-worktree/open-record-starts-anew [unit]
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

// spec: task-close/broken-worktree/released-folder-full-disk-waits [unit]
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

// spec: task-close/broken-worktree/released-folder-made-again-by-a-program [unit]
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

// 16 December: a task delivered a pull request saying work remained after its merge, rested with
// its host closed, and its worktree was released. The merge made Alondra ask it to do that work, but
// the released folder read as a deleted one: the closing task was given no host, the input waited for
// ever and the task was neither queued nor working. A released folder comes back with the input.
// spec: task-close/idle-worktree-release/released-folder-of-a-closing-task-comes-back [unit]
#[cfg(not(feature = "real-hosts"))]
#[tokio::test(flavor = "multi_thread")]
async fn an_input_for_a_closing_task_whose_folder_was_released_resumes_its_session() {
    let mut slice = Slice::new();
    let directory = task_worktree(&slice);
    let task = TaskId::from(TASK);
    let path = directory.to_str().unwrap().to_owned();
    slice.domain.execute_system_command(Command::RecordTaskWorktree { task_id: task.clone(), path: path.clone(), origin: WorktreeOrigin::Task, branch: None }).unwrap();
    slice.domain.set_task_worktree(&task, &path).unwrap();
    let session = resting_in(&mut slice, &directory).await;
    let agent = slice.domain.state().unwrap().tasks[&task].agent_id.clone().unwrap();
    assert_eq!(slice.domain.engine().release_idle_worktrees(&task).await.unwrap().0, 1);
    deliver_and_accept(&slice, &agent, vec![DeliveryTarget::Text { text: "The notes".into() }]);
    let state = slice.domain.state().unwrap();
    assert!(state.in_cleanup(&state.tasks[&task]), "the delivery settled and the node was asked to clean up");
    assert!(!directory.exists(), "its folder is released");
    assert!(!closing_without_folder(&*slice.domain, &state, &task), "a released folder is not a deleted one");
    crate::domain_messages::tell_sdk_node(&*slice.domain, &task, crate::node_push::ALONDRA, "You said work remains after the merge: do it now.", "tell-work", false).unwrap();
    until_last_prompt_ends_with(&slice.domain, &slice.hosts, "You said work remains after the merge: do it now.").await;
    let starts = slice.starts();
    slice.domain.stop_sdk_owners();
    assert_eq!(starts.last().unwrap()["resume"].as_str(), Some(session.as_str()), "the same session goes on: {starts:?}");
    assert!(directory.join(".git").is_file(), "its folder came back for the host");
}

// 17 December: the same task, after its merge, handed Alondra the beta script with run_command and
// rested. The script ended well, but the message that says so was an input like any other and the
// released folder of the closing task gave it no host: the task never heard its command had ended.
// spec: task-close/idle-worktree-release/released-folder-of-a-closing-task-comes-back [unit]
#[cfg(not(feature = "real-hosts"))]
#[tokio::test(flavor = "multi_thread")]
async fn the_end_of_a_command_of_a_closing_task_whose_folder_was_released_resumes_its_session() {
    use alondra_domain_model::command_runs::{CommandEnd, CommandToRun};
    let mut slice = Slice::new();
    let directory = task_worktree(&slice);
    let task = TaskId::from(TASK);
    let path = directory.to_str().unwrap().to_owned();
    slice.domain.execute_system_command(Command::RecordTaskWorktree { task_id: task.clone(), path: path.clone(), origin: WorktreeOrigin::Task, branch: None }).unwrap();
    slice.domain.set_task_worktree(&task, &path).unwrap();
    let session = resting_in(&mut slice, &directory).await;
    let agent = slice.domain.state().unwrap().tasks[&task].agent_id.clone().unwrap();
    assert_eq!(slice.domain.engine().release_idle_worktrees(&task).await.unwrap().0, 1);
    deliver_and_accept(&slice, &agent, vec![DeliveryTarget::Text { text: "The notes".into() }]);
    slice.run(&Actor::Agent { agent_id: agent.clone() }, "beta-run", Command::RunCommands { task_id: task.clone(), interaction_id: "t-run-1".into(),
        commands: vec![CommandToRun { arguments: vec!["make".into(), "beta".into()], time_limit_minutes: None }] });
    slice.run(&Actor::System, "beta-started", Command::RecordCommandStarted { task_id: task.clone(), run: "t-run-1".into(), index: 0, boot: "boot-1".into(), at_ms: 1_000 });
    let ended = slice.try_run(&Actor::System, "beta-ended", Command::RecordCommandEnded { task_id: task.clone(), run: "t-run-1".into(), index: 0,
        end: CommandEnd::Exited { code: 0, millis: 60_000, tail: "published".into(), output: String::new() } }).unwrap();
    let outcome = ended.effects.iter().find_map(|effect| match effect {
        alondra_domain_model::DomainEffect::NotifyAgent { agent_id, message, .. } if agent_id == &agent => Some(message.clone()),
        _ => None,
    }).expect("the node is told how its command ended");
    assert!(!closing_without_folder(&*slice.domain, &slice.domain.state().unwrap(), &task), "a released folder is not a deleted one");
    crate::domain_messages::tell_sdk_node(&*slice.domain, &task, crate::node_push::ALONDRA, &outcome, "tell-command-ended", false).unwrap();
    until_last_prompt_ends_with(&slice.domain, &slice.hosts, &outcome).await;
    let starts = slice.starts();
    slice.domain.stop_sdk_owners();
    assert_eq!(starts.last().unwrap()["resume"].as_str(), Some(session.as_str()), "the same session hears it: {starts:?}");
}
