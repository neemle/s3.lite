//! Tiering port. Replaces Go `WarmBackend` (cmd/warm-backend.go).
use crate::cmd::*;
use crate::internal::http as xhttp;
use crate::madmin;
use crate::prelude::*;
use async_trait::async_trait;
use std::collections::HashMap;

/// WarmBackend provides interface to be implemented by remote tier backends
#[async_trait]
pub trait WarmBackend: Send + Sync {
    async fn Put(
        &self,
        object: &str,
        r: Box<dyn tokio::io::AsyncRead + Unpin + Send>,
        length: i64,
    ) -> Result<remoteVersionID>;
    async fn PutWithMeta(
        &self,
        object: &str,
        r: Box<dyn tokio::io::AsyncRead + Unpin + Send>,
        length: i64,
        meta: HashMap<String, String>,
    ) -> Result<remoteVersionID>;
    async fn Get(
        &self,
        object: &str,
        rv: remoteVersionID,
        opts: WarmBackendGetOpts,
    ) -> Result<Box<dyn tokio::io::AsyncRead + Unpin + Send>>;
    async fn Remove(&self, object: &str, rv: remoteVersionID) -> Result<()>;
    async fn InUse(&self) -> Result<bool>;
}
