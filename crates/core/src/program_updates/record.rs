//! The one file that says what is known and under way, and every change that can be made to it. It
//! is written before anything it describes starts.
// implements: program-updates
use std::collections::BTreeMap;
use std::io::{self, Write as _};
use std::path::Path;

use serde::{Deserialize, Serialize};

use super::{newer_release, offer, same_version, CheckError, Offer, Program, Ran, AUTOMATIC_AFTER_MS};
use crate::model_catalog::Catalog;
use crate::Millis;

pub const FILE_NAME: &str = "program-updates.json";
const SET_ASIDE_NAME: &str = "program-updates.unreadable.json";
const MAX_LINE_CHARS: usize = 200;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Record {
    /// The automatic mode.
    pub auto: bool,
    pub programs: BTreeMap<Program, ProgramRecord>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProgramRecord {
    pub newest: Option<Seen>,
    pub checked_at: Option<Millis>,
    /// Why the last check failed; `newest` keeps what an earlier one found.
    pub error: Option<CheckError>,
    pub under_way: Option<UnderWay>,
    pub last: Option<Finished>,
    /// The version whose install failed: the automatic mode does not try it again.
    pub failed: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Seen {
    pub version: String,
    pub first_seen: Millis,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Step {
    Waiting,
    Installing,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UnderWay {
    pub step: Step,
    pub from: String,
    /// What was offered; none when Alondra updates a program it needs newer and knows no newest.
    #[serde(default)]
    pub to: Option<String>,
    /// Whether the install overwrites the program in use.
    pub replaces: bool,
    #[serde(default)]
    pub automatic: bool,
    /// The installed version is one Alondra cannot run, so no offer is needed to update it.
    #[serde(default)]
    pub required: bool,
    /// Set just before the updater starts, from when there is no Cancel.
    #[serde(default)]
    pub launched: bool,
    #[serde(default)]
    pub updater: Option<u32>,
    /// When the updater's process started, which tells it from a later one with the same number.
    #[serde(default)]
    pub updater_born: Option<u64>,
    #[serde(default)]
    pub asked_at: Millis,
}

impl UnderWay {
    /// Whether the process that now has the updater's number, born when `born` says, is the updater.
    pub fn updater_runs(&self, born: Option<u64>) -> bool {
        born.is_some() && self.updater_born.is_none_or(|updater| born == Some(updater))
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Finished {
    pub outcome: Outcome,
    /// The version installed when it ended, when the program said it.
    #[serde(default)]
    pub installed: Option<String>,
    pub at: Millis,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Outcome {
    Updated { from: String, to: String },
    Unchanged { version: String },
    UpdaterFailed { line: String },
    NoAnswer,
    TimedOut,
    CutOff,
    AnotherWindow,
    NotOffered { version: String, reason: String },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Pressed {
    Queued,
    AlreadyUnderWay,
    NothingToInstall,
}

/// What an update under way waits for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Next {
    Nothing,
    Installing,
    AfterProgram(Program),
    AnotherWindow,
    Turns(usize),
    Start,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Begin {
    /// The record says it is being installed: run the updater now.
    Start,
    NotNow,
    /// It was offered no longer, so there is nothing under way.
    Dropped,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Restart {
    Nothing,
    StillWaiting,
    /// The updater still runs: wait for it to end, then `interrupted`.
    AwaitUpdater(u32),
    /// It is gone: ask the program its version, then `interrupted`.
    AskVersion,
}

fn last_line(output: &str) -> String {
    output.lines().map(str::trim).rfind(|line| !line.is_empty()).unwrap_or_default().chars().take(MAX_LINE_CHARS).collect()
}

impl Record {
    /// A file that cannot be read is set aside: it holds nothing and the automatic mode is off.
    pub fn load(home: &Path) -> Self {
        let path = home.join(FILE_NAME);
        let read = match std::fs::read(&path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Self::default(),
            read => read.ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()),
        };
        read.unwrap_or_else(|| {
            let _ = std::fs::rename(&path, home.join(SET_ASIDE_NAME));
            Self::default()
        })
    }

    /// The record as it is, for whoever only reads it: the daemon's service is its one writer.
    pub fn read(home: &Path) -> Self {
        std::fs::read(home.join(FILE_NAME)).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default()
    }

    /// Whole or not at all.
    pub fn save(&self, home: &Path) -> io::Result<()> {
        let staged = home.join(format!("{FILE_NAME}.{}", std::process::id()));
        let mut file = std::fs::File::create(&staged)?;
        file.write_all(&serde_json::to_vec_pretty(self)?)?;
        file.sync_all()?;
        std::fs::rename(staged, home.join(FILE_NAME))
    }

    pub fn program(&self, program: Program) -> Option<&ProgramRecord> {
        self.programs.get(&program)
    }

    fn entry(&mut self, program: Program) -> &mut ProgramRecord {
        self.programs.entry(program).or_default()
    }

    pub fn under_way(&self, program: Program) -> Option<&UnderWay> {
        self.program(program)?.under_way.as_ref()
    }

    pub fn newest(&self, program: Program) -> Option<&str> {
        Some(self.program(program)?.newest.as_ref()?.version.as_str())
    }

    pub fn offer(&self, program: Program, installed: &str, catalog: &Catalog) -> Offer {
        offer(program, installed, self.newest(program), catalog)
    }

    /// What a check found. A failed one keeps the last newest known.
    pub fn checked(&mut self, program: Program, found: Result<String, CheckError>, now: Millis) {
        let entry = self.entry(program);
        entry.checked_at = Some(now);
        match found {
            Ok(version) => {
                entry.error = None;
                if entry.newest.as_ref().is_none_or(|seen| seen.version != version) {
                    entry.newest = Some(Seen { version, first_seen: now });
                }
            }
            Err(error) => entry.error = Some(error),
        }
    }

    /// Forgets how the last update ended once the program is at another version than it left it.
    pub fn seen_installed(&mut self, program: Program, installed: &str) {
        if let Some(entry) = self.programs.get_mut(&program)
            && entry.last.as_ref().is_some_and(|last| !last.installed.as_deref().is_some_and(|left| same_version(left, installed)))
        {
            entry.last = None;
        }
    }

    fn queue(&mut self, program: Program, update: UnderWay) {
        let entry = self.entry(program);
        entry.last = None;
        entry.under_way = Some(update);
    }

    /// The user's Update button. An automatic update that waits becomes theirs, so it holds turns.
    pub fn press(&mut self, program: Program, installed: &str, catalog: &Catalog, replaces: bool, now: Millis) -> Pressed {
        if let Some(update) = self.programs.get_mut(&program).and_then(|entry| entry.under_way.as_mut()) {
            update.automatic = false;
            return Pressed::AlreadyUnderWay;
        }
        let Offer::Available { version, .. } = self.offer(program, installed, catalog) else { return Pressed::NothingToInstall };
        self.queue(program, UnderWay {
            step: Step::Waiting, from: installed.to_owned(), to: Some(version), replaces,
            automatic: false, required: false, launched: false, updater: None, updater_born: None, asked_at: now,
        });
        Pressed::Queued
    }

    /// The update of a program too old for Alondra, asked by nobody or by the user.
    pub fn require(&mut self, program: Program, installed: &str, replaces: bool, now: Millis) -> Pressed {
        if let Some(update) = self.programs.get_mut(&program).and_then(|entry| entry.under_way.as_mut()) {
            update.required = true;
            update.automatic = false;
            return Pressed::AlreadyUnderWay;
        }
        let to = self.newest(program).filter(|newest| newer_release(newest, installed)).map(str::to_owned);
        self.queue(program, UnderWay {
            step: Step::Waiting, from: installed.to_owned(), to, replaces,
            automatic: false, required: true, launched: false, updater: None, updater_born: None, asked_at: now,
        });
        Pressed::Queued
    }

    /// Queues the automatic update that is due, if any.
    pub fn start_due(&mut self, program: Program, installed: &str, catalog: &Catalog, replaces: bool, now: Millis) -> bool {
        if !self.auto || self.under_way(program).is_some() {
            return false;
        }
        let Offer::Available { version, .. } = self.offer(program, installed, catalog) else { return false };
        let Some(entry) = self.program(program) else { return false };
        let waited = entry.newest.as_ref().is_some_and(|seen| now.saturating_sub(seen.first_seen) >= AUTOMATIC_AFTER_MS);
        if !waited || entry.failed.as_deref().is_some_and(|failed| same_version(failed, &version)) {
            return false;
        }
        self.entry(program).under_way = Some(UnderWay {
            step: Step::Waiting, from: installed.to_owned(), to: Some(version), replaces,
            automatic: true, required: false, launched: false, updater: None, updater_born: None, asked_at: now,
        });
        true
    }

    pub fn set_auto(&mut self, on: bool) {
        self.auto = on;
        if !on {
            for entry in self.programs.values_mut() {
                if entry.under_way.as_ref().is_some_and(|update| update.automatic && update.step == Step::Waiting) {
                    entry.under_way = None;
                }
            }
        }
    }

    /// Only an update that has not begun can be cancelled.
    pub fn cancel(&mut self, program: Program) -> bool {
        if self.under_way(program).is_none_or(|update| update.launched || update.updater.is_some()) {
            return false;
        }
        self.entry(program).under_way = None;
        true
    }

    fn installing_besides(&self, program: Program) -> Option<Program> {
        self.programs.iter()
            .find(|(other, entry)| **other != program && entry.under_way.as_ref().is_some_and(|update| update.step == Step::Installing))
            .map(|(other, _)| *other)
    }

    /// `turns` of the program under way, and whether a process that is not Alondra's uses it. Both
    /// only matter to an install that replaces the program in use.
    pub fn next(&self, program: Program, turns: usize, other_window: bool) -> Next {
        match self.under_way(program) {
            None => Next::Nothing,
            Some(update) if update.step == Step::Installing => Next::Installing,
            Some(update) => match self.installing_besides(program) {
                Some(other) => Next::AfterProgram(other),
                None if update.replaces && other_window => Next::AnotherWindow,
                None if update.replaces && turns > 0 => Next::Turns(turns),
                None => Next::Start,
            },
        }
    }

    /// Whether the program in use is being overwritten, so nothing may start it.
    pub fn replacing(&self, program: Program) -> bool {
        self.under_way(program).is_some_and(|update| update.replaces && update.step == Step::Installing)
    }

    /// Whether new turns of `program` wait. An automatic update holds them only while it installs,
    /// and one that waits for another program's holds nothing.
    pub fn holds_turns(&self, program: Program) -> bool {
        self.under_way(program).is_some_and(|update| {
            update.replaces && match update.step {
                Step::Installing => true,
                Step::Waiting => !update.automatic && self.installing_besides(program).is_none(),
            }
        })
    }

    /// A window of the user's own uses the program it was about to replace. An automatic update is
    /// put off without saying anything.
    pub fn another_window(&mut self, program: Program, now: Millis) {
        let Some(update) = self.under_way(program).filter(|update| update.step == Step::Waiting) else { return };
        let (automatic, from) = (update.automatic, update.from.clone());
        let entry = self.entry(program);
        entry.under_way = None;
        if !automatic {
            entry.last = Some(Finished { outcome: Outcome::AnotherWindow, installed: Some(from), at: now });
        }
    }

    /// Checks again what was offered and marks the update as being installed. Save the record
    /// before starting the updater.
    pub fn begin(&mut self, program: Program, installed: &str, catalog: &Catalog, now: Millis) -> Begin {
        let Some(update) = self.under_way(program).cloned() else { return Begin::NotNow };
        if update.step != Step::Waiting || self.installing_besides(program).is_some() {
            return Begin::NotNow;
        }
        let mut to = update.to;
        if !update.required {
            match self.offer(program, installed, catalog) {
                Offer::Available { version, .. } => to = Some(version),
                Offer::Unknown => {}
                Offer::UpToDate => {
                    self.entry(program).under_way = None;
                    return Begin::Dropped;
                }
                Offer::Failing { version, reason } => {
                    let entry = self.entry(program);
                    entry.under_way = None;
                    entry.last = Some(Finished {
                        outcome: Outcome::NotOffered { version, reason }, installed: Some(installed.to_owned()), at: now,
                    });
                    return Begin::Dropped;
                }
            }
        }
        if let Some(update) = self.entry(program).under_way.as_mut() {
            update.step = Step::Installing;
            update.from = installed.to_owned();
            update.to = to;
        }
        Begin::Start
    }

    /// A turn began between the count and the record saying it is installed: it waits again.
    pub fn postpone(&mut self, program: Program) {
        if let Some(update) = self.entry(program).under_way.as_mut().filter(|update| update.updater.is_none()) {
            update.step = Step::Waiting;
        }
    }

    /// The updater is about to start; false when the update was cancelled meanwhile or another
    /// watcher already launched it.
    pub fn launch(&mut self, program: Program) -> bool {
        let update = self.entry(program).under_way.as_mut().filter(|update| update.step == Step::Installing && !update.launched);
        let going = update.is_some();
        if let Some(update) = update {
            update.launched = true;
        }
        going
    }

    pub fn updater_started(&mut self, program: Program, pid: u32, born: Option<u64>) {
        if let Some(update) = self.entry(program).under_way.as_mut() {
            update.updater = Some(pid);
            update.updater_born = born;
        }
    }

    fn close(&mut self, program: Program, outcome: Outcome, installed: Option<String>, now: Millis) -> Outcome {
        let entry = self.entry(program);
        let update = entry.under_way.take();
        entry.failed = match outcome {
            Outcome::Updated { .. } => None,
            _ => update.and_then(|update| update.to),
        };
        entry.last = Some(Finished { outcome: outcome.clone(), installed, at: now });
        outcome
    }

    /// The updater ended; `installed` is what the program answers afterwards.
    pub fn finished(&mut self, program: Program, ran: &Ran, installed: Option<&str>, now: Millis) -> Option<Outcome> {
        let from = self.under_way(program)?.from.clone();
        let outcome = match (ran, installed) {
            (Ran::Failed(output), _) => Outcome::UpdaterFailed { line: last_line(output) },
            (Ran::TimedOut, _) => Outcome::TimedOut,
            (Ran::Succeeded, None) => Outcome::NoAnswer,
            (Ran::Succeeded, Some(version)) if same_version(version, &from) => Outcome::Unchanged { version: version.to_owned() },
            (Ran::Succeeded, Some(version)) => Outcome::Updated { from, to: version.to_owned() },
        };
        Some(self.close(program, outcome, installed.map(str::to_owned), now))
    }

    /// What a daemon that starts does with an update the last one left.
    pub fn after_restart(&self, program: Program, born: impl Fn(u32) -> Option<u64>) -> Restart {
        match self.under_way(program) {
            None => Restart::Nothing,
            Some(update) if update.step == Step::Waiting => Restart::StillWaiting,
            Some(update) => match update.updater {
                Some(pid) if update.updater_runs(born(pid)) => Restart::AwaitUpdater(pid),
                _ => Restart::AskVersion,
            },
        }
    }

    /// Closes an installing update whose updater's end nobody saw, without ever running it again.
    pub fn interrupted(&mut self, program: Program, installed: Option<&str>, now: Millis) -> Option<Outcome> {
        let from = self.under_way(program).filter(|update| update.step == Step::Installing)?.from.clone();
        let outcome = match installed {
            None => Outcome::NoAnswer,
            Some(version) if same_version(version, &from) => Outcome::CutOff,
            Some(version) => Outcome::Updated { from, to: version.to_owned() },
        };
        Some(self.close(program, outcome, installed.map(str::to_owned), now))
    }
}
