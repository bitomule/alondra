use super::*;
use crate::launch_worktree::tests::{configured_root, repository, sh};
use crate::test_support::Directory;
use sha2::Digest as _;
use std::sync::Mutex;

struct Fixture {
    root: Directory,
    repo: PathBuf,
    storage: WorktreesRoot,
    from: PathBuf,
}

/// The worktree of the open task `t1` in its repository, with every kind of work not saved.
fn worktree_with_work() -> Fixture {
    let (root, repo) = repository("move");
    for (file, text) in [("staged.txt", "one\n"), ("changed.txt", "one\n"), ("deleted.txt", "one\n"), (".gitignore", "ignored/\n")] {
        std::fs::write(repo.join(file), text).unwrap();
    }
    sh(&repo, &["add", "-A"]);
    sh(&repo, &["commit", "-q", "-m", "files"]);
    let from = repo.canonicalize().unwrap().join(".claude/worktrees/t1");
    let reason = crate::worktree::lock_reason("t1");
    sh(&repo, &["worktree", "add", "-q", "--lock", "--reason", &reason, "-b", "worktree-t1", from.to_str().unwrap()]);
    sh(&from, &["commit", "-q", "--allow-empty", "-m", "not pushed"]);
    std::fs::write(from.join("staged.txt"), "two\n").unwrap();
    sh(&from, &["add", "staged.txt"]);
    std::fs::write(from.join("changed.txt"), "two\n").unwrap();
    std::fs::remove_file(from.join("deleted.txt")).unwrap();
    std::fs::write(from.join("untracked.txt"), "new\n").unwrap();
    std::fs::write(from.join("run.sh"), "#!/bin/sh\n").unwrap();
    std::fs::set_permissions(from.join("run.sh"), std::fs::Permissions::from_mode(0o755)).unwrap();
    std::os::unix::fs::symlink("changed.txt", from.join("link")).unwrap();
    std::fs::create_dir_all(from.join("ignored/sealed")).unwrap();
    std::fs::write(from.join("ignored/output.bin"), vec![7; 600 * 1024]).unwrap();
    std::fs::hard_link(from.join("ignored/output.bin"), from.join("ignored/same.bin")).unwrap();
    std::fs::write(from.join("ignored/sealed/file"), "sealed\n").unwrap();
    std::fs::set_permissions(from.join("ignored/sealed"), std::fs::Permissions::from_mode(0o555)).unwrap();
    let old = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
    std::fs::File::options().write(true).open(from.join("untracked.txt")).unwrap().set_modified(old).unwrap();
    let storage = configured_root(&root);
    Fixture { root, repo, storage, from }
}

/// Every entry of `top` but git's pointer: kind and permissions, time, and content or target.
fn contents(top: &Path) -> BTreeMap<PathBuf, (u32, i64, i64, Vec<u8>)> {
    let mut found = BTreeMap::new();
    let mut left = vec![PathBuf::new()];
    while let Some(inside) = left.pop() {
        let path = top.join(&inside);
        let meta = symlink_metadata(&path).unwrap();
        let link = meta.file_type().is_symlink();
        let content = if link { std::fs::read_link(&path).unwrap().as_os_str().as_bytes().to_vec() }
            else if meta.is_dir() { vec![] } else { sha2::Sha256::digest(std::fs::read(&path).unwrap()).to_vec() };
        if meta.is_dir() {
            left.extend(std::fs::read_dir(&path).unwrap().map(|entry| inside.join(entry.unwrap().file_name())));
        }
        found.insert(inside, (meta.mode(), if link { 0 } else { meta.mtime() }, if link { 0 } else { meta.mtime_nsec() }, content));
    }
    found
}

fn status(dir: &Path) -> String {
    sh(dir, &["status", "--porcelain=v2", "--branch", "--ignored", "--untracked-files=all"])
}

fn listed(repo: &Path) -> String {
    sh(repo, &["worktree", "list", "--porcelain"])
}

impl Fixture {
    fn to(&self) -> PathBuf {
        self.storage.path.join("repo/t1")
    }

    async fn moved_with(&self, record: &(dyn Fn(&Path) -> Result<(), String> + Send + Sync), once_copied: impl FnOnce() + Send + 'static) -> Result<Relocated, String> {
        relocate_with(&self.from, &Relocation { root: &self.storage, name: "t1", room: &|_| Ok(()), record }, once_copied).await
    }

    async fn moved(&self) -> Result<Relocated, String> {
        self.moved_with(&|_| Ok(()), || {}).await
    }

    fn storage_holds_no_copy(&self) {
        let left: Vec<_> = std::fs::read_dir(self.storage.path.join("repo")).unwrap().map(|entry| entry.unwrap().file_name())
            .filter(|name| name != ".alondra-repository.json").collect();
        assert!(left.is_empty(), "{left:?}");
    }
}

// spec: worktree-volume/existing-worktrees/everything-arrives [unit]
#[tokio::test]
async fn unsaved_work_and_ignored_files_arrive_as_they_were() {
    let fixture = worktree_with_work();
    let (files, state) = (contents(&fixture.from), status(&fixture.from));
    for expected in ["1 M. ", "1 .M ", "1 .D ", "? untracked.txt", "! ignored/", "# branch.head worktree-t1"] {
        assert!(state.contains(expected), "the fixture has no {expected}: {state}");
    }
    let moved = fixture.moved().await.unwrap();
    assert_eq!((moved.path.as_path(), moved.left), (fixture.to().as_path(), None));
    assert_eq!(contents(&fixture.to()), files);
    assert_eq!(status(&fixture.to()), state);
    let (one, other) = (symlink_metadata(fixture.to().join("ignored/output.bin")).unwrap(), symlink_metadata(fixture.to().join("ignored/same.bin")).unwrap());
    assert_eq!(one.ino(), other.ino(), "two names of one file are still one file");
    let list = listed(&fixture.repo);
    assert!(list.contains(&format!("worktree {}\n", fixture.to().display())) && !list.contains(fixture.from.to_str().unwrap()), "{list}");
    assert!(list.contains("locked Alondra task t1 is open"), "{list}");
    let left: Vec<_> = std::fs::read_dir(fixture.from.parent().unwrap()).unwrap().collect();
    assert!(left.is_empty(), "nothing is left where it was: {left:?}");
}

// spec: worktree-volume/existing-worktrees/failed-copy-keeps-the-original [unit]
#[tokio::test]
async fn a_file_that_cannot_be_copied_leaves_the_original_intact() {
    let fixture = worktree_with_work();
    let (files, state) = (contents(&fixture.from), status(&fixture.from));
    let sealed = fixture.from.join("ignored/output.bin");
    std::fs::set_permissions(&sealed, std::fs::Permissions::from_mode(0o000)).unwrap();
    let why = fixture.moved_with(&|_| panic!("a move that failed is never recorded"), || {}).await.unwrap_err();
    assert!(why.contains(".bin: Permission denied"), "{why}");
    std::fs::set_permissions(&sealed, std::fs::Permissions::from_mode(files[Path::new("ignored/output.bin")].0 & 0o777)).unwrap();
    assert_eq!((contents(&fixture.from), status(&fixture.from)), (files, state));
    assert!(listed(&fixture.repo).contains(fixture.from.to_str().unwrap()));
    fixture.storage_holds_no_copy();
}

// spec: worktree-volume/existing-worktrees/failed-copy-keeps-the-original [unit]
#[tokio::test]
async fn a_file_that_changes_during_the_copy_stops_the_move() {
    let fixture = worktree_with_work();
    let changed = fixture.from.join("changed.txt");
    let why = fixture.moved_with(&|_| panic!("never recorded"), { let changed = changed.clone(); move || std::fs::write(changed, "six\n").unwrap() }).await.unwrap_err();
    assert!(why.contains("changed.txt"), "{why}");
    assert_eq!(std::fs::read_to_string(changed).unwrap(), "six\n");
    assert!(listed(&fixture.repo).contains(fixture.from.to_str().unwrap()));
    fixture.storage_holds_no_copy();
}

// spec: worktree-volume/existing-worktrees/failed-copy-keeps-the-original [unit]
#[tokio::test]
async fn a_path_that_cannot_be_recorded_puts_git_back_on_the_original() {
    let fixture = worktree_with_work();
    let (files, state, list) = (contents(&fixture.from), status(&fixture.from), listed(&fixture.repo));
    let seen = Mutex::new(String::new());
    let repo = fixture.repo.clone();
    let why = fixture.moved_with(&|_| { *seen.lock().unwrap() = listed(&repo); Err("the store is closed".into()) }, || {}).await.unwrap_err();
    assert_eq!(why, "the store is closed");
    assert!(seen.into_inner().unwrap().contains(fixture.to().to_str().unwrap()), "git names the copy when the path is recorded");
    assert_eq!((contents(&fixture.from), status(&fixture.from), listed(&fixture.repo)), (files, state, list));
    fixture.storage_holds_no_copy();
}

// spec: worktree-volume/existing-worktrees/restart-in-the-middle [unit]
#[tokio::test]
async fn a_move_cut_during_the_copy_or_before_its_record_starts_over() {
    for pointed in [false, true] {
        let fixture = worktree_with_work();
        let (files, state) = (contents(&fixture.from), status(&fixture.from));
        let folder = crate::worktrees_root::directory(&fixture.storage, &fixture.repo).unwrap();
        if pointed {
            copy_tree(&fixture.from, &folder.join("t1")).unwrap();
            for link in Links::found(&fixture.from).unwrap() {
                link.point_at(&folder.join("t1")).unwrap();
            }
            assert!(!listed(&fixture.repo).contains(fixture.from.to_str().unwrap()));
        } else {
            std::fs::create_dir_all(folder.join(".t1.arriving/half")).unwrap();
        }
        fixture.moved().await.unwrap();
        assert_eq!((contents(&fixture.to()), status(&fixture.to())), (files, state), "pointed: {pointed}");
        assert!(!fixture.from.exists() && !folder.join(".t1.arriving").exists());
    }
}

// spec: worktree-volume/existing-worktrees/restart-in-the-middle [unit]
#[tokio::test]
async fn an_original_a_stopped_daemon_left_is_deleted_later() {
    for set_aside in [false, true] {
        let fixture = worktree_with_work();
        copy_tree(&fixture.from, &fixture.root.join("again")).unwrap();
        fixture.moved().await.unwrap();
        let left = if set_aside { beside(&fixture.from, "moved").unwrap() } else { fixture.from.clone() };
        copy_tree(&fixture.root.join("again"), &left).unwrap();
        let (files, state) = (contents(&fixture.to()), status(&fixture.to()));
        finish(&fixture.from, &fixture.to()).await.unwrap();
        assert!(!left.exists() && !fixture.from.exists(), "set aside: {set_aside}");
        assert_eq!((contents(&fixture.to()), status(&fixture.to())), (files, state));
        assert!(listed(&fixture.repo).contains(fixture.to().to_str().unwrap()), "git still knows the moved one");
    }
}

#[tokio::test]
async fn a_worktree_inside_the_moved_one_moves_with_it() {
    let fixture = worktree_with_work();
    let inner = fixture.from.join("ignored/inner");
    sh(&fixture.repo, &["worktree", "add", "-q", "-b", "inner", inner.to_str().unwrap()]);
    std::fs::write(inner.join("draft"), "draft\n").unwrap();
    let state = status(&inner);
    fixture.moved().await.unwrap();
    let inner = fixture.to().join("ignored/inner");
    assert_eq!(status(&inner), state);
    assert!(listed(&fixture.repo).contains(inner.to_str().unwrap()));
}

#[tokio::test]
async fn a_worktree_left_behind_a_link_moves_whole_and_its_link_goes() {
    let fixture = worktree_with_work();
    let elsewhere = fixture.root.canonicalize().unwrap().join("earlier-volume");
    std::fs::rename(&fixture.from, &elsewhere).unwrap();
    std::os::unix::fs::symlink(&elsewhere, &fixture.from).unwrap();
    let files = contents(&elsewhere);
    fixture.moved().await.unwrap();
    assert_eq!(contents(&fixture.to()), files);
    assert!(symlink_metadata(&fixture.from).is_err() && !elsewhere.exists());
    assert!(listed(&fixture.repo).contains(fixture.to().to_str().unwrap()));
}

#[tokio::test]
async fn a_folder_that_is_somebody_elses_in_the_new_place_stops_the_move() {
    let fixture = worktree_with_work();
    let folder = crate::worktrees_root::directory(&fixture.storage, &fixture.repo).unwrap();
    std::fs::create_dir(folder.join("t1")).unwrap();
    std::fs::write(folder.join("t1/mine"), "mine\n").unwrap();
    assert!(fixture.moved().await.unwrap_err().contains("already exists"));
    assert!(folder.join("t1/mine").is_file() && fixture.from.join("untracked.txt").is_file());
}

#[tokio::test]
async fn a_worktree_with_a_submodule_stays() {
    let fixture = worktree_with_work();
    let (origin, modules, library) = (fixture.root.join("origin.git"), fixture.repo.join(".git/modules/library"), fixture.from.join("library"));
    std::fs::create_dir_all(modules.parent().unwrap()).unwrap();
    sh(&fixture.root, &["clone", "-q", "--separate-git-dir", modules.to_str().unwrap(), origin.to_str().unwrap(), library.to_str().unwrap()]);
    let state = status(&fixture.from);
    assert!(fixture.moved().await.unwrap_err().contains("submodule"));
    assert_eq!(status(&fixture.from), state);
    fixture.storage_holds_no_copy();
}

#[tokio::test]
async fn a_worktree_whose_folder_is_gone_is_made_again_in_the_new_place_on_its_branch() {
    let fixture = worktree_with_work();
    let commit = sh(&fixture.from, &["rev-parse", "HEAD"]);
    crate::worktree::remove_tree(&fixture.from).unwrap();
    let to = place(&fixture.from, &fixture.storage, "t1").await.unwrap();
    assert_eq!(to, fixture.to());
    crate::launch_worktree::recreate(&to, "t1", Some("worktree-t1")).await.unwrap();
    assert_eq!(sh(&to, &["rev-parse", "HEAD"]), commit);
    assert_eq!(sh(&to, &["rev-parse", "--abbrev-ref", "HEAD"]), "worktree-t1");
}
