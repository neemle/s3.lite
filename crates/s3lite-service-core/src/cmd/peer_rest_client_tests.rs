use super::*;
use parking_lot::Mutex;
use s3lite_kernel::domain::kernel::net::must_parse_host;
use std::sync::Arc;
use std::time::Duration;

#[path = "peer_rest_paths_tests.rs"]
mod peer_rest_paths_tests;

const WEST: &str = "http://west.example.test:9000";
const EAST: &str = "http://east.example.test:9000";

#[tokio::test]
async fn peer_metrics_forwarding_stops_under_backpressure_when_the_request_is_cancelled() {
    let ctx = grid::Ctx::default().child();
    let (sender, mut receiver) = mpsc::channel(1);
    let items = [2.0, 3.0].map(|value| MetricV2 { value, ..Default::default() });
    let mut worker = std::pin::pin!(forward_peer_metrics(ctx.clone(), sender, Vec::from(items)));
    assert!(futures::poll!(&mut worker).is_pending());
    assert_eq!(receiver.len(), 1);

    ctx.cancel();
    worker.await;
    assert_eq!(receiver.recv().await.unwrap().value, 2.0);
    assert!(receiver.recv().await.is_none());
}

#[tokio::test]
async fn dropping_the_metric_receiver_ends_forwarding_while_the_peer_context_is_live() {
    let ctx = grid::Ctx::default().child();
    let (sender, receiver) = mpsc::channel(1);
    drop(receiver);
    forward_peer_metrics(ctx.clone(), sender, vec![MetricV2::default()]).await;
    assert!(!ctx.is_cancelled());
}

struct PeerGrid {
    ctx: grid::Ctx,
    remote: Arc<grid::Manager>,
    client: Arc<PeerRESTClient>,
}

impl PeerGrid {
    async fn connect() -> Self {
        let ctx = grid::Ctx::default().child();
        let (outgoing, incoming) = tokio::io::duplex(4096);
        let outgoing = Arc::new(Mutex::new(Some(outgoing)));
        let manager = |host: &str| {
            let outgoing = outgoing.clone();
            grid::new_manager(
                ctx.clone(),
                grid::ManagerOptions {
                    local: host.into(),
                    hosts: vec![WEST.into(), EAST.into()],
                    auth_token: Some(Arc::new(|_| Ok(()))),
                    auth_fn: Some(Arc::new(String::new)),
                    dialer: Some(Arc::new(move |_, _| {
                        let stream = outgoing.lock().take();
                        Box::pin(async move {
                            stream.map(|stream| Box::new(stream) as grid::NetConn)
                                .ok_or_else(|| anyhow!("the in-memory connection has ended"))
                        })
                    })),
                    ..Default::default()
                },
            ).unwrap()
        };
        let west = manager(WEST);
        let east = manager(EAST);
        let west_connection = west.connection(EAST).unwrap();
        let (remote, connection) = if west_connection.should_connect() {
            (east, west_connection)
        } else {
            (west, east.connection(WEST).unwrap())
        };
        let remote_host = remote.local.strip_prefix("http://").unwrap();
        let upgrade: grid::UpgradeFn = Box::new(move |_| {
            Box::pin(async move { Ok(Box::new(incoming) as grid::NetConn) })
        });
        let upgrade_request = grid::HttpRequest {
            method: "GET".into(),
            url: "/grid".into(),
            remote_addr: "192.0.2.85:9000".into(),
            header: HashMap::from([
                ("Connection".into(), "Upgrade".into()),
                ("Upgrade".into(), "websocket".into()),
                ("Sec-WebSocket-Version".into(), "13".into()),
                ("Sec-WebSocket-Key".into(), "dGhlIHNhbXBsZSBub25jZQ==".into()),
            ]),
            ctx: ctx.clone(),
            proto_major: 1,
            proto_minor: 1,
            host: remote_host.into(),
            upgrade: Mutex::new(Some(upgrade)),
        };
        let accept = remote.handler(Arc::new(|_| Ok(())));
        tokio::spawn(accept(upgrade_request));
        connection.wait_for_connect(ctx.with_timeout(Duration::from_secs(5))).await.unwrap();
        let app = Box::leak(Box::new(AppState::new()));
        let mut client = new_peer_rest_client(&must_parse_host(remote_host), &remote.local, rpc_host_of(app));
        client.grid_conn = Box::new(move || Some(connection.clone()));
        Self { ctx, remote, client: Arc::new(client) }
    }
}

impl Drop for PeerGrid {
    fn drop(&mut self) {
        self.ctx.cancel();
    }
}

#[tokio::test]
async fn remote_lock_and_site_replication_reports_keep_the_peers_typed_values() {
    let peer = PeerGrid::connect().await;
    GET_LOCKS_RPC.register_handler(
        &peer.remote,
        Arc::new(|_: &mut grid::MSS| (HashMap::from([("records/object".into(), vec![LockRequesterInfo::default()])]), None)),
        &[],
    ).unwrap();
    GET_SR_METRICS_RPC.register_handler(
        &peer.remote,
        Arc::new(|_: &mut grid::MSS| (SRMetricsSummary { replica_count: 7, replica_size: 12_000, ..Default::default() }, None)),
        &[],
    ).unwrap();

    let locks = peer.client.get_locks(&peer.ctx).await.unwrap();
    assert_eq!(locks["records/object"].len(), 1);
    let replication = peer.client.get_sr_metrics(&peer.ctx).await.unwrap();
    assert_eq!((replication.replica_count, replication.replica_size), (7, 12_000));
}

#[tokio::test]
async fn service_signals_carry_the_subsystem_dry_run_and_requested_time() {
    let peer = PeerGrid::connect().await;
    let received = Arc::new(Mutex::new(Vec::new()));
    let records = received.clone();
    SIGNAL_SERVICE_RPC.register_handler(
        &peer.remote,
        Arc::new(move |parameters: &mut grid::MSS| {
            records.lock().push(parameters.clone());
            (grid::new_no_payload(), None)
        }),
        &[],
    ).unwrap();
    let time = Timestamp::parse_rfc3339("2026-11-30T11:00:00Z").unwrap();
    peer.client.signal_service(ServiceReloadDynamic, "api", true, None).await.unwrap();
    peer.client.signal_service(ServiceRestart, "", false, Some(&time)).await.unwrap();

    let requests = received.lock();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0].get_value(PEER_REST_SIGNAL), (ServiceReloadDynamic as i64).to_string());
    assert_eq!(requests[0].get_value(PEER_REST_DRY_RUN), "true");
    assert_eq!(requests[0].get_value(PEER_REST_SUB_SYS), "api");
    assert!(requests[0].get_value(PEER_REST_EXEC_AT).is_empty());
    assert_eq!(requests[1].get_value(PEER_REST_SIGNAL), (ServiceRestart as i64).to_string());
    assert_eq!(requests[1].get_value(PEER_REST_DRY_RUN), "false");
    assert_eq!(requests[1].get_value(PEER_REST_EXEC_AT), time.to_rfc3339_nano());
}

#[tokio::test]
async fn remote_metric_collections_deliver_each_entry_then_close() {
    let peer = PeerGrid::connect().await;
    for handler in [&*GET_RESOURCE_METRICS_RPC, &*GET_PEER_METRICS_RPC, &*GET_PEER_BUCKET_METRICS_RPC] {
        handler.register_handler(
            &peer.remote,
            Arc::new(|_: &mut grid::MSS| {
                let mut metrics = AO_METRICS_GROUP.new();
                metrics.value().extend([
                    MetricV2 { value: 2.0, ..Default::default() },
                    MetricV2 { value: 3.0, ..Default::default() },
                ]);
                (metrics, None)
            }),
            &[],
        ).unwrap();
    }
    for mut receiver in [
        peer.client.get_resource_metrics(&peer.ctx).await.unwrap(),
        peer.client.get_peer_metrics(&peer.ctx).await.unwrap(),
        peer.client.get_peer_bucket_metrics(&peer.ctx).await.unwrap(),
    ] {
        assert_eq!(receiver.recv().await.unwrap().value, 2.0);
        assert_eq!(receiver.recv().await.unwrap().value, 3.0);
        assert!(receiver.recv().await.is_none());
    }
}

#[tokio::test]
async fn an_uninitialized_peer_connection_reports_disconnection_instead_of_empty_metrics() {
    let app = Box::leak(Box::new(AppState::new()));
    let address = must_parse_host("west.example.test:9000");
    let peer = new_peer_rest_client(&address, WEST, rpc_host_of(app));
    let ctx = grid::Ctx::default();
    for result in [
        peer.get_locks(&ctx).await.map(drop),
        peer.get_metrics(&ctx, admin_types::METRICS_CPU, CollectMetricsOpts::default()).await.map(drop),
        peer.get_sr_metrics(&ctx).await.map(drop),
        peer.get_resource_metrics(&ctx).await.map(drop),
        peer.get_peer_metrics(&ctx).await.map(drop),
        peer.get_peer_bucket_metrics(&ctx).await.map(drop),
        peer.get_last_day_tier_stats(&ctx).await.map(drop),
        peer.signal_service(ServiceReloadDynamic, "api", true, None).await,
        PeerRESTClient::update_metacache_listing(&peer, &ctx, Metacache::default()).await.map(drop),
    ] {
        let error = result.unwrap_err();
        assert!(s3lite_errkit::has(&error, &*grid::ERR_DISCONNECTED), "{error}");
    }
}
