//! The release of resting hosts (`release_tests`) for Codex nodes.
use super::*;
use crate::sdk_owner::step_fixtures::release::{close_resting_hosts, enable, tell};

#[tokio::test]
async fn a_closed_node_moves_to_another_provider_like_a_resting_one() {
    use crate::domain_store::provider_transition::Phase;
    let slice = Slice::new();
    let task: TaskId = TASK.into();
    configured(&slice, "complete");
    claude_ready(&slice);
    on_branch(&slice.worktree, "release-notes");
    enable(&slice);
    let mut driver = launch(&slice);
    slice.settle(&mut driver);
    slice.domain.add_sdk_owner(Owner::spawn(driver));
    close_resting_hosts(&slice.domain, &[TASK]).await;
    request_move(&slice);
    let (pulse, mut changed) = tokio::sync::watch::channel(0_u64);
    slice.domain.before_owner_publish(move || pulse.send_modify(|count| *count += 1));
    let phase = crate::provider_transition::advance(&(slice.domain.clone() as std::sync::Arc<dyn alondra_engine_ports::Runtime>), &task).await.unwrap();
    assert!(matches!(phase, Phase::TargetAdmitted | Phase::Done), "{phase:?}");
    until_moved(&slice, &mut changed).await;
    let state = slice.domain.state().unwrap();
    assert!(state.tasks[&task].pending_selection.is_none(), "it moved at once, as a resting node does");
    assert_eq!(state.lifecycle_journal[&task].iter().filter(|record| matches!(record, LifecycleRecord::Admitted { .. })).count(), 1, "no node starts until something resumes it");
    slice.domain.stop_sdk_owners();
}

// Codex: its thread resumes through `thread/resume`, as Claude's session through `--resume`.
#[tokio::test(flavor = "multi_thread")]
async fn a_closed_codex_node_resumes_the_same_thread() {
    let slice = Slice::new();
    let trace = configured(&slice, "complete");
    enable(&slice);
    let mut driver = launch(&slice);
    slice.settle(&mut driver);
    let host = slice.hosts.watch(driver.worker.host_group().unwrap());
    assert!(transcript(&trace).iter().any(|message| message["method"] == "thread/start"), "the node opened its thread");
    slice.domain.add_sdk_owner(Owner::spawn(driver));
    close_resting_hosts(&slice.domain, &[TASK]).await;
    assert!(!host.runs(), "neither its host nor its app-server is left");

    tell(&slice, TASK, "Now the changelog.").await;
    let mut changed = slice.domain.subscribe();
    let resumed = changed.wait_for(|_| !resumed_threads(&trace).is_empty() && lifecycle(&*slice.domain).pending_inputs().is_empty());
    resumed.await.unwrap();
    slice.domain.stop_sdk_owners();
    assert_eq!(resumed_threads(&trace).len(), 1);
    assert!(open_card(&slice.domain, SESSION_ENDED_PREFIX).is_none(), "no card asks the user");
}

// Codex reports its own work as a child agent or as a command with a process: neither closes.
#[test]
fn a_codex_node_with_a_child_agent_keeps_its_host() {
    let slice = Slice::new();
    configured(&slice, "child");
    let mut driver = launch(&slice);
    while lifecycle(&*slice.domain).activity() != ActivityView::OwnWork {
        advance(&mut driver);
    }
    assert!(!slice.domain.read().state().host_releasable(&TASK.into()));
    while !driver.settle_release().unwrap() {}
    assert!(!driver.releases);
    driver.stop().unwrap();
}

#[test]
fn a_codex_node_with_a_command_running_after_its_turn_keeps_its_host() {
    keeps_its_host_while_its_command_runs("blocked_command");
}

// A native exec_command returned a session id and the turn ended while the process lived, as
// write_stdin confirmed: that session is the node's own work, so its host stays.
#[test]
fn a_codex_node_whose_exec_session_runs_on_after_its_turn_keeps_its_host() {
    keeps_its_host_while_its_command_runs("session_command");
}

fn keeps_its_host_while_its_command_runs(mode: &str) {
    let slice = Slice::new();
    configured(&slice, "complete");
    let release = slice._home.join("command-release");
    let path = std::ffi::CString::new(release.as_os_str().as_encoded_bytes()).unwrap();
    // SAFETY: the path is a new name inside the test's own folder.
    assert_eq!(unsafe { libc::mkfifo(path.as_ptr(), 0o600) }, 0);
    let fixture = serde_json::json!({"turnMode": mode, "ownedCommand": {"release": release, "pidFile": slice._home.join("command-pid.json")}});
    std::fs::write(slice._home.join("codex-native.account.json"), serde_json::to_vec(&fixture).unwrap()).unwrap();
    let mut driver = launch(&slice);
    while lifecycle(&*slice.domain).activity() != ActivityView::OwnWork {
        advance(&mut driver);
    }
    assert!(!slice.domain.read().state().host_releasable(&TASK.into()));
    while !driver.settle_release().unwrap() {}
    assert!(!driver.releases);
    slice.hosts.release_codex_commands(&release);
    driver.stop().unwrap();
}
