// implements: merge-queue/standing-acceptance
// implements: delivery-card/changed-since-accepted
//! A delivery of a pull request the user had accepted: the acceptance stands again when nothing
//! changed, and otherwise ends and the card says what did.
use super::*;

pub(crate) struct Verdict {
    authorization: AuthorizationId,
    head: String,
    unchanged: bool,
}

/// A merge that waits its turn keeps it and the next delivery shows a card; one that waits for its
/// pull request to come back is taken back.
pub(crate) fn user_wrote(domain: &mut DomainState, task: &TaskId) {
    domain.merge_authorizations.update_where(|_, a| &a.task_id == task && a.stands(), |_, a| a.user_wrote_since = true);
    take_back_waiting(domain, task, None);
}

/// What waits for its pull request to come back is taken back: the user asked for changes.
pub(crate) fn take_back_waiting(domain: &mut DomainState, task: &TaskId, pr: Option<&PrId>) {
    domain.merge_authorizations.update_where(
        |_, a| &a.task_id == task && pr.is_none_or(|pr| &a.pr_id == pr) && a.is_compared() && !a.stands(),
        |_, a| a.take_back(None),
    );
}

/// What the delivery comes to for each accepted pull request it carries, leaving on `card` only
/// what changed, with the agent's words.
pub(crate) fn compare_delivery(domain: &DomainState, task_id: &TaskId, targets: &[DeliveryTarget], card: &mut CardSpec, is_final: bool) -> Result<Vec<Verdict>> {
    let notes = std::mem::take(&mut card.changed_since_accepted);
    let readings = std::mem::take(&mut card.since_accepted);
    let presented: Vec<(&PrId, &str, &PullRequest)> = targets.iter().filter_map(|target| match target {
        DeliveryTarget::PullRequest { pr_id, head } => domain.pull_requests.get(pr_id).map(|pr| (pr_id, head.as_str(), pr)),
        _ => None,
    }).collect();
    let name = |pr: &PullRequest| format!("{}#{}", pr.repository, pr.number);
    for (index, note) in notes.iter().enumerate() {
        let what = note.what.trim();
        if what.is_empty() || what.chars().count() > CHANGED_NOTE_MAX || what.contains(['\n', '\r']) {
            return refuse("changed_since_accepted_invalid", &format!("changed_since_accepted[{index}].what"),
                &format!("What changed is one non-empty line of at most {CHANGED_NOTE_MAX} characters"));
        }
        if !presented.iter().any(|(_, _, pr)| name(pr).eq_ignore_ascii_case(&note.pull_request)) {
            return refuse("changed_since_accepted_invalid", &format!("changed_since_accepted[{index}].pull_request"),
                "It names a pull request this delivery does not have: use owner/repo#number");
        }
    }
    if !is_final {
        return Ok(vec![]);
    }
    let task = domain.task(task_id)?;
    let mut verdicts = vec![];
    for (pr_id, head, pr) in presented {
        let Some(accepted) = domain.accepted_merge(pr_id).filter(|a| a.is_compared() && a.attempt != MergeAttemptState::Confirmed && pr.state == PrState::Open)
        else { continue };
        let compared = if accepted.head == head {
            Compared::Unchanged
        } else {
            readings.iter().find(|r| &r.pr_id == pr_id && r.accepted_head == accepted.head && r.head == head)
                .map_or(Compared::Unreadable, |r| r.compared.clone())
        };
        let wrote = accepted.user_wrote_since || !task.pending_user_inputs.is_empty() || domain.interactions.get(&accepted.presentation_id).is_some_and(|p|
            matches!(&p.payload, InteractionPayload::Delivery { feedback, .. }
                if feedback.iter().any(|f| f.user_id != Feedback::ALONDRA && f.at_revision > accepted.at_revision)));
        let unchanged = compared == Compared::Unchanged;
        verdicts.push(Verdict { authorization: accepted.id.clone(), head: head.to_owned(), unchanged: unchanged && !wrote && accepted.can_stand_again() });
        if !unchanged {
            card.since_accepted.push(SinceAccepted {
                pr_id: pr_id.clone(), accepted_head: accepted.head.clone(), head: head.to_owned(), compared,
                what: notes.iter().find(|note| name(pr).eq_ignore_ascii_case(&note.pull_request)).map(|note| note.what.trim().to_owned()),
            });
        }
    }
    Ok(verdicts)
}

/// The acceptances move to `delivery` where nothing changed, keeping their place in the queue.
pub(crate) fn stand_again(domain: &mut DomainState, delivery: &InteractionId, verdicts: Vec<Verdict>) {
    let mut users = None;
    for verdict in verdicts {
        let Some(a) = domain.merge_authorizations.get_mut(&verdict.authorization) else { continue };
        if !verdict.unchanged {
            let lapse = a.lapse().cloned();
            a.state = AcceptanceState::Ended { lapse, changed: true };
            continue;
        }
        a.state = AcceptanceState::Stands;
        a.presentation_id = delivery.clone();
        a.head = verdict.head.clone();
        a.attempt = MergeAttemptState::Unclaimed;
        a.claimed_by = None;
        let (pr_id, user_id) = (a.pr_id.clone(), a.user_id.clone());
        if let Some(review) = domain.pull_requests.get_mut(&pr_id).and_then(|pr| pr.review.as_mut()) {
            review.decisions.push(PrDecision {
                presentation_id: delivery.clone(), head: verdict.head, accepted: true, user_id: user_id.clone(), at_revision: domain.revision + 1,
            });
        }
        users = Some(user_id);
    }
    if let Some(user) = users {
        domain.decided(delivery);
        settle(domain, delivery, &user);
    }
}
