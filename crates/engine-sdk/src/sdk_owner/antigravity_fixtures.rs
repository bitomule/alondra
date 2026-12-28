// implements: antigravity
//! Antigravity nodes as the tests here configure them: the daemon's own owner of the node on a
//! runtime of doubles, with every Antigravity host played by the Antigravity host model of
//! `provider-antigravity`, which sends what the real host sends, as the host contract checks.
use alondra_antigravity_host_model::AntigravityModel;
use alondra_claude_host_model::ClaudeModel;
use alondra_core::accounts::{AccountChange, AccountId, AccountKey, AccountsConfig, AntigravityStatus, Provider};
use alondra_core::antigravity_account::{Access, KEY_FILE, Settings};
use alondra_core::model_selection::{AccountModelCatalog, CatalogModel, ModelKey, ModelProfile, ModelSelection, TaskSelection};
use alondra_daemon_engine_model::{LaunchOptions, LaunchPlan};
use alondra_domain::ActivityView;
use alondra_domain_model::*;
use alondra_engine_doubles::agent_host::InProcessHosts;
use alondra_engine_kernel::domain_runtime::DomainRuntime;
use alondra_engine_ports::hosts::Launch;
use alondra_engine_sdk::sdk_backend::SdkBackend;
use alondra_engine_sdk::sdk_owner::{Driver, SdkOwners as _, start};
use crate::model_fixture::{Models, model_backend, model_file};
use crate::test_support::Directory;
use std::collections::BTreeSet;
use std::os::unix::fs::{DirBuilderExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

pub const TASK: &str = "antigravity-node";
/// The model the fake agy opens its sessions on.
pub const MODEL: &str = "gemini-4-carbon";
/// A key nothing but the account's file and its agy may hold.
pub const KEY: &str = "AIza-fixture-key-never-written-elsewhere";
/// The guide Alondra ships to its nodes, which each node here gets as its instructions.
pub const NODE_GUIDE: &str = include_str!("../../../../plugin/skills/alondra/SKILL.md");
pub const INPUT: &str = "Write the release notes through Antigravity";

/// A daemon with one task, whose Antigravity hosts the model plays. Dropping it stops the owners of
/// every daemon it opened and ends every host left.
pub struct Slice {
    pub domain: Arc<DomainRuntime>,
    pub backend: SdkBackend,
    pub worktree: PathBuf,
    pub plugin: PathBuf,
    pub model: AntigravityModel,
    claude: ClaudeModel,
    pub hosts: Arc<InProcessHosts>,
    restarted: Mutex<Vec<Arc<DomainRuntime>>>,
    _state: Directory,
    pub home: Directory,
    /// The first start of agy whose Alondra tools tell the daemon they started: the first, unless
    /// the test says the organization keeps them from starting.
    pub tools_from: std::sync::atomic::AtomicUsize,
}

impl Drop for Slice {
    fn drop(&mut self) {
        self.domain.stop_sdk_owners();
        for restarted in self.restarted.lock().unwrap_or_else(std::sync::PoisonError::into_inner).iter() {
            restarted.stop_sdk_owners();
        }
        self.model.close();
        self.claude.close();
        if let Some(trouble) = self.model.trouble().filter(|_| !std::thread::panicking()) {
            panic!("the Antigravity host model: {trouble}");
        }
    }
}

pub fn system() -> Actor {
    Actor::System
}

pub fn user() -> Actor {
    Actor::User { user_id: "antigravity-user".into() }
}

pub fn envelope(state: &DomainState, id: &str, command: Command) -> CommandEnvelope {
    CommandEnvelope { protocol_version: PROTOCOL_VERSION, data_epoch: state.data_epoch.clone(), command_id: id.into(), expected_revision: state.revision, command }
}

pub fn lifecycle(domain: &dyn alondra_engine_ports::Runtime) -> alondra_domain::TaskLifecycle {
    let read = domain.read();
    replay(&TASK.into(), &read.state().lifecycle_journal.read(&TaskId::from(TASK)).unwrap()).unwrap()
}

impl Slice {
    /// A daemon whose task is configured to run on `account`, signed in with `access`.
    pub fn new(account: &AccountId, access: Access) -> Self {
        Self::with_request(account, access, "Write the release notes")
    }

    pub fn with_request(account: &AccountId, access: Access, request: &str) -> Self {
        Self::opened(crate::model_fixture::open, account, access, request)
    }

    /// On the whole engine, whose side of a node's host messages the doubles only record.
    pub fn on_the_whole_engine(account: &AccountId, access: Access) -> Self {
        Self::opened(crate::engine_fixtures::open, account, access, "Write the release notes")
    }

    fn opened(open: fn(&Path) -> anyhow::Result<DomainRuntime>, account: &AccountId, access: Access, request: &str) -> Self {
        let home = Directory::new();
        std::fs::DirBuilder::new().mode(0o700).create(&home).unwrap();
        let (worktree, plugin) = (home.join("worktree"), home.join("plugin"));
        for folder in [&worktree, &plugin] {
            std::fs::DirBuilder::new().mode(0o700).create(folder).unwrap();
        }
        let domain = Arc::new(open(&home).unwrap());
        let hosts = alondra_engine_doubles::agent_host::of(domain.ports());
        let (claude, model) = (ClaudeModel::new(&home, Arc::default()), AntigravityModel::default());
        hosts.set_serve(Models { claude: claude.clone(), #[cfg(feature = "codex")] codex: Default::default(), antigravity: model.clone() });
        let state = Directory::for_unix_socket();
        let backend = model_backend(&home, &state);
        let mut antigravity = backend.clone();
        antigravity.provider = Provider::Antigravity;
        antigravity.origin = None;
        let folder = home.join("antigravity-host");
        for (file, digest, name) in [(&mut antigravity.node, &mut antigravity.node_sha256, "node"), (&mut antigravity.host, &mut antigravity.host_sha256, "antigravity-host"), (&mut antigravity.native, &mut antigravity.native_sha256, "agy")] {
            *file = model_file(&folder, name);
            *digest = alondra_engine_sdk::sdk_backend::digest(file).unwrap();
        }
        std::fs::write(home.join("antigravity-backend.json"), serde_json::to_vec(&antigravity).unwrap()).unwrap();
        domain.enable_sdk(backend.clone());
        let slice = Self { domain, backend, worktree, plugin, model, claude, hosts, restarted: Mutex::default(), _state: state, home, tools_from: 1.into() };
        let orchestrator = Actor::Orchestrator { generation: 0 };
        slice.run(&orchestrator, "request", Command::CreateRequest { request_id: "antigravity-request".into(), body: request.into(), auto_merge: false, maintenance: false, message: false });
        slice.run(&orchestrator, "title", Command::TitleRequest { request_id: "antigravity-request".into(), title: "Release notes".into() });
        slice.run(&orchestrator, "task", Command::CreateTask {
            priority: Default::default(), plan_items: None, continues: None, task_id: TASK.into(), request_id: "antigravity-request".into(),
            title: "Write the release notes".into(), agent_id: None, review_prs: false, dependencies: BTreeSet::new(), stack: None,
            launch: Some(LaunchPlan::new("node", slice.worktree.to_str().unwrap())),
        });
        slice.configure(account, access);
        slice
    }

    pub fn run(&self, actor: &Actor, id: &str, command: Command) {
        Self::run_on(&self.domain, actor, id, command);
    }

    pub fn run_on(domain: &DomainRuntime, actor: &Actor, id: &str, command: Command) {
        let state = domain.state().unwrap();
        domain.execute_fixture(actor, envelope(&state, id, command)).unwrap();
    }

    /// The account, its model catalog, and in its folder the key of an account that takes one.
    fn configure(&self, account: &AccountId, access: Access) {
        let state = self.domain.state().unwrap();
        let mut accounts = state.accounts.clone();
        accounts.retain(|status| !(status.provider == Provider::Antigravity && status.id == *account));
        accounts.push(alondra_core::accounts::AccountStatus {
            antigravity: Some(AntigravityStatus::of(&Settings::of(access), access.takes_key())), provider: Provider::Antigravity, id: account.clone(),
            name: "Antigravity fixture".into(), state: alondra_core::accounts::AccountState::SignedIn, native_identity: None,
            email: Some("ana@example.com".into()), plan: None, billing: access.default_billing(), sign_ins: 0, profile: None,
        });
        self.run(&system(), "antigravity-account", Command::RecordAccounts { accounts, reserve: state.account_reserve });
        self.run(&system(), "antigravity-catalog", Command::RecordModelCatalog { catalog: AccountModelCatalog {
            account: AccountKey::new(Provider::Antigravity, account.clone()), revision: "fixture-catalog".into(), measured_at: 1, native_default: Some(MODEL.into()),
            models: vec![CatalogModel { model: MODEL.into(), display_name: "Gemini 4 Carbon".into(), reasoning_efforts: vec!["low".into(), "medium".into(), "high".into()],
                default_reasoning_effort: Some("medium".into()), context_window: None, input_modalities: vec!["text".into()], is_default: true, hidden: false }],
        } });
        let mut config = AccountsConfig::fresh();
        config.connect(Provider::Antigravity);
        if !account.is_default() {
            config = config.changed(Provider::Antigravity, &AccountChange::Add { name: account.as_str().into(), antigravity: Some(Settings::of(access)) }).unwrap();
            let folder = self.account_folder(account);
            std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&folder).unwrap();
            if access.takes_key() {
                let file = folder.join(KEY_FILE);
                std::fs::write(&file, KEY).unwrap();
                std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
            }
        }
        std::fs::write(alondra_core::options::path_in(&self.home), config.to_toml()).unwrap();
        let skill = self.plugin.join("skills/alondra");
        std::fs::create_dir_all(&skill).unwrap();
        std::fs::write(skill.join("SKILL.md"), NODE_GUIDE).unwrap();
    }

    pub fn account_folder(&self, account: &AccountId) -> PathBuf {
        alondra_core::accounts::provider_folder(&self.home, &AccountKey::new(Provider::Antigravity, account.clone())).unwrap()
    }

    pub fn key_file(&self, account: &AccountId) -> PathBuf {
        self.account_folder(account).join(KEY_FILE)
    }

    /// Launches the task on `account`, at the model and the effort "high".
    pub fn launch(&self, account: &AccountId) -> Driver {
        let options = LaunchOptions { provider: Provider::Antigravity, model: Some(MODEL.into()), effort: Some("high".into()), selection: Some(selection(account)), ..LaunchOptions::default() };
        let mut driver = start(self.domain.clone(), &self.backend, Launch {
            task: TASK.into(), name: "Antigravity release notes".into(), directory: self.worktree.display().to_string(),
            prompt: INPUT.into(), plugin: self.plugin.clone(), options, model: None, account: account.clone(),
        }).unwrap();
        driver.replaced_with(self.plugin.clone());
        self.hear_tools(&self.domain);
        driver
    }

    /// Gives the daemon the notice Alondra's MCP server gives as agy starts it, which no server
    /// runs to give here.
    pub fn hear_tools(&self, domain: &DomainRuntime) {
        if self.model.starts().len() >= self.tools_from.load(std::sync::atomic::Ordering::SeqCst) && domain.state().unwrap().awaits_tools(&TASK.into()) {
            self.tools_started(domain);
        }
    }

    /// Alondra's MCP server of the task's agy tells the daemon it started.
    pub fn tools_started(&self, domain: &DomainRuntime) {
        let state = domain.state().unwrap();
        let generation = state.tasks[&TaskId::from(TASK)].node_tools.expect("the task waits to hear of its tools").generation;
        domain.execute_fixture(&system(), envelope(&state, &format!("tools-started-{}", state.revision), Command::RecordToolsStarted { task_id: TASK.into(), generation })).unwrap();
    }

    /// A second daemon on the same home, store and hosts, as one that started after the first.
    pub fn restart(&self) -> Arc<DomainRuntime> {
        let domain = Arc::new(crate::model_fixture::open(&self.home).unwrap());
        self.hosts.provide(domain.ports());
        domain.enable_sdk(self.backend.clone());
        self.restarted.lock().unwrap().push(Arc::clone(&domain));
        domain
    }

    /// Steps `driver` until `done`, failing with what the task's lifecycle and the hosts saw when it
    /// takes longer than a minute of real time: a host that never answers ends the test instead of
    /// hanging it.
    pub fn drive_until(&self, driver: &mut Driver, mut done: impl FnMut(&Self, &mut Driver) -> bool) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while !done(self, driver) {
            self.stuck_after(deadline);
            self.hear_tools(&self.domain);
            if driver.pending_permits() > 0 { driver.step(&|| false).unwrap(); } else { driver.step(&|| true).unwrap(); }
        }
    }

    /// Reads the host until the task's lifecycle no longer waits for it, sending what the store
    /// issues meanwhile.
    pub fn settle(&self, driver: &mut Driver) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while driver.pending_permits() > 0 || driver.waits_for_host() {
            self.stuck_after(deadline);
            self.hear_tools(&self.domain);
            if driver.pending_permits() > 0 { driver.step(&|| false).unwrap(); } else { driver.observe_written().unwrap(); }
        }
    }

    /// Reads the host until the node's turn is working.
    pub fn until_working(&self, driver: &mut Driver) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while lifecycle(&*self.domain).activity() != ActivityView::Working {
            self.stuck_after(deadline);
            driver.observe_written().unwrap();
        }
    }

    fn stuck_after(&self, deadline: std::time::Instant) {
        if std::time::Instant::now() <= deadline { return; }
        let journal: Vec<String> = self.domain.state().unwrap().lifecycle_journal.get(&TaskId::from(TASK)).into_iter().flatten()
            .map(|record| serde_json::to_value(record).unwrap()["kind"].as_str().unwrap_or_default().to_owned()).collect();
        panic!("the node did not get there: lifecycle {journal:?}; agy started {:?}; prompts {:?}; trouble {:?}", self.model.starts(), self.model.prompts(), self.model.trouble());
    }

    /// The kinds the task's lifecycle journal holds, in order.
    pub fn journal(&self) -> Vec<String> {
        self.domain.state().unwrap().lifecycle_journal.get(&TaskId::from(TASK)).into_iter().flatten()
            .map(|record| serde_json::to_value(record).unwrap()["kind"].as_str().unwrap_or_default().to_owned()).collect()
    }

    /// What the hosts reported about `agent` that the daemon handed the engine, as text.
    pub fn fed(&self, agent: &AgentId) -> Vec<String> {
        let engine = alondra_engine_doubles::sdk::Engine::of(&*self.domain);
        let script = engine.script();
        script.fed.iter().filter(|(provider, fed, _)| *provider == Provider::Antigravity && fed == agent)
            .map(|(_, _, observation)| String::from_utf8_lossy(&observation.evidence).into_owned()).collect()
    }

    /// Every regular file under `folder` but `except` that holds `secret`.
    pub fn files_holding(folder: &Path, except: &Path, secret: &str) -> Vec<PathBuf> {
        let mut holders = Vec::new();
        let mut folders = vec![folder.to_path_buf()];
        while let Some(next) = folders.pop() {
            for entry in std::fs::read_dir(&next).unwrap().filter_map(Result::ok) {
                let (path, kind) = (entry.path(), entry.file_type().unwrap());
                if kind.is_dir() { folders.push(path); }
                else if kind.is_file() && path != except && std::fs::read(&path).is_ok_and(|bytes| bytes.windows(secret.len()).any(|window| window == secret.as_bytes())) { holders.push(path); }
            }
        }
        holders
    }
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
