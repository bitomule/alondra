//! One command a node handed Alondra: run without a shell in a process group of its own, its whole
//! output in a file, stopped with everything it started at its time limit or when Alondra stops it.
use alondra_domain_model::command_runs::{CommandEnd, TAIL_BYTES, tail};
use alondra_process_group::{Exits, Member};
use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

/// How long a process may take to end after it is asked to, before it is killed.
const GRACE: Duration = Duration::from_secs(2);

pub struct Spec {
    /// Where the command runs: its task's worktree.
    pub dir: PathBuf,
    pub arguments: Vec<String>,
    pub limit: Duration,
    /// The file that keeps its whole output, and that path as the node reads it.
    pub output: PathBuf,
    pub shown: String,
}

/// A command that runs: its first process, the leader of its group.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Running {
    leader: Member,
}

/// What a later run of Alondra needs to stop a command this one started.
#[derive(Debug, Serialize, Deserialize)]
struct Recorded {
    pid: i32,
    started: (u64, u64),
}

/// Starts the command; `ended` gets how it ended, from a thread of its own. A command that cannot
/// start ends at once, with the reason.
pub fn start(spec: Spec, ended: impl FnOnce(CommandEnd) + Send + 'static) -> Result<Running, CommandEnd> {
    let cannot = |reason: String| CommandEnd::CannotStart { reason };
    let Some((program, rest)) = spec.arguments.split_first() else { return Err(cannot("it names no program".into())) };
    let file = open_output(&spec.output).map_err(|error| cannot(format!("its output file {} cannot be written: {error}", spec.shown)))?;
    let errors = file.try_clone().map_err(|error| cannot(error.to_string()))?;
    let mut child = Command::new(program).args(rest).current_dir(&spec.dir)
        .stdin(Stdio::null()).stdout(file).stderr(errors).process_group(0)
        .spawn().map_err(|error| cannot(error.to_string()))?;
    let pid = i32::try_from(child.id()).unwrap_or(0);
    let leader = alondra_process_group::process(pid).ok().flatten().unwrap_or(Member { pid, started: (0, 0), zombie: false });
    let running = Running { leader };
    let started = Instant::now();
    std::thread::spawn(move || {
        let timed_out = !exits_within(&leader, spec.limit);
        if timed_out {
            running.stop();
        }
        let status = child.wait();
        let millis = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        let tail = last_output(&spec.output);
        ended(match (timed_out, status) {
            (true, _) => CommandEnd::TimedOut { millis, tail, output: spec.shown },
            (false, Ok(status)) => CommandEnd::Exited { code: code(status), millis, tail, output: spec.shown },
            (false, Err(error)) => CommandEnd::CannotStart { reason: format!("its end could not be read: {error}") },
        });
    });
    Ok(running)
}

impl Running {
    pub fn pid(&self) -> i32 {
        self.leader.pid
    }

    /// Stops the command and every process it started, those that left its group too.
    pub fn stop(&self) {
        stop(self.leader);
    }

    /// Writes what a later run of Alondra needs to stop it.
    pub fn record(&self, path: &Path) -> std::io::Result<()> {
        let recorded = Recorded { pid: self.leader.pid, started: self.leader.started };
        fs::write(path, serde_json::to_vec(&recorded)?)
    }
}

/// Stops the command an earlier run of Alondra recorded in `path`, if that process still runs.
pub fn stop_recorded(path: &Path) {
    let Ok(bytes) = fs::read(path) else { return };
    let Ok(recorded) = serde_json::from_slice::<Recorded>(&bytes) else { return };
    if let Ok(Some(leader)) = alondra_process_group::process(recorded.pid)
        && leader.started == recorded.started
    {
        stop(leader);
    }
}

fn stop(leader: Member) {
    let mut members = vec![leader];
    members.extend(alondra_process_group::members(leader.pid).unwrap_or_default());
    members.extend(alondra_process_group::tree(leader.pid).unwrap_or_default());
    members.sort();
    members.dedup();
    if let Err(error) = alondra_process_group::end_tree(&members, GRACE) {
        log!("a command Alondra ran for a node did not stop: {error}");
    }
}

/// Whether `leader` exited before `limit`, without reaping it.
fn exits_within(leader: &Member, limit: Duration) -> bool {
    let watched = Exits::new().and_then(|mut exits| {
        exits.watch(leader)?;
        exits.wait_for(limit)
    });
    watched.unwrap_or(true)
}

fn open_output(path: &Path) -> std::io::Result<File> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    File::create(path)
}

/// The exit code, or 128 plus the signal that ended it.
fn code(status: ExitStatus) -> i32 {
    use std::os::unix::process::ExitStatusExt;
    status.code().or_else(|| status.signal().map(|signal| 128 + signal)).unwrap_or(-1)
}

/// The end of the output file, as the node is told it.
fn last_output(path: &Path) -> String {
    let read = || -> std::io::Result<Vec<u8>> {
        let mut file = File::open(path)?;
        let length = file.metadata()?.len();
        let keep = u64::try_from(TAIL_BYTES * 2).unwrap_or(u64::MAX);
        file.seek(SeekFrom::Start(length.saturating_sub(keep)))?;
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;
        Ok(bytes)
    };
    read().map(|bytes| tail(&bytes)).unwrap_or_default()
}

#[cfg(test)]
#[path = "runner_tests.rs"]
pub(crate) mod tests;
