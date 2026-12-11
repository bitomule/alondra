//! A node on Antigravity through the release's Antigravity host and the fake `agy` of the host's
//! own tests: launch, input, interrupt, force stop, adoption by a new daemon and resume after the
//! host ended.
use super::*;
use crate::sdk_owner::fixtures::antigravity::*;
use crate::sdk_owner::fixtures::antigravity::launch;
use alondra_core::antigravity_account::Access;

fn default_account() -> AccountId { AccountId::default_account() }

fn hold() -> serde_json::Value { serde_json::json!([[{"message": "Working on it"}, {"hold": {}}]]) }

// spec: antigravity.nodes/turn-through-host-and-agy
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
    assert!(opened[0]["params"]["_meta"]["antigravity"]["systemPrompt"]["append"].as_str().is_some_and(|text| text.contains("Alondra task node")), "the node's instructions go in the session");
    let prompts = received(&record, "session/prompt");
    assert_eq!(prompts[0]["params"]["prompt"][0]["text"], "Write the release notes through Antigravity");
    assert!(received(&record, "session/set_config_option").iter().any(|request| request["params"]["configId"] == "thought_level" && request["params"]["value"] == "high"), "the task's effort is the session's thinking level");
    let started = &recorded(&record, "starts.jsonl")[0];
    assert_eq!(started["values"]["AGY_CLI_DISABLE_AUTO_UPDATE"], "1");
    assert!(started["values"].get("GEMINI_HOME").is_none(), "the default account is agy's own");
    assert_eq!(started["argv"], serde_json::json!(["acp"]));
    let public: Vec<String> = slice.observer().prepare("SELECT content FROM task_context_items WHERE task_id=?1 AND source='assistant'").unwrap()
        .query_map([TASK], |row| row.get(0)).unwrap().map(Result::unwrap).collect();
    assert!(public.iter().any(|text| text.contains("Hello from Antigravity")), "what agy answered is the node's answer: {public:?}");
    driver.stop().unwrap();
    assert_assumed(&record, "an_antigravity_node_runs_its_turn_through_the_real_host_and_agy");
}

/// The turn a node ends on a Google account marks the account, so the next poll of the Mac's
/// accounts reads its usage again.
// spec: antigravity.usage/usage-read-while-nodes-run
#[test]
fn a_turn_a_node_ends_marks_its_account_for_the_next_usage_poll() {
    let slice = Slice::new();
    let record = configured(&slice, &default_account(), Access::Google, serde_json::json!([]));
    let account = AccountKey::new(Provider::Antigravity, default_account());
    let before = alondra_core::now_millis();
    assert_eq!(alondra_daemon_engine::antigravity_accounts::last_turn(&slice._home, &account), None);
    let mut driver = launch(&slice, &default_account());
    drive_until(&slice, &mut driver, &record, |slice, _| alondra_daemon_engine::antigravity_accounts::last_turn(&slice._home, &account).is_some());
    assert!(alondra_daemon_engine::antigravity_accounts::last_turn(&slice._home, &account).is_some_and(|at| at >= before), "the ended turn marked the account it ran on");
    assert_eq!(alondra_daemon_engine::antigravity_accounts::last_turn(&slice._home, &AccountKey::new(Provider::Claude, default_account())), None, "and no other");
    driver.stop().unwrap();
}

// spec: antigravity.nodes/interrupt-cancels-the-prompt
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

// spec: antigravity.nodes/force-stop-ends-host-and-agy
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

// spec: antigravity.sessions/force-stop-ends-agys-group
#[test]
fn a_force_stop_ends_agy_and_a_process_it_started_that_ignores_sigterm() {
    // assumption: a process agy starts stays in agy's process group.
    let slice = Slice::new();
    let record = configured(&slice, &default_account(), Access::Google, serde_json::json!([[{"child": {}}, {"message": "Working on it"}, {"hold": {"ignoreCancel": true}}]]));
    let mut driver = launch(&slice, &default_account());
    slice.until_working(&mut driver);
    let group = driver.worker.host_group().unwrap();
    let agy = recorded(&record, "starts.jsonl")[0]["pid"].as_i64().unwrap() as i32;
    let child = recorded(&record, "children.jsonl")[0]["pid"].as_i64().unwrap() as i32;
    let processes = alondra_process_group::members(group).unwrap();
    for pid in [agy, child] {
        assert!(processes.iter().any(|member| member.pid == pid), "agy and what it starts run in the host's group");
    }
    slice.run(&user(), "interrupt", Command::InterruptTurn { agent_id: driver.agent().clone() });
    driver.step(&|| false).unwrap();
    assert_eq!(Slice::lifecycle(&*slice.domain).activity(), ActivityView::Working, "agy ignores the cancel, so its turn goes on");
    slice.run(&user(), "force", Command::ForceStopTurn { agent_id: driver.agent().clone() });
    driver.step(&|| false).unwrap();
    while driver.observe().is_ok() {}
    assert_eq!(received(&record, "session/close").len(), 1, "the force stop closed agy's session");
    // The host closes its connection first and ends its group as it exits; nothing else stops it here.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while processes.iter().any(|process| alondra_process_group::alive(process).unwrap()) {
        assert!(std::time::Instant::now() < deadline, "nothing of agy's group runs after the force stop");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(driver.host_to_replace(), "the host ended with its forced session");
    assert_assumed(&record, "a_force_stop_ends_agy_and_a_process_it_started_that_ignores_sigterm");
}

// spec: antigravity.nodes/restarted-daemon-adopts-the-host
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

// spec: antigravity.nodes/dead-agy-resumes-the-session
#[test]
fn a_turn_whose_agy_died_resumes_the_same_session_in_a_new_host() {
    // assumption: agy answers `session/list` with the sessions it keeps for the `cwd` it is given, each under `sessions` with its `sessionId` and `cwd`, in one answer without `nextCursor`.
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

// spec: antigravity.models/unoffered-level-refuses-the-launch
#[test]
fn a_launch_whose_model_does_not_offer_the_asked_level_is_refused_before_any_host() {
    let slice = Slice::new();
    let record = configured(&slice, &default_account(), Access::Google, serde_json::json!([]));
    let agents = slice.domain.state().unwrap().agents.len();
    let mut options = LaunchOptions { provider: Provider::Antigravity, model: Some(MODEL.into()), effort: Some("xhigh".into()), selection: Some(selection(&default_account())), ..LaunchOptions::default() };
    if let Some(effective) = options.selection.as_mut().and_then(|selection| selection.effective.as_mut()) { effective.reasoning_effort = Some("xhigh".into()); }
    let refused = start(slice.domain.clone(), &slice.backend, Launch {
        task: TASK.into(), name: "Antigravity release notes".into(), directory: slice.worktree.display().to_string(),
        prompt: "Write the release notes through Antigravity".into(), plugin: slice.plugin.clone(),
        options, model: None, account: default_account(),
    }).err().expect("the launch is refused");
    assert!(refused.why.contains("the model does not offer the xhigh thinking level"), "{}", refused.why);
    assert!(recorded(&record, "starts.jsonl").is_empty(), "no agy started");
    assert_eq!(slice.domain.state().unwrap().agents.len(), agents, "no node was registered for the task");
    assert!(std::fs::read_dir(&slice.backend.state_root).map_or(true, |mut hosts| hosts.next().is_none()), "no host folder was made");
}

/// How a node whose agy forgot its session goes on.
#[derive(Clone, Copy)]
enum Forgotten { HostDied, NewDaemonTookOver }

/// The node's first turn ends without a result and its host ends: the input Alondra sends next, the
/// reminder of that turn, goes to a new host whose agy no longer holds the stored session. The new
/// session's first prompt carries the node's instructions, the task's handoff and that input, in
/// that order.
fn a_session_agy_forgot_starts_with_the_handoff(event: Forgotten) {
    let slice = Slice::new();
    let script = serde_json::json!([[{"message": "First draft of the notes written"}, {"end": "end_turn"}], [{"message": "Notes delivered"}, {"end": "end_turn"}]]);
    let record = configured_behaving(&slice, &default_account(), Access::Google, script, &[("ALONDRA_FAKE_AGY_RESUME", "unknown"), ("ALONDRA_FAKE_AGY_SYSTEM_PROMPT", "0")]);
    let mut driver = launch(&slice, &default_account());
    drive_until(&slice, &mut driver, &record, |slice, _| super::codex_tests::turns_started(&slice.domain) >= 1 && Slice::lifecycle(&*slice.domain).activity() != ActivityView::Working);
    let agy = recorded(&record, "starts.jsonl")[0]["pid"].as_i64().unwrap() as i32;
    // SAFETY: the test signals only the fake agy its own node started, by the pid that agy recorded.
    assert_eq!(unsafe { libc::kill(agy, libc::SIGKILL) }, 0, "{}", std::io::Error::last_os_error());
    let mut next = match event {
        Forgotten::HostDied => {
            let error = loop {
                if let Err(error) = driver.observe() { break error; }
            };
            assert!(driver.host_to_replace(), "the host that lost its agy is replaced: {error}");
            driver.replace_ended_host(&slice.backend, Some(&slice.plugin)).unwrap()
        }
        Forgotten::NewDaemonTookOver => {
            crate::sdk_owner::fixtures::kill_host(&driver);
            drop(driver);
            adopt(slice.domain.clone(), &slice.backend, TASK.into(), Some(&slice.plugin)).unwrap()
        }
    };
    drive_until(&slice, &mut next, &record, |_, _| received(&record, "session/prompt").len() >= 2);
    assert_eq!(received(&record, "session/resume").len(), 1, "the new host tried the stored session first");
    assert_eq!(received(&record, "session/new").len(), 2, "and opened a new one when agy refused it");
    let first = received(&record, "session/prompt")[1]["params"]["prompt"][0]["text"].as_str().unwrap().to_owned();
    let at = |part: &str| first.find(part).unwrap_or_else(|| panic!("the new session's first prompt lacks {part:?}: {first}"));
    let (instructions, handoff, input) = (at("You are an Alondra task node"), at("Alondra task context (this session continues the task; the saved conversation of its previous session is gone)"), at("Your turn ended without a result"));
    assert!(instructions < handoff && handoff < input, "instructions, handoff and input go in that order: {first}");
    assert!(first[handoff..input].contains("First draft of the notes written"), "the handoff carries what the node answered before: {first}");
    next.stop().unwrap();
}

// spec: antigravity.sessions/a-session-agy-forgot-starts-with-the-handoff
#[test]
fn a_session_agy_forgot_after_its_host_died_starts_with_the_handoff() {
    a_session_agy_forgot_starts_with_the_handoff(Forgotten::HostDied);
}

// spec: antigravity.sessions/a-session-agy-forgot-starts-with-the-handoff
#[test]
fn a_session_agy_forgot_after_a_new_daemon_took_over_starts_with_the_handoff() {
    a_session_agy_forgot_starts_with_the_handoff(Forgotten::NewDaemonTookOver);
}

/// An API key reaches only the agy of its account, from its file, through its environment: no
/// file Alondra writes holds it.
// spec: antigravity.nodes/key-reaches-only-its-agy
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
    assert_eq!(started["argv"], serde_json::json!(["acp", "--gemini-dir", folder.display().to_string()]));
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

fn key_digest(key: &str) -> serde_json::Value {
    use sha2::Digest as _;
    serde_json::Value::String(sha2::Sha256::digest(key.as_bytes()).iter().map(|byte| format!("{byte:02x}")).collect())
}

/// The user removes the key while a node of the account works: its file goes, and the host that
/// takes the node over after its agy ended starts no agy without a key, nor with the one removed.
// spec: antigravity.nodes/removed-key-starts-no-later-agy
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

/// A run on a real Antigravity CLI and a Gemini API key, by hand: `ALONDRA_E2E_AGY` names the `agy`
/// and `ALONDRA_E2E_GEMINI_KEY_FILE` a `0600` file that holds the key, so the key itself is never a
/// variable of the build. A prompt is answered, a second one is interrupted, and a host that died
/// resumes the session and answers a third. The release runs the tests above, on the fake agy.
#[test]
#[ignore = "opt-in: a real Antigravity CLI and a Gemini API key, named by ALONDRA_E2E_AGY and ALONDRA_E2E_GEMINI_KEY_FILE"]
fn an_actual_agy_runs_a_node_on_an_api_key_and_resumes_its_session() {
    let agy = std::env::var("ALONDRA_E2E_AGY").map(PathBuf::from).expect("the release names its Antigravity CLI in ALONDRA_E2E_AGY");
    let key = std::fs::read_to_string(std::env::var("ALONDRA_E2E_GEMINI_KEY_FILE").expect("the release names the file of its Gemini API key in ALONDRA_E2E_GEMINI_KEY_FILE")).unwrap();
    let slice = Slice::new();
    let studio = AccountId::parse("studio").unwrap();
    let path = std::env::var("PATH").unwrap_or_default();
    configured_with(&slice, &studio, Access::ApiKey, key.trim(), agy, BTreeMap::from([("PATH".to_owned(), path)]));
    let mut driver = launch(&slice, &studio);
    slice.settle(&mut driver);
    let answered = |slice: &Slice| slice.observer().query_row("SELECT count(*) FROM task_context_items WHERE task_id=?1 AND source='assistant'", [TASK], |row| row.get::<_, i64>(0)).unwrap();
    assert!(answered(&slice) >= 1, "agy answered the task's first input");
    slice.run(&user(), "e2e-long-input", Command::TellNode { task_id: TASK.into(), text: "Count slowly from one to two hundred, one number per line.".into(), from_user: true, answers: None });
    slice.until_working(&mut driver);
    slice.run(&user(), "e2e-interrupt", Command::InterruptTurn { agent_id: driver.agent().clone() });
    driver.step(&|| false).unwrap();
    slice.settle(&mut driver);
    assert_ne!(Slice::lifecycle(&*slice.domain).activity(), ActivityView::Working, "the interrupt ended the turn");
    slice.kill_host(&driver);
    while driver.observe().is_ok() {}
    assert!(driver.host_to_replace());
    let mut resumed = driver.replace_ended_host(&slice.backend, Some(&slice.plugin)).unwrap();
    let before = answered(&slice);
    slice.run(&user(), "e2e-after-resume", Command::TellNode { task_id: TASK.into(), text: "Say in one word that you are back.".into(), from_user: true, answers: None });
    slice.settle(&mut resumed);
    assert!(answered(&slice) > before, "the resumed session answered");
    resumed.stop().unwrap();
}

/// agy no longer keeps the session of a task whose host ended, and lists its sessions (`listing`)
/// or offers no listing: the new host opens a new agy session in the same worktree from the same
/// first input as a lost conversation's, then the input the task goes on with, once.
fn agy_forgot_the_session(listing: bool) {
    let slice = Slice::new();
    let mut behaviour = vec![("ALONDRA_FAKE_AGY_FORGOTTEN", r#"["fixture-acp-session-1"]"#)];
    if !listing { behaviour.push(("ALONDRA_FAKE_AGY_NO_LIST", "1")); }
    let script = serde_json::json!([[{"message": "Working on it"}, {"end": "end_turn"}], [{"message": "Going on"}, {"end": "end_turn"}]]);
    let record = configured_behaving(&slice, &default_account(), Access::Google, script, &behaviour);
    let mut driver = launch(&slice, &default_account());
    slice.settle(&mut driver);
    slice.kill_host(&driver);
    while driver.observe().is_ok() {}
    assert!(driver.host_to_replace());
    let mut resumed = driver.replace_ended_host(&slice.backend, Some(&slice.plugin)).unwrap();
    slice.run(&system(), "go-on", Command::TellNode { task_id: TASK.into(), text: "Run the failing test again".into(), from_user: false, answers: None });
    // Without a listing, the host says agy refused the resume before it opens the new session: the
    // wait ends once the daemon read that too, not only once agy got the prompt.
    drive_until(&slice, &mut resumed, &record, |slice, _| received(&record, "session/prompt").iter().any(|prompt| prompt["params"]["prompt"].to_string().contains("Run the failing test again"))
        && (listing || slice.domain.state().unwrap().tasks[&TaskId::from(TASK)].fresh_session.is_some()));
    let opened = received(&record, "session/new");
    assert_eq!(opened.len(), 2, "a new agy session: {opened:?}");
    assert_eq!(opened[1]["params"]["cwd"], opened[0]["params"]["cwd"], "in the same worktree");
    assert_eq!(received(&record, "session/resume").len(), if listing { 0 } else { 1 }, "agy is asked to resume only when it cannot list what it keeps");
    let prompts: Vec<String> = received(&record, "session/prompt").iter().map(|prompt| prompt["params"]["prompt"].to_string()).collect();
    let records = slice._home.join("files/tasks").join(TASK).join("task-records.md");
    let first = prompts.last().unwrap();
    assert!(first.contains(&records.display().to_string()) && first.contains("`git status`"), "the new session starts from the lost conversation's first input: {first}");
    assert_eq!(prompts.iter().filter(|prompt| prompt.contains("Run the failing test again")).count(), 1, "{prompts:?}");
    assert!(open_card(&slice.domain, HOST_LOST_PREFIX).is_none(), "no card");
    if !listing {
        let fresh = slice.domain.state().unwrap().tasks[&TaskId::from(TASK)].fresh_session.clone();
        let refused = alondra_domain_model::FreshSessionCause::SessionRefused { cause: alondra_domain_model::StartupCause::ProviderError { code: -32603 } };
        assert_eq!(fresh, Some(refused), "the lifecycle records the code agy refused the resume with");
    }
    resumed.stop().unwrap();
}

// The real-host end of session-recovery.lost-conversation/lost-starts-new-session.
#[test]
fn an_agy_that_no_longer_lists_the_session_goes_on_in_a_new_session_from_the_lost_conversations_input() {
    // assumption: agy answers `session/list` with the sessions it keeps for the `cwd` it is given, each under `sessions` with its `sessionId` and `cwd`, in one answer without `nextCursor`.
    agy_forgot_the_session(true);
}

// The real-host end of session-recovery.lost-conversation/antigravity-without-listing,
// session-recovery.never-starts/agy-refused-session-goes-anew and its startup-cause-recorded.
#[test]
fn an_agy_without_a_listing_that_refuses_the_resume_goes_on_in_a_new_session_from_the_lost_conversations_input() {
    agy_forgot_the_session(false);
}
