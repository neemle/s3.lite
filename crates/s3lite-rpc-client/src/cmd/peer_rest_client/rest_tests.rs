use super::*;
use crate::admin_types::{DriveSpeedTestOpts, DriveSpeedTestResult, ReplicationMRF};
use crate::internal::{grid, rest};
use crate::pkg::net;
use crate::rpc_test_support::{response, RestFixture, PEER, PEER_HOST};
use anyhow::Result;
use s3lite_rpc_proto::cmd::*;
use std::collections::HashMap;
use std::io::{self, Read};
use std::sync::Arc;

fn peer(transport: impl rest::RoundTripper + 'static) -> PeerRESTClient {
    PeerRESTClient {
        host: net::parse_host(PEER_HOST).unwrap(), grid_host: PEER.into(), grid_conn: Box::new(|| None),
        rest_client: Arc::new(rest::new_client(&format!("{PEER}{PEER_REST_PATH}").parse().unwrap(), Arc::new(transport), None)),
    }
}

fn path(request: &rest::HttpRequest) -> &str {
    request.url.path().strip_prefix(PEER_REST_PATH.get()).unwrap()
}

fn read_body(request: &mut rest::HttpRequest) -> Result<Vec<u8>> {
    let mut body = Vec::new();
    if let Some(body_reader) = request.body.as_mut() {
        body_reader.read_to_end(&mut body)?;
    }
    Ok(body)
}

fn profile_reply(request: rest::HttpRequest) -> Result<rest::HttpResponse> {
    let query = request.url.query_pairs().into_owned().collect::<HashMap<_, _>>();
    assert_eq!(request.method, "POST");
    match path(&request) {
        PEER_REST_METHOD_START_PROFILING => {
            assert_eq!(query[PEER_REST_PROFILER], "cpu");
            Ok(response(200, Vec::new()))
        }
        PEER_REST_METHOD_DOWNLOAD_PROFILING_DATA => {
            let data = HashMap::from([("archive.cpu".to_string(), vec![0u8, 0xfa, 1])]);
            Ok(response(200, gob(&data)))
        }
        other => panic!("unexpected profiling request {other}"),
    }
}

fn gob(value: &impl serde::Serialize) -> Vec<u8> {
    let mut body = Vec::new();
    crate::gob::new_encoder(&mut body).encode_value(value).unwrap();
    body
}

#[tokio::test]
async fn peer_profiling_sends_the_profiler_and_reads_the_binary_profile() {
    let peer = peer(RestFixture(profile_reply));
    let ctx = grid::Ctx::background();
    peer.start_profiling(&ctx, "cpu").await.unwrap();
    let data = peer.download_profile_data(&ctx).await.unwrap();
    assert_eq!(data["archive.cpu"], [0, 0xfa, 1]);
}

fn binary_reply(mut request: rest::HttpRequest) -> Result<rest::HttpResponse> {
    let body = read_body(&mut request)?;
    let query = request.url.query_pairs().into_owned().collect::<HashMap<_, _>>();
    match path(&request) {
        PEER_REST_METHOD_VERIFY_BINARY => {
            assert_eq!(query[PEER_RESTURL], "https://releases.example/s3lite.bin");
            assert_eq!(query[PEER_REST_SHA256_SUM], "ab".repeat(32));
            assert_eq!(query[PEER_REST_RELEASE_INFO], "release-2026-12");
            assert_eq!(body, b"release binary");
        }
        PEER_REST_METHOD_COMMIT_BINARY => {
            assert!(query.is_empty());
            assert!(body.is_empty());
        }
        PEER_REST_METHOD_DEV_NULL => assert_eq!(body, b"benchmark data"),
        other => panic!("unexpected binary request {other}"),
    }
    Ok(response(200, b"discarded service reply".to_vec()))
}

#[tokio::test]
async fn peer_binary_operations_send_the_release_and_netperf_sink_drains_its_reply() {
    let peer = peer(RestFixture(binary_reply));
    let ctx = grid::Ctx::background();
    let url = s3lite_urlkit::URL { scheme: "https".into(), host: "releases.example".into(), path: "/s3lite.bin".into(), ..Default::default() };
    let release = BinaryRelease { url: &url, sha256_sum: &[0xab; 32], release_info: "release-2026-12" };
    peer.verify_binary(&ctx, &release, rest::RequestBody::Buffer("release binary".into())).await.unwrap();
    peer.commit_binary(&ctx).await.unwrap();
    peer.dev_null(&ctx, rest::RequestBody::Buffer("benchmark data".into())).await.unwrap();
}

fn drive_speed_reply(request: rest::HttpRequest) -> Result<rest::HttpResponse> {
    assert_eq!(path(&request), PEER_REST_METHOD_DRIVE_SPEED_TEST);
    let query = request.url.query_pairs().into_owned().collect::<HashMap<_, _>>();
    assert_eq!(query["blocksize"], "4096");
    assert_eq!(query["filesize"], "8192");
    let result = DriveSpeedTestResult { endpoint: PEER.into(), version: "2026-12".into(), ..Default::default() };
    let body = match query.get("serial").map(String::as_str) {
        Some("true") => [[32, 32, 0].as_slice(), &gob(&result)].concat(),
        None => b"\x20\x01drive is busy".to_vec(),
        value => panic!("unexpected serial option {value:?}"),
    };
    Ok(response(200, body))
}

#[tokio::test]
async fn drive_metrics_decode_heartbeat_framing_and_preserve_report_errors() {
    let client = peer(RestFixture(drive_speed_reply));
    let ctx = grid::Ctx::background();
    let mut options = DriveSpeedTestOpts { serial: true, block_size: 4096, file_size: 8192, ..Default::default() };
    assert_eq!(client.drive_speed_test(&ctx, options.clone()).await.unwrap().endpoint, PEER);
    options.serial = false;
    assert_eq!(client.drive_speed_test(&ctx, options.clone()).await.unwrap_err().to_string(), "drive is busy");

    let peer = peer(RestFixture(|_| {
        let failed = DriveSpeedTestResult { error: "disk became unavailable".into(), ..Default::default() };
        Ok(response(200, [[0].as_slice(), &gob(&failed)].concat()))
    }));
    assert_eq!(peer.drive_speed_test(&ctx, options).await.unwrap_err().to_string(), "disk became unavailable");
}

fn mrf_bytes() -> Vec<u8> {
    let first = ReplicationMRF { bucket: "archive".into(), object: "first".into(), ..Default::default() };
    let second = ReplicationMRF { object: "second".into(), retry_count: 3, ..first.clone() };
    let mut body = Vec::new();
    let mut encoder = crate::gob::new_encoder(&mut body);
    encoder.encode_value(&first).unwrap();
    encoder.encode_value(&second).unwrap();
    body
}

#[tokio::test]
async fn the_replication_backlog_stream_delivers_entries_then_closes_at_eof() {
    let peer = peer(RestFixture(|request: rest::HttpRequest| {
        assert_eq!(path(&request), PEER_REST_METHOD_GET_REPLICATION_MRF);
        assert_eq!(request.url.query(), Some("bucket=archive"));
        Ok(response(200, mrf_bytes()))
    }));
    let ctx = grid::Ctx::background();
    let mut entries = peer.get_replication_mrf(&ctx, "archive").await.unwrap();
    assert_eq!(entries.recv().await.unwrap().object, "first");
    assert_eq!(entries.recv().await.unwrap().retry_count, 3);
    assert!(entries.recv().await.is_none());
    drop(peer.get_replication_mrf(&ctx, "archive").await.unwrap());
    tokio::task::yield_now().await;
}

#[tokio::test]
async fn peer_rest_preserves_service_refusals_and_classifies_connection_failures() {
    let ctx = grid::Ctx::background();
    let offline = peer(RestFixture(|_| Err(io::Error::from(io::ErrorKind::ConnectionRefused).into())));
    let unavailable = offline.start_profiling(&ctx, "cpu").await.unwrap_err();
    assert_eq!(unavailable.downcast_ref(), Some(&PeerReachError::PeerNotReachable));
    let refused = peer(RestFixture(|_| Ok(response(403, b"profiling disabled".to_vec()))));
    assert_eq!(refused.start_profiling(&ctx, "cpu").await.unwrap_err().to_string(), "profiling disabled");
}
