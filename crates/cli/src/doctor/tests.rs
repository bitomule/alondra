use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use alondra_core::config::{Config, FileConfig};
use alondra_host::startup::Record;
use alondra_views::Lang;
use anyhow::{Result, anyhow};
use serde_json::{Value, json};

use super::checks::*;
use super::system::{DaemonState, MacInfo, Memory, PluginPass, ServiceView, StartupItem, System, TestPush};
use super::ui::{Plain, Recorded};
use super::*;

mod copies_tests;
mod worktrees_tests;

fn english() {
    crate::i18n::set_for_this_thread(Lang::En);
}

fn local() -> Config {
    Config::resolve("/h".into(), &FileConfig { name: Some("Ana".into()), wake: Some(true), ..Default::default() }, |_| None, || None)
}

fn healthy() -> Value {
    json!({"version": "0.4.0", "integrity_issues": []})
}

fn running() -> ServiceView {
    ServiceView {
        label: "com.example.alondra".into(),
        installed: true,
        daemon: DaemonState::Answers,
        job_loaded: true,
        binaries: true,
        bin: "/opt/homebrew/opt/alondra/bin".into(),
        repo: Some("/opt/homebrew/opt/alondra/libexec/alondra".into()),
        ..Default::default()
    }
}

/// A Mac where every check passes, which each test then breaks in one place. Repairs change
/// it the way the real ones change the Mac, and every call that writes is recorded.
struct Fake {
    catalog: RefCell<String>,
    worktree_folder_denied: std::cell::Cell<bool>,
    worktree_calls: RefCell<Vec<worktrees::Command>>,
    worktree_replies: RefCell<std::collections::VecDeque<(worktrees::Command, worktrees::Output)>>,
    worktree_dirs: RefCell<Vec<PathBuf>>,
    config_text: RefCell<Option<String>>,
    mac: MacInfo,
    health: RefCell<Result<Value, String>>,
    devices: Vec<Value>,
    offline: Option<Result<(u64, usize), String>>,
    startup: Option<Record>,
    service: RefCell<ServiceView>,
    service_config: RefCell<bool>,
    relay: RefCell<bool>,
    options: RefCell<Option<String>>,
    cwd: PathBuf,
    apns: Option<String>,
    claude: RefCell<BTreeMap<String, (bool, String)>>,
    claude_update: RefCell<alondra_host::claude_update::Outcome>,
    signed_in: RefCell<Result<bool, String>>,
    profile: Result<Option<String>, String>,
    plugins: RefCell<Option<Value>>,
    marketplace: RefCell<bool>,
    node_plugin: Option<PathBuf>,
    fingerprint: Option<String>,
    tools: BTreeMap<String, String>,
    copies: copies_tests::Installed,
    port_owner: Option<String>,
    log: Vec<String>,
    memory: RefCell<Memory>,
    starts_failing: RefCell<u32>,
    push: Result<(), String>,
    applied: RefCell<Vec<Action>>,
    claude_calls: RefCell<Vec<String>>,
    remembered: RefCell<Vec<Memory>>,
    pushed: RefCell<Vec<String>>,
}

impl Fake {
    fn healthy() -> Self {
        let claude = [
            ("--version", (true, "2.1.321 (Claude Code)".to_string())),
            ("plugin validate /m/plugin", (true, String::new())),
        ];
        Fake {
            worktree_folder_denied: Default::default(),
            catalog: RefCell::new("format = 1\nrevision = 1\n[[model]]\nid = \"claude/opus\"\n".into()),
            worktree_calls: Default::default(),
            worktree_replies: Default::default(),
            worktree_dirs: Default::default(),
            config_text: RefCell::new(Some("name = \"Ana\"\nwake = true\n".into())),
            mac: MacInfo { os: "macOS 26.1".into(), arch: "Apple Silicon".into(), install: "Homebrew".into(), dev_over_brew: false },
            health: RefCell::new(Ok(healthy())),
            devices: vec![json!({"id": "phone-1", "name": "iPhone", "created_at": 1, "last_seen": 5})],
            offline: None,
            startup: None,
            service: RefCell::new(running()),
            service_config: RefCell::new(true),
            relay: RefCell::new(true),
            options: RefCell::new(Some("projects_root = \"/\"\n".into())),
            cwd: "/".into(),
            apns: None,
            claude: RefCell::new(claude.into_iter().map(|(k, v)| (k.to_string(), v)).collect()),
            claude_update: RefCell::new(alondra_host::claude_update::Outcome::Failed(alondra_host::claude_update::Failure::NoAnswer)),
            signed_in: RefCell::new(Ok(true)),
            profile: Ok(None),
            plugins: RefCell::new(Some(json!([]))),
            marketplace: RefCell::new(true),
            node_plugin: Some("/m/plugin".into()),
            fingerprint: Some("fp-1".into()),
            tools: BTreeMap::new(),
            copies: Default::default(),
            port_owner: None,
            log: (1..=12).map(|n| format!("line {n}")).collect(),
            memory: RefCell::new(Memory {
                plugin: Some(PluginPass { fingerprint: "fp-1".into(), at: 0 }),
                test_push: Some(TestPush { device: "phone-1".into(), name: "iPhone".into(), at: 0 }),
                worktrees_on_system_disk: true,
            }),
            starts_failing: RefCell::new(0),
            push: Ok(()),
            applied: RefCell::new(vec![]),
            claude_calls: RefCell::new(vec![]),
            remembered: RefCell::new(vec![]),
            pushed: RefCell::new(vec![]),
        }
    }

    fn stopped(self) -> Self {
        *self.health.borrow_mut() = Err("connection refused".into());
        self.service.borrow_mut().daemon = DaemonState::Stopped;
        self
    }

    fn writes(&self) -> usize {
        self.applied.borrow().len() + self.remembered.borrow().len() + self.pushed.borrow().len()
    }
}

impl System for Fake {
    fn worktree_command(&self, request: &worktrees::Command) -> Result<worktrees::Output> {
        self.worktree_calls.borrow_mut().push(request.clone());
        let Some((expected, output)) = self.worktree_replies.borrow_mut().pop_front() else {
            let text = if request.is_inventory() {
                r#"{"Containers":[]}"#
            } else {
                assert_eq!(request, &worktrees::Command::plist("/usr/sbin/diskutil", &["info", "-plist", "/System/Volumes/Data"]), "unexpected worktree command");
                r#"{"APFSContainerReference":"disk3"}"#
            };
            return Ok(worktrees::Output { success: true, text: text.into() });
        };
        assert_eq!(request, &expected);
        Ok(output)
    }
    fn set_worktrees(&self, root: &alondra_core::options::WorktreesRoot) -> Result<()> {
        let text = alondra_core::options::with_worktrees_root(self.options.borrow().as_deref().unwrap_or(""), Some(root)).map_err(anyhow::Error::msg)?;
        *self.options.borrow_mut() = Some(text);
        Ok(())
    }
    fn make_worktrees_dir(&self, path: &Path) -> Result<()> {
        if self.worktree_folder_denied.get() {
            return Err(anyhow!("permission denied"));
        }
        self.worktree_dirs.borrow_mut().push(path.into());
        Ok(())
    }
    fn home(&self) -> PathBuf {
        "/h/.alondra".into()
    }
    fn user_home(&self) -> PathBuf {
        "/h".into()
    }
    fn config_path(&self) -> PathBuf {
        "/h/.alondra/config.toml".into()
    }
    fn config_text(&self) -> Option<String> {
        self.config_text.borrow().clone()
    }
    fn config(&self) -> Config {
        local()
    }
    fn options_text(&self) -> Option<String> {
        self.options.borrow().clone()
    }
    fn cwd(&self) -> PathBuf {
        self.cwd.clone()
    }
    fn set_projects(&self, folder: &Path) -> Result<()> {
        self.applied.borrow_mut().push(Action::SetProjects);
        let original = self.options.borrow().clone();
        let text = alondra_core::projects_folder::with_root(original.as_deref().unwrap_or("[accounts]\nconnected = []\n"), folder).map_err(anyhow::Error::msg)?;
        *self.options.borrow_mut() = Some(text);
        Ok(())
    }
    fn exists(&self, _path: &Path) -> bool {
        true
    }
    fn mac(&self) -> MacInfo {
        self.mac.clone()
    }
    fn health(&self) -> Result<Value, String> {
        self.health.borrow().clone()
    }
    fn devices(&self) -> Option<Vec<Value>> {
        self.health.borrow().is_ok().then(|| self.devices.clone())
    }
    fn offline_audit(&self) -> Option<Result<(u64, usize), String>> {
        self.offline.clone()
    }
    fn startup(&self) -> Option<Record> {
        self.startup.clone()
    }
    fn service(&self) -> ServiceView {
        self.service.borrow().clone()
    }
    fn service_config(&self) -> bool {
        *self.service_config.borrow()
    }
    fn relay(&self) -> bool {
        *self.relay.borrow()
    }
    fn apns(&self) -> Option<String> {
        self.apns.clone()
    }
    fn claude(&self, args: &[&str], _timeout: Duration) -> Option<(bool, String)> {
        let key = args.join(" ");
        self.claude_calls.borrow_mut().push(key.clone());
        self.claude.borrow().get(&key).cloned()
    }
    fn update_claude(&self) -> alondra_host::claude_update::Outcome {
        self.claude_update.borrow().clone()
    }
    fn signed_in(&self) -> Result<bool> {
        self.signed_in.borrow().clone().map_err(|e| anyhow!(e))
    }
    fn profile(&self) -> Result<Option<String>, String> {
        self.profile.clone()
    }
    fn plugins(&self) -> Option<Value> {
        self.plugins.borrow().clone()
    }
    fn marketplace(&self) -> bool {
        *self.marketplace.borrow()
    }
    fn node_plugin(&self) -> Option<PathBuf> {
        self.node_plugin.clone()
    }
    fn fingerprint(&self, _dir: &Path) -> Option<String> {
        self.fingerprint.clone()
    }
    fn model_catalog(&self) -> alondra_core::model_catalog::Catalog {
        alondra_core::model_catalog::parse(self.catalog.borrow().as_bytes()).unwrap()
    }
    fn program_copies(&self, program: alondra_host::program_update::Program) -> alondra_host::program_copies::Copies {
        self.copies.find(program)
    }
    fn codex_version(&self) -> Option<String> { self.tools.get("codex").cloned() }
    fn agy_version(&self) -> Option<String> { self.tools.get("agy").cloned() }
    fn native_accounts(&self) -> Option<Value> { self.health.borrow().as_ref().ok()?.get("provider_accounts").cloned() }
    fn port_owner(&self, _port: u16) -> Option<String> {
        self.port_owner.clone()
    }
    fn log_tail(&self, lines: usize) -> Vec<String> {
        self.log[self.log.len().saturating_sub(lines)..].to_vec()
    }
    fn memory(&self) -> Memory {
        self.memory.borrow().clone()
    }
    fn remember(&self, memory: &Memory) {
        self.remembered.borrow_mut().push(memory.clone());
        *self.memory.borrow_mut() = memory.clone();
    }
    fn now(&self) -> i64 {
        86_400_000
    }
    fn apply(&self, action: Action) -> Result<()> {
        self.applied.borrow_mut().push(action);
        match action {
            Action::EnableService => self.service.borrow_mut().disabled = false,
            Action::InstallService | Action::ReplaceOtherService | Action::RestartService | Action::ReturnToLaunchd
            | Action::RestartIntoInstalled | Action::ReclaimHome => {
                if *self.starts_failing.borrow() > 0 {
                    *self.starts_failing.borrow_mut() -= 1;
                    return Err(anyhow!("Alondra didn't start."));
                }
                self.config_text.borrow_mut().get_or_insert_with(String::new);
                let mut service = self.service.borrow_mut();
                service.installed = true;
                service.daemon = DaemonState::Answers;
                service.pending = false;
                service.others.clear();
                *self.health.borrow_mut() = Ok(healthy());
            }
            Action::PrepareIdentity => *self.service_config.borrow_mut() = true,
            Action::RepairPlugin => {
                *self.marketplace.borrow_mut() = true;
                *self.plugins.borrow_mut() = Some(json!([]));
                self.service.borrow_mut().marketplace_elsewhere = None;
            }
            Action::UpdateClaude => match self.claude_update.borrow().clone() {
                alondra_host::claude_update::Outcome::Updated { to, .. } => {
                    self.claude.borrow_mut().insert("--version".into(), (true, to));
                }
                outcome => return Err(anyhow!(super::claude_update::describe(&outcome))),
            },
            Action::EnableRelay => *self.relay.borrow_mut() = true,
            Action::SetProjects | Action::SetWorktrees => {}
        }
        Ok(())
    }
    fn test_push(&self, device: &str) -> Result<()> {
        self.pushed.borrow_mut().push(device.to_string());
        self.push.clone().map_err(|e| anyhow!(e))
    }
}

fn env(sys: &Fake) -> Env<'_> {
    Env { sys, deep: false, first_run: false, yes: false, select: Selection::All }
}

/// A first install where only the relay, a question, is checked.
fn relay_env(sys: &Fake) -> Env<'_> {
    Env { first_run: true, select: Selection::Only(vec!["relay".into()]), ..env(sys) }
}

fn find<'a>(outcomes: &'a [Outcome], id: &str) -> &'a Outcome {
    outcomes.iter().find(|o| o.id == id).unwrap_or_else(|| panic!("no {id} in {outcomes:#?}"))
}

#[test]
fn every_check_has_a_unique_id_and_reports_under_it() {
    let mut ids: Vec<&str> = checks::CHECKS.iter().map(|c| c.id).collect();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), checks::CHECKS.len());
    let sys = Fake::healthy();
    for check in checks::CHECKS {
        if let Some(outcome) = (check.run)(&env(&sys)) {
            assert_eq!(outcome.id, check.id);
        }
    }
}

#[test]
fn a_healthy_mac_passes_every_check_and_exits_zero() {
    let sys = Fake::healthy();
    let outcomes = diagnose(&env(&sys));
    let broken: Vec<_> = outcomes.iter().filter(|o| o.status != Status::Pass).collect();
    assert!(broken.is_empty(), "{broken:#?}");
    assert_eq!(exit_code(&outcomes), 0);
    assert_eq!(sys.writes(), 0, "a check never writes");
}

#[test]
fn the_service_check_names_the_repair_for_each_state() {
    english();
    assert_eq!(service_check(&running()).status, Status::Pass);
    let unloaded = ServiceView { installed: false, ..running() };
    let c = service_check(&unloaded);
    assert_eq!((c.status, c.fix), (Status::Fail, Some(Fix::Auto(Action::InstallService))));
    let outdated = ServiceView { pending: true, ..running() };
    let c = service_check(&outdated);
    assert_eq!((c.status, c.fix), (Status::Warn, Some(Fix::Auto(Action::InstallService))));
    let silent = ServiceView { daemon: DaemonState::Silent, ..running() };
    assert_eq!(service_check(&silent).fix, Some(Fix::Auto(Action::RestartService)));
    let stopped = ServiceView { daemon: DaemonState::Stopped, ..running() };
    let c = service_check(&stopped);
    assert_eq!((c.status, c.fix), (Status::Warn, Some(Fix::Auto(Action::InstallService))));
    let missing = ServiceView { binaries: false, ..running() };
    let c = service_check(&missing);
    assert_eq!((c.status, c.fix), (Status::Fail, Some(Fix::Manual("brew reinstall alondra".into()))));
    assert!(c.detail.contains("alondrad is missing"), "{}", c.detail);
}

#[test]
fn a_daemon_that_answers_is_running_whatever_launchd_prints() {
    english();
    let by_hand = service_check(&ServiceView { outside_launchd: true, ..running() });
    assert_eq!(by_hand.status, Status::Warn, "a daemon launchd did not start is not «running»: {}", by_hand.detail);
    assert_eq!(by_hand.fix, Some(Fix::Auto(Action::ReturnToLaunchd)));
    let disabled = service_check(&ServiceView { outside_launchd: true, disabled: true, ..running() });
    assert_eq!(disabled.fix, Some(Fix::Auto(Action::ReturnToLaunchd)));
    assert_ne!(disabled.detail, by_hand.detail, "the reason launchd refuses the job is said");
    let stopped = service_check(&ServiceView { daemon: DaemonState::Stopped, disabled: true, ..running() });
    assert_ne!(stopped.detail, service_check(&ServiceView { daemon: DaemonState::Stopped, ..running() }).detail);
    let c = service_check(&ServiceView { installed: true, daemon: DaemonState::Answers, ..running() });
    assert_eq!((c.status, c.fix), (Status::Pass, None));
}

#[test]
#[cfg_attr(not(target_os = "macos"), ignore = "reads the launchd plist with plutil")]
fn a_binary_launch_agent_is_read_as_data() {
    let dir = crate::test_support::Directory::new();
    std::fs::create_dir_all(&dir).unwrap();
    let agent = |name: &str, program: &str| {
        let path = dir.join(format!("{name}.plist"));
        std::fs::write(&path, format!(r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict><key>Label</key><string>{name}</string><key>ProgramArguments</key><array><string>{program}</string></array></dict></plist>"#)).unwrap();
        let status = std::process::Command::new("/usr/bin/plutil").args(["-convert", "binary1"]).arg(&path).status().unwrap();
        assert!(status.success());
        path
    };
    let home = dir.join("alondra-home");
    agent("com.example.other", "/usr/local/bin/other");
    assert!(!configured(&home, Some(&dir)), "a binary plist of another program is not Alondra");
    agent("com.example.alondra", "/opt/homebrew/opt/alondra/bin/alondrad");
    assert!(configured(&home, Some(&dir)));
    let launcher = agent("com.example.launcher", "/Users/ana/.alondra/bin/alondrad-launcher");
    assert!(crate::setup::starts_alondrad(&crate::setup::read_plist(&launcher).unwrap()));
}

#[test]
fn another_service_is_replaced_only_after_a_yes_that_defaults_to_no() {
    english();
    let other = ServiceView { others: vec!["/h/Library/LaunchAgents/dev.alondra.alondrad.plist".into()], ..running() };
    let c = service_check(&other);
    assert_eq!(c.status, Status::Fail);
    let Some(Fix::Ask { question, default, action, instead }) = c.fix else { panic!("{c:?}") };
    assert!(question.contains("(dev.alondra.alondrad)"), "{question}");
    assert!(!default);
    assert_eq!(action, Action::ReplaceOtherService);
    assert!(instead.contains("alondra doctor --fix"), "{instead}");
}

#[test]
fn a_development_build_never_repairs_a_homebrew_service() {
    english();
    for view in [ServiceView { installed: false, dev_over_brew: true, ..running() },
                 ServiceView { others: vec!["/x.plist".into()], dev_over_brew: true, ..running() }] {
        let c = service_check(&view);
        assert!(matches!(&c.fix, Some(Fix::Manual(text)) if text.contains("make e2e-sandbox")), "{c:?}");
    }
    let outdated = ServiceView { pending: true, dev_over_brew: true, ..running() };
    assert_eq!(service_check(&outdated).status, Status::Pass, "a dev build's own paths say nothing about the Homebrew service");
    let dev = MacInfo { dev_over_brew: true, ..Default::default() };
    assert_eq!(mac_check(&dev).status, Status::Warn);
}

#[test]
fn the_daemon_check_restarts_installs_or_names_the_port_owner() {
    english();
    let l = local();
    let same = json!({"name": "Ana", "port": 47800, "listen": "127.0.0.1", "public_url": null, "legacy_bridge": false, "wake": true});
    assert!(drift(&same, &l).is_empty());
    let restart = Some(Fix::Auto(Action::RestartService));
    assert_eq!(daemon_check(Ok(json!({"version": "0.1.0", "config": same})), &l, restart.clone(), None).status, Status::Pass);
    let stale = json!({"name": "Bea", "port": 47800, "listen": "127.0.0.1", "public_url": null, "legacy_bridge": false, "wake": true});
    assert_eq!(drift(&stale, &l), vec!["name: \"Bea\" ≠ \"Ana\""]);
    let c = daemon_check(Ok(json!({"config": stale})), &l, restart.clone(), None);
    assert_eq!((c.status, c.fix), (Status::Warn, restart.clone()));
    let c = daemon_check(Err("no responde".into()), &l, restart.clone(), None);
    assert_eq!((c.status, c.fix), (Status::Fail, restart.clone()));
    let c = daemon_check(Err("no responde".into()), &l, restart, Some("nginx"));
    assert_eq!(c.status, Status::Fail);
    assert!(c.detail.contains("Port 47800 is in use by nginx"), "{}", c.detail);
    assert!(matches!(c.fix, Some(Fix::Manual(t)) if t.contains("lsof -iTCP:47800")));
}

#[test]
fn the_daemon_check_installs_the_service_launchd_does_not_have() {
    let sys = Fake::healthy().stopped();
    let outcomes = diagnose(&env(&sys));
    assert_eq!(find(&outcomes, "alondrad").fix, Some(Fix::Auto(Action::InstallService)));
    sys.service.borrow_mut().daemon = DaemonState::Silent;
    assert_eq!(find(&diagnose(&env(&sys)), "alondrad").fix, Some(Fix::Auto(Action::RestartService)));
}

#[test]
fn the_plugin_check_repairs_what_setup_would() {
    english();
    let repo = Path::new("/src/alondra");
    let global = json!([{"id": "alondra@alondra", "version": "0.1.2", "scope": "user", "enabled": true}]);
    let c = plugin_check(Some(&global), true, Some(repo), None);
    assert_eq!((c.status, c.fix.clone()), (Status::Warn, Some(Fix::Auto(Action::RepairPlugin))), "a global install reaches sessions Alondra did not launch");
    assert!(c.detail.contains("alondra doctor --fix turns it off"), "{}", c.detail);
    assert_eq!(plugin_check(Some(&json!([{"id": "alondra@alondra", "enabled": false}])), true, Some(repo), None).status, Status::Pass);
    assert_eq!(plugin_check(Some(&json!([])), false, Some(repo), None).fix, Some(Fix::Auto(Action::RepairPlugin)));
    assert!(matches!(plugin_check(Some(&json!([])), false, None, None).fix, Some(Fix::Manual(_))), "without the repo there is nothing to register");
    let elsewhere = plugin_check(Some(&json!([])), true, Some(repo), Some(Path::new("/old/alondra")));
    assert_eq!((elsewhere.status, elsewhere.fix), (Status::Warn, Some(Fix::Auto(Action::RepairPlugin))));
}

#[test]
fn claude_sign_in_is_left_to_the_person_and_the_profile_is_shown_without_account_data() {
    english();
    assert_eq!(signin_check(Ok(true)).status, Status::Pass);
    let c = signin_check(Ok(false));
    assert_eq!(c.status, Status::Fail);
    assert_eq!(c.fix, Some(Fix::Person("run claude in Terminal and sign in with /login, then alondra doctor".into())), "Alondra never signs in");
    assert!(matches!(signin_check(Err(anyhow!("timed out"))).fix, Some(Fix::Manual(_))));
    let home = Path::new("/Users/ana");
    assert_eq!(profile_check(Ok(None), home).detail, "Claude profile for nodes: default");
    assert_eq!(profile_check(Ok(Some("/Users/ana/.claude-work".into())), home).detail, "Claude profile for nodes: ~/.claude-work (CLAUDE_CONFIG_DIR)");
    assert_eq!(profile_check(Err("disagree".into()), home).status, Status::Fail);
}

#[test]
fn notifications_need_the_relay_and_a_test_the_device_accepted() {
    english();
    let devices = [json!({"id": "phone-1"})];
    let tested = TestPush { device: "phone-1".into(), name: "iPhone".into(), at: 0 };
    let off = notifications_check(false, Some(&tested), Some(&devices));
    assert_eq!((off.status, off.detail.as_str()), (Status::Warn, "off — local network only"));
    assert_eq!(off.fix, Some(Fix::Manual("alondra relay on".into())));
    let never = notifications_check(true, None, Some(&devices));
    assert_eq!((never.status, never.fix), (Status::Warn, Some(Fix::Manual("alondra doctor --test-push".into()))));
    assert_eq!(notifications_check(true, Some(&tested), Some(&devices)).status, Status::Pass);
    assert_eq!(notifications_check(true, Some(&tested), Some(&[json!({"id": "other"})])).status, Status::Warn, "the tested device was removed");
    assert_eq!(notifications_check(true, Some(&tested), None).status, Status::Pass, "with the daemon down the last test still counts");
}

#[test]
fn an_older_install_reports_its_own_apns_key_without_claiming_delivery() {
    english();
    let apns = r#"{"key_path": "/k.p8", "key_id": "K", "team_id": "T", "topic": "a.b"}"#;
    let c = apns_file_check(Some(apns), |_| true);
    assert_eq!(c.status, Status::Pass);
    assert!(c.detail.contains("never tested"), "{}", c.detail);
    assert_eq!(apns_file_check(Some(apns), |_| false).status, Status::Fail);
    assert_eq!(apns_file_check(Some("{}"), |_| true).status, Status::Fail);
    let mut sys = Fake::healthy();
    *sys.service_config.borrow_mut() = false;
    sys.apns = Some(apns.into());
    let outcomes = diagnose(&env(&sys));
    assert_eq!(find(&outcomes, "notifications").status, Status::Pass);
    assert_eq!(find(&outcomes, "identity").fix, Some(Fix::Auto(Action::PrepareIdentity)));
}

#[test]
fn devices_identity_config_and_tools() {
    english();
    assert_eq!(devices_check(&[json!({"id": "a"}), json!({"id": "b"})]).detail, "2 paired");
    assert_eq!(devices_check(&[]).fix, Some(Fix::Manual("open Alondra on your iPhone".into())));
    assert_eq!(identity_check(true).status, Status::Pass);
    assert_eq!(identity_check(false).fix, Some(Fix::Auto(Action::PrepareIdentity)));
    let p = Path::new("/h/config.toml");
    let install = Some(Fix::Auto(Action::InstallService));
    assert_eq!(config_check(p, None, install.clone()).fix, install);
    assert_eq!(config_check(p, Some("name = \"Ana\""), install.clone()).status, Status::Pass);
    assert!(matches!(config_check(p, Some("nmae = 1"), install).fix, Some(Fix::Manual(_))));
}

#[test]
fn claude_must_be_new_enough_for_the_agent_sdk() {
    english();
    assert_eq!(claude_version_check(Some("2.1.321 (Claude Code)\n")).detail, "2.1.321 (Claude Code)");
    let old = claude_version_check(Some("2.1.280 (Claude Code)\n"));
    assert_eq!((old.status, old.fix), (Status::Fail, Some(Fix::Auto(Action::UpdateClaude))), "the SDK host needs a newer Claude Code, which Alondra updates");
    assert!(old.detail.contains("2.1.321"), "{}", old.detail);
    assert_eq!(claude_version_check(None).status, Status::Fail);
}

#[test]
fn fix_updates_a_claude_below_the_minimum_and_says_why_when_it_cannot() {
    use alondra_host::claude_update::{Failure, Outcome};
    english();
    let old = || {
        let sys = Fake::healthy();
        sys.claude.borrow_mut().insert("--version".into(), (true, "2.1.291 (Claude Code)".into()));
        sys
    };
    fn only(sys: &Fake) -> Env<'_> {
        Env { select: Selection::Only(vec!["claude".into()]), ..env(sys) }
    }

    let sys = old();
    *sys.claude_update.borrow_mut() = Outcome::Updated { from: "2.1.291 (Claude Code)".into(), to: "2.1.322 (Claude Code)".into() };
    let mut ui = Recorded::default();
    let repaired = repair(&only(&sys), &mut ui).unwrap();
    assert_eq!(repaired.applied, vec![Action::UpdateClaude], "{:?}", ui.lines);
    assert_eq!(find(&repaired.outcomes, "claude").status, Status::Pass);
    assert!(ui.lines.iter().any(|l| l == "progress Updating Claude Code…"), "{:?}", ui.lines);

    let refused = old();
    *refused.claude_update.borrow_mut() = Outcome::Failed(Failure::Refused("Updates are disabled by your organization (DISABLE_UPDATES)".into()));
    let mut ui = Recorded::default();
    let repaired = repair(&only(&refused), &mut ui).unwrap();
    assert_eq!(find(&repaired.outcomes, "claude").status, Status::Fail);
    assert!(ui.lines.iter().any(|l| l.contains("DISABLE_UPDATES")), "the exact reason reaches the person: {:?}", ui.lines);
}

#[test]
fn the_node_plugin_must_validate() {
    english();
    let plugin = Path::new("/r/plugin");
    let ok = || Some((true, String::new()));
    assert_eq!(validate_check(Some(plugin), ok()).status, Status::Pass);
    let invalid = validate_check(Some(plugin), Some((false, "❯ author: No author\n✘ Validation failed".into())));
    assert_eq!((invalid.status, invalid.fix), (Status::Fail, Some(Fix::Manual("claude plugin validate /r/plugin".into()))));
    assert!(invalid.detail.contains("Validation failed"), "{}", invalid.detail);
    let warned = validate_check(Some(plugin), Some((true, "any output at all, warnings included".into())));
    assert_eq!(warned.status, Status::Pass, "only the exit status decides, never the text");
    assert_eq!(validate_check(Some(plugin), None).status, Status::Fail);
    assert_eq!(validate_check(None, ok()).fix, Some(Fix::Manual("brew reinstall alondra".into())));
}

#[test]
fn the_slow_plugin_check_runs_only_with_deep_or_a_changed_plugin() {
    english();
    let sys = Fake::healthy();
    let skipped = find(&diagnose(&env(&sys)), "validate").clone();
    assert_eq!(skipped.status, Status::Pass);
    assert!(skipped.detail.contains("--deep checks again"), "{}", skipped.detail);
    assert!(!sys.claude_calls.borrow().iter().any(|c| c.starts_with("plugin")), "{:?}", sys.claude_calls.borrow());

    let deep = Env { sys: &sys, deep: true, first_run: false, yes: false, select: Selection::All };
    assert_eq!(find(&diagnose(&deep), "validate").detail, "the node plugin validates");
    assert!(sys.claude_calls.borrow().contains(&"plugin validate /m/plugin".to_string()));
    assert!(!sys.claude_calls.borrow().iter().any(|c| c.starts_with("plugin test")), "the node plugin's own tests no longer run");

    let mut changed = Fake::healthy();
    changed.fingerprint = Some("fp-2".into());
    assert_eq!(find(&diagnose(&env(&changed)), "validate").detail, "the node plugin validates");
    assert_eq!(changed.memory().plugin.map(|m| m.fingerprint), Some("fp-2".into()), "a pass is remembered");

    let mut failing = Fake::healthy();
    failing.fingerprint = Some("fp-3".into());
    failing.claude.borrow_mut().insert("plugin validate /m/plugin".into(), (false, "boom".into()));
    assert_eq!(find(&diagnose(&env(&failing)), "validate").status, Status::Fail);
    assert!(failing.remembered.borrow().is_empty(), "a failure is never remembered as a pass");
}

#[test]
fn the_fingerprint_changes_with_any_file_of_the_plugin() {
    let root = crate::test_support::Directory::new();
    std::fs::create_dir_all(root.join("hooks")).unwrap();
    std::fs::write(root.join("plugin.json"), "{}").unwrap();
    std::fs::write(root.join("hooks/stop.sh"), "echo a").unwrap();
    let first = system::fingerprint(&root).unwrap();
    assert_eq!(system::fingerprint(&root), Some(first.clone()));
    std::fs::write(root.join("hooks/stop.sh"), "echo b").unwrap();
    assert_ne!(system::fingerprint(&root), Some(first));
}

#[test]
fn startup_update_and_upgrade_reports() {
    english();
    let home = Path::new("/h");
    let record = Record { failures: 3, last_at: 1, reason: "bootstrap failed integrity audit: t1".into(), version: "0.1.12".into() };
    assert!(startup_check(Some(&record), true, home).is_none());
    let down = startup_check(Some(&record), false, home).unwrap();
    assert_eq!(down.status, Status::Fail);
    assert!(down.detail.contains("bootstrap failed integrity audit: t1") && down.detail.contains('3'), "{}", down.detail);
    let health = |update: Value| json!({"version": "0.1.12", "update": update});
    assert!(update_check(&json!({"version": "0.1.12"})).is_none());
    let newer = update_check(&health(json!({"current": "0.1.12", "latest": "0.1.13", "available": true}))).unwrap();
    assert_eq!((newer.status, newer.fix), (Status::Warn, Some(Fix::Manual("alondra update".into()))));
    assert_eq!(update_check(&health(json!({"current": "0.1.13", "latest": "0.1.13", "available": false}))).unwrap().status, Status::Pass);
    let failed = |attempts: u32| update_check(&health(json!({"current": "0.1.12", "latest": "0.1.13", "available": true,
        "last_auto_update": {"version": "0.1.13", "at": 1, "ok": false, "detail": "brew locked", "attempts": attempts}}))).unwrap().detail;
    assert!(failed(2).contains("tried again"), "{}", failed(2));
    assert!(failed(4).contains("4 times") && failed(4).contains("next version"), "{}", failed(4));
    assert!(preflight_check(&json!({"version": "0.1.12", "preflight_rejected": null})).is_none());
    let warned = preflight_check(&json!({"version": "0.1.12", "preflight_rejected": {"version": "0.1.13", "reason": "preflight failed: audit"}})).unwrap();
    assert!(warned.detail.contains("0.1.13") && warned.detail.contains("preflight failed: audit"), "{}", warned.detail);
    assert_eq!(state_integrity_check(&json!({"integrity_issues": ["t1 broken"]})).status, Status::Fail);
    assert_eq!(offline_state_check(Ok((81_233, 4))).status, Status::Pass);
}

#[test]
fn fix_installs_a_stopped_service_once_and_a_second_run_changes_nothing() {
    english();
    let sys = Fake::healthy().stopped();
    let mut ui = Recorded::default();
    let repaired = repair(&env(&sys), &mut ui).unwrap();
    assert_eq!(repaired.applied, vec![Action::InstallService], "{:?}", ui.lines);
    assert_eq!(*sys.applied.borrow(), vec![Action::InstallService], "one install for the service and the daemon");
    assert!(repaired.outcomes.iter().all(|o| o.status == Status::Pass), "{:#?}", repaired.outcomes);
    assert_eq!(outro(&env(&sys), &repaired), "Everything is set.");
    assert_eq!(exit_code(&repaired.outcomes), 0);

    let before = sys.writes();
    let mut again = Recorded::default();
    let second = repair(&env(&sys), &mut again).unwrap();
    assert!(second.applied.is_empty());
    assert_eq!(sys.writes(), before, "a second run writes nothing");
    assert_eq!(outro(&env(&sys), &second), "Nothing to change.");
    assert!(again.lines.iter().any(|l| l == "✓ This Mac: already set"), "{:?}", again.lines);
}

#[test]
fn fix_applies_each_automatic_repair_and_checks_again() {
    english();
    let sys = Fake::healthy();
    *sys.service_config.borrow_mut() = false;
    *sys.marketplace.borrow_mut() = false;
    let mut ui = Recorded::default();
    let repaired = repair(&env(&sys), &mut ui).unwrap();
    assert_eq!(repaired.applied, vec![Action::PrepareIdentity, Action::RepairPlugin]);
    assert_eq!(find(&repaired.outcomes, "identity").status, Status::Pass);
    assert_eq!(find(&repaired.outcomes, "plugin").status, Status::Pass);
    assert!(ui.lines.iter().any(|l| l == "progress Setting up the Claude plugin…"), "{:?}", ui.lines);
}

#[test]
fn plain_doctor_never_repairs() {
    let sys = Fake::healthy().stopped();
    let outcomes = diagnose(&env(&sys));
    assert!(sys.applied.borrow().is_empty());
    assert_eq!(exit_code(&outcomes), 4);
}

#[test]
fn a_signed_out_claude_asks_nothing_and_waits_for_the_person_to_sign_in_with_claude() {
    english();
    let sys = Fake::healthy();
    *sys.signed_in.borrow_mut() = Ok(false);
    let mut ui = Recorded::default();
    let repaired = repair(&env(&sys), &mut ui).unwrap();
    assert!(sys.applied.borrow().is_empty());
    assert!(!ui.lines.iter().any(|line| line.starts_with("ask ")), "{:?}", ui.lines);
    assert_eq!(exit_code(&repaired.outcomes), 3);
    assert_eq!(outro(&env(&sys), &repaired), "Not finished.\nNext: run claude in Terminal and sign in with /login, then alondra doctor");
}

#[test]
fn a_question_answered_no_changes_nothing() {
    let sys = Fake::healthy();
    *sys.relay.borrow_mut() = false;
    let mut ui = Recorded { answers: vec![Some(false)], ..Default::default() };
    repair(&relay_env(&sys), &mut ui).unwrap();
    assert!(sys.applied.borrow().is_empty());
}

#[test]
fn a_question_answered_yes_applies_its_repair() {
    let sys = Fake::healthy();
    *sys.relay.borrow_mut() = false;
    let mut ui = Recorded { answers: vec![Some(true)], ..Default::default() };
    let repaired = repair(&relay_env(&sys), &mut ui).unwrap();
    assert_eq!(*sys.applied.borrow(), vec![Action::EnableRelay]);
    assert_eq!(exit_code(&repaired.outcomes), 0);
}

#[test]
fn yes_accepts_every_question_and_the_proposed_folder_without_asking() {
    english();
    let root = crate::test_support::Directory::new();
    let cwd = root.join("Projects");
    folder(&cwd, 2);
    let sys = new_mac(&cwd);
    let yes = Env { yes: true, ..wizard_env(&sys) };
    let mut ui = Recorded::default();
    let repaired = repair(&yes, &mut ui).unwrap();
    assert!(!ui.lines.iter().any(|l| l.starts_with("ask ") || l.starts_with("select ")), "{:?}", ui.lines);
    assert_eq!(*sys.applied.borrow(), vec![Action::SetProjects, Action::PrepareIdentity, Action::InstallService, Action::EnableRelay]);
    assert_eq!(*sys.options.borrow(), Some(format!("projects_root = {:?}\n[accounts]\nconnected = []\n", cwd.display().to_string())));
    assert_eq!(exit_code(&repaired.outcomes), 0);
}

#[test]
fn yes_without_a_person_leaves_the_browser_sign_ins_for_one() {
    english();
    let sys = Fake::healthy();
    *sys.relay.borrow_mut() = false;
    let yes = Env { yes: true, ..relay_env(&sys) };
    repair(&yes, &mut Plain { out: vec![] }).unwrap();
    assert!(sys.applied.borrow().is_empty());

    let mut ui = Recorded::default();
    repair(&yes, &mut ui).unwrap();
    assert_eq!(*sys.applied.borrow(), vec![Action::EnableRelay], "with a person at the terminal --yes signs in to the relay: {:?}", ui.lines);
}

#[test]
fn only_and_skip_run_just_the_checks_they_name() {
    english();
    let sys = Fake::healthy();
    *sys.service_config.borrow_mut() = false;
    *sys.marketplace.borrow_mut() = false;
    let only = Env { select: Selection::Only(vec!["plugin".into()]), ..env(&sys) };
    let ids: Vec<&str> = diagnose(&only).iter().map(|o| o.id).collect();
    assert_eq!(ids, ["plugin"]);
    let repaired = repair(&only, &mut Recorded::default()).unwrap();
    assert_eq!(repaired.applied, vec![Action::RepairPlugin], "identity is not repaired outside --only");

    let skip = Env { select: Selection::Skip(vec!["identity".into(), "validate".into()]), ..env(&sys) };
    let ids: Vec<&str> = diagnose(&skip).iter().map(|o| o.id).collect();
    assert!(!ids.contains(&"identity") && !ids.contains(&"validate") && ids.contains(&"service"), "{ids:?}");
    assert!(check_ids().contains(&"service") && check_ids().contains(&"relay"));
}

#[test]
fn the_crash_report_knows_every_check_by_its_id() {
    assert_eq!(check_ids(), alondra_client_port::report::CHECK_IDS, "the ids doctor.json may carry are the checks, in order");
}

#[test]
fn without_a_terminal_nothing_is_asked_and_json_says_the_next_step() {
    english();
    let sys = Fake::healthy();
    *sys.signed_in.borrow_mut() = Ok(false);
    let mut out = vec![];
    let repaired = repair(&env(&sys), &mut Plain { out: &mut out }).unwrap();
    assert!(sys.applied.borrow().is_empty());
    assert_eq!(exit_code(&repaired.outcomes), 3);
    let doc = report(&repaired.outcomes, None);
    assert_eq!(doc["next_step"], "run claude in Terminal and sign in with /login, then alondra doctor");
    let text = String::from_utf8(out).unwrap();
    assert!(text.contains("✗ Claude Code sign-in: not signed in\n  → run claude in Terminal and sign in with /login, then alondra doctor"), "{text}");
    assert!(text.contains("✓ Claude Code: 2.1.321"), "{text}");
}

#[test]
fn a_service_that_does_not_start_shows_why_and_offers_to_try_again() {
    english();
    let mut sys = Fake::healthy().stopped();
    sys.startup = Some(Record { failures: 3, last_at: 1, reason: "database migration 41 failed".into(), version: "0.4.0".into() });
    *sys.starts_failing.borrow_mut() = 1;
    let mut ui = Recorded { choices: vec![Some(0)], ..Default::default() };
    let repaired = repair(&env(&sys), &mut ui).unwrap();
    assert_eq!(*sys.applied.borrow(), vec![Action::InstallService, Action::InstallService]);
    assert!(ui.lines.contains(&"note Last start failed 3 times: database migration 41 failed".to_string()), "{:?}", ui.lines);
    assert!(ui.lines.contains(&"note   line 12".to_string()) && !ui.lines.contains(&"note   line 2".to_string()), "the last 10 lines: {:?}", ui.lines);
    assert_eq!(exit_code(&repaired.outcomes), 0);

    let sys = Fake::healthy().stopped();
    *sys.starts_failing.borrow_mut() = 1;
    let mut ui = Recorded { choices: vec![Some(2)], ..Default::default() };
    let stopped = repair(&env(&sys), &mut ui).unwrap();
    assert_eq!(*sys.applied.borrow(), vec![Action::InstallService]);
    assert_eq!(exit_code(&stopped.outcomes), 4);
}

#[test]
fn exit_codes_put_a_silent_daemon_first_then_breakage_then_a_person() {
    let o = |id: &'static str, status, fix| Outcome { id, name: id, group: Group::Service, status, detail: String::new(), fix };
    let ask = || Some(Fix::Ask { question: String::new(), default: true, action: Action::EnableRelay, instead: String::new() });
    let down = o("alondrad", Status::Fail, Some(Fix::Auto(Action::RestartService)));
    let broken = o("config", Status::Fail, Some(Fix::Manual("fix ~/.alondra/config.toml".into())));
    let person = o("claude.signin", Status::Fail, ask());
    let warning = o("update", Status::Warn, None);
    assert_eq!(exit_code(&[down.clone(), broken.clone(), person.clone()]), 4);
    assert_eq!(exit_code(&[broken.clone(), person.clone()]), 1);
    assert_eq!(exit_code(&[person, warning.clone()]), 3);
    assert_eq!(exit_code(&[o("claude.signin", Status::Fail, Some(Fix::Person("claude".into())))]), 3, "signing in waits for the person");
    assert_eq!(exit_code(&[warning]), 0);
}

#[test]
fn json_keeps_todays_fields_and_adds_schema_id_fixable_and_next_step() {
    english();
    let sys = Fake::healthy().stopped();
    let doc = report(&diagnose(&env(&sys)), None);
    assert_eq!(doc["schema"], "alondra.doctor/1");
    assert_eq!(doc["ok"], false);
    let daemon = doc["checks"].as_array().unwrap().iter().find(|c| c["id"] == "alondrad").unwrap();
    assert_eq!(daemon["check"], "alondrad");
    assert_eq!(daemon["status"], "fail");
    assert_eq!(daemon["detail"], "connection refused");
    assert_eq!(daemon["fix"], "alondra doctor --fix");
    assert_eq!(daemon["fixable"], true);
    assert_eq!(doc["next_step"], "alondra doctor --fix");
    assert_eq!(report(&diagnose(&env(&Fake::healthy())), None)["next_step"], Value::Null);
    let target = json!({"program": "/opt/homebrew/opt/alondra/bin/alondrad", "profile_mode": "implicit"});
    let doc = report(&diagnose(&env(&Fake::healthy())), Some(target.clone()));
    let checks = doc["checks"].as_array().unwrap();
    assert_eq!(checks.iter().find(|c| c["id"] == "service").unwrap()["install"], target);
    assert!(checks.iter().filter(|c| c["id"] != "service").all(|c| c.get("install").is_none()));
}

#[test]
fn test_push_goes_to_the_device_used_most_recently_and_is_remembered() {
    english();
    let mut sys = Fake::healthy();
    sys.devices = vec![
        json!({"id": "ipad", "name": "iPad", "created_at": 9, "last_seen": 3}),
        json!({"id": "phone-1", "name": "iPhone", "created_at": 1, "last_seen": 7}),
        json!({"id": "new", "name": "Mac", "created_at": 5, "last_seen": null}),
    ];
    *sys.memory.borrow_mut() = Memory::default();
    let sent = test_push(&env(&sys));
    assert_eq!(sent.code, 0);
    assert_eq!(*sys.pushed.borrow(), vec!["phone-1".to_string()]);
    assert_eq!(sent.detail, "Test notification sent to “iPhone”. Check that it arrived.");
    assert_eq!(sys.memory().test_push.map(|t| (t.device, t.at)), Some(("phone-1".into(), 86_400_000)));
    assert_eq!(find(&diagnose(&env(&sys)), "notifications").status, Status::Pass);
}

#[test]
fn test_push_exit_codes() {
    let no_relay = Fake::healthy();
    *no_relay.relay.borrow_mut() = false;
    let r = test_push(&env(&no_relay));
    assert_eq!((r.code, r.next.as_deref()), (3, Some("alondra relay on")));
    assert!(no_relay.pushed.borrow().is_empty());
    assert_eq!(test_push(&env(&Fake::healthy().stopped())).code, 4);
    let mut alone = Fake::healthy();
    alone.devices.clear();
    assert_eq!(test_push(&env(&alone)).code, 3);
    let mut refused = Fake::healthy();
    refused.push = Err("device has no active push binding".into());
    let r = test_push(&env(&refused));
    assert_eq!((r.code, r.detail.as_str()), (1, "device has no active push binding"));
    assert!(refused.remembered.borrow().is_empty());
}

#[test]
fn grouped_output_aligns_details_and_fixes_in_one_column() {
    english();
    let sys = Fake::healthy();
    sys.memory.borrow_mut().test_push = None;
    let lines = render::grouped("Alondra 0.4.0 on Ana's Mac", &diagnose(&env(&sys)));
    assert_eq!(lines[0], "Alondra 0.4.0 on Ana's Mac");
    for group in ["Service", "Claude", "Devices"] {
        assert!(lines.contains(&group.to_string()), "{lines:#?}");
    }
    assert_eq!(lines.last().unwrap(), "1 warning. Nothing is broken.");
    let column = |needle: &str| lines.iter().find_map(|l| l.find(needle).map(|at| l[..at].chars().count())).unwrap_or_else(|| panic!("{needle}: {lines:#?}"));
    assert_eq!(column("never tested on a device"), column("→ alondra doctor --test-push"));
    assert_eq!(column("never tested on a device"), column("answers on port 47800"));
}

#[test]
fn doctor_never_checks_or_mentions_tuicr() {
    english();
    let sys = Fake::healthy();
    let outcomes = diagnose(&env(&sys));
    assert!(outcomes.iter().all(|o| o.id != "tuicr"), "{:?}", outcomes.iter().map(|o| o.id).collect::<Vec<_>>());
    let lines = render::grouped("Alondra 0.4.0 on Ana's Mac", &outcomes);
    assert!(!lines.iter().any(|l| l.contains("tuicr") || l == "Tools"), "{lines:#?}");
}

#[test]
fn the_summary_counts_problems_and_warnings() {
    english();
    let o = |status| Outcome { id: "x", name: "x", group: Group::Service, status, detail: String::new(), fix: None };
    assert_eq!(render::summary(&[o(Status::Pass)]), "Nothing is broken.");
    assert_eq!(render::summary(&[o(Status::Warn), o(Status::Warn)]), "2 warnings. Nothing is broken.");
    assert_eq!(render::summary(&[o(Status::Fail), o(Status::Warn)]), "1 problem, 1 warning.");
    crate::i18n::set_for_this_thread(Lang::Es);
    assert_eq!(render::summary(&[o(Status::Fail), o(Status::Fail)]), "2 problemas.");
}

#[test]
fn after_an_update_only_the_checks_that_need_something_are_listed() {
    english();
    let o = |name, status, detail: &str, fix: Option<Fix>| Outcome { id: "x", name, group: Group::Service, status, detail: detail.into(), fix };
    assert_eq!(render::after_update(&[o("config", Status::Pass, "read", None)]), ["  ✓ Nothing is broken."]);
    let lines = render::after_update(&[
        o("config", Status::Pass, "read", None),
        o("devices", Status::Warn, "no device paired", Some(Fix::Manual("open Alondra on your iPhone".into()))),
        o("plugin", Status::Fail, "not registered", Some(Fix::Manual("alondra doctor --fix".into()))),
    ]);
    assert_eq!(lines, [
        "  ✗ 1 problem, 1 warning.",
        "    ! devices  no device paired",
        "               → open Alondra on your iPhone",
        "    ✗ plugin   not registered",
        "               → alondra doctor --fix",
        "    alondra doctor shows every check",
    ]);
    assert_eq!(render::after_update(&[o("devices", Status::Warn, "none", None)])[0], "  ! 1 warning. Nothing is broken.");
}

#[test]
fn doctor_json_keeps_the_key_it_was_written_with() {
    let memory = Memory { plugin: Some(PluginPass { fingerprint: "fp".into(), at: 7 }), test_push: None, worktrees_on_system_disk: false };
    let text = serde_json::to_string(&memory).unwrap();
    assert!(text.contains(r#""mods":{"fingerprint":"fp","at":7}"#), "{text}");
    assert_eq!(serde_json::from_str::<Memory>(&text).unwrap(), memory);
}

#[test]
fn the_day_of_a_timestamp() {
    assert_eq!(day(alondra_core::now_millis()).len(), 10);
}

fn repo(dir: &Path) {
    std::fs::create_dir_all(dir.join(".git")).unwrap();
}

fn folder(path: &Path, repos: usize) {
    std::fs::create_dir_all(path).unwrap();
    for n in 0..repos {
        repo(&path.join(format!("app-{n}")));
    }
}

fn paths(proposal: &projects::Proposal) -> Vec<(PathBuf, usize)> {
    proposal.folders.iter().map(|f| (f.path.clone(), f.repos)).collect()
}

#[test]
fn the_cwd_with_repos_is_proposed_alone() {
    let root = crate::test_support::Directory::new();
    let (home, cwd) = (root.join("home"), root.join("home/Projects"));
    folder(&cwd, 3);
    let proposal = projects::propose(&cwd, &home);
    assert_eq!(paths(&proposal), vec![(cwd, 3)]);
    assert_eq!(proposal.refused, None);
}

#[test]
fn from_home_the_subfolder_with_most_repos_comes_second() {
    english();
    let root = crate::test_support::Directory::new();
    let home = root.join("home");
    folder(&home.join("Projects"), 3);
    folder(&home.join("Other"), 1);
    folder(&home.join("Documents"), 0);
    let proposal = projects::propose(&home, &home);
    assert_eq!(paths(&proposal), vec![(home.clone(), 0), (home.join("Projects"), 3)]);
    assert_eq!(projects::label(&proposal.folders[0], &home), "~ · no repos at the top level");
    assert_eq!(projects::label(&proposal.folders[1], &home), "~/Projects · 3 repos");
}

#[test]
fn inside_one_repo_its_parent_comes_second() {
    let root = crate::test_support::Directory::new();
    let home = root.join("home");
    folder(&home.join("Projects"), 4);
    let cwd = home.join("Projects/app-0");
    assert_eq!(paths(&projects::propose(&cwd, &home)), vec![(cwd.clone(), 0), (home.join("Projects"), 4)]);
}

#[test]
fn a_folder_without_repos_gets_the_best_one_in_home() {
    let root = crate::test_support::Directory::new();
    let home = root.join("home");
    folder(&home.join("code"), 2);
    let cwd = home.join("Downloads");
    folder(&cwd, 0);
    assert_eq!(paths(&projects::propose(&cwd, &home)), vec![(cwd, 0), (home.join("code"), 2)]);
}

#[test]
fn a_folder_outside_home_is_accepted_and_only_the_root_is_refused() {
    let root = crate::test_support::Directory::new();
    let (home, outside) = (root.join("home"), root.join("Volumes/work"));
    folder(&home, 0);
    folder(&outside, 2);
    assert_eq!(paths(&projects::propose(&outside, &home)), vec![(outside, 2)]);
    let refused = projects::propose(Path::new("/"), &home);
    assert!(refused.folders.is_empty(), "nothing is the default for /");
    assert!(refused.refused.is_some());
}

/// A Mac set up nowhere: no config, no service, no identity, no projects folder, no relay.
fn new_mac(cwd: &Path) -> Fake {
    let mut sys = Fake::healthy().stopped();
    *sys.config_text.borrow_mut() = None;
    *sys.service_config.borrow_mut() = false;
    *sys.relay.borrow_mut() = false;
    *sys.options.borrow_mut() = None;
    sys.memory.borrow_mut().worktrees_on_system_disk = false;
    sys.devices.clear();
    sys.cwd = cwd.to_path_buf();
    sys
}

fn wizard_env(sys: &Fake) -> Env<'_> {
    Env { sys, deep: false, first_run: true, yes: false, select: Selection::All }
}

fn in_order(lines: &[String], expected: &[&str]) {
    let mut at = 0;
    for want in expected {
        match lines[at..].iter().position(|l| l.starts_with(want)) {
            Some(found) => at += found + 1,
            None => panic!("{want:?} missing or out of order in {lines:#?}"),
        }
    }
}

#[test]
fn the_wizard_asks_for_the_folder_and_the_relay_in_the_order_of_the_screens() {
    english();
    let root = crate::test_support::Directory::new();
    let cwd = root.join("Projects");
    folder(&cwd, 2);
    let sys = new_mac(&cwd);
    let mut ui = Recorded { choices: vec![Some(0), Some(1)], answers: vec![Some(true)], ..Default::default() };
    let repaired = repair(&wizard_env(&sys), &mut ui).unwrap();
    in_order(&ui.lines, &[
        "✓ This Mac: macOS 26.1 · Apple Silicon · Homebrew",
        "! AI providers: No AI provider is connected.",
        "select Projects folder — where your git repos live. You can change it later in the app.",
        "✓ Projects folder: ",
        "select Worktrees folder [Create a dedicated volume | Keep using the system disk]",
        "✓ Worktrees folder: New worktrees:",
        "progress Starting the background service…",
        "✓ Background service: running on port 47800",
        "✓ Ready for your devices",
        "ask Turn on notifications and access away from home? It needs an Alondra account and opens your browser.",
        "✓ Notifications and access away from home: on",
    ]);
    assert!(ui.lines.iter().any(|l| l.contains(&format!("{} · 2 repos", cwd.display()))), "{:?}", ui.lines);
    assert!(!ui.lines.iter().any(|l| l.contains("Devices")), "the wizard waits for a device instead: {:?}", ui.lines);
    assert_eq!(*sys.applied.borrow(), vec![Action::SetProjects, Action::PrepareIdentity, Action::InstallService, Action::EnableRelay]);
    let options = alondra_core::options::OptionsFile::parse(sys.options.borrow().as_deref().unwrap()).unwrap();
    assert_eq!(options.projects_root.as_deref(), cwd.to_str());
    assert!(options.accounts.connected_providers().is_empty());
    assert!(sys.claude_calls.borrow().is_empty(), "fresh setup must not probe an unselected provider");
    assert_eq!(exit_code(&repaired.outcomes), 0);
    assert_eq!(outro(&wizard_env(&sys), &repaired), "Alondra is running. Open it on your iPhone or on this Mac.");
}

#[test]
fn no_to_the_relay_leaves_the_local_network_and_says_how_to_turn_it_on() {
    english();
    let root = crate::test_support::Directory::new();
    let cwd = root.join("Projects");
    folder(&cwd, 1);
    let sys = new_mac(&cwd);
    let mut ui = Recorded { choices: vec![Some(0)], answers: vec![Some(false)], ..Default::default() };
    let repaired = repair(&wizard_env(&sys), &mut ui).unwrap();
    assert!(ui.lines.contains(&"! Notifications and access away from home: off — local network only → alondra relay on".to_string()), "{:?}", ui.lines);
    assert!(!sys.applied.borrow().contains(&Action::EnableRelay));
    assert_eq!(exit_code(&repaired.outcomes), 0, "local network only is a choice, not a failure");
}

#[test]
fn another_folder_can_be_typed_and_the_root_or_a_file_is_refused() {
    english();
    let root = crate::test_support::Directory::new();
    let cwd = root.join("home");
    folder(&cwd, 0);
    std::fs::write(cwd.join("notes.txt"), "keep").unwrap();
    let sys = new_mac(&cwd);
    let mut ui = Recorded {
        choices: vec![Some(2)],
        typed: vec![Some("/".into()), Some("notes.txt".into()), Some("work".into())],
        answers: vec![Some(true)],
        ..Default::default()
    };
    repair(&wizard_env(&sys), &mut ui).unwrap();
    assert!(ui.lines.iter().any(|l| l.starts_with("note / can't be the projects folder")), "{:?}", ui.lines);
    assert!(ui.lines.iter().any(|l| l.contains("notes.txt is not a directory")), "{:?}", ui.lines);
    assert_eq!(*sys.options.borrow(), Some(format!("projects_root = {:?}\n[accounts]\nconnected = []\n", cwd.join("work").display().to_string())));
}

#[test]
fn from_the_root_there_is_no_default_and_the_folder_is_typed() {
    english();
    let root = crate::test_support::Directory::new();
    let typed = root.join("Projects");
    folder(&typed, 0);
    let sys = new_mac(Path::new("/"));
    let mut ui = Recorded { typed: vec![Some(typed.display().to_string())], answers: vec![Some(true)], ..Default::default() };
    repair(&wizard_env(&sys), &mut ui).unwrap();
    assert!(!ui.lines.iter().any(|l| l.starts_with("select Projects folder")), "no list to accept by mistake: {:?}", ui.lines);
    assert!(ui.lines.iter().any(|l| l.starts_with("note / can't be the projects folder")), "{:?}", ui.lines);
    assert_eq!(*sys.options.borrow(), Some(format!("projects_root = {:?}\n[accounts]\nconnected = []\n", typed.display().to_string())));
}

#[test]
fn without_a_terminal_the_cwd_is_used_and_said() {
    english();
    let root = crate::test_support::Directory::new();
    let cwd = root.join("Projects");
    folder(&cwd, 0);
    let sys = new_mac(&cwd);
    *sys.config_text.borrow_mut() = Some(String::new());
    let mut out = vec![];
    repair(&env(&sys), &mut Plain { out: &mut out }).unwrap();
    let text = String::from_utf8(out).unwrap();
    assert!(text.contains(&format!("  projects folder: {} (cwd)", cwd.display())), "{text}");
    assert_eq!(*sys.options.borrow(), Some(format!("projects_root = {:?}\n[accounts]\nconnected = []\n", cwd.display().to_string())));
}

#[test]
fn a_saved_folder_is_kept_and_one_that_is_gone_is_asked_again() {
    english();
    let root = crate::test_support::Directory::new();
    let (home, saved) = (root.join("home"), root.join("home/Projects"));
    folder(&saved, 2);
    let file = Path::new("/h/.alondra/options.toml");
    let text = format!("projects_root = {:?}\n", saved.display().to_string());
    let kept = projects::projects_check(Some(&text), file, &home, &home, true);
    assert_eq!((kept.status, kept.detail.as_str()), (Status::Pass, "~/Projects (2 repos)"), "a valid saved folder is never asked again");
    let gone = projects::projects_check(Some("projects_root = \"/nowhere-alondra\"\n"), file, &home, &home, false);
    assert_eq!(gone.status, Status::Fail);
    assert!(matches!(gone.fix, Some(Fix::Choose { .. })));
    assert_eq!(gone.next_step(), "alondra config set projects_root <folder>");
    let unset = projects::projects_check(None, file, &home, &home, false);
    assert_eq!(unset.status, Status::Pass, "a configured Mac without one runs on ~/Projects");
    assert_eq!(projects::projects_check(None, file, &home, &home, true).status, Status::Fail, "a first install always asks");
}

/// The shape of the Mac this was written on: Homebrew, the `com.bitomule.alondra` label, a
/// projects folder, the relay on and twelve devices.
fn like_this_mac(projects: &Path) -> Fake {
    let mut sys = Fake::healthy();
    sys.service.borrow_mut().label = "com.bitomule.alondra".into();
    *sys.options.borrow_mut() = Some(format!("projects_root = {:?}\n", projects.display().to_string()));
    sys.devices = (1..=12).map(|n| json!({"id": format!("d-{n}"), "name": format!("Device {n}"), "created_at": n})).collect();
    sys.memory.borrow_mut().test_push = Some(TestPush { device: "d-1".into(), name: "Device 1".into(), at: 0 });
    sys
}

#[test]
fn an_install_like_this_macs_has_nothing_to_change() {
    english();
    let root = crate::test_support::Directory::new();
    let projects = root.join("Projects");
    folder(&projects, 3);
    let sys = like_this_mac(&projects);
    let mut ui = Recorded::default();
    let repaired = repair(&env(&sys), &mut ui).unwrap();
    assert_eq!(outro(&env(&sys), &repaired), "Nothing to change.");
    assert_eq!(sys.writes(), 0, "{:?}", sys.applied.borrow());
    assert!(!ui.lines.iter().any(|l| l.starts_with("ask") || l.starts_with("select") || l.starts_with("input")), "{:?}", ui.lines);
    assert_eq!(ui.lines, vec![
        "✓ This Mac: already set",
        "✓ Claude Code: 2.1.321",
        "✓ Claude Code sign-in: signed in",
        "✓ Worktrees folder: New worktrees: <repo>/.claude/worktrees (system disk)",
        "✓ Background service: running (com.bitomule.alondra)",
        "✓ Claude plugin: already set",
        "✓ Devices: 12 paired · away from home: on",
    ]);
}

#[test]
fn every_check_belongs_to_exactly_one_step() {
    for check in checks::CHECKS {
        let steps: Vec<&str> = wizard::steps().iter().filter(|s| s.checks.contains(&check.id)).map(|s| s.name).collect();
        assert_eq!(steps.len(), 1, "{} is in {steps:?}", check.id);
    }
}

#[test]
fn alondra_opens_the_wizard_only_on_a_mac_never_set_up_with_someone_to_ask() {
    let never = || -> bool { panic!("a Mac never set up is not asked about its daemon") };
    assert_eq!(launch_decision(false, true, false, never, || None), Launch::Wizard);
    assert_eq!(launch_decision(false, false, false, never, || None), Launch::NotSetUp);
    assert_eq!(launch_decision(false, true, true, never, || None), Launch::NotSetUp, "a node never gets the wizard");
    assert_eq!(launch_decision(true, true, false, || true, || None), Launch::Tui);
    assert_eq!(launch_decision(true, true, false, || false, || None), Launch::OfferRepair);
    assert_eq!(launch_decision(true, true, false, || false, || Some("disk full".into())), Launch::StartFailed("disk full".into()));
    assert_eq!(launch_decision(true, false, false, || false, || None), Launch::Down);
}

#[test]
#[cfg_attr(not(target_os = "macos"), ignore = "reads the launchd plist with plutil")]
fn set_up_means_a_config_or_a_launch_agent_for_alondrad() {
    let root = crate::test_support::Directory::new();
    let (home, agents) = (root.join(".alondra"), root.join("LaunchAgents"));
    assert!(!configured(&home, Some(&agents)), "nothing at all");
    std::fs::create_dir_all(&agents).unwrap();
    let agent = |program: &str| format!(r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict><key>ProgramArguments</key><array><string>{program}</string></array></dict></plist>"#);
    std::fs::write(agents.join("com.other.plist"), agent("/usr/bin/true")).unwrap();
    assert!(!configured(&home, Some(&agents)), "another app's agent");
    std::fs::write(agents.join("com.bitomule.alondra.plist"), agent("/opt/homebrew/opt/alondra/bin/alondrad")).unwrap();
    assert!(configured(&home, Some(&agents)));
    assert!(!configured(&home, None), "the sandbox looks only at its own home");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::write(home.join("config.toml"), "name = \"MacBook Pro\"\n").unwrap();
    assert!(configured(&home, None));
}

struct Phone {
    pending: RefCell<Vec<devices_wait::Request>>,
    expired: Vec<String>,
    decisions: RefCell<Vec<(String, bool)>>,
}

impl devices_wait::Pairings for Phone {
    fn pending(&self) -> Vec<devices_wait::Request> {
        self.pending.borrow().clone()
    }
    fn decide(&self, id: &str, allow: bool) -> devices_wait::Decided {
        self.decisions.borrow_mut().push((id.into(), allow));
        self.pending.borrow_mut().retain(|r| r.id != id);
        if self.expired.iter().any(|e| e == id) { devices_wait::Decided::Expired } else { devices_wait::Decided::Done }
    }
}

struct Clock {
    now: RefCell<Duration>,
    enter_at: Option<Duration>,
}

impl devices_wait::Clock for Clock {
    fn elapsed(&self) -> Duration {
        *self.now.borrow()
    }
    fn pause(&self, how_long: Duration) {
        *self.now.borrow_mut() += how_long;
    }
    fn finished(&self) -> bool {
        self.enter_at.is_some_and(|at| *self.now.borrow() >= at)
    }
}

fn request(id: &str, name: &str) -> devices_wait::Request {
    devices_wait::Request { id: id.into(), name: name.into(), code: "482913".into() }
}

fn phone(requests: Vec<devices_wait::Request>, expired: &[&str]) -> Phone {
    Phone { pending: RefCell::new(requests), expired: expired.iter().map(|s| s.to_string()).collect(), decisions: RefCell::new(vec![]) }
}

#[test]
fn each_request_is_shown_alone_with_its_code_and_only_a_yes_allows_it() {
    english();
    let phone = phone(vec![request("a", "iPhone de Ana"), request("b", "iPad")], &[]);
    let clock = Clock { now: RefCell::new(Duration::ZERO), enter_at: Some(Duration::from_secs(10)) };
    let mut ui = Recorded { answers: vec![Some(true), Some(false)], ..Default::default() };
    let allowed = devices_wait::wait(&phone, &mut ui, &clock).unwrap();
    assert_eq!(allowed, 1);
    assert_eq!(*phone.decisions.borrow(), vec![("a".to_string(), true), ("b".to_string(), false)]);
    in_order(&ui.lines, &[
        "progress Waiting for your iPhone… open Alondra on it. Press Enter to finish.",
        "ask Allow “iPhone de Ana”? Code 482 913 — allow only if it shows the same code.",
        "ask Allow “iPad”? Code 482 913 — allow only if it shows the same code.",
    ]);
}

#[test]
fn an_expired_request_says_so_and_the_wait_goes_on() {
    english();
    let phone = phone(vec![request("old", "iPhone")], &["old"]);
    let clock = Clock { now: RefCell::new(Duration::ZERO), enter_at: Some(Duration::from_secs(3)) };
    let mut ui = Recorded { answers: vec![Some(true)], ..Default::default() };
    assert_eq!(devices_wait::wait(&phone, &mut ui, &clock).unwrap(), 0);
    assert!(ui.lines.contains(&"note That request expired — ask again from the device.".to_string()), "{:?}", ui.lines);
    assert_eq!(ui.lines.last().map(String::as_str), Some("progress Waiting for your iPhone… open Alondra on it. Press Enter to finish."));
}

#[test]
fn after_a_minute_without_requests_the_network_hint_shows_and_five_minutes_end_the_wait() {
    english();
    let phone = phone(vec![], &[]);
    let clock = Clock { now: RefCell::new(Duration::ZERO), enter_at: None };
    let mut ui = Recorded::default();
    devices_wait::wait(&phone, &mut ui, &clock).unwrap();
    let hints: Vec<_> = ui.lines.iter().filter(|l| l.starts_with("note Not showing up?")).collect();
    assert_eq!(hints.len(), 1, "{:?}", ui.lines);
    assert_eq!(*clock.now.borrow(), devices_wait::LIMIT);
}

#[test]
fn a_mac_devices_reach_only_through_the_relay_warns_with_the_reason_and_the_router_step() {
    english();
    let health = |reachability: Value| json!({"version": "0.2.79", "iroh": {"endpoint": "abc", "reachability": reachability}});
    assert!(direct_check(&json!({"version": "0.2.78"})).is_none(), "an older daemon says nothing");
    assert!(direct_check(&health(Value::Null)).is_none(), "nor one whose endpoint is not up");

    let relay_only = direct_check(&health(json!({"verdict": "relay_only", "confirmed": false,
        "reasons": ["router_offers_no_mapping", "no_ipv6", "a_code_from_later"], "port": 47811, "lan_ip": "192.168.1.20"}))).unwrap();
    assert_eq!(relay_only.status, Status::Warn);
    assert_eq!(relay_only.detail,
        "away from home, devices go through the relay: the router doesn't open ports by itself (UPnP, NAT-PMP or PCP); no IPv6");
    assert_eq!(relay_only.fix,
        Some(Fix::Manual("turn on UPnP or NAT-PMP in your router's settings, or forward UDP port 47811 to 192.168.1.20".into())));

    let refused = direct_check(&health(json!({"verdict": "relay_only", "reasons": ["no_port_mapping"], "port": 47811, "lan_ip": "192.168.1.20"}))).unwrap();
    assert_eq!(refused.fix, Some(Fix::Manual(
        "check in your router's settings that UPnP or NAT-PMP is fully on for this Mac, or forward UDP port 47811 to 192.168.1.20".into())));

    let reachable = direct_check(&health(json!({"verdict": "reachable", "confirmed": true, "reasons": []}))).unwrap();
    assert_eq!((reachable.status, reachable.detail.as_str()), (Status::Pass, "devices away from home connect directly"));

    let denied = direct_check(&health(json!({"verdict": "reachable", "reasons": ["local_network_denied"]}))).unwrap();
    assert_eq!(denied.status, Status::Warn);
    assert!(matches!(&denied.fix, Some(Fix::Manual(step)) if step.contains("Local Network")), "{:?}", denied.fix);

    let unknown = direct_check(&health(json!({"verdict": "unknown", "reasons": ["relay_off"]}))).unwrap();
    assert_eq!((unknown.status, unknown.detail.as_str()), (Status::Pass, "not checked: the relay is off"));
}

#[test]
fn the_direct_connection_check_speaks_spanish() {
    crate::i18n::set_for_this_thread(Lang::Es);
    let found = direct_check(&json!({"iroh": {"reachability": {"verdict": "relay_only", "reasons": ["symmetric_nat"], "port": 47811}}})).unwrap();
    assert_eq!(found.detail, "fuera de casa, los dispositivos van por el relay: el router cambia el puerto para cada destino");
    assert_eq!(found.fix, Some(Fix::Manual("activa UPnP o NAT-PMP en los ajustes del router".into())));
}

#[test]
fn codex_only_diagnostics_do_not_probe_claude_or_require_its_plugin() {
    english(); let mut sys = Fake::healthy();
    *sys.options.borrow_mut() = Some("[accounts]\nconnected = [\"codex\"]\n".into());
    sys.claude.borrow_mut().clear();*sys.signed_in.borrow_mut() = Err("Claude absent".into()); *sys.marketplace.borrow_mut() = false;
    sys.tools.insert("codex".into(), "codex-cli 0.163.0".into());
    sys.health.borrow_mut().as_mut().unwrap()["provider_accounts"] = json!([{"provider":"codex","enabled":true,"state":"signed_in"}]);
    let env = Env { sys: &sys, deep: false, first_run: false, yes: false, select: Selection::All };
    let outcomes = diagnose(&env);
    assert!(outcomes.iter().all(|outcome| !outcome.id.starts_with("claude") && !["plugin", "validate"].contains(&outcome.id)));
    assert!(sys.claude_calls.borrow().is_empty());
    assert_eq!(outcomes.iter().find(|outcome| outcome.id == "codex").unwrap().status, Status::Pass);
    assert_eq!(outcomes.iter().find(|outcome| outcome.id == "codex.signin").unwrap().status, Status::Pass);
}
#[test]
fn a_fresh_home_can_check_the_service_without_any_provider() {
    english(); let sys = Fake::healthy(); *sys.options.borrow_mut() = None;
    let env = Env { sys: &sys, deep: false, first_run: true, yes: false, select: Selection::All };
    let outcomes = diagnose(&env);
    assert!(outcomes.iter().any(|outcome| outcome.id == "providers" && outcome.status == Status::Warn));
    assert!(outcomes.iter().any(|outcome| outcome.id == "alondrad" && outcome.status == Status::Pass));
    assert!(outcomes.iter().all(|outcome| !outcome.id.starts_with("claude") && !outcome.id.starts_with("codex")));
    assert!(sys.claude_calls.borrow().is_empty());
}
#[test]
fn provider_onboarding_uses_the_explicit_choice_including_later() {
    let mut ui = Recorded { choices: vec![Some(0), Some(1), Some(2)], ..Default::default() };
    assert_eq!(choose_provider(&mut ui).unwrap(), Some(alondra_core::accounts::Provider::Codex));
    assert_eq!(choose_provider(&mut ui).unwrap(), Some(alondra_core::accounts::Provider::Claude));
    assert_eq!(choose_provider(&mut ui).unwrap(), None);
}

#[test]
fn a_service_on_another_version_than_the_installed_one_restarts_into_it_under_launchd_too() {
    english();
    let behind = ServiceView { running_version: Some("0.3.19".into()), installed_version: Some("0.3.20".into()), ..running() };
    let c = service_check(&behind);
    assert_eq!(c.status, Status::Warn);
    assert!(c.detail.contains("runs 0.3.19, but 0.3.20 is installed"), "{}", c.detail);
    assert_eq!(c.fix, Some(Fix::Auto(Action::RestartIntoInstalled)));
    let same = ServiceView { running_version: Some("0.3.20".into()), installed_version: Some("0.3.20".into()), ..running() };
    assert_eq!(service_check(&same).status, Status::Pass);
    let unknown = ServiceView { running_version: Some("0.3.20".into()), installed_version: None, ..running() };
    assert_eq!(service_check(&unknown).status, Status::Pass);
}

#[test]
fn a_disabled_service_is_named_while_the_daemon_runs_under_launchd() {
    english();
    let c = service_check(&ServiceView { disabled: true, ..running() });
    assert_eq!(c.status, Status::Warn);
    assert!(c.detail.contains("will not start again after this Mac restarts"), "{}", c.detail);
    assert_eq!(c.fix, Some(Fix::Auto(Action::EnableService)));
    let behind = ServiceView { disabled: true, running_version: Some("1".into()), installed_version: Some("2".into()), ..running() };
    assert_eq!(service_check(&behind).fix, Some(Fix::Auto(Action::RestartIntoInstalled)));
}

#[test]
fn a_daemon_holding_the_home_without_a_job_loaded_is_reclaimed_after_a_yes() {
    english();
    let holder = ServiceView { daemon: DaemonState::Silent, job_loaded: false, ..running() };
    let c = service_check(&holder);
    assert!(matches!(c.fix, Some(Fix::Ask { action: Action::ReclaimHome, default: true, .. })), "{:?}", c.fix);
    let loaded = ServiceView { daemon: DaemonState::Silent, ..running() };
    assert_eq!(service_check(&loaded).fix, Some(Fix::Auto(Action::RestartService)));
}

#[test]
fn a_started_service_must_answer_with_the_installed_version_under_launchd() {
    let info = |version: &str, supervised: Value| json!({"version": version, "supervised": supervised});
    assert_eq!(served(&info("0.3.20", json!(true)), Some("0.3.20"), true), Served::Running);
    assert_eq!(served(&info("0.3.19", json!(true)), Some("0.3.20"), true), Served::Version("0.3.19".into()));
    assert_eq!(served(&info("0.3.20", json!(false)), Some("0.3.20"), true), Served::OutsideLaunchd);
    assert_eq!(served(&info("0.3.20", json!(false)), Some("0.3.20"), false), Served::Running);
    assert_eq!(served(&json!({"version": "0.3.20"}), Some("0.3.20"), true), Served::Running);
    assert_eq!(served(&info("0.3.20", json!(true)), None, true), Served::Running);
}

#[test]
fn the_login_item_is_off_only_when_service_management_says_it_needs_approval() {
    use super::login_item::startup_item_of;
    assert_eq!(startup_item_of(Some(1)), StartupItem::Allowed);
    assert_eq!(startup_item_of(Some(2)), StartupItem::Off);
    for unclear in [Some(0), Some(3), Some(-1), Some(4), None] {
        assert_eq!(startup_item_of(unclear), StartupItem::Unknown, "{unclear:?}");
    }
}

#[test]
fn service_management_says_nothing_certain_about_a_plist_that_does_not_exist() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(super::login_item::startup_item(&dir.path().join("dev.alondra.missing.plist")), StartupItem::Unknown);
}

#[test]
fn only_a_login_item_turned_off_is_reported_and_only_a_person_fixes_it() {
    english();
    assert!(startup_item_check(&ServiceView { startup_item: StartupItem::Allowed, ..running() }).is_none());
    assert!(startup_item_check(&ServiceView { startup_item: StartupItem::Unknown, ..running() }).is_none());
    assert!(startup_item_check(&ServiceView { installed: false, startup_item: StartupItem::Off, ..running() }).is_none());
    let c = startup_item_check(&ServiceView { startup_item: StartupItem::Off, ..running() }).unwrap();
    assert_eq!(c.status, Status::Warn);
    assert!(c.detail.contains("turned off in System Settings > General > Login Items & Extensions"), "{}", c.detail);
    assert!(matches!(&c.fix, Some(Fix::Person(way)) if way.contains("Allow in the Background")), "{:?}", c.fix);
}

// spec: antigravity-accounts/account-check/doctor-checks-agy
#[test]
fn the_doctor_checks_that_agy_is_installed_and_recent_enough_once_antigravity_is_connected() {
    let check = |printed: Option<&str>| {
        let mut sys = Fake::healthy();
        *sys.options.borrow_mut() = Some("[accounts]\nconnected = [\"claude\", \"antigravity\"]\n".into());
        if let Some(printed) = printed { sys.tools.insert("agy".into(), printed.into()); }
        let env = Env { sys: &sys, deep: false, first_run: false, yes: false, select: Selection::All };
        diagnose(&env).into_iter().find(|outcome| outcome.id == "antigravity")
    };
    english();
    let current = check(Some("1.5.14\n")).unwrap();
    assert_eq!((current.status, current.detail.as_str()), (Status::Pass, "1.5.14"));
    let old = check(Some("1.1.22")).unwrap();
    assert_eq!(old.status, Status::Fail);
    assert_eq!(old.fix, Some(Fix::Person("agy update".into())));
    assert!(old.detail.contains("1.5.12"), "{}", old.detail);
    assert_eq!(check(None).unwrap().status, Status::Fail, "agy is not installed");
    crate::i18n::set_for_this_thread(Lang::Es);
    assert!(check(None).unwrap().detail.contains("Instala Antigravity CLI"));
    english();
    let sys = Fake::healthy();
    *sys.options.borrow_mut() = Some("[accounts]\nconnected = [\"claude\"]\n".into());
    let env = Env { sys: &sys, deep: false, first_run: false, yes: false, select: Selection::All };
    assert!(diagnose(&env).iter().all(|outcome| outcome.id != "antigravity"), "nothing is checked of a provider not connected");
}

// spec: task-close/orphan-worktrees/unrecorded-worktree-kept-and-listed
#[test]
fn doctor_lists_each_worktree_no_task_recorded_with_its_path() {
    let home = crate::test_support::Directory::new();
    std::fs::create_dir_all(&*home).unwrap();
    let listed = || worktrees::unrecorded_check(&alondra_core::unrecorded_worktrees::read(&home));
    assert!(listed().is_none(), "nothing listed before any sweep");
    let found = [
        std::path::PathBuf::from("/Users/ana/repo/.claude/worktrees/release-0-3-102"),
        std::path::PathBuf::from("/Volumes/AlondraWorktrees/worktrees/repo/release-0-3-102"),
    ];
    alondra_core::unrecorded_worktrees::write(&home, &found).unwrap();
    let listed = listed().unwrap();
    assert_eq!((listed.id, listed.status), ("worktrees.unrecorded", Status::Warn));
    for path in &found {
        assert!(listed.detail.contains(&path.display().to_string()), "{}", listed.detail);
    }
    assert!(checks::CHECKS.iter().any(|check| check.id == "worktrees.unrecorded"), "alondra doctor runs it");
}

fn catalog_needing(models: &[(&str, &str, &str)]) -> String {
    models.iter().fold("format = 1\nrevision = 1\n".to_owned(), |mut catalog, (id, name, requires)| {
        catalog.push_str(&format!("[[model]]\nid = \"{id}\"\nname = \"{name}\"\nrequires = \"{requires}\"\n"));
        catalog
    })
}

fn two_models_of_claude_2_1_354() -> String {
    catalog_needing(&[("claude/claude-opus-5-6", "Opus 5.6", "2.1.354"), ("claude/claude-sonnet-5-6", "Sonnet 5.6", "2.1.354")])
}

fn with_claude(version: &str, catalog: String) -> Fake {
    let sys = Fake::healthy();
    sys.claude.borrow_mut().insert("--version".into(), (true, format!("{version} (Claude Code)\n")));
    *sys.catalog.borrow_mut() = catalog;
    sys
}

// spec: model-catalog/program-versions/doctor-names-what-is-missing
#[test]
fn the_doctor_names_the_models_an_old_claude_code_does_not_offer() {
    let sys = with_claude("2.1.352", two_models_of_claude_2_1_354());
    english();
    let outcomes = diagnose(&env(&sys));
    let claude = find(&outcomes, "claude");
    assert_eq!((claude.status, claude.detail.as_str()), (Status::Warn, "2.1.352 works, but Opus 5.6 and Sonnet 5.6 need 2.1.354 or later"));
    crate::i18n::set_for_this_thread(Lang::Es);
    let spanish = diagnose(&env(&sys));
    assert_eq!(find(&spanish, "claude").detail, "2.1.352 funciona, pero Opus 5.6 y Sonnet 5.6 piden la 2.1.354 o posterior");
    english();
}

// spec: model-catalog/program-versions/doctor-with-every-model
#[test]
fn a_claude_code_with_every_model_passes_naming_none() {
    let sys = with_claude("2.1.354", two_models_of_claude_2_1_354());
    english();
    let outcomes = diagnose(&env(&sys));
    let claude = find(&outcomes, "claude");
    assert_eq!((claude.status, claude.detail.as_str()), (Status::Pass, "2.1.354 (Claude Code)"));
}

// spec: model-catalog/program-versions/below-the-minimum-first
#[test]
fn a_claude_code_alondra_cannot_use_says_only_that() {
    let sys = with_claude("2.1.320", two_models_of_claude_2_1_354());
    english();
    let outcomes = diagnose(&env(&sys));
    let claude = find(&outcomes, "claude");
    assert_eq!(claude.status, Status::Fail);
    assert!(claude.detail.contains("2.1.321"), "{}", claude.detail);
    assert!(outcomes.iter().all(|outcome| !outcome.detail.contains("2.1.354")), "{outcomes:#?}");
}

// spec: model-catalog/program-versions/codex-is-updated-for-its-models
#[test]
fn a_model_that_needs_a_later_codex_is_had_by_updating_it_with_alondra() {
    let mut sys = Fake::healthy();
    *sys.options.borrow_mut() = Some("[accounts]\nconnected = [\"codex\"]\n".into());
    *sys.catalog.borrow_mut() = catalog_needing(&[("codex/gpt-9-nova", "GPT-9 Nova", "0.170.0")]);
    english();
    for installed in ["0.163.0", "0.169.0-alpha.2"] {
        sys.tools.insert("codex".into(), format!("codex-cli {installed}\n"));
        let outcomes = diagnose(&env(&sys));
        let codex = find(&outcomes, "codex");
        assert_eq!((codex.status, codex.detail.clone()), (Status::Warn, format!("{installed} works, but GPT-9 Nova needs 0.170.0 or later")));
        assert_eq!(codex.fix, Some(Fix::Manual("alondra update".into())));
    }
}

#[test]
fn a_codex_below_the_minimum_fails_naming_both_releases() {
    let mut sys = Fake::healthy();
    *sys.options.borrow_mut() = Some("[accounts]\nconnected = [\"codex\"]\n".into());
    sys.tools.insert("codex".into(), "codex-cli 0.162.0\n".into());
    english();
    let outcomes = diagnose(&env(&sys));
    let codex = find(&outcomes, "codex");
    assert_eq!((codex.status, codex.detail.as_str()), (Status::Fail, "Codex CLI 0.162.0 is too old: Alondra needs 0.163.0 or later."));
    assert_eq!(codex.fix, Some(Fix::Manual("alondra update".into())));
}

// spec: model-catalog/program-versions/only-connected-providers
#[test]
fn the_doctor_says_nothing_of_the_models_of_a_provider_not_connected() {
    let mut sys = Fake::healthy();
    *sys.options.borrow_mut() = Some("[accounts]\nconnected = [\"claude\"]\n".into());
    *sys.catalog.borrow_mut() = catalog_needing(&[("antigravity/gemini-4-neon", "Gemini 4 Neon", "9.0.0")]);
    sys.tools.insert("agy".into(), "1.5.14\n".into());
    english();
    let outcomes = diagnose(&env(&sys));
    assert!(outcomes.iter().all(|outcome| !outcome.name.contains("Antigravity") && !outcome.detail.contains("Antigravity") && !outcome.detail.contains("Gemini")), "{outcomes:#?}");
}
