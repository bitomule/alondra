// implements: branch-update
//! Brings a task's branch up to date with its base with git's own merge machinery when every file
//! in conflict is derived. The update is built in git's objects with a private index; no reference
//! moves and no file of the worktree changes until it is pushed with a lease on the head read.
use crate::git_run::{failure, git_within, run_git};
use crate::probata_reading::at_commit;
use alondra_domain_model::specs::engine::Format;
use alondra_domain_model::specs::{self, Files, SpecMode, SETTINGS_PATH};
use alondra_domain_model::{BranchUpdate, Compared, Difference, DomainState, TaskId};
use alondra_engine_ports::probata_reading::{ProbataCheck, ProbataKind, ProbataUnread};
use alondra_engine_ports::spec_worktrees::SpecWorktrees as _;
use alondra_engine_ports::branch_refresh::{
    BranchRefresher, Owed, Planned, Refresh, RefreshRequest, BRANCH_MOVED, DERIVED_ATTRIBUTE, DIRTY_WORKTREE, WORKTREE_ELSEWHERE,
};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

pub struct GitBranchRefresher;

const REMOTE: &str = "origin";
const LOCAL_LIMIT: Duration = Duration::from_secs(60);
const NETWORK_LIMIT: Duration = Duration::from_secs(120);

impl BranchRefresher for GitBranchRefresher {
    fn main_checkout_of(&self, state: &DomainState, task: &TaskId, repository: &str) -> Option<PathBuf> {
        crate::main_checkout::main_checkout_of(state, task, repository)
    }

    fn plan(&self, request: &RefreshRequest) -> Planned {
        match plan(request) {
            Ok(planned) => planned,
            Err(reason) => Planned::Unavailable(reason),
        }
    }

    // implements: merge-queue/standing-acceptance
    fn since_accepted(&self, worktree: &Path, base: &str, accepted: &str, head: &str) -> Compared {
        since_accepted(worktree, base, accepted, head).unwrap_or(Compared::Unreadable)
    }

    fn publish(&self, request: &RefreshRequest, refresh: &Refresh) -> Result<(), String> {
        let root = request.worktree.as_path();
        let restacked = !request.merged_below.is_empty();
        if restacked {
            // The worktree stays where it was until it follows: its commits were published, so they do
            // not count as work no remote has. Kept before the push, so that a stop in between loses nothing.
            let kept = format!("refs/remotes/alondra-replaced/{}", request.head);
            git(root, &["update-ref", &kept, &request.head])?;
        } else {
            if let Some(reason) = own_work(root, request)? {
                return Err(reason);
            }
        }
        let lease = format!("--force-with-lease=refs/heads/{}:{}", request.head_ref, request.head);
        let target = format!("{}:refs/heads/{}", refresh.new_head, request.head_ref);
        let pushed = run_git(root, &["push", "--quiet", "--no-verify", &lease, REMOTE, &target], &[], NETWORK_LIMIT)?;
        if !pushed.success {
            return Err(match remote_head(root, &request.head_ref) {
                Ok(Some(now)) if now != request.head => BRANCH_MOVED.to_owned(),
                _ => failure("push", &pushed),
            });
        }
        if restacked {
            return Ok(());
        }
        git(root, &["reset", "--quiet", "--keep", &refresh.new_head]).map(|_| ())
    }

    fn remote_head(&self, worktree: &Path, head_ref: &str) -> Result<Option<String>, String> {
        remote_head(worktree, head_ref)
    }

    fn follow(&self, worktree: &Path, from: &str, to: &str) -> Result<(), ProbataUnread> {
        if sha(worktree, "HEAD").map_err(ProbataUnread::Failed)? == to {
            return Ok(());
        }
        at_commit(worktree, from)?;
        git(worktree, &["reset", "--quiet", "--keep", to]).map(|_| ()).map_err(ProbataUnread::Failed)
    }

    fn expired(&self, worktree: &Path, commit: &str) -> Result<Owed, String> {
        let files = crate::spec_worktree::GitSpecWorktrees.commit(worktree, commit)?;
        match specs::mode(&*files) {
            Ok((SpecMode::Off, _)) => return Ok(Owed::default()),
            Ok(_) => {}
            Err(problem) => return Err(problem.located()),
        }
        if specs::read_by_probata(&*files) {
            let read = crate::spec_worktree::GitSpecWorktrees.probata(worktree, commit, None).map_err(|unread| unread.to_string())?;
            if !read.problems.is_empty() {
                return Err(read.problems_text());
            }
            let (tests, judgments): (Vec<_>, Vec<_>) = read.checks.iter().filter(|check| check.owed()).partition(|check| matches!(check.kind, ProbataKind::Run | ProbataKind::Test));
            let subjects = |checks: Vec<&ProbataCheck>| checks.into_iter().map(|check| check.subject.clone()).collect();
            return Ok(Owed { tests: subjects(tests), judgments: subjects(judgments), unshared: read.shared_ledger().unshared });
        }
        let project = specs::engine::load(&*files).map_err(|problems| {
            problems.iter().take(10).map(|p| format!("{}:{}: {}", p.path, p.line, p.message)).collect::<Vec<_>>().join("; ")
        })?;
        let mut judgments: Vec<String> = project.report(None).items.iter().filter(|item| item.state != specs::engine::State::Valid).map(|item| item.subject.clone()).collect();
        judgments.dedup();
        Ok(Owed { judgments, ..Owed::default() })
    }
}

/// A stale copy of the base only adds differences, so a fetch that fails still compares.
fn since_accepted(root: &Path, base: &str, accepted: &str, head: &str) -> Result<Compared, String> {
    let tip = fetch_tip(root, base).or_else(|_| sha(root, &format!("refs/remotes/{REMOTE}/{base}")))?;
    let (accepted, head) = (sha(root, accepted)?, sha(root, head)?);
    let held = line(&git(root, &["merge-base", &head, &tip])?);
    let merged = merge(root, None, &accepted, &held)?;
    let listed = git(root, &["diff", "--no-renames", "--name-only", "-z", &merged.tree, &format!("{head}^{{tree}}")])?;
    let conflicted: BTreeSet<String> = merged.conflicted.into_iter().collect();
    let mut files: BTreeSet<String> = listed.split(|byte| *byte == 0).filter(|field| !field.is_empty()).map(|field| String::from_utf8_lossy(field).into_owned()).collect();
    files.extend(conflicted.iter().cloned());
    if files.is_empty() {
        return Ok(Compared::Unchanged);
    }
    let derived = Derived::at(root, &tip)?;
    let marked = derived.attributed(root, &files.iter().cloned().collect::<Vec<_>>())?;
    files.retain(|path| !derived.ledger(path) && !marked.contains(path));
    if files.is_empty() {
        return Ok(Compared::Unchanged);
    }
    let specs = files.iter().filter(|path| derived.spec(path)).count() as u32;
    let conflicts = files.iter().filter(|path| conflicted.contains(*path)).cloned().collect();
    Ok(Compared::Changed(Difference { files: files.into_iter().collect(), specs, conflicts }))
}

fn plan(request: &RefreshRequest) -> Result<Planned, String> {
    let root = request.worktree.as_path();
    if !request.merged_below.is_empty() {
        return restack(root, request);
    }
    if request.released || sha(root, &request.head).is_err() {
        fetch_tip(root, &request.head_ref)?;
    }
    let base_tip = fetch_tip(root, &request.base)?;
    if ancestor(root, &base_tip, &request.head)? {
        return Ok(Planned::UpToDate);
    }
    if !request.released && let Some(reason) = own_work(root, request)? {
        return Ok(Planned::OwnWork(reason));
    }
    let derived = Derived::at(root, &base_tip)?;
    let mut taken = BTreeSet::new();
    let merges = !git(root, &["rev-list", "--merges", "--max-count=1", &format!("{base_tip}..{}", request.head)])?.is_empty();
    let replayable = request.method == BranchUpdate::Rebase && !merges;
    let outcome = if replayable { rebase(root, request, &base_tip, &derived, &mut taken)? } else { merge_in(root, request, &base_tip, &derived, &mut taken)? };
    let new_head = match outcome {
        Ok(new_head) => new_head,
        Err(conflicted) => return Ok(Planned::NotDerived { conflicted }),
    };
    Ok(Planned::Ready(Refresh { new_head, base_tip, taken: taken.into_iter().collect() }))
}

/// The branch again from the tip of the base with only the commits that no merged pull request below
/// holds. A branch with merge commits of its own becomes one commit of the same change, so that no
/// resolution made in them is lost.
fn restack(root: &Path, request: &RefreshRequest) -> Result<Planned, String> {
    let base_tip = fetch_tip(root, &request.base)?;
    fetch_tip(root, &request.head_ref)?;
    let head = sha(root, &request.head)?;
    if ancestor(root, &base_tip, &head)? {
        return Ok(Planned::NotStacked);
    }
    let mut below = vec![];
    let mut fork: Option<String> = None;
    for merged in &request.merged_below {
        if sha(root, merged).is_err() {
            run_git(root, &["fetch", "--quiet", "--no-tags", REMOTE, merged], &[], NETWORK_LIMIT)?;
        }
        if sha(root, merged).is_err() {
            continue;
        }
        let shared = run_git(root, &["merge-base", &head, merged], &[], LOCAL_LIMIT)?;
        let shared = line(&shared.stdout);
        if shared.is_empty() || ancestor(root, &shared, &base_tip)? {
            continue;
        }
        below.push(format!("^{merged}"));
        if match &fork {
            Some(fork) => ancestor(root, fork, &shared)?,
            None => true,
        } {
            fork = Some(shared);
        }
    }
    let Some(fork) = fork else { return Ok(Planned::NotStacked) };
    let not_base = format!("^{base_tip}");
    let own = |filter: &str| {
        let mut args = vec!["rev-list", "--reverse", "--topo-order", filter, head.as_str(), not_base.as_str()];
        args.extend(below.iter().map(String::as_str));
        git(root, &args).map(|listed| String::from_utf8_lossy(&listed).lines().map(str::to_owned).collect::<Vec<_>>())
    };
    let derived = Derived::at(root, &base_tip)?;
    let mut taken = BTreeSet::new();
    let outcome = if own("--merges")?.is_empty() {
        replay_all(root, &own("--no-merges")?, &base_tip, &derived, &mut taken)?
    } else {
        let merged = merge(root, Some(&fork), &base_tip, &head)?.with(derived.ledger_apart(root, &fork, &base_tip, &head)?);
        let task = TaskChange { from: &fork, to: &head };
        match resolve(root, &merged, &base_tip, &task, &derived, &mut taken)? {
            Ok(tree) => Ok(replay(root, &head, &tree, &base_tip)?),
            Err(conflicted) => Err(conflicted),
        }
    };
    Ok(match outcome {
        Ok(new_head) if new_head == base_tip => Planned::Unavailable("the branch holds no commit of its own".into()),
        Ok(new_head) => Planned::Ready(Refresh { new_head, base_tip, taken: taken.into_iter().collect() }),
        Err(conflicted) => Planned::NotDerived { conflicted },
    })
}

/// The tip of `branch` on the remote, fetched again when the first fetch fails: of several that find
/// it moved at once git lets one write it and fails the others, which then find it written.
fn fetch_tip(root: &Path, branch: &str) -> Result<String, String> {
    let tracking = format!("refs/remotes/{REMOTE}/{branch}");
    let fetch = || run_git(root, &["fetch", "--quiet", "--no-tags", REMOTE, &format!("+refs/heads/{branch}:{tracking}")], &[], NETWORK_LIMIT);
    let mut fetched = fetch()?;
    if !fetched.success {
        fetched = fetch()?;
    }
    if !fetched.success {
        return Err(failure("fetch", &fetched));
    }
    sha(root, &tracking)
}

/// A merge commit holds the hand-made resolutions of earlier conflicts with the base, which
/// replaying the other commits one by one would lose and conflict on again, so a branch that merged
/// its base is brought up to date with a merge whatever the setting.
fn merge_in(root: &Path, request: &RefreshRequest, base_tip: &str, derived: &Derived, taken: &mut BTreeSet<String>) -> Result<Result<String, Vec<String>>, String> {
    let fork = line(&git(root, &["merge-base", &request.head, base_tip])?);
    let merged = merge(root, None, &request.head, base_tip)?.with(derived.ledger_apart(root, &fork, &request.head, base_tip)?);
    let task = TaskChange { from: &fork, to: &request.head };
    let tree = match resolve(root, &merged, base_tip, &task, derived, taken)? {
        Ok(tree) => tree,
        Err(conflicted) => return Ok(Err(conflicted)),
    };
    let message = format!("Merge {} into {}", request.base, request.head_ref);
    Ok(Ok(line(&git(root, &["commit-tree", &tree, "-p", &request.head, "-p", base_tip, "-m", &message])?)))
}

fn rebase(root: &Path, request: &RefreshRequest, base_tip: &str, derived: &Derived, taken: &mut BTreeSet<String>) -> Result<Result<String, Vec<String>>, String> {
    let commits = git(root, &["rev-list", "--reverse", "--topo-order", &format!("{base_tip}..{}", request.head)])?;
    let commits: Vec<String> = String::from_utf8_lossy(&commits).lines().map(str::to_owned).collect();
    replay_all(root, &commits, base_tip, derived, taken)
}

/// Each of `commits` again, one on top of the other, from `base_tip`.
fn replay_all(root: &Path, commits: &[String], base_tip: &str, derived: &Derived, taken: &mut BTreeSet<String>) -> Result<Result<String, Vec<String>>, String> {
    let mut onto = base_tip.to_owned();
    for commit in commits {
        let parent = format!("{commit}^");
        let merged = merge(root, Some(&parent), &onto, commit)?.with(derived.ledger_apart(root, &parent, &onto, commit)?);
        let task = TaskChange { from: &parent, to: commit };
        let tree = match resolve(root, &merged, &onto, &task, derived, taken)? {
            Ok(tree) => tree,
            Err(conflicted) => return Ok(Err(conflicted)),
        };
        if tree == line(&git(root, &["rev-parse", &format!("{onto}^{{tree}}")])?) {
            continue;
        }
        onto = replay(root, commit, &tree, &onto)?;
    }
    Ok(Ok(onto))
}

/// The work the worktree holds and the pull request does not, if any: moving it would lose that.
fn own_work(root: &Path, request: &RefreshRequest) -> Result<Option<String>, String> {
    if !git(root, &["status", "--porcelain=v1", "-z", "--untracked-files=all"])?.is_empty() {
        return Ok(Some(DIRTY_WORKTREE.to_owned()));
    }
    let at = sha(root, "HEAD")?;
    let nothing_of_its_own = at == request.head
        || request.catches_up && (request.replaced.as_ref() == Some(&at) || ancestor(root, &at, &request.head)?);
    Ok((!nothing_of_its_own).then(|| WORKTREE_ELSEWHERE.to_owned()))
}

/// What git's merge of `ours` and `theirs` (from `base`, or their best common ancestor) gives: a
/// tree, and the paths it left in conflict.
struct Merged {
    tree: String,
    conflicted: Vec<String>,
}

impl Merged {
    fn with(self, more: BTreeSet<String>) -> Self {
        let conflicted: BTreeSet<String> = self.conflicted.into_iter().chain(more).collect();
        Self { tree: self.tree, conflicted: conflicted.into_iter().collect() }
    }
}

fn merge(root: &Path, base: Option<&str>, ours: &str, theirs: &str) -> Result<Merged, String> {
    let merge_base = base.map(|base| format!("--merge-base={base}"));
    let mut args = vec!["merge-tree", "--write-tree", "-z", "--name-only", "--no-messages"];
    args.extend(merge_base.as_deref());
    args.extend([ours, theirs]);
    let run = run_git(root, &args, &[], LOCAL_LIMIT)?;
    if !matches!(run.code, Some(0 | 1)) {
        return Err(failure("merge-tree", &run));
    }
    let mut fields = run.stdout.split(|byte| *byte == 0).filter(|field| !field.is_empty()).map(|field| String::from_utf8_lossy(field).into_owned());
    let tree = fields.next().ok_or("git merge-tree wrote no tree")?;
    let conflicted: BTreeSet<String> = fields.collect();
    Ok(Merged { tree, conflicted: conflicted.into_iter().collect() })
}

/// What the task itself changed: the commits from `from` to `to`.
struct TaskChange<'a> {
    from: &'a str,
    to: &'a str,
}

impl TaskChange<'_> {
    fn deleted(&self, root: &Path, path: &str) -> Result<bool, String> {
        let existed = !git(root, &["ls-tree", "-z", self.from, "--", path])?.is_empty();
        let exists = !git(root, &["ls-tree", "-z", self.to, "--", path])?.is_empty();
        Ok(existed && !exists)
    }
}

/// The merged tree with every conflicted path as `side` has it, except what the task deleted, which
/// stays deleted, or the paths in conflict that are not derived.
fn resolve(root: &Path, merged: &Merged, side: &str, task: &TaskChange, derived: &Derived, taken: &mut BTreeSet<String>) -> Result<Result<String, Vec<String>>, String> {
    if merged.conflicted.is_empty() {
        return Ok(Ok(merged.tree.clone()));
    }
    let marked = derived.attributed(root, &merged.conflicted)?;
    let foreign: Vec<String> = merged.conflicted.iter().filter(|path| !derived.ledger(path) && !marked.contains(*path)).cloned().collect();
    if !foreign.is_empty() {
        return Ok(Err(foreign));
    }
    let index = private_index(root)?;
    let _ = std::fs::remove_file(&index);
    let result = rewrite(root, &index, merged, side, task, derived);
    let _ = std::fs::remove_file(&index);
    taken.extend(merged.conflicted.iter().cloned());
    result.map(Ok)
}

/// An index of its own for each update: two that are built at once in a worktree never share one.
fn private_index(root: &Path) -> Result<String, String> {
    static BUILT: AtomicU64 = AtomicU64::new(0);
    let name = format!("alondra-refresh-index-{}", BUILT.fetch_add(1, Ordering::Relaxed));
    Ok(line(&git(root, &["rev-parse", "--path-format=absolute", "--git-path", &name])?))
}

/// Every conflicted path as `side` has it, except what the task deleted, which stays deleted, and
/// the ledger entries of a project that joins them, when the engine can read both versions, which
/// become their join.
fn rewrite(root: &Path, index: &str, merged: &Merged, side: &str, task: &TaskChange, derived: &Derived) -> Result<String, String> {
    let env = [("GIT_INDEX_FILE", index)];
    with_env(root, &["read-tree", &merged.tree], &env)?;
    for path in &merged.conflicted {
        if task.deleted(root, path)? {
            with_env(root, &["update-index", "--force-remove", "--", path], &env)?;
            continue;
        }
        let entry = git(root, &["ls-tree", "-z", side, "--", path])?;
        let entry = String::from_utf8_lossy(&entry);
        match entry.split_once('\t').map(|(meta, _)| meta.split(' ').collect::<Vec<_>>()) {
            Some(meta) if meta.len() == 3 => {
                let object = match derived.joins && derived.ledger(path) {
                    true => joined_blob(root, index, path, task.to, side)?.unwrap_or_else(|| meta[2].to_owned()),
                    false => meta[2].to_owned(),
                };
                let info = format!("{},{object},{path}", meta[0]);
                with_env(root, &["update-index", "--add", "--cacheinfo", &info], &env)?;
            }
            _ => {
                with_env(root, &["update-index", "--force-remove", "--", path], &env)?;
            }
        }
    }
    Ok(line(&with_env(root, &["write-tree"], &env)?))
}

/// The object of the ledger entry at `path` that the engine joins out of the task's version (first)
/// and the base's, or `None` when either is missing or the engine cannot read it.
fn joined_blob(root: &Path, index: &str, path: &str, task: &str, base: &str) -> Result<Option<String>, String> {
    let version = |revision: &str| -> Result<Option<Vec<u8>>, String> {
        let run = run_git(root, &["cat-file", "blob", &format!("{revision}:{path}")], &[], LOCAL_LIMIT)?;
        Ok(run.success.then_some(run.stdout))
    };
    let (Some(ours), Some(theirs)) = (version(task)?, version(base)?) else { return Ok(None) };
    let Ok(joined) = specs::engine::join_entries(path, Format::Two, &ours, &theirs) else { return Ok(None) };
    let staged = format!("{index}.joined");
    std::fs::write(&staged, joined).map_err(|error| format!("the joined entry could not be written: {error}"))?;
    let written = with_env(root, &["hash-object", "-w", "--no-filters", "--", &staged], &[]);
    let _ = std::fs::remove_file(&staged);
    written.map(|object| Some(line(&object)))
}

/// `commit` again with `tree` on top of `parent`, with its author, date and message.
fn replay(root: &Path, commit: &str, tree: &str, parent: &str) -> Result<String, String> {
    let shown = git(root, &["show", "-s", "--format=%an%x00%ae%x00%ad%x00%B", "--date=raw", commit])?;
    let shown = String::from_utf8_lossy(&shown);
    let mut parts = shown.splitn(4, '\0');
    let (name, email, date, message) = (parts.next().unwrap_or_default(), parts.next().unwrap_or_default(), parts.next().unwrap_or_default(), parts.next().unwrap_or_default());
    let env = [("GIT_AUTHOR_NAME", name), ("GIT_AUTHOR_EMAIL", email), ("GIT_AUTHOR_DATE", date)];
    let message = message.trim_end();
    Ok(line(&with_env(root, &["commit-tree", tree, "-p", parent, "-m", message], &env)?))
}

/// Which paths are derived, as the base commit says: the spec ledger of its project, and what its
/// `.gitattributes` marks with the attribute. Only the base's files count. Only an entry of format 2
/// holds the fingerprints of two versions, so only such a project joins them.
struct Derived {
    base: String,
    ledger: Option<String>,
    specs: Option<String>,
    joins: bool,
}

impl Derived {
    fn at(root: &Path, base: &str) -> Result<Self, String> {
        let settings = run_git(root, &["show", &format!("{base}:{SETTINGS_PATH}")], &[], LOCAL_LIMIT)?;
        let files = Settings(settings.success.then_some(settings.stdout));
        let joins = specs::engine::read_settings(files.0.as_deref()).is_ok_and(|settings| settings.format == Format::Two);
        let specs = match specs::mode(&files) {
            Ok((SpecMode::Off, _)) | Err(_) => None,
            Ok((_, dirs)) => Some(format!("{}/", dirs.specs.trim_end_matches('/'))),
        };
        let ledger = specs.as_deref().filter(|_| !specs::read_by_probata(&files)).map(|dir| format!("{dir}ledger/"));
        Ok(Self { base: base.to_owned(), ledger, specs, joins })
    }

    fn spec(&self, path: &str) -> bool {
        self.specs.as_deref().is_some_and(|specs| path.starts_with(specs))
    }

    fn ledger(&self, path: &str) -> bool {
        self.ledger.as_deref().is_some_and(|ledger| path.starts_with(ledger))
    }

    /// The ledger entries `ours` and `theirs` both changed from `fork`, each its own way. Git joins
    /// two versions of an entry line by line and can leave a fingerprint twice in it, or more than
    /// the engine keeps, so they count as in conflict even when git merged them.
    fn ledger_apart(&self, root: &Path, fork: &str, ours: &str, theirs: &str) -> Result<BTreeSet<String>, String> {
        let Some(ledger) = self.ledger.as_deref() else { return Ok(BTreeSet::new()) };
        let changed = |from: &str, to: &str| -> Result<BTreeSet<String>, String> {
            let listed = git(root, &["diff", "--no-renames", "--name-only", "-z", from, to, "--", ledger])?;
            Ok(listed.split(|byte| *byte == 0).filter(|field| !field.is_empty()).map(|field| String::from_utf8_lossy(field).into_owned()).collect())
        };
        let (by_ours, by_theirs, apart) = (changed(fork, ours)?, changed(fork, theirs)?, changed(ours, theirs)?);
        Ok(by_ours.intersection(&by_theirs).filter(|path| apart.contains(*path)).cloned().collect())
    }

    fn attributed(&self, root: &Path, paths: &[String]) -> Result<BTreeSet<String>, String> {
        let mut args = vec!["-c", "core.attributesFile=/dev/null", "check-attr", "-z", "--source", &self.base, DERIVED_ATTRIBUTE, "--"];
        args.extend(paths.iter().map(String::as_str));
        let listed = with_env(root, &args, &[("GIT_ATTR_NOSYSTEM", "1")])?;
        let fields: Vec<String> = listed.split(|byte| *byte == 0).map(|field| String::from_utf8_lossy(field).into_owned()).collect();
        Ok(fields.chunks(3).filter(|entry| entry.len() == 3 && matches!(entry[2].as_str(), "set" | "true")).map(|entry| entry[0].clone()).collect())
    }
}

/// The settings file of a commit, the only file the spec ledger's folder is read from.
struct Settings(Option<Vec<u8>>);

impl Files for Settings {
    fn paths(&self) -> Vec<String> {
        self.0.iter().map(|_| SETTINGS_PATH.to_owned()).collect()
    }

    fn read(&self, path: &str) -> Option<Vec<u8>> {
        (path == SETTINGS_PATH).then(|| self.0.clone()).flatten()
    }
}

fn ancestor(root: &Path, ancestor: &str, of: &str) -> Result<bool, String> {
    let run = run_git(root, &["merge-base", "--is-ancestor", ancestor, of], &[], LOCAL_LIMIT)?;
    match run.code {
        Some(0) => Ok(true),
        Some(1) => Ok(false),
        _ => Err(failure("merge-base", &run)),
    }
}

fn remote_head(root: &Path, branch: &str) -> Result<Option<String>, String> {
    let listed = git_within(root, &["ls-remote", REMOTE, &format!("refs/heads/{branch}")], NETWORK_LIMIT)?;
    Ok(String::from_utf8_lossy(&listed).split_whitespace().next().map(str::to_owned))
}

fn sha(root: &Path, revision: &str) -> Result<String, String> {
    Ok(line(&git(root, &["rev-parse", "--verify", "--quiet", &format!("{revision}^{{commit}}")])?))
}

pub(crate) fn line(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).trim().to_owned()
}

pub(crate) fn git(root: &Path, args: &[&str]) -> Result<Vec<u8>, String> {
    with_env(root, args, &[])
}

pub(crate) fn with_env(root: &Path, args: &[&str], env: &[(&str, &str)]) -> Result<Vec<u8>, String> {
    let run = run_git(root, args, env, LOCAL_LIMIT)?;
    if run.success { Ok(run.stdout) } else { Err(failure(args.first().unwrap_or(&""), &run)) }
}

#[cfg(test)]
#[path = "branch_refresh_tests.rs"]
mod branch_refresh_tests;
