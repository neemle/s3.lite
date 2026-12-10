use crate::bucket_metadata_replication::canonical_bucket_policy_json;
use crate::lowered::{BucketMetadataSysData, lifecycle_delete_config};
use crate::{BucketConfigChange, BucketMetadata};
use s3lite_bucket_rules::internal::bucket::lifecycle::Lifecycle;
use s3lite_bucket_rules::internal::bucket::cors;
use s3lite_service_core::cmd::AppState;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use s3lite_types::domain::types::PeerError;
use std::sync::Arc;

mod policy_json_and_lifecycle_values;
mod cached_buckets_and_readers;

fn in_memory_metadata_sys() -> crate::BucketMetadataSys {
    let app = Box::leak(Box::new(AppState::new()));
    crate::new_bucket_metadata_sys(app)
}

fn clock_free_bucket_monitor(
    sys: &crate::BucketMetadataSys,
) -> Arc<s3lite_kernel::internal::bucket::bandwidth::Monitor> {
    use s3lite_kernel::internal::bucket::bandwidth::Monitor;

    let monitor = Arc::new(Monitor {
        buckets_throttle: Default::default(),
        buckets_measurement: Default::default(),
        bucket_moving_avg_ticker: Default::default(),
        ctx: Ctx::background().to_token(),
        node_count: 1,
    });
    sys.repl.bucket_monitor.svc_set(Some(monitor.clone()));
    monitor
}
