use super::*;

// spec: antigravity-usage/usage/one-window-per-pool [unit]
// spec: antigravity-usage/usage/account-stops-when-every-pool-ran-out [unit]
#[test]
fn usage_has_one_window_per_pool_and_the_account_stops_once_every_pool_ran_out() {
    use crate::usage::record;
    let report = |left_gemini: f64, left_claude: f64| json!({"groups": [{"name": "All Models", "buckets": [
        {"id": "gemini-4-neon-high", "remaining_fraction": left_gemini, "reset_time": "2030-01-01T00:00:00Z"},
        {"id": "gemini-4-neon-low", "remaining_fraction": left_gemini, "reset_time": "2030-01-01T00:00:00Z"},
        {"id": "claude-opus-5.5-max", "remaining_fraction": left_claude, "reset_time": "2030-01-02T00:00:00Z"}]}]});
    let reading = parse_usage(&report(0.25, 0.0)).unwrap();
    let names: Vec<_> = reading.windows.iter().map(|window| window.kind.name().to_owned()).collect();
    assert_eq!(names, ["antigravity:all-models:gemini-4-neon-high", "antigravity:all-models:claude-opus-5.5-max"]);
    assert_eq!(reading.windows[0].kind.antigravity_pool(), Some("gemini-4-neon-high"));
    assert_eq!(reading.windows[0].used, crate::usage::Share::of(0.75));
    assert!(reading.windows[1].exhausted);
    assert_eq!(reading.windows[0].resets_at, parse_utc("2030-01-01T00:00:00Z"));
    let full = parse_usage(&json!({"groups": [{"name": "All Models", "buckets": [{"id": "a", "remaining_fraction": 1, "reset_time": "1970-01-01T00:00:00Z"}]}]})).unwrap();
    assert_eq!(full.windows[0].resets_at, None, "the epoch means no reset is pending");
    let account = AccountId::default_account();
    let some = record(None, Provider::Antigravity, &account, &reading, 0, "2026-11-22");
    assert!(!some.plan_exhausted(0), "Gemini still has room");
    let spent = record(Some(&some), Provider::Antigravity, &account, &parse_usage(&report(0.0, 0.0)).unwrap(), 1, "2026-11-22");
    assert!(spent.plan_exhausted(1));
    assert_eq!(spent.plan_exhausted_until(1), parse_utc("2030-01-01T00:00:00Z"), "the account is back with the first pool that resets");
    let status = crate::accounts::AccountStatus { provider: Provider::Antigravity, id: account.clone(), name: "Personal".into(), state: crate::accounts::AccountState::SignedIn,
        native_identity: None, email: None, plan: None, billing: crate::accounts::AccountBilling::default(), sign_ins: 0, profile: None, antigravity: None };
    assert_eq!(crate::usage::margin_returns_at(Provider::Antigravity, std::slice::from_ref(&status), std::slice::from_ref(&spent), 1), parse_utc("2030-01-01T00:00:00Z"));
    assert_eq!(crate::usage::margin_returns_at(Provider::Antigravity, std::slice::from_ref(&status), std::slice::from_ref(&some), 1), None);
}

// spec: antigravity-usage/usage/utc-times [unit]
#[test]
fn utc_times_read_as_milliseconds() {
    assert_eq!(parse_utc("1970-01-01T00:00:00Z"), Some(0));
    assert_eq!(parse_utc("2026-11-22T10:00:00.5Z"), Some(1_795_341_600_500));
    assert_eq!(parse_utc("2026-11-22T10:00:00.5+00:00"), Some(1_795_341_600_500), "UTC written as an offset is the same instant");
    assert_eq!(parse_utc("2026-13-01T00:00:00Z"), None);
    assert_eq!(parse_utc("2026-11-22 10:00:00"), None);
}

// spec: antigravity-usage/usage/utc-times [unit]
#[test]
fn utc_times_out_of_range_or_signed_are_refused() {
    assert_eq!(parse_utc("2026-11-22T-1:00:00Z"), None);
    assert_eq!(parse_utc("99999999999999-01-01T00:00:00Z"), None);
    assert_eq!(parse_utc("1969-12-31T23:59:59Z"), None);
}

// spec: antigravity-usage/usage/colliding-pool-names [unit]
#[test]
fn pools_whose_names_collide_keep_a_window_each() {
    let reading = parse_usage(&json!({"groups": [{"name": "All Models", "buckets": [
        {"id": "claude-opus-4-5-thinking-max", "remaining_fraction": 0.5, "reset_time": "2030-01-01T00:00:00Z"},
        {"id": "claude-opus-4-5-thinking-low", "remaining_fraction": 0.0, "reset_time": "2030-01-02T00:00:00Z"}]}]})).unwrap();
    assert_eq!(reading.windows.len(), 2, "{:?}", reading.windows);
    assert_eq!(reading.windows.iter().filter(|window| window.exhausted).count(), 1, "only the pool with nothing left ran out: {:?}", reading.windows);
}

// spec: antigravity-usage/usage/reset-passed-has-room [unit]
#[test]
fn a_pool_whose_reset_passed_has_room_again() {
    let reading = parse_usage(&json!({"groups": [{"name": "All Models", "buckets": [
        {"id": "gemini-4-neon-high", "remaining_fraction": 0.7, "reset_time": "2030-01-01T00:00:00Z"},
        {"id": "claude-opus-max", "remaining_fraction": 0, "reset_time": "2030-01-02T00:00:00Z"}]}]})).unwrap();
    let measured = crate::usage::record(None, Provider::Antigravity, &AccountId::default_account(), &reading, 0, "2026-11-22");
    let after_gemini_reset = parse_utc("2030-01-01T12:00:00Z").unwrap();
    assert!(!measured.plan_exhausted(after_gemini_reset), "Gemini's pool reset, so the account has room even with Claude's spent");
    let spent = parse_usage(&json!({"groups": [{"name": "All Models", "buckets": [
        {"id": "gemini-4-neon-high", "remaining_fraction": 0, "reset_time": "2030-01-01T00:00:00Z"},
        {"id": "claude-opus-max", "remaining_fraction": 0, "reset_time": "2030-01-02T00:00:00Z"}]}]})).unwrap();
    let spent = crate::usage::record(None, Provider::Antigravity, &AccountId::default_account(), &spent, 0, "2026-11-22");
    assert!(spent.plan_exhausted(parse_utc("2029-12-31T12:00:00Z").unwrap()), "before any reset, every pool ran out");
    assert!(!spent.plan_exhausted(after_gemini_reset), "once Gemini's pool reset, it has room again though it read nothing left");
}
