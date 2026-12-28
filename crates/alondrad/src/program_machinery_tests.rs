use std::collections::BTreeMap;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError, Weak};

use alondra_core::accounts::Provider;
use alondra_core::program_updates::{CheckError, Program, Ran, Request};
use alondra_daemon_server::program_updates::{Machinery as _, Programs, Releases};
use alondra_engine_kernel::domain_runtime::DomainRuntime;
use alondra_engine_orchestrator::domain_orchestrator;
use alondra_engine_orchestrator::engine::OrchestratorOf as _;
use alondra_engine_orchestrator::orchestrator_conversation::{Conversation, Migration};
use alondra_engine_ports::Runtime;
use alondra_host::program_update::{Host, Process, UpdateCommand};
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender};

use super::Engine;
use crate::test_support::Directory;

const T0: i64 = 1_800_000_000_000;

struct Installed {
    launchers: BTreeMap<Program, PathBuf>,
    updated: UnboundedSender<Program>,
}

impl Host for Installed {
    fn launcher(&self, program: Program) -> Option<PathBuf> {
        self.launchers.get(&program).cloned()
    }

    fn version(&self, _: &Path) -> Option<String> {
        Some("1.0.0".into())
    }

    fn update(&self, command: &UpdateCommand, _: &Path, _: &mut dyn FnMut(u32)) -> Ran {
        let program = Program::ALL.into_iter().find(|program| command.args.iter().any(|arg| arg == program.command())).unwrap_or(Program::Codex);
        self.updated.send(program).unwrap();
        Ran::Succeeded
    }

    fn processes(&self) -> Option<Vec<Process>> {
        Some(Vec::new())
    }

    fn born(&self, _: u32) -> Option<u64> {
        None
    }

    fn claude_settings(&self) -> Option<String> {
        None
    }
}

struct Newer;

impl Releases for Newer {
    fn newest<'a>(&'a self, _: &'a Request) -> Pin<Box<dyn Future<Output = Result<String, CheckError>> + Send + 'a>> {
        Box::pin(async { Ok("9.0.0".to_owned()) })
    }
}

struct Mac {
    programs: Arc<Programs>,
    domain: Arc<DomainRuntime>,
    updated: UnboundedReceiver<Program>,
    home: PathBuf,
    _directory: Directory,
}

fn mac(casks: &[(Program, &str)]) -> Mac {
    let directory = Directory::new();
    let home = directory.join("home");
    std::fs::create_dir_all(&home).unwrap();
    let launchers = casks.iter().map(|(program, cask)| {
        let launcher = directory.join(format!("brew/Caskroom/{cask}/1/{}", program.command()));
        std::fs::create_dir_all(launcher.parent().unwrap()).unwrap();
        std::fs::write(&launcher, "x").unwrap();
        (*program, launcher)
    }).collect();
    let (sender, updated) = unbounded_channel();
    let domain = Arc::new(crate::engine::open(&home).unwrap());
    let engine = Engine { domain: domain.clone(), client: Weak::new() };
    let programs = Programs::open(home.clone(), Arc::new(Installed { launchers, updated: sender }), Arc::new(Newer), Arc::new(engine),
        Box::new(alondra_core::model_catalog::current));
    Mac { programs, domain, updated, home, _directory: directory }
}

fn orchestrator_conversation_on(home: &Path, provider: Provider) {
    let conversation = Conversation {
        id: "conversation".into(), provider, account: "default".into(), turns: 1, tokens: 1, last_request_at: None, cache_ms: 0,
        started_at: T0, started_because: Migration::First, last_words: None, resume_failed: false, opening: None,
    };
    let runtime = domain_orchestrator::Runtime { conversation: Some(conversation), ..Default::default() };
    std::fs::write(home.join(domain_orchestrator::FILE), serde_json::to_vec(&runtime).unwrap()).unwrap();
}

// spec: program-updates/installing/what-counts-as-a-turn [unit]
#[tokio::test]
async fn brew_waits_for_the_orchestrator_of_codex_that_is_answering() {
    let mut mac = mac(&[(Program::Codex, "codex")]);
    mac.programs.check(T0).await;
    let engine = Engine { domain: mac.domain.clone(), client: Weak::new() };
    let runs = &mac.domain.orchestrator().runs;
    orchestrator_conversation_on(&mac.home, Provider::Claude);
    runs.lock().unwrap_or_else(PoisonError::into_inner).insert("answering".into());
    assert_eq!(engine.turns_under_way(Program::Codex), 0, "another program's orchestrator holds nothing");
    orchestrator_conversation_on(&mac.home, Provider::Codex);
    assert_eq!(engine.turns_under_way(Program::Codex), 1);

    mac.programs.press(Program::Codex, T0);
    mac.programs.advance(T0).await;
    assert!(mac.updated.try_recv().is_err(), "brew does not run while it answers");

    runs.lock().unwrap_or_else(PoisonError::into_inner).clear();
    mac.programs.advance(T0).await;
    assert_eq!(mac.updated.recv().await, Some(Program::Codex));
    // The updater's thread still writes in the test's folder.
    while Arc::strong_count(&mac.programs) > 1 {
        tokio::task::yield_now().await;
    }
}

// spec: program-updates/versions/quiet [unit]
#[tokio::test]
async fn a_new_version_of_each_program_makes_no_card_and_leaves_nothing_to_push() {
    let mac = mac(&[(Program::ClaudeCode, "claude-code"), (Program::Codex, "codex"), (Program::Antigravity, "antigravity-cli")]);
    let before = mac.domain.state().unwrap().revision;
    mac.programs.check(T0).await;
    let offered = mac.programs.status(alondra_core::text::Lang::En, T0).programs;
    assert_eq!(offered.iter().filter(|program| program.available.as_deref() == Some("9.0.0")).count(), 3, "{offered:?}");
    let state = mac.domain.state().unwrap();
    assert!(state.interactions.is_empty(), "the inbox stays empty");
    assert_eq!(state.revision, before);
    let runtime: &dyn Runtime = &*mac.domain;
    assert!(runtime.store().lock().unwrap().pending_messages().unwrap().is_empty(), "nothing waits to be sent to a phone");
}

// spec: settings-screen/programs/each-step-arrives [unit]
#[tokio::test]
async fn a_change_of_the_programs_reaches_the_open_screens() {
    let mac = mac(&[(Program::Codex, "codex")]);
    let daemon = alondra_daemon_server::domain_bootstrap::DomainDaemon::over_shared(&mac.home, mac.domain.clone()).unwrap();
    let client = daemon.client();
    let screens = client.screen_changes();
    Engine { domain: mac.domain.clone(), client: Arc::downgrade(&client) }.changed();
    assert!(screens.has_changed().unwrap());
}
