//! PORT OF go-src/cmd/lock-rest-server.go (190 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use s3lite_rt::supervisor::spawn_supervised;

use tokio_util::sync::CancellationToken;

use crate::internal::dsync;
use crate::internal::grid;
use crate::internal::logger;

// context.WithTimeout(context.Background(), d): returns the ctx and a guard that cancels it when dropped (defer cancel()).
fn context_with_timeout(timeout: Duration) -> (CancellationToken, tokio_util::sync::DropGuard) {
    let ctx = CancellationToken::new();
    let token = ctx.clone();
    tokio::spawn(async move {
        tokio::select! {
            _ = tokio::time::sleep(timeout) => { token.cancel(); }
            _ = token.cancelled() => {}
        }
    });
    let guard = ctx.clone().drop_guard();
    (ctx, guard)
}

// To abstract a node over network.
pub(crate) struct LockRESTServer {
    pub ll: Arc<LocalLocker>,
}

/// The error of an acquisition that did not get the lock: a refusal is a conflict.
fn acquisition_error(acquired: Result<bool>) -> Option<Error> {
    match acquired {
        Ok(true) => None,
        Ok(false) => Some(LockError::Conflict.into()),
        Err(error) => Some(error),
    }
}

impl LockRESTServer {
    // RefreshHandler - refresh the current lock
    pub(crate) async fn refresh_handler(&self, args: &mut dsync::LockArgs) -> (dsync::LockResp, Option<grid::RemoteErr>) {
        // Add a timeout similar to what we expect upstream.
        let (ctx, _cancel) = context_with_timeout(dsync::DEFAULT_TIMEOUTS.refresh_call);
        let error = match self.ll.refresh(ctx, args.clone()).await {
            Ok(true) => None,
            Ok(false) => Some(LockError::NotFound.into()),
            Err(error) => Some(error),
        };
        Self::make_resp(error)
    }

    // LockHandler - Acquires a lock.
    pub(crate) async fn lock_handler(&self, args: &mut dsync::LockArgs) -> (dsync::LockResp, Option<grid::RemoteErr>) {
        // Add a timeout similar to what we expect upstream.
        let (ctx, _cancel) = context_with_timeout(dsync::DEFAULT_TIMEOUTS.acquire);
        Self::make_resp(acquisition_error(self.ll.lock_exclusive(ctx, args.clone()).await))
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
        Self::make_resp(acquisition_error(self.ll.r_lock(ctx, args.clone()).await))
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
pub fn register_lock_rest_handlers(app: &'static AppState, gm: &grid::Manager) {
    let lock_server = Arc::new(LockRESTServer {
        ll: Arc::new(LocalLocker::new(app)),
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
pub const LOCK_VALIDITY_DURATION: Duration = Duration::from_secs(60);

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
