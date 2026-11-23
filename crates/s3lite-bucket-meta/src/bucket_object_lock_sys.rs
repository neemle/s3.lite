//! The object lock system of the buckets: the retention default of a bucket read through the bucket metadata slot.
#![warn(unused_must_use)]
use anyhow::Result;
use crate::cmd::config;
use s3lite_service_core::cmd::{BucketConfigRules, BucketMetaSlot};
use base64::Engine as _;
use crate::ReaderPtr as _;
use crate::ReqInfoPtr as _;
use crate::Store as _;
use crate::Type as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_ports::prelude::Type as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_service_core::cmd::Type as _;
use s3lite_service_core::internal::logger::ReqInfoPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::Store as _;
use s3lite_service_core::prelude::Type as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_types::prelude::Type as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use s3lite_xl_storage::prelude::Type as _;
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
