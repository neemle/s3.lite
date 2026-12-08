use crate::admin_types;
use tokio_util::sync::CancellationToken;
use crate::bucket_targets::health_client::HealthClient;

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
    assert_eq!(report.endpoint.path(), "/s3lite/health/live");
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
