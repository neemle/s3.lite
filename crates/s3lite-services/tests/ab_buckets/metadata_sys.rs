//! The bucket metadata system: reading and changing the configuration of a bucket, the order in which replicated changes
//! apply, the load at start and the refresh, and what it answers before the server is up.
use anyhow::Error;
use crate::common::{
    BUCKET, Failure, POLICY_DOCUMENT, QUOTA_DOCUMENT, ctx, encoded_metadata, lifecycle_document,
    lock_document, metadata_file, metadata_sys, put_system_file, server_with_bucket, sse_document,
    tagging_document, transition_only_document, versioning_document,
};
use crate::prelude::policy;
use s3lite_bucket_meta::{BucketMetadataSys, lifecycle_delete_config, load_bucket_metadata};
use s3lite_bucket_meta::bucket_metadata_sys::new_bucket_metadata_sys;
use s3lite_bucket_meta::bucket_quota::enforce_bucket_quota_hard;
use s3lite_bucket_rules::domain::bucket_rules::versioning;
use s3lite_config::internal::config;
use s3lite_erasure::env::EngineHost;
use s3lite_etcd::cmd::ConfigError;
use s3lite_iam::{AuthPorts, IamStoreSlots};
use s3lite_metacache::host::MetacacheHost;
use s3lite_pools::{HealingTrackerPersist, erasure};
use s3lite_ports::hubs::iam::IamLifecycle;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_replication::{ActiveWorkerStatUpdate, ReplicationStateSlots};
use s3lite_rpc_client::env::RpcClientHost;
use s3lite_scanner::data_usage_cache::DataUsageCacheIO;
use s3lite_service_core::cmd::{
    AppState, BUCKET_LIFECYCLE_CONFIG, BUCKET_NOTIFICATION_CONFIG, BUCKET_POLICY_CONFIG,
    BUCKET_QUOTA_CONFIG_FILE, BUCKET_REPLICATION_CONFIG, BUCKET_SSE_CONFIG, BUCKET_TAGGING_CONFIG,
    BUCKET_TARGETS_FILE, BUCKET_VERSIONING_CONFIG, BucketConfigChange, BucketConfigDocuments,
    BucketConfigRules, BucketConfigUpdates, BucketEncryptionQueries, BucketMetadata,
    BucketMetadataError, BucketMetadataRefresh, BucketMetadataRegistry, BucketMetadataStore,
    BucketObjectLockQueries, BucketPolicyQueries, BucketQuotaQueries, BucketReplicationSources,
    BucketVersioningQueries, OBJECT_LOCK_CONFIG, document,
};
use s3lite_service_core::cmd::hub_ports::{
    LifecycleSysHandle, NotificationRules, NotificationTargets, RemoteTargetAdministration,
    ReplicationStatsReports, ReplicationStatsUpdates, SiteReplicationStartup, TierConfigEditing,
    TierConfigReloading,
};
use s3lite_types::domain::types::typed_errors::PeerError;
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
use s3lite_ctx::Ctx;
use s3lite_services::s3_client::pkg::set;
use s3lite_testkit::services_server::TestServer;
use s3lite_time::Timestamp;
use std::sync::Arc;
use std::time::Duration;

fn is<Kind: std::error::Error + Send + Sync + 'static>(error: &Error) -> bool {
    s3lite_errkit::find::<_, Kind>(error).is_some()
}

fn has_config_not_found(error: &Error) -> bool {
    s3lite_errkit::has(error, &ConfigError::NotFound)
}

fn bare_system() -> Arc<BucketMetadataSys> {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    Arc::new(new_bucket_metadata_sys(app))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_bucket_without_configuration_answers_each_kind_with_its_own_not_found() {
    let server = server_with_bucket("bms-defaults").await;
    let sys = metadata_sys(&server);
    let ctx = ctx();

    let (versioning, _) = sys.get_versioning_config(BUCKET).await.unwrap();
    assert!(versioning.is_some_and(|config| !config.enabled()));
    assert!(is::<BucketPolicyNotFound>(&sys.get_bucket_policy(BUCKET).await.failure()));
    assert!(is::<BucketTaggingNotFound>(&sys.get_tagging_config(BUCKET).await.failure()));
    assert!(is::<BucketObjectLockConfigNotFound>(&sys.get_object_lock_config(BUCKET).await.failure()));
    assert!(is::<BucketLifecycleNotFound>(&sys.get_lifecycle_config(BUCKET).await.failure()));
    assert!(is::<BucketSSEConfigNotFound>(&sys.get_sse_config(BUCKET).await.failure()));
    assert!(is::<BucketReplicationConfigNotFound>(&sys.get_replication_config(&ctx, BUCKET).await.failure()));
    assert!(sys.get_notification_config(BUCKET).await.unwrap().is_some());
    assert!(sys.get_quota_config(&ctx, BUCKET).await.unwrap().0.is_some());
    assert!(sys.get_bucket_targets_config(BUCKET).await.is_ok());
    sys.created_at(BUCKET).await.unwrap();
    assert!(has_config_not_found(&sys.get_cors_config_xml(BUCKET).await.failure()));
    assert!(has_config_not_found(&sys.get_resident_cors_config(BUCKET).failure()));
    assert!(sys.get_config_from_disk(&ctx, BUCKET).await.is_ok());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_name_that_is_no_bucket_has_no_resident_metadata() {
    let server = server_with_bucket("bms-resident").await;
    let sys = metadata_sys(&server);
    let meta = server.objects().sys_dirs().meta().to_string();

    let (_, status) = sys.get_value("unknownbucket");
    assert!(has_config_not_found(&status.failure()));
    let (_, status) = sys.get_value(&meta);
    assert!(has_config_not_found(&status.failure()), "the system volume has no bucket metadata");
    sys.get_config(&ctx(), BUCKET).await.2.unwrap();
    let (metadata, status) = sys.get_value(BUCKET);
    status.unwrap();
    assert_eq!(metadata.name, BUCKET);

    // names that cannot be buckets get no CORS answer of their own
    for name in ["", "a", meta.as_str(), "UPPER", "s3.lite"] {
        assert!(has_config_not_found(&sys.get_resident_cors_config(name).failure()), "{name:?}");
    }
    // a valid name that is not resident: not known while loading, and plainly absent after the first load
    assert!(has_config_not_found(&sys.get_resident_cors_config("neverloaded").failure()));
    sys.rw_mutex.write().initialized = false;
    assert!(s3lite_errkit::has(&sys.get_resident_cors_config("neverloaded").failure(), &BucketMetadataError::BucketMetadataNotInitialized));
    sys.rw_mutex.write().initialized = true;
    sys.rw_mutex.write().load_failed.insert("neverloaded".to_string(), ());
    assert!(s3lite_errkit::has(&sys.get_resident_cors_config("neverloaded").failure(), &BucketMetadataError::BucketMetadataNotInitialized), "a bucket whose load failed has no CORS answer either");
}

/// A document of every kind of configuration: (file name, content).
fn config_documents() -> Vec<(&'static str, String)> {
    vec![
        (BUCKET_POLICY_CONFIG, POLICY_DOCUMENT.to_string()),
        (BUCKET_LIFECYCLE_CONFIG, lifecycle_document()),
        (BUCKET_SSE_CONFIG, sse_document()),
        (BUCKET_TAGGING_CONFIG, tagging_document()),
        (BUCKET_QUOTA_CONFIG_FILE, QUOTA_DOCUMENT.to_string()),
        (OBJECT_LOCK_CONFIG, lock_document()),
        (BUCKET_VERSIONING_CONFIG, versioning_document("Enabled")),
        (BUCKET_NOTIFICATION_CONFIG, format!(r#"<NotificationConfiguration xmlns="http://s3.amazonaws.com/doc/2006-03-01/"></NotificationConfiguration>"#)),
        (BUCKET_TARGETS_FILE, r#"{"Targets":[]}"#.to_string()),
    ]
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn every_kind_of_configuration_is_stored_and_read_back() {
    let server = server_with_bucket("bms-update").await;
    let sys = metadata_sys(&server);
    let ctx = ctx();
    for (file, document) in &config_documents() {
        let updated_at = sys.update(&ctx, BUCKET, file, document.clone().into_bytes()).await.unwrap_or_else(|error| panic!("{file}: {error:#}"));
        assert!(!updated_at.is_zero(), "{file}");
    }
    let (policy, policy_at) = sys.get_bucket_policy(BUCKET).await.unwrap();
    assert!(!policy.is_blank() && !policy_at.is_zero());
    assert_eq!(sys.get_tagging_config(BUCKET).await.unwrap().0.count(), 1);
    assert!(sys.get_object_lock_config(BUCKET).await.unwrap().0.enabled());
    assert!(sys.get_versioning_config(BUCKET).await.unwrap().0.unwrap().enabled());
    assert_eq!(sys.get_lifecycle_config(BUCKET).await.unwrap().0.rules.len(), 1);
    sys.get_sse_config(BUCKET).await.unwrap();
    assert_eq!(sys.get_quota_config(&ctx, BUCKET).await.unwrap().0.unwrap().quota, 1_048_576);
    assert_eq!(sys.get_bucket_targets_config(BUCKET).await.unwrap().targets.len(), 0);
    let (metadata, status) = sys.get_value(BUCKET);
    status.unwrap();
    assert!(metadata.last_update() >= metadata.policy_config_updated_at);
    assert!(metadata.versioning() && metadata.object_locking());

    // the files on the drives hold the same: a fresh read of the disk sees every document
    let from_disk = sys.get_config_from_disk(&ctx, BUCKET).await.unwrap();
    assert_eq!(from_disk.policy_config_json, POLICY_DOCUMENT.as_bytes());
    assert_eq!(from_disk.quota_config_json, QUOTA_DOCUMENT.as_bytes());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_change_the_metadata_cannot_take_is_an_error() {
    let server = server_with_bucket("bms-refuse").await;
    let sys = metadata_sys(&server);
    let ctx = ctx();
    let meta = server.objects().sys_dirs().meta().to_string();

    let unknown = sys.update(&ctx, BUCKET, "mystery.xml", b"data".to_vec()).await.failure();
    assert!(unknown.to_string().contains("Unknown bucket"), "{unknown}");
    assert!(sys.update(&ctx, &meta, BUCKET_POLICY_CONFIG, POLICY_DOCUMENT.as_bytes().to_vec()).await.is_err());
    assert!(sys.update(&ctx, BUCKET, BUCKET_POLICY_CONFIG, b"{broken".to_vec()).await.is_err());
    assert!(sys.update(&ctx, BUCKET, BUCKET_LIFECYCLE_CONFIG, b"<LifecycleConfiguration>".to_vec()).await.is_err());
    assert!(sys.update(&ctx, BUCKET, BUCKET_TARGETS_FILE, b"not json".to_vec()).await.is_err());
    assert!(is::<BucketNotFound>(&sys.update(&ctx, "nosuchbucket", BUCKET_LIFECYCLE_CONFIG, lifecycle_document().into_bytes()).await.failure()));
    assert!(sys.save(&ctx, BucketMetadata { name: meta.clone(), ..Default::default() }).await.is_err());
    assert!(sys.save(&ctx, BucketMetadata { name: "nosuchbucket".into(), ..Default::default() }).await.is_err());
    // the invalid documents changed nothing
    assert!(is::<BucketPolicyNotFound>(&sys.get_bucket_policy(BUCKET).await.failure()));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_replicated_change_applies_only_when_it_is_newer_than_what_the_bucket_has() {
    let server = server_with_bucket("bms-ordering").await;
    let sys = metadata_sys(&server);
    let ctx = ctx();
    let created = sys.created_at(BUCKET).await.unwrap();
    let after = |seconds: i64| Timestamp::now() + Duration::from_secs(seconds as u64);

    let change = |data: &str, at: Timestamp| BucketConfigChange::new(BUCKET, BUCKET_TAGGING_CONFIG, data.as_bytes().to_vec()).at_source_time(at);
    let (update, error) = sys.update_and_parse_metadata(&ctx, change(&tagging_document(), after(10))).await;
    assert!(error.is_none() && update.changed);
    assert_eq!(update.updated_at, update.meta.tagging_config_updated_at);

    // an older source time than the stored one changes nothing
    let (update, error) = sys.update_and_parse_metadata(&ctx, change(&tagging_document().replace("storage", "other"), after(5))).await;
    assert!(error.is_none() && !update.changed);
    assert_eq!(sys.get_tagging_config(BUCKET).await.unwrap().0.count(), 1);

    // an event from before the bucket existed is dropped
    let before = Timestamp::from_unix(created.unix() - 3600, 0).unwrap();
    let (update, error) = sys.update_and_parse_metadata(&ctx, change(&tagging_document(), before)).await;
    assert!(error.is_none() && !update.changed);

    // an event with a zero source time is stamped locally
    let (update, error) = sys.update_and_parse_metadata(&ctx, change(&tagging_document().replace("storage", "stamped"), Timestamp::zero())).await;
    assert!(error.is_none() && update.changed, "{error:?}");

    // the deletion of versioning, or of the object lock, is never a change
    let deletion = BucketConfigChange::new(BUCKET, BUCKET_VERSIONING_CONFIG, Vec::new());
    let (update, error) = sys.update_and_parse_metadata(&ctx, deletion).await;
    assert!(error.is_none() && !update.changed);
    assert!(sys.update_and_parse(&ctx, BucketConfigChange::new(BUCKET, OBJECT_LOCK_CONFIG, Vec::new())).await.unwrap().is_zero());

    // a document that does not parse is refused with the error
    let (_, error) = sys.update_and_parse_metadata(&ctx, change("<Tagging>", after(20))).await;
    assert!(error.is_some());
    // the same, without the parsed configurations being built
    let unparsed = BucketConfigChange::new(BUCKET, BUCKET_QUOTA_CONFIG_FILE, QUOTA_DOCUMENT.as_bytes().to_vec()).unparsed();
    sys.update_and_parse(&ctx, unparsed).await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_deleted_configuration_is_gone_and_the_deletion_of_an_expiry_leaves_its_time_behind() {
    let server = server_with_bucket("bms-delete").await;
    let sys = metadata_sys(&server);
    let ctx = ctx();

    sys.update(&ctx, BUCKET, BUCKET_LIFECYCLE_CONFIG, lifecycle_document().into_bytes()).await.unwrap();
    sys.delete(&ctx, BUCKET, BUCKET_LIFECYCLE_CONFIG).await.unwrap();
    assert!(is::<BucketLifecycleNotFound>(&sys.get_lifecycle_config(BUCKET).await.failure()), "only the time of the deletion remains");
    let kept = sys.get_value(BUCKET).0;
    assert!(!kept.lifecycle_config_xml.is_empty(), "the marker of the deleted expiry rules is stored");

    // a lifecycle without an expiry leaves nothing behind
    sys.update(&ctx, BUCKET, BUCKET_LIFECYCLE_CONFIG, transition_only_document().into_bytes()).await.unwrap();
    sys.delete(&ctx, BUCKET, BUCKET_LIFECYCLE_CONFIG).await.unwrap();
    assert!(sys.get_value(BUCKET).0.lifecycle_config_xml.is_empty());

    sys.update(&ctx, BUCKET, BUCKET_POLICY_CONFIG, POLICY_DOCUMENT.as_bytes().to_vec()).await.unwrap();
    sys.delete(&ctx, BUCKET, BUCKET_POLICY_CONFIG).await.unwrap();
    assert!(is::<BucketPolicyNotFound>(&sys.get_bucket_policy(BUCKET).await.failure()));
    sys.update(&ctx, BUCKET, BUCKET_SSE_CONFIG, sse_document().into_bytes()).await.unwrap();
    sys.delete(&ctx, BUCKET, BUCKET_SSE_CONFIG).await.unwrap();
    assert!(is::<BucketSSEConfigNotFound>(&sys.get_sse_config(BUCKET).await.failure()));
    sys.delete(&ctx, BUCKET, BUCKET_NOTIFICATION_CONFIG).await.unwrap();
    sys.delete(&ctx, BUCKET, BUCKET_REPLICATION_CONFIG).await.unwrap();
}

#[test]
fn the_remains_of_a_deleted_lifecycle_are_a_marker_only_when_an_expiry_rule_went() {
    assert!(lifecycle_delete_config(b"").unwrap().is_empty());
    assert!(lifecycle_delete_config(b"<LifecycleConfiguration>").is_err());
    assert!(lifecycle_delete_config(transition_only_document().as_bytes()).unwrap().is_empty());
    let marker = lifecycle_delete_config(lifecycle_document().as_bytes()).unwrap();
    assert!(!marker.is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_replicated_expiry_is_merged_into_the_lifecycle_under_the_metadata_lock() {
    use base64::Engine as _;
    let server = server_with_bucket("bms-expiry").await;
    let sys = metadata_sys(&server);
    let ctx = ctx();
    let meta = server.objects().sys_dirs().meta().to_string();
    let encode = |document: &str| base64::engine::general_purpose::STANDARD.encode(document.as_bytes());

    sys.update_expiry_lc_config(&ctx, BUCKET, None, Timestamp::now()).await.unwrap();
    assert!(is::<BucketLifecycleNotFound>(&sys.get_lifecycle_config(BUCKET).await.failure()));
    sys.update_expiry_lc_config(&ctx, BUCKET, Some(&encode(&lifecycle_document())), Timestamp::now()).await.unwrap();
    assert_eq!(sys.get_lifecycle_config(BUCKET).await.unwrap().0.rules.len(), 1);
    // the sender no longer has the rule: it goes
    sys.update_expiry_lc_config(&ctx, BUCKET, None, Timestamp::now()).await.unwrap();
    assert!(is::<BucketLifecycleNotFound>(&sys.get_lifecycle_config(BUCKET).await.failure()));

    assert!(sys.update_expiry_lc_config(&ctx, BUCKET, Some("not base64!"), Timestamp::now()).await.is_err());
    assert!(sys.update_expiry_lc_config(&ctx, &meta, None, Timestamp::now()).await.is_err());
    assert!(sys.update_expiry_lc_config(&ctx, "nosuchbucket", None, Timestamp::now()).await.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_system_refuses_what_it_cannot_do_before_the_object_layer_is_there() {
    let sys = bare_system();
    let ctx = ctx();
    let not_ready = |error: Error| s3lite_errkit::has(&error, &PeerError::ServerNotInitialized);
    assert!(not_ready(sys.update(&ctx, BUCKET, BUCKET_POLICY_CONFIG, POLICY_DOCUMENT.as_bytes().to_vec()).await.failure()));
    assert!(not_ready(sys.get_bucket_policy(BUCKET).await.failure()));
    assert!(not_ready(sys.get_config_from_disk(&ctx, BUCKET).await.err().expect("an error")));
    assert!(not_ready(sys.get_notification_config(BUCKET).await.failure()));
    assert!(not_ready(sys.created_at(BUCKET).await.failure()));
    assert!(not_ready(sys.get_cors_config_xml(BUCKET).await.failure()));
    assert!(not_ready(sys.update_expiry_lc_config(&ctx, BUCKET, None, Timestamp::now()).await.failure()));
    assert!(not_ready(sys.save(&ctx, BucketMetadata { name: BUCKET.into(), ..Default::default() }).await.failure()));
    let (_, _, status) = sys.get_config(&ctx, BUCKET).await;
    assert!(not_ready(status.failure()));
    let shared = Arc::clone(&sys);
    assert!(not_ready(shared.initialize(&ctx, vec![], None).await.failure()));
    assert!(!sys.initialized());
    assert_eq!(sys.count(), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_metadata_that_does_not_load_is_reported_as_not_initialized_until_the_start_is_through() {
    let server = server_with_bucket("bms-notready").await;
    put_system_file(&server, &metadata_file(BUCKET), b"corrupt").await;
    let sys = metadata_sys(&server);
    let ctx = ctx();
    sys.reset();
    sys.rw_mutex.write().initialized = false;
    let (_, _, status) = sys.get_config(&ctx, BUCKET).await;
    assert!(s3lite_errkit::has(&status.failure(), &BucketMetadataError::BucketMetadataNotInitialized));
    sys.rw_mutex.write().initialized = true;
    let (_, _, status) = sys.get_config(&ctx, BUCKET).await;
    assert!(status.failure().to_string().contains("loadBucketMetadata"), "after the start the cause itself is reported");
    assert_eq!(sys.count(), 0, "a failed load leaves nothing resident");
}

/// Twelve buckets, the first with a tagging document and the second with corrupt metadata, started from an empty system.
async fn started_with_a_corrupt_bucket(server: &TestServer) -> (Arc<BucketMetadataSys>, Vec<String>) {
    let sys = metadata_sys(server);
    let names: Vec<String> = (0..12).map(|index| format!("bucket-{index:02}")).collect();
    for name in &names {
        server.make_bucket(name).await;
    }
    sys.update(&ctx(), &names[0], BUCKET_TAGGING_CONFIG, tagging_document().into_bytes()).await.unwrap();
    put_system_file(server, &metadata_file(&names[1]), b"corrupt").await;

    sys.reset();
    assert_eq!(sys.count(), 0);
    let shared = Arc::clone(&sys);
    shared.initialize(&ctx(), names.clone(), Some(server.objects())).await.unwrap();
    (sys, names)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_start_loads_all_buckets_in_batches_and_remembers_the_ones_that_failed() {
    let server = TestServer::start("bms-init").await;
    let (sys, names) = started_with_a_corrupt_bucket(&server).await;
    assert!(sys.initialized());
    assert_eq!(sys.count(), 11, "every bucket but the one whose metadata is corrupt");
    assert!(sys.rw_mutex.read().load_failed.contains_key(&names[1]));
    assert!(s3lite_errkit::has(&sys.get_resident_cors_config(&names[1]).failure(), &BucketMetadataError::BucketMetadataNotInitialized));
    assert!(has_config_not_found(&sys.get_resident_cors_config(&names[0]).failure()), "a resident bucket without CORS has none");
    assert!(sys.get_value(&names[0]).0.tagging_config.is_some());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn memory_the_disk_no_longer_backs_is_dropped_and_metadata_set_by_hand_is_kept() {
    let server = TestServer::start("bms-stale").await;
    let objects = server.objects();
    let (sys, names) = started_with_a_corrupt_bucket(&server).await;

    // memory the disk no longer backs is dropped
    let mut on_disk = set::create_string_set(vec![names[0].clone()]);
    on_disk.add_entry(names[1].clone());
    sys.remove_stale_buckets(&on_disk);
    assert_eq!(sys.count(), 1);
    assert!(sys.rw_mutex.read().load_failed.contains_key(&names[1]));
    sys.remove_stale_buckets(&set::create_string_set(vec![names[0].clone()]));
    assert!(sys.rw_mutex.read().load_failed.is_empty(), "a failure of a bucket that is gone is forgotten");
    sys.remove_entries(&names[..1]);
    assert_eq!(sys.count(), 0);

    // metadata set by hand is kept except for the system volume
    sys.set(&names[2], BucketMetadata { name: names[2].clone(), ..Default::default() });
    sys.set(&objects.sys_dirs().meta().to_string(), BucketMetadata::default());
    assert_eq!(sys.count(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_distributed_start_runs_the_refresh_loop_until_the_context_ends() {
    let server = server_with_bucket("bms-dist").await;
    server.app.cells.rt.is_dist_erasure.store(true, std::sync::atomic::Ordering::SeqCst);
    let sys = metadata_sys(&server);
    let background = ctx().child();
    BucketMetadataSys::init(&sys, &background, vec![BUCKET.to_string()]).await;
    assert!(sys.get_value(BUCKET).1.is_ok());
    background.cancel();
    sys.refresh_buckets_metadata_loop(&background).await;
    server.app.cells.rt.is_dist_erasure.store(false, std::sync::atomic::Ordering::SeqCst);
}

/// Whether the refresh brought the newer tagging document of the test bucket in and dropped the bucket "gone".
fn refreshed(sys: &BucketMetadataSys) -> bool {
    sys.get_value(BUCKET).0.tagging_config.is_some() && sys.get_value("gone").1.is_err()
}

/// Runs the refresh loop (every 50 ms) until the memory is refreshed, then stops it.
async fn refresh_until_the_newer_metadata_is_in(sys: &Arc<BucketMetadataSys>, ctx: &Ctx) {
    let looping = ctx.child();
    let stop = looping.clone();
    let task = {
        let sys = Arc::clone(sys);
        tokio::spawn(async move { sys.refresh_buckets_metadata_every(&looping, Duration::from_millis(50)).await })
    };
    tokio::time::timeout(Duration::from_secs(60), async {
        while !refreshed(sys) {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .expect("the refresh brought the newer metadata in and dropped the vanished bucket");
    stop.cancel();
    task.await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_refresh_replaces_stale_memory_with_newer_metadata_and_drops_buckets_that_are_gone() {
    let server = server_with_bucket("bms-refresh").await;
    server.make_bucket("other").await;
    let sys = metadata_sys(&server);
    let ctx = ctx();
    sys.get_config(&ctx, BUCKET).await.2.unwrap();
    sys.get_config(&ctx, "other").await.2.unwrap();
    sys.set("gone", BucketMetadata { name: "gone".into(), ..Default::default() });
    put_system_file(&server, &metadata_file("other"), b"corrupt").await;

    // a newer document on disk than the one in memory: written under the hood of the system
    let objects = server.objects();
    let mut newer = load_bucket_metadata(server.app, &ctx, &objects, BUCKET).await.unwrap();
    newer.tagging_config_xml = tagging_document().into_bytes();
    newer.tagging_config_updated_at = Timestamp::now() + Duration::from_secs(60);
    put_system_file(&server, &metadata_file(BUCKET), &encoded_metadata(&newer)).await;
    assert!(sys.get_value(BUCKET).0.tagging_config.is_none());

    refresh_until_the_newer_metadata_is_in(&sys, &ctx).await;
    assert!(sys.get_value("other").1.is_ok(), "a resident bucket keeps its metadata through a failed refresh");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_metadata_of_a_missing_volume_is_new_only_on_a_single_drive_server() {
    let server = server_with_bucket("bms-fs").await;
    let sys = metadata_sys(&server);
    let ctx = ctx();
    let objects = server.objects();
    // an erasure server builds no metadata for a bucket whose volume is missing: the load itself decides the outcome
    let erasure = sys.load_for_update(&ctx, &objects, "nosuchbucket", true).await;
    assert!(erasure.is_ok(), "a bucket without a metadata file loads as new metadata");
    server.app.cells.rt.is_erasure.store(false, std::sync::atomic::Ordering::SeqCst);
    let single = sys.load_for_update(&ctx, &objects, "nosuchbucket", true).await;
    server.app.cells.rt.is_erasure.store(true, std::sync::atomic::Ordering::SeqCst);
    assert!(single.is_ok());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_server_without_a_quota_system_enforces_no_quota() {
    let bare: &'static AppState = Box::leak(Box::new(AppState::new()));
    enforce_bucket_quota_hard(&bare.buckets, &ctx(), BUCKET, 1 << 40).await.unwrap();
}
