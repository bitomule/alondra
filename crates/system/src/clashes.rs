// implements: clash-notice
//! Whether the work of a task clashes with that of the others of its repository, told to its agent
//! once. What each worktree held is kept from the last event of its own agent, so another one is
//! only read the first time it is compared. Nothing here holds an agent back: past the limit the
//! look goes on by itself and is kept for the next event.
mod peers;
mod render;
mod snapshot;
mod verdict;

use crate::edit_notices::changes::checkout_of;
use alondra_domain_model::{DomainState, TaskId};
use alondra_engine_ports::clashes::{ClashNotices, Clashed};
use alondra_engine_ports::edit_notices::{Answer, Asked, NoticeEvent, NoticeLog, Session};
use peers::{Peer, Tree};
use snapshot::Snapshot;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, mpsc};
use std::time::Duration;

const LIMIT: Duration = Duration::from_secs(3);

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Called before each file is compared.
type BeforeCompare = Box<dyn Fn() + Send + Sync>;
type Holder = (String, String);

struct State {
    limit: Duration,
    before_compare: Option<BeforeCompare>,
    seen: Mutex<HashMap<Tree, Arc<Snapshot>>>,
    turns: Mutex<HashMap<Tree, Arc<Mutex<()>>>>,
    repositories: Mutex<HashMap<PathBuf, PathBuf>>,
    verdicts: verdict::Verdicts,
    pending: Mutex<HashMap<Holder, BTreeSet<PathBuf>>>,
}

#[derive(Clone)]
pub struct Clashes(Arc<State>);

impl Default for Clashes {
    fn default() -> Self {
        Self::waiting(LIMIT, None)
    }
}

/// What a look found: per task, how it reads and the files that clash.
struct Found {
    tasks: Vec<(render::Other, Vec<String>)>,
    unread: Vec<(String, String)>,
}

impl Clashes {
    pub(crate) fn waiting(limit: Duration, before_compare: Option<BeforeCompare>) -> Self {
        Self(Arc::new(State {
            limit,
            before_compare,
            seen: Mutex::default(),
            turns: Mutex::default(),
            repositories: Mutex::default(),
            verdicts: verdict::Verdicts::default(),
            pending: Mutex::default(),
        }))
    }

    #[cfg(test)]
    pub(crate) fn compared(&self) -> usize {
        self.0.verdicts.compared()
    }

    fn repository(&self, folder: &Path) -> Result<PathBuf, String> {
        if let Some(known) = locked(&self.0.repositories).get(folder) {
            return Ok(known.clone());
        }
        let found = crate::spec_worktree::repository_identity(folder).ok_or_else(|| format!("git cannot read {}", folder.display()))?;
        locked(&self.0.repositories).insert(folder.to_path_buf(), found.clone());
        Ok(found)
    }

    /// What `tree` holds now when `again`, else what it held when it was last seen.
    fn snapshot(&self, tree: &Tree, again: bool) -> Result<Arc<Snapshot>, String> {
        let turn = locked(&self.0.turns).entry(tree.clone()).or_default().clone();
        let _turn = locked(&turn);
        if let Some(seen) = locked(&self.0.seen).get(tree).filter(|_| !again) {
            return Ok(seen.clone());
        }
        let found = Arc::new(Snapshot::of(tree)?);
        locked(&self.0.seen).insert(tree.clone(), found.clone());
        Ok(found)
    }

    /// The checkouts of `roots` that are worktrees of the task, each with what it holds now.
    fn own(&self, state: &DomainState, task: &TaskId, roots: &BTreeSet<PathBuf>) -> Result<Vec<(PathBuf, Arc<Snapshot>)>, String> {
        let held = crate::spec_worktree::worktrees(state, task);
        roots.iter().filter(|root| held.contains(root))
            .map(|root| Ok((root.clone(), self.snapshot(&Tree::Live(root.clone()), true)?)))
            .collect()
    }

    fn look(&self, state: &DomainState, task: &TaskId, roots: &BTreeSet<PathBuf>) -> Result<Found, String> {
        let mut found = Found { tasks: Vec::new(), unread: Vec::new() };
        let own = self.own(state, task, roots)?;
        if own.is_empty() {
            return Ok(found);
        }
        for Peer { task: other, title, trees } in peers::of(state, task) {
            let mut files = BTreeSet::new();
            let mut described = None;
            for (tree, repository) in trees {
                let repository = match repository.map_or_else(|| self.repository(tree.folder()), Ok) {
                    Ok(repository) => repository,
                    // A folder that is gone holds no work to compare.
                    Err(_) if !tree.folder().exists() => continue,
                    Err(reason) => {
                        found.unread.push((other.0.clone(), reason));
                        continue;
                    }
                };
                for (root, mine) in &own {
                    if self.repository(root).ok().as_ref() != Some(&repository) {
                        continue;
                    }
                    let clashing = self.snapshot(&tree, false).and_then(|theirs| {
                        Ok((self.0.verdicts.clashing(root, mine, &tree, &theirs, self.0.before_compare.as_deref())?, theirs))
                    });
                    match clashing {
                        Ok((clashing, theirs)) if !clashing.is_empty() => {
                            described.get_or_insert_with(|| render::Other::of(&title, &tree, &theirs));
                            files.extend(clashing);
                        }
                        Ok(_) => {}
                        Err(reason) => found.unread.push((other.0.clone(), reason)),
                    }
                }
            }
            if let Some(mut described) = described {
                described.task = other.0.clone();
                found.tasks.push((described, files.into_iter().collect()));
            }
        }
        Ok(found)
    }

    /// Runs `work` on a thread of its own and waits for it at most the limit.
    fn within<T: Send + 'static>(&self, work: impl FnOnce(&Self) -> Result<T, String> + Send + 'static) -> Result<T, String> {
        let (done, wait) = mpsc::channel();
        let clashes = self.clone();
        std::thread::spawn(move || {
            let _ = done.send(work(&clashes));
        });
        wait.recv_timeout(self.0.limit).unwrap_or_else(|_| Err("the look timed out".to_owned()))
    }

    /// The text of the clashes `agent` has not been told, recorded as told.
    fn told(session: &Session, agent: &str, found: Vec<(render::Other, Vec<String>)>, log: &dyn NoticeLog) -> Result<Option<String>, String> {
        if found.is_empty() {
            return Ok(None);
        }
        let known = log.clashes_known(&session.session, agent).map_err(|error| error.to_string())?;
        let new: Vec<Clashed> = found.iter()
            .flat_map(|(other, files)| files.iter().map(|file| Clashed { task: other.task.clone(), file: file.clone() }))
            .filter(|clash| !known.contains(clash))
            .collect();
        if new.is_empty() {
            return Ok(None);
        }
        let claimed = log.claim_clashes(session, agent, &new).map_err(|error| error.to_string())?;
        let mut files: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for clash in &claimed {
            files.entry(&clash.task).or_default().push(&clash.file);
        }
        let tasks: Vec<_> = found.iter().filter_map(|(other, _)| Some((other, files.remove(other.task.as_str())?))).collect();
        Ok((!tasks.is_empty()).then(|| render::notice(&tasks)))
    }
}

/// The checkouts an event is about.
fn roots(asked: &Asked) -> BTreeSet<PathBuf> {
    match &asked.event {
        NoticeEvent::Edited { files } => files.iter().filter_map(|file| checkout_of(&asked.cwd.join(file))).map(|(root, _)| root).collect(),
        NoticeEvent::Ran => checkout_of(&asked.cwd).map(|(root, _)| root).into_iter().collect(),
        NoticeEvent::Started | NoticeEvent::Compacted | NoticeEvent::Collect => BTreeSet::new(),
    }
}

impl ClashNotices for Clashes {
    fn notice(&self, state: Arc<DomainState>, session: &Session, asked: Asked, log: Arc<dyn NoticeLog>) -> Answer {
        if matches!(asked.event, NoticeEvent::Started | NoticeEvent::Compacted) {
            return Answer::default();
        }
        let agent = asked.agent.clone().unwrap_or_default();
        let holder = (session.session.clone(), agent.clone());
        let task = TaskId::from(session.task.clone());
        let line = |about: &str, reason: &str| format!("clash notice: session {}{about}: {reason}", session.session);
        let collects = asked.event == NoticeEvent::Collect;
        let held = if collects { locked(&self.0.pending).remove(&holder).unwrap_or_default() } else { BTreeSet::new() };
        if collects && held.is_empty() {
            return Answer::default();
        }
        let later = asked.later && !collects;
        let work = {
            let (held, holder) = (held.clone(), holder.clone());
            move |clashes: &Self| {
                let roots = if collects { held } else { roots(&asked) };
                if later {
                    clashes.own(&state, &task, &roots)?;
                    locked(&clashes.0.pending).entry(holder).or_default().extend(roots);
                    return Ok(Found { tasks: Vec::new(), unread: Vec::new() });
                }
                clashes.look(&state, &task, &roots)
            }
        };
        let mut problems = Vec::new();
        let notice = self.within(work).and_then(|found| {
            problems.extend(found.unread.iter().map(|(other, reason)| line(&format!(" task {other}"), reason)));
            Self::told(session, &agent, found.tasks, &*log)
        });
        let notice = notice.unwrap_or_else(|reason| {
            if !held.is_empty() {
                locked(&self.0.pending).entry(holder).or_default().extend(held);
            }
            problems.push(line("", &reason));
            None
        });
        Answer { notice, problem: (!problems.is_empty()).then(|| problems.join("\n")) }
    }
}

#[cfg(test)]
#[path = "clashes_tests.rs"]
mod tests;
