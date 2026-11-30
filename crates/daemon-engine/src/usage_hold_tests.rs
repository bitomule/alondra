//! The engine suite of the component `usage-hold`: which readings, resets and restarts send a task
//! its usage limit holds on.
use super::*;
use alondra_core::usage::{UsageReading, WindowKind, WindowReading};
use alondra_domain_model::TaskId;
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
            account: AccountId::parse(account).unwrap(), resets_at: resets_at.map(|at| u64::try_from(at / 1000).unwrap()) });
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
        let reading = UsageReading { plan: None, complete: false, windows: vec![WindowReading { kind, used: Share::of(used), resets_at: None, exhausted: used >= 1.0 }] };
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
        self.schedule.due(&facts, now).0.into_iter().map(|(provider, _, account)| (provider, account.map(|account| account.to_string()).unwrap_or_default())).collect()
    }

    /// Looks every minute from `from` to `to`, and returns when the daemon sent a task on.
    fn watch(&mut self, from: Millis, to: Millis) -> Vec<Millis> {
        (0..=(to - from) / MINUTE).map(|minute| from + minute * MINUTE).filter(|now| !self.look(*now).is_empty()).collect()
    }
}

fn sent(provider: Provider) -> Vec<(Provider, String)> {
    vec![(provider, "default".into())]
}

// spec: usage-hold.resume-on-margin/no-host-while-limit-stands
// spec: usage-hold.resume-on-margin/no-host-while-limit-stands-on-another-provider
#[test]
fn no_host_starts_while_the_limit_stands() {
    for provider in [Provider::Claude, Provider::Codex] {
        let mut world = World::new();
        world.hold("t", provider, "default", at(10, 0), None);
        for quarter in 1..=24 {
            let now = at(10, 15 * quarter);
            world.reading(provider, "default", now, 1.0);
            assert!(world.look(now).is_empty(), "{provider:?} at quarter {quarter}");
        }
        assert!(world.watch(at(10, 0), at(16, 0)).is_empty(), "no clock sends it back");
        let facts = Facts { held: &world.held, state: &world.state, refused: &world.refused };
        assert_eq!(world.schedule.due(&facts, at(16, 0)).1, None, "no time wakes the schedule");
    }
}

// spec: usage-hold.resume-on-margin/reading-with-room-resumes
// spec: usage-hold.resume-on-margin/codex-reading-with-room-resumes
// spec: usage-hold.resume-on-margin/antigravity-reading-with-room-resumes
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

#[test]
fn a_full_session_is_no_room_though_the_week_has_it_and_the_sessions_reset_passed() {
    let mut world = World::new();
    world.hold("t", Provider::Claude, "default", at(10, 0), None);
    let window = |kind, used: f64, resets_at| WindowReading { kind, used: Share::of(used), resets_at, exhausted: used >= 1.0 };
    let reading = UsageReading { plan: None, complete: true,
        windows: vec![window(WindowKind::Session, 1.0, Some(at(10, 30))), window(WindowKind::Weekly, 0.1, None)] };
    world.state.account_usage.push(alondra_core::usage::record(None, Provider::Claude, &AccountId::default_account(), &reading, at(10, 45), "2026-11-30"));
    assert!(world.look(at(10, 45)).is_empty());
}

// spec: usage-hold.resume-on-margin/older-reading-ignored
#[test]
fn a_reading_measured_before_the_refusal_is_ignored() {
    let mut world = World::new();
    world.hold("t", Provider::Claude, "default", at(10, 0), None);
    world.reading(Provider::Claude, "default", at(9, 55), 0.2);
    assert!(world.look(at(10, 5)).is_empty());
    assert_eq!(world.held.len(), 1);
}

// spec: usage-hold.resume-on-margin/refused-again-waits-for-newer-reading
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

// spec: usage-hold.resume-on-margin/known-reset-resumes-once
#[test]
fn a_reset_the_provider_gave_sends_the_task_on_once() {
    let mut world = World::new();
    world.hold("t", Provider::Claude, "default", at(10, 0), Some(at(12, 0)));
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

// spec: usage-hold.resume-on-margin/other-account-room-keeps-hold
// spec: usage-hold.resume-on-margin/other-provider-room-keeps-hold
#[test]
fn room_on_another_account_leaves_the_held_task_waiting() {
    let mut world = World::new();
    world.hold("t", Provider::Claude, "default", at(10, 0), None);
    world.reading(Provider::Claude, "work", at(10, 30), 0.1);
    world.reading(Provider::Codex, "default", at(10, 30), 0.1);
    assert!(world.look(at(10, 30)).is_empty());
}

// spec: usage-hold.resume-on-margin/oldest-goes-first
// spec: usage-hold.resume-on-margin/oldest-refused-keeps-the-rest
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

// spec: usage-hold.resume-on-margin/same-reading-twice
#[test]
fn the_same_room_reported_twice_sends_the_task_on_once() {
    let mut world = World::new();
    world.hold("t", Provider::Claude, "default", at(10, 0), None);
    world.reading(Provider::Claude, "default", at(10, 40), 0.2);
    assert_eq!(world.look(at(10, 40)), sent(Provider::Claude));
    world.reading(Provider::Claude, "default", at(10, 40), 0.2);
    assert!(world.look(at(10, 40)).is_empty());
}

// spec: usage-hold.resume-on-margin/restart-keeps-waiting-for-a-reading
#[test]
fn after_a_restart_the_stored_hold_goes_on_with_the_first_reading_with_room() {
    let mut world = World::new();
    world.hold("t", Provider::Claude, "default", at(10, 0), None);
    world.schedule = Schedule::default();
    assert!(world.watch(at(10, 0), at(10, 59)).is_empty());
    world.reading(Provider::Claude, "default", at(11, 0), 0.2);
    assert_eq!(world.look(at(11, 0)), sent(Provider::Claude));
}

#[test]
fn a_probe_that_sent_nothing_waits_for_what_comes_after_it() {
    let mut world = World::new();
    world.hold("t", Provider::Codex, "default", at(10, 0), None);
    world.reading(Provider::Codex, "default", at(10, 10), 0.2);
    assert_eq!(world.look(at(10, 10)), sent(Provider::Codex));
    world.schedule.unanswered(&(Provider::Codex, ProviderHold::Usage, Some(AccountId::default_account())), at(10, 12));
    world.reading(Provider::Codex, "default", at(10, 11), 0.2);
    assert!(world.look(at(10, 13)).is_empty(), "the probe's own reading never asks again");
    world.reading(Provider::Codex, "default", at(10, 14), 0.2);
    assert_eq!(world.look(at(10, 14)), sent(Provider::Codex));
}

#[test]
fn an_outage_is_probed_once_per_interval_and_a_sign_in_never() {
    let mut world = World::new();
    let hold = |task: &str, hold| ProviderHeld { provider: Provider::Claude, task: task.into(), hold, card: task.into(), account: AccountId::default_account(), resets_at: None };
    world.held = vec![hold("t", ProviderHold::Outage), hold("u", ProviderHold::SignedOut)];
    let start = at(10, 0);
    assert!(world.look(start).is_empty());
    assert!(world.look(start + OUTAGE_PROBE - 1).is_empty());
    assert_eq!(world.look(start + OUTAGE_PROBE).len(), 1);
    assert!(world.look(start + OUTAGE_PROBE + 1).is_empty());
}

/// What Alondra tells the phone, in Spanish and in English, once it pauses new work over `accounts`,
/// each of those named in `refused` refused for its usage limit with no reset time.
fn pause_notices(accounts: Vec<AccountStatus>, refused: &[Provider]) -> [String; 2] {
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
    for (position, provider) in refused.iter().enumerate() {
        let window = WindowReading { kind: WindowKind::Other("codex:account:limit".into()), used: Share::FULL, resets_at: None, exhausted: true };
        run(&format!("refused-{position}"), DomainCommand::RecordAccountUsage { provider: *provider, account: AccountId::default_account(),
            reading: UsageReading { plan: None, complete: false, windows: vec![window] }, at: at(10, 0), day: "2026-11-30".into() });
    }
    crate::usage_probe::follow(&domain, at(10, 0));
    let wait = domain.live().usage_pause.current().expect("new work is paused");
    [true, false].map(|spanish| crate::usage_pause::out_text(&wait, at(10, 0), spanish))
}

fn status(provider: Provider, state: AccountState, billing: AccountBilling) -> AccountStatus {
    AccountStatus { antigravity: None, provider, id: AccountId::default_account(), name: "Personal".into(), state, native_identity: None,
        email: None, plan: None, billing, sign_ins: 0, profile: None }
}

// spec: usage-hold.no-account-has-room/notice-no-usage-left
#[test]
fn the_notice_of_a_signed_in_account_out_of_usage_says_what_lets_work_go_on() {
    assert_eq!(pause_notices(vec![status(Provider::Codex, AccountState::SignedIn, AccountBilling::default())], &[Provider::Codex]),
        ["Sin margen de uso: sigue cuando una cuenta tenga margen", "No usage left: goes on when an account has room"]);
}

// spec: usage-hold.no-account-has-room/no-signed-in-account-keeps-check-accounts
#[test]
fn with_no_signed_in_subscription_account_the_notice_says_to_check_accounts() {
    let accounts = vec![status(Provider::Claude, AccountState::SignedOut, AccountBilling::default()),
        status(Provider::Codex, AccountState::SignedOut, AccountBilling::PayPerUse)];
    assert_eq!(pause_notices(accounts, &[]),
        ["No hay ninguna cuenta de proveedor disponible: revisa Cuentas", "No provider account is available: check Accounts"]);
}

const BOUNDARY: &str = include_str!("../../../specs/usage-hold/boundary.toml");

// spec: usage-hold.boundary/depends-on-no-component
#[test]
fn the_usage_hold_depends_on_no_other_component() {
    let listed: Vec<&str> = BOUNDARY.lines().filter_map(|line| line.strip_prefix("depends_on")).map(|rest| rest.trim_start().trim_start_matches('=').trim()).collect();
    assert_eq!(listed, ["[]"]);
}
