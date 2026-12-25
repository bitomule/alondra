// implements: tui-task-lists
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, atomic::{AtomicU64, Ordering}, mpsc::SyncSender},
    thread,
    time::Duration,
};

use super::Msg;
use crate::client::{Client, Incompatible, Missing, Refused, Target, pick_protocol};
use crate::client::availability::AvailabilityProbe;

/// Fetches TUI views and drives the long poll for the open screen and selected detail.
pub(super) fn start(
    tx: SyncSender<Msg>,
    open_views: Arc<Mutex<HashMap<String, String>>>,
    tickets: Arc<AtomicU64>,
    target: Target,
    probe: AvailabilityProbe,
) {
    let _ = thread::Builder::new()
        .name("alondra-views-feed".into())
        .spawn(move || run(tx, open_views, &tickets, &target, probe));
}

/// The ticket of a screen view request about to leave: a later request takes a higher one.
pub(super) fn ticket(tickets: &AtomicU64) -> u64 {
    tickets.fetch_add(1, Ordering::SeqCst) + 1
}

/// The daemon's version and range reach the TUI from every answer that carries them; the client
/// then asks for the newest protocol both speak.
fn seen(tx: &SyncSender<Msg>, client: Client, service: Option<&alondra_view_model::Service>) -> Client {
    let Some(service) = service else {
        return client;
    };
    let _ = tx.send(Msg::Service(service.clone()));
    match pick_protocol(service.views_protocol) {
        Some(protocol) => client.with_protocol(protocol),
        None => client,
    }
}

fn refused(tx: &SyncSender<Msg>, client: Client, error: &anyhow::Error) -> Client {
    seen(tx, client, error.downcast_ref::<Incompatible>().and_then(|e| e.service.as_ref()))
}

/// How long the feed waits after something it asked for failed.
const RETRY_AFTER: Duration = Duration::from_secs(1);

/// The Mac answered that it has no such view.
fn gone(error: &anyhow::Error) -> bool {
    error.is::<Missing>() || error.downcast_ref::<Refused>().is_some_and(|refused| refused.0.code == "not_found")
}

fn run(tx: SyncSender<Msg>, open_views: Arc<Mutex<HashMap<String, String>>>, tickets: &AtomicU64, target: &Target, probe: AvailabilityProbe) {
    let mut client = Client::for_target(target, Duration::from_secs(70));
    let mut cursor: Option<String> = None;
    loop {
        let ticket = ticket(tickets);
        match client.checked(&probe, |client| client.views("home", None)) {
            Ok(view) => {
                client = seen(&tx, client, view.service.as_ref());
                open_views
                    .lock()
                    .unwrap_or_else(|poison| poison.into_inner())
                    .insert(view.key.clone(), view.version.clone());
                let _ = tx.send(Msg::ViewHome(ticket, Ok(view)));
                break;
            }
            Err(error) => {
                client = refused(&tx, client, &error.error);
                let _ = tx.send(Msg::ViewHome(ticket, Err(error)));
                thread::sleep(Duration::from_secs(2));
            }
        }
    }
    loop {
        let pause;
        (client, pause) = poll(&tx, &open_views, tickets, &probe, client, &mut cursor);
        thread::sleep(pause);
    }
}

/// Asks once what changed and reads it again. What it reads is noted before the next question, which
/// may leave before the screen has drawn the answer; a view the Mac no longer has leaves the
/// question, as asking about it again only brings the same answer. Returns how long to wait before
/// the next question.
pub(super) fn poll(
    tx: &SyncSender<Msg>,
    open_views: &Mutex<HashMap<String, String>>,
    tickets: &AtomicU64,
    probe: &AvailabilityProbe,
    client: Client,
    cursor: &mut Option<String>,
) -> (Client, Duration) {
    let snapshot = open_views
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .clone();
    let borrowed: Vec<(&str, &str)> = snapshot
        .iter()
        .map(|(key, version)| (key.as_str(), version.as_str()))
        .collect();
    match client.checked(probe, |client| client.feed(cursor.as_deref(), &borrowed, 20)) {
        Ok(feed) if feed.superseded => (client, Duration::ZERO),
        Ok(feed) => {
            let client = seen(tx, client, feed.service.as_ref());
            *cursor = Some(feed.cursor.clone());
            let stale = if feed.reset {
                snapshot.keys().cloned().collect()
            } else {
                feed.stale.clone()
            };
            let _ = tx.send(Msg::ViewFeed(Ok(feed)));
            let mut pause = Duration::ZERO;
            for key in stale {
                let known = snapshot.get(&key).map(String::as_str);
                let ticket = ticket(tickets);
                let result = client.checked(probe, |client| client.views(&key, known));
                {
                    let mut open = open_views.lock().unwrap_or_else(|poison| poison.into_inner());
                    match &result {
                        Ok(view) => {
                            if let Some(version) = open.get_mut(&key) {
                                version.clone_from(&view.version);
                            }
                        }
                        Err(failure) if gone(&failure.error) => {
                            open.remove(&key);
                        }
                        Err(_) => pause = RETRY_AFTER,
                    }
                }
                let _ = tx.send(if matches!(key.as_str(), "home" | "tasks" | "schedules") {
                    Msg::ViewHome(ticket, result)
                } else {
                    Msg::ViewCard { key, result: result.map_err(|error| format!("{:#}", error.error)) }
                });
            }
            (client, pause)
        }
        Err(error) => {
            let client = refused(tx, client, &error.error);
            let _ = tx.send(Msg::ViewFeed(Err(error)));
            (client, RETRY_AFTER)
        }
    }
}
