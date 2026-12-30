// implements: edit-notice/changes
//! What a shell command changed: what git sees in a checkout against what it saw before. Only
//! commands that read the checkout are run.
use crate::spec_worktree::git;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

const PATHS_PER_CALL: usize = 100;

/// The commit a checkout stands on and the content of each file that differs from it, empty for a
/// deleted one.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Checkout {
    pub head: String,
    pub dirty: BTreeMap<String, String>,
}

/// The checkout that holds `path`: the closest folder over it with a `.git`, and the path in it.
pub(crate) fn checkout_of(path: &Path) -> Option<(PathBuf, String)> {
    let existing = path.ancestors().find(|folder| folder.exists())?;
    let resolved = existing.canonicalize().ok()?.join(path.strip_prefix(existing).ok()?);
    // Without the trailing separator an empty rest leaves, the root is one key however it was reached.
    let root: PathBuf = resolved.ancestors().find(|folder| folder.join(".git").exists())?.components().collect();
    let inside = resolved.strip_prefix(&root).ok()?.to_str()?.trim_end_matches('/').to_owned();
    Some((root, inside))
}

fn text(bytes: Vec<u8>) -> String {
    String::from_utf8_lossy(&bytes).trim().to_owned()
}

fn head(root: &Path) -> String {
    git(root, &["rev-parse", "--verify", "--quiet", "HEAD"]).map(text).unwrap_or_default()
}

/// The content git would store for each of `files`, empty for one that is not a file.
pub(crate) fn contents(root: &Path, files: &[String]) -> Result<BTreeMap<String, String>, String> {
    let (present, absent): (Vec<&String>, Vec<&String>) = files.iter().partition(|file| std::fs::symlink_metadata(root.join(file)).is_ok_and(|found| found.is_file()));
    let mut found: BTreeMap<String, String> = absent.into_iter().map(|file| (file.clone(), String::new())).collect();
    for chunk in present.chunks(PATHS_PER_CALL) {
        let mut args = vec!["hash-object", "--"];
        args.extend(chunk.iter().map(|file| file.as_str()));
        let hashes = text(git(root, &args)?);
        found.extend(chunk.iter().map(|file| (*file).clone()).zip(hashes.lines().map(str::to_owned)));
    }
    Ok(found)
}

pub(crate) fn look(root: &Path) -> Result<Checkout, String> {
    let status = git(root, &["--no-optional-locks", "status", "--porcelain=v1", "-z", "--no-renames", "--untracked-files=all"])?;
    let dirty: Vec<String> = status.split(|byte| *byte == 0).filter(|entry| entry.len() > 3).map(|entry| String::from_utf8_lossy(&entry[3..]).into_owned()).collect();
    Ok(Checkout { head: head(root), dirty: contents(root, &dirty)? })
}

/// The content `commit` holds for each of `files`, empty for one it has not.
pub(crate) fn committed(root: &Path, commit: &str, files: &[String]) -> Result<BTreeMap<String, String>, String> {
    let mut found: BTreeMap<String, String> = files.iter().map(|file| (file.clone(), String::new())).collect();
    if commit.is_empty() {
        return Ok(found);
    }
    for chunk in files.chunks(PATHS_PER_CALL) {
        let mut args = vec!["--literal-pathspecs", "ls-tree", "-z", "--full-tree", commit, "--"];
        args.extend(chunk.iter().map(String::as_str));
        for entry in git(root, &args)?.split(|byte| *byte == 0) {
            let entry = String::from_utf8_lossy(entry);
            if let Some((object, path)) = entry.split_once('\t') {
                found.insert(path.to_owned(), object.split_whitespace().nth(2).unwrap_or_default().to_owned());
            }
        }
    }
    Ok(found)
}

/// Where the work of others comes from: the default branch of origin, and the branch this one
/// follows when it is not its own copy on origin.
pub(crate) fn bases(root: &Path) -> Vec<String> {
    let ask = |args: &[&str]| git(root, args).map(text).ok().filter(|answer| !answer.is_empty());
    let default = ask(&["symbolic-ref", "--quiet", "refs/remotes/origin/HEAD"]).or_else(|| {
        ["refs/remotes/origin/main", "refs/remotes/origin/master"].into_iter().find(|name| ask(&["rev-parse", "--verify", "--quiet", name]).is_some()).map(str::to_owned)
    });
    let own = ask(&["symbolic-ref", "--quiet", "--short", "HEAD"]).map(|branch| format!("origin/{branch}"));
    let followed = ask(&["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{upstream}"]).filter(|upstream| Some(upstream) != own.as_ref());
    default.into_iter().chain(followed).collect()
}

/// The files whose content differs between `before` and `after`, leaving out the ones that only
/// came from the branches the work is based on.
pub(super) fn changed(root: &Path, before: &Checkout, after: &Checkout) -> Result<Vec<String>, String> {
    let moved = before.head != after.head;
    let mut candidates: BTreeSet<String> = before.dirty.keys().chain(after.dirty.keys()).cloned().collect();
    if moved && !before.head.is_empty() && !after.head.is_empty() {
        let names = git(root, &["diff", "--name-only", "-z", "--no-renames", &before.head, &after.head])?;
        candidates.extend(names.split(|byte| *byte == 0).filter(|name| !name.is_empty()).map(|name| String::from_utf8_lossy(name).into_owned()));
    }
    let candidates: Vec<String> = candidates.into_iter().collect();
    if candidates.is_empty() {
        return Ok(candidates);
    }
    let was = committed(root, &before.head, &candidates)?;
    let is = committed(root, &after.head, &candidates)?;
    let mut changed: Vec<String> = candidates.into_iter()
        .filter(|file| before.dirty.get(file).or_else(|| was.get(file)) != after.dirty.get(file).or_else(|| is.get(file)))
        .collect();
    if moved {
        for base in bases(root) {
            let Ok(fork) = git(root, &["merge-base", &after.head, &base]).map(text) else { continue };
            let brought = committed(root, &fork, &changed)?;
            changed.retain(|file| after.dirty.contains_key(file) || is.get(file) != brought.get(file));
        }
    }
    Ok(changed)
}
