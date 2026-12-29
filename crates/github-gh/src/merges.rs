// implements: github-reads
//! Merging a pull request with `gh`, and what GitHub's rules and checks say about merging it.
use alondra_engine_ports::github_reads::Reuse;
use crate::cli::GhCli;
use crate::verdict::{ReviewRule, ReviewRuleset, CheckKind, classify, derive, explains_with_rules, gate};
use alondra_domain_model::{MergeMethod, MergeVerdict, PrState, ProviderPrKey, PullRequest};
use alondra_engine_ports::github::{Checks, GhFailure, HttpAnswer, MergeState, Pending, PrMerger, Status, pr_url};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

fn merge_state(value: &Value) -> MergeState {
    match (value["mergeable"].as_str(), value["mergeStateStatus"].as_str()) {
        (Some("CONFLICTING"), _) | (_, Some("DIRTY")) => MergeState::Conflicting,
        (Some("UNKNOWN"), _) => MergeState::Computing,
        (_, Some("CLEAN")) => MergeState::Clean,
        (_, Some("UNKNOWN") | None) => MergeState::Computing,
        _ => MergeState::Other,
    }
}

impl GhCli {
    async fn gh_merge(&self, pr: &PullRequest, head: &str, method: MergeMethod, bypass: bool) -> Result<(), GhFailure> {
        let url = pr_url(&pr.host, &pr.repository, pr.number);
        let flag = match method {
            MergeMethod::Merge => "--merge",
            MergeMethod::Squash => "--squash",
            MergeMethod::Rebase => "--rebase",
        };
        let mut args = vec!["pr", "merge", &url, flag, "--match-head-commit", head];
        if bypass { args.push("--admin"); }
        let merged = self.run(&args, None, Duration::from_secs(120)).await.map(|_| ());
        self.changes.bump(&pr.host, &pr.repository);
        merged
    }
}

impl GhCli {
    /// The verdict of `pr` from GitHub's `view` of it, asking the rules of its base only when
    /// GitHub blocks the merge, and only once per base in `rules` and `reviews`.
    async fn judge(&self, pr: &PullRequest, view: &Value, admin: bool, rules: &mut BTreeMap<String, (Vec<String>, Vec<String>)>,
        reviews: &mut BTreeMap<String, Vec<ReviewRuleset>>) -> Result<MergeVerdict, GhFailure> {
        let facts = alondra_engine_ports::github::pr_facts(view).map_err(GhFailure::Unreadable)?;
        if facts.state != PrState::Open || facts.head != pr.head {
            return Err(GhFailure::Unreadable(format!("GitHub no longer has {}#{} open at the head asked about", pr.repository, pr.number)));
        }
        if !explains_with_rules(gate(view)) {
            return Ok(derive(view, &[], &[], &ReviewRule::Required));
        }
        if !rules.contains_key(&facts.base) {
            let required = self.required_checks(pr, &facts.base).await?;
            let bypassable = self.bypassable_checks(pr, &facts.base).await?;
            rules.insert(facts.base.clone(), (required, bypassable));
        }
        let mut review = ReviewRule::Required;
        if view["reviewDecision"].as_str() == Some("REVIEW_REQUIRED") {
            if !reviews.contains_key(&facts.base) {
                let rulesets = self.review_rulesets(pr, &facts.base).await?;
                reviews.insert(facts.base.clone(), rulesets);
            }
            review = ReviewRule::of(view["viewerCanMergeAsAdmin"].as_bool() == Some(true), admin, &reviews[&facts.base]);
        }
        let (required, bypassable) = &rules[&facts.base];
        Ok(derive(view, required, bypassable, &review))
    }

    /// The rulesets of `base` that require a review, each with whether the account may bypass it.
    async fn review_rulesets(&self, pr: &PullRequest, base: &str) -> Result<Vec<ReviewRuleset>, GhFailure> {
        self.remembered(&self.reads.reviews, &pr.host, &pr.repository, base.to_owned(), self.review_rulesets_now(pr, base)).await
    }

    async fn review_rulesets_now(&self, pr: &PullRequest, base: &str) -> Result<Vec<ReviewRuleset>, GhFailure> {
        let host = alondra_domain_model::normalize_pr_host(&pr.host);
        let repo = format!("repos/{}", pr.repository);
        let rules = self.rule(&host, &pr.repository, &format!("{repo}/rules/branches/{base}?per_page=100")).await?;
        let Some(rules) = rules_read(&rules)? else { return Ok(vec![]) };
        let mut rulesets = vec![];
        for id in review_ruleset_ids(&rules) {
            let ruleset = self.rule(&host, &pr.repository, &format!("{repo}/rulesets/{id}")).await?;
            let ruleset = rules_read(&ruleset)?.unwrap_or_default();
            let name = ruleset["name"].as_str().map_or_else(|| id.to_string(), str::to_owned);
            rulesets.push(ReviewRuleset { name, bypassed: viewer_bypasses(&ruleset) });
        }
        Ok(rulesets)
    }
}

fn status_of(value: &Value) -> Result<Status, GhFailure> {
    let facts = alondra_engine_ports::github::pr_facts(value).map_err(GhFailure::Unreadable)?;
    Ok(Status { state: facts.state, head: facts.head, head_ref: value["headRefName"].as_str().unwrap_or_default().to_owned(), base: facts.base,
        base_head: value["baseRef"]["target"]["oid"].as_str().map(str::to_owned), checks: rollup(value), passed: passed(value),
        merge_state: merge_state(value), review_required: value["reviewDecision"].as_str() == Some("REVIEW_REQUIRED"), identity: facts.identity })
}

impl PrMerger for GhCli {
    fn default_branch<'a>(&'a self, pr: &'a PullRequest) -> Pending<'a, String> {
        Box::pin(self.remembered(&self.reads.default_branches, &pr.host, &pr.repository, (), async move {
            if let Some(name) = self.read_repository(&pr.host, &pr.repository).and_then(|read| read["defaultBranchRef"]["name"].as_str().map(str::to_owned)) {
                return Ok(name);
            }
            let url = format!("https://{}/{}", alondra_domain_model::normalize_pr_host(&pr.host), pr.repository);
            let out = self.run(&["repo", "view", &url, "--json", "defaultBranchRef"], None, Duration::from_secs(30)).await?;
            let value: Value = serde_json::from_slice(&out).map_err(GhFailure::unreadable)?;
            value["defaultBranchRef"]["name"].as_str().filter(|name| !name.is_empty()).map(str::to_owned)
                .ok_or_else(|| GhFailure::Unreadable("GitHub did not provide the repository's default branch".into()))
        }))
    }
    fn changes(&self, pr: &PullRequest) -> u64 {
        self.changes.generation(&pr.host, &pr.repository)
    }
    fn answered_again(&self, pr: &PullRequest) -> u64 {
        self.reads.answers.again(&pr.host)
    }
    fn branch_pushed(&self, pr: &PullRequest) {
        self.changes.bump(&pr.host, &pr.repository);
    }
    /// Like every change below, `gh` cannot check which pull request it changes: the key is the
    /// one `status` read at this address just before, in the same round.
    fn retarget<'a>(&'a self, pr: &'a PullRequest, _expected: &'a ProviderPrKey, base: &'a str) -> Pending<'a, ()> {
        Box::pin(async move {
            let url = pr_url(&pr.host, &pr.repository, pr.number);
            let edited = self.run(&["pr", "edit", &url, "--base", base], None, Duration::from_secs(30)).await.map(|_| ());
            self.changes.bump(&pr.host, &pr.repository);
            edited
        })
    }
    /// Work that wants GitHub's answer of this moment reads again the whole repository when it was
    /// read before, so that the answer is every part's.
    fn status<'a>(&'a self, pr: &'a PullRequest) -> Pending<'a, Status> {
        Box::pin(async move {
            if Reuse::since().is_some() && self.reads.batches.latest(&pr.host, &pr.repository, &()).is_some() {
                let read = self.read_prs(&pr.host, &pr.repository, &[pr.number]).await?.prs.pop();
                return status_of(&read.ok_or_else(|| GhFailure::Unreadable(format!("GitHub did not report {}#{}", pr.repository, pr.number)))?.1?);
            }
            if let Some(view) = self.read_pull_request(&pr.host, &pr.repository, pr.number) {
                return status_of(&view);
            }
            self.remembered(&self.reads.statuses, &pr.host, &pr.repository, pr.number, async move {
                let url = pr_url(&pr.host, &pr.repository, pr.number);
                let out = self.run(&["pr", "view", &url, "--json", "state,headRefOid,headRefName,baseRefName,statusCheckRollup,mergeStateStatus,mergeable,reviewDecision,fullDatabaseId,id,url"], None,
                    Duration::from_secs(30)).await?;
                let value: Value = serde_json::from_slice(&out).map_err(GhFailure::unreadable)?;
                status_of(&value)
            }).await
        })
    }
    fn merge<'a>(&'a self, pr: &'a PullRequest, _expected: &'a ProviderPrKey, head: &'a str, method: MergeMethod) -> Pending<'a, ()> {
        Box::pin(self.gh_merge(pr, head, method, false))
    }
    fn merge_bypassing<'a>(&'a self, pr: &'a PullRequest, _expected: &'a ProviderPrKey, head: &'a str, method: MergeMethod) -> Pending<'a, ()> {
        Box::pin(self.gh_merge(pr, head, method, true))
    }
    fn status_over_rest<'a>(&'a self, pr: &'a PullRequest) -> Pending<'a, Option<Status>> {
        Box::pin(async move {
            let path = format!("repos/{}/pulls/{}", pr.repository, pr.number);
            let Ok(answer) = self.api(&["--hostname", &alondra_domain_model::normalize_pr_host(&pr.host), &path], Duration::from_secs(30)).await else { return Ok(None) };
            Ok(crate::rest::as_status(&answer))
        })
    }
    fn merge_over_rest<'a>(&'a self, pr: &'a PullRequest, head: &'a str, method: MergeMethod) -> Pending<'a, Option<Result<(), GhFailure>>> {
        Box::pin(async move {
            let path = format!("repos/{}/pulls/{}/merge", pr.repository, pr.number);
            let sha = format!("sha={head}");
            let method = format!("merge_method={}", match method {
                MergeMethod::Merge => "merge",
                MergeMethod::Squash => "squash",
                MergeMethod::Rebase => "rebase",
            });
            let host = alondra_domain_model::normalize_pr_host(&pr.host);
            match self.api(&["--hostname", &host, "-X", "PUT", &path, "-f", &sha, "-f", &method], Duration::from_secs(120)).await {
                Ok(answer) if answer.success() => Ok(Some(Ok(()))),
                Ok(answer) => Ok(Some(Err(answer.failure()))),
                Err(failure) if failure.rate_limited() => Ok(None),
                Err(failure) => Ok(Some(Err(failure))),
            }
        })
    }
    fn is_draft<'a>(&'a self, pr: &'a PullRequest) -> Pending<'a, bool> {
        if let Some(draft) = self.read_pull_request(&pr.host, &pr.repository, pr.number).and_then(|view| view["isDraft"].as_bool()) {
            return Box::pin(std::future::ready(Ok(draft)));
        }
        Box::pin(self.remembered(&self.reads.drafts, &pr.host, &pr.repository, pr.number, async move {
            let url = pr_url(&pr.host, &pr.repository, pr.number);
            let out = self.run(&["pr", "view", &url, "--json", "isDraft", "--jq", ".isDraft"], None, Duration::from_secs(30)).await?;
            match String::from_utf8_lossy(&out).trim() {
                "true" => Ok(true),
                "false" => Ok(false),
                other => Err(GhFailure::Unreadable(format!("GitHub did not say whether the PR is a draft: {other}"))),
            }
        }))
    }
    fn ready<'a>(&'a self, pr: &'a PullRequest, _expected: &'a ProviderPrKey) -> Pending<'a, ()> {
        Box::pin(async move {
            let url = pr_url(&pr.host, &pr.repository, pr.number);
            let ready = self.run(&["pr", "ready", &url], None, Duration::from_secs(60)).await.map(|_| ());
            self.changes.bump(&pr.host, &pr.repository);
            ready
        })
    }
    fn required_checks<'a>(&'a self, pr: &'a PullRequest, base: &'a str) -> Pending<'a, Vec<String>> {
        Box::pin(self.remembered(&self.reads.required, &pr.host, &pr.repository, base.to_owned(), async move {
            let host = alondra_domain_model::normalize_pr_host(&pr.host);
            let repo = format!("repos/{}", pr.repository);
            let rules = self.rule(&host, &pr.repository, &format!("{repo}/rules/branches/{base}?per_page=100")).await?;
            let mut required = match rules_read(&rules)? {
                Some(rules) => ruleset_checks(&rules),
                None => vec![],
            };
            let classic = self.rule(&host, &pr.repository, &format!("{repo}/branches/{base}/protection/required_status_checks")).await?;
            if let Some(classic) = rules_read(&classic)? {
                required.extend(classic_checks(&classic));
            }
            required.sort();
            required.dedup();
            Ok(required)
        }))
    }
    fn bypassable_checks<'a>(&'a self, pr: &'a PullRequest, base: &'a str) -> Pending<'a, Vec<String>> {
        Box::pin(self.remembered(&self.reads.bypassable, &pr.host, &pr.repository, base.to_owned(), async move {
            let host = alondra_domain_model::normalize_pr_host(&pr.host);
            let repo = format!("repos/{}", pr.repository);
            let rules = self.rule(&host, &pr.repository, &format!("{repo}/rules/branches/{base}?per_page=100")).await?;
            let Some(rules) = rules_read(&rules)? else { return Ok(vec![]) };
            let mut can_bypass = BTreeMap::new();
            for id in check_rulesets(&rules) {
                let ruleset = self.rule(&host, &pr.repository, &format!("{repo}/rulesets/{id}")).await?;
                let ruleset = rules_read(&ruleset)?;
                can_bypass.insert(id, ruleset.is_some_and(|ruleset| viewer_bypasses(&ruleset)));
            }
            let classic = self.rule(&host, &pr.repository, &format!("{repo}/branches/{base}/protection/required_status_checks")).await?;
            let classic = rules_read(&classic)?.map(|classic| classic_checks(&classic)).unwrap_or_default();
            Ok(bypassable(&rules, &can_bypass, &classic))
        }))
    }
    fn can_merge<'a>(&'a self, pr: &'a PullRequest) -> Pending<'a, bool> {
        Box::pin(self.remembered(&self.reads.permissions, &pr.host, &pr.repository, (), async move {
            match self.read_repository(&pr.host, &pr.repository).as_ref().and_then(|read| read["viewerPermission"].as_str()) {
                Some("ADMIN" | "MAINTAIN" | "WRITE") => return Ok(true),
                Some("TRIAGE" | "READ") => return Ok(false),
                _ => {}
            }
            let url = format!("https://{}/{}", alondra_domain_model::normalize_pr_host(&pr.host), pr.repository);
            let out = self.run(&["repo", "view", &url, "--json", "viewerPermission", "--jq", ".viewerPermission"], None,
                Duration::from_secs(30)).await?;
            match String::from_utf8_lossy(&out).trim() {
                "ADMIN" | "MAINTAIN" | "WRITE" => Ok(true),
                "TRIAGE" | "READ" | "null" => Ok(false),
                other => Err(GhFailure::Unreadable(format!("GitHub reported an unknown permission {other:?}"))),
            }
        }))
    }
    fn verdict<'a>(&'a self, pr: &'a PullRequest) -> Pending<'a, MergeVerdict> {
        Box::pin(async move {
            self.verdicts(std::slice::from_ref(pr)).await?.pop()
                .unwrap_or_else(|| Err(GhFailure::Unreadable(format!("GitHub did not report {}#{}", pr.repository, pr.number))))
        })
    }
    /// One GraphQL read of the repository for every pull request, and the rules of each base the
    /// verdicts need once, however many pull requests merge into it.
    fn verdicts<'a>(&'a self, prs: &'a [PullRequest]) -> Pending<'a, Vec<Result<MergeVerdict, GhFailure>>> {
        Box::pin(async move {
            let Some(first) = prs.first() else { return Ok(vec![]) };
            let numbers: Vec<u64> = prs.iter().map(|pr| pr.number).collect();
            let batch = self.read_prs(&first.host, &first.repository, &numbers).await?;
            let admin = batch.repository["viewerPermission"].as_str() == Some("ADMIN");
            let mut rules = BTreeMap::new();
            let mut reviews = BTreeMap::new();
            let mut verdicts = Vec::with_capacity(prs.len());
            for (pr, (_, read)) in prs.iter().zip(batch.prs) {
                let verdict = match read {
                    Ok(view) => self.judge(pr, &view, admin, &mut rules, &mut reviews).await,
                    Err(failure) => Err(failure),
                };
                if let Err(GhFailure::RateLimited(limit)) = verdict {
                    return Err(GhFailure::RateLimited(limit));
                }
                verdicts.push(verdict);
            }
            Ok(verdicts)
        })
    }
    fn in_queue<'a>(&'a self, pr: &'a PullRequest) -> Pending<'a, bool> {
        if let Some(queued) = self.read_pull_request(&pr.host, &pr.repository, pr.number).and_then(|view| view["isInMergeQueue"].as_bool()) {
            return Box::pin(std::future::ready(Ok(queued)));
        }
        Box::pin(async move {
            let (owner, name) = pr.repository.split_once('/')
                .ok_or_else(|| GhFailure::Unreadable("the PR's repository is not owner/name".into()))?;
            let host = alondra_domain_model::normalize_pr_host(&pr.host);
            let query = "query($owner:String!,$name:String!,$number:Int!){repository(owner:$owner,name:$name){pullRequest(number:$number){isInMergeQueue}}}";
            let (owner, name, number) = (format!("owner={owner}"), format!("name={name}"), format!("number={}", pr.number));
            let query = format!("query={query}");
            let out = self.run(&["api", "graphql", "--hostname", &host, "-f", &query, "-F", &owner, "-F", &name, "-F", &number,
                "--jq", ".data.repository.pullRequest.isInMergeQueue"], None, Duration::from_secs(30)).await?;
            match String::from_utf8_lossy(&out).trim() {
                "true" => Ok(true),
                "false" => Ok(false),
                other => Err(GhFailure::Unreadable(format!("GitHub did not say whether the PR is in its merge queue: {other}"))),
            }
        })
    }
}

/// The checks the active rulesets of a branch require (`GET /repos/{owner}/{repo}/rules/branches/{branch}`).
pub fn ruleset_checks(rules: &Value) -> Vec<String> {
    rules.as_array().into_iter().flatten().filter(|rule| rule["type"].as_str() == Some("required_status_checks"))
        .flat_map(|rule| rule["parameters"]["required_status_checks"].as_array().into_iter().flatten())
        .filter_map(|check| check["context"].as_str().map(str::to_owned)).collect()
}

/// The rulesets whose `required_status_checks` rules apply to the branch.
pub fn check_rulesets(rules: &Value) -> BTreeSet<u64> {
    rules.as_array().into_iter().flatten().filter(|rule| rule["type"].as_str() == Some("required_status_checks"))
        .filter_map(|rule| rule["ruleset_id"].as_u64()).collect()
}

/// The rulesets whose `pull_request` rule makes a merge into the branch wait for a review.
pub fn review_ruleset_ids(rules: &Value) -> BTreeSet<u64> {
    rules.as_array().into_iter().flatten().filter(|rule| rule["type"].as_str() == Some("pull_request") && {
        let wants = &rule["parameters"];
        wants["required_approving_review_count"].as_u64().is_some_and(|count| count > 0)
            || wants["require_code_owner_review"].as_bool() == Some(true)
            || wants["require_last_push_approval"].as_bool() == Some(true)
    }).filter_map(|rule| rule["ruleset_id"].as_u64()).collect()
}

/// A ruleset's `current_user_can_bypass` lets the signed-in account merge a PR past it.
pub fn viewer_bypasses(ruleset: &Value) -> bool {
    matches!(ruleset["current_user_can_bypass"].as_str(), Some("always" | "pull_requests_only" | "exempt"))
}

/// The required checks every requiring ruleset lets the account bypass and classic protection does not require.
pub fn bypassable(rules: &Value, can_bypass: &BTreeMap<u64, bool>, classic: &[String]) -> Vec<String> {
    let mut held = BTreeSet::new();
    let mut bypassed = BTreeSet::new();
    for rule in rules.as_array().into_iter().flatten().filter(|rule| rule["type"].as_str() == Some("required_status_checks")) {
        let bypasses = rule["ruleset_id"].as_u64().and_then(|id| can_bypass.get(&id).copied()).unwrap_or(false);
        let names = rule["parameters"]["required_status_checks"].as_array().into_iter().flatten().filter_map(|check| check["context"].as_str());
        for name in names {
            if bypasses { bypassed.insert(name.to_owned()); } else { held.insert(name.to_owned()); }
        }
    }
    held.extend(classic.iter().cloned());
    bypassed.difference(&held).cloned().collect()
}

/// The rules GitHub answered, or `None` when it has none to show: none set (404), or a private
/// repository whose plan has no branch protection (403 that is not its rate limit). Either way no
/// required check is known, and `mergeStateStatus` decides.
fn rules_read(answer: &HttpAnswer) -> Result<Option<Value>, GhFailure> {
    match answer.status {
        _ if answer.success() => serde_json::from_slice(&answer.body).map(Some).map_err(GhFailure::unreadable),
        404 => Ok(None),
        403 if !answer.rate_limited() => Ok(None),
        _ => Err(answer.failure()),
    }
}

/// The checks a branch's classic protection requires (`.../protection/required_status_checks`).
pub fn classic_checks(protection: &Value) -> Vec<String> {
    let contexts = protection["contexts"].as_array().into_iter().flatten().filter_map(|c| c.as_str().map(str::to_owned));
    let checks = protection["checks"].as_array().into_iter().flatten().filter_map(|c| c["context"].as_str().map(str::to_owned));
    contexts.chain(checks).collect()
}

/// The checks GitHub reports for a PR's head. Only a check that failed sends the PR back;
/// cancelled, stale, skipped and neutral checks neither fail nor hold the merge.
pub fn rollup(value: &Value) -> Checks {
    let Some(list) = value["statusCheckRollup"].as_array().filter(|list| !list.is_empty()) else { return Checks::None };
    let (mut failed, mut action, mut pending) = (vec![], vec![], false);
    for check in list {
        let (name, kind) = classify(check);
        match kind {
            CheckKind::Failed => failed.push(name),
            CheckKind::NeedsAction => action.push(name),
            CheckKind::Passed => {}
            CheckKind::Running => pending = true,
        }
    }
    if !failed.is_empty() {
        Checks::Failed(failed)
    } else if !action.is_empty() {
        Checks::ActionRequired(action)
    } else if pending {
        Checks::Pending
    } else {
        Checks::Passed
    }
}

/// The checks GitHub reports done for a PR's head: none of them holds a merge.
fn passed(value: &Value) -> BTreeSet<String> {
    value["statusCheckRollup"].as_array().into_iter().flatten().filter(|check| {
        let s = |key: &str| check.get(key).and_then(Value::as_str).unwrap_or_default();
        matches!(s("conclusion"), "SUCCESS" | "NEUTRAL" | "SKIPPED") || s("state") == "SUCCESS"
    }).filter_map(|check| ["name", "context"].into_iter().filter_map(|key| check[key].as_str()).find(|name| !name.is_empty()))
        .map(str::to_owned).collect()
}

#[cfg(test)]
#[path = "merges_tests.rs"]
mod tests;
