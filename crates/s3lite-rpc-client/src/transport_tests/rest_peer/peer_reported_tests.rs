use super::*;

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
