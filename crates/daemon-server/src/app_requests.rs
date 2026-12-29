// implements: app-resend
//! What the daemon measures of every request an app makes: what it asked for (a view or an
//! action), which kind of app asked, the route it came over, how long the Mac took, how long it waited in the journal, how
//! many bytes went each way and, when the Mac refused it, the real reason. Every request ends in
//! one `app request:` line of the daemon's log, the Mac's side of the same request the app times
//! from its own, so a slow screen can be told apart from a slow network.
use alondra_core::clock;
use iroh::endpoint::Connection;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU16, AtomicU64, Ordering};
use std::time::Duration;

/// The way a request reached this Mac.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Route {
    /// The HTTP listener on the home network.
    HomeNetwork,
    /// An iroh connection whose selected path goes straight to the phone.
    IrohDirect,
    /// An iroh connection that goes through an iroh relay.
    IrohRelay,
    /// Not over a network: a scenario's phone or a test.
    InProcess,
}

impl Route {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::HomeNetwork => "home_network",
            Self::IrohDirect => "iroh_direct",
            Self::IrohRelay => "iroh_relay",
            Self::InProcess => "in_process",
        }
    }

    /// The route the connection's selected path takes right now.
    pub(crate) fn of(connection: &Connection) -> Self {
        let selected = connection.paths().iter().find(|path| path.is_selected()).map(|path| crate::reachability::path_kind(path.remote_addr()));
        match selected {
            Some(crate::reachability::PathKind::Lan | crate::reachability::PathKind::Internet) => Self::IrohDirect,
            _ => Self::IrohRelay,
        }
    }
}

/// A request as it arrived: over which route and how big its envelope was.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Arrival {
    pub(crate) route: Route,
    pub(crate) request_bytes: usize,
}

impl Arrival {
    pub(crate) fn new(route: Route, request_bytes: usize) -> Self {
        Self { route, request_bytes }
    }

    pub(crate) fn in_process() -> Self {
        Self::new(Route::InProcess, 0)
    }
}

/// What the request's execution learns on the way, which only the code that runs it knows.
#[derive(Default)]
pub(crate) struct Observed {
    route: Option<Route>,
    taken_at: Option<clock::Instant>,
    waited_ms: AtomicU64,
    status: AtomicU16,
    reason: Mutex<Option<String>>,
    asked: Mutex<Option<Asked>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Asked {
    what: String,
    method: String,
    client: &'static str,
}

tokio::task_local! {
    static OBSERVED: std::sync::Arc<Observed>;
}

/// Runs `work` with an `Observed` the code it calls fills in, and returns it with the result.
pub(crate) async fn observing<T>(route: Route, work: impl std::future::Future<Output = T>) -> (T, std::sync::Arc<Observed>) {
    let observed = std::sync::Arc::new(Observed { route: Some(route), taken_at: Some(clock::instant()), ..Observed::default() });
    let result = OBSERVED.scope(observed.clone(), work).await;
    (result, observed)
}

/// What the request being run has learned so far, to go on with it on another thread.
pub(crate) fn current() -> Option<std::sync::Arc<Observed>> {
    OBSERVED.try_with(std::sync::Arc::clone).ok()
}

/// Runs `work` as part of the request `observed` belongs to.
pub(crate) async fn resuming<T>(observed: Option<std::sync::Arc<Observed>>, work: impl std::future::Future<Output = T>) -> T {
    match observed {
        Some(observed) => OBSERVED.scope(observed, work).await,
        None => work.await,
    }
}

/// The time between taking a request in and holding its place in the journal: the wait for the
/// serial lane and for the journal's own writes.
pub(crate) fn waited_in_journal(since: clock::Instant) {
    let _ = OBSERVED.try_with(|observed| observed.waited_ms.store(millis(clock::since(since)), Ordering::Relaxed));
}

pub(crate) fn waited_for_the_journal() -> Duration {
    OBSERVED.try_with(|observed| Duration::from_millis(observed.waited_ms.load(Ordering::Relaxed))).unwrap_or_default()
}

/// When the request being run arrived over a network.
pub(crate) fn taken_at() -> Option<clock::Instant> {
    OBSERVED.try_with(|observed| observed.taken_at).ok().flatten()
}

/// The route of the request being run, for every log line it causes.
pub(crate) fn current_route() -> Option<Route> {
    OBSERVED.try_with(|observed| observed.route).ok().flatten()
}

/// What the request asks for, once its envelope is open.
pub(crate) fn asked(method: &str, path: &str) {
    let asked = Asked { what: what(method, path), method: method.to_owned(), client: client(path) };
    let _ = OBSERVED.try_with(|observed| *observed.asked.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(asked));
}

/// The status and the error code of the answer the app is about to receive.
pub(crate) fn answered(result: &serde_json::Value) {
    let status = result.get("status").and_then(serde_json::Value::as_u64).and_then(|status| u16::try_from(status).ok());
    let reason = result.pointer("/body/error").or_else(|| result.get("error")).and_then(serde_json::Value::as_str).map(str::to_owned);
    let _ = OBSERVED.try_with(|observed| {
        if let Some(status) = status {
            observed.status.store(status, Ordering::Relaxed);
        }
        *observed.reason.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = reason;
    });
}

fn millis(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

/// What the app asked for, without ids or queries: `view:card`, `action`, `changes`.
pub(crate) fn what(method: &str, path: &str) -> String {
    let path = path.split('?').next().unwrap_or("").trim_start_matches('/');
    let path = path.strip_prefix("v1/").unwrap_or(path);
    let mut segments = path.split('/');
    let first = segments.next().unwrap_or("");
    let plain = |word: &str| !word.is_empty() && word.len() <= 40 && word.bytes().all(|byte| byte.is_ascii_lowercase() || byte == b'-' || byte == b'_');
    match first {
        "views" => {
            let key = segments.next().unwrap_or("");
            let screen = key.split([':', '%']).next().unwrap_or("");
            if plain(screen) { format!("view:{screen}") } else { "view".to_owned() }
        }
        "actions" => "action".to_owned(),
        word if plain(word) && method == "GET" => word.to_owned(),
        word if plain(word) => format!("{method}:{word}"),
        _ => "other".to_owned(),
    }
}

/// The kind of app that asked, as the query of a view or of the changes says it.
fn client(path: &str) -> &'static str {
    let query = path.split_once('?').map_or("", |(_, query)| query);
    match query.split('&').find_map(|pair| pair.strip_prefix("client=")) {
        Some("ios") => "ios",
        Some("mac") => "mac",
        Some("tui") => "tui",
        _ => "unknown",
    }
}

/// Where an app says why an answer it held could not be delivered.
pub(crate) const DELIVERY_FAILURES: &str = "/delivery-failures";

#[derive(Clone, Copy, Debug, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum ReportingApp {
    Ios,
    Mac,
}

/// How far the answer got before it failed.
#[derive(Clone, Copy, Debug, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum DeliveryStage {
    Prepare,
    Send,
}

/// The kind of an error inside an app: its type or domain, never a sentence.
#[derive(Debug, serde::Deserialize)]
#[serde(try_from = "String")]
struct FailureCause(String);

impl TryFrom<String> for FailureCause {
    type Error = &'static str;

    fn try_from(cause: String) -> Result<Self, Self::Error> {
        let named = (1..=80).contains(&cause.len())
            && cause.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'));
        if named { Ok(Self(cause)) } else { Err("a cause is the name of an error") }
    }
}

/// Why an app could not deliver an answer. An unknown field refuses it, so nothing the person
/// wrote reaches the log by mistake.
#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct DeliveryFailure {
    client: ReportingApp,
    stage: DeliveryStage,
    cause: FailureCause,
    code: i64,
}

impl DeliveryFailure {
    fn line(&self) -> String {
        let client = match self.client {
            ReportingApp::Ios => "ios",
            ReportingApp::Mac => "mac",
        };
        let stage = match self.stage {
            DeliveryStage::Prepare => "prepare",
            DeliveryStage::Send => "send",
        };
        format!("app delivery failed: client={client} stage={stage} cause={} code={}", self.cause.0, self.code)
    }
}

pub(crate) fn record_delivery_failure(report: serde_json::Value) -> serde_json::Result<()> {
    log!("{}", serde_json::from_value::<DeliveryFailure>(report)?.line());
    Ok(())
}

/// The request line the daemon's log keeps.
pub(crate) struct Finished<'a> {
    pub(crate) arrival: Arrival,
    pub(crate) total: Duration,
    pub(crate) observed: &'a Observed,
    pub(crate) response_bytes: usize,
}

impl Finished<'_> {
    /// A refusal the Mac gave before or instead of running the request.
    pub(crate) fn refused(&self, status: u16, reason: &str) {
        self.observed.status.store(status, Ordering::Relaxed);
        *self.observed.reason.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(reason.to_owned());
        self.log();
    }

    pub(crate) fn log(&self) {
        log!("{}", self.line());
    }

    fn line(&self) -> String {
        let asked = self.observed.asked.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let Asked { what, method, client } =
            asked.unwrap_or_else(|| Asked { what: "unopened".to_owned(), method: "-".to_owned(), client: "unknown" });
        let status = self.observed.status.load(Ordering::Relaxed);
        let reason = self.observed.reason.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let reason = reason.map(|reason| format!(" reason={reason}")).unwrap_or_default();
        format!(
            "app request: what={what} method={method} client={client} route={} status={status} total_ms={} wait_ms={} request_bytes={} response_bytes={}{reason}",
            self.arrival.route.label(),
            millis(self.total),
            self.observed.waited_ms.load(Ordering::Relaxed),
            self.arrival.request_bytes,
            self.response_bytes,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{Arrival, Asked, DeliveryFailure, Finished, Route, answered, asked, current, observing, resuming, taken_at, what};
    use serde_json::json;

    #[tokio::test]
    async fn what_a_request_runs_on_another_thread_still_knows_when_it_arrived() {
        observing(Route::IrohDirect, async {
            let (arrived, observed) = (taken_at(), current());
            assert!(arrived.is_some());
            let runtime = tokio::runtime::Handle::current();
            let there = alondra_core::clock::spawn_blocking(move || runtime.block_on(resuming(observed, async { taken_at() })));
            assert_eq!(there.await.unwrap(), arrived);
        })
        .await;
    }

    #[tokio::test]
    async fn keeps_what_was_asked_and_the_reason_the_mac_refused_with() {
        let ((), observed) = observing(Route::IrohRelay, async {
            asked("GET", "/views/card:i-1?protocol=1");
            answered(&json!({"status": 413, "body": {"error": "payload_too_large"}}));
        })
        .await;
        assert_eq!(observed.status.load(std::sync::atomic::Ordering::Relaxed), 413);
        assert_eq!(observed.reason.lock().unwrap().as_deref(), Some("payload_too_large"));
        let card = Asked { what: "view:card".to_owned(), method: "GET".to_owned(), client: "unknown" };
        assert_eq!(*observed.asked.lock().unwrap(), Some(card));
        Finished { arrival: Arrival::new(Route::IrohRelay, 10), total: std::time::Duration::ZERO, observed: &observed, response_bytes: 0 }.log();
    }

    // spec: app-resend/reads/the-line-of-a-request-in-the-mac-s-log-says-which-kind-of-app-made-it
    #[tokio::test]
    async fn the_line_names_the_kind_of_app_and_no_device() {
        let cases = [("&client=ios", "ios"), ("&client=mac", "mac"), ("&client=tui", "tui"), ("&client=device-1", "unknown"), ("", "unknown")];
        for (query, logged) in cases {
            let ((), observed) = observing(Route::IrohDirect, async {
                asked("GET", &format!("/views/home?protocol=1{query}&lang=en"));
                answered(&json!({"status": 200, "body": {}}));
            })
            .await;
            let finished = Finished {
                arrival: Arrival::new(Route::IrohDirect, 735),
                total: std::time::Duration::from_millis(12),
                observed: &observed,
                response_bytes: 26_251,
            };
            assert_eq!(
                finished.line(),
                format!("app request: what=view:home method=GET client={logged} route=iroh_direct status=200 total_ms=12 wait_ms=0 request_bytes=735 response_bytes=26251")
            );
        }
    }

    // spec: app-resend/delivery/the-mac-s-log-says-why-an-app-could-not-deliver-an-answer
    #[test]
    fn a_failed_delivery_leaves_one_line_with_its_kind_and_code_and_nothing_else() {
        for (client, stage) in [("ios", "prepare"), ("mac", "send")] {
            let report = json!({"client": client, "stage": stage, "cause": "AlondraFeed.ViewActionIntentError", "code": 2});
            let line = serde_json::from_value::<DeliveryFailure>(report).unwrap().line();
            assert_eq!(line, format!("app delivery failed: client={client} stage={stage} cause=AlondraFeed.ViewActionIntentError code=2"));
        }
    }

    // spec: app-resend/delivery/the-mac-s-log-says-why-an-app-could-not-deliver-an-answer
    #[test]
    fn a_report_with_the_person_s_words_or_ids_never_reaches_the_log() {
        let good = json!({"client": "ios", "stage": "send", "cause": "NSURLErrorDomain", "code": -1005});
        assert!(serde_json::from_value::<DeliveryFailure>(good.clone()).is_ok());
        let long = "x".repeat(81);
        for (field, value) in [("cause", "Try the second build"), ("cause", "a\nb"), ("cause", ""), ("cause", long.as_str()),
            ("client", "device-1"), ("stage", "elsewhere"), ("text", "Try"), ("card", "i-1"), ("device", "phone")] {
            let mut report = good.clone();
            report[field] = json!(value);
            assert!(serde_json::from_value::<DeliveryFailure>(report).is_err(), "{field}={value}");
        }
    }

    #[test]
    fn names_every_route_for_the_log() {
        let labels = [Route::HomeNetwork, Route::IrohDirect, Route::IrohRelay, Route::InProcess].map(Route::label);
        assert_eq!(labels, ["home_network", "iroh_direct", "iroh_relay", "in_process"]);
    }

    #[test]
    fn names_the_view_or_action_and_nothing_that_identifies_it() {
        assert_eq!(what("GET", "/views/home?protocol=1&client=ios"), "view:home");
        assert_eq!(what("GET", "/views/card:i-123?protocol=1"), "view:card");
        assert_eq!(what("GET", "/views/card%3Ai-123?protocol=1"), "view:card");
        assert_eq!(what("GET", "/views/pull_request%3Apr-1?protocol=1"), "view:pull_request");
        assert_eq!(what("GET", "/views/home%3Ffocus%3Di-1"), "view:home");
        assert_eq!(what("POST", "/actions"), "action");
        assert_eq!(what("GET", "/v1/changes?wait=25"), "changes");
        assert_eq!(what("GET", "/views/Weird Key"), "view");
        assert_eq!(what("DELETE", "/devices/abc"), "DELETE:devices");
        assert_eq!(what("GET", "/0abc/def"), "other");
    }
}
