//! The remaining calls of the object layer on a server of two pools: walk, scan, health, heal listing, storage info.
use super::fixture::TestServer;
use s3lite_services::admin_types;
use s3lite_crypto::internal::crypto::Type;
use s3lite_ports::cmd::object_api_interface::{MakeBucketOptions, ObjectOptions, WalkOptions};
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::locking::NetLocker;
use s3lite_ports::ports::object::{BucketPrefix, ObjectLayer};
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_service_core::cmd::ObjectIO;
use s3lite_service_core::cmd::hub_ports::{ClusterStorageInfo, PoolInventory};
use s3lite_sysio::disk;
use s3lite_types::cmd::{FileInfo, HTTPRangeSpecMethods};
use s3lite_types::reloc::erasure::{HealObjectFn, HealthOptions};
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
use futures::FutureExt;
use s3lite_ctx::Ctx;
use std::sync::Arc;

#[tokio::test(flavor = "multi_thread")]
async fn a_walk_lists_all_versions_of_the_objects_under_a_prefix() {
    let server = TestServer::start_pools("walk", 2).await;
    let ctx = Ctx::background();
    server.objects().make_bucket(&ctx, "bucket", MakeBucketOptions { versioning_enabled: true, ..Default::default() }).await.unwrap();
    let versioned = || ObjectOptions { versioned: true, ..Default::default() };
    for name in ["a/1", "a/2", "b/1"] {
        server.put_object_with("bucket", name, name.as_bytes(), versioned()).await;
    }
    server.put_object_with("bucket", "a/1", b"newer", versioned()).await;

    let collect = |prefix: &'static str, options: WalkOptions| {
        let objects = server.objects();
        async move {
            let (sender, mut receiver) = tokio::sync::mpsc::channel(100);
            let ctx = Ctx::background();
            let walking = tokio::spawn({
                let objects = objects.clone();
                async move { objects.walk(&ctx, BucketPrefix::new("bucket", prefix), sender, options).await }
            });
            let mut names = Vec::new();
            while let Some(entry) = receiver.recv().await {
                assert!(entry.err.is_none());
                names.push((entry.item.name.clone(), entry.item.is_latest));
            }
            walking.await.unwrap().unwrap();
            names
        }
    };
    let everything = collect("", WalkOptions::default()).await;
    assert_eq!(everything.len(), 4, "{everything:?}");
    let under_a = collect("a/", WalkOptions::default()).await;
    assert_eq!(under_a.len(), 3);
    let latest = collect("", WalkOptions { latest_only: true, ..Default::default() }).await;
    assert_eq!(latest.len(), 3);
    let limited = collect("", WalkOptions { latest_only: true, limit: 2, ..Default::default() }).await;
    assert!(limited.len() >= 2 && limited.len() <= latest.len(), "the limit applies per drive: {limited:?}");
    let marked = collect("", WalkOptions { latest_only: true, marker: "a/2".to_string(), ..Default::default() }).await;
    assert!(marked.iter().all(|(name, _)| name.as_str() >= "a/2") && marked.iter().any(|(name, _)| name == "b/1"), "{marked:?}");
    let filtered = collect("", WalkOptions { filter: Some(Arc::new(|file_info: FileInfo| file_info.name.ends_with("/2"))), ..Default::default() }).await;
    assert_eq!(filtered.len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_health_and_the_storage_of_the_server_are_reported() {
    let server = TestServer::start_pools("health", 2).await;
    let ctx = Ctx::background();
    let objects = server.objects();
    let health = objects.health(&ctx, HealthOptions::default()).await;
    assert!(health.healthy && health.healthy_read, "{}", health.string());
    assert_eq!(health.es_health.len(), 2);
    assert_eq!(health.healing_drives, 0);
    let maintenance = objects.health(&ctx, HealthOptions { maintenance: true, ..Default::default() }).await;
    assert!(!maintenance.healthy, "taking the only node down would lose the quorum");

    let backend = objects.backend_info();
    assert_eq!((backend.drives_per_set.clone(), backend.total_sets.clone()), (vec![4, 4], vec![1, 1]));
    assert_eq!(backend.standard_sc_parity, 2);
    assert!(!objects.legacy());
    let info = objects.storage_info(&ctx, true).await;
    assert_eq!(info.disks.len(), 8);
    assert!(info.disks.iter().all(|disk| disk.total_space > 0 && !disk.endpoint.is_empty()));
    assert_eq!(objects.local_storage_info(&ctx, false).await.disks.len(), 8);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_scanner_reports_the_usage_of_all_buckets_and_all_pools() {
    let server = TestServer::start_pools("scan", 2).await;
    let ctx = Ctx::background();
    let objects = server.objects();
    let (sender, mut receiver) = tokio::sync::mpsc::channel(8);
    objects.ns_scanner(&ctx, sender, 1, admin_types::HEAL_NORMAL_SCAN).await.unwrap();
    assert!(receiver.recv().await.is_some(), "no buckets still reports the (empty) usage");

    server.make_bucket("bucket").await;
    for index in 0..6 {
        server.put_object("bucket", &format!("object-{index}"), &vec![1u8; 1000 * (index + 1)]).await;
    }
    let (sender, mut receiver) = tokio::sync::mpsc::channel(8);
    let scan = objects.ns_scanner(&ctx, sender, 2, admin_types::HEAL_NORMAL_SCAN);
    let reading = async {
        let mut last = None;
        while let Some(update) = receiver.recv().await {
            last = Some(update);
        }
        last
    };
    let (scanned, usage) = tokio::join!(scan, reading);
    scanned.unwrap();
    let usage = usage.expect("the scanner sent its usage");
    assert_eq!(usage.objects_total_count, 6, "{usage:?}");
    assert_eq!(usage.objects_total_size, 21_000);

    let canceled = Ctx::background();
    canceled.cancel();
    let (sender, _receiver) = tokio::sync::mpsc::channel(8);
    let _ = objects.ns_scanner(&canceled, sender, 3, admin_types::HEAL_NORMAL_SCAN).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn healing_a_listing_visits_every_object_of_every_pool() {
    let server = TestServer::start_pools("heal-objects", 2).await;
    let ctx = Ctx::background();
    server.make_bucket("bucket").await;
    let names: Vec<String> = (0..8).map(|index| format!("object-{index}")).collect();
    for name in &names {
        server.put_object("bucket", name, name.as_bytes()).await;
    }
    let seen = Arc::new(parking_lot::Mutex::new(Vec::new()));
    let visitor: HealObjectFn = {
        let seen = seen.clone();
        Arc::new(move |bucket: String, object: String, _version: String, _mode| {
            let seen = seen.clone();
            async move {
                seen.lock().push(format!("{bucket}/{object}"));
                Ok(())
            }
            .boxed()
        })
    };
    server.objects().heal_objects(&ctx, BucketPrefix::new("bucket", ""), admin_types::HealOpts { recursive: true, ..Default::default() }, visitor).await.unwrap();
    let mut seen = seen.lock().clone();
    seen.sort();
    seen.dedup();
    assert_eq!(seen.len(), 8, "{seen:?}");
    assert_eq!(server.objects().heal_bucket(&ctx, "bucket", admin_types::HealOpts::default()).await.unwrap().bucket, "bucket");
    assert!(server.objects().check_abandoned_parts(&ctx, "bucket", "object-1", admin_types::HealOpts::default()).await.is_ok());
}
