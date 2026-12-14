//! What the runner of `cases/` says about itself. A log that holds no result says nothing about
//! why, so every case is announced before it runs, the run ends with a summary, and a process that
//! watches the runner says how it ended when it did not get that far.

use std::io::Write;
use std::os::unix::process::ExitStatusExt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

use crate::{Outcome, ScenarioError};

/// Names the file the supervised runner writes once it has said its summary.
const FINISHED: &str = "SCENARIO_RUNNER_FINISHED";

/// Runs each case and writes its result, then the summary; returns the names of the failed ones.
/// A case that panics is a failed case, and the ones after it still run.
pub fn run_each(
    cases: &[(String, PathBuf)],
    check: impl Fn(&Path) -> Result<Outcome, ScenarioError>,
    out: &mut impl Write,
) -> std::io::Result<Vec<String>> {
    let mut failed = Vec::new();
    for (name, case) in cases {
        writeln!(out, "scenario {name} ...")?;
        out.flush()?;
        let started = Instant::now();
        let result = catch_unwind(AssertUnwindSafe(|| check(case)));
        let took = started.elapsed().as_secs_f64();
        match result {
            Ok(Ok(outcome)) => writeln!(out, "scenario {name} ... ok ({took:.2} s)\n{}", outcome.timings.line())?,
            Ok(Err(error)) => {
                writeln!(out, "scenario {name} ... FAILED ({took:.2} s)\n{error}")?;
                failed.push(name.clone());
            }
            Err(panic) => {
                let message = panic.downcast_ref::<&str>().copied().or_else(|| panic.downcast_ref::<String>().map(String::as_str));
                writeln!(out, "scenario {name} ... FAILED ({took:.2} s)\nthe runner panicked: {}", message.unwrap_or("no message"))?;
                failed.push(name.clone());
            }
        }
    }
    if failed.is_empty() {
        writeln!(out, "\n{} scenarios ok", cases.len())?;
    } else {
        writeln!(out, "\nfailed: {}", failed.join(", "))?;
    }
    out.flush()?;
    Ok(failed)
}

/// Whether this process is the runner another one watches.
pub fn supervised() -> bool {
    std::env::var_os(FINISHED).is_some()
}

/// Tells the watching process that the summary is out.
pub fn finished() {
    if let Some(marker) = std::env::var_os(FINISHED) {
        let _ = std::fs::write(marker, "");
    }
}

/// Runs `runner` and returns the status to exit with, writing why when it ended before
/// [`finished`]: killed by a signal, aborted, or exiting from the middle of a case.
pub fn supervise(mut runner: Command, marker: &Path, out: &mut impl Write) -> std::io::Result<i32> {
    let _ = std::fs::remove_file(marker);
    let status = runner.env(FINISHED, marker).status()?;
    if std::fs::remove_file(marker).is_ok() {
        return Ok(status.code().unwrap_or(1));
    }
    let how = match (status.signal(), status.code()) {
        (Some(signal), _) => format!("was ended by signal {signal}{}", signal_name(signal)),
        (None, code) => format!("exited with status {}", code.unwrap_or(-1)),
    };
    writeln!(out, "\nthe scenarios runner {how} before its summary: the case it was in is the last `scenario <name> ...` line with no result")?;
    out.flush()?;
    Ok(status.code().filter(|code| *code != 0).unwrap_or(1))
}

fn signal_name(signal: i32) -> &'static str {
    match signal {
        libc::SIGABRT => " (SIGABRT: an abort, a double panic or a stack overflow)",
        libc::SIGKILL => " (SIGKILL: killed from outside, as by the Mac running out of memory)",
        libc::SIGSEGV => " (SIGSEGV)",
        libc::SIGBUS => " (SIGBUS)",
        libc::SIGTERM => " (SIGTERM)",
        _ => "",
    }
}
