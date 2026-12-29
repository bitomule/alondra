// implements: task-flow
//! A batch of the orchestrator on the fake Claude host, recorded by the SQLite store: the host
//! journals `host_state` between the events the batch reads, so the store gets its reports at the
//! cursors of their events, with gaps where the host reported its state.
use crate::domain_orchestrator::testing::fixture;

/// What the store holds of the run: each report's cursor and kind, in cursor order.
pub(crate) fn recorded(home: &std::path::Path) -> Vec<(i64, String)> {
    let db = rusqlite::Connection::open(crate::domain_store::active_path(home)).unwrap();
    let mut query = db.prepare("SELECT cursor, json_extract(report, '$.kind') FROM orchestrator_batch_reports ORDER BY cursor").unwrap();
    query.query_map([], |row| Ok((row.get(0)?, row.get(1)?))).unwrap().map(Result::unwrap).collect()
}

/// What a batch recorded in the store must look like whichever host ran it.
pub(crate) fn assert_recorded_past_the_host_state(reports: &[(i64, String)]) {
    assert!(reports.len() >= 2, "{reports:?}");
    assert!(reports[0].0 > 1, "cursor 1 is the host's own state, not a report: {reports:?}");
    assert!(reports.windows(2).all(|pair| pair[0].0 < pair[1].0), "the store keeps the cursors of the events in order: {reports:?}");
    let last = reports.last().unwrap();
    assert!(last.0 > i64::try_from(reports.len()).unwrap(), "the host's state events left gaps between the reports: {reports:?}");
    assert_eq!(last.1, "process_exited", "the last report is the cursor of the host's last event: {reports:?}");
}

// spec: fake-hosts/contract/an-orchestrator-batch-is-recorded-by-the-real-store [unit]
#[tokio::test]
async fn a_batch_of_two_requests_on_the_fake_claude_host_is_recorded_at_the_cursor_of_each_event() {
    let f = fixture();
    f.tell("through-store-1", "Where do I put change 1?");
    f.tell("through-store-2", "Where do I put change 2?");
    f.tick().await;
    assert_eq!(f.attempts(), ["handed", "handed"]);

    assert_recorded_past_the_host_state(&recorded(&f.executor.home));
}
