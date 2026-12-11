//! A pull request brought up to date with its base by Alondra itself (machine M-GH-14). The update
//! is recorded before it is pushed so that the first reading of the provider that reports the new
//! head recognizes it and carries the delivery and the authorization to merge to it.
use crate::{Command, DomainState, Instruction, InteractionId, InteractionPayload, MergeFailure, PrId, Scope, TaskId};
use crate::{DeliveryTarget, PullRequest};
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
    /// What the combination with the base added to validate, when the update started from that
    /// reading: what the node is told if the updated head lists something.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub added: Option<String>,
}

/// The delivery an update's new head owes something at, handed back to its node in the same step
/// that settles the update, so that nothing can leave the update settled and the delivery due.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RefreshHandBack {
    pub presentation_id: InteractionId,
    /// What the node is told.
    pub body: String,
    /// Why the pull request was not merged, as the delivery says it.
    pub reason: String,
}

impl RefreshHandBack {
    /// The feedback that hands the delivery of pull request `number` back at `head`.
    pub fn feedback(&self, pr_id: &PrId, number: u64, head: &str) -> Command {
        Command::SubmitFeedback {
            attachments: vec![], presentation_id: self.presentation_id.clone(),
            targets: vec![DeliveryTarget::PullRequest { pr_id: pr_id.clone(), head: head.to_owned() }],
            body: self.body.clone(), instruction: Instruction::Conflicts,
            merge_failure: Some(MergeFailure { number, reason: self.reason.clone() }),
        }
    }
}

impl DomainState {
    /// The update of `pr` that has not ended, if there is one.
    pub fn live_refresh(&self, pr: &PrId) -> Option<&BranchRefresh> {
        self.branch_refreshes.get(pr).filter(|refresh| refresh.state.live())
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
        self.merge_authorizations.update_where(|_, a| &a.pr_id == pr && a.head == from, |_, authorization| authorization.head = to.to_owned());
        if let Some(review) = self.pull_requests.get_mut(pr).and_then(|pr| pr.review.as_mut()) {
            for decision in review.decisions.iter_mut().filter(|decision| decision.head == from) {
                decision.head = to.to_owned();
            }
        }
    }
}

/// What a node is told when Alondra brought its pull request up to date with `base` at `head` and
/// `what` no longer holds there: no conflict is left, only what to validate again.
pub fn refreshed_but_expired_text(number: u64, url: &str, base: &str, head: &str, what: &str) -> String {
    format!(
        "Alondra brought pull request #{number} ({url}) up to date with {base} itself, taking {base}'s version of the derived files: its branch and \
         your worktree are now at {head}, and there is nothing to resolve. {what} Validate only that again with ready_for_validation, commit the \
         ledger, and present the result again with present_result and head {head}."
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

/// The specs that do not load, as `what` for the texts above.
pub fn unloadable_specs(problems: &[String]) -> String {
    format!("The specs do not load there: {}.", problems.join("; ").trim_end_matches('.'))
}
