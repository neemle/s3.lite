//! The object lock system of the buckets: the retention default of a bucket read through the bucket metadata slot.
#![warn(unused_must_use)]
use s3lite_service_core::cmd::{BucketConfigRules, BucketMetaSlot};
use crate::Engine as _;
use crate::cmd::Engine as _;
use s3lite_etcd::cmd::Engine as _;
use s3lite_ports::prelude::Engine as _;
use s3lite_service_core::prelude::Engine as _;
use s3lite_types::prelude::Engine as _;
use s3lite_xl_storage::prelude::Engine as _;
use s3lite_service_core::prelude::Result;
use s3lite_bucket_rules::internal::bucket::object::lock as objectlock;
use s3lite_types::cmd::BucketObjectLockConfigNotFound;

// BucketObjectLockSys - map of bucket and retention configuration.
pub struct BucketObjectLockSys {
    pub meta: BucketMetaSlot,
}

impl BucketObjectLockSys {
    // Get - Get retention configuration.
    pub async fn get_value(&self, bucket_name: &str) -> Result<objectlock::Retention> {
        match self.meta.get_object_lock_config(bucket_name).await {
            Ok((config, _)) => Ok(config.to_retention()),
            Err(error) if s3lite_errkit::has(&error, &BucketObjectLockConfigNotFound { bucket: bucket_name.to_string(), ..Default::default() }) => {
                Ok(objectlock::Retention::default())
            }
            Err(error) => Err(error),
        }
    }
}

// NewBucketObjectLockSys returns initialized BucketObjectLockSys
pub fn new_bucket_object_lock_sys_over(metadata: BucketMetaSlot) -> BucketObjectLockSys {
    BucketObjectLockSys { meta: metadata }

}
