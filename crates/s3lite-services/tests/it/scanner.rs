//! The data scanner on a running object layer: usage accounting per bucket, the heal checks it makes on the objects it
//! passes, and the usage the services read back.
use crate::support::TestServer;
use s3lite_admin_types::{HEAL_DEEP_SCAN, HEAL_NORMAL_SCAN, HealScanMode};
use s3lite_ctx::Ctx;
use s3lite_erasure::env::EngineHost;
use s3lite_iam::IamStoreSlots;
use s3lite_metacache::host::MetacacheHost;
use s3lite_pools::HealingTrackerPersist;
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_replication::ActiveWorkerStatUpdate;
use s3lite_scanner::data_scanner::init_data_scanner;
use s3lite_scanner::data_usage::load_prefix_usage_from_backend;
use s3lite_service_core::cmd::{
    BucketConfigUpdates, ObjectDeleter, ObjectIO, ScannerService, load_data_usage_from_backend,
    read_config, save_config, scanner,
};
use s3lite_service_core::cmd::hub_ports::{ReplicationStatsUpdates, bitrot};
use s3lite_types::cmd::data_usage_utils::DataUsageInfo;
use s3lite_types::reloc::usage_cache::CurrentScannerCycle;
use s3lite_xl_storage::host::XlStorageHost;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_time::Timestamp;
use tokio::sync::mpsc;

/// One scan cycle of the whole namespace; the last usage it reported.
async fn scan(server: &TestServer, cycle: u32, mode: HealScanMode) -> DataUsageInfo {
    let (sender, mut receiver) = mpsc::channel::<DataUsageInfo>(16);
    let objects = server.objects();
    let scanner = tokio::spawn(async move { objects.ns_scanner(&Ctx::background(), sender, cycle, mode).await });
    let mut last = None;
    while let Some(usage) = receiver.recv().await {
        last = Some(usage);
    }
    scanner.await.expect("scanner task").expect("scan");
    last.expect("a usage report")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_scan_counts_the_objects_and_the_bytes_of_every_bucket() {
    let server = TestServer::start("scan-usage").await;
    server.make_bucket("alpha").await;
    server.make_bucket("beta").await;
    server.put_object("alpha", "top", &[1u8; 10]).await;
    server.put_object("alpha", "dir/one", &vec![2u8; 3000]).await;
    server.put_object("alpha", "dir/sub/two", &vec![3u8; 200_000]).await;
    server.put_object("beta", "only", &[4u8; 7]).await;

    let usage = scan(&server, 1, HEAL_NORMAL_SCAN).await;
    assert_eq!(usage.objects_total_count, 4);
    assert_eq!(usage.objects_total_size, 10 + 3000 + 200_000 + 7);
    let alpha = &usage.buckets_usage["alpha"];
    assert_eq!((alpha.objects_count, alpha.size), (3, 203_010));
    assert_eq!(usage.buckets_usage["beta"].objects_count, 1);
    assert_eq!(usage.buckets_count, 2);

    server.put_object("beta", "second", &[5u8; 9]).await;
    ObjectLayer::delete_object(&*server.objects(), &Ctx::background(), "alpha", "top", ObjectOptions::default()).await.expect("delete");
    let again = scan(&server, 2, HEAL_NORMAL_SCAN).await;
    assert_eq!(again.buckets_usage["alpha"].objects_count, 2, "the cache of the first cycle is updated, not added to");
    assert_eq!(again.buckets_usage["beta"].objects_count, 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_scanner_heals_the_objects_it_passes_on_the_cycle_that_selects_them() {
    let server = TestServer::start("scan-heal").await;
    server.make_bucket("bkt").await;
    let body = vec![9u8; 300_000];
    server.put_object("bkt", "obj", &body).await;
    // the metadata is on every drive, so whichever drive scans the bucket passes the object; one drive lost its shard
    let object_directory = server.drive_directory(0).join("bkt").join("obj");
    let shard = std::fs::read_dir(&object_directory).unwrap().flatten().map(|entry| entry.path().join("part.1")).find(|path| path.exists()).expect("a shard");
    std::fs::remove_file(&shard).unwrap();

    server.app.scanner.heal_object_select.store(1, std::sync::atomic::Ordering::SeqCst);
    scan(&server, 0, HEAL_NORMAL_SCAN).await;
    assert!(shard.exists(), "the scan healed the drive that lost the shard");
    assert!(server.app.scanner.scanner_metrics.lifetime(ScannerMetricHealCheck) > 0);
    assert_eq!(server.read_object("bkt", "obj").await.unwrap(), body);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_usage_is_stored_in_the_backend_and_read_back() {
    let server = TestServer::start("scan-store").await;
    server.make_bucket("bkt").await;
    server.put_object("bkt", "obj", &[1u8; 100]).await;
    let ctx = Ctx::background();
    let empty = load_data_usage_from_backend(&ctx.to_token(), server.objects()).await.expect("nothing stored yet");
    assert_eq!(empty.objects_total_count, 0);

    let usage = scan(&server, 1, HEAL_NORMAL_SCAN).await;
    let meta = server.objects().sys_dirs().meta().to_string();
    let json = serde_json::to_vec(&usage).unwrap();
    server.put_object_with(&meta, "buckets/.usage.json", &json, ObjectOptions::default()).await.expect("store");
    let loaded = load_data_usage_from_backend(&ctx.to_token(), server.objects()).await.expect("stored usage");
    assert_eq!(loaded.objects_total_count, 1);
    assert_eq!(loaded.buckets_usage["bkt"].objects_count, 1);
    assert_eq!(loaded.bucket_sizes["bkt"], 100);

    let prefixes = load_prefix_usage_from_backend(&server.app.infra, &ctx.to_token(), "bkt").await.expect("prefix usage");
    assert!(prefixes.values().all(|size| *size <= 100));
}

const BLOOM_CYCLE_PATH: &str = "buckets/.bloomcycle.bin";
const HEAL_INFO_PATH: &str = "buckets/.background-heal.json";

/// Runs the scanner loop of the server until the stored cycle count reaches `next`; the cycle record it stored.
/// `bitrot` is the bitrot setting of the heal configuration, set again while waiting: the start of the server applies the configuration in the background.
async fn run_until_cycle(server: &TestServer, next: u64, bitrot: Option<&str>) -> CurrentScannerCycle {
    let (ctx, objects) = (Ctx::background(), server.objects());
    let stop = Ctx::background().child();
    server.app.scanner.scanner_cycle.store(50_000_000, std::sync::atomic::Ordering::SeqCst);
    init_data_scanner(ScannerService::of(server.app), stop.clone(), objects.clone());
    let started = std::time::Instant::now();
    let stored = loop {
        if let Some(setting) = bitrot {
            server.app.heal.heal_config.write().update(s3lite_config::internal::config::heal::Config { bitrot: setting.to_string(), ..Default::default() });
        }
        if let Ok(bytes) = read_config(&ctx, &objects, BLOOM_CYCLE_PATH).await
            && bytes.len() > 8
            && u64::from_le_bytes(bytes[..8].try_into().unwrap()) >= next
        {
            break bytes;
        }
        assert!(started.elapsed() < std::time::Duration::from_secs(60), "the scanner did not reach cycle {next}");
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    };
    stop.cancel();
    let mut cycle = CurrentScannerCycle::default();
    cycle.unmarshal_msg(&stored[8..]).expect("the cycle record");
    cycle
}

async fn heal_info(server: &TestServer) -> serde_json::Value {
    serde_json::from_slice(&read_config(&Ctx::background(), &server.objects(), HEAL_INFO_PATH).await.expect("the heal record")).unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_scanner_runs_cycles_resumes_the_count_and_records_the_scan_mode_it_chose() {
    let server = TestServer::start("scan-cycles").await;
    let (ctx, objects) = (Ctx::background(), server.objects());
    server.make_bucket("bkt").await;
    server.put_object("bkt", "obj", b"data").await;

    // what an earlier run left: the count of the cycle to run, a record of the cycles that cannot be read and a heal record that is no JSON
    let mut left = 5u64.to_le_bytes().to_vec();
    left.extend_from_slice(b"not msgpack");
    save_config(&ctx, &objects, BLOOM_CYCLE_PATH, &left).await.unwrap();
    save_config(&ctx, &objects, HEAL_INFO_PATH, b"{not json").await.unwrap();
    let cycle = run_until_cycle(&server, 6, None).await;
    assert!(cycle.next >= 6, "the count of the earlier run is resumed, not restarted");
    assert_eq!(cycle.cycle_completed.len() as u64, cycle.next - 5, "the unreadable record was dropped: every cycle since is recorded");
    assert_eq!(heal_info(&server).await["currentScanMode"], serde_json::to_value(HEAL_NORMAL_SCAN).unwrap(), "the first cycle after a lost record records the scan mode");
    assert!(server.app.scanner.scanner_metrics.lifetime(ScannerMetricScanCycle) >= 1);

    // a long record of completed cycles is cut to the last sixteen
    let long = CurrentScannerCycle { current: 0, next: 10, started: Timestamp::now(), cycle_completed: vec![Timestamp::now(); 20] };
    let mut left = 10u64.to_le_bytes().to_vec();
    left = long.marshal_msg(left);
    save_config(&ctx, &objects, BLOOM_CYCLE_PATH, &left).await.unwrap();
    let cycle = run_until_cycle(&server, 11, None).await;
    assert_eq!(cycle.cycle_completed.len(), 16);

    // continuous bitrot scanning makes the cycle a deep one, and the heal record says since when
    let stored = read_config(&ctx, &objects, BLOOM_CYCLE_PATH).await.unwrap();
    let before = u64::from_le_bytes(stored[..8].try_into().unwrap());
    run_until_cycle(&server, before + 2, Some("on")).await;
    let info = heal_info(&server).await;
    assert_eq!(info["currentScanMode"], serde_json::to_value(HEAL_DEEP_SCAN).unwrap(), "{info} after cycle {before}");
    assert!(info["bitrotStartCycle"].as_u64().unwrap() >= before);
}
