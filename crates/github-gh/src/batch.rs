// implements: github-reads
//! Every followed pull request of one repository in one GraphQL call, with the repository's merge
//! settings: one call a round instead of a `gh pr view` and a `gh repo view` per pull request.
use alondra_engine_ports::github::{GhFailure, HttpAnswer};
use crate::verdict::{Gate, gate};
use serde_json::Value;

/// What `gh pr view --json` reads of a pull request, the details the apps show included.
const PR_FIELDS: &str = "state headRefOid headRefName baseRefName baseRefOid mergeable mergeStateStatus fullDatabaseId id url \
    title body additions deletions changedFiles isDraft isInMergeQueue reviewDecision viewerCanMergeAsAdmin \
    commits(last:1){nodes{commit{statusCheckRollup{contexts(first:100){nodes{__typename \
    ...on StatusContext{context state targetUrl createdAt} \
    ...on CheckRun{name status conclusion startedAt completedAt detailsUrl}}}}}}}";

/// One alias per pull request, `p<number>`, beside the repository's merge settings.
pub fn query(numbers: &[u64]) -> String {
    let prs: String = numbers.iter().map(|number| format!("p{number}:pullRequest(number:{number}){{{PR_FIELDS}}} ")).collect();
    format!("query($owner:String!,$name:String!){{repository(owner:$owner,name:$name){{mergeCommitAllowed squashMergeAllowed rebaseMergeAllowed viewerPermission defaultBranchRef{{name}} {prs}}}}}")
}

/// What one batch read answered: the repository's merge settings, and each pull request asked for
/// in the shape `gh pr view --json` gives it, or why GitHub did not report it.
#[derive(Clone, Debug)]
pub struct Batch {
    pub repository: Value,
    pub prs: Vec<(u64, Result<Value, GhFailure>)>,
}

impl Batch {
    /// The pull requests `numbers` of this read, in that order, when it holds every one of them.
    pub fn of(&self, numbers: &[u64]) -> Option<Batch> {
        let prs = numbers.iter().map(|number| self.prs.iter().find(|(read, _)| read == number).cloned()).collect::<Option<Vec<_>>>()?;
        Some(Batch { repository: self.repository.clone(), prs })
    }

    /// Whether this read says of each of its pull requests all a delivery is judged on: GitHub
    /// reported it, and had worked out whether it merges.
    pub fn settled(&self) -> bool {
        let worked_out = |view: &Value| matches!(view["mergeable"].as_str(), Some("MERGEABLE" | "CONFLICTING")) && gate(view) != Gate::Unknown;
        self.prs.iter().all(|(_, view)| view.as_ref().is_ok_and(|view| view["state"].as_str() != Some("OPEN") || worked_out(view)))
    }

    /// Whether GitHub had worked out, for every open pull request here, if it can merge. It works
    /// that out after the read that asks for it, and announces nothing when it has.
    pub fn computed(&self) -> bool {
        self.prs.iter().filter_map(|(_, view)| view.as_ref().ok())
            .all(|view| view["state"].as_str() != Some("OPEN") || view["mergeable"].as_str() != Some("UNKNOWN"))
    }

    /// The pull requests this read found open: the ones a later read of the repository brings too.
    pub fn open(&self) -> impl Iterator<Item = u64> + '_ {
        self.prs.iter().filter(|(_, view)| view.as_ref().is_ok_and(|view| view["state"].as_str() == Some("OPEN"))).map(|(number, _)| *number)
    }

    /// The branches the open pull requests of this read merge into, each with the commit it was at.
    pub fn bases(&self) -> std::collections::BTreeMap<String, String> {
        self.prs.iter().filter_map(|(_, view)| view.as_ref().ok()).filter(|view| view["state"].as_str() == Some("OPEN"))
            .filter_map(|view| Some((view["baseRefName"].as_str()?.to_owned(), view["baseRefOid"].as_str().unwrap_or_default().to_owned()))).collect()
    }

    /// The commits whose checks are still running, of the open pull requests of this read.
    pub fn running(&self) -> Vec<String> {
        self.prs.iter().filter_map(|(_, view)| view.as_ref().ok()).filter(|view| view["state"].as_str() == Some("OPEN"))
            .filter(|view| view["statusCheckRollup"].as_array().into_iter().flatten().any(|check| {
                check["status"].as_str().is_some_and(|status| status != "COMPLETED")
                    || check["state"].as_str().is_some_and(|state| matches!(state, "PENDING" | "EXPECTED"))
            }))
            .filter_map(|view| view["headRefOid"].as_str().map(str::to_owned)).collect()
    }
}

/// Reads GitHub's answer to [`query`]. A pull request GitHub has nothing for is `NotFound` on its
/// own; the others of the repository are read as usual. A repository GitHub has nothing for makes
/// every one of them `NotFound`.
pub fn read(answer: &HttpAnswer, numbers: &[u64]) -> Result<Batch, GhFailure> {
    if !answer.success() {
        return Err(answer.failure());
    }
    let value: Value = serde_json::from_slice(&answer.body).map_err(GhFailure::unreadable)?;
    let errors = value["errors"].as_array().cloned().unwrap_or_default();
    let missing = |path: &[&str]| errors.iter()
        .find(|error| error["type"].as_str() == Some("NOT_FOUND")
            && error["path"].as_array().is_some_and(|at| at.iter().map(|part| part.as_str().unwrap_or_default()).eq(path.iter().copied())))
        .map(|error| error["message"].as_str().unwrap_or("GitHub has nothing at this address").to_owned());
    let repository = &value["data"]["repository"];
    if repository.is_null() {
        return match missing(&["repository"]) {
            Some(message) => Ok(Batch { repository: Value::Null, prs: numbers.iter().map(|number| (*number, Err(GhFailure::NotFound(message.clone())))).collect() }),
            None => Err(GhFailure::Unreadable(errors.first().and_then(|error| error["message"].as_str())
                .unwrap_or("GitHub did not report the repository").to_owned())),
        };
    }
    let prs = numbers.iter().map(|number| {
        let alias = format!("p{number}");
        let pr = match &repository[alias.as_str()] {
            Value::Null => Err(match missing(&["repository", &alias]) {
                Some(message) => GhFailure::NotFound(message),
                None => GhFailure::Unreadable(format!("GitHub did not report pull request {number}")),
            }),
            pr => Ok(flatten(pr)),
        };
        (*number, pr)
    }).collect();
    Ok(Batch { repository: repository.clone(), prs })
}

/// The latest commit's checks as `statusCheckRollup`, as `gh pr view --json` gives them.
fn flatten(pr: &Value) -> Value {
    let mut pr = pr.as_object().cloned().unwrap_or_default();
    let rollup = pr.remove("commits")
        .and_then(|commits| commits["nodes"][0]["commit"]["statusCheckRollup"]["contexts"]["nodes"].as_array().cloned())
        .unwrap_or_default();
    pr.insert("statusCheckRollup".into(), Value::Array(rollup));
    Value::Object(pr)
}

#[cfg(test)]
#[path = "batch_tests.rs"]
mod tests;
