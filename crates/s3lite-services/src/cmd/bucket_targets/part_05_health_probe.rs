//! The liveness probe of the bucket replication targets: an anonymous GET of the health endpoint of each target (any S3
//! server serves one), all targets at once.
use super::*;
use crate::admin_types;
use crate::prelude::*;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

/// The outcome of the probe of one endpoint.
pub struct TargetHealth {
    pub Endpoint: ::url::Url,
    pub Online: bool,
    pub Latency: admin_types::LatencyStat,
    pub Error: Option<Error>,
}

/// The client of the probes: no credentials, the default transport.
#[derive(Clone)]
pub struct HealthClient {
    http: reqwest::Client,
}

impl HealthClient {
    pub fn new() -> Result<HealthClient> {
        Ok(HealthClient { http: reqwest::Client::builder().build()? })
    }

    /// Probes the liveness endpoint of every server concurrently; the outcomes arrive on the channel as they are known.
    pub fn alive(&self, ctx: &CancellationToken, servers: Vec<admin_types::ServerProperties>) -> mpsc::Receiver<TargetHealth> {
        let (tx, rx) = mpsc::channel(servers.len().max(1));
        for server in servers {
            let (tx, http, ctx) = (tx.clone(), self.http.clone(), ctx.clone());
            tokio::spawn(async move {
                let _ = tx.send(probe(&http, &ctx, &server).await).await;
            });
        }
        rx
    }
}

async fn probe(http: &reqwest::Client, ctx: &CancellationToken, server: &admin_types::ServerProperties) -> TargetHealth {
    let scheme = if server.Scheme.is_empty() { "http" } else { server.Scheme.as_str() };
    let url = match ::url::Url::parse(&format!("{scheme}://{}/minio/health/live", server.Endpoint)) {
        Ok(url) => url,
        Err(err) => return TargetHealth { Endpoint: ::url::Url::parse("http://invalid").expect("a constant URL"), Online: false, Latency: Default::default(), Error: Some(err.into()) },
    };
    let start = std::time::Instant::now();
    let sent = tokio::select! {
        () = ctx.cancelled() => Err(anyhow!("context canceled")),
        sent = http.get(url.clone()).send() => sent.map_err(anyhow::Error::from),
    };
    let elapsed = start.elapsed();
    match sent {
        Ok(resp) => TargetHealth { Endpoint: url, Online: resp.status().as_u16() == 200, Latency: admin_types::LatencyStat { Curr: elapsed, Avg: elapsed, Max: elapsed }, Error: None },
        Err(err) => TargetHealth { Endpoint: url, Online: false, Latency: Default::default(), Error: Some(err) },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    /// A server that answers every request with `status`.
    async fn serve(status: &'static str) -> std::net::SocketAddr {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(accept(listener, status));
        addr
    }

    async fn accept(listener: tokio::net::TcpListener, status: &'static str) {
        while let Ok((conn, _)) = listener.accept().await {
            tokio::spawn(answer(conn, status));
        }
    }

    async fn answer(mut conn: tokio::net::TcpStream, status: &'static str) {
        let mut buf = [0u8; 1024];
        let _ = conn.read(&mut buf).await;
        let _ = conn.write_all(format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").as_bytes()).await;
    }

    fn server(addr: &std::net::SocketAddr, scheme: &str) -> admin_types::ServerProperties {
        admin_types::ServerProperties { Endpoint: addr.to_string(), Scheme: scheme.to_string(), ..Default::default() }
    }

    #[tokio::test]
    async fn a_target_that_answers_200_is_online_with_its_latency() {
        let addr = serve("200 OK").await;
        let mut rx = HealthClient::new().unwrap().alive(&CancellationToken::new(), vec![server(&addr, "")]);
        let r = rx.recv().await.unwrap();
        assert!(r.Online && r.Error.is_none());
        assert_eq!(r.Endpoint.path(), "/minio/health/live");
        assert!(r.Latency.Curr > Duration::ZERO);
    }

    #[tokio::test]
    async fn a_target_that_answers_anything_else_is_offline_without_an_error() {
        let addr = serve("503 Service Unavailable").await;
        let r = HealthClient::new().unwrap().alive(&CancellationToken::new(), vec![server(&addr, "http")]).recv().await.unwrap();
        assert!(!r.Online && r.Error.is_none());
    }

    #[tokio::test]
    async fn a_target_nobody_listens_on_and_a_bad_endpoint_carry_the_error() {
        let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
        let client = HealthClient::new().unwrap();
        let r = client.alive(&CancellationToken::new(), vec![server(&free, "http")]).recv().await.unwrap();
        assert!(!r.Online && r.Error.is_some());
        let bad = admin_types::ServerProperties { Endpoint: "bad host:1".into(), ..Default::default() };
        let r = client.alive(&CancellationToken::new(), vec![bad]).recv().await.unwrap();
        assert!(!r.Online && r.Error.is_some());
    }

    #[tokio::test]
    async fn the_probes_of_several_targets_all_report_and_no_target_means_no_report() {
        let (up, down) = (serve("200 OK").await, serve("500 Internal Server Error").await);
        let client = HealthClient::new().unwrap();
        let mut rx = client.alive(&CancellationToken::new(), vec![server(&up, ""), server(&down, "")]);
        let mut online = [rx.recv().await.unwrap().Online, rx.recv().await.unwrap().Online];
        online.sort();
        assert_eq!(online, [false, true]);
        assert!(client.alive(&CancellationToken::new(), vec![]).recv().await.is_none());
    }

    #[tokio::test]
    async fn a_canceled_probe_reports_the_cancellation() {
        let (ctx, silent) = (CancellationToken::new(), tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap());
        let addr = silent.local_addr().unwrap();
        ctx.cancel();
        let r = HealthClient::new().unwrap().alive(&ctx, vec![server(&addr, "")]).recv().await.unwrap();
        assert!(!r.Online && r.Error.is_some_and(|e| e.to_string().contains("canceled")));
    }
}
