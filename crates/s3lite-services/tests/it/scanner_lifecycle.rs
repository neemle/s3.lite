//! The lifecycle rules of a bucket applied by the data scanner: what expires, what is left, and what a versioned bucket
//! does with the versions below an expired one.
use crate::prelude::xml;
use s3lite_ctx::Ctx;
use s3lite_pools::HealingTrackerPersist;
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_replication::ActiveWorkerStatUpdate;
use s3lite_service_core::cmd::{BucketConfigUpdates, BucketVersioningQueries, ObjectDeleter, condition, scanner};
use s3lite_service_core::cmd::hub_ports::ReplicationStatsUpdates;
use s3lite_site_repl::sr_deps_ports::SrDepsPorts;
use s3lite_types::cmd::ObjectInfo;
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
use crate::support::TestServer;
use s3lite_admin_types::HEAL_NORMAL_SCAN;
use s3lite_time::Timestamp;
use std::time::Duration;
use tokio::sync::mpsc;

const BUCKET: &str = "lifecycle";
const VERSIONING_ENABLED: &str = "<VersioningConfiguration xmlns=\"http://s3.amazonaws.com/doc/2006-03-01/\"><Status>Enabled</Status></VersioningConfiguration>";

fn days_ago(days: i64) -> Timestamp {
    Timestamp(chrono::Utc::now() - chrono::Duration::days(days))
}

async fn lifecycle(server: &TestServer, rules: &str) {
    let xml = format!("<LifecycleConfiguration xmlns=\"http://s3.amazonaws.com/doc/2006-03-01/\">{rules}</LifecycleConfiguration>");
    let metadata = server.app.buckets.bucket_metadata_sys.read().clone().expect("bucket metadata system");
    metadata.update(&Ctx::background(), BUCKET, "lifecycle.xml", xml.into_bytes()).await.expect("lifecycle configuration");
}

async fn versioned(server: &TestServer) {
    let metadata = server.app.buckets.bucket_metadata_sys.read().clone().expect("bucket metadata system");
    metadata.update(&Ctx::background(), BUCKET, "versioning.xml", VERSIONING_ENABLED.as_bytes().to_vec()).await.expect("versioning");
}

async fn scan(server: &TestServer, cycle: u32) {
    let (sender, mut receiver) = mpsc::channel::<DataUsageInfo>(16);
    let objects = server.objects();
    let scanner = tokio::spawn(async move { objects.ns_scanner(&Ctx::background(), sender, cycle, HEAL_NORMAL_SCAN).await });
    while receiver.recv().await.is_some() {}
    scanner.await.expect("scanner task").expect("scan");
}

async fn put_at(server: &TestServer, object: &str, age_in_days: i64) -> ObjectInfo {
    let options = ObjectOptions { m_time: days_ago(age_in_days), versioned: server.app.buckets.bucket_versioning_sys.enabled(BUCKET).await, ..Default::default() };
    server.put_object_with(BUCKET, object, format!("{object} of {age_in_days} days").as_bytes(), options).await.expect("put")
}

async fn version_exists(server: &TestServer, object: &str, version: &str) -> bool {
    ObjectLayer::get_object_info(&*server.objects(), &Ctx::background(), BUCKET, object, ObjectOptions { version_id: version.to_string(), ..Default::default() }).await.is_ok()
}

async fn exists(server: &TestServer, object: &str) -> bool {
    ObjectLayer::get_object_info(&*server.objects(), &Ctx::background(), BUCKET, object, ObjectOptions::default()).await.is_ok_and(|info| !info.delete_marker)
}

/// Scans until the condition holds: the expiry is carried out by the workers behind the scanner.
async fn scan_until(server: &TestServer, what: &str, mut condition: impl AsyncFnMut() -> bool) {
    for cycle in 1..=20 {
        scan(server, cycle).await;
        for _ in 0..40 {
            if condition().await {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
    panic!("the scanner did not bring about: {what}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_scanner_expires_the_objects_a_rule_selects_once_they_are_old_enough() {
    let server = TestServer::start("scan-expiry").await;
    server.make_bucket(BUCKET).await;
    put_at(&server, "old/stale", 10).await;
    put_at(&server, "old/fresh", 0).await;
    put_at(&server, "other/stale", 10).await;
    lifecycle(&server, "<Rule><ID>expire</ID><Status>Enabled</Status><Filter><Prefix>old/</Prefix></Filter><Expiration><Days>1</Days></Expiration></Rule>").await;

    scan_until(&server, "the expiry of old/stale", async || !exists(&server, "old/stale").await).await;
    assert!(exists(&server, "old/fresh").await, "not old enough");
    assert!(exists(&server, "other/stale").await, "no rule for the prefix");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn in_a_versioned_bucket_the_scanner_adds_a_delete_marker_and_expires_the_versions_below() {
    let server = TestServer::start("scan-versions").await;
    server.make_bucket(BUCKET).await;
    versioned(&server).await;
    let first = put_at(&server, "doc", 20).await;
    let second = put_at(&server, "doc", 15).await;
    put_at(&server, "keep", 0).await;
    lifecycle(&server, "<Rule><ID>versions</ID><Status>Enabled</Status><Filter><Prefix>doc</Prefix></Filter><Expiration><Days>1</Days></Expiration><NoncurrentVersionExpiration><NoncurrentDays>1</NoncurrentDays></NoncurrentVersionExpiration></Rule>").await;

    scan_until(&server, "the expiry of doc", async || !exists(&server, "doc").await).await;
    // the version below the one that was current goes (its successor is 15 days old); the one the delete marker covers stays for a day
    scan_until(&server, "the expiry of the oldest version of doc", async || !version_exists(&server, "doc", &first.version_id).await).await;
    assert!(version_exists(&server, "doc", &second.version_id).await, "the delete marker was added just now: the version below it is not a day noncurrent");
    assert!(exists(&server, "keep").await);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_delete_marker_nothing_is_below_is_removed_and_a_disabled_or_tagged_rule_does_not_apply() {
    let server = TestServer::start("scan-markers").await;
    server.make_bucket(BUCKET).await;
    versioned(&server).await;
    put_at(&server, "gone", 10).await;
    let options = ObjectOptions { versioned: true, ..Default::default() };
    let version = ObjectLayer::delete_object(&*server.objects(), &Ctx::background(), BUCKET, "gone", options).await.expect("a delete marker");
    assert!(version.delete_marker);
    put_at(&server, "tagged", 10).await;
    lifecycle(
        &server,
        "<Rule><ID>markers</ID><Status>Enabled</Status><Filter><Prefix>gone</Prefix></Filter><NoncurrentVersionExpiration><NoncurrentDays>1</NoncurrentDays></NoncurrentVersionExpiration></Rule>\
         <Rule><ID>markers-off</ID><Status>Disabled</Status><Filter><Prefix>tagged</Prefix></Filter><Expiration><Days>1</Days></Expiration></Rule>\
         <Rule><ID>marker-cleanup</ID><Status>Enabled</Status><Filter><Prefix>gone</Prefix></Filter><Expiration><ExpiredObjectDeleteMarker>true</ExpiredObjectDeleteMarker></Expiration></Rule>",
    )
    .await;

    scan_until(&server, "the removal of the delete marker", async || !version_exists(&server, "gone", &version.version_id).await).await;
    assert!(exists(&server, "tagged").await, "the rule is disabled");
}
