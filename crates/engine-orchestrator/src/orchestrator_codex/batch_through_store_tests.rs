// implements: task-flow
//! A batch of the orchestrator on the fake Codex host, recorded by the SQLite store: the host
//! journals `host_state` between the events the batch reads, so the store gets its reports at the
//! cursors of their events, with gaps where the host reported its state.
use super::policy_integration::on_codex;
use crate::orchestrator_sdk::batch_through_store_tests::{assert_recorded_past_the_host_state, recorded};
use std::collections::BTreeMap;

// spec: fake-hosts/contract/an-orchestrator-batch-is-recorded-by-the-real-store [unit]
#[tokio::test]
async fn a_batch_of_two_requests_on_the_fake_codex_host_is_recorded_at_the_cursor_of_each_event() {
    let (f, _) = on_codex(|_| BTreeMap::from([("ALONDRA_FAKE_MODE".into(), "complete".into()), ("ALONDRA_FAKE_FINAL_TEXT".into(), "Handled both requests".into())]));
    f.tell("through-store-1", "Where do I put change 1?");
    f.tell("through-store-2", "Where do I put change 2?");
    f.tick().await;
    assert_eq!(f.attempts(), ["handed", "handed"]);

    assert_recorded_past_the_host_state(&recorded(&f.executor.home));
}
