// implements: worktree-volume/shared-files
//! A new worktree shares on disk the files it has in common with another open checkout of its
//! repository: they are cloned, so both use the same space until one of them changes the file. A
//! clone is only a head start: git checks the content of each one against the commit and writes
//! what is missing or does not match, so whatever fails here costs space and nothing else.
use crate::launch_worktree::{git, git_bytes};
use alondra_core::clock;
use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::io::Result as Io;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

/// How a file is cloned and which disk a folder is on.
#[derive(Clone, Copy)]
pub(crate) struct Disk {
    pub clone: fn(&Path, &Path) -> Io<()>,
    pub device: fn(&Path) -> Option<u64>,
}

pub(crate) const DISK: Disk = Disk { clone: clone_file, device };

/// The open checkout of the repository at `top`, on the disk `dir` will be on, that differs in the
/// fewest files from the commit `start`. None when there is none, or when git here changes files as
/// it writes them, so that a copy proves nothing.
pub(crate) async fn closest(top: &Path, dir: &Path, start: &str, disk: Disk) -> Option<PathBuf> {
    if converts_every_file(top).await? {
        return None;
    }
    let commit = git(top, &["rev-parse", "--verify", "--quiet", &format!("{start}^{{commit}}")]).await?;
    let here = dir.ancestors().skip(1).find_map(disk.device)?;
    let mut known: HashMap<String, usize> = HashMap::new();
    let mut best: Option<(usize, PathBuf)> = None;
    for (checkout, head) in checkouts(top).await? {
        if (disk.device)(&checkout) != Some(here) {
            continue;
        }
        let differ = match known.get(&head) {
            Some(differ) => *differ,
            None => {
                let Some(names) = git_bytes(top, &["diff-tree", "-r", "-z", "--name-only", "--no-renames", &head, &commit], None).await else { continue };
                let differ = fields(&names).count();
                known.insert(head, differ);
                differ
            }
        };
        if best.as_ref().is_none_or(|(least, _)| differ < *least) {
            best = Some((differ, checkout));
        }
        if differ == 0 {
            break;
        }
    }
    best.map(|(_, checkout)| checkout)
}

/// The checkouts git lists for the repository, each with the commit it is on.
async fn checkouts(top: &Path) -> Option<Vec<(PathBuf, String)>> {
    let listed = git(top, &["worktree", "list", "--porcelain"]).await?;
    Some(listed.split("\n\n").filter_map(|record| {
        let field = |name: &str| record.lines().find_map(|line| line.strip_prefix(name));
        Some((PathBuf::from(field("worktree ")?), field("HEAD ")?.to_owned()))
    }).collect())
}

async fn converts_every_file(top: &Path) -> Option<bool> {
    let listed = git_bytes(top, &["config", "--list", "-z"], None).await?;
    let mut settings = HashMap::new();
    for setting in fields(&listed) {
        let setting = String::from_utf8_lossy(setting);
        let (name, value) = setting.split_once('\n').unwrap_or((setting.as_ref(), "true"));
        settings.insert(name.to_ascii_lowercase(), value.to_ascii_lowercase());
    }
    let is = |name: &str, values: &[&str]| settings.get(name).is_some_and(|value| values.contains(&value.as_str()));
    let yes = &["true", "yes", "on", "1"];
    Some(is("core.sparsecheckout", yes) || is("core.autocrlf", yes) || is("core.eol", &["crlf"]))
}

/// Clones into the worktree at `dir`, which git made with no files, the ones its commit has and the
/// checkout `source` holds in the same version, and has git check them. Says how many it cloned.
pub(crate) async fn share(source: &Path, dir: &Path, disk: Disk) -> Option<usize> {
    git(dir, &["read-tree", "HEAD"]).await?;
    let wanted = tracked(dir).await?;
    let held = tracked(source).await?;
    let common: Vec<Vec<u8>> = wanted.iter().filter(|(path, version)| held.get(*path) == Some(version)).map(|(path, _)| path.clone()).collect();
    let files = as_committed(dir, common, &wanted).await?;
    let (from, to) = (source.to_path_buf(), dir.to_path_buf());
    let cloned = clock::spawn_blocking(move || clone_files(&from, &to, &files, disk.clone)).await.ok()?.ok()?;
    // It ends with an error when a file does not match, which the checkout that follows writes.
    git(dir, &["update-index", "-q", "--refresh"]).await;
    Some(cloned)
}

#[derive(PartialEq)]
struct Version {
    executable: bool,
    blob: Vec<u8>,
}

/// The regular files in the index of the checkout at `dir`, each with its version.
async fn tracked(dir: &Path) -> Option<HashMap<Vec<u8>, Version>> {
    let listed = git_bytes(dir, &["ls-files", "--stage", "-z"], None).await?;
    Some(fields(&listed).filter_map(|entry| {
        let tab = entry.iter().position(|byte| *byte == b'\t')?;
        let mut about = entry[..tab].split(|byte| *byte == b' ');
        let (mode, blob, stage) = (about.next()?, about.next()?, about.next()?);
        let executable = match mode {
            b"100644" => false,
            b"100755" => true,
            _ => return None,
        };
        (stage == b"0").then(|| (entry[tab + 1..].to_vec(), Version { executable, blob: blob.to_vec() }))
    }).collect())
}

/// A file whose bytes in a checkout are those of the commit.
struct Plain {
    path: Vec<u8>,
    executable: bool,
    /// The length it must have, when git takes files with other line ends for the same.
    length: Option<u64>,
}

/// The files of `paths` that git writes byte for byte. One with a filter, another encoding, CRLF
/// line ends or an expanded `$Id$` is left for git to write.
async fn as_committed(dir: &Path, paths: Vec<Vec<u8>>, versions: &HashMap<Vec<u8>, Version>) -> Option<Vec<Plain>> {
    if paths.is_empty() {
        return Some(vec![]);
    }
    let asked = git_bytes(dir, &["check-attr", "--cached", "-z", "--stdin", "filter", "ident", "working-tree-encoding", "eol", "text", "crlf"], Some(joined(&paths, 0))).await?;
    let (mut converted, mut text) = (HashSet::new(), HashSet::new());
    let answers: Vec<&[u8]> = asked.split(|byte| *byte == 0).collect();
    for answer in answers.chunks_exact(3) {
        let [path, attribute, value] = answer else { continue };
        match (*attribute, *value) {
            (_, b"unspecified" | b"unset") => {}
            (b"eol", b"lf") | (b"text" | b"crlf", _) => { text.insert(path.to_vec()); }
            _ => { converted.insert(path.to_vec()); }
        }
    }
    let every_text = git(dir, &["config", "core.autocrlf"]).await.is_some_and(|value| value.eq_ignore_ascii_case("input"));
    let plain: Vec<Vec<u8>> = paths.into_iter().filter(|path| !converted.contains(path)).collect();
    let checked: Vec<&Vec<u8>> = plain.iter().filter(|path| every_text || text.contains(*path)).collect();
    let lengths = if checked.is_empty() { HashMap::new() } else { lengths(dir, checked, versions).await? };
    Some(plain.into_iter().filter_map(|path| {
        let length = lengths.get(&path).copied();
        Some(Plain { executable: versions.get(&path)?.executable, length, path })
    }).collect())
}

/// The length each file of `paths` has in its commit.
async fn lengths(dir: &Path, paths: Vec<&Vec<u8>>, versions: &HashMap<Vec<u8>, Version>) -> Option<HashMap<Vec<u8>, u64>> {
    let blobs: Vec<Vec<u8>> = paths.iter().filter_map(|path| Some(versions.get(*path)?.blob.clone())).collect();
    let answered = git_bytes(dir, &["cat-file", "--batch-check=%(objectsize)"], Some(joined(&blobs, b'\n'))).await?;
    let sizes: Vec<u64> = String::from_utf8(answered).ok()?.lines().map(|line| line.parse().ok()).collect::<Option<_>>()?;
    (sizes.len() == paths.len()).then(|| paths.into_iter().cloned().zip(sizes).collect())
}

fn joined(parts: &[Vec<u8>], end: u8) -> Vec<u8> {
    parts.iter().flat_map(|part| part.iter().copied().chain([end])).collect()
}

fn fields(output: &[u8]) -> impl Iterator<Item = &[u8]> {
    output.split(|byte| *byte == 0).filter(|field| !field.is_empty())
}

/// How many files are cloned at once. Git checks them one after another and spends more time waiting
/// for the disk than checking: read here first, they are in memory when it comes to them.
const AT_ONCE: usize = 4;

/// Clones each of `files` from `from` to `to`, and leaves out what git did not write as it is
/// there: other permissions, another length, or a file that is gone.
fn clone_files(from: &Path, to: &Path, files: &[Plain], clone: fn(&Path, &Path) -> Io<()>) -> Io<usize> {
    let regular = std::fs::symlink_metadata(to.join(".git"))?.permissions().mode() & 0o777;
    let executable = regular | (regular & 0o444) >> 2;
    let mut made = HashSet::from([PathBuf::new()]);
    for file in files {
        make_folders(to, Path::new(OsStr::from_bytes(&file.path)), &mut made)?;
    }
    let cloned = |file: &Plain| {
        let inside = Path::new(OsStr::from_bytes(&file.path));
        let (source, place) = (from.join(inside), to.join(inside));
        let mode = if file.executable { executable } else { regular };
        let as_written = std::fs::symlink_metadata(&source).is_ok_and(|meta| {
            meta.is_file() && meta.permissions().mode() & 0o7777 == mode && !flagged(&meta) && file.length.is_none_or(|length| length == meta.len())
        });
        as_written && clone(&source, &place).is_ok() && read_through(&place).is_ok()
    };
    let next = AtomicUsize::new(0);
    let clone_the_rest = || std::iter::from_fn(|| files.get(next.fetch_add(1, Ordering::Relaxed))).filter(|file| cloned(file)).count();
    Ok(clock::scope(|scope| {
        let at_work: Vec<_> = (0..AT_ONCE).map(|_| scope.spawn(clone_the_rest)).collect();
        at_work.into_iter().map(|thread| thread.join().unwrap_or(0)).sum()
    }))
}

fn read_through(file: &Path) -> Io<()> {
    let mut file = std::fs::File::open(file)?;
    let mut held = vec![0; 1 << 20];
    while std::io::Read::read(&mut file, &mut held)? > 0 {}
    Ok(())
}

/// Makes the folders `inside` is in one by one, never the worktree's own nor one above it: its disk
/// may have gone.
fn make_folders(top: &Path, inside: &Path, made: &mut HashSet<PathBuf>) -> Io<()> {
    let Some(folder) = inside.parent().filter(|folder| !made.contains(*folder)) else { return Ok(()) };
    make_folders(top, folder, made)?;
    match std::fs::create_dir(top.join(folder)) {
        Err(why) if why.kind() != std::io::ErrorKind::AlreadyExists => return Err(why),
        _ => {}
    }
    made.insert(folder.to_path_buf());
    Ok(())
}

fn device(folder: &Path) -> Option<u64> {
    std::fs::metadata(folder).ok().map(|meta| meta.dev())
}

/// A clone keeps the flags of its file, and one macOS locks could not be written again.
#[cfg(target_os = "macos")]
fn flagged(meta: &std::fs::Metadata) -> bool {
    std::os::macos::fs::MetadataExt::st_flags(meta) != 0
}

#[cfg(not(target_os = "macos"))]
fn flagged(_: &std::fs::Metadata) -> bool {
    false
}

/// From `sys/clonefile.h`; `libc` does not have them.
#[cfg(target_os = "macos")]
const CLONE_NOFOLLOW: u32 = 0x1;
#[cfg(target_os = "macos")]
const CLONE_NOOWNERCOPY: u32 = 0x2;

/// Clones `from` as the new file `to`, dated now as one git writes: a build that compares times must
/// not take it for older than what was made from another version of it.
#[cfg(target_os = "macos")]
fn clone_file(from: &Path, to: &Path) -> Io<()> {
    let (from, to) = (std::ffi::CString::new(from.as_os_str().as_bytes())?, std::ffi::CString::new(to.as_os_str().as_bytes())?);
    if unsafe { libc::clonefile(from.as_ptr(), to.as_ptr(), CLONE_NOFOLLOW | CLONE_NOOWNERCOPY) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    if unsafe { libc::utimensat(libc::AT_FDCWD, to.as_ptr(), std::ptr::null(), libc::AT_SYMLINK_NOFOLLOW) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(not(target_os = "macos"))]
fn clone_file(_: &Path, _: &Path) -> Io<()> {
    Err(std::io::ErrorKind::Unsupported.into())
}

#[cfg(test)]
#[path = "shared_files_tests.rs"]
mod tests;
