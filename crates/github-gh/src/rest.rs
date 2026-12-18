//! A pull request as REST's `GET /repos/{owner}/{repo}/pulls/{number}` answers it, in the shape
//! `gh pr view --json` has, so the facts of a delivery can be read while GraphQL is held.
use alondra_engine_ports::github::HttpAnswer;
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
