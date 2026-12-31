// implements: merge-queue/lapsed-merge
//! A merge the user accepted that a command takes away from under them keeps why, and waits for
//! the pull request to come back when Alondra sent it away.
use super::*;

pub(crate) fn keep_why_merges_lapsed(next: &mut DomainState, before: &DomainState, actor: &Actor, command: &Command) {
    if matches!(actor, Actor::User { .. }) {
        return;
    }
    let lapsed: Vec<(AuthorizationId, AcceptanceState)> = next.merge_authorizations.changes_from(&before.merge_authorizations).changed.into_iter()
        .filter_map(|id| {
            let authorization = &next.merge_authorizations[id];
            let earlier = before.merge_authorizations.get(id).filter(|earlier| earlier.stands())?;
            let pr = next.pull_requests.get(&authorization.pr_id)?;
            let AcceptanceState::Ended { lapse: None, changed } = authorization.state else { return None };
            let replaced = || next.merge_authorizations.values().any(|other| other.stands() && other.pr_id == authorization.pr_id);
            (authorization.user_id != Feedback::ALONDRA && authorization.attempt != MergeAttemptState::Confirmed
                && pr.state != PrState::Merged && !replaced())
                .then(|| (id.clone(), match why(before.pull_requests.get(&earlier.pr_id), pr, command) {
                    lapse @ (MergeLapse::HandedBack { .. } | MergeLapse::NewCommits | MergeLapse::BackToWork) => AcceptanceState::Returned { lapse },
                    lapse @ (MergeLapse::NewBase | MergeLapse::DeliveredAgain) => AcceptanceState::Ended { lapse: Some(lapse), changed },
                }))
        })
        .collect();
    for (id, state) in lapsed {
        next.merge_authorizations.get_mut(&id).expect("read above").state = state;
    }
}

fn why(before: Option<&PullRequest>, pr: &PullRequest, command: &Command) -> MergeLapse {
    match command {
        Command::SubmitFeedback { merge_failure: Some(failure), .. } if failure.number == pr.number => MergeLapse::HandedBack { reason: failure.reason.clone() },
        Command::PresentResult { .. } => MergeLapse::DeliveredAgain,
        _ if before.is_some_and(|before| before.head != pr.head) => MergeLapse::NewCommits,
        _ if before.is_some_and(|before| before.base != pr.base) => MergeLapse::NewBase,
        _ => MergeLapse::BackToWork,
    }
}
