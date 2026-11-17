//! AppState context `buckets`: Bucket metadata and per-bucket configuration systems.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::super::*;
use crate::prelude::*;
use std::sync::LazyLock;
use crate::internal::cachevalue;
use crate::pkg::set;

s3lite_state::state_struct! {
    /// Bucket metadata and per-bucket configuration systems.
    pub struct BucketsState {
        /// Was `static bucketMetadataMigrationTimeout`.
        pub bucket_metadata_migration_timeout: LazyLock<Arc<dynamicTimeout>> = LazyLock::new(|| newDynamicTimeout(Duration::from_secs(5), Duration::from_secs(1)));
        /// lockBucketMetadataAcquireHook, when set, is invoked at the start of every
        /// metadata.lock acquisition, immediately before the blocking Lock() call. It is
        /// nil in production (a single atomic load, no behavior change) and exists only
        /// so tests can deterministically observe a caller reaching the metadata lock —
        /// notably DeleteBucket, whose lock is taken through its erasureServerPools
        /// receiver and is therefore invisible to an injected object layer.
        /// Was `static lockBucketMetadataAcquireHook`.
        pub lock_bucket_metadata_acquire_hook: LazyLock<arc_swap::ArcSwapOption<Box<dyn Fn(&str) + Send + Sync>>> = LazyLock::new(|| arc_swap::ArcSwapOption::empty());
        /// Was `static bucketStorageCache`.
        pub bucket_storage_cache: LazyLock<Arc<cachevalue::Cache<DataUsageInfo>>> = LazyLock::new(|| cachevalue::New::<DataUsageInfo>());
        /// Was `static globalBucketMetadataSys`.
        pub bucket_metadata_sys: Svc<BucketMetadataSys> = Svc::new();
        /// Was `static globalBucketObjectLockSys`.
        pub bucket_object_lock_sys: Svc<BucketObjectLockSys> = Svc::new();
        /// Was `static globalBucketQuotaSys`.
        pub bucket_quota_sys: Svc<BucketQuotaSys> = Svc::new();
        /// Was `static globalBucketSSEConfigSys`.
        pub bucket_sse_config_sys: Svc<BucketSSEConfigSys> = Svc::new();
        /// Was `static globalBucketVersioningSys`.
        pub bucket_versioning_sys: Svc<BucketVersioningSys> = Svc::new();
        /// Was `static globalPolicySys`.
        pub policy_sys: Svc<PolicySys> = Svc::new();
    }
}
