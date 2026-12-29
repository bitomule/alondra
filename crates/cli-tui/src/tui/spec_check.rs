// implements: task-specs-screen
//! The check of the editor: Probata reads the whole project with the user's text laid over it, on a
//! thread of its own, so writing never waits for it.
use std::sync::Arc;

use alondra_view_model::probata_words;
use probata::diag::Severity;
use probata::model::Model;

/// A runner package that is not installed. The terminal reads no file of the project, so it cannot
/// tell; the preview, which does, says it.
const PACKAGE_NOT_INSTALLED: &str = "P119";

pub(super) struct CheckJob {
    pub open: u64,
    pub generation: u64,
    pub sources: Vec<(String, String)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Problem {
    pub path: String,
    pub line: u32,
    pub code: String,
    pub message: String,
}

impl Problem {
    pub(super) fn said(&self) -> String {
        probata_words::problem(&self.code, &self.message, crate::i18n::lang())
    }
}

pub(super) struct Checked {
    pub open: u64,
    pub generation: u64,
    pub model: Arc<Model>,
    pub problems: Vec<Problem>,
}

impl CheckJob {
    pub(super) fn run(self) -> Checked {
        let (model, diagnostics) = probata::analyze(&self.sources);
        let mut problems: Vec<Problem> = diagnostics.into_iter()
            .filter(|found| found.severity == Severity::Error && found.code != PACKAGE_NOT_INSTALLED)
            .map(|found| Problem { path: found.file, line: found.pos.line.max(1), code: found.code.to_owned(), message: found.message })
            .collect();
        problems.sort_by(|a, b| (&a.path, a.line).cmp(&(&b.path, b.line)));
        Checked { open: self.open, generation: self.generation, model: Arc::new(model), problems }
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
