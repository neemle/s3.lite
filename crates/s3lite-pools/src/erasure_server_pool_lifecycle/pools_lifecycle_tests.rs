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

#[path = "pools_lifecycle_tests/version_expiry_options.rs"]
mod version_expiry_options;
#[path = "pools_lifecycle_tests/expiry_refusals.rs"]
mod expiry_refusals;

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

/// The version a walk queued for the expiry, stamped with the moment the bucket got the rule the stub answers.
fn queued_expiry(version_id: &str) -> crate::MigrationExpiredVersion {
    crate::MigrationExpiredVersion {
        version: FileInfo { version_id: version_id.into(), mod_time: at(1_700_000_000), ..Default::default() },
        event: decided(lifecycle::DELETE_VERSION_ACTION),
        lifecycle_updated_at: at(1_700_000_000),
        source: LC_EVENT_SRC_SCANNER,
    }
}
