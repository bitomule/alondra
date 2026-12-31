use super::*;

/// A Gemini API key typed in an app reaches the account's `0600` file and that account's `agy`
/// alone: the reply, the action's receipt, the domain, every file of the test's folders
/// (Alondra's home with its journal and logs, the user's home, the hosts' state) and the
/// accounts screen hold no trace of it. One that comes through the relay waits, as a local one
/// does, for the account settings another change holds. Removing it removes the file.
// spec: antigravity-apps/apps/route-saves-the-key-to-its-file-only
// spec: antigravity-apps/apps/route-removes-the-key
// spec: antigravity-apps/apps/route-refuses-a-key-for-the-default-account
// spec: antigravity-keys/key-file/key-reaches-only-its-agy
// spec: antigravity-keys/key/each-change-is-the-next-generation
#[tokio::test]
async fn an_antigravity_key_goes_to_its_file_and_its_own_agy_only() {
    use std::os::unix::fs::PermissionsExt as _;
    use alondra_core::accounts::{AccountId, AccountKey, Provider};
    const SECRET: &str = "AIzaSy-never-anywhere-but-its-file-42";
    let directory = crate::test_support::Directory::new();
    let (home, user, bin) = (directory.join("alondra"), directory.join("user"), directory.join("bin"));
    for folder in [&home, &user, &bin] { std::fs::create_dir_all(folder).unwrap(); }
    std::fs::write(bin.join("agy"), "#!/bin/sh\nexit 1\n").unwrap();
    std::fs::set_permissions(bin.join("agy"), std::fs::Permissions::from_mode(0o700)).unwrap();
    std::fs::write(alondra_core::options::path_in(&home), alondra_core::accounts::AccountsConfig::fresh().to_toml()).unwrap();
    let domain = std::sync::Arc::new(crate::engine_tests::open(&home).unwrap());
    let mut environment = crate::test_support::fixture_environment(&user);
    environment.insert("PATH".into(), format!("{}:/usr/bin:/bin", bin.display()));
    domain.enable_sdk(alondra_daemon_engine::sdk_backend::SdkBackend { provider: Provider::Claude, origin: None, native: directory.join("unused-claude"),
        node: directory.join("unused-node"), host: directory.join("unused-host"), node_sha256: String::new(), host_sha256: String::new(), native_sha256: String::new(),
        host_environment: Default::default(), native_environment: environment,
        confinement: None, state_root: directory.join("host-state"), io_timeout_seconds: 30, installed_native: false, release: alondra_daemon_engine::sdk_backend::this_release() });
    let client = crate::client_routes::Client::open(domain.clone(), &home, Default::default());
    let request = |verb: Verb, subject: &str, extra: Option<&str>, option: Option<&str>, text: Option<&str>| {
        let state = domain.state().unwrap();
        let mut request = ActionRequest { action_id: ActionId::new(verb, subject, state.revision, extra.map(Into::into)).unwrap().to_string(), option_id: option.map(Into::into),
            ..pacing_request(&state, verb, subject, "", "en") };
        request.input.text = text.map(str::to_owned);
        request
    };
    let reply = execute_action(&*domain, &client, &home, "test-device", request(Verb::ProviderConnect, "antigravity", None, None, None), None, || Ok(())).await.unwrap();
    assert_eq!(reply["outcome"], "applied", "{reply}");
    let reply = execute_action(&*domain, &client, &home, "test-device", request(Verb::AccountAdd, "antigravity", None, Some("api_key"), Some("Studio")), None, || Ok(())).await.unwrap();
    assert_eq!(reply["outcome"], "applied", "{reply}");
    let studio = AccountKey::new(Provider::Antigravity, AccountId::parse("studio").unwrap());
    let folder = alondra_core::accounts::provider_folder(&home, &studio).unwrap();
    assert!(folder.is_dir(), "the named account has its folder");

    let file = folder.join(alondra_core::antigravity_account::KEY_FILE);
    let relayed = serde_json::to_value(request(Verb::AccountCredential, "studio", Some("antigravity"), None, Some(SECRET))).unwrap();
    let held = domain.local_actions().resource(LocalActionResource::AccountSettings).write_owned().await;
    let mut sending = Box::pin(relay(&client, "phone", &relayed, ("phone", "relay-request-1", &[0; 32]), || Ok(())));
    assert!(std::future::Future::poll(sending.as_mut(), &mut std::task::Context::from_waker(std::task::Waker::noop())).is_pending());
    assert!(!file.exists(), "a key that comes through the relay waits for the account settings a local change holds");
    drop(held);
    assert_eq!(sending.await.unwrap()["body"]["outcome"], "applied");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), SECRET);
    let recorded = || domain.state().unwrap().accounts.iter().find(|account| account.provider == Provider::Antigravity && account.id == studio.account)
        .map(|status| (status.antigravity.as_ref().unwrap().key_set, status.sign_ins)).unwrap();
    assert_eq!(recorded(), (true, 1), "the first save is the credential's first generation");
    let credential = request(Verb::AccountCredential, "studio", Some("antigravity"), None, Some(SECRET));
    let response = execute(&*domain, &client, &home, "test-device", credential.clone(), None, || Ok(())).await;
    let reply: Value = serde_json::from_slice(&axum::body::to_bytes(response.into_body(), usize::MAX).await.unwrap()).unwrap();
    assert_eq!(reply["outcome"], "applied", "{reply}");
    assert!(!reply.to_string().contains(SECRET), "{reply}");
    let receipt = domain.local_actions().cached(&("test-device".into(), credential.command_id.clone())).expect("the action keeps its receipt");
    assert_eq!(receipt.digest, request_digest(&credential), "the receipt keeps a digest of the request, never the request with its key");
    assert!(!receipt.reply.to_string().contains(SECRET));
    let again = execute(&*domain, &client, &home, "test-device", credential.clone(), None, || Ok(())).await;
    let again: Value = serde_json::from_slice(&axum::body::to_bytes(again.into_body(), usize::MAX).await.unwrap()).unwrap();
    assert_eq!(again, reply, "a repeat gets the same reply from its receipt");
    let mut reused = credential.clone();
    reused.input.text = Some("AIzaSy-another-key-for-the-same-command".into());
    let reused = execute(&*domain, &client, &home, "test-device", reused, None, || Ok(())).await;
    let reused: Value = serde_json::from_slice(&axum::body::to_bytes(reused.into_body(), usize::MAX).await.unwrap()).unwrap();
    assert_eq!(reused["error"]["code"].as_str().or(reused["code"].as_str()), Some("idempotency_conflict"), "{reused}");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), SECRET);
    assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
    let state = domain.state().unwrap();
    let status = state.accounts.iter().find(|account| account.provider == Provider::Antigravity && account.id == studio.account).unwrap();
    assert!(status.antigravity.as_ref().unwrap().key_set, "the screens only learn that a key is set");
    assert_eq!(status.sign_ins, 2, "each key set is the credential's next generation");
    assert!(!serde_json::to_string(&state).unwrap().contains(SECRET), "the domain never holds the key");
    let probes = alondra_engine_doubles::accounts::of(domain.ports()).antigravity_probes();
    let with_key: Vec<_> = probes.iter().filter(|probe| probe.launch.environment.values().any(|value| value == SECRET)).collect();
    assert!(!with_key.is_empty(), "the account is checked with its key");
    assert!(with_key.iter().all(|probe| probe.launch.environment.get("GEMINI_HOME").map(std::path::PathBuf::from) == Some(folder.clone())
        && probe.launch.environment.get("GEMINI_API_KEY").map(String::as_str) == Some(SECRET)), "only its own agy gets the key");
    let screen = serde_json::to_string(&crate::accounts::read(&*domain, &home, Lang::En).body).unwrap();
    assert!(!screen.contains(SECRET), "the accounts reply never shows it");
    assert_eq!(files_holding(&home, SECRET.as_bytes()), vec![file.clone()], "no other file of Alondra's holds the key");
    assert_eq!(files_holding(&directory, SECRET.as_bytes()), vec![file.clone()], "nor the user's home, the hosts' state or any temporary folder of the test");

    let reply = execute_action(&*domain, &client, &home, "test-device", request(Verb::AccountCredential, "studio", Some("antigravity"), Some("clear"), None), None, || Ok(())).await.unwrap();
    assert_eq!(reply["outcome"], "applied", "{reply}");
    assert!(!file.exists());
    assert_eq!(recorded(), (false, 3), "the removal is the next generation too");
    let default = execute_action(&*domain, &client, &home, "test-device", request(Verb::AccountCredential, "default", Some("antigravity"), None, Some(SECRET)), None, || Ok(())).await.unwrap();
    assert_eq!(default["outcome"], "rejected", "the default account is agy's own sign-in: {default}");
    assert!(!default.to_string().contains(SECRET), "{default}");
    assert_eq!(files_holding(&home, SECRET.as_bytes()), Vec::<std::path::PathBuf>::new());
}
