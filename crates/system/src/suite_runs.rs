// implements: merge-queue
//! Runs, in a task's worktree, the tests of a Probata project that the ledger lacks at a commit,
//! with the Probata library as `alondra spec run` does. Probata records each result in
//! `refs/probata/ledger` and shares it with the remote: no file of the worktree changes, no branch
//! moves. Each runner is stopped at the time limit `specs/probata.toml` gives it.
use crate::probata_reading::{at_commit, settings};
use crate::spec_worktree::Commit;
use alondra_engine_ports::suite_runs::{FailedTest, Ran, RunRequest, SuiteRuns};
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
    // Probata writes the check `component/rule[method]`; Alondra names it with a space before the method.
    let failed = verified?.runs.into_iter().filter(|run| !run.passed).map(|run| FailedTest { check: run.file.replacen('[', " [", 1), detail: run.detail });
    Ok(Ran::Tested(failed.collect()))
}

#[cfg(test)]
#[path = "suite_runs_tests.rs"]
mod suite_runs_tests;
