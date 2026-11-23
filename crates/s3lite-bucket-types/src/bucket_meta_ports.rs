//! Narrow ports of the bucket metadata system (DOS-106 / core cut): what the handlers, the engine, the replication and the site
//! replication ask of it. The system itself lives in s3lite-bucket-meta; the types the signatures mention live here, which is why the
//! traits are declared in the core and not in s3lite-ports.
#![warn(unused_must_use)]
use anyhow::{Error, Result};
use async_trait::async_trait;
use crate::bucket_meta_types::{BucketConfigChange, BucketMetadata, BucketMetadataUpdate};
use s3lite_host_ports::hub_any::HubAny;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_state::Svc;
use s3lite_types::cmd::data_usage_utils::BucketUsageInfo;
use std::sync::Arc;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_s3client::pkg::tags;
use s3lite_bucket_rules::internal::bucket::cors;
use s3lite_bucket_rules::internal::bucket::encryption as bucketsse;
use s3lite_bucket_rules::internal::bucket::lifecycle;
use s3lite_bucket_rules::internal::bucket::object::lock as objectlock;
use s3lite_bucket_rules::internal::bucket::replication;
use s3lite_bucket_rules::internal::bucket::versioning;
use crate::internal::event;
use s3lite_policy::domain::policy;
use s3lite_s3client::pkg::set;
use s3lite_admin_types as admin_types;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use std::time::Duration;

/// The document-shaped configurations of a bucket (policy, tags, encryption, CORS).
#[async_trait::async_trait]
pub trait BucketConfigDocuments: Send + Sync {
    async fn get_bucket_policy(&self, bucket: &str) -> Result<(Arc<policy::BucketPolicy>, Timestamp)>;
    async fn get_tagging_config(&self, bucket: &str) -> Result<(Arc<tags::Tags>, Timestamp)>;
    async fn get_sse_config(&self, bucket: &str) -> Result<(Arc<bucketsse::BucketSSEConfig>, Timestamp)>;
    async fn get_cors_config_xml(&self, bucket: &str) -> Result<(Vec<u8>, Timestamp)>;
    fn get_resident_cors_config(&self, bucket: &str) -> Result<(Arc<cors::Config>, Timestamp)>;
}

/// The rule-shaped configurations of a bucket (lifecycle, notification, object lock, versioning, quota).
#[async_trait::async_trait]
pub trait BucketConfigRules: Send + Sync {
    async fn get_lifecycle_config(&self, bucket: &str) -> Result<(Arc<lifecycle::Lifecycle>, Timestamp)>;
    async fn get_notification_config(&self, bucket: &str) -> Result<Option<Arc<event::Config>>>;
    async fn get_object_lock_config(&self, bucket: &str) -> Result<(Arc<objectlock::Config>, Timestamp)>;
    async fn get_versioning_config(&self, bucket: &str) -> Result<(Option<Arc<versioning::Versioning>>, Timestamp)>;
    async fn get_quota_config(&self, ctx: &Ctx, bucket: &str) -> Result<(Option<Arc<admin_types::BucketQuota>>, Timestamp)>;
}

/// The replication configuration and targets of a bucket, the whole metadata record and the creation time.
#[async_trait::async_trait]
pub trait BucketReplicationSources: Send + Sync {
    async fn get_replication_config(&self, ctx: &Ctx, bucket: &str) -> Result<(Arc<replication::Config>, Timestamp)>;
    async fn get_bucket_targets_config(&self, bucket: &str) -> Result<Arc<admin_types::BucketTargets>>;
    async fn get_config_from_disk(&self, ctx: &Ctx, bucket: &str) -> Result<BucketMetadata>;
    async fn get_config(&self, ctx: &Ctx, bucket: &str) -> (BucketMetadata, bool, Result<()>);
    async fn created_at(&self, bucket: &str) -> Result<Timestamp>;
}

/// Changes of one configuration document of a bucket.
#[async_trait::async_trait]
pub trait BucketConfigUpdates: Send + Sync {
    async fn update(&self, ctx: &Ctx, bucket: &str, config_file: &str, config_data: Vec<u8>) -> Result<Timestamp>;
    async fn delete(&self, ctx: &Ctx, bucket: &str, config_file: &str) -> Result<Timestamp>;
    async fn update_and_parse(&self, ctx: &Ctx, change: BucketConfigChange<'_>) -> Result<Timestamp>;
    async fn update_and_parse_metadata(&self, ctx: &Ctx, change: BucketConfigChange<'_>) -> (BucketMetadataUpdate, Option<Error>);
    async fn update_expiry_lc_config(&self, ctx: &Ctx, bucket: &str, exp_lc_config: Option<&str>, updated_at: Timestamp) -> Result<()>;
}

/// The metadata record of a bucket in the cache and on the drives.
#[async_trait::async_trait]
pub trait BucketMetadataStore: Send + Sync {
    async fn save(&self, ctx: &Ctx, metadata: BucketMetadata) -> Result<()>;
    async fn save_metadata(&self, ctx: &Ctx, obj_api: &Arc<dyn ObjectLayer>, metadata: &mut BucketMetadata) -> Result<()>;
    fn set(&self, bucket: &str, metadata: BucketMetadata);
    fn get_value(&self, bucket: &str) -> (BucketMetadata, Result<()>);
    async fn load_for_update(&self, ctx: &Ctx, obj_api: &Arc<dyn ObjectLayer>, bucket: &str, parse: bool) -> Result<BucketMetadata>;
}

/// Which buckets the cache knows and whether it is ready.
#[async_trait::async_trait]
pub trait BucketMetadataRegistry: Send + Sync {
    async fn initialize(self: Arc<Self>, ctx: &Ctx, buckets: Vec<String>, obj_api: Option<Arc<dyn ObjectLayer>>) -> Result<()>;
    fn initialized(&self) -> bool;
    fn remove_entries(&self, buckets: &[String]);
    fn remove_stale_buckets(&self, disk_buckets: &set::StringSet);
    fn count(&self) -> usize;
}

/// Start-up, reset and the periodic refresh of the cache.
#[async_trait::async_trait]
pub trait BucketMetadataRefresh: Send + Sync {
    fn reset(&self);
    async fn init(self: Arc<Self>, ctx: &Ctx, buckets: Vec<String>);
    async fn refresh_buckets_metadata_loop(&self, ctx: &Ctx);
    async fn refresh_buckets_metadata_every(&self, ctx: &Ctx, period: Duration);
    async fn present_config(&self, ctx: &Ctx, bucket: &str) -> Result<(BucketMetadata, bool)>;
}

/// Everything the hub offers, as the one object the process state holds; consumers upcast it to the narrow trait they need.
pub trait BucketMetadataHandle: BucketConfigDocuments + BucketConfigRules + BucketReplicationSources + BucketConfigUpdates + BucketMetadataStore + BucketMetadataRegistry + BucketMetadataRefresh + HubAny + Send + Sync {}

impl<T: BucketConfigDocuments + BucketConfigRules + BucketReplicationSources + BucketConfigUpdates + BucketMetadataStore + BucketMetadataRegistry + BucketMetadataRefresh + HubAny + Send + Sync> BucketMetadataHandle for T {}

/// The versioning state of a bucket as the data path asks for it.
#[async_trait::async_trait]
pub trait BucketVersioningQueries: Send + Sync {
    async fn enabled(&self, bucket: &str) -> bool;
    async fn prefix_enabled(&self, bucket: &str, prefix: &str) -> bool;
    async fn suspended(&self, bucket: &str) -> bool;
    async fn prefix_suspended(&self, bucket: &str, prefix: &str) -> bool;
    async fn get_value(&self, bucket: &str) -> Result<versioning::Versioning>;
}

/// The versioning system of the buckets.
pub trait BucketVersioningHandle: HubAny + BucketVersioningQueries + Send + Sync {}
impl<T: HubAny + BucketVersioningQueries + Send + Sync> BucketVersioningHandle for T {}

/// The object lock default of a bucket.
#[async_trait::async_trait]
pub trait BucketObjectLockQueries: Send + Sync {
    async fn get_value(&self, bucket_name: &str) -> Result<objectlock::Retention>;
}

/// The slot of the object lock system answers like the system it holds, and reads the slot only when asked: a caller that
/// is handed the slot (the overwrite checks of the write paths) does not fail before it needs the answer.
#[async_trait::async_trait]
impl BucketObjectLockQueries for Svc<dyn BucketObjectLockHandle> {
    async fn get_value(&self, bucket_name: &str) -> Result<objectlock::Retention> {
        let system: &dyn BucketObjectLockHandle = std::ops::Deref::deref(self);
        system.get_value(bucket_name).await
    }
}

/// The object lock system of the buckets.
pub trait BucketObjectLockHandle: HubAny + BucketObjectLockQueries + Send + Sync {}
impl<T: HubAny + BucketObjectLockQueries + Send + Sync> BucketObjectLockHandle for T {}

/// The bucket policy and the decision of an access check against it.
#[async_trait::async_trait]
pub trait BucketPolicyQueries: Send + Sync {
    async fn get_value(&self, bucket: &str) -> Result<Arc<policy::BucketPolicy>>;
    async fn is_allowed(&self, args: policy::BucketPolicyArgs) -> bool;
}

/// The bucket policy system.
pub trait PolicySysHandle: HubAny + BucketPolicyQueries + Send + Sync {}
impl<T: HubAny + BucketPolicyQueries + Send + Sync> PolicySysHandle for T {}

/// The quota of a bucket and the check of a write against it.
#[async_trait::async_trait]
pub trait BucketQuotaQueries: Send + Sync {
    async fn get_value(&self, ctx: &Ctx, bucket_name: &str) -> Result<Option<Arc<admin_types::BucketQuota>>>;
    fn initialize(&self, obj_api: Option<Arc<dyn ObjectLayer>>);
    async fn get_bucket_usage_info(&self, _ctx: &Ctx, bucket: &str) -> BucketUsageInfo;
    async fn enforce_quota_hard(&self, ctx: &Ctx, bucket: &str, size: i64) -> Result<()>;
}

/// The bucket quota system.
pub trait BucketQuotaHandle: HubAny + BucketQuotaQueries + Send + Sync {}
impl<T: HubAny + BucketQuotaQueries + Send + Sync> BucketQuotaHandle for T {}

/// The default encryption of a bucket.
#[async_trait::async_trait]
pub trait BucketEncryptionQueries: Send + Sync {
    async fn get_value(&self, bucket: &str) -> Result<Option<bucketsse::BucketSSEConfig>>;
}

/// The bucket encryption system.
pub trait BucketSseConfigHandle: HubAny + BucketEncryptionQueries + Send + Sync {}
impl<T: HubAny + BucketEncryptionQueries + Send + Sync> BucketSseConfigHandle for T {}

/// The slot of the bucket metadata system: what the per-config views read their bucket configuration through.
pub type BucketMetaSlot = &'static Svc<dyn BucketMetadataHandle>;
