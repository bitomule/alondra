//! `gh` itself: running it, reading what it answers, and observing a pull request with it.
use alondra_core::clock;
use alondra_domain_model::{MergeMethod, ProviderLocator, ProviderPrKey};
use crate::limit::{Api, Limits, host_of};
use alondra_engine_ports::github::{Closed, GhFailure, HttpAnswer, Located, Observed, ObservedMany, PrObserver, ReadIdentity, Reuse, address, identity, pr_facts, pr_url};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// How long the merge methods a repository allows are kept before GitHub is asked again.
const METHODS_FOR: Duration = Duration::from_secs(60 * 60);

/// Asks GitHub's GraphQL API only how much of its limit is left, after a `gh` that failed.
const LIMIT_QUERY: &str = "query{rateLimit{remaining resetAt}}";

/// How long a delivery waits for GitHub to name one branch's open PR.
const BRANCH_PR_LIMIT: Duration = Duration::from_secs(3);

const OBSERVED_FIELDS: &str = "state,headRefOid,baseRefName,baseRefOid,mergeable,mergeStateStatus,statusCheckRollup,fullDatabaseId,id,url,headRefName";

/// The fields of a PR that say which one it is, asked for in every read that already reads it.
pub const IDENTITY_FIELDS: &str = "fullDatabaseId,id,url,headRefName";

/// Finds a pull request by its node id, wherever its repository lives now.
const RELOCATE_QUERY: &str = "query($id:ID!){node(id:$id){... on PullRequest{fullDatabaseId id url headRefName}}}";
const ADDRESS_QUERY: &str = "query($owner:String!,$name:String!,$number:Int!){repository(owner:$owner,name:$name){pullRequest(number:$number){id}}}";

/// GitHub through the Mac's `gh`, and a signed image link through a request without credentials.
#[derive(Clone)]
pub struct GhCli {
    program: PathBuf,
    pub(crate) branch_pr_limit: Duration,
    /// Whether a call waits for `gh` however long it asks to, as a test scripts a `gh` that only
    /// the Mac's load decides how fast it starts.
    unbounded: bool,
    pub(crate) web: std::sync::OnceLock<reqwest::Client>,
    /// GitHub's limits as it last reported them, shared by every copy of this `gh`.
    pub(crate) limits: Arc<Limits>,
    /// The pull requests the rounds that keep them current read moments ago.
    pub(crate) shared: Arc<crate::batch::Shared>,
    /// The merge methods each repository allows, as `https://<host>/<owner>/<repo>`, and when read.
    methods: Arc<Mutex<BTreeMap<String, (clock::Instant, Vec<MergeMethod>)>>>,
}

impl Default for GhCli {
    fn default() -> Self {
        Self::new()
    }
}

impl GhCli {
    pub fn new() -> Self {
        Self::at("gh".into())
    }
    /// A `gh` at `program`, as a test scripts it.
    pub fn at(program: PathBuf) -> Self {
        Self { program, branch_pr_limit: BRANCH_PR_LIMIT, unbounded: false, web: std::sync::OnceLock::new(), limits: Arc::default(),
            shared: Arc::default(), methods: Arc::default() }
    }
    /// A `gh` no call gives up on: a test of what `gh` answers never races the time the Mac takes to
    /// start it. A test of the limits itself keeps the `gh` of [`GhCli::at`].
    pub fn without_limits(mut self) -> Self {
        self.unbounded = true;
        self
    }
    pub fn program(&self) -> &std::path::Path {
        &self.program
    }
}

impl PrObserver for GhCli {
    fn default_branch_of<'a>(&'a self, host: &'a str, repository: &'a str) -> alondra_engine_ports::github::Pending<'a, String> {
        Box::pin(async move {
            let url = format!("https://{}/{repository}", alondra_domain_model::normalize_pr_host(host));
            let out = self.run(&["repo", "view", &url, "--json", "defaultBranchRef"], None, Duration::from_secs(30)).await?;
            let value: Value = serde_json::from_slice(&out).map_err(GhFailure::unreadable)?;
            value["defaultBranchRef"]["name"].as_str().filter(|name| !name.is_empty()).map(str::to_owned)
                .ok_or_else(|| GhFailure::Unreadable("GitHub did not provide the repository's default branch".into()))
        })
    }

    fn observe<'a>(&'a self, host: &'a str, repository: &'a str, number: u64) -> Observed<'a> {
        Box::pin(async move {
            let url = format!("https://{}/{repository}/pull/{number}", alondra_domain_model::normalize_pr_host(host));
            let value = match self.run_unchecked(&["pr", "view", &url, "--json", OBSERVED_FIELDS], None, Duration::from_secs(30)).await {
                Ok(out) => serde_json::from_slice(&out).map_err(GhFailure::unreadable)?,
                Err(failure) => match self.view_failure(host, repository, number, failure).await {
                    failure if failure.rate_limited() => self.rest_view(host, repository, number).await
                        .map_err(|rest| crate::limit::sooner(failure, rest))?,
                    failure => return Err(failure),
                },
            };
            let mut facts = pr_facts(&value).map_err(GhFailure::Unreadable)?;
            facts.allowed_methods = self.repository_methods(host, repository).await;
            Ok(facts)
        })
    }

    /// One GraphQL query for every pull request of the repository, shared with the other rounds
    /// that read them moments ago; a spent limit waits for its reset, with no REST read.
    fn observe_many<'a>(&'a self, host: &'a str, repository: &'a str, numbers: &'a [u64], reuse: Reuse) -> ObservedMany<'a> {
        Box::pin(async move {
            let read = self.read_shared(host, repository, numbers, reuse).await;
            let methods = if read.iter().any(|(_, _, value)| value.is_ok()) { self.repository_methods(host, repository).await } else { vec![] };
            read.into_iter().map(|(number, started, value)| {
                let facts = value.and_then(|value| pr_facts(&value).map_err(GhFailure::Unreadable))
                    .map(|facts| alondra_engine_ports::github::PrFacts { allowed_methods: methods.clone(), ..facts });
                (number, started, facts)
            }).collect()
        })
    }
    /// `gh pr close` cannot check which pull request it closes, so the key is the one the
    /// observer read at this address just before, in the same round.
    fn close<'a>(&'a self, host: &'a str, repository: &'a str, number: u64, _expected: &'a ProviderPrKey, comment: &'a str) -> Closed<'a> {
        Box::pin(async move {
            let url = pr_url(host, repository, number);
            self.run(&["pr", "close", &url, "--comment", comment], None, Duration::from_secs(30)).await.map(drop)
        })
    }
    fn read_identity<'a>(&'a self, host: &'a str, repository: &'a str, number: u64) -> Located<'a> {
        Box::pin(async move {
            let url = pr_url(host, repository, number);
            let value: Value = match self.run_unchecked(&["pr", "view", &url, "--json", IDENTITY_FIELDS], None, Duration::from_secs(30)).await {
                Ok(out) => serde_json::from_slice(&out).map_err(GhFailure::unreadable)?,
                Err(failure) => match self.view_failure(host, repository, number, failure).await {
                    failure if failure.rate_limited() => self.rest_view(host, repository, number).await
                        .map_err(|rest| crate::limit::sooner(failure, rest))?,
                    failure => return Err(failure),
                },
            };
            identity(&value).ok_or_else(|| GhFailure::Unreadable("GitHub did not say which pull request it is".into()))
        })
    }
    fn relocate<'a>(&'a self, host: &'a str, locator: &'a ProviderLocator) -> Located<'a> {
        Box::pin(async move {
            let host = alondra_domain_model::normalize_pr_host(host);
            let (query, id) = (format!("query={RELOCATE_QUERY}"), format!("id={}", locator.0));
            let answer = self.api(&["graphql", "--hostname", &host, "-f", &query, "-f", &id], Duration::from_secs(30)).await?;
            located(&answer)
        })
    }
}

/// What a failed `gh pr view` is, given what GitHub's own lookup of the same address answered:
/// its spent API limit, a pull request that is not there for certain, or the failure as it was.
pub fn after_failed_view(failure: GhFailure, answer: Option<&HttpAnswer>) -> GhFailure {
    match answer {
        Some(answer) if limited(answer) => GhFailure::RateLimited(failure.to_string(), answer.resets_at(alondra_engine_ports::github::now_secs())),
        Some(answer) => missing(answer).map_or(failure, GhFailure::NotFound),
        None => failure,
    }
}

/// GitHub's `NOT_FOUND` in a GraphQL answer, the one signal that says for certain nothing is
/// there for this account; a limit, an outage or an answer with data says nothing about it.
pub fn missing(answer: &HttpAnswer) -> Option<String> {
    if !answer.success() {
        return None;
    }
    let value: Value = serde_json::from_slice(&answer.body).ok()?;
    let errors = value["errors"].as_array()?;
    let found = errors.iter().find(|error| error["type"].as_str() == Some("NOT_FOUND"))?;
    Some(found["message"].as_str().unwrap_or("GitHub has nothing at this address").to_owned())
}

/// GitHub's API limit is spent, as a GraphQL answer says it: by its status and headers, by its
/// error type, or by no call being left after it.
pub fn limited(answer: &HttpAnswer) -> bool {
    answer.limited() || answer.exhausted()
}

/// What GitHub answered to `node(id:)`: the pull request it found, or for certain that none is
/// there any more.
pub fn located(answer: &HttpAnswer) -> Result<ReadIdentity, GhFailure> {
    if !answer.success() {
        return Err(answer.failure());
    }
    let value: Value = serde_json::from_slice(&answer.body).map_err(GhFailure::unreadable)?;
    let node = &value["data"]["node"];
    if node.is_null() {
        return Err(match missing(answer) {
            Some(message) => GhFailure::NotFound(message),
            None if answer.graphql_rate_limited() =>
                GhFailure::RateLimited(value["errors"][0]["message"].as_str().unwrap_or("GitHub's API rate limit is spent").to_owned(),
                    answer.resets_at(alondra_engine_ports::github::now_secs())),
            None => GhFailure::Unreadable(value["errors"][0]["message"].as_str().unwrap_or("GitHub did not answer which pull request it is").to_owned()),
        });
    }
    identity(node).ok_or_else(|| GhFailure::Unreadable("GitHub's node is not a pull request".into()))
}

impl GhCli {
    /// The merge methods the repository settings allow, squash first; empty when GitHub does not
    /// answer. They are kept an hour, and read through REST while GraphQL's limit is spent.
    pub(crate) async fn repository_methods(&self, host: &str, repository: &str) -> Vec<MergeMethod> {
        let url = format!("https://{}/{repository}", alondra_domain_model::normalize_pr_host(host));
        let kept = self.methods.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(&url)
            .filter(|(read, _)| clock::since(*read) < METHODS_FOR).map(|(_, methods)| methods.clone());
        if let Some(methods) = kept {
            return methods;
        }
        let args = ["repo", "view", url.as_str(), "--json", "mergeCommitAllowed,squashMergeAllowed,rebaseMergeAllowed"];
        let methods = match self.run(&args, None, Duration::from_secs(30)).await {
            Ok(out) => serde_json::from_slice::<Value>(&out).map(|value| parse_methods(&value)).unwrap_or_default(),
            Err(failure) if failure.rate_limited() => self.rest_methods(host, repository).await,
            Err(_) => vec![],
        };
        if !methods.is_empty() {
            self.methods.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(url, (clock::instant(), methods.clone()));
        }
        methods
    }

    /// `run`, and when a GraphQL `gh` failed, whether it failed for GitHub's spent limit: one typed
    /// query of the limit decides, never what `gh` wrote.
    pub async fn run(&self, args: &[&str], dir: Option<&std::path::Path>, limit: Duration) -> Result<Vec<u8>, GhFailure> {
        match self.run_unchecked(args, dir, limit).await {
            Err(failure @ GhFailure::Exit(..)) if graphql(args) => Err(self.limit_failure(host_of(args).as_deref(), failure).await),
            done => done,
        }
    }

    /// `gh` with `args`: its output, or how it failed. While GitHub's GraphQL limit is spent, a
    /// command that would call it is not run.
    pub(crate) async fn run_unchecked(&self, args: &[&str], dir: Option<&std::path::Path>, limit: Duration) -> Result<Vec<u8>, GhFailure> {
        let output = self.output(args, dir, limit).await?;
        if output.status.success() {
            return Ok(output.stdout);
        }
        Err(GhFailure::Exit(output.status.code(), String::from_utf8_lossy(&output.stderr).trim().to_owned()))
    }

    /// One `gh api` call with `--include`: GitHub's HTTP status, headers and body, whatever the status.
    /// A failure is only `gh` failing before GitHub answered. What the answer says of its limit is
    /// kept for every call after it.
    pub async fn api(&self, args: &[&str], limit: Duration) -> Result<HttpAnswer, GhFailure> {
        let api = if args.contains(&"graphql") { Api::GraphQl } else { Api::Rest };
        let host = host_of(args);
        if let Some(refusal) = host.as_deref().and_then(|host| self.limits.refusal(host, api)) {
            return Err(refusal);
        }
        let args: Vec<&str> = ["api", "--include"].into_iter().chain(args.iter().copied()).collect();
        let output = self.output(&args, None, limit).await?;
        match HttpAnswer::parse(&output.stdout) {
            Some(answer) => {
                if let Some(host) = &host {
                    self.limits.note(host, api, &answer);
                }
                Ok(answer)
            }
            None if output.status.success() => Err(GhFailure::Unreadable("gh api answered without an HTTP status".into())),
            None => Err(GhFailure::Exit(output.status.code(), String::from_utf8_lossy(&output.stderr).trim().to_owned())),
        }
    }

    /// A GraphQL `gh` to `host` failed: that host's spent limit when a query of its limit says none
    /// is left, otherwise the failure as it was.
    async fn limit_failure(&self, host: Option<&str>, failure: GhFailure) -> GhFailure {
        let query = format!("query={LIMIT_QUERY}");
        let mut args = vec!["graphql", "-f", &query];
        if let Some(host) = host {
            args.extend(["--hostname", host]);
        }
        match self.api(&args, Duration::from_secs(30)).await {
            Ok(answer) if limited(&answer) => GhFailure::RateLimited(failure.to_string(), answer.resets_at(alondra_engine_ports::github::now_secs())),
            Err(refusal) if refusal.rate_limited() => GhFailure::RateLimited(failure.to_string(), refusal.resets_at()),
            _ => failure,
        }
    }

    async fn within<F: std::future::Future>(&self, limit: Duration, call: F) -> Result<F::Output, clock::Elapsed> {
        if self.unbounded {
            return Ok(call.await);
        }
        clock::timeout(limit, call).await
    }

    async fn output(&self, args: &[&str], dir: Option<&std::path::Path>, limit: Duration) -> Result<std::process::Output, GhFailure> {
        if graphql(args) && let Some(refusal) = host_of(args).and_then(|host| self.limits.refusal(&host, Api::GraphQl)) {
            return Err(refusal);
        }
        let mut command = tokio::process::Command::new(&self.program);
        command.args(args).kill_on_drop(true);
        if let Some(dir) = dir {
            command.current_dir(dir);
        }
        match self.within(limit, command.output()).await {
            Ok(Ok(output)) => Ok(output),
            Ok(Err(error)) => Err(GhFailure::Launch(error.kind(), error.to_string())),
            Err(_) => Err(GhFailure::TimedOut(format!("gh {} did not finish within {} s", args.first().copied().unwrap_or_default(), limit.as_secs()))),
        }
    }

    /// `close` after a read of the address answered with `expected`: the card's close.
    pub async fn close_checked(&self, host: &str, repository: &str, number: u64, expected: &ProviderPrKey, comment: &str) -> Result<(), GhFailure> {
        alondra_engine_ports::github::close_checked(self, host, repository, number, expected, comment).await
    }

    /// What a failed `gh pr view` means for the pull request: `gh` prints GitHub's answer only as
    /// text, so the same lookup goes to GraphQL, whose `NOT_FOUND` says for certain nothing is
    /// there and whose status, headers and error type say GitHub's API limit is spent. Anything
    /// else keeps the failure as it was. One more call, only after a failed read.
    async fn view_failure(&self, host: &str, repository: &str, number: u64, failure: GhFailure) -> GhFailure {
        let GhFailure::Exit(..) = &failure else { return failure };
        let answer = self.address_answer(host, repository, number).await;
        after_failed_view(failure, answer.as_ref())
    }

    async fn address_answer(&self, host: &str, repository: &str, number: u64) -> Option<HttpAnswer> {
        let (owner, name) = repository.split_once('/')?;
        let host = alondra_domain_model::normalize_pr_host(host);
        let (query, owner, name, number) = (format!("query={ADDRESS_QUERY}"), format!("owner={owner}"), format!("name={name}"), format!("number={number}"));
        self.api(&["graphql", "--hostname", &host, "-f", &query, "-f", &owner, "-f", &name, "-F", &number], Duration::from_secs(30)).await.ok()
    }

    /// The open PR GitHub has for the branch checked out in `dir`, as host, `owner/repo` and number.
    pub async fn branch_pr_within(&self, dir: &std::path::Path, limit: Duration) -> Option<(String, String, u64)> {
        let out = self.run_unchecked(&["pr", "view", "--json", "url,state"], Some(dir), limit).await.ok()?;
        let value: Value = serde_json::from_slice(&out).ok()?;
        if value["state"].as_str() != Some("OPEN") {
            return None;
        }
        address(value["url"].as_str()?)
    }
}

/// Whether `gh` with `args` calls GitHub's GraphQL API: every `pr`, `repo` and `issue` command
/// does, and `api graphql`.
pub(crate) fn graphql(args: &[&str]) -> bool {
    match args.first() {
        Some(&("pr" | "repo" | "issue")) => true,
        Some(&"api") => args.contains(&"graphql"),
        _ => false,
    }
}

fn parse_methods(value: &Value) -> Vec<MergeMethod> {
    [
        ("squashMergeAllowed", MergeMethod::Squash),
        ("mergeCommitAllowed", MergeMethod::Merge),
        ("rebaseMergeAllowed", MergeMethod::Rebase),
    ]
    .into_iter()
    .filter(|(key, _)| value[*key].as_bool() == Some(true))
    .map(|(_, method)| method)
    .collect()
}

#[cfg(test)]
#[path = "cli_tests.rs"]
mod tests;
