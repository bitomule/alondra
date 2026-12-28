use super::*;

// spec: antigravity-accounts/accounts/named-account-has-a-private-folder [unit]
#[test]
fn a_named_account_gets_a_private_folder_linked_to_the_users_configuration() {
    let root = Directory::new();
    let (home, gemini) = (root.join("alondra"), root.join("gemini"));
    fs::create_dir_all(gemini.join("config")).unwrap();
    fs::create_dir_all(gemini.join("skills")).unwrap();
    fs::write(gemini.join("GEMINI.md"), "rules").unwrap();
    fs::write(gemini.join("config/mcp_config.json"), "{}").unwrap();
    fs::write(gemini.join("oauth_creds.json"), "a sign-in").unwrap();
    let folder = prepare(&home, &work(), &gemini).unwrap().unwrap();
    assert_eq!(folder, home.join("provider-accounts/antigravity/work"));
    for directory in [&folder, &home.join("provider-accounts/antigravity"), &folder.join("config")] {
        assert_eq!(fs::metadata(directory).unwrap().mode() & 0o777, 0o700, "{}", directory.display());
    }
    assert_eq!(fs::read_link(folder.join("GEMINI.md")).unwrap(), gemini.join("GEMINI.md"));
    assert_eq!(fs::read_link(folder.join("skills")).unwrap(), gemini.join("skills"));
    assert_eq!(fs::read_link(folder.join("config/mcp_config.json")).unwrap(), gemini.join("config/mcp_config.json"));
    assert!(fs::symlink_metadata(folder.join("oauth_creds.json")).is_err(), "a sign-in is never shared");
    fs::write(gemini.join("AGENTS.md"), "more rules").unwrap();
    prepare(&home, &work(), &gemini).unwrap();
    assert!(fs::symlink_metadata(folder.join("AGENTS.md")).unwrap().file_type().is_symlink(), "running it again adds what the user gained");
    assert_eq!(prepare(&home, &AccountKey::native(Provider::Antigravity), &gemini).unwrap(), None, "the default account is agy's own");
    assert!(prepare(&home, &AccountKey::new(Provider::Codex, AccountId::parse("work").unwrap()), &gemini).is_err());
    remove(&home, &work()).unwrap();
    assert!(!folder.exists());
    assert!(gemini.join("GEMINI.md").exists() && gemini.join("skills").is_dir(), "removing the account never removes what its links point to");
}

// spec: antigravity-accounts/accounts/linked-account-folder-is-refused [unit]
#[test]
fn a_linked_account_folder_is_refused() {
    let root = Directory::new();
    let home = root.join("alondra");
    fs::create_dir_all(home.join("provider-accounts/antigravity")).unwrap();
    fs::create_dir_all(root.join("elsewhere")).unwrap();
    fs::set_permissions(root.join("elsewhere"), fs::Permissions::from_mode(0o700)).unwrap();
    std::os::unix::fs::symlink(root.join("elsewhere"), home.join("provider-accounts/antigravity/work")).unwrap();
    assert!(prepare(&home, &work(), &root.join("gemini")).is_err());
    assert!(set_key(&home, &work(), Some(&Secret::new("k".into()))).is_err());
    remove(&home, &work()).unwrap();
    assert!(root.join("elsewhere").is_dir(), "removing a linked folder removes the link only");
    assert!(fs::symlink_metadata(home.join("provider-accounts/antigravity/work")).is_err(), "removing the account removes the link");
}

// spec: antigravity-accounts/account-check/states-of-a-check [unit]
#[test]
fn the_check_reports_signed_out_too_old_missing_and_another_agent() {
    let fake = Fake::new();
    assert_eq!(check(&fake.probe(Access::Google, json!({"signed_in": false}), None, None)).check, Check::SignedOut);
    let old = check(&fake.probe(Access::Google, json!({"version": "1.1.22"}), None, None));
    assert_eq!((old.version, old.check), (Some(Version(1, 1, 22)), Check::Unavailable(Unavailable::TooOld)));
    assert_eq!(check(&fake.probe(Access::Google, json!({"agent": "Other Agent"}), None, None)).check, Check::Unavailable(Unavailable::OtherAgent));
    assert!(matches!(check(&fake.probe(Access::Google, json!({"agent": "antigravity-acp"}), None, None)).check, Check::SignedIn { .. }), "the check names agy by the host's rule");
    assert_eq!(check(&fake.probe(Access::Google, json!({"protocol": 2}), None, None)).check, Check::Unavailable(Unavailable::OtherAgent));
    let mut missing = fake.probe(Access::Google, json!({}), None, None);
    missing.executable = fake.root.join("not-installed");
    assert_eq!(check(&missing).check, Check::Unavailable(Unavailable::NotInstalled));
}

/// The check itself, run on an agy giving each version and name of `fixtures/antigravity-agents.json`,
/// reaches the result the host's tests reach on the same rows.
// spec: antigravity-accounts/account-check/the-check-and-the-host-accept-the-same-agy [unit]
#[test]
fn the_check_run_on_each_shared_agy_reaches_the_hosts_result() {
    let rules: Value = serde_json::from_str(include_str!("../../../core/fixtures/antigravity-agents.json")).unwrap();
    let fake = Fake::new();
    for agent in rules["agents"].as_array().unwrap() {
        let (version, name) = (agent["version"].as_str().unwrap(), agent["name"].as_str().unwrap());
        let report = check(&fake.probe(Access::Google, json!({"version": version, "agent": name}), None, None));
        assert_eq!(report.version.map(|read| read.to_string()).as_deref(), agent["reads_as"].as_str(), "{version} {name}");
        let result = match report.check {
            Check::SignedIn { .. } => "accepted",
            Check::Unavailable(Unavailable::TooOld) => "too_old",
            Check::Unavailable(Unavailable::OtherAgent) => "other_agent",
            other => panic!("{version} {name}: {other:?}"),
        };
        assert_eq!(result, agent["result"].as_str().unwrap(), "{version} {name}");
    }
}

// spec: antigravity-accounts/account-check/key-account-signs-in-with-its-own-key [unit]
// spec: antigravity-accounts/account-check/only-sign-in-required-is-signed-out [unit]
#[test]
fn a_key_account_authenticates_with_its_own_key_alone() {
    let fake = Fake::new();
    let folder = fake.root.join("account");
    let probe = fake.probe(Access::ApiKey, json!({"signed_in": false}), Some(&folder), Some("AIza-own"));
    let report = check(&probe);
    assert!(matches!(report.check, Check::SignedIn { .. }), "{:?}", report.check);
    let trace = fake.trace();
    // macOS gives every process `__CF_USER_TEXT_ENCODING`, and the fake's Python sets `LC_CTYPE`
    // itself when it starts without a locale: neither comes from the daemon.
    let set_by_the_child = ["__CF_USER_TEXT_ENCODING", "LC_CTYPE"];
    let own: Vec<String> = std::env::vars().map(|(name, _)| name)
        .filter(|name| !probe.launch.environment.contains_key(name) && !set_by_the_child.contains(&name.as_str())).collect();
    assert!(!own.is_empty(), "the test process has variables of its own that agy must not get");
    let started: Vec<_> = trace.iter().filter(|entry| entry["argv"].is_array()).collect();
    assert!(started.len() >= 2, "both --version and acp were started: {started:?}");
    for entry in started {
        let reached: Vec<_> = own.iter().filter(|name| entry["env"].get(name.as_str()).is_some()).collect();
        assert!(reached.is_empty(), "agy {} got the daemon's own {reached:?}", entry["argv"]);
    }
    let started = trace.iter().find(|entry| entry["argv"][0] == "acp").unwrap();
    assert_eq!(started["env"]["GEMINI_API_KEY"], "AIza-own");
    assert_eq!(started["env"]["GEMINI_HOME"], folder.display().to_string());
    assert_eq!(started["argv"], json!(["acp", "--gemini-dir", folder.display().to_string()]));
    assert!(!trace.iter().any(|entry| entry.to_string().contains("inherited-must-not-reach")));
    assert!(trace.iter().any(|entry| entry["method"] == "authenticate" && entry["params"]["methodId"] == "gemini-api-key"));
    assert_eq!(check(&fake.probe(Access::ApiKey, json!({"authenticate": "refuse", "signed_in": false}), Some(&folder), None)).check, Check::SignedOut);
    assert_eq!(check(&fake.probe(Access::ApiKey, json!({"authenticate": "fail", "signed_in": false}), Some(&folder), Some("AIza-own"))).check,
        Check::Unavailable(Unavailable::Failed), "only ACP's auth-required code means signed out");
}
