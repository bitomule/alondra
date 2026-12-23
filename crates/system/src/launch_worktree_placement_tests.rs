use super::tests::{configured_root, repository, sh};
use super::{isolate_in, recreate, reopen_in};
use std::path::Path;

// spec: worktree-volume/placement/every-worktree-stays-in-the-folder [unit]
#[tokio::test]
async fn worktrees_root_keeps_creation_reopening_and_reconstruction_inside_the_folder() {
    let (root, repo) = repository("always-inside");
    let storage = configured_root(&root);
    let inside = |path: &Path| assert!(path.starts_with(&storage.path), "{} is outside {}", path.display(), storage.path.display());
    let made = isolate_in(&repo, "t-inside", None, None, Some(&storage)).await.unwrap();
    inside(made.dir());
    let path = made.dir().to_path_buf();
    sh(&repo, &["worktree", "remove", "-f", "-f", path.to_str().unwrap()]);
    let (reopened, _) = reopen_in(&repo, "t-inside", &path, None, Some(&storage)).await.unwrap();
    inside(reopened.dir());
    std::fs::remove_dir_all(&path).unwrap();
    recreate(&path, "t-inside", None).await.unwrap();
    inside(&path);
    assert!(path.join(".git").is_file());
    let (again, _) = reopen_in(&repo, "t-inside", &path, None, Some(&storage)).await.unwrap();
    inside(again.dir());
    assert!(!repo.join(".claude/worktrees").exists(), "no step made a worktree inside the repository");
}
