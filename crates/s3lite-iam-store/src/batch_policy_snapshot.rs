//! The snapshot of the identity store that a batch job authorization reads its policies from (the mappings and policy documents of a
//! submitter), and the reads of the policies by name. Moved out of the batch authorization with the store layer.
#![warn(unused_must_use)]
use crate::iam_store::IAMStoreSys;
use s3lite_batch::batch_policy_port::BatchPolicySnapshotHandle;
use s3lite_ports::cmd::iam_cache::IamCache;
use s3lite_ports::ports::iam::IAMStorageAPI;
use base64::Engine as _;
use crate::ReaderPtr as _;
use crate::ReqInfoPtr as _;
use crate::Store as _;
use crate::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_erasure::prelude::Type as _;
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
use std::sync::Arc;
use s3lite_ctx::Ctx;

// batchPolicySnapshot reads the mappings and policy documents of a submitter
// at one cache revision while cached authentication and authorization
// proceed.
//
// It holds the store's writer mutex, so no writer changes the cache between
// its reads, and the cache read lock. Go releases that read lock around each
// storage read (a lazy mapping load or a policy document load) so that request
// authentication neither waits for storage nor queues behind a writer waiting
// for the cache lock. Every writer takes the writer mutex before the cache
// lock, and the snapshot owns the writer mutex, so no writer can be waiting for
// the cache lock while the snapshot lives: keeping the read lock for the whole
// snapshot (owned guards, dropped on release) is observably the same and lets
// the cache be borrowed soundly. It writes nothing to the cache but the lazily
// loaded mappings, which the request path stores under the read lock as well.
//
//msgp:ignore batchPolicySnapshot
pub struct BatchPolicySnapshot {
    pub iam_store_sys: Arc<IAMStoreSys>,
    pub ctx: Ctx,
    // Dropped (released) before the writer mutex, as Go's runlock then writeMu.Unlock.
    pub cache: parking_lot::lock_api::ArcRwLockReadGuard<parking_lot::RawRwLock, IamCache>,
    pub _write_mu: tokio::sync::OwnedMutexGuard<()>,
}

impl std::ops::Deref for BatchPolicySnapshot {
    type Target = IAMStoreSys;
    fn deref(&self) -> &IAMStoreSys {
        &self.iam_store_sys
    }
}

impl IAMStoreSys {
    // batchSnapshot takes the snapshot (writeMu, then the cache read lock, which is not what
    // IAMStoreSys.lock takes); it is released when it is dropped.
    pub async fn batch_snapshot(self: &Arc<Self>, ctx: &Ctx) -> BatchPolicySnapshot {
        let write_mu = self.write_mu.clone().lock_owned().await;
        let cache = self.iam_storage_api.cache_lock().read_arc();
        BatchPolicySnapshot { iam_store_sys: self.clone(), ctx: ctx.clone(), cache, _write_mu: write_mu }
    }
}

impl BatchPolicySnapshotHandle for BatchPolicySnapshot {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}
