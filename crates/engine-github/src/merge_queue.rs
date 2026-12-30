// implements: merge-queue
//! The order in which the pull requests the user accepted enter the default branch, and the tests
//! that bringing one of them up to date left to run.
//!
//! Two changes clash when both change files of one component, or one changes a component with a
//! judgment that rests on a component the other changes. Pull requests that do not clash are merged
//! without waiting for each other; those that clash enter one after the other in the order the user
//! accepted them, which the
//! revision of each merge authorization holds, so a restart of the daemon keeps it. Tests run in the
//! background, those of one pull request at a time on the whole machine, and their result is looked
//! at on a later round.
use alondra_core::clock;
use alondra_domain_model::PrId;
use alondra_engine_ports::branch_refresh::Job;
use alondra_engine_ports::probata_reading::ProbataChanges;
use alondra_engine_ports::suite_runs::{Ran, RunRequest, SuiteRuns};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

/// The components a change touches.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Touched {
    /// Its project is one the queue brings up to date: Probata reads its specs.
    pub queued: bool,
    pub changed: BTreeSet<String>,
    /// The components the judgments of the changed ones rest on.
    pub rests: BTreeSet<String>,
    /// A file it changes says how every check runs, so it clashes with every change.
    pub everything: Option<String>,
    /// What it changes could not be told, so it clashes with every change.
    pub unknown: bool,
}

impl Touched {
    pub fn unknown(queued: bool) -> Self {
        Self { queued, unknown: true, ..Self::default() }
    }

    /// Why this change of a pull request and `other`, what the default branch `main` gained or what
    /// another pull request changes, cannot be merged without one holding the other.
    pub fn clash(&self, other: &Touched, main: &str) -> Option<String> {
        if self.unknown {
            return Some("what it changes could not be read".into());
        }
        if other.unknown {
            return Some(format!("what {main} gained could not be read"));
        }
        if let Some(path) = self.everything.as_ref().or(other.everything.as_ref()) {
            return Some(format!("{path} says how every check runs"));
        }
        let both: Vec<&str> = self.changed.intersection(&other.changed).map(String::as_str).collect();
        if !both.is_empty() {
            return Some(format!("it and {main} both change {}", both.join(", ")));
        }
        let rested: Vec<&str> = self.rests.intersection(&other.changed).chain(other.rests.intersection(&self.changed)).map(String::as_str).collect();
        (!rested.is_empty()).then(|| format!("a judgment rests on {}, which the other changes", rested.join(", ")))
    }
}

/// What a change of a Probata project touches, from the components of its changed files.
pub fn touched(found: ProbataChanges) -> Touched {
    let ProbataChanges { changed, rests, everything } = found;
    let rests = changed.iter().filter_map(|component| rests.get(component)).flatten().cloned().collect();
    Touched { queued: true, changed, rests, everything, unknown: false }
}

/// What the machine runs for the queue: one job at a time, whichever pull request it is for.
#[derive(Default)]
pub struct Runs {
    gate: Arc<Mutex<()>>,
    running: BTreeMap<PrId, Running>,
}

struct Running {
    head: String,
    handle: tokio::task::JoinHandle<Ran>,
    /// Set when nobody wants the result any more: a run that has not started its command then never does.
    abandoned: Arc<AtomicBool>,
}

impl Running {
    fn abandon(&self) {
        self.abandoned.store(true, Ordering::SeqCst);
    }
}

impl Runs {
    /// Starts `job` for the head of `request`; it begins when no other one runs. `in_worktree` keeps
    /// the worktree of `request` until it ended.
    pub fn start(&mut self, pr: &PrId, runner: Arc<dyn SuiteRuns>, request: RunRequest, in_worktree: Job, job: fn(&dyn SuiteRuns, &RunRequest) -> Ran) {
        let gate = self.gate.clone();
        let head = request.head.clone();
        let abandoned = Arc::new(AtomicBool::new(false));
        let wanted = abandoned.clone();
        let running = clock::spawn_blocking(move || {
            let _in_worktree = in_worktree;
            let _one_at_a_time = gate.lock().unwrap_or_else(PoisonError::into_inner);
            if wanted.load(Ordering::SeqCst) {
                return Ran::Tested(vec![]);
            }
            job(&*runner, &request)
        });
        let handle = tokio::spawn(async move { running.await.unwrap_or_else(|error| Ran::Unavailable(format!("the run did not finish: {error}"))) });
        if let Some(replaced) = self.running.insert(pr.clone(), Running { head, handle, abandoned }) {
            replaced.abandon();
        }
    }

    /// The head the run of `pr` started at, while it has not ended.
    pub fn running_at(&self, pr: &PrId) -> Option<&str> {
        self.running.get(pr).filter(|running| !running.handle.is_finished()).map(|running| running.head.as_str())
    }

    /// How the run of `pr` ended and the head it started at, once it has.
    pub async fn ended(&mut self, pr: &PrId) -> Option<(String, Ran)> {
        if !self.running.get(pr)?.handle.is_finished() {
            return None;
        }
        let Running { head, handle, .. } = self.running.remove(pr)?;
        let ran = handle.await.unwrap_or_else(|error| Ran::Unavailable(format!("the run did not finish: {error}")));
        Some((head, ran))
    }

    /// The result of the run of `pr` is not wanted: a command that already started runs to its end, as
    /// its program cannot be called back, but one still waiting for the machine never starts.
    pub fn forget(&mut self, pr: &PrId) {
        if let Some(running) = self.running.remove(pr) {
            running.abandon();
        }
    }

    pub fn pr_ids(&self) -> impl Iterator<Item = &PrId> {
        self.running.keys()
    }

    pub fn len(&self) -> usize {
        self.running.len()
    }

    pub fn is_empty(&self) -> bool {
        self.running.is_empty()
    }
}
