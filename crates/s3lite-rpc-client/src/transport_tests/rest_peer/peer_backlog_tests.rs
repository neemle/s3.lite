use super::*;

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
