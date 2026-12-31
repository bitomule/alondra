use super::{DISK, Disk};
use crate::launch_worktree::tests::{configured_root, repository, sh};
use crate::launch_worktree::{NewWorktree, add_worktree_on, isolate_in, isolate_subagent, recreate};
use crate::test_support::Directory;
use crate::worktree::{TaskWorktree, release_recorded_worktree};
use alondra_core::options::WorktreesRoot;
use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

const MB: usize = 1024 * 1024;

struct Fixture {
    root: Directory,
    repo: PathBuf,
    storage: WorktreesRoot,
}

impl Fixture {
    fn new() -> Self {
        let (root, repo) = repository("shared-files");
        let storage = configured_root(&root);
        Self { root, repo, storage }
    }

    /// An open worktree that starts where the remote's default branch is.
    fn open(&self, name: &str) -> PathBuf {
        let dir = self.root.join("open").join(name);
        sh(&self.repo, &["fetch", "-q", "origin"]);
        sh(&self.repo, &["worktree", "add", "-q", "--detach", dir.to_str().unwrap(), "origin/main"]);
        dir
    }

    async fn task(&self, name: &str) -> PathBuf {
        isolate_in(&self.repo, name, None, None, Some(&self.storage)).await.unwrap().dir().to_path_buf()
    }

    /// The same commit as git alone checks it out.
    fn by_git_alone(&self, of: &Path) -> BTreeMap<PathBuf, (u32, Vec<u8>)> {
        let dir = self.root.join("by-git-alone");
        sh(&self.repo, &["-c", "core.hooksPath=/dev/null", "worktree", "add", "-q", "--detach", dir.to_str().unwrap(), &sh(of, &["rev-parse", "HEAD"])]);
        files(&dir)
    }
}

fn publish(dir: &Path) {
    sh(dir, &["add", "-A"]);
    sh(dir, &["commit", "-q", "-m", "work"]);
    sh(dir, &["push", "-q", "origin", "HEAD:main"]);
}

/// Bytes APFS cannot make smaller, different for each `seed`.
fn bytes(seed: u64, length: usize) -> Vec<u8> {
    let mut state = seed + 1;
    std::iter::repeat_with(|| {
        state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (state >> 33) as u8
    }).take(length).collect()
}

/// Every file under `dir` but git's own, with its permissions and what it holds.
fn files(dir: &Path) -> BTreeMap<PathBuf, (u32, Vec<u8>)> {
    let (mut found, mut left) = (BTreeMap::new(), vec![dir.to_path_buf()]);
    while let Some(folder) = left.pop() {
        for entry in std::fs::read_dir(&folder).unwrap() {
            let path = entry.unwrap().path();
            let meta = std::fs::symlink_metadata(&path).unwrap();
            if meta.is_dir() {
                left.push(path);
            } else if path != dir.join(".git") {
                let held = if meta.is_symlink() { std::fs::read_link(&path).unwrap().into_os_string().into_encoded_bytes() } else { std::fs::read(&path).unwrap() };
                found.insert(path.strip_prefix(dir).unwrap().to_path_buf(), (meta.permissions().mode(), held));
            }
        }
    }
    found
}

#[cfg(target_os = "macos")]
fn own_space(file: &Path) -> u64 {
    crate::disk::freed_by_deleting(file, &std::fs::symlink_metadata(file).unwrap())
}

// spec: worktree-volume/shared-files/a-new-worktree-shares-the-files-it-has-in-common-with-the-closest-open-one
// Only APFS shares blocks between copies.
#[cfg(target_os = "macos")]
#[tokio::test]
async fn a_new_worktree_shares_its_files_with_the_closest_open_one() {
    for case in ["task", "subagent", "released"] {
        let fixture = Fixture::new();
        let far = fixture.open("far");
        std::fs::write(far.join("big.bin"), bytes(1, 4 * MB)).unwrap();
        publish(&far);
        // Git lists them by name: one that is far comes before the closest and another after it.
        fixture.open("other-far");
        let near = fixture.open("near");
        std::fs::write(near.join("big.bin"), bytes(2, 4 * MB)).unwrap();
        publish(&near);
        std::fs::write(near.join("new.bin"), bytes(3, MB)).unwrap();
        publish(&near);
        sh(&near, &["reset", "-q", "--hard", "HEAD~1"]);

        let made = match case {
            "task" => fixture.task("t-new").await,
            "subagent" => isolate_subagent(&fixture.repo, "t-new", "agent-a1", false, Some(&fixture.storage)).await.unwrap(),
            _ => {
                let made = fixture.task("t-new").await;
                assert!(matches!(release_recorded_worktree(&made, false).await, Ok(TaskWorktree::Removed { .. })));
                assert!(!made.exists());
                recreate(&made, "t-new", None).await.unwrap();
                made
            }
        };

        assert_eq!(std::fs::read(made.join("big.bin")).unwrap(), bytes(2, 4 * MB), "{case}");
        assert_eq!(own_space(&made.join("big.bin")), 0, "{case}: the file both have is shared");
        assert!(own_space(&made.join("new.bin")) >= MB as u64, "{case}: the file no other has is its own");
        assert_eq!(sh(&made, &["status", "--porcelain"]), "", "{case}");
    }
}

// spec: worktree-volume/shared-files/a-worktree-that-shares-files-is-exactly-the-commit-asked-for
// Only APFS shares blocks between copies.
#[cfg(target_os = "macos")]
#[tokio::test]
async fn a_worktree_that_shares_files_is_the_commit_and_nothing_of_the_other_ones_unsaved_work() {
    let fixture = Fixture::new();
    let source = fixture.open("source");
    std::fs::create_dir_all(source.join("inner/deep")).unwrap();
    for (name, held) in [
        ("changed.txt", "one"), ("staged.txt", "one"), ("deleted.txt", "one"), ("private.txt", "one"), ("becomes-link.txt", "one"),
        ("line-ends.md", "a\nb\n"), (".gitattributes", "*.md text=auto\n"), (".gitignore", "/out/\n"), ("inner/run.sh", "#!/bin/sh\n"), ("inner/deep/a file.txt", "one"),
    ] {
        std::fs::write(source.join(name), held).unwrap();
    }
    std::fs::write(source.join("inner/big.bin"), bytes(1, MB)).unwrap();
    std::fs::set_permissions(source.join("inner/run.sh"), PermissionsExt::from_mode(0o755)).unwrap();
    std::os::unix::fs::symlink("changed.txt", source.join("link")).unwrap();
    publish(&source);

    std::fs::write(source.join("changed.txt"), "two").unwrap();
    std::fs::write(source.join("staged.txt"), "two").unwrap();
    sh(&source, &["add", "staged.txt"]);
    std::fs::remove_file(source.join("deleted.txt")).unwrap();
    std::fs::set_permissions(source.join("private.txt"), PermissionsExt::from_mode(0o600)).unwrap();
    std::fs::remove_file(source.join("becomes-link.txt")).unwrap();
    std::os::unix::fs::symlink("/", source.join("becomes-link.txt")).unwrap();
    std::fs::write(source.join("line-ends.md"), "a\r\nb\r\n").unwrap();
    std::fs::write(source.join("untracked.txt"), "mine").unwrap();
    std::fs::create_dir(source.join("out")).unwrap();
    std::fs::write(source.join("out/ignored.txt"), "mine").unwrap();
    let unsaved = files(&source);
    let ran = fixture.root.join("hook-ran");
    let hook = fixture.repo.join(".git/hooks/post-checkout");
    std::fs::create_dir_all(hook.parent().unwrap()).unwrap();
    std::fs::write(&hook, format!("#!/bin/sh\necho \"$PWD $*\" >> '{}'\n", ran.display())).unwrap();
    std::fs::set_permissions(&hook, PermissionsExt::from_mode(0o755)).unwrap();

    let made = fixture.task("t-new").await;

    assert_eq!(own_space(&made.join("inner/big.bin")), 0, "it shares files");
    let head = sh(&made, &["rev-parse", "HEAD"]);
    assert_eq!(std::fs::read_to_string(&ran).unwrap(), format!("{} {} {head} 1\n", made.display(), "0".repeat(head.len())));
    assert_eq!(files(&made), fixture.by_git_alone(&made));
    assert_eq!(sh(&made, &["status", "--porcelain", "--ignored"]), "");
    assert_eq!(files(&source), unsaved, "the other one is as it was");
}

// spec: worktree-volume/shared-files/worktrees-that-share-files-stay-independent
// Only APFS shares blocks between copies.
#[cfg(target_os = "macos")]
#[tokio::test]
async fn changing_a_shared_file_or_deleting_its_source_leaves_the_other_worktree_as_it_was() {
    let fixture = Fixture::new();
    let source = fixture.open("source");
    std::fs::write(source.join("big.bin"), bytes(1, MB)).unwrap();
    publish(&source);
    let made = fixture.task("t-new").await;
    assert_eq!(own_space(&made.join("big.bin")), 0, "they share the file");

    let mut file = std::fs::OpenOptions::new().write(true).open(source.join("big.bin")).unwrap();
    std::io::Write::write_all(&mut file, b"changed in place").unwrap();
    drop(file);
    assert_eq!(std::fs::read(made.join("big.bin")).unwrap(), bytes(1, MB));
    sh(&fixture.repo, &["worktree", "remove", "--force", source.to_str().unwrap()]);

    assert!(!source.exists());
    assert_eq!(std::fs::read(made.join("big.bin")).unwrap(), bytes(1, MB));
    assert_eq!(sh(&made, &["status", "--porcelain"]), "");
}

// spec: worktree-volume/shared-files/without-anything-to-share-the-worktree-is-made-in-full
#[tokio::test]
async fn a_worktree_with_nothing_to_share_is_made_in_full() {
    let on_another_disk = Disk { device: |folder| Some(u64::from(folder.ends_with("storage/repo"))), ..DISK };
    let refuses = Disk { clone: |_, _| Err(std::io::Error::from_raw_os_error(libc::ENOTSUP)), ..DISK };
    let deleted_meanwhile = Disk { clone: |from, to| {
        (DISK.clone)(from, to)?;
        std::fs::remove_dir_all(from.parent().unwrap())
    }, ..DISK };
    for (case, disk, attributes, setting) in [
        ("no checkout on its disk", on_another_disk, "", None),
        ("the disk refuses", refuses, "", None),
        ("the source goes meanwhile", deleted_meanwhile, "", None),
        ("CRLF by attribute", DISK, "*.txt eol=crlf\n", None),
        ("CRLF by setting", DISK, "*.txt text\n", Some(["core.autocrlf", "true"])),
        ("an expanded id", DISK, "*.txt ident\n", None),
    ] {
        let fixture = Fixture::new();
        if let Some([name, value]) = setting {
            sh(&fixture.repo, &["config", name, value]);
        }
        let source = fixture.open("source");
        std::fs::write(source.join(".gitattributes"), attributes).unwrap();
        for name in ["a.txt", "b.txt", "c.txt"] {
            std::fs::write(source.join(name), "$Id$\nline\n").unwrap();
        }
        publish(&source);
        let folder = crate::worktrees_root::directory(&fixture.storage, &fixture.repo).unwrap();
        let made = folder.join("t-new");
        let record = crate::worktrees_root::stored(&made).unwrap();
        let held = crate::worktrees_root::hold(&made, &record).await.unwrap();

        let new = NewWorktree { path: "t-new", task: "t-new", branch: Some("worktree-t-new"), start: "origin/main" };
        add_worktree_on(&fixture.repo, &new, Some(&held), disk).await.unwrap_or_else(|why| panic!("{case}: {why}"));

        assert_eq!(files(&made), fixture.by_git_alone(&made), "{case}");
        assert_eq!(files(&made).len(), 4, "{case}");
        assert_eq!(sh(&made, &["status", "--porcelain"]), "", "{case}");
    }
}

// spec: worktree-volume/shared-files/the-space-a-deletion-frees-counts-only-what-comes-back-to-the-disk
// Only APFS shares blocks between copies.
#[cfg(target_os = "macos")]
#[tokio::test]
async fn deleting_a_worktree_frees_only_what_no_other_one_shares() {
    let fixture = Fixture::new();
    let source = fixture.open("source");
    std::fs::write(source.join(".gitignore"), "/out/\n").unwrap();
    std::fs::write(source.join("big.bin"), bytes(1, 4 * MB)).unwrap();
    publish(&source);
    let (one, other) = (fixture.task("t-one").await, fixture.task("t-other").await);
    sh(&fixture.repo, &["worktree", "remove", "--force", source.to_str().unwrap()]);
    for (seed, dir) in [(2, &one), (3, &other)] {
        std::fs::create_dir(dir.join("out")).unwrap();
        std::fs::write(dir.join("out/own.bin"), bytes(seed, MB)).unwrap();
    }

    let Ok(TaskWorktree::Removed { freed: first }) = release_recorded_worktree(&one, false).await else { panic!("deleted") };
    let Ok(TaskWorktree::Removed { freed: second }) = release_recorded_worktree(&other, false).await else { panic!("deleted") };

    assert!((MB as u64..2 * MB as u64).contains(&first), "its own file and nothing shared: {first}");
    assert!(second >= 5 * MB as u64, "nothing shares the big file any more: {second}");
}
