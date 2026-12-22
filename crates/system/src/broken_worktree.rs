// implements: task-close
//! A task's folder that is there and is no longer a git worktree: a program that was still writing
//! made it again after Alondra removed it, or its `.git` file was lost. It is made whole at its
//! path and nothing found in it is lost: what the branch does not have goes back to its place, and
//! what differs from the branch goes to `alondra-recovered/`, which git lists as untracked.
use crate::worktree::{git, kept_for_worktrees, settled};
use std::io::{ErrorKind, Result};
use std::path::{Path, PathBuf};

const RECOVERED: &str = "alondra-recovered";

/// Whether the task worktree `dir` is, or lies inside of, has to be made whole. A folder that is not
/// where Alondra keeps task worktrees, one that is gone and a link are never broken.
pub fn is_broken(dir: &Path) -> bool {
    let Some(top) = dir.ancestors().find(|folder| kept_for_worktrees(folder)) else { return false };
    std::fs::symlink_metadata(top).is_ok_and(|meta| meta.is_dir()) && (!has_git(top) || !set_aside_of(top).is_empty())
}

/// Anything but a certain no is a yes: a folder that cannot be read is not repaired on a guess.
fn has_git(top: &Path) -> bool {
    match std::fs::symlink_metadata(top.join(".git")) {
        Err(why) => why.kind() != ErrorKind::NotFound,
        Ok(meta) if meta.is_file() => std::fs::read_to_string(top.join(".git"))
            .map_or(true, |link| link.trim().strip_prefix("gitdir:").is_some_and(|record| top.join(record.trim()).exists())),
        Ok(_) => true,
    }
}

/// What there is left to do once `mend` looked at a broken folder.
pub(crate) enum Mended {
    /// It is a worktree again, with everything it had.
    InPlace,
    /// Git has no record of it: what it held is beside it, and the worktree has to be made.
    SetAside,
}

/// Makes the broken worktree `top` of the repository `repository` whole from git's own record of it,
/// or sets what it holds aside so that git can make it again.
pub(crate) async fn mend(repository: &Path, top: &Path) -> std::result::Result<Mended, String> {
    let failed = |why: std::io::Error| format!("could not make {} whole: {why}", top.display());
    if !has_git(top) {
        let common = git(repository, &["rev-parse", "--path-format=absolute", "--git-common-dir"]).await
            .ok_or_else(|| format!("git could not read the repository {}", repository.display()))?;
        let Some(record) = record_of(Path::new(&common), top).map_err(failed)? else {
            set_aside(top).map_err(failed)?;
            return Ok(Mended::SetAside);
        };
        std::fs::write(top.join(".git"), format!("gitdir: {}\n", record.display())).map_err(failed)?;
        if git(top, &["checkout-index", "--all", "--quiet"]).await.is_none() {
            log!("git could not write back every missing file of {}", top.display());
        }
        log!("{} had lost its .git file: it was written again from git's record", top.display());
    }
    put_back(top).await?;
    Ok(Mended::InPlace)
}

/// Puts what was set aside of the worktree `top`, which git made again, back in it.
pub(crate) async fn put_back(top: &Path) -> std::result::Result<(), String> {
    let place = top.to_path_buf();
    let shown = top.display().to_string();
    alondra_core::clock::spawn_blocking(move || {
        for aside in set_aside_of(&place) {
            let mut kept = 0;
            return_files(&aside, &place, &place, Path::new(""), &mut kept)?;
            log!("put back what the folder {} held before it was made again; {kept} file(s) that differ from its branch are in {RECOVERED}/", place.display());
        }
        Ok(())
    }).await.unwrap_or_else(|why| Err(std::io::Error::other(why.to_string())))
        .map_err(|why| format!("could not put back what {shown} held: {why}"))
}

/// Git's record of the worktree whose folder is `top`.
fn record_of(common: &Path, top: &Path) -> Result<Option<PathBuf>> {
    let records = match std::fs::read_dir(common.join("worktrees")) {
        Ok(records) => records,
        Err(why) if why.kind() == ErrorKind::NotFound => return Ok(None),
        Err(why) => return Err(why),
    };
    let wanted = settled(&top.join(".git"));
    for record in records {
        let admin = record?.path();
        let Ok(gitdir) = std::fs::read_to_string(admin.join("gitdir")) else { continue };
        if settled(&admin.join(gitdir.trim())) == wanted && admin.join("HEAD").is_file() && admin.join("index").is_file() {
            return Ok(Some(admin));
        }
    }
    Ok(None)
}

fn aside_name(top: &Path) -> Option<String> {
    Some(format!(".{}.leftover", top.file_name()?.to_str()?))
}

/// The folders that hold what was set aside of `top`, the latest first: emptied in that order, the
/// ones left by a stop halfway are still found.
fn set_aside_of(top: &Path) -> Vec<PathBuf> {
    let Some((name, parent)) = aside_name(top).zip(top.parent()) else { return vec![] };
    let mut found: Vec<PathBuf> = (0..).map(|n| parent.join(numbered(&name, n))).take_while(|aside| std::fs::symlink_metadata(aside).is_ok()).collect();
    found.reverse();
    found
}

fn numbered(name: &str, n: usize) -> String {
    if n == 0 { name.to_owned() } else { format!("{name}-{n}") }
}

fn set_aside(top: &Path) -> Result<()> {
    if std::fs::remove_dir(top).is_ok() {
        return Ok(());
    }
    let (name, parent) = aside_name(top).zip(top.parent()).ok_or_else(|| std::io::Error::other("it has no folder name"))?;
    let free = (0..).map(|n| parent.join(numbered(&name, n))).find(|aside| std::fs::symlink_metadata(aside).is_err()).expect("a free name");
    std::fs::rename(top, free)
}

/// Moves what `from` holds to `to`, the same folder of the worktree `top`, and removes `from`.
/// `inside` is the path of both in the worktree; `kept` counts what went to `alondra-recovered/`.
fn return_files(from: &Path, to: &Path, top: &Path, inside: &Path, kept: &mut usize) -> Result<()> {
    writable(from)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let (held, inside) = (entry.path(), inside.join(entry.file_name()));
        let place = to.join(entry.file_name());
        let meta = std::fs::symlink_metadata(&held)?;
        if inside == Path::new(".git") {
            std::fs::remove_file(&held)?;
            continue;
        }
        if meta.is_dir() {
            writable(&held)?;
        }
        match std::fs::symlink_metadata(&place) {
            Err(why) if why.kind() == ErrorKind::NotFound => std::fs::rename(&held, &place)?,
            Err(why) => return Err(why),
            Ok(there) if there.is_dir() && meta.is_dir() => return_files(&held, &place, top, &inside, kept)?,
            Ok(_) if same(&held, &place)? => std::fs::remove_file(&held)?,
            Ok(_) => {
                let wanted = top.join(RECOVERED).join(&inside);
                let parent = wanted.parent().unwrap_or(top);
                std::fs::create_dir_all(parent)?;
                let name = entry.file_name().to_string_lossy().into_owned();
                let free = (0..).map(|n| parent.join(numbered(&name, n))).find(|free| std::fs::symlink_metadata(free).is_err()).expect("a free name");
                std::fs::rename(&held, free)?;
                *kept += 1;
            }
        }
    }
    std::fs::remove_dir(from)
}

fn writable(dir: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let mode = std::fs::symlink_metadata(dir)?.permissions().mode();
    if mode & 0o700 == 0o700 { Ok(()) } else { std::fs::set_permissions(dir, std::fs::Permissions::from_mode(mode | 0o700)) }
}

fn same(one: &Path, other: &Path) -> Result<bool> {
    let (a, b) = (std::fs::symlink_metadata(one)?, std::fs::symlink_metadata(other)?);
    if a.is_symlink() && b.is_symlink() {
        return Ok(std::fs::read_link(one)? == std::fs::read_link(other)?);
    }
    Ok(a.is_file() && b.is_file() && a.len() == b.len() && std::fs::read(one)? == std::fs::read(other)?)
}
