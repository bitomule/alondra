// implements: merge-queue
//! The order in which the pull requests the user accepted enter the default branch, and the suites
//! that bringing one of them up to date expired.
//!
//! Two pull requests overlap when a component one of them changes is the same as, or depends on, a
//! component the other changes. Pull requests that do not overlap are merged without waiting for each
//! other; those that overlap enter one after the other in the order the user accepted them, which the
//! revision of each merge authorization holds, so a restart of the daemon keeps it. A suite that
//! expired runs in the background, one command at a time on the whole machine, and its result is
//! looked at on a later round.
use alondra_core::clock;
use alondra_domain_model::specs::engine::{Component, Coverage, Project};
use alondra_domain_model::PrId;
use alondra_engine_ports::suite_runs::{Ran, RunRequest, SuiteRuns};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

/// The components a pull request changes, and every component those depend on.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Touched {
    pub changed: BTreeSet<String>,
    /// The changed components and, transitively, what they depend on.
    pub reach: BTreeSet<String>,
    /// What the pull request changes could not be told, so it overlaps every other one.
    pub unknown: bool,
}

impl Touched {
    pub fn unknown() -> Self {
        Self { unknown: true, ..Self::default() }
    }

    pub fn overlaps(&self, other: &Touched) -> bool {
        self.unknown || other.unknown || !self.reach.is_disjoint(&other.changed) || !other.reach.is_disjoint(&self.changed)
    }
}

/// The components the files a pull request changed belong to, as the project's boundaries say. A
/// file that no boundary covers and no ignore pattern matches leaves the pull request unknown.
pub fn touched(project: &Project, files: &[String]) -> Touched {
    let mut touched = Touched::default();
    for file in files {
        match project.classify(file) {
            Coverage::Covered { component: Some(component) } => {
                touched.changed.insert(component);
            }
            Coverage::Covered { component: None } | Coverage::Ignored => {}
            Coverage::Uncovered => touched.unknown = true,
        }
    }
    let components = project.components();
    let mut pending: Vec<String> = touched.changed.iter().cloned().collect();
    while let Some(id) = pending.pop() {
        if !touched.reach.insert(id.clone()) {
            continue;
        }
        pending.extend(depends_on(components, &id));
    }
    touched
}

fn depends_on(components: &[Component], id: &str) -> Vec<String> {
    components.iter().find(|component| component.id == id).map(|component| component.depends_on.clone()).unwrap_or_default()
}

/// What the machine runs for the queue: one suite command at a time, whichever pull request it is for.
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
    /// Starts running what expired at `request.head`; the command starts when no other one runs.
    pub fn start(&mut self, pr: &PrId, runner: Arc<dyn SuiteRuns>, request: RunRequest) {
        let gate = self.gate.clone();
        let head = request.head.clone();
        let abandoned = Arc::new(AtomicBool::new(false));
        let wanted = abandoned.clone();
        let job = clock::spawn_blocking(move || {
            let _one_at_a_time = gate.lock().unwrap_or_else(PoisonError::into_inner);
            if wanted.load(Ordering::SeqCst) {
                return Ran::NothingToRun;
            }
            runner.run(&request)
        });
        let handle = tokio::spawn(async move { job.await.unwrap_or_else(|error| Ran::Unavailable(format!("the run did not finish: {error}"))) });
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
