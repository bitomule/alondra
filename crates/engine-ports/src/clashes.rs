// implements: clash-notice
//! The notice that another task is changing the same lines.
use crate::edit_notices::{Answer, Asked, NoticeLog, Session};
use alondra_domain_model::DomainState;
use std::sync::Arc;

/// One file in which the work of a task clashes with that of another.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Clashed {
    pub task: String,
    pub file: String,
}

pub trait ClashNotices: Send + Sync {
    /// Waits at most a few seconds: an agent is never held back by its notice.
    fn notice(&self, state: Arc<DomainState>, session: &Session, asked: Asked, log: Arc<dyn NoticeLog>) -> Answer;
}
