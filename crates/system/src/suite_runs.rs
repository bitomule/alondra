// implements: merge-queue
//! Runs, in a task's worktree, the tests of a Probata project that the ledger lacks at a commit,
//! with the Probata library as `alondra spec run` does. Probata records each result in
//! `refs/probata/ledger` and shares it with the remote: no file of the worktree changes, no branch
//! moves. Each runner is stopped at the time limit `specs/probata.toml` gives it.
use crate::probata_reading::{at_commit, settings};
use crate::spec_worktree::Commit;
use alondra_engine_ports::suite_runs::{FailedTest, Ran, RunRequest, SuiteRuns, Unmet};
use probata::api::Validation;
use probata::{ledger, Source};
use std::path::Path;

pub struct ProbataRuns;

impl SuiteRuns for ProbataRuns {
    fn run(&self, request: &RunRequest) -> Ran {
        run(&request.worktree, &request.head).unwrap_or_else(Ran::Unavailable)
    }

    fn share(&self, request: &RunRequest) -> Ran {
        let root = request.worktree.as_path();
        ledger::store::close(root);
        let shared = ledger::store::open(root).and_then(|store| store.finish());
        ledger::store::close(root);
        match shared {
            Ok(notes) => Ran::Shared((!notes.is_empty()).then(|| notes.join("; "))),
            Err(why) => Ran::Shared(Some(why)),
        }
    }
}

fn run(root: &Path, head: &str) -> Result<Ran, String> {
    at_commit(root, head).map_err(|unread| unread.to_string())?;
    let settings = settings(&Commit::of(root, head)?)?;
    let workspace = probata::read(&Source::Folder, &[root.join(&settings.specs.dir)], root)?;
    if let Some(error) = workspace.errors().next() {
        return Err(format!("the specs cannot be read: {}", error.message));
    }
    ledger::store::close(root);
    let verified = workspace.validate(root, Validation::Run { all: false, component: None, report: None });
    ledger::store::close(root);
    let failed = verified?.runs.into_iter().filter(|run| !run.passed).map(|run| failed_test(&run.file, run.detail));
    Ok(Ran::Tested(failed.collect()))
}

/// Probata says why in text alone, and writes a check as `component/rule[method]`, which Alondra
/// names with a space before the method. The repository's Bazel runner stops its tests at their limit
/// itself, and its line comes after the exit status Probata puts before it.
fn failed_test(check: &str, detail: String) -> FailedTest {
    let why = if detail.starts_with("no answer within") || detail.contains("): the tests ran more than ") {
        Unmet::TimedOut
    } else if names_a_check(check) || names_a_test(check) {
        Unmet::Failed
    } else {
        Unmet::NotRun
    };
    FailedTest { check: check.replacen('[', " [", 1), why, detail }
}

/// Whether `named` is a test no rule cites, which the complete run names by its Bazel label.
fn names_a_test(named: &str) -> bool {
    named.starts_with("//") || named.starts_with('@')
}

/// Whether `named` is a check, `component/rule[method]`, and not the task of a runner that ended without
/// a result, `method/task`: a runner may name its task after the check it is for.
fn names_a_check(named: &str) -> bool {
    let method = named.strip_suffix(']').and_then(|named| named.rsplit_once('['));
    method.is_some_and(|(subject, method)| subject.split('/').next() != Some(method))
}

#[cfg(test)]
#[path = "suite_runs_tests.rs"]
mod suite_runs_tests;
