//! The cloud tier backends (Azure Blob, GCS) over the `object_store` crate: one adapter holds the shared put / get / delete /
//! "in use" logic and the error translation, `warm_backend_azure` and `warm_backend_gcs` only build the store from the tier
//! configuration.
//!
//! Differences from the vendor SDK clients this replaces (none visible to the S3 API or to the tier journal):
//! * `InUse` lists the objects below `<prefix>/` (path segments) instead of the raw string prefix;
//! * the remote version id is whatever the store reports for the upload (Azure: the blob version id, GCS: none);
//! * the provider error codes (`ContainerNotFound`, GCS `reason`) are only used to tell a missing bucket from a missing
//!   object; other failures keep the provider text as the cause.
use super::*;
use crate::prelude::*;
use futures::{StreamExt, TryStreamExt};
use object_store::path::Path as StorePath;
use object_store::{
    Attribute, AttributeValue, Attributes, GetOptions, GetRange, ObjectStore, ObjectStoreExt, PutMultipartOptions, PutOptions, PutPayload,
};
use std::collections::HashMap;
use std::sync::Arc;
use tokio::io::{AsyncRead, AsyncReadExt};

/// Size of the single request upload and of the parts of a multipart upload.
const CHUNK: usize = 8 << 20;
/// Parts of one upload that are in flight at the same time.
const UPLOAD_CONCURRENCY: usize = 4;

/// A tier bucket (container) of a cloud object store, below an optional prefix. `StorageClass` is what uploads are stored as
/// (empty: the default of the store).
pub struct CloudTier {
    pub store: Arc<dyn ObjectStore>,
    pub bucket: String,
    pub prefix: String,
    pub storage_class: String,
}

/// The retry policy of the cloud clients: a few quick retries, so an unreachable endpoint fails the tier probe in
/// seconds and not in minutes.
pub(crate) fn tier_retry_config() -> object_store::RetryConfig {
    object_store::RetryConfig { max_retries: 3, retry_timeout: Duration::from_secs(30), ..Default::default() }
}

/// The HTTP client options of the cloud clients: no total request timeout (objects can be large), 30 s to connect.
pub(crate) fn tier_client_options() -> object_store::ClientOptions {
    object_store::ClientOptions::new().with_timeout_disabled().with_connect_timeout(Duration::from_secs(30))
}

async fn read_chunk(reader: &mut (dyn AsyncRead + Unpin + Send), n: usize) -> Result<Vec<u8>> {
    let mut buffer = Vec::with_capacity(n.min(CHUNK));
    reader.take(n as u64).read_to_end(&mut buffer).await?;
    Ok(buffer)
}

impl CloudTier {
    pub(crate) fn get_dest(&self, object: &str) -> String {
        match self.prefix.as_str() {
            "" => object.to_string(),
            prefix => format!("{prefix}/{object}"),
        }
    }

    fn path(&self, object: &str) -> StorePath {
        StorePath::from(self.get_dest(object))
    }

    // the user metadata and the storage class (the Azure access tier) of an upload
    fn attributes(&self, meta: HashMap<String, String>) -> Attributes {
        let mut attrs = Attributes::new();
        for (k, value) in meta {
            attrs.insert(Attribute::Metadata(k.into()), AttributeValue::from(value));
        }
        if !self.storage_class.is_empty() {
            attrs.insert(Attribute::StorageClass, AttributeValue::from(self.storage_class.clone()));
        }
        attrs
    }

    /// Uploads `length` bytes of `r`: one request up to a chunk, a multipart upload beyond. Returns the remote version id.
    pub async fn put(
        &self,
        object: &str,
        reader: Box<dyn AsyncRead + Unpin + Send>,
        length: i64,
        metadata: HashMap<String, String>,
    ) -> Result<String> {
        let path = self.path(object);
        let attributes = self.attributes(metadata);
        let mut reader = reader.take(length.max(0) as u64);
        let first = read_chunk(&mut reader, CHUNK).await?;
        let res = if first.len() < CHUNK {
            let options = PutOptions { attributes, ..Default::default() };
            self.store.put_opts(&path, PutPayload::from(first), options).await
        } else {
            self.put_multipart(&path, attributes, first, &mut reader).await
        };
        let res = res.map_err(|error| self.to_object_error(error, object))?;
        Ok(res.version.unwrap_or_default())
    }

    async fn put_multipart(
        &self,
        path: &StorePath,
        attributes: Attributes,
        first: Vec<u8>,
        reader: &mut (dyn AsyncRead + Unpin + Send),
    ) -> object_store::Result<object_store::PutResult> {
        let options = PutMultipartOptions { attributes, ..Default::default() };
        let upload = self.store.put_multipart_opts(path, options).await?;
        let mut w = object_store::WriteMultipart::new_with_chunk_size(upload, CHUNK);
        let mut chunk = first;
        while !chunk.is_empty() {
            w.wait_for_capacity(UPLOAD_CONCURRENCY).await?;
            w.write(&chunk);
            chunk = match read_chunk(reader, CHUNK).await {
                Ok(chunk) => chunk,
                Err(error) => {
                    let _ = w.abort().await;
                    return Err(object_store::Error::Generic { store: "tier", source: error.into() });
                }
            };
        }
        w.finish().await
    }

    /// Streams the object, or the `[startOffset, startOffset+length)` range of it (the rest of it when `length` is not
    /// positive).
    pub async fn get(&self, object: &str, start_offset: i64, length: i64) -> Result<Box<dyn AsyncRead + Unpin + Send>> {
        let range = match (start_offset, length) {
            (start, span) if span > 0 => Some(GetRange::Bounded(start as u64..(start + span) as u64)),
            (start, _) if start > 0 => Some(GetRange::Offset(start as u64)),
            _ => None,
        };
        let options = GetOptions { range, ..Default::default() };
        let res = self.store.get_opts(&self.path(object), options).await.map_err(|error| self.to_object_error(error, object))?;
        let stream = res.into_stream().map_err(std::io::Error::from);
        Ok(Box::new(tokio_util::io::StreamReader::new(stream)))
    }

    pub async fn remove(&self, object: &str) -> Result<()> {
        match self.store.delete(&self.path(object)).await {
            Ok(()) => Ok(()),
            Err(error) => Err(self.to_object_error(error, object)),
        }
    }

    /// Whether any object lives below the tier prefix.
    pub async fn in_use(&self) -> Result<bool> {
        let prefix = (!self.prefix.is_empty()).then(|| StorePath::from(self.prefix.clone()));
        match self.store.list(prefix.as_ref()).next().await {
            None => Ok(false),
            Some(Ok(_)) => Ok(true),
            Some(Err(error)) => Err(self.to_object_error(error, "")),
        }
    }

    /// Translates a store error to the object layer errors the tier code and the S3 API understand: a missing bucket
    /// (container) is told from a missing object by the provider's message, access failures become `PrefixAccessDenied`.
    pub fn to_object_error(&self, err: object_store::Error, object: &str) -> anyhow::Error {
        let (bucket, object) = (self.bucket.clone(), object.to_string());
        let text = format!("{err}");
        let missing_bucket = ["ContainerNotFound", "ContainerBeingDeleted", "NoSuchBucket", "bucket does not exist"];
        if missing_bucket.iter().any(|marker| text.contains(marker)) {
            return anyhow::Error::new(BucketNotFound { bucket: bucket, ..Default::default() });
        }
        match err {
            object_store::Error::NotFound { .. } if object.is_empty() => {
                anyhow::Error::new(BucketNotFound { bucket: bucket, ..Default::default() })
            }
            object_store::Error::NotFound { .. } => {
                anyhow::Error::new(ObjectNotFound { bucket: bucket, object: object, ..Default::default() })
            }
            object_store::Error::PermissionDenied { .. } | object_store::Error::Unauthenticated { .. } => {
                anyhow::Error::new(PrefixAccessDenied { bucket: bucket, object: object, ..Default::default() })
            }
            other => anyhow::Error::new(other),
        }
    }
}

#[cfg(test)]
mod tests;
