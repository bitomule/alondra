//! What the Mac's git and disk do with a task's folder that is there and is no longer a worktree.
use super::*;
use super::task_close_tests::{fresh_worktree, git};
use alondra_engine_ports::worktrees::{Recreated, Worktrees as _};
use std::path::Path;

const GIT: GitWorktrees = GitWorktrees { claude_home: PathBuf::new };

fn committed(root: &Path) -> PathBuf {
    let dir = fresh_worktree(root, "t");
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(dir.join("src/a.rs"), "committed").unwrap();
    std::fs::write(dir.join("src/b.rs"), "b").unwrap();
    for args in [&["add", "-A"][..], &["commit", "-q", "-m", "work"], &["push", "-q", "origin", "HEAD"]] {
        assert!(git(&dir, args).status.success(), "git {args:?}");
    }
    dir
}

fn said(dir: &Path, args: &[&str]) -> String {
    String::from_utf8(git(dir, args).stdout).unwrap()
}

fn write(dir: &Path, file: &str, text: &str) {
    std::fs::create_dir_all(dir.join(file).parent().unwrap()).unwrap();
    std::fs::write(dir.join(file), text).unwrap();
}

fn read(dir: &Path, file: &str) -> String {
    std::fs::read_to_string(dir.join(file)).unwrap()
}

fn beside(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir.parent().unwrap()).unwrap().map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect();
    names.sort();
    names
}

// spec: task-close/broken-worktree/found-files-are-kept [unit]
// spec: task-close/broken-worktree/released-folder-made-again-by-a-program [unit]
#[tokio::test]
async fn a_released_folder_another_program_made_again_is_a_worktree_again_with_every_file_found_in_it() {
    for (file, text, status, place) in [
        (".bazel-links/bazel-bin", "link", "?? .bazel-links/\n", ".bazel-links/bazel-bin"),
        ("notes.md", "draft", "?? notes.md\n", "notes.md"),
        ("src/a.rs", "edited", "?? alondra-recovered/\n", "alondra-recovered/src/a.rs"),
        ("src/a.rs", "committed", "", "src/a.rs"),
    ] {
        let root = crate::test_support::Directory::new();
        let dir = committed(&root);
        let tip = said(&dir, &["rev-parse", "HEAD"]);
        GIT.remove_linked(&dir).await.unwrap();
        write(&dir, file, text);
        assert!(GIT.is_broken(&dir), "{file}");
        assert_eq!(GIT.recreate(&dir, "t", Some("worktree-t")).await.unwrap(), Recreated::FromBranch);
        assert!(!GIT.is_broken(&dir), "{file}");
        assert_eq!(said(&dir, &["rev-parse", "--abbrev-ref", "HEAD"]), "worktree-t\n");
        assert_eq!(said(&dir, &["rev-parse", "HEAD"]), tip);
        assert_eq!(read(&dir, "src/a.rs"), "committed");
        assert_eq!(read(&dir, place), text);
        assert_eq!(said(&dir, &["status", "--porcelain"]), status, "{file} with {text}");
        assert_eq!(beside(&dir), ["t"]);
    }
}

#[tokio::test]
async fn an_empty_folder_is_made_a_worktree_again() {
    let root = crate::test_support::Directory::new();
    let dir = committed(&root);
    GIT.remove_linked(&dir).await.unwrap();
    std::fs::create_dir(&dir).unwrap();
    assert_eq!(GIT.recreate(&dir, "t", None).await.unwrap(), Recreated::FromBranch);
    assert_eq!(read(&dir, "src/a.rs"), "committed");
    assert_eq!(beside(&dir), ["t"]);
}

// spec: task-close/broken-worktree/lost-git-file [unit]
#[tokio::test]
async fn a_worktree_that_lost_its_git_file_keeps_its_uncommitted_changes() {
    let root = crate::test_support::Directory::new();
    let dir = committed(&root);
    let tip = said(&dir, &["rev-parse", "HEAD"]);
    write(&dir, "src/a.rs", "edited");
    std::fs::remove_file(dir.join(".git")).unwrap();
    std::fs::remove_file(dir.join("src/b.rs")).unwrap();
    assert!(GIT.is_broken(&dir));
    assert_eq!(GIT.recreate(&dir, "t", None).await.unwrap(), Recreated::InPlace);
    assert!(!GIT.is_broken(&dir));
    assert_eq!(said(&dir, &["rev-parse", "--abbrev-ref", "HEAD"]), "worktree-t\n");
    assert_eq!(said(&dir, &["rev-parse", "HEAD"]), tip);
    assert_eq!((read(&dir, "src/a.rs"), read(&dir, "src/b.rs")), ("edited".into(), "b".into()));
    assert_eq!(said(&dir, &["status", "--porcelain"]), " M src/a.rs\n");
    assert!(!dir.join("alondra-recovered").exists());
}

#[tokio::test]
async fn a_worktree_whose_git_file_names_its_record_by_a_relative_path_is_whole() {
    let root = crate::test_support::Directory::new();
    let dir = committed(&root);
    std::fs::write(dir.join(".git"), "gitdir: ../../../.git/worktrees/t\n").unwrap();
    assert!(!GIT.is_broken(&dir));
}

// spec: task-close/broken-worktree/restart-mid-repair [unit]
#[tokio::test]
async fn what_was_set_aside_goes_back_whenever_the_daemon_stopped() {
    for made_again in [false, true] {
        let root = crate::test_support::Directory::new();
        let dir = committed(&root);
        let aside = dir.with_file_name(".t.leftover");
        write(&aside, "notes.md", "draft");
        if !made_again {
            GIT.remove_linked(&dir).await.unwrap();
        }
        assert!(!dir.exists() || GIT.is_broken(&dir), "there is something left to do");
        GIT.recreate(&dir, "t", None).await.unwrap();
        assert_eq!(said(&dir, &["rev-parse", "--abbrev-ref", "HEAD"]), "worktree-t\n");
        assert_eq!(read(&dir, "notes.md"), "draft");
        assert_eq!(beside(&dir), ["t"], "made again before the stop: {made_again}");
        assert!(!GIT.is_broken(&dir));
    }
}

// spec: task-close/broken-worktree/other-folders-untouched [unit]
#[tokio::test]
async fn a_folder_that_is_not_where_alondra_keeps_worktrees_is_left_as_it_is() {
    let root = crate::test_support::Directory::new();
    committed(&root);
    let plain = root.join("plain/t");
    write(&plain, "notes.md", "draft");
    write(&root.join("repo"), "notes.md", "draft");
    for folder in [root.join("repo"), plain] {
        let before = beside(&folder);
        assert!(!GIT.is_broken(&folder), "{}", folder.display());
        assert!(GIT.recreate(&folder, "t", None).await.is_err());
        assert_eq!(read(&folder, "notes.md"), "draft");
        assert_eq!(beside(&folder), before);
    }
}

// spec: task-close/idle-worktree-release/deletion-cut-short [unit]
#[tokio::test]
async fn what_an_earlier_deletion_left_does_not_stop_the_next_one() {
    let root = crate::test_support::Directory::new();
    let dir = committed(&root);
    write(&dir.with_file_name(".t.removing"), "left/output.o", "x");
    GIT.remove_linked(&dir).await.unwrap();
    assert!(beside(&dir).is_empty());
    assert!(!said(&root.join("repo"), &["worktree", "list"]).contains("worktrees/t"));
}
