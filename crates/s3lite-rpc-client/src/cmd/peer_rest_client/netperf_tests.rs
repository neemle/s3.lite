use super::PeerRESTClient;
use crate::admin_types::NetperfNodeResult;
use crate::internal::{grid, rest};
use crate::pkg::net;
use anyhow::Result;
use std::io::Cursor;
use std::sync::Arc;
use std::time::Duration;

struct BenchmarkTransport;

#[async_trait::async_trait]
impl rest::RoundTripper for BenchmarkTransport {
    async fn round_trip(&self, request: rest::HttpRequest) -> Result<rest::HttpResponse> {
        assert_eq!(request.url.query(), Some("duration=2s"));
        anyhow::ensure!(!request.context().is_cancelled(), "network benchmark cancelled");
        let mut body = Vec::new();
        crate::gob::new_encoder(&mut body).encode_value(&NetperfNodeResult::default())?;
        Ok(rest::HttpResponse {
            status: "200 OK".into(),
            status_code: 200,
            header: Default::default(),
            body: Box::new(rest::NopCloser(Cursor::new(body))),
        })
    }
}

#[tokio::test]
async fn a_cancelled_network_benchmark_passes_its_cancellation_to_the_transport() {
    let target = "http://rpc-peer.example:9000".parse::<url::Url>().unwrap();
    let client = PeerRESTClient {
        host: net::parse_host("rpc-peer.example:9000").unwrap(),
        grid_host: target.to_string(),
        rest_client: Arc::new(rest::new_client(&target, Arc::new(BenchmarkTransport), None)),
        grid_conn: Box::new(|| None),
    };
    let ctx = grid::Ctx::background().child();
    let duration = Duration::from_secs(2);
    client.netperf(&ctx, duration).await.unwrap();
    ctx.cancel();
    let error = client.netperf(&ctx, duration).await.expect_err("a cancelled request must fail");
    assert!(error.to_string().contains("network benchmark cancelled"), "{error:#}");
}
