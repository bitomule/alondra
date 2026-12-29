use super::*;

// spec: antigravity-keys/key/key-goes-only-with-the-written-change [unit]
// spec: antigravity-keys/key/re-added-account-starts-without-a-key [unit]
#[test]
fn an_antigravity_key_goes_only_with_the_change_that_drops_it_and_a_re_added_account_starts_without_one() {
    use alondra_core::antigravity_account::{Access, Secret, Settings};
    use alondra_engine_ports::accounts::Accounts as _;
    let f = fixture();
    let accounts = alondra_engine_doubles::accounts::Accounts::default();
    let shared = f.user_home.join(".gemini");
    let mut fresh = AccountsConfig::fresh();
    fresh.connect(Provider::Antigravity);
    let current = fresh.changed(Provider::Antigravity, &AccountChange::Add { name: "Studio".into(), antigravity: Some(Settings::of(Access::ApiKey)) }).unwrap()
        .changed(Provider::Antigravity, &AccountChange::Add { name: "Lab".into(), antigravity: None }).unwrap();
    let (studio, lab) = (AccountKey::new(Provider::Antigravity, AccountId::parse("studio").unwrap()), AccountKey::new(Provider::Antigravity, AccountId::parse("lab").unwrap()));
    for key in [&studio, &lab] { accounts.prepare_antigravity(&f.home, key, &shared).unwrap(); }
    accounts.set_antigravity_key(&f.home, &studio, Some(&Secret::new("AIza-fixture".into()))).unwrap();
    let mut next = current.changed(Provider::Antigravity, &AccountChange::Remove { account: lab.account.clone() }).unwrap();
    next.antigravity.iter_mut().find(|account| account.id == studio.account).unwrap().access = Access::Google;

    let refused = prepare_account_changes(&accounts, &f.home, &f.user_home, None, None, &current, &next, std::slice::from_ref(&lab));
    assert!(matches!(refused, Err(Refused::InUse(_))), "an account open tasks run on stays");
    assert!(accounts.antigravity_key_set(&f.home, &studio), "a refused change keeps the key of the account it would have changed");

    let leftovers = prepare_account_changes(&accounts, &f.home, &f.user_home, None, None, &current, &next, &[]).unwrap();
    assert!(accounts.antigravity_key_set(&f.home, &studio), "the key stays until the file holds the change");
    cleanup_account_folders(&accounts, &f.home, &leftovers);
    assert!(!accounts.antigravity_key_set(&f.home, &studio), "an access that keeps no key leaves none behind");

    let without = current.changed(Provider::Antigravity, &AccountChange::Remove { account: studio.account.clone() }).unwrap();
    accounts.set_antigravity_key(&f.home, &studio, Some(&Secret::new("AIza-fixture".into()))).unwrap();
    let again = without.changed(Provider::Antigravity, &AccountChange::Add { name: "Studio".into(), antigravity: Some(Settings::of(Access::ApiKey)) }).unwrap();
    assert!(again.antigravity.iter().any(|account| account.id == studio.account), "the same name takes the same id back");
    prepare_account_changes(&accounts, &f.home, &f.user_home, None, None, &without, &again, &[]).unwrap();
    assert!(!accounts.antigravity_key_set(&f.home, &studio), "an account added again starts from an empty folder, never with the key a failed removal left");
}

/// A Gemini API key and an Agent Platform key are not the same key: an account that changes from
/// one access to the other drops its key with the change, and keeps it while its access stays.
// spec: antigravity-keys/key/access-change-drops-the-key [unit]
#[test]
fn an_antigravity_key_goes_when_the_account_moves_between_api_key_and_cloud_project() {
    use alondra_core::antigravity_account::{Access, Secret, Settings};
    use alondra_engine_ports::accounts::Accounts as _;
    let f = fixture();
    let accounts = alondra_engine_doubles::accounts::Accounts::default();
    let mut fresh = AccountsConfig::fresh();
    fresh.connect(Provider::Antigravity);
    let studio = AccountKey::new(Provider::Antigravity, AccountId::parse("studio").unwrap());
    let with = |config: &AccountsConfig, access: Access| {
        let mut config = config.clone();
        config.antigravity.iter_mut().find(|account| account.id == studio.account).unwrap().access = access;
        config
    };
    let api_key = fresh.changed(Provider::Antigravity, &AccountChange::Add { name: "Studio".into(), antigravity: Some(Settings::of(Access::ApiKey)) }).unwrap();
    accounts.prepare_antigravity(&f.home, &studio, &f.user_home.join(".gemini")).unwrap();
    for (from, to, kept) in [(Access::ApiKey, Access::CloudProject, false), (Access::CloudProject, Access::ApiKey, false), (Access::ApiKey, Access::ApiKey, true), (Access::CloudProject, Access::CloudProject, true)] {
        accounts.set_antigravity_key(&f.home, &studio, Some(&Secret::new("AIza-fixture".into()))).unwrap();
        let leftovers = prepare_account_changes(&accounts, &f.home, &f.user_home, None, None, &with(&api_key, from), &with(&api_key, to), &[]).unwrap();
        cleanup_account_folders(&accounts, &f.home, &leftovers);
        assert_eq!(accounts.antigravity_key_set(&f.home, &studio), kept, "{from:?} to {to:?}");
    }
}

/// The key is written before its change is committed; when the domain refuses the change, the
/// folder gets back what it held, so no node or check runs on a key the domain never recorded.
// spec: antigravity-keys/key/domain-refusal-rolls-back [unit]
#[test]
fn a_key_change_the_domain_refuses_leaves_the_folder_as_it_was() {
    use alondra_core::antigravity_account::{Access, Secret, Settings};
    use alondra_engine_ports::accounts::Accounts as _;
    let f = fixture();
    let domain = Arc::new(crate::wiring::open(&f.home).unwrap());
    let doubles = alondra_engine_doubles::accounts::of(domain.ports());
    let mut config = AccountsConfig::fresh();
    config.connect(Provider::Antigravity);
    let config = config.changed(Provider::Antigravity, &AccountChange::Add { name: "Studio".into(), antigravity: Some(Settings::of(Access::ApiKey)) }).unwrap();
    std::fs::write(alondra_core::options::path_in(&f.home), config.to_toml()).unwrap();
    let studio = AccountKey::new(Provider::Antigravity, AccountId::parse("studio").unwrap());
    doubles.prepare_antigravity(&f.home, &studio, &f.user_home.join(".gemini")).unwrap();
    begin_initial_check(&*domain);
    assert_eq!(check_current(&*domain, &f.home), alondra_engine_ports::native_probe::Outcome::Finished);
    let user = Actor::User { user_id: "device:test".into() };
    let key = || doubles.antigravity_key(&f.home, &studio).unwrap().map(|key| key.expose().to_owned());
    // Only the user changes an account's settings: the domain refuses the same change from the system.
    let refused = |secret: Option<&str>| set_credential_authorized(&*domain, &f.home, &Actor::System, &studio, secret.map(|secret| Secret::new(secret.into())), || Ok(()));

    assert!(matches!(refused(Some("AIza-never-recorded")), Err(ChangeRefused::Domain(_))));
    assert_eq!(key(), None, "a refused key is not left behind");
    set_credential_authorized(&*domain, &f.home, &user, &studio, Some(Secret::new("AIza-recorded".into())), || Ok(())).unwrap();
    assert_eq!(key().as_deref(), Some("AIza-recorded"));
    assert!(matches!(refused(Some("AIza-never-recorded")), Err(ChangeRefused::Domain(_))));
    assert_eq!(key().as_deref(), Some("AIza-recorded"), "a refused replacement puts the recorded key back");
    assert!(matches!(refused(None), Err(ChangeRefused::Domain(_))));
    assert_eq!(key().as_deref(), Some("AIza-recorded"), "a refused removal keeps it");
    let state = domain.read().state().clone();
    assert!(state.accounts.iter().find(|status| status.id == studio.account).unwrap().antigravity.as_ref().unwrap().key_set);
}
