//! The update of a pull request with its base that Alondra makes itself (machine M-GH-14).
use super::*;

pub(crate) fn record(domain: &mut DomainState, pr_id: &PrId, from_head: &str, to_head: &str, added: Option<&str>) -> Result<()> {
    head(from_head)?;
    head(to_head)?;
    let pr = domain.pull_requests.get(pr_id).ok_or_else(|| DomainError::new("not_found", "PR missing"))?;
    if pr.state != PrState::Open || pr.head != from_head || from_head == to_head {
        return fail("stale_head", "The update does not start at the head the pull request is at");
    }
    if domain.live_refresh(pr_id).is_some() {
        return fail("branch_refresh_live", "The pull request already has an update that has not ended");
    }
    domain.branch_refreshes.insert(pr_id.clone(), BranchRefresh {
        pr_id: pr_id.clone(), from_head: from_head.to_owned(), to_head: to_head.to_owned(), state: BranchRefreshState::Planned,
        added: added.map(str::to_owned),
    });
    Ok(())
}

/// Settles the pushed update of `pr_id` and answers the head it pushed.
pub(crate) fn settle(domain: &mut DomainState, pr_id: &PrId) -> Result<String> {
    match domain.branch_refreshes.get_mut(pr_id) {
        Some(refresh) if refresh.state == BranchRefreshState::Pushed => {
            refresh.state = BranchRefreshState::Settled;
            Ok(refresh.to_head.clone())
        }
        _ => fail("branch_refresh_state", "Only a pushed update settles"),
    }
}

pub(crate) fn drop_planned(domain: &mut DomainState, pr_id: &PrId) -> Result<()> {
    match domain.branch_refreshes.get_mut(pr_id) {
        Some(refresh) if refresh.state == BranchRefreshState::Planned => {
            refresh.state = BranchRefreshState::Dropped;
            Ok(())
        }
        _ => fail("branch_refresh_state", "Only a planned update drops"),
    }
}

/// What the provider reported of `pr_id`, `head` and `state`, for the update it may have recorded:
/// the planned head moves what was given at the old one; any other head, or a pull request that is
/// no longer open, ends the update. `true` when the head is the one the update announced.
pub(crate) fn observed(domain: &mut DomainState, pr_id: &PrId, head: &str, state: PrState) -> bool {
    let Some(pr) = domain.pull_requests.get(pr_id) else { return false };
    let Some(refresh) = domain.live_refresh(pr_id).cloned() else { return false };
    if state == PrState::Open && domain.announces(pr, head) {
        let task = pr.task_id.clone();
        domain.move_to_head(&task, pr_id, &refresh.from_head, &refresh.to_head);
        domain.branch_refreshes.get_mut(pr_id).expect("live above").state = BranchRefreshState::Pushed;
        return true;
    }
    let held = refresh.state == BranchRefreshState::Pushed && head == refresh.to_head && state == PrState::Open;
    if !held {
        domain.branch_refreshes.get_mut(pr_id).expect("live above").state = BranchRefreshState::Dropped;
    }
    false
}
