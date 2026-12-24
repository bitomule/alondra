//! The worktrees under Alondra's worktree folders that no task ever recorded, as the daemon's last
//! sweep found them: never removed, listed by `alondra doctor` so the user can decide.
use std::path::{Path, PathBuf};

const FILE: &str = "unrecorded-worktrees.json";

pub fn path(home: &Path) -> PathBuf {
    home.join(FILE)
}

/// What the last sweep found; nothing when no sweep wrote it or it cannot be read.
pub fn read(home: &Path) -> Vec<PathBuf> {
    std::fs::read(path(home)).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default()
}

pub fn write(home: &Path, worktrees: &[PathBuf]) -> std::io::Result<()> {
    let file = path(home);
    let temp = file.with_extension(format!("json.{}", std::process::id()));
    std::fs::write(&temp, serde_json::to_vec_pretty(worktrees).map_err(std::io::Error::other)?)?;
    std::fs::rename(&temp, &file)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_sweep_writes_reads_back_and_a_missing_file_is_nothing() {
        let home = crate::test_support::Directory::new();
        std::fs::create_dir_all(&*home).unwrap();
        assert!(read(&home).is_empty());
        let found = vec![PathBuf::from("/Users/ana/repo/.claude/worktrees/release-0-3-102")];
        write(&home, &found).unwrap();
        assert_eq!(read(&home), found);
        write(&home, &[]).unwrap();
        assert!(read(&home).is_empty());
    }
}
