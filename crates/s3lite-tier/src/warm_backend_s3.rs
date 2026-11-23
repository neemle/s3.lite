//! PORT OF go-src/cmd/warm-backend-s3.go (182 lines)
#![warn(unused_must_use)]
use anyhow::anyhow;
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_service_core::cmd::{BucketMetadataStore, ObjectIO, cfg};
use s3lite_service_core::cmd::hub_ports::{NotificationRules, RemoteTargetAdministration};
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
use s3lite_kernel::domain::kernel::objnames::SLASH_PATH_SEPARATOR;
use s3lite_ports::cmd::WarmBackendGetOpts;
use crate::cmd::WarmBackendS3;
use async_trait::async_trait;
use std::collections::HashMap;
use s3lite_s3client as s3_client;



#[async_trait]
impl WarmBackend for WarmBackendS3 {
    async fn put_with_meta(&self, object: &str, reader: Box<dyn tokio::io::AsyncRead + Unpin + Send>, length: i64, metadata: HashMap<String, String>) -> Result<RemoteVersionID> {
        let res = self.client.put_object(&GLOBAL_CONTEXT, s3lite_s3client::ObjectUpload::new(&self.bucket, &self.get_dest(object), reader, length), s3_client::PutObjectOptions {
            send_content_md5: true,
            storage_class: self.storage_class.clone(),
            user_metadata: metadata,
            ..Default::default()
        }).await;
        res.map(|uploaded| RemoteVersionID(uploaded.version_id)).map_err(|error| self.object_error(error, object))
    }

    async fn put(&self, object: &str, reader: Box<dyn tokio::io::AsyncRead + Unpin + Send>, length: i64) -> Result<RemoteVersionID> {
        self.put_with_meta(object, reader, length, HashMap::new()).await
    }

    async fn get_value(&self, object: &str, rv: RemoteVersionID, options: WarmBackendGetOpts) -> Result<Box<dyn tokio::io::AsyncRead + Unpin + Send>> {
        let mut gopts = s3_client::GetObjectOptions::default();

        if !rv.0.is_empty() {
            gopts.version_id = rv.0.clone();
        }
        if options.start_offset >= 0 && options.length > 0 {
            gopts.set("Range", &format!("bytes={}-{}", options.start_offset, options.start_offset + options.length - 1));
        }
        let core = s3_client::Core { client: self.client.clone() };
        // Important to use core primitives here to pass range get options as is.
        match core.get_object(&GLOBAL_CONTEXT, &self.bucket, &self.get_dest(object), gopts).await {
            Ok((reader, _, _)) => Ok(Box::new(reader)),
            Err(error) => Err(self.object_error(error, object)),
        }
    }

    async fn remove_entries(&self, object: &str, rv: RemoteVersionID) -> Result<()> {
        let mut ropts = s3_client::RemoveObjectOptions::default();
        if !rv.0.is_empty() {
            ropts.version_id = rv.0.clone();
        }
        self.client.remove_object(&GLOBAL_CONTEXT, &self.bucket, &self.get_dest(object), ropts).await.map_err(|error| self.object_error(error, object))
    }

    async fn in_use(&self) -> Result<bool> {
        let args = s3lite_s3client::ListV2Args { prefix: &self.prefix, start_after: "", continuation_token: "", delimiter: SLASH_PATH_SEPARATOR, max_keys: 1 };
        let listing = self.core.list_objects_v2(&self.bucket, args).await.map_err(|error| self.object_error(error, ""))?;
        Ok(!listing.common_prefixes.is_empty() || !listing.contents.is_empty())
    }
}




#[cfg(test)]
mod tests;
