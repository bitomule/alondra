//! The rules suite of the component `antigravity` for the holds of its accounts: a key Google
//! refuses, a used-up quota of one group of models and an `agy` that runs none of Alondra's tools.
use super::*;
use super::super::move_tests::{self, catalog, move_to, on_codex};
use alondra_core::accounts::{AccountBilling, AccountChange, AccountId, AccountKey, AccountState, AccountStatus, AntigravityStatus, Provider};
use alondra_core::antigravity_account::{Access, Settings};

fn key(id: &str) -> AccountKey {
    AccountKey::new(Provider::Antigravity, AccountId::parse(id).unwrap())
}

fn account(id: &str, access: Access) -> AccountStatus {
    AccountStatus { antigravity: Some(AntigravityStatus::of(&Settings::of(access), access.takes_key())), provider: Provider::Antigravity,
        id: AccountId::parse(id).unwrap(), name: id.into(), state: AccountState::SignedIn, native_identity: None, email: None, plan: None,
        billing: if access.takes_key() { AccountBilling::PayPerUse } else { AccountBilling::default() }, sign_ins: 0, profile: None }
}

fn checked(s: &mut DomainState, accounts: Vec<AccountStatus>) {
    must(s, Actor::System, Command::RecordAccounts { accounts, reserve: alondra_core::usage::default_reserve() });
}

fn state(s: &DomainState, id: &str) -> AccountState {
    s.accounts.iter().find(|status| status.provider == Provider::Antigravity && status.id.as_str() == id).unwrap().state
}

/// Task `t`, whose first turn Google refused the key of the account `studio` in.
fn refused_key() -> DomainState {
    let mut s = world();
    checked(&mut s, vec![account("studio", Access::ApiKey)]);
    sdk_turn_on_provider(&mut s, Provider::Antigravity, "t", "a", "turn-1", Some("studio"));
    fail_turn(&mut s, "t", "turn-1", "authentication_failed", Some(401));
    s
}

fn save_key(s: &mut DomainState) {
    must(s, user(), Command::RecordAccountCredential { account: key("studio"), set: true });
}

fn signed_in(s: &mut DomainState) -> Result<CommandOutcome, DomainError> {
    let card = sign_in_cards(s)[0].id.clone();
    exec(s, user(), Command::AnswerQuestion { attachments: vec![], interaction_id: card, option_id: SIGNED_IN.into(), inputs: BTreeMap::new() })
}

// spec: antigravity-keys/signed-out/new-key-lets-the-task-go-on
#[test]
fn a_task_held_for_a_refused_key_goes_on_once_another_key_is_saved() {
    let mut s = refused_key();
    save_key(&mut s);
    checked(&mut s, vec![account("studio", Access::ApiKey)]);
    signed_in(&mut s).expect("the task goes on with the new key");
    assert_eq!(kinds(&s, "t").last().map(String::as_str), Some("resumed"));
    turn_on_resumed(&mut s, "t", "turn-2");
    fail_turn(&mut s, "t", "turn-2", "authentication_failed", Some(401));
    assert_eq!(held(&s), [("t".into(), ProviderHold::SignedOut)], "the second key is refused too");
    assert_eq!(sign_in_cards(&s).len(), 1);
    assert_eq!(state(&s, "studio"), AccountState::SignedOut);
    assert_aggregate_rules(&s);
}

// spec: antigravity-keys/signed-out/a-key-refused-during-a-turn-holds-the-task
#[test]
fn a_key_refused_during_a_turn_signs_its_account_out_and_holds_the_task_on_the_sign_in_card() {
    let s = refused_key();
    assert_eq!(held(&s), [("t".into(), ProviderHold::SignedOut)]);
    assert_eq!(sign_in_cards(&s)[0].card.effective_title(), "Sign in to Antigravity outside Alondra");
    assert_eq!(state(&s, "studio"), AccountState::SignedOut);
    assert!(status(&s, "studio").antigravity.as_ref().unwrap().key_refused, "Accounts asks for another key");
    assert_aggregate_rules(&s);
}

// spec: antigravity-keys/signed-out/refused-key-outlives-the-check
#[test]
fn a_check_with_the_same_key_leaves_the_account_signed_out_until_another_key_is_saved() {
    let mut s = refused_key();
    checked(&mut s, vec![account("studio", Access::ApiKey)]);
    assert_eq!(state(&s, "studio"), AccountState::SignedOut, "agy accepts any key");
    let kept = serde_json::to_value(status(&s, "studio")).unwrap();
    *s.accounts.iter_mut().find(|status| status.id.as_str() == "studio").unwrap() = serde_json::from_value(kept).unwrap();
    checked(&mut s, vec![account("studio", Access::ApiKey)]);
    assert_eq!(state(&s, "studio"), AccountState::SignedOut, "after a restart too");
    save_key(&mut s);
    checked(&mut s, vec![account("studio", Access::ApiKey)]);
    assert_eq!(state(&s, "studio"), AccountState::SignedIn);
}

const NOON: i64 = 1_790_000_000_000;
const HOUR: i64 = 3_600_000;

fn status<'a>(s: &'a DomainState, id: &str) -> &'a AccountStatus {
    s.accounts.iter().find(|status| status.provider == Provider::Antigravity && status.id.as_str() == id).unwrap()
}

/// `agy /usage` read `at`: how full the pools of "gemini-4" and "gemini-3.8" are, and when each
/// resets.
fn usage(s: &mut DomainState, at: i64, pools: [(&str, f64, Option<i64>); 2]) {
    use alondra_core::usage::{Share, UsageReading, WindowKind, WindowReading};
    let windows = pools.into_iter().map(|(model, used, resets_at)| WindowReading {
        kind: WindowKind::Other(format!("{}requests:{model}", alondra_core::antigravity_account::WINDOW_PREFIX)),
        used: Share::of(used), resets_at, exhausted: used >= 1.0, models: ["low", "medium", "high"].map(|level| format!("{model}-{level}")).into() }).collect();
    must(s, Actor::System, Command::RecordAccountUsage { provider: Provider::Antigravity, account: AccountId::default_account(),
        reading: UsageReading { plan: None, complete: true, windows }, at, day: "2026-12-25".into() });
}

/// Task `id` runs `turn-1` on `model` of the default Google account.
fn running(s: &mut DomainState, id: &str, node: &str, model: &str) {
    use alondra_core::model_selection::{ModelKey, ModelProfile, ModelSelection, TaskSelection};
    sdk_turn_on_provider(s, Provider::Antigravity, id, node, "turn-1", None);
    let mut selection = TaskSelection::automatic(ModelProfile::General);
    selection.effective = Some(ModelSelection { model: ModelKey { provider: Provider::Antigravity, model: model.into() }, reasoning_effort: Some("high".into()), catalog_revision: "fixture".into() });
    s.tasks.get_mut(&TaskId::from(id)).unwrap().selection = Some(selection);
}

fn quota_ends(s: &mut DomainState, id: &str, resets_at: Option<i64>) {
    must(s, Actor::System, Command::RecordTurnBoundary { task_id: id.into(), generation: 1, turn: "turn-1".into(), failed: None,
        failure: Some(SdkApiFailure { error: "rate_limit".into(), status: Some(429), resets_at: resets_at.map(|at| u64::try_from(at / 1000).unwrap()), ..Default::default() }) });
}

fn answers(s: &mut DomainState, id: &str) {
    must(s, Actor::System, Command::RecordRuntimeFacts { task_id: id.into(), generation: 1, facts: vec![RuntimeObservation::ModelAnswered] });
}

/// The default Google account with a task on "gemini-4" and another on "gemini-3.8", both running.
fn two_groups() -> DomainState {
    let mut s = world();
    checked(&mut s, vec![account("default", Access::Google)]);
    usage(&mut s, NOON - HOUR, [("gemini-4", 0.4, None), ("gemini-3.8", 0.2, None)]);
    running(&mut s, "t", "a", "gemini-4");
    running(&mut s, "u", "b", "gemini-3.8");
    s
}

// spec: antigravity-usage/usage/an-answer-frees-only-its-group
#[test]
fn an_answer_on_one_group_leaves_the_tasks_of_the_other_waiting() {
    let mut s = two_groups();
    must(&mut s, Actor::System, Command::RegisterAgent { agent_id: "c".into(), name: "c".into(), at: 0 });
    running(&mut s, "v", "c", "gemini-4");
    quota_ends(&mut s, "t", Some(NOON + 2 * HOUR));
    quota_ends(&mut s, "v", Some(NOON + 2 * HOUR));
    answers(&mut s, "u");
    assert_eq!(held(&s), [("t".into(), ProviderHold::Usage), ("v".into(), ProviderHold::Usage)], "gemini-3.8 says nothing of gemini-4");
    let pool = s.claude_held()[0].pool.clone();
    must(&mut s, Actor::System, Command::ProbeClaudeAccess { provider: Provider::Antigravity, hold: ProviderHold::Usage, account: Some(AccountId::default_account()), pool });
    assert_eq!(held(&s), [("v".into(), ProviderHold::Usage)], "one task tries first");
    turn_on_resumed(&mut s, "t", "turn-2");
    answers(&mut s, "t");
    assert_eq!(held(&s), [], "gemini-4 answered: what waited for it goes on");
    assert_aggregate_rules(&s);
}

// spec: antigravity-usage/usage/reading-gives-the-reset
#[test]
fn a_reading_that_shows_the_group_run_out_gives_the_time_the_task_waits_for() {
    let mut s = two_groups();
    quota_ends(&mut s, "t", None);
    assert!(s.usage_resets_by_task(NOON).is_empty());
    usage(&mut s, NOON + HOUR / 6, [("gemini-4", 1.0, Some(NOON + 5 * HOUR)), ("gemini-3.8", 0.5, Some(NOON + HOUR))]);
    assert_eq!(s.usage_resets_by_task(NOON), BTreeMap::from([(TaskId::from("t"), NOON + 5 * HOUR)]), "never the reset of the other group");
}

fn finish(s: &mut DomainState, id: &str, turn: &str) -> CommandOutcome {
    must(s, Actor::System, Command::RecordTurnBoundary { task_id: id.into(), generation: 1, turn: turn.into(), failure: None, failed: None })
}

fn started(s: &mut DomainState, id: &str) {
    must(s, Actor::System, Command::RecordToolsStarted { task_id: id.into(), generation: 1 });
}

/// Task `t` stopped because the default account, "Work", started none of Alondra's tools, with the
/// accounts `others` beside it.
fn blocked(others: Vec<AccountStatus>) -> (DomainState, InteractionId) {
    let mut s = world();
    checked(&mut s, others.into_iter().chain([named("default", "Work", AccountState::SignedIn)]).collect());
    sdk_turn_on_provider(&mut s, Provider::Antigravity, "t", "a", "turn-1", None);
    assert_eq!(notices(&finish(&mut s, "t", "turn-1")), 1, "the user hears of it");
    let card = tools_card(&s).expect("the task stops on the card");
    (s, card)
}

fn named(id: &str, name: &str, state: AccountState) -> AccountStatus {
    AccountStatus { name: name.into(), state, ..account(id, Access::Google) }
}

fn tools_card(s: &DomainState) -> Option<InteractionId> {
    s.interactions.values().find(|card| card.system_card == Some(SystemCard::ToolsBlocked) && s.open(card)).map(|card| card.id.clone())
}

fn press(s: &mut DomainState, card: &InteractionId, option: &str) -> Result<CommandOutcome, DomainError> {
    exec(s, user(), Command::AnswerQuestion { attachments: vec![], interaction_id: card.clone(), option_id: option.into(), inputs: BTreeMap::new() })
}

fn options(s: &DomainState, card: &InteractionId) -> Vec<String> {
    let InteractionPayload::Question { options, .. } = &s.interactions[card].payload else { panic!("a question") };
    options.iter().map(|option| option.label.clone()).collect()
}

// spec: antigravity-nodes/nodes/blocked-tools-hold-the-task-and-the-account
#[test]
fn a_turn_that_ends_without_alondras_tools_holds_its_task_and_its_account() {
    let (s, card) = blocked(vec![]);
    assert_eq!(s.interactions[&card].card.effective_title(), "This Antigravity account does not let nodes use Alondra's tools");
    assert_eq!(s.tasks[&TaskId::from("t")].state, TaskState::NeedsYou);
    assert!(s.lifecycle_of(&"t".into()).unwrap().pending_inputs().is_empty(), "nothing is tried again by itself");
    assert_eq!(state(&s, "default"), AccountState::PolicyRefused, "it takes no more nodes");
    let mut later = s.clone();
    checked(&mut later, vec![named("default", "Work", AccountState::SignedIn)]);
    assert_eq!(state(&later, "default"), AccountState::PolicyRefused, "its daily check does not give it back");
    assert_aggregate_rules(&s);
}

// spec: antigravity-nodes/nodes/blocked-tools-card-options
#[test]
fn the_card_offers_to_try_again_and_each_account_that_can_take_the_task() {
    let mut lab = named("lab", "Lab", AccountState::PolicyRefused);
    lab.antigravity.as_mut().unwrap().tools_blocked = true;
    let (s, card) = blocked(vec![named("home", "Home", AccountState::SignedIn), named("old", "Old", AccountState::SignedOut), lab]);
    assert_eq!(options(&s, &card), ["Try again", "Move to “Home”"]);
    let (s, card) = blocked(vec![]);
    assert_eq!(options(&s, &card), ["Try again"]);
}

// spec: antigravity-nodes/nodes/trying-again-gives-the-account-back
#[test]
fn trying_again_gives_the_account_back_only_once_its_tools_start() {
    let (mut s, card) = blocked(vec![]);
    press(&mut s, &card, TRY_TOOLS_AGAIN).unwrap();
    assert_eq!(kinds(&s, "t").last().map(String::as_str), Some("resumed"), "the task goes on in its session");
    assert!(s.tools_start_again(&"t".into()), "with a new host");
    must(&mut s, Actor::System, Command::RecordHostEnded { task_id: "t".into(), generation: 1, resumes: true, ended_work: vec![], by_alondra: true, end: None });
    assert!(!s.tools_start_again(&"t".into()), "only once");
    let mut again = s.clone();
    started(&mut s, "t");
    assert_eq!(state(&s, "default"), AccountState::SignedIn);
    turn_on_pending(&mut again, "turn-2");
    finish(&mut again, "t", "turn-2");
    assert!(tools_card(&again).is_some_and(|second| second != card), "a turn without them stops it again");
    assert_eq!(state(&again, "default"), AccountState::PolicyRefused);
    assert_aggregate_rules(&again);
}

fn turn_on_pending(s: &mut DomainState, turn: &str) {
    let input = s.lifecycle_of(&"t".into()).unwrap().pending_inputs().first().expect("the task goes on with an input").as_str().to_owned();
    must(s, Actor::System, Command::RecordRuntimeFacts { task_id: "t".into(), generation: 1, facts: vec![RuntimeObservation::TurnStarted { turn: turn.into(), input }] });
}

// spec: antigravity-nodes/nodes/moving-leaves-the-account-blocked
#[test]
fn moving_the_task_leaves_the_first_account_without_nodes_until_the_user_changes_it() {
    let (mut s, card) = blocked(vec![named("home", "Home", AccountState::SignedIn)]);
    press(&mut s, &card, "move_to:antigravity/home").unwrap();
    assert!(tools_card(&s).is_none());
    assert_eq!(s.tasks[&TaskId::from("t")].state, TaskState::Running);
    assert_eq!(state(&s, "default"), AccountState::PolicyRefused);
    let mut toggled = s.clone();
    for change in [AccountChange::Disable { account: AccountId::default_account() }, AccountChange::Enable { account: AccountId::default_account() }] {
        must(&mut toggled, user(), Command::ChangeAccounts { provider: Provider::Antigravity, change });
    }
    checked(&mut toggled, vec![named("default", "Work", AccountState::SignedIn), named("home", "Home", AccountState::SignedIn)]);
    assert_eq!(state(&toggled, "default"), AccountState::SignedIn, "turned off and on again");
    checked(&mut s, vec![AccountStatus { name: "Work".into(), ..account("default", Access::Enterprise) }, named("home", "Home", AccountState::SignedIn)]);
    assert_eq!(state(&s, "default"), AccountState::SignedIn, "it signs in another way");
}

// spec: antigravity-nodes/nodes/moving-leaves-the-account-blocked
#[test]
fn moving_the_task_without_its_card_withdraws_it_and_the_task_goes_on_on_the_other_account() {
    let (mut s, card) = blocked(vec![named("home", "Home", AccountState::SignedIn)]);
    must(&mut s, Actor::System, Command::RecordModelCatalog { catalog: crate::move_tests::catalog(Provider::Antigravity, "home", "gemini-4-carbon") });
    let mut selection = alondra_core::model_selection::TaskSelection::automatic(alondra_core::model_selection::ModelProfile::Implementation);
    selection.native_tool_denials = Some(vec![]);
    must(&mut s, Actor::System, Command::RecordTaskSelection { task_id: "t".into(), selection, pending: None });
    let stamp = s.task_selection_stamp(&"t".into()).unwrap();
    must(&mut s, user(), Command::MoveTask { task_id: "t".into(), expected_selection: stamp, account: key("home") });
    must(&mut s, Actor::System, Command::RecordHostEnded { task_id: "t".into(), generation: 1, resumes: false, by_alondra: true, ended_work: vec![], end: None });
    must(&mut s, Actor::System, Command::DeferTaskMove { task_id: "t".into(), account: key("home") });
    assert!(s.interactions[&card].withdrawn, "the card of the account the task left goes away");
    assert_eq!(s.lifecycle_of(&"t".into()).unwrap().pending_inputs().len(), 1, "the next node has something to start with");
    assert_eq!(crate::move_tests::situation(&s), Situation::Waiting(WaitsFor::Step(AlondraStep::Starting)), "it starts on the account it moved to");
    must(&mut s, Actor::System, Command::AdmitExecution { provider: Provider::Antigravity, task_id: "t".into(), agent_id: "b".into(), conversation: "next".into(),
        instance: "next".into(), host: "sdk-host".into(), model: None, account: Some(key("home").account), leaves_limit: None });
    assert_eq!(s.tasks[&TaskId::from("t")].account_key(), key("home"));
    let lifecycle = s.lifecycle_of(&"t".into()).unwrap();
    let (generation, input) = (lifecycle.execution().unwrap().generation(), lifecycle.pending_inputs().first().unwrap().as_str().to_owned());
    must(&mut s, Actor::System, Command::RecordRuntimeFacts { task_id: "t".into(), generation, facts: vec![
        RuntimeObservation::ResourceAvailable, RuntimeObservation::TurnStarted { turn: "turn-2".into(), input },
    ] });
    assert_eq!(s.tasks[&TaskId::from("t")].state, TaskState::Running);
    assert_eq!(state(&s, "default"), AccountState::PolicyRefused, "the account it left still takes no nodes");
    assert_aggregate_rules(&s);
}

// spec: antigravity-nodes/nodes/late-notice-lifts-the-hold
#[test]
fn tools_that_start_late_withdraw_the_card_and_give_the_account_back() {
    let (mut s, card) = blocked(vec![]);
    started(&mut s, "t");
    assert!(s.interactions[&card].withdrawn);
    assert_eq!(kinds(&s, "t").last().map(String::as_str), Some("resumed"));
    assert_eq!(state(&s, "default"), AccountState::SignedIn);
    assert_aggregate_rules(&s);
}

// spec: antigravity-nodes/nodes/only-a-finished-turn-tells
#[test]
fn only_a_turn_that_finished_on_a_host_of_this_alondra_tells_its_tools_are_blocked() {
    let google = || vec![named("default", "Work", AccountState::SignedIn)];
    let node = |s: &mut DomainState| { checked(s, google()); sdk_turn_on_provider(s, Provider::Antigravity, "t", "a", "turn-1", None); };
    let ends: [(&str, fn(&mut DomainState)); 6] = [
        ("the user interrupts it", |s| { must(s, Actor::System, Command::RecordTurnBoundary { task_id: "t".into(), generation: 1, turn: "turn-1".into(), failure: None, failed: Some("interrupted".into()) }); }),
        ("its host dies", |s| { must(s, Actor::System, Command::RecordHostEnded { task_id: "t".into(), generation: 1, resumes: true, ended_work: vec![], by_alondra: false, end: None }); }),
        ("a rate limit", |s| { fail_turn(s, "t", "turn-1", "rate_limit", Some(429)); }),
        ("a refused sign-in", |s| { fail_turn(s, "t", "turn-1", "authentication_failed", Some(401)); }),
        ("a failure", |s| { must(s, Actor::System, Command::RecordTurnBoundary { task_id: "t".into(), generation: 1, turn: "turn-1".into(), failure: None, failed: Some("refusal".into()) }); }),
        ("an earlier Alondra's host", |s| { s.tasks.get_mut(&TaskId::from("t")).unwrap().node_tools = None; finish(s, "t", "turn-1"); }),
    ];
    for (what, end) in ends {
        let mut s = world();
        node(&mut s);
        end(&mut s);
        assert!(tools_card(&s).is_none(), "{what}");
        assert_ne!(state(&s, "default"), AccountState::PolicyRefused, "{what}");
    }
    let mut s = world();
    node(&mut s);
    finish(&mut s, "t", "turn-1");
    assert!(tools_card(&s).is_some(), "a turn that finished does tell");
}

/// The host said its account was refused for want of a sign-in or a key: the account is signed
/// out, so no other work starts on it, and the task's card asks to sign in before trying again.
// spec: antigravity-keys/signed-out/refusal-signs-the-account-out
#[test]
fn a_host_refused_for_its_sign_in_signs_its_account_out_and_asks_to_sign_in() {
    use alondra_core::accounts::{AccountId, AccountState, AccountStatus, Provider};
    let mut s = world();
    must(&mut s, Actor::System, Command::RecordAccounts { accounts: vec![AccountStatus { antigravity: None, provider: Provider::Antigravity, id: AccountId::default_account(),
        name: "Antigravity".into(), state: AccountState::SignedIn, native_identity: None, email: None, plan: None, billing: Default::default(), sign_ins: 0, profile: None }],
        reserve: alondra_core::usage::default_reserve() });
    sdk_turn_on_provider(&mut s, Provider::Antigravity, "t", "a", "turn-1", None);
    must(&mut s, Actor::System, Command::RecordHostLost { task_id: "t".into(), reason: "Antigravity is not signed in on this account".into(), quiet: false, signed_out: true, node: None, cause: None, release: String::new() });
    let card = s.interactions.values().find(|card| card.id.0.starts_with(HOST_LOST_PREFIX)).expect("the task holds on a card");
    assert_eq!(card.card.effective_title(), "Sign in to Antigravity outside Alondra");
    assert!(retakes(card), "the card tries again once the user signed in");
    assert_eq!(s.accounts[0].state, AccountState::SignedOut);
    assert_eq!(s.tasks[&TaskId::from("t")].state, TaskState::NeedsYou);
    assert_aggregate_rules(&s);
}

/// Antigravity accounts run nodes: a task moves to one whose catalog offers a model.
// spec: antigravity-nodes/nodes/task-moves-to-antigravity
#[test]
fn a_task_moves_to_an_antigravity_account() {
    let mut s = on_codex();
    let mut statuses = s.accounts.clone();
    let mut antigravity = move_tests::account(Provider::Antigravity, "default", AccountState::SignedIn);
    antigravity.antigravity = Some(alondra_core::accounts::AntigravityStatus::of(&Default::default(), false));
    statuses.push(antigravity);
    must(&mut s, Actor::System, Command::RecordAccounts { accounts: statuses, reserve: alondra_core::usage::default_reserve() });
    must(&mut s, Actor::System, Command::RecordModelCatalog { catalog: catalog(Provider::Antigravity, "default", "gemini") });
    let target = AccountKey::native(Provider::Antigravity);
    assert!(s.move_task_action(&"t".into(), target.clone()).enabled);
    move_to(&mut s, target.clone()).unwrap();
    assert_eq!(s.moving_to(&"t".into()), Some(&target));
}

/// The key of a named Antigravity account changes while other commits land: its record is judged
/// on the domain as it stands, so it never fails as stale after the key was already written.
// spec: antigravity-nodes/nodes/key-change-recorded-against-the-current-state
#[test]
fn a_credential_change_is_recorded_whatever_committed_since_it_was_read() {
    let mut s = on_codex();
    let mut statuses = s.accounts.clone();
    let mut studio = move_tests::account(Provider::Antigravity, "studio", AccountState::SignedIn);
    studio.antigravity = Some(alondra_core::accounts::AntigravityStatus::of(&alondra_core::antigravity_account::Settings::of(alondra_core::antigravity_account::Access::ApiKey), false));
    statuses.push(studio);
    must(&mut s, Actor::System, Command::RecordAccounts { accounts: statuses, reserve: alondra_core::usage::default_reserve() });
    let envelope = CommandEnvelope { protocol_version: PROTOCOL_VERSION, data_epoch: s.data_epoch.clone(), command_id: "credential".into(), expected_revision: 0,
        command: Command::RecordAccountCredential { account: AccountKey::new(Provider::Antigravity, AccountId::parse("studio").unwrap()), set: true } };
    must(&mut s, user(), Command::SetPriority { task_id: "t".into(), priority: TaskPriority::Low });
    s.execute(&user(), &envelope).unwrap();
    let recorded = s.accounts.iter().find(|status| status.id.as_str() == "studio").unwrap();
    assert!(recorded.antigravity.as_ref().unwrap().key_set);
    assert_eq!(recorded.sign_ins, 1);
}
