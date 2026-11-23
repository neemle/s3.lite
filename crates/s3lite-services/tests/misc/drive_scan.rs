//! The data scanner on the drives of a node: what a scan of the buckets reports (sizes, versions, tiers), what it traces,
//! and how it treats damaged metadata and the tier journal of the transitioned objects.
use crate::memory_s3::MemoryS3;
use crate::node::drive_paths;
use crate::tier_bed::TierBed;
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::{MakeBucketOptions, ObjectOptions};
use s3lite_services::admin_types::{self, TraceInfo};
use s3lite_config::internal::config::drive;
use s3lite_ilm::bucket_lifecycle::init_background_expiry;
use s3lite_ilm::ilm_ports::IlmSlots;
use s3lite_metrics::lowered_metrics::DataUsageInfoTiers;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_service_core::cmd::{ObjectDeleter, ObjectIO, tier, tiers};
use s3lite_service_core::cmd::hub_ports::LifecycleSysHandle;
use s3lite_tier::new_obj_sweeper;
use s3lite_types::cmd::data_usage_utils::DataUsageInfo;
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
use s3lite_testkit::services_server::TestServer;
use s3lite_types::cmd::ObjectInfo;
use tokio::sync::mpsc;

/// One scan cycle over all buckets: the last usage report.
async fn scan(server: &TestServer) -> DataUsageInfo {
    let (sender, mut receiver) = mpsc::channel(64);
    let objects = server.objects();
    let ctx = Ctx::background();
    let run = objects.ns_scanner(&ctx, sender, 1, admin_types::HEAL_NORMAL_SCAN);
    let collect = async {
        let mut last = None;
        while let Some(info) = receiver.recv().await {
            last = Some(info);
        }
        last
    };
    let (result, last) = tokio::join!(run, collect);
    result.expect("the scan");
    last.expect("a usage report")
}

/// The scanner traces of the scans that follow, as they arrive.
fn trace_scans(server: &TestServer) -> mpsc::Receiver<TraceInfo> {
    let (sender, receiver) = mpsc::channel(10_000);
    let token = tokio_util::sync::CancellationToken::new();
    server.app.tele.trace.subscribe(admin_types::TRACE_SCANNER, sender, token, None).expect("subscription");
    receiver
}

fn drained(receiver: &mut mpsc::Receiver<TraceInfo>) -> Vec<TraceInfo> {
    std::iter::from_fn(|| receiver.try_recv().ok()).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_scan_sizes_the_objects_of_a_bucket_and_traces_each_of_them() {
    let server = TestServer::start("scan-plain").await;
    let mut traces = trace_scans(&server);
    server.make_bucket("scanned").await;
    for (name, size) in [("one", 10usize), ("two", 20), ("three", 30)] {
        server.put_object("scanned", name, &vec![7u8; size]).await;
    }
    let usage = scan(&server).await;
    let bucket = &usage.buckets_usage["scanned"];
    assert_eq!((bucket.objects_count, bucket.size), (3, 60));
    let entries = drained(&mut traces);
    let objects: Vec<&TraceInfo> = entries.iter().filter(|entry| entry.func_name == "scanner.ScanObject").collect();
    assert!(objects.len() >= 3, "{:?}", entries.iter().map(|entry| entry.func_name.clone()).collect::<Vec<_>>());
    assert!(objects.iter().all(|entry| entry.custom.contains_key("size") && entry.custom.contains_key("metasize")), "{:?}", objects[0].custom);
    assert!(entries.iter().any(|entry| entry.func_name == "scanner.ScanBucketDrive"));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_versions_and_delete_markers_of_a_versioned_bucket_are_counted() {
    let server = TestServer::start("scan-versions").await;
    server.objects().make_bucket(&Ctx::background(), "versioned", MakeBucketOptions { versioning_enabled: true, ..Default::default() }).await.unwrap();
    let versioned = ObjectOptions { versioned: true, ..Default::default() };
    server.put_object_with("versioned", "doc", b"first", versioned.clone()).await;
    server.put_object_with("versioned", "doc", b"second!", versioned.clone()).await;
    server.put_object_with("versioned", "gone", b"data", versioned.clone()).await;
    server.objects().delete_object(&Ctx::background(), "versioned", "gone", versioned).await.unwrap();
    let usage = scan(&server).await;
    let bucket = &usage.buckets_usage["versioned"];
    // A key counts once as an object whatever its latest version is, the delete marker counts as a version.
    assert_eq!((bucket.objects_count, bucket.versions_count, bucket.delete_markers_count), (2, 4, 1));
}

fn xl_meta_files(server: &TestServer, bucket: &str, object: &str) -> Vec<std::path::PathBuf> {
    drive_paths(server).into_iter().map(|drive| drive.join(bucket).join(object).join("xl.meta")).filter(|path| path.exists()).collect()
}

/// The errors the scan traced for the object, after every copy of its metadata was replaced with `content`.
async fn scan_with_metadata(tag: &str, content: &[u8]) -> (u64, Vec<String>) {
    let server = TestServer::start(tag).await;
    let mut traces = trace_scans(&server);
    server.make_bucket("damaged").await;
    server.put_object("damaged", "object", b"payload").await;
    let files = xl_meta_files(&server, "damaged", "object");
    assert_eq!(files.len(), 4);
    for file in files {
        std::fs::write(file, content).unwrap();
    }
    let usage = scan(&server).await;
    let errors = drained(&mut traces).into_iter().filter_map(|entry| entry.custom.get("err").cloned()).collect();
    (usage.buckets_usage.get("damaged").map_or(0, |bucket| bucket.objects_count), errors)
}

#[tokio::test(flavor = "multi_thread")]
async fn metadata_that_cannot_be_decoded_is_traced_and_the_object_does_not_count() {
    let (objects, errors) = scan_with_metadata("scan-garbage", b"not a metadata file").await;
    assert_eq!(objects, 0);
    assert!(errors.iter().any(|error| error.contains("corrupted")), "{errors:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn metadata_that_cannot_be_read_is_traced_and_the_object_does_not_count() {
    let (objects, errors) = scan_with_metadata("scan-empty", b"").await;
    assert_eq!(objects, 0);
    assert!(!errors.is_empty(), "the failed read is traced");
}

async fn transition(bed: &TierBed, bucket: &str, name: &str, data: &[u8]) -> ObjectInfo {
    let info = bed.server.put_object(bucket, name, data).await;
    let options = ObjectOptions { m_time: info.mod_time, transition: s3lite_ports::cmd::TransitionOptions { tier: "COLD".to_string(), e_tag: info.e_tag.clone(), ..Default::default() }, ..Default::default() };
    bed.server.objects().transition_object(&Ctx::background(), bucket, name, options).await.expect("transition");
    info
}

#[tokio::test(flavor = "multi_thread")]
async fn transitioned_objects_are_accounted_to_their_tier() {
    let bed = TierBed::start("scan-tiers").await;
    bed.add_s3_tier("COLD").await;
    let mut traces = trace_scans(&bed.server);
    bed.server.make_bucket("tiered").await;
    bed.server.put_object("tiered", "local", &[1u8; 100]).await;
    transition(&bed, "tiered", "moved", &[2u8; 300]).await;
    let usage = scan(&bed.server).await;
    let tiers = usage.tier_stats(&bed.server.app.tiers);
    let stats: std::collections::HashMap<String, (u64, i64)> = tiers.iter().map(|tier| (tier.name.clone(), (tier.stats.total_size, tier.stats.num_versions))).collect();
    assert_eq!(stats["COLD"], (300, 1));
    assert_eq!(stats["STANDARD"], (100, 1));
    assert_eq!(usage.buckets_usage["tiered"].objects_count, 2);
    let traced: Vec<TraceInfo> = drained(&mut traces);
    assert!(traced.iter().any(|entry| entry.custom.get("tier-size-COLD").is_some_and(|size| size == "300")), "the trace carries the tier numbers");
}

async fn wait_for_remote_deletes(remote: &MemoryS3, wanted: usize) -> usize {
    for _ in 0..100 {
        let deletes = remote.requests_of("DELETE", "/cold/").len();
        if deletes >= wanted {
            return deletes;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    remote.requests_of("DELETE", "/cold/").len()
}

#[tokio::test(flavor = "multi_thread")]
async fn overwriting_a_transitioned_object_removes_its_remote_copy() {
    let bed = TierBed::start("scan-sweeper").await;
    bed.add_s3_tier("COLD").await;
    init_background_expiry(bed.server.app, Ctx::background(), bed.server.objects());
    bed.server.make_bucket("tiered").await;
    let info = transition(&bed, "tiered", "moved", &[2u8; 300]).await;
    let stored = bed.server.objects().get_object_info(&Ctx::background(), "tiered", "moved", ObjectOptions::default()).await.unwrap();
    assert!(!bed.remote.keys("cold").is_empty(), "the object lives in the tier: {info:?}");
    bed.server.put_object("tiered", "moved", b"replacement").await;
    let mut sweeper = new_obj_sweeper("tiered", "moved");
    sweeper.set_transition_state(stored.transitioned_object.clone());
    sweeper.sweep(&bed.server.app.ilm);
    let deletes = wait_for_remote_deletes(&bed.remote, 2).await;
    assert!(deletes >= 2, "the probe of the tier and the removal of the object: {deletes}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_deleted_transitioned_object_leaves_a_free_version_the_scan_sweeps() {
    let bed = TierBed::start("scan-free-version").await;
    bed.add_s3_tier("COLD").await;
    init_background_expiry(bed.server.app, Ctx::background(), bed.server.objects());
    bed.server.make_bucket("tiered").await;
    transition(&bed, "tiered", "moved", &[2u8; 300]).await;
    let object_count = bed.remote.keys("cold").len();
    assert!(object_count >= 1);
    bed.server.objects().delete_object(&Ctx::background(), "tiered", "moved", ObjectOptions::default()).await.unwrap();
    scan(&bed.server).await;
    let deletes = wait_for_remote_deletes(&bed.remote, 2).await;
    assert!(deletes >= 2, "the free version is swept: the remote copy is deleted ({deletes} deletes)");
}
