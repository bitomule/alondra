//! What the daemon measures of every request an app makes: what it asked for (a view or an
//! action), the route it came over, how long the Mac took, how long it waited in the journal, how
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
    waited_ms: AtomicU64,
    status: AtomicU16,
    reason: Mutex<Option<String>>,
    asked: Mutex<Option<String>>,
}

tokio::task_local! {
    static OBSERVED: std::sync::Arc<Observed>;
}

/// Runs `work` with an `Observed` the code it calls fills in, and returns it with the result.
pub(crate) async fn observing<T>(route: Route, work: impl std::future::Future<Output = T>) -> (T, std::sync::Arc<Observed>) {
    let observed = std::sync::Arc::new(Observed { route: Some(route), ..Observed::default() });
    let result = OBSERVED.scope(observed.clone(), work).await;
    (result, observed)
}

/// The time between taking a request in and holding its place in the journal: the wait for the
/// serial lane and for the journal's own writes.
pub(crate) fn waited_in_journal(since: clock::Instant) {
    let _ = OBSERVED.try_with(|observed| observed.waited_ms.store(millis(clock::since(since)), Ordering::Relaxed));
}

/// The route of the request being run, for every log line it causes.
pub(crate) fn current_route() -> Option<Route> {
    OBSERVED.try_with(|observed| observed.route).ok().flatten()
}

/// What the request asks for, once its envelope is open.
pub(crate) fn asked(method: &str, path: &str) {
    let asked = format!("{}|{method}", what(method, path));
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
        let asked = self.observed.asked.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let (what, method) = asked.as_deref().and_then(|asked| asked.split_once('|')).unwrap_or(("unopened", "-"));
        let status = self.observed.status.load(Ordering::Relaxed);
        let reason = self.observed.reason.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let reason = reason.map(|reason| format!(" reason={reason}")).unwrap_or_default();
        log!(
            "app request: what={} method={} route={} status={status} total_ms={} wait_ms={} request_bytes={} response_bytes={}{reason}",
            what,
            method,
            self.arrival.route.label(),
            millis(self.total),
            self.observed.waited_ms.load(Ordering::Relaxed),
            self.arrival.request_bytes,
            self.response_bytes,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::{Arrival, Finished, Route, answered, asked, observing, what};
    use serde_json::json;

    #[tokio::test]
    async fn keeps_what_was_asked_and_the_reason_the_mac_refused_with() {
        let ((), observed) = observing(Route::IrohRelay, async {
            asked("GET", "/views/card:i-1?protocol=1");
            answered(&json!({"status": 413, "body": {"error": "payload_too_large"}}));
        })
        .await;
        assert_eq!(observed.status.load(std::sync::atomic::Ordering::Relaxed), 413);
        assert_eq!(observed.reason.lock().unwrap().as_deref(), Some("payload_too_large"));
        assert_eq!(observed.asked.lock().unwrap().as_deref(), Some("view:card|GET"));
        Finished { arrival: Arrival::new(Route::IrohRelay, 10), total: std::time::Duration::ZERO, observed: &observed, response_bytes: 0 }.log();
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
