//! A pull request read and merged through GitHub's REST API, whose limit is apart from GraphQL's:
//! what a merge or a delivery someone waits for uses while GraphQL's limit is spent. A read
//! answers in the JSON of `gh pr view --json`, so every reader of that JSON reads it the same way.
use crate::cli::GhCli;
use alondra_domain_model::MergeMethod;
use alondra_engine_ports::github::{GhFailure, HttpAnswer};
use serde_json::{Value, json};
use std::time::Duration;

const LIMIT: Duration = Duration::from_secs(30);

/// The `mergeable_state` values with which `gh pr merge` merges at once, without `--admin`.
const MERGES_AT_ONCE: [&str; 3] = ["clean", "unstable", "has_hooks"];

impl GhCli {
    async fn rest(&self, host: &str, endpoint: &str) -> Result<Value, GhFailure> {
        let host = alondra_domain_model::normalize_pr_host(host);
        let answer = self.api(&["--hostname", &host, endpoint], LIMIT).await?;
        read(&answer)
    }

    /// The pull request, its check runs and its commit statuses, as `gh pr view --json` would
    /// report them. GitHub's REST API has no review decision: it is left out.
    pub(crate) async fn rest_view(&self, host: &str, repository: &str, number: u64) -> Result<Value, GhFailure> {
        let pr = self.rest(host, &format!("repos/{repository}/pulls/{number}")).await?;
        let head = pr["head"]["sha"].as_str().unwrap_or_default().to_owned();
        let (runs, statuses) = if head.is_empty() {
            (json!({}), json!({}))
        } else {
            (self.rest(host, &format!("repos/{repository}/commits/{head}/check-runs?per_page=100")).await?,
                self.rest(host, &format!("repos/{repository}/commits/{head}/status?per_page=100")).await?)
        };
        Ok(as_viewed(&pr, &runs, &statuses))
    }

    /// The merge methods the repository allows, through REST; empty when it does not answer.
    pub(crate) async fn rest_methods(&self, host: &str, repository: &str) -> Vec<MergeMethod> {
        let Ok(value) = self.rest(host, &format!("repos/{repository}")).await else { return vec![] };
        [("allow_squash_merge", MergeMethod::Squash), ("allow_merge_commit", MergeMethod::Merge), ("allow_rebase_merge", MergeMethod::Rebase)]
            .into_iter().filter(|(key, _)| value[*key].as_bool() == Some(true)).map(|(_, method)| method).collect()
    }

    /// Merges the pull request through REST with `method`, only while GitHub has it open at
    /// `head` and, unless `bypass`, in a state `gh pr merge` merges at once. `Ok(false)` when REST
    /// did not merge it: the merge goes on as if it had not been asked.
    pub(crate) async fn rest_merge(&self, host: &str, repository: &str, number: u64, head: &str, method: MergeMethod, bypass: bool) -> Result<bool, GhFailure> {
        let pr = self.rest(host, &format!("repos/{repository}/pulls/{number}")).await;
        let pr = match pr {
            Ok(pr) => pr,
            Err(failure) if failure.rate_limited() => return Err(failure),
            Err(_) => return Ok(false),
        };
        let open_at_head = pr["state"].as_str() == Some("open") && pr["head"]["sha"].as_str() == Some(head);
        let merges = bypass || pr["mergeable_state"].as_str().is_some_and(|state| MERGES_AT_ONCE.contains(&state));
        if !open_at_head || !merges {
            return Ok(false);
        }
        let method = match method {
            MergeMethod::Merge => "merge_method=merge",
            MergeMethod::Squash => "merge_method=squash",
            MergeMethod::Rebase => "merge_method=rebase",
        };
        let (host, endpoint, sha) = (alondra_domain_model::normalize_pr_host(host), format!("repos/{repository}/pulls/{number}/merge"), format!("sha={head}"));
        let answer = self.api(&["--hostname", &host, "-X", "PUT", &endpoint, "-f", method, "-f", &sha], LIMIT).await?;
        match answer.status {
            _ if answer.limited() => Err(answer.failure()),
            200 => Ok(true),
            _ => Ok(false),
        }
    }
}

fn read(answer: &HttpAnswer) -> Result<Value, GhFailure> {
    if !answer.success() {
        return Err(match answer.status {
            404 => GhFailure::NotFound(String::from_utf8_lossy(&answer.body).into_owned()),
            _ => answer.failure(),
        });
    }
    serde_json::from_slice(&answer.body).map_err(GhFailure::unreadable)
}

/// GitHub's REST pull request, check runs and combined status as `gh pr view --json` names them.
/// The base branch's commit is left out: REST's `base.sha` is the base as the pull request last
/// saw it, not where the branch is now.
pub fn as_viewed(pr: &Value, runs: &Value, statuses: &Value) -> Value {
    let upper = |value: &Value| value.as_str().map(str::to_ascii_uppercase).map_or(Value::Null, Value::String);
    let state = match (pr["state"].as_str(), pr["merged"].as_bool() == Some(true) || !pr["merged_at"].is_null()) {
        (_, true) => "MERGED",
        (Some("closed"), false) => "CLOSED",
        _ => "OPEN",
    };
    let mergeable = match pr["mergeable"].as_bool() {
        Some(true) => "MERGEABLE",
        Some(false) => "CONFLICTING",
        None => "UNKNOWN",
    };
    let merge_state = match pr["mergeable_state"].as_str() {
        Some(state @ ("clean" | "dirty" | "blocked" | "behind" | "unstable" | "has_hooks" | "draft")) => state.to_ascii_uppercase(),
        _ => "UNKNOWN".to_owned(),
    };
    let mut rollup: Vec<Value> = runs["check_runs"].as_array().into_iter().flatten().map(|run| json!({
        "__typename": "CheckRun", "name": run["name"], "status": upper(&run["status"]),
        "conclusion": run["conclusion"].as_str().map(str::to_ascii_uppercase).unwrap_or_default(),
        "startedAt": run["started_at"], "completedAt": run["completed_at"], "detailsUrl": run["details_url"], "workflowName": "",
    })).collect();
    rollup.extend(statuses["statuses"].as_array().into_iter().flatten().map(|status| json!({
        "__typename": "StatusContext", "context": status["context"], "state": upper(&status["state"]),
        "startedAt": status["created_at"], "createdAt": status["created_at"], "targetUrl": status["target_url"],
    })));
    let full_id = match &pr["id"] {
        Value::Number(id) => Value::String(id.to_string()),
        other => other.clone(),
    };
    json!({
        "state": state, "headRefOid": pr["head"]["sha"], "headRefName": pr["head"]["ref"], "baseRefName": pr["base"]["ref"],
        "mergeable": mergeable, "mergeStateStatus": merge_state, "isDraft": pr["draft"].as_bool() == Some(true),
        "title": pr["title"], "body": pr["body"], "additions": pr["additions"], "deletions": pr["deletions"], "changedFiles": pr["changed_files"],
        "statusCheckRollup": rollup, "fullDatabaseId": full_id, "id": pr["node_id"], "url": pr["html_url"],
    })
}

#[cfg(test)]
#[path = "rest_tests.rs"]
mod tests;
