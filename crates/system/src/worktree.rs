// implements: task-close
use alondra_core::clock;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::time::Duration;

use alondra_domain_model::{ChecklistMark, DeliveryTarget, DomainError, DomainState, EvidenceKind, TaskId};
use serde_json::Value;
use alondra_foundation::outside::AsyncCommand as Command;

pub use alondra_engine_ports::worktrees::{Held, Listed, Protected, TaskWorktree, Unregistrable, WorktreeOrigin};

pub use alondra_core::config::user_name;

pub fn worktree_of(claude_home: &Path, session_id: &str) -> Option<PathBuf> {
    worktree_in(claude_home, session_id)
}

/// The worktree a session works in: the one Claude Code made for it, else the linked worktree it
/// was launched in, as the node that replaces another one is. A main checkout is not one.
pub(crate) fn worktree_in(claude_home: &Path, session_id: &str) -> Option<PathBuf> {
    origin_in(claude_home, session_id).map(|origin| match origin {
        WorktreeOrigin::Made(dir) | WorktreeOrigin::LaunchedIn(dir) => dir,
    })
}

pub fn origin_in(claude_home: &Path, session_id: &str) -> Option<WorktreeOrigin> {
    let short = session_id.get(..8)?;
    let job: Value = serde_json::from_str(&std::fs::read_to_string(claude_home.join("jobs").join(short).join("state.json")).ok()?).ok()?;
    if let Some(dir) = job.get("worktreePath").and_then(Value::as_str).map(PathBuf::from) {
        return dir.exists().then_some(WorktreeOrigin::Made(dir));
    }
    let cwd = PathBuf::from(job.get("cwd")?.as_str()?);
    cwd.join(".git").is_file().then_some(WorktreeOrigin::LaunchedIn(cwd))
}

/// Where Claude Code puts the worktree of a subagent `agent` that the node working in `own`
/// launched: `agent-<agent>` in the `.claude/worktrees` of the repository `own` belongs to.
pub fn subagent_worktree(own: &Path, agent: &str) -> Option<PathBuf> {
    let common = alondra_foundation::outside::Command::new("git").arg("-C").arg(own)
        .args(["rev-parse", "--path-format=absolute", "--git-common-dir"]).output().ok()
        .filter(|out| out.status.success())
        .map(|out| PathBuf::from(String::from_utf8_lossy(&out.stdout).trim()))?;
    let repository = common.parent()?;
    Some(repository.join(".claude").join("worktrees").join(format!("agent-{agent}")))
}

/// Why `path` cannot be a task's worktree, if it cannot: only the top of a worktree git lists for
/// its repository can, and never a folder `protected` covers.
pub fn registrable(path: &Path, protected: &Protected) -> Result<(), Unregistrable> {
    let shown = path.display();
    let refused = |why: String| Err(Unregistrable::Refused(why));
    if !path.is_absolute() {
        return refused(format!("{shown} is not an absolute path"));
    }
    if protected.covers(path) {
        return refused(format!("{shown} is the user's home, the projects folder or a folder above them, never a task's worktree"));
    }
    let canonical = path.canonicalize().map_err(|e| Unregistrable::Refused(format!("{shown} cannot be read: {e}")))?;
    let git = |args: &[&str]| {
        answered(alondra_foundation::outside::Command::new(git_program()).arg("-C").arg(path).args(args).output()).map_err(Unregistrable::GitUnavailable)
    };
    let Some(top) = git(&["rev-parse", "--path-format=absolute", "--show-toplevel"])? else {
        return refused(format!("{shown} is not in a git repository"));
    };
    if Path::new(&top).canonicalize().ok().as_ref() != Some(&canonical) {
        return refused(format!("{shown} is not the top of a git worktree: its worktree is {top}"));
    }
    let listed = git(&["worktree", "list", "--porcelain"])?.unwrap_or_default();
    if !listed.lines().filter_map(|line| line.strip_prefix("worktree ")).any(|dir| Path::new(dir).canonicalize().ok().as_ref() == Some(&canonical)) {
        return refused(format!("git does not list {shown} among the worktrees of its repository"));
    }
    Ok(())
}

/// The branch checked out in `dir`.
pub async fn branch_in(dir: &Path) -> Option<String> {
    git(dir, &["rev-parse", "--abbrev-ref", "HEAD"]).await.filter(|branch| branch != "HEAD")
}

pub(crate) async fn git(dir: &Path, args: &[&str]) -> Option<String> {
    ask_git(dir, args).await.ok().flatten()
}

/// `git`, telling apart a git that says no, `None`, from one that could not run.
async fn ask_git(dir: &Path, args: &[&str]) -> Result<Option<String>, String> {
    answered(Command::new(git_program()).arg("-C").arg(dir).args(args).kill_on_drop(true).output().await)
}

fn answered(out: std::io::Result<std::process::Output>) -> Result<Option<String>, String> {
    let out = out.map_err(|why| format!("git could not run: {why}"))?;
    if out.status.code().is_none() {
        return Err(format!("git did not finish: {}", out.status));
    }
    Ok(out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_string()))
}

#[cfg(not(test))]
fn git_program() -> &'static str {
    "git"
}

#[cfg(test)]
thread_local! {
    static GIT_PROGRAM: std::cell::Cell<&'static str> = const { std::cell::Cell::new("git") };
}

#[cfg(test)]
fn git_program() -> &'static str {
    GIT_PROGRAM.get()
}

/// How many uncommitted files a summary lists.
const SUMMARY_STATUS_LINES: usize = 30;

/// The worktree at `dir` as the orchestrator reads it with the case of a stopped node: its branch
/// against its upstream, what is not committed, and its last commits.
pub fn summary(dir: &Path) -> String {
    let git = |args: &[&str]| -> Option<String> {
        let out = alondra_foundation::outside::Command::new("git").arg("-C").arg(dir).args(args).output().ok()?;
        out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
    };
    let Some(status) = git(&["status", "--porcelain=v1", "--branch"]) else {
        return format!("{} (not a readable git worktree)", dir.display());
    };
    let mut lines = status.lines();
    let branch = lines.next().unwrap_or_default().trim_start_matches("## ").to_owned();
    let changes: Vec<&str> = lines.collect();
    let uncommitted = match changes.len() {
        0 => "nothing uncommitted".to_owned(),
        n if n <= SUMMARY_STATUS_LINES => format!("{n} uncommitted:\n{}", changes.join("\n")),
        n => format!("{n} uncommitted, the first {SUMMARY_STATUS_LINES}:\n{}", changes[..SUMMARY_STATUS_LINES].join("\n")),
    };
    let commits = git(&["log", "--oneline", "-5"]).unwrap_or_default();
    format!("{}\nbranch {branch}\n{uncommitted}\nlast commits:\n{}", dir.display(), commits.trim_end())
}

/// Where the commits of `dir`'s HEAD already live without a push.
#[derive(Debug, PartialEq)]
enum LocalHome {
    /// The repository has no remote to push them to.
    NoRemote,
    /// They are in the local default branch, which HEAD is not on.
    DefaultBranch,
}

/// The repository's default branch as a local branch: origin/HEAD's name, else `main` or `master`.
async fn local_default_branch(dir: &Path) -> Option<String> {
    if let Some(head) = git(dir, &["symbolic-ref", "--short", "refs/remotes/origin/HEAD"]).await {
        let name = head.strip_prefix("origin/").unwrap_or(&head).to_owned();
        if git(dir, &["rev-parse", "--verify", "--quiet", &format!("refs/heads/{name}")]).await.is_some() {
            return Some(name);
        }
    }
    for name in ["main", "master"] {
        if git(dir, &["rev-parse", "--verify", "--quiet", &format!("refs/heads/{name}")]).await.is_some() {
            return Some(name.to_owned());
        }
    }
    None
}

async fn local_home(dir: &Path) -> Option<LocalHome> {
    if git(dir, &["remote"]).await?.is_empty() {
        return Some(LocalHome::NoRemote);
    }
    let default = local_default_branch(dir).await?;
    if branch_in(dir).await.as_deref() == Some(default.as_str()) {
        return None;
    }
    git(dir, &["merge-base", "--is-ancestor", "HEAD", &format!("refs/heads/{default}")]).await.map(|_| LocalHome::DefaultBranch)
}

/// The commits of HEAD that no remote has and that are not kept by a [`LocalHome`].
async fn unpushed_commits(dir: &Path) -> Option<usize> {
    if local_home(dir).await.is_some() {
        return Some(0);
    }
    git(dir, &["rev-list", "--count", "HEAD", "--not", "--remotes"]).await?.parse().ok()
}

/// What a node would leave behind in its worktree: uncommitted files or commits no remote has
/// and no [`LocalHome`] keeps.
/// None when the node has no worktree of its own or it is clean.
pub async fn leftovers(claude_home: &Path, session_id: &str) -> Option<String> {
    leftovers_in(&worktree_of(claude_home, session_id)?).await
}

pub async fn leftovers_in(dir: &Path) -> Option<String> {
    let dir = dir.to_path_buf();
    let changed = git(&dir, &["status", "--porcelain"]).await?.lines().count();
    let unpushed = unpushed_commits(&dir).await?;
    let mut parts = vec![];
    if changed > 0 {
        parts.push(format!("{changed} uncommitted file(s)"));
    }
    if unpushed > 0 {
        parts.push(format!("{unpushed} commit(s) not pushed"));
    }
    (!parts.is_empty()).then(|| format!("{} in {}", parts.join(" and "), dir.display()))
}

/// The remote's default branch as `origin/<name>`: origin/HEAD, else what GitHub names it.
pub(crate) async fn default_branch(dir: &Path) -> Option<String> {
    if let Some(head) = git(dir, &["symbolic-ref", "--short", "refs/remotes/origin/HEAD"]).await {
        return Some(head);
    }
    let gh = Command::new("gh").current_dir(dir).args(["repo", "view", "--json", "defaultBranchRef", "--jq", ".defaultBranchRef.name"])
        .kill_on_drop(true).output();
    let out = clock::timeout(std::time::Duration::from_secs(20), gh).await.ok()?.ok()?;
    let name = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    (out.status.success() && !name.is_empty()).then(|| format!("origin/{name}"))
}

/// Whether the worktree's HEAD is on the remote's default branch, after fetching it; `None` when
/// that cannot be told (no origin, no default branch, a fetch or check that fails).
async fn on_default_branch(dir: &Path) -> Option<(bool, String)> {
    let default = default_branch(dir).await?;
    let branch = default.strip_prefix("origin/").unwrap_or(&default).to_owned();
    let fetch = Command::new("git").arg("-C").arg(dir).args(["fetch", "--quiet", "origin", &branch]).kill_on_drop(true).output();
    if !clock::timeout(std::time::Duration::from_secs(60), fetch).await.ok()?.ok()?.status.success() {
        return None;
    }
    let check = Command::new("git").arg("-C").arg(dir).args(["merge-base", "--is-ancestor", "HEAD", &default]).kill_on_drop(true).output().await.ok()?;
    match check.status.code() {
        Some(0) => Some((true, default)),
        Some(1) => Some((false, default)),
        _ => None,
    }
}

const LISTED_FILES: usize = 20;

fn listed(files: &[String]) -> String {
    let mut list = files.iter().take(LISTED_FILES).map(|file| format!("`{file}`")).collect::<Vec<_>>().join(", ");
    if files.len() > LISTED_FILES {
        list.push_str(&format!(" and {} more", files.len() - LISTED_FILES));
    }
    list
}

/// Why a node's final delivery cannot be taken yet: files it did not commit, commits no remote
/// has, or work that is neither on the default branch nor in the PR registered for its Task. Work in
/// a repository without a remote, or already in the local default branch, needs no push and no PR.
/// Nothing when the node has no worktree of its own, or when git cannot tell.
/// The check gives git `limit` in all, and is refused when git does not finish in it.
pub async fn final_refusal(claude_home: &Path, state: &DomainState, session_id: &str, task: &TaskId, targets: &[DeliveryTarget], limit: Duration) -> Option<DomainError> {
    final_refusal_within(state, &node_worktree(claude_home, state, session_id, task)?, task, targets, limit).await
}

pub(crate) async fn final_refusal_within(state: &DomainState, dir: &Path, task: &TaskId, targets: &[DeliveryTarget], limit: Duration) -> Option<DomainError> {
    within(limit, dir, "tell whether everything is committed and pushed", final_refusal_in(state, dir, task, targets)).await
}

/// How long git may take, in all, on each check a final delivery makes in its worktree.
pub use alondra_engine_ports::worktrees::CHECK_LIMIT;

/// What `check` finds within `limit`, or a refusal that names the git that did not finish. Every
/// git it starts is killed when it is dropped.
async fn within(limit: Duration, dir: &Path, what: &str, check: impl Future<Output = Option<DomainError>>) -> Option<DomainError> {
    match clock::timeout(limit, check).await {
        Ok(refusal) => refusal,
        Err(_) => {
            log!("git did not finish in {} s to {what} in {}", limit.as_secs_f32(), dir.display());
            Some(DomainError::new("worktree_check_timed_out", format!(
                "Nothing was presented yet: git took more than {} s to {what} in {}. Send the same present_result again, \
                 with the same interaction_id: it does not duplicate the card, and git usually answers faster the second time.",
                limit.as_secs(), dir.display()
            )))
        }
    }
}

/// The worktree the node of `task` works in: the one its `claude --bg` job names, else the one the
/// task recorded as its own, where a node of the Agent SDK, which has no job, works.
pub(crate) fn node_worktree(claude_home: &Path, state: &DomainState, session_id: &str, task: &TaskId) -> Option<PathBuf> {
    worktree_of(claude_home, session_id).or_else(|| {
        let task = state.tasks.get(task)?;
        task.open_worktrees().find(|(_, worktree)| worktree.origin == alondra_domain_model::WorktreeOrigin::Task).map(|(path, _)| PathBuf::from(path))
    })
}

pub(crate) async fn final_refusal_in(state: &DomainState, dir: &Path, task: &TaskId, targets: &[DeliveryTarget]) -> Option<DomainError> {
    let user = user_name();
    let status = git(dir, &["status", "--porcelain", "--untracked-files=all"]).await.unwrap_or_default();
    let (untracked, changed): (Vec<String>, Vec<String>) = status.lines().filter(|line| line.len() > 3)
        .map(|line| (line.starts_with("??"), line[3..].to_owned()))
        .fold((vec![], vec![]), |(mut untracked, mut changed), (new, file)| {
            if new { untracked.push(file) } else { changed.push(file) }
            (untracked, changed)
        });
    let unpushed = unpushed_commits(dir).await.unwrap_or(0);
    let mut left = vec![];
    if !changed.is_empty() {
        left.push(format!("uncommitted changes to {}", listed(&changed)));
    }
    if !untracked.is_empty() {
        left.push(format!("files git does not track: {}", listed(&untracked)));
    }
    if unpushed > 0 {
        left.push(format!("{unpushed} commit(s) not pushed"));
    }
    if !left.is_empty() {
        return Some(DomainError::new("worktree_not_clean", format!(
            "Nothing was presented: your worktree in {} has {}. Commit each of these files, or delete it if it should not be \
             kept (build outputs, scratch files), push, and present the final result again. If you are unsure whether something \
             can go, ask {user} with ask before deleting it.",
            dir.display(), left.join("; ")
        )));
    }
    let in_pr = targets.iter().any(|target| matches!(target, DeliveryTarget::PullRequest { .. }))
        || state.tasks.get(task).is_some_and(|task| task.pr_id.is_some());
    if in_pr || local_home(dir).await.is_some() {
        return None;
    }
    match on_default_branch(dir).await {
        Some((true, _)) => None,
        Some((false, default)) => Some(DomainError::new("work_not_delivered", format!(
            "Nothing was presented: your work in {} is not on {default} and this task has no registered pull request. Open a \
             pull request for your branch, register it with register_pr, and present the final result again with that pull \
             request in targets.", dir.display()
        ))),
        None => {
            log!("could not tell whether the work in {} is on its default branch; taking the final result", dir.display());
            None
        }
    }
}

/// Why the commits a final delivery cites as evidence cannot be taken: one its worktree does not
/// have in the history of its HEAD. Nothing when the node has no worktree of its own.
pub async fn evidence_refusal(claude_home: &Path, state: &DomainState, session_id: &str, task: &TaskId, checklist: &[ChecklistMark], limit: Duration) -> Option<DomainError> {
    let dir = node_worktree(claude_home, state, session_id, task)?;
    within(limit, &dir, "find the commits the checklist cites", evidence_refusal_in(&dir, checklist)).await
}

pub(crate) async fn evidence_refusal_in(dir: &Path, checklist: &[ChecklistMark]) -> Option<DomainError> {
    for mark in checklist {
        for evidence in mark.evidence.iter().filter(|evidence| evidence.kind == EvidenceKind::Commit) {
            let sha = evidence.value.trim();
            let commit = format!("{sha}^{{commit}}");
            let known = git(dir, &["rev-parse", "--verify", "--quiet", &commit]).await;
            let held = match &known {
                Some(full) => git(dir, &["merge-base", "--is-ancestor", full, "HEAD"]).await.is_some() || replayed_in_head(dir, full).await,
                None => false,
            };
            if !held {
                let mut error = DomainError::new("evidence_commit_not_in_work", format!(
                    "checklist: commit {sha} (point {}) is not in your work: cite a commit of your branch, pushed, or commit and push the work it stands for",
                    mark.item));
                error.subject = Some("checklist".into());
                return Some(error);
            }
        }
    }
    None
}

/// The branch holds a commit with the same change as `commit`, as bringing it up to date by
/// replaying its commits leaves it: git's own patch comparison marks that commit with `-`.
async fn replayed_in_head(dir: &Path, commit: &str) -> bool {
    let Some(compared) = git(dir, &["cherry", "HEAD", commit]).await else { return false };
    compared.lines().any(|line| line.strip_prefix("- ").is_some_and(|sha| sha == commit))
}

/// Deletes the worktree Alondra made for a closed task, `.claude/worktrees/<slug>`, which
/// `claude rm` leaves because Claude Code did not make it. Its branch stays for a relaunch. What
/// git ignores goes with it, as with `git worktree remove`: the node was asked to clean up first.
/// With `remove` false it only says what it would do.
pub async fn release_task_worktree(dir: &Path, slug: &str, remove: bool) -> Result<TaskWorktree, String> {
    release(dir, |top| top.file_name().is_some_and(|name| name == slug), false, remove).await
}

/// Deletes a worktree a closing task recorded as its own, its node's or one of its subagents',
/// in a repository's `.claude/worktrees` or its recorded storage folder. One given up goes as it is;
/// any other only with nothing left in it. Its branch stays.
pub async fn release_recorded_worktree(dir: &Path, give_up: bool) -> Result<TaskWorktree, String> {
    release(dir, |_| true, give_up, true).await
}

async fn release(dir: &Path, named: impl Fn(&Path) -> bool, give_up: bool, remove: bool) -> Result<TaskWorktree, String> {
    if let Err(why) = crate::worktrees_root::ready_recorded(dir).await {
        return Ok(TaskWorktree::Unavailable(why));
    }
    if let Some(linked) = Linked::holding(dir) {
        return release_linked(linked, &named, give_up, remove).await;
    }
    if !dir.exists() {
        let trash = trash_of(dir).filter(|trash| named(dir) && trash.exists());
        return match trash {
            Some(trash) if remove => empty_trash(dir.to_path_buf(), trash).await.map(|_| TaskWorktree::Removed { freed: 0 }),
            Some(_) => Ok(TaskWorktree::Removed { freed: 0 }),
            None => Ok(TaskWorktree::Absent),
        };
    }
    if empty_folder(dir) && named(dir) && kept_for_worktrees(dir) {
        if remove {
            remove_empty_folder(dir)?;
        }
        return Ok(TaskWorktree::Removed { freed: 0 });
    }
    let Some(top) = alondras_top(dir, &named).await? else {
        return Ok(TaskWorktree::NotAlondras);
    };
    if !give_up && let Some(left) = unsaved(&top).await? {
        return Ok(TaskWorktree::Unsaved(left));
    }
    if !remove {
        return Ok(TaskWorktree::Removed { freed: 0 });
    }
    let trash = trash_of(&top).ok_or_else(|| format!("{} has no folder name", top.display()))?;
    set_aside(&top, &trash).await?;
    let freed = empty_trash(top, trash).await?;
    Ok(TaskWorktree::Removed { freed })
}

/// A worktree in a repository's `.claude/worktrees` that is a link to the folder it really is in,
/// on another volume or anywhere else.
struct Linked {
    link: PathBuf,
    target: PathBuf,
}

impl Linked {
    /// The link in a `.claude/worktrees` folder that `dir` is, or lies inside of.
    fn holding(dir: &Path) -> Option<Linked> {
        dir.ancestors().find_map(|link| {
            let parent = link.parent().filter(|parent| parent.ends_with(".claude/worktrees"))?;
            let target = std::fs::read_link(link).ok()?;
            Some(Linked { link: link.to_path_buf(), target: parent.join(target) })
        })
    }

    /// The main checkout whose `.claude/worktrees` holds the link.
    fn repository(&self) -> Option<&Path> {
        self.link.parent()?.parent()?.parent()
    }

    /// The folder the link points to cannot be reached: not even the folder that holds it exists,
    /// as when its volume is not mounted.
    fn unreachable(&self) -> bool {
        !self.target.parent().is_some_and(Path::is_dir)
    }

    fn unavailable(&self) -> String {
        format!("{} is a link to {}, which cannot be reached now", self.link.display(), self.target.display())
    }
}

/// Why `dir` cannot be reached now, when it is a worktree of `.claude/worktrees` that is a link to
/// a folder out of reach, as on a volume that is not mounted.
pub fn unreachable_link(dir: &Path) -> Option<String> {
    Linked::holding(dir).filter(|linked| !linked.target.exists() && linked.unreachable()).map(|linked| linked.unavailable())
}

/// Deletes a worktree of `.claude/worktrees` that is a link: the folder it points to, which must be
/// a linked worktree of the same repository, git's record of it, and then the link. While the
/// folder cannot be reached, everything stays as it is.
async fn release_linked(linked: Linked, named: &impl Fn(&Path) -> bool, give_up: bool, remove: bool) -> Result<TaskWorktree, String> {
    if !named(&linked.link) {
        return Ok(TaskWorktree::NotAlondras);
    }
    let Ok(target) = linked.target.canonicalize() else {
        return release_gone_link(&linked, remove).await;
    };
    if empty_folder(&target) {
        if remove {
            remove_empty_folder(&target)?;
            remove_link(&linked.link)?;
        }
        return Ok(TaskWorktree::Removed { freed: 0 });
    }
    if !worktree_of_repository(&target, linked.repository()).await? {
        return Ok(TaskWorktree::NotAlondras);
    }
    if !give_up && let Some(left) = unsaved(&target).await? {
        return Ok(TaskWorktree::Unsaved(left));
    }
    if !remove {
        return Ok(TaskWorktree::Removed { freed: 0 });
    }
    let trash = beside(&target).ok_or_else(|| format!("{} has no folder name", target.display()))?;
    set_aside(&target, &trash).await?;
    let freed = empty_trash(target, trash).await?;
    remove_link(&linked.link)?;
    Ok(TaskWorktree::Removed { freed })
}

/// A link whose folder is not there. Where the folder was can be reached, so it is gone: what a
/// deletion cut halfway set aside goes, then git's record of it and the link.
async fn release_gone_link(linked: &Linked, remove: bool) -> Result<TaskWorktree, String> {
    if linked.unreachable() {
        return Ok(TaskWorktree::Unavailable(linked.unavailable()));
    }
    if !remove {
        return Ok(TaskWorktree::Removed { freed: 0 });
    }
    if let Some(trash) = beside(&linked.target).filter(|trash| trash.exists()) {
        empty_trash(linked.target.clone(), trash).await?;
    }
    if let Some(repository) = linked.repository() {
        let common = git(repository, &["rev-parse", "--path-format=absolute", "--git-common-dir"]).await
            .map_or_else(|| repository.join(".git"), PathBuf::from);
        forget_missing(&common, &[&linked.link, &linked.target])
            .map_err(|e| format!("could not delete git's record of {}: {e}", linked.link.display()))?;
    }
    remove_link(&linked.link)?;
    Ok(TaskWorktree::Removed { freed: 0 })
}

/// A folder with nothing in it: what a worktree leaves when git removes it through a link or
/// something else keeps the folder, so there is nothing left to lose.
fn empty_folder(dir: &Path) -> bool {
    dir.is_dir() && std::fs::read_dir(dir).is_ok_and(|mut entries| entries.next().is_none())
}

/// A folder where Alondra keeps task worktrees: `.claude/worktrees` of a repository, or its
/// recorded storage folder.
pub(crate) fn kept_for_worktrees(dir: &Path) -> bool {
    dir.parent().is_some_and(|parent| parent.ends_with(".claude/worktrees")) || crate::worktrees_root::repository(dir).is_some()
}

fn remove_empty_folder(dir: &Path) -> Result<(), String> {
    match std::fs::remove_dir(dir) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("could not delete the empty folder {}: {e}", dir.display())),
        _ => Ok(()),
    }
}

fn remove_link(link: &Path) -> Result<(), String> {
    match std::fs::remove_file(link) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("could not delete the link {}: {e}", link.display())),
        _ => Ok(()),
    }
}

/// `dir` is the top of a linked worktree whose main checkout is `repository`.
async fn worktree_of_repository(dir: &Path, repository: Option<&Path>) -> Result<bool, String> {
    let Some(repository) = repository else { return Ok(false) };
    let (Some(top), Some(common)) = (
        ask_git(dir, &["rev-parse", "--path-format=absolute", "--show-toplevel"]).await?,
        ask_git(dir, &["rev-parse", "--path-format=absolute", "--git-common-dir"]).await?,
    ) else { return Ok(false) };
    let same = |a: &Path, b: &Path| matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b);
    Ok(dir.join(".git").is_file() && same(Path::new(&top), dir) && same(Path::new(&common), &repository.join(".git")))
}

/// Why git keeps the worktree of the open task `task` locked.
pub fn lock_reason(task: &str) -> String {
    format!("Alondra task {task} is open")
}

/// Whether `reason`, the one git keeps for a locked worktree, is the lock Alondra puts on the
/// worktree of an open task.
pub fn locked_by_alondra(reason: &str) -> bool {
    let reason = reason.trim();
    reason.starts_with("Alondra task ") && reason.ends_with(" is open")
}

/// Locks the worktree at `dir` for the open task `task`, so a cleanup tool cannot remove it from
/// under the task. A worktree that is locked already stays as it is.
pub async fn lock(dir: &Path, task: &str) {
    if !dir.join(".git").is_file() {
        return;
    }
    let reason = lock_reason(task);
    if git(dir, &["worktree", "lock", "--reason", &reason, "."]).await.is_none() && lock_reason_of(dir).is_none() {
        log!("could not lock the worktree {} of {task}", dir.display());
    }
}

/// Unlocks the worktree at `dir` when Alondra locked it: it goes on, or is removed, and is not the
/// task's any more. A lock someone else put stays.
pub async fn unlock(dir: &Path) {
    let Some(reason) = lock_reason_of(dir) else { return };
    if locked_by_alondra(&reason) && git(dir, &["worktree", "unlock", "."]).await.is_none() {
        log!("could not unlock the worktree {}", dir.display());
    }
}

/// Whether a program other than Alondra locked the worktree at `dir`.
pub fn locked_by_another(dir: &Path) -> bool {
    lock_reason_of(dir).is_some_and(|reason| !locked_by_alondra(&reason))
}

/// The reason git keeps for the worktree at `dir`, when it is locked.
fn lock_reason_of(dir: &Path) -> Option<String> {
    std::fs::read_to_string(git_admin_dir(dir)?.join("locked")).ok()
}

/// Forgets git's record of the worktree whose `.git` was in one of `places` and is gone. `git
/// worktree prune` would forget every such record of the repository, also those of worktrees on a
/// volume that is not mounted now; this one forgets only that worktree's, and never a locked one
/// unless Alondra locked it for a task.
pub(crate) fn forget_missing(common: &Path, places: &[&Path]) -> std::io::Result<()> {
    let records = match std::fs::read_dir(common.join("worktrees")) {
        Ok(records) => records,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    let wanted: Vec<PathBuf> = places.iter().map(|place| settled(&place.join(".git"))).collect();
    for record in records {
        let admin = record?.path();
        if std::fs::read_to_string(admin.join("locked")).is_ok_and(|reason| !locked_by_alondra(&reason)) {
            continue;
        }
        let Ok(gitdir) = std::fs::read_to_string(admin.join("gitdir")) else { continue };
        let pointed = admin.join(gitdir.trim());
        if std::fs::symlink_metadata(&pointed).is_err() && wanted.contains(&settled(&pointed)) {
            remove_tree(&admin)?;
        }
    }
    Ok(())
}

/// `path` with the part of it that exists resolved, as git writes the paths of its records, and
/// the rest as it is.
pub(crate) fn settled(path: &Path) -> PathBuf {
    let path = lexical(path);
    path.ancestors()
        .find_map(|known| Some(known.canonicalize().ok()?.join(path.strip_prefix(known).ok()?)))
        .unwrap_or(path)
}

/// `path` with its `.` and `..` folded away by name, without asking the disk.
fn lexical(path: &Path) -> PathBuf {
    let mut folded = PathBuf::new();
    for part in path.components() {
        match part {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                folded.pop();
            }
            part => folded.push(part),
        }
    }
    folded
}

/// The root of `dir` when it is a managed linked worktree that `named` accepts.
async fn alondras_top(dir: &Path, named: &impl Fn(&Path) -> bool) -> Result<Option<PathBuf>, String> {
    let Some(top) = ask_git(dir, &["rev-parse", "--path-format=absolute", "--show-toplevel"]).await?.map(PathBuf::from) else {
        return Ok(None);
    };
    let legacy = top.parent().is_some_and(|parent| parent.ends_with(".claude/worktrees"));
    let configured = match crate::worktrees_root::repository(&top) {
        Some(repository) => worktree_of_repository(&top, Some(&repository)).await?,
        None => false,
    };
    Ok((top.join(".git").is_file() && named(&top) && (legacy || configured)).then_some(top))
}

/// How many files a worktree Alondra made holds that no commit has; `None` when `dir` is gone or
/// is not such a worktree.
pub async fn uncommitted_files_of_alondras_worktree(dir: &Path) -> Result<Option<usize>, String> {
    if let Some(linked) = Linked::holding(dir) {
        return match linked.target.canonicalize() {
            Ok(target) if worktree_of_repository(&target, linked.repository()).await? => uncommitted_files(&target).await.map(Some),
            Err(_) if linked.unreachable() => Err(linked.unavailable()),
            _ => Ok(None),
        };
    }
    if !dir.exists() {
        return Ok(None);
    }
    match alondras_top(dir, &|_: &Path| true).await? {
        Some(top) => uncommitted_files(&top).await.map(Some),
        None => Ok(None),
    }
}

/// Where a worktree is moved before it is deleted, beside it: in one rename it is either whole,
/// with its git metadata, or set aside to go, so a deletion cut halfway is finished on the next
/// try instead of leaving a folder git no longer knows.
fn trash_of(top: &Path) -> Option<PathBuf> {
    (top.parent().is_some_and(|parent| parent.ends_with(".claude/worktrees")) || crate::worktrees_root::repository(top).is_some()).then(|| beside(top)).flatten()
}

fn beside(top: &Path) -> Option<PathBuf> {
    let name = top.file_name()?.to_str()?;
    Some(top.parent()?.join(format!(".{name}.removing")))
}

/// Moves the worktree at `top` to `trash`, once what an earlier deletion could not finish there goes.
async fn set_aside(top: &Path, trash: &Path) -> Result<(), String> {
    let left = trash.to_path_buf();
    alondra_core::clock::spawn_blocking(move || remove_tree(&left)).await.unwrap_or_else(|e| Err(std::io::Error::other(e.to_string())))
        .map_err(|e| format!("could not delete what an earlier deletion of {} left: {e}", top.display()))?;
    unlock(top).await;
    std::fs::rename(top, trash).map_err(|e| format!("could not set {} aside to delete it: {e}", top.display()))
}

/// Deletes the worktree that was at `top`, already moved to `trash`: git's record of it, then
/// its files, whose space on disk it returns.
async fn empty_trash(top: PathBuf, trash: PathBuf) -> Result<u64, String> {
    let shown = top.display().to_string();
    let emptied = alondra_core::clock::spawn_blocking(move || {
        let failed = |what: &str, e: std::io::Error| format!("could not delete {what} of {}: {e}", top.display());
        if let Some(admin) = git_admin_dir(&trash) {
            remove_tree(&admin).map_err(|e| failed("git's record", e))?;
        }
        remove_tree(&trash).map_err(|e| failed("the files", e))
    })
    .await
    .unwrap_or_else(|e| Err(format!("the deletion of {shown} stopped: {e}")));
    if let Err(why) = &emptied {
        log!("{why}");
    }
    emptied
}

/// `<common>/worktrees/<id>`, which the worktree's `.git` file names.
fn git_admin_dir(worktree: &Path) -> Option<PathBuf> {
    let link = std::fs::read_to_string(worktree.join(".git")).ok()?;
    let admin = PathBuf::from(link.trim().strip_prefix("gitdir:")?.trim());
    (admin.is_absolute() && admin.parent().is_some_and(|parent| parent.ends_with("worktrees")) && admin.exists()).then_some(admin)
}

/// When git made the linked worktree at `dir`: when the folder of its record was, which stays the
/// same folder for as long as git knows the worktree.
pub fn made_at(dir: &Path) -> Option<alondra_core::model::Millis> {
    if std::fs::symlink_metadata(dir).ok()?.file_type().is_symlink() {
        return None;
    }
    let made = std::fs::metadata(git_admin_dir(dir)?).ok()?.created().ok()?;
    made.duration_since(std::time::UNIX_EPOCH).ok()?.as_millis().try_into().ok()
}

/// Deletes `path` and everything under it, also folders made read-only, as Bazel makes its
/// outputs. Links are deleted, never followed. Returns the space it gave back to the disk.
pub(crate) fn remove_tree(path: &Path) -> std::io::Result<u64> {
    use std::os::unix::fs::PermissionsExt;
    let meta = match std::fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        Err(e) => return Err(e),
    };
    let mut freed = crate::disk::freed_by_deleting(path, &meta);
    if !meta.is_dir() {
        return std::fs::remove_file(path).map(|()| freed);
    }
    if meta.permissions().mode() & 0o700 != 0o700 {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(meta.permissions().mode() | 0o700))?;
    }
    for entry in std::fs::read_dir(path)? {
        freed += remove_tree(&entry?.path())?;
    }
    std::fs::remove_dir(path).map(|()| freed)
}

/// The work `top` holds that no remote has: uncommitted files and commits not pushed that no
/// [`LocalHome`] keeps.
pub async fn unsaved(top: &Path) -> Result<Option<String>, String> {
    let status = git(top, &["status", "--porcelain", "--untracked-files=all"]).await;
    let unpushed = unpushed_commits(top).await;
    let (Some(status), Some(unpushed)) = (status, unpushed) else {
        return Err(format!("git could not tell whether {} holds work not saved", top.display()));
    };
    let changed = status.lines().filter(|line| !line.trim().is_empty()).count();
    let mut parts = vec![];
    if changed > 0 {
        parts.push(format!("{changed} uncommitted file(s)"));
    }
    if unpushed > 0 {
        parts.push(format!("{unpushed} commit(s) not pushed"));
    }
    Ok((!parts.is_empty()).then(|| format!("{} in {}", parts.join(" and "), top.display())))
}

/// The worktrees git lists for the repository whose checkout is `repository`; the first one it
/// lists is the main checkout.
pub async fn list(repository: &Path) -> Result<Vec<Listed>, String> {
    let listed = git(repository, &["worktree", "list", "--porcelain"]).await
        .ok_or_else(|| format!("git could not list the worktrees of {}", repository.display()))?;
    Ok(listed.split("\n\n").enumerate().filter_map(|(at, record)| {
        let field = |name: &str| record.lines().find_map(|line| line.strip_prefix(name));
        let locked_by_someone_else = field("locked").is_some_and(|reason| !locked_by_alondra(reason));
        Some(Listed {
            locked: field("locked").is_some(),
            path: PathBuf::from(field("worktree ")?),
            branch: field("branch refs/heads/").map(str::to_owned),
            main: at == 0 || locked_by_someone_else || record.lines().any(|line| line == "bare"),
        })
    }).collect())
}

/// What `top` holds that is nowhere else; a commit that is, or comes before, one of `saved` is saved.
pub async fn held(top: &Path, saved: &[String]) -> Result<Held, String> {
    let files = uncommitted_files(top).await?;
    let unreadable = || format!("git could not tell whether {} holds commits not pushed", top.display());
    let mut commits = unpushed_commits(top).await.ok_or_else(unreadable)?;
    if commits > 0 {
        let mut known = vec![];
        for head in saved {
            if git(top, &["cat-file", "-e", &format!("{head}^{{commit}}")]).await.is_some() {
                known.push(head.as_str());
            }
        }
        if !known.is_empty() {
            let mut args = vec!["rev-list", "--count", "HEAD", "--not", "--remotes"];
            args.extend(known);
            commits = git(top, &args).await.and_then(|count| count.parse().ok()).ok_or_else(unreadable)?;
        }
    }
    Ok(Held { files, commits })
}

/// Deletes the linked worktree at `top`, wherever it is: a main checkout, or a folder that is not
/// the top of a worktree, is never deleted.
pub async fn remove_linked(top: &Path) -> Result<TaskWorktree, String> {
    if !top.exists() {
        return Ok(TaskWorktree::Absent);
    }
    let named = ask_git(top, &["rev-parse", "--path-format=absolute", "--show-toplevel"]).await?.map(PathBuf::from);
    let same = named.is_some_and(|named| matches!((named.canonicalize(), top.canonicalize()), (Ok(a), Ok(b)) if a == b));
    if !same || !top.join(".git").is_file() || git_admin_dir(top).is_none() {
        return Ok(TaskWorktree::NotAlondras);
    }
    let trash = beside(top).ok_or_else(|| format!("{} has no folder name", top.display()))?;
    set_aside(top, &trash).await?;
    let freed = empty_trash(top.to_path_buf(), trash).await?;
    Ok(TaskWorktree::Removed { freed })
}

/// The work of its own the worktree at `top` holds: files no commit has, and commits that neither
/// a remote nor the default branch has, in it or in a worktree nested inside it. A detached HEAD
/// counts as one, since no branch would bring the folder back. Reads only what git already has:
/// nothing is fetched.
pub async fn own_work(top: &Path) -> Result<Held, String> {
    let mut held = own_work_in(top).await?;
    for nested in nested_worktrees(top).await? {
        let inside = own_work_in(&nested).await?;
        held.files += inside.files;
        held.commits += inside.commits;
    }
    Ok(held)
}

async fn own_work_in(top: &Path) -> Result<Held, String> {
    let files = uncommitted_files(top).await?;
    let base = own_base(top).await.ok_or_else(|| format!("git could not tell which branch {} starts from", top.display()))?;
    let commits: usize = git(top, &["rev-list", "--count", "HEAD", "--not", "--remotes", &base]).await.and_then(|count| count.parse().ok())
        .ok_or_else(|| format!("git could not count the commits of {} over {base}", top.display()))?;
    let detached = branch_in(top).await.is_none();
    Ok(Held { files, commits: commits.max(usize::from(detached)) })
}

/// The worktrees of the same repository whose folder is inside `top`, which would go with it.
async fn nested_worktrees(top: &Path) -> Result<Vec<PathBuf>, String> {
    let listed = list(top).await?;
    let outer = top.canonicalize().map_err(|why| format!("could not resolve {}: {why}", top.display()))?;
    Ok(listed.into_iter().filter_map(|listed| listed.path.canonicalize().ok())
        .filter(|path| *path != outer && path.starts_with(&outer)).collect())
}

/// The branch the work of a worktree is counted from: its remote's default branch as git last
/// fetched it, or the local default branch of a repository with no remote.
async fn own_base(top: &Path) -> Option<String> {
    if git(top, &["remote"]).await?.is_empty() {
        return local_default_branch(top).await.map(|name| format!("refs/heads/{name}"));
    }
    if let Some(head) = git(top, &["symbolic-ref", "refs/remotes/origin/HEAD"]).await {
        return Some(head);
    }
    for name in ["main", "master"] {
        let reference = format!("refs/remotes/origin/{name}");
        if git(top, &["rev-parse", "--verify", "--quiet", &reference]).await.is_some() {
            return Some(reference);
        }
    }
    None
}

/// The files of `top` that no commit has: changed, staged or not tracked by git.
pub async fn uncommitted_files(top: &Path) -> Result<usize, String> {
    let status = git(top, &["status", "--porcelain", "--untracked-files=all"]).await
        .ok_or_else(|| format!("git could not tell whether {} has unsaved changes", top.display()))?;
    Ok(status.lines().filter(|line| !line.trim().is_empty()).count())
}

/// Whether `branch` was made with the worktree at `dir`: `worktree-<folder>`, or `worktree-<name>`
/// for a subagent's `<task>--<name>` in a worktrees folder.
fn made_with(dir: &Path, branch: &str) -> bool {
    let (Some(folder), Some(name)) = (dir.file_name().and_then(|name| name.to_str()), branch.strip_prefix("worktree-")) else { return false };
    name == folder || (folder.ends_with(&format!("--{name}")) && crate::worktrees_root::stored(dir).is_some())
}

/// Deletes a worktree Alondra made as it is, whatever it holds: the caller has the user's word or
/// knows it holds no unsaved files. With `keep_branch` false the branch Claude Code made for it goes too, unless it
/// holds commits that neither a remote nor the default branch has.
pub async fn discard_worktree(dir: &Path, keep_branch: bool) -> Result<TaskWorktree, String> {
    let branch = branch_in(dir).await.filter(|branch| made_with(dir, branch));
    let repository = git(dir, &["rev-parse", "--path-format=absolute", "--git-common-dir"]).await
        .and_then(|common| PathBuf::from(common).parent().map(Path::to_path_buf));
    let released = release(dir, |_| true, true, true).await?;
    if let (TaskWorktree::Removed { .. }, false, Some(branch), Some(repository)) = (&released, keep_branch, branch, repository) {
        delete_saved_branch(&repository, &branch).await;
    }
    Ok(released)
}

/// Deletes a finished task's worktree like `release_task_worktree` (only the one named `slug`) or, with
/// no slug, like `release_recorded_worktree`, and with it the branch `worktree-<name>` Claude Code made
/// for it when that branch has nothing left to keep: its pull request merged, or no commit of its own.
pub async fn release_finished_worktree(dir: &Path, slug: Option<&str>, give_up: bool, pr_merged: bool) -> Result<TaskWorktree, String> {
    let branch = branch_in(dir).await.filter(|branch| made_with(dir, branch));
    let repository = git(dir, &["rev-parse", "--path-format=absolute", "--git-common-dir"]).await
        .and_then(|common| PathBuf::from(common).parent().map(Path::to_path_buf));
    let released = match slug {
        Some(slug) => release_task_worktree(dir, slug, true).await?,
        None => release_recorded_worktree(dir, give_up).await?,
    };
    if let (TaskWorktree::Removed { .. }, Some(branch), Some(repository)) = (&released, branch, repository) {
        delete_finished_branch(&repository, &branch, pr_merged).await;
    }
    Ok(released)
}

/// What git says about a branch before it is deleted.
struct BranchFacts {
    /// Its tip is, or is an ancestor of, the tip of its own branch on a remote, read from that remote now.
    on_its_remote: bool,
    in_default: bool,
}

fn branch_is_expendable(facts: &BranchFacts, pr_merged: bool) -> bool {
    facts.in_default || (pr_merged && facts.on_its_remote)
}

fn saved_branch_is_expendable(facts: &BranchFacts) -> bool {
    facts.on_its_remote || facts.in_default
}

async fn branch_facts(repository: &Path, branch: &str) -> BranchFacts {
    let in_default = match local_default_branch(repository).await {
        Some(default) => git(repository, &["merge-base", "--is-ancestor", branch, &format!("refs/heads/{default}")]).await.is_some(),
        None => false,
    };
    BranchFacts { on_its_remote: !in_default && is_on_its_remote(repository, branch).await, in_default }
}

async fn is_on_its_remote(repository: &Path, branch: &str) -> bool {
    let Some(remotes) = git(repository, &["remote"]).await else { return false };
    for remote in remotes.lines().filter(|remote| !remote.is_empty()) {
        let fetched = Command::new("git")
            .arg("-C").arg(repository)
            .args(["fetch", "--quiet", remote, &format!("refs/heads/{branch}")])
            .env("GIT_TERMINAL_PROMPT", "0")
            .kill_on_drop(true)
            .output().await
            .is_ok_and(|out| out.status.success());
        if fetched && git(repository, &["merge-base", "--is-ancestor", branch, "FETCH_HEAD"]).await.is_some() {
            return true;
        }
    }
    false
}

async fn delete_finished_branch(repository: &Path, branch: &str, pr_merged: bool) {
    let facts = branch_facts(repository, branch).await;
    delete_unless_it_holds_something(repository, branch, branch_is_expendable(&facts, pr_merged)).await;
}

async fn delete_saved_branch(repository: &Path, branch: &str) {
    let facts = branch_facts(repository, branch).await;
    delete_unless_it_holds_something(repository, branch, saved_branch_is_expendable(&facts)).await;
}

async fn delete_unless_it_holds_something(repository: &Path, branch: &str, expendable: bool) {
    if !expendable {
        log!("keeping the branch {branch}: it holds commits that no remote or default branch has");
        return;
    }
    if git(repository, &["branch", "-D", branch]).await.is_none() {
        log!("could not delete the branch {branch} of {}", repository.display());
    }
}

#[cfg(test)]
pub mod testing {
    use std::path::{Path, PathBuf};

    pub fn git(dir: &Path, args: &[&str]) {
        let out = std::process::Command::new("git").arg("-C").arg(dir).args(args).output().unwrap();
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    }

    /// A repository under `root` with no remote, and the worktree Alondra makes for the task whose
    /// slug is `slug`, with no commit of its own yet.
    pub fn remoteless_task_worktree(root: &Path, slug: &str) -> PathBuf {
        std::fs::create_dir_all(root).unwrap();
        git(root, &["init", "-q", "repo"]);
        let repo = root.join("repo");
        git(&repo, &["config", "user.email", "test@example.invalid"]);
        git(&repo, &["config", "user.name", "Test"]);
        git(&repo, &["commit", "-q", "--allow-empty", "-m", "base"]);
        let dir = repo.join(".claude/worktrees").join(slug);
        git(&repo, &["worktree", "add", "-q", "-b", &format!("worktree-{slug}"), dir.to_str().unwrap()]);
        dir
    }

    /// A repository under `root` with a remote, and the worktree Alondra makes for the task whose
    /// slug is `slug`, its branch pushed: what a task leaves once its PR is up.
    pub fn task_worktree(root: &Path, slug: &str) -> PathBuf {
        std::fs::create_dir_all(root).unwrap();
        git(root, &["init", "-q", "--bare", "remote.git"]);
        git(root, &["init", "-q", "repo"]);
        let repo = root.join("repo");
        git(&repo, &["config", "user.email", "test@example.invalid"]);
        git(&repo, &["config", "user.name", "Test"]);
        git(&repo, &["commit", "-q", "--allow-empty", "-m", "base"]);
        git(&repo, &["remote", "add", "origin", root.join("remote.git").to_str().unwrap()]);
        let dir = repo.join(".claude/worktrees").join(slug);
        let branch = format!("worktree-{slug}");
        git(&repo, &["worktree", "add", "-q", "-b", &branch, dir.to_str().unwrap()]);
        git(&dir, &["commit", "-q", "--allow-empty", "-m", "work"]);
        git(&dir, &["push", "-q", "origin", &branch]);
        dir
    }

    /// The task's worktree moved by hand into `volume` and left as a link in its place: the link
    /// and the folder it points to.
    pub fn linked_task_worktree(root: &Path, slug: &str, volume: &Path) -> (PathBuf, PathBuf) {
        let link = task_worktree(root, slug);
        std::fs::create_dir_all(volume).unwrap();
        let moved = volume.canonicalize().unwrap().join(slug);
        std::fs::rename(&link, &moved).unwrap();
        std::os::unix::fs::symlink(&moved, &link).unwrap();
        (link, moved)
    }
}

#[cfg(test)]
mod tests {
    use alondra_domain_rules::Apply as _;
    use super::*;

    fn run(dir: &Path, args: &[&str]) {
        let out = std::process::Command::new("git").arg("-C").arg(dir).args(args).output().unwrap();
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    }

    #[tokio::test]
    async fn a_git_that_cannot_be_launched_never_reads_as_a_folder_that_is_not_alondras() {
        let root = tempfile::tempdir().unwrap();
        let dir = testing::task_worktree(root.path(), "t-a");
        let protected = Protected { home: root.path().join("home"), projects_root: root.path().join("projects") };
        GIT_PROGRAM.set("/nonexistent/git");
        let count = uncommitted_files_of_alondras_worktree(&dir).await;
        let released = release_recorded_worktree(&dir, false).await;
        let linked = remove_linked(&dir).await;
        let taken = registrable(&dir, &protected);
        GIT_PROGRAM.set("git");
        assert!(count.is_err(), "{count:?}");
        assert!(released.is_err(), "{released:?}");
        assert!(linked.is_err(), "{linked:?}");
        assert!(matches!(taken, Err(Unregistrable::GitUnavailable(_))), "{taken:?}");
        assert!(matches!(release_recorded_worktree(&dir, false).await, Ok(TaskWorktree::Removed { .. })), "once git runs again it goes");
    }

    /// A worktree where `git status` takes `seconds`: git asks a file-system monitor command that
    /// sleeps before it answers. It is a shell line, not a script written for the test, which a
    /// concurrent fork can keep from executing ("Text file busy").
    fn slow_status(root: &Path, seconds: u32) -> PathBuf {
        let dir = testing::task_worktree(&root.join("repositories"), "slow");
        run(&dir, &["config", "core.fsmonitor", &format!("/usr/bin/python3 -c 'import time; time.sleep({seconds})'; exit 1 #")]);
        dir
    }

    #[test]
    fn the_worktree_state_names_its_branch_what_is_uncommitted_and_its_last_commits() {
        let dir = crate::test_support::Directory::new();
        std::fs::create_dir_all(&dir).unwrap();
        run(&dir, &["init", "-q", "-b", "work"]);
        run(&dir, &["-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false", "commit", "-q", "--allow-empty", "-m", "Half the fix"]);
        std::fs::write(dir.join("left.txt"), "x").unwrap();
        let state = summary(&dir);
        assert!(state.contains("branch work"), "{state}");
        assert!(state.contains("1 uncommitted:\n?? left.txt"), "{state}");
        assert!(state.contains("Half the fix"), "{state}");
    }

    #[test]
    fn a_folder_that_is_not_a_worktree_says_so() {
        let dir = crate::test_support::Directory::new();
        std::fs::create_dir_all(&dir).unwrap();
        assert!(summary(&dir).ends_with("(not a readable git worktree)"));
    }

    #[tokio::test]
    async fn a_final_check_git_does_not_finish_in_time_is_refused_saying_so_never_taken_as_clean() {
        let root = crate::test_support::Directory::new();
        let dir = slow_status(&root, 2);
        let pr = [DeliveryTarget::PullRequest { pr_id: "pr".into(), head: String::new() }];

        let refused = final_refusal_within(&DomainState::new("e"), &dir, &TaskId::from("t"), &pr, Duration::from_millis(100)).await;

        let refused = refused.expect("a check git did not finish is refused");
        assert_eq!(refused.code, "worktree_check_timed_out", "{}", refused.message);
        assert!(refused.message.contains("same interaction_id"), "{}", refused.message);
        assert_eq!(final_refusal_within(&DomainState::new("e"), &dir, &TaskId::from("t"), &pr, CHECK_LIMIT).await, None,
            "the same worktree is clean once git has the time it needs");
    }

    /// The node that replaced another one was launched in that one's worktree, which Claude Code
    /// records only on the old session's job: the successor's own launch folder names it.
    #[tokio::test]
    async fn a_node_launched_in_an_inherited_worktree_keeps_its_protections() {
        let scratch_directory = crate::test_support::Directory::new();
        let root = scratch_directory.parent().unwrap().join(format!("alondra-inherited-{}-{}", std::process::id(), alondra_core::now_millis()));
        std::fs::create_dir_all(&root).unwrap();
        run(&root, &["init", "-q", "repo"]);
        let repo = root.join("repo");
        run(&repo, &["config", "user.email", "test@example.invalid"]);
        run(&repo, &["config", "user.name", "Test"]);
        run(&repo, &["commit", "-q", "--allow-empty", "-m", "base"]);
        let wt = repo.join(".claude/worktrees/t-cards-3");
        run(&repo, &["worktree", "add", "-q", "-b", "worktree-t-cards-3", wt.to_str().unwrap()]);
        let home = root.join("claude");
        let job = |short: &str, cwd: &Path| {
            std::fs::create_dir_all(home.join("jobs").join(short)).unwrap();
            std::fs::write(home.join("jobs").join(short).join("state.json"),
                serde_json::json!({"state": "working", "cwd": cwd.to_str().unwrap()}).to_string()).unwrap();
        };
        job("succ0000", &wt);
        job("main0000", &repo);
        let successor = "succ0000-0000-4000-8000-000000000000";
        assert_eq!(worktree_in(&home, successor).as_deref(), Some(wt.as_path()));
        assert_eq!(worktree_in(&home, "main0000-0000-4000-8000-000000000000"), None, "a main checkout is nobody's worktree");

        std::fs::write(wt.join("tokens.swift"), b"let accent = 1").unwrap();
        let dir = worktree_in(&home, successor).unwrap();
        let state = DomainState::new("e");
        let refused = final_refusal_in(&state, &dir, &TaskId::from("t"), &[]).await.unwrap();
        assert_eq!(refused.code, "worktree_not_clean", "a final result with an uncommitted file is refused: {}", refused.message);
        assert!(refused.message.contains("tokens.swift"), "{}", refused.message);
        assert!(leftovers_in(&dir).await.is_some_and(|left| left.contains("1 uncommitted file(s)")), "closing it keeps the work");
        std::fs::remove_dir_all(root).unwrap();
    }

    /// A node of the Agent SDK has no `claude --bg` job: its final delivery is checked in the
    /// worktree its task recorded as its own.
    #[tokio::test]
    async fn an_sdk_final_delivery_with_a_dirty_worktree_is_refused() {
        use alondra_domain_model::{Actor, Command, CommandEnvelope, LaunchPlan, PROTOCOL_VERSION, WorktreeOrigin};
        let root = crate::test_support::Directory::new();
        let dir = testing::task_worktree(&root, "t");
        let mut state = DomainState::new("e");
        let mut run = |actor: Actor, command: Command| {
            let envelope = CommandEnvelope { protocol_version: PROTOCOL_VERSION, data_epoch: state.data_epoch.clone(),
                command_id: format!("c-{}", state.revision).into(), expected_revision: state.revision, command };
            state.execute(&actor, &envelope).unwrap();
        };
        run(Actor::User { user_id: "u".into() }, Command::CreateRequest { request_id: "r".into(), body: "Work".into(), auto_merge: false, maintenance: false, message: false });
        run(Actor::Orchestrator { generation: 0 }, Command::CreateTask { priority: Default::default(), plan_items: None, continues: None, task_id: "t".into(), request_id: "r".into(),
            title: "Task".into(), agent_id: None, review_prs: false, dependencies: Default::default(), stack: None, launch: Some(LaunchPlan::new("node", "/tmp")) });
        run(Actor::System, Command::RecordTaskWorktree { task_id: "t".into(), path: dir.to_str().unwrap().into(), origin: WorktreeOrigin::Task, branch: None });
        let session = "sdk-0123abcd";
        let claude_home = crate::test_support::Directory::new();
        assert_eq!(worktree_of(&claude_home, session), None, "an SDK node has no job");
        assert_eq!(final_refusal(&claude_home, &state, session, &TaskId::from("t"), &[], CHECK_LIMIT).await.map(|refusal| refusal.code), None, "clean and pushed");
        std::fs::write(dir.join("tokens.swift"), b"let accent = 1").unwrap();
        let refused = final_refusal(&claude_home, &state, session, &TaskId::from("t"), &[], CHECK_LIMIT).await.expect("a dirty worktree is refused");
        assert_eq!(refused.code, "worktree_not_clean", "{}", refused.message);
        assert!(refused.message.contains("tokens.swift"), "{}", refused.message);
    }

    #[tokio::test]
    async fn a_final_delivery_needs_the_work_pushed_and_on_the_default_branch_or_in_the_tasks_pr() {
        let scratch_directory = crate::test_support::Directory::new();
        let root = scratch_directory.parent().unwrap().join(format!("alondra-final-{}-{}", std::process::id(), alondra_core::now_millis()));
        let (remote, clone) = (root.join("remote.git"), root.join("clone"));
        std::fs::create_dir_all(&root).unwrap();
        run(&root, &["init", "-q", "--bare", "-b", "main", remote.to_str().unwrap()]);
        run(&root, &["clone", "-q", remote.to_str().unwrap(), clone.to_str().unwrap()]);
        for args in [&["config", "user.email", "t@t"][..], &["config", "user.name", "t"], &["commit", "-q", "--allow-empty", "-m", "base"], &["push", "-q", "origin", "HEAD:main"]] {
            run(&clone, args);
        }
        run(&clone, &["remote", "set-head", "origin", "main"]);
        let state = DomainState::new("epoch");
        let task = TaskId::from("t");
        let text = [DeliveryTarget::Text { text: "Report".into() }];
        let pr = [DeliveryTarget::PullRequest { pr_id: "pr".into(), head: "h".into() }];
        let code = |refusal: Option<DomainError>| refusal.map(|error| (error.code, error.message));
        assert_eq!(code(final_refusal_in(&state, &clone, &task, &text).await), None, "nothing left, nothing to merge");

        std::fs::create_dir(clone.join("out")).unwrap();
        std::fs::write(clone.join("out/notes.txt"), "draft").unwrap();
        let (refused, message) = code(final_refusal_in(&state, &clone, &task, &pr).await).unwrap();
        assert_eq!(refused, "worktree_not_clean");
        assert!(message.contains("files git does not track: `out/notes.txt`") && message.contains("or delete it"), "{message}");
        std::fs::rename(clone.join("out/notes.txt"), clone.join("notes.txt")).unwrap();

        run(&clone, &["checkout", "-q", "-b", "feature"]);
        run(&clone, &["add", "notes.txt"]);
        run(&clone, &["commit", "-q", "-m", "work"]);
        let (refused, message) = code(final_refusal_in(&state, &clone, &task, &pr).await).unwrap();
        assert_eq!(refused, "worktree_not_clean");
        assert!(message.contains("1 commit(s) not pushed"), "{message}");

        run(&clone, &["push", "-q", "origin", "feature"]);
        assert_eq!(code(final_refusal_in(&state, &clone, &task, &pr).await), None, "pushed and delivered in its PR");
        let (refused, message) = code(final_refusal_in(&state, &clone, &task, &text).await).unwrap();
        assert_eq!(refused, "work_not_delivered");
        assert!(message.contains("is not on origin/main") && message.contains("register_pr"), "{message}");

        run(&clone, &["remote", "set-url", "origin", root.join("gone.git").to_str().unwrap()]);
        run(&clone, &["remote", "set-head", "origin", "-d"]);
        assert_eq!(code(final_refusal_in(&state, &clone, &task, &text).await), None,
            "when it cannot be told where the default branch is, the result is taken");
        std::fs::remove_dir_all(root).unwrap();
    }

    /// A repository under `root` with no remote, and the worktree of task `t` with one commit of
    /// its own on its branch.
    fn worktree_without_remote(root: &Path) -> PathBuf {
        let repo = root.join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        for args in [&["init", "-q", "-b", "main"][..], &["config", "user.email", "t@t"], &["config", "user.name", "t"], &["commit", "-q", "--allow-empty", "-m", "base"]] {
            run(&repo, args);
        }
        let dir = repo.join(".claude/worktrees/t");
        run(&repo, &["worktree", "add", "-q", "-b", "worktree-t", dir.to_str().unwrap()]);
        run(&dir, &["commit", "-q", "--allow-empty", "-m", "work"]);
        dir
    }

    fn refusal_code(refusal: Option<DomainError>) -> Option<String> {
        refusal.map(|error| error.code)
    }

    #[tokio::test]
    async fn a_final_text_result_of_a_clean_worktree_without_a_remote_is_taken() {
        let root = crate::test_support::Directory::new();
        let dir = worktree_without_remote(&root);
        let text = [DeliveryTarget::Text { text: "Report".into() }];
        assert_eq!(refusal_code(final_refusal_in(&DomainState::new("e"), &dir, &TaskId::from("t"), &text).await), None);
        assert_eq!(unsaved(&dir).await, Ok(None), "closing the task keeps nothing back: the branch stays");
    }

    #[tokio::test]
    async fn a_final_result_of_a_dirty_worktree_without_a_remote_is_refused() {
        let root = crate::test_support::Directory::new();
        let dir = worktree_without_remote(&root);
        std::fs::write(dir.join("notes.txt"), "draft").unwrap();
        let text = [DeliveryTarget::Text { text: "Report".into() }];
        let refused = final_refusal_in(&DomainState::new("e"), &dir, &TaskId::from("t"), &text).await.expect("an untracked file is refused");
        assert_eq!(refused.code, "worktree_not_clean", "{}", refused.message);
        assert!(refused.message.contains("`notes.txt`") && !refused.message.contains("not pushed"), "{}", refused.message);
    }

    #[tokio::test]
    async fn closing_the_node_of_a_repository_without_a_remote_keeps_only_uncommitted_files_back() {
        let root = crate::test_support::Directory::new();
        let dir = worktree_without_remote(&root);
        assert_eq!(leftovers_in(&dir).await, None, "its commit stays in the task's branch");
        std::fs::write(dir.join("notes.txt"), "draft").unwrap();
        let left = leftovers_in(&dir).await.expect("an uncommitted file is kept back");
        assert!(left.contains("1 uncommitted file(s)") && !left.contains("not pushed"), "{left}");
    }

    #[tokio::test]
    async fn closing_the_node_of_a_repository_with_a_remote_keeps_unpushed_commits_back() {
        let root = crate::test_support::Directory::new();
        let dir = testing::task_worktree(&root, "t");
        assert_eq!(leftovers_in(&dir).await, None);
        run(&dir, &["commit", "-q", "--allow-empty", "-m", "local"]);
        let left = leftovers_in(&dir).await.expect("an unpushed commit is kept back");
        assert!(left.contains("1 commit(s) not pushed"), "{left}");
    }

    #[tokio::test]
    async fn a_final_result_with_commits_not_pushed_to_its_remote_is_refused() {
        let root = crate::test_support::Directory::new();
        let dir = testing::task_worktree(&root, "t");
        run(&dir, &["commit", "-q", "--allow-empty", "-m", "local"]);
        let text = [DeliveryTarget::Text { text: "Report".into() }];
        let refused = final_refusal_in(&DomainState::new("e"), &dir, &TaskId::from("t"), &text).await.expect("an unpushed commit is refused");
        assert_eq!(refused.code, "worktree_not_clean", "{}", refused.message);
        assert!(refused.message.contains("1 commit(s) not pushed"), "{}", refused.message);
    }

    #[tokio::test]
    async fn a_final_result_whose_commits_are_in_the_local_default_branch_is_taken() {
        let root = crate::test_support::Directory::new();
        let text = [DeliveryTarget::Text { text: "Report".into() }];
        let state = DomainState::new("e");

        let dir = worktree_without_remote(&root.join("local"));
        run(&root.join("local/repo"), &["merge", "-q", "--ff-only", "worktree-t"]);
        assert_eq!(refusal_code(final_refusal_in(&state, &dir, &TaskId::from("t"), &text).await), None, "no remote, already on main");

        let dir = testing::task_worktree(&root.join("remote"), "t");
        run(&dir, &["commit", "-q", "--allow-empty", "-m", "local"]);
        let repo = root.join("remote/repo");
        let main = git(&repo, &["rev-parse", "--abbrev-ref", "HEAD"]).await.unwrap();
        run(&repo, &["merge", "-q", "--ff-only", "worktree-t"]);
        assert_eq!(refusal_code(final_refusal_in(&state, &dir, &TaskId::from("t"), &text).await), None, "merged into local {main}");
        assert_eq!(unsaved(&dir).await, Ok(None));
    }

    #[tokio::test]
    async fn a_commit_cited_as_evidence_must_be_in_the_history_of_the_node_s_work() {
        let root = crate::test_support::Directory::new();
        let dir = testing::task_worktree(&root, "t-evidence");
        let head = git(&dir, &["rev-parse", "HEAD"]).await.unwrap();
        let cite = |sha: &str| vec![ChecklistMark { item: "2".into(), evidence: vec![alondra_domain_model::Evidence { kind: EvidenceKind::Commit, value: sha.into(), detail: None }] }];
        assert_eq!(evidence_refusal_in(&dir, &cite(&head)).await, None);
        assert_eq!(evidence_refusal_in(&dir, &cite(&head[..7])).await, None, "an abbreviated sha is the same commit");
        let refused = evidence_refusal_in(&dir, &cite("0123456789abcdef0123456789abcdef01234567")).await.unwrap();
        assert_eq!(refused.code, "evidence_commit_not_in_work");
        assert!(refused.message.starts_with("checklist: commit 0123456789abcdef0123456789abcdef01234567 (point 2) is not in your work"), "{}", refused.message);
        testing::git(&dir, &["checkout", "-q", "-b", "elsewhere"]);
        testing::git(&dir, &["commit", "-q", "--allow-empty", "-m", "aside"]);
        let aside = git(&dir, &["rev-parse", "HEAD"]).await.unwrap();
        testing::git(&dir, &["checkout", "-q", "-"]);
        assert_eq!(evidence_refusal_in(&dir, &cite(&aside)).await.map(|e| e.code), Some("evidence_commit_not_in_work".into()),
            "a commit on another branch is not this work");
    }

    fn branch_exists(repository: &Path, branch: &str) -> bool {
        std::process::Command::new("git").arg("-C").arg(repository)
            .args(["rev-parse", "--verify", "--quiet", &format!("refs/heads/{branch}")]).status().unwrap().success()
    }

    #[tokio::test]
    async fn changed_staged_and_untracked_files_all_count_as_unsaved_and_a_clean_worktree_counts_none() {
        let root = crate::test_support::Directory::new();
        let dir = testing::task_worktree(&root, "t-count");
        assert_eq!(uncommitted_files_of_alondras_worktree(&dir).await, Ok(Some(0)));
        std::fs::write(dir.join("new.txt"), "x").unwrap();
        std::fs::create_dir(dir.join("out")).unwrap();
        std::fs::write(dir.join("out/a"), "x").unwrap();
        std::fs::write(dir.join("out/b"), "x").unwrap();
        assert_eq!(uncommitted_files_of_alondras_worktree(&dir).await, Ok(Some(3)), "each untracked file counts, also inside a new folder");
        assert_eq!(uncommitted_files_of_alondras_worktree(&root.join("repo")).await, Ok(None), "a main checkout is not an Alondra worktree");
        assert!(matches!(discard_worktree(&dir, false).await, Ok(TaskWorktree::Removed { .. })));
        assert_eq!(uncommitted_files_of_alondras_worktree(&dir).await, Ok(None), "a deleted one holds nothing");
    }

    async fn branch_remains(repository: &Path, branch: &str) -> bool {
        git(repository, &["rev-parse", "--verify", "--quiet", &format!("refs/heads/{branch}")]).await.is_some()
    }

    #[tokio::test]
    async fn closing_a_task_deletes_its_branch_when_its_pr_merged_and_keeps_one_with_commits_of_its_own_otherwise() {
        let root = crate::test_support::Directory::new();
        let repo = root.join("repo");
        let merged = testing::task_worktree(&root, "t-merged");
        let other_root = crate::test_support::Directory::new();
        let open = testing::task_worktree(&other_root, "t-open");
        assert!(matches!(release_finished_worktree(&open, Some("t-open"), false, false).await, Ok(TaskWorktree::Removed { .. })));
        assert!(branch_remains(&other_root.join("repo"), "worktree-t-open").await, "its commits are in no merged pull request");
        assert!(matches!(release_finished_worktree(&merged, None, false, true).await, Ok(TaskWorktree::Removed { .. })));
        assert!(!branch_remains(&repo, "worktree-t-merged").await);
    }

    #[test]
    fn a_branch_with_commits_nowhere_else_is_kept_whatever_a_merged_pr_says() {
        let only_here = BranchFacts { on_its_remote: false, in_default: false };
        assert!(!branch_is_expendable(&only_here, true), "a merged pull request proves nothing about commits made after the push");
        assert!(!branch_is_expendable(&BranchFacts { on_its_remote: true, ..only_here }, false), "an open pull request still needs its branch");
        assert!(branch_is_expendable(&BranchFacts { on_its_remote: true, ..only_here }, true));
        assert!(branch_is_expendable(&BranchFacts { in_default: true, ..only_here }, false));
        assert!(saved_branch_is_expendable(&BranchFacts { on_its_remote: true, in_default: false }));
        assert!(!saved_branch_is_expendable(&only_here));
    }

    #[tokio::test]
    async fn closing_a_task_keeps_a_branch_with_commits_made_after_its_last_push_even_when_a_pr_merged() {
        let root = crate::test_support::Directory::new();
        let repo = root.join("repo");
        let dir = testing::task_worktree(&root, "t-late");
        testing::git(&dir, &["-c", "user.name=t", "-c", "user.email=t@example.com", "commit", "-q", "--allow-empty", "-m", "after the push"]);
        assert!(matches!(release_finished_worktree(&dir, None, true, true).await, Ok(TaskWorktree::Removed { .. })));
        assert!(branch_remains(&repo, "worktree-t-late").await, "its last commit exists nowhere else");
    }

    #[tokio::test]
    async fn closing_a_task_keeps_the_branch_of_a_repository_without_a_remote_even_when_a_pr_merged() {
        let root = crate::test_support::Directory::new();
        let repo = root.join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        testing::git(&repo, &["init", "-q", "-b", "main"]);
        testing::git(&repo, &["-c", "user.name=t", "-c", "user.email=t@example.com", "commit", "-q", "--allow-empty", "-m", "base"]);
        let dir = repo.join(".claude/worktrees/t-norem");
        testing::git(&repo, &["worktree", "add", "-q", "-b", "worktree-t-norem", dir.to_str().unwrap()]);
        testing::git(&dir, &["-c", "user.name=t", "-c", "user.email=t@example.com", "commit", "-q", "--allow-empty", "-m", "only here"]);
        assert!(matches!(release_finished_worktree(&dir, None, false, true).await, Ok(TaskWorktree::Removed { .. })));
        assert!(branch_remains(&repo, "worktree-t-norem").await, "its commits exist nowhere else");
    }

    #[tokio::test]
    async fn closing_a_task_deletes_its_branch_when_it_has_no_commit_of_its_own() {
        let root = crate::test_support::Directory::new();
        let repo = root.join("repo");
        let dir = testing::task_worktree(&root, "t-empty");
        let other_root = crate::test_support::Directory::new();
        let other = testing::task_worktree(&other_root, "t-own");
        testing::git(&dir, &["reset", "-q", "--hard", "HEAD~1"]);
        assert!(matches!(release_finished_worktree(&dir, Some("t-empty"), false, false).await, Ok(TaskWorktree::Removed { .. })));
        assert!(!branch_remains(&repo, "worktree-t-empty").await);
        assert!(matches!(release_finished_worktree(&other, None, false, false).await, Ok(TaskWorktree::Removed { .. })));
        assert!(branch_remains(&other_root.join("repo"), "worktree-t-own").await);
    }

    #[tokio::test]
    async fn discarding_a_worktree_deletes_its_pushed_branch_but_keeps_one_with_commits_no_remote_has() {
        let root = crate::test_support::Directory::new();
        let repo = root.join("repo");
        let pushed = testing::task_worktree(&root, "t-pushed");
        assert!(matches!(discard_worktree(&pushed, true).await, Ok(TaskWorktree::Removed { .. })));
        assert!(branch_exists(&repo, "worktree-t-pushed"), "with an open pull request the branch stays");

        let other_root = crate::test_support::Directory::new();
        let again = testing::task_worktree(&other_root, "t-again");
        assert!(matches!(discard_worktree(&again, false).await, Ok(TaskWorktree::Removed { .. })));
        assert!(!again.exists());
        assert!(!branch_exists(&other_root.join("repo"), "worktree-t-again"), "a pushed branch with no open pull request goes with it");

        let local = repo.join(".claude/worktrees/t-local");
        testing::git(&repo, &["worktree", "add", "-q", "-b", "worktree-t-local", local.to_str().unwrap()]);
        testing::git(&local, &["commit", "-q", "--allow-empty", "-m", "only here"]);
        assert!(matches!(discard_worktree(&local, false).await, Ok(TaskWorktree::Removed { .. })));
        assert!(!local.exists());
        assert!(branch_exists(&repo, "worktree-t-local"), "commits no remote has are not lost with the branch");

        testing::git(&repo, &["worktree", "add", "-q", "-b", "feature-x", repo.join(".claude/worktrees/t-other").to_str().unwrap()]);
        assert!(matches!(discard_worktree(&repo.join(".claude/worktrees/t-other"), false).await, Ok(TaskWorktree::Removed { .. })));
        assert!(branch_exists(&repo, "feature-x"), "only the branches Claude Code makes for a worktree are deleted");
    }

    #[tokio::test]
    async fn the_worktree_alondra_made_for_a_closed_task_is_deleted_with_what_git_ignores_and_its_branch_stays() {
        let root = crate::test_support::Directory::new();
        let dir = testing::task_worktree(&root, "t-done");
        std::fs::write(dir.join(".gitignore"), ".state/\n").unwrap();
        testing::git(&dir, &["add", ".gitignore"]);
        testing::git(&dir, &["commit", "-q", "-m", "ignore"]);
        testing::git(&dir, &["push", "-q", "origin", "worktree-t-done"]);
        std::fs::create_dir(dir.join(".state")).unwrap();
        std::fs::write(dir.join(".state/db"), "x").unwrap();
        assert_eq!(release_task_worktree(&dir, "t-done", false).await, Ok(TaskWorktree::Removed { freed: 0 }));
        assert!(dir.exists(), "a dry run deletes nothing");
        assert!(matches!(release_task_worktree(&dir, "t-done", true).await, Ok(TaskWorktree::Removed { .. })));
        assert!(!dir.exists());
        testing::git(&root.join("repo"), &["rev-parse", "--verify", "--quiet", "refs/heads/worktree-t-done"]);
        assert_eq!(release_task_worktree(&dir, "t-done", true).await, Ok(TaskWorktree::Absent));
    }

    /// What deleting a worktree freed is what its files took on disk, a file with two links once:
    /// the size of a typical task the gate keeps room for.
    #[tokio::test]
    async fn deleting_a_worktree_says_the_space_its_files_took() {
        use std::os::unix::fs::MetadataExt;
        let root = crate::test_support::Directory::new();
        let dir = testing::task_worktree(&root, "t-sized");
        std::fs::write(dir.join(".gitignore"), "/out/\n").unwrap();
        testing::git(&dir, &["add", ".gitignore"]);
        testing::git(&dir, &["commit", "-q", "-m", "ignore"]);
        testing::git(&dir, &["push", "-q", "origin", "worktree-t-sized"]);
        std::fs::create_dir(dir.join("out")).unwrap();
        std::fs::write(dir.join("out/big"), vec![7u8; 3_000_000]).unwrap();
        std::fs::hard_link(dir.join("out/big"), dir.join("out/same")).unwrap();
        let mut expected = 0;
        let mut walk = vec![dir.clone()];
        while let Some(path) = walk.pop() {
            let meta = std::fs::symlink_metadata(&path).unwrap();
            if path.ends_with("out/same") {
                continue;
            }
            expected += meta.blocks() * 512;
            if meta.is_dir() {
                walk.extend(std::fs::read_dir(&path).unwrap().map(|entry| entry.unwrap().path()));
            }
        }
        let Ok(TaskWorktree::Removed { freed }) = release_task_worktree(&dir, "t-sized", true).await else { panic!("deleted") };
        assert!(expected > 3_000_000, "{expected}");
        assert_eq!(freed, expected);
    }

    #[tokio::test]
    async fn a_closed_tasks_worktree_with_work_not_saved_is_kept() {
        let root = crate::test_support::Directory::new();
        let dir = testing::task_worktree(&root, "t-dirty");
        std::fs::write(dir.join("a.txt"), "x").unwrap();
        let Ok(TaskWorktree::Unsaved(left)) = release_task_worktree(&dir, "t-dirty", true).await else { panic!("kept for its file") };
        assert!(left.contains("1 uncommitted file(s)"), "{left}");
        std::fs::remove_file(dir.join("a.txt")).unwrap();
        testing::git(&dir, &["commit", "-q", "--allow-empty", "-m", "local"]);
        let Ok(TaskWorktree::Unsaved(left)) = release_task_worktree(&dir, "t-dirty", true).await else { panic!("kept for its commit") };
        assert!(left.contains("1 commit(s) not pushed"), "{left}");
        assert!(dir.join(".git").is_file());
    }

    /// git deletes its record of a worktree even when it cannot delete all of its files, and what
    /// is left is a folder no git knows: the task's worktree goes whole, never left as the user's.
    #[tokio::test]
    async fn a_closed_tasks_worktree_with_a_read_only_folder_goes_whole_with_gits_record_of_it() {
        use std::os::unix::fs::PermissionsExt;
        let root = crate::test_support::Directory::new();
        let dir = testing::task_worktree(&root, "t-locked");
        std::fs::write(dir.join(".gitignore"), "/out/\n").unwrap();
        testing::git(&dir, &["add", ".gitignore"]);
        testing::git(&dir, &["commit", "-q", "-m", "ignore"]);
        testing::git(&dir, &["push", "-q", "origin", "worktree-t-locked"]);
        std::fs::create_dir_all(dir.join("out/snapshots")).unwrap();
        std::fs::write(dir.join("out/snapshots/a.png"), "x").unwrap();
        std::fs::set_permissions(dir.join("out/snapshots"), std::fs::Permissions::from_mode(0o555)).unwrap();
        assert!(matches!(release_task_worktree(&dir, "t-locked", true).await, Ok(TaskWorktree::Removed { .. })));
        assert!(!dir.exists());
        assert!(!root.join("repo/.claude/worktrees/.t-locked.removing").exists());
        assert!(!root.join("repo/.git/worktrees/t-locked").exists(), "git's record of it goes too");
        assert_eq!(release_task_worktree(&dir, "t-locked", true).await, Ok(TaskWorktree::Absent));
    }

    /// A deletion cut after the worktree was set aside is finished on the next try.
    #[tokio::test]
    async fn a_worktree_set_aside_by_a_deletion_that_was_cut_is_deleted_on_the_next_try() {
        let root = crate::test_support::Directory::new();
        let dir = testing::task_worktree(&root, "t-cut");
        let trash = root.join("repo/.claude/worktrees/.t-cut.removing");
        std::fs::rename(&dir, &trash).unwrap();
        assert_eq!(release_task_worktree(&dir, "t-cut", false).await, Ok(TaskWorktree::Removed { freed: 0 }), "a dry run deletes nothing");
        assert!(trash.exists());
        assert!(matches!(release_task_worktree(&dir, "t-cut", true).await, Ok(TaskWorktree::Removed { .. })));
        assert!(!trash.exists());
        assert!(!root.join("repo/.git/worktrees/t-cut").exists());
    }

    /// Alondra knows no build tool: what one keeps for the worktree outside it is the project's
    /// to clean, even a cache that names this worktree as the one it was built from.
    #[tokio::test]
    async fn a_closed_tasks_worktree_goes_and_leaves_what_its_links_point_to_outside_it() {
        let root = crate::test_support::Directory::new();
        let dir = testing::task_worktree(&root, "t-built");
        std::fs::write(dir.join(".gitignore"), "/bazel-*\n").unwrap();
        testing::git(&dir, &["add", ".gitignore"]);
        testing::git(&dir, &["commit", "-q", "-m", "ignore"]);
        testing::git(&dir, &["push", "-q", "origin", "worktree-t-built"]);
        let cache = root.join("bazel-root/1111");
        std::fs::create_dir_all(cache.join("execroot/_main/bazel-out/bin")).unwrap();
        std::fs::write(cache.join("DO_NOT_BUILD_HERE"), dir.to_str().unwrap()).unwrap();
        std::os::unix::fs::symlink(cache.join("execroot/_main/bazel-out"), dir.join("bazel-out")).unwrap();

        assert!(matches!(release_task_worktree(&dir, "t-built", true).await, Ok(TaskWorktree::Removed { .. })));
        assert!(!dir.exists());
        assert!(cache.join("DO_NOT_BUILD_HERE").exists(), "the cache outside the worktree stays");
        assert!(cache.join("execroot/_main/bazel-out/bin").is_dir());
    }

    fn is_there(path: &Path) -> bool {
        std::fs::symlink_metadata(path).is_ok()
    }

    #[tokio::test]
    async fn a_closed_tasks_worktree_that_is_a_link_goes_whole_with_the_folder_it_points_to_and_gits_record() {
        let root = crate::test_support::Directory::new();
        let repo = root.join("repo");
        let (link, moved) = testing::linked_task_worktree(&root, "t-linked", &root.join("volume/repo"));
        std::fs::write(moved.join(".gitignore"), "/out/\n").unwrap();
        testing::git(&link, &["add", ".gitignore"]);
        testing::git(&link, &["commit", "-q", "-m", "ignore"]);
        testing::git(&link, &["push", "-q", "origin", "worktree-t-linked"]);
        std::fs::create_dir(moved.join("out")).unwrap();
        std::fs::write(moved.join("out/big"), vec![7u8; 100_000]).unwrap();
        assert_eq!(release_task_worktree(&link, "t-linked", false).await, Ok(TaskWorktree::Removed { freed: 0 }));
        assert!(moved.exists() && is_there(&link), "a dry run deletes nothing");

        let Ok(TaskWorktree::Removed { freed }) = release_task_worktree(&link, "t-linked", true).await else { panic!("deleted") };
        assert!(freed > 100_000, "it says the space the folder it points to took: {freed}");
        assert!(!is_there(&moved), "the folder the link points to goes");
        assert!(!is_there(&link), "and the link");
        assert!(!is_there(&root.join("volume/repo/.t-linked.removing")));
        assert!(!repo.join(".git/worktrees/t-linked").exists(), "and git's record of it");
        assert!(root.join("volume/repo").is_dir(), "the folder that held it stays");
        testing::git(&repo, &["rev-parse", "--verify", "--quiet", "refs/heads/worktree-t-linked"]);
        assert_eq!(release_task_worktree(&link, "t-linked", true).await, Ok(TaskWorktree::Absent));
    }

    #[tokio::test]
    async fn a_linked_worktree_with_work_not_saved_is_kept_whole() {
        let root = crate::test_support::Directory::new();
        let (link, moved) = testing::linked_task_worktree(&root, "t-dirty", &root.join("volume"));
        std::fs::write(moved.join("a.txt"), "x").unwrap();
        let Ok(TaskWorktree::Unsaved(left)) = release_task_worktree(&link, "t-dirty", true).await else { panic!("kept for its file") };
        assert!(left.contains("1 uncommitted file(s)"), "{left}");
        assert_eq!(uncommitted_files_of_alondras_worktree(&link).await, Ok(Some(1)));
        assert!(moved.join("a.txt").exists() && is_there(&link));
    }

    /// A volume that is not mounted: nothing of the worktree is touched, and the next try, once the
    /// volume is back, deletes it.
    #[tokio::test]
    async fn a_linked_worktree_whose_folder_cannot_be_reached_is_left_as_it_is_and_goes_once_it_can() {
        let root = crate::test_support::Directory::new();
        let repo = root.join("repo");
        let (link, moved) = testing::linked_task_worktree(&root, "t-away", &root.join("volume/repo"));
        std::fs::rename(root.join("volume"), root.join("unmounted")).unwrap();

        let Ok(TaskWorktree::Unavailable(why)) = release_task_worktree(&link, "t-away", true).await else { panic!("left for later") };
        assert!(why.contains("cannot be reached now"), "{why}");
        assert!(matches!(release_recorded_worktree(&link, true).await, Ok(TaskWorktree::Unavailable(_))), "even one the node gave up");
        assert!(matches!(discard_worktree(&link, false).await, Ok(TaskWorktree::Unavailable(_))));
        assert!(uncommitted_files_of_alondras_worktree(&link).await.is_err(), "nobody can say it holds nothing");
        assert!(is_there(&link), "the link stays");
        assert!(repo.join(".git/worktrees/t-away").exists(), "and git's record of it");
        assert!(root.join("unmounted/repo/t-away/.git").is_file());

        std::fs::rename(root.join("unmounted"), root.join("volume")).unwrap();
        assert!(matches!(release_task_worktree(&link, "t-away", true).await, Ok(TaskWorktree::Removed { .. })));
        assert!(!is_there(&link) && !is_there(&moved) && !repo.join(".git/worktrees/t-away").exists());
    }

    /// A deletion cut after the folder was set aside, or after its files went, is finished on the
    /// next try; so is a link whose folder someone else deleted.
    #[tokio::test]
    async fn a_linked_worktree_whose_deletion_was_cut_or_whose_folder_is_gone_is_finished_on_the_next_try() {
        let root = crate::test_support::Directory::new();
        let repo = root.join("repo");
        let (link, moved) = testing::linked_task_worktree(&root, "t-cut", &root.join("volume"));
        let trash = root.join("volume/.t-cut.removing");
        std::fs::rename(&moved, &trash).unwrap();
        assert!(matches!(release_task_worktree(&link, "t-cut", true).await, Ok(TaskWorktree::Removed { .. })));
        assert!(!is_there(&trash) && !is_there(&link) && !repo.join(".git/worktrees/t-cut").exists());

        let other_root = crate::test_support::Directory::new();
        let other = other_root.join("repo");
        let (link, moved) = testing::linked_task_worktree(&other_root, "t-gone", &other_root.join("volume"));
        std::fs::remove_dir_all(&moved).unwrap();
        assert!(matches!(release_task_worktree(&link, "t-gone", true).await, Ok(TaskWorktree::Removed { .. })));
        assert!(!is_there(&link) && !other.join(".git/worktrees/t-gone").exists());
    }

    #[tokio::test]
    async fn a_link_to_a_folder_that_is_not_a_worktree_of_its_repository_is_never_followed() {
        let root = crate::test_support::Directory::new();
        let repo = root.join("repo");
        testing::task_worktree(&root, "t-own");
        let plain = root.join("plain");
        std::fs::create_dir_all(&plain).unwrap();
        std::fs::write(plain.join("keep.txt"), "x").unwrap();
        let to_plain = repo.join(".claude/worktrees/t-plain");
        std::os::unix::fs::symlink(&plain, &to_plain).unwrap();
        assert_eq!(release_task_worktree(&to_plain, "t-plain", true).await, Ok(TaskWorktree::NotAlondras));

        let other_root = crate::test_support::Directory::new();
        let foreign = testing::task_worktree(&other_root, "t-foreign");
        let to_foreign = repo.join(".claude/worktrees/t-foreign");
        std::os::unix::fs::symlink(&foreign, &to_foreign).unwrap();
        assert_eq!(release_task_worktree(&to_foreign, "t-foreign", true).await, Ok(TaskWorktree::NotAlondras), "another repository's");
        assert_eq!(discard_worktree(&to_foreign, false).await, Ok(TaskWorktree::NotAlondras));
        assert!(plain.join("keep.txt").exists() && foreign.join(".git").is_file());
        assert!(is_there(&to_plain) && is_there(&to_foreign));
    }

    #[tokio::test]
    async fn discarding_a_linked_worktree_deletes_the_folder_it_points_to_the_link_and_its_pushed_branch() {
        let root = crate::test_support::Directory::new();
        let repo = root.join("repo");
        let (link, moved) = testing::linked_task_worktree(&root, "t-cancel", &root.join("volume"));
        assert_eq!(uncommitted_files_of_alondras_worktree(&link).await, Ok(Some(0)));
        assert!(matches!(discard_worktree(&link, false).await, Ok(TaskWorktree::Removed { .. })));
        assert!(!is_there(&link) && !is_there(&moved) && !repo.join(".git/worktrees/t-cancel").exists());
        assert!(!branch_exists(&repo, "worktree-t-cancel"));
    }

    #[tokio::test]
    async fn a_folder_that_is_not_the_tasks_own_worktree_is_never_deleted() {
        let root = crate::test_support::Directory::new();
        let dir = testing::task_worktree(&root, "t-own");
        assert_eq!(release_task_worktree(&dir, "t-other", true).await, Ok(TaskWorktree::NotAlondras), "another task's name");
        assert_eq!(release_task_worktree(&root.join("repo"), "repo", true).await, Ok(TaskWorktree::NotAlondras), "a main checkout");
        let elsewhere = root.join("t-own");
        testing::git(&root.join("repo"), &["worktree", "add", "-q", "-b", "elsewhere", elsewhere.to_str().unwrap()]);
        assert_eq!(release_task_worktree(&elsewhere, "t-own", true).await, Ok(TaskWorktree::NotAlondras), "outside .claude/worktrees");
        assert!(dir.exists() && elsewhere.exists());
    }

    /// A folder like the user's home or projects root: one file of the user's in it.
    fn users_folder(dir: &Path) -> PathBuf {
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(dir.join("notes.txt"), b"mine").unwrap();
        dir.join("notes.txt")
    }

    #[tokio::test]
    async fn only_the_top_of_a_worktree_git_lists_is_a_tasks_worktree_and_never_home_or_the_projects_root() {
        let scratch = crate::test_support::Directory::new();
        let home = scratch.join("home");
        let projects = home.join("Projects");
        let home_file = users_folder(&home);
        let projects_file = users_folder(&projects);
        testing::git(&projects, &["init", "-q"]);
        let plain = scratch.join("plain");
        let plain_file = users_folder(&plain);
        let worktree = testing::task_worktree(&projects.join("app"), "t-real");
        let protected = Protected { home: home.clone(), projects_root: projects.clone() };

        assert_eq!(registrable(&worktree, &protected), Ok(()));
        assert_eq!(registrable(&projects.join("app/repo"), &protected), Ok(()), "a main checkout is a worktree git lists");
        for (path, why) in [
            (home.clone(), "the user's home"),
            (projects.clone(), "the projects root, even as a git repository"),
            (scratch.to_path_buf(), "a folder above the home"),
            (PathBuf::from("/"), "the filesystem's root"),
            (plain.clone(), "a folder git does not know"),
            (worktree.join(".claude"), "a folder inside a worktree"),
            (PathBuf::from("relative/path"), "a relative path"),
        ] {
            assert!(registrable(&path, &protected).is_err(), "{why} is refused: {}", path.display());
        }

        for path in [&home, &projects, &plain] {
            assert_eq!(discard_worktree(path, false).await, Ok(TaskWorktree::NotAlondras), "discarding {} deletes nothing", path.display());
            assert_eq!(release_recorded_worktree(path, true).await, Ok(TaskWorktree::NotAlondras), "giving up {} deletes nothing", path.display());
        }
        assert!(home_file.exists() && projects_file.exists() && plain_file.exists() && worktree.exists());
    }
}
