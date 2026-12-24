//! What a node is told, while a client reads views and the feed through alondrad's routes.
use alondra_store_sqlite::AsSqlite as _;
use crate::transport_fixtures::*;
use alondra_domain_model::*;
use serde_json::Value;

#[test]
fn runtime_progress_view_and_feed_sql_and_render_run_outside_the_async_worker() {
    super::wired();
    let fixture = Fixture::new();
    let domain = fixture.open_domain();
    working_agent(&(domain.clone() as std::sync::Arc<dyn alondra_engine_ports::Runtime>), "isolation");
    let client = crate::client_routes::Client::open(domain.clone(), &fixture.0, Default::default());
    domain.reads.lock().unwrap().sqlite_mut().begin_live_read_trace();
    let driver = std::thread::current().id();
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    runtime.block_on(async {
        let response = crate::views::routes::relay(&client, "phone", "/views/home?protocol=1&client=ios&lang=en").await;
        assert_eq!(response.status(), axum::http::StatusCode::OK);
        let bytes = axum::body::to_bytes(response.into_body(), 1 << 20).await.unwrap();
        let view: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(view["key"], "home");
        let response = crate::views::routes::relay_feed(&client, "phone", "/changes?protocol=1&client=ios&lang=en&wait=0").await;
        assert_eq!(response.status(), axum::http::StatusCode::OK);
        let bytes = axum::body::to_bytes(response.into_body(), 1 << 20).await.unwrap();
        let feed: Value = serde_json::from_slice(&bytes).unwrap();
        assert!(feed["cursor"].as_str().unwrap().starts_with("c1."));
        assert!(feed["status"].is_object());
        let runtime = client.read("/runtime").await.expect("runtime route");
        assert_eq!(runtime.status(), axum::http::StatusCode::OK);
    });
    let reads = domain.reads.lock().unwrap().sqlite_mut().end_live_read_trace();
    assert!(!reads.is_empty());
    assert!(reads.iter().any(|read| read.rows > 0), "the real populated store was read");
    assert!(reads.iter().all(|read| read.thread != format!("{driver:?}")), "SQLite ran on the async worker: {reads:?}");
    let builds = client.views.build_threads.lock().unwrap();
    assert!(!builds.is_empty(), "a cold projection was actually rendered");
    assert!(builds.iter().all(|thread| *thread != driver), "render ran on the async worker: {builds:?}");
}

#[test]
fn an_answer_the_node_cannot_take_yet_waits_instead_of_being_dropped() {
    super::wired();
    let fixture = Fixture::new();
    let domain = fixture.open_domain();
    node_with_task(&(domain.clone() as std::sync::Arc<dyn alondra_engine_ports::Runtime>));
    free_text_question(&(domain.clone() as std::sync::Arc<dyn alondra_engine_ports::Runtime>), "q", agent_actor(), task_scope(), Recipient::User, "Which name?");
    free_text_answer(&(domain.clone() as std::sync::Arc<dyn alondra_engine_ports::Runtime>), user_actor(), "q", "Call it Atlas");
    assert_eq!(crate::domain_delivery::tell_sdk_nodes(&*domain), 0, "the task has no execution to take it yet");
    assert_eq!(outbox_message(&(domain.clone() as std::sync::Arc<dyn alondra_engine_ports::Runtime>), "q", "agent").state, "retryable", "the answer waits for the node");
}
