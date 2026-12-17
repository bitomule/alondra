//! A node on Antigravity, with every Antigravity host played by the Antigravity host model: launch,
//! the key of an API key account, interrupt, stop, adoption by a new daemon, a host replaced after
//! it ended, and a key removed while the node runs.
#[path = "antigravity_fixtures.rs"]
mod fixtures;

use alondra_antigravity_host_model::{ACP_SESSION, ANSWER, Turns};
use alondra_core::accounts::{AccountId, AccountKey, Provider};
use alondra_core::antigravity_account::Access;
use alondra_domain::ActivityView;
use alondra_domain_model::{Command, LifecycleRecord, TaskId};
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
fn until_host_ended(driver: &mut crate::sdk_owner::Driver) {
    let error = loop {
        if let Err(error) = driver.observe() { break error; }
    };
    assert!(driver.host_to_replace(), "the host that ended is replaced: {error}");
}

fn turns_started(slice: &Slice) -> usize {
    slice.domain.read().state().lifecycle_journal[&TaskId::from(TASK)].iter().filter(|record| matches!(record, LifecycleRecord::TurnStarted { .. })).count()
}

// spec: antigravity.nodes/turn-through-host-and-agy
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
    assert!(opened["instructions"].as_str().is_some_and(|text| text.contains("Alondra task node")), "the node's instructions open the session: {opened}");
    assert_eq!(opened["mcp_servers"][0]["name"], "alondra", "the node reaches Alondra through its MCP server");
    assert_eq!(opened["thinking_level"], "high", "the task's effort is the session's thinking level");
    let prompts = slice.model.prompts();
    assert_eq!(prompts.iter().filter(|prompt| *prompt == INPUT).count(), 1, "the input is offered once: {prompts:?}");
    let answers = slice.fed(driver.agent());
    assert!(answers.iter().any(|said| said.contains(ANSWER)), "what the host answered is the node's answer: {answers:?}");
    driver.stop().unwrap();
}

/// An API key reaches the host only as the path of its account's key file: nothing the daemon
/// sends holds it, and no file but that one under Alondra's home.
// spec: antigravity.nodes/key-reaches-only-its-agy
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

// spec: antigravity.nodes/interrupt-cancels-the-prompt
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

// spec: antigravity.nodes/force-stop-ends-host-and-agy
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

// spec: antigravity.nodes/restarted-daemon-adopts-the-host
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

// spec: antigravity.nodes/dead-agy-resumes-the-session
#[test]
fn a_node_whose_host_ended_mid_turn_goes_on_with_a_new_host() {
    let (slice, mut driver) = working(&default_account(), Access::Google);
    slice.model.kill_process(host_process(&driver));
    until_host_ended(&mut driver);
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
// spec: antigravity.nodes/removed-key-starts-no-later-agy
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

// spec: antigravity.models/unoffered-level-refuses-the-launch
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
    let (instructions, handoff, input) = (at("You are an Alondra task node"), at("Alondra task context (public records)"), at("Your turn ended without a result"));
    assert!(instructions < handoff && handoff < input, "instructions, handoff and input go in that order: {first}");
    assert!(first[handoff..input].contains(ANSWER), "the handoff carries what the node answered before: {first}");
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
