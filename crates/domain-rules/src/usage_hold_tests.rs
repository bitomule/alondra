//! The rules suite of the component `usage-hold`: which tasks a probe, an answer or Try now send
//! on, and the reset time a held task shows.
use super::*;
use alondra_core::accounts::{AccountId, Provider};

fn refused(s: &mut DomainState, task: &str, turn: &str, resets_at: Option<u64>) {
    must(s, Actor::System, Command::RecordTurnBoundary { task_id: task.into(), generation: 1, turn: turn.into(),
        failure: Some(SdkApiFailure { error: "rate_limit".into(), status: Some(429), resets_at, verdict: alondra_domain_model::ProviderVerdict::Usage { resets_at }, ..Default::default() }), failed: None });
}

fn three_held() -> DomainState {
    held_in_order([("t1", "a"), ("t2", "b"), ("t3", "c")])
}

fn held_in_order(refusals: [(&str, &str); 3]) -> DomainState {
    let mut s = world();
    must(&mut s, Actor::System, Command::RegisterAgent { agent_id: "c".into(), name: "c".into(), at: 0 });
    for (task, node) in refusals {
        sdk_turn_on_provider(&mut s, Provider::Claude, task, node, "turn-1", None);
        refused(&mut s, task, "turn-1", None);
    }
    s
}

fn probe(s: &mut DomainState) {
    must(s, Actor::System, Command::ProbeClaudeAccess { provider: Provider::Claude, hold: ProviderHold::Usage, account: Some(AccountId::default_account()) });
}

fn waiting(s: &DomainState) -> Vec<String> {
    s.claude_held().into_iter().map(|held| held.task.0).collect()
}

// spec: usage-hold.resume-on-margin/oldest-goes-first
#[test]
fn a_probe_sends_the_oldest_on_and_the_providers_answer_sends_the_rest() {
    let mut s = three_held();
    probe(&mut s);
    assert_eq!(waiting(&s), ["t2", "t3"]);
    assert_eq!(s.probing().len(), 1, "the account's wait is being probed");
    must(&mut s, Actor::System, Command::RecordRuntimeFacts { task_id: "t1".into(), generation: 1, facts: vec![RuntimeObservation::ModelAnswered] });
    assert_eq!(waiting(&s), Vec::<String>::new());
    assert_aggregate_rules(&s);
}

// spec: usage-hold.resume-on-margin/oldest-goes-first
#[test]
fn the_oldest_refusal_goes_on_first_whatever_the_order_of_the_task_ids() {
    let mut s = held_in_order([("t3", "c"), ("t1", "a"), ("t2", "b")]);
    probe(&mut s);
    assert_eq!(waiting(&s), ["t1", "t2"], "t3 was refused first");
    must(&mut s, Actor::System, Command::RecordRuntimeFacts { task_id: "t3".into(), generation: 1, facts: vec![RuntimeObservation::ModelAnswered] });
    assert_eq!(waiting(&s), Vec::<String>::new(), "its answer lets the rest go on");
    assert_aggregate_rules(&s);
}

// spec: usage-hold.resume-on-margin/oldest-refused-keeps-the-rest
#[test]
fn a_new_refusal_of_the_first_keeps_the_three_waiting() {
    let mut s = three_held();
    probe(&mut s);
    let input = s.lifecycle_journal[&TaskId::from("t1")].iter().rev().find_map(|record| match record {
        LifecycleRecord::Resumed { input, .. } => Some(input.clone()),
        _ => None,
    }).expect("t1 went on");
    must(&mut s, Actor::System, Command::RecordRuntimeFacts { task_id: "t1".into(), generation: 1, facts: vec![RuntimeObservation::TurnStarted { turn: "turn-2".into(), input }] });
    refused(&mut s, "t1", "turn-2", None);
    assert_eq!(waiting(&s), ["t1", "t2", "t3"]);
    assert!(s.probing().is_empty());
    assert_aggregate_rules(&s);
}

// spec: usage-hold.resume-on-margin/try-now-goes-on-at-once
#[test]
fn try_now_sends_the_task_on_whatever_the_readings_say() {
    let mut s = world();
    sdk_turn_on_provider(&mut s, Provider::Claude, "t", "a", "turn-1", None);
    refused(&mut s, "t", "turn-1", None);
    must(&mut s, Actor::System, Command::RecordAccountUsage { provider: Provider::Claude, account: AccountId::default_account(), at: 1, day: "2026-11-30".into(),
        reading: alondra_core::usage::UsageReading { plan: None, complete: false, windows: vec![alondra_core::usage::WindowReading {
            kind: alondra_core::usage::WindowKind::Session, used: alondra_core::usage::Share::FULL, resets_at: None, exhausted: true }] } });
    let card = s.claude_held()[0].card.clone();
    must(&mut s, user(), Command::AnswerQuestion { attachments: vec![], interaction_id: card, option_id: TRY_NOW.into(), inputs: BTreeMap::new() });
    assert_eq!(waiting(&s), Vec::<String>::new());
    assert!(matches!(s.live_state(&"t".into()), Some(alondra_domain::LiveState::Working(_))));
    assert_aggregate_rules(&s);
}

// spec: usage-hold.held-state/state-after-reset-passed
#[test]
fn a_held_task_shows_only_a_reset_time_that_is_still_ahead() {
    let mut s = world();
    sdk_turn_on_provider(&mut s, Provider::Claude, "t", "a", "turn-1", None);
    refused(&mut s, "t", "turn-1", Some(4_102_444_800));
    assert_eq!(s.usage_resets_by_task(4_102_444_799_000), BTreeMap::from([(TaskId::from("t"), 4_102_444_800_000)]));
    assert!(s.usage_resets_by_task(4_102_444_860_000).is_empty());
}
