use crate::cmd::*;
use crate::prelude::*;
use crate::admin_types;
use crate::s3_client::pkg::tags;
use async_trait::async_trait;
use s3lite_ctx::Ctx;
use s3lite_ports::ports::storage::StorageAPI;
use crate::cmd::tests::server::Reply;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

/// A lock that is never granted.
pub(super) struct RefusedLock;

#[async_trait]
impl RWLocker for RefusedLock {
    async fn get_lock(&self, _ctx: &Ctx, _timeout: &DynamicTimeout) -> Result<LockContext> {
        Err(anyhow!("injected failure of the lock"))
    }
    fn unlock_exclusive(&self, _lock_context: LockContext) {}
    async fn get_r_lock(&self, _ctx: &Ctx, _timeout: &DynamicTimeout) -> Result<LockContext> {
        Err(anyhow!("injected failure of the read lock"))
    }
    fn r_unlock(&self, _lock_context: LockContext) {}
}
