//! A node on Antigravity through the release's Antigravity host and the fake `agy` of the host's
//! own tests: launch, input, interrupt, force stop, adoption by a new daemon and resume after the
//! host ended.
use super::*;
use crate::sdk_owner::fixtures::antigravity::*;
use crate::sdk_owner::fixtures::antigravity::launch;
use alondra_core::antigravity_account::Access;

fn default_account() -> AccountId { AccountId::default_account() }

fn hold() -> serde_json::Value { serde_json::json!([[{"message": "Working on it"}, {"hold": {}}]]) }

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

/// The turn a node ends on a Google account marks the account, so the next poll of the Mac's
/// accounts reads its usage again.
// spec: antigravity-usage/usage/usage-read-while-nodes-run [unit]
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

// spec: antigravity-sessions/sessions/force-stop-ends-agys-group [unit]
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

// spec: antigravity-sessions/models/unoffered-level-refuses-the-launch [unit]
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
/// reminder of that turn, goes to a new host whose agy no longer holds the stored session. Returns
/// the new session's first prompt, and the slice whose task's folder holds the files it names.
fn forgotten_session_first_prompt(event: Forgotten, request: &str, first_answer: serde_json::Value) -> (Slice, String) {
    let slice = <Slice>::with_request_body(Default::default(), "domain.sqlite", request);
    let mut first_turn = first_answer.as_array().cloned().unwrap_or_else(|| vec![serde_json::json!({"message": first_answer})]);
    first_turn.push(serde_json::json!({"end": "end_turn"}));
    let script = serde_json::json!([first_turn, [{"message": "Notes delivered"}, {"end": "end_turn"}]]);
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
    next.stop().unwrap();
    (slice, first)
}

fn task_folder(slice: &Slice) -> std::path::PathBuf {
    slice._home.join("files/tasks").join(TASK)
}

/// The new session's first prompt carries the node's instructions, the task's handoff and that
/// input, in that order, and the handoff names the file of the task's records.
fn a_session_agy_forgot_starts_with_the_handoff(event: Forgotten) {
    let (slice, first) = forgotten_session_first_prompt(event, "Write the release notes", "First draft of the notes written".into());
    let at = |part: &str| first.find(part).unwrap_or_else(|| panic!("the new session's first prompt lacks {part:?}: {first}"));
    let (instructions, handoff, input) = (at(NODE_GUIDE), at("Alondra task context"), at("Your turn ended without a result"));
    assert!(instructions < handoff && handoff < input, "instructions, handoff and input go in that order: {first}");
    assert!(first[handoff..input].contains("First draft of the notes written"), "the handoff carries what the node answered before: {first}");
    let records = task_folder(&slice).join("task-records.md");
    assert!(first[handoff..input].contains(&records.display().to_string()), "the handoff names the file of the task's records: {first}");
    assert!(std::fs::read_to_string(&records).unwrap().contains("Write the release notes"), "that file holds the task's records");
}

// spec: antigravity-sessions/sessions/a-session-agy-forgot-starts-with-the-handoff [unit]
#[test]
fn a_session_agy_forgot_after_its_host_died_starts_with_the_handoff() {
    a_session_agy_forgot_starts_with_the_handoff(Forgotten::HostDied);
}

// spec: antigravity-sessions/sessions/a-session-agy-forgot-starts-with-the-handoff [unit]
#[test]
fn a_session_agy_forgot_after_a_new_daemon_took_over_starts_with_the_handoff() {
    a_session_agy_forgot_starts_with_the_handoff(Forgotten::NewDaemonTookOver);
}

/// What the daemon and the host accept as a host's startup data.
const STARTUP_DATA_LIMIT: usize = alondra_foundation::HOST_STARTUP_DATA_LIMIT;

// spec: antigravity-sessions/sessions/a-large-task-starts-after-agy-forgot [unit]
#[test]
fn a_task_with_a_long_history_starts_its_host_after_agy_forgot_its_session() {
    let line = "Every change of the year, one by one. ";
    let request = format!("Write the release notes. {}", line.repeat(600_000 / line.len() + 1));
    let draft = "The notes so far list each change in detail. ";
    let times = 600_000 / draft.len() + 1;
    assert!(request.len() >= 600_000 && draft.len() * times / 3 >= 200_000, "600 KB of records and 200,000 tokens of conversation");
    // The fake agy repeats the draft itself: the script travels in its environment, inside the host's startup data.
    let answer = serde_json::json!([{"message": draft, "repeat": times}, {"message": "END OF THE FIRST DRAFT"}]);
    let (slice, first) = forgotten_session_first_prompt(Forgotten::HostDied, &request, answer);
    let handoff = &first[first.find("Alondra task context").unwrap()..first.find("Your turn ended without a result").unwrap()];
    assert!(handoff.len() < STARTUP_DATA_LIMIT, "the handoff fits the host's startup data: {} bytes", handoff.len());
    let records = std::fs::read_to_string(task_folder(&slice).join("task-records.md")).unwrap();
    assert!(records.contains(&request), "the file of the task's records holds all of its records");
    assert!(handoff.contains("END OF THE FIRST DRAFT") && handoff.len() < 3_000 * 3 + 4_096, "the handoff keeps only the end of the last answer: {} bytes", handoff.len());
}

// spec: antigravity-sessions/sessions/a-large-task-starts-after-agy-forgot [unit]
#[test]
fn an_answer_of_600_kb_in_one_chunk_is_kept_and_its_end_reaches_the_next_session() {
    let draft = "La versión \"final\" lista cada cambio:\n";
    let answer = serde_json::json!([{"message": draft, "repeat": 600_000 / draft.len() + 1, "then": "END OF THE ONLY CHUNK"}]);
    let (_slice, first) = forgotten_session_first_prompt(Forgotten::HostDied, "Write the release notes", answer);
    assert!(first.contains("END OF THE ONLY CHUNK"), "the next session gets the end of the node's last answer: {first}");
}

// spec: antigravity-sessions/sessions/the-handoff-files-are-private [unit]
#[test]
fn the_files_the_handoff_names_are_readable_only_by_the_macs_user() {
    use std::os::unix::fs::PermissionsExt;
    let (slice, first) = forgotten_session_first_prompt(Forgotten::HostDied, "Write the release notes", "First draft of the notes written".into());
    let folder = task_folder(&slice);
    assert!(first.contains(&folder.join("task-records.md").display().to_string()), "{first}");
    assert!(folder.join("task-records.md").is_file(), "the records file is written before the host starts");
    assert_eq!(std::fs::metadata(&folder).unwrap().permissions().mode() & 0o777, 0o700);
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

fn key_digest(key: &str) -> serde_json::Value {
    use sha2::Digest as _;
    serde_json::Value::String(sha2::Sha256::digest(key.as_bytes()).iter().map(|byte| format!("{byte:02x}")).collect())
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

fn account_state(domain: &DomainRuntime, account: &AccountId) -> alondra_core::accounts::AccountState {
    domain.state().unwrap().accounts.iter().find(|status| status.provider == Provider::Antigravity && status.id == *account).unwrap().state
}

fn tools_card(domain: &DomainRuntime) -> Option<InteractionId> {
    crate::sdk_owner::fixtures::open_card(domain, alondra_domain_model::TOOLS_BLOCKED_PREFIX).map(|card| card.id)
}

fn turn_ended(domain: &DomainRuntime, turns: usize) -> bool {
    super::codex_tests::turns_started(domain) >= turns && Slice::lifecycle(domain).activity() != ActivityView::Working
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

/// Google refuses the account's key during a turn: the task waits on the sign-in card, and once
/// another key is saved and the user presses «I signed in», a new agy gets that key.
// spec: antigravity-keys/signed-out/a-key-refused-during-a-turn-holds-the-task [unit]
// spec: antigravity-keys/signed-out/new-key-lets-the-task-go-on [unit]
#[test]
fn a_task_whose_key_google_refused_goes_on_in_a_new_agy_with_the_next_key() {
    // assumption: agy logs a session's steps in the table `steps` of `conversations/<session>.db`, with status 3, the prompt's input as `step_type` 14 and Google's errors as `step_type` 17 whose payload holds the error's text, `*` and its `google.rpc.ErrorInfo` as JSON.
    // assumption: agy says what Google refuses as the turn's text and logs it, as a used-up quota, with the HTTP code and status of Google's error and the `google.rpc.ErrorInfo` with its reason, when it has one.
    const NEXT: &str = "AIza-fixture-key-google-takes";
    let slice = Slice::new();
    let studio = AccountId::parse("studio").unwrap();
    let account = AccountKey::new(Provider::Antigravity, studio.clone());
    let script = serde_json::json!([[{"refused": {"code": 401, "status": "UNAUTHENTICATED", "unless_expected": true}}, {"message": "Notes written"}, {"end": "end_turn"}]]);
    let record = configured_behaving(&slice, &studio, Access::ApiKey, script, &[("ALONDRA_FAKE_AGY_LOG", "1"), ("ALONDRA_FAKE_AGY_EXPECTED_KEY", NEXT)]);
    let mut driver = launch(&slice, &studio);
    let held = |slice: &Slice| slice.domain.state().unwrap().claude_held().into_iter().map(|held| held.hold).collect::<Vec<_>>();
    drive_until(&slice, &mut driver, &record, |slice, _| !held(slice).is_empty());
    assert_eq!(held(&slice), [alondra_domain_model::ProviderHold::SignedOut]);
    assert_eq!(account_state(&slice.domain, &studio), alondra_core::accounts::AccountState::SignedOut);
    let secret = alondra_core::antigravity_account::Secret::new(NEXT.into());
    alondra_daemon_engine::accounts::set_credential_authorized(&*slice.domain, &slice._home, &user(), &account, Some(secret), || Ok(())).unwrap();
    let state = slice.domain.state().unwrap();
    let mut accounts = state.accounts.clone();
    for status in &mut accounts { status.state = alondra_core::accounts::AccountState::SignedIn; }
    slice.run(&system(), "the-new-key-checks", Command::RecordAccounts { accounts, reserve: state.account_reserve });
    let card = slice.domain.state().unwrap().claude_held()[0].card.clone();
    crate::sdk_owner::fixtures::answer(&slice.domain, &card, alondra_domain_model::SIGNED_IN);
    drive_until(&slice, &mut driver, &record, |_, driver| driver.host_to_replace());
    let mut next = driver.replace_ended_host(&slice.backend, Some(&slice.plugin)).unwrap();
    drive_until(&slice, &mut next, &record, |slice, _| turn_ended(&slice.domain, 2));
    let starts = recorded(&record, "starts.jsonl");
    assert_eq!(starts.iter().map(|start| start["geminiKeyMatches"].as_bool()).collect::<Vec<_>>(), [Some(false), Some(true)], "the new agy got the new key");
    assert!(held(&slice).is_empty());
    assert_eq!(account_state(&slice.domain, &studio), alondra_core::accounts::AccountState::SignedIn);
    next.stop().unwrap();
    assert_assumed(&record, "a_task_whose_key_google_refused_goes_on_in_a_new_agy_with_the_next_key");
}

/// The quota of the task's model runs out during its turn: only its pool is spent.
// spec: antigravity-usage/usage/used-up-quota-holds-the-group [unit]
// spec: antigravity-usage/usage/one-spent-group-never-holds-the-account [unit]
#[test]
fn a_quota_used_up_during_a_turn_spends_only_the_pool_of_its_model() {
    // assumption: agy logs a session's steps in the table `steps` of `conversations/<session>.db`, with status 3, the prompt's input as `step_type` 14 and Google's errors as `step_type` 17 whose payload holds the error's text, `*` and its `google.rpc.ErrorInfo` as JSON.
    // assumption: agy says a used-up quota with the text `Quota pool exhausted…` and logs it as `RESOURCE_EXHAUSTED (code 429)` with the `google.rpc.ErrorInfo` of reason `QUOTA_EXHAUSTED` and its `quotaResetTimeStamp`.
    use alondra_core::usage::{Share, UsageReading, WindowKind, WindowReading};
    let slice = Slice::new();
    let record = configured_behaving(&slice, &default_account(), Access::Google, serde_json::json!([[{"quota": {"resetAt": "2100-01-01T00:00:00Z"}}]]), &[("ALONDRA_FAKE_AGY_LOG", "1")]);
    let pool = |model: &str| WindowReading { kind: WindowKind::Other(format!("{}requests:{model}", alondra_core::antigravity_account::WINDOW_PREFIX)),
        used: Share::of(0.3), resets_at: None, exhausted: false, models: vec![format!("{model}-high")] };
    let now = alondra_core::now_millis();
    slice.run(&system(), "usage", Command::RecordAccountUsage { provider: Provider::Antigravity, account: default_account(), at: now, day: "2026-12-25".into(),
        reading: UsageReading { plan: None, complete: true, windows: vec![pool(MODEL), pool("gemini-4-neon")] } });
    let mut driver = launch(&slice, &default_account());
    drive_until(&slice, &mut driver, &record, |slice, _| !slice.domain.state().unwrap().claude_held().is_empty());
    let state = slice.domain.state().unwrap();
    let usage = state.account_usage.iter().find(|usage| usage.provider == Provider::Antigravity).unwrap();
    let spent: Vec<&str> = usage.windows.iter().filter(|window| window.reading.spent(now)).flat_map(|window| &window.reading.models).map(String::as_str).collect();
    assert_eq!(spent, [format!("{MODEL}-high")], "the other group keeps its room");
    assert!(!usage.plan_exhausted(now), "the account is not out of quota as a whole");
    let held = &state.claude_held()[0];
    assert_eq!((held.hold, held.pool.as_ref()), (alondra_domain_model::ProviderHold::Usage, Some(&pool(MODEL).kind)));
    assert_eq!(state.usage_resets_by_task(now), BTreeMap::from([(TaskId::from(TASK), 4_102_444_800_000)]), "it waits for that pool's reset");
    driver.stop().unwrap();
    assert_assumed(&record, "a_quota_used_up_during_a_turn_spends_only_the_pool_of_its_model");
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
