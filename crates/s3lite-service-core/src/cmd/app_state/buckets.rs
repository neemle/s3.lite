//! Process-state context `buckets`: Bucket metadata and per-bucket configuration systems.
#![warn(unused_must_use)]
use crate::cmd::hub_ports::TierLookup;
use s3lite_bucket_types::bucket_meta_ports::{
    BucketMetadataHandle, BucketObjectLockHandle, BucketQuotaHandle, BucketSseConfigHandle,
    BucketVersioningHandle, PolicySysHandle,
};
use s3lite_kernel::domain::kernel::dynamic_timeouts::{DynamicTimeout, new_dynamic_timeout};
use s3lite_state::Svc;
use s3lite_types::cmd::data_usage_utils::DataUsageInfo;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use std::sync::Arc;
use std::time::Duration;
use std::sync::LazyLock;
use crate::internal::cachevalue;

s3lite_state::state_struct! {
    /// Bucket metadata and per-bucket configuration systems.
    pub struct BucketsState {
        /// Was `static bucketMetadataMigrationTimeout`.
        pub bucket_metadata_migration_timeout: LazyLock<Arc<DynamicTimeout>> = LazyLock::new(|| new_dynamic_timeout(Duration::from_secs(5), Duration::from_secs(1)));
        /// lockBucketMetadataAcquireHook, when set, is invoked at the start of every
        /// metadata.lock acquisition, immediately before the blocking Lock() call. It is
        /// nil in production (a single atomic load, no behavior change) and exists only
        /// so tests can deterministically observe a caller reaching the metadata lock —
        /// notably DeleteBucket, whose lock is taken through its erasureServerPools
        /// receiver and is therefore invisible to an injected object layer.
        /// Was `static lockBucketMetadataAcquireHook`.
        pub lock_bucket_metadata_acquire_hook: LazyLock<arc_swap::ArcSwapOption<Box<dyn Fn(&str) + Send + Sync>>> = LazyLock::new(arc_swap::ArcSwapOption::empty);
        /// Was `static bucketStorageCache`.
        pub bucket_storage_cache: LazyLock<Arc<cachevalue::Cache<DataUsageInfo>>> = LazyLock::new(cachevalue::new::<DataUsageInfo>);
        /// Was `static globalBucketMetadataSys`.
        pub bucket_metadata_sys: Svc<dyn BucketMetadataHandle> = Svc::new();
        /// Was `static globalBucketObjectLockSys`.
        pub bucket_object_lock_sys: Svc<dyn BucketObjectLockHandle> = Svc::new();
        /// Was `static globalBucketQuotaSys`.
        pub bucket_quota_sys: Svc<dyn BucketQuotaHandle> = Svc::new();
        /// Was `static globalBucketSSEConfigSys`.
        pub bucket_sse_config_sys: Svc<dyn BucketSseConfigHandle> = Svc::new();
        /// Was `static globalBucketVersioningSys`.
        pub bucket_versioning_sys: Svc<dyn BucketVersioningHandle> = Svc::new();
        /// Was `static globalPolicySys`.
        pub policy_sys: Svc<dyn PolicySysHandle> = Svc::new();
    }
}
