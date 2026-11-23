//! The scanner and the heal of objects: the objects it selects for a heal check, the deep scan, the folders a drive lost since
//! the last cycle, and the report of folders with too many subfolders.
use s3lite_config::internal::config::drive;
use s3lite_heal::init_background_healing;
use s3lite_iam::IamStoreSlots;
use s3lite_logger::internal::logger::message::audit;
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_service_core::cmd::{ObjectDeleter, ObjectIO, pools};
use s3lite_types::cmd::endpoint;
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
use crate::support::{BUCKET, audited, normal_scan, scan, set_lifecycle};
use s3lite_logger::internal::logger::LogSink;
use s3lite_ctx::Ctx;
use s3lite_services::admin_types::{HEAL_DEEP_SCAN, HEAL_NORMAL_SCAN};
use s3lite_testkit::services_server::TestServer;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::time::Duration;

fn drive_paths(server: &TestServer) -> Vec<PathBuf> {
    let pools = server.app.cells.rt.endpoints.read();
    pools.iter().flat_map(|pool| pool.endpoints.iter().map(|endpoint| PathBuf::from(&endpoint.url.path))).collect()
}

/// The shard file of the object on a drive.
fn shard_file(drive: &std::path::Path, object: &str) -> PathBuf {
    std::fs::read_dir(drive.join(BUCKET).join(object))
        .expect("object directory")
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path().join("part.1"))
        .find(|candidate| candidate.exists())
        .expect("a shard file")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_scan_that_selects_the_objects_heals_what_a_drive_lost_and_counts_the_size_the_heal_reports() {
    let server = TestServer::start("gaps-heal-select").await;
    server.make_bucket(BUCKET).await;
    server.put_object(BUCKET, "dir/obj", &[7u8; 300_000]).await;
    // the metadata of the object stays on every drive, so that whichever drive scans the bucket sees the object
    let lost = shard_file(&drive_paths(&server)[0], "dir/obj");
    std::fs::remove_file(&lost).unwrap();
    // every object is selected for a heal check
    server.app.scanner.heal_object_select.store(1, Ordering::SeqCst);

    let usage = scan(&server, 1, HEAL_NORMAL_SCAN).await;

    assert!(lost.exists(), "the shard is healed back onto the drive that lost it");
    assert_eq!(usage.buckets_usage[BUCKET].size, 300_000);
}

/// The cycle at which the scan reads the folder again, after the first one.
fn cycle_of_folder(folder: &str) -> u32 {
    (xxhash_rust::xxh64::xxh64(folder.as_bytes(), 0) as u32) % 16 + 16
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_deep_scan_reads_the_shards_and_rewrites_a_damaged_one() {
    let server = TestServer::start("gaps-heal-deep").await;
    server.make_bucket(BUCKET).await;
    server.put_object(BUCKET, "obj", &[3u8; 300_000]).await;
    let shard = shard_file(&drive_paths(&server)[1], "obj");
    let original = std::fs::read(&shard).unwrap();
    let mut damaged = original.clone();
    let middle = damaged.len() / 2;
    damaged[middle] ^= 0xff;
    std::fs::write(&shard, &damaged).unwrap();
    // a folder that is scanned again is selected one cycle in sixteen of the cycles of its objects: this selects it
    server.app.scanner.heal_object_select.store(16, Ordering::SeqCst);

    scan(&server, 1, HEAL_NORMAL_SCAN).await;
    assert_eq!(std::fs::read(&shard).unwrap(), damaged, "a normal scan does not read the shards");

    // a folder is scanned again in the cycle its path selects
    scan(&server, cycle_of_folder(&format!("{BUCKET}/obj")), HEAL_DEEP_SCAN).await;
    assert_eq!(std::fs::read(&shard).unwrap(), original, "a deep scan rebuilds the shard from the others");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_folder_a_drive_lost_since_the_last_cycle_is_healed_by_the_scan_of_that_drive() {
    let server = TestServer::start("gaps-abandoned").await;
    server.make_bucket(BUCKET).await;
    let objects = server.objects();
    let ctx = Ctx::background().child();
    init_background_healing(server.app, &ctx, objects.clone()).await;
    server.put_object(BUCKET, "alpha", &[1u8; 300_000]).await;
    server.put_object(BUCKET, "beta", &[2u8; 300_000]).await;
    scan(&server, 1, HEAL_NORMAL_SCAN).await;
    let lost = drive_paths(&server)[0].join(BUCKET).join("alpha");
    std::fs::remove_dir_all(&lost).unwrap();

    // a bucket is scanned by one drive of the set: the drive that lost the folder finds it abandoned
    let mut cycle = 2;
    tokio::time::timeout(Duration::from_secs(120), async {
        while !lost.join("xl.meta").exists() {
            scan(&server, cycle, HEAL_NORMAL_SCAN).await;
            cycle += 1;
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("the scan of the drive that lost the folder heals it");
    ctx.cancel();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_folder_that_vanished_from_every_drive_is_checked_and_dropped_from_the_usage() {
    let server = TestServer::start("gaps-vanished").await;
    server.make_bucket(BUCKET).await;
    let ctx = Ctx::background().child();
    init_background_healing(server.app, &ctx, server.objects()).await;
    server.put_object(BUCKET, "alpha", &[1u8; 1000]).await;
    server.put_object(BUCKET, "beta", &[2u8; 2000]).await;
    let first = scan(&server, 1, HEAL_NORMAL_SCAN).await;
    assert_eq!(first.buckets_usage[BUCKET].objects_count, 2);
    ObjectLayer::delete_object(&*server.objects(), &Ctx::background(), BUCKET, "alpha", ObjectOptions::default()).await.unwrap();

    let second = scan(&server, 2, HEAL_NORMAL_SCAN).await;

    let bucket = &second.buckets_usage[BUCKET];
    assert_eq!((bucket.objects_count, bucket.size), (1, 2000));
    assert!(!drive_paths(&server).iter().any(|drive| drive.join(BUCKET).join("alpha").exists()));
    ctx.cancel();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_folder_with_more_subfolders_than_the_scanner_tolerates_is_reported() {
    let server = TestServer::start("gaps-many-folders").await;
    server.make_bucket(BUCKET).await;
    for object in ["one", "two", "three"] {
        server.put_object(BUCKET, object, b"data").await;
    }
    server.app.scanner.scanner_excess_folders.store(2, Ordering::SeqCst);

    let (usage, audit) = audited(normal_scan(&server)).await;

    assert_eq!(usage.buckets_usage[BUCKET].objects_count, 3);
    let reported = audit.iter().find(|entry| entry.event == "scanner:manyprefixes").expect("the folder is reported");
    assert_eq!(reported.tags["x-minio-prefixes-total"], serde_json::json!("3"));
    // the report names the root of the drive in place of the bucket
    assert!(drive_paths(&server).iter().any(|drive| drive.to_str() == Some(reported.api.bucket.as_str())), "{}", reported.api.bucket);
    assert_eq!(reported.api.objects[0].object_name, format!("{BUCKET}/"));
    // a scan that tolerates the folders reports nothing
    server.app.scanner.scanner_excess_folders.store(50_000, Ordering::SeqCst);
    let (_, quiet) = audited(normal_scan(&server)).await;
    assert!(!quiet.iter().any(|entry| entry.event == "scanner:manyprefixes"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_version_whose_actual_size_cannot_be_read_is_left_out_of_the_usage_unless_a_lifecycle_counts_it() {
    let server = TestServer::start("gaps-actual-size").await;
    // a compressed version that records no usable size of its data
    let broken = ObjectOptions {
        user_defined: std::collections::HashMap::from([
            (format!("{RESERVED_METADATA_PREFIX}compression"), "klauspost/compress/s2".to_string()),
            (format!("{RESERVED_METADATA_PREFIX}actual-size"), "not-a-number".to_string()),
        ]),
        ..Default::default()
    };
    for bucket in ["plain", "ruled"] {
        server.make_bucket(bucket).await;
        server.put_object_with(bucket, "broken", b"abcd", broken.clone()).await;
        server.put_object(bucket, "good", b"0123456789").await;
    }
    // a rule no version is due for
    set_lifecycle(&server, "ruled", "<Rule><ID>later</ID><Status>Enabled</Status><Filter><Prefix></Prefix></Filter><Expiration><Days>30</Days></Expiration></Rule>").await;

    let usage = normal_scan(&server).await;

    let plain = &usage.buckets_usage["plain"];
    assert_eq!((plain.objects_count, plain.size), (1, 10), "the version that cannot be sized is not counted");
    let ruled = &usage.buckets_usage["ruled"];
    assert_eq!((ruled.objects_count, ruled.size), (2, 10), "the lifecycle counts it, with no size");
}
