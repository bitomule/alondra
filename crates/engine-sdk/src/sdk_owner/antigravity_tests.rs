//! A node on Antigravity, with every Antigravity host played by the Antigravity host model: launch,
//! the key of an API key account, interrupt, stop, adoption by a new daemon, a host replaced after
//! it ended, and a key removed while the node runs.
#[path = "antigravity_fixtures.rs"]
mod fixtures;

use alondra_antigravity_host_model::{ACP_SESSION, ANSWER, Turns};
use alondra_core::accounts::{AccountId, AccountKey, Provider};
use alondra_core::antigravity_account::Access;
use alondra_domain::ActivityView;
use alondra_domain_model::{Command, InteractionId, LifecycleRecord, TaskId};
use alondra_engine_kernel::domain_runtime::DomainRuntime;
use serde_json::Value;
use std::sync::atomic::Ordering;
use fixtures::*;
use alondra_daemon_engine_model::LaunchOptions;
use alondra_engine_ports::hosts::Launch;
use std::path::PathBuf;

fn default_account() -> AccountId {
    AccountId::default_account()
}

fn studio() -> AccountId {
    AccountId::parse("studio").unwrap()
}

/// A node of `account` whose host holds its first turn open, read until the turn works.
fn working(account: &AccountId, access: Access) -> (Slice, crate::sdk_owner::Driver) {
    let slice = Slice::new(account, access);
    slice.model.set_turns(Turns::Held);
    let mut driver = slice.launch(account);
    slice.until_working(&mut driver);
    (slice, driver)
}

fn host_process(driver: &crate::sdk_owner::Driver) -> u32 {
    u32::try_from(driver.worker.host_group().unwrap()).unwrap()
}

/// Reads `driver` until its host ended, which the host it lost leaves it to replace.
fn until_host_ended(driver: &mut crate::sdk_owner::Driver) -> String {
    let error = loop {
        if let Err(error) = driver.observe() { break error; }
    };
    assert!(driver.host_to_replace(), "the host that ended is replaced: {error}");
    error.to_string()
}

fn turns_started(slice: &Slice) -> usize {
    slice.domain.read().state().lifecycle_journal[&TaskId::from(TASK)].iter().filter(|record| matches!(record, LifecycleRecord::TurnStarted { .. })).count()
}

// spec: antigravity/nodes/turn-through-host-and-agy [unit]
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
// spec: antigravity/nodes/key-reaches-only-its-agy [unit]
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

fn key_digest(key: &str) -> serde_json::Value {
    use sha2::Digest as _;
    serde_json::Value::String(sha2::Sha256::digest(key.as_bytes()).iter().map(|byte| format!("{byte:02x}")).collect())
}

/// The turn a node ends on a Google account marks the account, so the next poll of the Mac's
/// accounts reads its usage again.
// spec: antigravity/usage/usage-read-while-nodes-run [unit]
#[test]
fn a_turn_a_node_ends_marks_its_account_for_the_next_usage_poll() {
    let slice = Slice::on_the_whole_engine(&default_account(), Access::Google);
    let account = AccountKey::new(Provider::Antigravity, default_account());
    let last_turn = |slice: &Slice, account: &AccountKey| alondra_daemon_engine::antigravity_accounts::last_turn(&slice.home, account);
    let before = alondra_core::now_millis();
    assert_eq!(last_turn(&slice, &account), None);
    let mut driver = slice.launch(&default_account());
    slice.drive_until(&mut driver, |slice, _| last_turn(slice, &account).is_some());
    assert!(last_turn(&slice, &account).is_some_and(|at| at >= before), "the ended turn marked the account it ran on");
    assert_eq!(last_turn(&slice, &AccountKey::new(Provider::Claude, default_account())), None, "and no other");
    driver.stop().unwrap();
}

// spec: antigravity/nodes/interrupt-cancels-the-prompt [unit]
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

// spec: antigravity/nodes/force-stop-ends-host-and-agy [unit]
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

// spec: antigravity/nodes/restarted-daemon-adopts-the-host [unit]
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

// spec: antigravity/nodes/dead-agy-resumes-the-session [unit]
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
// spec: antigravity/nodes/removed-key-starts-no-later-agy [unit]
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

// spec: antigravity/models/unoffered-level-refuses-the-launch [unit]
#[test]
fn a_launch_whose_model_does_not_offer_the_asked_level_is_refused_before_any_host() {
    let slice = Slice::new(&default_account(), Access::Google);
    let agents = slice.domain.state().unwrap().agents.len();
    let mut options = LaunchOptions { provider: Provider::Antigravity, model: Some(MODEL.into()), effort: Some("xhigh".into()), selection: Some(selection(&default_account())), ..LaunchOptions::default() };
    if let Some(effective) = options.selection.as_mut().and_then(|selection| selection.effective.as_mut()) { effective.reasoning_effort = Some("xhigh".into()); }
    let refused = crate::sdk_owner::start(slice.domain.clone(), &slice.backend, Launch {
        task: TASK.into(), name: "Antigravity release notes".into(), directory: slice.worktree.display().to_string(),
        prompt: INPUT.into(), plugin: slice.plugin.clone(), options, model: None, account: default_account(),
    }).err().expect("the launch is refused");
    assert!(refused.why.contains("the model does not offer the xhigh thinking level"), "{}", refused.why);
    assert_eq!(slice.model.hosts_of(TASK).len(), 0, "no host started");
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
    let slice = Slice::new(&default_account(), Access::Google);
    slice.model.lack_system_prompt();
    slice.model.forget_sessions();
    let mut driver = slice.launch(&default_account());
    slice.drive_until(&mut driver, |slice, _| turns_started(slice) >= 1 && lifecycle(&*slice.domain).activity() != ActivityView::Working);
    let mut next = match event {
        Forgotten::HostDied => {
            slice.model.kill_native(host_process(&driver));
            until_host_ended(&mut driver);
            driver.replace_ended_host(&slice.backend, Some(&slice.plugin)).unwrap()
        }
        Forgotten::NewDaemonTookOver => {
            slice.model.kill_process(host_process(&driver));
            drop(driver);
            crate::sdk_owner::adopt(slice.domain.clone(), &slice.backend, TASK.into(), Some(&slice.plugin)).unwrap()
        }
    };
    slice.drive_until(&mut next, |slice, _| slice.model.prompts().len() >= 2);
    let sessions = slice.model.sessions();
    assert_eq!(sessions.len(), 2);
    assert_eq!(sessions[1]["tried_resume"], true, "the new host tried the stored session first");
    assert_eq!(sessions[1]["resumed"], false, "and opened a new one when agy refused it");
    let first = slice.model.prompts()[1].clone();
    let at = |part: &str| first.find(part).unwrap_or_else(|| panic!("the new session's first prompt lacks {part:?}: {first}"));
    let (instructions, handoff, input) = (at(NODE_GUIDE.trim()), at("Alondra task context"), at("Your turn ended without a result"));
    assert!(instructions < handoff && handoff < input, "instructions, handoff and input go in that order: {first}");
    assert!(first[handoff..input].contains(ANSWER), "the handoff carries what the node answered before: {first}");
    let records = task_folder(&slice).join("task-records.md");
    assert!(first[handoff..input].contains(&records.display().to_string()), "the handoff names the file of the task's records: {first}");
    assert!(std::fs::read_to_string(&records).unwrap().contains("Write the release notes"), "that file holds the task's records");
    next.stop().unwrap();
}

// spec: antigravity/sessions/a-session-agy-forgot-starts-with-the-handoff [unit]
#[test]
fn a_session_agy_forgot_after_its_host_died_starts_with_the_handoff() {
    a_session_agy_forgot_starts_with_the_handoff(Forgotten::HostDied);
}

// spec: antigravity/sessions/a-session-agy-forgot-starts-with-the-handoff [unit]
#[test]
fn a_session_agy_forgot_after_a_new_daemon_took_over_starts_with_the_handoff() {
    a_session_agy_forgot_starts_with_the_handoff(Forgotten::NewDaemonTookOver);
}

/// What the daemon and the host accept as a host's startup data.
const STARTUP_DATA_LIMIT: usize = alondra_foundation::HOST_STARTUP_DATA_LIMIT;

fn task_folder(slice: &Slice) -> PathBuf {
    slice.home.join("files/tasks").join(TASK)
}

/// The first prompt of the session agy opens after it forgot the one of a node that answered
/// `answer`, one message chunk per part, and the slice whose task's folder holds the files it names.
fn forgotten_session_first_prompt(request: &str, answer: &[&str]) -> (Slice, String) {
    let slice = Slice::with_request(&default_account(), Access::Google, request);
    slice.model.lack_system_prompt();
    slice.model.forget_sessions();
    slice.model.set_answer(answer);
    let mut driver = slice.launch(&default_account());
    slice.drive_until(&mut driver, |slice, _| turns_started(slice) >= 1 && lifecycle(&*slice.domain).activity() != ActivityView::Working);
    slice.model.kill_native(host_process(&driver));
    until_host_ended(&mut driver);
    let mut next = driver.replace_ended_host(&slice.backend, Some(&slice.plugin)).unwrap();
    slice.drive_until(&mut next, |slice, _| slice.model.prompts().len() >= 2);
    let first = slice.model.prompts()[1].clone();
    next.stop().unwrap();
    (slice, first)
}

// spec: antigravity/sessions/a-large-task-starts-after-agy-forgot [unit]
#[test]
fn a_task_with_a_long_history_starts_its_host_after_agy_forgot_its_session() {
    let line = "Every change of the year, one by one. ";
    let request = format!("Write the release notes. {}", line.repeat(600_000 / line.len() + 1));
    let draft = "The notes so far list each change in detail. ";
    let notes = draft.repeat(600_000 / draft.len() + 1);
    let (slice, first) = forgotten_session_first_prompt(&request, &[&notes, "END OF THE FIRST DRAFT"]);
    let handoff = &first[first.find("Alondra task context").unwrap()..first.find("Your turn ended without a result").unwrap()];
    assert!(handoff.len() < STARTUP_DATA_LIMIT, "the handoff fits the host's startup data: {} bytes", handoff.len());
    let records = std::fs::read_to_string(task_folder(&slice).join("task-records.md")).unwrap();
    assert!(records.contains(&request), "the file of the task's records holds all of its records");
    assert!(handoff.contains("END OF THE FIRST DRAFT") && handoff.len() < 3_000 * 3 + 4_096, "the handoff keeps only the end of the last answer: {} bytes", handoff.len());
}

// spec: antigravity/sessions/a-large-task-starts-after-agy-forgot [unit]
#[test]
fn an_answer_of_600_kb_in_one_chunk_is_kept_and_its_end_reaches_the_next_session() {
    let draft = "La versión \"final\" lista cada cambio:\n";
    let answer = format!("{}END OF THE ONLY CHUNK", draft.repeat(600_000 / draft.len() + 1));
    let (_slice, first) = forgotten_session_first_prompt("Write the release notes", &[&answer]);
    assert!(first.contains("END OF THE ONLY CHUNK"), "the next session gets the end of the node's last answer: {first}");
}

// spec: antigravity/sessions/the-handoff-files-are-private [unit]
#[test]
fn the_files_the_handoff_names_are_readable_only_by_the_macs_user() {
    use std::os::unix::fs::PermissionsExt;
    let (slice, first) = forgotten_session_first_prompt("Write the release notes", &["First draft of the notes written"]);
    let folder = task_folder(&slice);
    assert!(first.contains(&folder.join("task-records.md").display().to_string()), "{first}");
    assert!(folder.join("task-records.md").is_file(), "the records file is written before the host starts");
    assert_eq!(std::fs::metadata(&folder).unwrap().permissions().mode() & 0o777, 0o700);
}

fn account_state(domain: &DomainRuntime, account: &AccountId) -> alondra_core::accounts::AccountState {
    domain.state().unwrap().accounts.iter().find(|status| status.provider == Provider::Antigravity && status.id == *account).unwrap().state
}

fn tools_card(domain: &DomainRuntime) -> Option<InteractionId> {
    crate::sdk_owner::fixtures::open_card(domain, alondra_domain_model::TOOLS_BLOCKED_PREFIX).map(|card| card.id)
}

fn turn_ended(domain: &DomainRuntime, turns: usize) -> bool {
    domain.read().state().lifecycle_journal[&TaskId::from(TASK)].iter().filter(|record| matches!(record, LifecycleRecord::TurnStarted { .. })).count() >= turns && lifecycle(domain).activity() != ActivityView::Working
}

// spec: antigravity/nodes/blocked-tools-hold-the-task-and-the-account [unit]
// spec: antigravity/nodes/trying-again-gives-the-account-back [unit]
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

// spec: antigravity/nodes/late-notice-lifts-the-hold [unit]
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

// spec: antigravity/nodes/notice-survives-a-restart [unit]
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

/// Google refuses the account's key during a turn: the task waits on the sign-in card, and once
/// another key is saved and the user presses «I signed in», a new agy gets that key.
// spec: antigravity/signed-out/a-key-refused-during-a-turn-holds-the-task [unit]
// spec: antigravity/signed-out/new-key-lets-the-task-go-on [unit]
#[test]
fn a_task_whose_key_google_refused_goes_on_in_a_new_agy_with_the_next_key() {
    const NEXT: &str = "AIza-fixture-key-google-takes";
    let slice = Slice::new(&studio(), Access::ApiKey);
    let account = AccountKey::new(Provider::Antigravity, studio());
    slice.model.set_turns(Turns::KeyRefusedUnless(NEXT));
    let mut driver = slice.launch(&studio());
    let held = |slice: &Slice| slice.domain.state().unwrap().claude_held().into_iter().map(|held| held.hold).collect::<Vec<_>>();
    slice.drive_until(&mut driver, |slice, _| !held(slice).is_empty());
    assert_eq!(held(&slice), [alondra_domain_model::ProviderHold::SignedOut]);
    assert_eq!(account_state(&slice.domain, &studio()), alondra_core::accounts::AccountState::SignedOut);
    let secret = alondra_core::antigravity_account::Secret::new(NEXT.into());
    alondra_daemon_engine::accounts::set_credential_authorized(&*slice.domain, &slice.home, &user(), &account, Some(secret), || Ok(())).unwrap();
    let state = slice.domain.state().unwrap();
    let mut accounts = state.accounts.clone();
    for status in &mut accounts { status.state = alondra_core::accounts::AccountState::SignedIn; }
    slice.run(&system(), "the-new-key-checks", Command::RecordAccounts { accounts, reserve: state.account_reserve });
    let card = slice.domain.state().unwrap().claude_held()[0].card.clone();
    crate::sdk_owner::fixtures::answer(&slice.domain, &card, alondra_domain_model::SIGNED_IN);
    slice.drive_until(&mut driver, |_, driver| driver.host_to_replace());
    let mut next = driver.replace_ended_host(&slice.backend, Some(&slice.plugin)).unwrap();
    slice.drive_until(&mut next, |slice, _| turn_ended(&slice.domain, 2));
    let keys: Vec<Value> = slice.model.starts().iter().map(|start| start["gemini_key_sha256"].clone()).collect();
    assert_eq!(keys, [key_digest(KEY), key_digest(NEXT)], "the new agy got the new key");
    assert!(held(&slice).is_empty());
    assert_eq!(account_state(&slice.domain, &studio()), alondra_core::accounts::AccountState::SignedIn);
    next.stop().unwrap();
}

/// The quota of the task's model runs out during its turn: only its pool is spent.
// spec: antigravity/usage/used-up-quota-holds-the-group [unit]
// spec: antigravity/usage/one-spent-group-never-holds-the-account [unit]
#[test]
fn a_quota_used_up_during_a_turn_spends_only_the_pool_of_its_model() {
    use alondra_core::usage::{Share, UsageReading, WindowKind, WindowReading};
    let slice = Slice::new(&default_account(), Access::Google);
    slice.model.set_turns(Turns::QuotaSpent { resets_at: 4_102_444_800 });
    let pool = |model: &str| WindowReading { kind: WindowKind::Other(format!("{}requests:{model}", alondra_core::antigravity_account::WINDOW_PREFIX)),
        used: Share::of(0.3), resets_at: None, exhausted: false, models: vec![format!("{model}-high")] };
    let now = alondra_core::now_millis();
    slice.run(&system(), "usage", Command::RecordAccountUsage { provider: Provider::Antigravity, account: default_account(), at: now, day: "2026-12-25".into(),
        reading: UsageReading { plan: None, complete: true, windows: vec![pool(MODEL), pool("gemini-4-neon")] } });
    let mut driver = slice.launch(&default_account());
    slice.drive_until(&mut driver, |slice, _| !slice.domain.state().unwrap().claude_held().is_empty());
    let state = slice.domain.state().unwrap();
    let usage = state.account_usage.iter().find(|usage| usage.provider == Provider::Antigravity).unwrap();
    let spent: Vec<&str> = usage.windows.iter().filter(|window| window.reading.spent(now)).flat_map(|window| &window.reading.models).map(String::as_str).collect();
    assert_eq!(spent, [format!("{MODEL}-high")], "the other group keeps its room");
    assert!(!usage.plan_exhausted(now), "the account is not out of quota as a whole");
    let held = &state.claude_held()[0];
    assert_eq!((held.hold, held.pool.as_ref()), (alondra_domain_model::ProviderHold::Usage, Some(&pool(MODEL).kind)));
    assert_eq!(state.usage_resets_by_task(now), std::collections::BTreeMap::from([(TaskId::from(TASK), 4_102_444_800_000)]), "it waits for that pool's reset");
    driver.stop().unwrap();
}
