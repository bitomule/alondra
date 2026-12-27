// implements: spec-reading
//! Runs git with what it reads coming from git's objects alone, for the reading of specs and the
//! parts of this crate that read specs through it.
use alondra_foundation::outside::Command;
use std::io::Read;
use std::path::Path;
use std::process::{Child, Stdio};
use std::sync::mpsc;
use std::time::Duration;

#[cfg(test)]
thread_local! {
    pub(crate) static STARTED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The git commands started, by the folder they were started at.
#[cfg(test)]
pub(crate) static RAN: std::sync::Mutex<Vec<(std::path::PathBuf, Vec<String>)>> = std::sync::Mutex::new(Vec::new());

/// Starts git at `dir` with `envs` added and the repository's replacement objects, grafts and
/// cached commit graph ignored: what is read comes from git's objects, never from something the
/// agent can write beside them.
pub(crate) fn start_git(dir: &Path, args: &[&str], envs: &[(&str, &str)], stdin: Stdio) -> Result<Child, String> {
    #[cfg(test)]
    STARTED.with(|started| started.set(started.get() + 1));
    #[cfg(test)]
    RAN.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push((dir.to_path_buf(), args.iter().map(|arg| (*arg).to_owned()).collect()));
    Command::new("git").arg("-C").arg(dir).args(["-c", "core.commitGraph=false"]).args(args)
        .env("GIT_NO_REPLACE_OBJECTS", "1").env("GIT_GRAFT_FILE", "/dev/null").envs(envs.iter().copied())
        .stdin(stdin).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()
        .map_err(|error| format!("git could not run: {error}"))
}

/// How a git command ended: whether it succeeded, its exit code, and what it printed.
pub(crate) struct GitRun {
    pub(crate) success: bool,
    pub(crate) code: Option<i32>,
    pub(crate) stdout: Vec<u8>,
    pub(crate) stderr: Vec<u8>,
}

/// Runs git as `start_git` starts it, killed when it has not finished within `limit`; a command
/// that ran and failed is a `GitRun`, not an error.
pub(crate) fn run_git(dir: &Path, args: &[&str], envs: &[(&str, &str)], limit: Duration) -> Result<GitRun, String> {
    let mut child = start_git(dir, args, envs, Stdio::null())?;
    let drain = |pipe: Option<Box<dyn Read + Send>>| std::thread::spawn(move || {
        let mut bytes = vec![];
        if let Some(mut pipe) = pipe {
            let _ = pipe.read_to_end(&mut bytes);
        }
        bytes
    });
    let stdout = drain(child.stdout.take().map(|pipe| Box::new(pipe) as Box<dyn Read + Send>));
    let stderr = drain(child.stderr.take().map(|pipe| Box::new(pipe) as Box<dyn Read + Send>));
    // The child stays unreaped until `wait` returns, so its pid cannot name another process when
    // the deadline kills it.
    let pid = child.id() as libc::pid_t;
    let (exited, exit) = mpsc::channel();
    std::thread::spawn(move || exited.send(child.wait()));
    let status = match exit.recv_timeout(limit) {
        Ok(status) => status.map_err(|error| format!("git could not run: {error}"))?,
        Err(_) => {
            unsafe { libc::kill(pid, libc::SIGKILL) };
            let _ = exit.recv();
            return Err(format!("git {} did not finish within {} seconds", args.first().unwrap_or(&""), limit.as_secs()));
        }
    };
    Ok(GitRun { success: status.success(), code: status.code(), stdout: stdout.join().unwrap_or_default(), stderr: stderr.join().unwrap_or_default() })
}

pub(crate) fn failure(command: &str, run: &GitRun) -> String {
    format!("git {command} failed: {}", String::from_utf8_lossy(&run.stderr).trim())
}

/// What git printed, or why it failed or did not finish within `limit`.
pub(crate) fn git_within(dir: &Path, args: &[&str], limit: Duration) -> Result<Vec<u8>, String> {
    let run = run_git(dir, args, &[], limit)?;
    if run.success { Ok(run.stdout) } else { Err(failure(args.first().unwrap_or(&""), &run)) }
}

#[cfg(test)]
#[path = "spec_reading_boundary_tests.rs"]
mod boundary_tests;
