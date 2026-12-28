use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;

use alondra_core::accounts::Provider;
use alondra_core::model_catalog;
use alondra_core::program_updates::{held_providers, AUTOMATIC_AFTER_MS};
use alondra_host::program_update::{Process, UpdateCommand};
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender};

use super::*;
use crate::test_support::Directory;

const T0: Millis = 1_800_000_000_000;
const MINUTE: Millis = 60_000;

#[derive(Default)]
struct Mac {
    launchers: BTreeMap<Program, PathBuf>,
    versions: BTreeMap<PathBuf, Option<String>>,
    /// How each updater ends and what the program answers afterwards.
    ends: BTreeMap<Program, (Ran, Option<String>)>,
    processes: Vec<Process>,
    alive: BTreeSet<u32>,
    settings: Option<String>,
    runs: Vec<(Program, UpdateCommand)>,
    gate: Option<mpsc::Receiver<()>>,
    writes: usize,
    born: u64,
    panics: Option<Breaks>,
    /// Stops the updater before it starts: it says it got there and waits to be let go.
    before_start: Option<(mpsc::Sender<()>, mpsc::Receiver<()>)>,
}

#[derive(Clone, Copy, PartialEq)]
enum Breaks {
    BeforeTheUpdater,
    WhileItRuns,
}

struct FakeHost {
    mac: Mutex<Mac>,
    started: UnboundedSender<Program>,
}

impl FakeHost {
    fn mac(&self) -> MutexGuard<'_, Mac> {
        self.mac.lock().unwrap()
    }

    fn set_version(&self, program: Program, version: Option<&str>) {
        let mut mac = self.mac();
        mac.writes += 1;
        let launcher = mac.launchers[&program].clone();
        let start = std::fs::read(&launcher).unwrap().starts_with(b"#!");
        let content = format!("{}{}", if start { "#!" } else { "" }, "x".repeat(mac.writes));
        std::fs::write(&launcher, content).unwrap();
        mac.versions.insert(launcher, version.map(str::to_owned));
    }
}

impl Host for FakeHost {
    fn launcher(&self, program: Program) -> Option<PathBuf> {
        self.mac().launchers.get(&program).cloned()
    }

    fn version(&self, launcher: &Path) -> Option<String> {
        self.mac().versions.get(launcher).cloned().flatten()
    }

    fn update(&self, command: &UpdateCommand, _: &Path, started: &mut dyn FnMut(u32)) -> Ran {
        let program = {
            let mac = self.mac();
            mac.launchers.iter().find(|(_, launcher)| **launcher == command.program).map(|(program, _)| *program)
                .unwrap_or_else(|| match command.args.last().unwrap().as_str() {
                    "codex" => Program::Codex,
                    "antigravity-cli" => Program::Antigravity,
                    _ => Program::ClaudeCode,
                })
        };
        let panics = self.mac().panics;
        assert!(panics != Some(Breaks::BeforeTheUpdater), "the updater's machinery broke");
        let before_start = self.mac().before_start.take();
        if let Some((reached, go)) = before_start {
            reached.send(()).unwrap();
            let _ = go.recv();
        }
        started(4242);
        let gate = {
            let mut mac = self.mac();
            mac.runs.push((program, command.clone()));
            mac.gate.take()
        };
        self.started.send(program).unwrap();
        assert!(panics.is_none(), "the updater's machinery broke");
        if let Some(gate) = gate {
            let _ = gate.recv();
        }
        let (ran, answers) = self.mac().ends.get(&program).cloned().unwrap_or((Ran::Succeeded, None));
        if ran == Ran::Succeeded {
            self.set_version(program, answers.as_deref());
        }
        ran
    }

    fn processes(&self) -> Option<Vec<Process>> {
        Some(self.mac().processes.clone())
    }

    fn born(&self, pid: u32) -> Option<u64> {
        let mac = self.mac();
        mac.alive.contains(&pid).then_some(mac.born)
    }

    fn claude_settings(&self) -> Option<String> {
        self.mac().settings.clone()
    }
}

#[derive(Default)]
struct FakeReleases {
    newest: Mutex<BTreeMap<Program, Result<String, CheckError>>>,
    asked: Mutex<Vec<String>>,
    /// The next answer waits for this.
    held: Mutex<Option<tokio::sync::oneshot::Receiver<()>>>,
    entered: Notify,
}

impl FakeReleases {
    fn says(&self, program: Program, newest: Result<&str, CheckError>) {
        self.newest.lock().unwrap().insert(program, newest.map(str::to_owned));
    }
}

impl Releases for FakeReleases {
    fn newest<'a>(&'a self, request: &'a Request) -> Pin<Box<dyn Future<Output = Result<String, CheckError>> + Send + 'a>> {
        self.asked.lock().unwrap().push(request.url.clone());
        let program = if request.url.contains("codex") {
            Program::Codex
        } else if request.url.contains("antigravity") {
            Program::Antigravity
        } else {
            Program::ClaudeCode
        };
        let found = self.newest.lock().unwrap().get(&program).cloned().unwrap_or(Err(CheckError::NoNetwork));
        let held = self.held.lock().unwrap().take();
        Box::pin(async move {
            if let Some(held) = held {
                self.entered.notify_one();
                let _ = held.await;
            }
            found
        })
    }
}

#[derive(Default)]
struct FakeEngine {
    turns: Mutex<BTreeMap<Program, usize>>,
    resting: AtomicUsize,
    closed: AtomicUsize,
    read_again: Mutex<Vec<Program>>,
    updated: Notify,
    screens: std::sync::OnceLock<std::sync::Weak<crate::client_routes::Client>>,
}

impl FakeEngine {
    fn turns(&self, program: Program, turns: usize) {
        self.turns.lock().unwrap().insert(program, turns);
    }
}

impl Machinery for FakeEngine {
    fn turns_under_way(&self, program: Program) -> usize {
        self.turns.lock().unwrap().get(&program).copied().unwrap_or(0)
    }

    fn close_resting(&self, _: Program) -> bool {
        let open = self.resting.swap(0, Ordering::SeqCst);
        self.closed.fetch_add(open, Ordering::SeqCst);
        open > 0
    }

    fn changed(&self) {
        if let Some(client) = self.screens.get().and_then(std::sync::Weak::upgrade) {
            client.programs_changed();
        }
    }

    fn updated(&self, program: Program) {
        self.read_again.lock().unwrap().push(program);
        self.updated.notify_one();
    }
}

#[derive(Clone, Copy)]
enum Kind {
    Own,
    Npm,
    Cask(&'static str),
    Script,
}

struct Fixture {
    host: Arc<FakeHost>,
    releases: Arc<FakeReleases>,
    engine: Arc<FakeEngine>,
    catalog: Arc<Mutex<Arc<Catalog>>>,
    started: UnboundedReceiver<Program>,
    root: PathBuf,
    home: PathBuf,
    _directory: Directory,
}

impl Fixture {
    fn new() -> Self {
        let directory = Directory::new();
        let root = directory.to_path_buf();
        let home = root.join("home");
        std::fs::create_dir_all(&home).unwrap();
        let (sender, started) = unbounded_channel();
        Self {
            host: Arc::new(FakeHost { mac: Default::default(), started: sender }),
            releases: Default::default(),
            engine: Default::default(),
            catalog: Arc::new(Mutex::new(Arc::new(model_catalog::shipped()))),
            started,
            root,
            home,
            _directory: directory,
        }
    }

    fn with(program: Program, kind: Kind, version: &str) -> Self {
        let fixture = Self::new();
        fixture.install(program, kind, version);
        fixture
    }

    fn install(&self, program: Program, kind: Kind, version: &str) {
        let path = match (kind, program) {
            (Kind::Own, Program::ClaudeCode) => ".local/share/claude/versions/1/claude".to_owned(),
            (Kind::Own, Program::Codex) => ".codex/packages/standalone/releases/1/codex".to_owned(),
            (Kind::Own, Program::Antigravity) => ".local/bin/agy".to_owned(),
            (Kind::Npm, Program::ClaudeCode) => "lib/node_modules/@anthropic-ai/claude-code/cli.js".to_owned(),
            (Kind::Npm, _) => "lib/node_modules/@openai/codex/bin/codex.js".to_owned(),
            (Kind::Cask(name), _) => format!("brew/Caskroom/{name}/1/{}", program.command()),
            (Kind::Script, _) => format!("bin/{}", program.command()),
        };
        let launcher = self.root.join(path);
        std::fs::create_dir_all(launcher.parent().unwrap()).unwrap();
        std::fs::write(&launcher, if matches!(kind, Kind::Script) { "#!" } else { "x" }).unwrap();
        self.host.mac().launchers.insert(program, launcher);
        self.host.set_version(program, Some(version));
    }

    fn launcher(&self, program: Program) -> PathBuf {
        self.host.mac().launchers[&program].clone()
    }

    fn service(&self) -> Arc<Programs> {
        let catalog = self.catalog.clone();
        Programs::open(self.home.clone(), self.host.clone(), self.releases.clone(), self.engine.clone(),
            Box::new(move || catalog.lock().unwrap().clone()))
    }

    fn marks_failing(&self, program: Program, version: &str, reason: &str) {
        let text = format!("format = 1\nrevision = 9\n[[model]]\nid = \"claude/claude-nova-9\"\nname = \"Nova Nine\"\n\
            price = {{ input = 2, output = 10 }}\n[[broken]]\nprogram = \"{}\"\nversion = \"{version}\"\nreason = \"{reason}\"\n", program.id());
        *self.catalog.lock().unwrap() = Arc::new(model_catalog::parse(text.as_bytes()).unwrap());
    }

    fn updater_ends(&self, program: Program, ran: Ran, answers: Option<&str>) {
        self.host.mac().ends.insert(program, (ran, answers.map(str::to_owned)));
    }

    /// Keeps the next updater running until the sender is used or dropped.
    fn gate(&self) -> mpsc::Sender<()> {
        let (release, gate) = mpsc::channel();
        self.host.mac().gate = Some(gate);
        release
    }

    fn runs(&self) -> Vec<Program> {
        self.host.mac().runs.iter().map(|(program, _)| *program).collect()
    }

    fn held(&self) -> bool {
        held_providers(&self.home).contains(&Provider::Codex)
    }
}

async fn settled(service: &Programs, program: Program) {
    let mut changes = service.changes.subscribe();
    while service.state().record.under_way(program).is_some() {
        changes.changed().await.unwrap();
    }
}

fn row(service: &Programs, program: Program, lang: Lang) -> ProgramStatus {
    service.status(lang, T0).programs.into_iter().find(|row| row.program == program).unwrap()
}

/// Codex 0.163.0 with 0.180.0 offered, its update ending well.
async fn codex_offered(kind: Kind) -> (Fixture, Arc<Programs>) {
    let fixture = Fixture::with(Program::Codex, kind, "0.163.0");
    fixture.releases.says(Program::Codex, Ok("0.180.0"));
    fixture.updater_ends(Program::Codex, Ran::Succeeded, Some("0.180.0"));
    let service = fixture.service();
    service.check(T0).await;
    (fixture, service)
}

const CODEX_CASK: Kind = Kind::Cask("codex");

// spec: program-updates/versions/asks-where-the-install-gets-it [unit]
#[tokio::test]
async fn each_kind_of_install_asks_where_it_gets_its_versions() {
    let manifest = "https://antigravity-cli-auto-updater-974169037036.us-central1.run.app/manifests/darwin_arm64.json";
    let own_agy = if host_update::arch() == alondra_host::program_update::Arch::AppleSilicon {
        manifest.to_owned()
    } else {
        manifest.replace("arm64", "amd64")
    };
    let claude_own = "https://downloads.claude.ai/claude-code-releases";
    for (program, kind, settings, address) in [
        (Program::ClaudeCode, Kind::Own, None, format!("{claude_own}/latest")),
        (Program::ClaudeCode, Kind::Own, Some(r#"{"autoUpdatesChannel":"stable"}"#), format!("{claude_own}/stable")),
        (Program::ClaudeCode, Kind::Npm, None, "https://registry.npmjs.org/-/package/@anthropic-ai/claude-code/dist-tags".into()),
        (Program::ClaudeCode, Kind::Cask("claude-code"), None, "https://formulae.brew.sh/api/cask/claude-code.json".into()),
        (Program::ClaudeCode, Kind::Cask("claude-code@latest"), None, "https://formulae.brew.sh/api/cask/claude-code@latest.json".into()),
        (Program::Codex, Kind::Own, None, "https://releases.openai.com/codex/channels/latest".into()),
        (Program::Codex, Kind::Npm, None, "https://registry.npmjs.org/-/package/@openai/codex/dist-tags".into()),
        (Program::Codex, CODEX_CASK, None, "https://formulae.brew.sh/api/cask/codex.json".into()),
        (Program::Antigravity, Kind::Own, None, own_agy),
        (Program::Antigravity, Kind::Cask("antigravity-cli"), None, "https://formulae.brew.sh/api/cask/antigravity-cli.json".into()),
    ] {
        let fixture = Fixture::with(program, kind, "1.0.0");
        fixture.host.mac().settings = settings.map(str::to_owned);
        fixture.service().check(T0).await;
        assert_eq!(*fixture.releases.asked.lock().unwrap(), [address]);
    }
}

// spec: program-updates/versions/only-installed-programs [unit]
#[tokio::test]
async fn a_program_that_is_not_installed_is_neither_asked_for_nor_shown() {
    let fixture = Fixture::with(Program::ClaudeCode, Kind::Own, "2.1.354");
    let service = fixture.service();
    service.check(T0).await;
    assert_eq!(fixture.releases.asked.lock().unwrap().len(), 1);
    let shown: Vec<Program> = service.status(Lang::En, T0).programs.iter().map(|row| row.program).collect();
    assert_eq!(shown, [Program::ClaudeCode]);
}

// spec: program-updates/versions/unknown-install [unit]
#[tokio::test]
async fn an_install_alondra_does_not_know_is_left_to_the_user() {
    let fixture = Fixture::with(Program::Codex, Kind::Script, "0.163.0");
    let service = fixture.service();
    service.check(T0).await;
    assert!(fixture.releases.asked.lock().unwrap().is_empty());
    let shown = row(&service, Program::Codex, Lang::En);
    assert_eq!((shown.state, shown.action), (RowState::UnknownInstall, None));
    assert_eq!(shown.text, "Alondra does not know how it was installed: update it where you installed it");
    assert_eq!(service.press(Program::Codex, T0), Pressed::NothingToInstall);
}

// spec: program-updates/versions/cannot-know-the-newest [unit]
#[tokio::test]
async fn a_check_that_fails_keeps_the_last_version_known() {
    for (error, reason) in [
        (CheckError::NoNetwork, "there is no network"),
        (CheckError::Server(500), "the server answered 500"),
        (CheckError::NoVersion, "the answer holds no version"),
        (CheckError::TooLarge, "the answer is over 1 MiB"),
    ] {
        let (fixture, service) = codex_offered(CODEX_CASK).await;
        fixture.releases.says(Program::Codex, Err(error));
        service.check(T0 + MINUTE).await;
        let shown = row(&service, Program::Codex, Lang::En);
        assert_eq!((shown.available.as_deref(), shown.action), (Some("0.180.0"), Some("update")));
        assert_eq!(shown.notes, [format!("The last check failed: {reason}")]);

        let fixture = Fixture::with(Program::Codex, CODEX_CASK, "0.163.0");
        fixture.releases.says(Program::Codex, Err(error));
        let service = fixture.service();
        service.check(T0).await;
        let shown = row(&service, Program::Codex, Lang::En);
        assert_eq!((shown.text.as_str(), shown.action), ("Can't tell the newest version", None));
    }
}

// spec: program-updates/versions/updated-by-hand [unit]
#[tokio::test]
async fn a_program_updated_by_hand_stops_being_offered() {
    for moment in ["screen", "task", "check"] {
        let (fixture, service) = codex_offered(CODEX_CASK).await;
        assert_eq!(service.status(Lang::En, T0).line.as_deref(), Some("Codex 0.180.0 available"));
        fixture.host.set_version(Program::Codex, Some("0.180.0"));
        match moment {
            "task" => service.advance(T0 + MINUTE).await,
            "check" => service.check(T0 + MINUTE).await,
            _ => {}
        }
        if moment != "screen" {
            assert_eq!(service.line(Lang::En), None, "{moment}");
        }
        let status = service.status(Lang::En, T0 + MINUTE);
        assert_eq!((status.programs[0].state, status.programs[0].version.as_str()), (RowState::UpToDate, "0.180.0"), "{moment}");
        assert_eq!(status.line, None);
    }
}

// spec: program-updates/versions/asks-without-personal-data [unit]
#[tokio::test]
async fn a_request_carries_only_the_version_of_alondra_and_what_it_accepts() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let (seen, mut requests) = unbounded_channel();
    let app = axum::Router::new().fallback(move |request: axum::extract::Request| {
        let seen = seen.clone();
        async move {
            let (parts, body) = request.into_parts();
            let body = axum::body::to_bytes(body, 1024).await.unwrap();
            let large = parts.uri.path() == "/large";
            let status = if parts.uri.path() == "/broken" { axum::http::StatusCode::INTERNAL_SERVER_ERROR } else { axum::http::StatusCode::OK };
            seen.send((parts, body.len())).unwrap();
            (status, if large { vec![b'1'; MAX_ANSWER_BYTES + 1] } else { b"2.1.358".to_vec() })
        }
    });
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    assert_eq!(get(&format!("http://{address}/latest")).await, Ok(b"2.1.358".to_vec()));
    let (parts, body) = requests.recv().await.unwrap();
    assert_eq!((parts.method, parts.uri.query(), body), (axum::http::Method::GET, None, 0));
    let mut headers: Vec<&str> = parts.headers.keys().map(|name| name.as_str()).collect();
    headers.sort_unstable();
    assert_eq!(headers, ["accept", "host", "user-agent"]);
    assert_eq!(parts.headers["user-agent"].to_str().unwrap(), concat!("alondrad/", env!("CARGO_PKG_VERSION")));
    assert_eq!(get(&format!("http://{address}/broken")).await, Err(CheckError::Server(500)));
    assert_eq!(get(&format!("http://{address}/large")).await, Err(CheckError::TooLarge));
}

// spec: program-updates/installing/what-runs-for-each-install [unit]
#[tokio::test]
async fn each_kind_of_install_has_one_command_and_waits_only_when_it_replaces_the_program() {
    for (program, kind, waits, args) in [
        (Program::ClaudeCode, Kind::Own, false, &["update"][..]),
        (Program::ClaudeCode, Kind::Npm, true, &["update"][..]),
        (Program::ClaudeCode, Kind::Cask("claude-code"), true, &["upgrade", "--cask", "claude-code"][..]),
        (Program::Codex, Kind::Own, false, &["update"][..]),
        (Program::Codex, Kind::Npm, true, &["update"][..]),
        (Program::Codex, CODEX_CASK, true, &["upgrade", "--cask", "codex"][..]),
        (Program::Antigravity, Kind::Own, true, &["update"][..]),
        (Program::Antigravity, Kind::Cask("antigravity-cli"), true, &["upgrade", "--cask", "antigravity-cli"][..]),
    ] {
        let fixture = Fixture::with(program, kind, "1.0.0");
        fixture.releases.says(program, Ok("2.0.0"));
        fixture.updater_ends(program, Ran::Succeeded, Some("2.0.0"));
        fixture.engine.turns(program, 1);
        let service = fixture.service();
        service.check(T0).await;
        assert_eq!(service.press(program, T0), Pressed::Queued);
        service.advance(T0).await;
        if waits {
            assert!(fixture.runs().is_empty());
            assert_eq!(row(&service, program, Lang::En).state, RowState::Waiting);
            fixture.engine.turns(program, 0);
            service.advance(T0).await;
        }
        settled(&service, program).await;
        let (_, command) = fixture.host.mac().runs[0].clone();
        assert_eq!(command.args, args);
        let runner = match kind {
            Kind::Cask(_) => fixture.root.join("brew/bin/brew"),
            _ => fixture.launcher(program),
        };
        assert_eq!(command.program, runner);
    }
}

// spec: program-updates/installing/beside-the-one-in-use [unit]
#[tokio::test]
async fn an_install_beside_the_one_in_use_holds_no_turn() {
    let (mut fixture, service) = codex_offered(Kind::Own).await;
    fixture.engine.turns(Program::Codex, 3);
    let release = fixture.gate();
    service.press(Program::Codex, T0);
    service.advance(T0).await;
    assert_eq!(fixture.started.recv().await, Some(Program::Codex));
    assert!(!fixture.held());
    release.send(()).unwrap();
    settled(&service, Program::Codex).await;
}

// spec: program-updates/installing/waits-for-the-turns [unit]
#[tokio::test]
async fn an_install_that_replaces_the_program_waits_for_its_turns_and_holds_new_ones() {
    let (fixture, service) = codex_offered(CODEX_CASK).await;
    fixture.engine.turns(Program::Codex, 2);
    service.press(Program::Codex, T0);
    service.advance(T0).await;
    assert_eq!(row(&service, Program::Codex, Lang::En).text, "Updates when 2 turns end");
    assert_eq!(row(&service, Program::Codex, Lang::Es).text, "Se actualiza cuando acaben 2 turnos");
    assert!(fixture.held() && fixture.runs().is_empty());
    fixture.engine.turns(Program::Codex, 0);
    fixture.engine.resting.store(2, Ordering::SeqCst);
    service.advance(T0).await;
    assert_eq!((fixture.engine.closed.load(Ordering::SeqCst), fixture.runs()), (2, vec![]));
    service.advance(T0).await;
    settled(&service, Program::Codex).await;
    assert_eq!(fixture.runs(), [Program::Codex]);
    assert!(!fixture.held());
}

// spec: program-updates/installing/cancel-while-it-waits [unit]
#[tokio::test]
async fn only_an_update_that_has_not_begun_is_cancelled() {
    let (mut fixture, service) = codex_offered(CODEX_CASK).await;
    fixture.engine.turns(Program::Codex, 1);
    service.press(Program::Codex, T0);
    service.advance(T0).await;
    assert!(fixture.held());
    assert!(service.cancel(Program::Codex));
    assert!(!fixture.held() && fixture.runs().is_empty());
    assert_eq!(row(&service, Program::Codex, Lang::En).action, Some("update"));

    fixture.engine.turns(Program::Codex, 0);
    let release = fixture.gate();
    service.press(Program::Codex, T0);
    service.advance(T0).await;
    fixture.started.recv().await.unwrap();
    assert!(!service.cancel(Program::Codex));
    assert_eq!(row(&service, Program::Codex, Lang::En).action, None);
    release.send(()).unwrap();
    settled(&service, Program::Codex).await;
}

// spec: program-updates/installing/another-window-uses-it [unit]
#[tokio::test]
async fn a_window_of_the_users_own_is_respected() {
    for turns_first in [0, 1] {
        let (fixture, service) = codex_offered(CODEX_CASK).await;
        fixture.engine.turns(Program::Codex, turns_first);
        service.press(Program::Codex, T0);
        if turns_first > 0 {
            service.advance(T0).await;
        }
        let path = fixture.launcher(Program::Codex);
        fixture.host.mac().processes = vec![Process { pid: 4_000_000, parent: 1, path }];
        service.advance(T0).await;
        assert!(fixture.runs().is_empty() && !fixture.held());
        for (lang, text, button) in [
            (Lang::En, "Another window is using Codex. Close it and press Retry", "Retry"),
            (Lang::Es, "Otra ventana está usando Codex. Ciérrala y pulsa Reintentar", "Reintentar"),
        ] {
            let row = screen_row(&screen(&service, lang, T0), "codex");
            assert_eq!(row.subtitle.as_deref(), Some(text), "turns first: {turns_first}");
            assert_eq!(row.actions.iter().map(|action| action.label.as_str()).collect::<Vec<_>>(), [button], "turns first: {turns_first}");
        }
    }
}

// spec: program-updates/installing/pressed-twice [unit]
#[tokio::test]
async fn asking_again_never_makes_a_second_update() {
    let (mut fixture, service) = codex_offered(CODEX_CASK).await;
    fixture.engine.turns(Program::Codex, 1);
    assert_eq!(service.press(Program::Codex, T0), Pressed::Queued);
    assert_eq!(service.press(Program::Codex, T0), Pressed::AlreadyUnderWay);
    fixture.engine.turns(Program::Codex, 0);
    let release = fixture.gate();
    service.advance(T0).await;
    fixture.started.recv().await.unwrap();
    assert_eq!(service.press(Program::Codex, T0), Pressed::AlreadyUnderWay);
    service.advance(T0).await;
    release.send(()).unwrap();
    settled(&service, Program::Codex).await;
    assert_eq!(fixture.runs(), [Program::Codex]);
}

// spec: program-updates/installing/one-at-a-time [unit]
#[tokio::test]
async fn two_programs_are_updated_one_after_the_other() {
    let (mut fixture, service) = codex_offered(CODEX_CASK).await;
    fixture.install(Program::Antigravity, Kind::Cask("antigravity-cli"), "1.5.24");
    fixture.releases.says(Program::Antigravity, Ok("1.6.4"));
    fixture.updater_ends(Program::Antigravity, Ran::Succeeded, Some("1.6.4"));
    service.check(T0).await;
    let release = fixture.gate();
    service.press(Program::Codex, T0);
    service.press(Program::Antigravity, T0 + 1);
    service.advance(T0 + 1).await;
    assert_eq!(fixture.started.recv().await, Some(Program::Codex));
    assert_eq!(row(&service, Program::Antigravity, Lang::En).after, Some(Program::Codex));
    assert!(!held_providers(&fixture.home).contains(&Provider::Antigravity));
    release.send(()).unwrap();
    settled(&service, Program::Codex).await;
    service.advance(T0 + 2).await;
    settled(&service, Program::Antigravity).await;
    assert_eq!(fixture.runs(), [Program::Codex, Program::Antigravity]);
}

// spec: program-updates/installing/restart-in-the-middle [unit]
#[tokio::test]
async fn a_restart_neither_repeats_an_update_nor_leaves_it_hanging() {
    let (fixture, service) = codex_offered(CODEX_CASK).await;
    fixture.engine.turns(Program::Codex, 1);
    service.press(Program::Codex, T0);
    service.advance(T0).await;
    let service = fixture.service();
    service.recover();
    service.advance(T0 + MINUTE).await;
    assert!(fixture.held() && fixture.runs().is_empty());
    fixture.engine.turns(Program::Codex, 0);
    service.advance(T0 + MINUTE).await;
    settled(&service, Program::Codex).await;
    assert_eq!(fixture.runs(), [Program::Codex]);

    for (still_running, answers, said) in [
        (true, "0.180.0", "Updated from 0.163.0 to 0.180.0"),
        (false, "0.180.0", "Updated from 0.163.0 to 0.180.0"),
        (false, "0.163.0", "0.163.0 · The update was cut off"),
    ] {
        let (fixture, service) = codex_offered(CODEX_CASK).await;
        service.press(Program::Codex, T0);
        let catalog = model_catalog::shipped();
        service.update_record(|record| {
            record.begin(Program::Codex, "0.163.0", &catalog, T0);
            record.updater_started(Program::Codex, 4242, Some(0));
        });
        if still_running {
            fixture.host.mac().alive.insert(4242);
        } else {
            fixture.host.set_version(Program::Codex, Some(answers));
        }
        let service = fixture.service();
        service.recover();
        if still_running {
            assert!(service.state().record.under_way(Program::Codex).is_some());
            fixture.host.set_version(Program::Codex, Some(answers));
            fixture.host.mac().alive.clear();
        }
        settled(&service, Program::Codex).await;
        assert_eq!(row(&service, Program::Codex, Lang::En).text, said);
        assert!(fixture.runs().is_empty() && !fixture.held(), "the updater of the daemon that stopped is never run again");
    }
}

// spec: program-updates/installing/restart-in-the-middle [unit]
#[tokio::test]
async fn another_process_with_the_updaters_number_is_not_waited_for() {
    for (answers, said) in [("0.163.0", "0.163.0 · The update was cut off"), ("0.180.0", "Updated from 0.163.0 to 0.180.0")] {
        let (fixture, service) = codex_offered(CODEX_CASK).await;
        service.press(Program::Codex, T0);
        let catalog = model_catalog::shipped();
        service.update_record(|record| {
            record.begin(Program::Codex, "0.163.0", &catalog, T0);
            record.updater_started(Program::Codex, 4242, Some(1));
        });
        {
            let mut mac = fixture.host.mac();
            mac.alive.insert(4242);
            mac.born = 2;
        }
        fixture.host.set_version(Program::Codex, Some(answers));
        let service = fixture.service();
        service.recover();
        settled(&service, Program::Codex).await;
        assert_eq!(row(&service, Program::Codex, Lang::En).text, said);
    }
}

// spec: program-updates/installing/fails-inside-alondra [unit]
#[tokio::test]
async fn a_failure_inside_alondra_does_not_leave_a_program_updating() {
    for (breaks, answers, said, runs) in [
        (Breaks::BeforeTheUpdater, "0.163.0", "0.163.0 · The update was cut off", 0),
        (Breaks::WhileItRuns, "0.163.0", "0.163.0 · The update was cut off", 1),
        (Breaks::WhileItRuns, "0.180.0", "Updated from 0.163.0 to 0.180.0", 1),
    ] {
        let (mut fixture, service) = codex_offered(CODEX_CASK).await;
        {
            let mut mac = fixture.host.mac();
            mac.panics = Some(breaks);
            if breaks == Breaks::WhileItRuns {
                mac.alive.insert(4242);
            }
        }
        service.press(Program::Codex, T0);
        service.advance(T0).await;
        if breaks == Breaks::WhileItRuns {
            fixture.started.recv().await.unwrap();
            assert!(service.state().record.under_way(Program::Codex).is_some());
            fixture.host.set_version(Program::Codex, Some(answers));
            fixture.host.mac().alive.clear();
        }
        settled(&service, Program::Codex).await;
        assert_eq!(row(&service, Program::Codex, Lang::En).text, said);
        assert!(!fixture.held());
        assert_eq!(fixture.runs().len(), runs);
    }
}

// spec: program-updates/installing/updating-only-while-it-runs [unit]
#[tokio::test]
async fn it_says_that_it_updates_only_while_the_updater_runs() {
    let (mut fixture, service) = codex_offered(CODEX_CASK).await;
    fixture.engine.resting.store(1, Ordering::SeqCst);
    service.press(Program::Codex, T0);
    service.advance(T0).await;
    for (lang, text) in [(Lang::En, "Preparing the update…"), (Lang::Es, "Preparando la actualización…")] {
        let shown = row(&service, Program::Codex, lang);
        assert_eq!((shown.text.as_str(), shown.action), (text, Some("cancel")));
    }
    let release = fixture.gate();
    service.advance(T0).await;
    fixture.started.recv().await.unwrap();
    for (lang, text) in [(Lang::En, "Updating…"), (Lang::Es, "Actualizando…")] {
        let shown = row(&service, Program::Codex, lang);
        assert_eq!((shown.text.as_str(), shown.action), (text, None));
    }
    release.send(()).unwrap();
    settled(&service, Program::Codex).await;
}

// spec: program-updates/installing/cancel-while-it-waits [unit]
#[tokio::test]
async fn an_update_whose_resting_sessions_are_being_closed_is_cancelled() {
    let (fixture, service) = codex_offered(CODEX_CASK).await;
    fixture.engine.resting.store(1, Ordering::SeqCst);
    service.press(Program::Codex, T0);
    service.advance(T0).await;
    assert!(service.cancel(Program::Codex));
    service.advance(T0).await;
    assert!(!fixture.held() && fixture.runs().is_empty());
    assert_eq!(row(&service, Program::Codex, Lang::En).action, Some("update"));
}

// spec: program-updates/installing/retry [unit]
#[tokio::test]
async fn retry_makes_the_same_update_again() {
    let (mut fixture, service) = codex_offered(CODEX_CASK).await;
    fixture.updater_ends(Program::Codex, Ran::Failed("No space".into()), None);
    service.press(Program::Codex, T0);
    service.advance(T0).await;
    settled(&service, Program::Codex).await;
    fixture.started.recv().await.unwrap();
    assert_eq!(row(&service, Program::Codex, Lang::En).action, Some("retry"));
    service.press(Program::Codex, T0 + 1);
    assert_eq!(row(&service, Program::Codex, Lang::En).text, "Preparing the update…");
    service.advance(T0 + 1).await;
    settled(&service, Program::Codex).await;
    assert_eq!(fixture.runs(), [Program::Codex, Program::Codex]);
}

// spec: settings-screen/programs/each-step-arrives [unit]
// spec: settings-screen/programs/only-the-row-tells-it [unit]
#[tokio::test]
async fn each_step_of_an_update_is_announced_and_told_only_in_its_row() {
    let mut mac = mac_of_an_iphone().await;
    let outside = notices(&screen(&mac.service, Lang::En, T0));
    let release = mac.fixture.gate();
    let step = |said: &str| {
        let shown = screen(&mac.service, Lang::En, T0);
        assert_eq!(screen_row(&shown, "codex").subtitle.as_deref(), Some(said));
        assert_eq!(notices(&shown), outside, "{said}");
    };
    let (reached, at_start) = mpsc::channel();
    let (start, go) = mpsc::channel();
    mac.fixture.host.mac().before_start = Some((reached, go));
    mac.service.press(Program::Codex, T0);
    step("Preparing the update…");
    mac.service.advance(T0).await;
    at_start.recv().unwrap();
    let open = open_programs_screen(&mac.client).await;
    start.send(()).unwrap();
    mac.fixture.started.recv().await.unwrap();
    assert_eq!(stale_screens(&mac.client, &open).await, ["programs"], "the start of the updater reaches the open screen");
    step("Updating…");
    let open = open_programs_screen(&mac.client).await;
    release.send(()).unwrap();
    mac.fixture.engine.updated.notified().await;
    assert_eq!(stale_screens(&mac.client, &open).await, ["programs"], "its end reaches the open screen");
    step("Updated from 0.163.0 to 0.180.0");
}

/// What an iPhone with the Programs screen open asks the daemon, holding what it shows now.
async fn open_programs_screen(client: &crate::client_routes::Client) -> String {
    let read = client.domain.read();
    let key = alondra_view_model::programs::PROGRAMS_KEY;
    let live = crate::views::live::gather(client, &read, Lang::En, &[key.to_owned()], false, false).await;
    let shown = client.views.render(key, read.as_ref(), &live, alondra_view_model::Client::Ios, Lang::En,
        alondra_view_model::Transport::Loopback).unwrap();
    let query = format!("protocol={}&client=ios&lang=en&wait=0&views={key}@{}", alondra_view_model::VIEWS_PROTOCOL, shown.version);
    assert_eq!(stale_screens(client, &query).await, [""; 0]);
    query
}

async fn stale_screens(client: &crate::client_routes::Client, query: &str) -> Vec<String> {
    let response = crate::views::feed::handle(client, "open-iphone", query, alondra_view_model::Transport::Loopback).await;
    let body = axum::body::to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
    serde_json::from_value(serde_json::from_slice::<serde_json::Value>(&body).unwrap()["stale"].clone()).unwrap()
}

// spec: program-updates/installing/unreadable-record [unit]
#[tokio::test]
async fn a_record_cut_in_half_holds_nothing_and_is_filled_again() {
    let fixture = Fixture::with(Program::Codex, CODEX_CASK, "0.163.0");
    fixture.releases.says(Program::Codex, Ok("0.180.0"));
    std::fs::write(fixture.home.join("program-updates.json"), "{\"auto\":true,\"progr").unwrap();
    let service = fixture.service();
    service.recover();
    assert!(!fixture.held() && !service.status(Lang::En, T0).automatic);
    service.check(T0).await;
    assert_eq!(row(&service, Program::Codex, Lang::En).available.as_deref(), Some("0.180.0"));
}

// spec: program-updates/installing/says-from-and-to [unit]
#[tokio::test]
async fn an_update_ends_by_asking_the_program_and_reads_the_models_again() {
    let (fixture, service) = codex_offered(CODEX_CASK).await;
    fixture.updater_ends(Program::Codex, Ran::Succeeded, Some("0.180.1"));
    service.press(Program::Codex, T0);
    service.advance(T0).await;
    fixture.engine.updated.notified().await;
    let shown = row(&service, Program::Codex, Lang::En);
    assert_eq!(shown.text, "Updated from 0.163.0 to 0.180.1");
    let later = shown.finished_at.unwrap() + 12 * MINUTE;
    for (lang, said, when) in [(Lang::En, "Updated from 0.163.0 to 0.180.1", "12 min ago"), (Lang::Es, "Actualizado de la 0.163.0 a la 0.180.1", "hace 12 min")] {
        let built = screen_row(&screen(&service, lang, later), "codex");
        assert_eq!(built.subtitle.as_deref(), Some(said));
        assert_eq!(built.badges.iter().map(|badge| badge.text.as_str()).collect::<Vec<_>>(), [when]);
    }
    assert!(!fixture.held());
    assert_eq!(*fixture.engine.read_again.lock().unwrap(), [Program::Codex]);
}

// spec: program-updates/installing/says-why-it-failed [unit]
#[tokio::test]
async fn an_update_that_fails_says_why_and_is_offered_again() {
    for (ran, answers, said) in [
        (Ran::Failed("Downloading\nNo space\n".into()), Some("0.163.0"), "Not updated: No space"),
        (Ran::Succeeded, Some("0.163.0"), "Not updated: it is still 0.163.0"),
        (Ran::Succeeded, None, "Codex does not answer after the update"),
        (Ran::TimedOut, Some("0.163.0"), "Not updated: it did not finish within 20 minutes"),
    ] {
        let (fixture, service) = codex_offered(CODEX_CASK).await;
        fixture.updater_ends(Program::Codex, ran, answers);
        service.press(Program::Codex, T0);
        service.advance(T0).await;
        settled(&service, Program::Codex).await;
        let shown = row(&service, Program::Codex, Lang::En);
        assert!(shown.text.ends_with(said), "{} is not {said}", shown.text);
        assert_eq!((shown.version.as_str(), shown.action), ("0.163.0", Some("retry")), "{said}");
        assert!(!fixture.held());
    }
}

// spec: program-updates/installing/checked-again-before-it-runs [unit]
#[tokio::test]
async fn what_was_offered_is_checked_again_just_before_it_runs() {
    let (fixture, service) = codex_offered(CODEX_CASK).await;
    fixture.engine.turns(Program::Codex, 1);
    service.press(Program::Codex, T0);
    service.advance(T0).await;
    fixture.releases.says(Program::Codex, Ok("0.181.0"));
    fixture.marks_failing(Program::Codex, "0.181.0", "it cannot resume a session");
    fixture.engine.turns(Program::Codex, 0);
    service.advance(T0 + MINUTE).await;
    assert!(fixture.runs().is_empty() && !fixture.held());
    assert_eq!(row(&service, Program::Codex, Lang::En).text, "0.181.0 is not offered: it cannot resume a session");
}

// spec: program-updates/installing/below-the-minimum-as-before [unit]
#[tokio::test]
async fn a_claude_code_below_the_minimum_updates_once_pressed_or_not() {
    for pressed in [true, false] {
        let fixture = Fixture::with(Program::ClaudeCode, Kind::Own, "2.1.320");
        fixture.releases.says(Program::ClaudeCode, Ok("2.1.358"));
        fixture.updater_ends(Program::ClaudeCode, Ran::Succeeded, Some("2.1.358"));
        let service = fixture.service();
        if pressed {
            service.check(T0).await;
            service.press(Program::ClaudeCode, T0);
        }
        let outcome = service.require(Program::ClaudeCode, T0).await;
        assert_eq!(outcome, Some(Outcome::Updated { from: "2.1.320".into(), to: "2.1.358".into() }));
        assert_eq!(fixture.runs(), [Program::ClaudeCode]);
        assert_eq!(row(&service, Program::ClaudeCode, Lang::En).text, "Updated from 2.1.320 to 2.1.358");
    }
}

// spec: program-updates/automatic/off-by-default [unit]
#[tokio::test]
async fn nothing_is_installed_until_the_user_turns_it_on() {
    let (fixture, service) = codex_offered(CODEX_CASK).await;
    service.check(T0 + 10 * AUTOMATIC_AFTER_MS).await;
    assert!(!service.status(Lang::En, T0).automatic);
    assert!(fixture.runs().is_empty());
}

// spec: program-updates/automatic/apart-from-alondras-own [unit]
#[tokio::test]
async fn the_switch_of_programs_and_the_one_of_alondra_do_not_touch_each_other() {
    for (alondra, programs) in [(true, false), (false, true)] {
        let (fixture, service) = codex_offered(CODEX_CASK).await;
        service.set_automatic(programs);
        service.advance(T0 + AUTOMATIC_AFTER_MS).await;
        if programs {
            settled(&service, Program::Codex).await;
        }
        assert_eq!(fixture.runs(), if programs { vec![Program::Codex] } else { Vec::new() });
        let own = crate::updates::plan(alondra, Some("99.0.0"), None, Some(Path::new("/opt/homebrew")), T0);
        assert_eq!(matches!(own, crate::updates::Plan::Upgrade { .. }), alondra);
    }
}

// spec: program-updates/installing/nothing-else-starts-it [unit]
#[tokio::test]
async fn looking_at_the_programs_does_not_start_the_one_being_replaced() {
    let (mut fixture, service) = codex_offered(CODEX_CASK).await;
    let release = fixture.gate();
    service.press(Program::Codex, T0);
    service.advance(T0).await;
    fixture.started.recv().await.unwrap();
    fixture.host.set_version(Program::Codex, Some("0.179.0"));
    assert_eq!(row(&service, Program::Codex, Lang::En).version, "0.163.0");
    drop(release);
    settled(&service, Program::Codex).await;
}

// spec: program-updates/automatic/a-day-after-it-is-seen [unit]
#[tokio::test]
async fn a_version_waits_a_day_since_this_mac_first_saw_it() {
    let due = T0 + AUTOMATIC_AFTER_MS;
    for restarts in [false, true] {
        let (fixture, mut service) = codex_offered(CODEX_CASK).await;
        service.set_automatic(true);
        service.advance(due - MINUTE).await;
        assert!(fixture.runs().is_empty());
        if restarts {
            service = fixture.service();
            service.recover();
        }
        service.advance(due).await;
        settled(&service, Program::Codex).await;
        assert_eq!(fixture.runs(), [Program::Codex]);
    }

    let (fixture, service) = codex_offered(CODEX_CASK).await;
    service.set_automatic(true);
    fixture.releases.says(Program::Codex, Ok("0.181.0"));
    let seen_again = T0 + 10 * 60 * MINUTE;
    service.check(seen_again).await;
    service.advance(due).await;
    assert!(fixture.runs().is_empty());
    service.advance(seen_again + AUTOMATIC_AFTER_MS).await;
    settled(&service, Program::Codex).await;
    assert_eq!(fixture.runs(), [Program::Codex]);

    let (fixture, service) = codex_offered(CODEX_CASK).await;
    let turned_on = due + 2 * 60 * MINUTE;
    service.advance(turned_on - MINUTE).await;
    assert!(fixture.runs().is_empty());
    service.set_automatic(true);
    service.advance(turned_on).await;
    settled(&service, Program::Codex).await;
    assert_eq!(fixture.runs(), [Program::Codex]);
}

// spec: program-updates/automatic/a-moment-without-turns [unit]
#[tokio::test]
async fn an_automatic_update_holds_nobody_until_it_installs() {
    let (mut fixture, service) = codex_offered(CODEX_CASK).await;
    service.set_automatic(true);
    fixture.engine.turns(Program::Codex, 1);
    service.advance(T0 + AUTOMATIC_AFTER_MS).await;
    assert!(!fixture.held() && fixture.runs().is_empty());
    fixture.engine.turns(Program::Codex, 0);
    let release = fixture.gate();
    service.advance(T0 + AUTOMATIC_AFTER_MS).await;
    fixture.started.recv().await.unwrap();
    assert!(fixture.held());
    release.send(()).unwrap();
    settled(&service, Program::Codex).await;
    assert!(!fixture.held());
}

// spec: program-updates/automatic/beside-needs-no-moment [unit]
#[tokio::test]
async fn an_automatic_update_beside_the_one_in_use_does_not_wait() {
    let fixture = Fixture::with(Program::ClaudeCode, Kind::Own, "2.1.354");
    fixture.releases.says(Program::ClaudeCode, Ok("2.1.358"));
    fixture.updater_ends(Program::ClaudeCode, Ran::Succeeded, Some("2.1.358"));
    fixture.engine.turns(Program::ClaudeCode, 4);
    let service = fixture.service();
    service.set_automatic(true);
    service.check(T0).await;
    service.advance(T0 + AUTOMATIC_AFTER_MS).await;
    settled(&service, Program::ClaudeCode).await;
    assert_eq!(fixture.runs(), [Program::ClaudeCode]);
    assert_eq!(fixture.host.mac().runs[0].1.args, ["update"]);
}

// spec: program-updates/automatic/never-a-failing-version [unit]
#[tokio::test]
async fn a_version_marked_during_the_wait_is_not_installed() {
    let (fixture, service) = codex_offered(CODEX_CASK).await;
    service.set_automatic(true);
    fixture.marks_failing(Program::Codex, "0.180.0", "it cannot resume a session");
    service.advance(T0 + AUTOMATIC_AFTER_MS).await;
    assert!(fixture.runs().is_empty());
    assert_eq!(row(&service, Program::Codex, Lang::En).text, "0.180.0 is not offered: it cannot resume a session");
}

// spec: program-updates/automatic/tried-once [unit]
#[tokio::test]
async fn a_version_that_failed_is_not_tried_again_on_its_own() {
    let (fixture, service) = codex_offered(CODEX_CASK).await;
    fixture.updater_ends(Program::Codex, Ran::Failed("No space".into()), None);
    service.set_automatic(true);
    service.advance(T0 + AUTOMATIC_AFTER_MS).await;
    settled(&service, Program::Codex).await;
    let service = fixture.service();
    service.recover();
    service.check(T0 + 8 * AUTOMATIC_AFTER_MS).await;
    assert_eq!(fixture.runs(), [Program::Codex]);
    let shown = row(&service, Program::Codex, Lang::En);
    assert_eq!((shown.text.as_str(), shown.action), ("0.163.0 · Not updated: No space", Some("retry")));
    fixture.releases.says(Program::Codex, Ok("0.181.0"));
    service.check(T0 + 9 * AUTOMATIC_AFTER_MS).await;
    service.advance(T0 + 10 * AUTOMATIC_AFTER_MS).await;
    settled(&service, Program::Codex).await;
    assert_eq!(fixture.runs(), [Program::Codex, Program::Codex]);
}

// spec: program-updates/automatic/another-window-waits [unit]
#[tokio::test]
async fn a_window_of_the_users_own_puts_an_automatic_update_off_in_silence() {
    let (fixture, service) = codex_offered(CODEX_CASK).await;
    service.set_automatic(true);
    let path = fixture.launcher(Program::Codex);
    fixture.host.mac().processes = vec![Process { pid: 4_000_000, parent: 1, path }];
    service.advance(T0 + AUTOMATIC_AFTER_MS).await;
    assert!(fixture.runs().is_empty() && !fixture.held());
    let shown = row(&service, Program::Codex, Lang::En);
    assert_eq!((shown.outcome, shown.action), (None, Some("update")));
    fixture.host.mac().processes.clear();
    service.advance(T0 + AUTOMATIC_AFTER_MS + MINUTE).await;
    settled(&service, Program::Codex).await;
    assert_eq!(fixture.runs(), [Program::Codex]);
}

// spec: program-updates/automatic/switched-off-while-it-waits [unit]
#[tokio::test]
async fn turning_it_off_drops_what_waited() {
    let (fixture, service) = codex_offered(CODEX_CASK).await;
    service.set_automatic(true);
    fixture.engine.turns(Program::Codex, 1);
    service.advance(T0 + AUTOMATIC_AFTER_MS).await;
    assert!(service.state().record.under_way(Program::Codex).is_some());
    service.set_automatic(false);
    fixture.engine.turns(Program::Codex, 0);
    service.advance(T0 + AUTOMATIC_AFTER_MS + MINUTE).await;
    assert!(fixture.runs().is_empty());
    assert_eq!(row(&service, Program::Codex, Lang::En).action, Some("update"));
}

/// What the service's PATH finds, with the versions and updaters of `inner`.
struct OnServicePath {
    path: String,
    inner: Arc<FakeHost>,
}

impl Host for OnServicePath {
    fn launcher(&self, program: Program) -> Option<PathBuf> {
        alondra_host::program_update::ProcessHost { environment: Some(vec![("PATH".into(), self.path.clone())]) }.launcher(program)
    }

    fn version(&self, launcher: &Path) -> Option<String> {
        self.inner.version(launcher)
    }

    fn update(&self, command: &UpdateCommand, log: &Path, started: &mut dyn FnMut(u32)) -> Ran {
        self.inner.update(command, log, started)
    }

    fn processes(&self) -> Option<Vec<Process>> {
        self.inner.processes()
    }

    fn born(&self, pid: u32) -> Option<u64> {
        self.inner.born(pid)
    }

    fn claude_settings(&self) -> Option<String> {
        self.inner.claude_settings()
    }
}

fn executable(path: &Path) {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

impl Fixture {
    /// A second copy of `program`, the one the user's terminal finds first.
    fn terminal_copy(&self, program: Program, version: &str) -> PathBuf {
        let copy = self.root.join("terminal").join(program.command());
        std::fs::create_dir_all(copy.parent().unwrap()).unwrap();
        std::fs::write(&copy, "x").unwrap();
        executable(&copy);
        self.host.mac().versions.insert(copy.clone(), Some(version.to_owned()));
        copy
    }

    /// The service with the copy it uses found on its own PATH.
    fn service_on_its_path(&self, program: Program) -> (String, Arc<Programs>) {
        let launcher = self.launcher(program);
        executable(&launcher);
        let path = launcher.parent().unwrap().display().to_string();
        let catalog = self.catalog.clone();
        let service = Programs::open(self.home.clone(), Arc::new(OnServicePath { path: path.clone(), inner: self.host.clone() }),
            self.releases.clone(), self.engine.clone(), Box::new(move || catalog.lock().unwrap().clone()));
        (path, service)
    }
}

// spec: program-updates/copies/the-same-copy-everywhere [unit]
#[tokio::test]
async fn the_copy_a_task_starts_is_the_one_shown_and_updated() {
    for (program, used, other, newest) in [
        (Program::ClaudeCode, "2.1.333", "2.1.355", "2.1.358"),
        (Program::Codex, "0.163.0", "0.170.0", "0.180.0"),
        (Program::Antigravity, "1.5.24", "1.5.31", "1.6.4"),
    ] {
        let fixture = Fixture::with(program, Kind::Own, used);
        let terminal = fixture.terminal_copy(program, other);
        fixture.releases.says(program, Ok(newest));
        fixture.updater_ends(program, Ran::Succeeded, Some(newest));
        let (path, service) = fixture.service_on_its_path(program);
        let launcher = fixture.launcher(program);
        assert_eq!(alondra_host::user::executable(&path, program.command()), Some(launcher.clone()), "what a task starts");
        service.check(T0).await;
        assert_eq!(row(&service, program, Lang::En).version, used);
        assert_eq!(service.press(program, T0), Pressed::Queued);
        service.advance(T0).await;
        settled(&service, program).await;
        let ran: Vec<PathBuf> = fixture.host.mac().runs.iter().map(|(_, command)| command.program.clone()).collect();
        assert_eq!(ran, [launcher]);
        assert_eq!(row(&service, program, Lang::En).outcome, Some(Outcome::Updated { from: used.into(), to: newest.into() }));
        assert_eq!(std::fs::read_to_string(&terminal).unwrap(), "x");
        assert_eq!(fixture.host.version(&terminal).as_deref(), Some(other));
    }
}

fn view(snapshot: alondra_view_model::programs::ProgramsSnapshot, state: &alondra_domain_model::ReadSnapshot, lang: Lang) -> alondra_view_model::View {
    let live = alondra_view_model::LiveSnapshot { programs: Some(snapshot), ..Default::default() };
    alondra_views::build("programs", alondra_views::RenderContext {
        domain: state.state(), index: state.index(), live: &live, client: alondra_view_model::Client::Ios, lang,
        transport: alondra_view_model::Transport::Loopback, cursor: "", rendered_at: "",
    }).unwrap()
}

fn screen(service: &Programs, lang: Lang, now: Millis) -> alondra_view_model::View {
    let state = alondra_domain_model::ReadSnapshot::build(Arc::new(alondra_domain_model::DomainState::new("epoch")));
    view(service.snapshot(lang, now), &state, lang)
}

fn screen_row(view: &alondra_view_model::View, id: &str) -> alondra_view_model::Row {
    view.sections.iter().flat_map(|section| &section.items)
        .find_map(|item| match item {
            alondra_view_model::Item::Row(row) if row.id == id => Some(row.clone()),
            _ => None,
        })
        .unwrap()
}

fn notices(view: &alondra_view_model::View) -> Vec<String> {
    view.sections.iter().flat_map(|section| &section.items)
        .filter_map(|item| match item {
            alondra_view_model::Item::Notice(notice) => Some(notice.text.clone()),
            _ => None,
        })
        .collect()
}

// spec: program-updates/copies/settings-says-nothing [unit]
#[tokio::test]
async fn settings_shows_one_row_whatever_other_copies_there_are() {
    let fixture = Fixture::with(Program::ClaudeCode, Kind::Own, "2.1.333");
    fixture.releases.says(Program::ClaudeCode, Ok("2.1.358"));
    let (_, service) = fixture.service_on_its_path(Program::ClaudeCode);
    service.check(T0).await;
    let alone = screen(&service, Lang::En, T0);
    fixture.terminal_copy(Program::ClaudeCode, "2.1.355");
    service.check(T0).await;
    assert_eq!(screen(&service, Lang::En, T0), alone);
    assert_eq!(service.snapshot(Lang::En, T0).programs.len(), 1);
}

const GPT_9_NOVA: &str = "format = 1\nrevision = 9\n[[model]]\nid = \"codex/gpt-9-nova\"\nname = \"GPT-9 Nova\"\nrequires = \"0.170.0\"\n\
    price = { input = 2, output = 10 }\n";

#[derive(Clone, Copy, Debug)]
enum Standing {
    NothingNewer,
    Available,
    WaitsForATurn,
    WaitsForAntigravity,
    Accepted,
    Installing,
    Failed,
}

// spec: settings-screen/programs/each-state-of-a-program [unit]
#[tokio::test]
async fn the_row_says_where_the_program_is_and_offers_only_what_can_be_done() {
    use Standing::*;
    for (standing, english, spanish, buttons) in [
        (NothingNewer, "0.163.0 · up to date", "0.163.0 · al día", None),
        (Available, "0.163.0 · 0.180.0 available, with GPT-9 Nova", "0.163.0 · 0.180.0 disponible, con GPT-9 Nova", Some(("Update", "Actualizar"))),
        (WaitsForATurn, "Updates when 1 turn ends", "Se actualiza cuando acabe 1 turno", Some(("Cancel", "Cancelar"))),
        (WaitsForAntigravity, "Updates after Antigravity", "Se actualiza después de Antigravity", Some(("Cancel", "Cancelar"))),
        (Accepted, "Preparing the update…", "Preparando la actualización…", Some(("Cancel", "Cancelar"))),
        (Installing, "Updating…", "Actualizando…", None),
        (Failed, "0.163.0 · Not updated: No space", "0.163.0 · No se actualizó: No space", Some(("Retry", "Reintentar"))),
    ] {
        let mut fixture = Fixture::with(Program::Codex, CODEX_CASK, "0.163.0");
        fixture.install(Program::Antigravity, Kind::Cask("antigravity-cli"), "1.5.24");
        *fixture.catalog.lock().unwrap() = Arc::new(model_catalog::parse(GPT_9_NOVA.as_bytes()).unwrap());
        let newest = if matches!(standing, NothingNewer) { "0.163.0" } else { "0.180.0" };
        fixture.releases.says(Program::Codex, Ok(newest));
        fixture.releases.says(Program::Antigravity, Ok("1.6.4"));
        let service = fixture.service();
        service.check(T0).await;
        let mut running = None;
        match standing {
            NothingNewer | Available => {}
            Accepted => {
                service.press(Program::Codex, T0);
            }
            Failed => {
                fixture.updater_ends(Program::Codex, Ran::Failed("No space".into()), None);
                service.press(Program::Codex, T0);
                service.advance(T0).await;
                settled(&service, Program::Codex).await;
            }
            WaitsForATurn => {
                fixture.engine.turns(Program::Codex, 1);
                service.press(Program::Codex, T0);
                service.advance(T0).await;
            }
            WaitsForAntigravity | Installing => {
                let first = if matches!(standing, Installing) { Program::Codex } else { Program::Antigravity };
                running = Some(fixture.gate());
                service.press(first, T0);
                service.advance(T0).await;
                assert_eq!(fixture.started.recv().await, Some(first));
                if first == Program::Antigravity {
                    service.press(Program::Codex, T0 + 1);
                    service.advance(T0 + 1).await;
                }
            }
        }
        for (lang, text, button) in [(Lang::En, english, buttons.map(|b| b.0)), (Lang::Es, spanish, buttons.map(|b| b.1))] {
            let row = screen_row(&screen(&service, lang, T0), "codex");
            assert_eq!(row.subtitle.as_deref(), Some(text), "{standing:?}");
            assert_eq!(row.actions.first().map(|action| action.label.as_str()), button, "{standing:?}");
        }
        drop(running);
        // The released updater still writes in the test's folder.
        while Arc::strong_count(&service) > 1 {
            tokio::task::yield_now().await;
        }
    }
}

// spec: settings-screen/programs/when-it-was-checked [unit]
#[tokio::test]
async fn the_screen_says_when_it_last_looked_and_one_check_runs_at_a_time() {
    let fixture = Fixture::with(Program::Codex, CODEX_CASK, "0.163.0");
    fixture.releases.says(Program::Codex, Ok("0.180.0"));
    let service = fixture.service();
    service.check(T0).await;
    let shown = screen(&service, Lang::En, T0 + 12 * MINUTE);
    assert_eq!(screen_row(&shown, "check").subtitle.as_deref(), Some("Checked 12 minutes ago"));
    assert_eq!(screen_row(&shown, "check").actions[0].label, "Check now");

    let (release, held) = tokio::sync::oneshot::channel();
    *fixture.releases.held.lock().unwrap() = Some(held);
    tokio::join!(service.check(T0 + 13 * MINUTE), service.check(T0 + 13 * MINUTE), service.check(T0 + 13 * MINUTE), async {
        fixture.releases.entered.notified().await;
        assert!(service.snapshot(Lang::En, T0).checking);
        release.send(()).unwrap();
    });
    assert_eq!(fixture.releases.asked.lock().unwrap().len(), 2, "one check before and one for the three presses");
    assert!(!service.snapshot(Lang::En, T0).checking);
}

// spec: settings-screen/programs/switch [unit]
#[tokio::test]
async fn the_automatic_mode_has_a_switch_that_says_what_it_does() {
    let fixture = Fixture::with(Program::Codex, CODEX_CASK, "0.163.0");
    let service = fixture.service();
    for (lang, title, off, says) in [
        (Lang::En, "Update programs automatically", "Off", ["24 hours", "never cuts a turn", "Alondra's own updates"]),
        (Lang::Es, "Actualizar los programas automáticamente", "Desactivado", ["24 horas", "nunca corta un turno", "actualizaciones de Alondra"]),
    ] {
        let shown = screen(&service, lang, T0);
        let switch = screen_row(&shown, "automatic");
        assert_eq!((switch.title.as_str(), switch.badges[0].text.as_str()), (title, off));
        assert!(notices(&shown).iter().any(|footer| says.iter().all(|part| footer.contains(part))), "{:?}", notices(&shown));
    }
    service.set_automatic(true);
    let restarted = fixture.service();
    assert_eq!(screen_row(&screen(&restarted, Lang::En, T0), "automatic").badges[0].text, "On");
}

struct Phone {
    fixture: Fixture,
    service: Arc<Programs>,
    domain: Arc<dyn alondra_engine_ports::Runtime>,
    client: Arc<crate::client_routes::Client>,
    home: PathBuf,
    _directory: Directory,
}

/// A Mac with Codex to update and the daemon an iPhone talks to.
async fn mac_of_an_iphone() -> Phone {
    let (fixture, service) = codex_offered(CODEX_CASK).await;
    let directory = Directory::new();
    let home = directory.join("daemon");
    std::fs::create_dir_all(&home).unwrap();
    let domain: Arc<dyn alondra_engine_ports::Runtime> = Arc::new(crate::engine_tests::open(&home).unwrap());
    let client = crate::client_routes::Client::open(domain.clone(), &home, Default::default());
    client.use_programs(service.clone());
    assert!(fixture.engine.screens.set(Arc::downgrade(&client)).is_ok());
    Phone { fixture, service, domain, client, home, _directory: directory }
}

async fn press_from_the_iphone(mac: &Phone, action_id: &str, data_epoch: &str) {
    let request = serde_json::from_value(serde_json::json!({
        "protocol": alondra_view_model::VIEWS_PROTOCOL, "command_id": "5f0c2d9e-8d0b-4c71-9b0e-000000000001",
        "data_epoch": data_epoch, "client": "ios", "lang": "en", "action_id": action_id,
    })).unwrap();
    crate::views::actions::execute_action(&*mac.domain, &mac.client, &mac.home, "test-device", request, None, || Ok(())).await.unwrap();
}

// spec: settings-screen/programs/from-an-iphone [unit]
#[tokio::test]
async fn the_iphone_names_only_the_program_of_the_mac_it_has_open() {
    use alondra_view_model::action_id::{ActionId, Verb};
    let mac = mac_of_an_iphone().await;
    let other = mac_of_an_iphone().await;
    let read = mac.domain.read();
    let epoch = read.state().data_epoch.0.clone();
    let pressed = screen_row(&view(mac.service.snapshot(Lang::En, T0), &read, Lang::En), "codex").actions.remove(0);
    let named = ActionId::parse(&pressed.id).unwrap();
    assert_eq!((named.verb, named.subject.as_str(), pressed.option_id), (Verb::ProgramUpdate, "codex", None));

    let unknown = ActionId::new(Verb::ProgramUpdate, "node", named.revision, None).unwrap().to_string();
    press_from_the_iphone(&mac, &unknown, &epoch).await;
    assert!(serde_json::from_value::<Action>(serde_json::json!({"action": "update", "program": "node"})).is_err());
    assert!(serde_json::from_value::<Action>(serde_json::json!({"action": "update", "program": "codex", "command": "x"})).is_err());
    press_from_the_iphone(&other, &pressed.id, &epoch).await;
    for mac in [&mac, &other] {
        assert_eq!(mac.service.state().record.under_way(Program::Codex), None);
        assert!(mac.fixture.runs().is_empty());
    }

    press_from_the_iphone(&mac, &pressed.id, &epoch).await;
    settled(&mac.service, Program::Codex).await;
    assert_eq!((mac.fixture.runs(), other.fixture.runs()), (vec![Program::Codex], vec![]));
}

// spec: program-updates/versions/failing-version-installed [unit]
#[tokio::test]
async fn settings_warns_of_a_failing_version_that_is_installed_and_holds_nothing() {
    let fixture = Fixture::with(Program::Codex, CODEX_CASK, "0.181.0");
    fixture.marks_failing(Program::Codex, "0.181.0", "it cannot resume a session");
    fixture.releases.says(Program::Codex, Ok("0.181.0"));
    let service = fixture.service();
    service.check(T0).await;
    for (lang, said) in [
        (Lang::En, "0.181.0 has a known problem: it cannot resume a session"),
        (Lang::Es, "La 0.181.0 tiene un problema conocido: it cannot resume a session"),
    ] {
        assert_eq!(notices(&screen(&service, lang, T0))[0], said);
    }
    assert!(!fixture.held(), "a task starts on it");
}

// spec: program-updates/versions/one-quiet-line [unit]
#[tokio::test]
async fn one_quiet_line_says_what_can_be_updated() {
    let (fixture, service) = codex_offered(CODEX_CASK).await;
    let says = |service: &Programs| [service.line(Lang::En), service.line(Lang::Es)].map(Option::unwrap);
    assert_eq!(says(&service), ["Codex 0.180.0 available", "Codex 0.180.0 disponible"]);
    fixture.install(Program::ClaudeCode, Kind::Own, "2.1.354");
    fixture.releases.says(Program::ClaudeCode, Ok("2.1.358"));
    service.check(T0 + MINUTE).await;
    assert_eq!(says(&service), ["2 programs can be updated", "2 programas por actualizar"]);
}
