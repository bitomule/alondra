// implements: daemon-memory
//! What reading the specs of a large project takes and keeps: the scenarios of
//! `specs/spec-reading` and `specs/edit-notice` about memory.
use crate::allocation::{allocated_by, kept_by, peak_of};
use crate::spec_project::{Project, git};
use alondra_engine_ports::edit_notices::{Asked, EditNotices, NoticeEvent, NoticeLog, Session};
use alondra_engine_ports::spec_worktrees::SpecWorktrees;
use alondra_system::edit_notices::Notices;
use alondra_system::spec_worktree::GitSpecWorktrees;
use std::path::Path;
use std::sync::{Arc, Mutex};

const MIB: i64 = 1024 * 1024;

fn read(project: &Project, worktree: &Path) {
    let found = GitSpecWorktrees.probata(worktree, &project.head(worktree), None).expect("the commit is read");
    assert_eq!(found.rules.len(), 3_000);
}

// spec: spec-reading/reading-memory/reading-a-commit-of-a-large-project-allocates-at-most-80-mb-at-once
#[test]
fn reading_a_commit_of_a_large_project_takes_little_memory() {
    let project = Project::new();
    let (_, peak) = peak_of(|| read(&project, &project.root));
    assert!(peak <= 80 * MIB, "the reading held {} MB at once", peak / MIB);
}

#[derive(Default)]
struct Log(Mutex<Vec<String>>);

impl NoticeLog for Log {
    fn known(&self, _: &str, _: &str) -> anyhow::Result<Vec<String>> {
        Ok(self.0.lock().unwrap().clone())
    }
    fn claim(&self, _: &Session, _: &str, components: &[String]) -> anyhow::Result<Vec<String>> {
        self.0.lock().unwrap().extend(components.iter().cloned());
        Ok(components.to_vec())
    }
    fn forget(&self, _: &str, _: &str) -> anyhow::Result<()> {
        Ok(())
    }
    fn clashes_known(&self, _: &str, _: &str) -> anyhow::Result<Vec<alondra_engine_ports::clashes::Clashed>> {
        Ok(vec![])
    }
    fn claim_clashes(&self, _: &Session, _: &str, _: &[alondra_engine_ports::clashes::Clashed]) -> anyhow::Result<Vec<alondra_engine_ports::clashes::Clashed>> {
        Ok(vec![])
    }
    fn checkout(&self, _: &str, _: &str) -> anyhow::Result<Option<String>> {
        Ok(None)
    }
    fn save_checkout(&self, _: &str, _: &str, _: &str) -> anyhow::Result<()> {
        Ok(())
    }
}

// spec: edit-notice/notice-memory/the-notice-of-a-file-of-a-large-project-allocates-at-most-80-mb-at-once
#[test]
fn the_notice_of_a_file_of_a_large_project_takes_little_memory() {
    let project = Project::new();
    git(&project.root, &["checkout", "-q", "-b", "work"]);
    let (notices, log, session) = (Notices::default(), Arc::new(Log::default()), Session { session: "session-1".into(), task: "t-1".into() });
    let ask = |event| notices.notice(&session, Asked { event, agent: None, cwd: project.root.clone(), later: false }, log.clone());
    ask(NoticeEvent::Started);
    let file = project.root.join("src/part_3.rs");
    let text = std::fs::read_to_string(&file).expect("the file is read");
    std::fs::write(&file, format!("{text}// changed\n")).expect("the file changes");
    let (answer, peak) = peak_of(|| ask(NoticeEvent::Edited { files: vec![file.clone()] }));
    assert_eq!(answer.problem, None);
    assert!(answer.notice.is_some(), "the file has rules to tell");
    assert!(peak <= 80 * MIB, "the notice held {} MB at once", peak / MIB);
}

// spec: spec-reading/kept-answers/what-is-kept-of-the-commits-read-fits-in-64-mb
#[test]
fn what_is_kept_of_the_commits_read_has_a_ceiling() {
    let project = Project::new();
    let worktrees: Vec<_> = (0..20).map(|n| project.worktree(n)).collect();
    let (_, kept) = kept_by(|| worktrees.iter().for_each(|worktree| read(&project, worktree)));
    assert!(kept <= 64 * MIB, "{} MB are kept of 20 commits", kept / MIB);
    for worktree in &worktrees[12..] {
        let ((), allocated) = allocated_by(|| read(&project, worktree));
        assert!(allocated < 4 * MIB as u64, "reading a kept commit allocated {} MB", allocated / MIB as u64);
    }
}

// spec: spec-reading/kept-answers/a-result-recorded-since-replaces-the-reading-that-was-kept
#[test]
fn a_result_recorded_since_replaces_the_reading_that_was_kept() {
    let project = Project::new();
    read(&project, &project.root);
    let (_, grown) = kept_by(|| {
        for _ in 0..10 {
            project.record();
            read(&project, &project.root);
        }
    });
    assert!(grown <= MIB, "ten results later {} KB more are kept", grown / 1024);
}
