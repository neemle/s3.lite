//! The lifecycle of one name over all the pools of a node whose drives are all in memory: the versions the
//! pools answer with and the ILM event each of them gets, the refusal when the bucket has no rule or the drives
//! cannot tell the history, the recheck an expiry makes before it deletes, the options a migration expiry runs
//! with, and whether the expiry a walk decided still holds with the versions the other pools hold.
use super::*;
use crate::erasure_server_pool::pool_fixture_tests::*;
use crate::internal::bucket::object::lock as objectlock;
use crate::internal::bucket::versioning;
use s3lite_time::Timestamp;
use std::sync::Arc;

/// A moment of the past the tests write their versions at, so that an age rule of one day is already due.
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

/// The metadata of the bucket the fixture made, replaced with the configuration the test asks for.
fn bucket_configuration(pools: &ErasureServerPools, lifecycle_rules: Option<lifecycle::Lifecycle>, versioning: Option<versioning::Versioning>, object_lock: Option<objectlock::Config>) {
    pools.deps.buckets.bucket_metadata_sys.set(
        WRITABLE_BUCKET,
        BucketMetadata {
            name: WRITABLE_BUCKET.into(),
            created: at(1_700_000_000),
            lifecycle_config: lifecycle_rules.map(Arc::new),
            versioning_config: versioning.map(Arc::new),
            object_lock_config: object_lock.map(Arc::new),
            ..Default::default()
        },
    );
}

/// A versioned bucket, with the lifecycle document the test names.
fn versioned_bucket(pools: &ErasureServerPools, lifecycle_rules: &str) {
    bucket_configuration(pools, Some(rule(lifecycle_rules)), Some(versioning::Versioning { status: versioning::ENABLED.into(), ..Default::default() }), None);
}

/// The write of one version of the name into one named pool, at a time the test chooses.
async fn write_version(pools: &ErasureServerPools, pool: usize, when: Timestamp) -> ObjectInfo {
    let mut body = body_of(WRITABLE_BYTES);
    let options = ObjectOptions { versioned: true, m_time: when, ..Default::default() };
    pools.server_pools[pool].put_object(ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), &mut body, options).await.expect("a versioned write into a healthy pool")
}

/// The options of an ILM expiry of the name, as the scanner or a purge brings them.
fn expiry(version_id: &str, delete_prefix: bool) -> ObjectOptions {
    ObjectOptions {
        versioned: true,
        version_id: version_id.into(),
        delete_prefix,
        expiration: ExpirationOptions { expire: true, ..Default::default() },
        ..Default::default()
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_versions_of_a_name_in_all_pools_come_back_newest_first_and_each_carries_the_event_ilm_decides_on_it() {
    let (pools, _) = configured_writable_pools(2, 4, |_, _, _| {});
    versioned_bucket(&pools, AGE_LATEST_AND_NONCURRENT);
    let older = write_version(&pools, 0, at(1_700_000_000)).await;
    let newest = write_version(&pools, 0, at(1_700_000_100)).await;

    let (versions, events, err) = pools.lifecycle_events_all_pools(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT).await;

    assert!(err.is_none(), "the pools tell the whole history: {err:?}");
    assert_eq!(versions.len(), 2, "both writes of the name are versions of one object");
    assert_eq!(versions[0].version_id, newest.version_id, "the newest write is the first version");
    assert_eq!(versions[1].version_id, older.version_id, "and the older one follows it");
    assert_ne!(newest.version_id, older.version_id, "a versioned bucket gave each write its own version");
    assert_eq!((versions[0].bucket.as_str(), versions[0].name.as_str()), (WRITABLE_BUCKET, WRITABLE_OBJECT), "the version names the key it was read for");
    assert!(versions[0].is_latest && !versions[1].is_latest, "only the first version of the object is the latest");
    assert_eq!((versions[0].num_versions, versions[1].num_versions), (2, 2), "every version is counted against the same history");
    assert_eq!(versions[0].mod_time, at(1_700_000_100), "the time the write asked for is the time the version carries");
    assert_eq!(versions[1].mod_time, at(1_700_000_000));
    assert!(versions[0].successor_mod_time.is_zero(), "the latest version has no newer version before it");
    assert_eq!(versions[1].successor_mod_time, versions[0].mod_time, "a noncurrent version is judged by the version that replaced it");
    assert_eq!(events.len(), 2, "one event per version");
    assert_eq!(events[0].action, lifecycle::DELETE_ACTION, "the latest version expires by the age rule of the bucket");
    assert_eq!(events[1].action, lifecycle::DELETE_VERSION_ACTION, "the version that was replaced expires by itself");
    assert_eq!(events[0].rule_id, "age", "the event names the rule that decided it");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_bucket_without_an_ilm_rule_has_no_lifecycle_to_evaluate_and_the_history_answers_empty() {
    let (pools, _) = writable_pools(2, 4);
    write_version(&pools, 0, at(1_700_000_000)).await;

    let (versions, events, err) = pools.lifecycle_events_all_pools(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT).await;

    let err = err.expect("a bucket without rules cannot be evaluated");
    assert!(s3lite_errkit::find::<_, LifecycleError>(&err).is_some(), "the missing rule is the reason, not the drives: {err:#}");
    assert!(versions.is_empty() && events.is_empty(), "nothing is decided, so nothing is answered");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_bucket_whose_metadata_the_drives_cannot_answer_is_not_reported_as_a_bucket_without_an_ilm_rule() {
    let (pools, _) = configured_writable_pools(2, 4, |_, _, drive| {
        drive.failure = Some(StorageError::DiskNotFound);
    });
    bucket_configuration(&pools, None, None, None);

    let (_, _, err) = pools.lifecycle_events_all_pools(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT).await;
    let loaded = err.expect("a bucket the node loaded answers even with every drive down");
    assert!(s3lite_errkit::find::<_, LifecycleError>(&loaded).is_some(), "the node knows this bucket carries no ILM rule: {loaded:#}");

    let (versions, events, err) = pools.lifecycle_events_all_pools(&Ctx::background(), "not-yet-loaded", WRITABLE_OBJECT).await;

    let err = err.expect("the metadata of a bucket the node never loaded has to come off the drives");
    assert!(s3lite_errkit::find::<_, LifecycleError>(&err).is_none(), "no ILM rule was refused for this bucket: {err:#}");
    assert!(versions.is_empty() && events.is_empty(), "a history that was never read is never evaluated");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_name_whose_drives_cannot_tell_the_history_has_no_lifecycle_events_at_all() {
    let (pools, _) = configured_writable_pools(2, 4, |pool, disk, drive| {
        if pool == 0 && disk < 2 {
            drive.raw_read_failure = Some((WRITABLE_OBJECT.into(), StorageError::DiskNotFound));
        }
    });
    versioned_bucket(&pools, AGE_LATEST_AND_NONCURRENT);
    write_version(&pools, 1, at(1_700_000_000)).await;

    let (versions, events, err) = pools.lifecycle_events_all_pools(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT).await;

    let err = err.expect("half of the drives of the set refused the read of the metadata");
    assert!(s3lite_errkit::find::<_, InsufficientReadQuorum>(&err).is_some(), "the refusal is a read quorum failure over the name: {err:#}");
    assert!(versions.is_empty() && events.is_empty(), "an incomplete history is never evaluated, whatever the other pool holds");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_expiry_the_versions_of_all_pools_still_support_is_approved_and_carries_the_lock_of_the_version_it_addresses() {
    let (pools, _) = configured_writable_pools(2, 4, |_, _, _| {});
    versioned_bucket(&pools, AGE_LATEST_AND_NONCURRENT);
    write_version(&pools, 0, at(1_700_000_100)).await;
    let older = write_version(&pools, 0, at(1_700_000_000)).await;

    let state = pools.check_expiry_all_pools(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, &expiry("", false)).await.expect("the latest version expires with the rule of the bucket");
    assert_eq!((state.mode.as_str(), state.retain_until.as_str(), state.legal_hold.as_str()), ("", "", ""), "a version without Object Lock carries no protection to recheck");

    let state = pools.check_expiry_all_pools(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, &expiry(&older.version_id, false)).await.expect("the noncurrent version expires by itself");
    assert_eq!((state.mode.as_str(), state.retain_until.as_str(), state.legal_hold.as_str()), ("", "", ""), "and neither does the addressed one");

    let refused = pools.check_expiry_all_pools(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT, &expiry("00000000-0000-0000-0000-000000000001", false)).await;
    let err = match refused {
        Ok(_) => panic!("a version no pool holds was approved for expiry"),
        Err(err) => err,
    };
    assert!(s3lite_errkit::has(&err, &VersionNotFound { bucket: WRITABLE_BUCKET.into(), object: WRITABLE_OBJECT.into(), version_id: "00000000-0000-0000-0000-000000000001".into(), ..Default::default() }), "a missing version stays distinct from a refused expiry: {err:#}");
}

#[test]
fn an_expiry_needs_the_history_of_all_pools_only_when_its_rule_judges_a_version_against_the_other_versions() {
    let (pools, _) = configured_writable_pools(2, 4, |_, _, _| {});
    let expire = ExpirationOptions { expire: true, ..Default::default() };

    assert!(!pools.expiry_needs_all_pools(&ObjectOptions::default()), "an options set that expires nothing needs nothing");
    assert!(
        !pools.expiry_needs_all_pools(&ObjectOptions { expiration: expire.clone(), transition: TransitionOptions { expire_restored: true, ..Default::default() }, ..Default::default() }),
        "a restored copy expires by its own restore date, whatever the other versions do"
    );
    assert!(pools.expiry_needs_all_pools(&ObjectOptions { expiration: expire.clone(), delete_prefix: true, ..Default::default() }), "a purge of the key takes every version of the other pools");
    assert!(pools.expiry_needs_all_pools(&ObjectOptions { expiration: expire.clone(), version_id: "11111111-1111-4111-8111-111111111111".into(), ..Default::default() }), "an addressed version has to be a version of the object");
    assert!(pools.expiry_needs_all_pools(&ObjectOptions { expiration: expire.clone(), versioned: true, ..Default::default() }), "a versioned bucket expires versions by their place in the history");
    assert!(pools.expiry_needs_all_pools(&ObjectOptions { expiration: expire.clone(), version_suspended: true, ..Default::default() }), "a suspended bucket still has one current copy per pool to compare");
    assert!(!pools.expiry_needs_all_pools(&ObjectOptions { expiration: expire.clone(), ..Default::default() }), "without versions every copy is a write of its own and its set rechecks it");

    let (single, _) = configured_writable_pools(1, 4, |_, _, _| {});
    assert!(
        !single.expiry_needs_all_pools(&ObjectOptions { expiration: expire, delete_prefix: true, ..Default::default() }),
        "a node with one pool has no other pool whose versions could change the decision"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_options_a_migration_expiry_runs_with_follow_the_versioning_of_the_name_and_the_action_that_decided_it() {
    let (pools, _) = configured_writable_pools(2, 4, |_, _, _| {});
    let info = ObjectInfo { bucket: WRITABLE_BUCKET.into(), name: WRITABLE_OBJECT.into(), version_id: "11111111-1111-4111-8111-111111111111".into(), mod_time: at(1_700_000_000), ..Default::default() };
    let event = |action: lifecycle::Action| lifecycle::Event { action, ..Default::default() };

    bucket_configuration(&pools, None, Some(versioning::Versioning { status: versioning::ENABLED.into(), ..Default::default() }), None);
    let options = pools.migration_expiry_options(&info, &event(lifecycle::DELETE_VERSION_ACTION)).await;
    assert!(options.expiration.expire, "the options of a migration expiry always say expire");
    assert!(options.versioned && !options.version_suspended, "a versioned bucket deletes the version it names");
    assert_eq!(options.version_id, info.version_id, "the version the walk decided on is addressed by its id");
    assert!(!options.transition.expire_restored, "and it is not the expiry of a restored copy");

    let options = pools.migration_expiry_options(&info, &event(lifecycle::NONE_ACTION)).await;
    assert!(options.version_id.is_empty(), "an action that is not the delete of a version addresses no version");

    bucket_configuration(
        &pools,
        None,
        Some(versioning::Versioning { status: versioning::ENABLED.into(), excluded_prefixes: vec![versioning::ExcludedPrefix { prefix: "archive/".into() }], ..Default::default() }),
        None,
    );
    let options = pools.migration_expiry_options(&info, &event(lifecycle::DELETE_RESTORED_ACTION)).await;
    assert!(!options.versioned && options.version_suspended, "a name outside versioning is replaced in place, as a suspended bucket does");
    assert!(options.version_id.is_empty(), "the expiry of a restored copy is not the delete of one version of the history");
    assert!(options.transition.expire_restored, "and it leaves only the restored copy of the version behind");

    bucket_configuration(&pools, None, Some(versioning::Versioning { status: versioning::SUSPENDED.into(), ..Default::default() }), None);
    let options = pools.migration_expiry_options(&info, &event(lifecycle::DELETE_ALL_VERSIONS_ACTION)).await;
    assert!(!options.versioned && options.version_suspended, "a suspended bucket writes over the current copy");
    assert!(options.version_id.is_empty(), "the purge of all versions addresses no single version");
    assert!(!options.transition.expire_restored);
}

/// The lifecycle document that purges every version of the key once it is a day old.
const AGE_ALL_VERSIONS: &str = "<Expiration><Days>1</Days><ExpiredObjectAllVersions>true</ExpiredObjectAllVersions></Expiration>";

/// The write of the current copy of the name into one named pool, in a bucket without versions.
async fn write_copy(pools: &ErasureServerPools, pool: usize, when: Timestamp, user_defined: HashMap<String, String>) -> ObjectInfo {
    let mut body = body_of(WRITABLE_BYTES);
    let options = ObjectOptions { m_time: when, user_defined, ..Default::default() };
    pools.server_pools[pool].put_object(ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), &mut body, options).await.expect("a write into a healthy pool")
}

/// The version a decommission or rebalance walk stands on, as the walk read it from its own pool.
fn walked_version(version_id: &str, when: Timestamp) -> ObjectInfo {
    ObjectInfo { bucket: WRITABLE_BUCKET.into(), name: WRITABLE_OBJECT.into(), version_id: version_id.into(), mod_time: when, ..Default::default() }
}

/// The ILM event a walk decided on that version.
fn decided(action: lifecycle::Action) -> lifecycle::Event {
    lifecycle::Event { action, ..Default::default() }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_older_write_of_one_version_that_object_lock_protects_refuses_the_lifecycle_decision_of_the_object() {
    let (pools, _) = configured_writable_pools(2, 4, |_, _, _| {});
    bucket_configuration(
        &pools,
        Some(rule(AGE_LATEST_AND_NONCURRENT)),
        None,
        Some(objectlock::Config { object_lock_enabled: objectlock::ENABLED.into(), ..Default::default() }),
    );
    write_copy(&pools, 0, at(1_700_000_100), HashMap::new()).await;
    let mut legal_hold = HashMap::new();
    legal_hold.insert(objectlock::AMZ_OBJECT_LOCK_LEGAL_HOLD.into(), "ON".into());
    write_copy(&pools, 1, at(1_700_000_000), legal_hold).await;

    let (versions, events, err) = pools.lifecycle_events_all_pools(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT).await;

    let err = err.expect("the pools cannot name one version when an older write of it is protected");
    assert!(s3lite_errkit::find::<_, LifecycleError>(&err).is_some(), "the protected older write of the version is the reason: {err:#}");
    assert!(versions.is_empty() && events.is_empty(), "nothing is decided for an object the merge cannot settle: {versions:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_purge_of_every_version_whose_tier_state_a_drive_cannot_confirm_is_moved_instead_of_left_to_the_expiry() {
    let (pools, _) = configured_writable_pools(2, 4, |pool, disk, drive| {
        if pool == 0 && disk == 0 {
            drive.raw_read_failure = Some((WRITABLE_OBJECT.into(), StorageError::DiskNotFound));
        }
    });
    bucket_configuration(&pools, Some(rule(AGE_ALL_VERSIONS)), None, None);
    write_copy(&pools, 0, at(1_700_000_000), HashMap::new()).await;

    let info = walked_version("", at(1_700_000_000));
    let mut history = MigrationHistory::default();

    assert!(!pools.migration_expiry_applies(&Ctx::background(), &info, &decided(lifecycle::DELETE_ALL_VERSIONS_ACTION), &mut history).await, "a drive that will not answer for the key may not be purged under the expiry");
    assert!(history.tier_loaded && history.tier_blocked, "the tier scan of the key ran once for the whole walk and refused");
    assert!(!history.loaded, "the walk stops at the tier scan and never reads the history of the key");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_purge_of_every_version_the_pools_still_support_leaves_the_version_to_the_expiry_and_is_read_once_for_the_walk() {
    let (pools, _) = writable_pools(2, 4);
    bucket_configuration(&pools, Some(rule(AGE_ALL_VERSIONS)), None, None);
    write_copy(&pools, 0, at(1_700_000_000), HashMap::new()).await;

    let info = walked_version("", at(1_700_000_000));
    let purge = decided(lifecycle::DELETE_ALL_VERSIONS_ACTION);
    let mut history = MigrationHistory::default();

    assert!(pools.migration_expiry_applies(&Ctx::background(), &info, &purge, &mut history).await, "no drive holds remote data for the key, so the purge may run here");
    assert!(history.tier_loaded && !history.tier_blocked, "the tier scan answered and found no live revision");
    assert!(history.loaded && history.all.err.is_none(), "the history of the key was read once for the whole walk: {:?}", history.all.err.as_ref().map(|err| err.error()));

    assert!(pools.migration_expiry_applies(&Ctx::background(), &info, &purge, &mut history).await, "the next version of the same key is judged on the history the walk already read");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_version_a_walk_would_expire_is_left_to_the_expiry_only_when_the_history_of_all_pools_expires_that_same_version_by_itself() {
    let (pools, _) = configured_writable_pools(2, 4, |_, _, _| {});
    versioned_bucket(&pools, AGE_LATEST_AND_NONCURRENT);
    let newest = write_version(&pools, 0, at(1_700_000_100)).await;
    let older = write_version(&pools, 0, at(1_700_000_000)).await;

    let mut history = MigrationHistory::default();
    assert!(
        pools.migration_expiry_applies(&Ctx::background(), &walked_version(&older.version_id, at(1_700_000_000)), &decided(lifecycle::DELETE_VERSION_ACTION), &mut history).await,
        "the noncurrent version expires by itself in every pool, so the walk may leave it"
    );
    assert!(history.loaded, "the walk read the history of the key once");

    assert!(
        !pools.migration_expiry_applies(&Ctx::background(), &walked_version(&newest.version_id, at(1_700_000_100)), &decided(lifecycle::DELETE_VERSION_ACTION), &mut history).await,
        "the same walk decision on the latest version is not what ILM decides there, so the version moves"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_expiry_of_a_restored_copy_judges_no_version_against_the_other_versions_and_needs_no_history_at_all() {
    let (pools, _) = configured_writable_pools(2, 4, |_, _, _| {});
    versioned_bucket(&pools, AGE_LATEST_AND_NONCURRENT);
    let older = write_version(&pools, 0, at(1_700_000_000)).await;

    let info = walked_version(&older.version_id, at(1_700_000_000));
    let mut history = MigrationHistory::default();

    assert!(pools.migration_expiry_applies(&Ctx::background(), &info, &decided(lifecycle::DELETE_RESTORED_ACTION), &mut history).await, "a restored copy expires by its own restore date, in this pool alone");
    assert!(!history.tier_loaded && !history.loaded, "the walk asked the pools for nothing at all");
}
/// The bucket metadata of a node that knows its bucket and its ILM rule but cannot
/// read one further document of the same bucket: the Object Lock default or the
/// replication set. The lifecycle evaluation reads all three before it asks the
/// pools for a single version, so a document that is not readable stops it there.
pub(crate) enum UnreadableDocument {
    /// The Object Lock default of the bucket cannot be read.
    Lock,
    /// The replication set of the bucket cannot be read.
    Replication,
}

s3lite_service_core::impl_hub_any!(UnreadableDocument);

#[async_trait::async_trait]
impl BucketConfigDocuments for UnreadableDocument {
    async fn get_bucket_policy(&self, _: &str) -> Result<(Arc<crate::domain::policy::BucketPolicy>, Timestamp)> { unreachable!("the lifecycle of a name reads no bucket policy") }
    async fn get_tagging_config(&self, _: &str) -> Result<(Arc<crate::s3_client::pkg::tags::Tags>, Timestamp)> { unreachable!("the lifecycle of a name reads no bucket tags") }
    async fn get_sse_config(&self, _: &str) -> Result<(Arc<crate::internal::bucket::encryption::BucketSSEConfig>, Timestamp)> { unreachable!("the lifecycle of a name reads no bucket encryption") }
    async fn get_cors_config_xml(&self, _: &str) -> Result<(Vec<u8>, Timestamp)> { unreachable!("the lifecycle of a name reads no bucket CORS") }
    fn get_resident_cors_config(&self, _: &str) -> Result<(Arc<crate::internal::bucket::cors::Config>, Timestamp)> { unreachable!("the lifecycle of a name reads no bucket CORS") }
}

#[async_trait::async_trait]
impl BucketConfigRules for UnreadableDocument {
    async fn get_lifecycle_config(&self, bucket: &str) -> Result<(Arc<lifecycle::Lifecycle>, Timestamp)> {
        assert_eq!(bucket, WRITABLE_BUCKET, "the lifecycle of a name is asked for the bucket that holds it");
        Ok((Arc::new(rule(AGE_LATEST_AND_NONCURRENT)), at(1_700_000_000)))
    }
    async fn get_notification_config(&self, _: &str) -> Result<Option<Arc<crate::internal::event::Config>>> { unreachable!("the lifecycle of a name reads no bucket notification") }
    async fn get_object_lock_config(&self, _: &str) -> Result<(Arc<objectlock::Config>, Timestamp)> {
        match self {
            Self::Lock => Err(StorageError::DiskNotFound.into()),
            Self::Replication => Ok((Arc::new(objectlock::Config::default()), at(1_700_000_000))),
        }
    }
    async fn get_versioning_config(&self, _: &str) -> Result<(Option<Arc<versioning::Versioning>>, Timestamp)> { unreachable!("the evaluation stops before the pools are asked for the versions") }
    async fn get_quota_config(&self, _: &Ctx, _: &str) -> Result<(Option<Arc<crate::admin_types::BucketQuota>>, Timestamp)> { unreachable!("the lifecycle of a name reads no bucket quota") }
}

#[async_trait::async_trait]
impl BucketReplicationSources for UnreadableDocument {
    async fn get_replication_config(&self, _: &Ctx, _: &str) -> Result<(Arc<crate::internal::bucket::replication::Config>, Timestamp)> {
        match self {
            Self::Replication => Err(StorageError::DiskNotFound.into()),
            Self::Lock => unreachable!("the Object Lock default failed before the replication set of the bucket was read"),
        }
    }
    async fn get_bucket_targets_config(&self, _: &str) -> Result<Arc<crate::admin_types::BucketTargets>> { unreachable!("the lifecycle of a name reads no replication targets") }
    async fn get_config_from_disk(&self, _: &Ctx, _: &str) -> Result<BucketMetadata> { unreachable!("the node already holds the metadata of this bucket") }
    async fn created_at(&self, _: &str) -> Result<Timestamp> { unreachable!("the lifecycle of a name reads no creation time") }
}

#[async_trait::async_trait]
impl BucketConfigUpdates for UnreadableDocument {
    async fn update(&self, _: &Ctx, _: &str, _: &str, _: Vec<u8>) -> Result<Timestamp> { unreachable!("the lifecycle of a name changes no bucket document") }
    async fn delete(&self, _: &Ctx, _: &str, _: &str) -> Result<Timestamp> { unreachable!("the lifecycle of a name changes no bucket document") }
    async fn update_and_parse_metadata(&self, _: &Ctx, _: BucketConfigChange<'_>) -> (BucketMetadataUpdate, Option<Error>) { unreachable!("the lifecycle of a name changes no bucket document") }
    async fn update_expiry_lc_config(&self, _: &Ctx, _: &str, _: Option<&str>, _: Timestamp) -> Result<()> { unreachable!("the lifecycle of a name changes no bucket document") }
}

#[async_trait::async_trait]
impl BucketMetadataStore for UnreadableDocument {
    async fn save_metadata(&self, _: &Ctx, _: &Arc<dyn ObjectLayer>, _: &mut BucketMetadata) -> Result<()> { unreachable!("the lifecycle of a name writes no bucket metadata") }
    fn set(&self, _: &str, _: BucketMetadata) { unreachable!("the lifecycle of a name writes no bucket metadata") }
    fn get_value(&self, _: &str) -> (BucketMetadata, Result<()>) { unreachable!("the lifecycle of a name reads the documents of the bucket, not the whole record") }
}

#[async_trait::async_trait]
impl BucketMetadataRegistry for UnreadableDocument {
    async fn initialize(self: Arc<Self>, _: &Ctx, _: Vec<String>, _: Option<Arc<dyn ObjectLayer>>) -> Result<()> { unreachable!("the bucket metadata of the node is already initialised") }
    fn initialized(&self) -> bool { true }
    fn remove_entries(&self, _: &[String]) { unreachable!("the lifecycle of a name retires no bucket") }
    fn count(&self) -> usize { unreachable!("the lifecycle of a name lists no buckets") }
}

impl BucketMetadataRefresh for UnreadableDocument {
    fn reset(&self) { unreachable!("the lifecycle of a name refreshes no cache") }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_bucket_whose_object_lock_default_cannot_be_read_stops_the_lifecycle_before_a_single_version_is_read() {
    let (pools, _) = configured_writable_pools(2, 4, |_, _, _| {});
    versioned_bucket(&pools, AGE_LATEST_AND_NONCURRENT);
    write_version(&pools, 0, at(1_700_000_100)).await;
    pools.deps.buckets.bucket_metadata_sys.svc_set(Some(Arc::new(UnreadableDocument::Lock)));

    let (versions, events, err) = pools.lifecycle_events_all_pools(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT).await;

    let err = err.expect("an expiry has to be judged against the Object Lock default of the bucket");
    assert!(s3lite_errkit::has(&err, &StorageError::DiskNotFound), "the unreadable document is the reason, not the rule: {err:#}");
    assert!(s3lite_errkit::find::<_, LifecycleError>(&err).is_none(), "this bucket does carry an ILM rule: {err:#}");
    assert!(versions.is_empty() && events.is_empty(), "the pools are never asked for the versions of the name");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_bucket_whose_replication_set_cannot_be_read_stops_the_lifecycle_although_the_rule_and_the_lock_are_readable() {
    let (pools, _) = configured_writable_pools(2, 4, |_, _, _| {});
    versioned_bucket(&pools, AGE_LATEST_AND_NONCURRENT);
    write_version(&pools, 0, at(1_700_000_100)).await;
    pools.deps.buckets.bucket_metadata_sys.svc_set(Some(Arc::new(UnreadableDocument::Replication)));

    let (versions, events, err) = pools.lifecycle_events_all_pools(&Ctx::background(), WRITABLE_BUCKET, WRITABLE_OBJECT).await;

    let err = err.expect("a transition or replication event is judged on the replication set of the bucket");
    assert!(s3lite_errkit::has(&err, &StorageError::DiskNotFound), "the unreadable document is the reason, not the rule: {err:#}");
    assert!(s3lite_errkit::find::<_, LifecycleError>(&err).is_none(), "this bucket does carry an ILM rule: {err:#}");
    assert!(versions.is_empty() && events.is_empty(), "the pools are never asked for the versions of the name");
}
/// The version a walk queued for the expiry, stamped with the moment the bucket got the rule the stub answers.
fn queued_expiry(version_id: &str) -> crate::MigrationExpiredVersion {
    crate::MigrationExpiredVersion {
        version: FileInfo { version_id: version_id.into(), mod_time: at(1_700_000_000), ..Default::default() },
        event: decided(lifecycle::DELETE_VERSION_ACTION),
        lifecycle_updated_at: at(1_700_000_000),
        source: LC_EVENT_SRC_SCANNER,
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_expiry_of_a_walk_is_refused_when_the_object_lock_default_of_the_bucket_cannot_be_read() {
    let (pools, _) = configured_writable_pools(2, 4, |_, _, _| {});
    pools.deps.buckets.bucket_metadata_sys.svc_set(Some(Arc::new(UnreadableDocument::Lock)));

    let err = pools.apply_migration_expiry(&Ctx::background(), ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), 0, &[queued_expiry("one")]).await.expect_err("a retention that cannot be read cannot judge an expiry");

    assert!(s3lite_errkit::has(&err, &StorageError::DiskNotFound), "the unreadable document is the reason: {err:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_expiry_of_a_walk_is_refused_when_the_replication_set_of_the_bucket_cannot_be_read() {
    let (pools, _) = configured_writable_pools(2, 4, |_, _, _| {});
    pools.deps.buckets.bucket_metadata_sys.svc_set(Some(Arc::new(UnreadableDocument::Replication)));

    let err = pools.apply_migration_expiry(&Ctx::background(), ObjectRef::new(WRITABLE_BUCKET, WRITABLE_OBJECT), 0, &[queued_expiry("one")]).await.expect_err("a replication set that cannot be read cannot judge an expiry");

    assert!(s3lite_errkit::has(&err, &StorageError::DiskNotFound), "the unreadable document is the reason: {err:#}");
}
