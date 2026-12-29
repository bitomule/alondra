// implements: task-specs-screen
//! The texts of the spec files of a task as the editor shows them: the user's edit over the
//! proposed specs over the commit, sent in parts that each fit in one answer.
use crate::spec_checks::held_by_the_specs;
use alondra_domain_model::specs::{self, KeptImages, SpecDirs};
use alondra_domain_model::{DomainError, DomainState, TaskId};
use alondra_engine_ports::spec_worktrees::SpecWorktrees;
use alondra_view_model::spec_editor::{SpecFileText, SpecFilesPart, PROBATA_VERSION};
use std::collections::BTreeSet;

fn not_found() -> DomainError {
    DomainError::new("not_found", "This task has no specs to edit")
}

/// Every spec file of the task as it is now, in path order, those the edit takes out included.
pub(crate) fn current(port: &dyn SpecWorktrees, images: &dyn KeptImages, state: &DomainState, task_id: &TaskId) -> Result<(SpecDirs, Vec<SpecFileText>), DomainError> {
    let unreadable = |error: String| DomainError::new("worktree_unreadable", format!("Alondra could not read the task's specs: {error}"));
    let task = state.tasks.get(task_id).ok_or_else(not_found)?;
    let dirs = task.specs.dirs().filter(|dirs| dirs.probata).cloned().ok_or_else(not_found)?;
    let root = port.own(state, task_id).ok_or_else(not_found)?;
    let head = port.head(&root).map_err(unreadable)?;
    let edit = task.specs.edit.as_ref();
    let mut paths: BTreeSet<String> = head.paths().into_iter().collect();
    paths.extend(task.specs.draft.iter().flat_map(|draft| draft.files.keys().cloned()));
    paths.extend(task.specs.approved.iter().flat_map(|approved| approved.files.keys().cloned()));
    paths.extend(edit.iter().flat_map(|edit| edit.files.keys().cloned()));
    paths.retain(|path| dirs.editable(path) && !path.split('/').any(|part| part.starts_with('.')));
    let features: BTreeSet<String> = paths.iter().filter(|path| path.ends_with(".feature")).cloned().collect();
    let project = format!("{}/probata.toml", dirs.specs);
    paths.retain(|path| edit.is_some_and(|edit| edit.files.contains_key(path)) || *path == project || read_beside(path, &features));
    let held = held_by_the_specs(port, images, state, task_id, &paths)?;
    let files = paths.into_iter().filter_map(|path| {
        let held = held.get(&path).cloned().flatten();
        let fingerprint = specs::fingerprint_of(held.as_deref().map(str::as_bytes));
        Some(match edit.and_then(|edit| edit.files.get(&path)) {
            Some(edited) => SpecFileText {
                text: edited.text.clone(), stale: fingerprint != edited.from, from: edited.from.clone(), edited: true, removed: edited.removed, path,
            },
            None => SpecFileText { text: held?, from: fingerprint, edited: false, stale: false, removed: false, path },
        })
    }).collect();
    Ok((dirs, files))
}

/// Whether Probata reads `path` as a spec: a `<name>.toml` only beside its `<name>.feature`, a
/// decision only in the `adr` folder of a folder with a feature.
fn read_beside(path: &str, features: &BTreeSet<String>) -> bool {
    if let Some(stem) = path.strip_suffix(".toml") {
        return features.contains(&format!("{stem}.feature"));
    }
    if !path.ends_with(".md") {
        return true;
    }
    path.rsplit_once('/').and_then(|(adr, _)| adr.rsplit_once('/')).is_some_and(|(component, _)| {
        features.iter().any(|feature| feature.rsplit_once('/').is_some_and(|(folder, _)| folder == component))
    })
}

/// The files in the parts of at most `budget` bytes each, `first` leading, then the edited ones.
pub(crate) fn parts(mut files: Vec<SpecFileText>, first: Option<&str>, budget: usize) -> Vec<Vec<SpecFileText>> {
    files.sort_by_key(|file| (Some(file.path.as_str()) != first, !file.edited));
    let mut parts: Vec<Vec<SpecFileText>> = vec![vec![]];
    let mut filled = 0;
    for file in files {
        let size = serde_json::to_vec(&file).map_or(budget, |bytes| bytes.len() + 1);
        if filled + size > budget && filled > 0 {
            parts.push(vec![]);
            filled = 0;
        }
        filled += size;
        parts.last_mut().expect("never empty").push(file);
    }
    parts
}

/// Room for what a part says besides its files.
const ENVELOPE_BYTES: usize = 4 * 1024;

pub(crate) fn part(port: &dyn SpecWorktrees, images: &dyn KeptImages, state: &DomainState, task_id: &TaskId, first: Option<&str>, part: usize, budget: usize) -> Result<SpecFilesPart, DomainError> {
    let task = state.tasks.get(task_id).ok_or_else(not_found)?;
    let (dirs, files) = current(port, images, state, task_id)?;
    let mut parts = parts(files, first, budget.saturating_sub(ENVELOPE_BYTES));
    let count = parts.len();
    if part >= count {
        return Err(not_found());
    }
    Ok(SpecFilesPart {
        protocol: alondra_view_model::VIEWS_PROTOCOL, data_epoch: state.data_epoch.0.clone(), task: task_id.0.clone(), part, parts: count,
        edit_version: task.specs.edit.as_ref().map(|edit| edit.version), probata: PROBATA_VERSION.into(), specs_dir: dirs.specs,
        read_only: task.over(), files: parts.swap_remove(part),
    })
}
