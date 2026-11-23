//! The liveness probe of the bucket replication targets: an anonymous GET of the health endpoint of each target (any S3
//! server serves one), all targets at once.
use crate::admin_types;
use anyhow::anyhow;
use s3lite_service_core::prelude::{Error, Result};
use base64::Engine as _;
use s3lite_service_core::internal::logger::ReqInfoPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::Store as _;
use s3lite_service_core::prelude::Type as _;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

/// The outcome of the probe of one endpoint.
pub struct TargetHealth {
    pub endpoint: ::url::Url,
    pub online: bool,
    pub error: Option<Error>,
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
        let (sender, receiver) = mpsc::channel(servers.len().max(1));
        for server in servers {
            let (sender, http, ctx) = (sender.clone(), self.http.clone(), ctx.clone());
            tokio::spawn(async move {
                let _ = sender.send(probe(&http, &ctx, &server).await).await;
            });
        }
        receiver
    }
}

async fn probe(http: &reqwest::Client, ctx: &CancellationToken, server: &admin_types::ServerProperties) -> TargetHealth {
    let scheme = if server.scheme.is_empty() { "http" } else { server.scheme.as_str() };
    let url = match ::url::Url::parse(&format!("{scheme}://{}/minio/health/live", server.endpoint)) {
        Ok(url) => url,
        Err(err) => return TargetHealth { endpoint: ::url::Url::parse("http://invalid").expect("a constant URL"), online: false, error: Some(err.into()) },
    };
    let sent = tokio::select! {
        () = ctx.cancelled() => Err(anyhow!("context canceled")),
        sent = http.get(url.clone()).send() => sent.map_err(anyhow::Error::from),
    };
    match sent {
        Ok(response) => TargetHealth { endpoint: url, online: response.status().as_u16() == 200, error: None },
        Err(err) => TargetHealth { endpoint: url, online: false, error: Some(err) },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    /// A server that answers every request with `status`.
    async fn serve(status: &'static str) -> std::net::SocketAddr {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(accept(listener, status));
        address
    }

    async fn accept(listener: tokio::net::TcpListener, status: &'static str) {
        while let Ok((connection, _)) = listener.accept().await {
            tokio::spawn(answer(connection, status));
        }
    }

    async fn answer(mut connection: tokio::net::TcpStream, status: &'static str) {
        let mut buffer = [0u8; 1024];
        let _ = connection.read(&mut buffer).await;
        let _ = connection.write_all(format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").as_bytes()).await;
    }

    fn server(address: &std::net::SocketAddr, scheme: &str) -> admin_types::ServerProperties {
        admin_types::ServerProperties { endpoint: address.to_string(), scheme: scheme.to_string(), ..Default::default() }
    }

    #[tokio::test]
    async fn a_target_that_answers_200_is_online() {
        let address = serve("200 OK").await;
        let mut receiver = HealthClient::new().unwrap().alive(&CancellationToken::new(), vec![server(&address, "")]);
        let report = receiver.recv().await.unwrap();
        assert!(report.online && report.error.is_none());
        assert_eq!(report.endpoint.path(), "/minio/health/live");
    }

    #[tokio::test]
    async fn a_target_that_answers_anything_else_is_offline_without_an_error() {
        let address = serve("503 Service Unavailable").await;
        let report = HealthClient::new().unwrap().alive(&CancellationToken::new(), vec![server(&address, "http")]).recv().await.unwrap();
        assert!(!report.online && report.error.is_none());
    }

    #[tokio::test]
    async fn a_target_nobody_listens_on_and_a_bad_endpoint_carry_the_error() {
        let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
        let client = HealthClient::new().unwrap();
        let report = client.alive(&CancellationToken::new(), vec![server(&free, "http")]).recv().await.unwrap();
        assert!(!report.online && report.error.is_some());
        let bad = admin_types::ServerProperties { endpoint: "bad host:1".into(), ..Default::default() };
        let report = client.alive(&CancellationToken::new(), vec![bad]).recv().await.unwrap();
        assert!(!report.online && report.error.is_some());
    }

    #[tokio::test]
    async fn the_probes_of_several_targets_all_report_and_no_target_means_no_report() {
        let (up, down) = (serve("200 OK").await, serve("500 Internal Server Error").await);
        let client = HealthClient::new().unwrap();
        let mut receiver = client.alive(&CancellationToken::new(), vec![server(&up, ""), server(&down, "")]);
        let mut online = [receiver.recv().await.unwrap().online, receiver.recv().await.unwrap().online];
        online.sort();
        assert_eq!(online, [false, true]);
        assert!(client.alive(&CancellationToken::new(), vec![]).recv().await.is_none());
    }

    #[tokio::test]
    async fn a_canceled_probe_reports_the_cancellation() {
        let (ctx, silent) = (CancellationToken::new(), tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap());
        let address = silent.local_addr().unwrap();
        ctx.cancel();
        let report = HealthClient::new().unwrap().alive(&ctx, vec![server(&address, "")]).recv().await.unwrap();
        assert!(!report.online && report.error.is_some_and(|err| err.to_string().contains("canceled")));
    }
}
