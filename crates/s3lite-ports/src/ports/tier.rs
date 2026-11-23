//! Tiering port. Replaces Go `WarmBackend` (cmd/warm-backend.go).
use crate::cmd::warm_backend::{RemoteVersionID, WarmBackendGetOpts};
use crate::prelude::Result;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use async_trait::async_trait;
use std::collections::HashMap;

/// WarmBackend provides interface to be implemented by remote tier backends
#[async_trait]
pub trait WarmBackend: Send + Sync {
    async fn put(
        &self,
        object: &str,
        reader: Box<dyn tokio::io::AsyncRead + Unpin + Send>,
        length: i64,
    ) -> Result<RemoteVersionID>;
    async fn put_with_meta(
        &self,
        object: &str,
        reader: Box<dyn tokio::io::AsyncRead + Unpin + Send>,
        length: i64,
        metadata: HashMap<String, String>,
    ) -> Result<RemoteVersionID>;
    async fn get_value(
        &self,
        object: &str,
        rv: RemoteVersionID,
        options: WarmBackendGetOpts,
    ) -> Result<Box<dyn tokio::io::AsyncRead + Unpin + Send>>;
    async fn remove_entries(&self, object: &str, rv: RemoteVersionID) -> Result<()>;
    async fn in_use(&self) -> Result<bool>;
}
