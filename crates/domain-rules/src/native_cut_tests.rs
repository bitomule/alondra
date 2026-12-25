// implements: task-flow/codex-cut
//! A turn Codex cut by itself is treated by its cause: its approval reviewer's stop is told to the
//! node, an unexplained cut goes on twice in ten minutes, a failure that passes goes on after a
//! growing wait five times, and past them the user decides on one card.
use super::lifecycle_tests::{assert_aggregate_rules, exec, last, must, sdk_turn_on_provider, user, world};
use super::*;
use alondra_core::accounts::{AccountBilling, AccountId, AccountState, AccountStatus, Provider};
use alondra_domain::LiveState;

const MINUTE: Millis = 60_000;

fn codex_task(claude: bool) -> DomainState {
    let mut s = world();
    let mut accounts = vec![account(Provider::Codex)];
    if claude {
        accounts.push(account(Provider::Claude));
    }
    must(&mut s, Actor::System, Command::RecordAccounts { accounts, reserve: alondra_core::usage::default_reserve() });
    sdk_turn_on_provider(&mut s, Provider::Codex, "t", "a", "turn-1", None);
    s
}

fn account(provider: Provider) -> AccountStatus {
    AccountStatus { antigravity: None, provider, id: AccountId::default_account(), name: format!("{provider:?}"), state: AccountState::SignedIn,
        native_identity: None, email: None, plan: None, billing: AccountBilling::default(), sign_ins: 0, profile: None }
}

fn cut(s: &mut DomainState, turn: &str, cut: NativeCut, at: Millis) -> CommandOutcome {
    must(s, Actor::System, Command::RecordNativeCut { task_id: "t".into(), generation: 1, turn: turn.into(), cut, at })
}

/// The node was told `text` and starts `turn` with it.
fn told_and_started(s: &mut DomainState, turn: &str) -> String {
    let LifecycleRecord::Told { input, text: Some(text), .. } = last(s, "t") else { panic!("the node is told: {:?}", last(s, "t")) };
    must(s, Actor::System, Command::RecordRuntimeFacts { task_id: "t".into(), generation: 1, facts: vec![
        RuntimeObservation::TurnStarted { turn: turn.into(), input },
    ] });
    text
}

fn situation(s: &DomainState) -> Situation {
    ReadIndex::build(s).task(&"t".into()).expect("a reading").situation
}

fn options(s: &DomainState, card: &InteractionId) -> Vec<String> {
    let InteractionPayload::Question { options, .. } = &s.interactions[card].payload else { panic!("a question") };
    options.iter().map(|option| option.id.clone()).collect()
}

// spec: task-flow/codex-cut/reviewer-stop-tells-the-node [unit]
// spec: task-flow/codex-cut/reviewer-stops-are-not-counted [unit]
#[test]
fn the_approval_reviewers_stop_tells_the_node_what_it_refused_and_asks_nobody() {
    let mut s = codex_task(true);
    let ended = cut(&mut s, "turn-1", NativeCut::Reviewer { denied: vec!["docker system prune -af".into(), "rm -rf build".into()] }, 0);
    assert_eq!(ended.effects.iter().filter(|effect| matches!(effect, DomainEffect::NotifyUser { .. })).count(), 0);
    assert!(s.interactions.is_empty(), "no card: {:?}", s.interactions.keys().collect::<Vec<_>>());
    let text = told_and_started(&mut s, "turn-2");
    assert!(text.contains("approval reviewer") && text.contains("the user did not interrupt you"), "{text}");
    assert!(text.contains("\n- docker system prune -af\n- rm -rf build\n"), "{text}");
    assert!(text.contains("`ask`"), "{text}");
    assert_eq!(s.live_state(&"t".into()), Some(LiveState::Working(alondra_domain::Worker::Turn)));
    for turn in ["turn-2", "turn-3", "turn-4"] {
        cut(&mut s, turn, NativeCut::Reviewer { denied: vec![] }, 1);
        assert!(s.interactions.is_empty(), "the reviewer's stops are never tried again nor counted");
        told_and_started(&mut s, &format!("{turn}-next"));
    }
    assert_aggregate_rules(&s);
}

// spec: task-flow/codex-cut/unexplained-cut-goes-on-twice [unit]
// spec: task-flow/codex-cut/carry-on-is-one-more-try [unit]
#[test]
fn an_unexplained_cut_goes_on_twice_in_ten_minutes_and_the_third_asks_the_user() {
    let mut s = codex_task(true);
    cut(&mut s, "turn-1", NativeCut::Unexplained, 0);
    assert_eq!(told_and_started(&mut s, "turn-2"), CUT_AGAIN);
    cut(&mut s, "turn-2", NativeCut::Unexplained, 4 * MINUTE);
    assert_eq!(told_and_started(&mut s, "turn-3"), CUT_AGAIN);
    assert!(s.interactions.is_empty());
    let ended = cut(&mut s, "turn-3", NativeCut::Unexplained, 9 * MINUTE);
    let card = turn_ended_card_id(&"t".into(), 1, "turn-3");
    assert_eq!(s.interactions[&card].card.effective_title(), "Codex cut the turn 3 times");
    assert_eq!(s.interactions[&card].card.why, NATIVE_CUT_AGAIN_WHY);
    assert_eq!(options(&s, &card), [CODEX_AGAIN, MOVE_TO_CLAUDE]);
    assert_eq!(ended.effects.iter().filter(|effect| matches!(effect, DomainEffect::NotifyUser { .. })).count(), 1);
    assert_eq!(situation(&s), Situation::NeedsYou);
    must(&mut s, user(), Command::AnswerQuestion { attachments: vec![], interaction_id: card, option_id: CODEX_AGAIN.into(), inputs: Default::default() });
    let LifecycleRecord::Answered { input, text: Some(text), .. } = last(&s, "t") else { panic!("answered: {:?}", last(&s, "t")) };
    assert!(text.starts_with("Go on with your task"), "one more try: {text}");
    must(&mut s, Actor::System, Command::RecordRuntimeFacts { task_id: "t".into(), generation: 1, facts: vec![
        RuntimeObservation::TurnStarted { turn: "turn-4".into(), input },
    ] });
    cut(&mut s, "turn-4", NativeCut::Unexplained, 9 * MINUTE + 30_000);
    assert!(s.interactions.contains_key(&turn_ended_card_id(&"t".into(), 1, "turn-4")), "the one more try was only one");
    assert_aggregate_rules(&s);
}

// spec: task-flow/codex-cut/move-to-claude-goes-on-there [unit]
#[test]
fn moving_to_claude_from_the_card_closes_it_and_tells_the_claude_node_how_to_go_on() {
    let mut s = super::move_tests::on_codex();
    cut(&mut s, "turn", NativeCut::Unexplained, 0);
    told_and_started(&mut s, "turn-2");
    cut(&mut s, "turn-2", NativeCut::Unexplained, MINUTE);
    told_and_started(&mut s, "turn-3");
    cut(&mut s, "turn-3", NativeCut::Unexplained, 2 * MINUTE);
    let card = turn_ended_card_id(&"t".into(), 1, "turn-3");
    assert_eq!(options(&s, &card), [CODEX_AGAIN, MOVE_TO_CLAUDE]);
    let answer = Command::AnswerQuestion { attachments: vec![], interaction_id: card.clone(), option_id: MOVE_TO_CLAUDE.into(), inputs: Default::default() };
    assert_eq!(exec(&mut s.clone(), user(), answer.clone()).unwrap_err().code, "invalid_input", "the task is still on Codex");
    let stamp = s.task_selection_stamp(&"t".into()).unwrap();
    must(&mut s, user(), Command::MoveTask { task_id: "t".into(), expected_selection: stamp, account: super::move_tests::claude() });
    must(&mut s, user(), answer);
    assert!(!s.open(&s.interactions[&card]), "the card is answered");
    let LifecycleRecord::Answered { card: answered, text: Some(text), .. } = last(&s, "t") else { panic!("answered: {:?}", last(&s, "t")) };
    assert_eq!((answered, text.as_str()), (card, MOVED_TO_CLAUDE));
    assert_ne!(situation(&s), Situation::NeedsYou);
    assert_aggregate_rules(&s);
}

// spec: task-flow/codex-cut/cuts-far-apart-go-on [unit]
#[test]
fn cuts_more_than_ten_minutes_apart_each_go_on() {
    let mut s = codex_task(false);
    let mut turn = "turn-1".to_owned();
    for at in [0, 4, 11, 20, 31] {
        cut(&mut s, &turn, NativeCut::Unexplained, at * MINUTE);
        assert!(s.interactions.is_empty(), "cut at minute {at}");
        turn = format!("turn-after-{at}");
        told_and_started(&mut s, &turn);
    }
    assert_aggregate_rules(&s);
}

// spec: task-flow/codex-cut/without-a-claude-account [unit]
#[test]
fn without_a_claude_account_the_card_only_tries_codex_again() {
    let mut s = codex_task(false);
    for (turn, next) in [("turn-1", "turn-2"), ("turn-2", "turn-3")] {
        cut(&mut s, turn, NativeCut::Unexplained, 0);
        told_and_started(&mut s, next);
    }
    cut(&mut s, "turn-3", NativeCut::Unexplained, 0);
    assert_eq!(options(&s, &turn_ended_card_id(&"t".into(), 1, "turn-3")), [CODEX_AGAIN]);
}

// spec: task-flow/codex-cut/asked-for-cut-stays-an-interruption [unit]
#[test]
fn a_cut_alondra_asked_for_stays_an_interruption() {
    for kind in [NativeCut::Unexplained, NativeCut::Reviewer { denied: vec!["make deploy".into()] }] {
        let mut s = codex_task(true);
        must(&mut s, user(), Command::InterruptTurn { agent_id: "a".into() });
        cut(&mut s, "turn-1", kind, 0);
        assert!(s.interactions.is_empty());
        assert!(matches!(last(&s, "t"), LifecycleRecord::TurnEnded { .. }), "nothing is told to the node: {:?}", last(&s, "t"));
        assert_eq!(s.live_state(&"t".into()), Some(LiveState::Paused));
        assert!(s.tasks[&TaskId::from("t")].native_retries.is_none());
    }
}

// spec: task-flow/codex-cut/passing-failure-waits-and-goes-on [unit]
#[test]
fn a_failure_that_passes_goes_on_after_a_growing_wait_five_times_then_asks_the_user() {
    let mut s = codex_task(true);
    let mut at = 0;
    for (attempt, wait) in [(1, 2_000), (2, 4_000), (3, 8_000), (4, 16_000), (5, 30_000)] {
        let turn = format!("turn-{attempt}");
        cut(&mut s, &turn, NativeCut::Transient { code: "serverOverloaded".into() }, at);
        assert!(s.interactions.is_empty(), "attempt {attempt}");
        assert_eq!(situation(&s), Situation::Waiting(WaitsFor::ProviderApi), "it waits by itself, never paused for the user");
        assert_eq!(s.next_native_retry(), Some(at + wait));
        must(&mut s, Actor::System, Command::RetryNativeTurns { now: at + wait - 1 });
        assert!(matches!(last(&s, "t"), LifecycleRecord::TurnEnded { .. }), "not yet");
        at += wait;
        must(&mut s, Actor::System, Command::RetryNativeTurns { now: at });
        assert_eq!(s.next_native_retry(), None);
        assert_eq!(told_and_started(&mut s, &format!("turn-{}", attempt + 1)), FAILED_AGAIN);
    }
    cut(&mut s, "turn-6", NativeCut::Transient { code: "responseStreamDisconnected".into() }, at);
    let card = turn_ended_card_id(&"t".into(), 1, "turn-6");
    assert_eq!(s.interactions[&card].card.effective_title(), "Codex keeps failing");
    assert_eq!(options(&s, &card), [CODEX_AGAIN, MOVE_TO_CLAUDE]);
    assert_eq!(s.next_native_retry(), None);
    assert_eq!(situation(&s), Situation::NeedsYou);
    assert_aggregate_rules(&s);
}

// spec: task-flow/codex-cut/finished-turn-starts-the-count-again [unit]
#[test]
fn a_turn_that_goes_through_ends_the_failures_in_a_row() {
    let mut s = codex_task(true);
    for n in 1..=4 {
        cut(&mut s, &format!("turn-{n}"), NativeCut::Transient { code: "serverOverloaded".into() }, 0);
        must(&mut s, Actor::System, Command::RetryNativeTurns { now: MINUTE });
        told_and_started(&mut s, &format!("turn-{}", n + 1));
    }
    must(&mut s, Actor::System, Command::RecordTurnBoundary { task_id: "t".into(), generation: 1, turn: "turn-5".into(), failure: None, failed: None });
    assert!(s.tasks[&TaskId::from("t")].native_retries.is_none());
    must(&mut s, Actor::System, Command::TellNode { task_id: "t".into(), text: "Go on".into(), from_user: true, answers: None });
    told_and_started(&mut s, "turn-6");
    cut(&mut s, "turn-6", NativeCut::Transient { code: "serverOverloaded".into() }, 0);
    assert_eq!(s.tasks[&TaskId::from("t")].native_retries.as_ref().map(|retries| retries.failures), Some(1));
}

// spec: task-flow/codex-cut/message-takes-the-place-of-the-retry [unit]
#[test]
fn a_message_during_the_wait_takes_the_place_of_the_retry() {
    let mut s = codex_task(true);
    cut(&mut s, "turn-1", NativeCut::Transient { code: "httpConnectionFailed".into() }, 0);
    assert_eq!(s.next_native_retry(), Some(2_000));
    must(&mut s, Actor::System, Command::TellNode { task_id: "t".into(), text: "Use the cached build".into(), from_user: true, answers: None });
    let text = told_and_started(&mut s, "turn-2");
    assert_eq!(text, "Use the cached build");
    must(&mut s, Actor::System, Command::RetryNativeTurns { now: MINUTE });
    assert!(matches!(last(&s, "t"), LifecycleRecord::TurnStarted { .. }), "nothing more is sent: {:?}", last(&s, "t"));
    assert_eq!(s.next_native_retry(), None);
}

/// The user pauses the task's node.
fn pause(s: &mut DomainState, at: Millis) {
    must(s, Actor::System, Command::MoveNode { agent_id: "a".into(), event: NodeEvent::Paused {
        pause: Pause { reason: PauseReason::ByUser, since: at, cut: None, turn_since: None, cleanup: PauseCleanup::Done, released: false },
    } });
}

#[test]
fn a_task_the_user_pauses_during_the_wait_reads_paused_and_goes_on_once_after_they_resume_it() {
    for resumed_before_the_wait_ends in [true, false] {
        let mut s = codex_task(true);
        cut(&mut s, "turn-1", NativeCut::Transient { code: "serverOverloaded".into() }, 0);
        assert_eq!(situation(&s), Situation::Waiting(WaitsFor::ProviderApi));
        pause(&mut s, 1_000);
        assert_eq!(situation(&s), Situation::Paused);
        if !resumed_before_the_wait_ends {
            must(&mut s, Actor::System, Command::RetryNativeTurns { now: 2_000 });
            assert_eq!(situation(&s), Situation::Paused);
        }
        must(&mut s, Actor::System, Command::MoveNode { agent_id: "a".into(), event: NodeEvent::Resumed });
        if resumed_before_the_wait_ends {
            assert_eq!(situation(&s), Situation::Waiting(WaitsFor::ProviderApi));
            assert_eq!(s.next_native_retry(), Some(2_000));
        }
        let mut told = Vec::new();
        for now in [2_000, MINUTE] {
            must(&mut s, Actor::System, Command::RetryNativeTurns { now });
            told = s.lifecycle_journal[&TaskId::from("t")].iter().filter_map(|record| match record {
                LifecycleRecord::Told { input, text: Some(text), .. } | LifecycleRecord::Resumed { input, text: Some(text), .. } => Some((input.clone(), text.clone())),
                _ => None,
            }).collect::<Vec<_>>();
            assert_eq!(told.len(), 1, "it is sent on once: {told:?}");
        }
        let (input, text) = told.remove(0);
        assert!(text.contains("ended on a failure that passes"), "{text}");
        must(&mut s, Actor::System, Command::RecordRuntimeFacts { task_id: "t".into(), generation: 1, facts: vec![
            RuntimeObservation::TurnStarted { turn: "turn-2".into(), input },
        ] });
        assert_eq!(situation(&s), Situation::Working(Doing::Turn));
        assert_eq!(s.next_native_retry(), None);
        assert_aggregate_rules(&s);
    }
}

#[test]
fn the_retry_command_is_alondras_alone() {
    let mut s = codex_task(true);
    assert_eq!(exec(&mut s, user(), Command::RetryNativeTurns { now: 0 }).unwrap_err().code, "forbidden");
    assert_eq!(exec(&mut s, user(), Command::RecordNativeCut { task_id: "t".into(), generation: 1, turn: "turn-1".into(), cut: NativeCut::Unexplained, at: 0 }).unwrap_err().code, "forbidden");
}
