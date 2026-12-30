use super::*;
use crate::text::Lang;
use proptest::prelude::*;

#[test]
fn margin_ranks_every_provider_by_relative_native_quota_independent_of_order() {
    let billing = AccountBilling::Subscription { plan: Some("max 20x".into()), weight: Some(10) };
    let claude = status("default", AccountState::SignedIn, billing);
    let codex = AccountStatus { provider: Provider::Codex, billing: AccountBilling::Subscription { plan: Some("pro".into()), weight: Some(1) }, ..claude.clone() };
    let accounts = vec![claude, codex];
    let keys = [AccountKey::native(Provider::Claude), AccountKey::native(Provider::Codex)];
    let native = crate::codex_account::parse_rate_limits(&serde_json::json!({"rateLimits": {
        "primary": {"usedPercent":10,"windowDurationMins":300,"resetsAt":SESSION_RESET/1000},
        "secondary": {"usedPercent":20,"windowDurationMins":10080,"resetsAt":WEEK_RESET/1000}}}), None).unwrap();
    let usage = vec![record(None, Provider::Claude, &id("default"), &reading(0.4, 0.5), NOW, TODAY),
        record(None, Provider::Codex, &id("default"), &native, NOW, TODAY)];
    for order in [keys.to_vec(), keys.iter().rev().cloned().collect()] {
        assert_eq!(ranked_for_launch(Policy::Margin, &order, &accounts, &usage, default_reserve(), NOW, TODAY), [keys[1].clone(), keys[0].clone()]);
        assert_eq!(ranked_for_launch(Policy::Chain, &order, &accounts, &usage, default_reserve(), NOW, TODAY), order);
    }
    let busy = crate::codex_account::parse_rate_limits(&serde_json::json!({"rateLimits": {
        "primary": {"usedPercent":90,"windowDurationMins":300,"resetsAt":SESSION_RESET/1000}}}), None).unwrap();
    let usage = vec![usage[0].clone(), record(None, Provider::Codex, &id("default"), &busy, NOW, TODAY)];
    assert_eq!(ranked_for_launch(Policy::Margin, &keys, &accounts, &usage, default_reserve(), NOW, TODAY)[0], keys[0]);
}

#[test]
fn an_unmeasured_or_limit_only_account_never_claims_a_native_percentage() {
    let marker = UsageReading { plan: None, complete: false, windows: vec![WindowReading {
        kind: WindowKind::Other(NATIVE_LIMIT_MARKER.into()), used: Share::NONE, resets_at: None, exhausted: true, models: vec![]
    }] };
    let usage = record(None, Provider::Codex, &id("default"), &marker, NOW, TODAY);
    assert_eq!(launch_margin(Some(&usage), NOW), None);
    assert_eq!(quota_evidence(None, NOW), "quota unknown");
    let evidence = quota_evidence(Some(&usage), NOW);
    assert!(evidence.contains("provider reported a usage limit without a percentage"));
    assert!(!evidence.contains('%') && !evidence.contains("account/rateLimits/read"));
}

const NOW: Millis = 1_790_192_202_000;
const TODAY: &str = "2026-09-23";
const SESSION_RESET: Millis = 1_790_202_000_000;
const WEEK_RESET: Millis = 1_790_553_600_000;

fn id(text: &str) -> AccountId {
    AccountId::parse(text).unwrap()
}

fn status(text: &str, state: AccountState, billing: AccountBilling) -> AccountStatus {
    AccountStatus { antigravity: None, provider: Provider::Claude, id: id(text), name: text.into(), state, native_identity: None, email: None, plan: None, billing, sign_ins: 0, profile: None }
}

fn window(kind: WindowKind, used: f64, resets_at: Millis) -> WindowReading {
    WindowReading { kind, used: Share::of(used), resets_at: Some(resets_at), exhausted: false, models: vec![] }
}

fn reading(session: f64, week: f64) -> UsageReading {
    UsageReading { windows: vec![window(WindowKind::Session, session, SESSION_RESET), window(WindowKind::Weekly, week, WEEK_RESET)], plan: None, complete: true }
}

/// This Mac on 23 Sep at ~21:30: 12% of the week used at the day's first reading, 53% now, the
/// week resetting in just under 5 days.
fn measured(text: &str) -> AccountUsage {
    let morning = record(None, Provider::Claude, &id(text), &reading(0.02, 0.12), NOW - 3_600_000, TODAY);
    record(Some(&morning), Provider::Claude, &id(text), &reading(0.06, 0.53), NOW, TODAY)
}

#[test]
fn plans_weigh_as_many_pro_weeks_as_they_hold() {
    assert_eq!(plan_weight(Some("pro")), 1);
    assert_eq!(plan_weight(Some("Max 5x")), 5);
    assert_eq!(plan_weight(Some("max_20x")), 10);
    for unknown in [Some("max"), Some("team"), Some("enterprise"), Some("something new"), None] {
        assert_eq!(plan_weight(unknown), 5, "{unknown:?}");
    }
    assert_eq!(weight(&AccountBilling::Subscription { plan: None, weight: None }, Some("pro")), Some(1), "the plan the provider reported");
    assert_eq!(weight(&AccountBilling::Subscription { plan: Some("max 20x".into()), weight: None }, Some("max")), Some(10), "the plan the user set wins");
    assert_eq!(weight(&AccountBilling::Subscription { plan: None, weight: Some(3) }, Some("pro")), Some(3), "and the weight the user set wins over both");
    assert_eq!(weight(&AccountBilling::PayPerUse, Some("max")), None, "an account paid per use never counts");
}

#[test]
fn todays_slice_is_anchored_at_the_days_first_reading_of_the_week() {
    let usage = measured("default");
    assert_eq!(usage.day_start, Some(DayStart { day: TODAY.into(), weekly: Share::of(0.12), week_resets_at: Some(WEEK_RESET) }));
    let pace = pace(&usage, NOW, TODAY).unwrap();
    assert_eq!(pace.week_used, 0.53);
    assert_eq!(pace.today_spent.map(|spent| (spent * 100.0).round()), Some(41.0));
    assert_eq!(pace.today_share.map(|share| (share * 100.0).round()), Some(18.0));
    assert!(pace.over());
    let tomorrow = record(Some(&usage), Provider::Claude, &id("default"), &reading(0.0, 0.55), NOW + 86_400_000, "2026-09-24");
    assert_eq!(tomorrow.day_start.as_ref().map(|start| start.weekly), Some(Share::of(0.55)), "a new day starts from its first reading");
    let next_week = record(Some(&usage), Provider::Claude, &id("default"), &UsageReading {
        windows: vec![window(WindowKind::Weekly, 0.01, WEEK_RESET + 7 * 86_400_000)], plan: None, complete: false,
    }, NOW + 1_000, TODAY);
    assert_eq!(next_week.day_start.as_ref().map(|start| start.weekly), Some(Share::of(0.01)), "so does a new week");
}

#[test]
fn a_partial_reading_changes_only_its_windows_and_a_complete_one_replaces_them_all() {
    let usage = measured("default");
    let event = UsageReading { windows: vec![WindowReading { kind: WindowKind::Session, used: Share::FULL, resets_at: Some(SESSION_RESET), exhausted: true, models: vec![] }], plan: Some("max".into()), complete: false };
    let limited = record(Some(&usage), Provider::Claude, &id("default"), &event, NOW + 5, TODAY);
    assert_eq!(limited.window(&WindowKind::Weekly), usage.window(&WindowKind::Weekly), "the week keeps its reading");
    assert!(limited.window(&WindowKind::Session).unwrap().reading.exhausted);
    assert_eq!((limited.plan.as_deref(), limited.measured_at()), (Some("max"), Some(NOW + 5)));
    assert_eq!(limited.exhausted_until(NOW + 5), Some(SESSION_RESET));
    let probe = UsageReading { windows: vec![window(WindowKind::Weekly, 0.6, WEEK_RESET)], plan: None, complete: true };
    let probed = record(Some(&limited), Provider::Claude, &id("default"), &probe, NOW + 10, TODAY);
    assert!(probed.window(&WindowKind::Session).is_none(), "the probe lists every window the account has");
    assert_eq!(probed.plan.as_deref(), Some("max"), "a reading without a plan keeps the one reported");
}

#[test]
fn a_probe_measured_before_a_limit_and_recorded_after_it_leaves_the_limit_standing() {
    let usage = measured("default");
    let rejected = UsageReading { windows: vec![WindowReading { kind: WindowKind::Session, used: Share::FULL, resets_at: Some(SESSION_RESET), exhausted: true, models: vec![] }], plan: None, complete: false };
    let limited = record(Some(&usage), Provider::Claude, &id("default"), &rejected, NOW + 200, TODAY);
    let late = UsageReading { windows: vec![window(WindowKind::Session, 0.97, SESSION_RESET), window(WindowKind::Weekly, 0.6, WEEK_RESET)], plan: None, complete: true };
    let probed = record(Some(&limited), Provider::Claude, &id("default"), &late, NOW + 100, TODAY);
    assert!(probed.plan_exhausted(NOW + 150), "the session the provider refused stays out until it resets");
    assert_eq!(probed.window(&WindowKind::Session), limited.window(&WindowKind::Session));
    assert_eq!(probed.window(&WindowKind::Weekly).unwrap().reading.used, Share::of(0.6), "a window measured before the probe takes its reading");
    let limited_week = UsageReading { windows: vec![WindowReading { kind: WindowKind::Other("weekly_opus".into()), used: Share::FULL, resets_at: Some(WEEK_RESET), exhausted: true, models: vec![] }], plan: None, complete: false };
    let with_model_limit = record(Some(&usage), Provider::Claude, &id("default"), &limited_week, NOW + 200, TODAY);
    let without_it = record(Some(&with_model_limit), Provider::Claude, &id("default"), &late, NOW + 100, TODAY);
    assert!(without_it.window(&WindowKind::Other("weekly_opus".into())).is_some(), "a complete probe measured before a window was reported does not remove it");
}

#[test]
fn a_native_limit_without_reset_requires_fresh_positive_account_capacity_to_clear() {
    let provider = Provider::Codex; let account = AccountId::default_account();
    let marker = UsageReading { plan: None, complete: false, windows: vec![WindowReading { kind: WindowKind::Other("codex:account:limit".into()), used: Share::NONE, resets_at: None, exhausted: true, models: vec![] }] };
    let held = record(None, provider, &account, &marker, 100, TODAY);
    let has_marker = |usage: &AccountUsage| usage.windows.iter().any(|window| window.reading.kind.is_native_limit_marker());
    let account_windows = vec![window(WindowKind::Other("codex:account:primary:90".into()), 0.1, 10_000), window(WindowKind::Other("codex:account:secondary:1200".into()), 0.2, 20_000)];
    assert!(has_marker(&record(Some(&held), provider, &account, &UsageReading { plan: None, complete: true, windows: vec![] }, 101, TODAY)), "unknown capacity never releases the marker");
    let mut secondary_out = account_windows.clone();
    secondary_out[1].exhausted = true;
    assert!(has_marker(&record(Some(&held), provider, &account, &UsageReading { plan: None, complete: false, windows: secondary_out }, 101, TODAY)), "one exhausted dimension keeps the account held");
    assert!(has_marker(&record(Some(&held), provider, &account, &UsageReading { plan: None, complete: false, windows: account_windows.clone() }, 99, TODAY)), "a response older than the limit cannot release it");
    let cleared = record(Some(&held), provider, &account, &UsageReading { plan: None, complete: false, windows: account_windows }, 101, TODAY);
    assert!(!has_marker(&cleared));
    assert_eq!(held.windows[0].reading.used, Share::NONE, "the error did not report a measured percentage");
}

#[test]
fn a_window_whose_reset_has_passed_counts_as_unused() {
    let usage = record(None, Provider::Claude, &id("default"), &UsageReading {
        windows: vec![WindowReading { kind: WindowKind::Session, used: Share::FULL, resets_at: Some(SESSION_RESET), exhausted: true, models: vec![] }, window(WindowKind::Weekly, 0.2, WEEK_RESET)],
        plan: None, complete: true,
    }, NOW, TODAY);
    let signed_in = AccountState::SignedIn;
    assert_eq!(own_margin(signed_in, Some(&usage), default_reserve(), NOW, TODAY), Some(0.0), "out of its session window");
    assert_eq!(usage.exhausted_until(SESSION_RESET + 1), None);
    assert_eq!(own_margin(signed_in, Some(&usage), default_reserve(), SESSION_RESET + 1, TODAY), Some(0.8), "the session reset: the week's 80% is left");
    assert!(pace(&usage, WEEK_RESET + 1, TODAY).is_none(), "a week that reset says nothing of today");
}

#[test]
fn the_margin_is_the_least_of_the_session_window_the_week_and_todays_slice() {
    let usage = measured("default");
    let reserve = default_reserve();
    assert_eq!(own_margin(AccountState::SignedIn, Some(&usage), reserve, NOW, TODAY), Some(0.0), "today took more than its slice");
    let fresh = record(None, Provider::Claude, &id("default"), &reading(0.10, 0.30), NOW, TODAY);
    assert_eq!(own_margin(AccountState::SignedIn, Some(&fresh), reserve, NOW, TODAY), Some(0.7), "nothing spent today yet: what is left of the week");
    let session = record(None, Provider::Claude, &id("default"), &reading(0.60, 0.30), NOW, TODAY);
    assert_eq!(own_margin(AccountState::SignedIn, Some(&session), reserve, NOW, TODAY), Some(0.4), "the session window counts below the reserve too");
    let busy = record(None, Provider::Claude, &id("default"), &reading(0.95, 0.30), NOW, TODAY);
    assert_eq!(own_margin(AccountState::SignedIn, Some(&busy), reserve, NOW, TODAY), Some(0.0), "the session window passed the reserve");
    assert_eq!(own_margin(AccountState::SignedIn, None, reserve, NOW, TODAY), None, "never measured");
    assert_eq!(own_margin(AccountState::Disabled, Some(&fresh), reserve, NOW, TODAY), None, "turned off");
}

#[test]
fn the_combined_margin_weighs_each_account_by_its_plan_and_leaves_out_pay_per_use() {
    let subscription = |plan: &str| AccountBilling::Subscription { plan: Some(plan.into()), weight: None };
    let accounts = [
        status("default", AccountState::SignedIn, subscription("max 20x")),
        status("pro", AccountState::SignedIn, subscription("pro")),
        status("api", AccountState::SignedIn, AccountBilling::PayPerUse),
    ];
    let usage = [
        record(None, Provider::Claude, &id("default"), &reading(0.1, 0.5), NOW, TODAY),
        record(None, Provider::Claude, &id("pro"), &reading(0.1, 0.0), NOW, TODAY),
        record(None, Provider::Claude, &id("api"), &reading(0.1, 0.0), NOW, TODAY),
    ];
    let margins = margins(&accounts, &usage, default_reserve(), NOW, TODAY);
    let counted: Vec<_> = margins.accounts.iter().map(|m| (m.account.as_str(), m.weight, m.absolute)).collect();
    assert_eq!(counted, [("default", 10, 5.0), ("pro", 1, 0.9)], "the pro account has its week whole but 90% of its session window left");
    assert_eq!(margins.combined, Some(5.9 / 11.0));
}

#[test]
fn one_account_sums_up_as_the_week_and_today_it_reads() {
    let accounts = [status("default", AccountState::SignedIn, AccountBilling::default())];
    let usage = summary(&accounts, &[measured("default")], default_reserve(), NOW, TODAY).unwrap();
    assert_eq!(usage.week_percent, 53.0);
    assert_eq!(usage.week_resets_at, WEEK_RESET);
    assert_eq!(usage.today_spent.map(f64::round), Some(41.0));
    assert_eq!(usage.today_share.map(f64::round), Some(18.0));
    assert_eq!(usage.per_day_left.round(), 9.0);
    assert!(usage.over_pace);
    assert_eq!((usage.five_hour_percent, usage.five_hour_resets_at), (Some(6.0), Some(SESSION_RESET)));
    assert_eq!((usage.measured_at, usage.margin), (NOW, Some(0.0)));
    assert!(summary(&accounts, &[], default_reserve(), NOW, TODAY).is_none(), "nothing measured, nothing to sum");
}

/// The reset of a week with less than a day left, so today's share is whatever the day began with.
const LAST_DAY_RESET: Millis = NOW + 18_000_000;

/// One account out of its week since the day began, its 5-hour window unused, and another 15% into
/// a week that started today.
fn one_out_of_its_week_and_one_over_todays_share() -> ([AccountStatus; 2], [AccountUsage; 2]) {
    let accounts = [status("default", AccountState::SignedIn, AccountBilling::default()), status("claude-2", AccountState::SignedIn, AccountBilling::default())];
    let read = |windows| UsageReading { windows, plan: Some("max".into()), complete: true };
    let idle = WindowReading { kind: WindowKind::Session, used: Share::NONE, resets_at: None, exhausted: false, models: vec![] };
    let out = record(None, Provider::Claude, &id("default"), &read(vec![idle, window(WindowKind::Weekly, 1.0, LAST_DAY_RESET)]), NOW, TODAY);
    let week = |session, week| read(vec![window(WindowKind::Session, session, SESSION_RESET), window(WindowKind::Weekly, week, NOW + 580_000_000)]);
    let start = record(None, Provider::Claude, &id("claude-2"), &week(0.0, 0.0), NOW - 3_600_000, TODAY);
    let spent = record(Some(&start), Provider::Claude, &id("claude-2"), &week(0.69, 0.15), NOW, TODAY);
    (accounts, [out, spent])
}

fn on_the_30th_at_one(_: Millis) -> LocalMoment {
    LocalMoment { month: 11, day: 30, hour: 1, minute: 0 }
}

#[test]
fn the_pace_card_quotes_each_account_and_never_an_average_of_them() {
    let (accounts, usage) = one_out_of_its_week_and_one_over_todays_share();
    let summed = summary(&accounts, &usage, default_reserve(), NOW, TODAY).unwrap();
    assert_eq!(summed.week_percent.round(), 57.0, "the average no account has");
    assert!(summed.over_pace);
    let card = PaceCard::of(&summed.accounts, NOW, on_the_30th_at_one);
    assert_eq!(card.why(Lang::En, 240), "claude-2: 15% of the week spent today, its share was 14%, 85% left · default: at its weekly limit, back Nov 30 at 01:00");
    assert_eq!(card.why(Lang::Es, 240), "claude-2: hoy gastó el 15 % de la semana y su parte era el 14 %, le queda el 85 % · default: en su límite semanal, vuelve el 30 nov a las 01:00");
    assert_eq!(PaceCard::from_body(&card.to_body()), Some(card));
}

#[test]
fn the_pace_is_over_only_when_no_account_that_can_work_has_any_of_todays_share_left() {
    let over = || line(AccountStand::CanWork, Some(30.0), None, Some((16.0, 15.0)));
    let room = || line(AccountStand::CanWork, Some(30.0), None, Some((2.0, 15.0)));
    let stopped = || line(AccountStand::AtLimit { until: None }, Some(100.0), None, Some((0.0, 0.1)));
    assert!(none_has_share_left(&[over()]));
    assert!(!none_has_share_left(&[room()]));
    assert!(!none_has_share_left(&[over(), room()]), "the other account has some of today's share left");
    assert!(none_has_share_left(&[over(), stopped()]), "an account at its limit has no say");
    assert!(none_has_share_left(&[over(), line(AccountStand::SignedOut, Some(2.0), None, Some((0.0, 15.0)))]));
    assert!(none_has_share_left(&[over(), line(AccountStand::CanWork, None, None, None)]), "one never measured does not count");
    assert!(!none_has_share_left(&[over(), line(AccountStand::CanWork, Some(5.0), None, None)]), "today is not known yet");
    assert!(!none_has_share_left(&[stopped()]), "nothing can work: there is no pace to go over");
    assert!(!none_has_share_left(&[]));
}

#[test]
fn twenty_one_percent_spent_of_a_thirty_percent_share_is_not_over_the_pace() {
    let under = line(AccountStand::CanWork, Some(40.0), None, Some((21.0, 30.0)));
    assert!(!none_has_share_left(std::slice::from_ref(&under)));
    assert!(PaceCard::of(&[under], NOW, on_the_30th_at_one).accounts.is_empty(), "no card quotes an account under its share");
}

#[test]
fn an_account_with_some_of_todays_share_left_keeps_the_pace_from_being_over() {
    let accounts = [status("default", AccountState::SignedIn, AccountBilling::default()), status("claude-2", AccountState::SignedIn, AccountBilling::default())];
    let idle = record(None, Provider::Claude, &id("claude-2"), &reading(0.1, 0.12), NOW, TODAY);
    let summed = summary(&accounts, &[measured("default"), idle], default_reserve(), NOW, TODAY).unwrap();
    assert!(summed.today_spent >= summed.today_share, "on average today took its share");
    assert!(!summed.over_pace, "claude-2 has spent nothing today");
}

#[test]
fn an_account_is_held_by_the_window_that_comes_back_last() {
    let held = |session, week| record(None, Provider::Claude, &id("default"), &reading(session, week), NOW, TODAY).holding_limit(NOW);
    assert_eq!(held(1.0, 0.5), Some(PlanLimit::FiveHour));
    assert_eq!(held(0.5, 1.0), Some(PlanLimit::Week));
    assert_eq!(held(1.0, 1.0), Some(PlanLimit::Week));
    assert_eq!(held(0.5, 0.5), None);
}

#[test]
fn the_pace_card_names_a_five_hour_limit_and_a_sign_out_and_invents_no_time() {
    let mut five = line(AccountStand::AtLimit { until: None }, Some(30.0), Some(100.0), None);
    five.limit = Some(PlanLimit::FiveHour);
    let signed_out = line(AccountStand::SignedOut, None, None, None);
    let silent = [line(AccountStand::Disabled, None, None, None), line(AccountStand::PayPerUse, None, None, None)];
    let card = PaceCard::of(&[five, signed_out, silent[0].clone(), silent[1].clone()], NOW, on_the_30th_at_one);
    assert_eq!(card.why(Lang::En, 240), "Principal: at its 5-hour limit · Principal: signed out");
    assert_eq!(card.why(Lang::Es, 240), "Principal: en su límite de 5 h · Principal: sin sesión");
}

#[test]
fn a_pace_card_too_long_for_its_card_counts_the_accounts_it_leaves_out() {
    let lines = vec![line(AccountStand::CanWork, Some(30.0), None, Some((16.0, 15.0))); 5];
    let card = PaceCard::of(&lines, NOW, on_the_30th_at_one);
    for lang in [Lang::En, Lang::Es] {
        let why = card.why(lang, 240);
        assert!(why.chars().count() <= 240, "{why}");
        let named = why.matches("Principal").count();
        let rest = match lang { Lang::En => format!("and {} more accounts", 5 - named), Lang::Es => format!("y {} cuentas más", 5 - named) };
        assert!(named >= 2 && why.ends_with(&rest), "{why}");
    }
}

#[test]
fn a_reading_with_a_window_twice_or_a_blank_plan_is_refused() {
    let mut twice = reading(0.1, 0.2);
    twice.windows.push(window(WindowKind::Weekly, 0.3, WEEK_RESET));
    assert!(twice.check().is_err());
    assert!(UsageReading { plan: Some(" ".into()), ..UsageReading::default() }.check().is_err());
    assert!(reading(0.1, 0.2).check().is_ok());
    assert_eq!(serde_json::to_value(Share::of(0.25)).unwrap(), serde_json::json!(2500), "kept in ten-thousandths");
    assert!(serde_json::from_value::<Share>(serde_json::json!(10_001)).is_err(), "a share is from 0 to 1");
}

fn state() -> impl Strategy<Value = AccountState> {
    prop_oneof![Just(AccountState::Unchecked), Just(AccountState::SignedIn), Just(AccountState::SignedOut), Just(AccountState::Unavailable)]
}

fn arbitrary_reading() -> impl Strategy<Value = UsageReading> {
    let kind = prop_oneof![Just(WindowKind::Session), Just(WindowKind::Weekly), Just(WindowKind::Other("seven_day_opus".into()))];
    let window = (kind, 0.0..=1.0f64, proptest::option::of(NOW - 86_400_000..NOW + 8 * 86_400_000), any::<bool>())
        .prop_map(|(kind, used, resets_at, exhausted)| WindowReading { kind, used: Share::of(used), resets_at, exhausted, models: vec![] });
    (proptest::collection::vec(window, 0..4), any::<bool>()).prop_map(|(mut windows, complete)| {
        let mut seen = std::collections::BTreeSet::new();
        windows.retain(|w| seen.insert(w.kind.clone()));
        UsageReading { windows, plan: None, complete }
    })
}

fn usage_after(readings: &[UsageReading]) -> AccountUsage {
    let mut usage: Option<AccountUsage> = None;
    for (n, reading) in readings.iter().enumerate() {
        let day = if n % 3 == 2 { "2026-09-24" } else { TODAY };
        usage = Some(record(usage.as_ref(), Provider::Claude, &id("default"), reading, NOW + n as Millis * 60_000, day));
    }
    usage.unwrap_or_else(|| record(None, Provider::Claude, &id("default"), &UsageReading::default(), NOW, TODAY))
}

proptest! {
    #[test]
    fn the_margin_is_between_0_and_1(readings in proptest::collection::vec(arbitrary_reading(), 1..6), state in state(), reserve in 0.01..=1.0f64, later in 0..10 * 86_400_000i64) {
        let usage = usage_after(&readings);
        let margin = own_margin(state, Some(&usage), Share::of(reserve), NOW + later, TODAY).unwrap();
        prop_assert!((0.0..=1.0).contains(&margin), "{margin}");
        let accounts = [status("default", state, AccountBilling::default())];
        if let Some(combined) = margins(&accounts, &[usage], Share::of(reserve), NOW + later, TODAY).combined {
            prop_assert!((0.0..=1.0).contains(&combined), "{combined}");
        }
    }

    #[test]
    fn the_margin_is_0_when_the_account_is_blocked(readings in proptest::collection::vec(arbitrary_reading(), 0..4), reserve in 0.01..0.99f64, over in 0.0..1.0f64) {
        let usage = usage_after(&readings);
        prop_assert_eq!(own_margin(AccountState::SignedOut, Some(&usage), Share::of(reserve), NOW, TODAY), Some(0.0));
        let latest = usage.measured_at().unwrap_or(NOW).max(NOW);
        let exhausted = record(Some(&usage), Provider::Claude, &id("default"), &UsageReading {
            windows: vec![WindowReading { kind: WindowKind::Other("seven_day_opus".into()), used: Share::of(0.4), resets_at: Some(NOW + 60_000), exhausted: true, models: vec![] }],
            plan: None, complete: false,
        }, latest, TODAY);
        prop_assert_eq!(own_margin(AccountState::SignedIn, Some(&exhausted), Share::of(reserve), NOW, TODAY), Some(0.0));
        let session = reserve + (1.0 - reserve) * over;
        let past_reserve = record(Some(&usage), Provider::Claude, &id("default"), &UsageReading {
            windows: vec![window(WindowKind::Session, session, NOW + 60_000)], plan: None, complete: false,
        }, latest, TODAY);
        if Share::of(session) > Share::of(reserve) {
            prop_assert_eq!(own_margin(AccountState::SignedIn, Some(&past_reserve), Share::of(reserve), NOW, TODAY), Some(0.0));
        }
    }

    #[test]
    fn a_heavier_account_has_more_absolute_margin(light in 1..20u32, extra in 1..20u32, week in 0.0..0.99f64) {
        let accounts = |weight: u32| [status("default", AccountState::SignedIn, AccountBilling::Subscription { plan: None, weight: Some(weight) })];
        let usage = [record(None, Provider::Claude, &id("default"), &reading(0.1, week), NOW, TODAY)];
        let absolute = |weight: u32| margins(&accounts(weight), &usage, default_reserve(), NOW, TODAY).accounts[0].absolute;
        prop_assert!(absolute(light + extra) > absolute(light));
    }
}

fn any_state() -> impl Strategy<Value = AccountState> {
    prop_oneof![state(), Just(AccountState::Disabled)]
}

fn billing() -> impl Strategy<Value = AccountBilling> {
    prop_oneof![
        4 => (1..12u32).prop_map(|weight| AccountBilling::Subscription { plan: None, weight: Some(weight) }),
        1 => Just(AccountBilling::Subscription { plan: Some("pro".into()), weight: None }),
        1 => Just(AccountBilling::PayPerUse),
    ]
}

/// Up to four accounts in the user's order, each measured or not.
fn accounts_with_usage() -> impl Strategy<Value = (Vec<AccountStatus>, Vec<AccountUsage>)> {
    let account = (any_state(), billing(), proptest::option::of(proptest::collection::vec(arbitrary_reading(), 1..4)));
    proptest::collection::vec(account, 1..5).prop_map(|accounts| {
        let mut statuses = vec![];
        let mut usage = vec![];
        for (n, (state, billing, readings)) in accounts.into_iter().enumerate() {
            let name = format!("account-{n}");
            statuses.push(status(&name, state, billing));
            if let Some(readings) = readings {
                let mut measured = usage_after(&readings);
                measured.account = id(&name);
                usage.push(measured);
            }
        }
        (statuses, usage)
    })
}

fn policy() -> impl Strategy<Value = Policy> {
    prop_oneof![Just(Policy::Margin), Just(Policy::Chain)]
}

fn usable(account: &AccountStatus, usage: &[AccountUsage], now: Millis) -> bool {
    can_work(account, usage.iter().find(|u| u.account == account.id), now)
}

fn absolute(account: &AccountStatus, usage: &[AccountUsage], reserve: Share, now: Millis) -> f64 {
    let measured = usage.iter().find(|u| u.account == account.id);
    let weight = f64::from(weight(&account.billing, None).unwrap());
    let session_left = measured.and_then(|u| u.current(&WindowKind::Session, now)).map_or(1.0, |session| 1.0 - session.used.fraction());
    let margin = weight * own_margin(account.state, measured, reserve, now, TODAY).unwrap_or(1.0);
    if margin > 0.0 { margin * session_left } else { 0.0 }
}

proptest! {
    #[test]
    fn the_chosen_account_can_work_and_one_is_chosen_whenever_any_can((accounts, usage) in accounts_with_usage(), policy in policy(), reserve in 0.5..=1.0f64, later in 0..6 * 86_400_000i64) {
        let (reserve, now) = (Share::of(reserve), NOW + later);
        let chosen = choose_account(policy, Provider::Claude, &accounts, &usage, reserve, now, TODAY);
        let any = accounts.iter().any(|account| usable(account, &usage, now));
        prop_assert_eq!(chosen.is_some(), any);
        if let Some(chosen) = chosen {
            let account = accounts.iter().find(|account| account.id == chosen).unwrap();
            prop_assert!(usable(account, &usage, now), "{account:?}");
            prop_assert!(!matches!(account.billing, AccountBilling::PayPerUse), "paid per use is never chosen on its own");
            prop_assert!(!matches!(account.state, AccountState::Disabled | AccountState::SignedOut));
            prop_assert!(margin_returns_at(Provider::Claude, &accounts, &usage, now).is_none(), "nothing to wait for");
        }
    }

    #[test]
    fn margin_is_independent_of_account_order_and_subscription_weight((accounts, usage) in accounts_with_usage(), reserve in 0.5..=1.0f64) {
        let reserve = Share::of(reserve);
        let chosen = choose_account(Policy::Margin, Provider::Claude, &accounts, &usage, reserve, NOW, TODAY);
        let mut reordered = accounts.clone();
        reordered.reverse();
        for account in &mut reordered {
            if let AccountBilling::Subscription { plan, weight } = &mut account.billing {
                *plan = Some("pro".into()); *weight = Some(1);
            }
        }
        prop_assert_eq!(choose_account(Policy::Margin, Provider::Claude, &reordered, &usage, reserve, NOW, TODAY), chosen);
    }

    #[test]
    fn in_a_chain_the_first_account_with_margin_wins((accounts, usage) in accounts_with_usage(), reserve in 0.5..=1.0f64) {
        let reserve = Share::of(reserve);
        let chosen = choose_account(Policy::Chain, Provider::Claude, &accounts, &usage, reserve, NOW, TODAY);
        let with_margin = accounts.iter().find(|account| usable(account, &usage, NOW) && absolute(account, &usage, reserve, NOW) > 0.0);
        let first_usable = accounts.iter().find(|account| usable(account, &usage, NOW));
        prop_assert_eq!(chosen, with_margin.or(first_usable).map(|account| account.id.clone()));
    }

    #[test]
    fn the_margin_says_no_account_can_work_exactly_when_launches_wait((accounts, usage) in accounts_with_usage(), reserve in 0.5..=1.0f64, later in 0..6 * 86_400_000i64) {
        let (reserve, now) = (Share::of(reserve), NOW + later);
        let lines = account_lines(Provider::Claude, &accounts, &usage, reserve, now, TODAY);
        prop_assert_eq!(lines.len(), accounts.len(), "every account has its line, in the user's order");
        for (line, account) in lines.iter().zip(&accounts) {
            prop_assert_eq!(&line.name, &account.name);
            prop_assert_eq!(line.stand == AccountStand::CanWork, usable(account, &usage, now), "{:?}", line);
            prop_assert!(line.margin.is_none_or(|margin| (0.0..=1.0).contains(&margin)));
        }
        let summed = Usage { accounts: lines, ..Usage::default() };
        prop_assert_eq!(summed.none_can_work(), choose_account(Policy::Margin, Provider::Claude, &accounts, &usage, reserve, now, TODAY).is_none(),
            "a margin of 0 from the reserve or today's slice alone never reads as launches waiting");
    }

    #[test]
    fn when_no_account_can_work_one_can_once_its_limits_reset((accounts, usage) in accounts_with_usage(), reserve in 0.5..=1.0f64) {
        let reserve = Share::of(reserve);
        if choose_account(Policy::Margin, Provider::Claude, &accounts, &usage, reserve, NOW, TODAY).is_some() {
            return Ok(());
        }
        if let Some(back) = margin_returns_at(Provider::Claude, &accounts, &usage, NOW) {
            prop_assert!(back > NOW);
            prop_assert!(choose_account(Policy::Margin, Provider::Claude, &accounts, &usage, reserve, back, TODAY).is_some(), "at {back} one can work");
            prop_assert!(choose_account(Policy::Margin, Provider::Claude, &accounts, &usage, reserve, back - 1, TODAY).is_none(), "not before");
        }
    }
}

#[test]
fn without_recorded_accounts_the_default_sign_in_is_chosen() {
    assert_eq!(choose_account(Policy::Margin, Provider::Claude, &[], &[], default_reserve(), NOW, TODAY), Some(AccountId::default_account()));
    let out = record(None, Provider::Claude, &AccountId::default_account(), &reading(1.0, 0.5), NOW, TODAY);
    assert_eq!(choose_account(Policy::Chain, Provider::Claude, &[], std::slice::from_ref(&out), default_reserve(), NOW, TODAY), None);
    assert_eq!(margin_returns_at(Provider::Claude, &[], &[out], NOW), Some(SESSION_RESET));
}

#[test]
fn margin_spreads_new_work_and_a_chain_fills_the_first_account() {
    let accounts = [status("main", AccountState::SignedIn, AccountBilling::default()), status("work", AccountState::SignedIn, AccountBilling::default())];
    let usage = |main: f64, work: f64| [
        record(None, Provider::Claude, &id("main"), &reading(0.1, main), NOW, TODAY),
        record(None, Provider::Claude, &id("work"), &reading(0.1, work), NOW, TODAY),
    ];
    let choose = |policy, usage: &[AccountUsage]| choose_account(policy, Provider::Claude, &accounts, usage, default_reserve(), NOW, TODAY).map(|id| id.to_string());
    assert_eq!(choose(Policy::Margin, &usage(0.6, 0.2)), Some("work".into()), "more room");
    assert_eq!(choose(Policy::Margin, &usage(0.3, 0.3)), Some("main".into()), "as much: the first");
    assert_eq!(choose(Policy::Chain, &usage(0.6, 0.2)), Some("main".into()), "the first with margin");
    let mut over = usage(0.2, 0.2);
    over[0] = record(None, Provider::Claude, &id("main"), &reading(0.95, 0.2), NOW, TODAY);
    assert_eq!(choose(Policy::Chain, &over), Some("work".into()), "past its reserve, the first has no margin");
    over[1] = record(None, Provider::Claude, &id("work"), &reading(0.97, 0.2), NOW, TODAY);
    assert_eq!(choose(Policy::Margin, &over), Some("main".into()), "the reserve never holds work back: both past it, the first");
    over[0] = record(None, Provider::Claude, &id("main"), &reading(1.0, 0.2), NOW, TODAY);
    assert_eq!(choose(Policy::Margin, &over), Some("work".into()), "only a limit run out does");
    let opus = UsageReading { windows: vec![WindowReading { kind: WindowKind::Other("seven_day_opus".into()), used: Share::FULL, resets_at: Some(WEEK_RESET), exhausted: true, models: vec![] }], plan: None, complete: false };
    let only_opus = [record(Some(&usage(0.2, 0.2)[0]), Provider::Claude, &id("main"), &opus, NOW, TODAY), over[1].clone()];
    assert_eq!(choose(Policy::Chain, &only_opus), Some("main".into()), "one model's week alone leaves the others working");
}

/// The two accounts as measured on 2026-11-05: claude-2 took nearly every new launch while its
/// week had room, until its session window ran out, though default had most of its own left.
#[test]
fn a_full_session_window_hands_new_work_to_the_account_with_room_in_its_own() {
    let accounts = [status("default", AccountState::SignedIn, AccountBilling::default()), status("claude-2", AccountState::SignedIn, AccountBilling::default())];
    let usage = |claude_2_session: f64| [
        record(None, Provider::Claude, &id("default"), &reading(0.18, 0.36), NOW, TODAY),
        record(None, Provider::Claude, &id("claude-2"), &reading(claude_2_session, 0.09), NOW, TODAY),
    ];
    let choose = |usage: &[AccountUsage]| choose_account(Policy::Margin, Provider::Claude, &accounts, usage, default_reserve(), NOW, TODAY).map(|id| id.to_string());
    for session in [0.10, 0.50] {
        assert_eq!(choose(&usage(session)), Some("claude-2".into()), "claude-2 has more of its week to lose, and {session} of its session window still keeps pace");
    }
    for session in [0.70, 0.85, 0.90] {
        assert_eq!(choose(&usage(session)), Some("default".into()), "claude-2 at {session} of its session window spends it far faster than its time passes");
    }
    assert_eq!(choose(&usage(1.0)), Some("default".into()), "claude-2 ran out of its session window");
}

/// The two accounts as measured on 2026-11-07 at 07:16: default had 76% of its session window and
/// 30% of its week left, claude-2 51% and 37%. Every launch of the next 45 minutes took claude-2,
/// whose week had more room, until its session window ran down to 21% while default's was at 71%.
#[test]
fn new_work_goes_to_the_account_with_the_most_room_in_its_session_window_and_its_week_together() {
    let accounts = [status("default", AccountState::SignedIn, AccountBilling::default()), status("claude-2", AccountState::SignedIn, AccountBilling::default())];
    let usage = |default_session: f64, claude_2_session: f64| [
        record(None, Provider::Claude, &id("default"), &reading(default_session, 0.70), NOW, TODAY),
        record(None, Provider::Claude, &id("claude-2"), &reading(claude_2_session, 0.63), NOW, TODAY),
    ];
    let choose = |usage: &[AccountUsage]| choose_account(Policy::Margin, Provider::Claude, &accounts, usage, default_reserve(), NOW, TODAY).map(|id| id.to_string());
    assert_eq!(choose(&usage(0.24, 0.49)), Some("claude-2".into()), "its week has more to lose, and its session window still keeps pace");
    assert_eq!(choose(&usage(0.24, 0.80)), Some("default".into()), "its session window is spent far faster than its time passes");
    assert_eq!(choose(&usage(0.24, 0.10)), Some("claude-2".into()), "claude-2 has the room in both");
    assert_eq!(choose(&usage(0.60, 0.40)), Some("claude-2".into()), "default's session window is the one running down");
}

#[test]
fn the_choice_line_names_every_accounts_margin_and_room() {
    let subscription = |plan: &str| AccountBilling::Subscription { plan: Some(plan.into()), weight: None };
    let accounts = [
        status("default", AccountState::SignedIn, subscription("max 5x")),
        status("claude-2", AccountState::SignedIn, subscription("max 5x")),
        status("api", AccountState::SignedIn, AccountBilling::PayPerUse),
        status("spare", AccountState::SignedIn, subscription("pro")),
        status("old", AccountState::Disabled, subscription("pro")),
    ];
    let usage = [
        record(None, Provider::Claude, &id("default"), &reading(0.18, 0.36), NOW, TODAY),
        record(None, Provider::Claude, &id("claude-2"), &reading(1.0, 0.09), NOW, TODAY),
    ];
    let chosen = AccountKey::new(Provider::Claude, id("default"));
    let line = choice_line(&chosen, &accounts, &usage, default_reserve(), NOW, TODAY);
    for evidence in ["launch on claude/default", "claude/default quota 64% remaining, urgency 1.07", "claude/claude-2 quota 0% remaining, urgency 0.00",
        "claude/api paid per use", "claude/spare quota unknown", "claude/old off", "Session: 18% used", "Weekly: 36% used",
        "native usage", "measured 1790192202000", "resets 1790553600000"] {
        assert!(line.contains(evidence), "{evidence}: {line}");
    }
}

fn line(stand: AccountStand, week: Option<f64>, five: Option<f64>, today: Option<(f64, f64)>) -> AccountLine {
    let mut line = AccountLine {
        name: "Principal".into(), stand, margin: None, week_percent: week, five_hour_percent: five,
        today_spent: today.map(|(spent, _)| spent), today_share: today.map(|(_, share)| share),
        week_resets_at: None, five_hour_resets_at: None, measured_at: None, state: None, limit: None, sign_in: None,
    };
    line.state = usage_state(&line, default_reserve());
    line
}

#[test]
fn an_account_has_room_goes_over_pace_runs_low_or_is_out() {
    use UsageState::*;
    let can = || AccountStand::CanWork;
    assert_eq!(line(can(), Some(30.0), Some(10.0), Some((2.0, 15.0))).state, Some(WithRoom));
    assert_eq!(line(can(), None, None, None).state, Some(WithRoom), "not measured yet holds nothing back");
    assert_eq!(line(can(), Some(30.0), Some(10.0), Some((15.0, 15.0))).state, Some(OverPace), "today's share is spent");
    assert_eq!(line(can(), Some(86.0), Some(10.0), Some((2.0, 15.0))).state, Some(Low), "under 15% of the week left");
    assert_eq!(line(can(), Some(30.0), Some(91.0), Some((2.0, 15.0))).state, Some(Low), "the 5-hour window past the reserve");
    assert_eq!(line(can(), Some(90.0), Some(10.0), Some((20.0, 15.0))).state, Some(Low), "running low outweighs the pace");
    assert_eq!(line(AccountStand::AtLimit { until: Some(NOW) }, None, None, None).state, Some(Out));
    assert_eq!(line(AccountStand::SignedOut, None, None, None).state, Some(Out));
    assert_eq!(line(AccountStand::PayPerUse, None, None, None).state, None, "paid per use limits nothing");
    assert_eq!(line(AccountStand::Disabled, None, None, None).state, None);
}

#[test]
fn a_provider_stands_as_its_best_account_and_the_whole_as_its_worst_provider() {
    use UsageState::*;
    let provider = |provider, accounts| ProviderUsage { provider, accounts };
    let claude = provider(Provider::Claude, vec![
        line(AccountStand::AtLimit { until: Some(NOW + 7_200_000) }, None, None, None),
        line(AccountStand::CanWork, Some(30.0), None, Some((20.0, 15.0))),
    ]);
    let codex = provider(Provider::Codex, vec![line(AccountStand::CanWork, Some(10.0), None, None)]);
    assert_eq!(claude.state(), Some(OverPace));
    assert_eq!(codex.state(), Some(WithRoom));
    let both = [claude, codex];
    let (worst_provider, state) = worst(&both).unwrap();
    assert_eq!((worst_provider.provider, state), (Provider::Claude, OverPace));

    let out = provider(Provider::Claude, vec![
        line(AccountStand::AtLimit { until: Some(NOW + 7_200_000) }, None, None, None),
        line(AccountStand::AtLimit { until: Some(NOW + 3_600_000) }, None, None, None),
        line(AccountStand::PayPerUse, None, None, None),
    ]);
    assert_eq!((out.state(), out.back_at()), (Some(Out), Some(NOW + 3_600_000)), "back with the soonest account");
    let per_use = provider(Provider::Codex, vec![line(AccountStand::PayPerUse, None, None, None)]);
    assert_eq!(per_use.state(), None);
    assert!(worst(&[per_use]).is_none(), "only accounts paid per use: nothing to show");
}

// spec: antigravity-usage/usage/usage-gauge-shows-antigravity
#[test]
fn codex_windows_count_as_its_week_and_its_session_by_how_long_they_last() {
    let codex = AccountStatus { provider: Provider::Codex, ..status("codex", AccountState::SignedIn, AccountBilling::Subscription { plan: None, weight: None }) };
    let claude = status("default", AccountState::SignedIn, AccountBilling::Subscription { plan: None, weight: None });
    let windows = UsageReading { plan: None, complete: true, windows: vec![
        window(WindowKind::Other("codex:account:primary:300".into()), 0.4, SESSION_RESET),
        window(WindowKind::Other("codex:account:secondary:10080".into()), 0.2, WEEK_RESET),
    ] };
    let usage = vec![record(None, Provider::Codex, &id("codex"), &windows, NOW, TODAY), measured("default")];
    let antigravity = AccountStatus { provider: Provider::Antigravity, ..status("default", AccountState::SignedOut, AccountBilling::default()) };
    let providers = providers(&[claude, codex, antigravity], &usage, default_reserve(), NOW, TODAY);
    assert_eq!(providers.iter().map(|p| p.provider).collect::<Vec<_>>(), [Provider::Claude, Provider::Codex, Provider::Antigravity], "every provider with accounts drives the usage gauge");
    let codex = &providers[1].accounts[0];
    assert_eq!((codex.week_percent.map(f64::round), codex.week_resets_at), (Some(20.0), Some(WEEK_RESET)));
    assert_eq!((codex.five_hour_percent.map(f64::round), codex.five_hour_resets_at), (Some(40.0), Some(SESSION_RESET)));
    assert_eq!((codex.measured_at, codex.state), (Some(NOW), Some(UsageState::WithRoom)));
    let claude = &providers[0].accounts[0];
    assert_eq!((claude.week_resets_at, claude.five_hour_resets_at), (Some(WEEK_RESET), Some(SESSION_RESET)));
    assert_eq!(claude.state, Some(UsageState::OverPace), "41% spent today against a ~18% slice");
}

#[test]
fn an_account_not_checked_yet_is_listed_but_stands_nowhere() {
    let implicit = providers(&[], &[], default_reserve(), NOW, TODAY);
    assert_eq!(implicit.iter().map(|p| p.provider).collect::<Vec<_>>(), [Provider::Claude], "the implicit Claude account");
    assert_eq!(implicit[0].accounts[0].state, None);
    assert!(worst(&implicit).is_none(), "no indicator says there is room while no account was checked");
    let unchecked = status("default", AccountState::Unchecked, AccountBilling::Subscription { plan: None, weight: None });
    let measured_unchecked = providers(&[unchecked], &[measured("default")], default_reserve(), NOW, TODAY);
    assert_eq!(measured_unchecked[0].accounts[0].state, None);
}

// A plan that reports only its week (Codex «prolite») clears the marker with that window alone,
// as measured on 5 Nov: a marker of 2 Nov without a reset against a week at 1 %.
#[test]
fn a_native_limit_clears_with_the_only_window_the_plan_reports() {
    let provider = Provider::Codex; let account = AccountId::default_account();
    let marker = UsageReading { plan: None, complete: false, windows: vec![WindowReading { kind: WindowKind::Other("codex:account:limit".into()), used: Share::NONE, resets_at: None, exhausted: true, models: vec![] }] };
    let held = record(None, provider, &account, &marker, 100, TODAY);
    let codex = AccountStatus { provider, ..status("default", AccountState::SignedIn, AccountBilling::Subscription { plan: None, weight: None }) };
    assert!(!can_work(&codex, Some(&held), 200), "the marker holds the account");
    let week = UsageReading { plan: None, complete: false, windows: vec![
        window(WindowKind::Other("codex:account:primary:10080".into()), 0.01, 10_000),
        window(WindowKind::Other("codex:limit:codex:primary:10080".into()), 0.01, 10_000),
    ] };
    let read = record(Some(&held), provider, &account, &week, 200, TODAY);
    assert!(!read.windows.iter().any(|window| window.reading.kind.is_native_limit_marker()));
    assert!(can_work(&codex, Some(&read), 200));
}

// A Codex turn that ended well proves the provider takes work: it clears an earlier marker, not a
// later one, and leaves no window of its own.
#[test]
fn a_codex_turn_that_worked_clears_an_earlier_limit_only() {
    let provider = Provider::Codex; let account = AccountId::default_account();
    let marker = UsageReading { plan: None, complete: false, windows: vec![WindowReading { kind: WindowKind::Other("codex:account:limit".into()), used: Share::NONE, resets_at: None, exhausted: true, models: vec![] }] };
    let held = record(None, provider, &account, &marker, 100, TODAY);
    let worked = record(Some(&held), provider, &account, &native_turn_worked(), 200, TODAY);
    assert!(worked.windows.is_empty(), "{:?}", worked.windows);
    let later = record(Some(&held), provider, &account, &native_turn_worked(), 50, TODAY);
    assert!(later.windows.iter().any(|window| window.reading.kind.is_native_limit_marker() && window.reading.exhausted), "a limit after the turn still holds");
}

// Unknown quota remains eligible as a fallback, after measured quota; its position is stable.
#[test]
fn by_margin_the_roomiest_claude_account_leads_the_claude_accounts_with_codex_in_the_list() {
    let subscription = || AccountBilling::Subscription { plan: None, weight: None };
    let codex = AccountStatus { provider: Provider::Codex, ..status("default", AccountState::SignedIn, subscription()) };
    let accounts = vec![status("default", AccountState::SignedIn, subscription()), status("claude-2", AccountState::SignedIn, subscription()), codex];
    let key = |provider, text: &str| AccountKey::new(provider, id(text));
    let listed = vec![key(Provider::Claude, "default"), key(Provider::Claude, "claude-2"), key(Provider::Codex, "default")];
    let busy = record(None, Provider::Claude, &id("default"), &reading(0.66, 0.20), NOW, TODAY);
    let idle = record(None, Provider::Claude, &id("claude-2"), &reading(0.0, 0.0), NOW, TODAY);
    let usage = vec![busy.clone(), idle];
    let ranked = ranked_for_launch(Policy::Margin, &listed, &accounts, &usage, default_reserve(), NOW, TODAY);
    assert_eq!(ranked, [key(Provider::Claude, "claude-2"), key(Provider::Claude, "default"), key(Provider::Codex, "default")]);
    assert_eq!(ranked_for_launch(Policy::Margin, &listed, &accounts, &[busy], default_reserve(), NOW, TODAY)[0], key(Provider::Claude, "default"), "measured quota precedes unknown quota");
    assert_eq!(ranked_for_launch(Policy::Chain, &listed, &accounts, &usage, default_reserve(), NOW, TODAY), listed);
    let codex_first = vec![key(Provider::Codex, "default"), key(Provider::Claude, "default"), key(Provider::Claude, "claude-2")];
    assert_eq!(ranked_for_launch(Policy::Margin, &codex_first, &accounts, &usage, default_reserve(), NOW, TODAY),
        [key(Provider::Claude, "claude-2"), key(Provider::Claude, "default"), key(Provider::Codex, "default")]);
}

// A Codex account whose ordinary usage the backend did not confirm gets no quota reading, and that
// alone never holds work back: it is signed in, so it can take the launch Claude cannot.
#[test]
fn a_signed_in_codex_account_without_a_quota_reading_is_eligible() {
    let subscription = || AccountBilling::Subscription { plan: None, weight: None };
    let codex = AccountStatus { provider: Provider::Codex, ..status("default", AccountState::SignedIn, subscription()) };
    let accounts = vec![status("default", AccountState::SignedIn, subscription()), codex];
    let key = |provider| AccountKey::new(provider, id("default"));
    let exhausted = record(None, Provider::Claude, &id("default"), &reading(1.0, 1.0), NOW, TODAY);
    assert_eq!(eligible_account_keys(&[], &accounts, &[], NOW), [key(Provider::Claude), key(Provider::Codex)]);
    assert_eq!(eligible_account_keys(&[], &accounts, &[exhausted], NOW), [key(Provider::Codex)]);
}

#[test]
fn an_account_its_provider_refused_takes_no_new_work() {
    let subscription = || AccountBilling::Subscription { plan: None, weight: None };
    let codex = AccountStatus { provider: Provider::Codex, ..status("default", AccountState::PolicyRefused, subscription()) };
    let accounts = vec![status("default", AccountState::SignedIn, subscription()), codex];
    assert_eq!(eligible_account_keys(&[], &accounts, &[], NOW), [AccountKey::new(Provider::Claude, id("default"))]);
    assert_eq!(own_margin(AccountState::PolicyRefused, None, default_reserve(), NOW, TODAY), None);
}

const HOUR: Millis = 3_600_000;
const DAY: Millis = 24 * HOUR;

/// What is left of a window, from 0 to 1, and how long until it resets.
type Left = (f64, Option<Millis>);

fn left(provider: Provider, account: &str, week: Left, session: Left) -> AccountUsage {
    let kinds = match provider {
        Provider::Codex => [WindowKind::Other("codex:account:secondary:10080".into()), WindowKind::Other("codex:account:primary:300".into())],
        _ => [WindowKind::Weekly, WindowKind::Session],
    };
    let windows = kinds.into_iter().zip([week, session]).map(|(kind, (left, resets_in))| WindowReading {
        kind, used: Share::of(1.0 - left), resets_at: resets_in.map(|time| NOW + time), exhausted: false, models: vec![]
    }).collect();
    record(None, provider, &id(account), &UsageReading { windows, plan: None, complete: true }, NOW, TODAY)
}

/// The names of the accounts of `usage` in the order new work tries them, the same whichever way
/// they are listed when `policy` is the default.
fn tried(policy: Policy, usage: &[AccountUsage]) -> Vec<String> {
    let listed: Vec<_> = usage.iter().map(|usage| AccountKey::new(usage.provider, usage.account.clone())).collect();
    let rank = |listed: &[AccountKey]| ranked_for_launch(policy, listed, &[], usage, default_reserve(), NOW, TODAY);
    let ranked = rank(&listed);
    if policy == Policy::Margin {
        assert_eq!(rank(&listed.iter().rev().cloned().collect::<Vec<_>>()), ranked, "the list's order decides nothing");
    }
    ranked.iter().map(|key| key.account.to_string()).collect()
}

const FULL_SESSION: Left = (1.0, Some(5 * HOUR));

// spec: account-usage/distribution/the-account-whose-quota-would-be-lost-first-takes-the-new-task
#[test]
fn the_account_whose_quota_would_be_lost_first_takes_the_new_task() {
    use Provider::{Claude, Codex};
    let day = |days: Millis| Some(days * DAY);
    let half_past_four = Some(4 * HOUR + HOUR / 2);
    let cases = [
        ("a week about to end", (0.3, day(1)), FULL_SESSION, Claude, (0.8, day(6)), FULL_SESSION, "first"),
        ("little left for many days", (0.1, day(5)), FULL_SESSION, Claude, (0.9, day(6)), FULL_SESSION, "second"),
        ("a session about to end", (0.6, day(4)), (0.5, Some(HOUR)), Claude, (0.6, day(4)), (0.7, half_past_four), "first"),
        ("a session spent too fast", (0.3, day(1)), (0.25, Some(4 * HOUR)), Claude, (0.8, day(6)), (0.9, half_past_four), "second"),
        ("a Codex week just started", (0.4, day(2)), FULL_SESSION, Codex, (1.0, day(7)), FULL_SESSION, "first"),
        ("a Claude week nearly spent", (0.1, day(3)), FULL_SESSION, Codex, (1.0, day(7)), FULL_SESSION, "second"),
        ("a week with no reset time", (0.6, None), FULL_SESSION, Claude, (0.5, day(3)), FULL_SESSION, "second"),
    ];
    for (case, week, session, provider, other_week, other_session, chosen) in cases {
        let usage = [left(Claude, "first", week, session), left(provider, "second", other_week, other_session)];
        assert_eq!(tried(Policy::Margin, &usage)[0], chosen, "{case}");
    }
}

#[test]
fn a_window_that_is_not_reported_neither_hurries_nor_slows_an_account() {
    let only = |window: WindowReading| record(None, Provider::Claude, &id("one"), &UsageReading { windows: vec![window], plan: None, complete: true }, NOW, TODAY);
    let urgency = |usage: &AccountUsage| launch_urgency(Some(usage), NOW).unwrap();
    assert_eq!(urgency(&only(window(WindowKind::Session, 0.0, NOW + 5 * HOUR))), 1.0);
    assert_eq!(urgency(&only(window(WindowKind::Weekly, 0.5, NOW + 7 * DAY))), 0.5);
    let near = |time| urgency(&only(window(WindowKind::Weekly, 0.5, NOW + time)));
    assert_eq!(near(HOUR / 60), near(HOUR), "a reset within the hour counts as an hour away");
}

// spec: account-usage/distribution/an-account-with-too-little-left-to-finish-a-task-is-passed-over
#[test]
fn an_account_with_too_little_left_to_finish_a_task_is_passed_over() {
    let later = left(Provider::Claude, "later", (0.8, Some(6 * DAY)), FULL_SESSION);
    let week = (0.3, Some(DAY));
    for (week, session, chosen) in [
        (week, (0.19, Some(HOUR / 2)), "later"),
        (week, (0.20, Some(HOUR / 2)), "soon"),
        ((0.04, Some(3 * HOUR)), FULL_SESSION, "later"),
        ((0.05, Some(3 * HOUR)), FULL_SESSION, "soon"),
    ] {
        let usage = [left(Provider::Claude, "soon", week, session), later.clone()];
        assert_eq!(tried(Policy::Margin, &usage)[0], chosen, "{week:?} {session:?}");
    }
}

// spec: account-usage/distribution/with-too-little-left-everywhere-the-account-with-the-most-left-takes-the-task
#[test]
fn with_too_little_left_everywhere_the_account_with_the_most_left_takes_the_task() {
    let new = AccountUsage { provider: Provider::Claude, account: id("new"), windows: vec![], plan: None, day_start: None };
    let usage = [new, left(Provider::Claude, "low", (0.5, Some(DAY)), (0.10, Some(HOUR))), left(Provider::Claude, "less-low", (0.4, Some(6 * DAY)), (0.15, Some(4 * HOUR)))];
    assert_eq!(tried(Policy::Margin, &usage), ["less-low", "low", "new"]);
}

// spec: account-usage/distribution/the-fixed-order-of-settings-looks-at-no-reset-time
#[test]
fn the_fixed_order_of_settings_looks_at_no_reset_time() {
    let usage = [left(Provider::Claude, "later", (0.8, Some(6 * DAY)), FULL_SESSION), left(Provider::Claude, "soon", (0.3, Some(DAY)), FULL_SESSION)];
    assert_eq!(tried(Policy::Chain, &usage), ["later", "soon"]);
    assert_eq!(tried(Policy::Margin, &usage), ["soon", "later"]);
}
