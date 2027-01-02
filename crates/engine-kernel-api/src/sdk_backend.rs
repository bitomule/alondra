// implements: node-environment/account
//! The SDK backend names the host, the native Claude, each with its SHA256, and the exact
//! environments they get. A release runs the host it installed beside its binaries with the
//! Claude Code the user installed; a configuration file in the home replaces both (a sandbox, the
//! upgrade rehearsal). Outside a sandbox the native Claude runs as the user's own: in their real
//! HOME and with the Claude profile the daemon was set up with (`claude_account::configured_profile`),
//! so it signs in as the user does and as setup and doctor check; Seatbelt confinement stays
//! optional.
use crate::locks::Poisonable as _;
use alondra_core::accounts::AccountId;
use alondra_engine_ports::agent_host::{AgentHost, ProbeRun};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

pub const FILE: &str = "sdk-backend.json";
/// The release's host: one executable, Node and the bundle together, in `libexec/alondra/sdk`.
pub const HOST: &str = "alondra-host";
/// Setting either selects another credential namespace than the user's default profile, even when
/// it names the default folder: they come only from the profile the daemon was set up with.
const DEFAULT_PROFILE: [&str; 2] = ["CLAUDE_CONFIG_DIR", "CLAUDE_HOME"];
/// The folder whose name Claude Code keeps the sign-in under, when it is not the profile's own.
const SIGN_IN_FOLDER: &str = "CLAUDE_SECURESTORAGE_CONFIG_DIR";
/// The host's socket is `<state root>/<execution UUID>/s`, and a Unix socket path holds 103 bytes.
const SOCKET_PATH_LIMIT: usize = 103;
const EXECUTION_FOLDER: usize = "/00000000-0000-0000-0000-000000000000/s".len();
/// The only variables of the daemon's environment a node's Claude Code or Codex receives, and so
/// the only ones the host's `host.lock` stores. Anything else, a Claude session's tokens or a
/// service key the daemon was started with, stays behind: a node's agent runs commands that read
/// its environment, and the lock outlives the run. Credentials come from the user's own sign-in.
const NATIVE_ENVIRONMENT: &[&str] = &[
    "PATH", "HOME", "USER", "LOGNAME", "SHELL", "LANG", "LANGUAGE", "TMPDIR", "TERM", "COLORTERM", "NO_COLOR", "TZ",
    "HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY", "NO_PROXY", "http_proxy", "https_proxy", "all_proxy", "no_proxy",
    "SSL_CERT_FILE", "SSL_CERT_DIR", "NODE_EXTRA_CA_CERTS", "REQUESTS_CA_BUNDLE", "CURL_CA_BUNDLE",
    "SSH_AUTH_SOCK", "XDG_CONFIG_HOME", "XDG_CACHE_HOME", "XDG_DATA_HOME", "XDG_STATE_HOME",
    "GIT_SSH", "GIT_SSH_COMMAND", "GIT_ASKPASS", "GIT_CONFIG_GLOBAL", "GIT_CONFIG_SYSTEM", "GIT_EXEC_PATH",
    "GH_HOST", "GH_CONFIG_DIR", "GH_ENTERPRISE_HOST",
    "ANTHROPIC_BASE_URL", "ANTHROPIC_MODEL", "ANTHROPIC_SMALL_FAST_MODEL", "CLAUDE_CODE_USE_BEDROCK", "CLAUDE_CODE_USE_VERTEX",
    "AWS_PROFILE", "AWS_REGION", "AWS_DEFAULT_REGION", "CODEX_HOME", "OPENAI_BASE_URL", "BROWSER", "EDITOR", "DEVELOPER_DIR", "JAVA_HOME",
];

fn is_native_variable(key: &str) -> bool {
    NATIVE_ENVIRONMENT.contains(&key) || key.starts_with("LC_")
}
const VERSION_TIMEOUT: Duration = Duration::from_secs(20);

pub const NO_HOST: &str = "this Alondra has no Agent SDK host, so no task or orchestrator batch starts: reinstall Alondra (`brew reinstall alondra`)";

/// Set at startup only in a daemon that has an SDK backend: otherwise no task ever runs through the
/// SDK. The flag is raised by `announce`, before the backend is there.
#[derive(Default)]
struct Enabled(std::sync::OnceLock<(SdkBackend, std::sync::Weak<dyn alondra_engine_ports::Runtime>)>, std::sync::atomic::AtomicBool);

crate::extension!(Enabled);

/// Only a daemon whose configuration names an SDK backend calls this, once.
pub fn enable(runtime: &std::sync::Arc<dyn alondra_engine_ports::Runtime>, backend: SdkBackend) {
    let _ = alondra_engine_ports::extension::<Enabled>(&**runtime).0.set((backend, std::sync::Arc::downgrade(runtime)));
}

/// The daemon has an SDK backend and serves before it enables it: until then a task with no host
/// waits for the start to take it over, which reads what it was told meanwhile.
pub fn announce(runtime: &dyn alondra_engine_ports::Runtime) {
    alondra_engine_ports::extension::<Enabled>(runtime).1.store(true, std::sync::atomic::Ordering::SeqCst);
}

/// Whether the start of this daemon announced a backend it has not enabled yet.
pub fn still_starting(runtime: &dyn alondra_engine_ports::Runtime) -> bool {
    let enabled = alondra_engine_ports::extension::<Enabled>(runtime);
    enabled.1.load(std::sync::atomic::Ordering::SeqCst) && enabled.0.get().is_none()
}

/// The SDK backend of a runtime and the runtime its owners run on, when the daemon has one.
pub trait SdkOf {
    fn sdk(&self) -> Option<(&SdkBackend, std::sync::Arc<dyn alondra_engine_ports::Runtime>)>;
}

impl<R: alondra_engine_ports::Runtime + ?Sized> SdkOf for R {
    fn sdk(&self) -> Option<(&SdkBackend, std::sync::Arc<dyn alondra_engine_ports::Runtime>)> {
        let (backend, runtime) = alondra_engine_ports::extension::<Enabled>(self.as_runtime()).0.get()?;
        Some((backend, runtime.upgrade()?))
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SdkBackend {
    #[serde(default, skip_serializing_if = "is_claude")]
    pub provider: alondra_core::accounts::Provider,
    #[serde(skip)]
    pub origin: Option<Box<SdkBackend>>,
    pub node: PathBuf,
    pub node_sha256: String,
    pub host: PathBuf,
    pub host_sha256: String,
    pub native: PathBuf,
    pub native_sha256: String,
    pub host_environment: BTreeMap<String, String>,
    pub native_environment: BTreeMap<String, String>,
    /// A Seatbelt profile the whole host runs under, Claude included.
    #[serde(default)]
    pub confinement: Option<PathBuf>,
    /// Short enough for the host's Unix socket: each execution gets a private folder in it.
    pub state_root: PathBuf,
    pub io_timeout_seconds: u64,
    /// The Claude Code the user installed, which updates itself: each host start takes it as it is
    /// then.
    #[serde(skip)]
    pub installed_native: bool,
    /// The release the hosts this daemon starts are of, as their manifest names it: the daemon's
    /// own. A scenario names an older one to play the daemon an update replaces.
    #[serde(skip, default = "this_release")]
    pub release: String,
}

pub fn this_release() -> String {
    env!("CARGO_PKG_VERSION").to_owned()
}

/// The backend a daemon runs: the configuration in `home` when there is one, else the host the
/// release of `daemon` installed with the user's own Claude Code, found on `environment`'s PATH.
pub fn resolve(home: &Path, sandbox: bool, user_home: &Path, daemon: &Path, environment: &BTreeMap<String, String>) -> Result<SdkBackend> {
    if let Some(backend) = load(home, sandbox, user_home)? {
        return Ok(backend);
    }
    ensure!(!sandbox, "a sandbox daemon runs only the SDK backend its {FILE} names");
    installed(home, user_home, daemon, environment)
}

/// The host beside `daemon`: `<keg>/libexec/alondra/sdk/alondra-host`, through Homebrew's `opt`
/// link, so the next start after an upgrade verifies the new release's host.
pub fn installed_host(daemon: &Path) -> PathBuf {
    let cli = alondra_host::brew::cli_beside(daemon);
    let bin = cli.parent().unwrap_or(Path::new("/"));
    bin.parent().unwrap_or(bin).join("libexec/alondra/sdk").join(HOST)
}

fn installed(home: &Path, user_home: &Path, daemon: &Path, environment: &BTreeMap<String, String>) -> Result<SdkBackend> {
    let host = installed_host(daemon);
    ensure!(host.is_file(), "this release's Agent SDK host is missing at {}: reinstall Alondra (`brew reinstall alondra`)", host.display());
    let mut native_environment: BTreeMap<String, String> = environment.iter()
        .filter(|(key, _)| is_native_variable(key) && !DEFAULT_PROFILE.contains(&key.as_str()))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    native_environment.insert("HOME".into(), user_home.display().to_string());
    let daemon_environment = |key: &str| if key == "ALONDRA_HOME" { Some(home.display().to_string()) } else { environment.get(key).cloned() };
    if let Some(profile) = alondra_core::claude_account::configured_profile(&daemon_environment) {
        for key in DEFAULT_PROFILE {
            native_environment.insert(key.into(), profile.display().to_string());
        }
    }
    let state_root = home.join("sdk");
    ensure!(state_root.as_os_str().len() + EXECUTION_FOLDER <= SOCKET_PATH_LIMIT,
        "{} is too long a path for the Agent SDK host's socket: move ALONDRA_HOME to a shorter one", state_root.display());
    Ok(SdkBackend {
        provider: alondra_core::accounts::Provider::Claude, origin: None,
        node: host.clone(), node_sha256: String::new(), host, host_sha256: String::new(),
        native: PathBuf::new(), native_sha256: String::new(),
        host_environment: BTreeMap::from([("PATH".into(), "/usr/bin:/bin".into())]),
        native_environment,
        confinement: None, state_root, io_timeout_seconds: 120, installed_native: true,
        release: this_release(),
    })
}

fn on_path(path: &str, name: &str) -> Option<PathBuf> {
    alondra_host::claude_update::find_on_path(path, name)
}

/// The configuration in `home`, checked: `None` without one. `user_home` is the HOME the native
/// Claude of a daemon outside a sandbox runs in, whatever the configuration leaves out.
pub fn load(home: &Path, sandbox: bool, user_home: &Path) -> Result<Option<SdkBackend>> {
    let path = home.join(FILE);
    let bytes = match std::fs::read(&path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error).with_context(|| format!("reading {}", path.display())),
    };
    let mut backend: SdkBackend = serde_json::from_slice(&bytes).with_context(|| format!("reading {}", path.display()))?;
    for (file, sha256) in [(&backend.node, &backend.node_sha256), (&backend.host, &backend.host_sha256), (&backend.native, &backend.native_sha256)] {
        ensure!(file.is_absolute(), "{} must be an absolute path", file.display());
        ensure!(digest(file)? == *sha256, "{} does not have the SHA256 {sha256} the SDK backend names", file.display());
    }
    for profile in DEFAULT_PROFILE {
        ensure!(!backend.native_environment.contains_key(profile),
            "the SDK backend's native environment sets {profile}: Claude Code runs with the user's default profile, which leaves it unset");
    }
    if !sandbox {
        let home = backend.native_environment.entry("HOME".into()).or_insert_with(|| user_home.display().to_string());
        ensure!(Path::new(home) == user_home,
            "the SDK backend's native environment sets HOME to {home}: outside a sandbox Claude Code runs in the user's HOME, {}", user_home.display());
    }
    if let Some(confinement) = &backend.confinement {
        ensure!(confinement.is_absolute(), "the SDK backend's Seatbelt profile must be an absolute path");
    }
    ensure!(backend.state_root.is_absolute(), "the SDK state root must be an absolute path");
    ensure!((1..=300).contains(&backend.io_timeout_seconds), "the SDK host's I/O timeout is 1 to 300 seconds");
    Ok(Some(backend))
}

impl SdkBackend {
    /// The SHA256 of the configuration as it runs: every artifact's digest, both environments, the
    /// confinement and the host's limits. The provider binding is named by it, so executions keep
    /// the configuration they were admitted under and a changed one binds the next ones.
    pub fn configuration_digest(&self) -> String {
        use sha2::Digest;
        let canonical = serde_json::to_vec(self).expect("the SDK backend serializes");
        sha2::Sha256::digest(canonical).iter().map(|byte| format!("{byte:02x}")).collect()
    }

    /// The backend one host starts with. The user's Claude Code is found on the PATH it runs with
    /// and taken as it is now, by its SHA256, and refused unless it is a release the SDK runs; a
    /// configuration file's native Claude is pinned and was checked when it was read. `hosts` asks
    /// the native its version.
    pub fn for_start(&self, hosts: &dyn AgentHost) -> Result<SdkBackend> {
        if !self.installed_native {
            return Ok(self.clone());
        }
        // An installed backend keeps its state in Alondra's home.
        if self.state_root.parent().is_some_and(|home| alondra_core::program_updates::being_replaced(home, self.provider)) {
            anyhow::bail!("{} is being updated: it starts again when the update ends", self.provider.display_name());
        }
        let mut backend = self.clone();
        backend.host_sha256 = installed_digest(&backend.host)?;
        backend.node_sha256 = backend.host_sha256.clone();
        let (name, missing) = native_of(backend.provider);
        backend.native = on_path(backend.native_environment.get("PATH").map(String::as_str).unwrap_or_default(), name).context(missing)?;
        backend.native_sha256 = digest(&backend.native)?;
        match backend.provider {
            alondra_core::accounts::Provider::Claude => { compatible(hosts, &backend.native, &backend.native_sha256)?; }
            alondra_core::accounts::Provider::Codex => { compatible_codex(hosts, &backend.native, &backend.native_sha256)?; }
            // The host reads agy's version from its `initialize` and refuses one too old: no second agy starts for it.
            alondra_core::accounts::Provider::Antigravity => {}
        }
        Ok(backend)
    }

    /// The release of Claude Code this backend would start now, asked once per binary.
    pub fn claude_version(&self, hosts: &dyn AgentHost) -> Result<String> {
        let text = if self.installed_native {
            let (name, missing) = native_of(self.provider);
            let native = on_path(self.native_environment.get("PATH").map(String::as_str).unwrap_or_default(), name).context(missing)?;
            compatible(hosts, &native, &digest(&native)?)?
        } else {
            compatible(hosts, &self.native, &self.native_sha256)?
        };
        Ok(text.trim().to_owned())
    }
}

impl SdkBackend {
    /// The backend an execution on `account` runs with. The default account runs with the profile
    /// the daemon was set up with, none for Claude's default one; any other runs Claude with its folder inside
    /// `home`, which Alondra made when the user added it. An account `registered` does not name,
    /// or whose folder is missing or a link, is refused: no other folder is ever handed to Claude.
    /// Claude gets the folder by its protected name, and its sign-in by the folder's own.
    pub fn for_account(&self, home: &Path, account: &AccountId, registered: &[AccountId]) -> Result<SdkBackend> {
        if account.is_default() {
            return Ok(self.clone());
        }
        ensure!(registered.contains(account), "the Claude account {account} is not one of the accounts in options.toml");
        let folder = alondra_core::accounts::folder(home, account).context("the account has no folder")?;
        let meta = std::fs::symlink_metadata(&folder).with_context(|| format!("the folder of the Claude account {account} is missing"))?;
        ensure!(meta.is_dir(), "the folder of the Claude account {account} is not a folder Alondra made");
        let mut backend = self.clone();
        let profile = match protected_name(&folder).with_context(|| format!("linking the folder of the Claude account {account}"))? {
            Some(protected) => {
                backend.native_environment.insert(SIGN_IN_FOLDER.into(), folder.display().to_string());
                protected
            }
            None => folder,
        };
        for key in DEFAULT_PROFILE {
            backend.native_environment.insert(key.into(), profile.display().to_string());
        }
        Ok(backend)
    }
}

/// `folder` named through a `.claude` link to itself, made when missing. An account's `projects`
/// links the user's `~/.claude`, and Claude Code asks the user about any command that may write
/// through a link into a protected folder unless the path it was given is protected too. `None`
/// when the account holds a `.claude` of its own.
fn protected_name(folder: &Path) -> std::io::Result<Option<PathBuf>> {
    let link = folder.join(".claude");
    match std::os::unix::fs::symlink(".", &link) {
        Ok(()) => Ok(Some(link)),
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists =>
            Ok(std::fs::read_link(&link).is_ok_and(|target| target == Path::new(".")).then_some(link)),
        Err(error) => Err(error),
    }
}

/// A holder that panics leaves it whole, so it is recovered: a memo, read or filled one entry at a
/// time.
static CHECKED: Mutex<Option<HashMap<String, String>>> = Mutex::new(None);

/// Uses the same stable file identity as launch and adoption verification.
fn installed_digest(host: &Path) -> Result<String> {
    digest(host)
}

/// The release `claude --version` names, once per binary: a Claude Code older than the one the
/// pinned SDK needs is refused with what to do.
fn compatible(hosts: &dyn AgentHost, native: &Path, sha256: &str) -> Result<String> {
    if let Some(version) = CHECKED.lock_or_recover("the checked SDK releases").as_ref().and_then(|known| known.get(sha256).cloned()) {
        return Ok(version);
    }
    let text = version_of(hosts, native)?;
    if !alondra_host::claude_code::compatible(&text) {
        bail!("Claude Code {} is older than {}, the release Alondra needs: update it with `claude update`",
            text.trim(), alondra_host::claude_code::MIN_TEXT);
    }
    CHECKED.lock_or_recover("the checked SDK releases").get_or_insert_default().insert(sha256.to_owned(), text.clone());
    Ok(text)
}

fn version_of(hosts: &dyn AgentHost, native: &Path) -> Result<String> {
    let mut command = alondra_foundation::outside::Command::new(native);
    command.arg("--version");
    let output = match hosts.run(ProbeRun { command, input: Vec::new(), timeout: Some(VERSION_TIMEOUT) }) {
        Ok(output) => output,
        Err(error) if error.kind() == std::io::ErrorKind::TimedOut =>
            bail!("Claude Code (`{} --version`) did not answer within {} s", native.display(), VERSION_TIMEOUT.as_secs()),
        Err(error) => return Err(error).with_context(|| format!("running {} --version", native.display())),
    };
    ensure!(output.success, "Claude Code (`{} --version`) failed", native.display());
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

pub fn digest(file: &Path) -> Result<String> {
    alondra_foundation::artifact_digest::digest(file)
        .with_context(|| format!("hashing {}", file.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn installed_host_digest_detects_changes_with_preserved_size_and_mtime() {
        let root = crate::test_support::Directory::new();
        std::fs::create_dir(&root).unwrap();
        let host = root.join("host");
        std::fs::write(&host, b"good").unwrap();
        let expected = installed_digest(&host).unwrap();
        let modified = std::fs::metadata(&host).unwrap().modified().unwrap();
        std::fs::write(&host, b"evil").unwrap();
        std::fs::File::options().write(true).open(&host).unwrap().set_modified(modified).unwrap();
        assert_ne!(installed_digest(&host).unwrap(), expected);
    }

    fn configuration(home: &Path, native_environment: serde_json::Value) -> serde_json::Value {
        let file = home.join("artifact");
        std::fs::write(&file, b"artifact").unwrap();
        let sha256 = digest(&file).unwrap();
        serde_json::json!({
            "node": file, "node_sha256": sha256, "host": file, "host_sha256": sha256, "native": file, "native_sha256": sha256,
            "host_environment": {}, "native_environment": native_environment,
            "state_root": home.join("state"), "io_timeout_seconds": 30,
        })
    }

    /// A backend that finds its Codex on the PATH, and hosts that answer for it without running it.
    fn codex_backend(home: &Path) -> SdkBackend {
        let mut backend: SdkBackend = serde_json::from_value(configuration(home, serde_json::json!({ "PATH": home }))).unwrap();
        backend.provider = alondra_core::accounts::Provider::Codex;
        backend.installed_native = true;
        backend
    }

    fn install_codex(home: &Path, version: &str) -> alondra_engine_doubles::agent_host::InProcessHosts {
        use std::os::unix::fs::PermissionsExt;
        let codex = home.join("codex");
        std::fs::write(&codex, format!("codex {version} of {}", home.display())).unwrap();
        std::fs::set_permissions(&codex, std::fs::Permissions::from_mode(0o755)).unwrap();
        let hosts = alondra_engine_doubles::agent_host::InProcessHosts::default();
        let printed = format!("codex-cli {version}\n").into_bytes();
        hosts.set_probe(move |_| Ok(alondra_engine_ports::agent_host::ProbeOutput { success: true, stdout: printed.clone(), stderr: Vec::new() }));
        hosts
    }

    // spec: program-updates/codex-versions/from-the-minimum-on
    #[test]
    fn a_codex_task_starts_only_from_the_minimum_release_on() {
        for (version, starts) in [("0.162.0", false), ("0.163.0-alpha.11", false), ("0.163.0", true), ("0.180.0", true), ("0.181.0-alpha.18", true), ("1.0.0", true)] {
            let home = crate::test_support::Directory::new();
            std::fs::create_dir(&home).unwrap();
            let hosts = install_codex(&home, version);
            match codex_backend(&home).for_start(&hosts) {
                Ok(_) => assert!(starts, "{version} started"),
                Err(refusal) => {
                    let refusal = format!("{refusal:#}");
                    assert!(!starts && refusal.contains(version) && refusal.contains("0.163.0"), "{version}: {refusal}");
                }
            }
        }
    }

    // spec: program-updates/installing/nothing-else-starts-it
    #[test]
    fn a_program_being_replaced_starts_no_host() {
        use alondra_core::program_updates::{Program, Record};
        let home = crate::test_support::Directory::new();
        std::fs::create_dir(&home).unwrap();
        let hosts = install_codex(&home, "0.163.0");
        let mut backend = codex_backend(&home);
        backend.state_root = home.join("sdk");
        let catalog = alondra_core::model_catalog::shipped();
        let mut record = Record::default();
        record.checked(Program::Codex, Ok("0.180.0".into()), 0);
        record.press(Program::Codex, "0.163.0", &catalog, true, 0);
        record.begin(Program::Codex, "0.163.0", &catalog, 0);
        record.save(&home).unwrap();
        assert!(format!("{:#}", backend.for_start(&hosts).unwrap_err()).contains("is being updated"));
        record.postpone(Program::Codex);
        record.save(&home).unwrap();
        backend.for_start(&hosts).expect("it starts again when nothing replaces it");
    }

    #[test]
    fn a_codex_updated_between_two_starts_is_taken_as_it_is_now() {
        let home = crate::test_support::Directory::new();
        std::fs::create_dir(&home).unwrap();
        let before = codex_backend(&home).for_start(&install_codex(&home, "0.163.0")).unwrap();
        let after = codex_backend(&home).for_start(&install_codex(&home, "0.180.0")).unwrap();
        assert_ne!(before.native_sha256, after.native_sha256);
    }

    #[test]
    fn a_daemon_without_a_configuration_builds_no_sdk_backend() {
        let home = crate::test_support::Directory::new();
        std::fs::create_dir(&home).unwrap();
        assert!(load(&home, false, &home.join("user")).unwrap().is_none(), "no configuration, no SDK backend");
        assert!(load(&home, true, &home.join("user")).unwrap().is_none(), "a sandbox without the configuration has none either");
    }

    #[test]
    fn a_daemon_outside_a_sandbox_runs_claude_in_the_users_home_with_or_without_seatbelt() {
        let home = crate::test_support::Directory::new();
        std::fs::create_dir(&home).unwrap();
        let user = home.join("user");
        std::fs::write(home.join(FILE), configuration(&home, serde_json::json!({"PATH": "/usr/bin"})).to_string()).unwrap();
        let backend = load(&home, false, &user).unwrap().expect("a production daemon admits the configuration");
        assert_eq!(backend.native_environment.get("HOME").map(String::as_str), Some(user.to_str().unwrap()), "Claude runs in the user's real HOME");
        assert!(backend.confinement.is_none(), "Seatbelt is optional");
        let mut confined = configuration(&home, serde_json::json!({"HOME": user}));
        confined["confinement"] = serde_json::json!(home.join("profile.sb"));
        std::fs::write(home.join(FILE), confined.to_string()).unwrap();
        assert!(load(&home, false, &user).unwrap().unwrap().confinement.is_some(), "and allowed");
        std::fs::write(home.join(FILE), configuration(&home, serde_json::json!({"HOME": home.join("synthetic")})).to_string()).unwrap();
        let refused = load(&home, false, &user).unwrap_err().to_string();
        assert!(refused.contains("runs in the user's HOME"), "{refused}");
        assert!(load(&home, true, &user).unwrap().is_some(), "a sandbox daemon keeps its synthetic HOME");
    }

    #[test]
    fn the_configuration_digest_changes_with_what_runs() {
        let home = crate::test_support::Directory::new();
        std::fs::create_dir(&home).unwrap();
        let user = home.join("user");
        std::fs::write(home.join(FILE), configuration(&home, serde_json::json!({})).to_string()).unwrap();
        let first = load(&home, false, &user).unwrap().unwrap();
        assert_eq!(first.configuration_digest(), load(&home, false, &user).unwrap().unwrap().configuration_digest(), "the same configuration, the same digest");
        std::fs::write(home.join(FILE), configuration(&home, serde_json::json!({"PATH": "/bin"})).to_string()).unwrap();
        assert_ne!(first.configuration_digest(), load(&home, false, &user).unwrap().unwrap().configuration_digest(), "another environment, another digest");
    }

    #[test]
    fn codex_account_binding_rejects_symbolic_managed_ancestors_and_keeps_default_native_home(){
        use alondra_core::accounts::{AccountKey,Provider,provider_folder};
        let home=crate::test_support::Directory::new();std::fs::create_dir(&home).unwrap();
        std::fs::write(home.join(FILE),configuration(&home,serde_json::json!({"HOME":home.to_str().unwrap()})).to_string()).unwrap();
        let mut backend=load(&home,true,&home).unwrap().unwrap();backend.provider=Provider::Codex;
        let account=AccountId::parse("work").unwrap();let folder=provider_folder(&home,&AccountKey::new(Provider::Codex,account.clone())).unwrap();std::fs::create_dir_all(&folder).unwrap();
        assert_eq!(backend.for_account_provider(&home,Provider::Codex,&AccountId::default_account(),&[]).unwrap().native_environment,backend.native_environment);
        assert_eq!(backend.for_account_provider(&home,Provider::Codex,&account,std::slice::from_ref(&account)).unwrap().native_environment["CODEX_HOME"],folder.display().to_string());
        for managed in [folder.parent().unwrap().to_path_buf(),folder.parent().unwrap().parent().unwrap().to_path_buf()]{
            let retained=home.join("retained-managed");std::fs::rename(&managed,&retained).unwrap();std::os::unix::fs::symlink(&retained,&managed).unwrap();
            assert!(backend.for_account_provider(&home,Provider::Codex,&account,std::slice::from_ref(&account)).unwrap_err().to_string().contains("symlink"));
            std::fs::remove_file(&managed).unwrap();std::fs::rename(&retained,&managed).unwrap();
        }
    }

    #[test]
    fn a_selected_codex_backend_is_idempotent_and_returns_to_its_claude_launcher() {
        use alondra_core::accounts::Provider;
        let home = crate::test_support::Directory::new();
        std::fs::create_dir(&home).unwrap();
        let environment = serde_json::json!({"HOME": home.to_str().unwrap()});
        let original = configuration(&home, environment.clone());
        std::fs::write(home.join(FILE), original.to_string()).unwrap();
        let source = load(&home, true, &home).unwrap().unwrap();
        let mut codex = configuration(&home, environment);
        let native = home.join("codex-native");
        std::fs::write(&native, "must never execute during backend selection").unwrap();
        codex["native"] = serde_json::json!(native);
        codex["native_sha256"] = serde_json::json!(digest(&native).unwrap());
        codex["state_root"] = serde_json::json!(home.join("codex"));
        std::fs::write(home.join("codex-backend.json"), codex.to_string()).unwrap();
        codex["native_environment"]["OPENAI_API_KEY"]=serde_json::json!("fixture-key-must-not-inherit");
        codex["native_environment"]["CODEX_ACCESS_TOKEN"]=serde_json::json!("fixture-external-token-must-not-inherit");
        codex["native_environment"]["OPENAI_IDENTITY_TOKEN_FILE"]=serde_json::json!("/fixture-only-token-source");
        std::fs::write(home.join("codex-backend.json"),codex.to_string()).unwrap();
        let selected = source.for_provider(Provider::Codex, &home).unwrap();
        assert!(!selected.native_environment.contains_key("OPENAI_API_KEY"),"runtime and no-inference probe must use the same native file/OAuth authentication context");
        assert!(!selected.native_environment.contains_key("CODEX_ACCESS_TOKEN"));assert!(!selected.native_environment.contains_key("OPENAI_IDENTITY_TOKEN_FILE"));
        assert_eq!(selected.provider, Provider::Codex);
        let mut contaminated=selected.clone();contaminated.native_environment.insert("OPENAI_API_KEY".into(),"fixture-key-must-not-inherit".into());
        let again = contaminated.for_provider(Provider::Codex, &home).unwrap();
        assert!(!again.native_environment.contains_key("OPENAI_API_KEY"));
        assert_eq!(again.configuration_digest(), selected.configuration_digest());
        assert_eq!(again.native, native);
        let claude = selected.for_provider(Provider::Claude, &home).unwrap();
        assert_eq!(claude.provider, Provider::Claude);
        assert_eq!(claude.configuration_digest(), source.configuration_digest());
        assert_eq!(claude.native, source.native);
        assert_ne!(claude.native, selected.native);
        assert!(serde_json::to_value(&source).unwrap().get("provider").is_none(), "legacy Claude configuration bytes do not acquire a provider field");
    }

    /// A Homebrew install: the keg with the daemon and its host, the `opt` link to it, and a
    /// folder on PATH whose `claude` prints `version`.
    /// The test's thread runs on a virtual clock, where the 20 s `claude --version` deadline passes
    /// only when nothing works, never because a loaded Mac was slow to start the script.
    fn virtual_time() {
        let runtime = Box::leak(Box::new(alondra_core::clock::VirtualRuntime::new(0).unwrap()));
        std::mem::forget(runtime.enter());
    }

    fn release(root: &Path, version: &str) -> (PathBuf, PathBuf) {
        virtual_time();
        let keg = root.join("Cellar/alondra/0.3.0");
        std::fs::create_dir_all(keg.join("bin")).unwrap();
        std::fs::create_dir_all(keg.join("libexec/alondra/sdk")).unwrap();
        std::fs::write(keg.join("bin/alondrad"), b"daemon").unwrap();
        std::fs::write(keg.join("libexec/alondra/sdk").join(HOST), b"host").unwrap();
        std::fs::create_dir_all(root.join("opt")).unwrap();
        std::os::unix::fs::symlink(&keg, root.join("opt/alondra")).unwrap();
        let tools = root.join("tools");
        std::fs::create_dir_all(&tools).unwrap();
        claude_code(&tools, version);
        (keg.join("bin/alondrad"), tools)
    }

    /// Hosts that answer `--version` with what the Claude Code the command names would print, read
    /// from the program `claude_code` wrote, so the test starts no process.
    fn running() -> std::sync::Arc<alondra_engine_doubles::agent_host::InProcessHosts> {
        let hosts = std::sync::Arc::new(alondra_engine_doubles::agent_host::InProcessHosts::default());
        hosts.set_probe(|run| {
            let script = std::fs::read_to_string(run.command.get_program())?;
            let printed = script.lines().find_map(|line| line.strip_prefix("echo '")?.strip_suffix('\'')).unwrap_or_default();
            Ok(alondra_engine_ports::agent_host::ProbeOutput { success: true, stdout: format!("{printed}\n").into_bytes(), stderr: Vec::new() })
        });
        hosts
    }

    #[test]
    fn the_version_of_claude_code_is_asked_through_the_hosts_of_agents() {
        use std::os::unix::fs::PermissionsExt;
        let root = crate::test_support::Directory::new();
        let home = root.join("home");
        std::fs::create_dir_all(&home).unwrap();
        let (daemon, tools) = release(&root, "2.1.321");
        let claude = tools.join("claude");
        std::fs::write(&claude, "#!/bin/sh\n# asked through the hosts\necho '2.1.321 (Claude Code)'\n").unwrap();
        std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o755)).unwrap();
        let environment = BTreeMap::from([("PATH".to_owned(), format!("{}:/usr/bin:/bin", tools.display()))]);
        let backend = resolve(&home, false, &root.join("user"), &daemon, &environment).unwrap();
        let hosts = alondra_engine_doubles::agent_host::InProcessHosts::default();
        hosts.set_probe(|_| Ok(alondra_engine_ports::agent_host::ProbeOutput { success: true, stdout: b"2.1.200 (Claude Code)\n".to_vec(), stderr: Vec::new() }));
        let refused = backend.for_start(&hosts).unwrap_err().to_string();
        assert!(refused.contains("2.1.200"), "the hosts answer the version, not a process the kernel starts: {refused}");
        let probed = hosts.probed();
        assert_eq!(probed.len(), 1, "{probed:?}");
        assert_eq!((probed[0].program.as_os_str(), probed[0].arguments.as_slice()), (claude.as_os_str(), [std::ffi::OsString::from("--version")].as_slice()));
    }

    fn claude_code(tools: &Path, version: &str) {
        use std::os::unix::fs::PermissionsExt;
        let claude = tools.join("claude");
        std::fs::write(&claude, format!("#!/bin/sh\necho '{version} (Claude Code)'\n")).unwrap();
        std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[test]
    fn a_release_without_a_configuration_runs_its_own_host_with_the_users_claude_code() {
        let root = crate::test_support::Directory::new();
        let home = root.join("home");
        std::fs::create_dir_all(&home).unwrap();
        let user = root.join("user");
        let (daemon, tools) = release(&root, "2.1.321");
        let environment = BTreeMap::from([
            ("PATH".to_owned(), format!("{}:/usr/bin:/bin", tools.display())), ("LANG".to_owned(), "es_ES.UTF-8".to_owned()),
            ("ALONDRA_PORT".to_owned(), "7777".to_owned()), ("CLAUDECODE".to_owned(), "1".to_owned()),
            ("DEVELOPER_DIR".to_owned(), "/Applications/Xcode.app".to_owned()), ("JAVA_HOME".to_owned(), "/jdk".to_owned()),
            ("LC_ALL".to_owned(), "es_ES.UTF-8".to_owned()), ("HTTPS_PROXY".to_owned(), "http://proxy:3128".to_owned()),
            ("FIRECRAWL_API_KEY".to_owned(), "secret-a".to_owned()), ("REVENUECAT_MCP_BEARER_TOKEN".to_owned(), "secret-b".to_owned()),
            ("CLAUDE_CODE_MESSAGING_TOKEN".to_owned(), "secret-c".to_owned()), ("ANTHROPIC_API_KEY".to_owned(), "secret-d".to_owned()),
        ]);
        let backend = resolve(&home, false, &user, &daemon, &environment).expect("a release runs the host it installed");
        let host = root.join("opt/alondra/libexec/alondra/sdk").join(HOST);
        assert_eq!((&backend.node, &backend.host), (&host, &host), "one executable, by the link an upgrade moves");
        assert_eq!(backend.state_root, home.join("sdk"));
        assert!(backend.confinement.is_none());
        assert!(backend.host_sha256.is_empty(), "the daemon starts without reading the host");
        let started = backend.for_start(&*running()).expect("Claude Code 2.1.321 runs the SDK");
        assert_eq!((&started.node_sha256, &started.host_sha256), (&digest(&host).unwrap(), &digest(&host).unwrap()), "a host start reads it");
        assert_eq!(started.native, tools.join("claude"), "the user's own Claude Code, found on the daemon's PATH");
        assert_eq!(started.native_sha256, digest(&tools.join("claude")).unwrap());
        assert_eq!(started.native_environment.get("HOME").map(String::as_str), Some(user.to_str().unwrap()));
        assert_eq!(started.native_environment.get("LANG").map(String::as_str), Some("es_ES.UTF-8"), "the user's environment");
        for kept in ["LC_ALL", "HTTPS_PROXY", "DEVELOPER_DIR", "JAVA_HOME"] {
            assert!(started.native_environment.contains_key(kept), "{kept} is on the allowlist");
        }
        for private in ["ALONDRA_PORT", "CLAUDE_CONFIG_DIR", "CLAUDE_HOME", "CLAUDECODE", "FIRECRAWL_API_KEY", "REVENUECAT_MCP_BEARER_TOKEN", "CLAUDE_CODE_MESSAGING_TOKEN", "ANTHROPIC_API_KEY"] {
            assert!(!started.native_environment.contains_key(private), "{private} is not the user's Claude's");
        }
        assert!(!serde_json::to_string(&started.native_environment).unwrap().contains("secret-"), "no secret reaches what the host stores");
        claude_code(&tools, "2.1.322");
        let updated = backend.for_start(&*running()).unwrap();
        assert_ne!(updated.native_sha256, started.native_sha256, "Claude Code updated itself: the next host takes the new one");
        assert_ne!(updated.configuration_digest(), started.configuration_digest(), "and binds its executions to it");
    }

    // Setup and doctor check the sign-in of the profile in the daemon's environment: nodes run with
    // that same one, also when it names the default folder, whose sign-in is another one.
    #[test]
    fn nodes_run_with_the_claude_profile_the_daemon_was_set_up_with() {
        let root = crate::test_support::Directory::new();
        let home = root.join("home");
        std::fs::create_dir_all(&home).unwrap();
        let user = root.join("user");
        let (daemon, tools) = release(&root, "2.1.321");
        let path = ("PATH".to_owned(), format!("{}:/usr/bin:/bin", tools.display()));
        let work = user.join(".claude-work").display().to_string();
        for set_up in [
            BTreeMap::from([path.clone(), ("CLAUDE_CONFIG_DIR".to_owned(), work.clone()), ("CLAUDE_HOME".to_owned(), work.clone())]),
            BTreeMap::from([path.clone(), ("CLAUDE_CONFIG_DIR".to_owned(), work.clone())]),
            BTreeMap::from([path.clone(), ("CLAUDE_HOME".to_owned(), work.clone())]),
        ] {
            let started = resolve(&home, false, &user, &daemon, &set_up).unwrap().for_start(&*running()).unwrap();
            for key in DEFAULT_PROFILE {
                assert_eq!(started.native_environment.get(key), Some(&work), "{key} with {set_up:?}");
            }
        }
        let default = resolve(&home, false, &user, &daemon, &BTreeMap::from([path])).unwrap().for_start(&*running()).unwrap();
        for key in DEFAULT_PROFILE {
            assert!(!default.native_environment.contains_key(key), "no profile set up: Claude's default one, without {key}");
        }
        let (account, registered) = (AccountId::parse("other").unwrap(), [AccountId::default_account(), AccountId::parse("other").unwrap()]);
        std::fs::create_dir_all(home.join("accounts/other")).unwrap();
        let explicit = resolve(&home, false, &user, &daemon, &BTreeMap::from([("CLAUDE_CONFIG_DIR".to_owned(), work.clone())])).unwrap();
        let other = explicit.for_account(&home, &account, &registered).unwrap();
        for key in DEFAULT_PROFILE {
            assert_eq!(other.native_environment.get(key).map(String::as_str), home.join("accounts/other/.claude").to_str(), "an added account runs only on its folder");
        }
    }

    #[test]
    fn a_daemon_started_with_an_added_accounts_folder_runs_each_account_on_its_own_profile() {
        let root = crate::test_support::Directory::new();
        let home = root.join("home");
        let folder = home.join("accounts/other");
        std::fs::create_dir_all(&folder).unwrap();
        let (daemon, tools) = release(&root, "2.1.321");
        let path = ("PATH".to_owned(), format!("{}:/usr/bin:/bin", tools.display()));
        let added = folder.display().to_string();
        let crossed = BTreeMap::from([path, ("CLAUDE_CONFIG_DIR".to_owned(), added.clone()), ("CLAUDE_HOME".to_owned(), added.clone())]);
        let backend = resolve(&home, false, &root.join("user"), &daemon, &crossed).unwrap();
        let (account, registered) = (AccountId::parse("other").unwrap(), [AccountId::default_account(), AccountId::parse("other").unwrap()]);
        let default = backend.for_account(&home, &AccountId::default_account(), &registered).unwrap();
        let other = backend.for_account(&home, &account, &registered).unwrap();
        for key in DEFAULT_PROFILE {
            assert!(!default.native_environment.contains_key(key), "the default account is the user's own profile, without {key}");
            assert_eq!(other.native_environment.get(key).map(String::as_str), folder.join(".claude").to_str(), "an added account runs on its folder");
        }
    }

    #[test]
    fn a_claude_code_the_sdk_cannot_run_keeps_hosts_from_starting_and_says_what_to_do() {
        let root = crate::test_support::Directory::new();
        let home = root.join("home");
        std::fs::create_dir_all(&home).unwrap();
        let (daemon, tools) = release(&root, "2.1.200");
        let environment = BTreeMap::from([("PATH".to_owned(), format!("{}:/usr/bin:/bin", tools.display()))]);
        let backend = resolve(&home, false, &root.join("user"), &daemon, &environment).expect("the daemon still starts");
        let old = backend.for_start(&*running()).unwrap_err().to_string();
        assert!(old.contains("2.1.200") && old.contains("claude update"), "{old}");
        let missing = BTreeMap::from([("PATH".to_owned(), "/usr/bin:/bin".to_owned())]);
        let none = resolve(&home, false, &root.join("user"), &daemon, &missing).unwrap().for_start(&*running()).unwrap_err().to_string();
        assert!(none.contains("not on this daemon's PATH"), "{none}");
        claude_code(&tools, "2.1.321");
        assert!(backend.for_start(&*running()).is_ok(), "once updated, the next start runs");
    }

    #[test]
    fn a_configuration_file_replaces_the_release_and_a_sandbox_needs_one() {
        let root = crate::test_support::Directory::new();
        let home = root.join("home");
        std::fs::create_dir_all(&home).unwrap();
        let (daemon, _) = release(&root, "2.1.321");
        assert!(resolve(&home, true, &home, &daemon, &BTreeMap::new()).unwrap_err().to_string().contains(FILE));
        std::fs::write(home.join(FILE), configuration(&home, serde_json::json!({"HOME": home})).to_string()).unwrap();
        let pinned = resolve(&home, false, &home, &daemon, &BTreeMap::new()).unwrap();
        assert_eq!(pinned.host, home.join("artifact"));
        assert!(!pinned.installed_native);
        assert_eq!(pinned.for_start(&*running()).unwrap().native, home.join("artifact"), "a pinned native Claude stays as it was checked");
        std::fs::remove_dir_all(root.join("Cellar")).unwrap();
        std::fs::remove_file(home.join(FILE)).unwrap();
        let missing = resolve(&home, false, &home, &daemon, &BTreeMap::new()).unwrap_err().to_string();
        assert!(missing.contains("brew reinstall alondra"), "{missing}");
    }

    // Claude Code keeps the user's sign-in per profile: naming the default folder in either
    // variable selects another credential namespace than the one the user signed in to.
    #[test]
    fn a_native_environment_that_names_a_claude_profile_is_refused() {
        let home = crate::test_support::Directory::new();
        std::fs::create_dir(&home).unwrap();
        for (profile, sandbox) in DEFAULT_PROFILE.into_iter().flat_map(|profile| [(profile, true), (profile, false)]) {
            let backend = configuration(&home, serde_json::json!({"HOME": home.join("home"), profile: home.join("home/.claude")}));
            std::fs::write(home.join(FILE), backend.to_string()).unwrap();
            let refused = load(&home, sandbox, &home.join("home")).unwrap_err().to_string();
            assert!(refused.contains(&format!("sets {profile}")), "{refused}");
        }
    }

    fn account_fixture(root: &Path) -> (PathBuf, SdkBackend, AccountId, PathBuf) {
        let home = root.join("home");
        let folder = home.join("accounts/work");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(home.join(FILE), configuration(&home, serde_json::json!({"HOME": root.join("user")})).to_string()).unwrap();
        let backend = load(&home, false, &root.join("user")).unwrap().unwrap();
        (home, backend, AccountId::parse("work").unwrap(), folder)
    }

    // spec: node-environment/account/a-node-on-an-added-claude-account-names-its-folder-by-a-path-claude-code-protects
    #[test]
    fn a_node_on_an_added_claude_account_names_its_folder_by_a_path_claude_code_protects() {
        let root = crate::test_support::Directory::new();
        let (home, backend, work, folder) = account_fixture(&root);
        let protected = folder.join(".claude");
        assert!(std::fs::symlink_metadata(&protected).is_err(), "as an earlier version left it");
        for start in ["the first", "the next, with the link there"] {
            let environment = backend.for_account(&home, &work, std::slice::from_ref(&work)).unwrap().native_environment;
            for key in DEFAULT_PROFILE {
                assert_eq!(environment.get(key).map(Path::new), Some(protected.as_path()), "{start}: {key}");
            }
            assert_eq!(environment.get("CLAUDE_SECURESTORAGE_CONFIG_DIR").map(Path::new), Some(folder.as_path()), "{start}");
            assert!(std::fs::symlink_metadata(&protected).unwrap().is_symlink(), "{start}");
            assert_eq!(protected.canonicalize().unwrap(), folder.canonicalize().unwrap(), "{start}");
        }
    }

    // spec: node-environment/account/an-account-folder-with-a-claude-of-its-own-is-named-as-it-is
    #[test]
    fn an_account_folder_with_a_claude_of_its_own_is_named_as_it_is() {
        let root = crate::test_support::Directory::new();
        let (home, backend, work, folder) = account_fixture(&root);
        std::fs::create_dir(folder.join(".claude")).unwrap();
        std::fs::write(folder.join(".claude/kept"), "the user's").unwrap();
        let environment = backend.for_account(&home, &work, std::slice::from_ref(&work)).unwrap().native_environment;
        for key in DEFAULT_PROFILE {
            assert_eq!(environment.get(key).map(Path::new), Some(folder.as_path()), "{key}");
        }
        assert!(!environment.contains_key("CLAUDE_SECURESTORAGE_CONFIG_DIR"));
        assert_eq!(std::fs::read_to_string(folder.join(".claude/kept")).unwrap(), "the user's");
    }

    // spec: node-environment/account/a-node-on-the-default-claude-account-names-no-folder
    #[test]
    fn a_node_on_the_default_claude_account_names_no_folder() {
        let root = crate::test_support::Directory::new();
        let (home, backend, work, _) = account_fixture(&root);
        let environment = backend.for_account(&home, &AccountId::default_account(), &[work]).unwrap().native_environment;
        assert_eq!(environment, backend.native_environment);
        assert!(environment.contains_key("HOME") && !environment.keys().any(|key| key.starts_with("CLAUDE_")), "{:?}", environment.keys());
    }

    #[test]
    fn an_account_runs_claude_with_its_own_folder_and_only_a_registered_one() {
        let root = crate::test_support::Directory::new();
        let home = root.join("home");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::write(home.join(FILE), configuration(&home, serde_json::json!({"HOME": root.join("user")})).to_string()).unwrap();
        let backend = load(&home, false, &root.join("user")).unwrap().unwrap();
        let (work, other) = (AccountId::parse("work").unwrap(), AccountId::parse("other").unwrap());
        let registered = [AccountId::default_account(), work.clone()];
        let default = backend.for_account(&home, &AccountId::default_account(), &registered).unwrap();
        assert!(!default.native_environment.contains_key("CLAUDE_CONFIG_DIR"), "the default account is the user's own profile");
        assert_eq!(default.configuration_digest(), backend.configuration_digest());
        let missing = backend.for_account(&home, &work, &registered).unwrap_err().to_string();
        assert!(missing.contains("missing"), "{missing}");
        let folder = home.join("accounts/work");
        std::fs::create_dir_all(&folder).unwrap();
        let on_work = backend.for_account(&home, &work, &registered).unwrap();
        assert_eq!(Path::new(&on_work.native_environment["CLAUDE_CONFIG_DIR"]).canonicalize().unwrap(), folder.canonicalize().unwrap());
        assert_ne!(on_work.configuration_digest(), backend.configuration_digest(), "each account binds its own executions");
        std::fs::create_dir_all(home.join("accounts/other")).unwrap();
        let unregistered = backend.for_account(&home, &other, &registered).unwrap_err().to_string();
        assert!(unregistered.contains("not one of the accounts"), "{unregistered}");
        std::fs::remove_dir_all(&folder).unwrap();
        std::os::unix::fs::symlink(root.join("user"), &folder).unwrap();
        let linked = backend.for_account(&home, &work, &registered).unwrap_err().to_string();
        assert!(linked.contains("not a folder Alondra made"), "{linked}");
    }
}

impl SdkBackend {
    /// Selects a provider before checking its native executable. A Codex-only start never probes Claude.
    pub fn for_provider(&self, provider: alondra_core::accounts::Provider, home: &Path) -> Result<Self> {
        use alondra_core::accounts::Provider;
        if self.provider == provider {
            let mut selected=self.clone();
            remove_auth_environment(provider, &mut selected.native_environment);
            return Ok(selected);
        }
        if let Some(origin) = &self.origin { return origin.for_provider(provider, home); }
        ensure!(self.provider == Provider::Claude, "the selected backend has no original launcher for the requested provider");
        let name = provider.display_name();
        let path = home.join(format!("{}-backend.json", provider.as_str()));
        match std::fs::read(&path) {
            Ok(bytes) => {
                let mut backend: Self = serde_json::from_slice(&bytes).with_context(|| format!("reading the {name} backend"))?;
                let declared: serde_json::Value = serde_json::from_slice(&bytes)?;
                ensure!(declared.get("provider").is_none() || backend.provider == provider, "the {name} backend declares another provider");
                backend.provider = provider;
                remove_auth_environment(provider, &mut backend.native_environment);
                backend.origin = Some(Box::new(self.clone()));
                backend.release = self.release.clone();
                if let Some(port) = self.native_environment.get("ALONDRA_PORT") { backend.native_environment.insert("ALONDRA_PORT".into(), port.clone()); }
                for (file, expected) in [(&backend.node, &backend.node_sha256), (&backend.host, &backend.host_sha256), (&backend.native, &backend.native_sha256)] {
                    ensure!(file.is_absolute() && digest(file)? == *expected, "the {name} backend artifact does not match its manifest");
                }
                ensure!(backend.state_root.is_absolute() && (1..=300).contains(&backend.io_timeout_seconds), "the {name} backend limits are invalid");
                ensure!(backend.state_root.as_os_str().len() + EXECUTION_FOLDER <= SOCKET_PATH_LIMIT, "the {name} state root is too long for its Unix socket");
                ensure!(backend.native_environment.get("HOME") == self.native_environment.get("HOME"), "the {name} backend must use this installation's native HOME");
                return Ok(backend);
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error).with_context(|| format!("reading the {name} backend")),
        }
        ensure!(self.installed_native, "a sandbox {name} execution requires an explicit {}; it never uses the machine's {name}", path.file_name().unwrap_or_default().to_string_lossy());
        let host = self.host.parent().and_then(Path::parent).context("the installed runtime has no provider asset directory")?
            .join(provider.as_str()).join(format!("alondra-{}-host", provider.as_str()));
        let sha256 = installed_digest(&host).with_context(|| format!("the {name} host is missing: reinstall Alondra"))?;
        let mut native_environment = self.native_environment.clone();
        remove_auth_environment(provider, &mut native_environment);
        native_environment.retain(|key, _| key!="OPENAI_API_KEY" && !key.starts_with("CLAUDE") && (!key.starts_with("ALONDRA_") || key == "ALONDRA_PORT"));
        let (executable, missing) = native_of(provider);
        let native = on_path(native_environment.get("PATH").map(String::as_str).unwrap_or_default(), executable).context(missing)?;
        let native_sha256 = digest(&native)?;
        let state_root = home.join(provider.as_str());
        ensure!(state_root.as_os_str().len() + EXECUTION_FOLDER <= SOCKET_PATH_LIMIT, "the {name} state root is too long for its Unix socket");
        Ok(Self {
            provider, origin: Some(Box::new(self.clone())),
            node: host.clone(), node_sha256: sha256.clone(), host, host_sha256: sha256,
            native, native_sha256, host_environment: self.host_environment.clone(), native_environment,
            confinement: self.confinement.clone(), state_root, io_timeout_seconds: self.io_timeout_seconds,
            installed_native: true,
            release: self.release.clone(),
        })
    }

    /// The backend an execution on `account` of a provider other than Claude runs with. A Codex
    /// account's folder is its `CODEX_HOME`; an Antigravity account's reaches its host in the node's
    /// settings (`account_folder`), so its backend is the provider's own.
    pub fn for_account_provider(&self, home: &Path, provider: alondra_core::accounts::Provider, account: &AccountId, registered: &[AccountId]) -> Result<Self> {
        if provider == alondra_core::accounts::Provider::Claude { return self.for_account(home, account, registered); }
        let Some(folder) = managed_account_folder(home, provider, account, registered)? else { return Ok(self.clone()) };
        let mut backend = self.clone();
        if provider == alondra_core::accounts::Provider::Codex {
            backend.native_environment.insert("CODEX_HOME".into(), folder.display().to_string());
        }
        Ok(backend)
    }
}

/// The folder Alondra made for a named account of `provider`, checked to be a real folder all the
/// way from `home`: none for the default account, which is the provider's own.
pub fn managed_account_folder(home: &Path, provider: alondra_core::accounts::Provider, account: &AccountId, registered: &[AccountId]) -> Result<Option<PathBuf>> {
    if account.is_default() { return Ok(None); }
    let name = provider.display_name();
    ensure!(registered.contains(account), "the {name} account is not registered in options.toml");
    let key = alondra_core::accounts::AccountKey::new(provider, account.clone());
    let folder = alondra_core::accounts::provider_folder(home, &key).context("the managed provider account has no folder")?;
    let mut ancestor = home.to_path_buf();
    for component in folder.strip_prefix(home).with_context(|| format!("the {name} account escaped its managed home"))?.components() {
        ensure!(matches!(component,std::path::Component::Normal(_)),"the {name} account path is not managed");
        ancestor.push(component);
        let metadata=std::fs::symlink_metadata(&ancestor).with_context(|| format!("a managed {name} account directory is missing"))?;
        ensure!(metadata.is_dir() && !metadata.is_symlink(),"a managed {name} account directory is a symlink or is not owned by Alondra");
    }
    Ok(Some(folder))
}

fn is_claude(provider: &alondra_core::accounts::Provider) -> bool { *provider == alondra_core::accounts::Provider::Claude }
fn compatible_codex(hosts: &dyn AgentHost, native: &Path, sha256: &str) -> Result<String> {
    let key = format!("codex:{sha256}");
    if let Some(known) = CHECKED.lock_or_recover("the checked SDK releases").as_ref().and_then(|known| known.get(&key).cloned()) { return Ok(known); }
    let release = version_of(hosts, native)?;
    let installed = alondra_core::codex_account::cli_version(&release).map_or(release.trim(), |(word, _)| word);
    ensure!(alondra_core::codex_account::supported_cli_version(&release), "Codex {installed} is older than {}, the release Alondra needs: update it with `alondra update`",
        alondra_core::codex_account::MINIMUM_CLI_VERSION);
    CHECKED.lock_or_recover("the checked SDK releases").get_or_insert_default().insert(key, release.clone());
    Ok(release)
}

/// The executable a provider's node runs, and what to do when the daemon's PATH lacks it.
fn native_of(provider: alondra_core::accounts::Provider) -> (&'static str, &'static str) {
    match provider {
        alondra_core::accounts::Provider::Claude => ("claude", "Claude Code (`claude`) is not on this daemon's PATH: install it, then run `alondra doctor --fix`"),
        alondra_core::accounts::Provider::Codex => ("codex", "Codex (`codex`) is not on this daemon's PATH: install Codex, then run `alondra doctor --fix`"),
        alondra_core::accounts::Provider::Antigravity => ("agy", "Antigravity CLI (`agy`) is not on this daemon's PATH: install it, then run `alondra doctor --fix`"),
    }
}

const CODEX_CREDENTIALS: [&str; 6] = ["OPENAI_API_KEY", "CODEX_API_KEY", "CODEX_ACCESS_TOKEN", "OPENAI_FEDERATION_RULE_ID", "OPENAI_IDENTITY_TOKEN_FILE", "OPENAI_WORKLOAD_IDENTITY_CONTEXT"];

/// The variables that pick the account of a provider's node or sign it in: only the account Alondra
/// selected sets them. Another provider's do not touch it, and an MCP server may need them.
pub fn selects_account(provider: alondra_core::accounts::Provider, name: &str) -> bool {
    match provider {
        alondra_core::accounts::Provider::Claude => DEFAULT_PROFILE.contains(&name) || [SIGN_IN_FOLDER, "ANTHROPIC_API_KEY", "ANTHROPIC_AUTH_TOKEN"].contains(&name),
        alondra_core::accounts::Provider::Codex => name == "CODEX_HOME" || CODEX_CREDENTIALS.contains(&name),
        alondra_core::accounts::Provider::Antigravity => alondra_core::antigravity_account::CREDENTIAL_VARIABLES.contains(&name),
    }
}

/// A node runs only on its own account's credentials, never on ones the daemon was started with.
fn remove_auth_environment(provider: alondra_core::accounts::Provider, environment: &mut BTreeMap<String, String>) {
    match provider {
        alondra_core::accounts::Provider::Claude => {}
        alondra_core::accounts::Provider::Codex => for key in CODEX_CREDENTIALS { environment.remove(key); },
        alondra_core::accounts::Provider::Antigravity => alondra_core::antigravity_account::remove_credentials(environment),
    }
}
