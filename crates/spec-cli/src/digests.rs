// implements: spec-cli
//! The SHA-256 of each git object a command hashed, remembered in the clone's common git dir so a
//! file git sees unchanged is not read again by a later command, in any worktree of the clone.
use std::collections::HashMap;
use std::io::Write as _;
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;

use alondra_spec_engine::content_digest;

pub(crate) const FILE: &str = "alondra/sha256-by-object";

/// What a file looked like before git compared it: a digest is remembered only when the file
/// still looks the same after it was read.
#[derive(PartialEq, Eq)]
struct Stamp {
    len: u64,
    mtime: (i64, i64),
    ctime: (i64, i64),
    ino: u64,
    dev: u64,
}

impl Stamp {
    fn of(path: &Path) -> Option<Stamp> {
        let meta = std::fs::symlink_metadata(path).ok()?;
        meta.file_type().is_file().then(|| Stamp {
            len: meta.len(),
            mtime: (meta.mtime(), meta.mtime_nsec()),
            ctime: (meta.ctime(), meta.ctime_nsec()),
            ino: meta.ino(),
            dev: meta.dev(),
        })
    }
}

#[derive(Default)]
pub(crate) struct Remembered {
    file: Option<PathBuf>,
    known: HashMap<String, String>,
    unchanged: HashMap<String, (String, Stamp)>,
    learned: Mutex<Vec<(String, String)>>,
}

impl Remembered {
    /// Nothing remembered and nothing to remember: every file is read.
    pub(crate) fn none() -> Remembered {
        Remembered::default()
    }

    /// The digests remembered for the clone of `root` and the regular files git sees unchanged
    /// there. Without git, nothing.
    pub(crate) fn open(root: &Path) -> Remembered {
        let Some(common) = git(root, &["rev-parse", "--git-common-dir"]).and_then(|out| String::from_utf8(out).ok()) else {
            return Remembered::none();
        };
        let file = root.join(common.trim_end()).join(FILE);
        let Some(index) = git(root, &["ls-files", "-s", "-z"]) else { return Remembered::none() };
        let mut unchanged = HashMap::new();
        for record in index.split(|byte| *byte == 0).filter_map(|record| std::str::from_utf8(record).ok()) {
            let Some((meta, path)) = record.split_once('\t') else { continue };
            let mut fields = meta.split(' ');
            let (Some(mode), Some(id), Some("0")) = (fields.next(), fields.next(), fields.next()) else { continue };
            if (mode == "100644" || mode == "100755")
                && let Some(stamp) = Stamp::of(&root.join(path))
            {
                unchanged.insert(path.to_owned(), (id.to_owned(), stamp));
            }
        }
        let Some(status) = git(root, &["--no-optional-locks", "status", "--porcelain=v1", "-z", "--untracked-files=no", "--ignore-submodules=all"]) else {
            return Remembered::none();
        };
        let mut records = status.split(|byte| *byte == 0).filter(|record| !record.is_empty());
        while let Some(record) = records.next() {
            if record.len() < 4 {
                continue;
            }
            unchanged.remove(String::from_utf8_lossy(&record[3..]).as_ref());
            if matches!(record[0], b'R' | b'C')
                && let Some(original) = records.next()
            {
                unchanged.remove(String::from_utf8_lossy(original).as_ref());
            }
        }
        let known = std::fs::read_to_string(&file).map(|text| parse(&text)).unwrap_or_default();
        Remembered { file: Some(file), known, unchanged, learned: Mutex::new(vec![]) }
    }

    /// The SHA-256 of `path`: remembered for its git object when git sees it unchanged, else of
    /// the bytes `read` gives.
    pub(crate) fn digest(&self, root: &Path, path: &str, read: impl FnOnce() -> Option<Vec<u8>>) -> Option<String> {
        let Some((id, before)) = self.unchanged.get(path) else {
            return read().map(|bytes| content_digest(&bytes));
        };
        if let Some(digest) = self.known.get(id) {
            return Some(digest.clone());
        }
        let digest = content_digest(&read()?);
        if Stamp::of(&root.join(path)).as_ref() == Some(before) {
            self.learned.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push((id.clone(), digest.clone()));
        }
        Some(digest)
    }
}

impl Drop for Remembered {
    fn drop(&mut self) {
        let learned = std::mem::take(self.learned.get_mut().unwrap_or_else(std::sync::PoisonError::into_inner));
        let Some(file) = self.file.as_ref().filter(|_| !learned.is_empty()) else { return };
        let lines: String = learned.iter().map(|(id, digest)| format!("{id} {digest}\n")).collect();
        let _ = file.parent().map(std::fs::create_dir_all);
        if let Ok(mut out) = std::fs::OpenOptions::new().create(true).append(true).open(file) {
            let _ = out.write_all(lines.as_bytes());
        }
    }
}

fn parse(text: &str) -> HashMap<String, String> {
    let hex = |value: &str, lengths: &[usize]| lengths.contains(&value.len()) && value.bytes().all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte));
    text.lines()
        .filter_map(|line| line.split_once(' '))
        .filter(|(id, digest)| hex(id, &[40, 64]) && hex(digest, &[64]))
        .map(|(id, digest)| (id.to_owned(), digest.to_owned()))
        .collect()
}

fn git(root: &Path, args: &[&str]) -> Option<Vec<u8>> {
    let output = Command::new("git").arg("-C").arg(root).args(args).stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    output.status.success().then_some(output.stdout)
}
