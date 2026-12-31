//! Keeps the phone's Live Activity up to date with this Mac's counts, the ones the status header
//! shows: the cards in Waiting for You, and the tasks in the inbox, working and queued. Each phone gets them sealed
//! with its own key, so neither the relay nor Apple reads this copy: the relay keeps the latest
//! envelope of every Mac for the phone and hands them, unopened, to the Live Activity, whose
//! widget extension opens and adds them up. The first count also reaches the phone's icon badge
//! in the clear when it drops (`push_retract`).
//!
//! Outside the envelope travel three flags the relay acts on: `active` (something waits or works
//! here, or did less than `GRACE` ago), `may_start` (the phone is outside its quiet hours, so a
//! new Live Activity may appear) and `urgent` (the Inbox grew since the phone last heard).
//!
//! Nothing is ever queued: each phone keeps only what it was last told, and whatever goes out is
//! the state of that moment. A relay that fails is tried again with the backoff of the push
//! registration; one without the route (404) puts the reports to sleep for `DORMANT`, so this
//! daemon can ship before the relay; and a phone the relay no longer has a registration for (410)
//! is asked again after `DORMANT`, or at once with a new push binding: turning Live Activities
//! back on registers the same phone with the same binding.
mod fate;
mod schedule;

pub(crate) use fate::Fate;
pub(crate) use schedule::{Sent, payload};
use schedule::{REPEAT, Schedule};

use alondra_core::clock;
use alondra_engine_ports::Runtime;
use crate::service::Service;
use alondra_domain_model::ActivityCounts;
use alondra_view_model::{Client, Lang, RenderContext, Transport};
use serde_json::Value;
use std::sync::Arc;

const MAC_NAME_LIMIT: usize = 64;

/// The flags the relay reads in the clear.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Flags {
    pub active: bool,
    pub may_start: bool,
    pub urgent: bool,
}

pub(crate) fn sent(status: reqwest::StatusCode, code: &str) -> Sent {
    match status {
        status if status.is_success() => Sent::Accepted,
        reqwest::StatusCode::NOT_FOUND => Sent::Missing,
        reqwest::StatusCode::GONE if code == "activity_registration_gone" => Sent::Gone,
        _ => Sent::Retry,
    }
}

fn now_ms() -> u64 {
    u64::try_from(alondra_core::now_millis()).unwrap_or(0)
}

fn mac_name() -> String {
    let name = alondra_foundation::outside::computer_name().unwrap_or_else(|| "Mac".into());
    name.chars().take(MAC_NAME_LIMIT).collect()
}

/// What the status header says right now: the counts the phone's Live Activity shows.
pub(crate) async fn current(domain: &dyn Runtime, client: &crate::client_routes::Client) -> ActivityCounts {
    let read = domain.read();
    let live = crate::views::live::gather(client, &read, Lang::En, &[], false, false).await;
    crate::screens::get().activity_counts(&RenderContext {
        domain: read.state(), index: read.index(), live: &live, client: Client::Mac, lang: Lang::En,
        transport: Transport::Loopback, cursor: "", rendered_at: "",
    })
}

/// Hands one report to the relay, and one line about it to the log when the relay takes it.
pub(crate) async fn tell(
    service: &Service,
    (phone, binding): (&str, &str),
    counts: ActivityCounts,
    flags: Flags,
    body: &Value,
    epoch: &mut Option<[u8; 16]>,
    log: impl FnOnce(String),
) -> anyhow::Result<Sent> {
    let (status, code, became) = service.send_device_activity(phone, binding, body, flags, epoch).await?;
    let outcome = sent(status, &code);
    if outcome == Sent::Accepted {
        log(fate::sent_line(phone, counts, flags, became.as_ref()));
    }
    Ok(outcome)
}

pub async fn run(domain: Arc<dyn Runtime>, service: Arc<Service>, client: Arc<crate::client_routes::Client>) {
    let mac_name = mac_name();
    let mut changed = domain.subscribe();
    let mut schedule = Schedule::new(current(&*domain, &client).await, clock::instant());
    let mut seq = now_ms();
    let mut failing = false;
    loop {
        let now = clock::instant();
        schedule.observe(current(&*domain, &client).await, now);
        match service.activity_phones() {
            Ok(phones) => schedule.phones(phones),
            Err(error) => log!("could not list the phones for the Live Activity: {error:#}"),
        }
        let mut epoch = None;
        for due in schedule.take(now) {
            let may_start = service.may_start_activity(&due.phone, crate::push::local_minutes()).unwrap_or(false);
            let flags = Flags { active: due.active, may_start, urgent: due.urgent };
            seq = seq.max(now_ms()).saturating_add(1);
            let body = payload(due.counts, &mac_name, now_ms(), seq);
            let told = tell(&service, (&due.phone, &due.binding), due.counts, flags, &body, &mut epoch, |line| log!("{line}"));
            let outcome = match told.await {
                Ok(outcome) => outcome,
                Err(error) => {
                    if !failing {
                        log!("could not send the Live Activity counts to {}: {error:#}", due.phone);
                    }
                    Sent::Retry
                }
            };
            match outcome {
                Sent::Accepted if failing => log!("the relay takes the Live Activity counts again"),
                Sent::Missing => log!("the relay has no Live Activity route yet; asking again in an hour"),
                Sent::Gone => log!("the relay has no Live Activity for {}; asking again in an hour", due.phone),
                _ => {}
            }
            failing = outcome == Sent::Retry;
            if !schedule.record(&due, outcome, clock::instant()) {
                break;
            }
        }
        let wait = schedule.next(clock::instant())
            .map_or(REPEAT, |at| at.saturating_duration_since(clock::instant()))
            .min(REPEAT);
        tokio::select! {
            result = changed.changed() => if result.is_err() { return },
            _ = service.activity_key_given() => {},
            _ = clock::sleep(wait) => {},
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn counts(inbox: u32, needs_you: u32, working: u32) -> ActivityCounts {
        ActivityCounts { inbox, needs_you, working, ..ActivityCounts::default() }
    }

    #[test]
    fn the_relay_answers_map_to_what_happens_next() {
        use reqwest::StatusCode;
        assert_eq!(sent(StatusCode::ACCEPTED, ""), Sent::Accepted);
        assert_eq!(sent(StatusCode::NOT_FOUND, "unknown"), Sent::Missing);
        assert_eq!(sent(StatusCode::GONE, "activity_registration_gone"), Sent::Gone);
        assert_eq!(sent(StatusCode::GONE, "unknown"), Sent::Retry, "only the relay's own word ends a registration");
        for status in [StatusCode::TOO_MANY_REQUESTS, StatusCode::INTERNAL_SERVER_ERROR, StatusCode::BAD_GATEWAY, StatusCode::SERVICE_UNAVAILABLE] {
            assert_eq!(sent(status, "unknown"), Sent::Retry, "{status}");
        }
    }

    #[test]
    fn the_activity_envelope_opens_with_the_phones_key_and_fits_the_budget() {
        use p256::{SecretKey, ecdsa::SigningKey};
        let mac_signing = SigningKey::from_slice(&[0x61; 32]).unwrap();
        let phone_agreement = SecretKey::from_slice(&[0x62; 32]).unwrap();
        let binding = "b".repeat(43);
        let name: String = "M".repeat(200).chars().take(MAC_NAME_LIMIT).collect();
        let body = payload(counts(u32::MAX, u32::MAX, u32::MAX), &name, u64::MAX, u64::MAX);
        let flags = Flags { active: true, may_start: false, urgent: true };
        let sealed: Value = serde_json::from_slice(&crate::service::seal_activity(
            "mac-1", &mac_signing, "phone-1", &phone_agreement.public_key(), &binding, &body, flags,
        ).unwrap()).unwrap();
        assert_eq!(sealed["device_id"], "phone-1");
        assert_eq!((sealed["active"].clone(), sealed["may_start"].clone(), sealed["urgent"].clone()), (json!(true), json!(false), json!(true)));
        let envelope: alondra_e2e::Envelope = serde_json::from_value(sealed["envelope"].clone()).unwrap();
        assert_eq!(envelope.kind, "activity");
        let plaintext = envelope
            .open(mac_signing.verifying_key(), &phone_agreement, "mac-1", "phone-1", "mac-1", envelope.expires_at_ms)
            .unwrap();
        assert!(plaintext.len() <= 1_500, "{} bytes", plaintext.len());
        let opened: Value = serde_json::from_slice(&plaintext).unwrap();
        assert_eq!(opened, json!({"push_binding": binding, "payload": body}));
        let other = SecretKey::from_slice(&[0x63; 32]).unwrap();
        assert!(envelope.open(mac_signing.verifying_key(), &other, "mac-1", "phone-1", "mac-1", envelope.expires_at_ms).is_err(), "only that phone opens it");
    }

    const ACTIVITY_PUSH_FIXTURE: &str = "fixtures/push/activity.json";

    /// fixtures/push/activity.json is the `/v1/mac/activity` body the relay and the iPhone's
    /// Live Activity extension decode. Regenerate it after a format change with
    /// `ALONDRA_WRITE_PUSH_FIXTURE=1 bazelisk run //crates/daemon-server:daemon_server_test -- activity_push_fixture`.
    #[test]
    fn activity_push_fixture_is_what_the_daemon_sends() {
        use base64::Engine as _;
        use base64::engine::general_purpose::URL_SAFE_NO_PAD;
        use p256::{SecretKey, ecdsa::SigningKey};
        let mac_signing = SigningKey::from_slice(&[0x51; 32]).unwrap();
        let phone_agreement = SecretKey::from_slice(&[0x52; 32]).unwrap();
        let (mac_id, device_id) = ("mac-fixture", "phone-fixture");
        let binding = URL_SAFE_NO_PAD.encode([7u8; 32]);
        let push = payload(counts(3, 1, 2), "Mac mini", 1_790_000_000_000, 1_790_000_000_001);
        let flags = Flags { active: true, may_start: true, urgent: true };
        let body: Value = serde_json::from_slice(&crate::service::seal_activity(mac_id, &mac_signing, device_id,
            &phone_agreement.public_key(), &binding, &push, flags).unwrap()).unwrap();
        let point = mac_signing.verifying_key().to_sec1_point(false);
        let generated = json!({
            "mac_id": mac_id,
            "device_id": device_id,
            "mac_signing_public_key": URL_SAFE_NO_PAD.encode(&point.as_bytes()[1..]),
            "device_agreement_private_key": URL_SAFE_NO_PAD.encode(phone_agreement.to_bytes()),
            "push_binding": binding,
            "payload": push,
            "body": body,
        });
        if std::env::var_os("ALONDRA_WRITE_PUSH_FIXTURE").is_some() {
            let root = std::env::var("BUILD_WORKSPACE_DIRECTORY").expect("run through bazelisk run");
            let mut text = serde_json::to_string_pretty(&generated).unwrap();
            text.push('\n');
            std::fs::write(std::path::Path::new(&root).join(ACTIVITY_PUSH_FIXTURE), text).unwrap();
            return;
        }
        let fixture: Value = serde_json::from_str(include_str!("../../../fixtures/push/activity.json")).unwrap();
        let stale = "activity push format changed: regenerate fixtures/push/activity.json";
        for key in ["mac_id", "device_id", "mac_signing_public_key", "device_agreement_private_key", "push_binding", "payload"] {
            assert_eq!(fixture[key], generated[key], "{stale} ({key})");
        }
        for key in ["device_id", "active", "may_start", "urgent"] {
            assert_eq!(fixture["body"][key], generated["body"][key], "{stale} (body {key})");
        }
        let open = |envelope: &Value| -> Value {
            let envelope: alondra_e2e::Envelope = serde_json::from_value(envelope.clone()).unwrap();
            assert_eq!(envelope.kind, "activity");
            let plaintext = envelope
                .open(mac_signing.verifying_key(), &phone_agreement, mac_id, device_id, mac_id, envelope.expires_at_ms)
                .unwrap();
            serde_json::from_slice(&plaintext).unwrap()
        };
        assert_eq!(open(&fixture["body"]["envelope"]), open(&body["envelope"]), "{stale} (plaintext)");
    }
}
