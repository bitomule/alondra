// implements: task-close
//! The worktrees of a task that ends. Every end releases every worktree the task holds: the ones
//! Alondra recorded and the ones an agent made on its own, found by the task's folder name or by
//! the head branch of one of its pull requests. One with nothing unsaved goes, unasked. One with
//! unsaved work is never touched without the user's word: one card per task asks about them all,
//! and Alondra keeps no copy. Each start of the daemon releases what earlier ends left behind. A
//! worktree outside Alondra's folders is the user's own unless an agent made it for a task.
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use alondra_domain_model::discard_worktrees::{CancelledWorktree, DISCARD_WORKTREES_PREFIX, DiscardWorktrees, Holding, ORPHAN_PREFIX};
use alondra_domain_model::{
    Author, Command, DomainState, InteractionId, InteractionPayload, NodeEnd, Scope, SystemCard, Task, TaskId, WorktreeEnd, WorktreeOrigin,
};
use alondra_view_model::Lang;
use anyhow::{Result, anyhow};

use crate::locks::Poisonable as _;
use alondra_engine_ports::Runtime;
use alondra_engine_kernel_api::domain_runtime::RuntimeRecords as _;
use alondra_engine_ports::worktrees::{Conversations, Listed, TaskWorktree, Unregistrable, slug, subagent_id};

/// The worktrees git lists for each repository Alondra knows as a project.
type Listing = Vec<Listed>;

/// One worktree of a task to release.
#[derive(Clone, Copy, PartialEq)]
enum Source {
    /// In the task's records; `give_up` when its node gave it up as it is.
    Recorded { give_up: bool },
    /// The folder the task's node was launched in, never recorded.
    Launched,
    /// Listed by git, never recorded: an agent made it on its own.
    Found,
}

fn canonical(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

/// Lists every project's worktrees, once each.
async fn listing(domain: &dyn Runtime) -> Listing {
    let options = match alondra_engine_ports::options::options_at(domain.home()) {
        Ok(options) => options,
        Err(why) => {
            log!("could not read the projects to look for worktrees in: {why}");
            return vec![];
        }
    };
    let folders = domain.store().lock_or_exit("the domain store").protected().protected.clone();
    let root = match options.projects_root {
        Some(_) => options.projects_root(&folders.home),
        None => folders.projects_root,
    };
    let mut listed = vec![];
    for (_, project) in alondra_core::options::projects(&root).into_iter().filter(|(_, path)| path.join(".git").is_dir()) {
        match domain.ports().worktrees().list(&project).await {
            Ok(worktrees) => listed.extend(worktrees),
            Err(why) => log!("{why}"),
        }
    }
    listed
}

/// Adds the worktrees of the repositories `task` worked in that no project covers, the local copy of
/// a repository outside the projects folder: each is listed once, from any worktree of it the task
/// recorded.
async fn add_copies(domain: &dyn Runtime, task: &Task, listing: &mut Listing) {
    let worktrees = domain.ports().worktrees();
    for path in task.worktrees.keys() {
        let dir = Path::new(path);
        let covered = |listing: &Listing| listing.iter().any(|listed| canonical(&listed.path) == canonical(dir));
        if covered(listing) || !worktrees.exists(dir) {
            continue;
        }
        match worktrees.list(dir).await {
            Ok(copy) => {
                for listed in copy {
                    if !listing.iter().any(|known| canonical(&known.path) == canonical(&listed.path)) {
                        listing.push(listed);
                    }
                }
            }
            Err(why) => log!("{why}"),
        }
    }
}

/// The folder names and pull request branches by which worktrees are a task's.
#[derive(Default)]
struct Names {
    folders: HashSet<String>,
    branches: HashSet<String>,
}

/// The listed worktrees that are the task's of `own` names by their folder or their branch, and no
/// other live task's, those of `others`. A folder named after the task is its own whatever branch
/// it is on. A main checkout is never one.
fn mine(listing: &[Listed], own: &Names, others: &Names) -> Vec<String> {
    listing.iter().filter(|listed| !listed.main).filter_map(|listed| {
        let name = listed.path.file_name()?.to_str()?;
        let named = own.folders.contains(name);
        let on_branch = listed.branch.as_ref().is_some_and(|branch| own.branches.contains(branch));
        let anothers = others.folders.contains(name) || (!named && listed.branch.as_ref().is_some_and(|branch| others.branches.contains(branch)));
        ((named || on_branch) && !anothers).then(|| listed.path.display().to_string())
    }).collect()
}

fn found(domain: &dyn Runtime, state: &DomainState, task: &Task, listing: &[Listed]) -> Result<Vec<String>> {
    let branches = domain.store().lock_or_exit("the domain store").pr_branches()?;
    let names = |tasks: Vec<&Task>| Names {
        folders: tasks.iter().map(|task| slug(&task.id.0)).collect(),
        branches: tasks.iter().flat_map(|task| state.task_prs(task)).filter_map(|pr| branches.get(&pr.id).cloned()).collect(),
    };
    let others = state.tasks.values().filter(|other| other.id != task.id && !other.over()).collect();
    Ok(mine(listing, &names(vec![task]), &names(others)))
}

/// A record an older release left as kept because its session was left open: nobody chose to keep
/// that worktree.
fn kept_by_leaving(task: &Task, end: Option<WorktreeEnd>) -> bool {
    end == Some(WorktreeEnd::KeptByUser) && task.wrap_up.node == Some(NodeEnd::KeptByUser)
}

/// Whether an agent made the worktree at `path`, wherever it is: a task recorded it as made by its
/// agent or a subagent, and git made it while that task was open. The record alone is no proof: an
/// agent can also enter a worktree the user already had.
fn made_by_an_agent(domain: &dyn Runtime, state: &DomainState, path: &str) -> Result<bool> {
    let mut recorded = state.tasks.values()
        .filter(|task| task.worktrees.get(path).is_some_and(|worktree| matches!(worktree.origin, WorktreeOrigin::Entered | WorktreeOrigin::Subagent)))
        .peekable();
    if recorded.peek().is_none() {
        return Ok(false);
    }
    let Some(made) = domain.ports().worktrees().made_at(Path::new(path)) else { return Ok(false) };
    for task in recorded {
        let steps = domain.store().lock_or_exit("the domain store").task_history(&task.id)?;
        let created = steps.first().is_some_and(|step| step.at <= made);
        let ended = steps.iter().rev().take_while(|step| matches!(step.state.as_str(), "done" | "cancelled")).last();
        if created && (!task.state.terminal() || ended.is_some_and(|step| made <= step.at)) {
            return Ok(true);
        }
    }
    Ok(false)
}

fn left_locked(task: &Task, path: &str) -> bool {
    task.worktrees.get(path).is_some_and(|worktree| worktree.end == Some(WorktreeEnd::LeftLocked))
}

/// What `task` still has to release: its records that did not end or were left locked, the ones
/// recorded as the user's own that an agent made, its launch folder, and the worktrees of `listing`
/// that are its own. What the node gave up says nothing of what a folder left at an earlier end
/// holds now.
fn candidates(domain: &dyn Runtime, state: &DomainState, task: &Task, listing: &Listing) -> Result<Vec<(String, Source)>> {
    let asked = asked_paths(state);
    let kept = kept_by_user(state);
    let chosen = kept_as(state, &[WorktreeEnd::KeptByUser]);
    let mut agents = HashSet::new();
    for (path, _) in task.worktrees.iter().filter(|(_, worktree)| worktree.end == Some(WorktreeEnd::UsersOwn)) {
        if !asked.contains(path) && !chosen.contains(path.as_str()) && made_by_an_agent(domain, state, path)? {
            agents.insert(path.as_str());
        }
    }
    let mut paths: Vec<(String, Source)> = task.worktrees.iter()
        .filter(|(path, worktree)| matches!(worktree.end, None | Some(WorktreeEnd::ReleasedWhileIdle))
            || agents.contains(path.as_str())
            || (left_locked(task, path) && !kept.contains(path.as_str()))
            || (kept_by_leaving(task, worktree.end) && !asked.contains(path.as_str())))
        .map(|(path, worktree)| (path.clone(), Source::Recorded { give_up: worktree.discard && !left_locked(task, path) && !agents.contains(path.as_str()) }))
        .collect();
    let mut seen: HashSet<PathBuf> = task.worktrees.keys().map(|path| canonical(Path::new(path))).collect();
    for (path, source) in found(domain, state, task, listing)?.into_iter().map(|path| (path, Source::Found))
        .chain(domain.task_worktree(&task.id)?.map(|path| (path, Source::Launched)))
    {
        // A launch folder on a volume that is not mounted does not exist now and still waits.
        if seen.insert(canonical(Path::new(&path))) && !asked.contains(path.as_str())
            && (source == Source::Launched || domain.ports().worktrees().exists(Path::new(&path))) {
            paths.push((path, source));
        }
    }
    paths.retain(|(path, source)| matches!(source, Source::Recorded { .. }) || !kept.contains(path.as_str()));
    Ok(paths)
}

enum Released {
    Ended(WorktreeEnd),
    Unsaved(Holding),
    /// The task went back to work, or the folder is none of Alondra's to record.
    Left,
}

async fn release_one(domain: &dyn Runtime, task: &Task, path: &str, source: Source, must_be_over: bool) -> Result<Released> {
    crate::task_worktrees::ready(domain, path).await?;
    let worktrees = domain.ports().worktrees();
    let dir = Path::new(path);
    if let Some(why) = worktrees.unreachable_link(dir) {
        return Err(crate::task_worktrees::Unreachable(why).into());
    }
    if let Err(why) = crate::task_worktrees::may_handle(domain, path) {
        if let Unregistrable::GitUnavailable(why) = why {
            return Err(anyhow!("the worktree {path} could not be released: {why}"));
        }
        log!("leaving {path} of {} as it is: {why}", task.id);
        return Ok(if source == Source::Launched { Released::Left } else { Released::Ended(WorktreeEnd::UsersOwn) });
    }
    let recorded = matches!(source, Source::Recorded { .. });
    if crate::task_worktrees::heir(domain, task, path)?.is_some() {
        return Ok(if recorded { Released::Ended(WorktreeEnd::HandedOver) } else { Released::Left });
    }
    if worktrees.locked_by_another(dir) {
        log!("leaving {path} of {} as it is: another program locked it", task.id);
        let reopened = must_be_over && crate::task_worktrees::in_use(domain, &domain.state(), &task.id, path);
        return Ok(if recorded && !reopened { Released::Ended(WorktreeEnd::LeftLocked) } else { Released::Left });
    }
    let give_up = source == Source::Recorded { give_up: true };
    let agents = made_by_an_agent(domain, &domain.state(), path)?;
    if !give_up && worktrees.exists(dir) && !worktrees.is_empty_shell(dir) {
        let alondras = source == Source::Found || agents
            || worktrees.uncommitted_files_of_alondras_worktree(dir).await.map_err(|why| anyhow!(why))?.is_some();
        if !alondras {
            return Ok(if source == Source::Launched { Released::Left } else { Released::Ended(WorktreeEnd::UsersOwn) });
        }
        let saved = crate::task_worktrees::saved_heads(&domain.state(), task);
        let held = worktrees.held(dir, &saved).await.map_err(|why| anyhow!(why))?;
        if !held.nothing() {
            worktrees.unlock(dir).await;
            return Ok(Released::Unsaved(Holding { path: path.to_owned(), files: held.files, commits: held.commits }));
        }
    }
    let state = domain.state();
    if must_be_over && crate::task_worktrees::in_use(domain, &state, &task.id, path) {
        return Ok(Released::Left);
    }
    let mut removed = match source {
        Source::Found => worktrees.remove_linked(dir).await,
        _ if left_locked(task, path) => worktrees.discard_worktree(dir, true).await,
        _ if task.cancelled() => worktrees.discard_worktree(dir, state.open_prs(task).next().is_some()).await,
        _ => worktrees.release_finished_worktree(dir, None, true, state.merged_pr(task).is_some()).await,
    };
    if agents && matches!(removed, Ok(TaskWorktree::NotAlondras)) {
        removed = worktrees.remove_linked(dir).await;
    }
    match removed.map_err(|why| anyhow!("the worktree {path} could not be released: {why}"))? {
        TaskWorktree::Removed { freed } => {
            log!("deleting the worktree {path} of {} freed {}", task.id, alondra_core::machine_incident::bytes_text(freed, Lang::En));
            Ok(Released::Ended(WorktreeEnd::Removed))
        }
        TaskWorktree::Absent => Ok(Released::Ended(WorktreeEnd::Removed)),
        TaskWorktree::NotAlondras if source == Source::Launched => Ok(Released::Left),
        TaskWorktree::NotAlondras => Ok(Released::Ended(WorktreeEnd::UsersOwn)),
        TaskWorktree::Unsaved(left) => Err(anyhow!("the worktree {path} still holds work that is not saved: {left}")),
        TaskWorktree::Unavailable(why) => Err(crate::task_worktrees::Unreachable(why).into()),
    }
}

/// Releases each of `paths`: the clean ones go, one card asks about the ones with unsaved work,
/// and each record says how its worktree ended. An answer given before a worktree was left locked
/// was about an earlier end of the task, so its unsaved work is asked about again. One that cannot
/// be released now fails the whole release once the others were tried.
async fn release_paths(domain: &dyn Runtime, task: &Task, paths: Vec<(String, Source)>, must_be_over: bool) -> Result<()> {
    let (mut ends, mut unsaved, mut failed, mut unreachable) = (vec![], vec![], vec![], vec![]);
    for (path, source) in paths {
        match release_one(domain, task, &path, source, must_be_over).await {
            Ok(Released::Ended(end)) => ends.push((path, end)),
            Ok(Released::Unsaved(holding)) => {
                ends.push((path, WorktreeEnd::KeptByUser));
                unsaved.push(holding);
            }
            Ok(Released::Left) => {}
            Err(why) => match why.downcast::<crate::task_worktrees::Unreachable>() {
                Ok(why) => unreachable.push(why.0),
                Err(why) => failed.push(format!("{why:#}")),
            },
        }
    }
    let state = domain.state();
    let (asked, unanswered) = (still_asked(&state), unanswered(&state));
    unsaved.retain(|holding| {
        let settled = if left_locked(task, &holding.path) { &unanswered } else { &asked };
        !settled.contains(&holding.path)
    });
    if !unsaved.is_empty() {
        let first = format!("{DISCARD_WORKTREES_PREFIX}{}", task.id);
        let id = match state.interactions.contains_key(&InteractionId(first.clone())) {
            true => format!("{first}-{}", state.revision),
            false => first,
        };
        drop(state);
        let entry = CancelledWorktree {
            task_id: task.id.0.clone(), title: task.title.clone(), files: unsaved.iter().map(|holding| holding.files).sum(),
            paths: unsaved.iter().map(|holding| holding.path.clone()).collect(), holds: unsaved,
        };
        raise_card(domain, &id, Scope::Orchestrator { request_id: Some(task.request_id.clone()) }, vec![entry])?;
    }
    for (path, end) in ends {
        domain.execute_system_command(Command::ReleaseTaskWorktree { task_id: task.id.clone(), path, end }).map_err(|error| anyhow!("{error}"))?;
    }
    if !unreachable.is_empty() {
        return Err(crate::task_worktrees::Unreachable(unreachable.join("; ")).into());
    }
    if !failed.is_empty() {
        return Err(anyhow!(failed.join("; ")));
    }
    Ok(())
}

/// Locks the worktree of each open task that Alondra made before it locked them, so a cleanup
/// tool cannot remove it from under the task.
pub async fn lock_open(domain: &dyn Runtime) {
    let open: Vec<(TaskId, String)> = {
        let state = domain.state();
        state.tasks.values().filter(|task| !task.over()).flat_map(|task| {
            let recorded = task.worktrees.iter().filter(|(_, worktree)| worktree.end.is_none()).map(|(path, _)| path.clone());
            let launched = domain.task_worktree(&task.id).ok().flatten();
            recorded.chain(launched).map(|path| (task.id.clone(), path)).collect::<Vec<_>>()
        }).collect()
    };
    let worktrees = domain.ports().worktrees();
    for (task, path) in open {
        let dir = Path::new(&path);
        if !worktrees.exists(dir) || worktrees.is_empty_shell(dir) || !matches!(worktrees.uncommitted_files_of_alondras_worktree(dir).await, Ok(Some(_))) {
            continue;
        }
        worktrees.lock(dir, &alondra_engine_ports::worktrees::slug(&task.0)).await;
    }
}

/// Releases every worktree of a task that is ending.
pub async fn release_all(domain: &dyn Runtime, task: &Task) -> Result<()> {
    let _here = crate::relocation::in_place(&task.id).await;
    let task = &crate::task_worktrees::recover_noted(domain, task)?;
    let mut listing = listing(domain).await;
    add_copies(domain, task, &mut listing).await;
    let paths = candidates(domain, &domain.state(), task, &listing)?;
    release_paths(domain, task, paths, false).await?;
    remove_orphans(domain, &listing, Some(&task.id)).await;
    Ok(())
}

/// The folders some task still has a say on: an open task's, one a card asked about or the user
/// keeps, and one an ended task has yet to release. `ending` is the task whose end releases them.
/// A card answered before its folder was left locked no longer has a say.
fn held_folders(domain: &dyn Runtime, state: &DomainState, ending: Option<&TaskId>) -> (HashSet<PathBuf>, HashSet<String>) {
    let left: HashSet<&str> = left_locked_records(state).map(|(_, path)| path).collect();
    let unanswered = unanswered(state);
    let mut paths: HashSet<PathBuf> = asked_paths(state).iter()
        .filter(|path| !left.contains(path.as_str()) || unanswered.contains(*path))
        .map(|path| canonical(Path::new(path))).collect();
    paths.extend(kept_by_user(state).into_iter().map(|path| canonical(Path::new(path))));
    let mut names = HashSet::new();
    for task in state.tasks.values() {
        let open = !task.over();
        let says = open && Some(&task.id) != ending;
        paths.extend(task.worktrees.iter().filter(|(_, worktree)| says || worktree.end.is_none())
            .map(|(path, _)| canonical(Path::new(path))));
        if open {
            names.insert(slug(&task.id.0));
            let launched = [domain.task_worktree(&task.id).ok().flatten(), domain.launch_plan(&task.id).map(|plan| plan.cwd)];
            paths.extend(launched.into_iter().flatten().map(|path| canonical(Path::new(&path))));
            paths.extend(made_by_sessions(domain, task).iter().map(|path| canonical(path)));
        }
    }
    (paths, names)
}

/// The worktrees of ended tasks that another program had locked when Alondra last tried to release them.
fn left_locked_records(state: &DomainState) -> impl Iterator<Item = (&TaskId, &str)> {
    state.tasks.values().filter(|task| task.over())
        .flat_map(|task| task.worktrees.keys().filter(|path| left_locked(task, path)).map(|path| (&task.id, path.as_str())))
}

/// The folders an ended task, or the one ending now, recorded as its own, whatever their record says now.
fn recorded_by_ended(state: &DomainState, ending: Option<&TaskId>) -> HashSet<PathBuf> {
    state.tasks.values().filter(|task| task.over() || Some(&task.id) == ending)
        .flat_map(|task| task.worktrees.keys().map(|path| canonical(Path::new(path))))
        .collect()
}

/// Removes each listed worktree under a worktrees folder that an ended task recorded and no task
/// still holds, unlocked and with no work of its own; its branch stays, and the record of one left
/// locked says it was removed. A worktree no task ever recorded is never removed: it is written down
/// for `alondra doctor` to list, and one written down earlier in a repository this listing does not
/// reach stays written down while it is on disk.
async fn remove_orphans(domain: &dyn Runtime, listing: &[Listed], ending: Option<&TaskId>) {
    let state = domain.state();
    let (held, names) = held_folders(domain, &state, ending);
    let ended = recorded_by_ended(&state, ending);
    let recorded: HashSet<PathBuf> = state.tasks.values().flat_map(|task| task.worktrees.keys().map(|path| canonical(Path::new(path)))).collect();
    let left: Vec<(PathBuf, TaskId, String)> = left_locked_records(&state)
        .map(|(task, path)| (canonical(Path::new(path)), task.clone(), path.to_owned())).collect();
    drop(state);
    let worktrees = domain.ports().worktrees();
    let mut unrecorded = vec![];
    for listed in listing.iter().filter(|listed| !listed.main) {
        let dir = listed.path.as_path();
        let managed = dir.parent().is_some_and(|parent| parent.ends_with(".claude/worktrees")) || worktrees.stored(dir).is_some();
        let own = canonical(dir);
        let named = dir.file_name().and_then(|name| name.to_str())
            .is_some_and(|name| names.iter().any(|task| name == task || name.starts_with(&format!("{task}-reopened-"))));
        if !managed || named || held.iter().any(|path| path.starts_with(&own)) || !worktrees.exists(dir) {
            continue;
        }
        if !recorded.contains(&own) {
            unrecorded.push(listed.path.clone());
            continue;
        }
        if listed.locked || worktrees.locked_by_another(dir) || !ended.contains(&own) || crate::task_worktrees::may_handle(domain, &dir.to_string_lossy()).is_err() {
            continue;
        }
        match worktrees.own_work(dir).await {
            Ok(work) if work.nothing() => {}
            Ok(_) => continue,
            Err(why) => {
                log!("{why}");
                continue;
            }
        }
        match worktrees.remove_linked(dir).await {
            Ok(TaskWorktree::Removed { freed }) => {
                log!("removed the worktree {} of an ended task: {} freed", dir.display(), alondra_core::machine_incident::bytes_text(freed, Lang::En));
                for (_, task_id, path) in left.iter().filter(|(folder, ..)| *folder == own) {
                    let removed = Command::ReleaseTaskWorktree { task_id: task_id.clone(), path: path.clone(), end: WorktreeEnd::Removed };
                    if let Err(why) = domain.execute_system_command(removed) {
                        log!("could not record that the worktree {path} of {task_id} was removed: {why}");
                    }
                }
            }
            Ok(_) => {}
            Err(why) => log!("could not remove the worktree {} of an ended task: {why}", dir.display()),
        }
    }
    let seen: HashSet<PathBuf> = listing.iter().map(|listed| canonical(&listed.path)).collect();
    unrecorded.extend(alondra_core::unrecorded_worktrees::read(domain.home()).into_iter()
        .filter(|earlier| !seen.contains(&canonical(earlier)) && !recorded.contains(&canonical(earlier)) && worktrees.exists(earlier)));
    unrecorded.sort();
    unrecorded.dedup();
    if let Err(why) = alondra_core::unrecorded_worktrees::write(domain.home(), &unrecorded) {
        log!("could not write down the worktrees no task recorded: {why}");
    }
}

/// Releases what done and cancelled tasks still have on disk, listing each repository once.
pub async fn sweep(domain: &dyn Runtime) -> Result<()> {
    if domain.state().tasks.is_empty() {
        return Ok(());
    }
    let ended: Vec<TaskId> = domain.state().tasks.values().filter(|task| task.over()).map(|task| task.id.clone()).collect();
    let mut listing = listing(domain).await;
    for id in ended {
        let state = domain.state();
        let Some(task) = state.tasks.get(&id).filter(|task| task.over()) else { continue };
        add_copies(domain, task, &mut listing).await;
        let mut paths = candidates(domain, &state, task, &listing)?;
        let asked = asked_paths(&state);
        paths.retain(|(path, _)| (left_locked(task, path) || !asked.contains(path.as_str())) && !crate::task_worktrees::in_use(domain, &state, &id, path)
            && (domain.ports().worktrees().exists(Path::new(path)) || left_locked(task, path)
                || task.worktrees.get(path).is_some_and(|worktree| worktree.end.is_none())));
        if let Err(error) = release_paths(domain, task, paths, true).await {
            log!("could not release the worktrees of {id}: {error:#}");
        }
    }
    remove_orphans(domain, &listing, None).await;
    Ok(())
}

/// Whether `path` is a folder an isolated subagent works in: `.claude/worktrees/agent-<id>`.
fn subagent_folder(path: &Path) -> bool {
    let named = |path: Option<&Path>, name: &str| path.and_then(Path::file_name).is_some_and(|file| file == name);
    path.file_name().and_then(|name| name.to_str()).and_then(|name| name.strip_prefix("agent-")).is_some_and(subagent_id)
        && named(path.parent(), "worktrees") && named(path.parent().and_then(Path::parent), ".claude")
}

/// The id of the card entry of the folder at `path`, which a folder made later at the same path
/// does not share.
fn orphan_entry(path: &Path) -> Option<String> {
    use std::os::unix::fs::MetadataExt as _;
    let meta = std::fs::metadata(path).ok()?;
    Some(format!("{ORPHAN_PREFIX}{}-{}{}", meta.dev(), meta.ino(), birth(&meta)))
}

/// APFS never gives an inode a second time.
#[cfg(target_os = "macos")]
fn birth(_: &std::fs::Metadata) -> String {
    String::new()
}

/// ext4 hands the inode of a deleted folder to the next one made.
#[cfg(target_os = "linux")]
fn birth(meta: &std::fs::Metadata) -> String {
    let born = meta.created().ok().and_then(|made| made.duration_since(std::time::UNIX_EPOCH).ok());
    born.map_or_else(String::new, |born| format!("-{}", born.as_nanos()))
}

/// The folders a session of the task's conversations made.
fn made_by_sessions(domain: &dyn Runtime, task: &Task) -> Vec<PathBuf> {
    let records = domain.store().lock_or_exit("the domain store").conversations_metadata(&task.id).unwrap_or_else(|why| {
        log!("could not read the conversations of {}: {why}", task.id);
        vec![]
    });
    let conversations = Conversations { agent: task.agent_id.as_ref().map(|agent| agent.0.as_str()), records: &records };
    domain.ports().session_worktrees().made_by(&conversations).into_iter().map(|noted| noted.path).collect()
}

/// The folders some task holds: the ones its records have not released, the ones a session of a
/// live task's conversations made, and the ones a live task works in.
fn owned(domain: &dyn Runtime, state: &DomainState) -> Vec<PathBuf> {
    let mut owned: Vec<PathBuf> = state.tasks.values()
        .flat_map(|task| task.worktrees.iter().filter(|(_, worktree)| worktree.end != Some(WorktreeEnd::Removed)))
        .map(|(path, _)| PathBuf::from(path))
        .collect();
    for task in state.tasks.values().filter(|task| !task.over()) {
        owned.extend(domain.launch_plan(&task.id).map(|plan| PathBuf::from(plan.cwd)));
        owned.extend(domain.task_worktree(&task.id).ok().flatten().map(PathBuf::from));
        owned.extend(made_by_sessions(domain, task));
    }
    owned.iter().map(|path| canonical(path)).collect()
}

/// Cleans the subagent folders no task holds: the clean ones go, one card asks about the ones with
/// unsaved work that no card asked about yet.
pub async fn sweep_orphans(domain: &dyn Runtime) -> Result<()> {
    let listing = listing(domain).await;
    let folders: Vec<&Listed> = listing.iter().filter(|listed| !listed.main && !listed.locked && subagent_folder(&listed.path)).collect();
    if folders.is_empty() {
        return Ok(());
    }
    let worktrees = domain.ports().worktrees();
    let state = domain.state();
    let owned = owned(domain, &state);
    let asked: HashSet<String> = covering_cards(&state).flat_map(|(_, card)| card.tasks.into_iter().map(|entry| entry.task_id)).collect();
    drop(state);
    let mut unsaved = vec![];
    for listed in folders {
        let dir = listed.path.as_path();
        let real = canonical(dir);
        let Some(id) = orphan_entry(dir) else { continue };
        if asked.contains(&id) || owned.iter().any(|held| held.starts_with(&real)) || !worktrees.exists(dir) {
            continue;
        }
        let path = dir.display().to_string();
        if let Err(why) = crate::task_worktrees::may_handle(domain, &path) {
            log!("leaving the subagent folder {path} as it is: {why}");
            continue;
        }
        match worktrees.held(dir, &[]).await {
            Ok(held) if held.nothing() => match worktrees.remove_linked(dir).await {
                Ok(TaskWorktree::Removed { freed }) => log!("deleting the subagent folder {path}, which no task held, freed {}",
                    alondra_core::machine_incident::bytes_text(freed, Lang::En)),
                Ok(_) => {}
                Err(why) => log!("could not delete the subagent folder {path}: {why}"),
            },
            Ok(held) => unsaved.push(CancelledWorktree {
                task_id: id,
                title: dir.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default(),
                files: held.files,
                paths: vec![path.clone()],
                holds: vec![Holding { path, files: held.files, commits: held.commits }],
            }),
            Err(why) => log!("{why}"),
        }
    }
    if unsaved.is_empty() {
        return Ok(());
    }
    let id = format!("{DISCARD_WORKTREES_PREFIX}orphans-{}", domain.state().revision);
    raise_card(domain, &id, Scope::Orchestrator { request_id: None }, unsaved)
}

fn raise_card(domain: &dyn Runtime, id: &str, scope: Scope, tasks: Vec<CancelledWorktree>) -> Result<()> {
    if domain.state().interactions.contains_key(&InteractionId(id.to_owned())) {
        return Ok(());
    }
    let card = DiscardWorktrees { tasks };
    let (need, why) = card.text(Lang::En);
    let (options, recommended) = card.options();
    domain.raise_worded_problem_with_form(scope, id, Some(SystemCard::DiscardWorktrees), &format!("discard-worktrees:{id}"), need, why, card.to_body(), options, Some(recommended), card.form(Lang::En))
        .map_err(|error| anyhow!("could not ask what to do with the unsaved work of worktrees: {error:?}"))?;
    Ok(())
}

fn covering_cards(state: &DomainState) -> impl Iterator<Item = (&alondra_domain_model::Interaction, DiscardWorktrees)> {
    state.interactions.values()
        .filter(|card| card.author == Author::System && card.system_card == Some(SystemCard::DiscardWorktrees) && !card.withdrawn)
        .filter_map(|card| Some((card, DiscardWorktrees::from_body(&card.body)?)))
}

/// The worktrees a card, open or answered, already asked the user about.
fn asked_paths(state: &DomainState) -> HashSet<String> {
    covering_cards(state).flat_map(|(_, listed)| listed.tasks.into_iter().flat_map(|entry| entry.paths)).collect()
}

/// For each worktree of each task, the newest card that asked about it, and whether its answer
/// deletes it: `None` while it waits for the user. An older card is a decision about an earlier
/// end of the task, never about the work of a later one.
fn decisions(state: &DomainState) -> HashMap<(TaskId, String), Option<bool>> {
    newest_decisions(state).into_iter().map(|(key, (_, deletes))| (key, deletes)).collect()
}

fn newest_decisions(state: &DomainState) -> HashMap<(TaskId, String), (u64, Option<bool>)> {
    let mut newest: HashMap<(TaskId, String), (u64, Option<bool>)> = HashMap::new();
    for (card, listed) in covering_cards(state) {
        let answer = match &card.payload {
            InteractionPayload::Question { answer: Some(answer), .. } => Some(listed.deleted_by(&answer.option_id, answer.form_values())),
            _ => None,
        };
        for entry in &listed.tasks {
            let deletes = answer.as_ref().map(|deleted| deleted.iter().any(|chosen| chosen.task_id == entry.task_id));
            for path in &entry.paths {
                let key = (TaskId(entry.task_id.clone()), path.clone());
                if newest.get(&key).is_none_or(|(order, _)| *order < card.order) {
                    newest.insert(key, (card.order, deletes));
                }
            }
        }
    }
    newest
}

/// What the newest card about each worktree says of it, whichever task it listed it under.
fn newest_by_path(state: &DomainState) -> impl Iterator<Item = (String, Option<bool>)> {
    let mut newest: HashMap<String, (u64, Option<bool>)> = HashMap::new();
    for ((_, path), (order, deletes)) in newest_decisions(state) {
        if newest.get(&path).is_none_or(|(seen, _)| *seen < order) {
            newest.insert(path, (order, deletes));
        }
    }
    newest.into_iter().map(|(path, (_, deletes))| (path, deletes))
}

/// The worktrees a card still decides: the newest card about each one waits for the user, or kept
/// it. One the newest card deleted was settled, so ending a task that works there again asks anew.
fn still_asked(state: &DomainState) -> HashSet<String> {
    newest_by_path(state).filter(|(_, deletes)| *deletes != Some(true)).map(|(path, _)| path).collect()
}

/// The worktrees whose newest card waits for the user.
fn unanswered(state: &DomainState) -> HashSet<String> {
    newest_by_path(state).filter(|(_, deletes)| deletes.is_none()).map(|(path, _)| path).collect()
}

/// Deletes the worktrees the user chose to delete, each once: only while its task is still over,
/// the newest card about it is the one that said delete, and its record still says the user kept
/// it, or there is none. Deleting records it as removed, also a launch folder the task never
/// recorded, so no later pass applies the answer again.
/// Keep needs nothing: the answered card is what stops anyone from asking again.
/// A worktree already gone is nothing to do, and one another program locked waits for a later pass.
/// An archived task releases what it still has the same way as at its end.
pub async fn settle(domain: &dyn Runtime) -> Result<()> {
    let state = domain.state();
    let mut chosen: Vec<(TaskId, String)> = decisions(&state).into_iter().filter(|(_, deletes)| *deletes == Some(true)).map(|(key, _)| key).collect();
    chosen.sort();
    for (task_id, path) in chosen {
        if task_id.0.starts_with(ORPHAN_PREFIX) {
            delete_orphan(domain, &task_id.0, &path).await;
            continue;
        }
        let Some(task) = state.tasks.get(&task_id).filter(|task| task.over()) else { continue };
        let recorded = task.worktrees.get(&path).map(|worktree| worktree.end);
        if !matches!(recorded, None | Some(Some(WorktreeEnd::KeptByUser))) || crate::task_worktrees::in_use(domain, &state, &task_id, &path) {
            continue;
        }
        if crate::task_worktrees::ready(domain, &path).await.is_err() || crate::task_worktrees::may_handle(domain, &path).is_err() { continue; }
        let worktrees = domain.ports().worktrees();
        if worktrees.locked_by_another(Path::new(&path)) { continue; }
        let mut deleted = worktrees.discard_worktree(Path::new(&path), state.open_prs(task).next().is_some()).await;
        if matches!(deleted, Ok(TaskWorktree::NotAlondras)) {
            deleted = worktrees.remove_linked(Path::new(&path)).await;
        }
        match deleted {
            Ok(TaskWorktree::Removed { freed }) => log!("deleting the worktree {path} of {task_id}, as the user asked, freed {}",
                alondra_core::machine_incident::bytes_text(freed, Lang::En)),
            Ok(TaskWorktree::Absent) => {}
            Ok(_) => continue,
            Err(why) => {
                log!("could not delete the worktree {path} of {task_id}, as the user asked: {why}");
                continue;
            }
        }
        domain.execute_system_command(Command::ReleaseTaskWorktree { task_id: task_id.clone(), path, end: WorktreeEnd::Removed }).map_err(|error| anyhow!("{error}"))?;
    }
    release_archived(domain).await;
    Ok(())
}

/// Deletes an orphan folder the user chose to delete, only while it is the one they were asked
/// about and still nobody's.
async fn delete_orphan(domain: &dyn Runtime, entry: &str, path: &str) {
    let dir = Path::new(path);
    if orphan_entry(dir).as_deref() != Some(entry) || crate::task_worktrees::may_handle(domain, path).is_err() {
        return;
    }
    let real = canonical(dir);
    if owned(domain, &domain.state()).iter().any(|held| held.starts_with(&real)) {
        return;
    }
    match domain.ports().worktrees().remove_linked(dir).await {
        Ok(TaskWorktree::Removed { freed }) => log!("deleting the subagent folder {path}, as the user asked, freed {}",
            alondra_core::machine_incident::bytes_text(freed, Lang::En)),
        Ok(_) => {}
        Err(why) => log!("could not delete the subagent folder {path}, as the user asked: {why}"),
    }
}

async fn release_archived(domain: &dyn Runtime) {
    let state = domain.state();
    let asked = asked_paths(&state);
    for task in state.tasks.values().filter(|task| task.archived && task.over()) {
        let paths: Vec<(String, Source)> = task.worktrees.iter()
            .filter(|(path, worktree)| (worktree.end.is_none() || kept_by_leaving(task, worktree.end)) && !asked.contains(path.as_str()))
            .filter(|(path, _)| domain.ports().worktrees().exists(Path::new(path)) && !crate::task_worktrees::in_use(domain, &state, &task.id, path))
            .map(|(path, worktree)| (path.clone(), Source::Recorded { give_up: worktree.discard }))
            .collect();
        if !paths.is_empty() && let Err(error) = release_paths(domain, task, paths, true).await {
            log!("could not release the worktrees of the archived task {}: {error:#}", task.id);
        }
    }
}

/// The folders some task's record says the user keeps: never swept, whichever task left them.
fn kept_by_user(state: &DomainState) -> HashSet<&str> {
    kept_as(state, &[WorktreeEnd::KeptByUser, WorktreeEnd::UsersOwn])
}

/// The folders some task's record gives one of `ends`, but for the ones kept only because a session was left open.
fn kept_as<'a>(state: &'a DomainState, ends: &[WorktreeEnd]) -> HashSet<&'a str> {
    state.tasks.values()
        .flat_map(|task| task.worktrees.iter().filter(|(_, worktree)| !kept_by_leaving(task, worktree.end)))
        .filter(|(_, worktree)| worktree.end.is_some_and(|end| ends.contains(&end)))
        .map(|(path, _)| path.as_str())
        .collect()
}

#[cfg(test)]
#[path = "task_close_tests.rs"]
mod task_close_tests;
