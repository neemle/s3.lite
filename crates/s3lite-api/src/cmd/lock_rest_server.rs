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

impl LockRESTServer {
    // RefreshHandler - refresh the current lock
    pub(crate) async fn refresh_handler(&self, args: &mut dsync::LockArgs) -> (dsync::LockResp, Option<grid::RemoteErr>) {
        // Add a timeout similar to what we expect upstream.
        let (ctx, _cancel) = context_with_timeout(dsync::DEFAULT_TIMEOUTS.refresh_call);

        let response = LOCK_RPC_REFRESH.new_response();
        let refreshed = match self.ll.refresh(ctx, args.clone()).await {
            Ok(refreshed) => refreshed,
            Err(error) => return self.make_resp(response, Some(error)),
        };
        if !refreshed {
            return self.make_resp(response, Some(LockError::NotFound.into()));
        }
        self.make_resp(response, None)
    }

    // LockHandler - Acquires a lock.
    pub(crate) async fn lock_handler(&self, args: &mut dsync::LockArgs) -> (dsync::LockResp, Option<grid::RemoteErr>) {
        // Add a timeout similar to what we expect upstream.
        let (ctx, _cancel) = context_with_timeout(dsync::DEFAULT_TIMEOUTS.acquire);
        let response = LOCK_RPC_LOCK.new_response();
        let result = self.ll.lock_exclusive(ctx, args.clone()).await;
        if let Ok(false) = result {
            return self.make_resp(response, Some(LockError::Conflict.into()));
        }
        self.make_resp(response, result.err())
    }

    // UnlockHandler - releases the acquired lock.
    pub(crate) async fn unlock_handler(&self, args: &mut dsync::LockArgs) -> (dsync::LockResp, Option<grid::RemoteErr>) {
        let response = LOCK_RPC_UNLOCK.new_response();
        let result = self.ll.unlock_exclusive(CancellationToken::new(), args.clone()).await;
        // Ignore the Unlock() "reply" return value because if err == nil, "reply" is always true
        // Consequently, if err != nil, reply is always false
        self.make_resp(response, result.err())
    }

    // RLockHandler - Acquires an RLock.
    pub(crate) async fn r_lock_handler(&self, args: &mut dsync::LockArgs) -> (dsync::LockResp, Option<grid::RemoteErr>) {
        // Add a timeout similar to what we expect upstream.
        let (ctx, _cancel) = context_with_timeout(dsync::DEFAULT_TIMEOUTS.acquire);
        let response = LOCK_RPCR_LOCK.new_response();
        let mut err: Option<Error> = None;
        match self.ll.r_lock(ctx, args.clone()).await {
            Ok(success) => {
                if !success {
                    err = Some(LockError::Conflict.into());
                }
            }
            Err(error) => err = Some(error),
        }
        self.make_resp(response, err)
    }

    // RUnlockHandler - releases the acquired read lock.
    pub(crate) async fn r_unlock_handler(&self, args: &mut dsync::LockArgs) -> (dsync::LockResp, Option<grid::RemoteErr>) {
        let response = LOCK_RPCR_UNLOCK.new_response();

        // Ignore the RUnlock() "reply" return value because if err == nil, "reply" is always true.
        // Consequently, if err != nil, reply is always false
        let result = self.ll.r_unlock(CancellationToken::new(), args.clone()).await;
        self.make_resp(response, result.err())
    }

    // ForceUnlockHandler - query expired lock status.
    pub async fn force_unlock_handler(&self, args: &mut dsync::LockArgs) -> (dsync::LockResp, Option<grid::RemoteErr>) {
        let response = LOCK_RPC_FORCE_UNLOCK.new_response();

        let result = self.ll.force_unlock(CancellationToken::new(), args.clone()).await;
        self.make_resp(response, result.err())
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

    spawn_supervised("lock maintenance", GLOBAL_CONTEXT.to_token().clone(), move || lock_maintenance(app, GLOBAL_CONTEXT.to_token().clone()));
}

impl LockRESTServer {
    pub(crate) fn make_resp(&self, _dst: dsync::LockResp, err: Option<Error>) -> (dsync::LockResp, Option<grid::RemoteErr>) {
        let mut destination = dsync::LockResp { code: dsync::RESP_OK, ..Default::default() };
        match err {
            None => {}
            Some(err) => {
                let message = err.to_string();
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
        }
        (destination, None)
    }
}

// Lock maintenance interval.
pub(crate) const LOCK_MAINTENANCE_INTERVAL: Duration = Duration::from_secs(60);

// Lock validity duration
pub const LOCK_VALIDITY_DURATION: Duration = Duration::from_secs(60);

// lockMaintenance loops over all locks and discards locks
// that have not been refreshed for some time.
pub(crate) async fn lock_maintenance(app: &'static AppState, ctx: CancellationToken) {
    if !app.rt.is_dist_erasure.load(std::sync::atomic::Ordering::SeqCst) {
        return;
    }

    // Initialize a new ticker with 1 minute between each ticks.
    let mut lk_timer = Box::pin(tokio::time::sleep(LOCK_MAINTENANCE_INTERVAL));
    // Stop the timer upon returning.

    loop {
        // Verifies every minute for locks held more than 2 minutes.
        tokio::select! {
            _ = ctx.cancelled() => {
                return;
            }
            _ = &mut lk_timer => {
                app.infra.lock_server.read().clone().unwrap().expire_old_locks(LOCK_VALIDITY_DURATION);

                // Reset the timer for next cycle.
                lk_timer.as_mut().reset(tokio::time::Instant::now() + LOCK_MAINTENANCE_INTERVAL);
            }
        }
    }
}
