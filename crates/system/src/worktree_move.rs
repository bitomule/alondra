// implements: worktree-volume
//! Moves a worktree to the configured worktrees folder, on another volume or not: a full copy, compared
//! with the original file by file and by what git says of both, before git's record and the task's
//! path point at it. The original goes last. Whatever fails before that leaves it as it was.
use crate::disk::Tally;
use crate::worktree::{git, remove_tree};
use alondra_core::options::WorktreesRoot;
use alondra_engine_ports::worktrees::{Relocated, Relocation};
use alondra_foundation::outside::AsyncCommand as Command;
use std::collections::{BTreeMap, HashMap};
use std::ffi::CString;
use std::fs::{Metadata, symlink_metadata};
use std::io::{ErrorKind, Read, Result as Io};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

/// Moves the worktree at `from` as `relocation` asks.
pub async fn relocate(from: &Path, relocation: &Relocation<'_>) -> Result<Relocated, String> {
    relocate_with(from, relocation, || {}).await
}

async fn relocate_with(from: &Path, relocation: &Relocation<'_>, once_copied: impl FnOnce() + Send + 'static) -> Result<Relocated, String> {
    let real = from.canonicalize().map_err(|why| format!("{} cannot be read: {why}", from.display()))?;
    let repository = main_checkout_of(&real).await?;
    let folder = claim(relocation.root, &repository).await?;
    let to = folder.join(relocation.name);
    let link = symlink_metadata(from).is_ok_and(|meta| meta.file_type().is_symlink());
    if real == to {
        (relocation.record)(&to)?;
        return Ok(Relocated { path: to, freed: 0, left: link.then(|| std::fs::remove_file(from).err()).flatten().map(|why| why.to_string()) });
    }
    clear_earlier(&real, &to)?;
    let staging = beside(&to, "arriving")?;
    discard(&staging)?;

    let before = blocking({ let real = real.clone(); move || Stamp::of(&real) }).await?.map_err(|why| format!("could not read {}: {why}", real.display()))?;
    (relocation.room)(before.bytes)?;
    let arrived = copied_and_checked(&real, &staging, &before, once_copied).await;
    let links = match arrived {
        Ok(links) => links,
        Err(why) => {
            discard_logged(&staging);
            return Err(why);
        }
    };

    let record = crate::worktrees_root::stored(&to).ok_or_else(|| format!("{} is no folder of worktrees", folder.display()));
    let placed = match record {
        Ok(record) => crate::worktrees_root::hold(&to, &record).await.and_then(|held| {
            std::fs::rename(&staging, &to).map_err(|why| format!("could not put the copy at {}: {why}", to.display()))?;
            held.check()
        }),
        Err(why) => Err(why),
    };
    let pointed = placed.and_then(|()| links.iter().try_for_each(|link| link.point_at(&to)));
    let recorded = match pointed {
        Ok(()) => (relocation.record)(&to),
        Err(why) => Err(why),
    };
    if let Err(why) = recorded {
        for link in &links {
            if let Err(why) = link.point_at(&real) {
                log!("{why}");
            }
        }
        discard_logged(&staging);
        discard_logged(&to);
        return Err(why);
    }
    let deleted = blocking({ let from = from.to_path_buf(); move || delete_original(&from, &real) }).await?;
    let freed = *deleted.as_ref().unwrap_or(&0);
    Ok(Relocated { path: to, freed, left: deleted.err().map(|why| why.to_string()) })
}

/// Deletes the original at `from` of a worktree that a daemon stopped short of deleting once it was
/// recorded at `to`. A folder at `from` that is not that original stays: something made it later.
pub async fn finish(from: &Path, to: &Path) -> Result<(), String> {
    let (from, to) = (from.to_path_buf(), to.to_path_buf());
    blocking(move || {
        discard(&beside(&from, "moved")?)?;
        let Ok(real) = from.canonicalize() else { return remove_link(&from).map_err(|why| why.to_string()) };
        discard(&beside(&real, "moved")?)?;
        let link = symlink_metadata(&from).is_ok_and(|meta| meta.file_type().is_symlink());
        if real == to {
            return if link { remove_link(&from).map_err(|why| why.to_string()) } else { Ok(()) };
        }
        match (admin_of(&real), admin_of(&to)) {
            (Some(old), Some(new)) if old == new => delete_original(&from, &real).map(drop).map_err(|why| format!("could not delete {}: {why}", from.display())),
            _ => Ok(()),
        }
    }).await?
}

/// Where the worktree that was at `from`, whose folder is gone, has to be made again.
pub async fn place(from: &Path, root: &WorktreesRoot, name: &str) -> Result<PathBuf, String> {
    let repository = crate::worktrees_root::repository(from)
        .or_else(|| from.parent().filter(|parent| parent.ends_with(".claude/worktrees"))?.parent()?.parent().map(Path::to_path_buf))
        .ok_or_else(|| format!("{} is not where Alondra keeps worktrees", from.display()))?;
    let to = claim(root, &repository).await?.join(name);
    match symlink_metadata(&to) {
        Err(why) if why.kind() == ErrorKind::NotFound => {}
        Err(why) => return Err(format!("{} cannot be read: {why}", to.display())),
        Ok(_) => return Err(format!("{} already exists", to.display())),
    }
    // Git keeps a branch for the folder it was last in, also one that is gone.
    let common = git(&repository, &["rev-parse", "--path-format=absolute", "--git-common-dir"]).await
        .ok_or_else(|| format!("git could not read the repository {}", repository.display()))?;
    crate::worktree::forget_missing(Path::new(&common), &[from]).map_err(|why| format!("could not delete git's record of {}: {why}", from.display()))?;
    Ok(to)
}

async fn claim(root: &WorktreesRoot, repository: &Path) -> Result<PathBuf, String> {
    let (root, repository) = (root.clone(), repository.to_path_buf());
    blocking(move || crate::worktrees_root::directory(&root, &repository)).await?
}

async fn blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Result<T, String> {
    alondra_core::clock::spawn_blocking(work).await.map_err(|why| format!("the move of a worktree stopped: {why}"))
}

async fn main_checkout_of(worktree: &Path) -> Result<PathBuf, String> {
    let common = git(worktree, &["rev-parse", "--path-format=absolute", "--git-common-dir"]).await.map(PathBuf::from);
    let top = git(worktree, &["rev-parse", "--path-format=absolute", "--show-toplevel"]).await.map(PathBuf::from);
    if !worktree.join(".git").is_file() || top.and_then(|top| top.canonicalize().ok()).as_deref() != Some(worktree) {
        return Err(format!("{} is not the top of a linked worktree", worktree.display()));
    }
    common.filter(|common| common.file_name().is_some_and(|name| name == ".git")).and_then(|common| common.parent().map(Path::to_path_buf))
        .ok_or_else(|| format!("{} belongs to no main checkout", worktree.display()))
}

/// What a move that was cut left at `to` goes: a copy that git's own record of `real` names or that
/// names it. Anything else there is somebody's and stops the move.
fn clear_earlier(real: &Path, to: &Path) -> Result<(), String> {
    match symlink_metadata(to) {
        Err(why) if why.kind() == ErrorKind::NotFound => return Ok(()),
        Err(why) => return Err(format!("{} cannot be read: {why}", to.display())),
        Ok(_) => {}
    }
    let (Some(ours), Some(theirs)) = (admin_of(real), admin_of(to)) else { return Err(format!("{} already exists", to.display())) };
    if ours != theirs {
        return Err(format!("{} is another worktree", to.display()));
    }
    for link in Links::found(real)? {
        link.point_at(real)?;
    }
    discard(to)
}

/// Copies the worktree at `from` to `to` and proves the copy: the same files, the same git state, and
/// an original nobody changed meanwhile.
async fn copied_and_checked(from: &Path, to: &Path, before: &Stamp, once_copied: impl FnOnce() + Send + 'static) -> Result<Vec<Link>, String> {
    let (source, copy) = (from.to_path_buf(), to.to_path_buf());
    let links = blocking(move || {
        let links = Links::found(&source)?;
        copy_tree(&source, &copy).map_err(|why| format!("could not copy {} to {}: {why}", source.display(), copy.display()))?;
        once_copied();
        compare(&source, &copy)?;
        for link in &links {
            link.write_absolute(&copy)?;
        }
        Ok::<_, String>(links)
    }).await??;
    for link in &links {
        let (there, here) = (from.join(&link.inside), to.join(&link.inside));
        let (original, copied) = (state_of(&there).await?, state_of(&here).await?);
        if original != copied {
            return Err(format!("git does not see in the copy of {} what it sees in the original", there.display()));
        }
    }
    let source = from.to_path_buf();
    let after = blocking(move || Stamp::of(&source)).await?.map_err(|why| format!("could not read {} again: {why}", from.display()))?;
    if after.entries != before.entries {
        return Err(format!("{} changed while it was copied", from.display()));
    }
    Ok(links)
}

/// What git says of the checkout at `dir`: its commit, its branch and every changed, untracked and
/// ignored path. Nothing is written, not even git's index.
async fn state_of(dir: &Path) -> Result<Vec<u8>, String> {
    let out = Command::new("git").arg("-C").arg(dir)
        .args(["--no-optional-locks", "-c", "core.fsmonitor=false", "status", "--porcelain=v2", "--branch", "--untracked-files=all", "--ignored", "-z"])
        .kill_on_drop(true).output().await.map_err(|why| format!("git could not run: {why}"))?;
    if !out.status.success() {
        return Err(format!("git could not read {}: {}", dir.display(), String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(out.stdout)
}

/// Git's record of the linked worktree whose folder is `top`: `<common>/worktrees/<id>`.
fn admin_of(top: &Path) -> Option<PathBuf> {
    let link = std::fs::read_to_string(top.join(".git")).ok()?;
    top.join(link.trim().strip_prefix("gitdir:")?.trim()).canonicalize().ok()
}

/// A linked worktree the moved folder is or holds, and git's record of it, which names its place.
struct Link {
    inside: PathBuf,
    admin: PathBuf,
}

impl Link {
    fn point_at(&self, top: &Path) -> Result<(), String> {
        let place = top.join(&self.inside).join(".git");
        let file = self.admin.join("gitdir");
        let next = self.admin.join("gitdir.next");
        let mut line = place.into_os_string();
        line.push("\n");
        std::fs::write(&next, line.as_bytes()).and_then(|()| std::fs::rename(&next, &file))
            .map_err(|why| format!("could not point git's record {} at {}: {why}", self.admin.display(), top.display()))
    }

    /// A `.git` written relative to its folder names nothing from another one.
    fn write_absolute(&self, top: &Path) -> Result<(), String> {
        let file = top.join(&self.inside).join(".git");
        let failed = |why: std::io::Error| format!("could not write {}: {why}", file.display());
        let link = std::fs::read_to_string(&file).map_err(failed)?;
        if link.trim().strip_prefix("gitdir:").is_some_and(|admin| Path::new(admin.trim()).is_absolute()) {
            return Ok(());
        }
        std::fs::write(&file, format!("gitdir: {}\n", self.admin.display())).map_err(failed)
    }
}

struct Links;

impl Links {
    /// Every linked worktree in the folder `top`, itself the first. Git cannot move a worktree with
    /// submodules, whose records name its place in ways of their own.
    fn found(top: &Path) -> Result<Vec<Link>, String> {
        let mut links = vec![];
        let mut folders = vec![PathBuf::new()];
        while let Some(inside) = folders.pop() {
            let dir = top.join(&inside);
            let entries = std::fs::read_dir(&dir).map_err(|why| format!("could not read {}: {why}", dir.display()))?;
            for entry in entries {
                let entry = entry.map_err(|why| format!("could not read {}: {why}", dir.display()))?;
                let kind = entry.file_type().map_err(|why| format!("could not read {}: {why}", entry.path().display()))?;
                if kind.is_dir() && entry.file_name() != ".git" {
                    folders.push(inside.join(entry.file_name()));
                } else if kind.is_file() && entry.file_name() == ".git" && let Some(admin) = admin_of(&dir) {
                    if !admin.join("gitdir").is_file() {
                        return Err(format!("{} is a submodule, and git cannot move a worktree that has one", dir.display()));
                    }
                    links.push(Link { inside: inside.clone(), admin });
                }
            }
        }
        links.sort_by(|a, b| a.inside.cmp(&b.inside));
        Ok(links)
    }
}

/// What tells that something changed in a folder: each entry's kind, permissions, length, identity and time.
struct Stamp {
    entries: BTreeMap<PathBuf, (u32, u64, u64, i64, i64)>,
    bytes: u64,
}

impl Stamp {
    fn of(top: &Path) -> Io<Self> {
        let (mut entries, mut tally) = (BTreeMap::new(), Tally::default());
        let mut left = vec![PathBuf::new()];
        while let Some(inside) = left.pop() {
            let path = top.join(&inside);
            let meta = symlink_metadata(&path)?;
            tally.add(&meta);
            if meta.is_dir() {
                for entry in std::fs::read_dir(&path)? {
                    left.push(inside.join(entry?.file_name()));
                }
            }
            entries.insert(inside, (meta.mode(), if meta.is_dir() { 0 } else { meta.len() }, meta.ino(), meta.mtime(), meta.mtime_nsec()));
        }
        Ok(Self { entries, bytes: tally.bytes() })
    }
}

/// A socket or a pipe lives with the process that made it: a copy of it is nothing.
fn kept(meta: &Metadata) -> bool {
    meta.is_dir() || meta.is_file() || meta.file_type().is_symlink()
}

fn copy_tree(from: &Path, to: &Path) -> Io<()> {
    copy_entry(from, to, &symlink_metadata(from)?, &mut HashMap::new())
}

fn copy_entry(from: &Path, to: &Path, meta: &Metadata, linked: &mut HashMap<(u64, u64), PathBuf>) -> Io<()> {
    if !kept(meta) {
        return Ok(());
    }
    if !meta.is_dir() {
        if meta.nlink() > 1 {
            if let Some(first) = linked.get(&(meta.dev(), meta.ino())) {
                return std::fs::hard_link(first, to);
            }
            linked.insert((meta.dev(), meta.ino()), to.to_path_buf());
        }
        return copy_file(from, to, meta);
    }
    std::fs::DirBuilder::new().mode(0o700).create(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let path = entry.path();
        copy_entry(&path, &to.join(entry.file_name()), &symlink_metadata(&path)?, linked)
            .map_err(|why| std::io::Error::new(why.kind(), format!("{}: {why}", path.display())))?;
    }
    copy_attributes(from, to, meta)
}

#[cfg(target_os = "macos")]
fn native_copy(from: &Path, to: &Path, flags: libc::copyfile_flags_t) -> Io<()> {
    let (from, to) = (CString::new(from.as_os_str().as_bytes())?, CString::new(to.as_os_str().as_bytes())?);
    match unsafe { libc::copyfile(from.as_ptr(), to.as_ptr(), std::ptr::null_mut(), flags | libc::COPYFILE_NOFOLLOW) } {
        0 => Ok(()),
        _ => Err(std::io::Error::last_os_error()),
    }
}

#[cfg(target_os = "macos")]
const ATTRIBUTES: libc::copyfile_flags_t = libc::COPYFILE_ACL | libc::COPYFILE_STAT | libc::COPYFILE_XATTR;

#[cfg(target_os = "macos")]
fn copy_file(from: &Path, to: &Path, _: &Metadata) -> Io<()> {
    native_copy(from, to, ATTRIBUTES | libc::COPYFILE_DATA | libc::COPYFILE_EXCL)
}

#[cfg(target_os = "macos")]
fn copy_attributes(from: &Path, to: &Path, _: &Metadata) -> Io<()> {
    native_copy(from, to, ATTRIBUTES)
}

#[cfg(not(target_os = "macos"))]
fn copy_file(from: &Path, to: &Path, meta: &Metadata) -> Io<()> {
    if meta.file_type().is_symlink() {
        return std::os::unix::fs::symlink(std::fs::read_link(from)?, to);
    }
    std::fs::copy(from, to)?;
    copy_attributes(from, to, meta)
}

#[cfg(not(target_os = "macos"))]
fn copy_attributes(_: &Path, to: &Path, meta: &Metadata) -> Io<()> {
    let to = CString::new(to.as_os_str().as_bytes())?;
    let times = [libc::timespec { tv_sec: meta.atime(), tv_nsec: meta.atime_nsec() }, libc::timespec { tv_sec: meta.mtime(), tv_nsec: meta.mtime_nsec() }];
    if unsafe { libc::utimensat(libc::AT_FDCWD, to.as_ptr(), times.as_ptr(), libc::AT_SYMLINK_NOFOLLOW) } != 0
        || unsafe { libc::chmod(to.as_ptr(), meta.mode() as libc::mode_t & 0o7777) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

/// Reads both folders whole and says the first thing that is not the same in them.
fn compare(from: &Path, to: &Path) -> Result<(), String> {
    let unreadable = |path: &Path, why: std::io::Error| format!("could not read {}: {why}", path.display());
    let (one, other) = (symlink_metadata(from).map_err(|why| unreadable(from, why))?, symlink_metadata(to).map_err(|why| unreadable(to, why))?);
    let differs = |what: &str| Err(format!("the copy of {} has another {what}", from.display()));
    if one.file_type() != other.file_type() {
        return differs("kind");
    }
    if one.file_type().is_symlink() {
        return if std::fs::read_link(from).ok() == std::fs::read_link(to).ok() { Ok(()) } else { differs("target") };
    }
    if one.permissions().mode() != other.permissions().mode() {
        return differs("set of permissions");
    }
    if (one.mtime(), one.mtime_nsec()) != (other.mtime(), other.mtime_nsec()) {
        return differs("modification time");
    }
    if one.is_file() {
        return if one.len() == other.len() && same_bytes(from, to).map_err(|why| unreadable(from, why))? { Ok(()) } else { differs("content") };
    }
    let names = |dir: &Path| -> Io<Vec<std::ffi::OsString>> {
        let mut names = vec![];
        for entry in std::fs::read_dir(dir)? {
            let entry = entry?;
            if kept(&symlink_metadata(entry.path())?) {
                names.push(entry.file_name());
            }
        }
        names.sort();
        Ok(names)
    };
    let inside = names(from).map_err(|why| unreadable(from, why))?;
    if inside != names(to).map_err(|why| unreadable(to, why))? {
        return differs("list of files");
    }
    inside.iter().try_for_each(|name| compare(&from.join(name), &to.join(name)))
}

fn same_bytes(one: &Path, other: &Path) -> Io<bool> {
    let (mut one, mut other) = (std::fs::File::open(one)?, std::fs::File::open(other)?);
    let (mut a, mut b) = (vec![0; 256 * 1024], vec![0; 256 * 1024]);
    loop {
        let read = one.read(&mut a)?;
        if read == 0 {
            return Ok(other.read(&mut b)? == 0);
        }
        match other.read_exact(&mut b[..read]) {
            Err(why) if why.kind() == ErrorKind::UnexpectedEof => return Ok(false),
            Err(why) => return Err(why),
            Ok(()) if a[..read] != b[..read] => return Ok(false),
            Ok(()) => {}
        }
    }
}

fn beside(top: &Path, what: &str) -> Result<PathBuf, String> {
    let name = top.file_name().and_then(|name| name.to_str()).ok_or_else(|| format!("{} has no folder name", top.display()))?;
    Ok(top.with_file_name(format!(".{name}.{what}")))
}

fn discard(path: &Path) -> Result<(), String> {
    remove_tree(path).map(drop).map_err(|why| format!("could not delete {}: {why}", path.display()))
}

fn discard_logged(path: &Path) {
    if let Err(why) = discard(path) {
        log!("{why}");
    }
}

fn remove_link(link: &Path) -> Io<()> {
    match symlink_metadata(link) {
        Ok(meta) if meta.file_type().is_symlink() => std::fs::remove_file(link),
        _ => Ok(()),
    }
}

/// The original goes in one rename, under a name nothing takes for a worktree, and then its files.
/// Returns the space they gave back to the disk.
fn delete_original(from: &Path, real: &Path) -> Io<u64> {
    let aside = beside(real, "moved").map_err(std::io::Error::other)?;
    remove_tree(&aside)?;
    std::fs::rename(real, &aside)?;
    remove_link(from)?;
    remove_tree(&aside)
}

#[cfg(test)]
#[path = "worktree_move_tests.rs"]
mod tests;
