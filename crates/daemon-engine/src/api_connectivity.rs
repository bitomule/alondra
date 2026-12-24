use crate::live::LiveOf as _;
use alondra_core::accounts::Provider;
use alondra_engine_ports::Runtime;

/// A transport check without credentials or a model request. Authentication and quota remain
/// the native metadata probe's responsibility. `None` leaves an unsupported authority's existing
/// native recovery probe in charge, without claiming its transport recovered.
pub(crate) async fn reachable(
    domain: &dyn Runtime,
    web: &reqwest::Client,
    provider: Provider,
) -> Option<bool> {
    if let Some(connectivity) = domain
        .ports()
        .port::<dyn alondra_engine_ports::api::ApiConnectivity>()
    {
        return connectivity.reachable(provider);
    }
    let url = connectivity_endpoint(provider)?;
    if domain
        .live()
        .sandbox
        .load(std::sync::atomic::Ordering::Relaxed)
    {
        return Some(true);
    }
    Some(reachable_at(web, url).await)
}

fn connectivity_endpoint(provider: Provider) -> Option<&'static str> {
    match provider {
        Provider::Claude => Some("https://api.anthropic.com/v1/messages"),
        Provider::Codex => Some("https://chatgpt.com/backend-api/codex"),
        // Its authority depends on the account's access mode; guessing one cannot prove that
        // account's transport recovered.
        Provider::Antigravity => None,
    }
}

async fn reachable_at(web: &reqwest::Client, url: &str) -> bool {
    web.head(url)
        .send()
        .await
        .is_ok_and(|response| !response.status().is_server_error())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    #[tokio::test]
    async fn connectivity_uses_http_status_without_credentials_or_model_requests() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            for status in [503, 401, 200] {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut request = Vec::new();
                while !request.ends_with(b"\r\n\r\n") {
                    let mut byte = [0];
                    assert_eq!(socket.read(&mut byte).await.unwrap(), 1);
                    request.push(byte[0]);
                    assert!(request.len() < 4096);
                }
                let request = String::from_utf8(request).unwrap();
                assert!(request.starts_with("HEAD /health HTTP/1.1\r\n"));
                assert!(!request.to_ascii_lowercase().contains("authorization"));
                socket.write_all(format!("HTTP/1.1 {status} Fixture\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").as_bytes()).await.unwrap();
            }
        });
        let web = reqwest::Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(10))
            .build()
            .unwrap();
        let url = format!("http://{address}/health");
        assert!(!reachable_at(&web, &url).await);
        assert!(
            reachable_at(&web, &url).await,
            "an auth refusal still proves connectivity"
        );
        assert!(reachable_at(&web, &url).await);
        server.await.unwrap();
        assert!(
            !reachable_at(&web, &url).await,
            "connection refused is network loss"
        );
    }
}
