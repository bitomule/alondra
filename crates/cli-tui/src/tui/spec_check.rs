// implements: task-specs-screen
//! The check of the editor: Probata reads the whole project with the user's text laid over it, on a
//! thread of its own, so writing never waits for it.
use std::sync::Arc;

use alondra_spec_help::Checked as CheckedSpecs;

pub(super) struct CheckJob {
    pub open: u64,
    pub generation: u64,
    pub sources: Vec<(String, String)>,
}

pub(super) struct Checked {
    pub open: u64,
    pub generation: u64,
    pub specs: Arc<CheckedSpecs>,
}

impl CheckJob {
    pub(super) fn run(self) -> Checked {
        Checked { open: self.open, generation: self.generation, specs: Arc::new(CheckedSpecs::of(&self.sources)) }
    }
}

/// The thread that checks one job at a time and hands each result to `done`.
#[cfg(not(test))]
pub(super) fn worker(done: impl Fn(Checked) + Send + 'static) -> std::sync::mpsc::Sender<CheckJob> {
    let (jobs, queue) = std::sync::mpsc::channel::<CheckJob>();
    let _ = std::thread::Builder::new().name("alondra-spec-check".into()).spawn(move || {
        while let Ok(job) = queue.recv() {
            done(job.run());
        }
    });
    jobs
}
