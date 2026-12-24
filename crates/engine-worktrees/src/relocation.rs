// implements: worktree-volume
//! Moves the worktrees an open task has outside the configured worktrees folder into it: its own and
//! its subagents', one after the other. The task's records, its conversation and the trust in its
//! folder change with git's record, between the copy and the deletion of the original, and go back
//! with it when the new path is refused.
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use alondra_core::options::WorktreesRoot;
use alondra_domain_model::{Command, Task, TaskId, WorktreeEnd, WorktreeOrigin};
use alondra_engine_kernel_api::domain_runtime::RuntimeRecords as _;
use alondra_engine_ports::Runtime;
use alondra_engine_ports::disk::Space;
use alondra_engine_ports::gate::GateOf as _;
use alondra_engine_ports::worktrees::{Conversations, Relocation, slug, to_move};
use alondra_view_model::Lang;
use anyhow::{Result, anyhow, bail};

use crate::locks::Poisonable as _;

/// Held for a task while its worktrees move, are released or are made again: each finds the folders
/// where the one before left them. Another task never waits.
pub(crate) async fn in_place(task: &TaskId) -> tokio::sync::OwnedMutexGuard<()> {
    static PLACES: std::sync::Mutex<BTreeMap<TaskId, Arc<tokio::sync::Mutex<()>>>> = std::sync::Mutex::new(BTreeMap::new());
    let place = {
        let mut places = PLACES.lock_or_recover("the tasks whose worktrees change place");
        places.retain(|other, place| other == task || Arc::strong_count(place) > 1);
        Arc::clone(places.entry(task.clone()).or_default())
    };
    place.lock_owned().await
}

/// The name of the folder of the worktree at `path` in the worktrees folder: the task's own keeps
/// the task's, which every other rule knows it by, and any other goes beside it.
fn name_there(task: &Task, path: &Path, own: bool) -> String {
    let (slug, name) = (slug(&task.id.0), path.file_name().unwrap_or_default().to_string_lossy().into_owned());
    match own {
        true if name.starts_with(&format!("{slug}-reopened-")) => name,
        true => slug,
        false => format!("{slug}--{name}"),
    }
}

/// Why a copy of `bytes` does not fit in the worktrees folder now: the gate's own line for a disk
/// that is low, applied to what the copy would leave.
fn room(domain: &dyn Runtime, root: &WorktreesRoot, bytes: u64) -> Result<(), String> {
    if let Some(why) = domain.gate().refuse_launch(&root.path) {
        return Err(why);
    }
    match domain.ports().disk().space(&root.path) {
        Some(space) if Space { free: space.free.saturating_sub(bytes), ..space }.low(false) => Err(format!("{} would be nearly full with {} more: {} free now",
            root.path.display(), alondra_core::machine_incident::bytes_text(bytes, Lang::En), alondra_core::machine_incident::bytes_text(space.shown_free(), Lang::En))),
        Some(_) => Ok(()),
        None => Err(format!("the space of {} cannot be read", root.path.display())),
    }
}

/// Moves the worktrees of `task` outside `root` into it. The caller keeps every agent process of the
/// task out until this returns. The first failure stops it: that worktree stays as it was.
pub async fn relocate(domain: &dyn Runtime, task: &TaskId, root: &WorktreesRoot) -> Result<usize> {
    let _here = in_place(task).await;
    let state = domain.state();
    let Some(own) = state.tasks.get(task).filter(|own| !own.over() && !own.ending()).cloned() else { return Ok(0) };
    let worktrees = domain.ports().worktrees();
    let paths: Vec<(PathBuf, WorktreeOrigin, bool)> = to_move(&state, &own, root, &*worktrees)
        .map(|(path, worktree)| (PathBuf::from(path), worktree.origin, worktree.end.is_none())).collect();
    drop(state);
    let mut moved = 0;
    for (path, origin, open) in paths {
        let shown = path.to_string_lossy().into_owned();
        crate::task_worktrees::ready(domain, &shown).await?;
        if let Some(why) = worktrees.unreachable_link(&path) {
            bail!(why);
        }
        if let Some(volume) = domain.ports().disk().unmounted(&path) {
            bail!("{shown} is on {}, which is not mounted", volume.display());
        }
        let launched = domain.task_worktree(task)?.map(PathBuf::from).filter(|dir| dir.starts_with(&path));
        let mine = launched.is_some() || matches!(origin, WorktreeOrigin::Task);
        let name = name_there(&own, &path, mine);
        let record = |to: &Path| take_there(domain, &own, &path, to, launched.as_deref());
        if !worktrees.exists(&path) {
            if open && matches!(origin, WorktreeOrigin::Subagent | WorktreeOrigin::Entered) {
                domain.execute_system_command(Command::ReleaseTaskWorktree { task_id: task.clone(), path: shown, end: WorktreeEnd::Removed }).map_err(|error| anyhow!("{error}"))?;
                continue;
            }
            let to = worktrees.relocated_place(&path, root, &name).await.map_err(|why| anyhow!(why))?;
            record(&to).map_err(|why| anyhow!(why))?;
            settled(domain, &path, &to)?;
            log!("the worktree {} of {task}, whose folder is not on disk, comes back at {}", path.display(), to.display());
            moved += 1;
            continue;
        }
        if !open || worktrees.uncommitted_files_of_alondras_worktree(&path).await.map_err(|why| anyhow!(why))?.is_none() {
            continue;
        }
        let relocated = worktrees.relocate(&path, &Relocation { root, name: &name, room: &|bytes| room(domain, root, bytes), record: &record }).await
            .map_err(|why| anyhow!("the worktree {} stays where it is: {why}", path.display()))?;
        log!("moved the worktree {} of {task} to {}: {} freed", path.display(), relocated.path.display(), alondra_core::machine_incident::bytes_text(relocated.freed, Lang::En));
        match relocated.left {
            None => settled(domain, &path, &relocated.path)?,
            Some(why) => log!("what is left at {} goes at the next start of the daemon: {why}", path.display()),
        }
        moved += 1;
    }
    Ok(moved)
}

/// Points the task at the worktree's new folder `to`, with the conversation that ran in it.
fn take_there(domain: &dyn Runtime, task: &Task, path: &Path, to: &Path, launched: Option<&Path>) -> Result<(), String> {
    let ran_in = launched.unwrap_or(path);
    let runs_in = to.join(ran_in.strip_prefix(path).unwrap_or(Path::new("")));
    let records = domain.store().lock_or_exit("the domain store").conversations_metadata(&task.id).map_err(|error| format!("{error:#}"))?;
    let conversations = Conversations { agent: task.agent_id.as_ref().map(|agent| agent.0.as_str()), records: &records };
    let sessions = domain.ports().session_worktrees();
    sessions.follow(&conversations, ran_in, &runs_in)?;
    if let Err(why) = domain.ports().accounts().carry_trust(path, to, &alondra_engine_kernel_api::accounts_file::profiles(domain.home())) {
        log!("Claude Code's trust in {} was not given to {}: {why}", path.display(), to.display());
    }
    let command = Command::MoveTaskWorktree { task_id: task.id.clone(), path: path.to_string_lossy().into_owned(), to: to.to_string_lossy().into_owned() };
    domain.execute_system_command(command).map_err(|error| {
        if let Err(why) = sessions.follow(&conversations, &runs_in, ran_in) {
            log!("{why}");
        }
        error.to_string()
    })
}

fn settled(domain: &dyn Runtime, path: &Path, to: &Path) -> Result<()> {
    let step = alondra_engine_ports::worktrees::WorktreeMove { path: path.to_string_lossy().into_owned(), moved_to: to.to_string_lossy().into_owned() };
    domain.store().lock_or_exit("the domain store").worktree_original_deleted(&step)
}

/// Deletes the originals that a daemon which stopped right after recording a move left on disk.
pub async fn finish(domain: &dyn Runtime) -> Result<()> {
    let left = domain.store().lock_or_exit("the domain store").worktree_moves_with_original()?;
    for step in left {
        let (path, to) = (Path::new(&step.path), Path::new(&step.moved_to));
        match domain.ports().worktrees().finish_relocation(path, to).await {
            Ok(()) => settled(domain, path, to)?,
            Err(why) => log!("what the move of {} left stays: {why}", step.path),
        }
    }
    Ok(())
}
