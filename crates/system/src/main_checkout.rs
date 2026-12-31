// implements: merge-queue/queue
//! The main checkout of a pull request's repository, which stays on the Mac when the worktrees of its
//! task go.
use crate::spec_worktree::{GitSpecWorktrees, repository_identity};
use alondra_domain_model::{DomainState, Task, TaskId, WorktreeOrigin, normalize_pr_repository};
use alondra_engine_ports::spec_worktrees::SpecWorktrees as _;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// The worktrees the task has or had, the one Alondra made for it first.
fn own_first(task: &Task) -> Vec<(&String, WorktreeOrigin)> {
    let mut held: Vec<_> = task.worktrees.iter().map(|(path, worktree)| (path, worktree.origin)).collect();
    held.sort_by_key(|(_, origin)| *origin != WorktreeOrigin::Task);
    held
}

/// The repository recorded where `worktree` was stored, or else the nearest folder still on
/// disk above it.
fn left_by(worktree: &Path) -> Option<PathBuf> {
    crate::worktrees_root::repository(worktree).and_then(|recorded| recorded.canonicalize().ok())
        .or_else(|| worktree.ancestors().skip(1).find_map(|folder| folder.canonicalize().ok()))
}

/// The main checkout of the repository `worktree` belongs to, or belonged to before it went.
fn main_checkout_behind(worktree: &Path) -> Option<PathBuf> {
    let folder = worktree.canonicalize().ok().or_else(|| left_by(worktree))?;
    let common = repository_identity(&folder)?;
    match common.file_name()? == ".git" {
        true => common.parent().map(Path::to_path_buf),
        false => Some(common),
    }
}

/// The main checkout whose `origin` is `repository`, looked for behind the worktrees of `task` first
/// and then behind those of every other task, each checkout asked once. One without an `origin` is
/// taken for it only behind the worktree Alondra made for `task`.
pub(crate) fn main_checkout_of(state: &DomainState, task: &TaskId, repository: &str) -> Option<PathBuf> {
    let wanted = normalize_pr_repository(repository);
    let mut asked = BTreeSet::new();
    let mut is_wanted = |checkout: &PathBuf, made_by_alondra: bool| {
        asked.insert(checkout.clone()) && match GitSpecWorktrees.origin(checkout) {
            Some(origin) => normalize_pr_repository(&origin) == wanted,
            None => made_by_alondra,
        }
    };
    let held = own_first(state.tasks.get(task)?);
    let behind_its_own = held.into_iter()
        .filter_map(|(path, origin)| Some((main_checkout_behind(Path::new(path))?, origin == WorktreeOrigin::Task)))
        .find(|(checkout, made_by_alondra)| is_wanted(checkout, *made_by_alondra));
    if let Some((checkout, _)) = behind_its_own {
        return Some(checkout);
    }
    let folders: BTreeMap<&Path, &Path> = state.tasks.values().flat_map(|other| other.worktrees.keys())
        .filter_map(|path| Some((Path::new(path).parent()?, Path::new(path)))).collect();
    folders.into_values().filter_map(main_checkout_behind).find(|checkout| is_wanted(checkout, false))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spec_worktree::tests::run;
    use crate::test_support::Directory;

    fn task_with(id: &str, worktrees: &[(&Path, WorktreeOrigin, bool)]) -> alondra_domain_model::Task {
        let mut task: alondra_domain_model::Task = serde_json::from_value(serde_json::json!({
            "id": id, "request_id": "r", "agent_id": "c", "title": "Refunds", "state": "in_review", "revision": 1,
            "started": true, "review_prs": false, "created_revision": 0, "pending_user_inputs": [], "final_presentation": null, "pr_id": null,
            "dependencies": [], "stack": null, "documents": {}, "archived": false, "model": null,
        })).unwrap();
        for (path, origin, held) in worktrees {
            task.worktrees.insert(path.to_str().unwrap().into(), alondra_domain_model::TaskWorktree {
                origin: *origin, branch: None, discard: false, end: (!held).then_some(alondra_domain_model::WorktreeEnd::ReleasedWhileIdle),
            });
        }
        task
    }

    // spec: merge-queue/queue/an-accepted-pull-request-that-does-not-clash-with-what-main-gained-is-merged-at-the-head-the-node-pushed
    #[test]
    fn the_main_checkout_of_a_pull_request_is_found_by_its_repository_once_the_worktrees_are_gone() {
        let dir = Directory::new();
        std::fs::create_dir_all(&*dir).unwrap();
        let root = dir.canonicalize().unwrap();
        let checkout = |name: &str| {
            let repository = root.join("projects").join(name);
            std::fs::create_dir_all(&repository).unwrap();
            run(&repository, &["init", "-q", "-b", "main"]);
            run(&repository, &["remote", "add", "origin", &format!("https://github.com/Owner/{name}.git")]);
            run(&repository, &["commit", "-q", "--allow-empty", "-m", "Start"]);
            repository
        };
        let (app, site) = (checkout("app"), checkout("site"));
        let stored = root.join("volume/worktrees");
        for (name, repository) in [("app", &app), ("site", &site)] {
            std::fs::create_dir_all(stored.join(name)).unwrap();
            let record = alondra_engine_ports::worktrees::Repository {
                repository: repository.clone(), root: alondra_core::options::WorktreesRoot { path: stored.clone(), volume_id: "volume".into() },
            };
            std::fs::write(stored.join(name).join(".alondra-repository.json"), serde_json::to_vec(&record).unwrap()).unwrap();
        }
        let (made, entered) = (stored.join("app/refunds"), stored.join("site/refunds"));
        run(&site, &["worktree", "add", "-q", "-b", "refunds", entered.to_str().unwrap()]);
        let nested = made.join(".scratch/site");
        let earlier = site.join(".claude/worktrees/earlier");
        let mut state = DomainState::new("epoch");
        let mut found = |worktrees: &[(&Path, WorktreeOrigin, bool)], repository: &str| {
            state.tasks.insert("t".into(), task_with("t", worktrees));
            state.tasks.insert("earlier".into(), task_with("earlier", &[(&earlier, WorktreeOrigin::Task, false)]));
            main_checkout_of(&state, &"t".into(), repository)
        };
        let released = (made.as_path(), WorktreeOrigin::Task, false);

        let beside_another = [released, (entered.as_path(), WorktreeOrigin::Entered, true)];
        assert_eq!(found(&beside_another, "owner/app"), Some(app.clone()), "the worktree of another repository the task holds is not its own");
        assert_eq!(found(&beside_another, "owner/site"), Some(site.clone()), "never the worktree itself, which can go while it is read");
        assert_eq!(found(&[released, (nested.as_path(), WorktreeOrigin::Entered, false)], "owner/site"), Some(site.clone()), "an earlier task worked in that repository");
        assert_eq!(found(&[released], "owner/unknown"), None);
    }
}
