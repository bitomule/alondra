use super::*;

// spec: antigravity-usage/usage/usage-read-while-nodes-run [unit]
#[test]
fn a_google_accounts_usage_is_read_again_in_the_round_after_a_node_ran_on_it() {
    use alondra_core::antigravity_account::UsageOutcome;
    let f = fixture();
    let bin = f.user_home.parent().unwrap().join("agy-bin");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::write(bin.join("agy"), "#!/bin/sh\nexit 1\n").unwrap();
    std::fs::set_permissions(bin.join("agy"), std::fs::Permissions::from_mode(0o700)).unwrap();
    let domain = Arc::new(crate::wiring::open(&f.home).unwrap());
    domain.enable_sdk(crate::sdk_backend::SdkBackend { provider: Provider::Claude, origin: None,
        node: f.claude.executable.clone(), node_sha256: String::new(), host: f.claude.executable.clone(), host_sha256: String::new(),
        native: f.claude.executable.clone(), native_sha256: String::new(), host_environment: BTreeMap::new(),
        native_environment: BTreeMap::from([("HOME".into(), f.user_home.display().to_string()), ("PATH".into(), format!("{}:/usr/bin:/bin", bin.display()))]),
        confinement: None, state_root: f.home.join("hosts"), io_timeout_seconds: 30, installed_native: false, release: crate::sdk_backend::this_release() });
    let doubles = alondra_engine_doubles::accounts::of(domain.ports());
    let mut config = AccountsConfig::fresh();
    config.connect(Provider::Antigravity);
    let config = config.changed(Provider::Antigravity, &AccountChange::Add { name: "Lab".into(), antigravity: None }).unwrap();
    std::fs::write(alondra_core::options::path_in(&f.home), config.to_toml()).unwrap();
    let (native, lab) = (AccountKey::native(Provider::Antigravity), AccountKey::new(Provider::Antigravity, AccountId::parse("lab").unwrap()));
    let lab_folder = doubles.prepare_antigravity(&f.home, &lab, &f.user_home.join(".gemini")).unwrap().unwrap();
    let usage = alondra_core::antigravity_account::parse_usage(&serde_json::json!({"groups": [{"name": "All Models", "buckets": [
        {"id": "gemini-4-neon-high", "remaining_fraction": 0.4, "reset_time": "2030-01-01T00:00:00Z"},
        {"id": "claude-opus-max", "remaining_fraction": 0.9, "reset_time": "2030-01-02T00:00:00Z"}]}]})).unwrap();
    doubles.answer_antigravity_usage(None, Ok(UsageOutcome::Read(usage.clone())));
    doubles.answer_antigravity_usage(Some(&lab_folder), Ok(UsageOutcome::Read(usage)));
    begin_initial_check(&*domain);
    assert_eq!(check_current(&*domain, &f.home), alondra_engine_ports::native_probe::Outcome::Finished);
    assert_eq!(check_current(&*domain, &f.home), alondra_engine_ports::native_probe::Outcome::Finished);
    let state = domain.read().state().clone();
    let read_at = |key: &AccountKey| state.account_usage.iter().find(|usage| usage.provider == key.provider && usage.account == key.account).and_then(alondra_core::usage::AccountUsage::measured_at).unwrap();
    let (native_read, lab_read) = (read_at(&native), read_at(&lab));
    let probes_of = |key: &AccountKey| doubles.antigravity_probes().iter().filter(|probe| {
        let home = probe.launch.environment.get("GEMINI_HOME").map(PathBuf::from);
        if key.account.is_default() { home.is_none() } else { home.as_ref() == Some(&lab_folder) }
    }).count();
    let (known, before_native, before_lab) = (state.accounts.clone(), probes_of(&native), probes_of(&lab));

    crate::antigravity_accounts::turn_ended(&f.home, &lab, lab_read - 1);
    let runtime: Arc<dyn Runtime> = domain.clone();
    let agent: alondra_domain_model::AgentId = "agent".into();
    crate::domain_transport::fixtures::working_agent_without_mod(&runtime, "agent");
    crate::domain_transport::fixtures::admitted_execution_of(&runtime, Provider::Antigravity, "task-agent", "agent", 1);
    let ended = crate::wiring::provider_reads_tests::Says(Provider::Antigravity, serde_json::json!({"method": "alondra/promptEnded"}));
    alondra_engine_ports::agent_workers::AgentProviders::add(domain.ports(), Arc::new(ended));
    assert_eq!(crate::antigravity_accounts::last_turn(&f.home, &native), None, "no node ended a prompt yet");
    std::thread::sleep(std::time::Duration::from_millis(2));
    alondra_engine_ports::sdk::SdkEngine::feed(&crate::wiring::Engine, &*domain, Provider::Antigravity, &agent, &crate::wiring::provider_reads_tests::observation());
    assert!(crate::antigravity_accounts::last_turn(&f.home, &native).is_some_and(|turn| turn > native_read), "the node's end of a prompt reaches the account it ran on");

    assert_eq!(check_current(&*domain, &f.home), alondra_engine_ports::native_probe::Outcome::Finished);
    assert_eq!(probes_of(&native) - before_native, 1, "agy -p /usage runs for the account a node ran on after its reading, in the poll of the accounts");
    let state = domain.read().state().clone();
    let read_at = |key: &AccountKey| state.account_usage.iter().find(|usage| usage.provider == key.provider && usage.account == key.account).and_then(alondra_core::usage::AccountUsage::measured_at).unwrap();
    assert!(read_at(&native) > native_read, "and its windows are recorded again");
    assert_eq!(probes_of(&lab) - before_lab, 0, "an account no node ran on since its last reading waits for its daily check");
    let poll = alondra_core::now_millis();

    let (_, again, _) = crate::antigravity_accounts::observe(&*domain, &f.home, &config, &known, poll + 10 * 60_000, true);
    assert!(again.is_empty() && probes_of(&native) - before_native == 1, "a turn already read for is not read for again");
    crate::antigravity_accounts::turn_ended(&f.home, &native, poll + 60_000);
    let (_, startup, _) = crate::antigravity_accounts::observe(&*domain, &f.home, &config, &known, poll + 20 * 60_000, false);
    assert!(startup.is_empty(), "the round after startup, which may run no agy, reads nothing");
}
