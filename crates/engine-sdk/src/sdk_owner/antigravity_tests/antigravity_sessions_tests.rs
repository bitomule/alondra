use super::*;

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
