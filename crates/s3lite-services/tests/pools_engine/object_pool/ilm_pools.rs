//! Lifecycle rules evaluated over the versions an object has in all pools: which expiry applies, and what a data movement
//! leaves to the expiry instead of moving.
use super::fixture::{TestServer, put_reader};
use crate::env::xml;
use s3lite_kernel::domain::kernel::miscutil::utc_now;
use s3lite_pools::HealingTrackerPersist;
use s3lite_pools::erasure_server_pool_lifecycle::{MigrationHistory, recheck_read_expiry};
use s3lite_ports::cmd::object_api_interface::{ExpirationOptions, MakeBucketOptions, ObjectOptions, TransitionOptions};
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::{ObjectLayer, ObjectRef};
use s3lite_replication::ActiveWorkerStatUpdate;
use s3lite_service_core::cmd::{BUCKET_LIFECYCLE_CONFIG, BucketConfigUpdates, ObjectIO, pools};
use s3lite_service_core::cmd::hub_ports::ReplicationStatsUpdates;
use s3lite_service_core::cmd::pools_types::LifecycleError;
use s3lite_service_core::internal::event;
use s3lite_site_repl::sr_deps_ports::SrDepsPorts;
use s3lite_types::cmd::ObjectInfo;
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
use s3lite_services::internal::bucket::lifecycle;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;

fn days_ago(days: i64) -> Timestamp {
    utc_now() - chrono::Duration::days(days)
}

async fn set_lifecycle(server: &TestServer, bucket: &str, rules: &str) {
    let xml = format!("<LifecycleConfiguration>{rules}</LifecycleConfiguration>");
    server.app.buckets.bucket_metadata_sys.update(&Ctx::background(), bucket, BUCKET_LIFECYCLE_CONFIG, xml.into_bytes()).await.expect("lifecycle configuration");
}

async fn put_old(server: &TestServer, pool: usize, bucket: &str, object: &str, data: &[u8], age_days: i64) -> ObjectInfo {
    let options = ObjectOptions { versioned: true, m_time: days_ago(age_days), ..Default::default() };
    let mut reader = put_reader(data);
    server.pools().server_pools[pool].put_object(ObjectRef::new(bucket, object), &mut reader, options).await.expect("old version")
}

#[tokio::test(flavor = "multi_thread")]
async fn the_expiry_of_a_version_applies_only_when_the_rules_say_so_with_the_versions_of_all_pools() {
    let server = TestServer::start_pools("ilm-all-pools", 2).await;
    let ctx = Ctx::background();
    server.objects().make_bucket(&ctx, "bucket", MakeBucketOptions { versioning_enabled: true, ..Default::default() }).await.unwrap();
    set_lifecycle(&server, "bucket", "<Rule><ID>noncurrent</ID><Status>Enabled</Status><Filter><Prefix>old/</Prefix></Filter><NoncurrentVersionExpiration><NoncurrentDays>1</NoncurrentDays></NoncurrentVersionExpiration></Rule><Rule><ID>current</ID><Status>Enabled</Status><Filter><Prefix>gone/</Prefix></Filter><Expiration><Days>1</Days></Expiration></Rule><Rule><ID>all</ID><Status>Enabled</Status><Filter><Prefix>purge/</Prefix></Filter><Expiration><Days>1</Days></Expiration><DelMarkerExpiration><Days>1</Days></DelMarkerExpiration></Rule>").await;
    let pools = server.pools();

    // old/key: an old and a newer version, in different pools
    let older = put_old(&server, 0, "bucket", "old/key", b"older", 10).await;
    let newer = put_old(&server, 1, "bucket", "old/key", b"newer", 5).await;
    let (versions, events, error) = pools.lifecycle_events_all_pools(&ctx, "bucket", "old/key").await;
    assert!(error.is_none(), "{error:?}");
    assert_eq!(versions.len(), 2);
    assert_eq!(events.len(), 2);
    assert_eq!(versions[0].version_id, newer.version_id, "newest first");

    let noncurrent = ObjectOptions { expiration: ExpirationOptions { expire: true, ..Default::default() }, version_id: older.version_id.clone(), versioned: true, ..Default::default() };
    let protection = pools.check_expiry_all_pools(&ctx, "bucket", "old/key", &noncurrent).await.unwrap();
    assert_eq!(protection.mode, "", "no Object Lock state on the version");
    let current = ObjectOptions { expiration: ExpirationOptions { expire: true, ..Default::default() }, version_id: newer.version_id.clone(), versioned: true, ..Default::default() };
    let refused = pools.check_expiry_all_pools(&ctx, "bucket", "old/key", &current).await.err().expect("the newest version does not expire as noncurrent");
    assert!(s3lite_errkit::find::<_, LifecycleError>(&refused).is_some(), "the newest version is not noncurrent: {refused}");
    let unknown = ObjectOptions { expiration: ExpirationOptions { expire: true, ..Default::default() }, version_id: "11111111-1111-1111-1111-111111111111".to_string(), ..Default::default() };
    assert!(pools.check_expiry_all_pools(&ctx, "bucket", "old/key", &unknown).await.is_err());
    assert!(pools.check_expiry_all_pools(&ctx, "bucket", "never-written", &unknown).await.is_err());
    assert!(pools.expiry_needs_all_pools(&noncurrent));
    assert!(!pools.expiry_needs_all_pools(&ObjectOptions::default()));
    assert!(!pools.expiry_needs_all_pools(&ObjectOptions { expiration: ExpirationOptions { expire: true, ..Default::default() }, transition: TransitionOptions { expire_restored: true, ..Default::default() }, versioned: true, ..Default::default() }));

    // gone/key: the latest version expires, which a delete marker (no version id) does
    put_old(&server, 0, "bucket", "gone/key", b"data", 10).await;
    let marker_expiry = ObjectOptions { expiration: ExpirationOptions { expire: true, ..Default::default() }, versioned: true, ..Default::default() };
    pools.check_expiry_all_pools(&ctx, "bucket", "gone/key", &marker_expiry).await.unwrap();
    let all_versions = ObjectOptions { expiration: ExpirationOptions { expire: true, ..Default::default() }, delete_prefix: true, versioned: true, ..Default::default() };
    assert!(pools.check_expiry_all_pools(&ctx, "bucket", "gone/key", &all_versions).await.is_err(), "the rule expires the current version only");
    assert!(pools.check_expiry_all_pools(&ctx, "bucket", "old/key", &marker_expiry).await.is_err());

    // a read that finds an expiring version rechecks it against all pools
    let object_api = server.objects();
    let (checked, event) = recheck_read_expiry(server.app, &ctx, &object_api, older.clone(), lifecycle::Event { action: lifecycle::DELETE_VERSION_ACTION, ..Default::default() }).await;
    assert_eq!(checked.version_id, older.version_id);
    assert_eq!(event.action, lifecycle::DELETE_VERSION_ACTION);
    let (kept, none) = recheck_read_expiry(server.app, &ctx, &object_api, newer.clone(), lifecycle::Event { action: lifecycle::DELETE_VERSION_ACTION, ..Default::default() }).await;
    assert_eq!(kept.version_id, newer.version_id);
    assert_eq!(none.action, lifecycle::NONE_ACTION, "the newest version does not expire as a noncurrent one");
    let (same, untouched) = recheck_read_expiry(server.app, &ctx, &object_api, older, lifecycle::Event { action: lifecycle::NONE_ACTION, ..Default::default() }).await;
    assert_eq!(same.name, "old/key");
    assert_eq!(untouched.action, lifecycle::NONE_ACTION);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_data_movement_leaves_a_due_expiry_to_the_scanner_only_when_all_pools_agree() {
    let server = TestServer::start_pools("ilm-migration", 2).await;
    let ctx = Ctx::background();
    server.objects().make_bucket(&ctx, "bucket", MakeBucketOptions { versioning_enabled: true, ..Default::default() }).await.unwrap();
    set_lifecycle(&server, "bucket", "<Rule><ID>noncurrent</ID><Status>Enabled</Status><Filter><Prefix>old/</Prefix></Filter><NoncurrentVersionExpiration><NoncurrentDays>1</NoncurrentDays></NoncurrentVersionExpiration></Rule>").await;
    let pools = server.pools();
    let older = put_old(&server, 0, "bucket", "old/key", b"older", 10).await;
    put_old(&server, 0, "bucket", "old/key", b"newer", 5).await;

    let mut history = MigrationHistory::default();
    let event = lifecycle::Event { action: lifecycle::DELETE_VERSION_ACTION, ..Default::default() };
    assert!(pools.migration_expiry_applies(&ctx, &older, &event, &mut history).await);
    assert!(history.loaded, "the history of the key is read once");
    assert!(pools.migration_expiry_applies(&ctx, &older, &event, &mut history).await);
    let current = ObjectInfo { version_id: "11111111-1111-1111-1111-111111111111".to_string(), ..older.clone() };
    assert!(!pools.migration_expiry_applies(&ctx, &current, &event, &mut history).await, "a version that does not expire is moved");

    let mut tier_history = MigrationHistory::default();
    let all = lifecycle::Event { action: lifecycle::DELETE_ALL_VERSIONS_ACTION, ..Default::default() };
    let applies = pools.migration_expiry_applies(&ctx, &older, &all, &mut tier_history).await;
    assert!(tier_history.tier_loaded && !tier_history.tier_blocked);
    assert!(!applies, "the rules do not expire all versions of this key");
    tier_history.load_tier(&ctx, &pools, "bucket", "old/key").await;

    let restored = lifecycle::Event { action: lifecycle::DELETE_RESTORED_ACTION, ..Default::default() };
    let mut restored_history = MigrationHistory::default();
    assert!(pools.migration_expiry_applies(&ctx, &older, &restored, &mut restored_history).await, "a restored copy expires by its own date");
}
