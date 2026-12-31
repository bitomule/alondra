// implements: branch-update
//! A pull request brought up to date with its base by Alondra itself (machine M-GH-14). The update
//! is recorded before it is pushed so that the first reading of the provider that reports the new
//! head recognizes it and carries the delivery and the authorization to merge to it.
use crate::{DomainState, InteractionPayload, PrId, Scope, TaskId};
use crate::{DeliveryTarget, PrState, PullRequest};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BranchRefreshState {
    /// Recorded; the push may or may not have happened.
    Planned,
    /// The provider reported the new head: the delivery and the authorization moved to it.
    Pushed,
    /// What the new head left to decide was decided.
    Settled,
    /// The push never reached the pull request.
    Dropped,
}

impl BranchRefreshState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Planned => "planned",
            Self::Pushed => "pushed",
            Self::Settled => "settled",
            Self::Dropped => "dropped",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        [Self::Planned, Self::Pushed, Self::Settled, Self::Dropped].into_iter().find(|state| state.as_str() == text)
    }

    pub fn live(self) -> bool {
        matches!(self, Self::Planned | Self::Pushed)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BranchRefresh {
    pub pr_id: PrId,
    pub from_head: String,
    pub to_head: String,
    pub state: BranchRefreshState,
}

impl DomainState {
    /// The update of `pr` that has not ended, if there is one.
    pub fn live_refresh(&self, pr: &PrId) -> Option<&BranchRefresh> {
        self.branch_refreshes.get(pr).filter(|refresh| refresh.state.live())
    }

    /// The heads of the pull requests below `pr` that merged into `default`: the merged head of each,
    /// and the one it had before Alondra moved it, which is the one a branch above was built on.
    pub fn merged_below(&self, pr: &PullRequest, default: &str) -> Vec<String> {
        self.below_merged_into(pr, default)
            .flat_map(|below| {
                below.merged_head.clone().into_iter().chain(self.branch_refreshes.get(&below.id).map(|refresh| refresh.from_head.clone()))
            })
            .collect()
    }

    /// Whether moving `pr` from `from` onto `onto` only follows the merge of the pull request below
    /// it, the one of branch `from`, into `onto`: what Alondra, or GitHub, does to a stack.
    pub fn follows_the_merge_below(&self, pr: &PullRequest, from: &str, onto: &str) -> bool {
        self.below_merged_into(pr, onto).any(|below| below.branch.as_deref() == Some(from))
    }

    fn below_merged_into<'a>(&'a self, pr: &'a PullRequest, onto: &'a str) -> impl Iterator<Item = &'a PullRequest> {
        let stack = self.tasks.get(&pr.task_id).and_then(|task| task.stack.as_ref());
        let upstream = stack.map(|stack| (self.surviving_pr(&stack.pr_id), &stack.head));
        self.pull_requests.values()
            .filter(move |below| below.id != pr.id && below.is_tracked() && below.same_repository_as(pr) && below.state == PrState::Merged && below.base == onto)
            .filter(move |below| match upstream {
                Some((id, head)) if *id == below.id => below.merged_head.as_ref() == Some(head),
                _ => below.task_id == pr.task_id,
            })
    }

    /// The reading of the provider that sees `pr` at `head` is the push of a planned update.
    pub fn announces(&self, pr: &PullRequest, head: &str) -> bool {
        self.branch_refreshes.get(&pr.id)
            .is_some_and(|refresh| refresh.state == BranchRefreshState::Planned && refresh.from_head == pr.head && refresh.to_head == head)
    }

    /// Carries what was given at `from` on pull request `pr` of `task` to `to`.
    pub fn move_to_head(&mut self, task: &TaskId, pr: &PrId, from: &str, to: &str) {
        let carries_given_head = |targets: &[DeliveryTarget]| targets.iter().any(|target| matches!(target, DeliveryTarget::PullRequest { pr_id, head } if pr_id == pr && head == from));
        self.interactions.update_where(
            |_, interaction| {
                matches!(&interaction.scope, Scope::Task { task_id } if task_id == task)
                    && matches!(&interaction.payload, InteractionPayload::Delivery { targets, .. } if carries_given_head(targets))
            },
            |_, interaction| {
                if let InteractionPayload::Delivery { targets, .. } = &mut interaction.payload {
                    for target in targets {
                        if let DeliveryTarget::PullRequest { pr_id, head } = target
                            && pr_id == pr && head == from
                        {
                            *head = to.to_owned();
                        }
                    }
                }
            },
        );
        for readiness in self.stack_readiness.values_mut().filter(|ready| &ready.pr_id == pr && ready.head == from) {
            readiness.head = to.to_owned();
        }
        self.tasks.update_where(
            |_, task| task.stack.as_ref().is_some_and(|stack| &stack.pr_id == pr && stack.head == from),
            |_, task| {
                if let Some(stack) = &mut task.stack {
                    stack.head = to.to_owned();
                }
            },
        );
        self.merge_authorizations.update_where(|_, a| &a.pr_id == pr && a.head == from, |_, authorization| authorization.head = to.to_owned());
        if let Some(review) = self.pull_requests.get_mut(pr).and_then(|pr| pr.review.as_mut()) {
            for decision in review.decisions.iter_mut().filter(|decision| decision.head == from) {
                decision.head = to.to_owned();
            }
        }
    }
}

const WAITING_ACCEPTANCE: &str = "If the user had accepted this pull request, that acceptance waits: when nothing it changes is different, it merges by itself with no new card.";

/// What a node is told when Alondra brought its pull request up to date with `base` at `head` and
/// `what` no longer holds there: no conflict is left, only what to validate again.
pub fn refreshed_but_expired_text(number: u64, url: &str, base: &str, head: &str, what: &str, shared_ledger: bool) -> String {
    let validate = if shared_ledger {
        "Call spec_run there and validate only that again with ready_for_validation: there is nothing to commit. Then"
    } else {
        "Validate only that again with ready_for_validation, commit the ledger, and"
    };
    format!(
        "Alondra brought pull request #{number} ({url}) up to date with {base} itself: its branch \
         is now at {head}, and there is nothing to resolve. If your worktree is not there, run `git fetch origin` and check that commit out. {what} {validate} \
         present the result again with present_result and head {head}. {WAITING_ACCEPTANCE}"
    )
}

/// What a node is told when Alondra brought its pull request up to date with `base` at `head`, ran the
/// tests that update left without a result, and they did not pass: `what` says how they ended.
pub fn refreshed_but_tests_failed_text(number: u64, url: &str, base: &str, head: &str, what: &str) -> String {
    format!(
        "Alondra brought pull request #{number} ({url}) up to date with {base} itself: its branch and your worktree are now at {head}, and there is \
         nothing to resolve.\n{what}\nFix what the tests found, commit, run them with spec_run, and present the result again with present_result. {WAITING_ACCEPTANCE}"
    )
}

/// The short reason the delivery went back to its node after such an update.
pub fn refreshed_but_expired_reason(base: &str, what: &str) -> String {
    format!("it was brought up to date with {base}, and {}", what.trim_end_matches('.'))
}

/// What no longer holds, as `what` for the texts above.
pub fn expired_entries(subjects: &[String]) -> String {
    format!("These entries no longer hold and need validating again: {}.", subjects.join(", "))
}
