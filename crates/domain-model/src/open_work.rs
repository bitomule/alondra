// implements: daemon-memory
//! What a command reads instead of every task the domain ever had: the tasks still open, or ended
//! with something a rule has left to do, and the tasks of each request. The state keeps them as the
//! last command left them, and a command reads them with what it wrote since. A state that cannot
//! tell what changed since they were kept reads every task.
use super::*;
use crate::persistent_map::Selection;
use std::collections::BTreeSet;

/// Neither stored nor compared: it says nothing the tasks and requests do not.
#[derive(Clone, Default)]
pub(crate) struct OpenWork {
    unsettled: Selection<TaskId>,
    stacked: Selection<TaskId>,
    requests: Selection<RequestId>,
    by_request: TasksByRequest,
}

/// The tasks of each request in one version of the tasks, with some that may have left it since.
#[derive(Clone, Default)]
struct TasksByRequest {
    version: Option<u64>,
    tasks: PersistentMap<RequestId, BTreeSet<TaskId>>,
}

impl PartialEq for OpenWork {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}
impl Eq for OpenWork {}

impl std::fmt::Debug for OpenWork {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("OpenWork")
    }
}

impl Task {
    /// It has not ended, or it ended and a rule still has something to take from it. The rules that
    /// run on every command read only these tasks, so what they look for in an ended task counts here.
    fn unsettled(&self) -> bool {
        !self.state.terminal()
            || self.owns_slot()
            || self.slot.holds_a_wait()
            || self.turn_held.is_some()
            || self.running_reason.is_some()
            || self.github_wait.is_some()
            || !self.allowed.is_empty()
            || !self.specs.requested.is_empty()
            || self.command_runs.iter().flat_map(|run| &run.commands).any(|command| command.end.is_none())
    }
}

impl TasksByRequest {
    fn after(&self, tasks: &PersistentMap<TaskId, Task>) -> Self {
        let mut next = self.clone();
        let mut add = |task: &Task| {
            if next.tasks.get(&task.request_id).is_none_or(|known| !known.contains(&task.id)) {
                next.tasks.get_or_insert_with(task.request_id.clone(), BTreeSet::new).insert(task.id.clone());
            }
        };
        match self.version.and_then(|version| tasks.written_since_version(version)) {
            Some(written) => written.iter().filter_map(|id| tasks.get(id)).for_each(&mut add),
            None if self.version == Some(tasks.version()) => {}
            None => tasks.values().for_each(&mut add),
        }
        next.version = Some(tasks.version());
        next
    }
}

impl DomainState {
    /// Keeps what the next command reads instead of every task. Called once a command has written
    /// all it writes: a later write only makes the next command read more.
    pub fn keep_open_work(&mut self) {
        self.open_work = OpenWork {
            unsettled: self.tasks.select(&self.open_work.unsettled, Task::unsettled),
            stacked: self.tasks.select(&self.open_work.stacked, |task| task.stack.is_some()),
            requests: self.requests.select(&self.open_work.requests, |request| !request.closed),
            by_request: self.open_work.by_request.after(&self.tasks),
        };
    }

    /// Whether what it keeps is what a look at every task and request finds.
    #[doc(hidden)]
    pub fn open_work_is_whole(&self) -> bool {
        let mut whole = self.clone();
        whole.open_work = OpenWork::default();
        let ids = |state: &DomainState| (
            state.unsettled_tasks().map(|task| task.id.clone()).collect::<Vec<_>>(),
            state.stacked_tasks().map(|task| task.id.clone()).collect::<Vec<_>>(),
            state.open_requests().map(|request| request.id.clone()).collect::<Vec<_>>(),
            state.requests.keys().map(|request| state.tasks_of_request(request).into_iter().map(|task| task.id.clone()).collect::<Vec<_>>()).collect::<Vec<_>>(),
        );
        ids(self) == ids(&whole) && self.settled_tasks_stay_so()
    }

    /// Every task that has not ended, and those that ended with something a rule still has to take
    /// from them, by id.
    pub fn unsettled_tasks(&self) -> impl DoubleEndedIterator<Item = &Task> + use<'_> {
        self.tasks.choose(&self.open_work.unsettled, Task::unsettled).into_iter().map(|(_, task)| task)
    }

    /// The tasks neither over nor ending, by id.
    pub fn open_tasks(&self) -> impl DoubleEndedIterator<Item = &Task> + use<'_> {
        self.unsettled_tasks().filter(|task| !task.over())
    }

    /// The tasks whose pull request is stacked on another task's, by id.
    pub(crate) fn stacked_tasks(&self) -> impl Iterator<Item = &Task> + use<'_> {
        self.tasks.choose(&self.open_work.stacked, |task| task.stack.is_some()).into_iter().map(|(_, task)| task)
    }

    /// The requests not closed, by id.
    pub fn open_requests(&self) -> impl Iterator<Item = &Request> + use<'_> {
        self.requests.choose(&self.open_work.requests, |request| !request.closed).into_iter().map(|(_, request)| request)
    }

    /// The tasks of `request`, by id.
    pub fn tasks_of_request<'a>(&'a self, request: &RequestId) -> Vec<&'a Task> {
        let kept = &self.open_work.by_request;
        let of_request = |id: &TaskId| self.tasks.get(id).filter(|task| task.request_id == *request);
        let known = kept.tasks.get(request).into_iter().flatten();
        if kept.version == Some(self.tasks.version()) {
            return known.filter_map(of_request).collect();
        }
        match kept.version.and_then(|version| self.tasks.written_since_version(version)) {
            Some(written) => known.chain(written).collect::<BTreeSet<_>>().into_iter().filter_map(of_request).collect(),
            None => self.tasks.values().filter(|task| task.request_id == *request).collect(),
        }
    }
}
