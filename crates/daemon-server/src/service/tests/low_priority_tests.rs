// implements: phone-push
use super::*;

// spec: phone-push/low-priority-and-retry/quiet-asks-low-priority [unit]
#[tokio::test]
async fn only_a_passive_alert_asks_the_relay_for_low_priority() {
    let (_directory, mut service, _) = push_fixture();
    activate_push(&service);
    let requests = Arc::new(std::sync::Mutex::new(Vec::<Value>::new()));
    let seen = requests.clone();
    let router = Router::new()
        .route(
            "/v1/bootstrap",
            get(|| async { axum::Json(json!({"epoch":URL_SAFE_NO_PAD.encode([1u8;16])})) }),
        )
        .route(
            "/v1/mac/push",
            post(move |axum::Json(body): axum::Json<Value>| {
                seen.lock().unwrap().push(body);
                async { StatusCode::ACCEPTED }
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    service.set_relay_url(Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap());
    let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let alert = |level: &str| json!({"aps":{"alert":{"title":"t"},"interruption-level":level},"alondra":{}});

    service.broadcast_push_report(&alert("passive"), false).await.unwrap();
    service.broadcast_push_report(&alert("active"), true).await.unwrap();
    service.broadcast_push_report(&alert("time-sensitive"), true).await.unwrap();
    let sent = requests.lock().unwrap();
    assert_eq!(sent[0]["urgent"], false);
    assert!(sent[1].get("urgent").is_none());
    assert!(sent[2].get("urgent").is_none());
    server.abort();
    std::fs::remove_dir_all(&service.home).unwrap();
}
