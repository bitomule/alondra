// implements: merge-queue
//! Runs, in a task's worktree, the suites whose ledger entry the spec engine lists as not passed at
//! a commit, and builds the commit that records them. The commands run without a shell, one after
//! the other, each in a process group of its own so that its time limit stops every process it
//! started. The commit is built in git's objects with a private index: no reference moves and no
//! file of the worktree changes.
use crate::branch_refresh::{at_head, git, line, with_env};
use alondra_domain_model::specs::engine::{Kind, Problem, Run, State};
use alondra_domain_model::specs::{self, SpecMode};
use alondra_domain_model::{ValidationItem, ValidationKind};
use alondra_engine_ports::spec_worktrees::SpecWorktrees as _;
use alondra_engine_ports::suite_runs::{Ran, RunRequest, SuiteRuns};
use alondra_foundation::clock;
use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

fn located(problem: &Problem) -> String {
    match problem.line {
        0 => format!("{}: {}", problem.path, problem.message),
        line => format!("{}:{line}: {}", problem.path, problem.message),
    }
}

/// How much of what a failed command printed goes back to the node: its end.
const OUTPUT_TAIL_BYTES: usize = 6000;
const POLL: Duration = Duration::from_millis(25);
/// How long each minute of a suite's `timeout_minutes` lasts.
const SUITE_MINUTE: Duration = Duration::from_secs(60);

#[derive(Default)]
pub struct GitSuiteRuns;

impl SuiteRuns for GitSuiteRuns {
    fn run(&self, request: &RunRequest) -> Ran {
        match run(request, SUITE_MINUTE) {
            Ok(ran) => ran,
            Err(reason) => Ran::Unavailable(reason),
        }
    }
}

/// `minute` is how long each minute of a suite's `timeout_minutes` lasts.
fn run(request: &RunRequest, minute: Duration) -> Result<Ran, String> {
    let root = request.worktree.as_path();
    at_head(root, &request.head)?;
    let files = crate::spec_worktree::GitSpecWorktrees.commit(root, &request.head)?;
    match specs::mode(&*files) {
        Ok((SpecMode::Off, _)) => return Ok(Ran::NothingToRun),
        Ok(_) => {}
        Err(problem) => return Err(problem.located()),
    }
    let project = specs::engine::load(&*files).map_err(|problems| {
        problems.iter().take(10).map(|p| format!("{}:{}: {}", p.path, p.line, p.message)).collect::<Vec<_>>().join("; ")
    })?;
    let mut plan = vec![];
    for item in project.report(None).items.iter().filter(|item| item.kind == Kind::Suite && item.state != State::Valid) {
        let Some((component, suite)) = item.subject.split_once('/') else { continue };
        plan.extend(project.plan(component, Some(suite)).map_err(|problem| located(&problem))?);
    }
    if plan.is_empty() {
        return Ok(Ran::NothingToRun);
    }
    let mut suites = vec![];
    for command in shared(plan) {
        let first = format!("{}/{}", command.suites[0].0, command.suites[0].1);
        match execute(root, &command.arguments, minute * command.timeout_minutes) {
            Executed::Passed => suites.extend(command.suites.iter().map(|(component, suite)| format!("{component}/{suite}"))),
            Executed::Failed(output) => return Ok(Ran::Failed { suite: first, output }),
            Executed::TimedOut => return Ok(Ran::TimedOut { suite: first, minutes: command.timeout_minutes }),
            Executed::NotStartable(program) => return Ok(Ran::NotStartable { suite: first, program }),
        }
    }
    let mut entries = vec![];
    let mut passed = vec![];
    for subject in &suites {
        let Some((component, suite)) = subject.split_once('/') else { continue };
        entries.push(project.suite_passed(component, suite).map_err(|problem| located(&problem))?);
        let inputs = project.fingerprint(subject, Kind::Suite).ok_or_else(|| format!("the suite {subject} has no fingerprint at {}", request.head))?;
        passed.push(ValidationItem { subject: subject.clone(), kind: ValidationKind::Suite, inputs });
    }
    let new_head = commit_entries(root, &request.head, &entries)?;
    Ok(Ran::Built { new_head, suites: passed })
}

/// One command and the suites that share it, exactly.
struct Shared {
    arguments: Vec<String>,
    timeout_minutes: u32,
    suites: Vec<(String, String)>,
}

/// Runs whose arguments are exactly the same become one, with the longest time limit of them, in the
/// order of the first suite of each.
fn shared(runs: Vec<Run>) -> Vec<Shared> {
    let mut shared: Vec<Shared> = vec![];
    for run in runs {
        match shared.iter_mut().find(|candidate| candidate.arguments == run.arguments) {
            Some(found) => {
                found.timeout_minutes = found.timeout_minutes.max(run.timeout_minutes);
                found.suites.push((run.component, run.suite));
            }
            None => shared.push(Shared { arguments: run.arguments, timeout_minutes: run.timeout_minutes, suites: vec![(run.component, run.suite)] }),
        }
    }
    shared
}

enum Executed {
    Passed,
    Failed(String),
    TimedOut,
    NotStartable(String),
}

/// Runs one command without a shell from `root`, in a process group of its own that is stopped at
/// `limit`. What it printed is kept up to its end, as much as a node is told.
fn execute(root: &Path, arguments: &[String], limit: Duration) -> Executed {
    let Some((program, rest)) = arguments.split_first() else { return Executed::NotStartable(String::new()) };
    let mut command = Command::new(program);
    command.args(rest).current_dir(root).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let Ok(mut child) = command.spawn() else { return Executed::NotStartable(program.clone()) };
    let group = libc::pid_t::try_from(child.id()).unwrap_or(0);
    let printed = Arc::new(Mutex::new(Vec::<u8>::new()));
    let readers: Vec<_> = [child.stdout.take().map(|pipe| Box::new(pipe) as Box<dyn Read + Send>), child.stderr.take().map(|pipe| Box::new(pipe) as Box<dyn Read + Send>)]
        .into_iter().flatten().map(|pipe| keep_printed(pipe, printed.clone())).collect();
    let started = clock::instant();
    let executed = loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => break Executed::Passed,
            Ok(Some(_)) => break Executed::Failed(String::new()),
            Ok(None) if clock::since(started) < limit => clock::blocking_sleep(POLL),
            _ => {
                if group > 0 {
                    unsafe { libc::killpg(group, libc::SIGKILL) };
                }
                let _ = child.kill();
                let _ = child.wait();
                break Executed::TimedOut;
            }
        }
    };
    for reader in readers {
        let _ = reader.join();
    }
    match executed {
        Executed::Failed(_) => Executed::Failed(tail(&printed.lock().unwrap_or_else(std::sync::PoisonError::into_inner))),
        other => other,
    }
}

fn keep_printed(mut pipe: Box<dyn Read + Send>, printed: Arc<Mutex<Vec<u8>>>) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let mut buffer = [0; 8192];
        while let Ok(read) = pipe.read(&mut buffer) {
            if read == 0 {
                break;
            }
            let mut all = printed.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            all.extend_from_slice(&buffer[..read]);
            let excess = all.len().saturating_sub(OUTPUT_TAIL_BYTES * 4);
            all.drain(..excess);
        }
    })
}

/// The end of what a command printed, whole lines only.
fn tail(printed: &[u8]) -> String {
    let text = String::from_utf8_lossy(printed);
    let from = text.len().saturating_sub(OUTPUT_TAIL_BYTES);
    let start = text.char_indices().map(|(at, _)| at).find(|at| *at >= from).unwrap_or(text.len());
    let kept = &text[start..];
    match kept.split_once('\n') {
        Some((_, rest)) if start > 0 => rest.trim_end().to_owned(),
        _ => kept.trim_end().to_owned(),
    }
}

/// A commit on top of `head` that changes only the ledger `entries`, built with a private index.
fn commit_entries(root: &Path, head: &str, entries: &[specs::engine::Entry]) -> Result<String, String> {
    let index = line(&git(root, &["rev-parse", "--path-format=absolute", "--git-path", "alondra-suite-index"])?);
    let _ = std::fs::remove_file(&index);
    let built = build(root, &index, head, entries);
    let _ = std::fs::remove_file(&index);
    let _ = std::fs::remove_file(format!("{index}.entry"));
    built
}

fn build(root: &Path, index: &str, head: &str, entries: &[specs::engine::Entry]) -> Result<String, String> {
    let env = [("GIT_INDEX_FILE", index)];
    with_env(root, &["read-tree", head], &env)?;
    for entry in entries {
        let staged = format!("{index}.entry");
        std::fs::write(&staged, &entry.bytes).map_err(|error| format!("the ledger entry {} could not be written: {error}", entry.path))?;
        let object = line(&with_env(root, &["hash-object", "-w", "--no-filters", "--", &staged], &[])?);
        let info = format!("100644,{object},{}", entry.path);
        with_env(root, &["update-index", "--add", "--cacheinfo", &info], &env)?;
    }
    let tree = line(&with_env(root, &["write-tree"], &env)?);
    let message = match entries.len() {
        1 => "Record a suite in the specs ledger".to_owned(),
        count => format!("Record {count} suites in the specs ledger"),
    };
    Ok(line(&git(root, &["commit-tree", &tree, "-p", head, "-m", &message])?))
}

#[cfg(test)]
#[path = "suite_runs_tests.rs"]
mod suite_runs_tests;
