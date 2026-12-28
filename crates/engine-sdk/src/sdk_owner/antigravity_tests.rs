// implements: antigravity
//! A node on Antigravity through the release's Antigravity host and the fake `agy` of the host's
//! own tests: launch, input, interrupt, force stop, adoption by a new daemon and resume after the
//! host ended.
use super::*;
use crate::sdk_owner::fixtures::antigravity::*;
use crate::sdk_owner::fixtures::antigravity::launch;
use alondra_core::antigravity_account::Access;

#[path = "antigravity_tests/antigravity_keys_tests.rs"]
mod antigravity_keys_tests;
#[path = "antigravity_tests/antigravity_nodes_tests.rs"]
mod antigravity_nodes_tests;
#[path = "antigravity_tests/antigravity_sessions_tests.rs"]
mod antigravity_sessions_tests;
#[path = "antigravity_tests/antigravity_usage_tests.rs"]
mod antigravity_usage_tests;

fn default_account() -> AccountId { AccountId::default_account() }

fn hold() -> serde_json::Value { serde_json::json!([[{"message": "Working on it"}, {"hold": {}}]]) }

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

/// What the daemon and the host accept as a host's startup data.
const STARTUP_DATA_LIMIT: usize = alondra_foundation::HOST_STARTUP_DATA_LIMIT;

fn key_digest(key: &str) -> serde_json::Value {
    use sha2::Digest as _;
    serde_json::Value::String(sha2::Sha256::digest(key.as_bytes()).iter().map(|byte| format!("{byte:02x}")).collect())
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
