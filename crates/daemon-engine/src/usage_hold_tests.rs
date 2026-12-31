//! The engine suite of the component `usage-hold`: which readings, resets and restarts send a task
//! its usage limit holds on.
use super::*;
use alondra_core::usage::{UsageReading, WindowKind, WindowReading};
use alondra_domain_model::{TaskId, WaitingTask, account_to_go_on, waiting_keeps_the_cache};
use alondra_core::accounts::{AccountBilling, AccountState, AccountStatus};

const MINUTE: Millis = 60_000;

fn at(hour: i64, minute: i64) -> Millis {
    1_790_000_000_000 + (hour * 60 + minute) * MINUTE
}

/// Tasks held by usage limits, the readings recorded and the daemon's schedule over them.
struct World {
    state: DomainState,
    held: Vec<ProviderHeld>,
    refused: BTreeMap<InteractionId, Millis>,
    schedule: Schedule,
}

impl World {
    fn new() -> Self {
        Self { state: DomainState::new("epoch"), held: vec![], refused: BTreeMap::new(), schedule: Schedule::default() }
    }

    fn hold(&mut self, task: &str, provider: Provider, account: &str, refused: Millis, resets_at: Option<Millis>) -> &mut Self {
        let card = InteractionId::from(format!("claude-usage-limit-{task}-{refused}").as_str());
        self.held.retain(|held| held.task != TaskId::from(task));
        self.held.push(ProviderHeld { provider, task: task.into(), hold: ProviderHold::Usage, card: card.clone(),
            account: AccountId::parse(account).unwrap(), resets_at: resets_at.map(|at| u64::try_from(at / 1000).unwrap()), pool: None });
        self.refused.insert(card, refused);
        self
    }

    fn release(&mut self, task: &str) {
        self.held.retain(|held| held.task != TaskId::from(task));
    }

    fn reading(&mut self, provider: Provider, account: &str, measured: Millis, used: f64) {
        let kind = match provider {
            Provider::Claude => WindowKind::Session,
            Provider::Codex => WindowKind::Other("codex:account:primary:300".into()),
            Provider::Antigravity => WindowKind::Other(format!("{}requests:gemini", alondra_core::antigravity_account::WINDOW_PREFIX)),
        };
        let reading = UsageReading { plan: None, complete: false, windows: vec![WindowReading { kind, used: Share::of(used), resets_at: None, exhausted: used >= 1.0, models: vec![] }] };
        let account = AccountId::parse(account).unwrap();
        let position = self.state.account_usage.iter().position(|usage| usage.provider == provider && usage.account == account);
        let next = alondra_core::usage::record(position.map(|at| &self.state.account_usage[at]), provider, &account, &reading, measured, "2026-11-30");
        match position {
            Some(at) => self.state.account_usage[at] = next,
            None => self.state.account_usage.push(next),
        }
    }

    /// The accounts whose held tasks the daemon sends on at `now`.
    fn look(&mut self, now: Millis) -> Vec<(Provider, String)> {
        let facts = Facts { held: &self.held, state: &self.state, refused: &self.refused };
        self.schedule.due(&facts, now).0.into_iter().map(|wait| (wait.provider, wait.account.map(|account| account.to_string()).unwrap_or_default())).collect()
    }

    /// When the daemon looks next at `now`, if a time says so.
    fn next_look(&mut self, now: Millis) -> Option<Millis> {
        let facts = Facts { held: &self.held, state: &self.state, refused: &self.refused };
        self.schedule.due(&facts, now).1
    }

    /// Like `look`, and the oldest task each account sent on is no longer held, as its probe goes on.
    fn look_and_send(&mut self, now: Millis) -> Vec<(Provider, String)> {
        let sent = self.look(now);
        for (provider, account) in &sent {
            let oldest = self.held.iter().position(|held| held.provider == *provider && held.account.to_string() == *account);
            if let Some(at) = oldest {
                self.held.remove(at);
            }
        }
        sent
    }

    fn waits_on_usage_of(&self, task: &str, provider: Provider, account: &str) -> bool {
        self.held.iter().any(|held| held.task == TaskId::from(task) && held.provider == provider && held.hold == ProviderHold::Usage && held.account.to_string() == account)
    }

    /// Looks every minute from `from` to `to`, and returns when the daemon sent a task on.
    fn watch(&mut self, from: Millis, to: Millis) -> Vec<Millis> {
        (0..=(to - from) / MINUTE).map(|minute| from + minute * MINUTE).filter(|now| !self.look(*now).is_empty()).collect()
    }
}

fn sent(provider: Provider) -> Vec<(Provider, String)> {
    vec![(provider, "default".into())]
}

// spec: usage-hold/resume-on-margin/no-host-while-limit-stands
// spec: usage-hold/resume-on-margin/no-host-while-limit-stands-on-another-provider
#[test]
fn no_host_starts_while_the_limit_stands() {
    for provider in [Provider::Claude, Provider::Codex] {
        let mut world = World::new();
        world.hold("t", provider, "default", at(10, 0), None);
        for quarter in 1..=24 {
            let now = at(10, 15 * quarter);
            world.reading(provider, "default", now, 1.0);
            assert!(world.look_and_send(now).is_empty(), "{provider:?} at quarter {quarter}");
            assert!(world.waits_on_usage_of("t", provider, "default"), "{provider:?}: the task still waits on its account's limit at quarter {quarter}");
        }
        assert!(world.watch(at(10, 0), at(16, 0)).is_empty(), "no clock sends it back");
        assert!(world.waits_on_usage_of("t", provider, "default"), "{provider:?}: the task still waits after the 6 hours");
        let facts = Facts { held: &world.held, state: &world.state, refused: &world.refused };
        assert_eq!(world.schedule.due(&facts, at(16, 0)).1, None, "no time wakes the schedule");
    }
}

// spec: usage-hold/resume-on-margin/reading-with-room-resumes
// spec: usage-hold/resume-on-margin/codex-reading-with-room-resumes
#[test]
fn a_reading_with_room_after_the_refusal_sends_the_task_on_once() {
    for provider in [Provider::Claude, Provider::Codex, Provider::Antigravity] {
        let mut world = World::new();
        world.hold("t", provider, "default", at(10, 0), None);
        assert!(world.watch(at(10, 0), at(10, 39)).is_empty());
        world.reading(provider, "default", at(10, 40), 0.2);
        assert_eq!(world.look(at(10, 40)), sent(provider), "{provider:?}");
        assert!(world.watch(at(10, 40), at(12, 0)).is_empty(), "{provider:?}: once");
    }
}

// spec: usage-hold/resume-on-margin/antigravity-reading-with-room-resumes
// spec: usage-hold/resume-on-margin/antigravity-every-group-used-up-waits
#[test]
fn an_antigravity_reading_with_one_group_of_models_with_room_sends_the_task_on_once() {
    let mut world = World::new();
    world.hold("t", Provider::Antigravity, "default", at(10, 0), None);
    let pool = |group: &str, used: f64| WindowReading { kind: WindowKind::Other(format!("{}requests:{group}", alondra_core::antigravity_account::WINDOW_PREFIX)),
        used: Share::of(used), resets_at: None, exhausted: used >= 1.0, models: vec![] };
    let exhausted = UsageReading { plan: None, complete: true, windows: vec![pool("gemini", 1.0), pool("claude", 1.0)] };
    world.state.account_usage.push(alondra_core::usage::record(None, Provider::Antigravity, &AccountId::default_account(), &exhausted, at(10, 20), "2026-11-30"));
    assert!(world.watch(at(10, 0), at(10, 39)).is_empty(), "no group has room");
    assert!(world.waits_on_usage_of("t", Provider::Antigravity, "default"));
    let one_group = UsageReading { plan: None, complete: true, windows: vec![pool("gemini", 0.2), pool("claude", 1.0)] };
    let at_position = world.state.account_usage.iter().position(|usage| usage.provider == Provider::Antigravity).unwrap();
    world.state.account_usage[at_position] = alondra_core::usage::record(Some(&world.state.account_usage[at_position]), Provider::Antigravity, &AccountId::default_account(), &one_group, at(10, 40), "2026-11-30");
    assert_eq!(world.look(at(10, 40)), sent(Provider::Antigravity), "one group with room is enough");
    assert!(world.watch(at(10, 40), at(12, 0)).is_empty(), "once");
}

#[test]
fn a_full_session_is_no_room_though_the_week_has_it_and_the_sessions_reset_passed() {
    let mut world = World::new();
    world.hold("t", Provider::Claude, "default", at(10, 0), None);
    let window = |kind, used: f64, resets_at| WindowReading { kind, used: Share::of(used), resets_at, exhausted: used >= 1.0, models: vec![] };
    let reading = UsageReading { plan: None, complete: true,
        windows: vec![window(WindowKind::Session, 1.0, Some(at(10, 30))), window(WindowKind::Weekly, 0.1, None)] };
    world.state.account_usage.push(alondra_core::usage::record(None, Provider::Claude, &AccountId::default_account(), &reading, at(10, 45), "2026-11-30"));
    assert!(world.look(at(10, 45)).is_empty());
}

// spec: usage-hold/resume-on-margin/older-reading-ignored
#[test]
fn a_reading_measured_before_the_refusal_is_ignored() {
    let mut world = World::new();
    world.hold("t", Provider::Claude, "default", at(10, 0), None);
    world.reading(Provider::Claude, "default", at(9, 55), 0.2);
    assert!(world.look(at(10, 5)).is_empty());
    assert_eq!(world.held.len(), 1);
}

// spec: usage-hold/resume-on-margin/refused-again-waits-for-newer-reading
#[test]
fn a_task_refused_again_waits_for_a_reading_newer_than_that_refusal() {
    let mut world = World::new();
    world.hold("t", Provider::Codex, "default", at(10, 0), None);
    world.reading(Provider::Codex, "default", at(10, 40), 0.1);
    assert_eq!(world.look(at(10, 40)), sent(Provider::Codex));
    world.release("t");
    assert!(world.look(at(10, 40)).is_empty());
    world.hold("t", Provider::Codex, "default", at(10, 41), None);
    assert!(world.watch(at(10, 41), at(12, 43)).is_empty());
    world.reading(Provider::Codex, "default", at(12, 44), 1.0);
    assert!(world.look(at(12, 44)).is_empty());
    world.reading(Provider::Codex, "default", at(12, 45), 0.1);
    assert_eq!(world.look(at(12, 45)), sent(Provider::Codex));
}

// spec: usage-hold/resume-on-margin/known-reset-resumes-once
#[test]
fn a_reset_the_provider_gave_sends_the_task_on_once() {
    let mut world = World::new();
    world.hold("t", Provider::Claude, "default", at(10, 0), Some(at(12, 0)));
    assert_eq!(world.next_look(at(10, 0)), Some(at(12, 0)), "the daemon wakes up at the reset the provider gave");
    assert_eq!(world.watch(at(10, 0), at(13, 0)), [at(12, 0)]);
    world.release("t");
    world.look(at(12, 0));
    world.hold("t", Provider::Claude, "default", at(12, 1), None);
    assert!(world.watch(at(12, 1), at(18, 0)).is_empty());
    world.reading(Provider::Claude, "default", at(12, 0), 0.2);
    assert!(world.look(at(18, 0)).is_empty(), "measured before the refusal at 12:01");
    world.reading(Provider::Claude, "default", at(18, 1), 0.2);
    assert_eq!(world.look(at(18, 1)), sent(Provider::Claude));
}

/// The Gemini Enterprise account `default` of Antigravity's, which has no usage reading.
fn enterprise_account(world: &mut World) {
    antigravity_account(world, alondra_core::antigravity_account::Access::Enterprise);
}

/// The account `default` of Antigravity's, signed in with `access`.
fn antigravity_account(world: &mut World, access: alondra_core::antigravity_account::Access) {
    let settings = alondra_core::antigravity_account::Settings::of(access);
    let mut account = named(Provider::Antigravity, "default", AccountState::SignedIn, AccountBilling::default());
    account.antigravity = Some(alondra_core::accounts::AntigravityStatus::of(&settings, access.takes_key()));
    world.state.accounts.push(account);
}

// spec: antigravity-usage/quota/used-up-quota-holds-the-task-and-the-account
#[test]
fn an_antigravity_quota_used_up_until_its_reset_sends_the_task_on_at_the_reset() {
    let mut world = World::new();
    enterprise_account(&mut world);
    world.hold("t", Provider::Antigravity, "default", at(10, 0), Some(at(10, 51)));
    assert_eq!(world.next_look(at(10, 0)), Some(at(10, 51)), "the daemon wakes up at the quota's reset");
    assert!(world.watch(at(10, 0), at(10, 50)).is_empty());
    assert_eq!(world.look_and_send(at(10, 51)), sent(Provider::Antigravity));
    // The reading the store records for the turn: the account's session ran out until the reset.
    let reading = UsageReading { plan: None, complete: false, windows: vec![WindowReading { kind: WindowKind::Session, used: Share::NONE, resets_at: Some(at(10, 51)), exhausted: true, models: vec![] }] };
    let usage = alondra_core::usage::record(None, Provider::Antigravity, &AccountId::parse("default").unwrap(), &reading, at(10, 0), "2026-11-30");
    assert!(usage.plan_exhausted(at(10, 0)), "the account starts no new node until the reset");
    assert!(!usage.plan_exhausted(at(10, 51)), "and takes nodes again from then");
}

// spec: antigravity-usage/quota/turn-without-usage-and-no-quota-error-tries-again
#[test]
fn an_antigravity_enterprise_hold_without_a_reset_tries_again_30_minutes_later() {
    let mut world = World::new();
    enterprise_account(&mut world);
    world.hold("t", Provider::Antigravity, "default", at(10, 0), None);
    assert_eq!(world.next_look(at(10, 0)), Some(at(10, 30)));
    assert!(world.watch(at(10, 0), at(10, 29)).is_empty());
    assert_eq!(world.look_and_send(at(10, 30)), sent(Provider::Antigravity));
    world.hold("t", Provider::Antigravity, "default", at(10, 31), None);
    assert_eq!(world.next_look(at(10, 31)), Some(at(11, 1)), "each refusal waits 30 minutes again");
    let mut google = World::new();
    google.hold("t", Provider::Antigravity, "default", at(10, 0), None);
    assert!(google.watch(at(10, 0), at(12, 0)).is_empty(), "an account with a usage reading waits for its next reading");
}

// spec: antigravity-usage/quota/billed-per-use-tries-again
#[test]
fn an_antigravity_account_billed_per_use_tries_again_30_minutes_after_a_limit_without_a_reset() {
    use alondra_core::antigravity_account::Access;
    for access in [Access::ApiKey, Access::CloudProject] {
        let mut world = World::new();
        antigravity_account(&mut world, access);
        world.hold("t", Provider::Antigravity, "default", at(10, 0), None);
        assert_eq!(world.next_look(at(10, 0)), Some(at(10, 30)), "{access:?}");
        assert!(world.watch(at(10, 0), at(10, 29)).is_empty(), "{access:?}");
        assert_eq!(world.look_and_send(at(10, 30)), sent(Provider::Antigravity), "{access:?}");
    }
}

// spec: usage-hold/resume-on-margin/other-provider-room-keeps-hold
#[test]
fn room_on_another_account_leaves_the_held_task_waiting() {
    let mut world = World::new();
    world.hold("t", Provider::Claude, "default", at(10, 0), None);
    world.reading(Provider::Claude, "work", at(10, 30), 0.1);
    world.reading(Provider::Codex, "default", at(10, 30), 0.1);
    assert!(world.look(at(10, 30)).is_empty());
}

// spec: usage-hold/resume-on-margin/oldest-goes-first
// spec: usage-hold/resume-on-margin/oldest-refused-keeps-the-rest
#[test]
fn one_account_sends_one_task_and_a_new_refusal_keeps_the_rest() {
    let mut world = World::new();
    for (minute, task) in ["t1", "t2", "t3"].into_iter().enumerate() {
        world.hold(task, Provider::Claude, "default", at(10, i64::try_from(minute).unwrap()), None);
    }
    world.reading(Provider::Claude, "default", at(10, 30), 0.2);
    assert_eq!(world.look(at(10, 30)), sent(Provider::Claude), "one probe for the account");
    world.release("t1");
    assert!(world.watch(at(10, 30), at(10, 40)).is_empty(), "the rest wait for Claude's answer");
    world.hold("t1", Provider::Claude, "default", at(10, 41), None);
    assert!(world.watch(at(10, 41), at(14, 0)).is_empty(), "no host for t2 or t3");
}

// spec: usage-hold/resume-on-margin/same-reading-twice
#[test]
fn the_same_room_reported_twice_sends_the_task_on_once() {
    let mut world = World::new();
    world.hold("t", Provider::Claude, "default", at(10, 0), None);
    world.reading(Provider::Claude, "default", at(10, 40), 0.2);
    assert_eq!(world.look(at(10, 40)), sent(Provider::Claude));
    world.reading(Provider::Claude, "default", at(10, 40), 0.2);
    assert!(world.look(at(10, 40)).is_empty());
}

/// A runtime on a stored domain whose task is held on the default Claude account for its usage limit,
/// with no reset time, and the fixture of its database.
fn held_task_of_an_earlier_daemon() -> (alondra_store_sqlite::testing::Fixture, crate::domain_runtime::DomainRuntime) {
    use crate::wiring::owner_fixtures::*;
    use alondra_provider_contract::{ApiFailure, Capability, Observation, ProviderBinding, TurnDisposition, TurnOutcome};
    use alondra_foundation::TurnId;
    let native = ProviderBinding::new("composite-binding".into(), "claude-agent-sdk".into(), "fixture-instance".into(), "fixture-config".into(), 1, 1,
        std::collections::BTreeSet::from([Capability::OfferInput]), "default".into(), 1).unwrap();
    let (fixture, store, execution) = running_with(&native);
    let runtime = runtime(&fixture, store);
    let input = runtime.read().state().lifecycle_of(&task()).unwrap().pending_inputs()[0].clone();
    let turn = TurnId::new("limit-turn").unwrap();
    let observe = |cursor: u64, facts: Vec<Observation>| {
        let state = runtime.read().state().clone();
        runtime.own(scope_of(&state), |owner| owner.stage_observation(&native, 1, &batch(&execution, cursor), &Normalizer::Facts(facts), no_home(), false)).unwrap();
    };
    observe(1, vec![Observation::Available, Observation::TurnStarted { input, turn: turn.clone() }]);
    let refusal = ApiFailure { error: "rate_limit".into(), status: Some(429), resets_at: None, ..Default::default() };
    observe(2, vec![Observation::TurnEnded { turn, outcome: TurnOutcome::ApiFailed(refusal), disposition: TurnDisposition::Reusable }]);
    assert!(runtime.read().state().claude_held().iter().any(|held| held.hold == ProviderHold::Usage), "the limit holds the task");
    (fixture, runtime)
}

fn record_reading(runtime: &crate::domain_runtime::DomainRuntime, id: &str, measured: Millis, used: f64) {
    let window = WindowReading { kind: WindowKind::Session, used: Share::of(used), resets_at: None, exhausted: used >= 1.0, models: vec![] };
    let state = runtime.read().state().clone();
    runtime.execute_as_system(crate::wiring::owner_fixtures::envelope(&state, id, alondra_domain_model::Command::RecordAccountUsage { provider: Provider::Claude,
        account: AccountId::default_account(), reading: UsageReading { plan: None, complete: false, windows: vec![window] }, at: measured, day: "2026-11-30".into() })).unwrap();
}

// spec: usage-hold/resume-on-margin/restart-keeps-waiting-for-a-reading
#[test]
fn after_a_restart_the_stored_hold_goes_on_with_the_first_reading_with_room() {
    let (fixture, earlier) = held_task_of_an_earlier_daemon();
    let runtime = crate::wiring::owner_fixtures::runtime_reopened(&fixture, earlier);
    let mut schedule = Schedule::default();
    let mut look = |at: Millis| {
        let read = runtime.read();
        let held = read.state().claude_held();
        let refused = refusals(&runtime, read.state(), &held);
        let due = schedule.due(&Facts { held: &held, state: read.state(), refused: &refused }, at).0;
        (due, refused.values().copied().max())
    };
    let refused = look(0).1.expect("the refusal's time is read back from the stored commit");
    let now = alondra_core::now_millis();
    assert!((now - 10 * MINUTE..=now).contains(&refused), "the time read back is the one the refusal was committed at: {refused} against {now}");
    assert!(look(refused + 59 * MINUTE).0.is_empty(), "nothing starts between the refusal and the first reading after the restart");
    record_reading(&runtime, "before", refused - 5 * MINUTE, 0.2);
    assert!(look(refused + 59 * MINUTE).0.is_empty(), "a reading measured before the stored refusal is no room");
    record_reading(&runtime, "after", refused + 60 * MINUTE, 0.2);
    assert_eq!(look(refused + 60 * MINUTE).0, [HoldWait { provider: Provider::Claude, hold: ProviderHold::Usage, account: Some(AccountId::default_account()), pool: None }]);
    assert!(look(refused + 61 * MINUTE).0.is_empty(), "once");
}

#[test]
fn a_probe_that_sent_nothing_waits_for_what_comes_after_it() {
    let mut world = World::new();
    world.hold("t", Provider::Codex, "default", at(10, 0), None);
    world.reading(Provider::Codex, "default", at(10, 10), 0.2);
    assert_eq!(world.look(at(10, 10)), sent(Provider::Codex));
    world.schedule.unanswered(&HoldWait { provider: Provider::Codex, hold: ProviderHold::Usage, account: Some(AccountId::default_account()), pool: None }, at(10, 12));
    world.reading(Provider::Codex, "default", at(10, 11), 0.2);
    assert!(world.look(at(10, 13)).is_empty(), "the probe's own reading never asks again");
    world.reading(Provider::Codex, "default", at(10, 14), 0.2);
    assert_eq!(world.look(at(10, 14)), sent(Provider::Codex));
}

#[test]
fn an_outage_is_probed_once_per_interval_and_a_sign_in_never() {
    let mut world = World::new();
    let hold = |task: &str, hold| ProviderHeld { provider: Provider::Claude, task: task.into(), hold, card: task.into(), account: AccountId::default_account(), resets_at: None, pool: None };
    world.held = vec![hold("t", ProviderHold::Outage), hold("u", ProviderHold::SignedOut)];
    let start = at(10, 0);
    assert!(world.look(start).is_empty());
    assert!(world.look(start + OUTAGE_PROBE - 1).is_empty());
    assert_eq!(world.look(start + OUTAGE_PROBE).len(), 1);
    assert!(world.look(start + OUTAGE_PROBE + 1).is_empty());
}

/// What Alondra tells the phone, in Spanish and in English, once it pauses new work over `accounts`,
/// each account named in `refused` refused for its usage limit with no reset time.
fn pause_notices(accounts: Vec<AccountStatus>, refused: &[(Provider, &str)]) -> [String; 2] {
    let wait = standing_pause(accounts, refused);
    [true, false].map(|spanish| crate::usage_pause::out_text(&wait, at(10, 0), spanish))
}

/// The pause that holds new work over `accounts`, each account named in `refused` refused for its usage limit with no reset time.
fn standing_pause(accounts: Vec<AccountStatus>, refused: &[(Provider, &str)]) -> crate::usage_pause::Exhausted {
    use alondra_domain_model::{Command as DomainCommand, CommandEnvelope, PROTOCOL_VERSION};
    use crate::live::LiveOf as _;
    let home = crate::test_support::Directory::new();
    std::fs::create_dir_all(&home).unwrap();
    let domain = crate::wiring::open(&home).unwrap();
    let run = |id: &str, command: DomainCommand| {
        let read = domain.read();
        let envelope = CommandEnvelope { protocol_version: PROTOCOL_VERSION, data_epoch: read.state().data_epoch.clone(), command_id: id.into(),
            expected_revision: read.state().revision, command };
        drop(read);
        domain.execute_as_system(envelope).unwrap();
    };
    run("accounts", DomainCommand::RecordAccounts { accounts, reserve: alondra_core::usage::default_reserve() });
    for (position, (provider, id)) in refused.iter().enumerate() {
        let kind = if *provider == Provider::Claude { WindowKind::Session } else { WindowKind::Other("codex:account:limit".into()) };
        let window = WindowReading { kind, used: Share::FULL, resets_at: None, exhausted: true, models: vec![] };
        run(&format!("refused-{position}"), DomainCommand::RecordAccountUsage { provider: *provider, account: AccountId::parse(id).unwrap(),
            reading: UsageReading { plan: None, complete: false, windows: vec![window] }, at: at(10, 0), day: "2026-11-30".into() });
    }
    crate::usage_probe::follow(&domain, at(10, 0));
    domain.live().usage_pause.current().expect("new work is paused")
}

fn status(provider: Provider, state: AccountState, billing: AccountBilling) -> AccountStatus {
    named(provider, "default", state, billing)
}

fn named(provider: Provider, id: &str, state: AccountState, billing: AccountBilling) -> AccountStatus {
    AccountStatus { antigravity: None, provider, id: AccountId::parse(id).unwrap(), name: id.into(), state, native_identity: None,
        email: None, plan: None, billing, sign_ins: 0, profile: None }
}

// spec: usage-hold/no-account-has-room/notice-no-usage-left
#[test]
fn the_notice_of_a_signed_in_account_out_of_usage_says_what_lets_work_go_on() {
    assert_eq!(pause_notices(vec![status(Provider::Codex, AccountState::SignedIn, AccountBilling::default())], &[(Provider::Codex, "default")]),
        ["Sin margen de uso: sigue cuando una cuenta tenga margen", "No usage left: goes on when an account has room"]);
}

// spec: usage-hold/no-account-has-room/header-no-usage-left
// spec: usage-hold/no-account-has-room/queued-task-no-usage-left
// spec: usage-hold/no-account-has-room/used-up-beside-signed-out-and-off
#[test]
fn every_signed_in_claude_account_refused_for_its_limit_holds_new_work_for_the_lack_of_usage() {
    let signed_in = |id: &str| named(Provider::Claude, id, AccountState::SignedIn, AccountBilling::default());
    for (accounts, refused) in [(vec![signed_in("default")], vec![(Provider::Claude, "default")]),
        (vec![signed_in("default"), signed_in("work")], vec![(Provider::Claude, "default"), (Provider::Claude, "work")]),
        (vec![signed_in("default"), named(Provider::Claude, "work", AccountState::SignedOut, AccountBilling::default()),
            named(Provider::Claude, "spare", AccountState::Disabled, AccountBilling::default())], vec![(Provider::Claude, "default")])] {
        assert_eq!(pause_notices(accounts.clone(), &refused),
            ["Sin margen de uso: sigue cuando una cuenta tenga margen", "No usage left: goes on when an account has room"]);
        assert_eq!(crate::usage_pause::Exhausted::header_reading(Some(standing_pause(accounts, &refused))), (None, true, true),
            "the header and a queued task wait for an account to have room, not for one to sign in");
    }
}

// spec: usage-hold/no-account-has-room/no-signed-in-account-keeps-check-accounts
#[test]
fn with_no_signed_in_subscription_account_the_notice_says_to_check_accounts() {
    let accounts = vec![status(Provider::Claude, AccountState::SignedOut, AccountBilling::default()),
        status(Provider::Codex, AccountState::SignedOut, AccountBilling::PayPerUse)];
    assert_eq!(pause_notices(accounts.clone(), &[]),
        ["No hay ninguna cuenta de proveedor disponible: revisa Cuentas", "No provider account is available: check Accounts"]);
    assert_eq!(crate::usage_pause::Exhausted::header_reading(Some(standing_pause(accounts, &[]))), (None, true, false),
        "the header waits for an account too, and says nothing of usage");
}

const HOUR: Millis = 60 * MINUTE;
const DAY: Millis = 24 * HOUR;

fn claude(account: &str) -> AccountKey {
    AccountKey::new(Provider::Claude, AccountId::parse(account).unwrap())
}

/// A Mac with the Claude accounts `accounts`, each signed in and with the share of its week used.
fn accounts(accounts: &[(&str, f64)]) -> World {
    let mut world = World::new();
    for (account, used) in accounts {
        world.state.accounts.push(named(Provider::Claude, account, AccountState::SignedIn, AccountBilling::default()));
        world.reading(Provider::Claude, account, at(10, 0), *used);
    }
    world
}

/// The task on "personal", refused at 10:00, whose last request was at `last` and whose limit
/// resets at `resets`.
fn waiting(last: Option<Millis>, resets: Option<Millis>) -> WaitingTask {
    WaitingTask { account: claude("personal"), resets_at: resets, cache_expires_at: last.map(|last| last + HOUR), pinned_account: false, pinned_model: None, model: None, moving_on: true }
}

fn goes_on(world: &World, task: &WaitingTask, shares: bool) -> Option<String> {
    account_to_go_on(&world.state, alondra_core::accounts::Policy::Margin, task, &|_| shares, at(10, 0), "2026-12-03").map(|account| account.to_string())
}

// spec: usage-hold/move-to-another-account/moves-when-the-cache-expires-before-the-reset
#[test]
fn a_cache_that_expires_before_a_reset_days_away_goes_on_on_the_account_with_room() {
    let world = accounts(&[("personal", 1.0), ("work", 0.1)]);
    assert_eq!(goes_on(&world, &waiting(Some(at(9, 58)), Some(at(10, 0) + 3 * DAY)), true).as_deref(), Some("work"));
}

// spec: usage-hold/move-to-another-account/waits-when-the-cache-outlives-the-wait
#[test]
fn a_cache_still_alive_at_the_reset_keeps_the_task_on_its_account() {
    let world = accounts(&[("personal", 1.0), ("work", 0.1)]);
    let task = waiting(Some(at(9, 59)), Some(at(10, 30)));
    assert!(waiting_keeps_the_cache(&task));
    assert_eq!(goes_on(&world, &task, true), None);
}

// spec: usage-hold/move-to-another-account/expired-cache-moves-even-before-a-near-reset
// spec: usage-hold/move-to-another-account/unknown-reset-moves
// spec: usage-hold/move-to-another-account/unknown-last-request-moves
#[test]
fn an_expired_cache_an_unknown_reset_or_an_unknown_last_request_lets_the_task_go_on() {
    let world = accounts(&[("personal", 1.0), ("work", 0.1)]);
    assert_eq!(goes_on(&world, &waiting(Some(at(8, 0)), Some(at(10, 30))), true).as_deref(), Some("work"));
    assert_eq!(goes_on(&world, &waiting(Some(at(9, 59)), None), true).as_deref(), Some("work"));
    assert_eq!(goes_on(&world, &waiting(None, Some(at(10, 30))), true).as_deref(), Some("work"));
}

// spec: usage-hold/move-to-another-account/room-later-moves-on-the-reading
#[test]
fn with_no_other_account_with_room_the_task_waits_until_a_reading_shows_one() {
    let mut world = accounts(&[("personal", 1.0), ("work", 1.0)]);
    let task = waiting(Some(at(9, 58)), Some(at(10, 0) + 3 * DAY));
    assert_eq!(goes_on(&world, &task, true), None);
    world.reading(Provider::Claude, "work", at(13, 0), 0.15);
    assert_eq!(account_to_go_on(&world.state, alondra_core::accounts::Policy::Margin, &task, &|_| true, at(13, 0), "2026-12-03").map(|account| account.to_string()).as_deref(), Some("work"));
}

// spec: usage-hold/move-to-another-account/distribution-chooses-the-account
#[test]
fn the_distribution_between_accounts_chooses_among_those_with_room() {
    let world = accounts(&[("personal", 1.0), ("work", 0.7), ("spare", 0.2)]);
    assert_eq!(goes_on(&world, &waiting(Some(at(9, 58)), Some(at(10, 0) + 3 * DAY)), true).as_deref(), Some("spare"));
}

// spec: usage-hold/move-to-another-account/pinned-account-waits
#[test]
fn a_task_pinned_to_its_account_waits_on_it() {
    let world = accounts(&[("personal", 1.0), ("work", 0.1)]);
    let task = WaitingTask { pinned_account: true, ..waiting(Some(at(9, 58)), Some(at(10, 0) + 3 * DAY)) };
    assert_eq!(goes_on(&world, &task, true), None);
}

// spec: usage-hold/move-to-another-account/pinned-model-not-offered-waits
#[test]
fn a_pinned_model_the_other_account_does_not_offer_keeps_the_task_waiting() {
    let mut world = accounts(&[("personal", 1.0), ("work", 0.1)]);
    let catalog = |model: &str| serde_json::from_value::<alondra_core::model_selection::AccountModelCatalog>(serde_json::json!({
        "account": {"provider": "claude", "account": "work"}, "revision": "r", "measured_at": 0,
        "models": [{"model": model, "display_name": model}],
    })).unwrap();
    let pinned = WaitingTask { pinned_model: Some(alondra_core::model_selection::ModelKey { provider: Provider::Claude, model: "opus".into() }),
        ..waiting(Some(at(9, 58)), Some(at(10, 0) + 3 * DAY)) };
    world.state.model_catalogs = vec![catalog("sonnet")];
    assert_eq!(goes_on(&world, &pinned, true), None);
    world.state.model_catalogs = vec![catalog("opus")];
    assert_eq!(goes_on(&world, &pinned, true).as_deref(), Some("work"));
}

// spec: usage-hold/move-to-another-account/moving-off-waits
// spec: usage-hold/move-to-another-account/moving-off-resumed-waits
#[test]
fn with_moving_a_node_off_the_task_waits_on_its_account() {
    let task = waiting(Some(at(9, 58)), Some(at(10, 0) + 3 * DAY));
    let off = WaitingTask { moving_on: false, ..task.clone() };
    let world = accounts(&[("personal", 1.0), ("work", 0.1)]);
    assert_eq!(goes_on(&world, &off, true), None);
    assert_eq!(goes_on(&world, &task, true).as_deref(), Some("work"));
}

// spec: usage-hold/move-to-another-account/separate-conversations-wait
#[test]
fn accounts_that_do_not_read_the_same_conversations_leave_the_task_waiting() {
    let world = accounts(&[("personal", 1.0), ("work", 0.1)]);
    assert_eq!(goes_on(&world, &waiting(Some(at(9, 58)), Some(at(10, 0) + 3 * DAY)), false), None);
}

/// `agy /usage` read at `measured`: how full the pools of "gemini-4" and "gemini-3.8" are.
fn pools(world: &mut World, measured: Millis, used: [f64; 2]) {
    let windows = ["gemini-4", "gemini-3.8"].into_iter().zip(used).map(|(model, used)| WindowReading { kind: pool_kind(model), used: Share::of(used),
        resets_at: None, exhausted: used >= 1.0, models: vec![format!("{model}-high")] }).collect();
    let account = AccountId::default_account();
    let next = alondra_core::usage::record(world.state.account_usage.first(), Provider::Antigravity, &account, &UsageReading { plan: None, complete: true, windows }, measured, "2026-12-25");
    world.state.account_usage = vec![next];
}

fn pool_kind(model: &str) -> WindowKind {
    WindowKind::Other(format!("{}requests:{model}", alondra_core::antigravity_account::WINDOW_PREFIX))
}

// spec: antigravity-usage/usage/used-up-quota-without-a-reset-waits-for-a-reading
#[test]
fn a_task_of_one_group_waits_for_a_reading_with_room_in_that_group() {
    let mut world = World::new();
    world.hold("t", Provider::Antigravity, "default", at(10, 0), None);
    world.held[0].pool = Some(pool_kind("gemini-4"));
    assert!(world.look(at(10, 40)).is_empty(), "no reading, no try");
    pools(&mut world, at(10, 50), [1.0, 0.2]);
    assert!(world.look(at(10, 51)).is_empty(), "room in the other group says nothing of this one");
    pools(&mut world, at(11, 0), [0.1, 0.2]);
    assert_eq!(world.look(at(11, 0)), sent(Provider::Antigravity));
}

// spec: antigravity-usage/usage/model-no-pool-names
#[test]
fn a_task_whose_model_no_group_names_waits_for_room_in_any() {
    let mut world = World::new();
    world.hold("t", Provider::Antigravity, "default", at(10, 0), None);
    pools(&mut world, at(9, 50), [0.1, 0.2]);
    assert!(world.look(at(10, 5)).is_empty(), "a reading measured before the refusal");
    pools(&mut world, at(10, 10), [1.0, 0.2]);
    assert_eq!(world.look(at(10, 10)), sent(Provider::Antigravity));
}
