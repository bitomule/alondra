// implements: github-reads
//! The wait of a task whose final delivery GitHub's rate limit held back, kept with the task until
//! GitHub answers again, the delivery goes through or the task ends.
use super::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GithubWait {
    pub delivery: InteractionId,
    /// The revision that recorded it: what tells one wait of a delivery from the next.
    pub since: u64,
}

impl GithubWait {
    /// The input that tells the node of `task` this wait is over: one wait never makes two.
    pub fn over_input(&self, task: &TaskId) -> String {
        format!("github-answers:{task}:{}", self.since)
    }
    pub fn over_text(&self) -> String {
        format!("GitHub answers again after its rate limit held back your result {}. Present it again with present_result: \
            Alondra reads its pull requests from GitHub anew.", self.delivery)
    }
}
