use std::collections::HashMap;
use std::sync::Arc;

use s3lite_grid::internal::grid::{self, RoundTripper};
use s3lite_kernel::domain::kernel::net::must_parse_host;
use s3lite_kernel::internal::bucket::bandwidth::BucketBandwidthReport;
use s3lite_rpc_proto::cmd::{
    PEER_REST_BUCKET, PEER_REST_BUCKETS, PEER_REST_GROUP, PEER_REST_METRICS, PEER_REST_SIGNAL,
};
use s3lite_types::cmd::{BucketStats, BucketStatsMap};
use serde_json::json;

use super::peer_grid_tests::{diagnostic, peer_client};
use super::{GridPeer, grid_request};
use crate::cmd::{PeerOfflineError, SIGNAL_SERVICE_RPC, as_requester, new_peer_rest_client};
use crate::restore_capability::{
    NATIVE_RESTORE_CAPABILITY, PEER_REST_RESTORE_CAPABILITY, RestoreCapabilityPeer, RestorePeerClient,
};
use crate::{DefaultRpcClientHost, RpcClientHost};

#[tokio::test]
async fn restore_negotiation_uses_the_live_grid_connection_and_peer_protocol() {
    let mut peer = GridPeer::connect().await;
    let client = Arc::new(peer_client(&peer));
    let restore = RestorePeerClient {
        peer_rest_client: client.clone(),
    };
    assert_eq!(restore.restore_server(), client.host.string());
    let (key, connected) = restore.restore_connection();
    assert!(connected);
    assert!(!key.is_empty());

    let mut answer = grid::new_mss();
    answer.set(PEER_REST_RESTORE_CAPABILITY, NATIVE_RESTORE_CAPABILITY);
    let (result, _) = grid_request(
        &mut peer.wire,
        restore.restore_capability(&peer.ctx),
        grid::HANDLER_RESTORE_CAPABILITY,
        None,
        Ok(answer.marshal_msg(Vec::new()).unwrap()),
    )
    .await;
    assert_eq!(result.unwrap(), NATIVE_RESTORE_CAPABILITY);
    assert_eq!(restore.restore_connection(), (key, true));
    peer.manager.debug_msg(grid::DEBUG_SHUTDOWN, &[]);
    assert_eq!(restore.restore_connection(), (String::new(), false));
    client.close().unwrap();
    assert!(!client.is_online());
}

#[tokio::test]
async fn restore_negotiation_reports_the_peer_offline_before_grid_initialization() {
    let peer = Arc::new(new_peer_rest_client(
        &must_parse_host("node-b.example.test:9000"),
        "http://node-b.example.test:9000",
        Arc::new(DefaultRpcClientHost),
    ));
    let restore = RestorePeerClient { peer_rest_client: peer };
    assert_eq!(restore.restore_connection(), (String::new(), false));
    let failure = restore
        .restore_capability(&s3lite_ctx::Ctx::background())
        .await
        .unwrap_err();
    assert_eq!(
        failure.downcast_ref::<PeerOfflineError>(),
        Some(&PeerOfflineError::PeerOffline)
    );
}

struct TlsHost;

impl RpcClientHost for TlsHost {
    fn is_tls(&self) -> bool {
        true
    }
}

#[test]
fn peer_constructor_uses_the_local_clusters_tls_scheme() {
    let address = must_parse_host("node-b.example.test:9000");
    let peer = new_peer_rest_client(&address, "https://node-b.example.test:9000", Arc::new(TlsHost));
    assert_eq!(peer.rest_client.url.scheme(), "https");
    assert_eq!(peer.rest_client.url.host_str(), Some("node-b.example.test"));
    assert_eq!(peer.rest_client.url.port(), Some(9000));
}

#[tokio::test]
async fn storage_and_replication_reports_keep_the_request_scope_and_reported_totals() {
    let mut peer = GridPeer::connect().await;
    let client = peer_client(&peer);
    let ctx = grid::Ctx::from(peer.ctx.to_token());
    let (info, args) = diagnostic(
        &mut peer.wire,
        client.local_storage_info(&ctx, false),
        grid::HANDLER_STORAGE_INFO,
        json!({ "Disks": [{ "endpoint": peer.remote, "state": "offline" }] }),
    )
    .await;
    assert_eq!(args.get_value(PEER_REST_METRICS), "false");
    assert_eq!(info.disks.len(), 1);
    assert_eq!(info.disks[0].state, "offline");

    let stats = BucketStats {
        uptime: 3600,
        ..Default::default()
    };
    let (result, request) = grid_request(
        &mut peer.wire,
        client.get_bucket_stats(&ctx, "catalog"),
        grid::HANDLER_GET_BUCKET_STATS,
        None,
        Ok(stats.marshal_msg(Vec::new()).unwrap()),
    )
    .await;
    let mut fields = grid::new_mss();
    fields.unmarshal_msg(&request).unwrap();
    assert_eq!(fields.get_value(PEER_REST_BUCKET), "catalog");
    assert_eq!(result.unwrap().uptime, 3600);

    let snapshot = BucketStatsMap {
        stats: HashMap::from([("catalog".to_owned(), stats)]),
        timestamp: s3lite_time::Timestamp::now(),
    };
    let (result, _) = grid_request(
        &mut peer.wire,
        client.get_all_bucket_stats(&ctx),
        grid::HANDLER_GET_ALL_BUCKET_STATS,
        None,
        Ok(snapshot.marshal_msg(Vec::new()).unwrap()),
    )
    .await;
    let result = result.unwrap();
    assert_eq!(result.timestamp, snapshot.timestamp);
    assert_eq!(result.stats["catalog"].uptime, 3600);

    let bandwidth = BucketBandwidthReport::default();
    let wanted = vec!["catalog".into(), "archives".into()];
    let (result, request) = grid_request(
        &mut peer.wire,
        client.monitor_bandwidth(&ctx, wanted.clone()),
        grid::HANDLER_GET_BANDWIDTH,
        None,
        Ok(bandwidth.marshal_msg(Vec::new()).unwrap()),
    )
    .await;
    let mut fields = grid::new_url_values();
    fields.unmarshal_msg(&request).unwrap();
    assert_eq!(fields.0.unwrap()[PEER_REST_BUCKETS], wanted);
    assert!(result.unwrap().bucket_stats.is_empty());
}

#[tokio::test]
async fn group_and_service_notifications_keep_their_distinct_arguments() {
    let mut peer = GridPeer::connect().await;
    let client = peer_client(&peer);
    let ctx = grid::Ctx::from(peer.ctx.to_token());
    let (result, request) = grid_request(
        &mut peer.wire,
        client.load_group(&ctx, "report-readers"),
        grid::HANDLER_LOAD_GROUP,
        None,
        Ok(Vec::new()),
    )
    .await;
    result.unwrap();
    let mut fields = grid::new_mss();
    fields.unmarshal_msg(&request).unwrap();
    assert_eq!(fields.get_value(PEER_REST_GROUP), "report-readers");

    let connection = (client.grid_conn)();
    let mut signal = grid::new_mss();
    signal.set(PEER_REST_SIGNAL, "1");
    signal.set("dry-run", "true");
    let call = SIGNAL_SERVICE_RPC.call(ctx, as_requester(&connection), signal);
    let (result, request) =
        grid_request(&mut peer.wire, call, grid::HANDLER_SIGNAL_SERVICE, None, Ok(Vec::new())).await;
    result.unwrap();
    fields.unmarshal_msg(&request).unwrap();
    assert_eq!(fields.get_value(PEER_REST_SIGNAL), "1");
    assert_eq!(fields.get_value("dry-run"), "true");
}
