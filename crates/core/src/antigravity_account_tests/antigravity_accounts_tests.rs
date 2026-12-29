use super::*;

// spec: antigravity-accounts/accounts/access-sets-its-own-environment [unit]
#[test]
fn every_launch_drops_the_inherited_credentials_and_sets_only_the_accounts_own() {
    let folder = Path::new("/Users/ana/.alondra/provider-accounts/antigravity/work");
    for access in Access::ALL {
        let takes_project = matches!(access, Access::Enterprise | Access::CloudProject);
        let settings = Settings { access, project: takes_project.then(|| "demo-project".into()), location: takes_project.then(|| "europe-west1".into()), credentials_file: None };
        for (folder, key) in [(None, None), (Some(folder), None), (Some(folder), Some("own-key"))] {
            let launch = launch(&inherited(), Path::new("/Users/ana"), &settings, folder, key, true);
            let env = &launch.environment;
            for value in ["inherited-key", "inherited-cloud-key", "/Users/ana/sa.json", "other-project", "other-quota", "us-east1", "https://example.org", "/Users/ana/elsewhere", "not-for-agy", "/Users/ana/.claude-work"] {
                assert!(!env.values().any(|set| set == value), "{access:?} inherited {value}");
            }
            assert_eq!(env["AGY_CLI_DISABLE_AUTO_UPDATE"], "1");
            assert_eq!(env["HOME"], "/Users/ana");
            assert_eq!(env["LANG"], "es_ES.UTF-8");
            assert_eq!(env.get("GEMINI_HOME").map(String::as_str), folder.and_then(Path::to_str));
            assert_eq!(launch.args.is_empty(), folder.is_none());
            let file_storage = folder.is_some() && matches!(access, Access::Google | Access::Enterprise);
            assert_eq!(env.get("AGY_ACP_FORCE_FILE_STORAGE").is_some(), file_storage, "{access:?}");
            assert_eq!(env.get("SSH_CONNECTION").map(String::as_str), file_storage.then_some("127.0.0.1 0 127.0.0.1 0"));
            assert_eq!(env.get("GEMINI_API_KEY").map(String::as_str), (access == Access::ApiKey).then_some(key).flatten());
            assert_eq!(env.get("GOOGLE_API_KEY").map(String::as_str), (access == Access::CloudProject).then_some(key).flatten());
            assert_eq!(env.get("AGY_ADC_AUTH").is_some(), access == Access::CloudProject && key.is_none());
            assert_eq!(env.get("GOOGLE_CLOUD_QUOTA_PROJECT").is_some(), takes_project, "{access:?}");
            assert_eq!(env.get("GOOGLE_CLOUD_LOCATION").is_some(), takes_project, "{access:?}");
            assert_eq!(env.get("GOOGLE_CLOUD_PROJECT").map(String::as_str), (access == Access::CloudProject).then_some("demo-project"), "{access:?}");
        }
    }
}

// spec: antigravity-accounts/accounts/service-account-file-only-with-adc [unit]
#[test]
fn a_cloud_account_names_its_service_account_file_only_with_adc() {
    let settings = Settings { access: Access::CloudProject, project: Some("demo".into()), location: None, credentials_file: Some("/Users/ana/keys/sa.json".into()) };
    let adc = launch(&BTreeMap::new(), Path::new("/Users/ana"), &settings, None, None, false);
    assert_eq!(adc.environment["GOOGLE_APPLICATION_CREDENTIALS"], "/Users/ana/keys/sa.json");
    let keyed = launch(&BTreeMap::new(), Path::new("/Users/ana"), &settings, None, Some("cloud-key"), false);
    assert!(!keyed.environment.contains_key("GOOGLE_APPLICATION_CREDENTIALS"));
    let usage = launch(&BTreeMap::new(), Path::new("/Users/ana"), &settings, Some(Path::new("/tmp/a")), None, false);
    assert!(usage.args.is_empty(), "only agy acp takes --gemini-dir");
    let acp = launch(&BTreeMap::new(), Path::new("/Users/ana"), &settings, Some(Path::new("/tmp/a")), None, true);
    assert_eq!(acp.args, ["--gemini-dir", "/tmp/a"]);
}

// spec: antigravity-accounts/accounts/sign-in-command-shown [unit]
#[test]
fn each_access_has_its_sign_in_command() {
    let google = Settings::of(Access::Google);
    assert_eq!(sign_in_command(&google, None).unwrap(), "agy acp --login");
    assert_eq!(
        sign_in_command(&google, Some("~/.alondra/provider-accounts/antigravity/work")).unwrap(),
        "GEMINI_HOME=~/.alondra/provider-accounts/antigravity/work AGY_ACP_FORCE_FILE_STORAGE=1 SSH_CONNECTION='127.0.0.1 0 127.0.0.1 0' agy acp --gemini-dir ~/.alondra/provider-accounts/antigravity/work --login"
    );
    assert!(sign_in_command(&Settings::of(Access::Enterprise), Some("/Users/ana/My Folder")).unwrap().contains("--gemini-dir '/Users/ana/My Folder' --login"));
    assert_eq!(sign_in_command(&Settings::of(Access::ApiKey), Some("/x")), None);
    let cloud = Settings { access: Access::CloudProject, project: Some("demo-project".into()), ..Settings::default() };
    assert_eq!(sign_in_command(&cloud, None).unwrap(), "gcloud auth application-default login --project demo-project");
    assert_eq!(crate::accounts::sign_in_command(Provider::Antigravity, None), "agy acp --login");
}

// spec: antigravity-accounts/accounts/settings-refuse-what-the-access-does-not-take [unit]
#[test]
fn settings_refuse_what_their_access_does_not_take() {
    assert!(Settings::of(Access::Google).check().is_ok());
    assert!(Settings { project: Some("demo".into()), ..Settings::of(Access::Google) }.check().is_err());
    assert!(Settings { project: Some("demo".into()), ..Settings::of(Access::ApiKey) }.check().is_err());
    assert!(Settings::of(Access::CloudProject).check().is_err(), "a cloud account needs its project");
    assert!(Settings { project: Some("demo; rm".into()), ..Settings::of(Access::CloudProject) }.check().is_err());
    assert!(Settings { project: Some("demo".into()), credentials_file: Some("relative.json".into()), ..Settings::of(Access::CloudProject) }.check().is_err());
    assert!(Settings { credentials_file: Some("/Users/ana/sa.json".into()), ..Settings::of(Access::Enterprise) }.check().is_err());
    assert!(Settings { project: Some("demo".into()), location: Some("global".into()), credentials_file: Some("/Users/ana/sa.json".into()), ..Settings::of(Access::CloudProject) }.check().is_ok());
}

// spec: antigravity-accounts/accounts/pay-per-use-follows-the-access [unit]
#[test]
fn billing_follows_the_access_unless_the_user_sets_it() {
    for (access, paid) in [(Access::Google, false), (Access::Enterprise, false), (Access::ApiKey, true), (Access::CloudProject, true)] {
        assert_eq!(access.default_billing() == crate::accounts::AccountBilling::PayPerUse, paid, "{access:?}");
        assert_eq!(access.reads_usage(), !paid);
    }
}

// spec: antigravity-accounts/accounts/older-options-still-read [unit]
#[test]
fn the_section_decodes_without_antigravity_and_round_trips_with_it() {
    let old: AccountsConfig = toml::from_str::<toml::Table>("[accounts]\nconnected = [\"claude\"]\n").unwrap()["accounts"].clone().try_into().unwrap();
    assert!(old.antigravity.is_empty());
    let text = "[accounts]\nconnected = [\"antigravity\"]\n\n[[accounts.antigravity]]\nid = \"cloud\"\nname = \"Cloud\"\naccess = \"cloud_project\"\nproject = \"demo-project\"\nlocation = \"europe-west1\"\ncredentials_file = \"/Users/ana/sa.json\"\n\n[[accounts.antigravity]]\nid = \"studio\"\nname = \"Studio\"\naccess = \"api_key\"\n";
    let config = crate::options::OptionsFile::parse(text).unwrap().accounts;
    config.check().unwrap();
    let cloud = &config.antigravity[0];
    assert_eq!(cloud.settings(), Settings { access: Access::CloudProject, project: Some("demo-project".into()), location: Some("europe-west1".into()), credentials_file: Some("/Users/ana/sa.json".into()) });
    assert_eq!(cloud.account().billing, crate::accounts::AccountBilling::PayPerUse);
    assert_eq!(config.accounts(Provider::Antigravity).iter().map(|account| account.id.as_str()).collect::<Vec<_>>(), ["default", "cloud", "studio"]);
    let again = crate::options::OptionsFile::parse(&config.to_toml()).unwrap().accounts;
    assert_eq!(again, config);
    assert!(crate::options::OptionsFile::parse(&text.replace("access = \"api_key\"", "access = \"api_key\"\nkey = \"secret\"")).is_err(), "a key never goes in options.toml");
}

// spec: antigravity-accounts/accounts/api-key-account-is-always-named [unit]
#[test]
fn adding_an_account_keeps_its_access_and_an_api_key_one_is_always_named() {
    let config = AccountsConfig::fresh();
    let studio = config.changed(Provider::Antigravity, &AccountChange::Add { name: "Studio".into(), antigravity: Some(Settings::of(Access::ApiKey)) }).unwrap();
    let added = studio.antigravity.iter().find(|account| account.name == "Studio").unwrap();
    assert_eq!(added.id.as_str(), "studio");
    assert_eq!(added.access, Access::ApiKey);
    assert_eq!(added.billing, None, "the billing its access implies is not written out");
    let renamed = studio.changed(Provider::Antigravity, &AccountChange::Rename { account: added.id.clone(), name: "AI Studio".into() }).unwrap();
    assert_eq!(renamed.antigravity.iter().find(|account| account.id == added.id).unwrap().settings(), Settings::of(Access::ApiKey), "a change keeps the access");
    let google = AccountsConfig::fresh().changed(Provider::Antigravity, &AccountChange::Add { name: "Personal".into(), antigravity: None }).unwrap();
    assert!(google.antigravity[0].id.is_default());
    assert!(AccountsConfig::fresh().changed(Provider::Codex, &AccountChange::Add { name: "x".into(), antigravity: Some(Settings::default()) }).is_err());
    let mut default_key = AccountsConfig::fresh();
    default_key.connect(Provider::Antigravity);
    default_key.antigravity.push(crate::accounts::AntigravityAccount::new(crate::accounts::ProviderAccount::implicit_default(), Settings::of(Access::ApiKey)));
    assert!(default_key.check().is_err(), "the default account is agy's own sign-in");
}

// spec: antigravity-accounts/accounts/named-account-has-a-private-folder [unit]
#[test]
fn a_named_account_has_a_private_folder_of_its_own() {
    let home = Path::new("/Users/ana/.alondra");
    let key = AccountKey::new(Provider::Antigravity, AccountId::parse("work").unwrap());
    assert_eq!(provider_folder(home, &key).unwrap(), home.join("provider-accounts/antigravity/work"));
    assert_eq!(provider_folder(home, &AccountKey::native(Provider::Antigravity)), None);
    assert_eq!(Provider::from_driver("antigravity-acp"), Some(Provider::Antigravity));
    assert_eq!(Provider::parse("antigravity"), Ok(Provider::Antigravity));
    assert_eq!(AccountKey::parse_wire("antigravity/work").unwrap(), key);
}

// spec: antigravity-accounts/account-check/supported-versions [unit]
#[test]
fn versions_below_the_minimum_are_refused() {
    assert_eq!(Version::parse("1.5.14\n"), Some(Version(1, 5, 14)));
    assert_eq!(Version::parse("agy version v1.5.12-beta"), Some(Version(1, 5, 12)));
    assert!(Version::parse("1.5.12").unwrap().supported());
    assert!(!Version::parse("1.1.22").unwrap().supported());
    assert!(!Version::parse("1.4.99").unwrap().supported());
    assert!(Version::parse("2.0.0").unwrap().supported());
    assert_eq!(Version::parse("no version"), None);
}

// spec: antigravity-accounts/accounts/last-account-on [unit]
#[test]
fn an_antigravity_account_stays_on_as_the_last_one_that_runs_nodes() {
    let mut alone = AccountsConfig::fresh();
    alone.connect(Provider::Antigravity);
    assert!(alone.any_enabled_globally(), "Antigravity connected alone keeps its own account on");
    let mut both = alone.clone();
    both.connect(Provider::Claude);
    assert!(both.any_enabled_globally());
    let claude_off = both.changed(Provider::Claude, &AccountChange::Disable { account: AccountId::default_account() }).unwrap();
    assert!(claude_off.any_enabled_globally(), "the Antigravity account runs nodes once the Claude one is off");
}

/// The account check and the Antigravity host accept the same agy: `fixtures/antigravity-agents.json`
/// holds the versions and names, and the host's tests read it too.
// spec: antigravity-accounts/account-check/the-check-and-the-host-accept-the-same-agy [unit]
#[test]
fn the_check_and_the_host_accept_the_same_agy() {
    let rules: serde_json::Value = serde_json::from_str(include_str!("../../fixtures/antigravity-agents.json")).unwrap();
    for agent in rules["agents"].as_array().unwrap() {
        let (version, name) = (agent["version"].as_str().unwrap(), agent["name"].as_str().unwrap());
        let read = Version::parse(version).unwrap_or_else(|| panic!("{version} is read"));
        assert_eq!(read.to_string(), agent["reads_as"].as_str().unwrap(), "{version}");
        let result = if !names_antigravity(name) { "other_agent" } else if !read.supported() { "too_old" } else { "accepted" };
        assert_eq!(result, agent["result"].as_str().unwrap(), "{version} {name}");
    }
}
