//! The rules suite of the component `session-recovery`: why a task's new session took over, what
//! a task whose session never starts says on its card, and what answering that card does.
use super::host_state_tests::{open_case, user_cards};
use super::lifecycle_tests::{exec, must, sdk_turn, user, world};
use super::*;
use alondra_core::accounts::{AccountId, AccountState, AccountStatus, Provider};
use alondra_domain_model::slot::{HostIncarnation, Liveness};
use alondra_domain_model::{FreshSessionCause, HostEnd, HostFailures, HostLostCause, HostOutcome, LaunchDecision, LaunchFacts, NextHost, RefusedLaunchCause};

const T: &str = "t";

fn id() -> TaskId {
    T.into()
}

fn running() -> DomainState {
    let mut s = world();
    sdk_turn(&mut s, T, "a");
    must(&mut s, Actor::System, Command::RecordHostStarted { task_id: id(), incarnation: host() });
    s
}

fn host() -> HostIncarnation {
    HostIncarnation { generation: 1, owner: 1 }
}

fn ended_with(outcome: HostOutcome, error: &str) -> HostEnd {
    HostEnd { outcome, error: error.into(), session: Some("s1".into()), release: "1.0.0".into(), counted_before: false }
}

fn host_ends(s: &mut DomainState, outcome: HostOutcome, error: &str) {
    let by_alondra = matches!(outcome, HostOutcome::StoppedByAlondra | HostOutcome::AlondraRestarted);
    must(s, Actor::System, Command::RecordHostEnded { task_id: id(), generation: 1, resumes: true, ended_work: vec![], by_alondra, end: Some(ended_with(outcome, error)) });
}

fn start_fails(s: &mut DomainState, why: &str, cause: Option<HostLostCause>) {
    must(s, Actor::System, Command::RecordHostLost { task_id: id(), reason: why.into(), quiet: false, signed_out: false, node: None, cause, release: "1.0.0".into() });
}

fn in_a_row(s: &DomainState) -> u32 {
    s.tasks[&id()].host_failures.in_row
}

fn slot(s: &DomainState) -> &alondra_domain_model::slot::TaskSlot {
    &s.tasks[&id()].slot
}

/// Whether its task owns a slot, uses it now, and waits in the queue for one.
fn owns_uses_queues(s: &DomainState) -> (bool, bool, bool) {
    let task = &s.tasks[&id()];
    (task.owns_slot(), s.slots().contains(&"a".into()), task.queued())
}

const OWNS_AND_USES: (bool, bool, bool) = (true, true, false);
const OWNS_AND_LENDS: (bool, bool, bool) = (true, false, false);

fn failed_in_a_row(failures: u32) -> DomainState {
    let mut s = running();
    for n in 1..=failures {
        host_ends(&mut s, HostOutcome::EndedWithoutResult, &format!("old session {n}"));
    }
    s
}

/// Its session failed three times in a row, and the new one that took its place three more.
fn cannot_start() -> DomainState {
    let mut s = failed_in_a_row(3);
    must(&mut s, Actor::System, Command::RecordFreshSession { task_id: id(), cause: FreshSessionCause::ResumedSessionNeverStarted });
    for n in 1..=3 {
        host_ends(&mut s, HostOutcome::EndedWithoutResult, &format!("new session {n}"));
    }
    s
}

/// One more attempt is owed and waits for the gate, and nothing holds the task any more.
fn waits_for_one_attempt(s: &DomainState, case: &InteractionId) {
    assert!(!s.cannot_start(&id()));
    assert!(!s.open(&s.interactions[case]), "the case ends");
    assert_eq!((slot(s).waits(), s.tasks[&id()].owns_slot(), s.tasks[&id()].queued()), (true, true, false), "it goes on in its own slot, behind nobody");
    assert!(!s.lifecycle_of(&id()).unwrap().pending_inputs().is_empty(), "what it owes starts the attempt");
    assert_eq!(s.next_host(&id()), NextHost::CannotStart, "another failure in a row goes back to the case");
    assert!(user_cards(s).is_empty());
}

/// The card a release that still stopped tasks on them left, with what it offered.
fn left_by_an_earlier_release(s: &mut DomainState, system_card: SystemCard, options: &[&str]) -> InteractionId {
    must(s, Actor::System, Command::RecordHostLost { task_id: id(), reason: "stopped".into(), quiet: false, signed_out: true, node: None, cause: None, release: String::new() });
    let card = s.interactions.keys().find(|id| id.0.starts_with(HOST_LOST_PREFIX)).expect("the task holds on a card").clone();
    let mut left = s.interactions[&card].clone();
    left.system_card = Some(system_card);
    let InteractionPayload::Question { options: offered, .. } = &mut left.payload else { panic!("a question") };
    offered.retain(|option| options.contains(&option.id.as_str()));
    s.interactions.insert(card.clone(), left);
    card
}

fn option_ids(s: &DomainState, card: &InteractionId) -> Vec<String> {
    let InteractionPayload::Question { options, .. } = &s.interactions[card].payload else { panic!("a question") };
    options.iter().map(|option| option.id.clone()).collect()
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
    let facts = LaunchFacts { has_session: true, recreated: None, transcript_found: true, never_started: false, cancelled: None };
    assert_eq!(facts.decision(), LaunchDecision::Resume);
}

// spec: session-recovery/launch-check/folder-missing-recreated-from-branch [unit]
// spec: session-recovery/launch-check/folder-missing-no-branch-uses-base [unit]
// spec: session-recovery/launch-check/folder-missing-transcript-missing [unit]
#[test]
fn a_recreated_folder_starts_a_new_session_whether_or_not_the_transcript_is_there() {
    for (recreated, transcript_found) in [(FreshSessionCause::WorktreeRecreatedFromBranch, true), (FreshSessionCause::WorktreeRecreatedFromBranch, false),
        (FreshSessionCause::WorktreeRecreatedFromBase { base: "main".into() }, false)] {
        let facts = LaunchFacts { has_session: true, recreated: Some(recreated.clone()), transcript_found, never_started: false, cancelled: None };
        assert_eq!(facts.decision(), LaunchDecision::Fresh(recreated), "one decision, and the folder is its cause");
    }
}

// spec: session-recovery/launch-check/transcript-missing-new-session [unit]
// spec: session-recovery/launch-check/transcript-of-another-folder [unit]
#[test]
fn a_session_without_a_transcript_of_its_folder_is_replaced_and_a_task_without_a_session_is_not() {
    assert_eq!(LaunchFacts { has_session: true, recreated: None, transcript_found: false, never_started: false, cancelled: None }.decision(), LaunchDecision::Fresh(FreshSessionCause::TranscriptDeleted));
    assert_eq!(LaunchFacts { has_session: false, recreated: None, transcript_found: false, never_started: false, cancelled: None }.decision(), LaunchDecision::Resume, "there is nothing to resume or to replace");
}

// spec: session-recovery/never-starts/new-session-cancelled-cannot-start [unit]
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

// spec: session-recovery/bounded-recovery/new-sessions-are-bounded [unit]
#[test]
fn only_a_cancelled_new_session_that_was_counted_is_taken_back() {
    let mut s = running();
    let cancel = Command::RecordCancelledNewSession { task_id: id(), conversation: "c1".into() };
    its_session_cannot_go_on(&mut s);
    must(&mut s, Actor::System, Command::RecordFreshSession { task_id: id(), cause: FreshSessionCause::ResumedSessionNeverStarted });
    must(&mut s, Actor::System, cancel.clone());
    assert_eq!(new_sessions(&s), 0, "no host ever started in it");
    must(&mut s, Actor::System, Command::RecordFreshSession { task_id: id(), cause: FreshSessionCause::ResumedSessionNeverStarted });
    a_new_session_takes_over(&mut s, "b");
    gives_the_result_of(&mut s, "first-of-b");
    must(&mut s, Actor::System, cancel);
    assert_eq!(new_sessions(&s), 1, "one that delivered work asked for on its return was not counted");
}

// spec: session-recovery/bounded-recovery/later-turn-sets-the-count-back [unit]
#[test]
fn a_new_session_that_starts_on_a_wake_sets_the_count_back_with_its_next_message() {
    let mut s = running();
    its_session_cannot_go_on(&mut s);
    must(&mut s, Actor::System, Command::RecordFreshSession { task_id: id(), cause: FreshSessionCause::ResumedSessionNeverStarted });
    a_new_session_takes_over(&mut s, "b");
    gives_the_result_of(&mut s, "first-of-b");
    its_session_cannot_go_on(&mut s);
    must(&mut s, Actor::System, Command::RecordFreshSession { task_id: id(), cause: FreshSessionCause::ResumedSessionNeverStarted });
    a_new_session_takes_over(&mut s, "c");
    must(&mut s, Actor::System, Command::TellNode { task_id: id(), text: "Now the changelog".into(), from_user: true, answers: None });
    gives_the_result_of(&mut s, "wake-b-never-took");
    assert_eq!(new_sessions(&s), 2);
    gives_the_result_of(&mut s, "the-message");
    assert_eq!(new_sessions(&s), 0);
}

// spec: session-recovery/never-starts/new-session-cancelled-cannot-start [unit]
#[test]
fn a_launch_after_a_cancelled_new_session_asks_for_one_again_whatever_the_disk_shows() {
    for cause in [FreshSessionCause::WorktreeRecreatedFromBranch, FreshSessionCause::WorktreeRecreatedFromBase { base: "main".into() }, FreshSessionCause::ResumedSessionNeverStarted, FreshSessionCause::TranscriptDeleted] {
        let facts = LaunchFacts { has_session: true, recreated: None, transcript_found: true, never_started: false, cancelled: Some(cause.clone()) };
        assert_eq!(facts.decision(), LaunchDecision::Fresh(cause), "the folder exists and the transcript is there, and the session still cannot be the one that opens");
    }
    assert_eq!(LaunchFacts { has_session: false, recreated: None, transcript_found: true, never_started: false, cancelled: Some(FreshSessionCause::ResumedSessionNeverStarted) }.decision(), LaunchDecision::Resume, "nothing to replace");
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

// spec: session-recovery/never-starts/external-causes-keep-try-again [unit]
#[test]
fn a_task_stopped_because_its_account_is_not_signed_in_keeps_try_again() {
    let mut s = world();
    sdk_turn(&mut s, "t", "a");
    must(&mut s, Actor::System, Command::RecordHostLost { task_id: "t".into(), reason: "its Claude account is not signed in".into(), quiet: false, signed_out: true, node: None, cause: None, release: String::new() });
    let card = s.interactions.keys().find(|id| id.0.starts_with(HOST_LOST_PREFIX)).unwrap().clone();
    assert_eq!(option_ids(&s, &card), [RETAKE, CANCEL_TASK]);
    assert_eq!(s.interactions[&card].system_card, Some(SystemCard::HostLost { signed_out: true }));
}

// spec: session-recovery/old-cards/old-retry-recovers-deleted-folder [unit]
#[test]
fn the_try_again_of_a_card_the_previous_version_wrote_still_lets_the_task_go_on() {
    let mut s = running();
    let card = left_by_an_earlier_release(&mut s, SystemCard::HostLost { signed_out: false }, &[RETAKE, CANCEL_TASK]);
    must(&mut s, user(), Command::AnswerQuestion { attachments: vec![], interaction_id: card.clone(), option_id: RETAKE.into(), inputs: Default::default() });
    assert!(!s.open(&s.interactions[&card]));
    assert_eq!(s.tasks[&id()].state, TaskState::Running);
}

// spec: session-recovery/never-starts/resumed-never-starts-goes-anew [unit]
#[test]
fn a_launch_whose_session_failed_to_start_three_times_starts_a_new_one() {
    let facts = LaunchFacts { has_session: true, recreated: None, transcript_found: true, never_started: true, cancelled: None };
    assert_eq!(facts.decision(), LaunchDecision::Fresh(FreshSessionCause::ResumedSessionNeverStarted));
    let mut s = running();
    for n in 1..=2 {
        host_ends(&mut s, HostOutcome::EndedWithoutResult, "");
        assert_eq!((in_a_row(&s), s.next_host(&id())), (n, NextHost::ResumesSession));
    }
    host_ends(&mut s, HostOutcome::EndedWithoutResult, "");
    assert_eq!(s.next_host(&id()), NextHost::StartsAnew);
    must(&mut s, Actor::System, Command::RecordFreshSession { task_id: id(), cause: FreshSessionCause::ResumedSessionNeverStarted });
    assert_eq!((in_a_row(&s), s.next_host(&id())), (0, NextHost::ResumesSession), "the new session is counted on its own");
    assert!(user_cards(&s).is_empty() && open_case(&s).is_none());
}

// spec: session-recovery/host-outcome/exit-without-result-is-a-failure [unit]
#[test]
fn a_host_that_ends_without_a_result_keeps_its_slot_and_counts_in_the_step_that_records_it() {
    let mut s = running();
    assert_eq!(owns_uses_queues(&s), OWNS_AND_USES);
    host_ends(&mut s, HostOutcome::EndedWithoutResult, "");
    assert_eq!(s.tasks[&id()].host_failures.ends, [ended_with(HostOutcome::EndedWithoutResult, "")]);
    assert_eq!((owns_uses_queues(&s), slot(&s).liveness()), (OWNS_AND_USES, Liveness::Dead));
    assert_eq!(in_a_row(&s), 1);
    assert_eq!(s.lifecycle_of(&id()).unwrap().pending_inputs().len(), 1, "what it did not finish is still owed");
    assert!(user_cards(&s).is_empty());
}

// spec: session-recovery/host-outcome/missing-session-goes-anew [unit]
#[test]
fn a_missing_session_is_recorded_as_one_no_host_resumes_again() {
    let mut s = running();
    host_ends(&mut s, HostOutcome::SessionMissing, "No conversation found");
    assert_eq!(s.tasks[&id()].host_failures.missing.as_deref(), Some("s1"));
    assert_eq!(LaunchFacts { has_session: true, recreated: None, transcript_found: false, never_started: false, cancelled: None }.decision(), LaunchDecision::Fresh(FreshSessionCause::TranscriptDeleted));
    assert!(user_cards(&s).is_empty());
}

// spec: session-recovery/host-outcome/never-run-start-counts [unit]
#[test]
fn a_start_whose_process_never_ran_counts_and_keeps_the_slot() {
    let mut s = running();
    host_ends(&mut s, HostOutcome::AlondraRestarted, "");
    assert_eq!(in_a_row(&s), 0);
    start_fails(&mut s, "spawning the host failed", None);
    assert_eq!(in_a_row(&s), 1);
    assert_eq!(s.tasks[&id()].host_failures.ends.last().unwrap().outcome, HostOutcome::StartFailed);
    assert_eq!((slot(&s).liveness(), owns_uses_queues(&s)), (Liveness::Dead, OWNS_AND_USES));
    assert!(user_cards(&s).is_empty());
}

// spec: session-recovery/host-outcome/what-counts [unit]
#[test]
fn a_host_alondra_stopped_and_one_without_a_result_count_and_a_restart_does_not() {
    for (outcome, count) in [(HostOutcome::StoppedByAlondra, 1), (HostOutcome::EndedWithoutResult, 1), (HostOutcome::AlondraRestarted, 0)] {
        let mut s = running();
        host_ends(&mut s, outcome, "");
        assert_eq!(in_a_row(&s), count, "{outcome:?}");
    }
    let mut s = running();
    for _ in 0..20 {
        host_ends(&mut s, HostOutcome::AlondraRestarted, "");
    }
    assert_eq!(s.next_host(&id()), NextHost::ResumesSession, "restarts never run a session out");
}

// spec: session-recovery/host-outcome/never-run-start-counts [unit]
// spec: session-recovery/never-starts/new-session-never-starts-cannot-start [unit]
#[test]
fn the_starts_that_fail_while_the_change_to_the_new_session_is_open_count_and_end() {
    let mut s = failed_in_a_row(3);
    must(&mut s, Actor::System, Command::RecordFreshSession { task_id: id(), cause: FreshSessionCause::ResumedSessionNeverStarted });
    s.tasks.get_mut(&id()).unwrap().pending_selection = Some(super::spec_tests::pending());
    for n in 1..=3 {
        assert!(!s.cannot_start(&id()), "{n}");
        start_fails(&mut s, "the host's executable cannot start", None);
        assert_eq!(in_a_row(&s).min(3), n);
    }
    assert!(s.cannot_start(&id()), "the hosts of the new session run out");
    assert_eq!(owns_uses_queues(&s), OWNS_AND_LENDS);
}

// spec: session-recovery/host-outcome/what-counts [unit]
#[test]
fn a_host_counts_once_however_many_takeovers_read_its_end() {
    let mut s = running();
    host_ends(&mut s, HostOutcome::EndedWithoutResult, "it said nothing");
    for _ in 0..10 {
        let end = HostEnd { counted_before: true, ..ended_with(HostOutcome::EndedWithoutResult, "it said nothing") };
        must(&mut s, Actor::System, Command::RecordHostEnded { task_id: id(), generation: 1, resumes: true, ended_work: vec![], by_alondra: false, end: Some(end) });
    }
    assert_eq!((in_a_row(&s), s.tasks[&id()].host_failures.ends.len()), (1, 1));
    assert!(user_cards(&s).is_empty(), "no card says the session keeps closing");
}

// spec: session-recovery/host-outcome/speaking-resets [unit]
// spec: session-recovery/never-starts/silent-hosts-reset [unit]
#[test]
fn a_host_that_gives_a_result_starts_the_count_again() {
    let mut s = running();
    for _ in 0..2 {
        host_ends(&mut s, HostOutcome::EndedWithoutResult, "");
    }
    let input = s.lifecycle_of(&id()).unwrap().pending_inputs()[0].as_str().to_owned();
    must(&mut s, Actor::System, Command::RecordRuntimeFacts { task_id: id(), generation: 1, facts: vec![RuntimeObservation::ResourceAvailable, RuntimeObservation::TurnStarted { turn: "turn-2".into(), input }] });
    assert_eq!(in_a_row(&s), 2, "a turn that only started gave no result");
    must(&mut s, Actor::System, Command::RecordTurnBoundary { task_id: id(), generation: 1, turn: "turn-2".into(), failure: None, failed: None });
    assert_eq!(in_a_row(&s), 0);
    for _ in 0..2 {
        host_ends(&mut s, HostOutcome::EndedWithoutResult, "");
    }
    assert_eq!(s.next_host(&id()), NextHost::ResumesSession, "two more do not start a new session");
    assert_eq!(s.tasks[&id()].fresh_session, None);
}

// spec: session-recovery/host-outcome/unknown-liveness-frees-nothing [unit]
#[test]
fn a_host_whose_owner_is_gone_keeps_its_slot_until_a_fact_settles_it() {
    let mut s = running();
    must(&mut s, Actor::System, Command::RecoverStoppedTasks { release: "1.0.0".into() });
    assert_eq!((slot(&s).liveness(), owns_uses_queues(&s)), (Liveness::Unknown, OWNS_AND_USES), "no owner attached yet");
    must(&mut s, Actor::System, Command::ReconcileHosts { alive: Default::default(), unknown: [id()].into() });
    assert_eq!((slot(&s).liveness(), owns_uses_queues(&s)), (Liveness::Unknown, OWNS_AND_USES), "its process still exists");
    must(&mut s, Actor::System, Command::RecordHostStarted { task_id: id(), incarnation: HostIncarnation { generation: 1, owner: 2 } });
    assert_eq!(slot(&s).liveness(), Liveness::Alive, "its owner attached");
    host_ends(&mut s, HostOutcome::EndedWithoutResult, "");
    assert_eq!((slot(&s).liveness(), owns_uses_queues(&s)), (Liveness::Dead, OWNS_AND_USES));
}

// spec: session-recovery/host-outcome/gone-process-is-dead [unit]
#[test]
fn a_host_whose_process_is_gone_when_alondra_starts_is_dead_at_once() {
    let mut s = running();
    must(&mut s, Actor::System, Command::RecoverStoppedTasks { release: "1.0.0".into() });
    must(&mut s, Actor::System, Command::ReconcileHosts { alive: Default::default(), unknown: Default::default() });
    assert_eq!((slot(&s).liveness(), owns_uses_queues(&s)), (Liveness::Dead, OWNS_AND_USES));
}

// spec: session-recovery/host-outcome/old-stop-cards-close [unit]
#[test]
fn the_stop_cards_of_an_earlier_release_close_after_the_update_and_their_tasks_go_on() {
    for card in [SystemCard::WorktreeUnrecoverable, SystemCard::SessionNeverStarts { account: "Work".into() }, SystemCard::NewSessionCancelled, SystemCard::HostLost { signed_out: false }] {
        let mut s = running();
        let left = left_by_an_earlier_release(&mut s, card, &[CANCEL_TASK]);
        must(&mut s, Actor::System, Command::RecoverStoppedTasks { release: "1.0.0".into() });
        assert!(s.interactions[&left].withdrawn, "{:?}", s.interactions[&left].system_card);
        assert_eq!(s.tasks[&id()].state, TaskState::Running);
        assert!(!s.lifecycle_of(&id()).unwrap().pending_inputs().is_empty(), "the task goes on");
        assert_eq!(user_cards(&s).len(), 1, "and no new card is written");
    }
    let mut s = running();
    let left = left_by_an_earlier_release(&mut s, SystemCard::HostLost { signed_out: true }, &[RETAKE, CANCEL_TASK]);
    must(&mut s, Actor::System, Command::RecoverStoppedTasks { release: "1.0.0".into() });
    assert!(s.open(&s.interactions[&left]), "only the user can sign the account in");
}

// spec: session-recovery/host-outcome/outcomes-read-back [unit]
#[test]
fn the_outcomes_the_count_and_the_state_read_back_as_written() {
    let mut s = running();
    host_ends(&mut s, HostOutcome::EndedWithoutResult, "");
    host_ends(&mut s, HostOutcome::SessionMissing, "gone");
    let stored = serde_json::to_value(&s.tasks[&id()].host_failures).unwrap();
    assert_eq!((stored["in_row"].as_u64(), stored["ends"][0]["outcome"].as_str(), stored["ends"][1]["outcome"].as_str()), (Some(2), Some("ended_without_result"), Some("session_missing")));
    assert_eq!(serde_json::from_value::<HostFailures>(stored).unwrap(), s.tasks[&id()].host_failures);
    let s = cannot_start();
    let read: DomainState = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
    assert_eq!(read, s);
    assert!(read.cannot_start(&id()));
    let mut stored = serde_json::to_value(&running().tasks[&id()]).unwrap();
    stored.as_object_mut().unwrap().remove("host_failures");
    assert!(serde_json::from_value::<Task>(stored).unwrap().host_failures.is_empty(), "a task of an earlier release has none");
}

// spec: session-recovery/never-starts/new-session-never-starts-cannot-start [unit]
#[test]
fn a_task_whose_new_session_fails_three_times_too_is_the_orchestrators_case_with_every_end() {
    let s = cannot_start();
    assert!(s.cannot_start(&id()));
    assert_eq!(owns_uses_queues(&s), OWNS_AND_LENDS);
    let case = &s.interactions[&open_case(&s).expect("the case")];
    assert_eq!(case.recipient, Recipient::Orchestrator);
    for session in ["old", "new"] {
        for n in 1..=3 {
            assert!(case.body.contains(&format!("{session} session {n}")), "{}", case.body);
        }
    }
    assert!(user_cards(&s).is_empty());
}

#[test]
fn a_task_none_of_whose_turns_ran_cannot_start_after_three_failed_starts() {
    let mut s = world();
    super::lifecycle_tests::task(&mut s, T, None);
    must(&mut s, Actor::System, Command::AdmitExecution { provider: Default::default(), task_id: id(), agent_id: "a".into(), conversation: "c".into(), instance: "i".into(), host: "sdk-host".into(), model: None, account: None, leaves_limit: None });
    for _ in 0..3 {
        assert!(!s.cannot_start(&id()));
        start_fails(&mut s, "spawning the host failed", None);
    }
    assert!(s.cannot_start(&id()), "no session is there to hand over");
}

// spec: session-recovery/never-starts/new-session-cancelled-cannot-start [unit]
#[test]
fn a_new_session_cancelled_before_any_host_started_is_the_orchestrators_case_with_its_cause() {
    let mut s = running();
    host_ends(&mut s, HostOutcome::AlondraRestarted, "");
    start_fails(&mut s, "could not prepare the handover", Some(HostLostCause::NewSessionCancelled));
    assert!(s.cannot_start(&id()));
    let case = open_case(&s).expect("the case");
    assert!(s.interactions[&case].body.contains("could not prepare the handover"), "{}", s.interactions[&case].body);
    assert!(user_cards(&s).is_empty());
}

// spec: session-recovery/never-starts/cannot-start-tries-again [unit]
#[test]
fn an_update_the_user_and_the_orchestrator_each_give_a_task_that_cannot_start_one_more_attempt() {
    type Event = fn(&mut DomainState, &InteractionId);
    let events: [(&str, Event); 3] = [
        ("an update", |s, _| { must(s, Actor::System, Command::RecoverStoppedTasks { release: "1.1.0".into() }); }),
        ("the user writes", |s, _| { must(s, Actor::System, Command::TellNode { task_id: id(), text: "Sigue".into(), from_user: true, answers: None }); }),
        ("the orchestrator", |s, case| { must(s, Actor::Orchestrator { generation: 0 }, Command::SettleStall { case_id: case.clone(), task_id: id(), outcome: StallOutcome::Instruct { text: "Go on".into() } }); }),
    ];
    for (event, happens) in events {
        let mut s = cannot_start();
        let case = open_case(&s).unwrap();
        must(&mut s, Actor::System, Command::RecoverStoppedTasks { release: "1.0.0".into() });
        assert!(s.cannot_start(&id()), "a restart of the same release changes nothing");
        happens(&mut s, &case);
        println!("{event}");
        waits_for_one_attempt(&s, &case);
        host_ends(&mut s, HostOutcome::EndedWithoutResult, "again");
        assert!(s.cannot_start(&id()), "{event}: one attempt, and back to the orchestrator");
        assert_eq!(owns_uses_queues(&s), OWNS_AND_LENDS);
    }
}

// spec: session-recovery/never-starts/cannot-start-tries-again [unit]
#[test]
fn a_change_of_account_gives_a_task_that_cannot_start_one_more_attempt() {
    let mut s = super::move_tests::on_codex();
    for _ in 0..6 {
        host_ends(&mut s, HostOutcome::EndedWithoutResult, "");
    }
    assert!(s.cannot_start(&id()));
    let case = open_case(&s).unwrap();
    let stamp = s.task_selection_stamp(&id()).unwrap();
    must(&mut s, user(), Command::MoveTask { task_id: id(), expected_selection: stamp, account: super::move_tests::claude() });
    assert!(!s.cannot_start(&id()) && !s.open(&s.interactions[&case]));
    assert!(!s.lifecycle_of(&id()).unwrap().pending_inputs().is_empty());
    assert!(user_cards(&s).is_empty());
}

fn account(id: &str, name: &str) -> AccountStatus {
    AccountStatus { antigravity: None, provider: Provider::Claude, id: AccountId::parse(id).unwrap(), name: name.into(), state: AccountState::SignedIn, native_identity: None, email: None,
        plan: None, billing: Default::default(), sign_ins: 0, profile: None }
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
    must(&mut s, Actor::System, Command::RecordHostLost { task_id: "t".into(), reason: "Alondra did not launch its host: its startup data exceeds 256 KiB".into(), quiet: false, signed_out: false, node: None,
        cause: Some(HostLostCause::LaunchRefusedAnew { cause }), release: String::new() });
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

// spec: session-recovery/refused-launch/unreachable-host-counts-as-a-failure [unit]
#[test]
fn a_host_that_started_and_never_answered_counts_as_a_failure_and_is_no_refused_launch() {
    let mut s = running();
    start_fails(&mut s, "its new host could not start (the host could not be reached: connecting to the host: timed out)", None);
    assert_eq!(in_a_row(&s), 1);
    assert_eq!(owns_uses_queues(&s), OWNS_AND_USES);
    assert_eq!(s.tasks[&id()].fresh_session, None, "no refused launch is recorded");
    assert_eq!(s.next_host(&id()), NextHost::ResumesSession);
    assert!(user_cards(&s).is_empty());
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
    assert!(shown.contains("startup data exceeds 256 KiB"), "the details say what failed: {shown}");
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

fn generation(s: &DomainState) -> u64 {
    s.lifecycle_of(&id()).unwrap().generation()
}

fn new_sessions(s: &DomainState) -> u32 {
    s.tasks[&id()].host_failures.new_sessions
}

/// Three hosts in a row that resume the session the task has now end and say nothing.
fn its_session_cannot_go_on(s: &mut DomainState) {
    for _ in 0..3 {
        let generation = generation(s);
        must(s, Actor::System, Command::RecordHostEnded { task_id: id(), generation, resumes: true, ended_work: vec![], by_alondra: false, end: Some(ended_with(HostOutcome::EndedWithoutResult, "it said nothing")) });
    }
}

/// The node takes up what waits for it in `turn`, and gives its result.
fn gives_the_result_of(s: &mut DomainState, turn: &str) {
    let input = s.lifecycle_of(&id()).unwrap().pending_inputs().first().expect("something waits for the node").as_str().to_owned();
    let generation = generation(s);
    must(s, Actor::System, Command::RecordRuntimeFacts { task_id: id(), generation, facts: vec![RuntimeObservation::ResourceAvailable, RuntimeObservation::TurnStarted { turn: turn.into(), input }] });
    must(s, Actor::System, Command::RecordTurnBoundary { task_id: id(), generation, turn: turn.into(), failure: None, failed: None });
}

/// A new session of the node `agent` takes the task over from the one it has.
fn a_new_session_takes_over(s: &mut DomainState, agent: &str) {
    let ending = generation(s);
    must(s, Actor::System, Command::RecordHostEnded { task_id: id(), generation: ending, resumes: false, ended_work: vec![], by_alondra: true, end: None });
    if !s.agents.contains_key(&AgentId::from(agent)) {
        must(s, Actor::System, Command::RegisterAgent { agent_id: agent.into(), name: agent.into(), at: 0 });
    }
    must(s, Actor::System, Command::AdmitExecution { provider: Default::default(), task_id: id(), agent_id: agent.into(), conversation: format!("conversation-{agent}"),
        instance: format!("instance-{agent}"), host: "sdk-host".into(), model: None, account: None, leaves_limit: None });
}

/// The task has its second new session in a row, and each gave the result of the turn it started with.
fn in_its_second_new_session() -> DomainState {
    let mut s = running();
    for (n, agent) in [(1, "b"), (2, "c")] {
        its_session_cannot_go_on(&mut s);
        assert_eq!(s.next_host(&id()), NextHost::StartsAnew, "new session {n}");
        must(&mut s, Actor::System, Command::RecordFreshSession { task_id: id(), cause: FreshSessionCause::ResumedSessionNeverStarted });
        a_new_session_takes_over(&mut s, agent);
        gives_the_result_of(&mut s, &format!("first-of-{agent}"));
        assert_eq!((in_a_row(&s), new_sessions(&s)), (0, n), "the turn a session starts with proves nothing of the next");
        gives_the_result_of(&mut s, &format!("woken-of-{agent}"));
        assert_eq!(new_sessions(&s), n, "nor does the turn Alondra wakes it for after an empty one");
    }
    s
}

// spec: session-recovery/bounded-recovery/new-sessions-are-bounded [unit]
#[test]
fn a_third_new_session_in_a_row_never_starts_whatever_was_lost() {
    let mut s = in_its_second_new_session();
    let refused = exec(&mut s.clone(), Actor::System, Command::RecordFreshSession { task_id: id(), cause: FreshSessionCause::TranscriptDeleted }).unwrap_err();
    assert_eq!(refused.code, alondra_domain_model::NEW_SESSIONS_RAN_OUT, "a lost transcript starts no other either");

    let mut lost = s.clone();
    start_fails(&mut lost, "its new session could not be prepared", Some(HostLostCause::NewSessionsRanOut));
    its_session_cannot_go_on(&mut s);
    for s in [&s, &lost] {
        assert!(s.cannot_start(&id()));
        let case = &s.interactions[&open_case(s).expect("the case")];
        assert_eq!(case.recipient, Recipient::Orchestrator);
        assert!(case.body.contains("2 new sessions in a row could not go on"), "{}", case.body);
        assert!(user_cards(s).is_empty());
    }
}

// spec: session-recovery/bounded-recovery/later-turn-sets-the-count-back [unit]
#[test]
fn a_later_turn_of_a_new_session_sets_the_count_back() {
    let mut s = in_its_second_new_session();
    must(&mut s, Actor::System, Command::TellNode { task_id: id(), text: "Now the changelog".into(), from_user: true, answers: None });
    gives_the_result_of(&mut s, "woken-again");
    assert_eq!(new_sessions(&s), 2, "the wake that already waited runs before the message, and is no message");
    gives_the_result_of(&mut s, "later");
    assert_eq!(new_sessions(&s), 0);
    its_session_cannot_go_on(&mut s);
    assert_eq!(s.next_host(&id()), NextHost::StartsAnew);
    must(&mut s, Actor::System, Command::RecordFreshSession { task_id: id(), cause: FreshSessionCause::ResumedSessionNeverStarted });
    assert_eq!(new_sessions(&s), 1);
}

// spec: session-recovery/bounded-recovery/new-sessions-are-bounded [unit]
#[test]
fn a_task_out_of_new_sessions_gets_one_more_when_it_tries_again() {
    let mut s = in_its_second_new_session();
    its_session_cannot_go_on(&mut s);
    must(&mut s, Actor::System, Command::TellNode { task_id: id(), text: "Sigue".into(), from_user: true, answers: None });
    assert!(!s.cannot_start(&id()) && s.tries_again_anew(&id()), "the attempt starts a session of its own");
    must(&mut s, Actor::System, Command::RecordFreshSession { task_id: id(), cause: FreshSessionCause::ResumedSessionNeverStarted });
    assert_eq!(exec(&mut s, Actor::System, Command::RecordFreshSession { task_id: id(), cause: FreshSessionCause::ResumedSessionNeverStarted }).unwrap_err().code, alondra_domain_model::NEW_SESSIONS_RAN_OUT);
}

// spec: session-recovery/bounded-recovery/count-reads-back [unit]
#[test]
fn a_count_stored_by_version_0_3_112_reads_as_no_new_session() {
    let stored = serde_json::json!({"in_row": 2, "anew": true, "missing": "s1"});
    let read: HostFailures = serde_json::from_value(stored.clone()).unwrap();
    assert_eq!((read.in_row, read.new_sessions), (2, 0));
    assert_eq!(serde_json::to_value(&read).unwrap(), stored, "none is written as nothing");
}

// spec: session-recovery/bounded-recovery/earlier-session-question-is-the-wait [unit]
#[test]
fn a_new_session_that_rests_on_the_question_of_an_earlier_one_waits_for_the_user() {
    for blocking in [true, false] {
        let mut s = running();
        let options = vec![QuestionOption { id: "work".into(), label: "Work".into(), description: Some("The work account".into()) }];
        must(&mut s, Actor::Agent { agent_id: "a".into() }, Command::RegisterPr { task_id: id(), pr_id: "pr".into(), host: "github.com".into(), repository: "owner/repo".into(), number: 7,
            head: "head1".into(), base: "main".into(), allowed_methods: vec![MergeMethod::Squash], branch: None, worktree: None });
        must(&mut s, Actor::Agent { agent_id: "a".into() }, Command::AskQuestion { attachments: vec![], interaction_id: "q".into(), scope: Scope::Task { task_id: id() }, recipient: Recipient::User,
            body: "Which account?".into(), blocking, card: CardSpec::question("Which account?", &options), options });
        a_new_session_takes_over(&mut s, "b");
        gives_the_result_of(&mut s, "first-of-b");
        let lifecycle = s.lifecycle_of(&id()).unwrap();
        if !blocking {
            assert!(!lifecycle.pending_inputs().is_empty(), "a question that blocks nothing of an earlier session holds nobody");
            continue;
        }
        assert_eq!(lifecycle.awaits(), Some(&alondra_domain::Await::User("q".into())));
        assert!(lifecycle.pending_inputs().is_empty(), "it is told nothing");
        let answered = must(&mut s, user(), Command::AnswerQuestion { attachments: vec![], interaction_id: "q".into(), option_id: "work".into(), inputs: Default::default() });
        assert!(answered.effects.iter().any(|effect| matches!(effect, DomainEffect::NotifyAgent { agent_id, .. } if agent_id.0 == "b")), "the answer goes to the session that waits: {:?}", answered.effects);
    }
}
