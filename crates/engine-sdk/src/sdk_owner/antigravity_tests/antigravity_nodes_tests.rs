// implements: fake-hosts/real-hosts/no-case-of-the-removed-tests-is-lost
use super::*;

// spec: antigravity-nodes/nodes/turn-through-host-and-agy [unit]
#[test]
fn a_node_on_the_default_google_account_runs_its_turn_through_the_host() {
    let slice = Slice::new(&default_account(), Access::Google);
    let mut driver = slice.launch(&default_account());
    slice.settle(&mut driver);
    let state = slice.domain.state().unwrap();
    assert_eq!(state.tasks[&TaskId::from(TASK)].provider, Provider::Antigravity);
    assert_eq!(driver.worker.binding().driver(), "antigravity-acp");
    let started = &slice.model.starts()[0];
    assert_eq!(started["account"], default_account().as_str());
    assert_eq!(started["access"], "google");
    assert!(started["gemini_home"].is_null(), "the default account is agy's own");
    let opened = &slice.model.sessions()[0];
    assert!(opened["instructions"].as_str().is_some_and(|text| text.contains(NODE_GUIDE.trim())), "the node's instructions open the session: {opened}");
    assert_eq!(opened["mcp_servers"][0]["name"], "alondra", "the node reaches Alondra through its MCP server");
    assert_eq!(opened["thinking_level"], "high", "the task's effort is the session's thinking level");
    let prompts = slice.model.prompts();
    assert_eq!(prompts.iter().filter(|prompt| *prompt == INPUT).count(), 1, "the input is offered once: {prompts:?}");
    let answers = slice.answers_in_context();
    assert!(answers.iter().any(|said| said.contains(ANSWER)), "what the host answered is the node's answer in the task's context: {answers:?}");
    driver.stop().unwrap();
}

/// An API key reaches the host only as the path of its account's key file: nothing the daemon
/// sends holds it, and no file but that one under Alondra's home.
// spec: antigravity-nodes/nodes/key-reaches-only-its-agy [unit]
#[test]
fn an_api_key_accounts_key_reaches_the_host_only_through_its_key_file() {
    let slice = Slice::new(&studio(), Access::ApiKey);
    let mut driver = slice.launch(&studio());
    slice.settle(&mut driver);
    driver.stop().unwrap();
    let folder = slice.account_folder(&studio());
    let started = &slice.model.starts()[0];
    assert_eq!(started["account"], "studio");
    assert_eq!(started["access"], "api_key");
    assert_eq!(started["gemini_home"], folder.display().to_string());
    assert_eq!(started["gemini_key_sha256"], key_digest(KEY), "the host read the key of the account's file");
    let sent: Vec<Vec<u8>> = slice.model.received();
    assert!(!sent.is_empty());
    assert!(sent.iter().all(|bytes| !bytes.windows(KEY.len()).any(|window| window == KEY.as_bytes())), "nothing the daemon sent the host holds the key");
    assert_eq!(Slice::files_holding(&slice.home, &slice.key_file(&studio()), KEY), Vec::<PathBuf>::new(), "the key is in no journal, lock, log or state of Alondra's");
}

// spec: antigravity-nodes/nodes/interrupt-cancels-the-prompt [unit]
#[test]
fn interrupting_a_node_cancels_its_prompt_and_ends_its_turn() {
    let (slice, mut driver) = working(&default_account(), Access::Google);
    slice.run(&user(), "interrupt", Command::InterruptTurn { agent_id: driver.agent().clone() });
    driver.step(&|| false).unwrap();
    slice.settle(&mut driver);
    assert_eq!(slice.model.interrupts(), 1, "the host is asked once to interrupt the prompt it runs");
    assert_ne!(lifecycle(&*slice.domain).activity(), ActivityView::Working, "the cancelled prompt ended the turn");
    driver.stop().unwrap();
}

// spec: antigravity-nodes/nodes/force-stop-ends-host-and-agy [unit]
#[test]
fn stopping_a_node_ends_its_host() {
    let (slice, mut driver) = working(&default_account(), Access::Google);
    let host = host_process(&driver);
    let state_dir = slice.model.hosts_of(TASK)[0].bootstrap.state_dir.clone();
    driver.stop().unwrap();
    assert!(!slice.hosts.stops(&state_dir).is_empty(), "the host was told to stop");
    assert!(!slice.model.runs(host), "the host ended");
    assert_eq!(slice.hosts.live(), Vec::<PathBuf>::new(), "the node holds no host afterwards");
}

// spec: antigravity-nodes/nodes/restarted-daemon-adopts-the-host [unit]
#[test]
fn a_restarted_daemon_takes_over_the_running_host() {
    let (slice, driver) = working(&default_account(), Access::Google);
    let host = host_process(&driver);
    drop(driver);
    let restarted = slice.restart();
    let mut adopted = crate::sdk_owner::adopt(restarted.clone(), &slice.backend, TASK.into(), Some(&slice.plugin)).unwrap();
    assert_eq!(adopted.worker.host_group(), Some(i32::try_from(host).unwrap()), "the new daemon drives the same host");
    Slice::run_on(&restarted, &user(), "interrupt-adopted", Command::InterruptTurn { agent_id: adopted.agent().clone() });
    adopted.step(&|| false).unwrap();
    slice.settle(&mut adopted);
    assert_eq!(slice.model.interrupts(), 1, "the host the new daemon drives runs the prompt");
    assert_eq!(slice.model.hosts_of(TASK).len(), 1, "no second host started");
    assert_eq!(slice.model.prompts(), [INPUT], "the turn's input was offered once: no input was sent again");
    adopted.stop().unwrap();
}

// spec: antigravity-nodes/nodes/dead-agy-resumes-the-session [unit]
#[test]
fn a_node_whose_agy_died_mid_turn_goes_on_with_a_new_host() {
    let (slice, mut driver) = working(&default_account(), Access::Google);
    let host = host_process(&driver);
    slice.model.kill_native(host);
    assert!(slice.model.runs(host), "the host outlives its agy and reports how it ended");
    let ended = until_host_ended(&mut driver);
    assert!(ended.contains("native process exited"), "the daemon reads the host's report of agy's exit: {ended}");
    slice.model.set_turns(Turns::Answered);
    let mut resumed = driver.replace_ended_host(&slice.backend, Some(&slice.plugin)).unwrap();
    slice.drive_until(&mut resumed, |slice, _| turns_started(slice) >= 2);
    let hosts = slice.model.hosts_of(TASK);
    assert_eq!(hosts.len(), 2);
    assert_eq!(hosts[1].session, hosts[0].session, "the new host is started for the same node");
    assert_eq!(hosts[1].bootstrap.state_dir, hosts[0].bootstrap.state_dir, "in the same state folder");
    let sessions = slice.model.sessions();
    assert_eq!((sessions[1]["session"].as_str(), sessions[1]["resumed"].as_bool()), (Some(ACP_SESSION), Some(true)), "the session the first host opened is kept there: {sessions:?}");
    resumed.stop().unwrap();
}

/// The key goes while a node of the account works: the host that replaces the one that ended is
/// handed the turn's input and refuses it as signed out, as the real host does for an account
/// without its key file.
// spec: antigravity-nodes/nodes/removed-key-starts-no-later-agy [unit]
#[test]
fn after_a_key_is_removed_no_later_host_of_the_account_runs_a_turn() {
    let (slice, mut driver) = working(&studio(), Access::ApiKey);
    let file = slice.key_file(&studio());
    let account = AccountKey::new(Provider::Antigravity, studio());
    slice.domain.ports().accounts().set_antigravity_key(&slice.home, &account, None).unwrap();
    slice.run(&user(), "remove-the-key", Command::RecordAccountCredential { account: account.clone(), set: false });
    slice.model.kill_native(host_process(&driver));
    until_host_ended(&mut driver);
    let mut replaced = driver.replace_ended_host(&slice.backend, Some(&slice.plugin)).unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while slice.model.hosts_of(TASK).get(1).is_none_or(|host| host.alive()) {
        let stepped = if replaced.pending_permits() > 0 { replaced.step(&|| false) } else { replaced.step(&|| true) };
        if stepped.is_err() { break; }
        assert!(std::time::Instant::now() < deadline, "the new host neither refused nor ended: lifecycle {:?}", slice.journal());
    }
    let _ = replaced.stop();
    assert!(slice.journal().iter().any(|kind| kind == "handoff_resent"), "the new host was handed the turn's input: {:?}", slice.journal());
    assert_eq!(slice.model.failures().get(1).cloned().flatten().as_deref(), Some("authentication_required"), "the new host refused it as signed out");
    assert_eq!(slice.model.starts().len(), 1, "no agy started without the key");
    assert_eq!(slice.model.prompts(), [INPUT], "no host ran the turn again");
    assert!(!file.exists());
}

// spec: antigravity-nodes/nodes/blocked-tools-hold-the-task-and-the-account [unit]
// spec: antigravity-nodes/nodes/trying-again-gives-the-account-back [unit]
#[test]
fn an_agy_without_alondras_tools_stops_its_task_until_another_agy_starts_them() {
    // assumption: agy accepts in `session/new` an MCP server its organization does not allow, never starts it and reports no error.
    // assumption: agy starts the MCP servers of its session as the session opens, before its first turn ends.
    let slice = Slice::new(&default_account(), Access::Google);
    slice.tools_from.store(2, Ordering::SeqCst);
    let mut driver = slice.launch(&default_account());
    slice.drive_until(&mut driver, |slice, _| tools_card(&slice.domain).is_some());
    assert_eq!(account_state(&slice.domain, &default_account()), alondra_core::accounts::AccountState::PolicyRefused);
    assert_eq!(slice.model.prompts().len(), 1, "nothing is tried again by itself");
    crate::sdk_owner::fixtures::answer(&slice.domain, &tools_card(&slice.domain).unwrap(), alondra_domain_model::TRY_TOOLS_AGAIN);
    slice.drive_until(&mut driver, |_, driver| driver.host_to_replace());
    let mut again = driver.replace_ended_host(&slice.backend, Some(&slice.plugin)).unwrap();
    slice.drive_until(&mut again, |slice, _| turn_ended(&slice.domain, 2));
    assert_eq!(tools_card(&slice.domain), None);
    assert_eq!(account_state(&slice.domain, &default_account()), alondra_core::accounts::AccountState::SignedIn);
    let sessions = slice.model.sessions();
    assert_eq!((sessions[1]["session"].as_str(), sessions[1]["resumed"].as_bool()), (Some(ACP_SESSION), Some(true)), "the task goes on in the same session");
    assert_eq!(slice.model.starts().len(), 2);
    again.stop().unwrap();
}

// spec: antigravity-nodes/nodes/late-notice-lifts-the-hold [unit]
#[test]
fn tools_that_start_after_the_turn_ended_send_the_task_on_in_the_same_agy() {
    // assumption: agy accepts in `session/new` an MCP server its organization does not allow, never starts it and reports no error.
    let slice = Slice::new(&default_account(), Access::Google);
    slice.tools_from.store(usize::MAX, Ordering::SeqCst);
    let mut driver = slice.launch(&default_account());
    slice.drive_until(&mut driver, |slice, _| tools_card(&slice.domain).is_some());
    slice.tools_started(&slice.domain);
    assert_eq!(tools_card(&slice.domain), None, "the card is withdrawn");
    slice.drive_until(&mut driver, |slice, _| turn_ended(&slice.domain, 2));
    assert_eq!(tools_card(&slice.domain), None, "and does not come back");
    assert_eq!(slice.model.starts().len(), 1, "the agy that started them late goes on");
    driver.stop().unwrap();
}

// spec: antigravity-nodes/nodes/notice-survives-a-restart [unit]
#[test]
fn a_new_daemon_that_adopts_an_agy_with_its_tools_never_stops_the_task_for_them() {
    // assumption: agy starts the MCP servers of its session as the session opens, before its first turn ends.
    let slice = Slice::new(&default_account(), Access::Google);
    let mut driver = slice.launch(&default_account());
    slice.drive_until(&mut driver, |slice, _| turn_ended(&slice.domain, 1));
    drop(driver);
    let restarted = slice.restart();
    let mut adopted = crate::sdk_owner::adopt(restarted.clone(), &slice.backend, TASK.into(), Some(&slice.plugin)).unwrap();
    slice.tools_from.store(usize::MAX, Ordering::SeqCst);
    slice.drive_until(&mut adopted, |_, _| turn_ended(&restarted, 2));
    assert_eq!(tools_card(&restarted), None);
    assert_ne!(account_state(&restarted, &default_account()), alondra_core::accounts::AccountState::PolicyRefused);
    assert_eq!(slice.model.starts().len(), 1, "the new daemon drives the agy that had them");
    adopted.stop().unwrap();
}
