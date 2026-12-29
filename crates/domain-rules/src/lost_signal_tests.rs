//! The signals that used to be waited out by a clock are facts: the owner of a working node's
//! host ended, the host did not take a forced stop, the provider is idle while the node's own
//! work waits to be read, or the host no longer lists a decision the user answered. Each is a
//! contradiction of the lifecycle, recovered with the same count in a row as any other and with
//! no card for the user.
use super::decision_tests::{answer, bash, card_of};
use super::host_state_tests::{contradictions, host_ended, host_state, lifecycle, open_case, report, user_cards, T};
use super::lifecycle_tests::{assert_aggregate_rules, last, must, refused_unchanged, sdk_turn, user, world};
use super::*;
use alondra_domain::ActivityView;

fn owner_ended(s: &mut DomainState, cause: OwnerEndCause) {
    must(s, Actor::System, Command::RecordOwnerEnded { task_id: T.into(), generation: 1, cause });
}
fn force_unapplied(s: &mut DomainState) {
    must(s, Actor::System, Command::RecordForceUnapplied { task_id: T.into(), generation: 1 });
}
fn provider_idle(s: &mut DomainState) {
    must(s, Actor::System, Command::RecordProviderIdle { task_id: T.into(), generation: 1 });
}
fn force_requested(s: &mut DomainState) {
    must(s, user(), Command::InterruptTurn { agent_id: "a".into() });
    must(s, Actor::System, Command::RecordInterruptAccepted { task_id: T.into(), generation: 1, turn: "turn-1".into() });
    must(s, user(), Command::ForceStopTurn { agent_id: "a".into() });
}
fn facts(s: &mut DomainState, facts: Vec<RuntimeObservation>) {
    must(s, Actor::System, Command::RecordRuntimeFacts { task_id: T.into(), generation: 1, facts });
}
/// A node whose own work ended after its turn did, with no turn taking up its notice.
fn work_ended_unread(s: &mut DomainState) {
    sdk_turn(s, T, "a");
    facts(s, vec![RuntimeObservation::WorkStarted { turn: "turn-1".into(), work: "tests".into() }]);
    must(s, Actor::System, Command::RecordTurnBoundary { task_id: T.into(), generation: 1, turn: "turn-1".into(), failure: None, failed: None });
    facts(s, vec![RuntimeObservation::WorkEnded { work: "tests".into(), continuation: "tests-done".into() }]);
}
fn decisions(open: &[u64]) -> HostReport {
    let mut state = report(NativeRecord::Running, true, &[], &[]);
    state.open_decisions = open.iter().map(u64::to_string).collect();
    state
}

// spec: lost-signal/lost-signal/owner-ended [unit]
#[test]
fn an_owner_that_ends_while_its_node_works_has_the_host_taken_over() {
    for cause in [OwnerEndCause::Panicked, OwnerEndCause::Stopped] {
        let mut s = world();
        sdk_turn(&mut s, T, "a");
        owner_ended(&mut s, cause);
        assert_eq!(contradictions(&s), [(ContradictionRecord::OwnerEnded, RecoveryRecord::TakeOver)], "{cause:?}");
        assert_eq!(lifecycle(&s).activity(), ActivityView::Working, "the turn goes on under the owner that takes the host over");
        assert!(user_cards(&s).is_empty());
        assert_aggregate_rules(&s);
    }
}

// spec: lost-signal/lost-signal/owner-ended-at-rest [unit]
#[test]
fn an_owner_that_ends_while_its_node_rests_contradicts_nothing() {
    let mut s = world();
    sdk_turn(&mut s, T, "a");
    super::lifecycle_tests::deliver(&mut s, T, "a", "result");
    must(&mut s, Actor::System, Command::RecordTurnBoundary { task_id: T.into(), generation: 1, turn: "turn-1".into(), failure: None, failed: None });
    assert_eq!(lifecycle(&s).activity(), ActivityView::Resting);
    let before = s.lifecycle_journal[&TaskId::from(T)].len();
    owner_ended(&mut s, OwnerEndCause::Panicked);
    assert!(contradictions(&s).is_empty());
    assert_eq!(s.lifecycle_journal[&TaskId::from(T)].len(), before);
}

// spec: lost-signal/lost-signal/owner-ended-escalates [unit]
#[test]
fn an_owner_that_keeps_ending_gets_a_new_host_then_the_orchestrators_case() {
    let mut s = world();
    sdk_turn(&mut s, T, "a");
    owner_ended(&mut s, OwnerEndCause::Panicked);
    owner_ended(&mut s, OwnerEndCause::Panicked);
    assert_eq!(contradictions(&s).last(), Some(&(ContradictionRecord::OwnerEnded, RecoveryRecord::ReplaceHost)));
    assert!(lifecycle(&s).replaces_host());
    host_ended(&mut s);
    facts(&mut s, vec![RuntimeObservation::ResourceAvailable]);
    owner_ended(&mut s, OwnerEndCause::Panicked);
    assert_eq!(contradictions(&s).last(), Some(&(ContradictionRecord::OwnerEnded, RecoveryRecord::OpenCase)));
    let case = open_case(&s).expect("the orchestrator gets the case");
    assert_eq!(lifecycle(&s).card_owner(&case), Some(alondra_domain::Owner::Orchestrator));
    assert!(user_cards(&s).is_empty());
    assert_aggregate_rules(&s);
}

// spec: lost-signal/lost-signal/force-unapplied [unit]
#[test]
fn a_forced_stop_the_host_did_not_take_replaces_the_host() {
    let mut s = world();
    sdk_turn(&mut s, T, "a");
    force_requested(&mut s);
    force_unapplied(&mut s);
    assert_eq!(contradictions(&s), [(ContradictionRecord::ForceUnapplied, RecoveryRecord::ReplaceHost)]);
    assert!(lifecycle(&s).replaces_host(), "the owner ends the host itself");
    host_ended(&mut s);
    assert!(!lifecycle(&s).replaces_host());
    assert_ne!(lifecycle(&s).activity(), ActivityView::Working, "the forced turn ends with its host");
    assert!(user_cards(&s).is_empty());
    assert_aggregate_rules(&s);
}

// spec: lost-signal/lost-signal/force-unapplied-without-force [unit]
#[test]
fn a_failed_stop_control_with_no_forced_stop_asked_contradicts_nothing() {
    let mut s = world();
    sdk_turn(&mut s, T, "a");
    force_unapplied(&mut s);
    assert!(contradictions(&s).is_empty());
    assert!(!lifecycle(&s).replaces_host());
}

// spec: lost-signal/lost-signal/wake-untaken [unit]
#[test]
fn a_provider_idle_while_finished_work_waits_to_be_read_tells_the_node_its_work_ended() {
    let mut s = world();
    work_ended_unread(&mut s);
    provider_idle(&mut s);
    assert_eq!(contradictions(&s), [(ContradictionRecord::WakeUntaken, RecoveryRecord::Wake)]);
    let LifecycleRecord::Told { text: Some(text), .. } = last(&s, T) else { panic!("the node is told: {:?}", last(&s, T)) };
    assert_eq!(text, alondra_domain_model::WORK_ENDED);
    provider_idle(&mut s);
    assert_eq!(contradictions(&s).len(), 1, "a node already told owes no second notice");
    assert!(user_cards(&s).is_empty());
    assert_aggregate_rules(&s);
}

// spec: lost-signal/lost-signal/idle-without-unread-work [unit]
#[test]
fn a_provider_idle_with_no_finished_work_waiting_records_nothing() {
    let mut s = world();
    sdk_turn(&mut s, T, "a");
    facts(&mut s, vec![RuntimeObservation::WorkStarted { turn: "turn-1".into(), work: "tests".into() }]);
    provider_idle(&mut s);
    must(&mut s, Actor::System, Command::RecordTurnBoundary { task_id: T.into(), generation: 1, turn: "turn-1".into(), failure: None, failed: None });
    provider_idle(&mut s);
    facts(&mut s, vec![
        RuntimeObservation::WorkEnded { work: "tests".into(), continuation: "tests-done".into() },
        RuntimeObservation::TurnResumed { turn: "turn-2".into(), continuation: "tests-done".into() },
    ]);
    provider_idle(&mut s);
    assert!(contradictions(&s).is_empty(), "a running turn, running work or a turn that took the notice up owes no wake");
}

// spec: lost-signal/lost-signal/decision-gone [unit]
#[test]
fn an_answered_decision_the_host_no_longer_lists_ends_and_the_turn_goes_on() {
    let mut s = world();
    sdk_turn(&mut s, T, "a");
    must(&mut s, Actor::System, bash(7, "ls"));
    must(&mut s, user(), answer(&card_of(7), Hold::ALLOW, None));
    host_state(&mut s, decisions(&[7]), None);
    assert!(contradictions(&s).is_empty(), "the host still holds the answer on its way");
    host_state(&mut s, decisions(&[]), None);
    assert_eq!(contradictions(&s), [(ContradictionRecord::DecisionGone, RecoveryRecord::AbortDecision)]);
    assert!(matches!(last(&s, T), LifecycleRecord::DecisionAborted { epoch: 7, .. }), "{:?}", last(&s, T));
    assert_eq!(lifecycle(&s).activity(), ActivityView::Working);
    assert!(user_cards(&s).iter().all(|card| card.0 == card_of(7)), "no card beyond the answered one");
    assert_aggregate_rules(&s);
}

// spec: lost-signal/lost-signal/unanswered-decision-is-not-gone [unit]
#[test]
fn a_decision_the_user_has_not_answered_is_never_gone() {
    let mut s = world();
    sdk_turn(&mut s, T, "a");
    must(&mut s, Actor::System, bash(7, "ls"));
    host_state(&mut s, decisions(&[]), None);
    assert!(contradictions(&s).is_empty(), "the card still waits on the user");
}

// spec: lost-signal/lost-signal/only-alondra-records [unit]
#[test]
fn only_alondra_records_a_lost_signal() {
    let mut s = world();
    sdk_turn(&mut s, T, "a");
    let node = super::lifecycle_tests::node("a");
    for command in [
        Command::RecordOwnerEnded { task_id: T.into(), generation: 1, cause: OwnerEndCause::Panicked },
        Command::RecordForceUnapplied { task_id: T.into(), generation: 1 },
        Command::RecordProviderIdle { task_id: T.into(), generation: 1 },
    ] {
        assert_eq!(refused_unchanged(&mut s, node.clone(), command), "forbidden");
    }
    assert_eq!(lifecycle(&s).activity(), ActivityView::Working);
}
