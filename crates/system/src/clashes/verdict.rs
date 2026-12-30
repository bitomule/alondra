// implements: clash-notice
//! Git's three-way join of each file two trees changed. A file is compared again only when one of
//! the contents it was compared with changes.
use super::locked;
use super::peers::Tree;
use super::snapshot::{Side, Snapshot};
use crate::edit_notices::changes::{committed, contents};
use crate::git_run::run_git;
use crate::spec_worktree::git;
use alondra_engine_ports::worktrees::CHECK_LIMIT;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

/// A content and where its bytes are read: the object git has, or the file of a worktree.
struct Content<'a> {
    id: &'a str,
    repository: &'a Path,
    file: Option<PathBuf>,
}

impl Content<'_> {
    fn bytes(&self) -> Result<Vec<u8>, String> {
        match &self.file {
            Some(path) => std::fs::read(path).map_err(|error| format!("{} cannot be read: {error}", path.display())),
            None => git(self.repository, &["cat-file", "blob", self.id]),
        }
    }
}

/// The contents of one comparison, by id: ours, the ancestor, theirs, and what each started from.
type Compared = [String; 5];

#[derive(Default)]
pub(super) struct Verdicts {
    known: Mutex<HashMap<Compared, bool>>,
    ancestors: Mutex<HashMap<(String, String), String>>,
    ancestor_files: Mutex<HashMap<(String, String), String>>,
    compared: AtomicUsize,
}

/// Whether git cannot join `ours` and `theirs`, which both come from `ancestor`.
fn conflicts(ours: &Content<'_>, ancestor: &Content<'_>, theirs: &Content<'_>) -> Result<bool, String> {
    if ours.id == theirs.id || ours.id == ancestor.id || theirs.id == ancestor.id {
        return Ok(false);
    }
    if ours.id.is_empty() || theirs.id.is_empty() || ancestor.id.is_empty() {
        return Ok(true);
    }
    let scratch = tempfile::tempdir().map_err(|error| format!("a folder to compare in cannot be made: {error}"))?;
    let folder = scratch.path();
    let merged = || -> Result<bool, String> {
        for (name, content) in [("ours", ours), ("ancestor", ancestor), ("theirs", theirs)] {
            std::fs::write(folder.join(name), content.bytes()?).map_err(|error| format!("{name} cannot be written: {error}"))?;
        }
        let run = run_git(folder, &["merge-file", "-p", "-q", "ours", "ancestor", "theirs"], &[], CHECK_LIMIT)?;
        // Git also fails on a binary file, which it cannot join whole.
        Ok(!run.success)
    };
    merged()
}

impl Verdicts {
    #[cfg(test)]
    pub(super) fn compared(&self) -> usize {
        self.compared.load(Ordering::SeqCst)
    }

    fn ancestor(&self, root: &Path, ours: &str, theirs: &str) -> Result<String, String> {
        let key = (ours.to_owned(), theirs.to_owned());
        if let Some(known) = locked(&self.ancestors).get(&key) {
            return Ok(known.clone());
        }
        let found = String::from_utf8_lossy(&git(root, &["merge-base", ours, theirs])?).trim().to_owned();
        locked(&self.ancestors).insert(key, found.clone());
        Ok(found)
    }

    fn at(&self, root: &Path, commit: &str, file: &str) -> Result<String, String> {
        let key = (commit.to_owned(), file.to_owned());
        if let Some(known) = locked(&self.ancestor_files).get(&key) {
            return Ok(known.clone());
        }
        let found = committed(root, commit, &[file.to_owned()])?.remove(file).unwrap_or_default();
        locked(&self.ancestor_files).insert(key, found.clone());
        Ok(found)
    }

    /// The files in which `mine`, in the worktree at `root`, clashes with `theirs`. A conflict that
    /// the commit one side started from gives by itself came from the base, not from its task.
    pub(super) fn clashing(&self, root: &Path, mine: &Snapshot, tree: &Tree, theirs: &Snapshot, before: Option<&(dyn Fn() + Send + Sync)>) -> Result<Vec<String>, String> {
        let mut found = Vec::new();
        for (file, ours) in &mine.files {
            let Some(other) = theirs.files.get(file) else { continue };
            let ancestor = if mine.fork == theirs.fork {
                ours.was.clone()
            } else {
                self.at(root, &self.ancestor(root, &mine.fork, &theirs.fork)?, file)?
            };
            let key: Compared = [ours.now.clone(), ancestor.clone(), other.now.clone(), ours.was.clone(), other.was.clone()];
            let known = locked(&self.known).get(&key).copied();
            let clashes = match known {
                Some(known) => known,
                None => {
                    if let Some(before) = before {
                        before();
                    }
                    self.compared.fetch_add(1, Ordering::SeqCst);
                    let content = |id, file_of: Option<PathBuf>| Content { id, repository: root, file: file_of };
                    let on_disk = |side: &Side, folder: &Path| (side.uncommitted && !side.now.is_empty()).then(|| folder.join(file));
                    let ours_now = content(&ours.now, on_disk(ours, root));
                    let theirs_now = content(&other.now, on_disk(other, tree.folder()));
                    let shared = content(&ancestor, None);
                    let clashes = conflicts(&ours_now, &shared, &theirs_now)?
                        && !conflicts(&ours_now, &shared, &content(&other.was, None))?
                        && !conflicts(&content(&ours.was, None), &shared, &theirs_now)?;
                    // A file written while it was compared is compared again at its own event.
                    let unchanged = |side: &Side, folder: &Path| -> Result<bool, String> {
                        Ok(on_disk(side, folder).is_none() || contents(folder, std::slice::from_ref(file))?.get(file) == Some(&side.now))
                    };
                    if unchanged(ours, root)? && unchanged(other, tree.folder())? {
                        locked(&self.known).insert(key, clashes);
                    }
                    clashes
                }
            };
            if clashes {
                found.push(file.clone());
            }
        }
        Ok(found)
    }
}
