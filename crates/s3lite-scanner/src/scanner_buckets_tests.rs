use crate::cmd::{AppState, BucketObjectLockQueries, BucketVersioningQueries};
use anyhow::{Result, anyhow};
use async_trait::async_trait;
use s3lite_bucket_rules::internal::bucket::{object::lock, versioning};
use std::sync::Arc;

pub(crate) struct ScannerBuckets {
    pub(crate) unavailable: bool,
    pub(crate) versioning: versioning::Versioning,
}

s3lite_service_core::impl_hub_any!(ScannerBuckets);

impl ScannerBuckets {
    pub(crate) fn install(app: &AppState, unavailable: bool, versioned: bool) {
        let status = if versioned { versioning::ENABLED.into() } else { String::new() };
        let configuration = Arc::new(Self { unavailable, versioning: versioning::Versioning {
            status, ..Default::default()
        }});
        *app.buckets.bucket_versioning_sys.write() = Some(configuration.clone());
        *app.buckets.bucket_object_lock_sys.write() = Some(configuration);
    }
}

#[async_trait]
impl BucketVersioningQueries for ScannerBuckets {
    async fn get_value(&self, _: &str) -> Result<versioning::Versioning> {
        if self.unavailable {
            return Err(anyhow!("versioning configuration unavailable"));
        }
        Ok(self.versioning.clone())
    }

    async fn enabled(&self, _: &str) -> bool { self.versioning.enabled() }
    async fn prefix_enabled(&self, _: &str, prefix: &str) -> bool { self.versioning.prefix_enabled(prefix) }
    async fn suspended(&self, _: &str) -> bool { self.versioning.suspended() }
    async fn prefix_suspended(&self, _: &str, prefix: &str) -> bool { self.versioning.prefix_suspended(prefix) }
}

#[async_trait]
impl BucketObjectLockQueries for ScannerBuckets {
    async fn get_value(&self, _: &str) -> Result<lock::Retention> {
        if self.unavailable {
            return Err(anyhow!("object lock configuration unavailable"));
        }
        Ok(lock::Retention::default())
    }
}
