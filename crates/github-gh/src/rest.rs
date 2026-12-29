// implements: github-reads
//! A pull request as REST's `GET /repos/{owner}/{repo}/pulls/{number}` answers it, in the shape
//! `gh pr view --json` has, so the facts of a delivery can be read while GraphQL is held.
use alondra_engine_ports::github::{Checks, HttpAnswer, MergeState, Status};
use serde_json::{Value, json};

/// The view of the pull request in `answer`, or nothing when GitHub did not answer with one.
/// Checks and merge details are not here: REST gives them in other calls.
pub fn as_view(answer: &HttpAnswer) -> Option<Value> {
    if !answer.success() {
        return None;
    }
    let pull: Value = serde_json::from_slice(&answer.body).ok()?;
    let state = match (pull["state"].as_str()?, pull["merged"].as_bool().unwrap_or(false)) {
        (_, true) => "MERGED",
        ("closed", false) => "CLOSED",
        _ => "OPEN",
    };
    Some(json!({
        "state": state,
        "headRefOid": pull["head"]["sha"],
        "headRefName": pull["head"]["ref"],
        "baseRefName": pull["base"]["ref"],
        "baseRefOid": pull["base"]["sha"],
        "fullDatabaseId": pull["id"],
        "id": pull["node_id"],
        "url": pull["html_url"],
        "title": pull["title"],
        "isDraft": pull["draft"],
        "statusCheckRollup": [],
    }))
}

/// The status of the pull request in `answer`, when REST says enough to decide a merge on: merged,
/// closed, conflicting, or clean and not a draft. Nothing otherwise: REST does not give the checks
/// or the review a merge that is not clean waits for.
pub fn as_status(answer: &HttpAnswer) -> Option<Status> {
    let view = as_view(answer)?;
    let facts = alondra_engine_ports::github::pr_facts(&view).ok()?;
    let pull: Value = serde_json::from_slice(&answer.body).ok()?;
    let merge_state = match (facts.state, pull["draft"].as_bool() == Some(true), pull["mergeable_state"].as_str()) {
        (alondra_domain_model::PrState::Open, true, _) => return None,
        (alondra_domain_model::PrState::Open, false, Some("clean")) => MergeState::Clean,
        (alondra_domain_model::PrState::Open, false, Some("dirty")) => MergeState::Conflicting,
        (alondra_domain_model::PrState::Open, ..) => return None,
        _ => MergeState::Other,
    };
    let checks = if merge_state == MergeState::Clean { Checks::Passed } else { Checks::None };
    Some(Status {
        state: facts.state, head: facts.head, head_ref: pull["head"]["ref"].as_str().unwrap_or_default().to_owned(), base: facts.base, base_head: None,
        checks, passed: Default::default(), merge_state, review_required: false, identity: facts.identity,
    })
}
