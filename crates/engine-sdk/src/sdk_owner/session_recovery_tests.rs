//! The sdk suite of the component `session-recovery`: what a launch checks before a host resumes a
//! session, what it does when the folder or the transcript is gone, and where a session that does
//! not open goes, by the cause its host ended with.
use super::*;
use alondra_domain_model::{FreshSessionCause, HOST_LOST_PREFIX, StartupCause, SystemCard};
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

/// Waits until Claude read what the task was told or the task stopped on a card, which it returns.
async fn settled(slice: &Slice) -> Option<Interaction> {
    let task = TaskId::from(TASK);
    let mut changed = slice.domain.subscribe();
    loop {
        let open = slice.domain.store.lock_or_exit("the domain store").provider_transition(&task).unwrap().is_some();
        if !open && slice.prompts().last().is_some_and(|prompt| prompt.ends_with(TOLD)) {
            return None;
        }
        if let Some(card) = open_card(&slice.domain, HOST_LOST_PREFIX) {
            return Some(card);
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
    let host_state = host_directory(&slice);
    let (id, _) = runtime.own(scope, |owner| crate::provider_transition::request_refresh(owner, runtime.home(), &task, host_state.clone(), crate::provider_transition::Anew::Fresh(cause.clone()))).unwrap();
    id
}

fn lose_the_transcript(slice: &Slice, directory: &Path, session: &str) {
    let transcript = alondra_engine_ports::claude_history::transcript(&slice.backend.native_environment, session, directory).expect("the session's transcript");
    std::fs::remove_file(transcript).unwrap();
    slice.hosts.forget(session);
}

fn fresh_session(slice: &Slice) -> Option<FreshSessionCause> {
    slice.domain.state().unwrap().tasks[&TaskId::from(TASK)].fresh_session.clone()
}

fn options_of(card: &Interaction) -> Vec<String> {
    let InteractionPayload::Question { options, .. } = &card.payload else { panic!("a question") };
    options.iter().map(|option| option.id.clone()).collect()
}

fn started_a_new_session(slice: &Slice, before: &str) {
    let starts = slice.starts();
    let last = starts.last().unwrap();
    assert!(last["resume"].is_null() && last["session"].as_str() != Some(before), "a new session, not the old one resumed: {starts:?}");
}

// spec: session-recovery.launch-check/both-present-resumes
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

// spec: session-recovery.launch-check/folder-missing-recreated-from-branch
// spec: session-recovery.launch-check/folder-missing-transcript-missing
// spec: session-recovery.launch-check/every-launch-checks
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

// spec: session-recovery.launch-check/folder-missing-transcript-missing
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

// spec: session-recovery.launch-check/transcript-missing-new-session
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

// spec: session-recovery.launch-check/transcript-missing-new-session
// spec: session-recovery.launch-check/transcript-of-another-folder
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

// spec: session-recovery.never-starts/folder-cannot-be-recreated-card
#[cfg(not(feature = "real-hosts"))]
#[tokio::test(flavor = "multi_thread")]
async fn a_folder_git_cannot_make_again_stops_the_task_on_a_card_that_only_cancels() {
    let mut slice = Slice::new();
    let directory = slice.worktree.clone();
    resting_in(&mut slice, &directory).await;
    std::fs::remove_dir_all(&directory).unwrap();
    let card = told(&slice).await.expect("the task stops on a card");
    slice.domain.stop_sdk_owners();
    assert_eq!(card.system_card, Some(SystemCard::WorktreeUnrecoverable));
    assert_eq!(options_of(&card), [alondra_domain_model::CANCEL_TASK]);
    assert_eq!(slice.starts().len(), 1, "no host launched after the first one that rested: {:?}", slice.starts());
}

// spec: session-recovery.never-starts/resumed-without-cause-goes-anew
// spec: session-recovery.never-starts/delivered-resting-task
// spec: session-recovery.never-starts/startup-cause-recorded
#[cfg(not(feature = "real-hosts"))]
#[tokio::test(flavor = "multi_thread")]
async fn a_resumed_session_whose_host_ends_without_a_cause_goes_on_in_a_new_one_after_that_one_host_without_a_card() {
    let mut slice = Slice::new();
    let directory = task_worktree(&slice);
    let session = resting_in(&mut slice, &directory).await;
    slice.hosts.forget(&session);
    assert!(told(&slice).await.is_none(), "no card stops the task");
    slice.domain.stop_sdk_owners();
    started_a_new_session(&slice, &session);
    assert_eq!(fresh_session(&slice), Some(FreshSessionCause::ResumedSessionEndedWithoutCause { cause: StartupCause::ExitStatus { code: 1 } }), "the lifecycle records the exit status");
    assert_eq!(slice.hosts.model().hosts_of(TASK).len(), 3, "the first host, the one that resumed and ended, and the new session's: no count of hosts");
    assert!(slice.starts().iter().skip(1).all(|start| start["resume"].as_str() != Some(session.as_str())), "no host resumes the session again once the new one started: {:?}", slice.starts());
    opens_with_the_handover(slice.prompts().last().unwrap(), TOLD);
}

// spec: session-recovery.never-starts/refused-session-goes-anew
// spec: session-recovery.never-starts/startup-cause-recorded
#[cfg(not(feature = "real-hosts"))]
#[tokio::test(flavor = "multi_thread")]
async fn a_session_claude_refuses_to_resume_goes_on_in_a_new_one_without_a_card() {
    let mut slice = Slice::new();
    let directory = task_worktree(&slice);
    let session = resting_in(&mut slice, &directory).await;
    slice.hosts.forget(&session);
    slice.hosts.model().set_claude_end(TASK, alondra_claude_host_model::ClaudeEnd::Reason("worktree_resume_refused".into()));
    assert!(told(&slice).await.is_none(), "no card stops the task");
    slice.domain.stop_sdk_owners();
    started_a_new_session(&slice, &session);
    assert_eq!(fresh_session(&slice), Some(FreshSessionCause::SessionRefused { cause: StartupCause::ProviderReason { reason: "worktree_resume_refused".into() } }));
    assert!(slice.starts().iter().skip(1).all(|start| start["resume"].as_str() != Some(session.as_str())), "{:?}", slice.starts());
    opens_with_the_handover(slice.prompts().last().unwrap(), TOLD);
}

// spec: session-recovery.never-starts/external-causes-keep-try-again
// spec: session-recovery.never-starts/work-folder-cause-runs-the-check
#[cfg(not(feature = "real-hosts"))]
#[tokio::test(flavor = "multi_thread")]
async fn a_work_folder_claude_cannot_use_runs_the_launch_check_again_and_the_task_goes_on_in_a_new_session_in_it() {
    let mut slice = Slice::new();
    let directory = task_worktree(&slice);
    let session = resting_in(&mut slice, &directory).await;
    slice.hosts.model().set_claude_broken(TASK, true);
    slice.hosts.model().set_claude_end(TASK, alondra_claude_host_model::ClaudeEnd::Reason("cwd_unavailable".into()));
    let before = slice.hosts.model().hosts_of(TASK).len();
    tell(&slice, TASK, TOLD).await;
    let mut changed = slice.domain.subscribe();
    while slice.hosts.model().hosts_of(TASK).len() == before {
        let _ = tokio::time::timeout(std::time::Duration::from_millis(100), changed.changed()).await;
    }
    std::fs::remove_dir_all(&directory).unwrap();
    let task = TaskId::from(TASK);
    while slice.domain.store.lock_or_exit("the domain store").provider_transition(&task).unwrap().is_none() {
        assert!(open_card(&slice.domain, HOST_LOST_PREFIX).is_none(), "no card");
        let _ = tokio::time::timeout(std::time::Duration::from_millis(100), changed.changed()).await;
    }
    slice.hosts.model().set_claude_broken(TASK, false);
    while !slice.starts().last().is_some_and(|start| start["resume"].is_null() && start["session"].as_str() != Some(session.as_str())) {
        assert!(open_card(&slice.domain, HOST_LOST_PREFIX).is_none(), "no card");
        if slice.domain.store.lock_or_exit("the domain store").provider_transition(&task).unwrap().is_some() {
            let _ = crate::provider_transition::advance(&(slice.domain.clone() as std::sync::Arc<dyn alondra_engine_ports::Runtime>), &task).await;
        }
        let _ = tokio::time::timeout(std::time::Duration::from_millis(100), changed.changed()).await;
    }
    assert!(settled(&slice).await.is_none(), "the task goes on with no card");
    slice.domain.stop_sdk_owners();
    assert!(directory.join(".git").is_file(), "the folder is made again from the task's branch");
    started_a_new_session(&slice, &session);
}

// spec: session-recovery.never-starts/external-cause-try-again-resumes
#[cfg(not(feature = "real-hosts"))]
#[tokio::test(flavor = "multi_thread")]
async fn a_cause_fixed_outside_alondra_stops_the_task_on_its_card_and_try_again_resumes_the_same_session() {
    let mut slice = Slice::new();
    let directory = task_worktree(&slice);
    let session = resting_in(&mut slice, &directory).await;
    slice.hosts.model().set_claude_broken(TASK, true);
    slice.hosts.model().set_claude_end(TASK, alondra_claude_host_model::ClaudeEnd::Reason("cli_version_too_old".into()));
    let card = told(&slice).await.expect("the task stops on a card");
    assert_eq!(card.system_card, Some(SystemCard::DoesNotStart { reason: "cli_version_too_old".into() }));
    assert_eq!(options_of(&card), [alondra_domain_model::RETAKE, alondra_domain_model::CANCEL_TASK]);
    assert_eq!(slice.hosts.model().hosts_of(TASK).len(), 2, "the card comes after the one host that did not start");
    assert_eq!(fresh_session(&slice), None, "no new session is started");
    slice.hosts.model().set_claude_broken(TASK, false);
    let before = slice.starts().len();
    answer(&slice.domain, &card.id, alondra_domain_model::RETAKE);
    slice.domain.join_retakes();
    let mut changed = slice.domain.subscribe();
    while open_card(&slice.domain, HOST_LOST_PREFIX).is_some() || slice.starts().len() == before {
        let _ = tokio::time::timeout(std::time::Duration::from_millis(100), changed.changed()).await;
    }
    slice.domain.stop_sdk_owners();
    assert_eq!(slice.starts().last().unwrap()["resume"].as_str(), Some(session.as_str()), "trying again resumes the same session: {:?}", slice.starts());
    assert_eq!(fresh_session(&slice), None);
}

/// The task's resumed session ended without a cause, a new session took its place, and the first
/// host of that one ends the same way, as `end` says: the card it stops on.
#[cfg(not(feature = "real-hosts"))]
async fn new_session_ends_too(end: alondra_claude_host_model::ClaudeEnd) -> (Slice, Interaction) {
    let mut slice = Slice::new();
    let directory = task_worktree(&slice);
    let session = resting_in(&mut slice, &directory).await;
    slice.hosts.forget(&session);
    slice.hosts.model().set_claude_broken(TASK, true);
    slice.hosts.model().set_claude_end(TASK, end);
    // The change of session is still open when the owner of the new session reads as ended and gives
    // the task up: a pass over the changes that lands there must start no host for a task that is
    // being given up.
    let (runtime, handle): (std::sync::Arc<dyn alondra_engine_ports::Runtime>, _) = (slice.domain.clone(), tokio::runtime::Handle::current());
    slice.domain.before_owner_gives_up(move || {
        handle.block_on(crate::provider_transition::advance(&runtime, &TaskId::from(TASK))).expect("the pass over the open change");
    });
    let card = told(&slice).await.expect("the task stops on a card");
    slice.domain.stop_sdk_owners();
    (slice, card)
}

// spec: session-recovery.never-starts/new-session-without-cause-card
// spec: session-recovery.lost-conversation/second-start-after-a-wait
#[cfg(not(feature = "real-hosts"))]
#[tokio::test(flavor = "multi_thread")]
async fn a_new_session_whose_first_host_ends_without_a_cause_stops_the_task_on_a_card_with_its_exit_status() {
    let (slice, card) = new_session_ends_too(alondra_claude_host_model::ClaudeEnd::Status(1)).await;
    assert_eq!(card.system_card, Some(SystemCard::NewSessionEndedWithoutCause { account: account_name(&slice), cause: StartupCause::ExitStatus { code: 1 } }));
    assert!(!options_of(&card).iter().any(|option| option == alondra_domain_model::RETAKE), "{:?}", options_of(&card));
    assert!(options_of(&card).iter().any(|option| option == alondra_domain_model::CANCEL_TASK));
    assert!(card.card.why.starts_with("Claude's process exited with status 1 on the account"), "{:?}", card.card.why);
    assert_eq!(slice.domain.state().unwrap().tasks[&TaskId::from(TASK)].state, alondra_domain_model::TaskState::NeedsYou);
    assert_eq!(slice.hosts.model().hosts_of(TASK).len(), 3, "the card comes after the new session's first host: no second host of it starts");
}

// spec: session-recovery.never-starts/new-session-signal-card
// spec: session-recovery.never-starts/startup-cause-recorded
#[cfg(not(feature = "real-hosts"))]
#[tokio::test(flavor = "multi_thread")]
async fn a_new_session_whose_host_a_signal_ends_names_the_signal() {
    let (slice, card) = new_session_ends_too(alondra_claude_host_model::ClaudeEnd::Signal("SIGKILL".into())).await;
    assert_eq!(card.system_card, Some(SystemCard::NewSessionEndedWithoutCause { account: account_name(&slice), cause: StartupCause::Signal { signal: 9 } }));
    assert!(card.card.why.starts_with("Claude's process was ended by signal 9 on the account"), "{:?}", card.card.why);
}

/// The name of the account the task runs on, as its cards say it.
fn account_name(slice: &Slice) -> String {
    let state = slice.domain.state().unwrap();
    let task = &state.tasks[&TaskId::from(TASK)];
    state.current_account(task).and_then(|key| state.accounts.iter().find(|status| status.provider == key.provider && status.id == key.account).map(|status| status.name.clone()))
        .unwrap_or_else(|| task.account_key().account.to_string())
}

// spec: session-recovery.launch-check/two-launches-one-recovery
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
    let replacement = {
        let (runtime, backend, task, plugin) = (runtime.clone(), slice.backend.clone(), task.clone(), slice.plugin.clone());
        clock::spawn_blocking(move || adopt(runtime, &backend, task, Some(&plugin)))
    };
    let try_again = {
        let (runtime, backend, task, plugin) = (runtime.clone(), slice.backend.clone(), task.clone(), slice.plugin.clone());
        clock::spawn_blocking(move || take_host(runtime, &backend, task, Some(&plugin), true, true, true).and_then(|driver| driver.ok_or_else(|| Failed::new("the ended host was not replaced".into()))))
    };
    let launches: Vec<Result<Driver, Failed>> = vec![replacement.await.unwrap(), try_again.await.unwrap()];
    for launch in launches {
        if let Ok(driver) = launch {
            slice.domain.add_sdk_owner(Owner::spawn(driver));
        }
    }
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

// spec: session-recovery.launch-check/restart-mid-recovery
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
    let asked = crate::sdk_owner::session_recovery::before_launch(&runtime, &task, &host_directory(&slice), &conversation, true, crate::sdk_owner::lost_session::Proof::Unknown, &scope, &mut || None);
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

// spec: session-recovery.launch-check/every-launch-checks
// spec: session-recovery.old-cards/waiting-task-with-deleted-folder-starts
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

// spec: session-recovery.launch-check/every-launch-checks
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

// spec: session-recovery.launch-check/every-launch-checks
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

// spec: session-recovery.launch-check/folder-missing-branch-only-on-remote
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

// spec: session-recovery.never-starts/full-disk-waits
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

// spec: session-recovery.launch-check/never-resumes-blind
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

// spec: session-recovery.launch-check/never-resumes-blind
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

// spec: session-recovery.launch-check/never-resumes-blind
// spec: session-recovery.never-starts/new-session-cancelled-later-launch
#[cfg(not(feature = "real-hosts"))]
#[tokio::test(flavor = "multi_thread")]
async fn after_an_aborted_new_session_the_next_launch_starts_another_with_the_handover() {
    for cause in [FreshSessionCause::TranscriptDeleted, FreshSessionCause::WorktreeRecreatedFromBranch, FreshSessionCause::ResumedSessionEndedWithoutCause { cause: StartupCause::ExitStatus { code: 1 } }] {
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

// spec: session-recovery.never-starts/new-session-cancelled-card
#[cfg(not(feature = "real-hosts"))]
#[tokio::test(flavor = "multi_thread")]
async fn a_new_session_cancelled_before_any_host_starts_leaves_one_card_and_nothing_asks_for_it_again() {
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
    let card = open_card(&slice.domain, HOST_LOST_PREFIX).expect("the task stops on a card");
    assert_eq!(card.system_card, Some(SystemCard::NewSessionCancelled));
    assert_eq!(options_of(&card), [alondra_domain_model::CANCEL_TASK], "no other account, and never to try again");
    assert!(card.body.contains("could not prepare the handover"), "the card holds the cause: {}", card.body);
    assert_eq!(slice.domain.read().state().interactions.keys().filter(|id| id.0.starts_with(HOST_LOST_PREFIX)).count(), 1, "exactly one card");
    assert_eq!(fresh_session(&slice), None, "the task does not say a new session took over when none did");
    let runtime: std::sync::Arc<dyn alondra_engine_ports::Runtime> = slice.domain.clone();
    crate::provider_transition::pass(&runtime).await;
    assert!(slice.domain.store.lock_or_exit("the domain store").provider_transition(&task).unwrap().is_none(), "nothing asks for the new session again on its own");
    slice.domain.stop_sdk_owners();
    assert_eq!(slice.starts().len(), before, "no host started: {:?}", slice.starts());
}

// spec: session-recovery.never-starts/new-session-cancelled-later-launch
#[cfg(not(feature = "real-hosts"))]
#[tokio::test(flavor = "multi_thread")]
async fn choosing_the_other_account_on_the_card_of_a_cancelled_new_session_starts_a_new_session_there() {
    let mut slice = Slice::new();
    let directory = task_worktree(&slice);
    let session = resting_in(&mut slice, &directory).await;
    std::fs::write(alondra_core::options::path_in(&slice._home), "[[accounts.claude]]\nid = \"work\"\nname = \"Work\"\n").unwrap();
    std::os::unix::fs::DirBuilderExt::mode(std::fs::DirBuilder::new().recursive(true), 0o700).create(slice._home.join("accounts/work")).unwrap();
    slice.accounts_seen("accounts-with-a-second-one", alondra_core::accounts::AccountState::SignedIn);
    slice.run(&system(), "work-account-catalog", Command::RecordModelCatalog { catalog: alondra_core::model_selection::AccountModelCatalog {
        account: alondra_core::accounts::AccountKey::parse_wire("claude/work").unwrap(), revision: "work-catalog".into(), measured_at: 1, native_default: Some("claude-fixture".into()),
        models: vec![alondra_core::model_selection::CatalogModel { model: "claude-fixture".into(), display_name: "Claude fixture".into(), reasoning_efforts: vec!["high".into()], default_reasoning_effort: Some("high".into()), context_window: Some(200_000), input_modalities: vec!["text".into()], is_default: true, hidden: false }],
    } });
    lose_the_transcript(&slice, &directory, &session);
    tell(&slice, TASK, TOLD).await;
    let task = TaskId::from(TASK);
    let mut changed = slice.domain.subscribe();
    while slice.domain.store.lock_or_exit("the domain store").provider_transition(&task).unwrap().is_none() {
        let _ = tokio::time::timeout(std::time::Duration::from_millis(100), changed.changed()).await;
    }
    crate::provider_transition::abort(&*slice.domain, &task, "could not prepare the handover", false, false).unwrap();
    let card = open_card(&slice.domain, HOST_LOST_PREFIX).expect("the task stops on a card");
    assert_eq!(card.system_card, Some(SystemCard::NewSessionCancelled));
    let move_to_the_other = format!("{}claude/work", alondra_domain_model::MOVE_TO_PREFIX);
    assert!(options_of(&card).contains(&move_to_the_other), "{:?}", options_of(&card));
    let before = slice.starts().len();
    answer(&slice.domain, &card.id, &move_to_the_other);
    let runtime: std::sync::Arc<dyn alondra_engine_ports::Runtime> = slice.domain.clone();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    let mut advanced = None;
    while slice.starts().len() == before {
        assert!(std::time::Instant::now() < deadline, "no host started after the answer; the last advance: {advanced:?}; the task: {:?}, its change: {:?}", slice.domain.state().unwrap().tasks[&task].pending_selection, slice.domain.store.lock_or_exit("the domain store").provider_transition(&task).unwrap().map(|change| change.phase));
        let _ = tokio::time::timeout(std::time::Duration::from_millis(100), changed.changed()).await;
        advanced = Some(crate::provider_transition::advance(&runtime, &task).await);
    }
    slice.domain.stop_sdk_owners();
    assert!(open_card(&slice.domain, HOST_LOST_PREFIX).is_none(), "the card closed");
    assert_eq!(slice.domain.state().unwrap().tasks[&task].account_key().account.to_string(), "work", "the task is on the other account");
    started_a_new_session(&slice, &session);
    assert!(slice.starts().iter().skip(1).all(|start| start["resume"].as_str() != Some(session.as_str())), "no host resumed it: {:?}", slice.starts());
    let first_input = slice.prompts().last().unwrap().clone();
    let (handover, input) = first_input.split_once("Current input:\n").expect("the handover comes before the input");
    assert!(handover.starts_with("Alondra task context") && input.ends_with(TOLD), "the handover comes first: {first_input}");
}

// spec: session-recovery.old-cards/old-never-starts-card-reads-back
#[cfg(not(feature = "real-hosts"))]
#[tokio::test(flavor = "multi_thread")]
async fn moving_to_the_other_account_on_a_card_claude_does_not_start_of_the_previous_version_goes_on_there_in_a_new_session_with_the_handover() {
    let mut slice = Slice::new();
    let directory = task_worktree(&slice);
    let mut driver = first_host_told(&mut slice, &directory, "consume-and-hold");
    slice.until_working(&mut driver);
    let session = slice.starts().last().unwrap()["session"].as_str().unwrap().to_owned();
    slice.kill_host(&driver);
    while driver.observe().is_ok() {}
    drop(driver);
    std::fs::write(alondra_core::options::path_in(&slice._home), "[[accounts.claude]]\nid = \"work\"\nname = \"Personal\"\n").unwrap();
    std::os::unix::fs::DirBuilderExt::mode(std::fs::DirBuilder::new().recursive(true), 0o700).create(slice._home.join("accounts/work")).unwrap();
    slice.accounts_seen("accounts-with-a-second-one", alondra_core::accounts::AccountState::SignedIn);
    slice.run(&system(), "second-account-catalog", Command::RecordModelCatalog { catalog: alondra_core::model_selection::AccountModelCatalog {
        account: alondra_core::accounts::AccountKey::parse_wire("claude/work").unwrap(), revision: "work-catalog".into(), measured_at: 1, native_default: Some("claude-fixture".into()),
        models: vec![alondra_core::model_selection::CatalogModel { model: "claude-fixture".into(), display_name: "Claude fixture".into(), reasoning_efforts: vec!["high".into()], default_reasoning_effort: Some("high".into()), context_window: Some(200_000), input_modalities: vec!["text".into()], is_default: true, hidden: false }],
    } });
    let stored: Command = serde_json::from_value(serde_json::json!({"kind": "record_host_lost", "task_id": TASK, "reason": "Claude did not start in the hosts of a new session either",
        "cause": {"session_never_starts": {"account": "Work"}}})).expect("the command the previous version stored reads back");
    slice.run(&system(), "card-of-the-previous-version", stored);
    let card = open_card(&slice.domain, HOST_LOST_PREFIX).expect("the task stops on the card");
    assert_eq!(card.system_card, Some(SystemCard::SessionNeverStarts { account: "Work".into() }));
    let move_to_the_other = format!("{}claude/work", alondra_domain_model::MOVE_TO_PREFIX);
    assert!(options_of(&card).contains(&move_to_the_other), "{:?}", options_of(&card));
    tell(&slice, TASK, TOLD).await;
    let task = TaskId::from(TASK);
    let before = slice.starts().len();
    let mut changed = slice.domain.subscribe();
    answer(&slice.domain, &card.id, &move_to_the_other);
    let runtime: std::sync::Arc<dyn alondra_engine_ports::Runtime> = slice.domain.clone();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    let mut advanced = None;
    while !slice.prompts().last().is_some_and(|prompt| prompt.ends_with(TOLD)) || slice.starts().len() == before {
        assert!(std::time::Instant::now() < deadline, "the task did not go on after the answer; the last advance: {advanced:?}; starts {:?}", slice.starts());
        let _ = tokio::time::timeout(std::time::Duration::from_millis(100), changed.changed()).await;
        advanced = Some(crate::provider_transition::advance(&runtime, &task).await);
    }
    slice.domain.stop_sdk_owners();
    assert!(open_card(&slice.domain, HOST_LOST_PREFIX).is_none(), "the card closed");
    assert_eq!(slice.domain.state().unwrap().tasks[&task].account_key().account.to_string(), "work", "the task is on the account the card offered");
    started_a_new_session(&slice, &session);
    let first_input = slice.prompts().last().unwrap().clone();
    let (handover, input) = first_input.split_once("Current input:\n").expect("the handover comes before the input");
    assert!(handover.starts_with("Alondra task context") && input.ends_with(TOLD), "the new session starts from the handover: {first_input}");
}

/// How Alondra ends a host itself.
enum AlondraEnds { Restart, PauseForMemory, Stop }

/// The task rests in session `s1`, a host that resumes it starts, and Alondra ends that host as
/// `end` says before its session opens. Then the task is told `TOLD`: the host that takes it must
/// resume `s1`, with no new session recorded and no card.
async fn ended_by_alondra_before_its_session_opened(end: AlondraEnds) {
    use alondra_engine_admission::AdmissionOf as _;
    let mut slice = Slice::new();
    let directory = task_worktree(&slice);
    let session = resting_in(&mut slice, &directory).await;
    let prompts = slice.prompts().len();
    let resuming = slice.take_over(&slice.domain);
    assert!(!resuming.opened, "the resuming host's session has not opened");
    let natives = slice.starts().len();
    let domain = match end {
        AlondraEnds::Restart => {
            slice.kill_host_and_daemon(resuming);
            slice.domain.crash_sdk_owners();
            let restarted = slice.restart();
            restarted.enable_sdk(slice.backend.clone());
            restarted
        }
        AlondraEnds::Stop => {
            slice.domain.add_sdk_owner(Owner::spawn(resuming));
            slice.domain.stop_sdk_owners();
            slice.domain.clone()
        }
        AlondraEnds::PauseForMemory => {
            let agent = resuming.agent().clone();
            let host = slice.hosts.watch(resuming.worker.host_group().unwrap());
            slice.domain.add_sdk_owner(Owner::spawn(resuming));
            assert!(slice.domain.owns_sdk_host(&agent), "the resuming host is Alondra's to pause");
            let now = alondra_core::now_millis();
            assert!(slice.domain.admission().hold_back(&*slice.domain, &agent.0, alondra_engine_ports::admission::Reason::Memory, now));
            crate::sdk_owner::halt(&*slice.domain, TASK.into(), agent.clone());
            slice.domain.join_retakes();
            assert!(!host.runs(), "the pause ended the host");
            assert!(slice.domain.admission().resume_now(&*slice.domain, &agent.0, alondra_core::now_millis()));
            slice.domain.stop_sdk_owners();
            slice.domain.clone()
        }
    };
    assert_eq!((slice.starts().len(), slice.prompts().len()), (natives, prompts), "the ended host's Claude never started its session");
    let next = slice.take_over(&domain);
    domain.add_sdk_owner(Owner::spawn(next));
    crate::domain_messages::tell_sdk_node(&*domain, &TASK.into(), crate::node_push::ALONDRA, TOLD, "tell-after-the-end", false).unwrap();
    let mut changed = domain.subscribe();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while !slice.prompts().last().is_some_and(|prompt| prompt.ends_with(TOLD)) {
        assert!(std::time::Instant::now() < deadline, "{TOLD:?} never reached Claude: {:?}", slice.prompts());
        crate::admission::pass_at(&*domain, &slice._home, alondra_core::now_millis()).await.unwrap();
        let _ = tokio::time::timeout(std::time::Duration::from_millis(100), changed.changed()).await;
    }
    assert_eq!(slice.starts().last().unwrap()["resume"].as_str(), Some(session.as_str()), "the next host resumes the session: {:?}", slice.starts());
    assert_eq!(domain.state().unwrap().tasks[&TaskId::from(TASK)].fresh_session, None, "no new session is recorded");
    assert!(open_card(&domain, HOST_LOST_PREFIX).is_none(), "the user has no new card");
    domain.stop_sdk_owners();
}

// spec: session-recovery.never-starts/alondra-ends-are-no-failure
#[cfg(not(feature = "real-hosts"))]
#[tokio::test(flavor = "multi_thread")]
async fn a_restart_before_the_session_opened_resumes_it_with_no_new_session_and_no_card() {
    ended_by_alondra_before_its_session_opened(AlondraEnds::Restart).await;
}

// spec: session-recovery.never-starts/alondra-ends-are-no-failure
#[cfg(not(feature = "real-hosts"))]
#[tokio::test(flavor = "multi_thread")]
async fn a_pause_for_memory_before_the_session_opened_resumes_it_with_no_new_session_and_no_card() {
    ended_by_alondra_before_its_session_opened(AlondraEnds::PauseForMemory).await;
}

// spec: session-recovery.never-starts/alondra-ends-are-no-failure
#[cfg(not(feature = "real-hosts"))]
#[tokio::test(flavor = "multi_thread")]
async fn a_host_alondra_stops_itself_before_its_session_opened_resumes_it_with_no_new_session_and_no_card() {
    ended_by_alondra_before_its_session_opened(AlondraEnds::Stop).await;
}

// spec: session-recovery.never-starts/claude-startup-reasons-have-one-path
// spec: session-recovery.never-starts/catalog-covered
#[test]
fn every_startup_failure_reason_of_claudes_sdk_has_exactly_one_path() {
    use alondra_domain_model::StartupPath::*;
    let catalog = alondra_agent_protocol::known_codes(alondra_agent_protocol::FailureSurface::Startup);
    let expected = |reason: &str| match reason {
        "session_held_by_background" | "worktree_resume_refused" | "worktree_unverified" => SessionRefused,
        "cwd_unavailable" => WorkFolder,
        _ => OutsideAlondra,
    };
    for reason in catalog.iter().copied().chain(["a_reason_this_version_does_not_know"]) {
        assert_eq!(StartupCause::ProviderReason { reason: reason.into() }.path(), expected(reason), "{reason}");
    }
    for named in alondra_domain_model::SESSION_REFUSED_REASONS.iter().chain([&alondra_domain_model::WORK_FOLDER_REASON]) {
        assert!(catalog.contains(named), "{named} is a reason of the SDK's catalog");
    }
    assert_eq!(catalog.len(), 19, "the reasons the spec lists: {catalog:?}");
}

// spec: session-recovery.boundary/depends-on-no-component
#[test]
fn session_recovery_depends_on_no_other_component() {
    let boundary = include_str!("../../../../specs/session-recovery/boundary.toml");
    let listed: Vec<&str> = boundary.lines().filter_map(|line| line.strip_prefix("depends_on")).map(|rest| rest.trim_start().trim_start_matches('=').trim()).collect();
    assert_eq!(listed, ["[]"]);
}
