// implements: spec-reading
// implements: merge-queue/queue
//! What merging two commits of a Probata project would leave to validate, before anyone merges: the
//! queue asks it of a pull request it is about to merge without bringing it up to date.
//!
//! Probata merges into what a folder has checked out, and the worktree of the task is often released
//! by then. An empty folder of its own, registered as a worktree with nothing checked out, says it is
//! at the commit instead, and is gone when the answer is known.
use crate::git_run::{failure, run_git};
use crate::probata_reading::{bring_ledger, settings, OpenLedger};
use crate::spec_worktree::Commit;
use alondra_engine_ports::probata_reading::ProbataUnread;
use probata::merge::Merge;
use probata::verify::Item;
use std::path::{Path, PathBuf};
use std::time::Duration;

const GIT_LIMIT: Duration = Duration::from_secs(60);
/// A reminder for a person, which nothing waits for.
const REMINDER: &str = "manual";

/// The checks that hold no valid result in the merge of `ours` and `theirs`, each once, by name.
pub(crate) fn left_by_merging(root: &Path, ours: &str, theirs: &str) -> Result<Vec<String>, ProbataUnread> {
    left(root, ours, theirs).map_err(ProbataUnread::Failed)
}

fn left(root: &Path, ours: &str, theirs: &str) -> Result<Vec<String>, String> {
    let settings = settings(&Commit::of(root, ours)?)?;
    // A result only `origin` holds would be missed, which brings the branch up to date for nothing.
    if let Err(unread) = bring_ledger(root) {
        log!("what a merge leaves to validate is read with the results of this clone alone: {unread}");
    }
    let place = Place::at(root, ours)?;
    let _ledger = OpenLedger::of(&place.top);
    let items = Merge::of(&place.top, theirs)?.pending(&[place.top.join(&settings.specs.dir)])?;
    let mut left: Vec<String> = items.iter().filter(|item| item.kind != REMINDER).map(named).collect();
    left.sort();
    left.dedup();
    Ok(left)
}

fn named(item: &Item) -> String {
    match &item.method {
        Some(method) => format!("{} [{method}]", item.subject),
        None => item.subject.clone(),
    }
}

/// An empty folder git takes for a worktree at a commit, for as long as this lives.
struct Place<'a> {
    repository: &'a Path,
    top: PathBuf,
    _folder: tempfile::TempDir,
}

impl<'a> Place<'a> {
    fn at(repository: &'a Path, commit: &str) -> Result<Self, String> {
        let unmade = |error: std::io::Error| format!("no folder could be made to read the merge in: {error}");
        let folder = tempfile::Builder::new().prefix("alondra-merge-").tempdir().map_err(unmade)?;
        let place = Self { repository, top: folder.path().canonicalize().map_err(unmade)?.join("tree"), _folder: folder };
        place.worktree(&["add", "--quiet", "--no-checkout", "--detach"], &[commit])?;
        Ok(place)
    }

    fn worktree(&self, verb: &[&str], rest: &[&str]) -> Result<(), String> {
        let top = self.top.to_str().ok_or("the temporary folder is not valid UTF-8")?;
        let args = [&["-c", "core.hooksPath=/dev/null", "worktree"], verb, &[top], rest].concat();
        let ran = run_git(self.repository, &args, &[], GIT_LIMIT)?;
        if ran.success { Ok(()) } else { Err(failure("worktree", &ran)) }
    }
}

impl Drop for Place<'_> {
    fn drop(&mut self) {
        if self.top.exists() && let Err(why) = self.worktree(&["remove", "--force"], &[]) {
            log!("the folder a merge was read in is still registered in {}: {why}", self.repository.display());
        }
    }
}

#[cfg(test)]
#[path = "probata_merge_tests.rs"]
mod tests;
