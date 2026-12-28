//! The daemon's one writer of `program-updates.json`: it asks every six hours for the newest
//! version of the programs this Mac has, runs one updater at a time, and closes what a daemon that
//! stopped left under way. What the engine knows of turns and sessions reaches it through
//! [`Machinery`].
// implements: program-updates
use std::collections::BTreeMap;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime};

use alondra_core::model_catalog::Catalog;
use alondra_core::program_updates::{
    self as updates, Begin, CheckError, Next, Offer, Outcome, Pressed, Program, Ran, Record, Request, Restart, Step,
    CHECK_EVERY, MAX_ANSWER_BYTES,
};
use alondra_core::text::Lang;
use alondra_core::{clock, Millis};
use alondra_host::program_update::{self as host_update, Found, Host, Install};
use alondra_view_model::programs::{ProgramAction, ProgramRow, ProgramsSnapshot};
use serde::{Deserialize, Serialize};
use tokio::sync::{watch, Notify};

const FETCH_TIMEOUT: Duration = Duration::from_secs(60);
/// How often the automatic mode's day and a window of the user's own are looked at again.
const LOOK_EVERY: Duration = Duration::from_secs(60);
const UPDATER_LOOK_EVERY: Duration = Duration::from_secs(2);

/// What a client may ask: it names a program and nothing else of what runs.
#[derive(Debug, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    Update { program: Program },
    Cancel { program: Program },
    SetAutomatic { on: bool },
    CheckNow,
    /// Only how they stand, with what was updated by hand read again.
    Status,
}

/// What the service needs of the rest of the daemon.
pub trait Machinery: Send + Sync {
    /// Turns of `program` under way: one that waits for a permission, a command a node left
    /// running, one on its way to its node and an orchestrator that is answering.
    fn turns_under_way(&self, program: Program) -> usize;
    /// Asks to close the sessions of `program` that rest; whether any is still open.
    fn close_resting(&self, program: Program) -> bool;
    /// What is held or shown changed.
    fn changed(&self);
    /// `program` is at another version: the models of its accounts are read again.
    fn updated(&self, program: Program);
}

pub trait Releases: Send + Sync {
    fn newest<'a>(&'a self, request: &'a Request) -> Pin<Box<dyn Future<Output = Result<String, CheckError>> + Send + 'a>>;
}

/// A GET that says nothing of the user: the version of Alondra and what it accepts.
pub(crate) async fn get(url: &str) -> Result<Vec<u8>, CheckError> {
    let client = alondra_engine_ports::web::client().timeout(FETCH_TIMEOUT)
        .user_agent(concat!("alondrad/", env!("CARGO_PKG_VERSION"))).no_gzip().build().map_err(|_| CheckError::NoNetwork)?;
    let mut response = client.get(url).header("accept", "*/*").send().await.map_err(|_| CheckError::NoNetwork)?;
    if response.status() != reqwest::StatusCode::OK {
        return Err(CheckError::Server(response.status().as_u16()));
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| CheckError::NoNetwork)? {
        if body.len() + chunk.len() > MAX_ANSWER_BYTES {
            return Err(CheckError::TooLarge);
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

pub struct Web;

impl Releases for Web {
    fn newest<'a>(&'a self, request: &'a Request) -> Pin<Box<dyn Future<Output = Result<String, CheckError>> + Send + 'a>> {
        Box::pin(async move { request.newest(&get(&request.url).await?) })
    }
}

/// An installed program, with the file its version was read from as it was then.
#[derive(Clone)]
struct Installed {
    found: Found,
    file: Option<(u64, SystemTime)>,
    version: Option<String>,
}

struct State {
    record: Record,
    installed: BTreeMap<Program, Installed>,
}

pub struct Programs {
    home: PathBuf,
    host: Arc<dyn Host + Send + Sync>,
    releases: Arc<dyn Releases>,
    machinery: Arc<dyn Machinery>,
    catalog: Box<dyn Fn() -> Arc<Catalog> + Send + Sync>,
    state: Mutex<State>,
    /// Counts what changed, for whoever waits for an update to end.
    changes: watch::Sender<u64>,
    nudge: Notify,
    advancing: tokio::sync::Mutex<()>,
    checking: tokio::sync::Mutex<()>,
    check_under_way: AtomicBool,
    checks: AtomicU64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RowState {
    UpToDate,
    Available,
    NotOffered,
    UnknownNewest,
    UnknownInstall,
    Waiting,
    Installing,
}

#[derive(Debug, Serialize)]
pub struct ProgramStatus {
    pub program: Program,
    pub name: &'static str,
    /// Empty when the program does not answer.
    pub version: String,
    pub state: RowState,
    pub text: String,
    pub notes: Vec<String>,
    /// `update`, `retry` or `cancel`.
    pub action: Option<&'static str>,
    /// The version offered or being installed.
    pub available: Option<String>,
    pub models: Vec<String>,
    /// Why the newest is not offered.
    pub reason: Option<String>,
    /// How many turns the update waits for.
    pub turns: Option<usize>,
    /// The program whose update it waits for.
    pub after: Option<Program>,
    /// How the last update ended.
    pub outcome: Option<Outcome>,
    pub finished_at: Option<Millis>,
    #[serde(skip)]
    pub versions: Option<String>,
    /// When the end `text` tells of happened.
    #[serde(skip)]
    pub said_at: Option<Millis>,
}

#[derive(Debug, Serialize)]
pub struct Status {
    pub automatic: bool,
    pub checked_at: Option<Millis>,
    pub checked_minutes_ago: Option<i64>,
    pub programs: Vec<ProgramStatus>,
    /// The one quiet line when there is something to update.
    pub line: Option<String>,
}

fn file_of(found: &Found) -> Option<(u64, SystemTime)> {
    let meta = std::fs::metadata(&found.real).ok()?;
    Some((meta.len(), meta.modified().ok()?))
}

fn replaces(found: &Found) -> bool {
    found.install.replaces_in_use(found.program)
}

impl Programs {
    pub fn open(home: PathBuf, host: Arc<dyn Host + Send + Sync>, releases: Arc<dyn Releases>, machinery: Arc<dyn Machinery>,
        catalog: Box<dyn Fn() -> Arc<Catalog> + Send + Sync>) -> Arc<Self> {
        let record = Record::load(&home);
        Arc::new(Self {
            home, host, releases, machinery, catalog, state: Mutex::new(State { record, installed: BTreeMap::new() }),
            changes: watch::Sender::new(0), nudge: Notify::new(), advancing: Default::default(),
            checking: Default::default(), check_under_way: AtomicBool::new(false), checks: AtomicU64::new(0),
        })
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Writes what `change` made of the record before anyone acts on it, and tells when it changed.
    fn update_record<T>(&self, change: impl FnOnce(&mut Record) -> T) -> T {
        let (value, changed) = {
            let mut state = self.state();
            let before = state.record.clone();
            let value = change(&mut state.record);
            let changed = state.record != before;
            if changed && let Err(error) = state.record.save(&self.home) {
                log!("cannot record the program updates: {error}");
            }
            (value, changed)
        };
        if changed {
            self.announce();
        }
        value
    }

    /// Looks at which programs are installed, asking a version only of a file that changed.
    pub fn scan(&self) {
        for program in Program::ALL {
            let found = host_update::find(&*self.host, program);
            let Some(found) = found else {
                if self.state().installed.remove(&program).is_some() {
                    self.announce();
                }
                continue;
            };
            let file = file_of(&found);
            let known = self.state().installed.get(&program)
                .is_some_and(|known| known.found == found && known.file == file && file.is_some());
            let replacing = self.state().record.under_way(program).is_some_and(|update| update.step == Step::Installing);
            if known || replacing && self.state().installed.contains_key(&program) {
                continue;
            }
            let version = self.host.version(&found.launcher).and_then(|text| updates::installed_version(&text));
            let idle = self.state().record.under_way(program).is_none();
            if idle && let Some(version) = &version {
                self.update_record(|record| record.seen_installed(program, version));
            }
            let before = self.state().installed.insert(program, Installed { found, file, version: version.clone() });
            if before.is_none_or(|before| before.version != version) {
                self.announce();
            }
        }
    }

    fn announce(&self) {
        self.changes.send_modify(|count| *count += 1);
        self.machinery.changed();
    }

    async fn scan_blocking(self: &Arc<Self>) {
        let service = self.clone();
        if clock::spawn_blocking(move || service.scan()).await.is_err() {
            log!("the look at the installed programs stopped");
        }
    }

    async fn newest(&self, program: Program) -> Option<Result<String, CheckError>> {
        let request = {
            let installed = self.state().installed.get(&program).cloned()?;
            let channel = host_update::channel(&*self.host, &installed.found);
            updates::request(program, &installed.found.install, channel, host_update::arch())?
        };
        Some(self.releases.newest(&request).await)
    }

    /// The check of every six hours, and "Check now". Asked again while one runs, it waits for that
    /// one.
    pub async fn check(self: &Arc<Self>, now: Millis) {
        let seen = self.checks.load(Ordering::SeqCst);
        let _one = self.checking.lock().await;
        if self.checks.load(Ordering::SeqCst) != seen {
            return;
        }
        self.check_under_way.store(true, Ordering::SeqCst);
        self.announce();
        self.ask_every_program(now).await;
        self.checks.fetch_add(1, Ordering::SeqCst);
        self.check_under_way.store(false, Ordering::SeqCst);
        self.announce();
    }

    async fn ask_every_program(self: &Arc<Self>, now: Millis) {
        self.state().installed.retain(|_, installed| installed.version.is_some());
        self.scan_blocking().await;
        for program in Program::ALL {
            if let Some(found) = self.newest(program).await {
                self.update_record(|record| record.checked(program, found, now));
            }
        }
        self.advance(now).await;
    }

    pub fn press(&self, program: Program, now: Millis) -> Pressed {
        self.scan();
        let Some(installed) = self.state().installed.get(&program).cloned() else { return Pressed::NothingToInstall };
        let Some(version) = installed.version.clone() else { return Pressed::NothingToInstall };
        if installed.found.install == Install::Unknown {
            return Pressed::NothingToInstall;
        }
        let catalog = (self.catalog)();
        let pressed = self.update_record(|record| record.press(program, &version, &catalog, replaces(&installed.found), now));
        self.nudge.notify_one();
        pressed
    }

    pub fn cancel(&self, program: Program) -> bool {
        let cancelled = self.update_record(|record| record.cancel(program));
        self.nudge.notify_one();
        cancelled
    }

    pub fn set_automatic(&self, on: bool) {
        self.update_record(|record| record.set_auto(on));
        self.nudge.notify_one();
    }

    /// The update of a program too old for Alondra, asked by nobody. `None` while it waits for its
    /// turns or another window; otherwise how it ended.
    pub async fn require(self: &Arc<Self>, program: Program, now: Millis) -> Option<Outcome> {
        let mut changes = self.changes.subscribe();
        self.scan_blocking().await;
        let installed = self.state().installed.get(&program).cloned()?;
        let version = installed.version.clone()?;
        if installed.found.install == Install::Unknown {
            return None;
        }
        self.update_record(|record| record.require(program, &version, replaces(&installed.found), now));
        self.advance(now).await;
        loop {
            {
                let state = self.state();
                match state.record.under_way(program) {
                    None => return state.record.program(program)?.last.as_ref().map(|last| last.outcome.clone()),
                    Some(update) if update.step == Step::Waiting => return None,
                    Some(_) => {}
                }
            }
            changes.changed().await.ok()?;
        }
    }

    /// The processes that are Alondra's own, which are not another window: the daemon and the
    /// hosts of its agents, which outlive the daemon that started them.
    fn own_processes(&self) -> Vec<u32> {
        let mut own = vec![std::process::id()];
        own.extend(self.host.processes().unwrap_or_default().into_iter()
            .filter(|process| process.path.file_name().and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("alondra")))
            .map(|process| process.pid));
        own
    }

    /// Starts whatever may start now.
    pub async fn advance(self: &Arc<Self>, now: Millis) {
        let _one = self.advancing.lock().await;
        self.scan_blocking().await;
        let catalog = (self.catalog)();
        let installed: Vec<(Program, Installed)> = self.state().installed.iter().map(|(program, installed)| (*program, installed.clone())).collect();
        for (program, installed) in &installed {
            if let Some(version) = &installed.version
                && installed.found.install != Install::Unknown {
                    self.update_record(|record| record.start_due(*program, version, &catalog, replaces(&installed.found), now));
                }
        }
        let mut pending: Vec<(Millis, Program)> = {
            let state = self.state();
            Program::ALL.into_iter().filter_map(|program| Some((state.record.under_way(program)?.asked_at, program))).collect()
        };
        pending.sort();
        for (_, program) in pending {
            let Some(installed) = installed.iter().find(|(other, _)| *other == program).map(|(_, installed)| installed.clone()) else { continue };
            self.advance_one(program, installed, now).await;
        }
    }

    async fn advance_one(self: &Arc<Self>, program: Program, installed: Installed, now: Millis) {
        let Some(version) = installed.version.clone() else { return };
        let replaces = self.state().record.under_way(program).is_some_and(|update| update.replaces);
        let turns = if replaces { self.machinery.turns_under_way(program) } else { 0 };
        let other = replaces && {
            let (service, found) = (self.clone(), installed.found.clone());
            clock::spawn_blocking(move || host_update::used_by_another(&*service.host, &found, &service.own_processes())).await.unwrap_or(true)
        };
        let next = self.state().record.next(program, turns, other);
        match next {
            Next::AnotherWindow => self.update_record(|record| record.another_window(program, now)),
            Next::Start => {
                if replaces && self.machinery.close_resting(program) {
                    return;
                }
                let required = self.state().record.under_way(program).is_none_or(|update| update.required);
                if !required && let Some(found) = self.newest(program).await {
                    self.update_record(|record| record.checked(program, found, now));
                }
                let catalog = (self.catalog)();
                if self.update_record(|record| record.begin(program, &version, &catalog, now)) != Begin::Start {
                    return;
                }
                if replaces && self.machinery.turns_under_way(program) > 0 {
                    self.update_record(|record| record.postpone(program));
                    return;
                }
                let service = self.clone();
                clock::spawn_blocking_unwatched(move || {
                    // A panic would leave the record installing, and the program held, until a restart.
                    if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| service.run_updater(program, installed.found))).is_err() {
                        log!("watching the update of {} broke", program.name());
                        service.see_out(program);
                    }
                });
            }
            Next::Nothing | Next::Installing | Next::AfterProgram(_) | Next::Turns(_) => {}
        }
    }

    fn run_updater(&self, program: Program, found: Found) {
        let ran = match host_update::update_command(&found) {
            Some(command) => {
                if !self.update_record(|record| record.launch(program)) {
                    return;
                }
                let log = self.home.join(format!("program-update-{}.log", program.id()));
                log!("updating {}: {} {}", program.name(), command.program.display(), command.args.join(" "));
                self.host.update(&command, &log, &mut |pid| {
                    let born = self.host.born(pid);
                    self.update_record(|record| record.updater_started(program, pid, born));
                })
            }
            None => Ran::Failed("Alondra does not know how it was installed".into()),
        };
        self.close(program, |record, installed, now| record.finished(program, &ran, installed, now));
    }

    /// Waits for an updater nobody watches any more and closes its update with what the program
    /// answers, without ever running it again.
    fn see_out(&self, program: Program) {
        let restart = self.state().record.after_restart(program, |pid| self.host.born(pid));
        let updater = match restart {
            Restart::Nothing | Restart::StillWaiting => return,
            Restart::AwaitUpdater(pid) => Some(pid),
            Restart::AskVersion => None,
        };
        while updater.is_some_and(|pid| {
            let born = self.host.born(pid);
            self.state().record.under_way(program).is_some_and(|update| update.updater_runs(born))
        }) {
            std::thread::sleep(UPDATER_LOOK_EVERY);
        }
        self.close(program, |record, installed, now| record.interrupted(program, installed, now));
    }

    /// Asks the program its version, however the updater ended, and records how it did.
    fn close(&self, program: Program, record: impl FnOnce(&mut Record, Option<&str>, Millis) -> Option<Outcome>) {
        let found = host_update::find(&*self.host, program);
        let version = found.as_ref().and_then(|found| self.host.version(&found.launcher)).and_then(|text| updates::installed_version(&text));
        if let Some(found) = found {
            let file = file_of(&found);
            let mut state = self.state();
            // One that stopped answering keeps the version it was at, so Update is still offered.
            let shown = version.clone().or_else(|| state.installed.get(&program).and_then(|known| known.version.clone())
                .or_else(|| state.record.under_way(program).map(|update| update.from.clone())));
            state.installed.insert(program, Installed { found, file, version: shown });
        }
        let outcome = self.update_record(|state| record(state, version.as_deref(), alondra_core::now_millis()));
        if let Some(outcome) = outcome {
            log!("{}", updates::outcome_text(program, &outcome, Lang::En));
            if matches!(outcome, Outcome::Updated { .. }) {
                self.machinery.updated(program);
            }
        }
        self.nudge.notify_one();
    }

    /// What a daemon that starts does with the updates the last one left: it never runs one again.
    pub fn recover(self: &Arc<Self>) {
        for program in Program::ALL {
            if self.state().record.under_way(program).is_none_or(|update| update.step == Step::Waiting) {
                continue;
            }
            let service = self.clone();
            clock::spawn_blocking_unwatched(move || service.see_out(program));
        }
    }

    /// Recovers, then checks every six hours and starts each update when it may.
    pub async fn run<T: Send + Sync>(self: Arc<Self>, mut domain: watch::Receiver<T>) {
        self.recover();
        let first = Duration::from_secs(30 + u64::from_str_radix(&crate::auth::random_hex(2), 16).unwrap_or(0) % 300);
        let mut next_check = clock::instant() + first;
        loop {
            self.advance(alondra_core::now_millis()).await;
            let look = {
                let state = self.state();
                state.record.auto || Program::ALL.into_iter().any(|program| state.record.under_way(program).is_some())
            };
            let until_check = next_check.saturating_duration_since(clock::instant());
            let wait = if look { until_check.min(LOOK_EVERY) } else { until_check };
            tokio::select! {
                () = clock::sleep(wait) => {}
                () = self.nudge.notified() => {}
                changed = domain.changed() => if changed.is_err() { return },
            }
            if clock::instant() >= next_check {
                self.check(alondra_core::now_millis()).await;
                next_check = clock::instant() + CHECK_EVERY;
            }
        }
    }

    /// What Settings, the terminal and `alondra update` show. Versions are read again here when a
    /// program changed, so one updated by hand is no longer offered.
    pub fn status(&self, lang: Lang, now: Millis) -> Status {
        self.scan();
        let catalog = (self.catalog)();
        let (record, installed) = {
            let state = self.state();
            (state.record.clone(), state.installed.clone())
        };
        let programs = installed.iter().map(|(&program, installed)| {
            let version = installed.version.clone().unwrap_or_default();
            let known = installed.found.install != Install::Unknown;
            let replaces = record.under_way(program).is_some_and(|update| update.replaces);
            let turns = if replaces { self.machinery.turns_under_way(program) } else { 0 };
            let next = record.next(program, turns, false);
            let row = updates::row(&record, program, &version, known, next, &catalog, lang);
            let offer = if known { record.offer(program, &version, &catalog) } else { Offer::Unknown };
            let reason = match &offer {
                Offer::Failing { reason, .. } => Some(reason.clone()),
                _ => None,
            };
            let (mut state, offered, models) = match offer {
                _ if !known => (RowState::UnknownInstall, None, vec![]),
                Offer::Unknown => (RowState::UnknownNewest, None, vec![]),
                Offer::UpToDate => (RowState::UpToDate, None, vec![]),
                Offer::Available { version, models } => (RowState::Available, Some(version), models),
                Offer::Failing { version, .. } => (RowState::NotOffered, Some(version), vec![]),
            };
            let under_way = record.under_way(program);
            if let Some(update) = under_way {
                state = if update.step == Step::Installing { RowState::Installing } else { RowState::Waiting };
            }
            let entry = record.program(program);
            ProgramStatus {
                program, name: program.name(), version, state, text: row.text, notes: row.notes,
                action: row.action.map(|action| match action {
                    updates::Action::Update => "update",
                    updates::Action::Cancel => "cancel",
                    updates::Action::Retry => "retry",
                }),
                available: under_way.and_then(|update| update.to.clone()).or(offered),
                models,
                reason,
                turns: match next {
                    Next::Turns(turns) => Some(turns),
                    _ => None,
                },
                after: match next {
                    Next::AfterProgram(other) => Some(other),
                    _ => None,
                },
                outcome: entry.and_then(|entry| entry.last.as_ref()).map(|last| last.outcome.clone()),
                finished_at: entry.and_then(|entry| entry.last.as_ref()).map(|last| last.at),
                versions: row.versions,
                said_at: row.finished_at,
            }
        }).collect();
        let checked_at = record.programs.values().filter_map(|entry| entry.checked_at).max();
        Status {
            automatic: record.auto, checked_at, checked_minutes_ago: checked_at.map(|at| (now - at).max(0) / 60_000),
            programs, line: self.line(lang),
        }
    }

    /// The quiet line from what the last look found: no file is touched.
    pub fn line(&self, lang: Lang) -> Option<String> {
        let catalog = (self.catalog)();
        let available: Vec<(Program, String)> = {
            let state = self.state();
            state.installed.iter()
                .filter(|(program, installed)| installed.found.install != Install::Unknown && state.record.under_way(**program).is_none())
                .filter_map(|(&program, installed)| match state.record.offer(program, installed.version.as_deref()?, &catalog) {
                    Offer::Available { version, .. } => Some((program, version)),
                    _ => None,
                })
                .collect()
        };
        updates::quiet_line(&available, None, false, lang)
    }

    /// What the "Programs" screen is built from.
    pub fn snapshot(&self, lang: Lang, now: Millis) -> ProgramsSnapshot {
        let status = self.status(lang, now);
        ProgramsSnapshot {
            automatic: status.automatic,
            checking: self.check_under_way.load(Ordering::SeqCst),
            checked_minutes_ago: status.checked_minutes_ago,
            programs: status.programs.into_iter().map(|row| ProgramRow {
                program: row.program,
                text: row.text,
                notes: row.notes,
                versions: row.versions,
                finished_minutes_ago: row.said_at.map(|at| (now - at).max(0) / 60_000),
                action: match row.action {
                    Some("update") => Some(ProgramAction::Update),
                    Some("retry") => Some(ProgramAction::Retry),
                    Some(_) => Some(ProgramAction::Cancel),
                    None => None,
                },
            }).collect(),
        }
    }

    pub fn home(&self) -> &Path {
        &self.home
    }
}

#[cfg(test)]
#[cfg(not(feature = "real-hosts"))]
#[path = "program_updates_tests.rs"]
mod tests;
