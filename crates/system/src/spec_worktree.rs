// implements: spec-reading
//! The spec files of a task's own worktree, read and written with git and the disk.
use alondra_domain_model::specs::{self, Files, SpecFiles};
use alondra_engine_ports::probata_reading::{ProbataChanges, ProbataProblem, ProbataReading, ProbataUnread};
use alondra_engine_ports::spec_worktrees::FileBytes;
use alondra_domain_model::{DomainState, TaskId, WorktreeOrigin};
use alondra_engine_ports::spec_worktrees::{SpecSource, SpecWorktrees};
use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use alondra_engine_ports::worktrees::CHECK_LIMIT;
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, ChildStdin, Stdio};
use alondra_foundation::outside::Command;
use std::sync::{Arc, Mutex};
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

pub struct GitSpecWorktrees;

/// The worktrees the task still holds, its own first, each as the folder it resolves to.
fn worktrees(state: &DomainState, task: &TaskId) -> Vec<PathBuf> {
    let Some(task) = state.tasks.get(task) else { return vec![] };
    let mut open: Vec<_> = task.open_worktrees().collect();
    open.sort_by_key(|(_, worktree)| worktree.origin != WorktreeOrigin::Task);
    open.into_iter().filter_map(|(path, _)| PathBuf::from(path).canonicalize().ok()).collect()
}

/// The repository a folder belongs to, as the git directory its worktrees share.
fn repository_identity(folder: &Path) -> Option<PathBuf> {
    let dir = git(folder, &["rev-parse", "--path-format=absolute", "--git-common-dir"]).ok()?;
    PathBuf::from(String::from_utf8_lossy(&dir).trim()).canonicalize().ok()
}

/// The worktree of the task's own repository: the one Alondra made for it, or else one its node
/// took over, entered or had a subagent make, when it belongs to the repository of the one Alondra
/// made. A worktree of another repository the node reached never holds the task's specs.
fn own_worktree(state: &DomainState, task: &TaskId) -> Option<PathBuf> {
    let held = state.tasks.get(task)?;
    let mut open: Vec<_> = held.open_worktrees().collect();
    open.sort_by_key(|(_, worktree)| worktree.origin != WorktreeOrigin::Task);
    let mut found = open.into_iter().filter_map(|(path, worktree)| Some((PathBuf::from(path).canonicalize().ok()?, worktree.origin)));
    let (first, origin) = found.next()?;
    if origin == WorktreeOrigin::Task {
        return Some(first);
    }
    let home = repository_of_removed(state, task).and_then(|folder| repository_identity(&folder));
    std::iter::once((first, origin)).chain(found).map(|(path, _)| path)
        .find(|path| home.is_none() || repository_identity(path) == home)
}

/// The repository of a worktree the task had in a worktrees folder outside it, as recorded there.
fn storage_of_removed(state: &DomainState, task: &TaskId) -> Option<PathBuf> {
    let mut held: Vec<_> = state.tasks.get(task)?.worktrees.iter().collect();
    held.sort_by_key(|(_, worktree)| worktree.origin != WorktreeOrigin::Task);
    held.into_iter().find_map(|(path, _)| crate::worktrees_root::repository(Path::new(path))?.canonicalize().ok())
}

/// The repository that holds the nearest folder still on disk above a worktree the task had.
fn repository_of_removed(state: &DomainState, task: &TaskId) -> Option<PathBuf> {
    let mut held: Vec<_> = state.tasks.get(task)?.worktrees.iter().collect();
    held.sort_by_key(|(_, worktree)| worktree.origin != WorktreeOrigin::Task);
    held.into_iter()
        .filter_map(|(path, _)| Path::new(path).ancestors().skip(1).find_map(|folder| folder.canonicalize().ok()))
        .find(|folder| git(folder, &["rev-parse", "--git-dir"]).is_ok())
        .map(|folder| git(&folder, &["rev-parse", "--show-toplevel"]).map_or(folder, |top| PathBuf::from(String::from_utf8_lossy(&top).trim())))
}

/// Runs git at `dir`, killed when it has not finished within the check's time limit, with the
/// repository's replacement objects, grafts and cached commit graph ignored: what is read comes
/// from git's objects, never from something the agent can write beside them.
pub(crate) fn git(dir: &Path, args: &[&str]) -> Result<Vec<u8>, String> {
    git_within(dir, args, CHECK_LIMIT)
}

#[cfg(test)]
thread_local! {
    static STARTED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The git commands started, by the folder they were started at.
#[cfg(test)]
pub(crate) static RAN: std::sync::Mutex<Vec<(std::path::PathBuf, Vec<String>)>> = std::sync::Mutex::new(Vec::new());

/// Starts git at `dir` with what is read coming from git's objects alone.
fn start_git(dir: &Path, args: &[&str], stdin: Stdio) -> Result<Child, String> {
    #[cfg(test)]
    STARTED.with(|started| started.set(started.get() + 1));
    #[cfg(test)]
    RAN.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push((dir.to_path_buf(), args.iter().map(|arg| (*arg).to_owned()).collect()));
    Command::new("git").arg("-C").arg(dir).args(["-c", "core.commitGraph=false"]).args(args)
        .env("GIT_NO_REPLACE_OBJECTS", "1").env("GIT_GRAFT_FILE", "/dev/null")
        .stdin(stdin).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()
        .map_err(|error| format!("git could not run: {error}"))
}

fn git_within(dir: &Path, args: &[&str], limit: Duration) -> Result<Vec<u8>, String> {
    let mut child = start_git(dir, args, Stdio::null())?;
    let drain = |pipe: Option<Box<dyn Read + Send>>| std::thread::spawn(move || {
        let mut bytes = vec![];
        if let Some(mut pipe) = pipe {
            let _ = pipe.read_to_end(&mut bytes);
        }
        bytes
    });
    let stdout = drain(child.stdout.take().map(|pipe| Box::new(pipe) as Box<dyn Read + Send>));
    let stderr = drain(child.stderr.take().map(|pipe| Box::new(pipe) as Box<dyn Read + Send>));
    // The child stays unreaped until `wait` returns, so its pid cannot name another process when
    // the deadline kills it.
    let pid = child.id() as libc::pid_t;
    let (exited, exit) = mpsc::channel();
    std::thread::spawn(move || exited.send(child.wait()));
    let status = match exit.recv_timeout(limit) {
        Ok(status) => status.map_err(|error| format!("git could not run: {error}"))?,
        Err(_) => {
            unsafe { libc::kill(pid, libc::SIGKILL) };
            let _ = exit.recv();
            return Err(format!("git {} did not finish within {} seconds", args.first().unwrap_or(&""), limit.as_secs()));
        }
    };
    let (stdout, stderr) = (stdout.join().unwrap_or_default(), stderr.join().unwrap_or_default());
    if !status.success() {
        return Err(format!("git {} failed: {}", args.first().unwrap_or(&""), String::from_utf8_lossy(&stderr).trim()));
    }
    Ok(stdout)
}

fn names(bytes: Vec<u8>) -> Vec<String> {
    let mut paths: Vec<String> = String::from_utf8_lossy(&bytes).split('\0').filter(|path| !path.is_empty()).map(str::to_owned).collect();
    paths.sort();
    paths.dedup();
    paths
}

/// A file the spec engine fingerprints is a regular file: a link is never one, whatever it points
/// at, because a commit holds the link's text and not what it points at.
fn is_regular_file(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|meta| meta.is_file())
}

/// The files of a working tree that git lists. A path that leaves it through a link is not read.
pub struct Checkout {
    root: PathBuf,
    paths: Vec<String>,
}

impl Checkout {
    pub fn of(root: &Path) -> Result<Self, String> {
        let root = root.canonicalize().map_err(|error| format!("{} cannot be read: {error}", root.display()))?;
        let listed = git(&root, &["ls-files", "-z", "--cached", "--others", "--exclude-standard"])?;
        let paths = names(listed).into_iter().filter(|path| is_regular_file(&root.join(path))).collect();
        Ok(Self { root, paths })
    }
}

impl Files for Checkout {
    fn paths(&self) -> Vec<String> {
        self.paths.clone()
    }

    fn read(&self, path: &str) -> Option<Vec<u8>> {
        let real = self.root.join(path).canonicalize().ok()?;
        if !real.starts_with(&self.root) {
            return None;
        }
        std::fs::read(real).ok()
    }
}

/// The files of one commit, read from git's objects.
pub struct Commit {
    root: PathBuf,
    tree: Arc<Tree>,
    read: Mutex<Reads>,
}

/// The regular files of a commit, in path order, and the object that holds each.
struct Tree {
    paths: Vec<String>,
    blobs: BTreeMap<String, String>,
}

/// The most commits whose files stay listed; past it the one listed longest ago goes.
const KEPT_TREES: usize = 16;

type NamedTree = ((PathBuf, String), Arc<Tree>);

/// The files of the commits listed last, by repository folder and full sha: a commit never changes.
static TREES: Mutex<VecDeque<NamedTree>> = Mutex::new(VecDeque::new());

impl Tree {
    fn of(root: &Path, commit: &str) -> Result<Arc<Self>, String> {
        let key = (root.to_path_buf(), commit.to_owned());
        let kept = |trees: &VecDeque<NamedTree>| trees.iter().find(|(held, _)| *held == key).map(|(_, tree)| tree.clone());
        if let Some(tree) = kept(&TREES.lock().unwrap_or_else(std::sync::PoisonError::into_inner)) {
            return Ok(tree);
        }
        let tree = Arc::new(Self::listed(root, commit)?);
        let mut trees = TREES.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if kept(&trees).is_none() {
            trees.push_back((key, tree.clone()));
            while trees.len() > KEPT_TREES {
                trees.pop_front();
            }
        }
        Ok(tree)
    }

    fn listed(root: &Path, commit: &str) -> Result<Self, String> {
        let listed = git(root, &["ls-tree", "-r", "-z", "--full-tree", &format!("{commit}^{{commit}}")])?;
        let mut paths = vec![];
        let mut blobs = BTreeMap::new();
        for entry in listed.split(|byte| *byte == 0).filter(|entry| !entry.is_empty()) {
            let entry = String::from_utf8_lossy(entry);
            let Some((meta, path)) = entry.split_once('\t') else { continue };
            if let ["100644" | "100755", "blob", object] = meta.split(' ').collect::<Vec<_>>()[..] {
                blobs.insert(path.to_owned(), object.to_owned());
                paths.push(path.to_owned());
            }
        }
        paths.sort();
        paths.dedup();
        Ok(Self { paths, blobs })
    }
}

/// The most bytes of file contents kept for every commit read so far; past it the kept ones go.
const KEPT_BYTES: usize = 64 * 1024 * 1024;

/// The largest file kept: a bigger one is read again when it is needed again.
const KEPT_FILE_BYTES: usize = 1024 * 1024;

/// File contents by the object git names them with. An object's name is its content's hash, so a
/// file read for a commit is the same file for its base, for the next read of the same commit and
/// for the retry of a read that ran out of time: only a file no commit read before asks git.
static KEPT: Mutex<Kept> = Mutex::new(Kept { bytes: 0, files: BTreeMap::new() });

struct Kept {
    bytes: usize,
    files: BTreeMap<String, Vec<u8>>,
}

fn kept(object: &str) -> Option<Vec<u8>> {
    KEPT.lock().unwrap_or_else(std::sync::PoisonError::into_inner).files.get(object).cloned()
}

fn keep(object: &str, bytes: &[u8]) {
    if bytes.len() > KEPT_FILE_BYTES {
        return;
    }
    let mut kept = KEPT.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if kept.bytes + bytes.len() > KEPT_BYTES {
        kept.files.clear();
        kept.bytes = 0;
    }
    if kept.files.insert(object.to_owned(), bytes.to_vec()).is_none() {
        kept.bytes += bytes.len();
    }
}

/// The most SHA-256 hashes kept for objects already hashed; past it the kept ones go.
const KEPT_DIGESTS: usize = 100_000;

/// The SHA-256 of each object hashed so far. An object's name is its content's hash, so the hash
/// of its content never changes and is never asked of git again, while the content is not kept.
static DIGESTS: Mutex<BTreeMap<String, String>> = Mutex::new(BTreeMap::new());

fn digested(object: &str) -> Option<String> {
    DIGESTS.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(object).cloned()
}

fn remember(object: &str, digest: &str) {
    let mut digests = DIGESTS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if digests.len() >= KEPT_DIGESTS {
        digests.clear();
    }
    digests.insert(object.to_owned(), digest.to_owned());
}

/// What a commit has read so far, and the one git that reads its files.
#[derive(Default)]
struct Reads {
    files: BTreeMap<String, Option<Vec<u8>>>,
    batch: Option<Batch>,
    stopped: bool,
}

impl Commit {
    pub fn of(root: &Path, revision: &str) -> Result<Self, String> {
        let commit = match full_sha(revision) {
            true => revision.to_owned(),
            false => resolved(root, revision)?,
        };
        Ok(Self { root: root.to_path_buf(), tree: Tree::of(root, &commit)?, read: Mutex::new(Reads::default()) })
    }
}

impl Files for Commit {
    fn paths(&self) -> Vec<String> {
        self.tree.paths.clone()
    }

    fn digest(&self, path: &str) -> Option<String> {
        let object = self.tree.blobs.get(path)?;
        if let Some(digest) = digested(object) {
            return Some(digest);
        }
        let bytes = {
            let mut reads = self.read.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            match reads.files.get(path) {
                Some(read) => read.clone(),
                None => kept(object).or_else(|| reads.fetch(&self.root, object).flatten()),
            }
        }?;
        let digest = specs::fingerprint_of(Some(&bytes)).trim_start_matches("sha256:").to_owned();
        remember(object, &digest);
        Some(digest)
    }

    fn read(&self, path: &str) -> Option<Vec<u8>> {
        let object = self.tree.blobs.get(path)?;
        let mut reads = self.read.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(read) = reads.files.get(path) {
            return read.clone();
        }
        if let Some(bytes) = kept(object) {
            reads.files.insert(path.to_owned(), Some(bytes.clone()));
            return Some(bytes);
        }
        let bytes = reads.fetch(&self.root, object)?;
        if let Some(bytes) = &bytes {
            keep(object, bytes);
        }
        reads.files.insert(path.to_owned(), bytes.clone());
        bytes
    }
}

impl Reads {
    /// The bytes git holds for `object`, `Some(None)` when it holds none, and `None` once git
    /// cannot be started or does not answer in time: then no later file of the commit asks it.
    fn fetch(&mut self, root: &Path, object: &str) -> Option<Option<Vec<u8>>> {
        if self.stopped {
            return None;
        }
        if self.batch.is_none() {
            match Batch::start(root) {
                Ok(batch) => self.batch = Some(batch),
                Err(_) => {
                    self.stopped = true;
                    return None;
                }
            }
        }
        let read = self.batch.as_mut().and_then(|batch| batch.object(object, CHECK_LIMIT));
        if read.is_none() {
            self.batch = None;
            self.stopped = true;
        }
        read
    }
}

/// One `git cat-file --batch` that hands the objects of a repository one by one, so reading a
/// commit's files starts git once, not once per file.
struct Batch {
    child: Child,
    input: ChildStdin,
    answers: Receiver<Option<Vec<u8>>>,
}

impl Batch {
    fn start(root: &Path) -> Result<Self, String> {
        let mut child = start_git(root, &["cat-file", "--batch"], Stdio::piped())?;
        let (Some(input), Some(output)) = (child.stdin.take(), child.stdout.take()) else {
            let _ = child.kill();
            let _ = child.wait();
            return Err("git cat-file could not be read".into());
        };
        if let Some(mut errors) = child.stderr.take() {
            std::thread::spawn(move || std::io::copy(&mut errors, &mut std::io::sink()));
        }
        let (send, answers) = mpsc::channel();
        std::thread::spawn(move || {
            let mut output = BufReader::new(output);
            while let Some(answer) = Self::answer(&mut output) {
                if send.send(answer).is_err() {
                    return;
                }
            }
        });
        Ok(Self { child, input, answers })
    }

    /// The next answer git writes: the object's bytes, `None` when git does not have it, and no
    /// answer at all once git stops or writes what this does not understand.
    fn answer(output: &mut impl BufRead) -> Option<Option<Vec<u8>>> {
        let mut header = vec![];
        if output.read_until(b'\n', &mut header).ok()? == 0 {
            return None;
        }
        let header = String::from_utf8(header).ok()?;
        let fields: Vec<&str> = header.trim_end().split(' ').collect();
        match fields[..] {
            [_, "missing"] => Some(None),
            [_, _, size] => {
                let size: usize = size.parse().ok()?;
                let mut bytes = vec![0; size + 1];
                output.read_exact(&mut bytes).ok()?;
                (bytes.pop() == Some(b'\n')).then_some(Some(bytes))
            }
            _ => None,
        }
    }

    /// The bytes of `object`, `Some(None)` when git does not have it, and `None` when git did not
    /// answer within `limit`.
    fn object(&mut self, object: &str, limit: Duration) -> Option<Option<Vec<u8>>> {
        self.input.write_all(format!("{object}\n").as_bytes()).ok()?;
        self.input.flush().ok()?;
        self.answers.recv_timeout(limit).ok()
    }
}

impl Drop for Batch {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn full_sha(revision: &str) -> bool {
    revision.len() == 40 && revision.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// How to name the commit of `revision` to git, asked of git only when it is not a full sha.
fn committed(root: &Path, revision: &str) -> Result<String, String> {
    match full_sha(revision) {
        true => Ok(format!("{revision}^{{commit}}")),
        false => resolved(root, revision),
    }
}

/// The full sha of the commit `revision` names at `root`.
fn resolved(root: &Path, revision: &str) -> Result<String, String> {
    let found = git(root, &["rev-parse", "--verify", "--quiet", &format!("{revision}^{{commit}}")])?;
    Ok(String::from_utf8_lossy(&found).trim().to_owned())
}

/// Where `revision` leaves the remote's default branch, in the repository at `root`.
fn fork_point(root: &Path, revision: &str) -> Result<String, String> {
    let base = git(root, &["symbolic-ref", "--short", "refs/remotes/origin/HEAD"]).ok()
        .map(|bytes| String::from_utf8_lossy(&bytes).trim().to_owned())
        .filter(|name| !name.is_empty())
        .or_else(|| ["origin/main", "origin/master", "main", "master"].into_iter()
            .find(|name| git(root, &["rev-parse", "--verify", "--quiet", name]).is_ok()).map(str::to_owned))
        .ok_or("the repository has no default branch to compare with")?;
    let found = git(root, &["merge-base", revision, &base])?;
    Ok(String::from_utf8_lossy(&found).trim().to_owned())
}

/// Whether `path` stays inside `root` without going through a link: every folder of it that exists
/// is a real folder, and the file itself, when it exists, is not a link.
fn safe_target(root: &Path, path: &str) -> Result<PathBuf, String> {
    if let Some(problem) = specs::path_problem(path) {
        return Err(format!("{path}: {problem}"));
    }
    let mut at = root.to_path_buf();
    let segments: Vec<&str> = path.split('/').collect();
    for (index, segment) in segments.iter().enumerate() {
        at.push(segment);
        match std::fs::symlink_metadata(&at) {
            Ok(meta) if meta.file_type().is_symlink() => return Err(format!("{path} goes through a link; Alondra never writes through one")),
            Ok(meta) if index + 1 < segments.len() && !meta.is_dir() => return Err(format!("{path}: {} is not a folder", at.display())),
            _ => {}
        }
    }
    Ok(at)
}

/// The bytes of the regular file at `path` under `root`, at most `limit` of them.
fn read_within(root: &Path, path: &str, limit: usize) -> Result<Vec<u8>, String> {
    use std::os::unix::fs::OpenOptionsExt;
    let target = safe_target(root, path)?;
    let file = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(&target)
        .map_err(|error| format!("{path} cannot be read: {error}"))?;
    if !file.metadata().map_err(|error| format!("{path} cannot be read: {error}"))?.is_file() {
        return Err(format!("{path} is not a file"));
    }
    let mut bytes = vec![];
    file.take(limit as u64 + 1).read_to_end(&mut bytes).map_err(|error| format!("{path} cannot be read: {error}"))?;
    if bytes.len() > limit {
        return Err(format!("{path} is larger than {limit} bytes"));
    }
    Ok(bytes)
}

/// Writes each of `files` into `root`, the new text replacing the old one at once; `None` removes
/// it. Every path is checked before any is written.
pub fn write_into(root: &Path, files: &FileBytes) -> Result<BTreeMap<String, String>, String> {
    let targets: Vec<(PathBuf, &String, &Option<Vec<u8>>)> = files.iter()
        .map(|(path, bytes)| safe_target(root, path).map(|target| (target, path, bytes)))
        .collect::<Result<_, _>>()?;
    let mut written = BTreeMap::new();
    for (target, path, bytes) in targets {
        match bytes {
            Some(bytes) => {
                if let Some(folder) = target.parent() {
                    std::fs::create_dir_all(folder).map_err(|error| format!("{path}: its folder cannot be made: {error}"))?;
                }
                safe_target(root, path)?;
                alondra_foundation::save::atomic(&target, bytes).map_err(|error| format!("{path} cannot be written: {error}"))?;
            }
            None => match std::fs::remove_file(&target) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(format!("{path} cannot be removed: {error}")),
            },
        }
        written.insert(path.clone(), specs::fingerprint_of(bytes.as_deref()));
    }
    Ok(written)
}

impl SpecWorktrees for GitSpecWorktrees {
    fn own(&self, state: &DomainState, task: &TaskId) -> Option<PathBuf> {
        own_worktree(state, task)
    }

    fn repository(&self, state: &DomainState, task: &TaskId) -> Option<PathBuf> {
        self.own(state, task).or_else(|| storage_of_removed(state, task)).or_else(|| repository_of_removed(state, task))
    }

    fn all(&self, state: &DomainState, task: &TaskId) -> Vec<PathBuf> {
        worktrees(state, task)
    }

    fn origin(&self, root: &Path) -> Option<String> {
        let url = git(root, &["config", "--get", "remote.origin.url"]).ok()?;
        alondra_core::issues::repo_of_remote(String::from_utf8_lossy(&url).trim())
    }

    fn checked_out_branch(&self, root: &Path) -> Option<String> {
        let name = git(root, &["symbolic-ref", "--quiet", "--short", "HEAD"]).ok()?;
        Some(String::from_utf8_lossy(&name).trim().to_owned()).filter(|name| !name.is_empty())
    }

    fn is_main_checkout(&self, root: &Path) -> Result<bool, String> {
        let dirs = git(root, &["rev-parse", "--path-format=absolute", "--git-dir", "--git-common-dir"])?;
        let dirs = String::from_utf8_lossy(&dirs);
        let mut lines = dirs.lines().map(|dir| Path::new(dir.trim()).canonicalize().ok());
        Ok(lines.next().flatten() == lines.next().flatten())
    }

    fn head(&self, root: &Path) -> Result<SpecSource, String> {
        Ok(Box::new(Commit::of(root, "HEAD")?))
    }

    fn base(&self, root: &Path) -> Result<SpecSource, String> {
        Ok(Box::new(Commit::of(root, &fork_point(root, "HEAD")?)?))
    }

    fn head_commit(&self, root: &Path) -> Result<String, String> {
        resolved(root, "HEAD")
    }

    fn commit(&self, root: &Path, commit: &str) -> Result<SpecSource, String> {
        if let Ok(found) = Commit::of(root, commit) {
            return Ok(Box::new(found));
        }
        if full_sha(commit) {
            git(root, &["fetch", "--quiet", "--no-tags", "origin", commit])?;
        }
        Ok(Box::new(Commit::of(root, commit)?))
    }

    fn base_commit(&self, root: &Path, commit: &str) -> Result<String, String> {
        fork_point(root, commit)
    }

    fn merge_base(&self, root: &Path, a: &str, b: &str) -> Result<String, String> {
        let (a, b) = (committed(root, a)?, committed(root, b)?);
        let found = git(root, &["merge-base", &a, &b])?;
        Ok(String::from_utf8_lossy(&found).trim().to_owned())
    }

    fn changed(&self, root: &Path, from: &str, to: &str) -> Result<Vec<String>, String> {
        let (from, to) = (committed(root, from)?, committed(root, to)?);
        Ok(names(git(root, &["diff", "--name-only", "-z", "--no-renames", &from, &to])?))
    }

    fn uncommitted(&self, root: &Path) -> Result<Vec<String>, String> {
        let status = git(root, &["status", "--porcelain=v1", "-z", "--untracked-files=all", "--no-renames"])?;
        let mut paths: Vec<String> = String::from_utf8_lossy(&status).split('\0')
            .filter_map(|entry| entry.get(3..)).filter(|path| !path.is_empty()).map(str::to_owned).collect();
        paths.sort();
        paths.dedup();
        Ok(paths)
    }

    fn side_by_side(&self, first: &mut (dyn FnMut() + Send), second: &mut dyn FnMut()) {
        std::thread::scope(|scope| {
            let first = scope.spawn(first);
            second();
            first.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic));
        });
    }

    fn probata(&self, root: &Path, commit: &str, base: Option<&str>) -> Result<ProbataReading, ProbataUnread> {
        crate::probata_reading::read(root, commit, base)
    }

    fn probata_changes(&self, root: &Path, commit: &str, base: &str) -> Result<ProbataChanges, ProbataUnread> {
        crate::probata_reading::changes(root, commit, base)
    }

    fn probata_proposal(&self, root: &Path, changes: &SpecFiles) -> Result<Vec<ProbataProblem>, String> {
        crate::probata_reading::proposal(root, changes)
    }

    fn probata_views(&self, root: &Path, rev: &str, draft: &[(String, Option<String>)], only: Option<&str>) -> Result<serde_json::Value, String> {
        crate::probata_reading::views(root, rev, draft, only)
    }

    fn probata_map(&self, root: &Path, ask: &alondra_engine_ports::probata_reading::ProbataMapAsk) -> Result<alondra_engine_ports::probata_reading::ProbataMapRead, String> {
        crate::probata_reading::map(root, ask)
    }

    fn settings(&self, root: &Path) -> Result<Option<Vec<u8>>, String> {
        let path = safe_target(root, specs::SETTINGS_PATH)?;
        match std::fs::read(&path) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(format!("{} cannot be read: {error}", specs::SETTINGS_PATH)),
        }
    }

    fn file(&self, root: &Path, path: &str, limit: usize) -> Result<Vec<u8>, String> {
        read_within(root, path, limit)
    }

    fn write(&self, root: &Path, files: &FileBytes) -> Result<BTreeMap<String, String>, String> {
        write_into(root, files)
    }
}

#[cfg(test)]
#[path = "spec_hashes_tests.rs"]
mod hashes_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::Directory;

    fn changes(entries: &[(&str, Option<&str>)]) -> FileBytes {
        entries.iter().map(|(path, text)| ((*path).to_owned(), text.map(|text| text.as_bytes().to_vec()))).collect()
    }

    #[test]
    fn approved_files_are_written_and_removed_inside_the_worktree() {
        let dir = Directory::new();
        std::fs::create_dir_all(&*dir).unwrap();
        let root = dir.canonicalize().unwrap();
        std::fs::create_dir_all(root.join("specs/billing")).unwrap();
        std::fs::write(root.join("specs/billing/old.feature"), "old").unwrap();
        let written = write_into(&root, &changes(&[("specs/billing/new.feature", Some("new")), ("specs/billing/old.feature", None), ("docs/decisions/keep.md", Some("kept"))])).unwrap();
        assert_eq!(std::fs::read_to_string(root.join("specs/billing/new.feature")).unwrap(), "new");
        assert!(!root.join("specs/billing/old.feature").exists());
        assert_eq!(std::fs::read_to_string(root.join("docs/decisions/keep.md")).unwrap(), "kept");
        assert_eq!(written["specs/billing/new.feature"], specs::fingerprint_of(Some(b"new")));
        assert_eq!(written["specs/billing/old.feature"], specs::fingerprint_of(None));
    }

    /// Every commit starts a detached `git maintenance` that repacks and deletes the loose objects
    /// and their emptied folders while the next `git add` writes them, so a fixture turns it off.
    pub(super) fn run(dir: &Path, args: &[&str]) {
        let output = Command::new("git").current_dir(dir).env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_NOSYSTEM", "1")
            .args(["-c", "user.name=Ana", "-c", "user.email=ana@example.com", "-c", "maintenance.auto=false"]).args(args).output().unwrap();
        assert!(output.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&output.stderr));
    }

    pub(super) const SETTINGS: &str = "format = 1\n\n[specs]\nenabled = true\n";
    const BOUNDARY: &str = "id = \"billing\"\nowns = [\"crates/billing/**\"]\n";

    #[test]
    fn a_branch_that_changes_a_spec_of_its_base_without_approval_drifts_and_ignored_files_never_count() {
        let dir = Directory::new();
        std::fs::create_dir_all(&*dir).unwrap();
        let root = dir.canonicalize().unwrap();
        run(&root, &["init", "-q", "-b", "main"]);
        std::fs::create_dir_all(root.join("specs/billing")).unwrap();
        std::fs::write(root.join("alondra.toml"), SETTINGS).unwrap();
        std::fs::write(root.join("specs/billing/boundary.toml"), BOUNDARY).unwrap();
        std::fs::write(root.join(".gitignore"), "specs/billing/scratch.feature\n").unwrap();
        run(&root, &["add", "-A"]);
        run(&root, &["commit", "-q", "-m", "Start"]);
        run(&root, &["checkout", "-q", "-b", "work"]);
        std::fs::write(root.join("specs/billing/boundary.toml"), BOUNDARY.replace("billing/**", "billing/src/**")).unwrap();
        std::fs::write(root.join("specs/billing/scratch.feature"), "not a spec").unwrap();
        run(&root, &["commit", "-q", "-a", "-m", "Change the boundary"]);
        let listed = Checkout::of(&root).unwrap();
        assert!(!listed.paths().iter().any(|path| path.ends_with("scratch.feature")), "a file git ignores is never listed");
        let head = Commit::of(&root, "HEAD").unwrap();
        std::fs::write(root.join("specs/billing/boundary.toml"), BOUNDARY).unwrap();
        assert_ne!(head.read("specs/billing/boundary.toml").as_deref(), Some(BOUNDARY.as_bytes()), "what counts is the commit, never a file put back on disk");
        let base = Commit::of(&root, &fork_point(&root, "HEAD").unwrap()).unwrap();
        assert_eq!(base.read("specs/billing/boundary.toml").as_deref(), Some(BOUNDARY.as_bytes()), "the base is where the branch left main");
        let found = specs::drift(&head, &base, &SpecFiles::new()).unwrap();
        assert_eq!(found, [specs::SpecDrift { path: "specs/billing/boundary.toml".into(), approved: false }]);
        let approved: SpecFiles = [("specs/billing/boundary.toml".to_owned(), Some(BOUNDARY.replace("billing/**", "billing/src/**").into()))].into();
        assert_eq!(specs::drift(&head, &base, &approved).unwrap(), [], "the change the user approved, as approved");
    }

    #[test]
    fn a_commit_lists_the_same_files_as_its_checkout_whatever_links_and_submodules_it_holds() {
        let dir = Directory::new();
        std::fs::create_dir_all(&*dir).unwrap();
        let root = dir.canonicalize().unwrap();
        run(&root, &["init", "-q", "-b", "main"]);
        std::fs::create_dir_all(root.join("shared/bin")).unwrap();
        std::fs::create_dir_all(root.join("plugin")).unwrap();
        std::fs::write(root.join("shared/bin/tool"), "tool\n").unwrap();
        std::fs::write(root.join("shared/notes.md"), "notes\n").unwrap();
        std::os::unix::fs::symlink("../shared/bin", root.join("plugin/bin")).unwrap();
        std::os::unix::fs::symlink("../shared/notes.md", root.join("plugin/notes.md")).unwrap();
        run(&root, &["add", "-A"]);
        run(&root, &["update-index", "--add", "--cacheinfo", "160000,1111111111111111111111111111111111111111,vendor/module"]);
        run(&root, &["commit", "-q", "-m", "Start"]);
        let checkout = Checkout::of(&root).unwrap();
        let commit = Commit::of(&root, "HEAD").unwrap();
        assert_eq!(commit.paths(), checkout.paths(), "the gate and `alondra spec validate` fingerprint the same files");
        assert_eq!(commit.digest("plugin/bin"), None, "a link to a folder is no file");
        assert_eq!(commit.digest("vendor/module"), None, "a submodule is no file");
    }

    #[test]
    fn a_validation_reads_the_commits_the_paths_between_them_and_what_no_commit_holds_yet() {
        let dir = Directory::new();
        std::fs::create_dir_all(&*dir).unwrap();
        let root = dir.canonicalize().unwrap();
        run(&root, &["init", "-q", "-b", "main"]);
        std::fs::write(root.join("alondra.toml"), SETTINGS).unwrap();
        std::fs::write(root.join(".gitignore"), "target/\n").unwrap();
        run(&root, &["add", "-A"]);
        run(&root, &["commit", "-q", "-m", "Start"]);
        let port = GitSpecWorktrees;
        let first = port.head_commit(&root).unwrap();
        assert!(alondra_domain_model::is_commit_sha(&first), "{first}");
        std::fs::create_dir_all(root.join("specs/ledger")).unwrap();
        std::fs::write(root.join("specs/ledger/unit.toml"), "inputs = \"sha256:0\"\n").unwrap();
        std::fs::create_dir_all(root.join("target")).unwrap();
        std::fs::write(root.join("target/out"), "built").unwrap();
        assert_eq!(port.uncommitted(&root).unwrap(), ["specs/ledger/unit.toml"], "a new file counts, an ignored one never");
        run(&root, &["add", "-A"]);
        run(&root, &["commit", "-q", "-m", "Ledger"]);
        std::fs::write(root.join("alondra.toml"), "changed").unwrap();
        assert_eq!(port.uncommitted(&root).unwrap(), ["alondra.toml"]);
        let second = port.head_commit(&root).unwrap();
        assert_eq!(port.changed(&root, &first, &second).unwrap(), ["specs/ledger/unit.toml"]);
        assert_eq!(port.commit(&root, &first).unwrap().read("specs/ledger/unit.toml"), None, "the first commit has no ledger");
        assert!(port.changed(&root, &first, "not-a-commit").is_err());
    }

    // spec: task-flow.delivery-evidence/recovered-from-saved-validations
    #[test]
    fn the_repository_of_a_removed_worktree_still_reads_the_commit_it_delivered() {
        let dir = Directory::new();
        let root = dir.join("app");
        std::fs::create_dir_all(&root).unwrap();
        let root = root.canonicalize().unwrap();
        a_removed_worktree_still_reads_the_commit_it_delivered(&root, &root.join("worktrees/refunds"));
        assert!(root.join("worktrees").is_dir(), "the folder above the worktree stays");
    }

    // spec: branch-update/delivered-pr/derived-conflict-can-be-accepted [unit]
    #[test]
    fn the_repository_of_a_worktree_removed_from_a_folder_outside_it_is_the_one_recorded_there() {
        let dir = Directory::new();
        let (root, storage) = (dir.join("app"), dir.join("volume"));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::create_dir_all(storage.join("app")).unwrap();
        let (root, storage) = (root.canonicalize().unwrap(), storage.canonicalize().unwrap());
        let record = serde_json::json!({ "repository": root, "root": { "path": storage, "volume_id": "test-volume" } });
        std::fs::write(storage.join("app/.alondra-repository.json"), record.to_string()).unwrap();
        a_removed_worktree_still_reads_the_commit_it_delivered(&root, &storage.join("app/refunds"));
    }

    fn a_removed_worktree_still_reads_the_commit_it_delivered(root: &Path, removed: &Path) {
        run(root, &["init", "-q", "-b", "main"]);
        std::fs::write(root.join(".gitignore"), "worktrees/\n").unwrap();
        run(root, &["add", "-A"]);
        run(root, &["commit", "-q", "-m", "Start"]);
        run(root, &["worktree", "add", "-q", "-b", "refunds", removed.to_str().unwrap()]);
        std::fs::write(removed.join("delivered.txt"), "refunds").unwrap();
        run(removed, &["add", "-A"]);
        run(removed, &["commit", "-q", "-m", "Refunds"]);
        let port = GitSpecWorktrees;
        let delivered = port.head_commit(removed).unwrap();
        let mut task: alondra_domain_model::Task = serde_json::from_value(serde_json::json!({
            "id": "t", "request_id": "r", "agent_id": "c", "title": "Refunds", "state": "done", "revision": 1,
            "started": true, "review_prs": false, "created_revision": 0, "pending_user_inputs": [], "final_presentation": null, "pr_id": null,
            "dependencies": [], "stack": null, "documents": {}, "archived": false, "model": null,
        })).unwrap();
        task.worktrees.insert(removed.to_str().unwrap().into(), alondra_domain_model::TaskWorktree {
            origin: WorktreeOrigin::Task, branch: Some("refunds".into()), discard: false, end: Some(alondra_domain_model::WorktreeEnd::Removed),
        });
        let mut state = DomainState::new("epoch");
        state.tasks.insert("t".into(), task);
        run(root, &["worktree", "remove", removed.to_str().unwrap()]);

        let repository = port.repository(&state, &"t".into()).expect("the repository outlives the worktree");

        assert_eq!(port.own(&state, &"t".into()), None);
        assert_eq!(repository, root);
        assert_eq!(port.commit(&repository, &delivered).unwrap().read("delivered.txt").as_deref(), Some(&b"refunds"[..]));
    }

    #[test]
    fn the_specs_of_a_task_never_go_to_a_worktree_of_another_repository_it_entered() {
        let dir = Directory::new();
        std::fs::create_dir_all(&*dir).unwrap();
        let root = dir.canonicalize().unwrap();
        let init = |name: &str| {
            let repository = root.join(name);
            std::fs::create_dir_all(&repository).unwrap();
            run(&repository, &["init", "-q", "-b", "main"]);
            std::fs::write(repository.join(".gitignore"), "worktrees/\n").unwrap();
            run(&repository, &["add", "-A"]);
            run(&repository, &["commit", "-q", "-m", "Start"]);
            repository
        };
        let (app, other) = (init("app"), init("other"));
        let made = app.join("worktrees/made");
        let kept = app.join("worktrees/kept");
        run(&app, &["worktree", "add", "-q", "-b", "kept", kept.to_str().unwrap()]);
        let mut task: alondra_domain_model::Task = serde_json::from_value(serde_json::json!({
            "id": "t", "request_id": "r", "agent_id": "c", "title": "Specs", "state": "running", "revision": 1,
            "started": true, "review_prs": false, "created_revision": 0, "pending_user_inputs": [], "final_presentation": null, "pr_id": null,
            "dependencies": [], "stack": null, "documents": {}, "archived": false, "model": null,
        })).unwrap();
        let held = |origin| alondra_domain_model::TaskWorktree { origin, branch: None, discard: false, end: None };
        task.worktrees.insert(made.to_str().unwrap().into(), held(WorktreeOrigin::Task));
        task.worktrees.insert(other.to_str().unwrap().into(), held(WorktreeOrigin::Entered));
        let mut state = DomainState::new("epoch");
        state.tasks.insert("t".into(), task);

        assert_eq!(GitSpecWorktrees.own(&state, &"t".into()), None, "the entered worktree of another repository is not where the task's specs live");

        state.tasks.get_mut(&"t".into()).unwrap().worktrees.insert(kept.to_str().unwrap().into(), held(WorktreeOrigin::Entered));
        assert_eq!(GitSpecWorktrees.own(&state, &"t".into()), Some(kept.canonicalize().unwrap()), "one entered in the task's own repository still is");
    }

    #[test]
    fn nothing_is_written_through_a_link_or_outside_the_worktree() {
        let dir = Directory::new();
        let root = dir.join("tree");
        let outside = dir.join("outside");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::os::unix::fs::symlink(&outside, root.join("specs")).unwrap();
        let root = root.canonicalize().unwrap();
        let refused = write_into(&root, &changes(&[("docs/decisions/fine.md", Some("fine")), ("specs/billing/a.feature", Some("x"))])).unwrap_err();
        assert!(refused.contains("link"), "{refused}");
        assert!(!root.join("docs/decisions/fine.md").exists(), "a refused path stops the whole write before anything is written");
        assert!(std::fs::read_dir(&outside).unwrap().next().is_none());
        for path in ["../escape.feature", "/etc/escape", "specs/./a.feature"] {
            assert!(write_into(&root, &changes(&[(path, Some("x"))])).is_err(), "{path} is refused");
        }
    }

    #[test]
    fn a_replacement_object_the_agent_writes_changes_nothing_alondra_reads() {
        let dir = Directory::new();
        std::fs::create_dir_all(&*dir).unwrap();
        let root = dir.canonicalize().unwrap();
        let run = |args: &[&str]| -> String {
            let out = Command::new("git").current_dir(&root).env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_NOSYSTEM", "1")
                .args(["-c", "user.name=Ana", "-c", "user.email=ana@example.com", "-c", "maintenance.auto=false"]).args(args).output().unwrap();
            assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
            String::from_utf8_lossy(&out.stdout).trim().to_owned()
        };
        run(&["init", "--quiet"]);
        std::fs::write(root.join("alondra.toml"), "enabled = true\n").unwrap();
        run(&["add", "-A"]);
        run(&["commit", "--quiet", "-m", "On"]);
        let on = run(&["rev-parse", "HEAD"]);
        std::fs::write(root.join("alondra.toml"), "enabled = false\n").unwrap();
        run(&["commit", "--quiet", "-am", "Off"]);
        let off = run(&["rev-parse", "HEAD"]);
        run(&["replace", &off, &on]);
        assert_eq!(GitSpecWorktrees.commit(&root, &off).unwrap().read("alondra.toml").unwrap(), b"enabled = false\n");
        assert_eq!(GitSpecWorktrees.merge_base(&root, &off, &on).unwrap(), on);
    }

    pub(super) const FEATURE: &str = "@spec:billing.partial\nFeature: Partial refunds\n\n  @id:part\n  Scenario: Part of an order\n    Given a paid order of 30 EUR\n    When 10 EUR are refunded\n    Then the customer receives 10 EUR\n\n  @id:alone @boundary:dependencies\n  Scenario: Billing uses no other component\n    Given the billing crate\n    When its dependencies are listed\n    Then none is another component\n";
    pub(super) const TESTS: &str = "// spec: billing.partial/part\n#[test]\nfn part() {}\n\n// spec: billing.partial/alone\n#[test]\nfn alone() {}\n";

    pub(super) fn started() -> usize {
        STARTED.with(std::cell::Cell::get)
    }

    #[test]
    fn a_delivered_merge_of_many_files_is_read_with_a_handful_of_gits_and_each_file_as_the_commit_holds_it() {
        let dir = Directory::new();
        std::fs::create_dir_all(&*dir).unwrap();
        let root = dir.canonicalize().unwrap();
        let boundary = "id = \"billing\"\nowns = [\"crates/billing/**\"]\n\n[[suite]]\nid = \"unit\"\nrun = [\"true\"]\ntests = [\"crates/billing/tests/*.rs\"]\n";
        let write = |path: &str, bytes: &[u8]| {
            let path = root.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, bytes).unwrap();
        };
        run(&root, &["init", "-q", "-b", "main"]);
        write("alondra.toml", SETTINGS.as_bytes());
        write("specs/billing/boundary.toml", boundary.as_bytes());
        write("specs/billing/partial.feature", FEATURE.as_bytes());
        write("crates/billing/tests/refunds.rs", TESTS.as_bytes());
        for n in 0..300 {
            write(&format!("crates/billing/src/part_{n}.rs"), format!("pub fn part_{n}() {{}}\n").as_bytes());
        }
        run(&root, &["add", "-A"]);
        run(&root, &["commit", "-q", "-m", "Start"]);
        run(&root, &["checkout", "-q", "-b", "work"]);
        for n in 0..150 {
            write(&format!("crates/billing/src/part_{n}.rs"), format!("pub fn part_{n}(paid: u32) -> u32 {{ paid }}\n").as_bytes());
        }
        write("crates/billing/src/binary.bin", &[0, 159, 146, 150, b'\n', 0, b'\n']);
        write("crates/billing/src/empty.rs", b"");
        write("crates/billing/src/with space.rs", b"// a name with a space\n");
        write("crates/billing/src/line\nbreak.rs", b"// a name with a line break\n");
        run(&root, &["add", "-A"]);
        run(&root, &["commit", "-q", "-m", "Work"]);
        run(&root, &["checkout", "-q", "main"]);
        for n in 150..300 {
            write(&format!("crates/billing/src/part_{n}.rs"), format!("pub fn part_{n}(part: u32) -> u32 {{ part }}\n").as_bytes());
        }
        run(&root, &["commit", "-q", "-a", "-m", "Main moves on"]);
        run(&root, &["checkout", "-q", "work"]);
        run(&root, &["merge", "-q", "--no-edit", "main"]);
        let port = GitSpecWorktrees;
        let head = port.head_commit(&root).unwrap();
        let tip = String::from_utf8(git(&root, &["rev-parse", "main"]).unwrap()).unwrap().trim().to_owned();

        let before = started();
        let files = port.commit(&root, &head).unwrap();
        port.commit(&root, &tip).unwrap();
        let base_commit = port.merge_base(&root, &head, &tip).unwrap();
        let base = port.commit(&root, &base_commit).unwrap();
        specs::drift(&*files, &*base, &SpecFiles::new()).unwrap();
        let project = alondra_engine_ports::spec_reading::load(&*files).unwrap().expect("the project uses specs");
        alondra_engine_ports::spec_reading::load(&*base).unwrap().expect("its base uses specs too");
        assert!(project.components().iter().any(|component| component.id == "billing"));
        assert_eq!(base_commit, tip, "a branch that merged its base leaves it at its tip");
        assert_eq!(port.changed(&root, &base_commit, &head).unwrap().len(), 154, "what the branch changed and its base did not");
        let gits = started() - before;
        assert!(gits <= 24, "reading a delivered commit and its base started git {gits} times, once per file it read");

        let checkout = Checkout::of(&root).unwrap();
        let head = Commit::of(&root, &head).unwrap();
        assert_eq!(head.paths(), checkout.paths());
        assert!(head.paths().len() > 300);
        let before = started();
        for path in checkout.paths() {
            assert_eq!(head.read(&path), checkout.read(&path), "{path:?} is read as the commit holds it");
        }
        assert!(started() - before <= 1, "one git hands every file of the commit");
        assert_eq!(head.read("crates/billing/src/missing.rs"), None, "a path the commit does not hold");
    }

    #[test]
    fn a_file_one_read_took_from_git_is_not_asked_of_git_again_by_the_next_commit_or_the_retry() {
        let dir = Directory::new();
        std::fs::create_dir_all(&*dir).unwrap();
        let root = dir.canonicalize().unwrap();
        run(&root, &["init", "-q", "-b", "main"]);
        std::fs::write(root.join("shared.rs"), "pub fn shared() {}\n").unwrap();
        std::fs::write(root.join("moves.rs"), "pub fn moves() {}\n").unwrap();
        run(&root, &["add", "-A"]);
        run(&root, &["commit", "-q", "-m", "Base"]);
        std::fs::write(root.join("moves.rs"), "pub fn moved() {}\n").unwrap();
        run(&root, &["commit", "-q", "-a", "-m", "Work"]);
        let port = GitSpecWorktrees;
        let head = port.head_commit(&root).unwrap();
        let base = port.commit(&root, &format!("{head}~1")).unwrap();
        let work = port.commit(&root, &head).unwrap();
        assert_eq!(work.read("shared.rs").as_deref(), Some(&b"pub fn shared() {}\n"[..]));
        let again = port.commit(&root, &head).unwrap();
        let before = started();
        assert_eq!(base.read("shared.rs").as_deref(), Some(&b"pub fn shared() {}\n"[..]), "the base holds the same file");
        assert_eq!(again.read("shared.rs").as_deref(), Some(&b"pub fn shared() {}\n"[..]), "a second read of the same commit");
        assert_eq!(started() - before, 0, "no git was asked for a file an earlier read already took");
        assert_eq!(base.read("moves.rs").as_deref(), Some(&b"pub fn moves() {}\n"[..]), "a file no read took yet still comes from git");
    }

    #[test]
    fn two_readings_side_by_side_do_not_wait_for_each_other() {
        let (tell, told) = std::sync::mpsc::channel();
        let mut heard = false;
        let answer = &mut heard;
        GitSpecWorktrees.side_by_side(&mut move || *answer = told.recv_timeout(Duration::from_secs(10)).is_ok(), &mut || tell.send(()).unwrap());
        assert!(heard, "the first ran while the second did");
    }

    #[test]
    fn a_commit_already_listed_is_not_asked_of_git_again_and_a_tree_is_not_a_commit() {
        let dir = Directory::new();
        std::fs::create_dir_all(&*dir).unwrap();
        let root = dir.canonicalize().unwrap();
        run(&root, &["init", "-q", "-b", "main"]);
        std::fs::write(root.join("shared.rs"), "pub fn shared() {}\n").unwrap();
        run(&root, &["add", "-A"]);
        run(&root, &["commit", "-q", "-m", "Base"]);
        let head = GitSpecWorktrees.head_commit(&root).unwrap();
        let first = Commit::of(&root, &head).unwrap().paths();
        let before = started();
        assert_eq!(Commit::of(&root, &head).unwrap().paths(), first);
        assert_eq!(started() - before, 0);
        let tree = String::from_utf8(git(&root, &["rev-parse", "HEAD^{tree}"]).unwrap()).unwrap().trim().to_owned();
        assert!(Commit::of(&root, &tree).is_err());
    }

    #[test]
    fn an_answer_of_git_cat_file_is_its_bytes_and_anything_else_is_no_answer() {
        let mut output = std::io::Cursor::new(b"0123 blob 3\nab\n\n4567 missing\n89ab blob 5\nab".to_vec());
        assert_eq!(Batch::answer(&mut output), Some(Some(b"ab\n".to_vec())));
        assert_eq!(Batch::answer(&mut output), Some(None), "git does not have the object");
        assert_eq!(Batch::answer(&mut output), None, "git stopped halfway through the object");
        assert_eq!(Batch::answer(&mut std::io::Cursor::new(b"0123 blob nine\nab\n".to_vec())), None);
        assert_eq!(Batch::answer(&mut std::io::Cursor::new(vec![])), None);
    }

    #[test]
    fn a_git_that_does_not_finish_in_time_is_killed() {
        let dir = Directory::new();
        std::fs::create_dir_all(&*dir).unwrap();
        let root = dir.canonicalize().unwrap();
        git(&root, &["init", "--quiet"]).unwrap();
        let fifo = std::ffi::CString::new(root.join("never-written").into_os_string().into_encoded_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) }, 0, "a pipe nobody writes to");
        let started = std::time::Instant::now();
        let refused = git_within(&root, &["hash-object", "never-written"], Duration::from_millis(200)).unwrap_err();
        assert!(refused.contains("did not finish"), "{refused}");
        assert!(started.elapsed() < Duration::from_secs(10), "it was stopped, not waited for");
    }
}
