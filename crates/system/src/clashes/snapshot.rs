// implements: clash-notice
//! What a tree holds against the commit where its branch left its base, committed or not, without
//! the files a program writes. Only commands that read the repository are run.
use super::peers::Tree;
use crate::edit_notices::changes::{bases, committed, look};
use crate::spec_worktree::git;
use alondra_domain_model::specs::{self, engine};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

const PATHS_PER_CALL: usize = 100;
const LOCKFILES: [&str; 21] = [
    "Cargo.lock", "MODULE.bazel.lock", "Package.resolved", "package-lock.json", "npm-shrinkwrap.json", "pnpm-lock.yaml",
    "yarn.lock", "bun.lock", "bun.lockb", "deno.lock", "Podfile.lock", "Gemfile.lock", "composer.lock", "poetry.lock", "uv.lock",
    "Pipfile.lock", "go.sum", "flake.lock", "packages.lock.json", "mix.lock", "pubspec.lock",
];
const GENERATED: [&str; 2] = ["alondra-derived", "linguist-generated"];

/// The git ids of a file a tree changed: empty for a file that is not there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Side {
    pub now: String,
    pub was: String,
    /// Not committed: git has no object for `now`, the worktree has the bytes.
    pub uncommitted: bool,
}

pub(super) struct Snapshot {
    pub head: String,
    pub fork: String,
    pub branch: Option<String>,
    pub files: BTreeMap<String, Side>,
}

fn said(root: &Path, args: &[&str]) -> Option<String> {
    git(root, args).ok().map(|bytes| String::from_utf8_lossy(&bytes).trim().to_owned()).filter(|answer| !answer.is_empty())
}

/// The newest commit `revision` shares with a branch its work is based on.
fn fork(root: &Path, revision: &str, bases: &[String]) -> String {
    let local = ["refs/heads/main".to_owned(), "refs/heads/master".to_owned()];
    let bases = if bases.is_empty() { &local[..] } else { bases };
    bases.iter().filter_map(|base| said(root, &["merge-base", revision, base]))
        .reduce(|kept, found| match said(root, &["merge-base", &kept, &found]) {
            Some(common) if common == kept => found,
            _ => kept,
        })
        .unwrap_or_else(|| revision.to_owned())
}

fn object(id: &str) -> String {
    if id.bytes().all(|byte| byte == b'0') { String::new() } else { id.to_owned() }
}

/// The regular files the commits between `from` and `to` changed.
fn between(root: &Path, from: &str, to: &str) -> Result<BTreeMap<String, Side>, String> {
    let listed = git(root, &["diff", "--raw", "-z", "--no-renames", "--no-abbrev", from, to])?;
    let mut entries = listed.split(|byte| *byte == 0);
    let mut found = BTreeMap::new();
    while let (Some(meta), Some(path)) = (entries.next(), entries.next()) {
        let meta = String::from_utf8_lossy(meta);
        if let [old_mode, new_mode, was, now, _] = meta.trim_start_matches(':').split(' ').collect::<Vec<_>>()[..]
            && [old_mode, new_mode].iter().all(|mode| matches!(*mode, "000000" | "100644" | "100755"))
        {
            found.insert(String::from_utf8_lossy(path).into_owned(), Side { now: object(now), was: object(was), uncommitted: false });
        }
    }
    Ok(found)
}

/// The files of `files` a program writes: lockfiles, the validation records, what the specs
/// settings ignore and what `.gitattributes` marks as generated.
fn written_by_programs(root: &Path, files: &[String]) -> Result<BTreeSet<String>, String> {
    let settings = engine::read_settings(std::fs::read(root.join(specs::SETTINGS_PATH)).ok().as_deref()).ok();
    let mut found: BTreeSet<String> = files.iter()
        .filter(|file| {
            LOCKFILES.contains(&file.rsplit('/').next().unwrap_or(file))
                || settings.as_ref().is_some_and(|settings| {
                    file.starts_with(&format!("{}/ledger/", settings.specs.dir)) || settings.specs.ignore.iter().any(|pattern| engine::matches(pattern, file))
                })
        })
        .cloned()
        .collect();
    for chunk in files.chunks(PATHS_PER_CALL) {
        let mut args = vec!["check-attr", "-z"];
        args.extend(GENERATED);
        args.push("--");
        args.extend(chunk.iter().map(String::as_str));
        let answer = git(root, &args)?;
        let fields: Vec<&[u8]> = answer.split(|byte| *byte == 0).collect();
        found.extend(fields.chunks_exact(3).filter(|one| matches!(one[2], b"set" | b"true")).map(|one| String::from_utf8_lossy(one[0]).into_owned()));
    }
    Ok(found)
}

impl Snapshot {
    pub(super) fn of(tree: &Tree) -> Result<Self, String> {
        match tree {
            Tree::Live(root) => Self::of_worktree(root),
            Tree::Released { repository, branch } => {
                let head = said(repository, &["rev-parse", "--verify", "--quiet", &format!("refs/heads/{branch}^{{commit}}")])
                    .ok_or_else(|| format!("the branch {branch} is not in its repository"))?;
                let default: Vec<String> = bases(repository).into_iter().take(1).collect();
                let fork = fork(repository, &head, &default);
                let files = between(repository, &fork, &head)?;
                Ok(Self { head, fork, branch: Some(branch.clone()), files })
            }
        }
    }

    fn of_worktree(root: &Path) -> Result<Self, String> {
        let checkout = look(root)?;
        let head = checkout.head;
        if head.is_empty() {
            return Err("git cannot read its commit".into());
        }
        let fork = fork(root, &head, &bases(root));
        let mut files = between(root, &fork, &head)?;
        let new: Vec<String> = checkout.dirty.keys().filter(|file| !files.contains_key(*file)).cloned().collect();
        let was = committed(root, &fork, &new)?;
        for (file, now) in checkout.dirty {
            if std::fs::symlink_metadata(root.join(&file)).is_ok_and(|found| !found.is_file()) {
                files.remove(&file);
                continue;
            }
            let side = files.entry(file.clone()).or_insert_with(|| Side { now: String::new(), was: was.get(&file).cloned().unwrap_or_default(), uncommitted: true });
            side.now = now;
            side.uncommitted = true;
        }
        files.retain(|_, side| side.now != side.was);
        let paths: Vec<String> = files.keys().cloned().collect();
        for file in written_by_programs(root, &paths)? {
            files.remove(&file);
        }
        let branch = said(root, &["symbolic-ref", "--quiet", "--short", "HEAD"]);
        Ok(Self { head, fork, branch, files })
    }
}
