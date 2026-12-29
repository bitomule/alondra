use super::*;

// spec: antigravity-accounts/account-check/startup-check-runs-no-agy [unit]
// spec: antigravity-accounts/account-check/key-account-signs-in-with-its-own-key [unit]
// spec: antigravity-accounts/account-check/key-account-without-key-starts-no-agy [unit]
// spec: antigravity-accounts/account-check/new-key-checks-again [unit]
// spec: antigravity-accounts/account-check/checked-account-is-not-checked-again [unit]
// spec: antigravity-accounts/account-check/check-now [unit]
// spec: antigravity-usage/usage/checked-account-records-its-usage [unit]
// spec: antigravity-accounts/accounts/orchestrator-never-on-antigravity [unit]
// spec: antigravity-accounts/accounts/node-runs-on-the-account-it-names [unit]
#[test]
fn antigravity_accounts_are_checked_with_their_models_and_usage_only_when_due_and_run_no_node() {
    use alondra_core::antigravity_account::{Access, Check, CheckReport, Settings, Unavailable, UsageOutcome, Version};
    use alondra_core::model_selection::{ModelProfile, TaskSelection};
    let f = fixture();
    let bin = f.user_home.parent().unwrap().join("agy-bin");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::write(bin.join("agy"), "#!/bin/sh\nexit 1\n").unwrap();
    std::fs::set_permissions(bin.join("agy"), std::fs::Permissions::from_mode(0o700)).unwrap();
    let domain = Arc::new(crate::wiring::open(&f.home).unwrap());
    domain.enable_sdk(crate::sdk_backend::SdkBackend { provider: Provider::Claude, origin: None,
        node: f.claude.executable.clone(), node_sha256: String::new(), host: f.claude.executable.clone(), host_sha256: String::new(),
        native: f.claude.executable.clone(), native_sha256: String::new(), host_environment: BTreeMap::new(),
        native_environment: BTreeMap::from([("HOME".into(), f.user_home.display().to_string()), ("PATH".into(), format!("{}:/usr/bin:/bin", bin.display())), ("GEMINI_API_KEY".into(), "AIza-inherited".into())]),
        confinement: None, state_root: f.home.join("hosts"), io_timeout_seconds: 30, installed_native: false, release: crate::sdk_backend::this_release() });
    let doubles = alondra_engine_doubles::accounts::of(domain.ports());
    let mut config = AccountsConfig::fresh();
    config.connect(Provider::Antigravity);
    let config = config.changed(Provider::Antigravity, &AccountChange::Add { name: "Studio".into(), antigravity: Some(Settings::of(Access::ApiKey)) }).unwrap();
    std::fs::write(alondra_core::options::path_in(&f.home), config.to_toml()).unwrap();
    let studio = AccountKey::new(Provider::Antigravity, AccountId::parse("studio").unwrap());
    let folder = doubles.prepare_antigravity(&f.home, &studio, &f.user_home.join(".gemini")).unwrap().unwrap();
    let usage = alondra_core::antigravity_account::parse_usage(&serde_json::json!({"groups": [{"name": "All Models", "buckets": [
        {"id": "gemini-4-neon-high", "remaining_fraction": 0.4, "reset_time": "2030-01-01T00:00:00Z"},
        {"id": "claude-opus-max", "remaining_fraction": 0, "reset_time": "2030-01-02T00:00:00Z"}]}]})).unwrap();
    doubles.answer_antigravity_usage(None, Ok(UsageOutcome::Read(usage)));

    let status = |state: &alondra_domain_model::DomainState, key: &AccountKey| state.accounts.iter().find(|status| status.provider == key.provider && status.id == key.account).cloned().unwrap();
    let studio_probes = |probes: &[alondra_core::antigravity_account::Probe]| probes.iter().filter(|probe| probe.launch.environment.get("GEMINI_HOME").map(PathBuf::from) == Some(folder.clone())).count();
    begin_initial_check(&*domain);
    assert_eq!(check_current(&*domain, &f.home), alondra_engine_ports::native_probe::Outcome::Finished);
    assert!(doubles.antigravity_probes().is_empty(), "the check after startup, which every launch waits for, runs no agy");
    assert!(require_initial_check(&*domain).is_ok(), "and lets launches go once Claude and Codex are known");
    assert_eq!(status(&domain.read().state().clone(), &studio).state, AccountState::Unchecked);
    assert_eq!(check_current(&*domain, &f.home), alondra_engine_ports::native_probe::Outcome::Finished);
    assert_eq!(status(&domain.read().state().clone(), &studio).state, AccountState::SignedOut, "an API key account with no key is signed out");
    assert_eq!(studio_probes(&doubles.antigravity_probes()), 0, "and no agy starts to learn it");
    doubles.set_antigravity_key(&f.home, &studio, Some(&alondra_core::antigravity_account::Secret::new("AIza-fixture".into()))).unwrap();
    assert_eq!(check_current(&*domain, &f.home), alondra_engine_ports::native_probe::Outcome::Finished);
    let state = domain.read().state().clone();
    let native = AccountKey::native(Provider::Antigravity);
    assert_eq!(status(&state, &native).state, AccountState::SignedIn);
    assert_eq!(status(&state, &studio).billing, AccountBilling::PayPerUse, "an API key is billed per use");
    assert!(status(&state, &studio).antigravity.unwrap().key_set, "the screens learn that a key is set");
    assert!(state.model_catalogs.iter().any(|catalog| catalog.account == native && catalog.models[0].model == "fixture-gemini"));
    let measured = state.account_usage.iter().find(|usage| usage.provider == Provider::Antigravity && usage.account.is_default()).unwrap();
    assert_eq!(measured.windows.len(), 2, "one window per pool");
    assert!(!measured.plan_exhausted(0), "a pool that ran out leaves the others working");
    assert!(!state.account_usage.iter().any(|usage| usage.provider == Provider::Antigravity && usage.account == studio.account), "an API key has no usage reading");
    assert_eq!(studio_probes(&doubles.antigravity_probes()), 1, "a new key checks the account again, which is never read for usage");
    for probe in doubles.antigravity_probes().iter().filter(|probe| probe.launch.environment.get("GEMINI_HOME").map(PathBuf::from) == Some(folder.clone())) {
        assert_eq!(probe.launch.args, ["--gemini-dir".to_owned(), folder.display().to_string()], "a named account is checked in its own folder; the system layer prepends acp");
    }
    let keys = doubles.antigravity_probes().iter().map(|probe| (probe.launch.environment.get("GEMINI_HOME").map(PathBuf::from) == Some(folder.clone()), probe.launch.environment.get("GEMINI_API_KEY").cloned())).collect::<Vec<_>>();
    assert!(keys.iter().any(|(studio, _)| !studio), "the default account was checked too");
    for (studio, key) in keys {
        assert_eq!(key.as_deref(), studio.then_some("AIza-fixture"), "a key account's agy gets its own key, and the default account's none, not even one inherited");
    }
    let mut named = TaskSelection::automatic(ModelProfile::Implementation);
    named.account = Some(studio.clone());
    named.paid_account_grant = Some(studio.clone());
    let chosen = select_for_launch(&*domain, &f.home, &named, 100).unwrap();
    assert_eq!((&chosen.account, chosen.selection.model.model.as_str()), (&studio, "fixture-gemini"), "a node runs on the Antigravity account it names");
    let automatic = select_for_launch(&*domain, &f.home, &TaskSelection::automatic(ModelProfile::Implementation), 100).unwrap();
    assert_eq!(automatic.account, native, "left to choose, the node would run on the default account");

    let started = doubles.antigravity_probes().len();
    assert_eq!(check_current(&*domain, &f.home), alondra_engine_ports::native_probe::Outcome::Finished);
    assert_eq!(doubles.antigravity_probes().len(), started, "an account checked today starts no agy again");

    crate::antigravity_accounts::forget(&f.home, &native);
    let options = alondra_core::options::path_in(&f.home);
    doubles.during_next_antigravity_check(move || {
        use std::io::Write as _;
        std::fs::OpenOptions::new().append(true).open(&options).unwrap().write_all(b"\n# concurrent settings edit\n").unwrap();
    });
    let round = |expected: alondra_engine_ports::native_probe::Outcome| {
        let before = doubles.antigravity_probes().len();
        assert_eq!(check_current(&*domain, &f.home), expected);
        doubles.antigravity_probes().len() - before
    };
    let discarded = round(alondra_engine_ports::native_probe::Outcome::Stale);
    assert!(discarded > 0, "the round the settings edit made stale checked the account");
    assert_eq!(round(alondra_engine_ports::native_probe::Outcome::Finished), discarded, "a round the domain never recorded is run again in full");
    assert_eq!(round(alondra_engine_ports::native_probe::Outcome::Finished), 0, "a recorded round is not run again");
    doubles.answer_antigravity(Some(&folder), CheckReport { version: Some(Version(1, 1, 22)), check: Check::Unavailable(Unavailable::TooOld) });
    check_now(&*domain, &f.home);
    assert!(doubles.antigravity_probes().len() > started, "asking for a check checks again");
    let state = domain.read().state().clone();
    let studio_status = status(&state, &studio);
    assert_eq!(studio_status.state, AccountState::Unavailable);
    assert_eq!(studio_status.antigravity.unwrap().unavailable, Some(Unavailable::TooOld));

    let mut pinned = TaskSelection::automatic(ModelProfile::Implementation);
    pinned.account = Some(native.clone());
    let chosen = select_for_launch(&*domain, &f.home, &pinned, 100).unwrap();
    assert_eq!((&chosen.account, chosen.selection.model.model.as_str()), (&native, "fixture-gemini"), "a node runs on the Antigravity account it names");
    let orchestrator = select_for_launch(&*domain, &f.home, &TaskSelection::automatic(ModelProfile::Orchestrator), 100).unwrap_err();
    assert_eq!(orchestrator.code, "account_unavailable", "the orchestrator never runs on Antigravity");
}
