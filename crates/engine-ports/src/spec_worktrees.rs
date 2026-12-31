// implements: task-close
//! What Alondra reads and writes of the spec files in a task's worktrees. The rules about them are
//! the domain's (`alondra_domain_model::specs`); this port only hands it the files.
use crate::probata_reading::{ProbataChanges, ProbataMapAsk, ProbataMapRead, ProbataProblem, ProbataReading, ProbataUnread};
use alondra_domain_model::specs::{Files, SpecFiles};
use alondra_domain_model::{DomainState, TaskId};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// A worktree's files as the spec engine reads them.
pub type SpecSource = Box<dyn Files + Send + Sync>;

/// A judgment the user gave on a card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PersonJudgment {
    /// `<component>/<rule> [<method>]`.
    pub subject: String,
    /// The fingerprint of what the card showed.
    pub inputs: String,
    pub met: bool,
    pub reasoning: String,
}

/// The files a write puts in a worktree, by path: their bytes, or `None` to remove them.
pub type FileBytes = BTreeMap<String, Option<Vec<u8>>>;

/// The folder the task's commits are read from: the worktree Alondra made for it, else the
/// repository recorded where a worktree of it was stored, else the one above where they were.
pub fn repository(ports: &crate::Registry, state: &DomainState, task: &TaskId) -> Option<PathBuf> {
    let port = ports.spec_worktrees()?;
    port.own(state, task)
        .or_else(|| {
            let stored = ports.port::<dyn crate::worktrees::Worktrees>()?;
            state.tasks.get(task)?.worktrees.keys().find_map(|path| stored.stored(Path::new(path))?.repository.canonicalize().ok())
        })
        .or_else(|| port.repository(state, task))
}

pub trait SpecWorktrees: Send + Sync {
    /// The worktree Alondra made for the task, where its specs are proposed and written.
    fn own(&self, state: &DomainState, task: &TaskId) -> Option<PathBuf>;
    /// A folder of the repository the task worked in, which outlives its worktrees.
    fn repository(&self, state: &DomainState, task: &TaskId) -> Option<PathBuf>;
    /// Every worktree the task still holds: its own and those of the subagents it launched.
    fn all(&self, state: &DomainState, task: &TaskId) -> Vec<PathBuf>;
    /// The GitHub repository (`owner/repo`) the worktree at `root` pushes to through its `origin`
    /// remote, when it has one Alondra can read.
    fn origin(&self, _root: &Path) -> Option<String> {
        None
    }
    /// The branch checked out at `root`, `None` when HEAD is detached or git cannot say.
    fn checked_out_branch(&self, _root: &Path) -> Option<String> {
        None
    }
    /// The folder at `path` as the disk names it, links and `.` resolved.
    fn top_of(&self, path: &Path) -> Result<PathBuf, String> {
        path.canonicalize().map_err(|error| error.to_string())
    }
    /// Whether `root` is the main checkout of its repository rather than one of its linked worktrees.
    fn is_main_checkout(&self, _root: &Path) -> Result<bool, String> {
        Ok(false)
    }
    /// The files of the commit checked out at `root`, read from git's objects, never from the disk.
    fn head(&self, root: &Path) -> Result<SpecSource, String>;
    /// The files of the commit where the branch at `root` leaves its base branch.
    fn base(&self, root: &Path) -> Result<SpecSource, String>;
    /// The full sha of the commit checked out at `root`.
    fn head_commit(&self, root: &Path) -> Result<String, String>;
    /// The files of `commit`, a full sha, in the repository at `root`, read from git's objects;
    /// fetched from `origin` first when the repository does not have it.
    fn commit(&self, root: &Path, commit: &str) -> Result<SpecSource, String>;
    /// The full sha of the commit where `commit` leaves the base branch of the repository at `root`,
    /// as the repository's own references say: only for what nothing is delivered from.
    fn base_commit(&self, root: &Path, commit: &str) -> Result<String, String>;
    /// The full sha of the best common ancestor of the commits `a` and `b`, read from git's objects
    /// alone: no reference and no replacement object of the repository changes it.
    fn merge_base(&self, root: &Path, a: &str, b: &str) -> Result<String, String>;
    /// The paths that differ between the commits `from` and `to`, in path order.
    fn changed(&self, root: &Path, from: &str, to: &str) -> Result<Vec<String>, String>;
    /// The paths of the worktree at `root` a commit of the whole tree would change: modified,
    /// added, removed, and new files git does not ignore.
    fn uncommitted(&self, root: &Path) -> Result<Vec<String>, String>;
    /// What the Probata library reads of `commit` in the worktree at `root`, which has to be at it
    /// with nothing left to commit, compared with the commit `base`.
    fn probata(&self, _root: &Path, _commit: &str, _base: Option<&str>) -> Result<std::sync::Arc<ProbataReading>, ProbataUnread> {
        Err(ProbataUnread::Failed("nothing here reads Probata specs".into()))
    }
    /// Runs `first` and `second` once each, neither waiting for the other where it can: two readings
    /// that do not depend on each other.
    fn side_by_side(&self, first: &mut (dyn FnMut() + Send), second: &mut dyn FnMut()) {
        first();
        second();
    }
    /// The commit `branch` is at on the remote of the repository at `root`, brought to the clone.
    fn fetched_tip(&self, _root: &Path, _branch: &str) -> Result<String, String> {
        Err("nothing here reads a remote".into())
    }
    /// The components of the files `commit` changed since it left `base`, read from git in the
    /// repository at `root`, where nothing is checked out or written.
    fn probata_changes(&self, _root: &Path, _commit: &str, _base: &str) -> Result<ProbataChanges, ProbataUnread> {
        Err(ProbataUnread::Failed("nothing here reads Probata specs".into()))
    }
    /// The checks that would hold no valid result once the commits `ours` and `theirs` of the
    /// repository at `root` are merged. No test runs, and nothing is checked out or written there.
    fn probata_merge(&self, _root: &Path, _ours: &str, _theirs: &str) -> Result<Vec<String>, ProbataUnread> {
        Err(ProbataUnread::Failed("nothing here reads Probata specs".into()))
    }
    /// Every error Probata finds in the specs of the commit checked out at `root` with `changes`
    /// over them. Nothing is written.
    fn probata_proposal(&self, _root: &Path, _changes: &SpecFiles) -> Result<Vec<ProbataProblem>, String> {
        Err("nothing here reads Probata specs".into())
    }
    /// What Probata's views say of the specs of `rev`, checked out at `root`, with `draft` over
    /// them, or the errors that keep Probata from reading them. Nothing is written.
    fn probata_views(&self, _root: &Path, _rev: &str, _draft: &[(String, Option<String>)], _only: Option<&str>) -> Result<serde_json::Value, String> {
        Err("nothing here reads Probata specs".into())
    }
    /// What Probata reads of the components a change of `root` touches, to keep with its task.
    fn probata_map(&self, _root: &Path, _ask: &ProbataMapAsk) -> Result<ProbataMapRead, String> {
        Err("nothing here reads Probata specs".into())
    }
    /// Writes a person's judgment to Probata's ledger in the repository at `root` and shares it
    /// with `origin`, only when the files the judgment reads are those it was given of. `Err` says
    /// why it is not there for everyone.
    fn probata_judge_person(&self, _root: &Path, _judgment: &PersonJudgment) -> Result<(), String> {
        Err("nothing here reads Probata specs".into())
    }
    /// The bytes of the settings file at `root`, `None` when it has none.
    fn settings(&self, root: &Path) -> Result<Option<Vec<u8>>, String>;
    /// The bytes of the file at `path` of the worktree at `root` as it is on disk, at most `limit`
    /// of them, never outside it nor through a link.
    fn file(&self, root: &Path, path: &str, limit: usize) -> Result<Vec<u8>, String>;
    /// Writes `files` into the worktree at `root`, `None` removing one, never outside it nor
    /// through a link: the path and fingerprint of each file it wrote.
    fn write(&self, root: &Path, files: &FileBytes) -> Result<BTreeMap<String, String>, String>;
}
