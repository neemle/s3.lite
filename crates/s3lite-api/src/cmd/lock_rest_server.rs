//! PORT OF go-src/cmd/lock-rest-server.go (190 lines)
#![warn(unused_must_use)]
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use s3lite_ports::ports::locking::{NetLocker, RWLocker};
use s3lite_rpc_client::cmd::lock_rest_client::{
    LOCK_RPCR_LOCK, LOCK_RPCR_UNLOCK, LOCK_RPC_FORCE_UNLOCK, LOCK_RPC_LOCK, LOCK_RPC_REFRESH,
    LOCK_RPC_UNLOCK,
};
use s3lite_rpc_proto::cmd::LockError;
use s3lite_services::cmd::{AppState, LocalLocker, RemoteTargetLocks, new_local_locker};
use s3lite_types::prelude::{Error, Result};
use std::sync::Arc;
use std::time::Duration;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_services::cmd::ReaderPtr as _;
use s3lite_services::cmd::ReqInfoPtr as _;
use s3lite_services::cmd::Store as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use s3lite_hash::internal::hash::reader::part_02_impl_reader::ReaderPtr as _;
use s3lite_logger::internal::logger::reqinfo::ReqInfoPtr as _;
use s3lite_logger::internal::store::store::Store as _;
use s3lite_rt::supervisor::spawn_supervised;

use tokio_util::sync::CancellationToken;

use crate::internal::dsync;
use crate::internal::grid;
use crate::internal::logger;

// context.WithTimeout(context.Background(), d): returns the ctx and a guard that cancels it when dropped (defer cancel()).
fn context_with_timeout(timeout: Duration) -> (CancellationToken, impl Drop) {
    let ctx = s3lite_ctx::Ctx::background().with_timeout(timeout);
    (ctx.to_token(), scopeguard::guard(ctx, |ctx| ctx.cancel()))
}

// To abstract a node over network.
pub(crate) struct LockRESTServer {
    pub ll: Arc<LocalLocker>,
}

/// The error of a call that did not get what it asked of the lock table: a refusal is the given error (a conflict for an
/// acquisition, a lock that is not found for a refresh).
fn refusal_error(asked: Result<bool>, refused: LockError) -> Option<Error> {
    match asked {
        Ok(true) => None,
        Ok(false) => Some(refused.into()),
        Err(error) => Some(error),
    }
}

impl LockRESTServer {
    // RefreshHandler - refresh the current lock
    pub(crate) async fn refresh_handler(&self, args: &mut dsync::LockArgs) -> (dsync::LockResp, Option<grid::RemoteErr>) {
        // Add a timeout similar to what we expect upstream.
        let (ctx, _cancel) = context_with_timeout(dsync::DEFAULT_TIMEOUTS.refresh_call);
        Self::make_resp(refusal_error(self.ll.refresh(ctx, args.clone()).await, LockError::NotFound))
    }

    // LockHandler - Acquires a lock.
    pub(crate) async fn lock_handler(&self, args: &mut dsync::LockArgs) -> (dsync::LockResp, Option<grid::RemoteErr>) {
        // Add a timeout similar to what we expect upstream.
        let (ctx, _cancel) = context_with_timeout(dsync::DEFAULT_TIMEOUTS.acquire);
        Self::make_resp(refusal_error(self.ll.lock_exclusive(ctx, args.clone()).await, LockError::Conflict))
    }

    // UnlockHandler - releases the acquired lock.
    pub(crate) async fn unlock_handler(&self, args: &mut dsync::LockArgs) -> (dsync::LockResp, Option<grid::RemoteErr>) {
        // Ignore the Unlock() "reply" return value because if err == nil, "reply" is always true
        // Consequently, if err != nil, reply is always false
        Self::make_resp(self.ll.unlock_exclusive(CancellationToken::new(), args.clone()).await.err())
    }

    // RLockHandler - Acquires an RLock.
    pub(crate) async fn r_lock_handler(&self, args: &mut dsync::LockArgs) -> (dsync::LockResp, Option<grid::RemoteErr>) {
        // Add a timeout similar to what we expect upstream.
        let (ctx, _cancel) = context_with_timeout(dsync::DEFAULT_TIMEOUTS.acquire);
        Self::make_resp(refusal_error(self.ll.r_lock(ctx, args.clone()).await, LockError::Conflict))
    }

    // RUnlockHandler - releases the acquired read lock.
    pub(crate) async fn r_unlock_handler(&self, args: &mut dsync::LockArgs) -> (dsync::LockResp, Option<grid::RemoteErr>) {
        // Ignore the RUnlock() "reply" return value because if err == nil, "reply" is always true.
        // Consequently, if err != nil, reply is always false
        Self::make_resp(self.ll.r_unlock(CancellationToken::new(), args.clone()).await.err())
    }

    // ForceUnlockHandler - query expired lock status.
    pub async fn force_unlock_handler(&self, args: &mut dsync::LockArgs) -> (dsync::LockResp, Option<grid::RemoteErr>) {
        Self::make_resp(self.ll.force_unlock(CancellationToken::new(), args.clone()).await.err())
    }

    // The reply of a lock call: the code of the error the lock table knows, else the error as text.
    pub(crate) fn make_resp(error: Option<Error>) -> (dsync::LockResp, Option<grid::RemoteErr>) {
        let mut destination = dsync::LockResp { code: dsync::RESP_OK, ..Default::default() };
        if let Some(error) = error {
            let message = error.to_string();
            if message == LockError::NotInitialized.to_string() {
                destination.code = dsync::RESP_LOCK_NOT_INITIALIZED;
            } else if message == LockError::Conflict.to_string() {
                destination.code = dsync::RESP_LOCK_CONFLICT;
            } else if message == LockError::NotFound.to_string() {
                destination.code = dsync::RESP_LOCK_NOT_FOUND;
            } else {
                destination.code = dsync::RESP_ERR;
                destination.err = message;
            }
        }
        (destination, None)
    }
}

// The static lock handlers (lockRPC*) and newLockHandler live in s3lite-rpc-client (cmd::lock_rest_client).

// registerLockRESTHandlers - register lock rest router.
pub(crate) fn register_lock_rest_handlers(app: &'static AppState, gm: &grid::Manager) {
    let lock_server = Arc::new(LockRESTServer {
        ll: Arc::new(new_local_locker(app)),
    });

    // TODO(port): grid handlers are sync closures in the Rust grid port while the localLocker methods are async;
    // bridge with block_in_place + block_on for now.
    macro_rules! reg {
        ($h:expr_2021, $m:ident) => {{
            let ls = lock_server.clone();
            logger::fatal_if(
                $h.register_handler(gm, Arc::new(move |args: &mut dsync::LockArgs| {
                    s3lite_rt::block_on(ls.$m(args))
                }), &[]).err().as_ref(),
                "unable to register handler",
                &[],
            );
        }};
    }
    reg!(LOCK_RPC_FORCE_UNLOCK, force_unlock_handler);
    reg!(LOCK_RPC_REFRESH, refresh_handler);
    reg!(LOCK_RPC_LOCK, lock_handler);
    reg!(LOCK_RPC_UNLOCK, unlock_handler);
    reg!(LOCK_RPCR_LOCK, r_lock_handler);
    reg!(LOCK_RPCR_UNLOCK, r_unlock_handler);

    *app.infra.lock_server.write() = Some(lock_server.ll.clone());

    let locker = lock_server.ll.clone();
    spawn_supervised("lock maintenance", GLOBAL_CONTEXT.to_token().clone(), move || lock_maintenance(locker.clone(), GLOBAL_CONTEXT.to_token().clone()));
}

// Lock maintenance interval.
pub(crate) const LOCK_MAINTENANCE_INTERVAL: Duration = Duration::from_secs(60);

// Lock validity duration
pub(crate) const LOCK_VALIDITY_DURATION: Duration = Duration::from_secs(60);

// lockMaintenance loops over all locks and discards locks
// that have not been refreshed for some time.
pub(crate) async fn lock_maintenance(locker: Arc<LocalLocker>, ctx: CancellationToken) {
    // Verifies every minute for locks held more than 2 minutes.
    let mut ticker = tokio::time::interval_at(tokio::time::Instant::now() + LOCK_MAINTENANCE_INTERVAL, LOCK_MAINTENANCE_INTERVAL);
    loop {
        tokio::select! {
            _ = ctx.cancelled() => return,
            _ = ticker.tick() => locker.expire_old_locks(LOCK_VALIDITY_DURATION),
        }
    }
}
