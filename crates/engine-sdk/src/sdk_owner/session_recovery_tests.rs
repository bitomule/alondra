//! The sdk suite of the component `session-recovery`: what a launch checks before a host resumes a
//! session, what it does when the folder or the transcript is gone, and how a session that never
//! starts is replaced.
use super::*;
use alondra_domain_model::slot::Liveness;
use alondra_domain_model::{FreshSessionCause, HOST_LOST_PREFIX, HostOutcome, RefusedLaunchCause, SystemCard, WorktreeOrigin};
use std::path::{Path, PathBuf};

const TOLD: &str = "Now the changelog.";

/// Starts the first host of the task in `directory`, as the gate lets it go.
fn first_host_in(slice: &mut Slice, directory: &Path) -> Driver {
    first_host_told(slice, directory, "large-context")
}

fn first_host_told(slice: &mut Slice, directory: &Path, prompt: &str) -> Driver {
    enable(slice);
    claude_ready(slice);
    start_bound(slice.domain.clone(), &slice.backend, Launch {
        task: TASK.into(), name: "Release notes".into(), directory: directory.to_str().unwrap().into(), prompt: prompt.into(), plugin: slice.plugin.clone(),
        options: LaunchOptions { provider: Provider::Claude, model: Some("claude-fixture".into()), effort: Some("high".into()), selection: Some(claude_selection()), ..LaunchOptions::default() },
        model: None, account: AccountId::default_account(),
    }, capabilities(), None, None).unwrap()
}

/// Starts the node of the task in `directory`, lets its host rest and close, and returns the session
/// it held.
async fn resting_in(slice: &mut Slice, directory: &Path) -> String {
    let mut driver = first_host_in(slice, directory);
    slice.settle(&mut driver);
    let session = slice.starts().last().unwrap()["session"].as_str().unwrap().to_owned();
    slice.domain.add_sdk_owner(Owner::spawn(driver));
    close_resting_hosts(&slice.domain, &[TASK]).await;
    session
}

/// Advances the change of session the task has open in `domain` until it ends.
async fn finish_the_change(domain: &std::sync::Arc<DomainRuntime>) {
    let task = TaskId::from(TASK);
    let runtime: std::sync::Arc<dyn alondra_engine_ports::Runtime> = domain.clone();
    let mut changed = domain.subscribe();
    while domain.store.lock_or_exit("the domain store").provider_transition(&task).unwrap().is_some() {
        match crate::provider_transition::advance(&runtime, &task).await {
            Ok(_) => {}
            Err(error) if error.code == "selection_transition" => {}
            Err(error) => panic!("advancing the transition: {error:?}"),
        }
        let _ = tokio::time::timeout(std::time::Duration::from_millis(100), changed.changed()).await;
    }
}

/// A worktree of the task, as Alondra makes it, in a repository under the slice's home.
fn task_worktree(slice: &Slice) -> PathBuf {
    alondra_engine_doubles::worktrees::testing::task_worktree(&slice._home.join("repository"), &alondra_engine_ports::worktrees::slug(TASK))
}

/// Tells the task `TOLD` and waits until Claude read it or the task stopped on a card, which it
/// returns.
async fn told(slice: &Slice) -> Option<Interaction> {
    tell(slice, TASK, TOLD).await;
    settled(slice).await
}

/// Waits until Claude read what the task was told, the task cannot start, or it stopped on a card,
/// which it returns.
async fn settled(slice: &Slice) -> Option<Interaction> {
    let task = TaskId::from(TASK);
    let mut changed = slice.domain.subscribe();
    loop {
        let open = slice.domain.store.lock_or_exit("the domain store").provider_transition(&task).unwrap().is_some();
        if !open && slice.prompts().iter().any(|prompt| prompt.ends_with(TOLD)) {
            return None;
        }
        if let Some(card) = open_card(&slice.domain, HOST_LOST_PREFIX) {
            return Some(card);
        }
        if !open && cannot_start(&slice.domain).is_some() {
            return None;
        }
        if open {
            match crate::provider_transition::advance(&(slice.domain.clone() as std::sync::Arc<dyn alondra_engine_ports::Runtime>), &task).await {
                Ok(_) => {}
                Err(error) if error.code == "selection_transition" => {}
                Err(error) => panic!("advancing the transition: {error:?}"),
            }
        }
        let _ = tokio::time::timeout(std::time::Duration::from_millis(100), changed.changed()).await;
    }
}

/// The prompt a new session opened with: the handover of the task first, then what the user told it.
fn opens_with_the_handover(prompt: &str, told: &str) {
    let (handover, input) = prompt.split_once("Current input:\n").expect("the handover comes before the input");
    assert!(handover.contains("Alondra task context") && handover.contains("task-records.md"), "the handover of the task: {handover}");
    assert!(input.ends_with(told), "what the user told it: {input}");
}

/// The new session opened with the handover of the task, and took what the user told it then or later.
fn took_the_handover_before(slice: &Slice, told: &str) {
    let prompts = slice.prompts();
    let handovers: Vec<usize> = prompts.iter().enumerate().filter(|(_, prompt)| prompt.contains("Alondra task context") && prompt.contains("task-records.md")).map(|(at, _)| at).collect();
    let told: Vec<usize> = prompts.iter().enumerate().filter(|(_, prompt)| prompt.ends_with(told)).map(|(at, _)| at).collect();
    assert!(handovers.len() == 1 && told.len() == 1 && handovers[0] <= told[0], "handovers {handovers:?}, told {told:?}: {prompts:#?}");
}

/// The folder of the host the task's execution ran in: the one a change of session takes the task from.
fn host_directory(slice: &Slice) -> PathBuf {
    let instance = lifecycle(&*slice.domain).execution().expect("the task's execution").instance().as_str().to_owned();
    slice.backend.state_root.join(instance)
}

/// Asks, as a launch that found the session unable to open does, for the new session that takes the
/// task over, and returns the id of that change.
fn ask_for_a_new_session(slice: &Slice, cause: FreshSessionCause) -> String {
    let task = TaskId::from(TASK);
    let scope = alondra_store::AuthorityScope::new(slice.domain.state().unwrap().data_epoch.clone()).unwrap();
    let runtime: std::sync::Arc<dyn alondra_engine_ports::Runtime> = slice.domain.clone();
    let host_state = host_directory(slice);
    let (id, _) = runtime.own(scope, |owner| crate::provider_transition::request_refresh(owner, &*runtime, &task, host_state.clone(), crate::provider_transition::Anew::Fresh { cause: cause.clone(), directory: None })).unwrap();
    id
}

pub(in crate::sdk_owner::tests) fn lose_the_transcript(slice: &Slice, directory: &Path, session: &str) {
    let transcript = alondra_engine_ports::claude_history::transcript(&slice.backend.native_environment, session, directory).expect("the session's transcript");
    std::fs::remove_file(transcript).unwrap();
    slice.hosts.forget(session);
}

fn fresh_session(slice: &Slice) -> Option<FreshSessionCause> {
    slice.domain.state().unwrap().tasks[&TaskId::from(TASK)].fresh_session.clone()
}

fn started_a_new_session(slice: &Slice, before: &str) {
    let starts = slice.starts();
    let last = starts.last().unwrap();
    assert!(last["resume"].is_null() && last["session"].as_str() != Some(before), "a new session, not the old one resumed: {starts:?}");
}

// spec: session-recovery/launch-check/both-present-resumes [unit]
#[cfg(not(feature = "real-hosts"))]
#[tokio::test(flavor = "multi_thread")]
async fn a_session_whose_folder_and_transcript_are_there_is_resumed() {
    let mut slice = Slice::new();
    let directory = task_worktree(&slice);
    let session = resting_in(&mut slice, &directory).await;
    assert!(told(&slice).await.is_none());
    slice.domain.stop_sdk_owners();
    let starts = slice.starts();
    assert_eq!(starts.last().unwrap()["resume"].as_str(), Some(session.as_str()), "{starts:?}");
    assert_eq!(fresh_session(&slice), None);
}

// spec: session-recovery/launch-check/folder-missing-recreated-from-branch [unit]
// spec: session-recovery/launch-check/folder-missing-transcript-missing [unit]
// spec: session-recovery/launch-check/every-launch-checks [unit]
#[cfg(not(feature = "real-hosts"))]
#[tokio::test(flavor = "multi_thread")]
async fn a_folder_deleted_while_the_node_rests_is_made_again_and_the_task_goes_on_in_a_new_session_without_a_card() {
    let mut slice = Slice::new();
    let directory = task_worktree(&slice);
    let session = resting_in(&mut slice, &directory).await;
    std::fs::remove_dir_all(&directory).unwrap();
    assert!(told(&slice).await.is_none(), "no card stops the task");
    slice.domain.stop_sdk_owners();
    assert!(directory.join(".git").is_file(), "the folder is back");
    started_a_new_session(&slice, &session);
    assert_eq!(slice.starts().len(), 2, "one new session, none of them resuming the lost one: {:?}", slice.starts());
    assert_eq!(fresh_session(&slice), Some(FreshSessionCause::WorktreeRecreatedFromBranch));
    opens_with_the_handover(slice.prompts().last().unwrap(), TOLD);
    assert!(open_card(&slice.domain, alondra_domain_model::SESSION_ENDED_PREFIX).is_none());
}

// spec: session-recovery/launch-check/folder-missing-transcript-missing [unit]
#[cfg(not(feature = "real-hosts"))]
#[tokio::test(flavor = "multi_thread")]
async fn a_folder_and_a_transcript_deleted_together_start_one_new_session_that_names_the_folder() {
    let mut slice = Slice::new();
    let directory = task_worktree(&slice);
    let session = resting_in(&mut slice, &directory).await;
    let transcript = alondra_engine_ports::claude_history::transcript(&slice.backend.native_environment, &session, &directory).expect("the session's transcript");
    std::fs::remove_file(transcript).unwrap();
    slice.hosts.forget(&session);
    std::fs::remove_dir_all(&directory).unwrap();
    assert!(told(&slice).await.is_none());
    slice.domain.stop_sdk_owners();
    assert_eq!(slice.starts().len(), 2, "{:?}", slice.starts());
    started_a_new_session(&slice, &session);
    assert_eq!(fresh_session(&slice), Some(FreshSessionCause::WorktreeRecreatedFromBranch), "the folder is the cause the task keeps");
    opens_with_the_handover(slice.prompts().last().unwrap(), TOLD);
}

// spec: session-recovery/launch-check/transcript-missing-new-session [unit]
#[cfg(not(feature = "real-hosts"))]
#[tokio::test(flavor = "multi_thread")]
async fn a_task_whose_folder_is_there_and_whose_transcript_is_gone_starts_a_new_session_with_the_handover() {
    let mut slice = Slice::new();
    let directory = task_worktree(&slice);
    let session = resting_in(&mut slice, &directory).await;
    lose_the_transcript(&slice, &directory, &session);
    assert!(told(&slice).await.is_none(), "the user has no new card");
    slice.domain.stop_sdk_owners();
    started_a_new_session(&slice, &session);
    assert_eq!(fresh_session(&slice), Some(FreshSessionCause::TranscriptDeleted));
    opens_with_the_handover(slice.prompts().last().unwrap(), TOLD);
}

// spec: session-recovery/launch-check/transcript-missing-new-session [unit]
// spec: session-recovery/launch-check/transcript-of-another-folder [unit]
#[cfg(not(feature = "real-hosts"))]
#[tokio::test(flavor = "multi_thread")]
async fn a_transcript_written_from_another_folder_is_not_the_tasks_transcript() {
    let mut slice = Slice::new();
    let directory = task_worktree(&slice);
    let session = resting_in(&mut slice, &directory).await;
    let transcript = alondra_engine_ports::claude_history::transcript(&slice.backend.native_environment, &session, &directory).expect("the session's transcript");
    let elsewhere = std::fs::read_to_string(&transcript).unwrap().replace(directory.to_str().unwrap(), "/elsewhere/other");
    std::fs::write(&transcript, elsewhere).unwrap();
    assert!(told(&slice).await.is_none());
    slice.domain.stop_sdk_owners();
    started_a_new_session(&slice, &session);
    assert_eq!(fresh_session(&slice), Some(FreshSessionCause::TranscriptDeleted));
    opens_with_the_handover(slice.prompts().last().unwrap(), TOLD);
}

#[cfg(not(feature = "real-hosts"))]
#[tokio::test(flavor = "multi_thread")]
async fn a_folder_git_cannot_make_again_is_the_orchestrators_case_and_no_card() {
    let mut slice = Slice::new();
    let directory = slice.worktree.clone();
    resting_in(&mut slice, &directory).await;
    std::fs::remove_dir_all(&directory).unwrap();
    assert!(told(&slice).await.is_none(), "no card stops the task");
    slice.domain.stop_sdk_owners();
    let case = cannot_start(&slice.domain).expect("the orchestrator has the case");
    assert!(case.contains("its work folder was deleted"), "{case}");
    assert_eq!(slice.starts().len(), 1, "no host launched after the first one that rested: {:?}", slice.starts());
}

#[cfg(not(feature = "real-hosts"))]
#[tokio::test(flavor = "multi_thread")]
async fn a_host_that_ended_with_its_folder_gone_does_not_read_as_a_missing_session() {
    let slice = Slice::new();
    let mut driver = slice.launch_with("consume-and-hold");
    slice.until_working(&mut driver);
    slice.kill_host_and_daemon(driver);
    std::fs::remove_dir_all(&slice.worktree).unwrap();
    let restarted = slice.restart();
    restarted.enable_sdk(slice.backend.clone());
    adopt_all(&(restarted.clone() as std::sync::Arc<dyn alondra_engine_ports::Runtime>), &slice.backend);
    restarted.join_retakes();
    let failures = restarted.state().unwrap().tasks[&TaskId::from(TASK)].host_failures.clone();
    assert!(!failures.ends.is_empty(), "the end of the host was recorded");
    assert_eq!(failures.missing, None, "a lost folder says nothing of the session: {:?}", failures.ends);
    restarted.stop_sdk_owners();
}

// spec: session-recovery/never-starts/resumed-never-starts-goes-anew [unit]
// spec: session-recovery/never-starts/delivered-resting-task [unit]
#[cfg(not(feature = "real-hosts"))]
#[tokio::test(flavor = "multi_thread")]
async fn a_resumed_session_claude_never_starts_in_is_replaced_by_a_new_one_without_a_card() {
    let mut slice = Slice::new();
    let directory = task_worktree(&slice);
    let session = resting_in(&mut slice, &directory).await;
    slice.hosts.forget(&session);
    assert!(told(&slice).await.is_none(), "no card stops the task");
    slice.domain.stop_sdk_owners();
    started_a_new_session(&slice, &session);
    assert_eq!(fresh_session(&slice), Some(FreshSessionCause::ResumedSessionNeverStarted));
    assert!(slice.starts().iter().skip(1).all(|start| start["resume"].as_str() != Some(session.as_str())), "no host resumes the session again once the new one started: {:?}", slice.starts());
    opens_with_the_handover(slice.prompts().last().unwrap(), TOLD);
    let records = crate::files_retention::task_scratch(slice.domain.home(), TASK).unwrap().join("task-records.md");
    let mission = slice.domain.state().unwrap().tasks[&TaskId::from(TASK)].title.clone();
    assert!(std::fs::read_to_string(records).unwrap().contains(&mission), "the records the new session reads name its mission");
}

// spec: session-recovery/catalog-change/never-started-new-revision [unit]
// 24 December: an update of Alondra read the account's models again, with a new revision that still
// offered the task's model; the session Claude never started in could not be replaced, because the
// new session's model came from the older revision, and the task could not start any more.
#[cfg(not(feature = "real-hosts"))]
#[tokio::test(flavor = "multi_thread")]
async fn a_session_claude_never_starts_in_after_the_models_were_read_again_is_replaced_on_the_same_model() {
    let mut slice = Slice::new();
    let directory = task_worktree(&slice);
    let session = resting_in(&mut slice, &directory).await;
    claude_window(&slice, Some(200_000), 2);
    slice.hosts.forget(&session);
    assert!(told(&slice).await.is_none(), "no card stops the task");
    slice.domain.stop_sdk_owners();
    assert!(cannot_start(&slice.domain).is_none(), "the task goes on");
    started_a_new_session(&slice, &session);
    assert_eq!(fresh_session(&slice), Some(FreshSessionCause::ResumedSessionNeverStarted));
    opens_with_the_handover(slice.prompts().last().unwrap(), TOLD);
    let effective = slice.domain.state().unwrap().tasks[&TaskId::from(TASK)].selection.as_ref().and_then(|selection| selection.effective.clone()).expect("the new session's model");
    assert_eq!((effective.model.model.as_str(), effective.catalog_revision.as_str()), ("claude-fixture", "claude-catalog-2"));
}

/// The task, resting in `directory`, whose account's models were read again without its model, and
/// whose session Claude never starts in: it ends in the orchestrator's case.
async fn stopped_on_a_gone_model(slice: &mut Slice, directory: &Path) -> String {
    let session = resting_in(slice, directory).await;
    claude_models(slice, Some(200_000), 2, &["claude-sonnet-x", "claude-haiku-x"]);
    slice.hosts.forget(&session);
    assert!(told(slice).await.is_none(), "no card stops the task");
    slice.domain.stop_sdk_owners();
    assert!(cannot_start(&slice.domain).is_some(), "the task stops on the orchestrator's case");
    session
}

fn choose_model(slice: &Slice, changes: serde_json::Value) -> Result<serde_json::Value, DomainError> {
    crate::domain_orchestrator_tools::update_launch_plan(&*slice.domain, &slice._home, serde_json::from_value(serde_json::json!({"task_id": TASK, "changes": changes})).unwrap())
}

fn running_model(slice: &Slice) -> String {
    slice.domain.state().unwrap().tasks[&TaskId::from(TASK)].selection.as_ref().and_then(|selection| selection.effective.clone()).expect("the task's model").model.model
}

// spec: session-recovery/catalog-change/model-gone-names-it [unit]
#[cfg(not(feature = "real-hosts"))]
#[tokio::test(flavor = "multi_thread")]
async fn a_model_the_account_no_longer_offers_stops_the_task_on_a_case_that_names_it_and_the_models_offered() {
    let mut slice = Slice::new();
    let directory = task_worktree(&slice);
    let session = stopped_on_a_gone_model(&mut slice, &directory).await;
    let starts = slice.starts();
    assert!(starts.iter().skip(1).all(|start| start["resume"].as_str() == Some(session.as_str())), "no host of a new session started: {starts:?}");
    let state = slice.domain.state().unwrap();
    let case = state.interactions.values().find(|card| alondra_domain_model::is_stall_case(card) && state.open(card)).expect("the orchestrator's case");
    let body = &case.body;
    assert!(body.contains("The task's model claude/claude-fixture can no longer run") && body.contains("claude/claude-sonnet-x") && body.contains("claude/claude-haiku-x"), "{body}");
    assert!(state.interactions.values().all(|card| card.recipient != alondra_domain_model::Recipient::User || !state.open(card)), "the user has no card");
}

// spec: session-recovery/catalog-change/orchestrator-chooses-another-model [unit]
#[cfg(not(feature = "real-hosts"))]
#[tokio::test(flavor = "multi_thread")]
async fn the_orchestrator_chooses_another_model_for_a_task_whose_model_is_gone_and_it_goes_on_in_a_new_session() {
    let mut slice = Slice::new();
    let directory = task_worktree(&slice);
    let session = stopped_on_a_gone_model(&mut slice, &directory).await;
    let chosen = choose_model(&slice, serde_json::json!({"model": "claude/claude-sonnet-x"})).unwrap();
    assert_eq!(chosen["model"], "claude/claude-sonnet-x");
    let read = slice.prompts().len();
    let mut changed = slice.domain.subscribe();
    try_again(&slice.domain, &slice._home).await;
    while !slice.prompts()[read..].iter().any(|prompt| prompt.contains("Alondra task context")) {
        let open = slice.domain.store.lock_or_exit("the domain store").provider_transition(&TaskId::from(TASK)).unwrap().is_some();
        if open {
            let _ = crate::provider_transition::advance(&(slice.domain.clone() as std::sync::Arc<dyn alondra_engine_ports::Runtime>), &TaskId::from(TASK)).await;
        }
        let _ = tokio::time::timeout(std::time::Duration::from_millis(100), changed.changed()).await;
    }
    slice.domain.stop_sdk_owners();
    started_a_new_session(&slice, &session);
    assert_eq!(running_model(&slice), "claude-sonnet-x");
    use alondra_daemon_engine_model::LaunchOptionsFile as _;
    assert_eq!(LaunchOptions::load(&host_directory(&slice)).unwrap().model.as_deref(), Some("claude-sonnet-x"), "the new session's host runs the chosen model");
    assert!(cannot_start(&slice.domain).is_none());
}

// spec: session-recovery/catalog-change/stuck-task-goes-on-after-the-update [unit]
// 24 December: the new session of a large conversation whose cache had expired was refused before
// any host started, every try the same way, and the task stayed unable to start. The models are read
// again with the update and the task's model is offered: the update tries it once more, and its
// new session starts on that model.
#[cfg(not(feature = "real-hosts"))]
#[tokio::test(flavor = "multi_thread")]
async fn a_task_whose_new_session_was_refused_goes_on_after_the_update_on_the_model_read_again() {
    let mut slice = Slice::new();
    let directory = task_worktree(&slice);
    let session = stopped_on_a_gone_model(&mut slice, &directory).await;
    claude_models(&slice, Some(200_000), 3, &["claude-fixture", "claude-sonnet-x"]);
    let (task, requested_at) = (TaskId::from(TASK), alondra_core::now_millis() - 4 * 60 * 60_000);
    slice.domain.contexts().handed(&task, requested_at);
    slice.domain.contexts().observed(&task, alondra_provider_contract::ContextEvent::Answered {
        tokens: 180_000, cache: Some(std::time::Duration::from_secs(3600)), model: None, cached: Default::default(),
    }, requested_at);
    let read = slice.prompts().len();
    let mut changed = slice.domain.subscribe();
    slice.run(&system(), "recover-after-the-update", Command::RecoverStoppedTasks { release: "the-next-release".into() });
    let home = slice.domain.home().to_path_buf();
    crate::admission::pass(&*slice.domain, &home).await.unwrap();
    while !slice.prompts()[read..].iter().any(|prompt| prompt.contains("Alondra task context")) {
        let open = slice.domain.store.lock_or_exit("the domain store").provider_transition(&TaskId::from(TASK)).unwrap().is_some();
        if open {
            let _ = crate::provider_transition::advance(&(slice.domain.clone() as std::sync::Arc<dyn alondra_engine_ports::Runtime>), &TaskId::from(TASK)).await;
        }
        let _ = tokio::time::timeout(std::time::Duration::from_millis(100), changed.changed()).await;
    }
    slice.domain.stop_sdk_owners();
    started_a_new_session(&slice, &session);
    let effective = slice.domain.state().unwrap().tasks[&TaskId::from(TASK)].selection.as_ref().and_then(|selection| selection.effective.clone()).expect("the new session's model");
    assert_eq!((effective.model.model.as_str(), effective.catalog_revision.as_str()), ("claude-fixture", "claude-catalog-3"));
    assert!(cannot_start(&slice.domain).is_none());
    assert!(slice.domain.state().unwrap().open_user_card(&TASK.into()).is_none(), "the user has no card");
}

// spec: session-recovery/catalog-change/other-model-must-be-offered [unit]
#[cfg(not(feature = "real-hosts"))]
#[tokio::test(flavor = "multi_thread")]
async fn a_model_choice_for_a_started_task_is_refused_unless_its_model_is_gone_and_the_new_one_is_offered() {
    let mut slice = Slice::new();
    let directory = task_worktree(&slice);
    resting_in(&mut slice, &directory).await;
    claude_models(&slice, Some(200_000), 2, &["claude-sonnet-x"]);
    assert_eq!(choose_model(&slice, serde_json::json!({"model": "claude/claude-sonnet-x"})).unwrap_err().code, "conflict", "a task that can start keeps its model");
    assert_eq!(running_model(&slice), "claude-fixture");

    let mut slice = Slice::new();
    let directory = task_worktree(&slice);
    stopped_on_a_gone_model(&mut slice, &directory).await;
    assert_eq!(choose_model(&slice, serde_json::json!({"model": "claude/claude-nova-9"})).unwrap_err().code, "invalid_input", "a model the account does not offer");
    assert_eq!(running_model(&slice), "claude-fixture");

    let mut slice = Slice::new();
    let directory = task_worktree(&slice);
    let session = resting_in(&mut slice, &directory).await;
    slice.hosts.forget(&session);
    slice.hosts.model().set_claude_broken(TASK, true);
    assert!(told(&slice).await.is_none());
    slice.domain.stop_sdk_owners();
    assert!(cannot_start(&slice.domain).is_some());
    assert_eq!(choose_model(&slice, serde_json::json!({"model": "claude/claude-fixture"})).unwrap_err().code, "conflict", "a task whose model is still offered tries again with it");
    assert_eq!(running_model(&slice), "claude-fixture");
}

// spec: session-recovery/never-starts/new-session-never-starts-cannot-start [unit]
#[cfg(not(feature = "real-hosts"))]
#[tokio::test(flavor = "multi_thread")]
async fn a_new_session_claude_never_starts_in_either_is_the_orchestrators_case() {
    let mut slice = Slice::new();
    let directory = task_worktree(&slice);
    let session = resting_in(&mut slice, &directory).await;
    slice.hosts.forget(&session);
    slice.hosts.model().set_claude_broken(TASK, true);
    // The change of session is still open when the owner of the new session reads as ended and gives
    // the task up: a pass over the changes that lands there must start no host for a task that is
    // being given up.
    let (runtime, handle): (std::sync::Arc<dyn alondra_engine_ports::Runtime>, _) = (slice.domain.clone(), tokio::runtime::Handle::current());
    slice.domain.before_owner_gives_up(move || {
        handle.block_on(crate::provider_transition::advance(&runtime, &TaskId::from(TASK))).expect("the pass over the open change");
    });
    assert!(told(&slice).await.is_none(), "no card stops the task");
    slice.domain.stop_sdk_owners();
    let state = slice.domain.state().unwrap();
    let task = &state.tasks[&TaskId::from(TASK)];
    assert!(cannot_start(&slice.domain).is_some() && task.owns_slot() && !task.queued() && state.slots().is_empty(), "it lends its slot: {:?}", task.slot);
    let each = alondra_domain_model::HOST_FAILURES_IN_A_ROW as usize;
    assert_eq!(task.host_failures.ends.len(), 2 * each);
    assert_eq!(slice.hosts.model().hosts_of(TASK).len(), 1 + 2 * each, "{each} hosts of the resumed session and {each} of the new one after the first");
}

// spec: session-recovery/never-starts/cannot-start-tries-again [unit]
#[cfg(not(feature = "real-hosts"))]
#[tokio::test(flavor = "multi_thread")]
async fn a_task_whose_new_session_never_opened_gets_a_host_when_it_is_tried_again() {
    let mut slice = Slice::new();
    let directory = task_worktree(&slice);
    let session = resting_in(&mut slice, &directory).await;
    slice.hosts.forget(&session);
    slice.hosts.model().set_claude_broken(TASK, true);
    assert!(told(&slice).await.is_none(), "no card stops the task");
    slice.domain.stop_sdk_owners();
    assert!(cannot_start(&slice.domain).is_some());
    let hosts = slice.hosts.model().hosts_of(TASK).len();
    slice.hosts.model().set_claude_broken(TASK, false);
    let read = slice.prompts().len();
    let mut changed = slice.domain.subscribe();
    slice.domain.admission().tune(crate::admission::Tuning { spacing: 0, limit: Some(crate::admission::Limit::Fixed(0)) });
    try_again(&slice.domain, &slice._home).await;
    assert_eq!(slice.hosts.model().hosts_of(TASK).len(), hosts + 1, "one host starts in the slot the task kept, though the gate has room for no other");
    while slice.prompts().len() == read {
        let _ = tokio::time::timeout(std::time::Duration::from_millis(100), changed.changed()).await;
    }
    slice.domain.stop_sdk_owners();
    let prompts = slice.prompts();
    let handed: Vec<bool> = prompts[read..].iter().map(|prompt| prompt.contains("Alondra task context (this session continues the previous one of this task)")).collect();
    assert!(handed[0], "the session that opens at last takes over from the one before: {prompts:?}");
    assert!(!handed[1..].contains(&true), "it is told once: {prompts:?}");
}

// spec: session-recovery/launch-check/two-launches-one-recovery [unit]
#[cfg(not(feature = "real-hosts"))]
#[tokio::test(flavor = "multi_thread")]
async fn a_try_again_and_the_owners_replacement_at_once_recreate_the_folder_and_start_one_new_session() {
    let mut slice = Slice::new();
    let directory = task_worktree(&slice);
    let session = resting_in(&mut slice, &directory).await;
    slice.domain.stop_sdk_owners();
    std::fs::remove_dir_all(&directory).unwrap();
    let starts_before = slice.starts().len();
    let runtime: std::sync::Arc<dyn alondra_engine_ports::Runtime> = slice.domain.clone();
    let task = TaskId::from(TASK);
    let taken_over = |launch: &(dyn Fn() -> Result<Driver, Failed> + Sync)| {
        let _turn = TakeoverTurn::wait(&*runtime, &task);
        if owned_now(&*runtime, &task) {
            return;
        }
        if let Ok(driver) = launch() {
            slice.domain.add_sdk_owner(Owner::spawn(driver));
        }
    };
    std::thread::scope(|threads| {
        threads.spawn(|| taken_over(&|| adopt(runtime.clone(), &slice.backend, task.clone(), Some(&slice.plugin))));
        threads.spawn(|| taken_over(&|| take_host(runtime.clone(), &slice.backend, task.clone(), Some(&slice.plugin), true, true, true).and_then(|driver| driver.ok_or_else(|| Failed::new("the ended host was not replaced".into())))));
    });
    assert!(directory.join(".git").is_file(), "the folder is made again");
    finish_the_change(&slice.domain).await;
    let running = slice.hosts.model().hosts_of(TASK).into_iter().filter(|host| host.alive()).count();
    slice.domain.stop_sdk_owners();
    let starts = slice.starts();
    assert_eq!(starts.len(), starts_before + 1, "exactly one new session started: {starts:?}");
    started_a_new_session(&slice, &session);
    assert_eq!(running, 1, "exactly one host runs for the task");
    assert!(open_card(&slice.domain, HOST_LOST_PREFIX).is_none(), "the user has no card");
}

// spec: session-recovery/launch-check/restart-mid-recovery [unit]
#[cfg(not(feature = "real-hosts"))]
#[tokio::test(flavor = "multi_thread")]
async fn the_recovery_outlives_a_restart() {
    let mut slice = Slice::new();
    let directory = task_worktree(&slice);
    let session = resting_in(&mut slice, &directory).await;
    slice.domain.stop_sdk_owners();
    std::fs::remove_dir_all(&directory).unwrap();
    let task = TaskId::from(TASK);
    let runtime: std::sync::Arc<dyn alondra_engine_ports::Runtime> = slice.domain.clone();
    let scope = alondra_store::AuthorityScope::new(slice.domain.state().unwrap().data_epoch.clone()).unwrap();
    let conversation = crate::sdk_owner::session_refresh::Conversation { native_environment: slice.backend.native_environment.clone(), directory: directory.to_str().unwrap().to_owned() };
    let asked = crate::sdk_owner::session_recovery::before_launch(&runtime, &task, &host_directory(&slice), &conversation, true, &scope, &mut || None);
    assert!(asked.is_err(), "the launch asks for the new session instead of resuming one");
    let asked = slice.domain.store.lock_or_exit("the domain store").latest_provider_transition(&task).unwrap().expect("the new session's transition").plan.id;
    assert!(directory.join(".git").is_file());
    let restarted = slice.restart();
    let again = restarted.store.lock_or_exit("the domain store").latest_provider_transition(&task).unwrap().expect("the transition outlives the restart").plan.id;
    assert_eq!(again, asked, "a restart in the middle asks for no other new session");
    let starts_before = slice.starts().len();
    restarted.enable_sdk(slice.backend.clone());
    finish_the_change(&restarted).await;
    restarted.stop_sdk_owners();
    let starts = slice.starts();
    assert_eq!(starts.len(), starts_before + 1, "exactly one new session starts after the restart: {starts:?}");
    started_a_new_session(&slice, &session);
    assert!(directory.join(".git").is_file(), "the folder made before the restart is the one the session starts in");
}

// spec: session-recovery/launch-check/every-launch-checks [unit]
// spec: session-recovery/old-cards/waiting-task-with-deleted-folder-starts [unit]
#[cfg(not(feature = "real-hosts"))]
#[tokio::test(flavor = "multi_thread")]
async fn a_first_host_whose_folder_was_deleted_while_the_task_waited_starts_in_a_folder_made_again() {
    let mut slice = Slice::new();
    let directory = task_worktree(&slice);
    std::fs::remove_dir_all(&directory).unwrap();
    let mut driver = first_host_in(&mut slice, &directory);
    slice.settle(&mut driver);
    assert!(directory.join(".git").is_file(), "the folder is back before the host starts");
    let starts = slice.starts();
    assert_eq!(starts.len(), 1, "one host starts: {starts:?}");
    assert!(starts[0]["resume"].is_null(), "{starts:?}");
    assert_eq!(fresh_session(&slice), Some(FreshSessionCause::WorktreeRecreatedFromBranch));
    assert!(open_card(&slice.domain, HOST_LOST_PREFIX).is_none(), "the user has no card");
    slice.domain.add_sdk_owner(Owner::spawn(driver));
    slice.domain.stop_sdk_owners();
}

// spec: session-recovery/launch-check/every-launch-checks [unit]
#[cfg(not(feature = "real-hosts"))]
#[tokio::test(flavor = "multi_thread")]
async fn the_takeover_after_a_restart_makes_a_deleted_folder_again_before_any_host_starts_in_a_new_session() {
    let mut slice = Slice::new();
    let directory = task_worktree(&slice);
    let session = resting_in(&mut slice, &directory).await;
    slice.domain.stop_sdk_owners();
    std::fs::remove_dir_all(&directory).unwrap();
    let restarted = slice.restart();
    restarted.enable_sdk(slice.backend.clone());
    let taken = adopt(restarted.clone(), &slice.backend, TASK.into(), Some(&slice.plugin));
    assert!(taken.err().is_some_and(|failed| failed.stepped_aside), "the takeover asks for a new session instead of resuming one");
    assert!(directory.join(".git").is_file(), "the folder is back before any host starts");
    assert_eq!(slice.starts().len(), 1, "no host started yet: {:?}", slice.starts());
    finish_the_change(&restarted).await;
    restarted.stop_sdk_owners();
    assert_eq!(slice.starts().len(), 2, "{:?}", slice.starts());
    started_a_new_session(&slice, &session);
}

// spec: session-recovery/launch-check/every-launch-checks [unit]
#[cfg(not(feature = "real-hosts"))]
#[tokio::test(flavor = "multi_thread")]
async fn a_launch_that_carries_the_session_to_another_account_makes_a_deleted_folder_again_before_the_host_starts() {
    let mut slice = Slice::new();
    let directory = task_worktree(&slice);
    let session = resting_in(&mut slice, &directory).await;
    slice.domain.stop_sdk_owners();
    std::fs::remove_dir_all(&directory).unwrap();
    let launch = Launch {
        task: TASK.into(), name: "Release notes".into(), directory: directory.to_str().unwrap().into(), prompt: "go on".into(), plugin: slice.plugin.clone(),
        options: LaunchOptions { provider: Provider::Claude, model: Some("claude-fixture".into()), effort: Some("high".into()), selection: Some(claude_selection()), ..LaunchOptions::default() },
        model: None, account: AccountId::default_account(),
    };
    let carried = continue_session(slice.domain.clone(), &slice.backend, launch, Continuation::Native { session });
    assert!(directory.join(".git").is_file(), "the folder is back before the host starts");
    drop(carried);
}

// spec: session-recovery/launch-check/folder-missing-branch-only-on-remote [unit]
#[cfg(not(feature = "real-hosts"))]
#[tokio::test(flavor = "multi_thread")]
async fn a_folder_whose_branch_only_the_remote_has_is_made_again_from_the_remote_branch() {
    let mut slice = Slice::new();
    let directory = task_worktree(&slice);
    let session = resting_in(&mut slice, &directory).await;
    alondra_engine_doubles::worktrees::testing::only_on_the_remote(&directory, &alondra_engine_ports::worktrees::slug(TASK));
    std::fs::remove_dir_all(&directory).unwrap();
    assert!(told(&slice).await.is_none(), "the user has no new card");
    slice.domain.stop_sdk_owners();
    assert!(directory.join(".git").is_file(), "the folder is back");
    started_a_new_session(&slice, &session);
    assert_eq!(fresh_session(&slice), Some(FreshSessionCause::WorktreeRecreatedFromBranch), "from the remote's copy of the branch, not from the base");
}

// spec: session-recovery/never-starts/full-disk-waits [unit]
#[cfg(not(feature = "real-hosts"))]
#[tokio::test(flavor = "multi_thread")]
async fn a_folder_that_cannot_be_made_again_for_want_of_disk_waits_for_room_without_a_card() {
    let mut slice = Slice::new();
    let directory = task_worktree(&slice);
    let session = resting_in(&mut slice, &directory).await;
    std::fs::remove_dir_all(&directory).unwrap();
    alondra_engine_doubles::worktrees::testing::recreating_fails(&directory, Some("fatal: No space left on device"));
    tell(&slice, TASK, TOLD).await;
    let task = TaskId::from(TASK);
    while !slice.domain.sdk_owners().waiting_for_space.lock().unwrap().contains(&task) {
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert!(open_card(&slice.domain, HOST_LOST_PREFIX).is_none(), "a full disk is no card");
    assert_eq!(slice.starts().len(), 1, "no host started in the meantime");
    alondra_engine_doubles::worktrees::testing::recreating_fails(&directory, None);
    retake_waiting_for_space(&*slice.domain);
    assert!(settled(&slice).await.is_none());
    slice.domain.stop_sdk_owners();
    assert!(directory.join(".git").is_file(), "the folder is made once there is room");
    started_a_new_session(&slice, &session);
}

// spec: session-recovery/launch-check/never-resumes-blind [unit]
#[cfg(not(feature = "real-hosts"))]
#[tokio::test(flavor = "multi_thread")]
async fn a_task_that_never_finished_a_turn_starts_a_new_session_from_its_records_instead_of_resuming_one_that_cannot_open() {
    let mission = "Write the notes of the next release";
    let mut slice = Slice::with_request_body(crate::engine_tests::SliceHosts::default(), "domain.sqlite", mission);
    let directory = task_worktree(&slice);
    let mut driver = first_host_told(&mut slice, &directory, "consume-and-hold");
    slice.until_working(&mut driver);
    let session = slice.starts()[0]["session"].as_str().unwrap().to_owned();
    slice.kill_host_and_daemon(driver);
    if alondra_engine_ports::claude_history::transcript(&slice.backend.native_environment, &session, &directory).is_some() {
        lose_the_transcript(&slice, &directory, &session);
    } else {
        slice.hosts.forget(&session);
    }
    let restarted = slice.restart();
    restarted.enable_sdk(slice.backend.clone());
    let taken = adopt(restarted.clone(), &slice.backend, TASK.into(), Some(&slice.plugin));
    assert!(taken.err().is_some_and(|failed| failed.stepped_aside), "the takeover asks for a new session instead of resuming one");
    finish_the_change(&restarted).await;
    restarted.stop_sdk_owners();
    let starts = slice.starts();
    let last = starts.last().unwrap();
    assert!(last["resume"].is_null() && last["session"].as_str() != Some(session.as_str()), "a new session, not the one that cannot open: {starts:?}");
    assert!(starts.iter().skip(1).all(|start| start["resume"].as_str() != Some(session.as_str())), "no host resumes it: {starts:?}");
    let prompts = slice.prompts();
    let (handover, _) = prompts.last().unwrap().split_once("Current input:\n").expect("the handover comes before the input");
    let records = slice._home.join("files/tasks").join(TASK).join("task-records.md");
    assert!(handover.contains("Alondra task context") && handover.contains(&records.display().to_string()), "the new session starts from the handover: {prompts:?}");
    assert!(std::fs::read_to_string(&records).unwrap().contains(mission), "the records file holds the mission");
}

// spec: session-recovery/launch-check/never-resumes-blind [unit]
#[cfg(not(feature = "real-hosts"))]
#[tokio::test(flavor = "multi_thread")]
async fn while_a_change_of_session_is_under_way_no_host_resumes_the_session_that_cannot_open() {
    let mut slice = Slice::new();
    let directory = task_worktree(&slice);
    let session = resting_in(&mut slice, &directory).await;
    lose_the_transcript(&slice, &directory, &session);
    ask_for_a_new_session(&slice, FreshSessionCause::TranscriptDeleted);
    let before = slice.starts().len();
    tell(&slice, TASK, TOLD).await;
    assert_eq!(slice.starts().len(), before, "no host launches while the change is under way: {:?}", slice.starts());
    assert!(settled(&slice).await.is_none());
    slice.domain.stop_sdk_owners();
    assert!(slice.starts().iter().skip(1).all(|start| start["resume"].as_str() != Some(session.as_str())), "no host resumed it: {:?}", slice.starts());
    started_a_new_session(&slice, &session);
}

// spec: session-recovery/launch-check/never-resumes-blind [unit]
// spec: session-recovery/never-starts/new-session-cancelled-cannot-start [unit]
#[cfg(not(feature = "real-hosts"))]
#[tokio::test(flavor = "multi_thread")]
async fn after_an_aborted_new_session_the_next_launch_starts_another_with_the_handover() {
    for cause in [FreshSessionCause::TranscriptDeleted, FreshSessionCause::WorktreeRecreatedFromBranch, FreshSessionCause::ResumedSessionNeverStarted] {
        let mut slice = Slice::new();
        let directory = task_worktree(&slice);
        let session = resting_in(&mut slice, &directory).await;
        if cause == FreshSessionCause::TranscriptDeleted {
            lose_the_transcript(&slice, &directory, &session);
        }
        ask_for_a_new_session(&slice, cause.clone());
        crate::provider_transition::abort(&*slice.domain, &TaskId::from(TASK), "the earlier new session was aborted", false, false).unwrap();
        assert!(told(&slice).await.is_none(), "the user has no new card ({cause:?})");
        assert_eq!(fresh_session(&slice), Some(cause.clone()), "the later launch took the task over with the cause that was cancelled");
        assert_eq!(slice.domain.state().unwrap().tasks[&TaskId::from(TASK)].cancelled_new_session, None, "and nothing of the cancelled one is left to ask again ({cause:?})");
        slice.domain.stop_sdk_owners();
        assert!(slice.starts().iter().skip(1).all(|start| start["resume"].as_str() != Some(session.as_str())), "no host resumed it ({cause:?}): {:?}", slice.starts());
        started_a_new_session(&slice, &session);
        opens_with_the_handover(slice.prompts().last().unwrap(), TOLD);
    }
}

// spec: session-recovery/never-starts/new-session-cancelled-cannot-start [unit]
#[cfg(not(feature = "real-hosts"))]
#[tokio::test(flavor = "multi_thread")]
async fn a_new_session_cancelled_before_any_host_starts_is_the_orchestrators_case_and_nothing_asks_for_it_again() {
    let mut slice = Slice::new();
    let directory = task_worktree(&slice);
    let session = resting_in(&mut slice, &directory).await;
    lose_the_transcript(&slice, &directory, &session);
    tell(&slice, TASK, TOLD).await;
    let task = TaskId::from(TASK);
    let mut changed = slice.domain.subscribe();
    while slice.domain.store.lock_or_exit("the domain store").provider_transition(&task).unwrap().is_none() {
        let _ = tokio::time::timeout(std::time::Duration::from_millis(100), changed.changed()).await;
    }
    let before = slice.starts().len();
    crate::provider_transition::abort(&*slice.domain, &task, "could not prepare the handover", false, false).unwrap();
    assert!(open_card(&slice.domain, HOST_LOST_PREFIX).is_none());
    let case = cannot_start(&slice.domain).expect("the orchestrator has the case");
    assert!(case.contains("could not prepare the handover"), "the case holds the cause: {case}");
    assert_eq!(fresh_session(&slice), None, "the task does not say a new session took over when none did");
    let runtime: std::sync::Arc<dyn alondra_engine_ports::Runtime> = slice.domain.clone();
    crate::provider_transition::pass(&runtime).await;
    assert!(slice.domain.store.lock_or_exit("the domain store").provider_transition(&task).unwrap().is_none(), "nothing asks for the new session again on its own");
    slice.domain.stop_sdk_owners();
    assert_eq!(slice.starts().len(), before, "no host started: {:?}", slice.starts());
}

// spec: session-recovery/host-outcome/what-counts [unit]
#[cfg(not(feature = "real-hosts"))]
#[tokio::test(flavor = "multi_thread")]
async fn a_replacement_whose_owner_fails_is_stopped_and_replaced_as_one_more_failure() {
    let slice = Slice::new();
    let mut driver = slice.launch_with("consume-and-hold");
    slice.until_working(&mut driver);
    slice.kill_host_and_daemon(driver);
    let restarted = slice.restart();
    let mut resumed = slice.take_over(&restarted);
    let processes = slice.hosts.watch(resumed.worker.host_group().unwrap());
    let before = restarted.state().unwrap().tasks[&TaskId::from(TASK)].host_failures.in_row;
    resumed.fail_next_step = true;
    assert!(resumed.step(&|| false).is_err());
    let mut next = resumed.replace_ended_host(&slice.backend, Some(&slice.plugin)).unwrap();
    assert!(!processes.runs(), "the replacement's host survived its owner");
    let state = restarted.state().unwrap();
    let failures = &state.tasks[&TaskId::from(TASK)].host_failures;
    assert_eq!((failures.in_row, failures.ends.last().unwrap().outcome), (before + 1, HostOutcome::StoppedByAlondra));
    assert!(open_card(&restarted, HOST_LOST_PREFIX).is_none());
    next.stop().unwrap();
}

/// Alondra died, so its owner recorded nothing, and starts again while the task's host process still
/// holds its lock and no owner attached.
// spec: session-recovery/host-outcome/unknown-liveness-frees-nothing [unit]
#[cfg(not(feature = "real-hosts"))]
#[tokio::test(flavor = "multi_thread")]
async fn a_host_alondra_cannot_reach_yet_keeps_its_slot_and_its_folder_and_no_other_host_starts() {
    let mut slice = Slice::new();
    let directory = task_worktree(&slice);
    let path = directory.to_str().unwrap().to_owned();
    slice.run(&system(), "worktree", Command::RecordTaskWorktree { task_id: TASK.into(), path, origin: WorktreeOrigin::Task, branch: None });
    let mut driver = first_host_told(&mut slice, &directory, "consume-and-hold");
    slice.until_working(&mut driver);
    let agent = driver.agent().clone();
    assert_eq!(slice.domain.state().unwrap().tasks[&TaskId::from(TASK)].slot.host(), driver.incarnation, "the first host is recorded");
    assert!(driver.incarnation.is_some());
    driver.hold_ended = true;
    drop(driver);
    slice.domain = slice.restart();
    enable(&slice);
    let held = |held: bool| {
        let mut by_hand = slice.domain.sdk_owners().driven_by_hand.lock().unwrap();
        if held { by_hand.insert(agent.clone()) } else { by_hand.remove(&agent) }
    };
    let slot = || { let state = slice.domain.state().unwrap(); let task = &state.tasks[&TaskId::from(TASK)]; (task.slot.liveness(), task.owns_slot()) };
    held(true);
    adopt_all(&(slice.domain.clone() as std::sync::Arc<dyn alondra_engine_ports::Runtime>), &slice.backend);
    held(false);
    assert_eq!(slot(), (Liveness::Unknown, true), "its process still holds its lock");

    tell(&slice, TASK, TOLD).await;
    let home = slice.domain.home().to_path_buf();
    crate::admission::pass(&*slice.domain, &home).await.unwrap();
    assert_eq!(crate::engine::EngineOf::engine(&*slice.domain).release_waiting_worktrees(&mut Default::default(), true).await.0, 0);
    slice.domain.join_retakes();

    assert_eq!(slot(), (Liveness::Unknown, true));
    assert!(directory.is_dir(), "its folder is on disk");
    assert_eq!(slice.starts().len(), 1, "no other host started: {:?}", slice.starts());
    slice.domain.add_sdk_owner(Owner::spawn(slice.take_over(&slice.domain)));
    assert_eq!(slot(), (Liveness::Alive, true), "its owner attached");
    slice.domain.stop_sdk_owners();
}

// spec: session-recovery/host-outcome/missing-session-goes-anew [unit]
#[cfg(not(feature = "real-hosts"))]
#[tokio::test(flavor = "multi_thread")]
async fn a_host_that_exits_because_its_session_is_gone_goes_on_in_a_new_one_at_once() {
    let mut slice = Slice::new();
    let directory = task_worktree(&slice);
    let mut driver = first_host_told(&mut slice, &directory, "consume-and-hold");
    slice.until_working(&mut driver);
    let session = slice.starts().last().unwrap()["session"].as_str().unwrap().to_owned();
    slice.kill_host_and_daemon(driver);
    lose_the_transcript(&slice, &directory, &session);
    slice.domain = slice.restart();
    enable(&slice);
    adopt_all(&(slice.domain.clone() as std::sync::Arc<dyn alondra_engine_ports::Runtime>), &slice.backend);
    slice.domain.join_retakes();
    let failures = slice.domain.state().unwrap().tasks[&TaskId::from(TASK)].host_failures.clone();
    assert_eq!(failures.missing.as_deref(), Some(session.as_str()), "{failures:?}");
    assert_eq!(failures.ends.last().unwrap().outcome, HostOutcome::SessionMissing);
    tell(&slice, TASK, TOLD).await;
    assert!(settled(&slice).await.is_none(), "no card stops the task");
    slice.domain.stop_sdk_owners();
    assert!(cannot_start(&slice.domain).is_none());
    started_a_new_session(&slice, &session);
    assert!(slice.starts().iter().skip(1).all(|start| start["resume"].as_str() != Some(session.as_str())), "no host resumed it: {:?}", slice.starts());
    took_the_handover_before(&slice, TOLD);
}

/// The host's process died with the daemon, which recorded nothing of it.
// spec: session-recovery/host-outcome/gone-process-is-dead [unit]
// spec: session-recovery/host-outcome/exit-without-result-is-a-failure [unit]
#[cfg(not(feature = "real-hosts"))]
#[tokio::test(flavor = "multi_thread")]
async fn a_host_whose_process_is_gone_is_dead_when_alondra_starts_and_counts_as_a_failure() {
    let mut slice = Slice::new();
    let directory = task_worktree(&slice);
    let mut driver = first_host_told(&mut slice, &directory, "consume-and-hold");
    slice.until_working(&mut driver);
    let agent = driver.agent().clone();
    slice.hosts.kill(driver.worker.host_group().unwrap());
    driver.hold_ended = true;
    drop(driver);
    slice.domain = slice.restart();
    enable(&slice);
    let slot = || { let state = slice.domain.state().unwrap(); let task = &state.tasks[&TaskId::from(TASK)]; (task.slot.liveness(), task.owns_slot()) };
    assert_ne!(slot().0, Liveness::Dead, "nothing recorded its death");
    slice.domain.sdk_owners().driven_by_hand.lock().unwrap().insert(agent.clone());
    adopt_all(&(slice.domain.clone() as std::sync::Arc<dyn alondra_engine_ports::Runtime>), &slice.backend);
    slice.domain.sdk_owners().driven_by_hand.lock().unwrap().remove(&agent);
    assert_eq!(slot(), (Liveness::Dead, true));

    let mut next = slice.take_over(&slice.domain);
    let state = slice.domain.state().unwrap();
    let failures = &state.tasks[&TaskId::from(TASK)].host_failures;
    assert_eq!((failures.in_row, failures.ends.last().unwrap().outcome), (1, HostOutcome::EndedWithoutResult));
    assert!(state.open_user_card(&TASK.into()).is_none());
    next.stop().unwrap();
}

/// A card as version 0.3.102 left it: the task stopped, and cancelling was all it offered.
// spec: session-recovery/host-outcome/old-stop-cards-close [unit]
#[cfg(not(feature = "real-hosts"))]
#[tokio::test(flavor = "multi_thread")]
async fn a_task_an_earlier_release_stopped_on_its_lost_folder_gets_one_and_a_new_session_after_the_update() {
    let mut slice = Slice::new();
    let directory = task_worktree(&slice);
    let session = resting_in(&mut slice, &directory).await;
    slice.domain.stop_sdk_owners();
    slice.domain = slice.restart();
    slice.run(&system(), "told", Command::TellNode { task_id: TASK.into(), text: TOLD.into(), from_user: true, answers: None });
    slice.run(&system(), "stopped", Command::RecordHostLost { task_id: TASK.into(), reason: "its work folder was deleted".into(), quiet: false, signed_out: true, node: None, cause: None, release: String::new() });
    let card = open_card(&slice.domain, HOST_LOST_PREFIX).expect("the task holds on a card").id;
    let left = slice.observer().execute(
        "UPDATE interactions SET system_card=?1, options=(SELECT json_group_array(json(value)) FROM json_each(options) WHERE value->>'id'=?2) WHERE id=?3",
        [serde_json::to_string(&SystemCard::WorktreeUnrecoverable).unwrap(), alondra_domain_model::CANCEL_TASK.to_owned(), card.0.clone()]).unwrap();
    assert_eq!(left, 1);
    std::fs::remove_dir_all(&directory).unwrap();

    slice.domain = slice.restart();
    assert_eq!(options_of(&open_card(&slice.domain, HOST_LOST_PREFIX).unwrap()), [alondra_domain_model::CANCEL_TASK]);
    enable(&slice);
    claude_ready(&slice);
    assert!(open_card(&slice.domain, HOST_LOST_PREFIX).is_some(), "an account that is signed in does not close it");
    adopt_all(&(slice.domain.clone() as std::sync::Arc<dyn alondra_engine_ports::Runtime>), &slice.backend);
    assert!(slice.domain.state().unwrap().interactions[&card].withdrawn);
    let home = slice.domain.home().to_path_buf();
    crate::admission::pass(&*slice.domain, &home).await.unwrap();
    assert!(settled(&slice).await.is_none(), "no new card");
    slice.domain.stop_sdk_owners();

    assert!(directory.join(".git").is_file(), "the folder is back");
    assert!(cannot_start(&slice.domain).is_none());
    started_a_new_session(&slice, &session);
    took_the_handover_before(&slice, TOLD);
    assert!(slice.domain.state().unwrap().open_user_card(&TASK.into()).is_none(), "the user has no new card");
}

#[cfg(not(feature = "real-hosts"))]
fn options_of(card: &Interaction) -> Vec<String> {
    let InteractionPayload::Question { options, .. } = &card.payload else { panic!("a question") };
    options.iter().map(|option| option.id.clone()).collect()
}

/// From now on every launch whose startup data resumes `session`, or every launch with none named,
/// is refused for `refusal` before its host starts, as Alondra refuses startup data that is empty or
/// over 64 KiB.
#[cfg(not(feature = "real-hosts"))]
fn refuse_launches(slice: &Slice, refusal: alondra_engine_ports::agent_host::LaunchRefusal, session: Option<&str>) {
    let session = session.map(str::to_owned);
    slice.hosts.hosts.refuse_startup_data(Some((refusal, Box::new(move |bootstrap: &[u8]| {
        let bootstrap: serde_json::Value = serde_json::from_slice(bootstrap).unwrap_or_default();
        session.as_deref().is_none_or(|session| bootstrap["native"]["session_id"].as_str() == Some(session))
    }))));
}

/// The task's account reads its catalog again, offering only `model`.
#[cfg(not(feature = "real-hosts"))]
fn catalog_read_again(slice: &Slice, revision: &str, model: &str) {
    slice.run(&system(), &format!("catalog-{revision}"), Command::RecordModelCatalog { catalog: alondra_core::model_selection::AccountModelCatalog {
        account: alondra_core::accounts::AccountKey::native(alondra_core::accounts::Provider::Claude), revision: revision.into(), measured_at: 2, native_default: Some(model.into()),
        models: vec![alondra_core::model_selection::CatalogModel { model: model.into(), display_name: model.into(), reasoning_efforts: vec!["high".into()], default_reasoning_effort: Some("high".into()), context_window: Some(200_000), input_modalities: vec!["text".into()], is_default: true, hidden: false }],
    } });
}

/// The model and effort the task runs, and the reading of the catalog they were chosen from.
#[cfg(not(feature = "real-hosts"))]
fn running(slice: &Slice) -> (String, Option<String>, String) {
    let effective = slice.domain.state().unwrap().tasks[&TaskId::from(TASK)].selection.clone().unwrap().effective.unwrap();
    (effective.model.model, effective.reasoning_effort, effective.catalog_revision)
}

// spec: session-recovery/launch-check/catalog-read-again-keeps-model [unit]
#[cfg(not(feature = "real-hosts"))]
#[tokio::test(flavor = "multi_thread")]
async fn a_resting_task_whose_catalog_changed_starts_its_new_session_with_the_same_model() {
    let mut slice = Slice::new();
    let directory = task_worktree(&slice);
    let session = resting_in(&mut slice, &directory).await;
    let (model, effort, _) = running(&slice);
    catalog_read_again(&slice, "read-again", &model);
    lose_the_transcript(&slice, &directory, &session);
    assert!(told(&slice).await.is_none(), "no card stops the task");
    slice.domain.stop_sdk_owners();
    assert_eq!(cannot_start(&slice.domain), None);
    started_a_new_session(&slice, &session);
    took_the_handover_before(&slice, TOLD);
    assert_eq!(running(&slice), (model, effort.clone(), "read-again".into()));
}

// spec: session-recovery/launch-check/catalog-read-while-preparing [unit]
#[cfg(not(feature = "real-hosts"))]
#[tokio::test(flavor = "multi_thread")]
async fn a_catalog_that_changes_while_a_new_session_is_prepared_does_not_stop_it() {
    let mut slice = Slice::new();
    let directory = task_worktree(&slice);
    let session = resting_in(&mut slice, &directory).await;
    let (model, effort, _) = running(&slice);
    lose_the_transcript(&slice, &directory, &session);
    ask_for_a_new_session(&slice, FreshSessionCause::TranscriptDeleted);
    catalog_read_again(&slice, "read-while-preparing", &model);
    assert!(told(&slice).await.is_none(), "no card stops the task");
    slice.domain.stop_sdk_owners();
    started_a_new_session(&slice, &session);
    took_the_handover_before(&slice, TOLD);
    assert_eq!(running(&slice), (model, effort.clone(), "read-while-preparing".into()));
}

// spec: session-recovery/never-starts/model-gone-cannot-start-at-once [unit]
// spec: session-recovery/never-starts/model-offered-again-tries-again [unit]
#[cfg(not(feature = "real-hosts"))]
#[tokio::test(flavor = "multi_thread")]
async fn a_model_the_account_no_longer_offers_stops_the_new_session_at_once_and_keeps_the_model() {
    let mut slice = Slice::new();
    let directory = task_worktree(&slice);
    let session = resting_in(&mut slice, &directory).await;
    let (model, effort, revision) = running(&slice);
    assert_eq!(effort.as_deref(), Some("high"));
    catalog_read_again(&slice, "without-the-model", "claude-another");
    lose_the_transcript(&slice, &directory, &session);
    assert!(told(&slice).await.is_none(), "the user has no card");
    let why = cannot_start(&slice.domain).expect("the task says it cannot start");
    assert!(why.contains(&format!("{model} is not advertised by this account")), "{why}");
    let ends = slice.domain.state().unwrap().tasks[&TaskId::from(TASK)].host_failures.ends.clone();
    assert_eq!(ends.len(), 1, "the same request is not repeated: {ends:?}");
    assert_eq!(slice.starts().len(), 1, "no host runs another model: {:?}", slice.starts());
    assert_eq!(running(&slice), (model.clone(), effort.clone(), revision));

    slice.domain.join_retakes();
    alondra_engine_admission::admission::pass_at(&*slice.domain, &slice._home, alondra_core::now_millis()).await.unwrap();
    catalog_read_again(&slice, "still-without-it", "claude-another");
    alondra_engine_admission::admission::pass_at(&*slice.domain, &slice._home, alondra_core::now_millis()).await.unwrap();
    slice.domain.join_retakes();
    assert!(cannot_start(&slice.domain).is_some(), "a reading without the model tries nothing");
    assert_eq!(slice.starts().len(), 1);

    catalog_read_again(&slice, "with-it-back", &model);
    alondra_engine_admission::admission::pass_at(&*slice.domain, &slice._home, alondra_core::now_millis()).await.unwrap();
    slice.domain.join_retakes();
    assert!(settled(&slice).await.is_none(), "it starts once the model is offered again");
    slice.domain.stop_sdk_owners();
    assert_eq!(cannot_start(&slice.domain), None);
    started_a_new_session(&slice, &session);
    assert_eq!(running(&slice), (model, effort.clone(), "with-it-back".into()));
}

// spec: session-recovery/never-starts/stopped-on-changed-catalog-recovers [unit]
#[cfg(not(feature = "real-hosts"))]
#[tokio::test(flavor = "multi_thread")]
async fn a_task_an_earlier_release_stopped_on_a_changed_catalog_starts_by_itself_after_the_update() {
    let mut slice = Slice::new();
    let directory = task_worktree(&slice);
    let session = resting_in(&mut slice, &directory).await;
    let (model, effort, _) = running(&slice);
    catalog_read_again(&slice, "read-again", &model);
    lose_the_transcript(&slice, &directory, &session);
    tell(&slice, TASK, TOLD).await;
    slice.domain.stop_sdk_owners();
    for attempt in 0..6 {
        slice.run(&system(), &format!("stopped-{attempt}"), Command::RecordHostLost { task_id: TASK.into(), reason: "its new session could not be prepared (The native model catalog changed; refresh the requested model)".into(), quiet: true, signed_out: false, node: None, cause: None, release: "0.0.1".into() });
    }
    assert!(cannot_start(&slice.domain).is_some(), "the task is stuck");

    slice.domain = slice.restart();
    slice.domain.enable_sdk(slice.backend.clone());
    slice.run(&system(), "updated", Command::RecoverStoppedTasks { release: "0.0.2".into() });
    alondra_engine_admission::admission::pass_at(&*slice.domain, &slice._home, alondra_core::now_millis()).await.unwrap();
    slice.domain.join_retakes();
    assert!(settled(&slice).await.is_none(), "no card stops the task");
    slice.domain.stop_sdk_owners();
    assert_eq!(cannot_start(&slice.domain), None);
    started_a_new_session(&slice, &session);
    assert_eq!(running(&slice), (model, effort.clone(), "read-again".into()));
}

/// The Claude account "Work", signed in beside the task's own, with a model the task can run there.
#[cfg(not(feature = "real-hosts"))]
pub(in crate::sdk_owner::tests) fn work_account_too(slice: &Slice) {
    std::fs::write(alondra_core::options::path_in(&slice._home), "[[accounts.claude]]\nid = \"work\"\nname = \"Work\"\n").unwrap();
    std::os::unix::fs::DirBuilderExt::mode(std::fs::DirBuilder::new().recursive(true), 0o700).create(slice._home.join("accounts/work")).unwrap();
    slice.accounts_seen("accounts-with-a-second-one", alondra_core::accounts::AccountState::SignedIn);
    slice.run(&system(), "work-account-catalog", Command::RecordModelCatalog { catalog: alondra_core::model_selection::AccountModelCatalog {
        account: alondra_core::accounts::AccountKey::parse_wire("claude/work").unwrap(), revision: "work-catalog".into(), measured_at: 1, native_default: Some("claude-fixture".into()),
        models: vec![alondra_core::model_selection::CatalogModel { model: "claude-fixture".into(), display_name: "Claude fixture".into(), reasoning_efforts: vec!["high".into()], default_reasoning_effort: Some("high".into()), context_window: Some(200_000), input_modalities: vec!["text".into()], is_default: true, hidden: false }],
    } });
}

#[cfg(not(feature = "real-hosts"))]
fn no_host_resumed(slice: &Slice, session: &str) {
    assert!(slice.starts().iter().skip(1).all(|start| start["resume"].as_str() != Some(session)), "no host resumed {session}: {:?}", slice.starts());
}

// spec: session-recovery/refused-launch/refused-launch-goes-anew [unit]
// spec: session-recovery/refused-launch/empty-startup-data-is-refused-too [unit]
#[cfg(not(feature = "real-hosts"))]
#[tokio::test(flavor = "multi_thread")]
async fn a_launch_refused_for_its_startup_data_goes_on_in_a_new_session_without_a_card() {
    use alondra_engine_ports::agent_host::LaunchRefusal;
    for (refusal, cause) in [(LaunchRefusal::StartupDataTooLarge, RefusedLaunchCause::StartupDataTooLarge), (LaunchRefusal::StartupDataEmpty, RefusedLaunchCause::StartupDataEmpty)] {
        let mut slice = Slice::new();
        let directory = task_worktree(&slice);
        let session = resting_in(&mut slice, &directory).await;
        refuse_launches(&slice, refusal, Some(&session));
        let before = slice.starts().len();
        assert!(told(&slice).await.is_none(), "no card stops the task ({cause:?})");
        slice.domain.stop_sdk_owners();
        assert_eq!(fresh_session(&slice), Some(FreshSessionCause::HostLaunchRefused { cause }), "the refused launch is recorded with its cause");
        assert_eq!(slice.starts().len(), before + 1, "no host started with the refused startup data, and one started in the new session: {:?}", slice.starts());
        started_a_new_session(&slice, &session);
        no_host_resumed(&slice, &session);
        opens_with_the_handover(slice.prompts().last().unwrap(), TOLD);
        assert!(open_card(&slice.domain, HOST_LOST_PREFIX).is_none(), "the user has no new card ({cause:?})");
    }
}

// spec: session-recovery/refused-launch/refused-new-session-card [unit]
// spec: session-recovery/refused-launch/refused-card-move-option-moves [unit]
#[cfg(not(feature = "real-hosts"))]
#[tokio::test(flavor = "multi_thread")]
async fn a_new_session_whose_launch_is_refused_too_stops_on_one_card_and_its_other_account_starts_it_anew_there() {
    let mut slice = Slice::new();
    let directory = task_worktree(&slice);
    let session = resting_in(&mut slice, &directory).await;
    work_account_too(&slice);
    refuse_launches(&slice, alondra_engine_ports::agent_host::LaunchRefusal::StartupDataTooLarge, None);
    let before = slice.starts().len();
    let card = told(&slice).await.expect("the task stops on a card");
    assert_eq!(card.system_card, Some(SystemCard::LaunchRefusedAnew { cause: RefusedLaunchCause::StartupDataTooLarge }));
    let move_to_the_other = format!("{}claude/work", alondra_domain_model::MOVE_TO_PREFIX);
    assert_eq!(options_of(&card), [move_to_the_other.clone(), alondra_domain_model::CANCEL_TASK.to_owned()], "never to try again");
    assert_eq!(slice.domain.read().state().interactions.values().filter(|card| card.id.0.starts_with(HOST_LOST_PREFIX) && !card.withdrawn).count(), 1, "exactly one card");
    assert_eq!(slice.starts().len(), before, "no host started with startup data over the limit: {:?}", slice.starts());
    slice.hosts.hosts.refuse_startup_data(None);
    answer(&slice.domain, &card.id, &move_to_the_other);
    let task = TaskId::from(TASK);
    let runtime: std::sync::Arc<dyn alondra_engine_ports::Runtime> = slice.domain.clone();
    let mut changed = slice.domain.subscribe();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    let mut advanced = None;
    while slice.starts().len() == before {
        assert!(std::time::Instant::now() < deadline, "no host started after the answer; the last advance: {advanced:?}");
        let _ = tokio::time::timeout(std::time::Duration::from_millis(100), changed.changed()).await;
        advanced = Some(crate::provider_transition::advance(&runtime, &task).await);
    }
    slice.domain.stop_sdk_owners();
    assert!(open_card(&slice.domain, HOST_LOST_PREFIX).is_none(), "the card closed");
    assert_eq!(slice.domain.state().unwrap().tasks[&task].account_key().account.to_string(), "work", "the task is on the other account");
    started_a_new_session(&slice, &session);
    no_host_resumed(&slice, &session);
    let first_input = slice.prompts().last().unwrap().clone();
    let (handover, input) = first_input.split_once("Current input:\n").expect("the handover comes before the input");
    assert!(handover.starts_with("Alondra task context") && input.ends_with(TOLD), "the handover comes first: {first_input}");
}

// spec: session-recovery/refused-launch/unreachable-host-counts-as-a-failure [unit]
#[cfg(not(feature = "real-hosts"))]
#[tokio::test(flavor = "multi_thread")]
async fn a_host_that_starts_and_never_answers_counts_once_and_another_takes_the_task_without_a_card() {
    let mut slice = Slice::new();
    let directory = task_worktree(&slice);
    let session = resting_in(&mut slice, &directory).await;
    slice.hosts.hosts.mute_next_host();
    slice.hosts.hold();
    let mut changed = slice.domain.subscribe();
    tell(&slice, TASK, "Rebase on main").await;
    while !slice.prompts().last().is_some_and(|prompt| prompt.ends_with("Rebase on main")) {
        assert!(open_card(&slice.domain, HOST_LOST_PREFIX).is_none(), "no card stops the task");
        let _ = tokio::time::timeout(std::time::Duration::from_millis(100), changed.changed()).await;
    }
    slice.domain.stop_sdk_owners();
    let state = slice.domain.state().unwrap();
    let own = &state.tasks[&TaskId::from(TASK)];
    assert_eq!(own.host_failures.in_row, 1, "the host that never answered is one failure, and its proved death is the same one: {:?}", own.host_failures);
    assert!(own.owns_slot(), "{:?}", own.slot);
    assert_eq!(fresh_session(&slice), None, "no refused launch is recorded and no new session is asked for");
    assert_eq!(slice.starts().last().unwrap()["resume"].as_str(), Some(session.as_str()), "the next host resumes the session: {:?}", slice.starts());
    assert!(open_card(&slice.domain, HOST_LOST_PREFIX).is_none() && cannot_start(&slice.domain).is_none());
}

// spec: session-recovery/refused-launch/two-launches-one-new-session [unit]
#[cfg(not(feature = "real-hosts"))]
#[tokio::test(flavor = "multi_thread")]
async fn a_try_again_and_the_owners_replacement_refused_at_once_start_one_new_session() {
    let mut slice = Slice::new();
    let directory = task_worktree(&slice);
    let session = resting_in(&mut slice, &directory).await;
    slice.domain.stop_sdk_owners();
    refuse_launches(&slice, alondra_engine_ports::agent_host::LaunchRefusal::StartupDataTooLarge, Some(&session));
    let starts_before = slice.starts().len();
    let runtime: std::sync::Arc<dyn alondra_engine_ports::Runtime> = slice.domain.clone();
    let task = TaskId::from(TASK);
    let taken_over = |launch: &(dyn Fn() -> Result<Driver, Failed> + Sync)| {
        let _turn = TakeoverTurn::wait(&*runtime, &task);
        if owned_now(&*runtime, &task) {
            return;
        }
        if let Ok(driver) = launch() {
            slice.domain.add_sdk_owner(Owner::spawn(driver));
        }
    };
    std::thread::scope(|threads| {
        threads.spawn(|| taken_over(&|| adopt(runtime.clone(), &slice.backend, task.clone(), Some(&slice.plugin))));
        threads.spawn(|| taken_over(&|| take_host(runtime.clone(), &slice.backend, task.clone(), Some(&slice.plugin), true, true, true).and_then(|driver| driver.ok_or_else(|| Failed::new("the ended host was not replaced".into())))));
    });
    assert_eq!(slice.domain.store.lock_or_exit("the domain store").provider_transitions().unwrap().len(), 1, "one change of session is asked for");
    finish_the_change(&slice.domain).await;
    let running = slice.hosts.model().hosts_of(TASK).into_iter().filter(|host| host.alive()).count();
    slice.domain.stop_sdk_owners();
    assert_eq!(slice.starts().len(), starts_before + 1, "exactly one new session started: {:?}", slice.starts());
    started_a_new_session(&slice, &session);
    assert_eq!(running, 1, "exactly one host runs for the task");
    assert_eq!(fresh_session(&slice), Some(FreshSessionCause::HostLaunchRefused { cause: RefusedLaunchCause::StartupDataTooLarge }));
    assert!(open_card(&slice.domain, HOST_LOST_PREFIX).is_none(), "the user has no card");
}

// spec: session-recovery/refused-launch/restart-after-refused-launch [unit]
#[cfg(not(feature = "real-hosts"))]
#[tokio::test(flavor = "multi_thread")]
async fn a_restart_between_the_refused_launch_and_its_new_session_starts_one_new_session() {
    let mut slice = Slice::new();
    let directory = task_worktree(&slice);
    let session = resting_in(&mut slice, &directory).await;
    slice.domain.stop_sdk_owners();
    refuse_launches(&slice, alondra_engine_ports::agent_host::LaunchRefusal::StartupDataTooLarge, Some(&session));
    let task = TaskId::from(TASK);
    let taken = adopt(slice.domain.clone(), &slice.backend, task.clone(), Some(&slice.plugin));
    assert!(taken.err().is_some_and(|failed| failed.stepped_aside), "the refused launch asks for a new session and puts no card");
    let asked = slice.domain.store.lock_or_exit("the domain store").latest_provider_transition(&task).unwrap().expect("the new session's change").plan.id;
    let starts_before = slice.starts().len();
    let restarted = slice.restart();
    let again = restarted.store.lock_or_exit("the domain store").latest_provider_transition(&task).unwrap().expect("the change outlives the restart").plan.id;
    assert_eq!(again, asked, "a restart in the middle asks for no other new session");
    restarted.enable_sdk(slice.backend.clone());
    finish_the_change(&restarted).await;
    restarted.stop_sdk_owners();
    assert_eq!(slice.starts().len(), starts_before + 1, "exactly one new session starts after the restart: {:?}", slice.starts());
    started_a_new_session(&slice, &session);
    no_host_resumed(&slice, &session);
}

// spec: session-recovery/refused-launch/old-try-again-card-goes-anew [unit]
#[cfg(not(feature = "real-hosts"))]
#[tokio::test(flavor = "multi_thread")]
async fn try_again_on_the_card_the_previous_version_left_for_a_refused_launch_starts_a_new_session() {
    let mut slice = Slice::new();
    let directory = task_worktree(&slice);
    let mut driver = first_host_in(&mut slice, &directory);
    slice.settle(&mut driver);
    let session = slice.starts().last().unwrap()["session"].as_str().unwrap().to_owned();
    crate::sdk_owner::step_fixtures::instruct(&*slice.domain, "Add the tests first");
    driver.stop().unwrap();
    let task = TaskId::from(TASK);
    lost_on(&*slice.domain, &task, "its new host could not start (the host could not be reached: launching the host: private bootstrap capacity)", true);
    claude_ready(&slice);
    drop(driver);
    let card = open_card(&slice.domain, HOST_LOST_PREFIX).expect("a card with the same Try again the previous version left");
    assert!(options_of(&card).iter().any(|option| option == alondra_domain_model::RETAKE), "{:?}", options_of(&card));
    refuse_launches(&slice, alondra_engine_ports::agent_host::LaunchRefusal::StartupDataTooLarge, Some(&session));
    let before = slice.starts().len();
    answer(&slice.domain, &card.id, alondra_domain_model::RETAKE);
    let mut changed = slice.domain.subscribe();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while slice.domain.store.lock_or_exit("the domain store").latest_provider_transition(&task).unwrap().is_none() {
        assert!(std::time::Instant::now() < deadline, "Try again asked for no new session; cards: {:?}", open_card(&slice.domain, HOST_LOST_PREFIX));
        let _ = tokio::time::timeout(std::time::Duration::from_millis(100), changed.changed()).await;
    }
    finish_the_change(&slice.domain).await;
    slice.domain.stop_sdk_owners();
    assert_eq!(slice.starts().len(), before + 1, "a host started in a new session: {:?}", slice.starts());
    started_a_new_session(&slice, &session);
    no_host_resumed(&slice, &session);
    let prompts = slice.prompts();
    assert!(prompts.get(1).is_some_and(|first_input| first_input.starts_with("Alondra task context")), "the new session starts with the handover: {prompts:?}");
    assert!(open_card(&slice.domain, HOST_LOST_PREFIX).is_none(), "the card closed and the user has no new card");
}

#[cfg(not(feature = "real-hosts"))]
#[path = "broken_worktree_tests.rs"]
mod broken_worktree_tests;

#[cfg(not(feature = "real-hosts"))]
#[path = "moved_worktree_tests.rs"]
mod moved_worktree_tests;

/// A task told to go on whose host died with its message still to be taken.
#[cfg(not(feature = "real-hosts"))]
fn told_with_its_host_gone(slice: &Slice) {
    slice.domain.enable_sdk(slice.backend.clone());
    let mut driver = slice.launch();
    slice.settle(&mut driver);
    instruct(&*slice.domain, "Add the tests first");
    slice.kill_host_and_daemon(driver);
}

/// The cancelled task closes at the first pass, no host of it started besides the `hosts` it had,
/// and it offers no crash report.
#[cfg(not(feature = "real-hosts"))]
async fn closes_with_no_new_host(slice: &Slice, hosts: usize) {
    close_pass(slice).await;
    slice.domain.stop_sdk_owners();
    assert_eq!(slice.hosts.model().hosts_of(TASK).len(), hosts, "no host starts for a cancelled task");
    let state = slice.domain.state().unwrap();
    assert_eq!(state.tasks[&TaskId::from(TASK)].state, TaskState::Cancelled);
    assert_eq!(state.task_failure(&TASK.into()), None, "nothing failed for a crash report to explain");
    assert!(open_card(&slice.domain, alondra_domain_model::HOST_LOST_PREFIX).is_none(), "the user is asked nothing about it");
}

// spec: task-close/cancelled-task/cancel-during-takeover [unit]
// A takeover asked for while the task was open waited its turn, the user cancelled the task, and
// the takeover then started a host only for the close to kill it, which left «Send crash report»
// on the cancelled task.
#[cfg(not(feature = "real-hosts"))]
#[tokio::test(flavor = "multi_thread")]
async fn a_takeover_whose_task_is_cancelled_while_it_waits_its_turn_starts_no_host() {
    let slice = Slice::new();
    told_with_its_host_gone(&slice);
    let hosts = slice.hosts.model().hosts_of(TASK).len();
    let (waits, waiting) = std::sync::mpsc::channel();
    slice.domain.on_takeover_wait(move || { let _ = waits.send(()); });
    let task = TaskId::from(TASK);
    let turn = TakeoverTurn::wait(&*slice.domain, &task);
    crate::sdk_owner::retake(&*slice.domain, TASK.into());
    tokio::task::block_in_place(|| waiting.recv()).expect("the takeover never waited its turn");
    slice.run(&user(), "cancel-while-it-waits", Command::CancelTask { task_id: TASK.into(), reason: None });
    drop(turn);
    slice.domain.join_retakes();
    closes_with_no_new_host(&slice, hosts).await;
}

// spec: task-close/cancelled-task/cancel-during-takeover [unit]
#[cfg(not(feature = "real-hosts"))]
#[tokio::test(flavor = "multi_thread")]
async fn a_takeover_whose_task_is_cancelled_after_it_reserved_its_owner_starts_no_host() {
    use std::sync::mpsc::channel;
    let slice = Slice::new();
    told_with_its_host_gone(&slice);
    let hosts = slice.hosts.model().hosts_of(TASK).len();
    let (reserved, takeover_reserved) = channel();
    let (go, gone) = channel::<()>();
    slice.domain.after_owner_reserved(move || {
        reserved.send(()).unwrap();
        gone.recv().unwrap();
    });
    crate::sdk_owner::retake(&*slice.domain, TASK.into());
    tokio::task::block_in_place(|| takeover_reserved.recv()).expect("the takeover never reserved its owner");
    slice.run(&user(), "cancel-while-reserved", Command::CancelTask { task_id: TASK.into(), reason: None });
    go.send(()).unwrap();
    slice.domain.join_retakes();
    closes_with_no_new_host(&slice, hosts).await;
}

// spec: task-close/cancelled-task/cancel-during-takeover [unit]
#[cfg(not(feature = "real-hosts"))]
#[tokio::test(flavor = "multi_thread")]
async fn an_owner_whose_task_is_cancelled_as_it_replaces_its_ended_host_starts_no_other() {
    use std::sync::mpsc::channel;
    let slice = Slice::new();
    slice.domain.enable_sdk(slice.backend.clone());
    let mut driver = slice.launch();
    slice.settle(&mut driver);
    instruct(&*slice.domain, "Add the tests first");
    let group = driver.worker.host_group().unwrap();
    let hosts = slice.hosts.model().hosts_of(TASK).len();
    let (replacing, replacement) = channel();
    let (go, gone) = channel::<()>();
    slice.domain.before_replacement(move || {
        replacing.send(()).unwrap();
        gone.recv().unwrap();
    });
    slice.hosts.kill(group);
    slice.domain.add_sdk_owner(Owner::spawn(driver));
    tokio::task::block_in_place(|| replacement.recv()).expect("the owner never replaced its ended host");
    slice.run(&user(), "cancel-while-replaced", Command::CancelTask { task_id: TASK.into(), reason: None });
    go.send(()).unwrap();
    closes_with_no_new_host(&slice, hosts).await;
}

fn records_folder(slice: &Slice, folder: &Path, origin: WorktreeOrigin, branch: &str) {
    slice.run(&Actor::System, "folder", Command::RecordTaskWorktree { task_id: TASK.into(), path: folder.to_str().unwrap().into(), origin, branch: Some(branch.into()) });
}

/// The folders the task has open, as it records them.
fn folders(slice: &Slice) -> Vec<String> {
    slice.domain.state().unwrap().tasks[&TaskId::from(TASK)].open_worktrees().map(|(path, _)| path.clone()).collect()
}

fn last_folder(slice: &Slice) -> PathBuf {
    slice.starts().last().unwrap()["cwd"].as_str().unwrap().into()
}

fn no_card(slice: &Slice) {
    let state = slice.domain.state().unwrap();
    assert!(state.interactions.values().all(|card| card.recipient != alondra_domain_model::Recipient::User || !state.open(card)), "the user has no card");
    assert!(cannot_start(&slice.domain).is_none(), "nor has the orchestrator a case");
}

// spec: session-recovery/lost-folder/inherited-folder-recreated [unit]
// spec: session-recovery/lost-folder/message-reaches-the-next-host [unit]
#[cfg(not(feature = "real-hosts"))]
#[tokio::test(flavor = "multi_thread")]
async fn a_message_to_a_task_whose_inherited_folder_was_deleted_reaches_a_new_session_in_that_folder() {
    let mut slice = Slice::new();
    let inherited = alondra_engine_doubles::worktrees::testing::task_worktree(&slice._home.join("repository"), "t-old");
    let session = resting_in(&mut slice, &inherited).await;
    records_folder(&slice, &inherited, WorktreeOrigin::Inherited, "worktree-t-old");
    std::fs::remove_dir_all(&inherited).unwrap();
    assert!(told(&slice).await.is_none(), "no card stops the task");
    slice.domain.stop_sdk_owners();
    assert!(inherited.join(".git").is_file(), "the folder is back where it was");
    started_a_new_session(&slice, &session);
    assert_eq!(last_folder(&slice), inherited);
    assert_eq!(fresh_session(&slice), Some(FreshSessionCause::WorktreeRecreatedFromBranch));
    opens_with_the_handover(slice.prompts().last().unwrap(), TOLD);
    no_card(&slice);
}

// spec: session-recovery/lost-folder/new-folder-on-the-volume [unit]
#[cfg(not(feature = "real-hosts"))]
#[tokio::test(flavor = "multi_thread")]
async fn a_folder_git_cannot_make_again_is_replaced_by_one_on_the_volume_and_the_task_goes_on_there() {
    let mut slice = Slice::new();
    let directory = task_worktree(&slice);
    let session = resting_in(&mut slice, &directory).await;
    records_folder(&slice, &directory, WorktreeOrigin::Task, "worktree-t-sdk");
    let volume = slice._home.join("volume");
    std::fs::create_dir(&volume).unwrap();
    let root = slice.domain.ports().worktrees().capture_root(&volume).unwrap();
    let options = alondra_core::options::path_in(slice.domain.home());
    let written = std::fs::read_to_string(&options).unwrap_or_default();
    std::fs::write(&options, alondra_core::options::with_worktrees_root(&written, Some(&root)).unwrap()).unwrap();
    std::fs::remove_dir_all(&directory).unwrap();
    alondra_engine_doubles::worktrees::testing::recreating_fails(&directory, Some("fatal: could not create leading directories"));
    assert!(told(&slice).await.is_none(), "no card stops the task");
    slice.domain.stop_sdk_owners();
    let folder = last_folder(&slice);
    assert!(folder.starts_with(&root.path) && folder.join(".git").is_file(), "{}", folder.display());
    assert!(!directory.exists(), "nothing is made where git refused");
    assert_eq!(folders(&slice), [folder.to_str().unwrap()], "the task records the new folder in place of the lost one");
    assert_eq!(slice.domain.ports().worktrees().branch_in(&folder).await.as_deref(), Some("worktree-t-sdk"));
    started_a_new_session(&slice, &session);
    assert_eq!(slice.starts().len(), 2, "one new session: {:?}", slice.starts());
    let prompt = slice.prompts().last().unwrap().clone();
    opens_with_the_handover(&prompt, TOLD);
    assert!(prompt.contains(folder.to_str().unwrap()), "the handover names the new folder: {prompt}");
    no_card(&slice);
}

// spec: session-recovery/lost-folder/merged-starts-from-default-branch [unit]
#[cfg(not(feature = "real-hosts"))]
#[tokio::test(flavor = "multi_thread")]
async fn a_lost_folder_whose_pull_request_is_merged_comes_back_from_main_and_its_session_is_told_so() {
    let mut slice = Slice::new();
    let directory = task_worktree(&slice);
    let session = resting_in(&mut slice, &directory).await;
    let agent_id = slice.domain.state().unwrap().tasks[&TaskId::from(TASK)].agent_id.clone().expect("an agent works on the task");
    for (id, number, head) in [("pr-notes", 7, "head-a"), ("pr-index", 8, "head-b")] {
        slice.run(&Actor::Agent { agent_id: agent_id.clone() }, &format!("register-{id}"), Command::RegisterPr {
            task_id: TASK.into(), pr_id: id.into(), host: "github.example.invalid".into(), repository: "synthetic/notes".into(),
            number, head: head.into(), base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None
        });
    }
    slice.run(&Actor::System, "merged", Command::ObservePrState {
        pr_id: "pr-notes".into(), head: "head-a".into(), base: "main".into(), state: PrState::Merged, merged_head: Some("head-a".into()),
    });
    alondra_engine_doubles::worktrees::testing::branch_is_gone(&directory);
    std::fs::remove_dir_all(&directory).unwrap();
    assert!(told(&slice).await.is_none(), "no card stops the task");
    slice.domain.stop_sdk_owners();
    started_a_new_session(&slice, &session);
    assert_eq!(fresh_session(&slice), Some(FreshSessionCause::WorktreeRecreatedFromBase { base: "main".into() }));
    let prompts = slice.prompts();
    assert!(prompts.iter().any(|prompt| prompt.contains("/synthetic/notes/pull/7 (merged)")), "the handover says it is merged: {prompts:?}");
}

// spec: session-recovery/lost-folder/folder-back-is-used [unit]
#[cfg(not(feature = "real-hosts"))]
#[tokio::test(flavor = "multi_thread")]
async fn a_folder_that_came_back_before_the_next_launch_is_the_one_the_host_starts_in() {
    let mut slice = Slice::new();
    let directory = task_worktree(&slice);
    resting_in(&mut slice, &directory).await;
    records_folder(&slice, &directory, WorktreeOrigin::Task, "worktree-t-sdk");
    std::fs::remove_dir_all(&directory).unwrap();
    alondra_engine_doubles::worktrees::testing::recreating_fails(&directory, Some("fatal: nothing may be made here"));
    alondra_engine_doubles::worktrees::make_worktree(&slice._home.join("repository/repo"), &directory).unwrap();
    assert!(told(&slice).await.is_none());
    slice.domain.stop_sdk_owners();
    assert_eq!(last_folder(&slice), directory);
    assert_eq!(folders(&slice), [directory.to_str().unwrap()], "no other folder is made");
    no_card(&slice);
}

/// Tells the task `text` with its host closed, and has the daemon's clock and gate look every 15
/// seconds until a session other than `before` rests or the task cannot start.
#[cfg(not(feature = "real-hosts"))]
async fn told_until_it_rests_anew(slice: &Slice, text: &str, before: &str) {
    tell(slice, TASK, text).await;
    let task = TaskId::from(TASK);
    let runtime: std::sync::Arc<dyn alondra_engine_ports::Runtime> = slice.domain.clone();
    let mut watch = crate::sdk_owner::fixtures::untaken::enforcing_every_deadline();
    loop {
        let open = slice.domain.store.lock_or_exit("the domain store").provider_transition(&task).unwrap().is_some();
        if open {
            match crate::provider_transition::advance(&runtime, &task).await {
                Ok(_) => {}
                Err(error) if error.code == "selection_transition" => {}
                Err(error) => panic!("advancing the transition: {error:?}"),
            }
        } else if cannot_start(&slice.domain).is_some() {
            return;
        } else {
            let lifecycle = lifecycle(&*slice.domain);
            if last_session(slice) != before && lifecycle.turn().is_none() && lifecycle.pending_inputs().is_empty() {
                return;
            }
        }
        crate::obligation_watch::pass(&*slice.domain, &mut watch, alondra_core::now_millis());
        gate_look(slice).await;
        alondra_core::clock::sleep(std::time::Duration::from_secs(15)).await;
    }
}

#[cfg(not(feature = "real-hosts"))]
fn last_session(slice: &Slice) -> String {
    slice.starts().last().unwrap()["session"].as_str().unwrap().to_owned()
}

/// Every session of the task but the one it starts with a turn in is lost as `lose` loses it, with
/// `cause`: two new ones take the task over, and the next loss leaves it unable to start.
#[cfg(not(feature = "real-hosts"))]
async fn new_sessions_run_out(lose: fn(&Slice, &Path, &str), cause: FreshSessionCause) {
    let log = alondra_foundation::log::record_run();
    let mut slice = Slice::new();
    let directory = task_worktree(&slice);
    let mut session = resting_in(&mut slice, &directory).await;
    for message in ["First the changelog.", "Then the notes."] {
        lose(&slice, &directory, &session);
        told_until_it_rests_anew(&slice, message, &session).await;
        assert!(cannot_start(&slice.domain).is_none(), "{message}: {:?}", log.lines());
        started_a_new_session(&slice, &session);
        session = last_session(&slice);
        close_resting_hosts(&slice.domain, &[TASK]).await;
    }
    lose(&slice, &directory, &session);
    told_until_it_rests_anew(&slice, "Last, the tag.", &session).await;
    let case = cannot_start(&slice.domain).expect("the next loss starts no other session");
    slice.domain.stop_sdk_owners();
    assert!(case.contains("2 new sessions in a row could not go on"), "{case}");
    assert!(slice.domain.state().unwrap().open_user_card(&TASK.into()).is_none());
    assert_eq!(slice.starts().iter().filter(|start| start["resume"].is_null()).count(), 3, "the first session and 2 new ones: {:?}", slice.starts());
    let lines = log.lines();
    let started: Vec<&String> = lines.iter().filter(|line| line.contains("starts a new session")).collect();
    assert_eq!(started.len(), 2, "{started:?}");
    for (line, number) in started.iter().zip(["1 of 2", "2 of 2"]) {
        assert!(line.contains(number) && line.contains(cause.key()), "{line}");
    }
}

/// 2026-12-25: each new session gave the result of the turn it started with, which set every count
/// back, so a task whose sessions never went on got one every 15 minutes with nothing to stop it.
// spec: session-recovery/bounded-recovery/new-sessions-are-bounded [unit]
#[cfg(not(feature = "real-hosts"))]
#[test]
fn a_task_whose_resumed_sessions_write_nothing_gets_two_new_ones_and_then_cannot_start() {
    alondra_core::clock::VirtualRuntime::new(1_766_620_800_000).unwrap()
        .block_on(new_sessions_run_out(|slice, _, _| slice.hosts.model().mute_resumed_sessions(TASK), FreshSessionCause::ResumedSessionNeverStarted));
}

// spec: session-recovery/bounded-recovery/new-sessions-are-bounded [unit]
#[cfg(not(feature = "real-hosts"))]
#[test]
fn a_task_that_loses_the_transcript_of_each_session_gets_two_new_ones_and_then_cannot_start() {
    alondra_core::clock::VirtualRuntime::new(1_766_620_800_000).unwrap()
        .block_on(new_sessions_run_out(lose_the_transcript, FreshSessionCause::TranscriptDeleted));
}
