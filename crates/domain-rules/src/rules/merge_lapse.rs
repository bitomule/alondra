// implements: merge-queue/lapsed-merge
//! A merge the user accepted that a command takes away from under them keeps why.
use super::*;

pub(crate) fn keep_why_merges_lapsed(next: &mut DomainState, before: &DomainState, actor: &Actor, command: &Command) {
    if matches!(actor, Actor::User { .. }) {
        return;
    }
    let lapsed: Vec<(AuthorizationId, MergeLapse)> = next.merge_authorizations.changes_from(&before.merge_authorizations).changed.into_iter()
        .filter_map(|id| {
            let authorization = &next.merge_authorizations[id];
            let earlier = before.merge_authorizations.get(id).filter(|earlier| earlier.valid)?;
            let pr = next.pull_requests.get(&authorization.pr_id)?;
            let replaced = || next.merge_authorizations.values().any(|other| other.valid && other.pr_id == authorization.pr_id);
            (!authorization.valid && authorization.user_id != Feedback::ALONDRA && authorization.attempt != MergeAttemptState::Confirmed
                && pr.state != PrState::Merged && !replaced())
                .then(|| (id.clone(), why(before.pull_requests.get(&earlier.pr_id), pr, command)))
        })
        .collect();
    for (id, lapse) in lapsed {
        next.merge_authorizations.get_mut(&id).expect("read above").lapse = Some(lapse);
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
