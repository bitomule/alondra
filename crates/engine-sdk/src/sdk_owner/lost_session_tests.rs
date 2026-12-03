//! A task whose saved conversation is gone goes on in a new session of the same provider, account
//! and model, from the task's records, and never in a host that resumes the lost one.
use super::*;
use super::super::lost_session::{self as decision, Card, Next, Proof};
use crate::domain_runtime::DomainRuntime;
use crate::sdk_owner::step_fixtures::release::{enable, gate_look, tell};
use alondra_provider_claude::capabilities;

const RECORDS: &str = "task-records.md";

/// A model selection of Claude's fixture catalog, as a launch records it.
fn claude_selection() -> alondra_core::model_selection::TaskSelection {
    use alondra_core::model_selection::*;
    let key = ModelKey { provider: Provider::Claude, model: "claude-fixture".into() };
    let mut selection = TaskSelection::automatic(ModelProfile::General);
    selection.request_model(Some(key.clone()));
    selection.effective = Some(ModelSelection { model: key, reasoning_effort: Some("high".into()), catalog_revision: "claude-catalog-1".into() });
    selection.account = Some(AccountKey::native(Provider::Claude));
    selection.native_tool_denials = Some(vec![]);
    selection
}

/// The task's node, launched on Claude's fixture model, works in its first turn: its session and
/// its driver.
fn working(slice: &Slice) -> (String, Driver) {
    enable(slice);
    claude_ready(slice);
    let mut driver = start_bound(slice.domain.clone(), &slice.backend, Launch {
        task: TASK.into(), name: "Release notes".into(), directory: slice.worktree.to_str().unwrap().into(), prompt: "consume-and-hold".into(), plugin: slice.plugin.clone(),
        options: LaunchOptions { provider: Provider::Claude, model: Some("claude-fixture".into()), effort: Some("high".into()), selection: Some(claude_selection()), ..LaunchOptions::default() },
        model: None, account: AccountId::default_account(),
    }, capabilities(), None, None).unwrap();
    slice.until_working(&mut driver);
    let session = slice.starts().last().unwrap()["session"].as_str().unwrap().to_owned();
    (session, driver)
}

fn transcript(slice: &Slice, session: &str) -> Option<std::path::PathBuf> {
    alondra_engine_ports::claude_history::transcript(&slice.backend.native_environment, session, &slice.worktree)
}

/// Claude Code no longer keeps the transcript of any session of the task.
fn lose_conversation(slice: &Slice, session: &str) {
    assert!(transcript(slice, session).is_some(), "the session had its transcript");
    slice.hosts.model().lose_conversation(TASK);
    assert!(transcript(slice, session).is_none());
}

/// The driver's host ends, and the driver reads it to its end.
fn host_ends(slice: &Slice, driver: &mut Driver) {
    slice.kill_host(driver);
    while driver.observe().is_ok() {}
    assert!(driver.host_to_replace(), "the owner saw its host close");
}

fn steps(database: &std::path::Path) -> Vec<(String, String)> {
    let observer = rusqlite::Connection::open(database).unwrap();
    let mut statement = observer.prepare("SELECT transition_id, phase FROM provider_transition_steps WHERE task_id=?1 ORDER BY sequence").unwrap();
    statement.query_map([TASK], |row| Ok((row.get(0)?, row.get(1)?))).unwrap().map(Result::unwrap).collect()
}

/// The lost conversations' changes of session requested for the task.
fn lost_changes(database: &std::path::Path) -> Vec<String> {
    steps(database).into_iter().filter(|(id, phase)| id.starts_with("lost-") && phase == "requested").map(|(id, _)| id).collect()
}

fn runtime(domain: &Arc<DomainRuntime>) -> Arc<dyn alondra_engine_ports::Runtime> {
    domain.clone()
}

/// Looks at the task's change of session after every change of the domain, as the daemon's loop
/// does, until a prompt that ends with `text` reached Claude, with no change left open.
async fn until_taken(slice: &Slice, domain: &Arc<DomainRuntime>, text: &str) {
    let task = TaskId::from(TASK);
    let mut changed = domain.subscribe();
    let reached = async {
        loop {
            let open = domain.store.lock_or_exit("the domain store").provider_transition(&task).unwrap().is_some();
            let pending = domain.state().unwrap().tasks[&task].pending_selection.is_some();
            if !open && !pending && slice.prompts().iter().any(|prompt| prompt.ends_with(text)) { break }
            if let Some(lost) = open_card(domain, alondra_domain_model::HOST_LOST_PREFIX) {
                panic!("{text:?} never reached Claude, its host was lost: {:?}; steps {:?}", lost.body, steps(&slice.database));
            }
            if open {
                match crate::provider_transition::advance(&runtime(domain), &task).await {
                    Ok(_) => {}
                    Err(error) if error.code == "selection_transition" => {}
                    Err(error) => panic!("advancing the change of session: {error:?} after {:?}", steps(&slice.database)),
                }
            }
            let _ = tokio::time::timeout(std::time::Duration::from_millis(100), changed.changed()).await;
        }
    };
    if tokio::time::timeout(std::time::Duration::from_secs(60), reached).await.is_err() {
        let lifecycle = Slice::lifecycle(&**domain);
        panic!("{text:?} never reached Claude: {:?}, steps {:?}, pending {:?}, activity {:?}, cards {:?}, held {:?}", slice.prompts(), steps(&slice.database),
            lifecycle.pending_inputs(), lifecycle.activity(), lifecycle.cards(), lifecycle.held_by_pause());
    }
}

fn user_cards(domain: &DomainRuntime) -> Vec<String> {
    let state = domain.state().unwrap();
    state.interactions.values().filter(|card| state.open(card) && card.recipient == Recipient::User && card.scope == (Scope::Task { task_id: TASK.into() }))
        .map(|card| card.id.0.clone()).collect()
}

fn times(prompts: &[String], text: &str) -> usize {
    prompts.iter().filter(|prompt| prompt.contains(text)).count()
}

fn failed(attempt: u32, at: i64, card: Card) -> decision::Failed {
    decision::Failed { transition: "lost-1".into(), attempt, at: Some(at), reason: "its new host could not start".into(), card }
}

// spec: session-recovery.boundary/reaches-nothing-outside
#[test]
fn the_decision_reaches_no_program_network_or_thread() {
    let source = include_str!("lost_session.rs");
    for reach in ["std::process", "std::net", "std::thread"] {
        assert!(!source.contains(reach), "the decision uses {reach}");
    }
}

// spec: session-recovery.boundary/depends-on-no-component
#[test]
fn the_decision_uses_nothing_of_another_crate() {
    let source = include_str!("lost_session.rs");
    let imports: Vec<&str> = source.lines().filter(|line| line.trim_start().starts_with("use ")).collect();
    assert!(imports.is_empty(), "the decision imports {imports:?}");
}

// spec: session-recovery.lost-conversation/present-conversation-retries-as-before
// spec: session-recovery.lost-conversation/unknown-resumes-as-before
#[test]
fn a_conversation_that_is_there_or_cannot_be_told_resumes_whatever_was_tried_before() {
    for proof in [Proof::Kept, Proof::Unknown] {
        assert_eq!(decision::next(proof, None, 0), Next::Resume);
        assert_eq!(decision::next(proof, Some(&failed(2, 0, Card::None)), 0), Next::Resume);
    }
}

// spec: session-recovery.lost-conversation/lost-starts-new-session
// spec: session-recovery.lost-conversation/lost-again-later
#[test]
fn a_lost_conversation_goes_on_in_a_first_new_session_when_none_failed_since_one_took_its_input() {
    assert_eq!(decision::next(Proof::Gone, None, 0), Next::NewSession { attempt: 1 });
}

// spec: session-recovery.lost-conversation/second-start-after-a-wait
#[test]
fn the_second_new_session_starts_no_sooner_than_ten_seconds_after_the_first_failed() {
    let at = 1_000_000;
    assert_eq!(decision::next(Proof::Gone, Some(&failed(1, at, Card::None)), at), Next::WaitUntil { at: at + 10_000 });
    assert_eq!(decision::next(Proof::Gone, Some(&failed(1, at, Card::None)), at + 9_999), Next::WaitUntil { at: at + 10_000 });
    assert_eq!(decision::next(Proof::Gone, Some(&failed(1, at, Card::None)), at + 10_000), Next::NewSession { attempt: 2 });
}

// spec: session-recovery.lost-conversation/card-after-two-failed-starts
// spec: session-recovery.lost-conversation/try-again-starts-new-session
#[test]
fn two_new_sessions_that_did_not_start_wait_on_the_card_until_the_user_tries_again() {
    let card = Next::Card { transition: "lost-1".into(), reason: "its new host could not start".into() };
    assert_eq!(decision::next(Proof::Gone, Some(&failed(2, 0, Card::None)), i64::MAX), card);
    assert_eq!(decision::next(Proof::Gone, Some(&failed(2, 0, Card::Open)), i64::MAX), card, "no third new session while the card is open");
    assert_eq!(decision::next(Proof::Gone, Some(&failed(2, 0, Card::TriedAgain)), 0), Next::NewSession { attempt: 1 });
}

// spec: session-recovery.lost-conversation/lost-starts-new-session
// spec: session-recovery.lost-conversation/no-host-resumes-a-lost-conversation
// spec: session-recovery.lost-conversation/worktree-kept
#[tokio::test(flavor = "multi_thread")]
async fn a_lost_conversation_starts_no_host_that_resumes_it_and_goes_on_in_one_new_session_from_its_records() {
    let slice = Slice::new();
    let (session, mut driver) = working(&slice);
    std::fs::write(slice.worktree.join("notes.txt"), "draft").unwrap();
    lose_conversation(&slice, &session);
    host_ends(&slice, &mut driver);
    let replaced = driver.replace_ended_host(&slice.backend, Some(&slice.plugin));
    let goes_on = replaced.err().expect("no host takes the place of the ended one");
    assert!(goes_on.goes_on(), "nothing failed: {}", goes_on.why);
    assert_eq!(slice.starts().len(), 1, "no host was started to resume the lost session");
    assert_eq!(lost_changes(&slice.database).len(), 1);
    assert!(user_cards(&slice.domain).is_empty(), "{:?}", user_cards(&slice.domain));

    tell(&slice, TASK, "Run the failing test again").await;
    until_taken(&slice, &slice.domain, "Run the failing test again").await;
    let starts = slice.starts();
    assert_eq!(starts.len(), 2, "one new session: {starts:?}");
    assert_ne!(starts[1]["session"].as_str(), Some(session.as_str()));
    assert!(starts[1]["resume"].is_null(), "the new session resumes nothing: {starts:?}");
    let prompts = slice.prompts();
    let records = slice.domain.home().join("files/tasks").join(TASK).join(RECORDS);
    assert!(records.exists(), "the task's records are written to its folder");
    let first = prompts.iter().find(|prompt| prompt.contains(records.to_str().unwrap())).unwrap_or_else(|| panic!("the first input names the task's records: {prompts:?}"));
    assert!(first.contains("`git status`"), "the first input asks to look at the uncommitted work first: {first}");
    assert!(first.contains(slice.worktree.to_str().unwrap()), "the first input names the worktree: {first}");
    assert_eq!(times(&prompts, "Run the failing test again"), 1, "{prompts:?}");
    assert!(user_cards(&slice.domain).is_empty(), "no card is raised: {:?}", user_cards(&slice.domain));
    assert_eq!(std::fs::read_to_string(slice.worktree.join("notes.txt")).unwrap(), "draft", "the worktree is kept");
    assert_eq!(lost_changes(&slice.database).len(), 1);
    slice.domain.stop_sdk_owners();
}

// spec: session-recovery.lost-conversation/present-conversation-retries-as-before
#[tokio::test(flavor = "multi_thread")]
async fn a_host_that_ends_while_its_conversation_is_there_is_replaced_by_one_that_resumes_it() {
    let slice = Slice::new();
    let (session, mut driver) = working(&slice);
    host_ends(&slice, &mut driver);
    let resumed = driver.replace_ended_host(&slice.backend, Some(&slice.plugin)).unwrap();
    assert!(lost_changes(&slice.database).is_empty(), "no new session is started");
    slice.domain.add_sdk_owner(Owner::spawn(resumed));
    tell(&slice, TASK, "Go on").await;
    until_taken(&slice, &slice.domain, "Go on").await;
    let starts = slice.starts();
    assert_eq!(starts.last().unwrap()["resume"].as_str(), Some(session.as_str()), "the same session resumes: {starts:?}");
    assert!(lost_changes(&slice.database).is_empty());
    slice.domain.stop_sdk_owners();
}

// spec: session-recovery.lost-conversation/unknown-resumes-as-before
#[tokio::test(flavor = "multi_thread")]
async fn a_transcript_that_cannot_be_looked_for_leaves_the_session_to_resume() {
    use std::os::unix::fs::PermissionsExt;
    let slice = Slice::new();
    let (session, mut driver) = working(&slice);
    let bucket = transcript(&slice, &session).unwrap().parent().unwrap().to_path_buf();
    host_ends(&slice, &mut driver);
    std::fs::set_permissions(&bucket, std::fs::Permissions::from_mode(0o000)).unwrap();
    let replaced = driver.replace_ended_host(&slice.backend, Some(&slice.plugin));
    std::fs::set_permissions(&bucket, std::fs::Permissions::from_mode(0o700)).unwrap();
    let resumed = replaced.unwrap();
    assert!(lost_changes(&slice.database).is_empty(), "no new session is started");
    slice.domain.add_sdk_owner(Owner::spawn(resumed));
    tell(&slice, TASK, "Go on").await;
    until_taken(&slice, &slice.domain, "Go on").await;
    assert_eq!(slice.starts().last().unwrap()["resume"].as_str(), Some(session.as_str()));
    slice.domain.stop_sdk_owners();
}

// spec: session-recovery.lost-conversation/refused-input-reaches-new-session
// spec: session-recovery.lost-conversation/two-takeovers-one-session
#[tokio::test(flavor = "multi_thread")]
async fn the_input_the_old_host_was_handed_and_a_second_takeover_both_go_to_the_one_new_session() {
    let slice = Slice::new();
    let (session, mut driver) = working(&slice);
    lose_conversation(&slice, &session);
    crate::domain_messages::tell_sdk_node(&*slice.domain, &TASK.into(), crate::node_push::ALONDRA, "Use cents, not floats", "tell-cents", false).unwrap();
    host_ends(&slice, &mut driver);
    let first = driver.replace_ended_host(&slice.backend, Some(&slice.plugin)).err().unwrap();
    assert!(first.goes_on(), "{}", first.why);
    let second = adopt(slice.domain.clone(), &slice.backend, TASK.into(), Some(&slice.plugin)).err().expect("the gate's takeover starts no host");
    assert!(second.goes_on(), "{}", second.why);
    assert_eq!(lost_changes(&slice.database).len(), 1, "one new session for both takeovers");
    gate_look(&slice).await;
    until_taken(&slice, &slice.domain, "Use cents, not floats").await;
    let prompts = slice.prompts();
    assert_eq!(times(&prompts, "Use cents, not floats"), 1, "{prompts:?}");
    assert_eq!(slice.starts().len(), 2, "{:?}", slice.starts());
    assert!(slice.starts().iter().all(|start| start["resume"].as_str() != Some(session.as_str())), "the old session gets no input");
    slice.domain.stop_sdk_owners();
}

// spec: session-recovery.lost-conversation/restart-midway-one-session
#[tokio::test(flavor = "multi_thread")]
async fn a_restart_before_the_new_session_took_its_input_leaves_exactly_one() {
    let slice = Slice::new();
    let (session, mut driver) = working(&slice);
    lose_conversation(&slice, &session);
    host_ends(&slice, &mut driver);
    assert!(driver.replace_ended_host(&slice.backend, Some(&slice.plugin)).err().unwrap().goes_on());
    slice.domain.crash_sdk_owners();
    let restarted = slice.restart();
    restarted.enable_sdk(slice.backend.clone());
    crate::sdk_owner::adopt_all(&runtime(&restarted), &slice.backend);
    assert_eq!(slice.starts().len(), 1, "the restart resumes nothing");
    crate::domain_messages::tell_sdk_node(&*restarted, &TASK.into(), crate::node_push::ALONDRA, "Run the failing test again", "tell-after-restart", false).unwrap();
    until_taken(&slice, &restarted, "Run the failing test again").await;
    assert_eq!(slice.starts().len(), 2, "exactly one new session: {:?}", slice.starts());
    assert_eq!(times(&slice.prompts(), "Run the failing test again"), 1);
    assert_eq!(lost_changes(&slice.database).len(), 1);
    restarted.stop_sdk_owners();
}

// spec: session-recovery.lost-conversation/second-start-after-a-wait
// The first new session was admitted and its host could not start, so it left no host to fence: the
// second goes on from the end of the host whose conversation was lost, and starts.
#[tokio::test(flavor = "multi_thread")]
async fn the_second_new_session_goes_on_from_the_lost_host_when_the_first_one_never_started() {
    let slice = Slice::new();
    let (session, mut driver) = working(&slice);
    lose_conversation(&slice, &session);
    host_ends(&slice, &mut driver);
    let lost = driver.worker.state_directory().to_path_buf();
    drop(driver);
    slice.hosts.hosts.set_unstartable(true);
    assert!(adopt(slice.domain.clone(), &slice.backend, TASK.into(), Some(&slice.plugin)).err().unwrap().goes_on());
    let error = crate::provider_transition::advance(&runtime(&slice.domain), &TASK.into()).await.expect_err("the first new session's host cannot start");
    crate::provider_transition::abort(&*slice.domain, &TASK.into(), &error.message, false, false).unwrap();
    let first = crate::provider_transition::lost_failed(&*slice.domain, &TASK.into()).expect("the first new session did not start");
    assert_eq!(first.source, lost);
    assert_eq!(steps(&slice.database).iter().filter(|(_, phase)| phase == "target_admitted").count(), 1, "{:?}", steps(&slice.database));

    slice.hosts.hosts.set_unstartable(false);
    let scope = AuthorityScope::new(slice.domain.state().unwrap().data_epoch.clone()).unwrap();
    slice.domain.own(scope, |owner| crate::provider_transition::request_lost(owner, &TASK.into(), first.source.clone(), 2)).unwrap();
    let second = crate::provider_transition::advance(&runtime(&slice.domain), &TASK.into()).await;
    assert!(matches!(second, Ok(crate::domain_store::provider_transition::Phase::TargetAdmitted)), "the second new session is fenced by the lost host's end: {second:?}");
    tell(&slice, TASK, "Run the failing test again").await;
    until_taken(&slice, &slice.domain, "Run the failing test again").await;
    assert_eq!(lost_changes(&slice.database).len(), 2);
    assert!(slice.starts().iter().all(|start| start["resume"].as_str() != Some(session.as_str())), "{:?}", slice.starts());
    assert!(user_cards(&slice.domain).is_empty(), "{:?}", user_cards(&slice.domain));
    slice.domain.stop_sdk_owners();
}

/// The task's last two new sessions did not start, the last because `reason`: as the change of
/// session leaves them, aborted.
fn two_new_sessions_did_not_start(slice: &Slice, reason: &str) {
    let host_directory = {
        let state = slice.domain.state().unwrap();
        let instance = state.lifecycle_of(&TaskId::from(TASK)).unwrap().execution().unwrap().instance().as_str().to_owned();
        slice.backend.state_root.join(instance)
    };
    let scope = AuthorityScope::new(slice.domain.state().unwrap().data_epoch.clone()).unwrap();
    slice.domain.own(scope, |owner| crate::provider_transition::request_lost(owner, &TASK.into(), host_directory, 2)).unwrap();
    crate::provider_transition::abort(&*slice.domain, &TASK.into(), reason, false, false).unwrap();
}

// spec: session-recovery.lost-conversation/card-after-two-failed-starts
// spec: session-recovery.lost-conversation/try-again-starts-new-session
#[tokio::test(flavor = "multi_thread")]
async fn two_new_sessions_that_did_not_start_leave_one_card_and_trying_again_starts_another() {
    let slice = Slice::new();
    let (session, mut driver) = working(&slice);
    lose_conversation(&slice, &session);
    host_ends(&slice, &mut driver);
    drop(driver);
    two_new_sessions_did_not_start(&slice, "its new host could not start");
    let stopped = adopt(slice.domain.clone(), &slice.backend, TASK.into(), Some(&slice.plugin)).err().unwrap();
    assert!(!stopped.goes_on());
    not_taken(&*slice.domain, &TASK.into(), stopped);
    let card = open_card(&slice.domain, alondra_domain_model::HOST_LOST_PREFIX).expect("the task waits on its card");
    assert_eq!(card.body, "Its saved conversation was gone and two new sessions did not start: its new host could not start");
    assert_eq!(card.card.title.as_deref(), Some("“Write the release notes” stopped: Alondra could not resume its session"));
    assert!(matches!(&card.system_card, Some(SystemCard::HostLost { lost_conversation: Some(lost), .. }) if lost.reason == "its new host could not start"));
    let again = adopt(slice.domain.clone(), &slice.backend, TASK.into(), Some(&slice.plugin)).err().unwrap();
    not_taken(&*slice.domain, &TASK.into(), again);
    assert_eq!(user_cards(&slice.domain), vec![card.id.0.clone()], "one card");
    assert_eq!(lost_changes(&slice.database).len(), 1, "no third new session starts while the card is open");

    answer(&slice.domain, &card.id, alondra_domain_model::RETAKE);
    slice.domain.join_retakes();
    assert_eq!(lost_changes(&slice.database).len(), 2, "trying again starts another new session");
    tell(&slice, TASK, "Run the failing test again").await;
    until_taken(&slice, &slice.domain, "Run the failing test again").await;
    assert!(slice.starts().iter().all(|start| start["resume"].as_str() != Some(session.as_str())), "the lost session is never resumed: {:?}", slice.starts());
    assert!(user_cards(&slice.domain).is_empty(), "{:?}", user_cards(&slice.domain));
    slice.domain.stop_sdk_owners();
}

// spec: session-recovery.lost-conversation/stored-card-try-again
#[tokio::test(flavor = "multi_thread")]
async fn a_card_an_earlier_version_left_open_starts_a_new_session_when_tried_again() {
    let slice = Slice::new();
    let (session, mut driver) = working(&slice);
    host_ends(&slice, &mut driver);
    drop(driver);
    slice.run(&system(), "lost-before", Command::RecordHostLost { task_id: TASK.into(), reason: "its new host stopped before it could take the task's next message".into(), quiet: false, signed_out: false, node: None, lost_conversation: None });
    crate::domain_messages::tell_sdk_node(&*slice.domain, &TASK.into(), crate::node_push::ALONDRA, "Run the failing test again", "tell-waiting", false).unwrap();
    lose_conversation(&slice, &session);
    let card = open_card(&slice.domain, alondra_domain_model::HOST_LOST_PREFIX).expect("the card the earlier version left");
    answer(&slice.domain, &card.id, alondra_domain_model::RETAKE);
    slice.domain.join_retakes();
    assert_eq!(lost_changes(&slice.database).len(), 1, "trying again starts a new session");
    assert_eq!(slice.starts().len(), 1, "no host resumes the lost session");
    gate_look(&slice).await;
    until_taken(&slice, &slice.domain, "Run the failing test again").await;
    assert_eq!(times(&slice.prompts(), "Run the failing test again"), 1, "{:?}", slice.prompts());
    assert!(slice.starts().iter().all(|start| start["resume"].as_str() != Some(session.as_str())));
    slice.domain.stop_sdk_owners();
}

// spec: session-recovery.lost-conversation/lost-again-later
#[tokio::test(flavor = "multi_thread")]
async fn a_new_session_that_worked_and_loses_its_conversation_goes_on_in_another() {
    let slice = Slice::new();
    let (session, mut driver) = working(&slice);
    lose_conversation(&slice, &session);
    host_ends(&slice, &mut driver);
    assert!(driver.replace_ended_host(&slice.backend, Some(&slice.plugin)).err().unwrap().goes_on());
    tell(&slice, TASK, "First").await;
    until_taken(&slice, &slice.domain, "First").await;
    let second = slice.starts().last().unwrap()["session"].as_str().unwrap().to_owned();
    slice.hosts.model().lose_conversation(TASK);
    assert!(transcript(&slice, &second).is_none());
    slice.hosts.model().kill(TASK);
    let ended = async { while slice.domain.owns_sdk_host(&slice.domain.state().unwrap().tasks[&TaskId::from(TASK)].agent_id.clone().unwrap()) { tokio::task::yield_now().await } };
    tokio::time::timeout(std::time::Duration::from_secs(60), ended).await.expect("the new session's owner sees its host end");
    tell(&slice, TASK, "Second").await;
    until_taken(&slice, &slice.domain, "Second").await;
    assert_eq!(lost_changes(&slice.database).len(), 2, "another new session");
    assert_eq!(slice.starts().len(), 3, "{:?}", slice.starts());
    assert!(user_cards(&slice.domain).is_empty(), "no card: {:?}", user_cards(&slice.domain));
    slice.domain.stop_sdk_owners();
}

// spec: session-recovery.lost-conversation/staged-task-keeps-role
#[tokio::test(flavor = "multi_thread")]
async fn a_task_in_stages_keeps_the_role_it_was_in_in_its_new_session() {
    use alondra_core::model_selection::{ModelKey, ModelProfile, TaskSelection};
    let slice = Slice::new();
    let mut chosen = TaskSelection::automatic(ModelProfile::General);
    chosen.request_model(Some(ModelKey { provider: Provider::Claude, model: "claude-fixture".into() }));
    chosen.account = Some(AccountKey::native(Provider::Claude));
    slice.run(&system(), "stages", Command::RecordTaskStages {
        task_id: TASK.into(), staged: true, reason: "It changes the release flow".into(), selections: TaskStages::role_selections(&chosen),
    });
    let (session, mut driver) = working(&slice);
    let role = slice.domain.state().unwrap().tasks[&TaskId::from(TASK)].stages.role();
    assert!(role.is_some(), "the task runs in a role of its stages");
    lose_conversation(&slice, &session);
    host_ends(&slice, &mut driver);
    assert!(driver.replace_ended_host(&slice.backend, Some(&slice.plugin)).err().unwrap().goes_on());
    tell(&slice, TASK, "Run the failing test again").await;
    until_taken(&slice, &slice.domain, "Run the failing test again").await;
    let state = slice.domain.state().unwrap();
    assert_eq!(state.tasks[&TaskId::from(TASK)].stages.role(), role, "the new session runs in the same role");
    assert!(steps(&slice.database).iter().all(|(id, _)| !id.starts_with("stage-")), "no change of role starts: {:?}", steps(&slice.database));
    assert_eq!(slice.starts().len(), 2);
    slice.domain.stop_sdk_owners();
}
