//! PORT OF go-src/cmd/warm-backend-azure.go (249 lines), on the `object_store` crate (see `warm_backend_objstore`).
#![warn(unused_must_use)]
use anyhow::anyhow;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_service_core::cmd::{
    BucketEncryptionQueries, BucketMetadataRegistry, BucketMetadataStore, BucketObjectLockQueries,
    BucketPolicyQueries, BucketQuotaQueries, BucketVersioningQueries, cfg,
};
use s3lite_service_core::cmd::hub_ports::{LifecycleSysHandle, ReplicationStatsReports, TierConfigEditing};
use s3lite_types::cmd::endpoint;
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
use s3lite_types::cmd::InvalidRange;
use s3lite_ports::cmd::RemoteVersionID;
use anyhow::Result;
use crate::cmd::WarmBackendAzure;
use s3lite_ports::cmd::WarmBackendGetOpts;
use async_trait::async_trait;
use std::collections::HashMap;





#[async_trait]
impl WarmBackend for WarmBackendAzure {
    async fn put_with_meta(&self, object: &str, reader: Box<dyn tokio::io::AsyncRead + Unpin + Send>, length: i64, metadata: HashMap<String, String>) -> Result<RemoteVersionID> {
        let version_id = self.tier.put(object, reader, length, metadata).await?;
        Ok(RemoteVersionID(version_id))
    }

    async fn put(&self, object: &str, reader: Box<dyn tokio::io::AsyncRead + Unpin + Send>, length: i64) -> Result<RemoteVersionID> {
        self.put_with_meta(object, reader, length, HashMap::new()).await
    }

    async fn get_value(&self, object: &str, _rv: RemoteVersionID, options: WarmBackendGetOpts) -> Result<Box<dyn tokio::io::AsyncRead + Unpin + Send>> {
        if options.start_offset < 0 {
            return Err(anyhow::Error::new(InvalidRange::default()));
        }
        self.tier.get(object, options.start_offset, options.length).await
    }

    async fn remove_entries(&self, object: &str, _rv: RemoteVersionID) -> Result<()> {
        self.tier.remove(object).await
    }

    async fn in_use(&self) -> Result<bool> {
        self.tier.in_use().await
    }
}




#[cfg(test)]
mod tests;
