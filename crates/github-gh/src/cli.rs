// implements: github-reads
//! `gh` itself: running it, reading what it answers, and observing a pull request with it.
use alondra_core::clock;
use alondra_domain_model::{MergeMethod, MergeVerdict, PullRequest, ProviderLocator, ProviderPrKey};
use alondra_engine_ports::github::{Closed, GhFailure, HttpAnswer, Located, Observed, ObservedMany, PrObserver, ReadIdentity, address, identity, pr_facts, pr_url};
use alondra_engine_ports::github_limit::{Budget, GithubCalls, GithubPause, Origin, RateLimit, current_origin};
use alondra_engine_ports::github_reads::{Changes, Memo, Moment, Reuse};
use serde_json::Value;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

/// How long a delivery waits for GitHub to name one branch's open PR.
const BRANCH_PR_LIMIT: Duration = Duration::from_secs(3);

/// Finds a pull request by its node id, wherever its repository lives now.
const RELOCATE_QUERY: &str = "query($id:ID!){node(id:$id){... on PullRequest{fullDatabaseId id url headRefName}}}";

/// GitHub through the Mac's `gh`, and a signed image link through a request without credentials.
#[derive(Clone)]
pub struct GhCli {
    program: PathBuf,
    pub(crate) branch_pr_limit: Duration,
    /// Whether a call waits for `gh` however long it asks to, as a test scripts a `gh` that only
    /// the Mac's load decides how fast it starts.
    unbounded: bool,
    pub(crate) web: std::sync::OnceLock<reqwest::Client>,
    /// Until when GitHub refuses this account's calls: shared by every `gh` of the daemon.
    pause: Arc<GithubPause>,
    /// Where each `gh` the daemon starts is counted, for the hourly line of the log.
    calls: Option<&'static GithubCalls>,
    /// Whether every `gh` carries the account's token, read once per host with `gh auth token`:
    /// none runs without one, so GitHub never counts a call against the anonymous limit.
    authenticated: bool,
    tokens: Arc<std::sync::Mutex<std::collections::HashMap<String, String>>>,
    /// What was read of each repository, kept until something changes in it.
    pub(crate) changes: Arc<Changes>,
    pub(crate) reads: Arc<Reads>,
}

/// What each part of the daemon asks of a pull request is read once and kept while the repository
/// does not change.
pub(crate) struct Reads {
    pub batches: Memo<(), crate::batch::Batch>,
    pub statuses: Memo<u64, alondra_engine_ports::github::Status>,
    pub drafts: Memo<u64, bool>,
    pub default_branches: Memo<(), String>,
    pub required: Memo<String, Vec<String>>,
    pub bypassable: Memo<String, Vec<String>>,
    pub reviews: Memo<String, Vec<crate::verdict::ReviewRuleset>>,
    pub rules: Memo<String, HttpAnswer>,
    pub permissions: Memo<(), bool>,
    /// The background reads GitHub answered with an error, each with when it may be asked again.
    pub failed: std::sync::Mutex<std::collections::HashMap<(String, String, Asked), Failed>>,
    /// The grouped read of each repository the background shares while it runs.
    pub sharing: std::sync::Mutex<std::collections::HashMap<(String, String), Shared>>,
    /// The ETag GitHub gave each conditional request last, by the path it asked.
    pub etags: std::sync::Mutex<std::collections::HashMap<String, String>>,
    /// What each listing and base branch said last, by the path it was asked at.
    pub seen: std::sync::Mutex<std::collections::HashMap<String, String>>,
    pub answers: Answers,
}

/// Whether each GitHub answers, and how many times it did again after a request it did not answer.
#[derive(Default)]
pub(crate) struct Answers(std::sync::Mutex<std::collections::HashMap<String, (bool, u64)>>);

impl Answers {
    pub fn again(&self, host: &str) -> u64 {
        let host = alondra_domain_model::normalize_pr_host(host);
        self.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).get(&host).map_or(0, |(_, again)| *again)
    }

    /// Takes in how a request to `host` ended. An error of GitHub's own servers is no answer; one that
    /// never left the Mac, held by a rate limit or for lack of a sign-in, says nothing.
    fn heard(&self, host: &str, asked: &Result<HttpAnswer, GhFailure>) {
        let answered = match asked {
            Ok(answer) => answer.status < 500,
            Err(GhFailure::TimedOut(_)) => false,
            Err(GhFailure::Exit(code, _)) if *code != Some(4) => false,
            Err(_) => return,
        };
        let mut hosts = self.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let (silent, again) = hosts.entry(host.to_owned()).or_default();
        if answered && *silent {
            *again += 1;
        }
        *silent = !answered;
    }
}

impl Reads {
    fn new(changes: &Arc<Changes>) -> Self {
        Self { batches: Memo::new(changes.clone()), statuses: Memo::new(changes.clone()), drafts: Memo::new(changes.clone()),
            default_branches: Memo::new(changes.clone()), required: Memo::new(changes.clone()), bypassable: Memo::new(changes.clone()),
            reviews: Memo::new(changes.clone()), permissions: Memo::new(changes.clone()),
            rules: Memo::new(changes.clone()), etags: Default::default(), seen: Default::default(), failed: Default::default(), sharing: Default::default(), answers: Default::default() }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Asked {
    PullRequests,
    Changes,
}

#[derive(Clone, Copy)]
pub(crate) struct Failed {
    times: u32,
    until: clock::Instant,
}

const FIRST_FAILED_WAIT: Duration = Duration::from_secs(60);
const LONGEST_FAILED_WAIT: Duration = Duration::from_secs(16 * 60);

/// The last grouped read the background made of one repository: what starts after `ended` asks anew.
pub(crate) type Shared = Arc<tokio::sync::Mutex<Option<(Moment, Moment, Result<crate::batch::Batch, GhFailure>)>>>;

fn read_key(host: &str, repository: &str, asked: Asked) -> (String, String, Asked) {
    let (host, repository) = alondra_engine_ports::github_reads::repository_key(host, repository);
    (host, repository, asked)
}

/// What was already read that may answer the work running now: the loops that follow pull requests
/// take whatever is current, a delivery only what was read since the node presented it, and a card
/// that needs GitHub's answer of this moment nothing.
fn reuse() -> Reuse {
    Reuse::since().unwrap_or(match current_origin() {
        Origin::Watcher | Origin::Details | Origin::Merger | Origin::Verdicts | Origin::Signal => Reuse::Any,
        _ => Reuse::Nothing,
    })
}

impl Default for GhCli {
    fn default() -> Self {
        Self::new()
    }
}

impl GhCli {
    pub fn new() -> Self {
        Self::daemon("gh".into())
    }
    /// The daemon's `gh` at `program`: GitHub's limit holds it with every other `gh` of the daemon,
    /// and each call counts toward the daemon's hourly line.
    pub fn daemon(program: PathBuf) -> Self {
        Self {
            pause: alondra_engine_ports::github_limit::daemon_pause(),
            calls: Some(alondra_engine_ports::github_limit::daemon_calls()),
            authenticated: true,
            ..Self::at(program)
        }
    }
    /// A `gh` at `program`, as a test scripts it, with a pause of its own.
    pub fn at(program: PathBuf) -> Self {
        let changes = Arc::new(Changes::default());
        Self { program, branch_pr_limit: BRANCH_PR_LIMIT, unbounded: false, web: std::sync::OnceLock::new(), pause: Default::default(), calls: None,
            authenticated: false, tokens: Default::default(), reads: Arc::new(Reads::new(&changes)), changes }
    }
    #[cfg(test)]
    pub(crate) fn pause_for_test(&self, limit: RateLimit, budget: Budget) {
        self.pause.refused(limit, budget);
    }
    /// A `gh` no call gives up on: a test of what `gh` answers never races the time the Mac takes to
    /// start it. A test of the limits itself keeps the `gh` of [`GhCli::at`].
    pub fn without_limits(mut self) -> Self {
        self.unbounded = true;
        self
    }
    /// A `gh` that carries the account's token on every call, as the daemon's does.
    pub fn authenticated(mut self) -> Self {
        self.authenticated = true;
        self
    }
    /// Counts each `gh` it starts in `calls`, as the daemon's `gh` counts them for the hourly line.
    pub fn counted_in(mut self, calls: &'static GithubCalls) -> Self {
        self.calls = Some(calls);
        self
    }
    pub fn program(&self) -> &std::path::Path {
        &self.program
    }
    /// The call just made was answered 304, which GitHub does not charge.
    pub(crate) fn not_modified(&self) {
        if let Some(calls) = self.calls {
            calls.not_modified();
        }
    }
    /// The limit GitHub holds the reads of pull requests back for, while it lasts.
    pub fn paused(&self) -> Option<RateLimit> {
        self.pause.current()
    }
    /// The limit GitHub holds the calls of `budget` back for, while it lasts.
    pub fn holding(&self, budget: Budget) -> Option<RateLimit> {
        self.pause.holding(budget)
    }

    /// The pull requests `numbers` of one repository and its merge settings, in one GraphQL call,
    /// unless every one of them was read already and nothing changed in the repository since. A
    /// delivery asks again when that read does not settle whether they merge. The parts of the
    /// background that need it at the same moment share one call.
    pub async fn read_prs(&self, host: &str, repository: &str, numbers: &[u64]) -> Result<crate::batch::Batch, GhFailure> {
        let reuse = reuse();
        if let Some(read) = self.known_prs(host, repository, numbers, reuse) {
            return Ok(read);
        }
        if !current_origin().background() {
            return self.ask_prs(host, repository, numbers).await;
        }
        let arrived = Moment::now();
        let sharing = {
            let key = alondra_engine_ports::github_reads::repository_key(host, repository);
            self.reads.sharing.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).entry(key).or_default().clone()
        };
        let mut shared = sharing.lock().await;
        if let Some((began, ended, read)) = &*shared
            && *ended > arrived
            && match reuse { Reuse::Any => true, Reuse::After(moment) => *began > moment, Reuse::Nothing => false }
        {
            match read {
                Ok(read) => if let Some(read) = read.of(numbers) { return Ok(read) },
                Err(failure) => return Err(failure.clone()),
            }
        }
        if let Some(read) = self.known_prs(host, repository, numbers, reuse) {
            return Ok(read);
        }
        self.waiting_out(host, repository, Asked::PullRequests)?;
        let began = Moment::now();
        let read = self.ask_prs(host, repository, numbers).await;
        *shared = Some((began, Moment::now(), read.clone()));
        read
    }

    fn known_prs(&self, host: &str, repository: &str, numbers: &[u64], reuse: Reuse) -> Option<crate::batch::Batch> {
        let known = self.reads.batches.recall(host, repository, &(), reuse)?.of(numbers)?;
        (reuse == Reuse::Any || known.settled()).then_some(known)
    }

    async fn ask_prs(&self, host: &str, repository: &str, numbers: &[u64]) -> Result<crate::batch::Batch, GhFailure> {
        let mut wanted = numbers.to_vec();
        if let Some(last) = self.reads.batches.latest(host, repository, &()) {
            for number in last.open() {
                if !wanted.contains(&number) {
                    wanted.push(number);
                }
            }
        }
        let began = self.reads.batches.begin(host, repository);
        let batch = self.read_prs_now(host, repository, &wanted).await?;
        self.reads.batches.keep(host, repository, began, (), batch.clone());
        batch.of(numbers).ok_or_else(|| GhFailure::Unreadable(format!("GitHub did not report every pull request of {repository}")))
    }

    /// A background read GitHub answered with an error waits 1, 2, 4, 8 and then 16 minutes before
    /// it is asked again; until then it is not asked at all.
    pub(crate) fn waiting_out(&self, host: &str, repository: &str, asked: Asked) -> Result<(), GhFailure> {
        let failed = self.reads.failed.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        match failed.get(&read_key(host, repository, asked)) {
            Some(failed) if current_origin().background() && clock::instant() < failed.until =>
                Err(GhFailure::Postponed(format!("GitHub answered {repository} with an error: it is asked again later"))),
            _ => Ok(()),
        }
    }

    /// GitHub answered a read of `repository`, with an error or not.
    pub(crate) fn answered(&self, host: &str, repository: &str, asked: Asked, error: bool) {
        let mut failed = self.reads.failed.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if !error {
            failed.remove(&read_key(host, repository, asked));
            if asked == Asked::PullRequests {
                failed.remove(&read_key(host, repository, Asked::Changes));
            }
            return;
        }
        if !current_origin().background() {
            return;
        }
        let failed = failed.entry(read_key(host, repository, asked)).or_insert(Failed { times: 0, until: clock::instant() });
        failed.times += 1;
        failed.until = clock::instant() + FIRST_FAILED_WAIT.saturating_mul(2u32.saturating_pow(failed.times - 1)).min(LONGEST_FAILED_WAIT);
    }

    /// What the current grouped read of `repository` says of the repository, when the work running
    /// may be answered from what was read.
    pub(crate) fn read_repository(&self, host: &str, repository: &str) -> Option<Value> {
        self.reads.batches.recall(host, repository, &(), reuse()).map(|read| read.repository)
    }

    /// The same of pull request `number`, when that read holds it.
    pub(crate) fn read_pull_request(&self, host: &str, repository: &str, number: u64) -> Option<Value> {
        self.reads.batches.recall(host, repository, &(), reuse())?.of(&[number])?.prs.pop()?.1.ok()
    }

    /// A branch rule of `repository` at `path`. Rules rarely change, so once something did change
    /// they are asked with the ETag of the last answer: unchanged ones cost no rate limit.
    pub(crate) async fn rule(&self, host: &str, repository: &str, path: &str) -> Result<HttpAnswer, GhFailure> {
        let host = alondra_domain_model::normalize_pr_host(host);
        let key = path.to_owned();
        if let Some(answer) = self.reads.rules.recall(&host, repository, &key, reuse()) {
            return Ok(answer);
        }
        let began = self.reads.rules.begin(&host, repository);
        let known = self.reads.rules.latest(&host, repository, &key).and_then(|answer| Some((answer.headers.get("etag")?.clone(), answer)));
        let header = known.as_ref().map(|(etag, _)| format!("If-None-Match: {etag}"));
        let mut args = vec!["--hostname", host.as_str()];
        if let Some(header) = &header {
            args.extend(["-H", header.as_str()]);
        }
        args.push(path);
        let mut answer = self.api(&args, Duration::from_secs(30)).await?;
        if answer.status == 304 && let Some((_, last)) = known {
            self.not_modified();
            answer = last;
        }
        if answer.success() || matches!(answer.status, 403 | 404) {
            self.reads.rules.keep(&host, repository, began, key, answer.clone());
        }
        Ok(answer)
    }

    async fn read_prs_now(&self, host: &str, repository: &str, numbers: &[u64]) -> Result<crate::batch::Batch, GhFailure> {
        let (owner, name) = repository.split_once('/')
            .ok_or_else(|| GhFailure::Unreadable(format!("{repository} is not owner/name")))?;
        let host = alondra_domain_model::normalize_pr_host(host);
        let (query, owner, name) = (format!("query={}", crate::batch::query(numbers)), format!("owner={owner}"), format!("name={name}"));
        let answer = self.api(&["graphql", "--hostname", &host, "-f", &query, "-f", &owner, "-f", &name], Duration::from_secs(30)).await;
        if let Some(calls) = self.calls {
            calls.about(repository, numbers);
        }
        let answer = answer?;
        self.answered(&host, repository, Asked::PullRequests, !answer.success());
        crate::batch::read(&answer, numbers)
    }

    /// What `read` answers, kept while nothing changes in the repository, when the work running
    /// may be answered from what was read. A delivery always runs `read`: its answer may come from an
    /// older one, and only the grouped reads and the rules it takes from say when they were asked.
    pub(crate) async fn remembered<K: Ord + Clone, V: Clone>(&self, memo: &Memo<K, V>, host: &str, repository: &str, key: K,
        read: impl std::future::Future<Output = Result<V, GhFailure>>) -> Result<V, GhFailure> {
        let reuse = if reuse() == Reuse::Any { Reuse::Any } else { Reuse::Nothing };
        memo.get_or_read(host, repository, key, reuse, read).await
    }
}

impl PrObserver for GhCli {
    fn default_branch_of<'a>(&'a self, host: &'a str, repository: &'a str) -> alondra_engine_ports::github::Pending<'a, String> {
        Box::pin(self.remembered(&self.reads.default_branches, host, repository, (), async move {
            if let Some(name) = self.read_repository(host, repository).and_then(|read| read["defaultBranchRef"]["name"].as_str().map(str::to_owned)) {
                return Ok(name);
            }
            let url = format!("https://{}/{repository}", alondra_domain_model::normalize_pr_host(host));
            let out = self.run(&["repo", "view", &url, "--json", "defaultBranchRef"], None, Duration::from_secs(30)).await?;
            let value: Value = serde_json::from_slice(&out).map_err(GhFailure::unreadable)?;
            value["defaultBranchRef"]["name"].as_str().filter(|name| !name.is_empty()).map(str::to_owned)
                .ok_or_else(|| GhFailure::Unreadable("GitHub did not provide the repository's default branch".into()))
        }))
    }

    fn observe<'a>(&'a self, host: &'a str, repository: &'a str, number: u64) -> Observed<'a> {
        Box::pin(async move {
            let read = self.observe_many(host, repository, std::slice::from_ref(&number)).await?;
            read.into_iter().next().map(|(_, facts)| facts)
                .unwrap_or_else(|| Err(GhFailure::Unreadable(format!("GitHub did not report {repository}#{number}"))))
        })
    }
    fn observe_many<'a>(&'a self, host: &'a str, repository: &'a str, numbers: &'a [u64]) -> ObservedMany<'a> {
        Box::pin(async move {
            let batch = self.read_prs(host, repository, numbers).await?;
            let methods = parse_methods(&batch.repository);
            Ok(batch.prs.into_iter().map(|(number, pr)| {
                let facts = pr.and_then(|value| pr_facts(&value).map_err(GhFailure::Unreadable))
                    .map(|mut facts| {
                        facts.allowed_methods = methods.clone();
                        facts
                    });
                (number, facts)
            }).collect())
        })
    }
    fn limited(&self) -> Option<RateLimit> {
        self.paused()
    }
    fn verdict_of<'a>(&'a self, pr: &'a PullRequest) -> alondra_engine_ports::github::Pending<'a, MergeVerdict> {
        alondra_engine_ports::github::PrMerger::verdict(self, pr)
    }
    /// `gh pr close` cannot check which pull request it closes, so the key is the one the
    /// observer read at this address just before, in the same round.
    fn close<'a>(&'a self, host: &'a str, repository: &'a str, number: u64, _expected: &'a ProviderPrKey, comment: &'a str) -> Closed<'a> {
        Box::pin(async move {
            let url = pr_url(host, repository, number);
            let closed = self.run(&["pr", "close", &url, "--comment", comment], None, Duration::from_secs(30)).await.map(drop);
            self.changes.bump(host, repository);
            closed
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
            None => GhFailure::Unreadable(value["errors"][0]["message"].as_str().unwrap_or("GitHub did not answer which pull request it is").to_owned()),
        });
    }
    identity(node).ok_or_else(|| GhFailure::Unreadable("GitHub's node is not a pull request".into()))
}

impl GhCli {
    pub async fn run(&self, args: &[&str], dir: Option<&std::path::Path>, limit: Duration) -> Result<Vec<u8>, GhFailure> {
        let output = self.output(args, dir, limit).await?;
        if output.status.success() {
            return Ok(output.stdout);
        }
        if output.status.code() == Some(4) {
            self.forget_token(args);
        }
        Err(self.failed(args, &output))
    }

    /// A `gh` that failed: GitHub's rate limit when its words say so, holding every call when it
    /// gave a time; otherwise the exit as it was.
    fn failed(&self, args: &[&str], output: &std::process::Output) -> GhFailure {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        match RateLimit::from_text(&stderr) {
            Some(limit) => GhFailure::RateLimited(self.pause.refused(limit, Budget::of_command(args))),
            None => GhFailure::Exit(output.status.code(), stderr),
        }
    }

    /// One `gh api` call with `--include`: GitHub's HTTP status, headers and body, whatever the status.
    /// A failure is `gh` failing before GitHub answered, or GitHub refusing it for a rate limit,
    /// which holds every call until the time GitHub gave.
    pub async fn api(&self, args: &[&str], limit: Duration) -> Result<HttpAnswer, GhFailure> {
        let asked = self.call_api(args, limit).await;
        self.reads.answers.heard(&host_of(args), &asked);
        asked
    }

    async fn call_api(&self, args: &[&str], limit: Duration) -> Result<HttpAnswer, GhFailure> {
        let args: Vec<&str> = ["api", "--include"].into_iter().chain(args.iter().copied()).collect();
        let budget = Budget::of_command(&args);
        let output = self.output(&args, None, limit).await?;
        let Some(answer) = HttpAnswer::parse(&output.stdout) else {
            return Err(if output.status.success() { GhFailure::Unreadable("gh api answered without an HTTP status".into()) } else { self.failed(&args, &output) });
        };
        if answer.status == 401 {
            self.forget_token(&args);
        }
        match answer.rate_limit() {
            Some(limit) => Err(GhFailure::RateLimited(self.pause.refused(limit, budget))),
            None => {
                if let Some(spent) = RateLimit::spent(&answer) {
                    self.pause.refused(spent, budget);
                }
                Ok(answer)
            }
        }
    }

    async fn within<F: std::future::Future>(&self, limit: Duration, call: F) -> Result<F::Output, clock::Elapsed> {
        if self.unbounded {
            return Ok(call.await);
        }
        clock::timeout(limit, call).await
    }

    /// Lets one `gh` with `args` start: refused while GitHub's limit holds a budget it spends, and
    /// counted for the hourly line when it may.
    pub(crate) fn starting(&self, args: &[&str]) -> Result<(), GhFailure> {
        let held = Budget::spent_by(args).into_iter().filter_map(|budget| self.pause.holding(budget)).max_by_key(|limit| limit.resumes);
        self.pause.called(current_origin(), held.as_ref());
        if let Some(limit) = held {
            return Err(GhFailure::RateLimited(limit));
        }
        if let Some(calls) = self.calls {
            calls.count();
            for (repository, number) in args.iter().filter_map(|arg| pull_of(arg)) {
                calls.about(&repository, &[number]);
            }
        }
        Ok(())
    }

    async fn output(&self, args: &[&str], dir: Option<&std::path::Path>, limit: Duration) -> Result<std::process::Output, GhFailure> {
        let _turn = self.pause.turn(current_origin(), &Budget::spent_by(args)).await;
        self.starting(args)?;
        let mut command = alondra_foundation::outside::AsyncCommand::new(&self.program);
        command.args(args).kill_on_drop(true);
        if self.authenticated && args.first() != Some(&"auth") {
            let host = host_of(args);
            let token = self.token(&host, limit).await?;
            command.env(if host == "github.com" { "GH_TOKEN" } else { "GH_ENTERPRISE_TOKEN" }, token);
        }
        if let Some(dir) = dir {
            command.current_dir(dir);
        }
        match self.within(limit, clock::real_time(command.output())).await {
            Ok(Ok(output)) => Ok(output),
            Ok(Err(error)) => Err(GhFailure::Launch(error.kind(), error.to_string())),
            Err(_) => Err(GhFailure::TimedOut(format!("gh {} did not finish within {} s", args.first().copied().unwrap_or_default(), limit.as_secs()))),
        }
    }

    /// The token `gh` holds for `host`; a host `gh` has no sign-in for fails as signed out, never
    /// as a call without credentials.
    async fn token(&self, host: &str, limit: Duration) -> Result<String, GhFailure> {
        if let Some(token) = self.tokens.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).get(host) {
            return Ok(token.clone());
        }
        let mut command = alondra_foundation::outside::AsyncCommand::new(&self.program);
        command.args(["auth", "token", "--hostname", host]).kill_on_drop(true);
        let signed_out = || GhFailure::Exit(Some(4), format!("gh has no sign-in for {host}"));
        let output = match self.within(limit, clock::real_time(command.output())).await {
            Ok(Ok(output)) => output,
            Ok(Err(error)) => return Err(GhFailure::Launch(error.kind(), error.to_string())),
            Err(_) => return Err(GhFailure::TimedOut(format!("gh auth token did not finish within {} s", limit.as_secs()))),
        };
        let token = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        if !output.status.success() || token.is_empty() {
            return Err(signed_out());
        }
        self.tokens.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).insert(host.to_owned(), token.clone());
        Ok(token)
    }

    fn forget_token(&self, args: &[&str]) {
        self.tokens.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).remove(&host_of(args));
    }

    /// `close` after a read of the address answered with `expected`: the card's close.
    pub async fn close_checked(&self, host: &str, repository: &str, number: u64, expected: &ProviderPrKey, comment: &str) -> Result<(), GhFailure> {
        alondra_engine_ports::github::close_checked(self, host, repository, number, expected, comment).await
    }

    /// The open PR GitHub has for the branch checked out in `dir`, as host, `owner/repo` and number.
    pub async fn branch_pr_within(&self, dir: &std::path::Path, limit: Duration) -> Option<(String, String, u64)> {
        let out = self.run(&["pr", "view", "--json", "url,state"], Some(dir), limit).await.ok()?;
        let value: Value = serde_json::from_slice(&out).ok()?;
        if value["state"].as_str() != Some("OPEN") {
            return None;
        }
        address(value["url"].as_str()?)
    }
}


/// The host a `gh` call is for: its `--hostname`, the host of a pull request address it names, or github.com.
fn host_of(args: &[&str]) -> String {
    let named = args.windows(2).find(|pair| pair[0] == "--hostname").map(|pair| pair[1]);
    let address = args.iter().find_map(|arg| arg.strip_prefix("https://")?.split('/').next());
    alondra_domain_model::normalize_pr_host(named.or(address).unwrap_or("github.com"))
}

/// The repository and number of a pull request's address, `https://host/owner/repo/pull/7`.
fn pull_of(arg: &str) -> Option<(String, u64)> {
    let path = arg.strip_prefix("https://")?.split_once('/')?.1;
    let (repository, number) = path.split_once("/pull/")?;
    Some((repository.to_owned(), number.parse().ok()?))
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
