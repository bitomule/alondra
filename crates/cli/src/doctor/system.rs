// implements: worktree-volume
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use alondra_core::config::{self, Config};
use alondra_host::program_copies::{self, Copies, Places};
use alondra_host::program_update::Program;
use alondra_host::startup::Record;
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use super::Action;
use super::checks::{Served, served};
use crate::client::Client;
use crate::setup;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MacInfo {
    pub os: String,
    pub arch: String,
    pub install: String,
    pub dev_over_brew: bool,
}

/// Whether this HOME's daemon runs, read from `/daemon` and the HOME lock, never from launchctl.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DaemonState {
    Answers,
    /// It holds the HOME lock but `/daemon` does not answer.
    Silent,
    #[default]
    Stopped,
}

/// The service as launchd has it, and what `doctor --fix` would change in it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ServiceView {
    pub label: String,
    /// Its LaunchAgent is on disk.
    pub installed: bool,
    pub daemon: DaemonState,
    pub pending: bool,
    /// A daemon answers, but launchd did not start it.
    pub outside_launchd: bool,
    /// launchd has the job disabled, so it refuses to load it.
    pub disabled: bool,
    /// launchd has the job loaded.
    pub job_loaded: bool,
    /// The version `/daemon` reports, when a daemon answers.
    pub running_version: Option<String>,
    /// The version of the `alondrad` installed next to this CLI.
    pub installed_version: Option<String>,
    pub startup_item: StartupItem,
    pub others: Vec<PathBuf>,
    pub binaries: bool,
    pub bin: PathBuf,
    pub dev_over_brew: bool,
    pub repo: Option<PathBuf>,
    pub marketplace_elsewhere: Option<PathBuf>,
}

/// Whether macOS lets the service run: System Settings > General > Login Items & Extensions.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StartupItem {
    Allowed,
    Off,
    #[default]
    Unknown,
}

impl ServiceView {
    /// The version a daemon runs and the one installed, when they differ.
    pub fn version_behind(&self) -> Option<(&str, &str)> {
        match (self.running_version.as_deref(), self.installed_version.as_deref()) {
            (Some(running), Some(installed)) if running != installed => Some((running, installed)),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PluginPass {
    pub fingerprint: String,
    pub at: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TestPush {
    pub device: String,
    pub name: String,
    pub at: i64,
}

/// What doctor remembers between runs, in `doctor.json`: when the slow check of the node plugin last passed,
/// and the last test notification a device accepted.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Memory {
    #[serde(default, rename = "mods")]
    pub plugin: Option<PluginPass>,
    #[serde(default)]
    pub test_push: Option<TestPush>,
    #[serde(default)]
    pub worktrees_on_system_disk: bool,
}

/// Everything a check reads or does outside this process, so each check runs against a double.
pub trait System {
    fn home(&self) -> PathBuf;
    fn user_home(&self) -> PathBuf;
    fn config_path(&self) -> PathBuf;
    fn config_text(&self) -> Option<String>;
    fn config(&self) -> Config;
    fn options_text(&self) -> Option<String>;
    fn cwd(&self) -> PathBuf;
    /// Writes the projects folder into `options.toml`, creating the folder if missing.
    fn set_projects(&self, folder: &Path) -> Result<()>;
    fn worktree_command(&self, command: &super::worktrees::Command) -> Result<super::worktrees::Output>;
    /// Writes the worktree folder and its volume into `options.toml`.
    fn set_worktrees(&self, root: &alondra_core::options::WorktreesRoot) -> Result<()>;
    fn make_worktrees_dir(&self, path: &Path) -> Result<()>;
    fn exists(&self, path: &Path) -> bool;
    /// The `merge.alondra-ledger.driver` of the clone the command runs in, when it registers one.
    fn ledger_driver(&self) -> Option<String> {
        None
    }
    fn mac(&self) -> MacInfo;
    fn health(&self) -> Result<Value, String>;
    fn devices(&self) -> Option<Vec<Value>>;
    fn offline_audit(&self) -> Option<Result<(u64, usize), String>>;
    fn startup(&self) -> Option<Record>;
    fn service(&self) -> ServiceView;
    fn service_config(&self) -> bool;
    fn relay(&self) -> bool;
    fn apns(&self) -> Option<String>;
    fn codex_version(&self) -> Option<String> { None }
    /// What the service's `agy --version` prints; none when it has no `agy`.
    fn agy_version(&self) -> Option<String> { None }
    /// The model catalog Alondra uses on this Mac: the downloaded one, or the one inside it.
    fn model_catalog(&self) -> alondra_core::model_catalog::Catalog {
        let saved = std::fs::read(self.home().join(alondra_core::model_catalog::SAVED_FILE)).ok();
        alondra_core::model_catalog::newer_of(saved.as_deref(), alondra_core::model_catalog::shipped()).0
    }
    fn native_accounts(&self) -> Option<Value> { None }
    /// The copies of `program` in the service's PATH, the terminal's and the installers' folders.
    fn program_copies(&self, _program: Program) -> Copies { Copies::default() }
    fn claude(&self, args: &[&str], timeout: Duration) -> Option<(bool, String)>;
    fn update_claude(&self) -> alondra_host::claude_update::Outcome;
    fn signed_in(&self) -> Result<bool>;
    fn profile(&self) -> Result<Option<String>, String>;
    fn plugins(&self) -> Option<Value>;
    fn marketplace(&self) -> bool;
    fn node_plugin(&self) -> Option<PathBuf>;
    fn fingerprint(&self, dir: &Path) -> Option<String>;
    fn port_owner(&self, port: u16) -> Option<String>;
    fn log_tail(&self, lines: usize) -> Vec<String>;
    fn memory(&self) -> Memory;
    fn remember(&self, memory: &Memory);
    fn now(&self) -> i64;
    /// Applies one repair. Starting the service waits for the daemon to answer.
    fn apply(&self, action: Action) -> Result<()>;
    fn test_push(&self, device: &str) -> Result<()>;
    /// The program, marketplace and Claude profile `--fix` would install the service with.
    fn install_target(&self) -> Option<Value> {
        None
    }
}

fn codex_prints(context: &crate::claude_auth::CodexContext, executable: &Path) -> Option<String> {
    let username = alondra_host::user::effective_username()?;
    let mut command = alondra_core::codex_account::command(executable, &context.environment, &context.home, &context.path, &username, None);
    command.arg("--version");
    command_output(command.into_std(), Duration::from_secs(10)).filter(|(ok, _)| *ok).map(|(_, version)| version)
}

fn agy_prints(context: &crate::claude_auth::CodexContext, executable: &Path) -> Option<String> {
    let mut environment = context.environment.clone();
    environment.insert("PATH".into(), context.path.clone());
    let launch = alondra_core::antigravity_account::launch(&environment, &context.home, &Default::default(), None, None, false);
    let mut command = Command::new(executable);
    command.arg("--version").env_clear().envs(&launch.environment).current_dir(&context.home);
    command_output(command, Duration::from_secs(10)).filter(|(ok, _)| *ok).map(|(_, version)| version)
}

/// The copies on this Mac, each asked its version the way Alondra asks the one it uses. A copy's
/// own folder ends the PATH it runs with, for a script whose interpreter sits beside it.
struct ThisMac {
    program: Program,
    claude: crate::claude_auth::ContextEnv,
    native: crate::claude_auth::CodexContext,
}

impl program_copies::Disk for ThisMac {
    fn file(&self, path: &Path) -> Option<PathBuf> {
        program_copies::runnable(path)
    }

    fn version(&self, path: &Path) -> Option<String> {
        let beside = |service: &str| match path.parent() {
            Some(folder) => format!("{service}:{}", folder.display()),
            None => service.to_owned(),
        };
        let printed = match self.program {
            Program::ClaudeCode => {
                let context = crate::claude_auth::ContextEnv { path: beside(&self.claude.path), ..self.claude.clone() };
                let mut command = context.command_for(path).ok()?;
                command.arg("--version");
                command_output(command, Duration::from_secs(10)).filter(|(ok, _)| *ok).map(|(_, version)| version)
            }
            Program::Codex | Program::Antigravity => {
                let context = crate::claude_auth::CodexContext {
                    home: self.native.home.clone(), path: beside(&self.native.path), environment: self.native.environment.clone(),
                };
                if self.program == Program::Codex { codex_prints(&context, path) } else { agy_prints(&context, path) }
            }
        }?;
        alondra_core::codex_account::cli_version(&printed).map(|(version, _)| version.to_owned())
    }
}

pub fn command_output(mut command: Command, timeout: Duration) -> Option<(bool, String)> {
    let child = command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().ok()?;
    let pid = child.id();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(child.wait_with_output());
    });
    let Ok(Ok(out)) = rx.recv_timeout(timeout) else {
        unsafe { libc::kill(pid as i32, libc::SIGKILL) };
        return None;
    };
    let mut text = String::from_utf8_lossy(&out.stdout).to_string();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    Some((out.status.success(), text))
}

fn output(program: &str, args: &[&str], timeout: Duration) -> Option<String> {
    let mut command = Command::new(program);
    command.args(args);
    command_output(command, timeout).filter(|(ok, _)| *ok).map(|(_, t)| t)
}

/// A digest of every file under the node plugin, so a changed plugin is checked again.
pub fn fingerprint(dir: &Path) -> Option<String> {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) -> std::io::Result<()> {
        for entry in std::fs::read_dir(dir)? {
            let path = entry?.path();
            if path.is_dir() { walk(&path, out)? } else { out.push(path) }
        }
        Ok(())
    }
    let mut files = vec![];
    walk(dir, &mut files).ok()?;
    files.sort();
    let mut hash = Sha256::new();
    for file in files {
        hash.update(file.strip_prefix(dir).ok()?.to_string_lossy().as_bytes());
        hash.update([0]);
        hash.update(std::fs::read(&file).ok()?);
        hash.update([0]);
    }
    Some(hash.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// `make e2e-sandbox NEW_MAC=1` stands in for launchd and the relay account, so a development
/// build can walk a new Mac's setup without touching this Mac's service or Claude profile.
struct Sandbox {
    /// Starts or restarts this HOME's daemon.
    service: PathBuf,
    /// Enrolls this HOME with the sandbox relay.
    enroll: PathBuf,
    /// The node plugin the sandbox daemon loads.
    plugin: Option<PathBuf>,
}

impl Sandbox {
    fn from_env() -> Option<Self> {
        let var = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
        if std::env::var("ALONDRA_SANDBOX").as_deref() != Ok("1") {
            return None;
        }
        let running_from_brew = std::env::current_exe().ok().and_then(|p| p.canonicalize().ok())
            .is_some_and(|p| setup::brew_package_for_executable(&p).is_some());
        if running_from_brew {
            return None;
        }
        Some(Sandbox { service: var("ALONDRA_SANDBOX_SERVICE")?, enroll: var("ALONDRA_SANDBOX_ENROLL")?, plugin: var("ALONDRA_PLUGIN_SOURCE") })
    }

    fn run(script: &Path, home: &Path) -> Result<()> {
        let status = Command::new(script).env("ALONDRA_HOME", home).stdout(std::io::stderr()).status()
            .with_context(|| script.display().to_string())?;
        if !status.success() {
            let script = script.display();
            bail!(trf!("{script} failed", "{script} falló"));
        }
        Ok(())
    }
}

pub fn sandboxed() -> bool {
    Sandbox::from_env().is_some()
}

pub struct Real {
    env_home: PathBuf,
    home: PathBuf,
    sandbox: Option<Sandbox>,
    install: RefCell<Option<std::rc::Rc<setup::Installation>>>,
    health: RefCell<Option<Result<Value, String>>>,
    installed_version: RefCell<Option<Option<String>>>,
    startup_item: RefCell<Option<StartupItem>>,
    context: RefCell<Option<Result<crate::claude_auth::ContextEnv, String>>>,
}

impl Real {
    pub fn new() -> Self {
        let env = |k: &str| std::env::var(k).ok();
        Self {
            env_home: config::home_dir(&env),
            home: config::alondra_home(&env),
            sandbox: Sandbox::from_env(),
            install: RefCell::new(None),
            health: RefCell::new(None),
            installed_version: RefCell::new(None),
            startup_item: RefCell::new(None),
            context: RefCell::new(None),
        }
    }

    fn install(&self) -> std::rc::Rc<setup::Installation> {
        self.install.borrow_mut().get_or_insert_with(|| std::rc::Rc::new(setup::inspect())).clone()
    }

    /// The environment the daemon runs Claude with: its service file, or what setup would write.
    fn context(&self) -> Result<crate::claude_auth::ContextEnv, String> {
        if let Some(context) = self.context.borrow().as_ref() {
            return context.clone();
        }
        let label = self.config().service_label;
        let plist = self.env_home.join("Library/LaunchAgents").join(format!("{label}.plist"));
        let context = match setup::read_plist(&plist) {
            Ok(value) => {
                let vars = value.get("EnvironmentVariables").cloned().unwrap_or(Value::Null);
                serde_json::from_value(vars).map_err(|e| e.to_string())
                    .and_then(|vars| crate::claude_auth::ContextEnv::from_environment(&self.env_home, &vars).map_err(|e| e.to_string()))
            }
            Err(_) => Ok(self.install().context.clone()),
        };
        *self.context.borrow_mut() = Some(context.clone());
        context
    }

    fn forget(&self) {
        *self.install.borrow_mut() = None;
        *self.health.borrow_mut() = None;
        *self.installed_version.borrow_mut() = None;
        *self.startup_item.borrow_mut() = None;
        *self.context.borrow_mut() = None;
    }

    fn installed_version(&self) -> Option<String> {
        self.installed_version.borrow_mut().get_or_insert_with(|| crate::update::installed_version(&self.install().paths.daemon())).clone()
    }

    fn startup_item(&self, label: &str) -> StartupItem {
        *self.startup_item.borrow_mut().get_or_insert_with(|| {
            super::login_item::startup_item(&self.env_home.join("Library/LaunchAgents").join(format!("{label}.plist")))
        })
    }

    /// Returns once the daemon answers with the installed version under launchd; a daemon that
    /// answers with something else is waited for until the time runs out, then named.
    fn wait_for_daemon(&self) -> Result<()> {
        let started = Instant::now();
        let client = Client::new(Duration::from_millis(500));
        let installed = if self.sandbox.is_some() { None } else { self.installed_version() };
        let supervision = self.sandbox.is_none();
        let mut last = Served::Silent;
        while started.elapsed() < setup::service_wait() {
            if let Ok(info) = client.get::<Value>("/daemon") {
                last = served(&info, installed.as_deref(), supervision);
                if last == Served::Running {
                    return Ok(());
                }
            }
            std::thread::sleep(Duration::from_millis(500));
        }
        match last {
            Served::Silent | Served::Running => bail!(tr!("Alondra didn't start.", "Alondra no ha arrancado.")),
            Served::Version(running) => {
                let installed = installed.unwrap_or_default();
                bail!(trf!("alondrad answers with {running}, not the installed {installed}", "alondrad responde con {running}, no con la versión instalada {installed}"))
            }
            Served::OutsideLaunchd => bail!(tr!("alondrad answers, but launchd does not run it", "alondrad responde, pero no lo ejecuta launchd")),
        }
    }

    fn wait_if(&self, started: bool) -> Result<()> {
        if started { self.wait_for_daemon() } else { Ok(()) }
    }

    fn daemon_answers(&self) -> bool {
        Client::new(Duration::from_millis(500)).get::<Value>("/daemon").is_ok()
    }

    fn start_service(&self, action: Action) -> Result<()> {
        if let Some(sandbox) = &self.sandbox {
            return Sandbox::run(&sandbox.service, &self.home).and_then(|_| self.wait_for_daemon());
        }
        let install = self.install();
        match action {
            Action::ReplaceOtherService => install.retire_other_services()
                .and_then(|_| setup::inspect().install_service())
                .and_then(|started| self.wait_if(started)),
            Action::RestartService => install.restart_service().and_then(|_| self.wait_for_daemon()),
            Action::ReturnToLaunchd => install.return_to_launchd(self.config().port).and_then(|_| self.wait_for_daemon()),
            Action::RestartIntoInstalled => install.restart_into_installed(self.config().port).and_then(|_| self.wait_for_daemon()),
            Action::ReclaimHome => install.reclaim_home().and_then(|_| self.wait_for_daemon()),
            Action::EnableService => install.enable_service(),
            _ => install.install_service().and_then(|started| self.wait_if(started)),
        }
    }

    /// Restarts the daemon when it runs, so it reads what changed; a stopped one reads it on start.
    pub fn restart_if_running(&self) -> Result<()> {
        if self.daemon_answers() { self.start_service(Action::RestartService) } else { Ok(()) }
    }

    /// Installs the service under the label `config.toml` names now and retires the old one.
    pub fn relabel_service(&self) -> Result<()> {
        self.start_service(Action::ReplaceOtherService)
    }

    /// The daemon reads the relay only when it starts.
    pub fn enable_relay(&self) -> Result<()> {
        let running = self.daemon_answers();
        match &self.sandbox {
            Some(sandbox) => Sandbox::run(&sandbox.enroll, &self.home)?,
            None => {
                crate::service_setup::enroll(&self.home, false)?;
            }
        }
        if running { self.start_service(Action::RestartService) } else { Ok(()) }
    }

}

impl System for Real {
    fn codex_version(&self) -> Option<String> {
        let context = crate::claude_auth::installed_codex_context(&self.env_home).ok()?;
        codex_prints(&context, &alondra_host::user::executable(&context.path, "codex")?)
    }
    fn agy_version(&self) -> Option<String> {
        let context = crate::claude_auth::installed_codex_context(&self.env_home).ok()?;
        agy_prints(&context, &alondra_host::user::executable(&context.path, "agy")?)
    }
    fn program_copies(&self, program: Program) -> Copies {
        let Ok(context) = self.context() else { return Copies::default() };
        let places = Places {
            service: context.path.clone(),
            terminal: std::env::var("PATH").unwrap_or_default(),
            installers: if self.sandbox.is_some() { vec![] } else { program_copies::installer_folders(&self.env_home) },
        };
        let native = crate::claude_auth::installed_codex_context(&self.env_home).unwrap_or_else(|_| crate::claude_auth::CodexContext {
            home: context.home.clone(), path: context.path.clone(), environment: Default::default(),
        });
        program_copies::find(&ThisMac { program, claude: context, native }, program.command(), &places)
    }
    fn native_accounts(&self) -> Option<Value> {
        crate::provider_accounts::accounts(&Client::new(Duration::from_secs(5)))
    }

    fn home(&self) -> PathBuf {
        self.home.clone()
    }

    fn install_target(&self) -> Option<Value> {
        self.sandbox.is_none().then(|| self.install().target())
    }

    fn user_home(&self) -> PathBuf {
        self.env_home.clone()
    }

    fn config_path(&self) -> PathBuf {
        config::path_in(&self.home)
    }

    fn config_text(&self) -> Option<String> {
        std::fs::read_to_string(self.config_path()).ok()
    }

    fn config(&self) -> Config {
        Config::load().unwrap_or_else(|_| Config::defaults())
    }

    fn options_text(&self) -> Option<String> {
        std::fs::read_to_string(self.home.join(alondra_core::options::FILE_NAME)).ok()
    }

    fn cwd(&self) -> PathBuf {
        std::env::current_dir().unwrap_or_else(|_| self.env_home.clone())
    }

    fn set_projects(&self, folder: &Path) -> Result<()> {
        let file = self.home.join(alondra_core::options::FILE_NAME);
        crate::setup_projects::select(file, &self.env_home, &self.cwd(), Some(folder), true, false, &mut std::io::empty(), &mut std::io::sink())?
            .store()
            .map(|_| ())
    }

    fn worktree_command(&self, command: &super::worktrees::Command) -> Result<super::worktrees::Output> {
        use alondra_core::worktree_volume::Runner;
        if self.sandbox.is_some() {
            if command.is_inventory() {
                return Ok(super::worktrees::Output { success: true, text: r#"{"Containers":[]}"#.into() });
            }
            bail!(tr!("Volume commands are disabled in the sandbox", "Las órdenes de volúmenes están desactivadas en el sandbox"))
        }
        alondra_core::worktree_volume::Process.run(command).map_err(anyhow::Error::msg)
    }

    fn set_worktrees(&self, root: &alondra_core::options::WorktreesRoot) -> Result<()> {
        let file = self.home.join(alondra_core::options::FILE_NAME);
        let text = match std::fs::read_to_string(&file) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(error) => return Err(error.into()),
        };
        let updated = alondra_core::options::with_worktrees_root(&text, Some(root)).map_err(anyhow::Error::msg)?;
        std::fs::create_dir_all(&self.home)?;
        alondra_client_port::private_file::atomic_write(&file, updated.as_bytes())?;
        Ok(())
    }

    fn make_worktrees_dir(&self, path: &Path) -> Result<()> {
        std::fs::create_dir_all(path)?;
        Ok(())
    }

    fn exists(&self, path: &Path) -> bool {
        path.is_file()
    }

    fn ledger_driver(&self) -> Option<String> {
        let folder = self.cwd();
        output("git", &["-C", &folder.display().to_string(), "config", "--get", "merge.alondra-ledger.driver"], Duration::from_secs(5))
            .map(|line| line.trim().to_owned())
            .filter(|line| !line.is_empty())
    }

    fn mac(&self) -> MacInfo {
        let os = output("/usr/bin/sw_vers", &["-productVersion"], Duration::from_secs(5)).map(|v| format!("macOS {}", v.trim())).unwrap_or_default();
        let arch = match std::env::consts::ARCH {
            "aarch64" => "Apple Silicon".to_string(),
            other => other.to_string(),
        };
        let path = std::env::current_exe().and_then(|p| p.canonicalize()).unwrap_or_default();
        let install = match crate::version::install(&path, &self.env_home) {
            "homebrew" => "Homebrew",
            "source" => tr!("built from source", "compilado desde el código"),
            _ => tr!("development build", "build de desarrollo"),
        };
        MacInfo { os, arch, install: install.into(), dev_over_brew: self.sandbox.is_none() && self.install().dev_over_brew }
    }

    fn health(&self) -> Result<Value, String> {
        if let Some(health) = self.health.borrow().as_ref() {
            return health.clone();
        }
        let health = Client::new(Duration::from_secs(5)).get::<Value>("/daemon").map_err(|e| e.to_string());
        *self.health.borrow_mut() = Some(health.clone());
        health
    }

    fn devices(&self) -> Option<Vec<Value>> {
        Client::new(Duration::from_secs(5)).get::<Value>("/devices").ok()
            .and_then(|v| v.get("devices").and_then(Value::as_array).cloned())
    }

    fn offline_audit(&self) -> Option<Result<(u64, usize), String>> {
        crate::state::holds_event_log(&self.home).then(|| crate::state::audit(&self.home).map_err(|e| format!("{e:#}")))
    }

    fn startup(&self) -> Option<Record> {
        alondra_host::startup::read(&self.home)
    }

    fn service(&self) -> ServiceView {
        let install = self.install();
        if self.sandbox.is_some() {
            return ServiceView {
                label: "e2e sandbox".into(),
                installed: true,
                daemon: if self.health().is_ok() { DaemonState::Answers } else { DaemonState::Stopped },
                binaries: true,
                bin: install.paths.bin.clone(),
                repo: install.paths.repo.clone(),
                ..Default::default()
            };
        }
        let label = install.label.clone();
        let daemon = if self.health().is_ok() {
            DaemonState::Answers
        } else if alondra_core::home_lock::in_use(&install.paths.alondra_home).unwrap_or(true) {
            DaemonState::Silent
        } else {
            DaemonState::Stopped
        };
        let installed = install.seen.plist.is_some();
        let startup_item = if installed { self.startup_item(&label) } else { StartupItem::Unknown };
        ServiceView {
            label,
            installed,
            outside_launchd: installed && daemon == DaemonState::Answers && self.health().is_ok_and(|health| {
                health.get("supervised").and_then(Value::as_bool).map_or_else(|| !install.job_loaded(), |supervised| !supervised)
            }),
            disabled: installed && install.job_disabled(),
            job_loaded: installed && install.job_loaded(),
            running_version: self.health().ok().and_then(|health| health.get("version").and_then(Value::as_str).map(str::to_string)),
            installed_version: self.installed_version(),
            startup_item,
            daemon,
            pending: install.service_pending(),
            others: install.seen.other_services.clone(),
            binaries: install.seen.binaries,
            bin: install.paths.bin.clone(),
            dev_over_brew: install.dev_over_brew,
            repo: install.paths.repo.clone(),
            marketplace_elsewhere: install.marketplace_elsewhere(),
        }
    }

    fn service_config(&self) -> bool {
        self.home.join("service.toml").symlink_metadata().is_ok()
    }

    fn relay(&self) -> bool {
        crate::service_setup::has_relay(&self.home).unwrap_or(false)
    }

    fn apns(&self) -> Option<String> {
        std::fs::read_to_string(self.home.join("apns.json")).ok()
    }

    fn claude(&self, args: &[&str], timeout: Duration) -> Option<(bool, String)> {
        let mut command = self.context().ok()?.command().ok()?;
        command.args(args);
        command_output(command, timeout)
    }

    fn update_claude(&self) -> alondra_host::claude_update::Outcome {
        use alondra_host::claude_update::{Failure, Outcome, ProcessHost};
        let Ok(command) = self.context().and_then(|context| context.command().map_err(|e| e.to_string())) else {
            return Outcome::Failed(Failure::NoAnswer);
        };
        let environment = command.get_envs()
            .filter_map(|(key, value)| Some((key.to_string_lossy().into_owned(), value?.to_string_lossy().into_owned()))).collect();
        alondra_host::claude_update::update(&ProcessHost { launcher: command.get_program().into(), environment: Some(environment) })
    }

    fn signed_in(&self) -> Result<bool> {
        self.context().map_err(anyhow::Error::msg)?.status()
    }

    fn profile(&self) -> Result<Option<String>, String> {
        if let (Ok(config), Ok(watcher)) = (std::env::var("CLAUDE_CONFIG_DIR"), std::env::var("CLAUDE_HOME"))
            && config != watcher
        {
            return Err(tr!("CLAUDE_CONFIG_DIR and CLAUDE_HOME disagree", "CLAUDE_CONFIG_DIR y CLAUDE_HOME no coinciden").into());
        }
        self.context().map(|c| c.config_dir)
    }

    fn plugins(&self) -> Option<Value> {
        if self.sandbox.is_some() {
            return Some(Value::Array(vec![]));
        }
        self.context().ok().and_then(|c| setup::plugin_list(&c))
    }

    fn marketplace(&self) -> bool {
        if self.sandbox.is_some() {
            return true;
        }
        self.context().is_ok_and(|c| setup::has_marketplace(&c))
    }

    fn node_plugin(&self) -> Option<PathBuf> {
        if let Some(sandbox) = &self.sandbox {
            return sandbox.plugin.clone().filter(|dir| dir.join(".claude-plugin/plugin.json").is_file());
        }
        self.context().ok().and_then(|c| setup::marketplace_path(&c)).map(|root| root.join("plugin"))
            .filter(|dir| dir.join(".claude-plugin/plugin.json").is_file())
    }

    fn fingerprint(&self, dir: &Path) -> Option<String> {
        fingerprint(dir)
    }

    fn port_owner(&self, port: u16) -> Option<String> {
        let text = output("/usr/sbin/lsof", &["-nP", &format!("-iTCP:{port}"), "-sTCP:LISTEN", "-Fc"], Duration::from_secs(5))?;
        text.lines().find_map(|l| l.strip_prefix('c')).filter(|name| *name != "alondrad").map(str::to_string)
    }

    fn log_tail(&self, lines: usize) -> Vec<String> {
        alondra_core::daemon_log::tail(&self.home, lines, u64::MAX).unwrap_or_default()
    }

    fn memory(&self) -> Memory {
        std::fs::read_to_string(self.home.join("doctor.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
    }

    fn remember(&self, memory: &Memory) {
        if std::fs::create_dir_all(&self.home).is_err() { return; }
        let path = self.home.join("doctor.json");
        let tmp = path.with_extension("json.tmp");
        if let Ok(text) = serde_json::to_string_pretty(memory)
            && std::fs::write(&tmp, text).is_ok()
        {
            let _ = std::fs::rename(&tmp, &path);
        }
    }

    fn now(&self) -> i64 {
        alondra_core::now_millis()
    }

    fn apply(&self, action: Action) -> Result<()> {
        let result = match action {
            Action::EnableService if self.sandbox.is_some() => Ok(()),
            Action::InstallService | Action::ReplaceOtherService | Action::RestartService | Action::ReturnToLaunchd
            | Action::RestartIntoInstalled | Action::ReclaimHome | Action::EnableService => self.start_service(action),
            Action::PrepareIdentity => crate::service_setup::prepare_local_quietly(&self.home).map(|_| ()),
            Action::RepairPlugin if self.sandbox.is_some() => Ok(()),
            Action::RepairPlugin => self.install().repair_plugin(),
            Action::UpdateClaude => match self.update_claude() {
                alondra_host::claude_update::Outcome::Current(_) | alondra_host::claude_update::Outcome::Updated { .. } => Ok(()),
                outcome => Err(anyhow::anyhow!(super::claude_update::describe(&outcome))),
            },
            Action::EnableRelay => self.enable_relay(),
            Action::SetProjects | Action::SetWorktrees => Ok(()),
        };
        self.forget();
        result
    }

    fn test_push(&self, device: &str) -> Result<()> {
        let daemon = self.install().paths.bin.join("alondrad");
        let mut command = Command::new(&daemon);
        command.args(["--test-service-push", device]);
        match command_output(command, Duration::from_secs(60)) {
            Some((true, _)) => Ok(()),
            Some((false, text)) => bail!("{}", text.trim()),
            None => bail!(tr!("the test notification did not finish within a minute", "la notificación de prueba no terminó en un minuto")),
        }
    }
}
