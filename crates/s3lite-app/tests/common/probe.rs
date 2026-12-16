//! Helpers of the tests that talk to a running server: HTTP probes, polling and a signal to this process.
use std::time::{Duration, Instant};

/// Sends `signal` (a name such as TERM) to this process, as an operator would.
pub fn signal_this_process(signal: &str) {
    let status = std::process::Command::new("sh")
        .arg("-c")
        .arg(format!("kill -{signal} {}", std::process::id()))
        .status()
        .unwrap();
    assert!(status.success(), "kill -{signal}");
}

/// Polls `check` until it returns true (it is called every 250 ms), for at most `limit`.
pub async fn wait_until<F, Fut>(what: &str, limit: Duration, mut check: F)
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = bool>,
{
    let deadline = Instant::now() + limit;
    while !check().await {
        assert!(Instant::now() < deadline, "{what} did not happen within {limit:?}");
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
}

/// A client that accepts the self-signed certificate of the tests.
pub fn http_client() -> reqwest::Client {
    reqwest::Client::builder()
        .no_proxy()
        .danger_accept_invalid_certs(true)
        .timeout(Duration::from_secs(10))
        .build()
        .unwrap()
}

/// The status of `GET url`, none while the server does not answer.
pub async fn status_of(client: &reqwest::Client, url: &str) -> Option<u16> {
    client
        .get(url)
        .send()
        .await
        .ok()
        .map(|response| response.status().as_u16())
}
