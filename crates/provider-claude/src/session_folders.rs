// implements: worktree-volume
//! Claude Code keeps the transcript of a session, and a folder with those of its subagents, in the
//! project folder named after the folder the session runs in. When a worktree moves, those of its
//! sessions go to the project folder of the new path. Claude Code finds a session in any of them; what
//! moves is where the next ones of the same folder are.
use alondra_core::claude_account::{project_folder, resolved};
use std::path::{Path, PathBuf};

/// Takes the files of `sessions` that ran in `from` to the project folder of `to`. A session with
/// files there already keeps them, and files of any other session stay.
pub(crate) fn follow(claude_home: &Path, sessions: &[String], from: &Path, to: &Path) -> Result<(), String> {
    let Ok(projects) = claude_home.join("projects").canonicalize() else { return Ok(()) };
    let mut places = vec![projects.join(project_folder(from)), projects.join(project_folder(&resolved(from)))];
    places.dedup();
    let target = projects.join(project_folder(&resolved(to)));
    for place in places.iter().filter(|place| **place != target) {
        for name in sessions.iter().flat_map(|session| [format!("{session}.jsonl"), session.clone()]) {
            let (file, moved) = (place.join(&name), target.join(&name));
            if std::fs::symlink_metadata(&file).is_err() || std::fs::symlink_metadata(&moved).is_ok() {
                continue;
            }
            std::fs::create_dir_all(&target).and_then(|()| std::fs::rename(&file, &moved))
                .map_err(|why| format!("could not take {} to {}: {why}", file.display(), target.display()))?;
        }
        let _ = std::fs::remove_dir(place);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SESSION: &str = "00000000-0000-4000-8000-000000000001";
    const OTHER: &str = "00000000-0000-4000-8000-000000000002";

    fn write(path: PathBuf) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, path.to_str().unwrap()).unwrap();
    }

    // spec: worktree-volume/existing-worktrees/conversation-files-follow [unit]
    #[test]
    fn the_files_of_a_session_follow_its_worktree_and_no_others() {
        for new in ["/Volumes/Worktrees/tasks/repo/t1".to_owned(), format!("/Volumes/{}/repo/t1", "long".repeat(60))] {
            let home = tempfile::tempdir().unwrap();
            let projects = home.path().join("projects");
            let old = projects.join("-Users-ana-repo--claude-worktrees-t1");
            write(old.join(format!("{SESSION}.jsonl")));
            write(old.join(SESSION).join("subagents/agent-a1.jsonl"));
            write(old.join(format!("{OTHER}.jsonl")));
            follow(home.path(), &[SESSION.into()], Path::new("/Users/ana/repo/.claude/worktrees/t1"), Path::new(&new)).unwrap();
            let there = projects.join(project_folder(Path::new(&new)));
            assert!(there.join(format!("{SESSION}.jsonl")).is_file() && there.join(SESSION).join("subagents/agent-a1.jsonl").is_file(), "{new}");
            assert!(!old.join(format!("{SESSION}.jsonl")).exists() && !old.join(SESSION).exists());
            assert!(old.join(format!("{OTHER}.jsonl")).is_file(), "another session's stays");
            follow(home.path(), &[SESSION.into()], Path::new("/Users/ana/repo/.claude/worktrees/t1"), Path::new(&new)).unwrap();
        }
    }

    #[test]
    fn a_project_folder_left_with_nothing_goes() {
        let home = tempfile::tempdir().unwrap();
        let old = home.path().join("projects/-r-t1");
        write(old.join(format!("{SESSION}.jsonl")));
        follow(home.path(), &[SESSION.into()], Path::new("/r/t1"), Path::new("/w/t1")).unwrap();
        assert!(!old.exists() && home.path().join("projects/-w-t1").join(format!("{SESSION}.jsonl")).is_file());
        follow(&home.path().join("missing"), &[SESSION.into()], Path::new("/r/t1"), Path::new("/w/t1")).unwrap();
    }

    #[test]
    fn the_files_of_a_folder_that_is_gone_are_found_by_its_real_path() {
        let home = tempfile::tempdir().unwrap();
        let real = home.path().canonicalize().unwrap().join("real");
        std::fs::create_dir(&real).unwrap();
        std::os::unix::fs::symlink(&real, home.path().join("link")).unwrap();
        let projects = home.path().join("projects");
        std::fs::create_dir_all(real.join("new/t1")).unwrap();
        write(projects.join(project_folder(&real.join("repo/t1"))).join(format!("{SESSION}.jsonl")));
        follow(home.path(), &[SESSION.into()], &home.path().join("link/repo/t1"), &home.path().join("link/new/t1")).unwrap();
        assert!(projects.join(project_folder(&real.join("new/t1"))).join(format!("{SESSION}.jsonl")).is_file());
    }
}
