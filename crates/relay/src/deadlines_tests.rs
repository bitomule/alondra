// A client that stalls holds no shared capacity: not a request slot while its body is pending, and
// not a connection slot once it has been silent too long.
mod deadlines_tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpStream;

    fn host(url: &str) -> String {
        url.trim_start_matches("http://").to_owned()
    }

    #[tokio::test]
    async fn a_stalled_body_takes_no_request_slot_and_is_cut_at_the_deadline() {
        let mac_key = SigningKey::from_slice(&[111u8; 32]).unwrap();
        let (url, server, _task) = test_server(&mac_key).await;
        let _others = server.requests.clone().try_acquire_many_owned(127).unwrap();
        let mut stalled = TcpStream::connect(host(&url)).await.unwrap();
        stalled
            .write_all(b"POST /v1/push/unregister HTTP/1.1\r\nHost: x\r\nContent-Length: 256\r\n\r\n")
            .await
            .unwrap();
        tokio::time::sleep(Duration::from_millis(300)).await;
        let health = reqwest::get(format!("{url}/healthz")).await.unwrap();
        assert_eq!(health.status(), StatusCode::OK, "the last free slot is still free while a body is pending");
        let mut reply = String::new();
        tokio::time::timeout(Duration::from_secs(10), stalled.read_to_string(&mut reply))
            .await
            .expect("the relay cuts a body that never arrives")
            .unwrap();
        assert!(reply.starts_with("HTTP/1.1 408"), "{reply}");
    }

    #[tokio::test]
    async fn a_silent_connection_is_closed_and_its_slot_is_reused() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let limits = deadlines::ConnectionLimits {
            max_open: 1,
            idle: Duration::from_millis(300),
            lifetime: Duration::from_secs(30),
        };
        let router = Router::new().route("/", get(|| async { "ok" }));
        let serving = tokio::spawn(async move {
            axum::serve(deadlines::BoundedListener::new(listener, limits), router).await.unwrap();
        });
        let mut silent = TcpStream::connect(address).await.unwrap();
        let mut waiting = TcpStream::connect(address).await.unwrap();
        waiting.write_all(b"GET / HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n").await.unwrap();
        let mut closed = Vec::new();
        tokio::time::timeout(Duration::from_secs(10), silent.read_to_end(&mut closed))
            .await
            .expect("the silent connection is closed")
            .unwrap();
        let mut reply = String::new();
        tokio::time::timeout(Duration::from_secs(10), waiting.read_to_string(&mut reply))
            .await
            .expect("the queued connection is served once the slot frees")
            .unwrap();
        assert!(reply.starts_with("HTTP/1.1 200"), "{reply}");
        serving.abort();
    }
}
