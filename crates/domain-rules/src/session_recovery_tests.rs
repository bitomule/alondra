//! The rules suite of the component `session-recovery`: why a task's new session took over, what
//! a task whose session never starts says on its card, and what answering that card does.
use super::lifecycle_tests::{exec, must, sdk_turn, user, world};
use super::*;
use alondra_core::accounts::{AccountId, AccountState, AccountStatus, Provider};
use alondra_domain_model::{FreshSessionCause, HostLostCause, LaunchDecision, LaunchFacts, RefusedLaunchCause};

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

// spec: session-recovery/launch-check/recovery-records-read-back [unit]
#[test]
fn the_causes_a_new_session_was_recorded_with_before_read_back_as_they_were_written() {
    for (stored, cause) in [("profile_folder_missing", FreshSessionCause::ProfileFolderMissing), ("profile_recreated", FreshSessionCause::ProfileRecreated),
        ("profile_not_shared", FreshSessionCause::ProfileNotShared), ("transcript_deleted", FreshSessionCause::TranscriptDeleted)] {
        let read: FreshSessionCause = serde_json::from_value(serde_json::json!(stored)).unwrap();
        assert_eq!(read, cause);
        assert_eq!(serde_json::to_value(&cause).unwrap(), serde_json::json!(stored), "it is written as it always was");
    }
}

// spec: session-recovery/launch-check/recovery-records-read-back [unit]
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

// spec: session-recovery/launch-check/recovery-records-read-back [unit]
#[test]
fn a_command_stored_with_a_cause_of_the_previous_version_still_applies() {
    let stored: Command = serde_json::from_value(serde_json::json!({"kind": "record_fresh_session", "task_id": "t", "cause": "transcript_deleted"})).unwrap();
    assert!(matches!(stored, Command::RecordFreshSession { cause: FreshSessionCause::TranscriptDeleted, .. }));
    let lost: Command = serde_json::from_value(serde_json::json!({"kind": "record_host_lost", "task_id": "t", "reason": "before causes existed"})).unwrap();
    assert!(matches!(lost, Command::RecordHostLost { cause: None, .. }), "a stop stored without a cause is one the user retries");
}

// spec: session-recovery/launch-check/both-present-resumes [unit]
#[test]
fn a_launch_whose_folder_and_transcript_are_there_resumes_the_session() {
    let facts = LaunchFacts { has_session: true, recreated: None, transcript_found: true, cancelled: None };
    assert_eq!(facts.decision(), LaunchDecision::Resume);
}

// spec: session-recovery/launch-check/folder-missing-recreated-from-branch [unit]
// spec: session-recovery/launch-check/folder-missing-no-branch-uses-base [unit]
// spec: session-recovery/launch-check/folder-missing-transcript-missing [unit]
#[test]
fn a_recreated_folder_starts_a_new_session_whether_or_not_the_transcript_is_there() {
    for (recreated, transcript_found) in [(FreshSessionCause::WorktreeRecreatedFromBranch, true), (FreshSessionCause::WorktreeRecreatedFromBranch, false),
        (FreshSessionCause::WorktreeRecreatedFromBase { base: "main".into() }, false)] {
        let facts = LaunchFacts { has_session: true, recreated: Some(recreated.clone()), transcript_found, cancelled: None };
        assert_eq!(facts.decision(), LaunchDecision::Fresh(recreated), "one decision, and the folder is its cause");
    }
}

// spec: session-recovery/launch-check/transcript-missing-new-session [unit]
// spec: session-recovery/launch-check/transcript-of-another-folder [unit]
#[test]
fn a_session_without_a_transcript_of_its_folder_is_replaced_and_a_task_without_a_session_is_not() {
    assert_eq!(LaunchFacts { has_session: true, recreated: None, transcript_found: false, cancelled: None }.decision(), LaunchDecision::Fresh(FreshSessionCause::TranscriptDeleted));
    assert_eq!(LaunchFacts { has_session: false, recreated: None, transcript_found: false, cancelled: None }.decision(), LaunchDecision::Resume, "there is nothing to resume or to replace");
}

// spec: session-recovery/never-starts/new-session-never-starts-card [unit]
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

// spec: session-recovery/never-starts/card-without-other-account [unit]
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

// spec: session-recovery/never-starts/card-move-option-moves [unit]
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

// spec: session-recovery/never-starts/card-move-option-moves [unit]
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

// spec: session-recovery/never-starts/folder-cannot-be-recreated-card [unit]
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

// spec: session-recovery/never-starts/new-session-cancelled-later-launch [unit]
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

// spec: session-recovery/never-starts/new-session-cancelled-later-launch [unit]
#[test]
fn a_launch_after_a_cancelled_new_session_asks_for_one_again_whatever_the_disk_shows() {
    for cause in [FreshSessionCause::WorktreeRecreatedFromBranch, FreshSessionCause::WorktreeRecreatedFromBase { base: "main".into() }, FreshSessionCause::ResumedSessionNeverStarted, FreshSessionCause::TranscriptDeleted] {
        let facts = LaunchFacts { has_session: true, recreated: None, transcript_found: true, cancelled: Some(cause.clone()) };
        assert_eq!(facts.decision(), LaunchDecision::Fresh(cause), "the folder exists and the transcript is there, and the session still cannot be the one that opens");
    }
    assert_eq!(LaunchFacts { has_session: false, recreated: None, transcript_found: true, cancelled: Some(FreshSessionCause::ResumedSessionNeverStarted) }.decision(), LaunchDecision::Resume, "nothing to replace");
}

// spec: session-recovery/launch-check/recovery-records-read-back [unit]
#[test]
fn a_task_stored_without_a_cancelled_new_session_still_loads() {
    let mut s = world();
    sdk_turn(&mut s, "t", "a");
    let mut stored = serde_json::to_value(&s.tasks[&TaskId::from("t")]).unwrap();
    assert!(stored.get("cancelled_new_session").is_none(), "a task with none stores nothing of it");
    stored.as_object_mut().unwrap().remove("cancelled_new_session");
    assert_eq!(serde_json::from_value::<Task>(stored).unwrap().cancelled_new_session, None);
}

// spec: session-recovery/never-starts/new-session-cancelled-card [unit]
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

// spec: session-recovery/never-starts/new-session-cancelled-without-other-account [unit]
#[test]
fn with_no_other_signed_in_account_the_card_of_a_cancelled_new_session_offers_only_to_cancel() {
    let mut s = world();
    sdk_turn(&mut s, "t", "a");
    with_accounts(&mut s, vec![account("default", "Work")]);
    let card = lost_for(&mut s, HostLostCause::NewSessionCancelled);
    assert_eq!(option_ids(&s, &card), [CANCEL_TASK]);
}

// spec: session-recovery/never-starts/new-session-cancelled-later-launch [unit]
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

// spec: session-recovery/never-starts/new-session-cancelled-later-launch [unit]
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

// spec: session-recovery/never-starts/external-causes-keep-try-again [unit]
#[test]
fn a_task_stopped_because_its_account_is_not_signed_in_keeps_try_again() {
    let mut s = world();
    sdk_turn(&mut s, "t", "a");
    must(&mut s, Actor::System, Command::RecordHostLost { task_id: "t".into(), reason: "its Claude account is not signed in".into(), quiet: false, signed_out: true, node: None, cause: None });
    let card = s.interactions.keys().find(|id| id.0.starts_with(HOST_LOST_PREFIX)).unwrap().clone();
    assert_eq!(option_ids(&s, &card), [RETAKE, CANCEL_TASK]);
    assert_eq!(s.interactions[&card].system_card, Some(SystemCard::HostLost { signed_out: true }));
}

// spec: session-recovery/never-starts/external-causes-keep-try-again [unit]
#[test]
fn a_stop_with_no_cause_of_its_own_keeps_try_again() {
    let mut s = world();
    sdk_turn(&mut s, "t", "a");
    must(&mut s, Actor::System, Command::RecordHostLost { task_id: "t".into(), reason: "the node plugin was not found".into(), quiet: false, signed_out: false, node: None, cause: None });
    let card = s.interactions.keys().find(|id| id.0.starts_with(HOST_LOST_PREFIX)).unwrap().clone();
    assert_eq!(option_ids(&s, &card), [RETAKE, CANCEL_TASK]);
    assert!(!matches!(s.interactions[&card].system_card, Some(SystemCard::SessionNeverStarts { .. } | SystemCard::WorktreeUnrecoverable)));
}

// spec: session-recovery/old-cards/old-retry-recovers-deleted-folder [unit]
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

fn antigravity_account(id: &str, name: &str) -> AccountStatus {
    AccountStatus { provider: Provider::Antigravity, ..account(id, name) }
}

/// Task "t" on the Antigravity account "Work", stopped because the host of its new session could
/// not launch either, with `accounts` the accounts Alondra knows.
fn refused_anew(accounts: Vec<AccountStatus>, cause: RefusedLaunchCause) -> (DomainState, InteractionId) {
    let mut s = world();
    sdk_turn(&mut s, "t", "a");
    s.tasks.get_mut(&TaskId::from("t")).unwrap().provider = Provider::Antigravity;
    s.accounts = accounts;
    must(&mut s, Actor::System, Command::RecordHostLost { task_id: "t".into(), reason: "Alondra did not launch its host: its startup data exceeds 64 KiB".into(), quiet: false, signed_out: false, node: None,
        cause: Some(HostLostCause::LaunchRefusedAnew { cause }) });
    let card = s.interactions.keys().find(|id| id.0.starts_with(HOST_LOST_PREFIX)).expect("the task holds on a card").clone();
    (s, card)
}

// spec: session-recovery/refused-launch/refused-launch-records-read-back [unit]
#[test]
fn the_refused_launch_facts_read_back_as_they_were_written_and_the_records_of_the_previous_version_read_back_unchanged() {
    for (cause, key) in [(RefusedLaunchCause::StartupDataTooLarge, "startup_data_too_large"), (RefusedLaunchCause::StartupDataEmpty, "startup_data_empty")] {
        let fact = FreshSessionCause::HostLaunchRefused { cause };
        let written = serde_json::to_value(&fact).unwrap();
        assert_eq!(written, serde_json::json!({"host_launch_refused": {"cause": key}}));
        assert_eq!(fact.key(), "host_launch_refused");
        assert_eq!(cause.key(), key);
        assert_eq!(serde_json::from_value::<FreshSessionCause>(written).unwrap(), fact, "it reads back as it was written");
        let command = Command::RecordFreshSession { task_id: "t".into(), cause: fact.clone() };
        assert_eq!(serde_json::from_value::<Command>(serde_json::to_value(&command).unwrap()).unwrap(), command, "the journal's command reads back as written");
        let lost = HostLostCause::LaunchRefusedAnew { cause };
        assert_eq!(serde_json::from_value::<HostLostCause>(serde_json::to_value(&lost).unwrap()).unwrap(), lost);
        let card = SystemCard::LaunchRefusedAnew { cause };
        assert_eq!(serde_json::from_value::<SystemCard>(serde_json::to_value(&card).unwrap()).unwrap(), card);
    }
    let previous = serde_json::json!(["profile_folder_missing", "profile_recreated", "profile_not_shared", "transcript_deleted", "worktree_recreated_from_branch",
        {"worktree_recreated_from_base": {"base": "main"}}, "resumed_session_never_started"]);
    let read: Vec<FreshSessionCause> = serde_json::from_value(previous.clone()).unwrap();
    assert_eq!(serde_json::to_value(&read).unwrap(), previous, "what the previous version wrote reads back and is written again unchanged");
    let previous_card = serde_json::json!({"kind": "session_never_starts", "account": "Work"});
    assert_eq!(serde_json::to_value(serde_json::from_value::<SystemCard>(previous_card.clone()).unwrap()).unwrap(), previous_card);
    let mut s = world();
    sdk_turn(&mut s, "t", "a");
    must(&mut s, Actor::System, Command::RecordFreshSession { task_id: "t".into(), cause: FreshSessionCause::HostLaunchRefused { cause: RefusedLaunchCause::StartupDataTooLarge } });
    let stored = serde_json::to_value(&s.tasks[&TaskId::from("t")]).unwrap();
    assert_eq!(serde_json::from_value::<Task>(stored).unwrap().fresh_session, Some(FreshSessionCause::HostLaunchRefused { cause: RefusedLaunchCause::StartupDataTooLarge }), "the task keeps the fact");
}

// spec: session-recovery/refused-launch/refused-launch-goes-anew [unit]
// spec: session-recovery/refused-launch/empty-startup-data-is-refused-too [unit]
#[test]
fn a_refused_launch_is_recorded_on_the_task_with_its_cause_and_puts_no_card() {
    for cause in [RefusedLaunchCause::StartupDataTooLarge, RefusedLaunchCause::StartupDataEmpty] {
        let mut s = world();
        sdk_turn(&mut s, "t", "a");
        let cards = s.interactions.len();
        must(&mut s, Actor::System, Command::RecordFreshSession { task_id: "t".into(), cause: FreshSessionCause::HostLaunchRefused { cause } });
        assert_eq!(s.tasks[&TaskId::from("t")].fresh_session, Some(FreshSessionCause::HostLaunchRefused { cause }));
        assert_eq!(s.interactions.len(), cards, "the user has no new card");
    }
}

// spec: session-recovery/refused-launch/refused-new-session-card [unit]
#[test]
fn a_new_session_whose_launch_is_refused_too_stops_on_one_card_that_moves_it_to_another_account_or_cancels_it() {
    let (s, card) = refused_anew(vec![antigravity_account("default", "Work"), antigravity_account("personal", "Personal"), account("other", "Claude account")], RefusedLaunchCause::StartupDataTooLarge);
    assert_eq!(option_ids(&s, &card), ["move_to:antigravity/personal", CANCEL_TASK], "only another account of its own provider");
    assert!(!option_ids(&s, &card).iter().any(|id| id == RETAKE), "trying again fails the same way");
    assert_eq!(s.interactions[&card].system_card, Some(SystemCard::LaunchRefusedAnew { cause: RefusedLaunchCause::StartupDataTooLarge }));
    assert_eq!(s.interactions.keys().filter(|id| id.0.starts_with(HOST_LOST_PREFIX)).count(), 1, "exactly one card");
    assert_eq!(s.tasks[&TaskId::from("t")].state, TaskState::NeedsYou);
    let shown = s.interactions[&card].card.content.as_ref().map(|content| content.body.clone()).unwrap_or_default();
    assert!(shown.contains("startup data exceeds 64 KiB"), "the details say what failed: {shown}");
    assert!(s.interactions[&card].card.effective_title().ends_with("stopped: its host does not start even in a new session"), "{}", s.interactions[&card].card.effective_title());
}

// spec: session-recovery/refused-launch/refused-card-without-other-account [unit]
#[test]
fn with_no_other_signed_in_account_of_its_provider_the_card_of_a_refused_launch_offers_only_to_cancel() {
    let mut signed_out = antigravity_account("personal", "Personal");
    signed_out.state = AccountState::SignedOut;
    let (s, card) = refused_anew(vec![antigravity_account("default", "Work"), signed_out, account("other", "Claude account")], RefusedLaunchCause::StartupDataTooLarge);
    assert_eq!(option_ids(&s, &card), [CANCEL_TASK]);
    assert!(s.interactions[&card].card.why.ends_with("Sign in to another Antigravity account to be able to move it to it."), "{}", s.interactions[&card].card.why);
}

// spec: session-recovery/refused-launch/refused-card-move-option-moves [unit]
#[test]
fn choosing_the_other_account_on_the_card_of_a_refused_launch_closes_it_and_lets_the_task_go_on() {
    let (mut s, card) = refused_anew(vec![antigravity_account("default", "Work"), antigravity_account("personal", "Personal")], RefusedLaunchCause::StartupDataTooLarge);
    let before = s.clone();
    let refused = exec(&mut s, user(), Command::AnswerQuestion { attachments: vec![], interaction_id: card.clone(), option_id: "move_to:antigravity/elsewhere".into(), inputs: Default::default() }).unwrap_err();
    assert_eq!(refused.code, "invalid_input", "an account the card did not offer");
    assert_eq!(s, before);
    must(&mut s, user(), Command::AnswerQuestion { attachments: vec![], interaction_id: card.clone(), option_id: "move_to:antigravity/personal".into(), inputs: Default::default() });
    assert!(!s.open(&s.interactions[&card]), "the card closes");
    assert_eq!(s.tasks[&TaskId::from("t")].state, TaskState::Running);
}

// spec: session-recovery/refused-launch/unreachable-host-keeps-try-again [unit]
#[test]
fn a_host_that_started_and_never_answered_keeps_try_again_and_records_no_refused_launch() {
    let mut s = world();
    sdk_turn(&mut s, "t", "a");
    must(&mut s, Actor::System, Command::RecordHostLost { task_id: "t".into(), reason: "its new host could not start (the host could not be reached: connecting to the host: timed out)".into(), quiet: false, signed_out: false, node: None, cause: None });
    let card = s.interactions.keys().find(|id| id.0.starts_with(HOST_LOST_PREFIX)).unwrap().clone();
    assert_eq!(option_ids(&s, &card), [RETAKE, CANCEL_TASK]);
    assert_eq!(s.interactions[&card].system_card, Some(SystemCard::HostLost { signed_out: false }));
    assert_eq!(s.tasks[&TaskId::from("t")].fresh_session, None, "no refused launch is recorded");
}
