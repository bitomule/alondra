//! A task whose saved conversation is gone goes on in a new session of the same provider, account
//! and model, from the task's records, and never in a host that resumes the lost one.
use super::*;
use super::super::lost_session::Proof;
use alondra_domain_model::{FreshSessionCause, StartupCause};
use crate::domain_runtime::DomainRuntime;
use crate::provider_transition::TransitionsOf as _;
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
    let mut driver = launched(slice, "consume-and-hold");
    slice.until_working(&mut driver);
    let session = slice.starts().last().unwrap()["session"].as_str().unwrap().to_owned();
    (session, driver)
}

/// The task's node launched on Claude's fixture model with `prompt`.
pub(super) fn launched(slice: &Slice, prompt: &str) -> Driver {
    enable(slice);
    claude_ready(slice);
    start_bound(slice.domain.clone(), &slice.backend, Launch {
        task: TASK.into(), name: "Release notes".into(), directory: slice.worktree.to_str().unwrap().into(), prompt: prompt.into(), plugin: slice.plugin.clone(),
        options: LaunchOptions { provider: Provider::Claude, model: Some("claude-fixture".into()), effort: Some("high".into()), selection: Some(claude_selection()), ..LaunchOptions::default() },
        model: None, account: AccountId::default_account(),
    }, capabilities(), None, None).unwrap()
}

const BRANCH: &str = "worktree-sdk-slice";

fn git(worktree: &std::path::Path, arguments: &[&str]) -> String {
    crate::sdk_owner::fixtures::git_in(worktree, arguments)
}

/// The task's worktree is a repository on its branch, whose last commit was never pushed: it has
/// no remote. Returns that commit.
fn on_its_branch_with_a_commit_not_pushed(slice: &Slice) -> String {
    git(&slice.worktree, &["init", "-q", "-b", BRANCH]);
    std::fs::write(slice.worktree.join("release.md"), "notes").unwrap();
    git(&slice.worktree, &["add", "release.md"]);
    git(&slice.worktree, &["commit", "-q", "-m", "Write the release notes"]);
    git(&slice.worktree, &["rev-parse", "HEAD"])
}

const PLAN: &str = "decide:plan # Release notes\n\n- [ ] Write the notes of version 2.4\n";

/// The task's node asked the user to approve its plan, and the user approved it: the node works on,
/// its driver.
fn working_on_its_approved_plan(slice: &Slice) -> (String, Driver) {
    let mut driver = launched(slice, PLAN);
    slice.until(&mut driver, |slice| !Slice::open_decision_cards(&slice.domain).is_empty());
    let card = Slice::open_decision_cards(&slice.domain).remove(0);
    slice.answer(&card, Hold::APPROVE, None).unwrap();
    assert!(slice.domain.state().unwrap().checklists.contains_key(&TaskId::from(TASK)), "the user approved the plan");
    let session = slice.starts().last().unwrap()["session"].as_str().unwrap().to_owned();
    (session, driver)
}

/// The task's node registered its pull request "example/repo#7".
fn with_its_pull_request(slice: &Slice, driver: &Driver) {
    slice.run(&Actor::Agent { agent_id: driver.agent().clone() }, "register", Command::RegisterPr {
        task_id: TASK.into(), pr_id: "pr-7".into(), host: "github.com".into(), repository: "example/repo".into(),
        number: 7, head: "head-a".into(), base: "main".into(), allowed_methods: vec![alondra_domain_model::MergeMethod::Squash], branch: None,
    });
}

fn transcript(slice: &Slice, session: &str) -> Option<std::path::PathBuf> {
    alondra_engine_ports::claude_history::transcript(&slice.backend.native_environment, session, &slice.worktree)
}

/// Claude Code no longer keeps the transcript of any session of the task.
fn lose_conversation(slice: &Slice, session: &str) {
    assert!(transcript(slice, session).is_some(), "the session had its transcript");
    slice.hosts.model().forget_history(TASK).unwrap();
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

/// The changes of session requested for the task that start it anew from its records.
fn lost_changes(database: &std::path::Path) -> Vec<String> {
    steps(database).into_iter().filter(|(id, phase)| id.starts_with("refresh-") && phase == "requested").map(|(id, _)| id).collect()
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

// spec: session-recovery.boundary/reaches-nothing-outside
#[test]
fn the_decision_reaches_no_program_network_or_thread() {
    let owned = [
        ("session_refresh.rs", include_str!("session_refresh.rs")),
        ("session_recovery.rs", include_str!("session_recovery.rs")),
        ("session_recovery_tests.rs", include_str!("session_recovery_tests.rs")),
        ("lost_session.rs", include_str!("lost_session.rs")),
        ("lost_session_tests.rs", include_str!("lost_session_tests.rs")),
        ("lost_session_codex_tests.rs", include_str!("lost_session_codex_tests.rs")),
        ("provider-antigravity/src/session_recovery_tests.rs", include_str!("../../../provider-antigravity/src/session_recovery_tests.rs")),
        ("domain-model/src/session_recovery.rs", include_str!("../../../domain-model/src/session_recovery.rs")),
        ("domain-rules/src/session_recovery_tests.rs", include_str!("../../../domain-rules/src/session_recovery_tests.rs")),
        ("views/src/session_recovery_language_tests.rs", include_str!("../../../views/src/session_recovery_language_tests.rs")),
    ];
    for module in ["process", "net", "thread"] {
        let reach = format!("std::{module}");
        for (file, source) in owned {
            assert!(!source.contains(&reach), "{file} uses {reach}");
        }
    }
}

// spec: session-recovery.boundary/depends-on-no-component
#[test]
fn the_decision_uses_nothing_of_another_crate() {
    let source = include_str!("lost_session.rs");
    let imports: Vec<&str> = source.lines().filter(|line| line.trim_start().starts_with("use ")).collect();
    assert!(imports.is_empty(), "the decision imports {imports:?}");
}

// spec: session-recovery.lost-conversation/lost-starts-new-session
// spec: session-recovery.lost-conversation/unknown-resumes-as-before
#[test]
fn only_a_provider_that_answers_the_conversation_is_gone_keeps_a_host_from_resuming_it() {
    assert!(Proof::Gone.gone());
    assert!(!Proof::Kept.gone());
    assert!(!Proof::Unknown.gone(), "a provider that cannot tell leaves the session to resume");
}

// spec: session-recovery.lost-conversation/lost-starts-new-session
// spec: session-recovery.lost-conversation/no-host-resumes-a-lost-conversation
// spec: session-recovery.lost-conversation/worktree-kept
#[tokio::test(flavor = "multi_thread")]
async fn a_lost_conversation_starts_no_host_that_resumes_it_and_goes_on_in_one_new_session_from_its_records() {
    let slice = Slice::new();
    let head = on_its_branch_with_a_commit_not_pushed(&slice);
    let (session, mut driver) = working_on_its_approved_plan(&slice);
    with_its_pull_request(&slice, &driver);
    std::fs::write(slice.worktree.join("notes.txt"), "draft").unwrap();
    let before = slice.starts();
    lose_conversation(&slice, &session);
    host_ends(&slice, &mut driver);
    let replaced = driver.replace_ended_host(&slice.backend, Some(&slice.plugin));
    let goes_on = replaced.err().expect("no host takes the place of the ended one");
    assert!(goes_on.stepped_aside, "nothing failed: {}", goes_on.why);
    assert_eq!(slice.starts().len(), before.len(), "no host was started to resume the lost session");
    assert_eq!(lost_changes(&slice.database).len(), 1);
    assert!(user_cards(&slice.domain).is_empty(), "{:?}", user_cards(&slice.domain));

    tell(&slice, TASK, "Run the failing test again").await;
    until_taken(&slice, &slice.domain, "Run the failing test again").await;
    let starts = slice.starts();
    assert_eq!(starts.len(), before.len() + 1, "one new session: {starts:?}");
    let (first, new) = (&before[0], starts.last().unwrap());
    assert_ne!(new["session"].as_str(), Some(session.as_str()));
    assert!(new["resume"].is_null(), "the new session resumes nothing: {starts:?}");
    assert_eq!(new["cwd"], first["cwd"], "the new session runs in the same worktree path");
    assert_eq!(new["config"], first["config"], "the new session runs on the same account's profile");
    let state = slice.domain.state().unwrap();
    let task = &state.tasks[&TaskId::from(TASK)];
    assert_eq!(task.account_key(), AccountKey::native(Provider::Claude), "the same account");
    let effective = task.selection.as_ref().and_then(|selection| selection.effective.as_ref()).expect("the new session's model");
    assert_eq!((effective.model.model.as_str(), effective.reasoning_effort.as_deref()), ("claude-fixture", Some("high")), "the same model");
    let agent = task.agent_id.clone().unwrap();
    let options = LaunchOptions::load(&slice.backend.state_root.join(state.lifecycle_of(&TaskId::from(TASK)).unwrap().execution().unwrap().instance().as_str())).unwrap();
    assert_eq!((options.provider, options.selection.and_then(|selection| selection.effective).map(|model| model.model.model)), (Provider::Claude, Some("claude-fixture".to_owned())), "{agent} runs the same model");

    let prompts = slice.prompts();
    let folder = slice.domain.home().join("files/tasks").join(TASK);
    let (records, plan) = (folder.join(RECORDS), folder.join("approved-plan.md"));
    assert!(records.exists(), "the task's records are written to its folder: {:?}", std::fs::read_dir(&folder).map(|files| files.filter_map(Result::ok).map(|file| file.file_name()).collect::<Vec<_>>()));
    assert!(plan.exists(), "the plan is written to its folder: {:?}", std::fs::read_dir(&folder).map(|files| files.filter_map(Result::ok).map(|file| file.file_name()).collect::<Vec<_>>()));
    assert!(std::fs::read_to_string(&plan).unwrap().contains("Write the notes of version 2.4"), "the plan the user approved");
    let first_input = prompts.iter().find(|prompt| prompt.contains(records.to_str().unwrap())).unwrap_or_else(|| panic!("the first input names the task's records: {prompts:?}"));
    for named in [plan.to_str().unwrap(), &format!("Branch: {BRANCH}"), "https://github.com/example/repo/pull/7", slice.worktree.to_str().unwrap(), "`git status`"] {
        assert!(first_input.contains(named), "the first input names {named}: {first_input}");
    }
    assert!(first_input.find("`git status`") < first_input.find("Write the notes of version 2.4"), "it looks at the uncommitted work before anything else: {first_input}");
    assert_eq!(times(&prompts, "Run the failing test again"), 1, "{prompts:?}");
    assert!(user_cards(&slice.domain).is_empty(), "no card is raised: {:?}", user_cards(&slice.domain));
    assert_eq!(std::fs::read_to_string(slice.worktree.join("notes.txt")).unwrap(), "draft", "the worktree is kept");
    assert_eq!(git(&slice.worktree, &["rev-parse", "HEAD"]), head, "the commit not pushed is still the branch's head");
    assert_eq!(git(&slice.worktree, &["rev-parse", "--abbrev-ref", "HEAD"]), BRANCH);
    assert_eq!(lost_changes(&slice.database).len(), 1);
    assert_eq!(slice.domain.state().unwrap().tasks[&TaskId::from(TASK)].fresh_session, Some(FreshSessionCause::TranscriptDeleted), "the task says why");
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

// spec: session-recovery.lost-conversation/present-conversation-retries-as-before
// Claude Code keeps the transcript, but the host that resumes the session ends before it opens with
// the exit status 1 and no reason from Claude: the next host starts a new session from the same
// first input as a lost conversation's, and no host resumes the earlier one again.
#[tokio::test(flavor = "multi_thread")]
async fn a_host_that_ends_without_a_cause_while_the_conversation_is_there_goes_on_in_a_new_session() {
    let slice = Slice::new();
    let (session, driver) = working(&slice);
    slice.kill_host_and_daemon(driver);
    slice.hosts.forget(&session);
    assert!(transcript(&slice, &session).is_some(), "the conversation is there");
    let restarted = slice.restart();
    restarted.enable_sdk(slice.backend.clone());
    let resumed = slice.take_over(&restarted);
    restarted.add_sdk_owner(Owner::spawn(resumed));
    crate::domain_messages::tell_sdk_node(&*restarted, &TASK.into(), crate::node_push::ALONDRA, "Run the failing test again", "tell-present", false).unwrap();
    until_taken(&slice, &restarted, "Run the failing test again").await;
    let starts = slice.starts();
    assert_eq!(starts.iter().filter(|start| start["resume"].as_str() == Some(session.as_str())).count(), 0, "no host resumes the earlier session once it ended: {starts:?}");
    let records = slice.domain.home().join("files/tasks").join(TASK).join(RECORDS);
    let first = slice.prompts().into_iter().find(|prompt| prompt.contains(records.to_str().unwrap())).expect("the new session's first input names the task's records");
    assert!(first.contains("`git status`"), "the same first input as a lost conversation's: {first}");
    assert_eq!(restarted.state().unwrap().tasks[&TaskId::from(TASK)].fresh_session, Some(FreshSessionCause::ResumedSessionEndedWithoutCause { cause: StartupCause::ExitStatus { code: 1 } }));
    assert!(open_card(&restarted, alondra_domain_model::HOST_LOST_PREFIX).is_none(), "no card");
    restarted.stop_sdk_owners();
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
async fn the_answer_the_old_host_refused_and_a_second_takeover_both_go_to_the_one_new_session() {
    const ANSWER: &str = "Use cents, not floats";
    let slice = Slice::new();
    let mut driver = launched(&slice, "Write the release notes");
    slice.settle(&mut driver);
    let session = slice.starts().last().unwrap()["session"].as_str().unwrap().to_owned();
    crate::sdk_owner::fixtures::untaken::drive_by_hand(&slice, &driver);
    driver.refuse_offers = 2;
    crate::domain_messages::tell_sdk_node(&*slice.domain, &TASK.into(), "Alice", ANSWER, "tell-cents", true).unwrap();
    for _ in 0..5000 {
        if driver.host_to_replace() || driver.step(&|| false).is_err() { break }
    }
    assert!(driver.host_to_replace(), "the old host refused the answer twice and was given up");
    assert_eq!(driver.refuse_offers, 0, "the host refused the answer before offering it, twice");
    assert_eq!(times(&slice.prompts(), ANSWER), 0, "the old session got no input");
    lose_conversation(&slice, &session);
    let first = driver.replace_ended_host(&slice.backend, Some(&slice.plugin)).err().unwrap();
    assert!(first.stepped_aside, "{}", first.why);
    let second = adopt(slice.domain.clone(), &slice.backend, TASK.into(), Some(&slice.plugin)).err().expect("the gate's takeover starts no host");
    assert!(second.stepped_aside, "{}", second.why);
    assert_eq!(lost_changes(&slice.database).len(), 1, "one new session for both takeovers");
    gate_look(&slice).await;
    until_taken(&slice, &slice.domain, ANSWER).await;
    let prompts = slice.prompts();
    assert_eq!(times(&prompts, ANSWER), 1, "the new session got the answer once: {prompts:?}");
    assert_eq!(slice.starts().len(), 2, "{:?}", slice.starts());
    assert!(slice.starts().iter().skip(1).all(|start| start["resume"].as_str() != Some(session.as_str())), "no host resumes the old session: {:?}", slice.starts());
    slice.domain.stop_sdk_owners();
}

// spec: session-recovery.lost-conversation/restart-midway-one-session
#[tokio::test(flavor = "multi_thread")]
async fn a_restart_before_the_new_session_took_its_input_leaves_exactly_one() {
    let slice = Slice::new();
    let (session, mut driver) = working(&slice);
    lose_conversation(&slice, &session);
    host_ends(&slice, &mut driver);
    assert!(driver.replace_ended_host(&slice.backend, Some(&slice.plugin)).err().unwrap().stepped_aside);
    slice.domain.crash_sdk_owners();
    slice.domain.selection_changes().die();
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

/// The task's saved conversation is gone and its host ended: the new session that takes it over is
/// asked for, and Claude, broken for the task, ends as `end` says in that new session's first host.
/// Returns the card the task stops on.
async fn new_session_does_not_open(slice: &Slice, end: alondra_claude_host_model::ClaudeEnd) -> Interaction {
    let (session, mut driver) = working(slice);
    lose_conversation(slice, &session);
    host_ends(slice, &mut driver);
    assert!(driver.replace_ended_host(&slice.backend, Some(&slice.plugin)).err().unwrap().stepped_aside);
    slice.hosts.model().set_claude_broken(TASK, true);
    slice.hosts.model().set_claude_end(TASK, end);
    tell(slice, TASK, "Run the failing test again").await;
    let task = TaskId::from(TASK);
    let mut changed = slice.domain.subscribe();
    let stopped = async {
        loop {
            if let Some(card) = open_card(&slice.domain, alondra_domain_model::HOST_LOST_PREFIX) { return card }
            if slice.domain.store.lock_or_exit("the domain store").provider_transition(&task).unwrap().is_some() {
                let _ = crate::provider_transition::advance(&runtime(&slice.domain), &task).await;
            }
            let _ = tokio::time::timeout(std::time::Duration::from_millis(100), changed.changed()).await;
        }
    };
    tokio::time::timeout(std::time::Duration::from_secs(60), stopped).await.expect("the task stops on a card")
}

// spec: session-recovery.lost-conversation/second-start-after-a-wait
// spec: session-recovery.lost-conversation/card-after-two-failed-starts
#[tokio::test(flavor = "multi_thread")]
async fn a_lost_conversations_new_session_that_does_not_open_stops_at_once_on_the_card_that_names_its_exit_status() {
    let slice = Slice::new();
    let card = new_session_does_not_open(&slice, alondra_claude_host_model::ClaudeEnd::Status(1)).await;
    slice.domain.stop_sdk_owners();
    assert!(card.card.title.as_deref().is_some_and(|title| title.ends_with("” stopped: its new session ended without Claude giving a cause")), "{:?}", card.card.title);
    assert!(matches!(&card.system_card, Some(SystemCard::NewSessionEndedWithoutCause { cause: StartupCause::ExitStatus { code: 1 }, .. })), "{:?}", card.system_card);
    let InteractionPayload::Question { options, .. } = &card.payload else { panic!("a question") };
    assert!(options.iter().all(|option| option.id != alondra_domain_model::RETAKE && option.label != "Try again"), "{options:?}");
    assert_eq!(lost_changes(&slice.database).len(), 1, "no other new session starts");
    assert_eq!(slice.hosts.model().hosts_of(TASK).len(), 2, "no second host of that new session starts: the first host and the new session's");
    assert_eq!(user_cards(&slice.domain), vec![card.id.0.clone()], "one card");
}

// spec: session-recovery.lost-conversation/try-again-starts-new-session
#[tokio::test(flavor = "multi_thread")]
async fn trying_again_after_a_cause_fixed_outside_alondra_starts_a_new_session_and_never_the_lost_one() {
    let slice = Slice::new();
    let card = new_session_does_not_open(&slice, alondra_claude_host_model::ClaudeEnd::Reason("cli_version_too_old".into())).await;
    assert_eq!(card.system_card, Some(SystemCard::DoesNotStart { reason: "cli_version_too_old".into() }));
    assert!(card.card.title.as_deref().is_some_and(|title| title.ends_with("” stopped: Claude does not start (cli_version_too_old)")), "{:?}", card.card.title);
    let lost = slice.starts()[0]["session"].as_str().unwrap().to_owned();
    slice.hosts.model().set_claude_broken(TASK, false);
    answer(&slice.domain, &card.id, alondra_domain_model::RETAKE);
    slice.domain.join_retakes();
    until_taken(&slice, &slice.domain, "Run the failing test again").await;
    assert!(slice.starts().iter().all(|start| start["resume"].as_str() != Some(lost.as_str())), "the lost session is never resumed: {:?}", slice.starts());
    assert!(slice.starts().last().unwrap()["resume"].is_null(), "a new session: {:?}", slice.starts());
    assert!(user_cards(&slice.domain).is_empty(), "the card is closed: {:?}", user_cards(&slice.domain));
    slice.domain.stop_sdk_owners();
}

// spec: session-recovery.lost-conversation/stored-card-try-again
#[tokio::test(flavor = "multi_thread")]
async fn a_card_an_earlier_version_left_open_starts_a_new_session_when_tried_again() {
    let slice = Slice::new();
    let (session, mut driver) = working(&slice);
    host_ends(&slice, &mut driver);
    drop(driver);
    slice.run(&system(), "lost-before", Command::RecordHostLost { task_id: TASK.into(), reason: "its new host stopped before it could take the task's next message".into(), quiet: false, signed_out: false, node: None, cause: None });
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
    assert!(driver.replace_ended_host(&slice.backend, Some(&slice.plugin)).err().unwrap().stepped_aside);
    tell(&slice, TASK, "First").await;
    until_taken(&slice, &slice.domain, "First").await;
    let second = slice.starts().last().unwrap()["session"].as_str().unwrap().to_owned();
    slice.hosts.model().forget_history(TASK).unwrap();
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
    assert!(driver.replace_ended_host(&slice.backend, Some(&slice.plugin)).err().unwrap().stepped_aside);
    tell(&slice, TASK, "Run the failing test again").await;
    until_taken(&slice, &slice.domain, "Run the failing test again").await;
    let state = slice.domain.state().unwrap();
    assert_eq!(state.tasks[&TaskId::from(TASK)].stages.role(), role, "the new session runs in the same role");
    assert!(steps(&slice.database).iter().all(|(id, _)| !id.starts_with("stage-")), "no change of role starts: {:?}", steps(&slice.database));
    assert_eq!(slice.starts().len(), 2);
    slice.domain.stop_sdk_owners();
}
