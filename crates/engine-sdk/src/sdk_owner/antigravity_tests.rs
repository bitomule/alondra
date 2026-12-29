// implements: antigravity-nodes
//! A node on Antigravity, with every Antigravity host played by the Antigravity host model: launch,
//! the key of an API key account, interrupt, stop, adoption by a new daemon, a host replaced after
//! it ended, and a key removed while the node runs.
#[path = "antigravity_fixtures.rs"]
mod fixtures;
#[path = "antigravity_tests/antigravity_keys_tests.rs"]
mod antigravity_keys_tests;
#[path = "antigravity_tests/antigravity_nodes_tests.rs"]
mod antigravity_nodes_tests;
#[path = "antigravity_tests/antigravity_sessions_tests.rs"]
mod antigravity_sessions_tests;
#[path = "antigravity_tests/antigravity_usage_tests.rs"]
mod antigravity_usage_tests;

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

fn key_digest(key: &str) -> serde_json::Value {
    use sha2::Digest as _;
    serde_json::Value::String(sha2::Sha256::digest(key.as_bytes()).iter().map(|byte| format!("{byte:02x}")).collect())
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

fn account_state(domain: &DomainRuntime, account: &AccountId) -> alondra_core::accounts::AccountState {
    domain.state().unwrap().accounts.iter().find(|status| status.provider == Provider::Antigravity && status.id == *account).unwrap().state
}

fn tools_card(domain: &DomainRuntime) -> Option<InteractionId> {
    crate::sdk_owner::fixtures::open_card(domain, alondra_domain_model::TOOLS_BLOCKED_PREFIX).map(|card| card.id)
}

fn turn_ended(domain: &DomainRuntime, turns: usize) -> bool {
    domain.read().state().lifecycle_journal[&TaskId::from(TASK)].iter().filter(|record| matches!(record, LifecycleRecord::TurnStarted { .. })).count() >= turns && lifecycle(domain).activity() != ActivityView::Working
}
