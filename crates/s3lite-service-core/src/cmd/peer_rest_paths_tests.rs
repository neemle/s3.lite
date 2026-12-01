use super::*;
use ::http::{Request, Response};
use s3lite_kernel::domain::kernel::roundtrip::{ReqBody, RoundTripper, full_body};
use s3lite_metrics_types::LastDayTierStats;
use s3lite_types::reloc::usage_cache::TierStats;

struct SingleDriveHost(s3lite_xl_storage::host::DefaultXlStorageHost);

impl s3lite_xl_storage::host::XlStorageHost for SingleDriveHost {
    fn is_erasure_sd(&self) -> bool { true }

    fn trace(&self) -> Arc<crate::internal::pubsub::PubSub<admin_types::TraceInfo, admin_types::TraceType>> {
        self.0.trace()
    }

    fn os_metrics(&self) -> &s3lite_xl_storage::cmd::OsMetrics {
        self.0.os_metrics()
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn storage_adapters_open_local_drives_and_routable_remote_drives() {
    use crate::cmd::{new_storage_api_impl, StorageHosts, StorageOpts};
    use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
    use s3lite_types::cmd::endpoint::new_endpoint;

    let peer = PeerGrid::connect().await;
    let app = Box::leak(Box::new(AppState::new()));
    app.infra.internode_transport.svc_set(Some(Arc::new(crate::internal::http::Transport::default())));
    let grid = arc_swap::ArcSwapOption::empty();
    let host = || StorageHosts {
        rpc: rpc_host_of(app),
        xl: Arc::new(SingleDriveHost(s3lite_xl_storage::host::DefaultXlStorageHost::new())),
        grid: &grid,
        sys: SysDirs::standard(),
    };
    let options = || StorageOpts { clean_up: false, health_check: false };

    let directory = std::env::temp_dir().join(format!("s3lite-storage-adapter-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir(&directory).unwrap();
    let directory = scopeguard::guard(directory, |directory| std::fs::remove_dir_all(directory).unwrap());
    let endpoint = new_endpoint(directory.to_str().unwrap()).unwrap();
    let local = new_storage_api_impl(endpoint, options(), host()).unwrap();
    assert!(local.is_local());
    assert_eq!(local.endpoint().path, directory.to_str().unwrap());
    drop(local);

    let destination = if peer.remote.local == WEST { EAST } else { WEST };
    let endpoint = new_endpoint(&format!("{destination}/drives/archive")).unwrap();
    let missing = new_storage_api_impl(endpoint.clone(), options(), host()).err().expect("a remote drive needs the grid");
    assert_eq!(missing.to_string(), "grid manager not initialized");

    grid.store(Some(peer.remote.clone()));
    let remote = new_storage_api_impl(endpoint.clone(), options(), host()).unwrap();
    assert!(!remote.is_local());
    assert_eq!(remote.endpoint().grid_host(), endpoint.grid_host());
    assert_eq!(remote.endpoint().path, "/drives/archive");

    let file = directory.join("a-file");
    std::fs::write(&file, b"not a storage directory").unwrap();
    let endpoint = new_endpoint(file.to_str().unwrap()).unwrap();
    let error = new_storage_api_impl(endpoint, options(), host()).err().unwrap();
    assert!(s3lite_errkit::has(&error, &StorageError::DiskNotDir) || s3lite_errkit::has_io_kind(&error, std::io::ErrorKind::NotADirectory), "{error}");

    app.infra.internode_transport.svc_set(None);
    let endpoint = new_endpoint(&format!("{destination}/drives/archive")).unwrap();
    let error = new_storage_api_impl(endpoint, options(), host()).err().unwrap();
    assert_eq!(error.to_string(), "internode transport is not initialized");
}

#[tokio::test]
async fn listing_resumption_reads_and_updates_the_metacache_at_the_peer() {
    use s3lite_metacache::{DefaultMetacacheHost, cmd::MetacacheManager};

    let peer = PeerGrid::connect().await;
    let local = MetacacheManager::new(Arc::new(DefaultMetacacheHost));
    GET_METACACHE_LISTING_RPC
        .register_handler(
            &peer.remote,
            Arc::new(|options: &mut ListPathOptions| {
                assert_eq!(options.bucket, "records");
                assert_eq!(options.marker, "2026/report-001");
                assert_eq!(options.limit, 400);
                (
                    Metacache {
                        id: options.id.clone(),
                        bucket: options.bucket.clone(),
                        root: options.prefix.clone(),
                        ..Default::default()
                    },
                    None,
                )
            }),
            &[],
        )
        .unwrap();
    UPDATE_METACACHE_LISTING_RPC
        .register_handler(
            &peer.remote,
            Arc::new(|entry: &mut Metacache| {
                assert_eq!(entry.id, "listing-1");
                entry.status = s3lite_metacache::cmd::metacache::SCAN_STATE_SUCCESS;
                (entry.clone(), None)
            }),
            &[],
        )
        .unwrap();

    let requested = ListPathOptions {
        id: "listing-1".into(),
        bucket: "records".into(),
        prefix: "2026/".into(),
        marker: "2026/report-001".into(),
        limit: 400,
        ..Default::default()
    };
    let remote = metacache_peer(Some(peer.client.clone()), &local);
    let entry = remote.get_metacache_listing(&peer.ctx, requested)
        .await
        .unwrap();
    assert_eq!((entry.id.as_str(), entry.root.as_str()), ("listing-1", "2026/"));
    let succeeded = remote.update_metacache_listing(&peer.ctx, entry)
        .await
        .unwrap();
    assert_eq!(succeeded.status, s3lite_metacache::cmd::metacache::SCAN_STATE_SUCCESS);

    let local = metacache_peer(None, &local);
    let error = local.update_metacache_listing(&peer.ctx, succeeded).await.err().expect("the local node has no entry for this listing");
    assert!(s3lite_errkit::has(&error, &StorageError::VolumeNotFound));
}

#[tokio::test]
async fn a_peers_realtime_and_tier_reports_keep_the_requested_filters_and_aggregates() {
    let peer = PeerGrid::connect().await;
    GET_METRICS_RPC
        .register_handler(
            &peer.remote,
            Arc::new(|params: &mut grid::URLValues| {
                let params = params.get_all_values();
                assert_eq!(
                    params.get_value(PEER_REST_METRICS_TYPES),
                    (admin_types::METRICS_CPU.0 as u64).to_string()
                );
                assert_eq!(params.get_value(PEER_REST_HOST), "west.example.test");
                assert_eq!(params.get_value(PEER_REST_DISK), "drive-a");
                assert_eq!(params.get_value(PEER_REST_JOB_ID), "nightly-backup");
                assert_eq!(params.get_value(PEER_REST_DEP_ID), "west");
                let mut answer = ADMIN_TYPES_REALTIME_METRICS.new_json();
                answer.value().realtime_metrics.hosts.push("west.example.test".into());
                answer.value().realtime_metrics.final_ = true;
                (answer, None)
            }),
            &[],
        )
        .unwrap();
    GET_LAST_DAY_TIER_STATS_RPC
        .register_handler(
            &peer.remote,
            Arc::new(|_: &mut grid::MSS| {
                let mut history = LastDayTierStats::default();
                history.bins[12] = TierStats {
                    total_size: 4096,
                    num_objects: 5,
                    num_versions: 7,
                };
                (DailyAllTierStats(HashMap::from([("COLD".into(), history)])), None)
            }),
            &[],
        )
        .unwrap();

    let options = CollectMetricsOpts {
        hosts: ["west.example.test".into()].into(),
        disks: ["drive-a".into()].into(),
        job_id: "nightly-backup".into(),
        dep_id: "west".into(),
    };
    let stats = peer
        .client
        .get_metrics(&peer.ctx, admin_types::METRICS_CPU, options)
        .await
        .unwrap();
    assert_eq!(stats.realtime_metrics.hosts, ["west.example.test"]);
    assert!(stats.realtime_metrics.final_);
    let history = peer.client.get_last_day_tier_stats(&peer.ctx).await.unwrap();
    assert_eq!(history["COLD"].bins[12].total_size, 4096);
    assert_eq!(history["COLD"].bins[12].num_versions, 7);
}

struct BenchmarkResponse {
    status: ::http::StatusCode,
    body: Vec<u8>,
}

#[async_trait::async_trait]
impl RoundTripper for BenchmarkResponse {
    async fn round_trip_streaming(&self, request: Request<ReqBody>) -> Result<Response<ReqBody>> {
        assert!(request.uri().path().ends_with(PEER_REST_METHOD_SPEED_TEST));
        let query = s3lite_urlkit::parse_query(request.uri().query().unwrap()).unwrap();
        assert_eq!(query.get_value(PEER_REST_BUCKET), "benchmark-results");
        assert_eq!(query.get_value(PEER_REST_SIZE), "65536");
        assert_eq!(query.get_value(PEER_REST_CONCURRENT), "2");
        assert_eq!(query.get_value(PEER_REST_ACCESS_KEY), "backup-reader");
        assert_eq!(query.get_value(PEER_REST_ENABLE_MULTIPART), "true");
        Ok(Response::builder().status(self.status).body(full_body(Bytes::copy_from_slice(&self.body)))?)
    }
}

async fn benchmark_reply(reply: Vec<u8>) -> Result<SpeedTestResult> {
    benchmark_http_reply(::http::StatusCode::OK, reply).await
}

async fn benchmark_http_reply(status: ::http::StatusCode, body: Vec<u8>) -> Result<SpeedTestResult> {
    let app = Box::leak(Box::new(AppState::new()));
    *app.infra.internode_transport.write() = Some(Arc::new(BenchmarkResponse { status, body }));
    let peer = new_peer_rest_client(&must_parse_host("west.example.test:9000"), WEST, rpc_host_of(app));
    let mut options = SpeedTestOpts {
        bucket_name: "benchmark-results".into(),
        object_size: 65_536,
        concurrency: 2,
        duration: Duration::from_secs(2),
        enable_multipart: true,
        ..Default::default()
    };
    options.creds.access_key = "backup-reader".into();
    peer.speed_test(&grid::Ctx::default(), options).await
}

fn benchmark_payload(report: SpeedTestResult) -> Vec<u8> {
    let mut reply = vec![b' ', b' ', 0];
    gob::new_encoder(&mut reply).encode_value(&report).unwrap();
    reply
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_peer_benchmark_reads_its_report_after_keepalive_filler_and_propagates_remote_errors() {
    let report = benchmark_reply(benchmark_payload(SpeedTestResult {
        uploads: 65_536,
        downloads: 131_072,
        ..Default::default()
    }))
    .await
    .unwrap();
    assert_eq!((report.uploads, report.downloads), (65_536, 131_072));

    let refused = benchmark_reply([b"  \x01".as_slice(), b"benchmark node unavailable"].concat())
        .await
        .unwrap_err();
    assert_eq!(refused.to_string(), "benchmark node unavailable");

    let failed = benchmark_reply(benchmark_payload(SpeedTestResult {
        error: "temporary bucket is full".into(),
        ..Default::default()
    }))
    .await
    .unwrap_err();
    assert_eq!(failed.to_string(), "temporary bucket is full");

    let mut truncated = benchmark_payload(SpeedTestResult { uploads: 65_536, ..Default::default() });
    truncated.pop();
    let error = benchmark_reply(truncated).await.unwrap_err();
    assert!(error.to_string().to_ascii_lowercase().contains("eof"), "{error}");
    let denied = benchmark_http_reply(::http::StatusCode::FORBIDDEN, b"benchmark permission denied".to_vec()).await.unwrap_err();
    assert_eq!(denied.to_string(), "benchmark permission denied");
}
