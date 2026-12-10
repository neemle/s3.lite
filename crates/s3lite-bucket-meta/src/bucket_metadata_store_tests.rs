mod object_store;
mod targets;
mod encryption_lifecycle_and_startup;
mod refresh_quota_and_timestamps;
mod legacy_documents_and_zero_time;
mod versioning_and_failed_writers;

use crate::{
    AppState, BUCKET_LIFECYCLE_CONFIG, BUCKET_TAGGING_CONFIG, BucketConfigChange, BucketMetadata, BucketMetadataError,
    BucketMetadataSys, new_bucket_metadata_sys,
};
use anyhow::Result;
use async_trait::async_trait;
use object_store::MetadataStore;
use s3lite_admin_types as admin_types;
use s3lite_ctx::Ctx;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_time::Timestamp;
use s3lite_types::cmd::{DataUsageInfo, StorageError};
use std::sync::Arc;
use tokio::sync::Notify;

fn sys_with_store(store: Arc<MetadataStore>) -> BucketMetadataSys {
    let app = Box::leak(Box::new(AppState::new()));
    app.infra.objects.svc_set(Some(store));
    app.notify.notification_sys.svc_set(Some(Arc::new(crate::NoPeers)));
    new_bucket_metadata_sys(app)
}
