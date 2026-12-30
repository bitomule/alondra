// implements: edit-notice
//! The notice of the specs an agent's change touches: which files it changed, what Probata says of
//! them, and the words it reads. An agent is never held back: past the limit the reading goes on
//! by itself and is kept for the next change.
pub(crate) mod changes;
mod detail;
mod render;

use crate::probata_reading::{problems, settings, OpenLedger};
use alondra_domain_model::specs::{self, Files, SpecMode};
use alondra_engine_ports::edit_notices::{Answer, Asked, DetailQuery, DetailRefused, EditNotices, NoticeEvent, NoticeLog, Session};
use changes::Checkout;
use probata::{Source, Workspace, context, verify};
use render::{FileParts, Part, Rule};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, mpsc};
use std::time::{Duration, UNIX_EPOCH};

const LIMIT: Duration = Duration::from_secs(3);
/// A change of more files than this is a move of the tree, not an edit: only the first are read.
const FILES_PER_CHANGE: usize = 50;

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// A file of a checkout, as `(root, path in it)`.
type Changed = (PathBuf, String);
type Read = Vec<(Changed, Arc<FileParts>)>;
/// What a file said it implements and what the specs were when it was read.
type Marks = (String, String);
type Held = (String, String);

/// Called before Probata reads the specs.
type BeforeRead = Box<dyn Fn() + Send + Sync>;

struct State {
    limit: Duration,
    before_read: Option<BeforeRead>,
    known: Mutex<HashMap<Changed, (Marks, Arc<FileParts>)>>,
    reading: Mutex<HashMap<PathBuf, Arc<Mutex<()>>>>,
    looking: Mutex<HashMap<(String, PathBuf), Arc<Mutex<()>>>>,
    held: Mutex<HashMap<Held, Vec<Changed>>>,
}

#[derive(Clone)]
pub struct Notices(Arc<State>);

impl Default for Notices {
    fn default() -> Self {
        Self::waiting(LIMIT, None)
    }
}

/// The files of `root` as Alondra's own readers of its settings take them.
struct Folder<'a>(&'a Path);

impl Files for Folder<'_> {
    fn paths(&self) -> Vec<String> {
        vec![specs::SETTINGS_PATH.to_owned()]
    }

    fn read(&self, path: &str) -> Option<Vec<u8>> {
        std::fs::read(self.0.join(path)).ok()
    }
}

/// The folder of the specs of `root`, when Probata reads them.
fn specs_folder(root: &Path) -> Result<Option<String>, String> {
    let files = Folder(root);
    if files.read(specs::SETTINGS_PATH).is_none() {
        return Ok(None);
    }
    let (mode, dirs) = specs::mode(&files).map_err(|problem| problem.located())?;
    if mode == SpecMode::Off || !dirs.probata {
        return Ok(None);
    }
    Ok(Some(settings(&files)?.specs.dir))
}

/// What changes when the specs of `root` do, without reading them.
fn specs_mark(root: &Path, folder: &str) -> String {
    let mut hash = Sha256::new();
    let mut pending = vec![root.join(folder), root.join(specs::SETTINGS_PATH)];
    while let Some(path) = pending.pop() {
        let Ok(found) = std::fs::metadata(&path) else { continue };
        if found.is_dir() {
            let mut inside: Vec<PathBuf> = std::fs::read_dir(&path).into_iter().flatten().flatten().map(|entry| entry.path()).collect();
            inside.sort();
            pending.extend(inside);
        } else {
            let written = found.modified().ok().and_then(|at| at.duration_since(UNIX_EPOCH).ok()).map_or(0, |at| at.as_nanos());
            hash.update(format!("{}\0{written}\0{}\n", path.display(), found.len()));
        }
    }
    format!("{:x?}", hash.finalize())
}

/// The lines of a file that say what it implements or tests.
fn file_mark(path: &Path) -> String {
    let bytes = std::fs::read(path).unwrap_or_default();
    String::from_utf8_lossy(&bytes).lines().filter(|line| line.contains("implements:") || line.contains("spec:")).collect::<Vec<_>>().join("\n")
}

fn open(root: &Path, folder: &str) -> Result<Workspace, String> {
    let workspace = probata::read(&Source::Folder, &[root.join(folder)], root)?;
    match problems(root, &workspace, false).first() {
        Some(problem) => Err(format!("the specs cannot be read: {}", problem.message)),
        None => Ok(workspace),
    }
}

/// A rule that only gathers the rules under it, as a feature does, has nothing of its own to say.
fn gathers(component: &probata::model::Component, rule: &probata::model::Rule) -> bool {
    let under = format!("{}/", rule.id);
    rule.methods().is_none() && component.rules.iter().any(|other| other.id.starts_with(&under))
}

/// The judged checks that read `file`: Probata lists only the ones a runner runs, and a judge
/// reads the code that says it implements the rule.
fn judged(workspace: &Workspace, cx: &verify::Context<'_>, file: &str) -> Vec<(String, String)> {
    let mut found = Vec::new();
    for component in workspace.model.components.values() {
        for rule in &component.rules {
            let reference = format!("{}/{}", component.id, rule.id);
            let read = cx.implementations.get(&reference).or_else(|| cx.direct.get(&component.id));
            if !read.is_some_and(|read| probata::impact::binds(read, file)) {
                continue;
            }
            for method in rule.methods().into_iter().flatten().filter(|method| workspace.model.judged.contains_key(*method)) {
                found.push((format!("{reference}[{method}]"), method.to_string()));
            }
        }
    }
    found
}

/// What `file` touches, from the context Probata gives of it.
fn parts_of(workspace: &Workspace, root: &Path, cx: &verify::Context<'_>, file: &str) -> Result<FileParts, String> {
    let answer = context::context(&workspace.model, root, &workspace.files, cx, &context::Scope::Paths(vec![file.to_owned()]))?;
    let mut found = FileParts::default();
    for component in answer["components"].as_array().into_iter().flatten() {
        let id = component["id"].as_str().unwrap_or_default();
        for reopened in component["reopens"].as_array().into_iter().flatten() {
            let subject = reopened["subject"].as_str().unwrap_or_default();
            let method = subject.split_once('[').and_then(|(_, rest)| rest.split_once(']')).map_or(subject, |(method, _)| method);
            found.reopens.push((subject.to_owned(), method.to_owned()));
        }
        let touched = component["in_scope_by"].as_array().into_iter().flatten().any(|why| why.as_str() != Some("reopens"));
        let Some(model) = workspace.model.components.get(id).filter(|_| touched) else { continue };
        let mut part = Part { component: id.to_owned(), ..Part::default() };
        for rule in model.rules.iter().filter(|rule| !gathers(model, rule)) {
            let reference = format!("{id}/{}", rule.id);
            let named = cx.marks.get(file).is_some_and(|marks| marks.contains(&reference))
                || cx.direct.get(&reference).is_some_and(|files| probata::impact::binds(files, file));
            part.rules.push(Rule { title: probata::graph::title(rule), named });
            for link in &rule.rests_on {
                if !part.decisions.iter().any(|known| known.0 == link.path) {
                    let title = probata::links::find_decision(&workspace.model, &link.path).map_or_else(|| link.path.clone(), |found| found.title.clone());
                    part.decisions.push((link.path.clone(), title));
                }
            }
        }
        found.parts.push(part);
    }
    found.reopens.extend(judged(workspace, cx, file));
    Ok(found)
}

impl Notices {
    pub(crate) fn waiting(limit: Duration, before_read: Option<BeforeRead>) -> Self {
        Self(Arc::new(State {
            limit,
            before_read,
            known: Mutex::default(),
            reading: Mutex::default(),
            looking: Mutex::default(),
            held: Mutex::default(),
        }))
    }

    /// What each file touches. A file read before is not read again unless it says something else
    /// or the specs changed; agents that ask at once share one reading.
    fn read(&self, files: &[Changed]) -> Result<Read, String> {
        let mut roots: BTreeMap<&Path, Vec<&str>> = BTreeMap::new();
        for (root, file) in files {
            roots.entry(root).or_default().push(file);
        }
        let mut found = Read::new();
        for (root, files) in roots {
            let Some(folder) = specs_folder(root)? else { continue };
            let turn = locked(&self.0.reading).entry(root.to_path_buf()).or_default().clone();
            let _turn = locked(&turn);
            let specs = specs_mark(root, &folder);
            let mut unread = Vec::new();
            for file in files {
                let changed = (root.to_path_buf(), file.to_owned());
                let marks = (file_mark(&root.join(file)), specs.clone());
                match locked(&self.0.known).get(&changed).filter(|(known, _)| *known == marks) {
                    Some((_, parts)) => found.push((changed, parts.clone())),
                    None => unread.push((changed, marks)),
                }
            }
            if unread.is_empty() {
                continue;
            }
            if let Some(before) = &self.0.before_read {
                before();
            }
            let _ledger = OpenLedger::of(root);
            let workspace = open(root, &folder)?;
            let cx = verify::context(&workspace.model, root)?;
            cx.memoize_hashes();
            for (changed, marks) in unread {
                let parts = Arc::new(parts_of(&workspace, root, &cx, &changed.1)?);
                locked(&self.0.known).insert(changed.clone(), (marks, parts.clone()));
                found.push((changed, parts));
            }
        }
        Ok(found)
    }

    /// What the checkout holds now, kept as what the next command is compared with.
    fn since_last_look(&self, session: &str, root: &Path, log: &dyn NoticeLog) -> Result<Vec<String>, String> {
        let turn = locked(&self.0.looking).entry((session.to_owned(), root.to_path_buf())).or_default().clone();
        let _turn = locked(&turn);
        let key = root.to_string_lossy();
        let before = log.checkout(session, &key).map_err(|error| error.to_string())?;
        let after = changes::look(root)?;
        let before = match before {
            Some(kept) => serde_json::from_str(&kept).map_err(|error| error.to_string())?,
            None => Checkout { head: after.head.clone(), dirty: BTreeMap::new() },
        };
        let changed = changes::changed(root, &before, &after)?;
        save(session, &key, &after, log)?;
        Ok(changed)
    }

    /// Keeps the content of a file the edit tool wrote, so the next command does not count it again,
    /// and says whether it is other than the last one seen.
    fn looked_at(&self, session: &str, root: &Path, file: &str, log: &dyn NoticeLog) -> Result<bool, String> {
        let turn = locked(&self.0.looking).entry((session.to_owned(), root.to_path_buf())).or_default().clone();
        let _turn = locked(&turn);
        let key = root.to_string_lossy();
        let Some(kept) = log.checkout(session, &key).map_err(|error| error.to_string())? else { return Ok(true) };
        let mut kept: Checkout = serde_json::from_str(&kept).map_err(|error| error.to_string())?;
        let files = [file.to_owned()];
        let before = match kept.dirty.get(file) {
            Some(content) => Some(content.clone()),
            None => changes::committed(root, &kept.head, &files)?.remove(file),
        };
        let now = changes::contents(root, &files)?;
        let changed = before.as_ref() != now.get(file);
        kept.dirty.extend(now);
        save(session, &key, &kept, log)?;
        Ok(changed)
    }

    fn changes(&self, session: &Session, asked: &Asked, log: &dyn NoticeLog) -> Result<Vec<Changed>, String> {
        match &asked.event {
            NoticeEvent::Edited { files } => {
                let mut changed = Vec::new();
                for file in files {
                    let Some((root, inside)) = changes::checkout_of(&asked.cwd.join(file)) else { continue };
                    if specs_folder(&root)?.is_some() && self.looked_at(&session.session, &root, &inside, log)? {
                        changed.push((root, inside));
                    }
                }
                Ok(changed)
            }
            NoticeEvent::Ran | NoticeEvent::Started => {
                let Some((root, _)) = changes::checkout_of(&asked.cwd) else { return Ok(Vec::new()) };
                if specs_folder(&root)?.is_none() {
                    return Ok(Vec::new());
                }
                if asked.event == NoticeEvent::Started {
                    let key = root.to_string_lossy();
                    if log.checkout(&session.session, &key).map_err(|error| error.to_string())?.is_none() {
                        save(&session.session, &key, &changes::look(&root)?, log)?;
                    }
                    return Ok(Vec::new());
                }
                let changed = self.since_last_look(&session.session, &root, log)?;
                Ok(changed.into_iter().filter(|file| root.join(file).is_file()).map(|file| (root.clone(), file)).collect())
            }
            NoticeEvent::Compacted | NoticeEvent::Collect => Ok(Vec::new()),
        }
    }

    /// Runs `work` on a thread of its own and waits for it at most the limit.
    fn within<T: Send + 'static>(&self, work: impl FnOnce(&Self) -> Result<T, String> + Send + 'static) -> Result<T, String> {
        let (done, wait) = mpsc::channel();
        let notices = self.clone();
        std::thread::spawn(move || {
            let _ = done.send(work(&notices));
        });
        wait.recv_timeout(self.0.limit).unwrap_or_else(|_| Err("the notice timed out".to_owned()))
    }

    /// The text of what `read` touches that `agent` has not been told, recorded as told.
    fn told(&self, session: &Session, agent: &str, read: &Read, log: &dyn NoticeLog) -> Result<Option<String>, String> {
        let known = log.known(&session.session, agent).map_err(|error| error.to_string())?;
        let mut new: Vec<String> = read.iter().flat_map(|(_, file)| &file.parts).map(|part| part.component.clone()).filter(|component| !known.contains(component)).collect();
        new.sort();
        new.dedup();
        if new.is_empty() {
            return Ok(None);
        }
        let claimed = log.claim(session, agent, &new).map_err(|error| error.to_string())?;
        let mut parts: Vec<Part> = Vec::new();
        let mut files: Vec<String> = Vec::new();
        let mut reopens = BTreeMap::new();
        for ((root, file), touched) in read {
            let mut tells = false;
            for part in touched.parts.iter().filter(|part| claimed.contains(&part.component)) {
                tells = true;
                match parts.iter_mut().find(|known| known.component == part.component) {
                    Some(known) => known.rules.iter_mut().zip(&part.rules).for_each(|(known, rule)| known.named |= rule.named),
                    None => parts.push(part.clone()),
                }
            }
            if tells {
                files.push(file.clone());
                reopens.extend(touched.reopens.iter().map(|(subject, method)| ((root.display().to_string(), subject.clone()), method.clone())));
            }
        }
        Ok((!parts.is_empty()).then(|| render::notice(&files, &parts.iter().collect::<Vec<_>>(), &reopens)))
    }
}

fn save(session: &str, root: &str, checkout: &Checkout, log: &dyn NoticeLog) -> Result<(), String> {
    let text = serde_json::to_string(checkout).map_err(|error| error.to_string())?;
    log.save_checkout(session, root, &text).map_err(|error| error.to_string())
}

impl EditNotices for Notices {
    fn notice(&self, session: &Session, asked: Asked, log: Arc<dyn NoticeLog>) -> Answer {
        let agent = asked.agent.clone().unwrap_or_default();
        let holder = (session.session.clone(), agent.clone());
        let line = |files: &str, reason: String| Some(format!("edit notice: session {} file {files}: {reason}", session.session));
        let about = match &asked.event {
            NoticeEvent::Edited { files } => files.iter().map(|file| file.display().to_string()).collect::<Vec<_>>().join(", "),
            _ => asked.cwd.display().to_string(),
        };
        if asked.event == NoticeEvent::Compacted {
            return Answer { notice: None, problem: log.forget(&session.session, &agent).err().and_then(|error| line(&about, error.to_string())) };
        }
        let held = match asked.event {
            NoticeEvent::Collect => locked(&self.0.held).remove(&holder).unwrap_or_default(),
            _ => Vec::new(),
        };
        let work = {
            let (session, asked, log, held, holder) = (session.clone(), asked.clone(), log.clone(), held.clone(), holder.clone());
            move |notices: &Self| {
                let mut changed = if asked.event == NoticeEvent::Collect { held } else { notices.changes(&session, &asked, &*log)? };
                changed.truncate(FILES_PER_CHANGE);
                if asked.later && asked.event != NoticeEvent::Collect {
                    locked(&notices.0.held).entry(holder).or_default().extend(changed);
                    return Ok(Read::new());
                }
                changed.sort();
                changed.dedup();
                notices.read(&changed)
            }
        };
        match self.within(work).and_then(|read| self.told(session, &agent, &read, &*log)) {
            Ok(notice) => Answer { notice, problem: None },
            Err(reason) => {
                if !held.is_empty() {
                    locked(&self.0.held).entry(holder).or_default().extend(held);
                }
                Answer { notice: None, problem: line(&about, reason) }
            }
        }
    }

    fn detail(&self, own: &Path, worktrees: &[PathBuf], query: &DetailQuery) -> Result<serde_json::Value, DetailRefused> {
        detail::answer(own, worktrees, query)
    }
}

#[cfg(test)]
#[path = "edit_notices_tests.rs"]
mod tests;
