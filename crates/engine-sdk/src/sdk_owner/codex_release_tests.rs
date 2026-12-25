//! The release of resting hosts (`release_tests`) for Codex nodes.
use super::*;
use crate::program_sessions::{close_resting_nodes, node_turns_under_way};
use crate::sdk_owner::step_fixtures::release::{close_resting_hosts, enable, tell, until_released};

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

/// Gives the slice the Codex the user installed, at 0.163.0, and returns what the update leaves: the
/// version it answers from then on and the folder of the new executable.
fn installed_codex(slice: &mut Slice) -> impl FnOnce() -> PathBuf + use<> {
    let (old, new) = (slice._home.join("codex-0.163.0"), slice._home.join("codex-0.180.0"));
    let install = |folder: &Path, version: &str| {
        use std::os::unix::fs::PermissionsExt;
        std::fs::create_dir_all(folder).unwrap();
        let codex = folder.join("codex");
        std::fs::write(&codex, format!("codex {version} of {}", folder.display())).unwrap();
        std::fs::set_permissions(&codex, std::fs::Permissions::from_mode(0o755)).unwrap();
        codex
    };
    install(&old, "0.163.0");
    let version = std::sync::Arc::new(std::sync::Mutex::new("0.163.0"));
    let answered = version.clone();
    slice.hosts.hosts.set_probe(move |_| Ok(alondra_engine_ports::agent_host::ProbeOutput {
        success: true, stdout: format!("codex-cli {}\n", answered.lock().unwrap()).into_bytes(), stderr: Vec::new(),
    }));
    let mut backend: SdkBackend = serde_json::from_slice(&std::fs::read(slice._home.join("codex-backend.json")).unwrap()).unwrap();
    backend.installed_native = true;
    backend.native_environment.insert("PATH".into(), format!("{}:{}:/usr/bin:/bin", new.display(), old.display()));
    slice.backend = backend;
    move || {
        *version.lock().unwrap() = "0.180.0";
        install(&new, "0.180.0")
    }
}

fn started_executables(slice: &Slice) -> Vec<String> {
    let hosts = &slice.hosts.hosts;
    hosts.live().iter().filter_map(|folder| hosts.served(folder))
        .map(|served| serde_json::from_slice::<serde_json::Value>(served.bootstrap()).unwrap()["native"]["executable"].as_str().unwrap().to_owned())
        .collect()
}

// spec: program-updates/installing/resting-session-does-not-wait [unit]
// spec: program-updates/codex-versions/goes-on-after-the-update [unit]
#[tokio::test(flavor = "multi_thread")]
async fn a_resting_codex_node_is_closed_for_the_update_and_goes_on_in_the_new_codex() {
    let mut slice = Slice::new();
    let trace = configured(&slice, "complete");
    let update = installed_codex(&mut slice);
    enable(&slice);
    let mut driver = launch(&slice);
    slice.settle(&mut driver);
    let host = slice.hosts.watch(driver.worker.host_group().unwrap());
    slice.domain.add_sdk_owner(Owner::spawn(driver));
    assert_eq!(turns_of_codex(&slice), 0);

    assert!(!close_resting_nodes(&*slice.domain, Provider::Claude), "another program's sessions stay");
    assert!(close_resting_nodes(&*slice.domain, Provider::Codex), "brew waits for the session to close");
    until_released(&slice.domain, &[TASK]).await;
    assert!(!host.runs(), "neither its host nor its app-server is left");
    assert!(!close_resting_nodes(&*slice.domain, Provider::Codex), "nothing is left for brew to wait for");

    let new = update();
    tell(&slice, TASK, "Now the changelog.").await;
    let mut changed = slice.domain.subscribe();
    changed.wait_for(|_| !resumed_threads(&trace).is_empty() && lifecycle(&*slice.domain).pending_inputs().is_empty()).await.unwrap();
    assert_eq!(started_executables(&slice), [new.display().to_string()]);
    slice.domain.stop_sdk_owners();
    let resumed = resumed_threads(&trace);
    assert_eq!(resumed.len(), 1);
    assert_eq!(resumed[0]["params"]["threadId"], "00000000-0000-4000-8000-000000000001");
}

// spec: program-updates/installing/what-counts-as-a-turn [unit]
#[test]
fn a_codex_node_that_answers_counts_as_a_turn_under_way() {
    let slice = Slice::new();
    configured(&slice, "hold");
    let mut driver = launch(&slice);
    while lifecycle(&*slice.domain).activity() != ActivityView::Working {
        driver.observe_written().unwrap();
    }
    assert_eq!(turns_of_codex(&slice), 1);
    assert_eq!(node_turns_under_way(&*slice.domain, Provider::Claude, &|_| false), 0);
    driver.stop().unwrap();
}

// spec: program-updates/installing/what-counts-as-a-turn [unit]
#[test]
fn a_codex_node_waiting_for_a_permission_counts_until_its_turn_ends() {
    let slice = Slice::new();
    configured(&slice, "permission");
    let mut driver = launch(&slice);
    slice.until(&mut driver, |slice| !Slice::open_decision_cards(&slice.domain).is_empty() && lifecycle(&*slice.domain).activity() == ActivityView::Working);
    assert_eq!(turns_of_codex(&slice), 1);
    let card = Slice::open_decision_cards(&slice.domain).remove(0);
    slice.answer(&card, Hold::ALLOW, None).unwrap();
    slice.rest(&mut driver);
    assert_eq!(turns_of_codex(&slice), 0);
    driver.stop().unwrap();
}

// spec: program-updates/installing/what-counts-as-a-turn [unit]
#[test]
fn a_command_a_codex_node_left_running_counts_until_it_ends() {
    let slice = Slice::new();
    configured(&slice, "complete");
    let release = slice._home.join("command-release");
    let path = std::ffi::CString::new(release.as_os_str().as_encoded_bytes()).unwrap();
    // SAFETY: the path is a new name inside the test's own folder.
    assert_eq!(unsafe { libc::mkfifo(path.as_ptr(), 0o600) }, 0);
    let fixture = serde_json::json!({"turnMode": "blocked_command", "ownedCommand": {"release": release, "pidFile": slice._home.join("command-pid.json")}});
    std::fs::write(slice._home.join("codex-native.account.json"), serde_json::to_vec(&fixture).unwrap()).unwrap();
    let mut driver = launch(&slice);
    while lifecycle(&*slice.domain).activity() != ActivityView::OwnWork {
        advance(&mut driver);
    }
    assert_eq!(turns_of_codex(&slice), 1);
    slice.hosts.release_codex_commands(&release);
    while !lifecycle(&*slice.domain).running_work().is_empty() {
        advance(&mut driver);
    }
    slice.rest(&mut driver);
    assert_eq!(turns_of_codex(&slice), 0);
    driver.stop().unwrap();
}

fn turns_of_codex(slice: &Slice) -> usize {
    node_turns_under_way(&*slice.domain, Provider::Codex, &|_| false)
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
