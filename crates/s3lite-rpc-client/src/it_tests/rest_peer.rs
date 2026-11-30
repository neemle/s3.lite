//! `peerRESTClient` over REST: request shape, auth, the not-reachable mapping and the closed / offline states.
use s3lite_admin_types as admin;
use s3lite_ctx::Ctx;
use s3lite_grid::internal::grid;
use crate::cmd::*;
use s3lite_rpc_proto::cmd::*;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub(super) struct ScriptedHost(pub(super) Arc<dyn s3lite_http::internal::http::RoundTripper>);

impl crate::RpcClientHost for ScriptedHost {
    fn internode_transport(&self) -> Option<Arc<dyn s3lite_http::internal::http::RoundTripper>> {
        Some(self.0.clone())
    }
}

fn gctx() -> grid::Ctx {
    grid::Ctx::from(Ctx::background().to_token())
}

#[tokio::test]
async fn econnrefused_is_reported_as_an_unreachable_peer() {
    let mut transport = s3lite_http::internal::http::Transport::default();
    transport.dial_context = Some(Arc::new(|_, _, _| {
        Box::pin(async { Err(std::io::Error::from(std::io::ErrorKind::ConnectionRefused).into()) })
    }));
    let host = Arc::new(ScriptedHost(Arc::new(transport)));
    let client = new_peer_rest_client(&s3lite_kernel::domain::kernel::net::must_parse_host("peer.test:9000"), "", host);
    let err = client.commit_binary(&gctx()).await.unwrap_err();
    assert!(matches!(err.downcast_ref::<PeerReachError>(), Some(PeerReachError::PeerNotReachable)));
}

#[tokio::test]
async fn a_peer_request_uses_its_host_internode_transport() {
    let dial_calls = Arc::new(Mutex::new(Vec::new()));
    let captured = dial_calls.clone();
    let mut transport = s3lite_http::internal::http::Transport::default();
    transport.dial_context = Some(Arc::new(move |_ctx, network, address| {
        captured.lock().unwrap().push((network, address));
        Box::pin(async { Err(anyhow::anyhow!("scripted in-memory dial failure")) })
    }));
    let host: Arc<dyn crate::RpcClientHost> = Arc::new(ScriptedHost(Arc::new(transport)));
    let client = new_peer_rest_client(
        &s3lite_kernel::domain::kernel::net::must_parse_host("127.0.0.1:9000"),
        "",
        host,
    );

    let error = client.commit_binary(&gctx()).await.unwrap_err();

    assert_eq!(
        *dial_calls.lock().unwrap(),
        vec![("tcp".to_string(), "127.0.0.1:9000".to_string())],
        "the injected transport receives the peer target without opening a socket"
    );
    assert!(error.to_string().contains("scripted in-memory dial failure"), "{error}");
}

pub(super) struct InMemoryRequest {
    pub(super) first_line: String,
    pub(super) body: Vec<u8>,
}

pub(super) fn in_memory_http_peer(
    reply_status: u16,
    reply_body: Vec<u8>,
) -> (Arc<dyn crate::RpcClientHost>, tokio::sync::oneshot::Receiver<InMemoryRequest>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let (request_tx, request_rx) = tokio::sync::oneshot::channel();
    let request_tx = Arc::new(Mutex::new(Some(request_tx)));
    let mut transport = s3lite_http::internal::http::Transport::default();
    transport.tls_client_config = Some(Box::new(s3lite_http::internal::http::TlsConfig {
        root_c_as: Some(s3lite_http::pkg::certs::new_cert_pool().to_root_cert_store()),
        ..Default::default()
    }));
    transport.dial_context = Some(Arc::new(move |_ctx, _network, _address| {
        let request_tx = request_tx.clone();
        let reply_body = reply_body.clone();
        Box::pin(async move {
            let (client, mut peer) = tokio::io::duplex(4096);
            tokio::spawn(async move {
                let mut request = Vec::new();
                let mut chunk = [0; 1024];
                let headers_end = loop {
                    if let Some(end) = request.windows(4).position(|window| window == b"\r\n\r\n") {
                        break end + 4;
                    }
                    let count = peer.read(&mut chunk).await.unwrap();
                    assert_ne!(count, 0, "request ended before its headers");
                    request.extend_from_slice(&chunk[..count]);
                };
                let headers = std::str::from_utf8(&request[..headers_end]).unwrap();
                let first_line = headers.lines().next().unwrap().to_string();
                let body_len = headers.lines().filter_map(|line| line.split_once(':'))
                    .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
                    .map_or(0, |(_, value)| value.trim().parse::<usize>().unwrap());
                let request_end = headers_end + body_len;
                while request.len() < request_end {
                    let count = peer.read(&mut chunk).await.unwrap();
                    assert_ne!(count, 0, "request ended before its body");
                    request.extend_from_slice(&chunk[..count]);
                }
                if let Some(tx) = request_tx.lock().unwrap().take() {
                    let _ = tx.send(InMemoryRequest { first_line, body: request[headers_end..request_end].to_vec() });
                }
                let reason = if reply_status == 200 { "OK" } else { "Service Unavailable" };
                let response = format!(
                    "HTTP/1.1 {reply_status} {reason}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    reply_body.len()
                );
                peer.write_all(response.as_bytes()).await.unwrap();
                peer.write_all(&reply_body).await.unwrap();
                peer.shutdown().await.unwrap();
            });
            Ok(Box::new(client) as s3lite_http::internal::http::Conn)
        })
    }));
    (Arc::new(ScriptedHost(Arc::new(transport))), request_rx)
}

fn memory_peer_with_reply(
    status: u16,
    bytes: Vec<u8>,
) -> (PeerRESTClient, tokio::sync::oneshot::Receiver<InMemoryRequest>) {
    let (host, request) = in_memory_http_peer(status, bytes);
    let address = s3lite_kernel::domain::kernel::net::must_parse_host("peer.test:9000");
    (new_peer_rest_client(&address, "", host), request)
}

fn gob_body<T: serde::Serialize>(value: &T) -> Vec<u8> {
    let mut bytes = Vec::new();
    crate::gob::new_encoder(&mut bytes).encode_value(value).unwrap();
    bytes
}

#[tokio::test]
async fn download_profile_data_decodes_gob_over_the_injected_stream() {
    let profiles = HashMap::from([
        ("cpu".to_string(), b"cpu-profile".to_vec()),
        ("heap".to_string(), vec![0, 1, 2, 255]),
    ]);
    let (client, request_rx) = memory_peer_with_reply(200, gob_body(&profiles));

    let downloaded = client.download_profile_data(&gctx()).await.unwrap();

    assert_eq!(downloaded, profiles);
    assert_eq!(
        request_rx.await.unwrap().first_line,
        format!("POST {PEER_REST_PATH}{PEER_REST_METHOD_DOWNLOAD_PROFILING_DATA} HTTP/1.1")
    );
}

#[tokio::test]
async fn download_profile_data_returns_the_peer_http_error() {
    let (client, request_rx) = memory_peer_with_reply(503, b"profiling is unavailable".to_vec());

    let error = client.download_profile_data(&gctx()).await.unwrap_err();

    assert!(error.to_string().contains("profiling is unavailable"), "{error}");
    assert_eq!(
        request_rx.await.unwrap().first_line,
        format!("POST {PEER_REST_PATH}{PEER_REST_METHOD_DOWNLOAD_PROFILING_DATA} HTTP/1.1")
    );
}

#[tokio::test]
async fn start_profiling_posts_an_encoded_profiler_selection_without_a_body() {
    let (client, request) = memory_peer_with_reply(200, Vec::new());
    client.start_profiling(&gctx(), "cpu,mem").await.unwrap();
    let request = request.await.unwrap();
    assert_eq!(request.first_line, format!("POST {PEER_REST_PATH}{PEER_REST_METHOD_START_PROFILING}?profiler=cpu%2Cmem HTTP/1.1"));
    assert!(request.body.is_empty());
}

#[tokio::test]
async fn dev_null_posts_the_exact_buffer_and_returns_a_peer_refusal() {
    use s3lite_http::internal::rest::RequestBody;

    let bytes = bytes::Bytes::from_static(&[0, 0xff, b'\r', b'\n', b'x']);
    let (client, request) = memory_peer_with_reply(200, Vec::new());
    client.dev_null(&gctx(), RequestBody::Buffer(bytes.clone())).await.unwrap();
    let request = request.await.unwrap();
    assert_eq!(request.first_line, format!("POST {PEER_REST_PATH}{PEER_REST_METHOD_DEV_NULL} HTTP/1.1"));
    assert_eq!(request.body.as_slice(), bytes.as_ref());

    let (client, request) = memory_peer_with_reply(503, b"diagnostic unavailable".to_vec());
    let error = client.dev_null(&gctx(), RequestBody::Buffer(bytes.clone())).await.unwrap_err();
    assert_eq!(error.to_string(), "diagnostic unavailable");
    assert_eq!(request.await.unwrap().body.as_slice(), bytes.as_ref());
}

#[tokio::test]
async fn verify_and_commit_binary_use_separate_peer_routes() {
    use s3lite_http::internal::rest::RequestBody;

    let (verify, upload) = memory_peer_with_reply(200, Vec::new());
    let url = s3lite_urlkit::parse_text("https://example.invalid/binary").unwrap();
    let release = BinaryRelease { url: &url, sha256_sum: &[0, 0xab, 0xff], release_info: "test release" };
    verify.verify_binary(&gctx(), &release, RequestBody::Buffer(bytes::Bytes::from_static(b"sample\0body")))
        .await.unwrap();
    let upload = upload.await.unwrap();
    assert_eq!(
        upload.first_line,
        format!("POST {PEER_REST_PATH}{PEER_REST_METHOD_VERIFY_BINARY}?releaseinfo=test+release&sha256sum=00abff&url=https%3A%2F%2Fexample.invalid%2Fbinary HTTP/1.1")
    );
    assert_eq!(upload.body, b"sample\0body");

    let (commit, confirmation) = memory_peer_with_reply(200, Vec::new());
    commit.commit_binary(&gctx()).await.unwrap();
    let confirmation = confirmation.await.unwrap();
    assert_eq!(confirmation.first_line, format!("POST {PEER_REST_PATH}{PEER_REST_METHOD_COMMIT_BINARY} HTTP/1.1"));
    assert!(confirmation.body.is_empty());
}

#[tokio::test]
async fn drive_speed_test_decodes_each_drive_after_the_keepalive_prefix() {
    let expected = admin::DriveSpeedTestResult {
        version: "v1".to_string(),
        endpoint: "peer.test:9000".to_string(),
        drive_perf: vec![
            admin::DrivePerf { path: "drive-a".into(), read_throughput: 300, write_throughput: 200, ..Default::default() },
            admin::DrivePerf { path: "drive-b".into(), error: "read unavailable".into(), ..Default::default() },
        ],
        ..Default::default()
    };
    let mut payload = vec![b' ', b' ', 0];
    payload.extend_from_slice(&gob_body(&expected));
    let (client, request) = memory_peer_with_reply(200, payload);
    let options = admin::DriveSpeedTestOpts { serial: true, block_size: 4096, file_size: 8192 };
    let result = client.drive_speed_test(&gctx(), options).await.unwrap();
    assert_eq!(result, expected);
    assert_eq!(
        request.await.unwrap().first_line,
        format!("POST {PEER_REST_PATH}{PEER_REST_METHOD_DRIVE_SPEED_TEST}?blocksize=4096&filesize=8192&serial=true HTTP/1.1")
    );
}

#[tokio::test]
async fn drive_speed_test_distinguishes_http_protocol_and_reported_failures() {
    let mut report = vec![b' ', 0];
    report.extend_from_slice(&gob_body(&admin::DriveSpeedTestResult { error: "drive benchmark refused".into(), ..Default::default() }));
    for (status, payload, text) in [
        (503, b"service unavailable".to_vec(), "service unavailable"),
        (200, vec![b' ', b' '], "EOF"),
        (200, [b" \x01".as_slice(), b"drive is busy"].concat(), "drive is busy"),
        (200, vec![b' ', 7], "unexpected filler byte: 7"),
        (200, report, "drive benchmark refused"),
    ] {
        let (client, request) = memory_peer_with_reply(status, payload);
        let options = admin::DriveSpeedTestOpts { serial: false, block_size: 512, file_size: 4096 };
        let error = client.drive_speed_test(&gctx(), options).await.unwrap_err();
        assert_eq!(error.to_string(), text);
        assert_eq!(
            request.await.unwrap().first_line,
            format!("POST {PEER_REST_PATH}{PEER_REST_METHOD_DRIVE_SPEED_TEST}?blocksize=512&filesize=4096 HTTP/1.1")
        );
    }

    let (client, request) = memory_peer_with_reply(200, vec![b' ', 0]);
    let error = client.drive_speed_test(&gctx(), admin::DriveSpeedTestOpts::default()).await.unwrap_err();
    assert!(error.to_string().contains("EOF"), "{error:#}");
    assert_eq!(
        request.await.unwrap().first_line,
        format!("POST {PEER_REST_PATH}{PEER_REST_METHOD_DRIVE_SPEED_TEST}?blocksize=0&filesize=0 HTTP/1.1")
    );
}

#[tokio::test]
async fn netperf_posts_a_duration_and_keeps_the_nodes_reported_counters() {
    let report = admin::NetperfNodeResult {
        endpoint: "peer.test:9000".to_string(),
        tx: 1 << 40,
        rx: 27,
        error: "partial sample".to_string(),
    };
    let (client, request) = memory_peer_with_reply(200, gob_body(&report));
    assert_eq!(client.netperf(&gctx(), Duration::from_millis(1500)).await.unwrap(), report);
    assert_eq!(
        request.await.unwrap().first_line,
        format!("POST {PEER_REST_PATH}{PEER_REST_METHOD_NETPERF}?duration=1.5s HTTP/1.1")
    );

    let (malformed, request) = memory_peer_with_reply(200, Vec::new());
    let error = malformed.netperf(&gctx(), Duration::ZERO).await.unwrap_err();
    assert!(error.to_string().contains("EOF"), "{error:#}");
    assert_eq!(
        request.await.unwrap().first_line,
        format!("POST {PEER_REST_PATH}{PEER_REST_METHOD_NETPERF}?duration=0s HTTP/1.1")
    );
}

#[tokio::test]
async fn replication_backlog_posts_the_bucket_and_streams_typed_results_until_eof() {
    let first = admin::ReplicationMRF {
        node_name: "first".into(), bucket: "bucket".into(), object: "one".into(),
        version_id: "v1".into(), retry_count: 2, err: "waiting".into(),
    };
    let second = admin::ReplicationMRF { node_name: "second".into(), object: "two".into(), version_id: "v2".into(), ..first.clone() };
    let mut body = Vec::new();
    let mut encoder = crate::gob::new_encoder(&mut body);
    encoder.encode_value(&first).unwrap();
    encoder.encode_value(&second).unwrap();
    let (client, request) = memory_peer_with_reply(200, body);
    let mut stream = client.get_replication_mrf(&gctx(), "bucket").await.unwrap();
    assert_eq!(stream.recv().await, Some(first));
    assert_eq!(stream.recv().await, Some(second));
    assert!(stream.recv().await.is_none());
    assert_eq!(
        request.await.unwrap().first_line,
        format!("POST {PEER_REST_PATH}{PEER_REST_METHOD_GET_REPLICATION_MRF}?bucket=bucket HTTP/1.1")
    );

    let (empty, request) = memory_peer_with_reply(200, Vec::new());
    assert!(empty.get_replication_mrf(&gctx(), "empty").await.unwrap().recv().await.is_none());
    assert_eq!(
        request.await.unwrap().first_line,
        format!("POST {PEER_REST_PATH}{PEER_REST_METHOD_GET_REPLICATION_MRF}?bucket=empty HTTP/1.1")
    );
}

#[tokio::test]
async fn canceling_a_replication_backlog_leaves_the_buffered_record_and_stops_forwarding() {
    let first = admin::ReplicationMRF { bucket: "backlog".into(), object: "buffered".into(), ..Default::default() };
    let next = admin::ReplicationMRF { bucket: "backlog".into(), object: "waiting".into(), ..Default::default() };
    let mut body = Vec::new();
    let mut encoder = crate::gob::new_encoder(&mut body);
    encoder.encode_value(&first).unwrap();
    encoder.encode_value(&next).unwrap();
    let (client, request) = memory_peer_with_reply(200, body);
    let ctx = gctx();
    let mut stream = client.get_replication_mrf(&ctx, "backlog").await.unwrap();
    assert_eq!(
        request.await.unwrap().first_line,
        format!("POST {PEER_REST_PATH}{PEER_REST_METHOD_GET_REPLICATION_MRF}?bucket=backlog HTTP/1.1")
    );
    for _ in 0..8 {
        if !stream.is_empty() {
            break;
        }
        tokio::task::yield_now().await;
    }
    assert_eq!(stream.len(), 1);
    assert!(!stream.is_closed());

    ctx.cancel();
    for _ in 0..8 {
        if stream.is_closed() {
            break;
        }
        tokio::task::yield_now().await;
    }
    assert!(stream.is_closed());
    assert_eq!(stream.recv().await, Some(first));
    assert!(stream.recv().await.is_none());
}

#[tokio::test]
async fn closing_a_backlog_receiver_rejects_later_records_and_preserves_the_buffered_one() {
    let first = admin::ReplicationMRF { bucket: "reports".into(), object: "year/first.csv".into(), ..Default::default() };
    let next = admin::ReplicationMRF { bucket: "reports".into(), object: "year/second.csv".into(), ..Default::default() };
    let mut body = Vec::new();
    let mut encoder = crate::gob::new_encoder(&mut body);
    encoder.encode_value(&first).unwrap();
    encoder.encode_value(&next).unwrap();
    let (client, request) = memory_peer_with_reply(200, body);
    let mut stream = client.get_replication_mrf(&gctx(), "reports").await.unwrap();
    assert!(request.await.unwrap().first_line.contains("bucket=reports"));
    tokio::time::timeout(Duration::from_secs(5), async {
        while stream.is_empty() {
            tokio::task::yield_now().await;
        }
    }).await.unwrap();
    stream.close();
    tokio::task::yield_now().await;
    assert_eq!(stream.recv().await, Some(first));
    assert!(stream.recv().await.is_none());
}

fn peer_waiting_for_grid() -> (PeerRESTClient, tokio::sync::oneshot::Receiver<InMemoryRequest>) {
    let (host, request) = in_memory_http_peer(200, Vec::new());
    let address = s3lite_kernel::domain::kernel::net::must_parse_host("peer.test:9000");
    (new_peer_rest_client(&address, "http://peer.test:9000", host), request)
}

fn assert_grid_disconnected<T>(result: anyhow::Result<T>) {
    let error = result.err().expect("this operation requires a grid connection");
    assert_eq!(grid::is_remote_err(&error), Some((*grid::ERR_DISCONNECTED).clone()));
}

#[tokio::test]
async fn required_peer_queries_report_disconnected_while_the_grid_is_unavailable() {
    let (client, mut request) = peer_waiting_for_grid();
    let ctx = gctx();

    assert!(client.rest_client.is_online());
    assert!(!client.is_online());
    assert_grid_disconnected(client.local_storage_info(&ctx, true).await);
    assert_grid_disconnected(client.server_info(&ctx, false).await);
    assert_grid_disconnected(client.get_bucket_stats(&ctx, "reports").await);
    assert_grid_disconnected(client.get_all_bucket_stats(&ctx).await);
    assert_grid_disconnected(client.background_heal_status(&ctx).await);
    assert_grid_disconnected(client.get_mem_info(&ctx).await);
    assert_grid_disconnected(client.get_os_info(&ctx).await);
    assert_grid_disconnected(client.get_cp_us(&ctx).await);
    assert_grid_disconnected(client.get_net_info(&ctx).await);
    assert_grid_disconnected(client.get_partitions(&ctx).await);
    assert_grid_disconnected(client.get_proc_info(&ctx).await);
    assert_grid_disconnected(client.get_se_linux_info(&ctx).await);
    assert_grid_disconnected(client.get_sys_errors(&ctx).await);
    assert_grid_disconnected(client.load_group(&ctx, "report-readers").await);
    assert!(matches!(request.try_recv(), Err(tokio::sync::oneshot::error::TryRecvError::Empty)));
}

#[tokio::test]
async fn best_effort_peer_notifications_complete_without_contacting_rest_when_grid_is_missing() {
    use s3lite_types::reloc::iam::REG_USER;

    let (client, mut request) = peer_waiting_for_grid();
    let ctx = gctx();

    client.load_bucket_metadata(&ctx, "reports").await.unwrap();
    client.delete_bucket_metadata(&ctx, "reports").await.unwrap();
    client.load_policy(&ctx, "report-reading").await.unwrap();
    client.delete_policy(&ctx, "report-reading").await.unwrap();
    client.load_policy_mapping(&ctx, "report-readers", REG_USER, true).await.unwrap();
    client.reload_site_replication_config(&ctx).await.unwrap();
    client.load_transition_tier_config(&ctx).await.unwrap();
    client.reload_pool_meta(&ctx).await.unwrap();
    client.load_rebalance_meta(&ctx, true).await.unwrap();
    client.stop_rebalance(&ctx).await.unwrap();
    client.delete_upload_id(&ctx, "completed-upload").await.unwrap();
    assert!(matches!(request.try_recv(), Err(tokio::sync::oneshot::error::TryRecvError::Empty)));
    assert!(client.rest_client.is_online());
}

#[tokio::test]
async fn closing_a_peer_stops_local_rest_calls_before_the_transport() {
    use s3lite_http::internal::rest::{ERR_CLIENT_CLOSED, NetworkError};

    let (client, mut request) = peer_waiting_for_grid();
    client.close().unwrap();
    assert!(!client.rest_client.is_online());

    let error = client.commit_binary(&gctx()).await.unwrap_err();
    let closed = error.downcast_ref::<NetworkError>().expect("the local REST closure remains typed");
    assert_eq!(closed.err.to_string(), ERR_CLIENT_CLOSED);
    assert!(matches!(request.try_recv(), Err(tokio::sync::oneshot::error::TryRecvError::Empty)));
}

#[tokio::test]
async fn a_closed_peer_refuses_requests_before_starting_http_or_opening_a_stream() {
    use s3lite_http::internal::rest::{ERR_CLIENT_CLOSED, RequestBody};

    let (client, mut request) = peer_waiting_for_grid();
    client.close().unwrap();
    let ctx = gctx();
    let url = s3lite_urlkit::parse_text("https://releases.example.test/binary").unwrap();
    let release = BinaryRelease { url: &url, sha256_sum: &[0; 32], release_info: "stable" };
    let errors = [
        client.start_profiling(&ctx, "cpu").await.unwrap_err(),
        client.verify_binary(&ctx, &release, RequestBody::Buffer(bytes::Bytes::from_static(b"release"))).await.unwrap_err(),
        client.netperf(&ctx, Duration::from_secs(1)).await.unwrap_err(),
        client.get_replication_mrf(&ctx, "reports").await.unwrap_err(),
    ];
    for error in errors {
        assert_eq!(error.to_string(), ERR_CLIENT_CLOSED);
    }
    assert!(matches!(request.try_recv(), Err(tokio::sync::oneshot::error::TryRecvError::Empty)));
}

#[tokio::test(start_paused = true)]
async fn peer_health_distinguishes_an_application_refusal_from_a_closing_server() {
    for (status, body, expected_online) in [
        (200, b"ready".as_slice(), true),
        (503, b"maintenance pending".as_slice(), true),
        (503, b"http: Server closed".as_slice(), false),
    ] {
        let (client, request) = memory_peer_with_reply(status, body.to_vec());
        let health = client.rest_client.health_check_fn.as_ref().expect("the peer's independent health callback");
        assert_eq!(health().await, expected_online, "{status} {}", String::from_utf8_lossy(body));

        let request = request.await.unwrap();
        assert_eq!(request.first_line, format!("POST {PEER_REST_PATH}{PEER_REST_METHOD_HEALTH} HTTP/1.1"));
        assert!(request.body.is_empty());
        assert!(client.rest_client.is_online(), "the probe has its own REST client state");
    }
}
