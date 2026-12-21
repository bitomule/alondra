// implements: command-runs
//! The commands of every task, kept in line with the domain: a command a node handed Alondra
//! starts once its task holds a slot of the admission gate, a command of a task that ended stops
//! without a word to its node, and a command an earlier run of Alondra started is stopped and
//! reported cut short.
use crate::runner::{self, Running, Spec};
use alondra_domain_model::command_runs::{CommandEnd, CommandRun, RUNS_DIR};
use alondra_domain_model::{Command, DomainState, Task, TaskId, WorktreeEnd, WorktreeOrigin};
use alondra_foundation::clock;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::Sender;
use std::time::Duration;

/// The slots of the admission gate, as the commands see them.
pub trait Slots: Send + Sync {
    /// Whether a command of `task` may start now: its task holds a slot, or the gate gives it one.
    fn may_start(&self, task: &TaskId) -> bool;
    /// A command of `task` ended by itself: its slot passes to the turn that reads how it ended.
    fn ended(&self, task: &TaskId);
}

/// No gate: every command starts at once.
pub struct Open;

impl Slots for Open {
    fn may_start(&self, _: &TaskId) -> bool {
        true
    }
    fn ended(&self, _: &TaskId) {}
}

/// A command of a node's call: its task, the call and its place in it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Key {
    pub task: TaskId,
    pub run: String,
    pub index: usize,
}

/// A command that ended, as its thread reports it.
#[derive(Debug)]
pub struct Ended {
    pub key: Key,
    pub end: CommandEnd,
}

pub struct Runs {
    /// This run of Alondra: a command another one started is not running any more.
    boot: String,
    live: BTreeMap<Key, (Running, PathBuf)>,
    /// The commands whose end this run reported, with the end: a pass records it again for as long
    /// as the domain does not hold it, so a record that was lost never leaves a command running.
    reported: BTreeMap<Key, CommandEnd>,
    ended: Sender<Ended>,
    slots: Arc<dyn Slots>,
}

impl Runs {
    pub fn new(boot: impl Into<String>, ended: Sender<Ended>) -> Self {
        Self { boot: boot.into(), live: BTreeMap::new(), reported: BTreeMap::new(), ended, slots: Arc::new(Open) }
    }

    /// These runs start a command only when `slots` says its task may.
    pub fn gated(self, slots: Arc<dyn Slots>) -> Self {
        Self { slots, ..self }
    }

    /// Brings the commands that run in line with `state`, at `now_ms`: what it returns is for the
    /// domain to record.
    pub fn reconcile(&mut self, state: &DomainState, now_ms: i64) -> Vec<Command> {
        let ended: Vec<Key> = self.live.keys().filter(|key| state.tasks.get(&key.task).is_none_or(task_ended)).cloned().collect();
        for key in ended {
            if let Some((running, recorded)) = self.live.remove(&key) {
                running.stop();
                let _ = std::fs::remove_file(recorded);
                self.reported.insert(key, CommandEnd::Cut);
            }
        }
        let mut recorded = Vec::new();
        for task in state.tasks.values().filter(|task| !task.command_runs.is_empty() && !task_ended(task)) {
            let mut may_start = None;
            for run in &task.command_runs {
                for (index, command) in run.commands.iter().enumerate() {
                    let key = Key { task: task.id.clone(), run: run.id.clone(), index };
                    if command.end.is_some() || self.live.contains_key(&key) {
                        continue;
                    }
                    if let Some(end) = self.reported.get(&key) {
                        recorded.push(ended_command(&key, end.clone()));
                        continue;
                    }
                    let dir = worktree(task);
                    let pid_file = dir.as_deref().map(|dir| record_path(dir, run, index));
                    if let Some(file) = &pid_file {
                        runner::stop_recorded(file);
                    }
                    if command.started.as_ref().is_some_and(|started| started.boot != self.boot) {
                        self.reported.insert(key.clone(), CommandEnd::Cut);
                        recorded.push(ended_command(&key, CommandEnd::Cut));
                        continue;
                    }
                    if !*may_start.get_or_insert_with(|| self.slots.may_start(&task.id)) {
                        continue;
                    }
                    recorded.push(self.start(task, run, index, key, dir, now_ms));
                }
            }
        }
        recorded
    }

    /// What the domain records of a command that ended.
    pub fn ended(&mut self, ended: Ended) -> Command {
        if ended.end != CommandEnd::Cut {
            self.slots.ended(&ended.key.task);
        }
        if let Some((_, recorded)) = self.live.remove(&ended.key) {
            let _ = std::fs::remove_file(recorded);
        }
        self.reported.insert(ended.key.clone(), ended.end.clone());
        ended_command(&ended.key, ended.end)
    }

    /// Stops the commands that reached their time limit at `now`; each reports its end as timed out.
    pub fn expire(&mut self, now: clock::Instant) {
        for (running, _) in self.live.values().filter(|(running, _)| running.expired(now)) {
            running.time_out();
        }
    }

    /// The earliest time limit of a command still running.
    pub fn next_deadline(&self) -> Option<clock::Instant> {
        self.live.values().filter(|(running, _)| !running.timed_out()).map(|(running, _)| running.deadline()).min()
    }

    /// The commands this run of Alondra has running.
    pub fn running(&self) -> impl Iterator<Item = (&Key, i32)> {
        self.live.iter().map(|(key, (running, _))| (key, running.pid()))
    }

    fn start(&mut self, task: &Task, run: &CommandRun, index: usize, key: Key, dir: Option<PathBuf>, now_ms: i64) -> Command {
        let Some(dir) = dir else {
            let end = CommandEnd::CannotStart { reason: "its task has no worktree to run it in".into() };
            self.reported.insert(key.clone(), end.clone());
            return ended_command(&key, end);
        };
        keep_out_of_git(&dir);
        let command = &run.commands[index];
        let shown = run.output_path(index);
        let spec = Spec {
            output: dir.join(&shown),
            dir: dir.clone(),
            arguments: command.arguments.clone(),
            limit: Duration::from_secs(u64::from(command.time_limit_minutes) * 60),
            shown,
        };
        let sender = self.ended.clone();
        let reported = key.clone();
        match runner::start(spec, move |end| {
            let _ = sender.send(Ended { key: reported, end });
        }) {
            Ok(running) => {
                let pid_file = record_path(&dir, run, index);
                if let Err(error) = running.record(&pid_file) {
                    log!("could not record command {} of {} of task {}: {error}", index + 1, run.id, task.id);
                }
                self.live.insert(key.clone(), (running, pid_file));
                Command::RecordCommandStarted { task_id: key.task, run: key.run, index, boot: self.boot.clone(), at_ms: now_ms }
            }
            Err(end) => {
                self.reported.insert(key.clone(), end.clone());
                ended_command(&key, end)
            }
        }
    }
}

/// A task that was cancelled or closed, or is being: its commands stop.
fn task_ended(task: &Task) -> bool {
    task.state.terminal() || task.ending.is_some()
}

fn ended_command(key: &Key, end: CommandEnd) -> Command {
    Command::RecordCommandEnded { task_id: key.task.clone(), run: key.run.clone(), index: key.index, end }
}

/// The worktree the task's node works in.
pub fn worktree(task: &Task) -> Option<PathBuf> {
    task.worktrees.iter()
        .filter(|(_, worktree)| matches!(worktree.origin, WorktreeOrigin::Task | WorktreeOrigin::Inherited))
        .find(|(_, worktree)| matches!(worktree.end, None | Some(WorktreeEnd::UsersOwn | WorktreeEnd::KeptByUser)))
        .map(|(path, _)| PathBuf::from(path))
}

fn record_path(dir: &Path, run: &CommandRun, index: usize) -> PathBuf {
    dir.join(RUNS_DIR).join(&run.id).join(format!("{}.pid", index + 1))
}

/// The outputs stay out of the repository's changes, whatever its own ignore rules say.
fn keep_out_of_git(dir: &Path) {
    let scratch = dir.join(".scratch");
    let ignore = scratch.join(".gitignore");
    if !ignore.exists() && std::fs::create_dir_all(&scratch).is_ok() {
        let _ = std::fs::write(ignore, "*\n");
    }
}

#[cfg(test)]
#[path = "runs_tests.rs"]
pub(crate) mod tests;
