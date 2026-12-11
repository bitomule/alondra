//! Antigravity nodes as the tests here configure them: the release's Antigravity host, with the
//! fake `agy` of the host's own tests run by the pinned Node in place of Antigravity CLI.
use super::*;
use alondra_core::accounts::{AccountChange, AccountsConfig, AntigravityStatus};
use alondra_core::antigravity_account::{Access, KEY_FILE, Settings};
use alondra_core::model_selection::{AccountModelCatalog, CatalogModel, ModelKey, ModelProfile, ModelSelection, TaskSelection};

/// The model the fake agy opens its sessions on.
pub const MODEL: &str = "gemini-4-carbon";
/// A key nothing but the account's file and its agy may hold.
pub const KEY: &str = "AIza-fixture-key-never-written-elsewhere";

/// A node of `account`, signed in with `access`, whose agy follows `script` (one list of steps per
/// prompt, as `agent-host/fake-agy-acp.mjs` reads it). Returns the folder where the fake agy
/// records the messages it received and each of its starts.
pub fn configured(slice: &Slice, account: &AccountId, access: Access, script: serde_json::Value) -> PathBuf {
    configured_behaving(slice, account, access, script, &[])
}

/// `configured`, with the fake agy's `behaviour` variables (`ALONDRA_FAKE_AGY_*`) besides.
pub fn configured_behaving(slice: &Slice, account: &AccountId, access: Access, script: serde_json::Value, behaviour: &[(&str, &str)]) -> PathBuf {
    let record = slice._home.join("agy-record");
    std::fs::create_dir_all(&record).unwrap();
    let native = slice._home.join("agy");
    let quote = |path: PathBuf| format!("'{}'", path.display().to_string().replace('\'', "'\\''"));
    std::fs::write(&native, format!("#!/bin/sh\nexec {} {} \"$@\"\n", quote(runfile("FIXTURE_NODE_RUNTIME")), quote(runfile("FIXTURE_ANTIGRAVITY_NATIVE")))).unwrap();
    std::fs::set_permissions(&native, std::fs::Permissions::from_mode(0o700)).unwrap();
    let mut environment = BTreeMap::from([("ALONDRA_FAKE_AGY_RECORD".to_owned(), record.display().to_string()), ("ALONDRA_FAKE_AGY_SCRIPT".to_owned(), script.to_string())]);
    environment.extend(behaviour.iter().map(|(name, value)| ((*name).to_owned(), (*value).to_owned())));
    configured_with(slice, account, access, KEY, native, environment);
    record
}

/// A node of `account` whose host starts `native` as its agy, with `environment` besides the
/// daemon's; an account that takes a key keeps `key` in its file.
pub fn configured_with(slice: &Slice, account: &AccountId, access: Access, key: &str, native: PathBuf, environment: BTreeMap<String, String>) {
    let state = slice.domain.state().unwrap();
    let mut accounts = state.accounts.clone();
    accounts.retain(|status| !(status.provider == Provider::Antigravity && status.id == *account));
    accounts.push(alondra_core::accounts::AccountStatus {
        antigravity: Some(AntigravityStatus::of(&settings(slice, access), access.takes_key())), provider: Provider::Antigravity, id: account.clone(),
        name: "Antigravity fixture".into(), state: alondra_core::accounts::AccountState::SignedIn, native_identity: None,
        email: Some("ana@example.com".into()), plan: None, billing: access.default_billing(), sign_ins: 0, profile: None,
    });
    slice.run(&system(), "antigravity-fixture-account", Command::RecordAccounts { accounts, reserve: state.account_reserve });
    slice.run(&system(), "antigravity-fixture-catalog", Command::RecordModelCatalog { catalog: AccountModelCatalog {
        account: AccountKey::new(Provider::Antigravity, account.clone()), revision: "fixture-catalog".into(), measured_at: 1, native_default: Some(MODEL.into()),
        models: vec![CatalogModel { model: MODEL.into(), display_name: "Gemini 4 Carbon".into(), reasoning_efforts: vec!["low".into(), "medium".into(), "high".into()],
            default_reasoning_effort: Some("medium".into()), context_window: None, input_modalities: vec!["text".into()], is_default: true, hidden: false }],
    } });
    let mut config = AccountsConfig::fresh();
    config.connect(Provider::Antigravity);
    if !account.is_default() {
        config = config.changed(Provider::Antigravity, &AccountChange::Add { name: account.as_str().into(), antigravity: Some(settings(slice, access)) }).unwrap();
        let folder = alondra_core::accounts::provider_folder(&slice._home, &AccountKey::new(Provider::Antigravity, account.clone())).unwrap();
        std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&folder).unwrap();
        if access.takes_key() {
            let file = folder.join(KEY_FILE);
            std::fs::write(&file, key).unwrap();
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
        }
    }
    std::fs::write(alondra_core::options::path_in(&slice._home), config.to_toml()).unwrap();
    let skill = slice.plugin.join("skills/alondra");
    std::fs::create_dir_all(&skill).unwrap();
    std::fs::write(skill.join("SKILL.md"), "You are an Alondra task node. Follow the task request and report the public result through Alondra.").unwrap();
    let host = runfile("FIXTURE_ANTIGRAVITY_HOST");
    let mut backend = slice.backend.clone();
    backend.provider = Provider::Antigravity;
    backend.origin = None;
    backend.node = host.clone(); backend.node_sha256 = backend::digest(&host).unwrap();
    backend.host = host; backend.host_sha256 = backend.node_sha256.clone();
    backend.native = native; backend.native_sha256 = backend::digest(&backend.native).unwrap();
    backend.native_environment.extend(environment);
    std::fs::write(slice._home.join("antigravity-backend.json"), serde_json::to_vec(&backend).unwrap()).unwrap();
}

/// The settings of an account reached by `access`, with a project, a location and a credentials
/// file when it needs them: agy signs a Cloud project in only once it finds default credentials.
fn settings(slice: &Slice, access: Access) -> Settings {
    let named = |value: &str| access.takes_project().then(|| value.to_owned());
    let credentials_file = access.takes_project().then(|| {
        let file = slice._home.join("fixture-application-default-credentials");
        std::fs::write(&file, "{}").unwrap();
        file
    });
    Settings { project: named("fixture-project"), location: named("us-central1"), credentials_file, ..Settings::of(access) }
}

pub fn selection(account: &AccountId) -> TaskSelection {
    let key = ModelKey { provider: Provider::Antigravity, model: MODEL.into() };
    let mut selection = TaskSelection::automatic(ModelProfile::General);
    selection.request_model(Some(key.clone()));
    selection.effective = Some(ModelSelection { model: key, reasoning_effort: Some("high".into()), catalog_revision: "fixture-catalog".into() });
    selection.account = Some(AccountKey::new(Provider::Antigravity, account.clone()));
    // A named account here takes a key, which is paid per use: only the user's choice runs work on it.
    selection.paid_account_grant = (!account.is_default()).then(|| AccountKey::new(Provider::Antigravity, account.clone()));
    selection.native_tool_denials = Some(vec![]);
    selection
}

pub fn launch(slice: &Slice, account: &AccountId) -> Driver {
    let options = LaunchOptions { provider: Provider::Antigravity, model: Some(MODEL.into()), effort: Some("high".into()), selection: Some(selection(account)), ..LaunchOptions::default() };
    let mut driver = start(slice.domain.clone(), &slice.backend, Launch {
        task: TASK.into(), name: "Antigravity release notes".into(), directory: slice.worktree.display().to_string(),
        prompt: "Write the release notes through Antigravity".into(), plugin: slice.plugin.clone(),
        options, model: None, account: account.clone(),
    }).unwrap();
    driver.replaced_with(slice.plugin.clone());
    driver
}

/// What the fake agy recorded in `file` of `record`, complete lines only: its writer is another
/// process.
pub fn recorded(record: &Path, file: &str) -> Vec<serde_json::Value> {
    std::fs::read_to_string(record.join(file)).unwrap_or_default().split_inclusive('\n')
        .filter_map(|line| line.strip_suffix('\n')).map(|line| serde_json::from_str(line).unwrap()).collect()
}

/// Checks that the test `test` of `antigravity_tests.rs` names, with `// assumption:` comments in its
/// body, exactly the claims the fake agy recorded for it that were never measured on a real agy.
pub fn assert_assumed(record: &Path, test: &str) {
    let source = include_str!("antigravity_tests.rs");
    let body = &source[source.find(&format!("fn {test}(")).expect("the test is in antigravity_tests.rs")..];
    let body = &body[..body[1..].find("\n#[").map_or(body.len(), |at| at + 1)];
    let named: std::collections::BTreeSet<String> = body.lines().filter_map(|line| line.trim().strip_prefix("// assumption: ")).map(|claim| claim.trim().to_owned()).collect();
    let made: std::collections::BTreeSet<String> = recorded(record, "assumptions.jsonl").into_iter().filter_map(|claim| claim.as_str().map(str::to_owned)).collect();
    assert_eq!(named, made, "{test} names exactly the assumptions the fake made for it");
}

/// The requests of `method` agy received.
pub fn received(record: &Path, method: &str) -> Vec<serde_json::Value> {
    recorded(record, "messages.jsonl").into_iter().filter(|message| message["method"] == method).collect()
}

/// Steps `driver` until `done`, failing with what the task's lifecycle and agy saw when it takes
/// longer than a minute of real time: a host that never answers ends the test instead of hanging it.
pub fn drive_until(slice: &Slice, driver: &mut Driver, record: &Path, mut done: impl FnMut(&Slice, &mut Driver) -> bool) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while !done(slice, driver) {
        stuck_after(deadline, slice, record);
        if driver.pending_permits() > 0 { driver.step(&|| false).unwrap(); } else { driver.step(&|| true).unwrap(); }
    }
}

/// Observes `driver` until its turn is working, within the same minute as `drive_until`.
pub fn until_working(slice: &Slice, driver: &mut Driver, record: &Path) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while Slice::lifecycle(&*slice.domain).activity() != ActivityView::Working {
        stuck_after(deadline, slice, record);
        driver.observe_written().unwrap();
    }
}

fn stuck_after(deadline: std::time::Instant, slice: &Slice, record: &Path) {
    if std::time::Instant::now() <= deadline { return; }
    let journal: Vec<String> = slice.domain.state().unwrap().lifecycle_journal.get(&TaskId::from(TASK)).into_iter().flatten()
        .map(|record| serde_json::to_value(record).unwrap()["kind"].as_str().unwrap_or_default().to_owned()).collect();
    let methods: Vec<serde_json::Value> = recorded(record, "messages.jsonl").into_iter().map(|message| message["method"].clone()).collect();
    panic!("the node did not get there: lifecycle {journal:?}; agy received {methods:?}; starts {:?}", recorded(record, "starts.jsonl"));
}
