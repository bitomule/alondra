use super::*;

// spec: antigravity-nodes/nodes/turn-through-host-and-agy [unit]
#[test]
fn an_antigravity_node_runs_its_turn_through_the_real_host_and_agy() {
    let slice = Slice::new();
    let record = configured(&slice, &default_account(), Access::Google, serde_json::json!([]));
    let mut driver = launch(&slice, &default_account());
    slice.settle(&mut driver);
    let state = slice.domain.state().unwrap();
    assert_eq!(state.tasks[&TaskId::from(TASK)].provider, Provider::Antigravity);
    assert_eq!(driver.worker.binding().driver(), "antigravity-acp");
    assert!(received(&record, "authenticate").is_empty(), "a Google account uses the sign-in agy keeps");
    let opened = received(&record, "session/new");
    assert_eq!(opened.len(), 1);
    assert_eq!(opened[0]["params"]["mcpServers"][0]["name"], "alondra", "the node reaches Alondra through its MCP server");
    assert!(opened[0]["params"]["_meta"]["antigravity"]["systemPrompt"]["append"].as_str().is_some_and(|text| text.contains(NODE_GUIDE)), "the node's instructions go in the session");
    let prompts = received(&record, "session/prompt");
    assert_eq!(prompts[0]["params"]["prompt"][0]["text"], "Write the release notes through Antigravity");
    assert!(received(&record, "session/set_config_option").iter().any(|request| request["params"]["configId"] == "thought_level" && request["params"]["value"] == "high"), "the task's effort is the session's thinking level");
    let started = &recorded(&record, "starts.jsonl")[0];
    assert_eq!(started["values"]["AGY_CLI_DISABLE_AUTO_UPDATE"], "1");
    assert!(started["values"].get("GEMINI_HOME").is_none(), "the default account is agy's own");
    assert_eq!(started["argv"], serde_json::json!(["acp", "--sandbox"]));
    let public: Vec<String> = slice.observer().prepare("SELECT content FROM task_context_items WHERE task_id=?1 AND source='assistant'").unwrap()
        .query_map([TASK], |row| row.get(0)).unwrap().map(Result::unwrap).collect();
    assert!(public.iter().any(|text| text.contains("Hello from Antigravity")), "what agy answered is the node's answer: {public:?}");
    driver.stop().unwrap();
    assert_assumed(&record, "an_antigravity_node_runs_its_turn_through_the_real_host_and_agy");
}

// spec: antigravity-nodes/nodes/interrupt-cancels-the-prompt [unit]
#[test]
fn an_interrupt_cancels_the_prompt_and_ends_the_turn() {
    // assumption: agy ends a prompt with the stop reason `cancelled` once it receives `session/cancel`.
    // assumption: agy reports its usage with `usage_update` before it answers a prompt that does not end with `end_turn`.
    let slice = Slice::new();
    let record = configured(&slice, &default_account(), Access::Google, hold());
    let mut driver = launch(&slice, &default_account());
    slice.until_working(&mut driver);
    slice.run(&user(), "interrupt", Command::InterruptTurn { agent_id: driver.agent().clone() });
    driver.step(&|| false).unwrap();
    slice.settle(&mut driver);
    assert_eq!(received(&record, "session/cancel").len(), 1, "agy is asked to cancel the prompt it runs");
    assert_ne!(Slice::lifecycle(&*slice.domain).activity(), ActivityView::Working, "the cancelled prompt ended the turn");
    driver.stop().unwrap();
    assert_assumed(&record, "an_interrupt_cancels_the_prompt_and_ends_the_turn");
}

// spec: antigravity-nodes/nodes/force-stop-ends-host-and-agy [unit]
#[test]
fn stopping_a_node_ends_its_host_and_agy() {
    let slice = Slice::new();
    let record = configured(&slice, &default_account(), Access::Google, hold());
    let mut driver = launch(&slice, &default_account());
    slice.until_working(&mut driver);
    let group = driver.worker.host_group().unwrap();
    let processes = alondra_process_group::members(group).unwrap();
    assert!(processes.len() >= 2, "the host and its agy run in one group");
    driver.stop().unwrap();
    assert!(processes.iter().all(|process| !alondra_process_group::alive(process).unwrap()), "nothing of the node runs after it stopped");
    assert_assumed(&record, "stopping_a_node_ends_its_host_and_agy");
}

// spec: antigravity-nodes/nodes/restarted-daemon-adopts-the-host [unit]
#[test]
fn a_new_daemon_adopts_the_running_host_without_a_second_agy_or_prompt() {
    // assumption: agy ends a prompt with the stop reason `cancelled` once it receives `session/cancel`.
    // assumption: agy reports its usage with `usage_update` before it answers a prompt that does not end with `end_turn`.
    let slice = Slice::new();
    let record = configured(&slice, &default_account(), Access::Google, hold());
    let mut driver = launch(&slice, &default_account());
    slice.until_working(&mut driver);
    let group = driver.worker.host_group().unwrap();
    drop(driver);
    let restarted = slice.restart();
    let mut adopted = adopt(restarted.clone(), &slice.backend, TASK.into(), Some(&slice.plugin)).unwrap();
    assert_eq!(adopted.worker.stopper().and_then(|stopper| stopper.process_group()), Some(group), "the same host goes on");
    let state = restarted.state().unwrap();
    restarted.execute_fixture(&user(), envelope(&state, "interrupt-adopted", Command::InterruptTurn { agent_id: adopted.agent().clone() })).unwrap();
    adopted.step(&|| false).unwrap();
    slice.settle(&mut adopted);
    assert_eq!(received(&record, "session/cancel").len(), 1, "the new daemon drives the agy that runs the prompt");
    assert_ne!(Slice::lifecycle(&*restarted).activity(), ActivityView::Working, "the adopted turn ended on the interrupt");
    assert_eq!(received(&record, "initialize").len(), 1, "adoption starts no second agy");
    assert_eq!(received(&record, "session/prompt").len(), 1, "a handed input is never sent again");
    adopted.stop().unwrap();
    assert_assumed(&record, "a_new_daemon_adopts_the_running_host_without_a_second_agy_or_prompt");
}

// spec: antigravity-nodes/nodes/dead-agy-resumes-the-session [unit]
#[test]
fn a_turn_whose_agy_died_resumes_the_same_session_in_a_new_host() {
    let slice = Slice::new();
    let record = configured(&slice, &default_account(), Access::Google, serde_json::json!([[{"message": "Working on it"}, {"hold": {}}], [{"message": "Back where I was"}, {"end": "end_turn"}]]));
    let mut driver = launch(&slice, &default_account());
    until_working(&slice, &mut driver, &record);
    let agy = recorded(&record, "starts.jsonl")[0]["pid"].as_i64().unwrap() as i32;
    // SAFETY: the test signals only the fake agy its own node started, by the pid that agy recorded.
    assert_eq!(unsafe { libc::kill(agy, libc::SIGKILL) }, 0, "{}", std::io::Error::last_os_error());
    let error = loop {
        if let Err(error) = driver.observe() { break error; }
    };
    assert!(driver.host_to_replace(), "the host that lost its agy is replaced: {error}");
    let mut resumed = driver.replace_ended_host(&slice.backend, Some(&slice.plugin)).unwrap();
    drive_until(&slice, &mut resumed, &record, |slice, _| crate::sdk_owner::codex_tests::turns_started(&slice.domain) >= 2);
    assert_eq!(received(&record, "session/resume")[0]["params"]["sessionId"], "fixture-acp-session-1", "the new host resumes the session the first one opened");
    assert_eq!(received(&record, "session/new").len(), 1, "no second session opens");
    resumed.stop().unwrap();
    assert_assumed(&record, "a_turn_whose_agy_died_resumes_the_same_session_in_a_new_host");
}

/// An API key reaches only the agy of its account, from its file, through its environment: no
/// file Alondra writes holds it.
// spec: antigravity-nodes/nodes/key-reaches-only-its-agy [unit]
#[test]
fn an_api_key_reaches_only_its_accounts_agy_and_no_file_alondra_writes() {
    let slice = Slice::new();
    let studio = AccountId::parse("studio").unwrap();
    let record = configured(&slice, &studio, Access::ApiKey, serde_json::json!([]));
    let mut driver = launch(&slice, &studio);
    drive_until(&slice, &mut driver, &record, |_, driver| driver.pending_permits() == 0 && !driver.waits_for_host());
    let folder = alondra_core::accounts::provider_folder(&slice._home, &AccountKey::new(Provider::Antigravity, studio.clone())).unwrap();
    assert_eq!(received(&record, "authenticate")[0]["params"]["methodId"], "gemini-api-key");
    let started = &recorded(&record, "starts.jsonl")[0];
    assert_eq!(started["geminiKeySha256"], key_digest(KEY), "agy gets the key of its account's file in its environment");
    assert!(started["googleKeySha256"].is_null(), "and no Agent Platform key");
    assert_eq!(started["values"]["GEMINI_HOME"], folder.display().to_string());
    assert_eq!(started["argv"], serde_json::json!(["acp", "--gemini-dir", folder.display().to_string(), "--sandbox"]));
    driver.stop().unwrap();
    let key_file = folder.join(alondra_core::antigravity_account::KEY_FILE);
    let mut holders = Vec::new();
    let mut folders = vec![slice._home.to_path_buf()];
    while let Some(next) = folders.pop() {
        for entry in std::fs::read_dir(&next).unwrap().filter_map(Result::ok) {
            let (path, kind) = (entry.path(), entry.file_type().unwrap());
            if kind.is_dir() { folders.push(path); }
            else if kind.is_file() && path != key_file && std::fs::read(&path).is_ok_and(|bytes| bytes.windows(KEY.len()).any(|window| window == KEY.as_bytes())) { holders.push(path); }
        }
    }
    assert_eq!(holders, Vec::<PathBuf>::new(), "the key is in no journal, lock, log, state or record of Alondra's");
    assert_assumed(&record, "an_api_key_reaches_only_its_accounts_agy_and_no_file_alondra_writes");
}

/// The user removes the key while a node of the account works: its file goes, and the host that
/// takes the node over after its agy ended starts no agy without a key, nor with the one removed.
// spec: antigravity-nodes/nodes/removed-key-starts-no-later-agy [unit]
#[test]
fn a_key_removed_while_a_node_runs_reaches_no_later_agy() {
    let slice = Slice::new();
    let studio = AccountId::parse("studio").unwrap();
    let account = AccountKey::new(Provider::Antigravity, studio.clone());
    let record = configured(&slice, &studio, Access::ApiKey, hold());
    let mut driver = launch(&slice, &studio);
    until_working(&slice, &mut driver, &record);
    let file = alondra_core::accounts::provider_folder(&slice._home, &account).unwrap().join(alondra_core::antigravity_account::KEY_FILE);
    alondra_daemon_engine::accounts::set_credential_authorized(&*slice.domain, &slice._home, &user(), &account, None, || Ok(())).unwrap();
    let agy = recorded(&record, "starts.jsonl")[0]["pid"].as_i64().unwrap() as i32;
    // SAFETY: the test signals only the fake agy its own node started, by the pid that agy recorded.
    assert_eq!(unsafe { libc::kill(agy, libc::SIGKILL) }, 0, "{}", std::io::Error::last_os_error());
    let error = loop {
        if let Err(error) = driver.observe() { break error; }
    };
    assert!(driver.host_to_replace(), "the host that lost its agy is replaced: {error}");
    let mut replaced = driver.replace_ended_host(&slice.backend, Some(&slice.plugin)).unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    loop {
        let stepped = if replaced.pending_permits() > 0 { replaced.step(&|| false) } else { replaced.step(&|| true) };
        if stepped.is_err() || recorded(&record, "starts.jsonl").len() > 1 { break; }
        assert!(std::time::Instant::now() < deadline, "the new host neither ended nor started agy; agy received {:?}", recorded(&record, "messages.jsonl"));
    }
    let _ = replaced.stop();
    let starts = recorded(&record, "starts.jsonl");
    assert_eq!(starts.len(), 1, "no agy started after the key went: {starts:?}");
    let journal: Vec<String> = slice.domain.state().unwrap().lifecycle_journal.get(&TaskId::from(TASK)).into_iter().flatten()
        .map(|entry| serde_json::to_value(entry).unwrap()["kind"].as_str().unwrap_or_default().to_owned()).collect();
    assert!(journal.iter().any(|kind| kind == "handoff_resent"), "the new host was handed the turn's input: {journal:?}");
    assert_eq!(received(&record, "session/prompt").len(), 1, "no agy got the turn's input again");
    assert!(!file.exists());
    assert_assumed(&record, "a_key_removed_while_a_node_runs_reaches_no_later_agy");
}

/// An agy that never starts Alondra's tools ends its first turn as usual: the task stops on its card
/// and the account takes no more nodes. «Try again» starts another agy in the same session, whose
/// tools do start: the account takes nodes again.
// spec: antigravity-nodes/nodes/blocked-tools-hold-the-task-and-the-account [unit]
// spec: antigravity-nodes/nodes/trying-again-gives-the-account-back [unit]
#[test]
fn an_agy_without_alondras_tools_stops_its_task_until_another_agy_starts_them() {
    // assumption: agy accepts in `session/new` an MCP server its organization does not allow, never starts it and reports no error.
    // assumption: agy starts the MCP servers of its session as the session opens, before its first turn ends.
    let slice = Slice::new();
    let record = configured_behaving(&slice, &default_account(), Access::Google, serde_json::json!([]), &[("ALONDRA_FAKE_AGY_MCP", "second_start")]);
    let mut driver = launch(&slice, &default_account());
    drive_until(&slice, &mut driver, &record, |slice, _| tools_card(&slice.domain).is_some());
    assert_eq!(account_state(&slice.domain, &default_account()), alondra_core::accounts::AccountState::PolicyRefused);
    assert_eq!(received(&record, "session/prompt").len(), 1, "nothing is tried again by itself");
    crate::sdk_owner::fixtures::answer(&slice.domain, &tools_card(&slice.domain).unwrap(), alondra_domain_model::TRY_TOOLS_AGAIN);
    drive_until(&slice, &mut driver, &record, |_, driver| driver.host_to_replace());
    let mut again = driver.replace_ended_host(&slice.backend, Some(&slice.plugin)).unwrap();
    until_tools_start(&slice, &mut again, &record);
    drive_until(&slice, &mut again, &record, |slice, _| turn_ended(&slice.domain, 2));
    assert_eq!(tools_card(&slice.domain), None);
    assert_eq!(account_state(&slice.domain, &default_account()), alondra_core::accounts::AccountState::SignedIn);
    assert_eq!(received(&record, "session/resume")[0]["params"]["sessionId"], "fixture-acp-session-1", "the task goes on in the same session");
    assert_eq!(recorded(&record, "starts.jsonl").len(), 2);
    again.stop().unwrap();
    assert_assumed(&record, "an_agy_without_alondras_tools_stops_its_task_until_another_agy_starts_them");
}

// spec: antigravity-nodes/nodes/late-notice-lifts-the-hold [unit]
#[test]
fn tools_that_start_after_the_turn_ended_send_the_task_on_in_the_same_agy() {
    // assumption: agy accepts in `session/new` an MCP server its organization does not allow, never starts it and reports no error.
    let slice = Slice::new();
    let record = configured_behaving(&slice, &default_account(), Access::Google, serde_json::json!([]), &[("ALONDRA_FAKE_AGY_MCP", "never")]);
    let mut driver = launch(&slice, &default_account());
    drive_until(&slice, &mut driver, &record, |slice, _| tools_card(&slice.domain).is_some());
    tools_started(&slice.domain);
    assert_eq!(tools_card(&slice.domain), None, "the card is withdrawn");
    drive_until(&slice, &mut driver, &record, |slice, _| turn_ended(&slice.domain, 2));
    assert_eq!(tools_card(&slice.domain), None, "and does not come back");
    assert_eq!(recorded(&record, "starts.jsonl").len(), 1, "the agy that started them late goes on");
    driver.stop().unwrap();
    assert_assumed(&record, "tools_that_start_after_the_turn_ended_send_the_task_on_in_the_same_agy");
}

// spec: antigravity-nodes/nodes/notice-survives-a-restart [unit]
#[test]
fn a_new_daemon_that_adopts_an_agy_with_its_tools_never_stops_the_task_for_them() {
    // assumption: agy starts the MCP servers of its session as the session opens, before its first turn ends.
    let slice = Slice::new();
    let record = configured_behaving(&slice, &default_account(), Access::Google, serde_json::json!([]), &[("ALONDRA_FAKE_AGY_MCP", "starts")]);
    let mut driver = launch(&slice, &default_account());
    until_tools_start(&slice, &mut driver, &record);
    drive_until(&slice, &mut driver, &record, |slice, _| turn_ended(&slice.domain, 1));
    drop(driver);
    let restarted = slice.restart();
    let mut adopted = adopt(restarted.clone(), &slice.backend, TASK.into(), Some(&slice.plugin)).unwrap();
    drive_until(&slice, &mut adopted, &record, |_, _| turn_ended(&restarted, 2));
    assert_eq!(tools_card(&restarted), None);
    assert_ne!(account_state(&restarted, &default_account()), alondra_core::accounts::AccountState::PolicyRefused);
    assert_eq!(recorded(&record, "mcp.jsonl").len(), 1, "agy started them once");
    adopted.stop().unwrap();
    assert_assumed(&record, "a_new_daemon_that_adopts_an_agy_with_its_tools_never_stops_the_task_for_them");
}
