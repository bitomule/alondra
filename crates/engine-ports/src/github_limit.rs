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

use crate::github::HttpAnswer;

/// The account's hourly budget, or the secondary limits on bursts, which GitHub counts down nowhere.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LimitKind {
    Primary,
    Secondary,
}

/// A refusal for a rate limit, and when GitHub lets calls through again, when it said so.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RateLimit {
    pub kind: LimitKind,
    pub resumes: Option<Millis>,
    pub message: String,
}

impl RateLimit {
    /// The primary limit with no time, as a test or a `gh` without headers reports it.
    pub fn primary(message: impl Into<String>) -> Self {
        Self { kind: LimitKind::Primary, resumes: None, message: message.into() }
    }

    /// What `gh` writes when GitHub refused for a limit and `gh` kept the headers to itself.
    pub fn from_text(text: &str) -> Option<Self> {
        let lower = text.to_ascii_lowercase();
        let kind = match (lower.contains("secondary rate limit"), lower.contains("api rate limit")) {
            (true, _) => LimitKind::Secondary,
            (false, true) => LimitKind::Primary,
            (false, false) => return None,
        };
        Some(Self { kind, resumes: None, message: text.trim().to_owned() })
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
        Some(Self { kind, resumes: wait.map(|wait| clock::now_millis() + wait.as_millis() as Millis), message })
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

/// Until when GitHub refuses this account's calls, as the refusals said. The daemon shares one
/// account with GitHub, so one refusal holds every call.
#[derive(Default)]
pub struct GithubPause(Mutex<Held>);

#[derive(Default)]
struct Held {
    until: Option<RateLimit>,
    untimed_refusals: u32,
}

impl GithubPause {
    /// The limit every call waits for, while it lasts.
    pub fn current(&self) -> Option<RateLimit> {
        let mut held = self.held();
        match &held.until {
            Some(limit) if limit.left().is_some() => Some(limit.clone()),
            Some(_) => {
                held.until = None;
                None
            }
            None => None,
        }
    }

    /// A refusal that names when calls resume holds every call until then. One that does not, a
    /// secondary limit or one `gh` reports only in words, waits GitHub's minute, doubled each time
    /// it comes back, at most sixteen.
    pub fn refused(&self, mut limit: RateLimit) -> RateLimit {
        let mut held = self.held();
        if limit.kind == LimitKind::Secondary || limit.resumes.is_none() {
            held.untimed_refusals += 1;
        }
        let gave_a_time = limit.resumes.is_some();
        if !gave_a_time {
            let wait = UNTIMED_FIRST_WAIT.saturating_mul(2u32.saturating_pow(held.untimed_refusals - 1)).min(UNTIMED_LONGEST_WAIT);
            limit.resumes = Some(clock::now_millis() + wait.as_millis() as Millis);
        }
        if held.until.as_ref().is_none_or(|until| until.resumes < limit.resumes) {
            alondra_foundation::log!("GitHub refused a call for its {}: no call to GitHub for {} s, {} ({})",
                if limit.kind == LimitKind::Primary { "rate limit" } else { "secondary rate limit" },
                limit.left().unwrap_or_default().as_secs(),
                if gave_a_time { "until the time it gave" } else { "as it gave no time" }, limit.message);
            held.until = Some(limit.clone());
        }
        limit
    }

    /// GitHub answered a call: a later limit without a time starts again at a minute.
    pub fn answered(&self) {
        self.held().untimed_refusals = 0;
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
    Verdicts,
    Deliveries,
    Sweep,
    Other,
}

impl Origin {
    pub fn name(self) -> &'static str {
        match self {
            Self::Watcher => "PR watcher",
            Self::Details => "PR details",
            Self::Merger => "merger",
            Self::Verdicts => "merge verdicts",
            Self::Deliveries => "deliveries",
            Self::Sweep => "open PR sweep",
            Self::Other => "other",
        }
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
}

/// The calls to GitHub since the last time they were taken.
#[derive(Default)]
pub struct GithubCalls(Mutex<CallCount>);

impl GithubCalls {
    /// One more call, for the part of the daemon the current work runs for.
    pub fn count(&self) {
        *self.counts().by_origin.entry(current_origin()).or_default() += 1;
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
