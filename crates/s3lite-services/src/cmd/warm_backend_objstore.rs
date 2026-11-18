//! The cloud tier backends (Azure Blob, GCS) over the `object_store` crate: one adapter holds the shared put / get / delete /
//! "in use" logic and the error translation, `warm_backend_azure` and `warm_backend_gcs` only build the store from the tier
//! configuration.
//!
//! Differences from the vendor SDK clients this replaces (none visible to the S3 API or to the tier journal):
//! * `InUse` lists the objects below `<prefix>/` (path segments) instead of the raw string prefix;
//! * the remote version id is whatever the store reports for the upload (Azure: the blob version id, GCS: none);
//! * the provider error codes (`ContainerNotFound`, GCS `reason`) are only used to tell a missing bucket from a missing
//!   object; other failures keep the provider text as the cause.
#![allow(non_snake_case)]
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
    pub Bucket: String,
    pub Prefix: String,
    pub StorageClass: String,
}

/// The retry policy of the cloud clients: a few quick retries, so an unreachable endpoint fails the tier probe in
/// seconds and not in minutes.
pub(crate) fn tierRetryConfig() -> object_store::RetryConfig {
    object_store::RetryConfig { max_retries: 3, retry_timeout: Duration::from_secs(30), ..Default::default() }
}

/// The HTTP client options of the cloud clients: no total request timeout (objects can be large), 30 s to connect.
pub(crate) fn tierClientOptions() -> object_store::ClientOptions {
    object_store::ClientOptions::new().with_timeout_disabled().with_connect_timeout(Duration::from_secs(30))
}

async fn readChunk(r: &mut (dyn AsyncRead + Unpin + Send), n: usize) -> Result<Vec<u8>> {
    let mut buf = Vec::with_capacity(n.min(CHUNK));
    r.take(n as u64).read_to_end(&mut buf).await?;
    Ok(buf)
}

impl CloudTier {
    pub(crate) fn getDest(&self, object: &str) -> String {
        match self.Prefix.as_str() {
            "" => object.to_string(),
            p => format!("{p}/{object}"),
        }
    }

    fn path(&self, object: &str) -> StorePath {
        StorePath::from(self.getDest(object))
    }

    // the user metadata and the storage class (the Azure access tier) of an upload
    fn attributes(&self, meta: HashMap<String, String>) -> Attributes {
        let mut attrs = Attributes::new();
        for (k, v) in meta {
            attrs.insert(Attribute::Metadata(k.into()), AttributeValue::from(v));
        }
        if !self.StorageClass.is_empty() {
            attrs.insert(Attribute::StorageClass, AttributeValue::from(self.StorageClass.clone()));
        }
        attrs
    }

    /// Uploads `length` bytes of `r`: one request up to a chunk, a multipart upload beyond. Returns the remote version id.
    pub async fn put(
        &self,
        object: &str,
        r: Box<dyn AsyncRead + Unpin + Send>,
        length: i64,
        meta: HashMap<String, String>,
    ) -> Result<String> {
        let path = self.path(object);
        let attributes = self.attributes(meta);
        let mut r = r.take(length.max(0) as u64);
        let first = readChunk(&mut r, CHUNK).await?;
        let res = if first.len() < CHUNK {
            let opts = PutOptions { attributes, ..Default::default() };
            self.store.put_opts(&path, PutPayload::from(first), opts).await
        } else {
            self.putMultipart(&path, attributes, first, &mut r).await
        };
        let res = res.map_err(|e| self.toObjectError(e, object))?;
        Ok(res.version.unwrap_or_default())
    }

    async fn putMultipart(
        &self,
        path: &StorePath,
        attributes: Attributes,
        first: Vec<u8>,
        r: &mut (dyn AsyncRead + Unpin + Send),
    ) -> object_store::Result<object_store::PutResult> {
        let opts = PutMultipartOptions { attributes, ..Default::default() };
        let upload = self.store.put_multipart_opts(path, opts).await?;
        let mut w = object_store::WriteMultipart::new_with_chunk_size(upload, CHUNK);
        let mut chunk = first;
        while !chunk.is_empty() {
            w.wait_for_capacity(UPLOAD_CONCURRENCY).await?;
            w.write(&chunk);
            chunk = match readChunk(r, CHUNK).await {
                Ok(c) => c,
                Err(e) => {
                    let _ = w.abort().await;
                    return Err(object_store::Error::Generic { store: "tier", source: e.into() });
                }
            };
        }
        w.finish().await
    }

    /// Streams the object, or the `[startOffset, startOffset+length)` range of it (the rest of it when `length` is not
    /// positive).
    pub async fn get(&self, object: &str, startOffset: i64, length: i64) -> Result<Box<dyn AsyncRead + Unpin + Send>> {
        let range = match (startOffset, length) {
            (s, l) if l > 0 => Some(GetRange::Bounded(s as u64..(s + l) as u64)),
            (s, _) if s > 0 => Some(GetRange::Offset(s as u64)),
            _ => None,
        };
        let opts = GetOptions { range, ..Default::default() };
        let res = self.store.get_opts(&self.path(object), opts).await.map_err(|e| self.toObjectError(e, object))?;
        let stream = res.into_stream().map_err(std::io::Error::from);
        Ok(Box::new(tokio_util::io::StreamReader::new(stream)))
    }

    pub async fn remove(&self, object: &str) -> Result<()> {
        match self.store.delete(&self.path(object)).await {
            Ok(()) => Ok(()),
            Err(e) => Err(self.toObjectError(e, object)),
        }
    }

    /// Whether any object lives below the tier prefix.
    pub async fn inUse(&self) -> Result<bool> {
        let prefix = (!self.Prefix.is_empty()).then(|| StorePath::from(self.Prefix.clone()));
        match self.store.list(prefix.as_ref()).next().await {
            None => Ok(false),
            Some(Ok(_)) => Ok(true),
            Some(Err(e)) => Err(self.toObjectError(e, "")),
        }
    }

    /// Translates a store error to the object layer errors the tier code and the S3 API understand: a missing bucket
    /// (container) is told from a missing object by the provider's message, access failures become `PrefixAccessDenied`.
    pub fn toObjectError(&self, err: object_store::Error, object: &str) -> anyhow::Error {
        let (bucket, object) = (self.Bucket.clone(), object.to_string());
        let text = format!("{err}");
        let missingBucket = ["ContainerNotFound", "ContainerBeingDeleted", "NoSuchBucket", "bucket does not exist"];
        if missingBucket.iter().any(|m| text.contains(m)) {
            return anyhow::Error::new(BucketNotFound { Bucket: bucket, ..Default::default() });
        }
        match err {
            object_store::Error::NotFound { .. } if object.is_empty() => {
                anyhow::Error::new(BucketNotFound { Bucket: bucket, ..Default::default() })
            }
            object_store::Error::NotFound { .. } => {
                anyhow::Error::new(ObjectNotFound { Bucket: bucket, Object: object, ..Default::default() })
            }
            object_store::Error::PermissionDenied { .. } | object_store::Error::Unauthenticated { .. } => {
                anyhow::Error::new(PrefixAccessDenied { Bucket: bucket, Object: object, ..Default::default() })
            }
            other => anyhow::Error::new(other),
        }
    }
}
