//! A host reports its own state: whether a turn runs, how far its native process got, the inputs
//! it holds and the last ones it was handed. When that account disagrees with what the task's
//! lifecycle expects, the lifecycle recovers by that fact alone, with the same count of
//! contradictions in a row as any other: its own recovery first, then a host that resumes the
//! session, then the orchestrator's case. Nothing reaches the user and no clock takes part.
use super::lifecycle_tests::{assert_aggregate_rules, last, must, node, refused_unchanged, sdk_turn, task, user, world};
use super::*;
use alondra_domain::ActivityView;

pub(super) const T: &str = "t";

pub(super) fn lifecycle(s: &DomainState) -> std::sync::Arc<alondra_domain::TaskLifecycle> {
    s.lifecycle_of(&T.into()).unwrap()
}
pub(super) fn report(native: NativeRecord, turn_open: bool, outstanding: &[&str], offered: &[&str]) -> HostReport {
    HostReport {
        turn_open,
        native,
        outstanding_inputs: outstanding.iter().map(|id| (*id).to_owned()).collect(),
        offered_inputs: offered.iter().map(|id| (*id).to_owned()).collect(),
        open_decisions: Default::default(),
        idle: !turn_open,
    }
}
pub(super) fn host_state(s: &mut DomainState, state: HostReport, handed: Option<&str>) -> CommandOutcome {
    must(s, Actor::System, Command::RecordHostState { task_id: T.into(), generation: 1, state, handed: handed.map(str::to_owned) })
}
pub(super) fn contradictions(s: &DomainState) -> Vec<(ContradictionRecord, RecoveryRecord)> {
    s.lifecycle_journal[&TaskId::from(T)].iter().filter_map(|record| match record {
        LifecycleRecord::Contradicted { contradiction, recovery } => Some((*contradiction, *recovery)),
        _ => None,
    }).collect()
}
pub(super) fn user_cards(s: &DomainState) -> Vec<InteractionId> {
    s.interactions.values().filter(|i| i.recipient == Recipient::User).map(|i| i.id.clone()).collect()
}
pub(super) fn open_case(s: &DomainState) -> Option<InteractionId> {
    s.interactions.values().find(|i| is_stall_case(i) && s.open(i)).map(|i| i.id.clone())
}
fn admitted(s: &mut DomainState) {
    task(s, T, None);
    must(s, Actor::System, Command::AdmitExecution { provider: alondra_core::accounts::Provider::Claude,
        task_id: T.into(), agent_id: "a".into(), conversation: "conversation-t".into(), instance: "instance-t".into(), host: "sdk-host".into(), model: None,
        account: None, leaves_limit: None,
    });
}
/// A task whose host opened its session and was handed the task's first input, which it has not
/// read yet: the input's id.
fn handed(s: &mut DomainState) -> String {
    admitted(s);
    must(s, Actor::System, Command::RecordRuntimeFacts { task_id: T.into(), generation: 1, facts: vec![RuntimeObservation::ResourceAvailable] });
    lifecycle(s).pending_inputs().first().map(|input| input.as_str().to_owned()).expect("the first input waits for the host")
}
fn pending(s: &DomainState) -> Vec<String> {
    lifecycle(s).pending_inputs().iter().map(|input| input.as_str().to_owned()).collect()
}
pub(super) fn host_ended(s: &mut DomainState) {
    must(s, Actor::System, Command::RecordHostEnded { task_id: T.into(), generation: 1, resumes: true, ended_work: vec![], by_alondra: true });
}

// spec: task-flow/host-state/turn-closed-by-host [unit]
#[test]
fn a_host_that_runs_no_turn_while_the_lifecycle_holds_one_open_ends_that_turn_and_wakes_the_node() {
    let mut s = world();
    sdk_turn(&mut s, T, "a");
    let outcome = host_state(&mut s, report(NativeRecord::Running, false, &[], &[]), None);
    assert_eq!(contradictions(&s), [(ContradictionRecord::TurnClosedByHost, RecoveryRecord::CloseTurn)]);
    let LifecycleRecord::TurnEnded { wake: Some(_), text: Some(text), .. } = last(&s, T) else { panic!("the turn ends and wakes the node: {:?}", last(&s, T)) };
    assert!(text.contains("no turn running"), "{text}");
    assert!(!outcome.effects.iter().any(|effect| matches!(effect, DomainEffect::NotifyUser { .. })));
    assert!(user_cards(&s).is_empty());
    assert_aggregate_rules(&s);
}

// spec: task-flow/host-state/agreeing-state-records-nothing [unit]
#[test]
fn a_host_state_that_agrees_with_the_lifecycle_records_nothing() {
    let mut s = world();
    sdk_turn(&mut s, T, "a");
    let before = s.lifecycle_journal[&TaskId::from(T)].len();
    host_state(&mut s, report(NativeRecord::Running, true, &[], &[]), None);
    host_state(&mut s, report(NativeRecord::Running, false, &["9b2f7a3c-0000-4000-8000-000000000001"], &[]), None);
    assert_eq!(s.lifecycle_journal[&TaskId::from(T)].len(), before, "a running turn, or one an input is about to open, is what the lifecycle expects");
    assert_eq!(lifecycle(&s).activity(), ActivityView::Working);
}

// spec: task-flow/host-state/never-opened [unit]
#[test]
fn a_host_whose_native_process_never_started_is_replaced_by_one_that_opens_the_session() {
    for native in [NativeRecord::SpawnFailed, NativeRecord::Exited, NativeRecord::StreamEnded] {
        let mut s = world();
        admitted(&mut s);
        host_state(&mut s, report(NativeRecord::Unstarted, false, &[], &[]), None);
        assert!(contradictions(&s).is_empty(), "a session that has not started yet contradicts nothing");
        host_state(&mut s, report(native, false, &[], &[]), None);
        assert_eq!(contradictions(&s), [(ContradictionRecord::NeverOpened, RecoveryRecord::ReplaceHost)], "{native:?}");
        assert!(lifecycle(&s).replaces_host(), "the owner replaces the host");
        assert!(user_cards(&s).is_empty());
        assert_aggregate_rules(&s);
    }
}

// spec: task-flow/host-state/input-vanished [unit]
#[test]
fn an_input_the_host_was_handed_and_no_longer_holds_goes_again_with_the_same_text() {
    let mut s = world();
    let input = handed(&mut s);
    host_state(&mut s, report(NativeRecord::Running, false, &[&input], &[&input]), Some("Work"));
    assert!(contradictions(&s).is_empty(), "an input the host still holds is on its way");
    host_state(&mut s, report(NativeRecord::Running, false, &[], &[]), Some("Work"));
    assert!(contradictions(&s).is_empty(), "an input the host never named may not have reached it yet");
    host_state(&mut s, report(NativeRecord::Running, false, &[], &[&input]), Some("Work"));
    assert_eq!(contradictions(&s), [(ContradictionRecord::InputVanished, RecoveryRecord::HandAgain)]);
    let LifecycleRecord::HandoffResent { input: lost, resent, text } = last(&s, T) else { panic!("the input goes again: {:?}", last(&s, T)) };
    assert_eq!(lost, input);
    assert_eq!(text.as_deref(), Some("Work"));
    assert_eq!(pending(&s), [resent]);
    assert!(user_cards(&s).is_empty());
    assert_aggregate_rules(&s);
}

// spec: task-flow/host-state/stream-ended-mid-turn [unit]
#[test]
fn a_stream_that_ends_or_a_process_that_exits_mid_turn_gives_the_node_a_host_that_resumes_its_session() {
    for (native, contradiction) in [(NativeRecord::StreamEnded, ContradictionRecord::StreamEndedMidTurn), (NativeRecord::Exited, ContradictionRecord::NativeGone)] {
        let mut s = world();
        sdk_turn(&mut s, T, "a");
        host_state(&mut s, report(native, true, &[], &[]), None);
        assert_eq!(contradictions(&s), [(contradiction, RecoveryRecord::ReplaceHost)]);
        assert!(lifecycle(&s).replaces_host());
        assert_eq!(lifecycle(&s).activity(), ActivityView::Working, "the turn stays open until the host ends");
        host_ended(&mut s);
        assert!(!lifecycle(&s).replaces_host(), "the host's end settles the replacement");
        assert!(user_cards(&s).is_empty());
        assert_aggregate_rules(&s);
    }
}

// spec: task-flow/host-state/stop-asked-for [unit]
#[test]
fn a_host_that_ends_after_the_user_asked_to_stop_its_turn_contradicts_nothing() {
    let mut s = world();
    sdk_turn(&mut s, T, "a");
    must(&mut s, user(), Command::InterruptTurn { agent_id: "a".into() });
    must(&mut s, Actor::System, Command::RecordInterruptAccepted { task_id: T.into(), generation: 1, turn: "turn-1".into() });
    must(&mut s, user(), Command::ForceStopTurn { agent_id: "a".into() });
    host_state(&mut s, report(NativeRecord::Exited, false, &[], &[]), None);
    assert!(contradictions(&s).is_empty(), "the end of a stopped turn's process is what the lifecycle waits for");
}

// spec: task-flow/host-state/host-being-replaced [unit]
#[test]
fn a_host_already_being_replaced_contradicts_nothing_more() {
    let mut s = world();
    sdk_turn(&mut s, T, "a");
    host_state(&mut s, report(NativeRecord::StreamEnded, true, &[], &[]), None);
    host_state(&mut s, report(NativeRecord::Exited, false, &[], &[]), None);
    assert_eq!(contradictions(&s), [(ContradictionRecord::StreamEndedMidTurn, RecoveryRecord::ReplaceHost)]);
    assert_eq!(lifecycle(&s).recoveries(), 1);
}

// spec: task-flow/host-state/host-unreliable [unit]
#[test]
fn a_host_whose_storage_is_uncertain_is_replaced() {
    let mut s = world();
    sdk_turn(&mut s, T, "a");
    must(&mut s, Actor::System, Command::RecordUnappliedEvidence { task_id: T.into(), generation: 1, evidence: UnappliedEvidence::StorageUncertain });
    assert_eq!(contradictions(&s), [(ContradictionRecord::HostUnreliable, RecoveryRecord::ReplaceHost)]);
    assert!(lifecycle(&s).replaces_host());
    assert!(user_cards(&s).is_empty());
    assert_aggregate_rules(&s);
}

// spec: task-flow/host-state/escalation-without-a-turn [unit]
#[test]
fn an_input_that_keeps_vanishing_goes_again_then_gets_a_new_host_then_the_orchestrators_case() {
    let mut s = world();
    let first = handed(&mut s);
    host_state(&mut s, report(NativeRecord::Running, false, &[], &[&first]), Some("Work"));
    let second = pending(&s).remove(0);
    host_state(&mut s, report(NativeRecord::Running, false, &[], &[&first, &second]), Some("Work"));
    assert_eq!(contradictions(&s).last(), Some(&(ContradictionRecord::InputVanished, RecoveryRecord::ReplaceHost)));
    host_ended(&mut s);
    must(&mut s, Actor::System, Command::RecordRuntimeFacts { task_id: T.into(), generation: 1, facts: vec![RuntimeObservation::ResourceAvailable] });
    let third = pending(&s).remove(0);
    host_state(&mut s, report(NativeRecord::Running, false, &[], &[&third]), Some("Work"));
    assert_eq!(contradictions(&s).last(), Some(&(ContradictionRecord::InputVanished, RecoveryRecord::OpenCase)));
    let case = open_case(&s).expect("the orchestrator gets the case");
    assert_eq!(lifecycle(&s).card_owner(&case), Some(alondra_domain::Owner::Orchestrator));
    assert!(s.interactions[&case].body.contains("losing the message"), "{}", s.interactions[&case].body);
    assert!(user_cards(&s).is_empty());
    assert_aggregate_rules(&s);
}

// spec: task-flow/host-state/only-alondra-records [unit]
#[test]
fn only_alondra_records_a_host_state_and_only_for_the_current_execution() {
    let mut s = world();
    sdk_turn(&mut s, T, "a");
    let state = || report(NativeRecord::Running, false, &[], &[]);
    assert_eq!(refused_unchanged(&mut s, node("a"), Command::RecordHostState { task_id: T.into(), generation: 1, state: state(), handed: None }), "forbidden");
    let stale = refused_unchanged(&mut s, Actor::System, Command::RecordHostState { task_id: T.into(), generation: 2, state: state(), handed: None });
    assert_ne!(stale, "forbidden");
    assert_eq!(lifecycle(&s).activity(), ActivityView::Working);
}

#[test]
fn hosts_alondra_ended_never_run_the_session_out_of_resumes() {
    let mut s = world();
    admitted(&mut s);
    must(&mut s, Actor::System, Command::RecordRuntimeFacts { task_id: T.into(), generation: 1, facts: vec![RuntimeObservation::ResourceAvailable] });
    for _ in 0..alondra_domain_model::RESUMES_WITHOUT_PROGRESS {
        host_ended(&mut s);
    }
    assert!(s.resumes_left(&T.into()), "the ends Alondra caused, one per restart of its daemon, are not the session's own");
    for _ in 0..alondra_domain_model::RESUMES_WITHOUT_PROGRESS {
        must(&mut s, Actor::System, Command::RecordHostEnded { task_id: T.into(), generation: 1, resumes: true, ended_work: vec![], by_alondra: false });
    }
    assert!(!s.resumes_left(&T.into()), "the session's own ends do run it out");
}
