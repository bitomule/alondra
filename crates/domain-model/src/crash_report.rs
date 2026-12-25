// implements: session-recovery/refused-launch
// implements: task-close/cancelled-task
//! The failures a crash report explains, read from a task's lifecycle journal: its node's session
//! ended on its own, a message never reached it, or its execution did not come back when the daemon
//! started again. The “Send crash report” button of the task offers a report of the last one.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReportedFailure {
    SessionEnded,
    MessageNotDelivered,
    NotResumed,
}

impl ReportedFailure {
    /// The failure `word` names.
    pub fn named(word: &str) -> Option<Self> {
        [Self::SessionEnded, Self::MessageNotDelivered, Self::NotResumed].into_iter().find(|failure| failure.word() == word)
    }
    /// The kind of failure as `alondra report send --kind` names it.
    pub fn word(self) -> &'static str {
        match self {
            ReportedFailure::SessionEnded => "session-ended",
            ReportedFailure::MessageNotDelivered => "message-not-delivered",
            ReportedFailure::NotResumed => "not-resumed",
        }
    }

    fn of(record: &LifecycleRecord, cards: &crate::PersistentMap<InteractionId, Interaction>) -> Option<ReportedFailure> {
        match record {
            LifecycleRecord::HostEnded { .. } => Some(ReportedFailure::SessionEnded),
            LifecycleRecord::InputDropped { .. } | LifecycleRecord::HandoffDoubted { .. } => Some(ReportedFailure::MessageNotDelivered),
            LifecycleRecord::Paused { card, .. } if cards.get(card).is_some_and(|card| matches!(card.system_card, Some(SystemCard::HostLost { .. } | SystemCard::SessionNeverStarts { .. } | SystemCard::WorktreeUnrecoverable | SystemCard::NewSessionCancelled | SystemCard::LaunchRefusedAnew { .. }))) => Some(ReportedFailure::NotResumed),
            _ => None,
        }
    }
}

impl DomainState {
    /// The last failure of `task` a crash report explains, if it had one. A pause by the user stops
    /// the host, so its end during one is no failure, and a cancel ends the node: what follows it is
    /// none either, until the task is reopened.
    pub fn task_failure(&self, task: &TaskId) -> Option<ReportedFailure> {
        let mut paused = false;
        let mut cancelled = false;
        let mut failure = None;
        let read;
        let journal = match self.lifecycle_journal.get(task) {
            Some(resident) => resident,
            None => {
                read = self.lifecycle_journal.read(task).ok()?;
                &read
            }
        };
        for record in journal {
            match record {
                LifecycleRecord::Summarized { failure: summarized, .. } => {
                    failure = summarized.as_deref().and_then(ReportedFailure::named);
                    continue;
                }
                LifecycleRecord::Paused { card, .. } if self.interactions.get(card).is_some_and(|card| matches!(card.system_card, Some(SystemCard::NodePause { pause: NodePauseKind::User, .. }))) => paused = true,
                LifecycleRecord::Resumed { .. } | LifecycleRecord::PauseEnded { .. } => paused = false,
                LifecycleRecord::Finished { intent: TaskEnding::Cancelling, .. } => cancelled = true,
                LifecycleRecord::Reopened { .. } => cancelled = false,
                LifecycleRecord::HostEnded { .. } if paused => continue,
                _ => {}
            }
            if cancelled {
                continue;
            }
            failure = ReportedFailure::of(record, &self.interactions).or(failure);
        }
        failure
    }

    /// The “Send crash report” button of `task`, judged by the guard of its command.
    pub fn report_failure_action(&self, task: &TaskId) -> AvailableAction {
        self.action("report_failure", Command::ReportFailure { task_id: task.clone() }, None, None, self)
    }
}
