// implements: session-recovery
//! The folders of hosts that ended, kept beside the folder of the host that replaced them as
//! evidence of what it received. Nothing else reads them once their task is over or a later host
//! ended after them.
use alondra_engine_ports::Runtime;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

const ENDED: &str = ".ended-";

/// Who an ended host's folder belongs to.
pub enum Owner {
    /// No task is known by that node: its folders are kept, since nothing says they are spent.
    Unknown,
    /// The task is over or cancelled.
    Finished,
    /// The task is open; `doubts` when an input it owes may still be settled from what the ended
    /// hosts received.
    Open { doubts: bool },
}

/// The folders to delete: every one of a finished task, and of an open task all but the last host
/// that ended, unless the task still has an input to settle.
pub fn spent(folders: &[(String, SystemTime)], owner: impl Fn(&str) -> Owner) -> Vec<String> {
    let mut by_node: BTreeMap<&str, Vec<&(String, SystemTime)>> = BTreeMap::new();
    for folder in folders {
        if let Some((node, _)) = folder.0.split_once(ENDED) {
            by_node.entry(node).or_default().push(folder);
        }
    }
    let mut spent = Vec::new();
    for (node, mut ended) in by_node {
        ended.sort_by_key(|(name, at)| (*at, name.clone()));
        match owner(node) {
            Owner::Unknown | Owner::Open { doubts: true } => {}
            Owner::Finished => spent.extend(ended.iter().map(|(name, _)| name.clone())),
            Owner::Open { doubts: false } => {
                ended.pop();
                spent.extend(ended.iter().map(|(name, _)| name.clone()));
            }
        }
    }
    spent
}

/// The folder of the last host of `node` that ended, by the order `spent` keeps it in.
pub fn last(root: &Path, node: &str) -> std::io::Result<Option<PathBuf>> {
    let mut last = None;
    let entries = match std::fs::read_dir(root) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        entries => entries?,
    };
    for entry in entries {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.split_once(ENDED).is_some_and(|(of, _)| of == node) && entry.file_type()?.is_dir() {
            last = last.max(Some((entry.metadata()?.modified()?, name)));
        }
    }
    Ok(last.map(|(_, name)| root.join(name)))
}

/// Whether `directory` is what a launch leaves before its host starts: nothing, or no more than an
/// empty lock and the launch's options. Any other file is evidence that is never discarded.
fn never_ran(directory: &Path) -> std::io::Result<bool> {
    let entries = match std::fs::read_dir(directory) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(true),
        entries => entries?,
    };
    for entry in entries {
        let entry = entry?;
        let left_by_the_launch = match entry.file_name().to_str() {
            Some("host.lock") => entry.metadata()?.len() == 0,
            Some("launch-options.json") => true,
            _ => false,
        };
        if !left_by_the_launch {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Undoes a replacement that ended after it set the folder of the ended host aside and before its new
/// host started: that folder comes back to `directory`, with the launch options, the marks and the
/// journal of its host. Whether there was one to undo.
pub fn undo_cut_replacement(directory: &Path) -> std::io::Result<bool> {
    let (Some(root), Some(node)) = (directory.parent(), directory.file_name().and_then(|name| name.to_str())) else { return Ok(false) };
    if !never_ran(directory)? {
        return Ok(false);
    }
    let Some(ended) = last(root, node)? else { return Ok(false) };
    match std::fs::remove_dir_all(directory) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    std::fs::rename(&ended, directory)?;
    alondra_foundation::durability::flush(&std::fs::File::open(root)?)?;
    Ok(true)
}

/// Deletes the spent folders of `root` and returns how many went.
pub fn sweep(domain: &dyn Runtime, root: &Path) -> std::io::Result<usize> {
    let state = domain.state();
    let mut folders = Vec::new();
    for entry in std::fs::read_dir(root)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.contains(ENDED) && entry.file_type()?.is_dir() {
            folders.push((name, entry.metadata()?.modified()?));
        }
    }
    let task_of = |node: &str| state.tasks.values().find(|task| task.agent_id.as_ref().is_some_and(|agent| agent.0 == node));
    let owner = |node: &str| match task_of(node) {
        None => Owner::Unknown,
        Some(task) if task.over() || task.archived => Owner::Finished,
        Some(task) => Owner::Open {
            doubts: state.lifecycle_of(&task.id).is_ok_and(|lifecycle| !lifecycle.pending_inputs().is_empty()),
        },
    };
    let mut removed = 0;
    for name in spent(&folders, owner) {
        std::fs::remove_dir_all(root.join(&name))?;
        removed += 1;
    }
    Ok(removed)
}

#[cfg(test)]
#[cfg(not(feature = "whole-engine"))]
mod tests {
    use super::*;
    use std::time::Duration;

    fn at(seconds: u64) -> SystemTime {
        SystemTime::UNIX_EPOCH + Duration::from_secs(seconds)
    }

    fn folders() -> Vec<(String, SystemTime)> {
        ["done.ended-a", "done.ended-b", "open.ended-a", "open.ended-b", "open.ended-c", "owing.ended-a", "owing.ended-b", "alien.ended-a", "alien"]
            .iter().enumerate().map(|(index, name)| ((*name).to_owned(), at(index as u64))).collect()
    }

    #[test]
    fn a_finished_tasks_folders_go_an_open_tasks_keep_only_the_last_and_an_owing_one_keeps_all() {
        let owner = |node: &str| match node {
            "done" => Owner::Finished,
            "open" => Owner::Open { doubts: false },
            "owing" => Owner::Open { doubts: true },
            _ => Owner::Unknown,
        };
        let mut gone = spent(&folders(), owner);
        gone.sort();
        assert_eq!(gone, ["done.ended-a", "done.ended-b", "open.ended-a", "open.ended-b"]);
    }
}
