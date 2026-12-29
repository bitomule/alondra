// implements: spec-reading
// implements: merge-queue/queue
//! The components a branch of a Probata project changes, by which the merge queue tells which
//! pull requests touch the same ones.
use crate::probata_reading::{at_commit, settings, Listed, OpenLedger};
use crate::spec_worktree::{Commit, GitSpecWorktrees};
use alondra_domain_model::specs::{engine, Files};
use alondra_engine_ports::probata_reading::{ProbataChanges, ProbataUnread};
use alondra_engine_ports::spec_worktrees::SpecWorktrees;
use alondra_spec_cli::changed_files::{files_of, marks};
use probata::Source;
use std::path::Path;

/// The components of the files `commit` changed since it left `base`: those their marks name,
/// before or after the change; else the one of their specs folder; else those whose checks read
/// them.
pub(crate) fn changes(root: &Path, commit: &str, base: &str) -> Result<ProbataChanges, ProbataUnread> {
    at_commit(root, commit)?;
    let _ledger = OpenLedger::of(root);
    let found = changes_of(root, commit, base).map_err(ProbataUnread::Failed)?;
    at_commit(root, commit)?;
    Ok(found)
}

fn changes_of(root: &Path, commit: &str, base: &str) -> Result<ProbataChanges, String> {
    let fork = GitSpecWorktrees.merge_base(root, commit, base)?;
    let (before, after) = (Commit::of(root, &fork)?, Commit::of(root, commit)?);
    let settings = settings(&after)?;
    let workspace = probata::read(&Source::Folder, &[root.join(&settings.specs.dir)], root)?;
    if let Some(error) = workspace.errors().next() {
        return Err(format!("the specs cannot be read: {}", error.message));
    }
    let components = &workspace.model.components;
    let mut found = ProbataChanges {
        depends: components.iter().map(|(id, component)| (id.clone(), component.depends.iter().map(|on| on.component.clone()).collect())).collect(),
        ..ProbataChanges::default()
    };
    let specs = format!("{}/", settings.specs.dir.trim_end_matches('/'));
    let component = |reference: &str| reference.split('/').next().unwrap_or(reference).to_owned();
    let mut unmarked = vec![];
    for path in GitSpecWorktrees.changed(root, &fork, commit)? {
        if settings.specs.ignore.iter().any(|pattern| engine::matches(pattern, &path)) {
            continue;
        }
        if let Some(inside) = path.strip_prefix(&specs) {
            match inside.split_once('/') {
                Some((folder, _)) if components.contains_key(folder) || after.read(&path).is_none() => {
                    found.changed.insert(folder.to_owned());
                }
                _ => unmarked.push(path),
            }
            continue;
        }
        let named: Vec<String> = [before.read(&path), after.read(&path)].into_iter()
            .flat_map(|bytes| marks(&path, bytes)).map(|(reference, _)| component(&reference)).collect();
        match named.is_empty() {
            true => unmarked.push(path),
            false => found.changed.extend(named),
        }
    }
    if !unmarked.is_empty() {
        let checks = Listed::of(root, &workspace.model)?.checks;
        for path in unmarked {
            let readers: Vec<String> = checks.iter().filter(|check| files_of(check).any(|file| file == path)).map(|check| component(&check.subject)).collect();
            found.unplaced |= readers.is_empty();
            found.changed.extend(readers);
        }
    }
    Ok(found)
}
