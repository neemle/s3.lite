//! The expiry a decommission or rebalance walk hands back to the lifecycle: the version it deletes before the source
//! is retired, the version it leaves alone, and the walk it stops when the delete the walk queued no longer holds.
use crate::erasure_server_pool::pool_fixture_tests::*;
use crate::erasure_server_pool::tier_fixture_tests::*;
use crate::internal::bucket::lifecycle;
use crate::internal::bucket::object::lock as objectlock;
use crate::internal::bucket::versioning;
use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use std::collections::HashMap;
use std::sync::Arc;

/// The moment the bucket got its lifecycle document: a walk stamps every version it queues with it, and an expiry
/// whose stamp the bucket no longer carries is refused before a single pool is read.
const RULE_STAMP: i64 = 1_700_000_500;

fn at(secs: i64) -> Timestamp {
    Timestamp::from_secs_nanos(secs, 0)
}

/// One enabled rule of the bucket, built from the elements the caller names.
fn rule(elements: &str) -> lifecycle::Lifecycle {
    let xml = format!("<LifecycleConfiguration><Rule><ID>age</ID><Status>Enabled</Status>{elements}</Rule></LifecycleConfiguration>");
    lifecycle::Lifecycle::unmarshal_xml_bytes(xml.as_bytes()).expect("a lifecycle document the S3 layer accepts")
}

/// The lifecycle document that expires the latest version and every noncurrent one of the bucket.
const AGE_LATEST_AND_NONCURRENT: &str = "<Expiration><Days>1</Days></Expiration>\
    <NoncurrentVersionExpiration><NoncurrentDays>1</NoncurrentDays></NoncurrentVersionExpiration>";

/// The lifecycle document that purges every version of the key once it is a day old.
const AGE_ALL_VERSIONS: &str = "<Expiration><Days>1</Days><ExpiredObjectAllVersions>true</ExpiredObjectAllVersions></Expiration>";

/// The bucket of the fixture, with the lifecycle document the test names and the stamp the walk queued under.
fn bucket_with(pools: &ErasureServerPools, lifecycle_rules: &str, bucket_versioning: Option<versioning::Versioning>, object_lock: Option<objectlock::Config>) {
    pools.deps.buckets.bucket_metadata_sys.set(
        WRITABLE_BUCKET,
        BucketMetadata {
            name: WRITABLE_BUCKET.into(),
            created: at(1_700_000_000),
            lifecycle_config: Some(Arc::new(rule(lifecycle_rules))),
            lifecycle_config_updated_at: at(RULE_STAMP),
            versioning_config: bucket_versioning.map(Arc::new),
            object_lock_config: object_lock.map(Arc::new),
            ..Default::default()
        },
    );
}

/// A versioned bucket with the lifecycle document the test names.
fn versioned_bucket(pools: &ErasureServerPools, lifecycle_rules: &str) {
    bucket_with(pools, lifecycle_rules, Some(versioning::Versioning { status: versioning::ENABLED.into(), ..Default::default() }), None);
}

/// The write of one version of the name into one named pool, at a time the test chooses, with the metadata it asks for.
async fn write_version(pools: &ErasureServerPools, pool: usize, when: Timestamp, user_defined: HashMap<String, String>) -> ObjectInfo {
    let mut body = body_of(WRITABLE_BYTES);
    let options = ObjectOptions { versioned: true, m_time: when, user_defined, ..Default::default() };
    pools.server_pools[pool].put_object(ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), &mut body, options).await.expect("a versioned write into a healthy pool")
}

/// The write of the current copy of the name into one named pool, in a bucket without versions.
async fn write_copy(pools: &ErasureServerPools, pool: usize, when: Timestamp) -> ObjectInfo {
    let mut body = body_of(WRITABLE_BYTES);
    let options = ObjectOptions { m_time: when, ..Default::default() };
    pools.server_pools[pool].put_object(ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), &mut body, options).await.expect("a write into a healthy pool")
}

/// The version a walk queued for the expiry, as the walk read it from its own pool.
fn queued(version_id: &str, when: Timestamp, action: lifecycle::Action) -> MigrationExpiredVersion {
    MigrationExpiredVersion {
        version: FileInfo { version_id: version_id.into(), mod_time: when, size: WRITABLE_BYTES.len() as i64, deleted: false, ..Default::default() },
        event: lifecycle::Event { action, ..Default::default() },
        lifecycle_updated_at: at(RULE_STAMP),
        source: LC_EVENT_SRC_SCANNER,
    }
}

/// The expiry of the name that the walk of `source` asks the pools to run before it retires anything.
async fn expiry(pools: &ErasureServerPools, source: usize, expired: &[MigrationExpiredVersion]) -> Result<()> {
    pools.apply_migration_expiry(&Ctx::background(), ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), source, expired).await
}

/// Whether a pool answered that it could not reach its read quorum for the name, which is how a set whose drives
/// cannot describe the object answers: not "not here", but "no answer".
fn no_answer(err: &anyhow::Error) -> bool {
    s3lite_errkit::find::<_, ErasureError>(err).is_some_and(|found| matches!(found, ErasureError::ReadQuorum))
}

/// Whether any pool still holds the addressed version.
async fn holds(pools: &ErasureServerPools, version_id: &str) -> bool {
    pools.copies_of_version(&Ctx::background(), ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), version_id).await.expect("the pools answer for a version").is_some()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_noncurrent_version_a_walk_handed_to_the_expiry_is_deleted_and_the_latest_version_is_left_behind() {
    let (pools, _) = writable_pools(2, 4);
    versioned_bucket(&pools, AGE_LATEST_AND_NONCURRENT);
    // The delete of a version notifies: the notifier slot a node fills at boot is what the expiry delivers to, and the fixture fills it with the tier services of the node.
    install_tier_services(&pools);
    let older = write_version(&pools, 0, at(1_700_000_000), HashMap::new()).await;
    let newest = write_version(&pools, 0, at(1_700_000_100), HashMap::new()).await;
    let expired = [queued(&older.version_id, older.mod_time, lifecycle::DELETE_VERSION_ACTION)];

    expiry(&pools, 0, &expired).await.expect("the walk may leave the version the lifecycle owns to the expiry");

    assert!(!holds(&pools, &older.version_id).await, "the noncurrent version the rule expires is gone from the drives");
    assert!(holds(&pools, &newest.version_id).await, "the expiry of one version never touches the latest one");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_version_no_pool_holds_anymore_expires_without_anything_being_deleted() {
    let (pools, _) = writable_pools(2, 4);
    versioned_bucket(&pools, AGE_LATEST_AND_NONCURRENT);
    write_version(&pools, 0, at(1_700_000_100), HashMap::new()).await;
    let expired = [queued("a-version-a-client-deleted", at(1_700_000_000), lifecycle::DELETE_VERSION_ACTION)];

    expiry(&pools, 0, &expired).await.expect("the version the walk queued is already gone; the walk may go on");

    assert!(!holds(&pools, "a-version-a-client-deleted").await, "no pool ever held that version");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_version_the_lifecycle_no_longer_expires_stops_the_walk_before_the_source_is_retired() {
    let (pools, _) = writable_pools(2, 4);
    bucket_with(&pools, AGE_LATEST_AND_NONCURRENT, None, None);
    write_copy(&pools, 0, at(1_700_000_000)).await;
    let expired = [queued("", at(1_700_000_000), lifecycle::DELETE_ACTION)];

    // A client rewrote the name after the walk read it: the copy the pools report is young, so the age rule of the
    // bucket no longer decides the delete the walk queued.
    write_copy(&pools, 0, Timestamp::now()).await;

    let err = expiry(&pools, 0, &expired).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, PreConditionFailed>(&err).is_some(), "the action the walk queued is not the action the rule decides now: {err:#}");
    assert!(holds(&pools, NULL_VERSION_ID).await, "nothing was deleted for an action the lifecycle no longer stands behind");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_copy_the_expiry_judges_is_the_first_copy_the_pools_answer_when_the_walked_pool_holds_none() {
    let (pools, _) = writable_pools(2, 4);
    versioned_bucket(&pools, AGE_LATEST_AND_NONCURRENT);
    // The delete of a version notifies: the notifier slot a node fills at boot is what the expiry delivers to, and the fixture fills it with the tier services of the node.
    install_tier_services(&pools);
    let older = write_version(&pools, 1, at(1_700_000_000), HashMap::new()).await;
    write_version(&pools, 1, at(1_700_000_100), HashMap::new()).await;
    let expired = [queued(&older.version_id, older.mod_time, lifecycle::DELETE_VERSION_ACTION)];

    // The walk came from pool 0, which never held this name: the expiry judges the copy another pool answers with.
    expiry(&pools, 0, &expired).await.expect("the version is expired where the pools hold it");

    assert!(!holds(&pools, &older.version_id).await, "the copy the pools answered with was expired");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_version_whose_bytes_live_in_a_tier_expires_and_its_remote_copy_waits_for_the_ownership_record() {
    let (pools, _) = writable_pools(1, 4);
    let tier = install_tier_services(&pools);
    // A booted node publishes its pools handle (object_layer_parts.rs:19); the expiry of a tiered
    // version reaches the tier through that handle.
    pools.deps.app.infra.pools.svc_set(Some(pools.clone() as Arc<dyn PoolsHandle>));
    bucket_with(&pools, "<Expiration><Days>1</Days></Expiration>", None, None);
    let written = write_copy(&pools, 0, at(1_700_000_000)).await;
    tier_a_version(&pools, WRITABLE_BUCKET, WRITABLE_OBJECT, &written).await;
    assert_eq!(tier.uploads().len(), 1, "the bytes of the version moved to the tier");
    let expired = [queued("", at(1_700_000_000), lifecycle::DELETE_ACTION)];

    expiry(&pools, 0, &expired).await.expect("a transitioned version expires on the tier path");

    assert!(!holds(&pools, NULL_VERSION_ID).await, "the version of the tiered object is gone from the drives");
    // The tier keeps its copy: the ownership scan reads the raw xl.meta of every drive, and the in-memory drive of
    // this fixture keeps the versions it holds as records and answers no xl.meta for them, so no free-version record
    // names the copy. Production never drops remote content without that record (erasure_server_pool_tier_ownership.rs:171-176);
    // the cleanup of a copy a drive really freed is covered by erasure_server_pool_tier_ownership/tier_ownership_tests.rs:237.
    assert_eq!(tier.uploads().len(), 1, "the expiry of the version did not drop the copy the tier holds");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_purge_of_every_version_of_a_tiered_version_is_not_the_tier_expiry_of_that_version() {
    let (pools, _) = writable_pools(1, 4);
    install_tier_services(&pools);
    bucket_with(&pools, AGE_ALL_VERSIONS, None, None);
    let written = write_copy(&pools, 0, at(1_700_000_000)).await;
    tier_a_version(&pools, WRITABLE_BUCKET, WRITABLE_OBJECT, &written).await;
    let expired = [queued("", at(1_700_000_000), lifecycle::DELETE_ALL_VERSIONS_ACTION)];

    // A tiered version whose copy is still restored on disk is handed to the walk with the purge of the whole key:
    // the version is not remote-only, so the expiry does not take the tier path but the purge a pool refuses to run.
    let err = expiry(&pools, 0, &expired).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, PreConditionFailed>(&err).is_some(), "a pool does not purge a whole key by itself: {err:#}");
    assert!(holds(&pools, NULL_VERSION_ID).await, "the tiered version is where it was");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_expiry_the_drives_refuse_leaves_the_version_and_stops_the_walk() {
    let (pools, drives) = configured_writable_pools(2, 4, |pool, _, drive| {
        if pool == 0 {
            drive.delete_failures.lock().push_back(StorageError::FaultyDisk);
        }
    });
    versioned_bucket(&pools, AGE_LATEST_AND_NONCURRENT);
    // The delete of a version notifies: the notifier slot a node fills at boot is what the expiry delivers to.
    install_tier_services(&pools);
    let older = write_version(&pools, 0, at(1_700_000_000), HashMap::new()).await;
    write_version(&pools, 0, at(1_700_000_100), HashMap::new()).await;
    let expired = [queued(&older.version_id, older.mod_time, lifecycle::DELETE_VERSION_ACTION)];

    let err = expiry(&pools, 0, &expired).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, PreConditionFailed>(&err).is_some(), "the expiry did not commit, so the walk may not purge its source: {err:#}");
    assert!(holds(&pools, &older.version_id).await, "the version the drives refused to delete is still there");
    assert!(drives.iter().all(|drive| drive.delete_failures.lock().is_empty()), "every drive of the walked pool was asked to remove the version");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_purge_of_every_version_is_not_the_migration_expiry_of_a_pool_and_stops_the_walk() {
    let (pools, _) = writable_pools(2, 4);
    bucket_with(&pools, AGE_ALL_VERSIONS, None, None);
    write_copy(&pools, 0, at(1_700_000_000)).await;
    let expired = [queued("", at(1_700_000_000), lifecycle::DELETE_ALL_VERSIONS_ACTION)];

    let err = expiry(&pools, 0, &expired).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, PreConditionFailed>(&err).is_some(), "a pool does not purge a whole key by itself: {err:#}");
    assert!(holds(&pools, NULL_VERSION_ID).await, "the versions of the key are where they were");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pool_that_cannot_answer_for_the_name_is_not_absence_and_stops_the_walk() {
    let (pools, drives) = configured_writable_pools(2, 4, |pool, _, drive| {
        if pool == 0 {
            drive.version_read_failure = Some((WRITABLE_OBJECT.to_string(), StorageError::FaultyDisk));
        }
    });
    versioned_bucket(&pools, AGE_LATEST_AND_NONCURRENT);
    let older = write_version(&pools, 1, at(1_700_000_000), HashMap::new()).await;
    write_version(&pools, 1, at(1_700_000_100), HashMap::new()).await;
    let expired = [queued(&older.version_id, older.mod_time, lifecycle::DELETE_VERSION_ACTION)];

    // The walk came from the pool that holds the version; the other pool cannot describe the name at all. A pool that
    // cannot answer is not a pool that does not hold the version, and the expiry may not run on half an answer.
    let err = expiry(&pools, 1, &expired).await.unwrap_err();
    assert!(no_answer(&err), "the pool that cannot describe the name answers the walk with no answer: {err:#}");
    assert!(drives.iter().all(|drive| drive.deleted_versions.lock().is_empty()), "nothing was deleted for a version no pool could describe");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pool_that_stops_answering_after_the_delete_it_refused_leaves_the_walk_without_an_answer() {
    let (pools, drives) = configured_writable_pools(2, 4, |pool, _, drive| {
        if pool == 0 {
            drive.delete_failures.lock().push_back(StorageError::FaultyDisk);
            drive.refuse_version_reads_after_a_refused_delete(WRITABLE_OBJECT, StorageError::FaultyDisk);
        }
    });
    versioned_bucket(&pools, AGE_LATEST_AND_NONCURRENT);
    install_tier_services(&pools);
    let older = write_version(&pools, 0, at(1_700_000_000), HashMap::new()).await;
    write_version(&pools, 0, at(1_700_000_100), HashMap::new()).await;
    let expired = [queued(&older.version_id, older.mod_time, lifecycle::DELETE_VERSION_ACTION)];

    // The drives refused the delete, and the pool asked again whether the version is still there cannot say: the walk
    // is left without an answer, and an unanswered walk does not retire the source it came from.
    let err = expiry(&pools, 0, &expired).await.unwrap_err();
    assert!(no_answer(&err), "the second read of the version got no answer: {err:#}");
    assert!(drives.iter().all(|drive| drive.deleted_versions.lock().is_empty()), "the version the drives refused was never deleted");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_version_that_is_gone_although_its_delete_reported_a_failure_lets_the_walk_go_on() {
    let (pools, drives) = configured_writable_pools(1, 4, |_, _, drive| {
        drive.lose_delete_answer(WRITABLE_OBJECT, StorageError::FaultyDisk);
    });
    versioned_bucket(&pools, AGE_LATEST_AND_NONCURRENT);
    install_tier_services(&pools);
    let older = write_version(&pools, 0, at(1_700_000_000), HashMap::new()).await;
    write_version(&pools, 0, at(1_700_000_100), HashMap::new()).await;
    let expired = [queued(&older.version_id, older.mod_time, lifecycle::DELETE_VERSION_ACTION)];

    // Every drive of the set removed the version and lost the answer to the removal: the logical delete reports a
    // failure, yet the version is gone from the pools, so there is nothing left that could make the walk stop.
    expiry(&pools, 0, &expired).await.expect("the version no pool answers is expired, whatever the failed delete reported");
    assert!(!holds(&pools, &older.version_id).await, "no pool answers the version of the name anymore");
    assert_eq!(drives.iter().map(|drive| drive.deleted_versions.lock().len()).sum::<usize>(), 4, "every drive of the set removed the version it refused to answer for");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_expiry_queued_under_a_rule_the_bucket_no_longer_carries_is_refused_before_a_pool_is_read() {
    let (pools, _) = writable_pools(2, 4);
    versioned_bucket(&pools, AGE_LATEST_AND_NONCURRENT);
    let older = write_version(&pools, 0, at(1_700_000_000), HashMap::new()).await;
    write_version(&pools, 0, at(1_700_000_100), HashMap::new()).await;
    let expired = [MigrationExpiredVersion { lifecycle_updated_at: at(RULE_STAMP - 1), ..queued(&older.version_id, older.mod_time, lifecycle::DELETE_VERSION_ACTION) }];

    let err = expiry(&pools, 0, &expired).await.unwrap_err();

    assert!(s3lite_errkit::find::<_, PreConditionFailed>(&err).is_some(), "the walk judged a rule the bucket replaced: {err:#}");
    assert!(holds(&pools, &older.version_id).await, "nothing was deleted");
}
