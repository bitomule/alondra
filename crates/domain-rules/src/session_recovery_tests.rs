//! The rules suite of the component `session-recovery`: why a task's new session took over, what
//! a task whose session never starts says on its card, and what answering that card does.
use super::lifecycle_tests::{exec, must, sdk_turn, user, world};
use super::*;
use alondra_core::accounts::{AccountId, AccountState, AccountStatus, Provider};
use alondra_domain_model::{FreshSessionCause, HostLostCause, LaunchDecision, LaunchFacts};

fn account(id: &str, name: &str) -> AccountStatus {
    AccountStatus { antigravity: None, provider: Provider::Claude, id: AccountId::parse(id).unwrap(), name: name.into(), state: AccountState::SignedIn, native_identity: None, email: None,
        plan: None, billing: Default::default(), sign_ins: 0, profile: None }
}

fn with_accounts(s: &mut DomainState, accounts: Vec<AccountStatus>) {
    must(s, Actor::System, Command::RecordAccounts { accounts, reserve: alondra_core::usage::default_reserve() });
}

fn lost_for(s: &mut DomainState, cause: HostLostCause) -> InteractionId {
    must(s, Actor::System, Command::RecordHostLost { task_id: "t".into(), reason: "Claude did not start".into(), quiet: false, signed_out: false, node: None, cause: Some(cause) });
    s.interactions.keys().find(|id| id.0.starts_with(HOST_LOST_PREFIX)).expect("the task holds on a card").clone()
}

fn option_ids(s: &DomainState, card: &InteractionId) -> Vec<String> {
    let InteractionPayload::Question { options, .. } = &s.interactions[card].payload else { panic!("a question") };
    options.iter().map(|option| option.id.clone()).collect()
}

fn never_starts() -> HostLostCause {
    HostLostCause::SessionNeverStarts { account: "Work".into() }
}

// spec: session-recovery.launch-check/recovery-records-read-back
#[test]
fn the_causes_a_new_session_was_recorded_with_before_read_back_as_they_were_written() {
    for (stored, cause) in [("profile_folder_missing", FreshSessionCause::ProfileFolderMissing), ("profile_recreated", FreshSessionCause::ProfileRecreated),
        ("profile_not_shared", FreshSessionCause::ProfileNotShared), ("transcript_deleted", FreshSessionCause::TranscriptDeleted)] {
        let read: FreshSessionCause = serde_json::from_value(serde_json::json!(stored)).unwrap();
        assert_eq!(read, cause);
        assert_eq!(serde_json::to_value(&cause).unwrap(), serde_json::json!(stored), "it is written as it always was");
    }
}

// spec: session-recovery.launch-check/recovery-records-read-back
#[test]
fn the_causes_of_a_recreated_folder_and_of_a_session_that_never_started_are_stored_and_read_back() {
    for cause in [FreshSessionCause::WorktreeRecreatedFromBranch, FreshSessionCause::WorktreeRecreatedFromBase { base: "main".into() }, FreshSessionCause::ResumedSessionNeverStarted] {
        let stored = serde_json::to_value(&cause).unwrap();
        assert_eq!(serde_json::from_value::<FreshSessionCause>(stored).unwrap(), cause);
    }
    assert_eq!(serde_json::to_value(FreshSessionCause::WorktreeRecreatedFromBase { base: "main".into() }).unwrap(), serde_json::json!({"worktree_recreated_from_base": {"base": "main"}}));
    let mut s = world();
    sdk_turn(&mut s, "t", "a");
    for cause in [FreshSessionCause::WorktreeRecreatedFromBranch, FreshSessionCause::ResumedSessionNeverStarted] {
        must(&mut s, Actor::System, Command::RecordFreshSession { task_id: "t".into(), cause: cause.clone() });
        assert_eq!(s.tasks[&TaskId::from("t")].fresh_session, Some(cause), "the task says why, whatever the cause");
    }
}

// spec: session-recovery.launch-check/recovery-records-read-back
#[test]
fn a_command_stored_with_a_cause_of_the_previous_version_still_applies() {
    let stored: Command = serde_json::from_value(serde_json::json!({"kind": "record_fresh_session", "task_id": "t", "cause": "transcript_deleted"})).unwrap();
    assert!(matches!(stored, Command::RecordFreshSession { cause: FreshSessionCause::TranscriptDeleted, .. }));
    let lost: Command = serde_json::from_value(serde_json::json!({"kind": "record_host_lost", "task_id": "t", "reason": "before causes existed"})).unwrap();
    assert!(matches!(lost, Command::RecordHostLost { cause: None, .. }), "a stop stored without a cause is one the user retries");
}

// spec: session-recovery.launch-check/both-present-resumes
#[test]
fn a_launch_whose_folder_and_transcript_are_there_resumes_the_session() {
    let facts = LaunchFacts { has_session: true, recreated: None, transcript_found: true, cancelled: None };
    assert_eq!(facts.decision(), LaunchDecision::Resume);
}

// spec: session-recovery.launch-check/folder-missing-recreated-from-branch
// spec: session-recovery.launch-check/folder-missing-no-branch-uses-base
// spec: session-recovery.launch-check/folder-missing-transcript-missing
#[test]
fn a_recreated_folder_starts_a_new_session_whether_or_not_the_transcript_is_there() {
    for (recreated, transcript_found) in [(FreshSessionCause::WorktreeRecreatedFromBranch, true), (FreshSessionCause::WorktreeRecreatedFromBranch, false),
        (FreshSessionCause::WorktreeRecreatedFromBase { base: "main".into() }, false)] {
        let facts = LaunchFacts { has_session: true, recreated: Some(recreated.clone()), transcript_found, cancelled: None };
        assert_eq!(facts.decision(), LaunchDecision::Fresh(recreated), "one decision, and the folder is its cause");
    }
}

// spec: session-recovery.launch-check/transcript-missing-new-session
// spec: session-recovery.launch-check/transcript-of-another-folder
#[test]
fn a_session_without_a_transcript_of_its_folder_is_replaced_and_a_task_without_a_session_is_not() {
    assert_eq!(LaunchFacts { has_session: true, recreated: None, transcript_found: false, cancelled: None }.decision(), LaunchDecision::Fresh(FreshSessionCause::TranscriptDeleted));
    assert_eq!(LaunchFacts { has_session: false, recreated: None, transcript_found: false, cancelled: None }.decision(), LaunchDecision::Resume, "there is nothing to resume or to replace");
}

// spec: session-recovery.never-starts/new-session-never-starts-card
#[test]
fn a_session_that_never_starts_stops_the_task_on_a_card_that_moves_it_to_another_account_or_cancels_it() {
    let mut s = world();
    sdk_turn(&mut s, "t", "a");
    with_accounts(&mut s, vec![account("default", "Work"), account("personal", "Personal")]);
    let card = lost_for(&mut s, never_starts());
    assert_eq!(option_ids(&s, &card), ["move_to:claude/personal", CANCEL_TASK]);
    assert!(!option_ids(&s, &card).iter().any(|id| id == RETAKE), "trying again fails the same way");
    assert_eq!(s.interactions[&card].system_card, Some(SystemCard::SessionNeverStarts { account: "Work".into() }));
    assert_eq!(s.interactions.keys().filter(|id| id.0.starts_with(HOST_LOST_PREFIX)).count(), 1);
    assert_eq!(s.tasks[&TaskId::from("t")].state, TaskState::NeedsYou);
}

// spec: session-recovery.never-starts/card-without-other-account
#[test]
fn with_no_other_signed_in_account_the_card_offers_only_to_cancel() {
    let mut s = world();
    sdk_turn(&mut s, "t", "a");
    with_accounts(&mut s, vec![account("default", "Work")]);
    let card = lost_for(&mut s, never_starts());
    assert_eq!(option_ids(&s, &card), [CANCEL_TASK]);
    let mut s = world();
    sdk_turn(&mut s, "t", "a");
    let mut signed_out = account("personal", "Personal");
    signed_out.state = AccountState::SignedOut;
    with_accounts(&mut s, vec![account("default", "Work"), signed_out]);
    let card = lost_for(&mut s, never_starts());
    assert_eq!(option_ids(&s, &card), [CANCEL_TASK], "an account that is signed out is no way out");
    let mut s = world();
    sdk_turn(&mut s, "t", "a");
    let mut other_provider = account("codex", "Codex");
    other_provider.provider = Provider::Codex;
    with_accounts(&mut s, vec![account("default", "Work"), other_provider]);
    let card = lost_for(&mut s, never_starts());
    assert_eq!(option_ids(&s, &card), [CANCEL_TASK], "a signed-in account of another provider is no way out of a Claude task");
}

// spec: session-recovery.never-starts/card-move-option-moves
#[test]
fn choosing_the_other_account_closes_the_card_and_lets_the_task_go_on() {
    let mut s = world();
    sdk_turn(&mut s, "t", "a");
    with_accounts(&mut s, vec![account("default", "Work"), account("personal", "Personal")]);
    let card = lost_for(&mut s, never_starts());
    must(&mut s, user(), Command::AnswerQuestion { attachments: vec![], interaction_id: card.clone(), option_id: "move_to:claude/personal".into(), inputs: Default::default() });
    assert!(!s.open(&s.interactions[&card]), "the card closes");
    assert_eq!(s.tasks[&TaskId::from("t")].state, TaskState::Running);
    assert!(s.lifecycle_journal[&TaskId::from("t")].iter().any(|record| matches!(record, LifecycleRecord::Resumed { card: resumed, .. } | LifecycleRecord::PauseEnded { card: resumed } if *resumed == card)), "the pause the card held ends");
}

// spec: session-recovery.never-starts/card-move-option-moves
#[test]
fn an_account_the_card_did_not_offer_is_refused() {
    let mut s = world();
    sdk_turn(&mut s, "t", "a");
    with_accounts(&mut s, vec![account("default", "Work"), account("personal", "Personal")]);
    let card = lost_for(&mut s, never_starts());
    let before = s.clone();
    let refused = exec(&mut s, user(), Command::AnswerQuestion { attachments: vec![], interaction_id: card, option_id: "move_to:claude/elsewhere".into(), inputs: Default::default() }).unwrap_err();
    assert_eq!(refused.code, "invalid_input");
    assert_eq!(s, before);
}

// spec: session-recovery.never-starts/folder-cannot-be-recreated-card
#[test]
fn a_folder_git_cannot_recreate_stops_the_task_on_its_own_card_that_only_cancels() {
    let mut s = world();
    sdk_turn(&mut s, "t", "a");
    with_accounts(&mut s, vec![account("default", "Work"), account("personal", "Personal")]);
    let card = lost_for(&mut s, HostLostCause::WorktreeUnrecoverable { git: "fatal: invalid reference: worktree-t".into() });
    assert_eq!(option_ids(&s, &card), [CANCEL_TASK]);
    assert_eq!(s.interactions[&card].system_card, Some(SystemCard::WorktreeUnrecoverable));
    assert_eq!(s.interactions[&card].card.content.as_ref().map(|content| content.body.as_str()), Some("Fatal: invalid reference: worktree-t"), "the details say what git said");
}

// spec: session-recovery.never-starts/new-session-cancelled-later-launch
#[test]
fn a_cancelled_new_session_keeps_its_cause_for_the_session_it_was_asked_for_in_place_of() {
    let mut s = world();
    sdk_turn(&mut s, "t", "a");
    for cause in [FreshSessionCause::WorktreeRecreatedFromBranch, FreshSessionCause::ResumedSessionNeverStarted] {
        must(&mut s, Actor::System, Command::RecordFreshSession { task_id: "t".into(), cause: cause.clone() });
        must(&mut s, Actor::System, Command::RecordCancelledNewSession { task_id: "t".into(), conversation: "c1".into() });
        must(&mut s, Actor::System, Command::AbortTaskSelection { task_id: "t".into(), selection: None, refused: None });
        let task = &s.tasks[&TaskId::from("t")];
        assert_eq!(task.fresh_session, None, "no new session took over");
        assert_eq!(task.cancelled_new_session, Some(alondra_domain_model::CancelledNewSession { conversation: "c1".into(), cause }), "but the asked-for one is remembered");
    }
    must(&mut s, Actor::System, Command::RecordFreshSession { task_id: "t".into(), cause: FreshSessionCause::TranscriptDeleted });
    assert_eq!(s.tasks[&TaskId::from("t")].cancelled_new_session, None, "asking again forgets the cancelled one");
}

// spec: session-recovery.never-starts/new-session-cancelled-later-launch
#[test]
fn a_launch_after_a_cancelled_new_session_asks_for_one_again_whatever_the_disk_shows() {
    for cause in [FreshSessionCause::WorktreeRecreatedFromBranch, FreshSessionCause::WorktreeRecreatedFromBase { base: "main".into() }, FreshSessionCause::ResumedSessionNeverStarted, FreshSessionCause::TranscriptDeleted] {
        let facts = LaunchFacts { has_session: true, recreated: None, transcript_found: true, cancelled: Some(cause.clone()) };
        assert_eq!(facts.decision(), LaunchDecision::Fresh(cause), "the folder exists and the transcript is there, and the session still cannot be the one that opens");
    }
    assert_eq!(LaunchFacts { has_session: false, recreated: None, transcript_found: true, cancelled: Some(FreshSessionCause::ResumedSessionNeverStarted) }.decision(), LaunchDecision::Resume, "nothing to replace");
}

// spec: session-recovery.launch-check/recovery-records-read-back
#[test]
fn a_task_stored_without_a_cancelled_new_session_still_loads() {
    let mut s = world();
    sdk_turn(&mut s, "t", "a");
    let mut stored = serde_json::to_value(&s.tasks[&TaskId::from("t")]).unwrap();
    assert!(stored.get("cancelled_new_session").is_none(), "a task with none stores nothing of it");
    stored.as_object_mut().unwrap().remove("cancelled_new_session");
    assert_eq!(serde_json::from_value::<Task>(stored).unwrap().cancelled_new_session, None);
}

// spec: session-recovery.never-starts/new-session-cancelled-card
#[test]
fn a_new_session_cancelled_before_any_host_started_stops_the_task_on_one_card_with_the_cause_that_never_offers_try_again() {
    let mut s = world();
    sdk_turn(&mut s, "t", "a");
    with_accounts(&mut s, vec![account("default", "Work"), account("personal", "Personal")]);
    must(&mut s, Actor::System, Command::RecordHostLost { task_id: "t".into(), reason: "could not prepare the handover".into(), quiet: false, signed_out: false, node: None, cause: Some(HostLostCause::NewSessionCancelled) });
    let cards: Vec<InteractionId> = s.interactions.keys().filter(|id| id.0.starts_with(HOST_LOST_PREFIX)).cloned().collect();
    assert_eq!(cards.len(), 1, "exactly one card");
    let card = &cards[0];
    assert_eq!(option_ids(&s, card), ["move_to:claude/personal", CANCEL_TASK]);
    assert!(!option_ids(&s, card).iter().any(|id| id == RETAKE), "trying again would ask for the same new session");
    assert_eq!(s.interactions[card].system_card, Some(SystemCard::NewSessionCancelled));
    assert!(s.interactions[card].card.content.as_ref().is_some_and(|content| content.body.contains("could not prepare the handover")), "the details hold the real cause");
    assert_eq!(s.tasks[&TaskId::from("t")].state, TaskState::NeedsYou);
}

// spec: session-recovery.never-starts/new-session-cancelled-without-other-account
#[test]
fn with_no_other_signed_in_account_the_card_of_a_cancelled_new_session_offers_only_to_cancel() {
    let mut s = world();
    sdk_turn(&mut s, "t", "a");
    with_accounts(&mut s, vec![account("default", "Work")]);
    let card = lost_for(&mut s, HostLostCause::NewSessionCancelled);
    assert_eq!(option_ids(&s, &card), [CANCEL_TASK]);
}

// spec: session-recovery.never-starts/new-session-cancelled-later-launch
#[test]
fn choosing_the_other_account_on_the_card_of_a_cancelled_new_session_closes_it_and_lets_the_task_go_on() {
    let mut s = world();
    sdk_turn(&mut s, "t", "a");
    with_accounts(&mut s, vec![account("default", "Work"), account("personal", "Personal")]);
    let card = lost_for(&mut s, HostLostCause::NewSessionCancelled);
    must(&mut s, user(), Command::AnswerQuestion { attachments: vec![], interaction_id: card.clone(), option_id: "move_to:claude/personal".into(), inputs: Default::default() });
    assert!(!s.open(&s.interactions[&card]), "the card closes");
    assert_eq!(s.tasks[&TaskId::from("t")].state, TaskState::Running);
}

// spec: session-recovery.never-starts/new-session-cancelled-later-launch
#[test]
fn an_account_the_card_of_a_cancelled_new_session_did_not_offer_is_refused() {
    let mut s = world();
    sdk_turn(&mut s, "t", "a");
    with_accounts(&mut s, vec![account("default", "Work"), account("personal", "Personal")]);
    let card = lost_for(&mut s, HostLostCause::NewSessionCancelled);
    let before = s.clone();
    let refused = exec(&mut s, user(), Command::AnswerQuestion { attachments: vec![], interaction_id: card, option_id: "move_to:claude/elsewhere".into(), inputs: Default::default() }).unwrap_err();
    assert_eq!(refused.code, "invalid_input");
    assert_eq!(s, before);
}

// spec: session-recovery.never-starts/external-causes-keep-try-again
#[test]
fn a_task_stopped_because_its_account_is_not_signed_in_keeps_try_again() {
    let mut s = world();
    sdk_turn(&mut s, "t", "a");
    must(&mut s, Actor::System, Command::RecordHostLost { task_id: "t".into(), reason: "its Claude account is not signed in".into(), quiet: false, signed_out: true, node: None, cause: None });
    let card = s.interactions.keys().find(|id| id.0.starts_with(HOST_LOST_PREFIX)).unwrap().clone();
    assert_eq!(option_ids(&s, &card), [RETAKE, CANCEL_TASK]);
    assert_eq!(s.interactions[&card].system_card, Some(SystemCard::HostLost { signed_out: true }));
}

// spec: session-recovery.never-starts/external-causes-keep-try-again
#[test]
fn a_stop_with_no_cause_of_its_own_keeps_try_again() {
    let mut s = world();
    sdk_turn(&mut s, "t", "a");
    must(&mut s, Actor::System, Command::RecordHostLost { task_id: "t".into(), reason: "the node plugin was not found".into(), quiet: false, signed_out: false, node: None, cause: None });
    let card = s.interactions.keys().find(|id| id.0.starts_with(HOST_LOST_PREFIX)).unwrap().clone();
    assert_eq!(option_ids(&s, &card), [RETAKE, CANCEL_TASK]);
    assert!(!matches!(s.interactions[&card].system_card, Some(SystemCard::SessionNeverStarts { .. } | SystemCard::WorktreeUnrecoverable)));
}

// spec: session-recovery.old-cards/old-retry-recovers-deleted-folder
#[test]
fn the_try_again_of_a_card_the_previous_version_wrote_still_lets_the_task_go_on() {
    let mut s = world();
    sdk_turn(&mut s, "t", "a");
    must(&mut s, Actor::System, Command::RecordHostLost { task_id: "t".into(), reason: "launching the host that resumes the session failed".into(), quiet: false, signed_out: false, node: None, cause: None });
    let card = s.interactions.keys().find(|id| id.0.starts_with(HOST_LOST_PREFIX)).unwrap().clone();
    must(&mut s, user(), Command::AnswerQuestion { attachments: vec![], interaction_id: card.clone(), option_id: RETAKE.into(), inputs: Default::default() });
    assert!(!s.open(&s.interactions[&card]));
    assert_eq!(s.tasks[&TaskId::from("t")].state, TaskState::Running);
}

fn host_ends(s: &mut DomainState, times: usize) {
    for _ in 0..times {
        must(s, Actor::System, Command::RecordHostEnded { task_id: "t".into(), generation: 1, resumes: true, ended_work: vec![], by_alondra: false });
    }
}

fn taken_over(s: &mut DomainState) {
    must(s, Actor::System, Command::RecordRuntimeFacts { task_id: "t".into(), generation: 1, facts: vec![RuntimeObservation::TakenOver] });
}

// spec: session-recovery.endless-relaunch/automatic-takeover-keeps-count
#[test]
fn a_takeover_alondra_starts_by_itself_gives_no_host_back() {
    let mut s = world();
    sdk_turn(&mut s, "t", "a");
    host_ends(&mut s, alondra_domain_model::RESUMES_WITHOUT_PROGRESS - 1);
    assert!(s.resumes_left(&"t".into()), "one more host may still end");
    taken_over(&mut s);
    host_ends(&mut s, 1);
    assert!(!s.resumes_left(&"t".into()), "the takeover did not put the count back to zero");
    assert!(s.held_on_lost_host(&"t".into()), "a task whose hosts ran out is held for the user");
}

// spec: session-recovery.endless-relaunch/progress-or-user-resets
#[test]
fn a_finished_turn_or_the_users_answer_give_the_task_its_hosts_back() {
    let mut s = world();
    sdk_turn(&mut s, "t", "a");
    host_ends(&mut s, alondra_domain_model::RESUMES_WITHOUT_PROGRESS);
    assert!(!s.resumes_left(&"t".into()));
    with_accounts(&mut s, vec![account("default", "Work"), account("personal", "Personal")]);
    let card = lost_for(&mut s, HostLostCause::SessionKeepsEnding { account: "Work".into() });
    must(&mut s, user(), Command::AnswerQuestion { attachments: vec![], interaction_id: card, option_id: "move_to:claude/personal".into(), inputs: Default::default() });
    assert!(s.resumes_left(&"t".into()), "the user's answer gives the hosts back");
    assert!(!s.held_on_lost_host(&"t".into()), "nothing holds the task once the user answered");
}

// spec: session-recovery.endless-relaunch/resumes-out-in-new-session-card
#[test]
fn a_new_session_whose_hosts_keep_ending_stops_the_task_on_one_card_without_try_again() {
    let mut s = world();
    sdk_turn(&mut s, "t", "a");
    with_accounts(&mut s, vec![account("default", "Work"), account("personal", "Personal")]);
    must(&mut s, Actor::System, Command::RecordFreshSession { task_id: "t".into(), cause: FreshSessionCause::ResumesRanOut });
    assert!(s.new_session_without_progress(&"t".into()), "no turn of the new session finished");
    host_ends(&mut s, alondra_domain_model::RESUMES_WITHOUT_PROGRESS);
    let card = lost_for(&mut s, HostLostCause::SessionKeepsEnding { account: "Work".into() });
    assert_eq!(option_ids(&s, &card), ["move_to:claude/personal", CANCEL_TASK]);
    assert_eq!(s.interactions[&card].system_card, Some(SystemCard::SessionKeepsEnding { account: "Work".into() }));
    assert_eq!(s.interactions.keys().filter(|id| id.0.starts_with(HOST_LOST_PREFIX)).count(), 1);
    assert!(s.held_on_lost_host(&"t".into()), "nothing automatic takes the task over");
    assert!(!s.turn_passes_gate(&"t".into()), "the gate does not start it either");
}

// spec: session-recovery.endless-relaunch/stopped-task-not-retaken
#[test]
fn a_card_that_moves_the_task_instead_of_retrying_holds_it_for_the_user() {
    let mut s = world();
    sdk_turn(&mut s, "t", "a");
    with_accounts(&mut s, vec![account("default", "Work"), account("personal", "Personal")]);
    lost_for(&mut s, never_starts());
    assert!(s.held_on_lost_host(&"t".into()), "a card without «Try again» still holds the task");
    assert!(!s.turn_passes_gate(&"t".into()));
    assert!(!alondra_domain_model::ReadIndex::build(&s).slots().contains(&AgentId::from("a")), "a held task holds no slot");
}

// spec: session-recovery.endless-relaunch/starting-holds-slot-and-reads-starting
// spec: session-recovery.endless-relaunch/not-started-holds-no-slot
#[test]
fn a_task_holds_a_slot_exactly_when_it_reads_as_running_and_not_waiting_for_the_user() {
    let mut s = world();
    super::lifecycle_tests::task(&mut s, "t", None);
    must(&mut s, Actor::System, Command::AdmitExecution { provider: Provider::Claude,
        task_id: "t".into(), agent_id: "a".into(), conversation: "conversation-t".into(), instance: "instance-t".into(), host: "sdk-host".into(), model: None,
        account: None, leaves_limit: None,
    });
    super::lifecycle_tests::task(&mut s, "u", None);
    assert_eq!(s.tasks[&TaskId::from("t")].state, TaskState::Running, "a task Alondra is starting reads as running");
    assert_eq!(s.tasks[&TaskId::from("u")].state, TaskState::NotStarted);
    let slots = alondra_domain_model::ReadIndex::build(&s).slots().clone();
    for task in s.tasks.values() {
        let holds = task.agent_id.as_ref().is_some_and(|agent| slots.contains(agent));
        let runs = task.state == TaskState::Running;
        assert_eq!(holds, runs, "{}: slot {holds}, state {:?}", task.id, task.state);
    }
}
