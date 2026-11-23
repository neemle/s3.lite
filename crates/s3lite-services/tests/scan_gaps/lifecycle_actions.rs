//! The lifecycle action the scanner chooses for the versions of an object, and what it hands to the workers: the expiry of
//! an object, of noncurrent versions, of all versions and of delete markers, the transition of current and noncurrent
//! versions, and what each of them leaves in the usage the scan reports.
use s3lite_iam::IamStoreSlots;
use s3lite_kernel::domain::kernel::workers;
use s3lite_logger::internal::logger::message::audit;
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_service_core::cmd::{ILM_INCOMPLETE_TIER_SKIPPED, ObjectDeleter};
use s3lite_service_core::cmd::hub_ports::PoolDecommissionControl;
use s3lite_service_core::internal::event;
use s3lite_types::reloc::ilm::LC_EVENT_SRC_SCANNER;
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
use crate::support::{
    BUCKET, audited, delete_marker_at, enable_versioning, normal_scan, put_at, scan, set_lifecycle,
    take_over_workers, transition_to_warm, warm_tier,
};
use s3lite_ctx::Ctx;
use s3lite_services::admin_types::HEAL_NORMAL_SCAN;
use s3lite_services::internal::bucket::lifecycle;
use s3lite_testkit::services_server::TestServer;
use std::collections::BTreeSet;
use std::sync::atomic::Ordering;

const EVERYTHING: &str = "<Filter><Prefix></Prefix></Filter>";

fn rule(id: &str, filter: &str, actions: &str) -> String {
    format!("<Rule><ID>{id}</ID><Status>Enabled</Status>{filter}{actions}</Rule>")
}

fn action(action: lifecycle::Action) -> i32 {
    action.0 as i32
}

async fn server_with_bucket(tag: &str, versioned: bool) -> TestServer {
    let server = TestServer::start(tag).await;
    server.make_bucket(BUCKET).await;
    if versioned {
        enable_versioning(&server, BUCKET).await;
    }
    server
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_object_a_rule_expires_is_queued_by_the_scanner_and_keeps_no_size_in_the_usage() {
    let server = server_with_bucket("gaps-expire", false).await;
    put_at(&server, BUCKET, "old/stale", 10, b"stale data").await;
    put_at(&server, BUCKET, "old/fresh", 0, b"fresh").await;
    put_at(&server, BUCKET, "other/stale", 10, b"other data!").await;
    set_lifecycle(&server, BUCKET, &rule("expire", "<Filter><Prefix>old/</Prefix></Filter>", "<Expiration><Days>1</Days></Expiration>")).await;
    let mut workers = take_over_workers(&server);

    let usage = normal_scan(&server).await;

    let queued = workers.expiry();
    assert_eq!(queued.expired(), BTreeSet::from([("old/stale".to_string(), String::new(), action(lifecycle::DELETE_ACTION))]));
    assert!(queued.expire.iter().all(|task| task.src == LC_EVENT_SRC_SCANNER && task.event.rule_id == "expire"));
    assert!(queued.noncurrent.is_empty());
    assert!(workers.transitions().await.is_empty());
    // the object that is about to go holds no space; the two that stay do
    assert_eq!(usage.buckets_usage[BUCKET].size, (b"fresh".len() + b"other data!".len()) as u64);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_noncurrent_versions_a_rule_expires_are_queued_together_and_alerted_when_there_are_many() {
    let server = server_with_bucket("gaps-noncurrent", true).await;
    let first = put_at(&server, BUCKET, "doc", 20, b"first version").await;
    let second = put_at(&server, BUCKET, "doc", 15, b"second").await;
    put_at(&server, BUCKET, "doc", 0, b"third!!").await;
    set_lifecycle(&server, BUCKET, &rule("noncurrent", "<Filter><Prefix>doc</Prefix></Filter>", "<NoncurrentVersionExpiration><NoncurrentDays>1</NoncurrentDays></NoncurrentVersionExpiration>")).await;
    let mut workers = take_over_workers(&server);
    // two versions are many, and their size is large
    server.app.scanner.scanner_excess_object_versions.store(2, Ordering::SeqCst);
    server.app.scanner.scanner_excess_object_versions_total_size.store(10, Ordering::SeqCst);

    let (usage, audit) = audited(normal_scan(&server)).await;

    let queued = workers.expiry();
    // the version below the second is a day noncurrent, the second is not (the third is just now its successor)
    assert_eq!(queued.noncurrent_versions(), BTreeSet::from([("doc".to_string(), first.version_id.clone())]));
    assert!(queued.noncurrent.iter().all(|task| task.bucket == BUCKET && task.events.iter().all(|event| event.action == lifecycle::DELETE_VERSION_ACTION)));
    assert!(queued.expire.is_empty());
    let bucket = &usage.buckets_usage[BUCKET];
    assert_eq!(bucket.size, (b"second".len() + b"third!!".len()) as u64, "the version that goes keeps no size");
    assert_eq!(bucket.versions_count, 2);
    let versions_alert = audit.iter().find(|entry| entry.event == "scanner:manyversions").expect("an alert of many versions");
    assert_eq!(versions_alert.tags["x-minio-versions"], serde_json::json!("2"), "two versions are left to the object");
    assert_eq!(versions_alert.api.bucket, BUCKET);
    assert!(audit.iter().any(|entry| entry.event == "scanner:largeversions" && entry.tags["x-minio-versions-count"] == serde_json::json!("2")), "{audit:?}");
    assert!(second.version_id != first.version_id);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_delete_marker_over_its_days_takes_all_the_versions_of_the_key() {
    let server = server_with_bucket("gaps-markers", true).await;
    put_at(&server, BUCKET, "covered", 10, b"covered data").await;
    let marker = delete_marker_at(&server, BUCKET, "covered", 5).await;
    let young_marker = {
        put_at(&server, BUCKET, "young", 10, b"young data").await;
        delete_marker_at(&server, BUCKET, "young", 0).await
    };
    set_lifecycle(&server, BUCKET, &rule("markers", EVERYTHING, "<DelMarkerExpiration><Days>1</Days></DelMarkerExpiration>")).await;
    let mut workers = take_over_workers(&server);

    normal_scan(&server).await;

    let queued = workers.expiry();
    // a marker that is over its day deletes the key with all its versions; one of today waits
    assert_eq!(queued.expired(), BTreeSet::from([("covered".to_string(), marker.version_id.clone(), action(lifecycle::DEL_MARKER_DELETE_ALL_VERSIONS_ACTION))]));
    assert!(!queued.expired().iter().any(|(_, version, _)| *version == young_marker.version_id));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_lone_expired_delete_marker_is_queued_as_a_noncurrent_removal() {
    let server = server_with_bucket("gaps-lone-marker", true).await;
    let version = put_at(&server, BUCKET, "gone", 10, b"data").await;
    let marker = delete_marker_at(&server, BUCKET, "gone", 5).await;
    // the version below the marker goes with the rule of its own, so the marker is alone when the scan reads it
    ObjectLayer::delete_object(&*server.objects(), &Ctx::background(), BUCKET, "gone", ObjectOptions { version_id: version.version_id.clone(), versioned: true, ..Default::default() }).await.expect("the version is removed");
    set_lifecycle(&server, BUCKET, &rule("cleanup", EVERYTHING, "<Expiration><ExpiredObjectDeleteMarker>true</ExpiredObjectDeleteMarker></Expiration>")).await;
    let mut workers = take_over_workers(&server);

    normal_scan(&server).await;

    let queued = workers.expiry();
    assert_eq!(queued.noncurrent_versions(), BTreeSet::from([("gone".to_string(), marker.version_id.clone())]));
    assert!(queued.noncurrent.iter().all(|task| task.events.iter().all(|event| event.action == lifecycle::DELETE_VERSION_ACTION)));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_expiry_of_all_versions_is_queued_unless_a_version_of_the_key_is_in_a_tier() {
    let server = server_with_bucket("gaps-delete-all", true).await;
    let _store = warm_tier(&server);
    // every version of this key is on disk
    put_at(&server, BUCKET, "hot", 20, b"hot first").await;
    let hot_latest = put_at(&server, BUCKET, "hot", 15, b"hot second").await;
    // a version below the latest is in the tier: the purge would refuse the key
    let tiered_first = put_at(&server, BUCKET, "mixed", 20, b"tiered first").await;
    transition_to_warm(&server, &tiered_first).await;
    put_at(&server, BUCKET, "mixed", 15, b"mixed latest").await;
    set_lifecycle(&server, BUCKET, &rule("all", EVERYTHING, "<Expiration><Days>1</Days><ExpiredObjectAllVersions>true</ExpiredObjectAllVersions></Expiration>")).await;
    let mut workers = take_over_workers(&server);
    let skipped_before = server.app.ilm.ilm_incomplete.snapshot()[ILM_INCOMPLETE_TIER_SKIPPED];

    let usage = normal_scan(&server).await;

    let queued = workers.expiry();
    assert_eq!(queued.expired(), BTreeSet::from([("hot".to_string(), hot_latest.version_id.clone(), action(lifecycle::DELETE_ALL_VERSIONS_ACTION))]));
    assert!(server.app.ilm.ilm_incomplete.snapshot()[ILM_INCOMPLETE_TIER_SKIPPED] > skipped_before, "the refused key is counted");
    // the versions hold their space until the purge removes them
    let bucket = &usage.buckets_usage[BUCKET];
    let held = b"hot first".len() + b"hot second".len() + b"tiered first".len() + b"mixed latest".len();
    assert_eq!(bucket.size, held as u64);
    assert_eq!(bucket.versions_count, 4);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_latest_version_in_a_tier_takes_the_expiry_of_the_transitioned_object_for_all_versions() {
    let server = server_with_bucket("gaps-delete-all-tiered", true).await;
    let _store = warm_tier(&server);
    put_at(&server, BUCKET, "cold", 20, b"cold first").await;
    let cold_latest = put_at(&server, BUCKET, "cold", 15, b"cold latest").await;
    transition_to_warm(&server, &cold_latest).await;
    set_lifecycle(&server, BUCKET, &rule("all", EVERYTHING, "<Expiration><Days>1</Days><ExpiredObjectAllVersions>true</ExpiredObjectAllVersions></Expiration>")).await;
    let mut workers = take_over_workers(&server);

    normal_scan(&server).await;

    let queued = workers.expiry();
    let tasks = queued.expired();
    assert_eq!(tasks.len(), 1, "{tasks:?}");
    assert_eq!(tasks.iter().next().unwrap().2, action(lifecycle::DELETE_ALL_VERSIONS_ACTION));
    assert!(queued.expire.iter().all(|task| task.obj_info.transitioned_object.status == lifecycle::TRANSITION_COMPLETE), "the task names the version that is in the tier");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_objects_a_transition_rule_selects_are_queued_for_transition_to_the_tier_of_the_rule() {
    let server = server_with_bucket("gaps-transition", false).await;
    put_at(&server, BUCKET, "cold/stale", 10, b"stale data").await;
    put_at(&server, BUCKET, "cold/fresh", 0, b"fresh").await;
    put_at(&server, BUCKET, "other/stale", 10, b"other data").await;
    set_lifecycle(&server, BUCKET, &rule("tier", "<Filter><Prefix>cold/</Prefix></Filter>", "<Transition><Days>1</Days><StorageClass>WARM</StorageClass></Transition>")).await;
    let mut workers = take_over_workers(&server);

    let usage = normal_scan(&server).await;

    let tasks = workers.transitions().await;
    let names: BTreeSet<&str> = tasks.iter().map(|task| task.obj_info.name.as_str()).collect();
    assert_eq!(names, BTreeSet::from(["cold/stale"]));
    assert!(tasks.iter().all(|task| task.event.action == lifecycle::TRANSITION_ACTION && task.event.storage_class == "WARM" && task.src == LC_EVENT_SRC_SCANNER));
    assert!(workers.expiry().expire.is_empty());
    // a transition does not change what the scan reports of the object
    assert_eq!(usage.buckets_usage[BUCKET].size, (b"stale data".len() + b"fresh".len() + b"other data".len()) as u64);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_noncurrent_version_a_rule_transitions_is_queued_as_a_version_transition() {
    let server = server_with_bucket("gaps-nc-transition", true).await;
    let first = put_at(&server, BUCKET, "doc", 20, b"first version").await;
    put_at(&server, BUCKET, "doc", 15, b"second").await;
    set_lifecycle(&server, BUCKET, &rule("tier", EVERYTHING, "<NoncurrentVersionTransition><NoncurrentDays>1</NoncurrentDays><StorageClass>WARM</StorageClass></NoncurrentVersionTransition>")).await;
    let workers = take_over_workers(&server);

    normal_scan(&server).await;

    let tasks = workers.transitions().await;
    let versions: BTreeSet<(&str, &str)> = tasks.iter().map(|task| (task.obj_info.name.as_str(), task.obj_info.version_id.as_str())).collect();
    assert_eq!(versions, BTreeSet::from([("doc", first.version_id.as_str())]));
    assert!(tasks.iter().all(|task| task.event.action == lifecycle::TRANSITION_VERSION_ACTION && task.event.storage_class == "WARM"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_object_no_rule_is_due_for_is_left_alone_and_counted_in_full() {
    let server = server_with_bucket("gaps-none", false).await;
    put_at(&server, BUCKET, "young", 0, b"young").await;
    put_at(&server, BUCKET, "unselected", 10, b"unselected").await;
    set_lifecycle(&server, BUCKET, &rule("expire", "<Filter><Prefix>young</Prefix></Filter>", "<Expiration><Days>30</Days></Expiration>")).await;
    let mut workers = take_over_workers(&server);

    let usage = scan(&server, 1, HEAL_NORMAL_SCAN).await;

    let queued = workers.expiry();
    assert!(queued.expire.is_empty() && queued.noncurrent.is_empty());
    assert!(workers.transitions().await.is_empty());
    assert_eq!(usage.buckets_usage[BUCKET].size, (b"young".len() + b"unselected".len()) as u64);
}
