// implements: task-close
//! The task worktrees Alondra makes, reopens and deletes with git, as the engine asks for them,
//! and the values that travel with them.
use alondra_core::options::WorktreesRoot;
use alondra_core::secret_destination::SecretDestination;
use alondra_domain_model::{ChecklistMark, DeliveryTarget, DomainError, DomainState, Interaction, TaskId};
use std::time::Duration;
use serde::{Deserialize, Serialize};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;

use crate::Registry;

/// How long git may take, in all, on each check a final delivery makes in its worktree.
pub const CHECK_LIMIT: Duration = Duration::from_secs(60);

pub type Git<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// How a session came to work in its worktree, which decides whether Alondra may delete it.
#[derive(Debug, PartialEq)]
pub enum WorktreeOrigin {
    /// Claude Code made it for the session.
    Made(PathBuf),
    /// The session was launched in it: the worktree of the node it replaced, or a folder the user
    /// gave, which can be a linked worktree too.
    LaunchedIn(PathBuf),
}

/// How the deleted work folder of a task was made again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Recreated {
    /// On the task's branch, local or the remote's copy of it.
    FromBranch,
    /// On a new branch from the remote's default branch, named here, because the branch was gone.
    FromBase(String),
    /// It was there and no longer a worktree, and git still had its record: it holds all it held.
    InPlace,
}

/// A worktree reported while git could not run, not yet the task's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unchecked {
    pub path: String,
    pub origin: alondra_domain_model::WorktreeOrigin,
    pub branch: Option<String>,
}

/// Why a folder was not taken as a task's worktree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unregistrable {
    /// It cannot be one.
    Refused(String),
    /// git could not run, so nothing is known of the folder: ask again.
    GitUnavailable(String),
}

impl std::fmt::Display for Unregistrable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self { Self::Refused(why) | Self::GitUnavailable(why) => f.write_str(why) }
    }
}

/// The folders a task's worktree can never be, whatever git says of them: the user's home and the
/// projects root, and every folder above them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Protected {
    pub home: PathBuf,
    pub projects_root: PathBuf,
}

impl Protected {
    pub fn covers(&self, path: &Path) -> bool {
        let forms = |path: &Path| [Some(path.to_path_buf()), path.canonicalize().ok()].into_iter().flatten().collect::<Vec<_>>();
        let kept: Vec<PathBuf> = forms(&self.home).into_iter().chain(forms(&self.projects_root)).collect();
        forms(path).iter().any(|path| path.parent().is_none() || kept.iter().any(|kept| kept.starts_with(path)))
    }
}

/// What became of the worktree Alondra made for a task once the task closed.
#[derive(Debug, PartialEq, Eq)]
pub enum TaskWorktree {
    /// It was deleted, or would be on a dry run, with the space its files took: none on a dry run
    /// or when a deletion cut halfway is finished.
    Removed { freed: u64 },
    /// It no longer exists.
    Absent,
    /// It is not `.claude/worktrees/<slug>` of a repository: the user's folder, never deleted.
    NotAlondras,
    /// It holds files not committed or commits no remote has.
    Unsaved(String),
    /// It is a link to a folder that cannot be reached now, as on a volume that is not mounted:
    /// left as it is, to be tried again.
    Unavailable(String),
}

#[derive(Debug)]
pub enum LaunchError {
    Workspace(String),
    Storage(String),
    /// The remote could not be asked whether it holds the task's branch.
    Remote(String),
}
impl std::fmt::Display for LaunchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self { Self::Workspace(why) | Self::Storage(why) | Self::Remote(why) => f.write_str(why) }
    }
}
impl LaunchError {
    /// Whether git failed for want of room on the disk, which it reports only in its message.
    pub fn ran_out_of_disk(&self) -> bool {
        matches!(self, Self::Workspace(why) if why.contains("No space left on device"))
    }
}
impl From<String> for LaunchError { fn from(why: String) -> Self { Self::Workspace(why) } }
impl std::error::Error for LaunchError {}

/// Where a launched node works.
#[derive(Debug, PartialEq, Eq)]
pub enum Workplace {
    /// The folder as given: not a git checkout, or a linked worktree already.
    Given(PathBuf),
    /// The task's worktree an earlier node left, with its work.
    Reused(PathBuf),
    /// A worktree Alondra made for the task from the default branch, or from the task's branch.
    Made(PathBuf),
}

impl Workplace {
    pub fn dir(&self) -> &Path {
        match self {
            Workplace::Given(dir) | Workplace::Reused(dir) | Workplace::Made(dir) => dir,
        }
    }

}

/// One move of a task's worktree, kept so that what names the old folder finds the new one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorktreeMove {
    pub path: String,
    pub moved_to: String,
}

fn rebased(dir: &str, from: &str, to: &str) -> Option<String> {
    let inside = Path::new(dir).strip_prefix(from).ok()?;
    Some(if inside.as_os_str().is_empty() { to.to_owned() } else { Path::new(to).join(inside).to_string_lossy().into_owned() })
}

/// Where the folder that was `dir` is now, after `moves`, oldest first.
pub fn moved(dir: &str, moves: &[WorktreeMove]) -> String {
    moves.iter().fold(dir.to_owned(), |dir, step| rebased(&dir, &step.path, &step.moved_to).unwrap_or(dir))
}

/// Where the folder that is `dir` now was before each of `moves`, the last one first.
pub fn earlier(dir: &str, moves: &[WorktreeMove]) -> Vec<PathBuf> {
    let mut at = dir.to_owned();
    moves.iter().rev().filter_map(|step| {
        at = rebased(&at, &step.moved_to, &step.path)?;
        Some(PathBuf::from(&at))
    }).collect()
}

/// The storage folder a worktree outside its repository was made in, recorded beside it.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Repository {
    pub repository: PathBuf,
    pub root: WorktreesRoot,
}

pub use alondra_provider_contract::{Conversations, SessionWorktree, SessionWorktrees, subagent_id};

/// The worktrees every wired provider noted, each asked in turn: the registry's `SessionWorktrees`,
/// to which each provider's `wire` adds its own.
#[derive(Default)]
pub struct EveryProvider(std::sync::RwLock<std::collections::BTreeMap<alondra_core::accounts::Provider, Arc<dyn SessionWorktrees>>>);

impl EveryProvider {
    /// Adds what `provider` notes to the registry's, in place of any earlier of the same provider.
    pub fn add(registry: &Registry, provider: alondra_core::accounts::Provider, worktrees: Arc<dyn SessionWorktrees>) {
        let every = registry.port::<EveryProvider>().unwrap_or_else(|| {
            let every = Arc::new(EveryProvider::default());
            registry.provide::<EveryProvider>(every.clone());
            registry.provide::<dyn SessionWorktrees>(every.clone());
            every
        });
        every.0.write().unwrap_or_else(std::sync::PoisonError::into_inner).insert(provider, worktrees);
    }
}

impl SessionWorktrees for EveryProvider {
    fn made_by(&self, conversations: &Conversations<'_>) -> Vec<SessionWorktree> {
        let providers = self.0.read().unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut made: Vec<_> = providers.values().flat_map(|provider| provider.made_by(conversations)).collect();
        made.sort();
        made.dedup();
        made
    }

    fn follow(&self, conversations: &Conversations<'_>, from: &Path, to: &Path) -> Result<(), String> {
        let providers: Vec<_> = self.0.read().unwrap_or_else(std::sync::PoisonError::into_inner).values().cloned().collect();
        providers.iter().try_for_each(|provider| provider.follow(conversations, from, to))
    }
}

/// The worktrees `task` alone has, or gets back, where Alondra keeps worktrees and not in the folder
/// `root`: those that have to move there.
pub fn to_move<'a>(state: &'a DomainState, task: &'a alondra_domain_model::Task, root: &'a WorktreesRoot, worktrees: &'a dyn Worktrees) -> impl Iterator<Item = (&'a String, &'a alondra_domain_model::TaskWorktree)> {
    task.worktrees.iter().filter(move |(path, worktree)| {
        let dir = Path::new(path.as_str());
        matches!(worktree.end, None | Some(alondra_domain_model::WorktreeEnd::ReleasedWhileIdle)) && !dir.starts_with(&root.path)
            && (dir.parent().is_some_and(|parent| parent.ends_with(".claude/worktrees")) || worktrees.stored(dir).is_some())
            && state.worktree_held_by_other(path, &task.id).is_none()
    })
}

/// The folder name of a task's worktree, from its id or title.
pub fn slug(name: &str) -> String {
    let slug: String = name.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '-' }).collect();
    let slug = slug.trim_matches('-').chars().take(64).collect::<String>();
    if slug.is_empty() { "node".into() } else { slug }
}

/// The name of a worktree Claude Code asks for, as it names its folder and branch: the `/` of a
/// name in parts becomes `+`. `None` for a name that could leave the folder it goes in.
pub fn subagent_name(name: &str) -> Option<String> {
    let part = |part: &str| !part.is_empty() && part != "." && part != ".."
        && part.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'));
    (name.len() <= 100 && name.split('/').all(part)).then(|| name.replace('/', "+"))
}

/// One worktree git lists for a repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listed {
    pub path: PathBuf,
    pub branch: Option<String>,
    /// The repository's main checkout, which is never a task's.
    pub main: bool,
    /// Locked by anyone, Alondra included.
    pub locked: bool,
}

/// The work a worktree holds that is nowhere else.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Held {
    pub files: usize,
    pub commits: usize,
}

impl Held {
    pub fn nothing(&self) -> bool {
        *self == Self::default()
    }

    /// As the node is told of it.
    pub fn in_words(&self, top: &Path) -> String {
        let parts: Vec<String> = [(self.files, "uncommitted file(s)"), (self.commits, "commit(s) not pushed")]
            .into_iter().filter(|(count, _)| *count > 0).map(|(count, what)| format!("{count} {what}")).collect();
        format!("{} in {}", parts.join(" and "), top.display())
    }
}

/// Where a worktree moves, and what is asked before it is copied and once its copy is proven.
pub struct Relocation<'a> {
    pub root: &'a WorktreesRoot,
    /// The name of its folder there.
    pub name: &'a str,
    /// Why a copy of so many bytes cannot be made now, if it cannot.
    pub room: &'a (dyn Fn(u64) -> Result<(), String> + Send + Sync),
    /// Records the new path, with git already pointing at it. Refused, everything goes back.
    pub record: &'a (dyn Fn(&Path) -> Result<(), String> + Send + Sync),
}

/// A worktree that moved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Relocated {
    pub path: PathBuf,
    /// The space deleting its original gave back to the disk.
    pub freed: u64,
    /// Why its original could not be deleted, if it could not: `finish_relocation` tries again.
    pub left: Option<String>,
}

/// What the engine asks of git and the disk about task worktrees.
pub trait Worktrees: Send + Sync {
    /// The worktree a session works in.
    fn worktree_of(&self, session_id: &str) -> Option<PathBuf>;
    /// How a session came to work in its worktree.
    fn origin(&self, session_id: &str) -> Option<WorktreeOrigin>;
    /// Where Claude Code puts the worktree of subagent `agent` of the node working in `own`.
    fn subagent_worktree(&self, own: &Path, agent: &str) -> Option<PathBuf>;
    /// Why `path` cannot be a task's worktree, if it cannot.
    fn registrable(&self, path: &Path, protected: &Protected) -> Result<(), Unregistrable>;
    fn branch_in<'a>(&'a self, dir: &'a Path) -> Git<'a, Option<String>>;
    /// What the orchestrator reads of the worktree at `dir` with the case of a stopped node: its
    /// branch against its upstream, what is not committed and its last commits, or that it is no
    /// worktree git can read.
    fn summary(&self, dir: &Path) -> String;
    /// What a node would leave behind in its worktree.
    fn leftovers<'a>(&'a self, session_id: &'a str) -> Git<'a, Option<String>>;
    fn release_task_worktree<'a>(&'a self, dir: &'a Path, slug: &'a str, remove: bool) -> Git<'a, Result<TaskWorktree, String>>;
    /// A finished task's worktree deleted like `release_task_worktree` (only the one named `slug`) or,
    /// with no slug, like `release_recorded_worktree`; the branch `worktree-<name>` goes with it when
    /// it is in the default branch or, once its pull request merged (`pr_merged`), every commit of it is on its remote.
    fn release_finished_worktree<'a>(&'a self, dir: &'a Path, slug: Option<&'a str>, give_up: bool, pr_merged: bool) -> Git<'a, Result<TaskWorktree, String>>;
    fn release_recorded_worktree<'a>(&'a self, dir: &'a Path, give_up: bool) -> Git<'a, Result<TaskWorktree, String>>;
    fn discard_worktree<'a>(&'a self, dir: &'a Path, keep_branch: bool) -> Git<'a, Result<TaskWorktree, String>>;
    /// Why the link `dir` is cannot be followed now, if it cannot.
    /// Whether anything is at `dir` still: a worktree the user deleted is gone.
    fn exists(&self, dir: &Path) -> bool;
    /// Whether `dir`, or the folder the link `dir` is points to, is a folder with nothing in it: all
    /// that is left of a worktree git already removed. Nothing in it can be lost.
    fn is_empty_shell(&self, dir: &Path) -> bool {
        dir.is_dir() && std::fs::read_dir(dir).is_ok_and(|mut entries| entries.next().is_none())
    }
    fn unreachable_link(&self, dir: &Path) -> Option<String>;
    fn uncommitted_files_of_alondras_worktree<'a>(&'a self, dir: &'a Path) -> Git<'a, Result<Option<usize>, String>>;
    /// When git made the linked worktree at `dir`, as the disk keeps it. `None` for a main checkout, a
    /// link, a folder that is no worktree and a disk that does not keep it.
    fn made_at(&self, dir: &Path) -> Option<alondra_core::model::Millis>;
    /// What the worktree at `top` holds that no remote has.
    fn unsaved<'a>(&'a self, top: &'a Path) -> Git<'a, Result<Option<String>, String>>;
    /// The worktrees git lists for the repository whose checkout is `repository`.
    fn list<'a>(&'a self, repository: &'a Path) -> Git<'a, Result<Vec<Listed>, String>>;
    /// What the worktree at `top` holds that is nowhere else: its uncommitted files and the
    /// commits no remote has. A commit that is, or comes before, one of `saved` (the heads of
    /// merged pull requests) is saved.
    fn held<'a>(&'a self, top: &'a Path, saved: &'a [String]) -> Git<'a, Result<Held, String>>;
    /// The work of its own the worktree at `top` holds: files no commit has, and commits the default
    /// branch and every remote lack, its nested worktrees included; a detached HEAD counts as one.
    fn own_work<'a>(&'a self, top: &'a Path) -> Git<'a, Result<Held, String>>;
    /// Whether the task worktree `dir` is, or lies inside of, is there and is no longer a worktree,
    /// or was made again and still lacks files it held: `recreate` makes it whole. Always false for a
    /// folder that is not where Alondra keeps task worktrees.
    fn is_broken(&self, dir: &Path) -> bool;
    /// Makes the work folder the open task whose id is `slug` recorded, its own or inherited, deleted
    /// from `original` or broken there, again, on `branch` or else on the task's own. Every file a broken one holds is kept.
    fn recreate<'a>(&'a self, original: &'a Path, slug: &'a str, branch: Option<&'a str>) -> Git<'a, Result<Recreated, LaunchError>>;
    /// Makes a new work folder for the open task whose id is `slug` in place of `lost`, which cannot
    /// be made again where it was: under `root`, on `branch` or else on the one the lost folder had.
    fn replace<'a>(&'a self, lost: &'a Path, slug: &'a str, branch: Option<&'a str>, root: Option<&'a WorktreesRoot>) -> Git<'a, Result<(PathBuf, Recreated), LaunchError>>;
    /// Makes the dedicated worktree volume the place for new worktrees when it exists and the
    /// options in `home` name no folder, and gives that folder. None when there is no such volume.
    fn adopt_volume<'a>(&'a self, _home: &'a Path) -> Git<'a, Result<Option<WorktreesRoot>, String>> {
        Box::pin(async { Ok(None) })
    }
    /// Locks the worktree at `dir` for the open task `task`, so a cleanup tool cannot remove it
    /// from under the task.
    fn lock<'a>(&'a self, _dir: &'a Path, _task: &'a str) -> Git<'a, ()> {
        Box::pin(async {})
    }
    /// Unlocks the worktree at `dir` when Alondra locked it: the task ended and the worktree is
    /// removed, or left to the user.
    fn unlock<'a>(&'a self, _dir: &'a Path) -> Git<'a, ()> {
        Box::pin(async {})
    }
    /// Whether something other than Alondra locked the worktree at `dir`: it stays while it is.
    fn locked_by_another(&self, _dir: &Path) -> bool {
        false
    }
    /// Deletes the linked worktree at `top`, wherever it is and as it is: never a main checkout.
    fn remove_linked<'a>(&'a self, top: &'a Path) -> Git<'a, Result<TaskWorktree, String>>;
    /// Where a node launched in `cwd` works.
    fn isolate<'a>(&'a self, cwd: &'a Path, slug: &'a str, known: Option<&'a Path>, pr_head: Option<&'a str>, root: Option<&'a WorktreesRoot>) -> Git<'a, Result<Workplace, LaunchError>>;
    /// Makes, or finds again, the worktree a subagent or `EnterWorktree` of `task` asked for as
    /// `name` (a `subagent_name`) from `cwd`: `<root>/<repository>/<task>--<name>`, or without a
    /// worktrees folder where Claude Code puts its own, `.claude/worktrees/<name>`; on branch
    /// `worktree-<name>`, from the remote's default branch or, with `from_head`, from `cwd`'s commit.
    fn isolate_subagent<'a>(&'a self, cwd: &'a Path, task: &'a str, name: &'a str, from_head: bool, root: Option<&'a WorktreesRoot>) -> Git<'a, Result<PathBuf, LaunchError>>;
    /// The task's worktree reopened, and whether its original folder came back.
    fn reopen<'a>(&'a self, cwd: &'a Path, slug: &'a str, original: &'a Path, pr_head: Option<&'a str>, root: Option<&'a WorktreesRoot>) -> Git<'a, Result<(Workplace, bool), LaunchError>>;
    /// The volume a launch will write.
    fn storage_for<'a>(&'a self, cwd: &'a Path, slug: &'a str, known: Option<&'a Path>, pr_head: Option<&'a str>, root: Option<&'a WorktreesRoot>) -> Git<'a, Result<PathBuf, LaunchError>>;
    fn recovery_directory_matches<'a>(&'a self, cwd: &'a Path, original: &'a Path) -> Git<'a, bool>;
    /// The worktree Alondra chose for the node, which it may delete with it.
    fn chosen(&self, workplace: &Workplace) -> Option<PathBuf>;
    /// Moves the worktree at `from`, with everything in it, to another worktrees folder. One that
    /// fails leaves the original whole and where it was.
    fn relocate<'a>(&'a self, from: &'a Path, relocation: &'a Relocation<'a>) -> Git<'a, Result<Relocated, String>>;
    /// Deletes what is left at `from` of the worktree recorded at `to`.
    fn finish_relocation<'a>(&'a self, from: &'a Path, to: &'a Path) -> Git<'a, Result<(), String>>;
    /// Where the worktree that was at `from`, whose folder is gone, is made again under `root`.
    fn relocated_place<'a>(&'a self, from: &'a Path, root: &'a WorktreesRoot, name: &'a str) -> Git<'a, Result<PathBuf, String>>;
    /// The storage record beside a worktree made outside its repository.
    fn stored(&self, worktree: &Path) -> Option<Repository>;
    /// Puts back the record of a worktree's storage folder.
    fn restore(&self, worktree: &Path, record: &Repository) -> Result<(), String>;
    /// The worktrees folder at `path`, pinned to the volume it is on.
    fn capture_root(&self, path: &Path) -> Result<WorktreesRoot, String>;
    /// Why a node's final delivery cannot be taken yet, git given `limit` in all.
    fn final_refusal<'a>(&'a self, state: &'a DomainState, session_id: &'a str, task: &'a TaskId, targets: &'a [DeliveryTarget], limit: Duration) -> Git<'a, Option<DomainError>>;
    /// Why the commits a final delivery cites cannot be taken.
    fn evidence_refusal<'a>(&'a self, state: &'a DomainState, session_id: &'a str, task: &'a TaskId, checklist: &'a [ChecklistMark], limit: Duration) -> Git<'a, Option<DomainError>>;
    /// Why a node cannot ask for a secret written to `destination`.
    fn secret_refusal(&self, state: &DomainState, session_id: &str, task: &TaskId, destination: &SecretDestination) -> Option<DomainError>;
    /// Writes the secret `value` where the open card `interaction` says; what the node is told.
    fn write_secret(&self, state: &DomainState, interaction: &Interaction, value: &str) -> Result<String, String>;
}

/// The folders a task's worktree can never be, and the git that tells whether a folder is one: what
/// the domain store checks before it records a worktree.
#[derive(Clone)]
pub struct WorktreeRules {
    pub protected: Protected,
    ports: Arc<Registry>,
}

impl WorktreeRules {
    pub fn new(protected: Protected, ports: Arc<Registry>) -> Self {
        Self { protected, ports }
    }

    /// The same git, keeping `protected` instead.
    pub fn protecting(&self, protected: Protected) -> Self {
        Self { protected, ports: self.ports.clone() }
    }

    /// Why `path` cannot be a task's worktree, if it cannot.
    pub fn registrable(&self, path: &Path) -> Result<(), Unregistrable> {
        self.ports.worktrees().registrable(path, &self.protected)
    }

    pub fn subagent_worktree(&self, own: &Path, agent: &str) -> Option<PathBuf> {
        self.ports.worktrees().subagent_worktree(own, agent)
    }

    pub fn stored(&self, worktree: &Path) -> Option<Repository> {
        self.ports.worktrees().stored(worktree)
    }
}

/// Worktrees of a task that are links to folders that cannot be reached now, as on a volume that is
/// not mounted: the close leaves them as they are and tries again later, without a card.
#[derive(Debug)]
pub struct Unreachable(pub String);

impl std::fmt::Display for Unreachable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}; Alondra leaves it as it is and tries again later", self.0)
    }
}

impl std::error::Error for Unreachable {}

/// What the node of a task that cannot close yet is told: each worktree with work left, and how
/// to settle it.
pub fn settle_text(task: &TaskId, left: &[(String, String)]) -> String {
    let list: String = left.iter().map(|(path, what)| format!("\n- {path}: {what}")).collect();
    format!("Alondra cannot close task {task} yet: these worktrees of the task, yours or those of the subagents you \
launched, hold work no remote has:{list}\nFor each one, commit the work and push it to its branch, or give it up. \
Then call cleanup_done with task_id {task}, listing in discard the paths you give up: Alondra deletes those as they \
are and closes the task once no worktree of it holds work no remote has.")
}


/// Where new worktrees go: the folder the options name, or else the dedicated volume when the Mac
/// has one, which is then set up as that folder. Without either, none: new worktrees stay in their
/// repository. A volume that exists but cannot be used is an error, never the repository.
pub async fn root_for(worktrees: &dyn Worktrees, home: &Path, configured: Option<WorktreesRoot>) -> Result<Option<WorktreesRoot>, LaunchError> {
    match configured {
        Some(root) => Ok(Some(root)),
        None => worktrees.adopt_volume(home).await.map_err(LaunchError::Storage),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_worktree_name_stays_one_folder() {
        assert_eq!(super::subagent_name("fix/list-2.0").as_deref(), Some("fix+list-2.0"));
        for name in ["", "..", "a/../b", "/abs", "a/", "with space", &"a".repeat(101)] {
            assert_eq!(super::subagent_name(name), None, "{name:?}");
        }
    }
}
