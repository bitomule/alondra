//! Every pull request of a repository a round asks for, read with one GraphQL query: GitHub
//! charges a query by the connections it walks, so 50 pull requests with their checks cost one
//! point where 50 `gh pr view` cost 50. The answer is the JSON of `gh pr view --json`, and the
//! rounds that only keep the pull requests current share a read made moments ago.
use crate::cli::GhCli;
use alondra_core::clock;
use alondra_domain_model::Millis;
use alondra_engine_ports::github::{GhFailure, HttpAnswer, Reuse, read_start};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::sync::Mutex;
use std::time::Duration;

/// How long a read serves the other rounds that keep the pull requests current.
pub const SHARED_FOR: Duration = Duration::from_secs(30);

/// At most this many pull requests in one query.
const PER_QUERY: usize = 50;

/// What `gh pr view --json` reports, as GraphQL names it, with the checks of the head commit.
const FIELDS: &str = "state headRefOid headRefName baseRefName baseRefOid mergeable mergeStateStatus reviewDecision isDraft \
    fullDatabaseId id url title body additions deletions changedFiles \
    commits(last:1){nodes{commit{statusCheckRollup{contexts(first:100){nodes{__typename \
    ... on StatusContext{context state targetUrl createdAt} \
    ... on CheckRun{name status conclusion startedAt completedAt detailsUrl checkSuite{workflowRun{workflow{name}}}}}}}}}}";

/// The reads the rounds share, by host, repository and number, with when each was made and when
/// it started.
#[derive(Debug, Default)]
pub struct Shared(Mutex<BTreeMap<(String, String, u64), (clock::Instant, Millis, Value)>>);

impl GhCli {
    /// The pull requests `numbers` of one repository, in that order, each with the time its read
    /// started: with [`Reuse::Recent`], a read another round made in the last [`SHARED_FOR`] for
    /// those that have one, and one query for the rest.
    pub(crate) async fn read_shared(&self, host: &str, repository: &str, numbers: &[u64], reuse: Reuse) -> Vec<(u64, Millis, Result<Value, GhFailure>)> {
        let host = alondra_domain_model::normalize_pr_host(host);
        let key = |number: u64| (host.clone(), alondra_domain_model::normalize_pr_repository(repository), number);
        let mut found: BTreeMap<u64, (Millis, Result<Value, GhFailure>)> = BTreeMap::new();
        if reuse == Reuse::Recent {
            let shared = self.shared.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            for number in numbers {
                if let Some((read, started, value)) = shared.get(&key(*number)) && clock::since(*read) < SHARED_FOR {
                    found.insert(*number, (*started, Ok(value.clone())));
                }
            }
        }
        let missing: Vec<u64> = numbers.iter().copied().filter(|number| !found.contains_key(number)).collect();
        for chunk in missing.chunks(PER_QUERY) {
            let started = read_start();
            let read = self.read_together(&host, repository, chunk).await;
            let mut shared = self.shared.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            shared.retain(|_, (at, _, _)| clock::since(*at) < SHARED_FOR);
            for (number, value) in read {
                if let Ok(value) = &value
                    && shared.get(&key(number)).is_none_or(|(_, kept, _)| *kept <= started)
                {
                    shared.insert(key(number), (clock::instant(), started, value.clone()));
                }
                found.insert(number, (started, value));
            }
        }
        numbers.iter().map(|number| {
            let (started, value) = found.remove(number)
                .unwrap_or_else(|| (read_start(), Err(GhFailure::Unreadable("GitHub did not report the pull request".into()))));
            (*number, started, value)
        }).collect()
    }

    async fn read_together(&self, host: &str, repository: &str, numbers: &[u64]) -> Vec<(u64, Result<Value, GhFailure>)> {
        let every = |failure: GhFailure| numbers.iter().map(|number| (*number, Err(failure.clone()))).collect();
        let Some((owner, name)) = repository.split_once('/') else {
            return every(GhFailure::Unreadable(format!("{repository} is not owner/name")));
        };
        let query = format!("query={}", query(numbers));
        let (owner, name) = (format!("owner={owner}"), format!("name={name}"));
        match self.api(&["graphql", "--hostname", host, "-f", &query, "-f", &owner, "-f", &name], Duration::from_secs(30)).await {
            Ok(answer) => answered(&answer, numbers),
            Err(failure) => every(failure),
        }
    }
}

/// One query for `numbers`, each pull request under the alias `p<number>`.
pub fn query(numbers: &[u64]) -> String {
    let prs: String = numbers.iter().map(|number| format!("p{number}:pullRequest(number:{number}){{{FIELDS}}}")).collect::<Vec<_>>().join(" ");
    format!("query($owner:String!,$name:String!){{repository(owner:$owner,name:$name){{{prs}}}}}")
}

/// What GitHub answered for each of `numbers`: its pull request as `gh pr view --json` reports
/// it, or for certain that none is there, or the failure of the whole answer.
pub fn answered(answer: &HttpAnswer, numbers: &[u64]) -> Vec<(u64, Result<Value, GhFailure>)> {
    let every = |failure: GhFailure| numbers.iter().map(|number| (*number, Err(failure.clone()))).collect();
    if answer.limited() || !answer.success() {
        return every(answer.failure());
    }
    let Ok(value) = serde_json::from_slice::<Value>(&answer.body) else {
        return every(GhFailure::Unreadable("GitHub answered something that is not JSON".into()));
    };
    let errors = value["errors"].as_array().cloned().unwrap_or_default();
    let not_found = |path: &[&str]| errors.iter().find(|error| error["type"].as_str() == Some("NOT_FOUND")
        && error["path"].as_array().is_some_and(|at| at.iter().map(Value::as_str).eq(path.iter().map(|p| Some(*p)))))
        .map(|error| GhFailure::NotFound(error["message"].as_str().unwrap_or("GitHub has nothing at this address").to_owned()));
    let repository = &value["data"]["repository"];
    if repository.is_null() {
        return every(not_found(&["repository"]).unwrap_or_else(|| GhFailure::Unreadable(
            errors.first().and_then(|error| error["message"].as_str()).unwrap_or("GitHub did not report the repository").to_owned())));
    }
    numbers.iter().map(|number| {
        let alias = format!("p{number}");
        let node = &repository[alias.as_str()];
        let read = if node.is_null() {
            Err(not_found(&["repository", &alias]).unwrap_or_else(|| GhFailure::Unreadable("GitHub did not report the pull request".into())))
        } else {
            Ok(as_viewed(node))
        };
        (*number, read)
    }).collect()
}

/// A pull request as GraphQL answered it, as `gh pr view --json` reports it: the checks of its
/// head commit as `statusCheckRollup`, each check run with its workflow's name.
pub fn as_viewed(node: &Value) -> Value {
    let mut viewed: Map<String, Value> = node.as_object().cloned().unwrap_or_default();
    viewed.remove("commits");
    let contexts = node["commits"]["nodes"][0]["commit"]["statusCheckRollup"]["contexts"]["nodes"].as_array().cloned().unwrap_or_default();
    let rollup = contexts.into_iter().map(|mut check| {
        if let Some(check) = check.as_object_mut() {
            if check.get("__typename").and_then(Value::as_str) == Some("CheckRun") {
                let workflow = check.get("checkSuite").and_then(|suite| suite["workflowRun"]["workflow"]["name"].as_str()).unwrap_or_default().to_owned();
                check.remove("checkSuite");
                check.insert("workflowName".into(), Value::String(workflow));
            } else if let Some(created) = check.get("createdAt").cloned() {
                check.insert("startedAt".into(), created);
            }
        }
        check
    }).collect();
    viewed.insert("statusCheckRollup".into(), Value::Array(rollup));
    Value::Object(viewed)
}

#[cfg(test)]
#[path = "batch_tests.rs"]
mod tests;
