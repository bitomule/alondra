// implements: fake-hosts/real-hosts/no-case-of-the-removed-tests-is-lost
use super::*;

/// The turn a node ends on a Google account marks the account, so the next poll of the Mac's
/// accounts reads its usage again.
// spec: antigravity-usage/usage/usage-read-while-nodes-run [unit]
#[test]
fn a_turn_a_node_ends_marks_its_account_for_the_next_usage_poll() {
    let slice = Slice::on_the_whole_engine(&default_account(), Access::Google);
    let account = AccountKey::new(Provider::Antigravity, default_account());
    let last_turn = |slice: &Slice, account: &AccountKey| alondra_daemon_engine::antigravity_accounts::last_turn(&slice.home, account);
    let before = alondra_core::now_millis();
    assert_eq!(last_turn(&slice, &account), None);
    let mut driver = slice.launch(&default_account());
    slice.drive_until(&mut driver, |slice, _| last_turn(slice, &account).is_some());
    assert!(last_turn(&slice, &account).is_some_and(|at| at >= before), "the ended turn marked the account it ran on");
    assert_eq!(last_turn(&slice, &AccountKey::new(Provider::Claude, default_account())), None, "and no other");
    driver.stop().unwrap();
}

/// The quota of the task's model runs out during its turn: only its pool is spent.
// spec: antigravity-usage/usage/used-up-quota-holds-the-group [unit]
// spec: antigravity-usage/usage/one-spent-group-never-holds-the-account [unit]
#[test]
fn a_quota_used_up_during_a_turn_spends_only_the_pool_of_its_model() {
    use alondra_core::usage::{Share, UsageReading, WindowKind, WindowReading};
    let slice = Slice::new(&default_account(), Access::Google);
    slice.model.set_turns(Turns::QuotaSpent { resets_at: 4_102_444_800 });
    let pool = |model: &str| WindowReading { kind: WindowKind::Other(format!("{}requests:{model}", alondra_core::antigravity_account::WINDOW_PREFIX)),
        used: Share::of(0.3), resets_at: None, exhausted: false, models: vec![format!("{model}-high")] };
    let now = alondra_core::now_millis();
    slice.run(&system(), "usage", Command::RecordAccountUsage { provider: Provider::Antigravity, account: default_account(), at: now, day: "2026-12-25".into(),
        reading: UsageReading { plan: None, complete: true, windows: vec![pool(MODEL), pool("gemini-4-neon")] } });
    let mut driver = slice.launch(&default_account());
    slice.drive_until(&mut driver, |slice, _| !slice.domain.state().unwrap().claude_held().is_empty());
    let state = slice.domain.state().unwrap();
    let usage = state.account_usage.iter().find(|usage| usage.provider == Provider::Antigravity).unwrap();
    let spent: Vec<&str> = usage.windows.iter().filter(|window| window.reading.spent(now)).flat_map(|window| &window.reading.models).map(String::as_str).collect();
    assert_eq!(spent, [format!("{MODEL}-high")], "the other group keeps its room");
    assert!(!usage.plan_exhausted(now), "the account is not out of quota as a whole");
    let held = &state.claude_held()[0];
    assert_eq!((held.hold, held.pool.as_ref()), (alondra_domain_model::ProviderHold::Usage, Some(&pool(MODEL).kind)));
    assert_eq!(state.usage_resets_by_task(now), std::collections::BTreeMap::from([(TaskId::from(TASK), 4_102_444_800_000)]), "it waits for that pool's reset");
    driver.stop().unwrap();
}
