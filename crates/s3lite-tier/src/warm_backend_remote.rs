//! PORT OF go-src/cmd/warm-backend-s3.lite.go (136 lines)
#![warn(unused_must_use)]
use anyhow::anyhow;
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_service_core::cmd::{
    BucketEncryptionQueries, BucketMetadataRegistry, BucketMetadataStore, BucketObjectLockQueries,
    BucketPolicyQueries, BucketQuotaQueries, BucketVersioningQueries, ObjectIO, cfg,
};
use s3lite_service_core::cmd::hub_ports::{LifecycleSysHandle, ReplicationStatsReports, TierConfigEditing};
use s3lite_xl_storage::cmd::remove_entries;
use base64::Engine as _;
use crate::ReqInfoPtr as _;
use crate::Store as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_service_core::internal::logger::ReqInfoPtr as _;
use s3lite_service_core::prelude::Store as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use s3lite_ports::cmd::RemoteVersionID;
use anyhow::Result;
use s3lite_ports::cmd::WarmBackendGetOpts;
use crate::cmd::WarmBackendRemote;
use async_trait::async_trait;
use std::collections::HashMap;
use s3lite_s3client as s3c;


// var _ WarmBackend = (*warmBackendRemote)(nil)

pub const MAX_MULTIPART_PUT_OBJECT_SIZE: i64 = 1024 * 1024 * 1024 * 1024 * 5;
pub const MAX_PARTS_COUNT: i64 = 10000;
pub const MIN_PART_SIZE: i64 = 1024 * 1024 * 128; // chosen by us to be optimal for HDDs

/// optimalPartInfo - calculate the optimal part info for a given
/// object size.
///
/// NOTE: Assumption here is that for any object to be uploaded to any S3 compatible
/// object storage it will have the following parameters as constants.
///
///    maxPartsCount - 10000
///    maxMultipartPutObjectSize - 5TiB
pub fn optimal_part_size(object_size: i64) -> Result<i64> {
    let mut object_size = object_size;
    // object size is '-1' set it to 5TiB.
    if object_size == -1 {
        object_size = MAX_MULTIPART_PUT_OBJECT_SIZE;
    }

    // object size is larger than supported maximum.
    if object_size > MAX_MULTIPART_PUT_OBJECT_SIZE {
        return Err(anyhow::anyhow!("entity too large"));
    }

    let configured_part_size = MIN_PART_SIZE;
    // Use floats for part size for all calculations to avoid
    // overflows during float64 to int64 conversions.
    let mut part_size_flt = (object_size / MAX_PARTS_COUNT) as f64;
    part_size_flt = (part_size_flt / (configured_part_size as f64)).ceil() * (configured_part_size as f64);

    // Part size.
    let part_size = part_size_flt as i64;
    if part_size == 0 {
        return Ok(MIN_PART_SIZE);
    }
    Ok(part_size)
}

#[async_trait]
impl WarmBackend for WarmBackendRemote {
    async fn put_with_meta(&self, object: &str, reader: Box<dyn tokio::io::AsyncRead + Unpin + Send>, length: i64, metadata: HashMap<String, String>) -> Result<RemoteVersionID> {
        let part_size = optimal_part_size(length)?;
        let res = self.warm_backend_s3.client.put_object(&GLOBAL_CONTEXT, s3lite_s3client::ObjectUpload::new(&self.warm_backend_s3.bucket, &self.warm_backend_s3.get_dest(object), reader, length), s3c::PutObjectOptions {
            storage_class: self.warm_backend_s3.storage_class.clone(),
            part_size: part_size as u64,
            disable_content_sha256: true,
            user_metadata: metadata,
            ..Default::default()
        }).await;
        res.map(|uploaded| RemoteVersionID(uploaded.version_id)).map_err(|error| self.warm_backend_s3.object_error(error, object))
    }

    async fn put(&self, object: &str, reader: Box<dyn tokio::io::AsyncRead + Unpin + Send>, length: i64) -> Result<RemoteVersionID> {
        self.put_with_meta(object, reader, length, HashMap::new()).await
    }

    // promoted from embedded warmBackendS3
    async fn get_value(&self, object: &str, rv: RemoteVersionID, options: WarmBackendGetOpts) -> Result<Box<dyn tokio::io::AsyncRead + Unpin + Send>> {
        self.warm_backend_s3.get_value(object, rv, options).await
    }

    async fn remove_entries(&self, object: &str, rv: RemoteVersionID) -> Result<()> {
        self.warm_backend_s3.remove_entries(object, rv).await
    }

    async fn in_use(&self) -> Result<bool> {
        self.warm_backend_s3.in_use().await
    }
}


#[cfg(test)]
mod tests;
