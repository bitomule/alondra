// implements: github-reads
//! GitHub's rate limits (docs.github.com, "Rate limits for the REST API" and "Rate limits and
//! query limits for the GraphQL API"): which answers are a limit, until when GitHub refuses, and
//! the pause every call of the daemon keeps until then. The time comes from the refused answer
//! itself, never from GitHub's rate limit endpoint, which can report another counter than the one
//! that refused.
use alondra_foundation::{Millis, clock, locks::Poisonable as _};
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;
use tokio::sync::{OwnedSemaphorePermit, Semaphore, watch};

use crate::github::HttpAnswer;

/// The account's hourly budget, or the secondary limits on bursts, which GitHub counts down nowhere.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LimitKind {
    Primary,
    Secondary,
}

/// GitHub's separate hourly budgets, as `X-Ratelimit-Resource` names them: a primary limit spends
/// one of them and holds only its calls.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Budget {
    Rest,
    Graphql,
    Search,
    Other,
}

impl Budget {
    /// The budget `X-Ratelimit-Resource` names.
    pub fn named(resource: &str) -> Self {
        match resource.trim() {
            "core" => Self::Rest,
            "graphql" => Self::Graphql,
            "search" | "code_search" => Self::Search,
            _ => Self::Other,
        }
    }

    /// The budget a `gh` command with `args` spends: `gh api graphql` and the commands on pull
    /// requests, repositories and issues are GraphQL, `gh api` on a REST path is REST.
    pub fn of_command(args: &[&str]) -> Self {
        match args.first().copied() {
            Some("api") if args.contains(&"graphql") => Self::Graphql,
            Some("api") => Self::Rest,
            Some("search") => Self::Search,
            _ => Self::Graphql,
        }
    }

    /// Every budget a `gh` command with `args` spends: `gh pr diff` finds the pull request through
    /// GraphQL and reads its diff from the REST pulls endpoint, so either one held holds it.
    pub fn spent_by(args: &[&str]) -> Vec<Self> {
        match args {
            ["pr", "diff", ..] => vec![Self::Graphql, Self::Rest],
            _ => vec![Self::of_command(args)],
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Rest => "REST",
            Self::Graphql => "GraphQL",
            Self::Search => "search",
            Self::Other => "other",
        }
    }
}

/// A refusal for a rate limit, and when GitHub lets calls through again, when it said so.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RateLimit {
    pub kind: LimitKind,
    pub resumes: Option<Millis>,
    pub message: String,
    /// The budget GitHub named for a primary limit; `None` when the answer did not say.
    pub budget: Option<Budget>,
}

impl RateLimit {
    /// The primary limit with no time, as a test or a `gh` without headers reports it.
    pub fn primary(message: impl Into<String>) -> Self {
        Self { kind: LimitKind::Primary, resumes: None, message: message.into(), budget: None }
    }

    /// What `gh` writes when GitHub refused for a limit and `gh` kept the headers to itself.
    pub fn from_text(text: &str) -> Option<Self> {
        let lower = text.to_ascii_lowercase();
        let kind = match (lower.contains("secondary rate limit"), lower.contains("api rate limit")) {
            (true, _) => LimitKind::Secondary,
            (false, true) => LimitKind::Primary,
            (false, false) => return None,
        };
        Some(Self { kind, resumes: None, message: text.trim().to_owned(), budget: None })
    }

    /// Which limit refused `answer` and when calls resume. A refusal carries no data: GitHub's
    /// GraphQL answers its spent budget with HTTP 200, no requests left and an error, REST with a
    /// 403 or 429. The wait is counted from GitHub's own `Date`, so a Mac clock that is off does
    /// not move it.
    pub fn of(answer: &HttpAnswer) -> Option<Self> {
        let body = serde_json::from_slice::<Value>(&answer.body).unwrap_or_default();
        let errors = body["errors"].as_array().filter(|errors| !errors.is_empty());
        let typed = errors.into_iter().flatten().find(|error| error["type"].as_str() == Some("RATE_LIMITED"));
        let message = typed.or(errors.and_then(|errors| errors.first()))
            .and_then(|error| error["message"].as_str())
            .or_else(|| body["message"].as_str())
            .unwrap_or_default();
        let header = |name: &str| answer.headers.get(name).map(String::as_str);
        let exhausted = header("x-ratelimit-remaining").map(str::trim) == Some("0");
        let retry_after = header("retry-after").and_then(|seconds| seconds.trim().parse::<u64>().ok()).map(Duration::from_secs);
        let secondary = Self::from_text(message).is_some_and(|limit| limit.kind == LimitKind::Secondary);
        let no_data = !answer.success() || (errors.is_some() && body["data"].as_object().is_none_or(|data| data.values().all(Value::is_null)));
        let refused = typed.is_some() || answer.status == 429
            || (no_data && exhausted)
            || (answer.status == 403 && (retry_after.is_some() || secondary));
        if !refused {
            return None;
        }
        let kind = if exhausted && !secondary { LimitKind::Primary } else { LimitKind::Secondary };
        let now = header("date").and_then(http_date).unwrap_or_else(clock::system_time);
        let reset = header("x-ratelimit-reset").and_then(|epoch| epoch.trim().parse::<u64>().ok())
            .filter(|_| kind == LimitKind::Primary)
            .map(|epoch| (std::time::UNIX_EPOCH + Duration::from_secs(epoch)).duration_since(now).unwrap_or_default());
        let wait = match (reset, retry_after) {
            (Some(reset), Some(after)) => Some(reset.max(after)),
            (reset, after) => reset.or(after),
        };
        let message = if message.is_empty() { format!("HTTP {}", answer.status) } else { message.to_owned() };
        let budget = header("x-ratelimit-resource").map(Budget::named);
        Some(Self { kind, resumes: wait.map(|wait| clock::now_millis() + wait.as_millis() as Millis), message, budget })
    }

    /// The answer that worked with the last call of its budget: GitHub would refuse the next one
    /// until the reset it names, so it holds that budget as a primary limit does.
    pub fn spent(answer: &HttpAnswer) -> Option<Self> {
        let header = |name: &str| answer.headers.get(name).map(|value| value.trim());
        if header("x-ratelimit-remaining") != Some("0") {
            return None;
        }
        let reset = header("x-ratelimit-reset")?.parse::<u64>().ok()?;
        let now = header("date").and_then(http_date).unwrap_or_else(clock::system_time);
        let wait = (std::time::UNIX_EPOCH + Duration::from_secs(reset)).duration_since(now).ok()?;
        Some(Self { kind: LimitKind::Primary, resumes: Some(clock::now_millis() + wait.as_millis() as Millis),
            message: "no calls left until the reset".to_owned(), budget: header("x-ratelimit-resource").map(Budget::named) })
    }

    /// The time of day, in UTC, GitHub lets the calls `limit` holds through again.
    pub fn resumes_utc(&self) -> Option<String> {
        let seconds = self.resumes?.div_euclid(1000).rem_euclid(86_400);
        Some(format!("{:02}:{:02}:{:02} UTC", seconds / 3600, seconds % 3600 / 60, seconds % 60))
    }

    /// How long until GitHub lets calls through again, while it has not.
    pub fn left(&self) -> Option<Duration> {
        let left = self.resumes? - clock::now_millis();
        (left > 0).then(|| Duration::from_millis(left as u64))
    }
}

impl std::fmt::Display for RateLimit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let kind = match self.kind {
            LimitKind::Primary => "rate limit",
            LimitKind::Secondary => "secondary rate limit",
        };
        match self.left() {
            Some(left) => write!(f, "{} (GitHub's {kind}; calls resume in {} s)", self.message, left.as_secs()),
            None => write!(f, "{} (GitHub's {kind})", self.message),
        }
    }
}

/// How GitHub asks to wait out a limit that names no time: at least a minute, longer each time it
/// repeats (docs.github.com, "Handle rate limit errors appropriately").
const UNTIMED_FIRST_WAIT: Duration = Duration::from_secs(60);
const UNTIMED_LONGEST_WAIT: Duration = Duration::from_secs(16 * 60);

/// What one refusal holds: the calls of one budget for a primary limit, every call for a
/// secondary one, which GitHub shares between its budgets.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Hold {
    Every,
    Budget(Budget),
}

/// Until when GitHub refuses this account's calls, as the refusals said. The daemon shares one
/// account with GitHub, so a refusal holds the calls of every part of the daemon that spend what
/// it held.
#[derive(Default)]
pub struct GithubPause(Mutex<Held>, Turns);

/// Who reads GitHub next: the background one call at a time, and behind what the user waits for.
pub struct Turns {
    background: Arc<Semaphore>,
    waiting: watch::Sender<Waiting>,
}

/// The calls the user waits for: those running, and until when the background leaves the first
/// turn after a rate limit to one the limit refused.
#[derive(Clone, Copy, Default)]
struct Waiting {
    running: u32,
    owed_until: Option<Millis>,
}

impl Default for Turns {
    fn default() -> Self {
        Self { background: Arc::new(Semaphore::new(1)), waiting: watch::Sender::new(Waiting::default()) }
    }
}

/// How long after a limit ends the background waits for the call the limit refused the user.
const OWED_AFTER_LIMIT: Duration = Duration::from_secs(5);

/// One call's turn, held while its `gh` runs.
pub struct Turn<'a> {
    _background: Option<OwnedSemaphorePermit>,
    urgent: Option<&'a Turns>,
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        if let Some(turns) = self.urgent {
            turns.waiting.send_modify(|waiting| waiting.running -= 1);
        }
    }
}

impl Turns {
    async fn take(&self, origin: Origin, held: bool) -> Turn<'_> {
        if origin.urgent() {
            self.waiting.send_modify(|waiting| waiting.running += 1);
            return Turn { _background: None, urgent: Some(self) };
        }
        if !origin.background() {
            return Turn { _background: None, urgent: None };
        }
        let permit = self.background.clone().acquire_owned().await.ok();
        let mut waiting = self.waiting.subscribe();
        loop {
            let now = *waiting.borrow_and_update();
            let owed = now.owed_until.map(|until| until - clock::now_millis()).filter(|left| *left > 0 && !held);
            match owed {
                None if now.running == 0 => break,
                None => { if waiting.changed().await.is_err() { break } }
                Some(left) => tokio::select! {
                    changed = waiting.changed() => { if changed.is_err() { break } }
                    () = clock::sleep(Duration::from_millis(left as u64)) => {}
                },
            }
        }
        Turn { _background: permit, urgent: None }
    }
}

#[derive(Default)]
struct Held {
    until: BTreeMap<Hold, RateLimit>,
    untimed: BTreeMap<Hold, Untimed>,
}

/// The refusals of one hold that named no time, and the wait the last one started.
#[derive(Clone, Copy, Default)]
struct Untimed {
    refusals: u32,
    ends: Millis,
    wait: Millis,
}

impl GithubPause {
    /// The limit the reads of pull requests wait for, while it lasts: they spend the GraphQL budget.
    pub fn current(&self) -> Option<RateLimit> {
        self.holding(Budget::Graphql)
    }

    /// The limit a call of `budget` waits for, while it lasts: the later of a secondary limit and
    /// a primary limit of that budget.
    pub fn holding(&self, budget: Budget) -> Option<RateLimit> {
        let mut held = self.held();
        held.until.retain(|_, limit| limit.left().is_some());
        [Hold::Every, Hold::Budget(budget)].iter().filter_map(|hold| held.until.get(hold))
            .max_by_key(|limit| limit.resumes).cloned()
    }

    /// The turn of one call of `origin` that spends `budgets`.
    pub async fn turn(&self, origin: Origin, budgets: &[Budget]) -> Turn<'_> {
        self.1.take(origin, budgets.iter().any(|budget| self.holding(*budget).is_some())).await
    }

    /// A call of `origin` starts, or is refused by `limit`: after a limit, the call the user waits
    /// for goes first.
    pub fn called(&self, origin: Origin, limit: Option<&RateLimit>) {
        if !origin.urgent() {
            return;
        }
        let owed_until = limit.and_then(|limit| limit.resumes).map(|resumes| resumes + OWED_AFTER_LIMIT.as_millis() as Millis);
        self.1.waiting.send_modify(|waiting| waiting.owed_until = owed_until);
    }

    /// A refusal that names when calls resume holds the calls it spent until then: those of its
    /// budget for a primary limit, every call for a secondary one. One that does not, a secondary
    /// limit or one `gh` reports only in words, waits GitHub's minute, doubled each time it comes
    /// back while GitHub has not gone a whole wait without refusing, at most sixteen. `budget` is the one the refused call spends, for a refusal that does
    /// not name it.
    pub fn refused(&self, mut limit: RateLimit, budget: Budget) -> RateLimit {
        let mut held = self.held();
        let hold = match limit.kind {
            LimitKind::Secondary => Hold::Every,
            LimitKind::Primary => Hold::Budget(*limit.budget.get_or_insert(budget)),
        };
        let gave_a_time = limit.resumes.is_some();
        if !gave_a_time {
            let now = clock::now_millis();
            let untimed = held.untimed.entry(hold).or_default();
            if now < untimed.ends {
                limit.resumes = Some(untimed.ends);
            } else {
                if now - untimed.ends > untimed.wait {
                    untimed.refusals = 0;
                }
                untimed.refusals += 1;
                let wait = UNTIMED_FIRST_WAIT.saturating_mul(2u32.saturating_pow(untimed.refusals - 1)).min(UNTIMED_LONGEST_WAIT);
                *untimed = Untimed { ends: now + wait.as_millis() as Millis, wait: wait.as_millis() as Millis, ..*untimed };
                limit.resumes = Some(untimed.ends);
            }
        }
        if held.until.get(&hold).is_none_or(|until| until.resumes < limit.resumes) {
            alondra_foundation::log!("GitHub refused a call for its {}: no {} call to GitHub for {} s, {} ({})",
                if limit.kind == LimitKind::Primary { "rate limit" } else { "secondary rate limit" },
                match hold { Hold::Every => "REST, GraphQL or search", Hold::Budget(budget) => budget.name() },
                limit.left().unwrap_or_default().as_secs(),
                if gave_a_time { "until the time it gave" } else { "as it gave no time" }, limit.message);
            held.until.insert(hold, limit.clone());
        }
        limit
    }

    /// Recovers after a panic: every holder changes the pause in one assignment.
    fn held(&self) -> std::sync::MutexGuard<'_, Held> {
        self.0.lock_or_recover("GitHub's rate-limit pause")
    }
}

/// An HTTP `date` (`Tue, 01 Dec 2026 15:18:11 GMT`, RFC 9110 IMF-fixdate).
fn http_date(text: &str) -> Option<std::time::SystemTime> {
    let mut parts = text.split_whitespace().skip(1);
    let day: i64 = parts.next()?.parse().ok()?;
    let month_name = parts.next()?;
    let month = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"]
        .iter().position(|name| *name == month_name)? as i64 + 1;
    let year: i64 = parts.next()?.parse().ok()?;
    let mut time = parts.next()?.split(':').map(|part| part.parse::<i64>().ok());
    let (hour, minute, second) = (time.next()??, time.next()??, time.next()??);
    let (y, m) = if month <= 2 { (year - 1, month + 9) } else { (year, month - 3) };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * m + 2) / 5 + day - 1;
    let days = era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468;
    let seconds = days * 86_400 + hour * 3600 + minute * 60 + second;
    Some(std::time::UNIX_EPOCH + Duration::from_secs(u64::try_from(seconds).ok()?))
}

/// The time on the Mac's clock the calls resume at, for the line the apps show while `limit`, a
/// limit that still holds the calls, lasts.
pub fn resumes_at(limit: Option<RateLimit>, now: Millis, spanish: bool) -> Option<String> {
    Some(crate::usage::clock_text(limit?.resumes?, now, spanish))
}

/// The daemon runs every `gh` with the Mac's one account, so its calls share one pause.
static DAEMON_PAUSE: LazyLock<Arc<GithubPause>> = LazyLock::new(Default::default);

/// The pause every `gh` of the daemon keeps.
pub fn daemon_pause() -> Arc<GithubPause> {
    DAEMON_PAUSE.clone()
}

/// Which part of the daemon a call to GitHub is for, in the order the hourly line names them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Origin {
    Watcher,
    Details,
    Merger,
    Press,
    Verdicts,
    Signal,
    Deliveries,
    PushGate,
    Sizes,
    Sweep,
    Other,
}

impl Origin {
    pub fn name(self) -> &'static str {
        match self {
            Self::Watcher => "PR watcher",
            Self::Details => "PR details",
            Self::Merger => "merger",
            Self::Press => "presses",
            Self::Verdicts => "merge verdicts",
            Self::Signal => "change signal",
            Self::Deliveries => "deliveries",
            Self::PushGate => "push checks",
            Self::Sizes => "pull request sizes",
            Self::Sweep => "open PR sweep",
            Self::Other => "other",
        }
    }
}

impl Origin {
    /// What the user waits for: it goes ahead of the background.
    pub fn urgent(self) -> bool {
        matches!(self, Self::Press | Self::Merger)
    }

    /// What keeps screens up to date: it reads one call at a time.
    pub fn background(self) -> bool {
        matches!(self, Self::Watcher | Self::Details | Self::Verdicts | Self::Signal | Self::Sizes | Self::Sweep)
    }
}

tokio::task_local! {
    static ORIGIN: Origin;
}

/// The part of the daemon the current work counts its calls to GitHub for.
pub fn current_origin() -> Origin {
    ORIGIN.try_with(|origin| *origin).unwrap_or(Origin::Other)
}

/// Runs `work` with its calls to GitHub counted for `origin`.
pub fn counted_as<F: std::future::Future>(origin: Origin, work: F) -> impl std::future::Future<Output = F::Output> {
    ORIGIN.scope(origin, work)
}

/// The calls to GitHub of each part of the daemon, and how many named each pull request.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CallCount {
    pub by_origin: BTreeMap<Origin, u64>,
    pub by_pr: BTreeMap<(String, u64), u64>,
    /// Conditional requests GitHub answered 304: they cost no rate limit and are not in `by_origin`.
    pub not_modified: u64,
}

/// The calls to GitHub since the last time they were taken.
#[derive(Default)]
pub struct GithubCalls(Mutex<CallCount>);

impl GithubCalls {
    /// One more call, for the part of the daemon the current work runs for.
    pub fn count(&self) {
        *self.counts().by_origin.entry(current_origin()).or_default() += 1;
    }

    /// The call just counted was answered 304: GitHub did not charge it, so it moves out of the
    /// calls spent into those that cost nothing.
    pub fn not_modified(&self) {
        let mut counts = self.counts();
        if let Some(spent) = counts.by_origin.get_mut(&current_origin()) {
            *spent = spent.saturating_sub(1);
        }
        counts.not_modified += 1;
    }

    /// The call just counted names the pull requests `numbers` of `repository`.
    pub fn about(&self, repository: &str, numbers: &[u64]) {
        let mut counts = self.counts();
        for number in numbers {
            *counts.by_pr.entry((repository.to_owned(), *number)).or_default() += 1;
        }
    }

    /// The counts so far, starting again from none.
    pub fn take(&self) -> CallCount {
        std::mem::take(&mut *self.counts())
    }

    /// Recovers after a panic: every holder changes one count in one step.
    fn counts(&self) -> std::sync::MutexGuard<'_, CallCount> {
        self.0.lock_or_recover("the count of calls to GitHub")
    }
}

static DAEMON_CALLS: LazyLock<GithubCalls> = LazyLock::new(Default::default);

/// The count of every `gh` the daemon starts.
pub fn daemon_calls() -> &'static GithubCalls {
    &DAEMON_CALLS
}
