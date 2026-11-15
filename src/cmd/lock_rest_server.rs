//! PORT OF go-src/cmd/lock-rest-server.go (190 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use s3lite_rt::supervisor::spawn_supervised;

use once_cell::sync::Lazy;
use tokio_util::sync::CancellationToken;

use crate::internal::dsync;
use crate::internal::grid;
use crate::internal::logger;

// context.WithTimeout(context.Background(), d): returns the ctx and a guard that cancels it when dropped (defer cancel()).
fn context_WithTimeout(d: Duration) -> (CancellationToken, tokio_util::sync::DropGuard) {
    let ctx = CancellationToken::new();
    let t = ctx.clone();
    tokio::spawn(async move {
        tokio::select! {
            _ = tokio::time::sleep(d) => { t.cancel(); }
            _ = t.cancelled() => {}
        }
    });
    let g = ctx.clone().drop_guard();
    (ctx, g)
}

// To abstract a node over network.
pub struct lockRESTServer {
    pub ll: Arc<localLocker>,
}

impl lockRESTServer {
    // RefreshHandler - refresh the current lock
    pub async fn RefreshHandler(&self, args: &mut dsync::LockArgs) -> (dsync::LockResp, Option<grid::RemoteErr>) {
        // Add a timeout similar to what we expect upstream.
        let (ctx, cancel) = context_WithTimeout(dsync::DefaultTimeouts.RefreshCall);

        let resp = lockRPCRefresh.NewResponse();
        let refreshed = match self.ll.Refresh(ctx, args.clone()).await {
            Ok(refreshed) => refreshed,
            Err(err) => return self.makeResp(resp, Some(err)),
        };
        if !refreshed {
            return self.makeResp(resp, Some(LockError::NotFound.into()));
        }
        self.makeResp(resp, None)
    }

    // LockHandler - Acquires a lock.
    pub async fn LockHandler(&self, args: &mut dsync::LockArgs) -> (dsync::LockResp, Option<grid::RemoteErr>) {
        // Add a timeout similar to what we expect upstream.
        let (ctx, cancel) = context_WithTimeout(dsync::DefaultTimeouts.Acquire);
        let resp = lockRPCLock.NewResponse();
        let r = self.ll.Lock(ctx, args.clone()).await;
        if let Ok(false) = r {
            return self.makeResp(resp, Some(LockError::Conflict.into()));
        }
        self.makeResp(resp, r.err())
    }

    // UnlockHandler - releases the acquired lock.
    pub async fn UnlockHandler(&self, args: &mut dsync::LockArgs) -> (dsync::LockResp, Option<grid::RemoteErr>) {
        let resp = lockRPCUnlock.NewResponse();
        let r = self.ll.Unlock(CancellationToken::new(), args.clone()).await;
        // Ignore the Unlock() "reply" return value because if err == nil, "reply" is always true
        // Consequently, if err != nil, reply is always false
        self.makeResp(resp, r.err())
    }

    // RLockHandler - Acquires an RLock.
    pub async fn RLockHandler(&self, args: &mut dsync::LockArgs) -> (dsync::LockResp, Option<grid::RemoteErr>) {
        // Add a timeout similar to what we expect upstream.
        let (ctx, cancel) = context_WithTimeout(dsync::DefaultTimeouts.Acquire);
        let resp = lockRPCRLock.NewResponse();
        let mut err: Option<Error> = None;
        match self.ll.RLock(ctx, args.clone()).await {
            Ok(success) => {
                if !success {
                    err = Some(LockError::Conflict.into());
                }
            }
            Err(e) => err = Some(e),
        }
        self.makeResp(resp, err)
    }

    // RUnlockHandler - releases the acquired read lock.
    pub async fn RUnlockHandler(&self, args: &mut dsync::LockArgs) -> (dsync::LockResp, Option<grid::RemoteErr>) {
        let resp = lockRPCRUnlock.NewResponse();

        // Ignore the RUnlock() "reply" return value because if err == nil, "reply" is always true.
        // Consequently, if err != nil, reply is always false
        let r = self.ll.RUnlock(CancellationToken::new(), args.clone()).await;
        self.makeResp(resp, r.err())
    }

    // ForceUnlockHandler - query expired lock status.
    pub async fn ForceUnlockHandler(&self, args: &mut dsync::LockArgs) -> (dsync::LockResp, Option<grid::RemoteErr>) {
        let resp = lockRPCForceUnlock.NewResponse();

        let r = self.ll.ForceUnlock(CancellationToken::new(), args.clone()).await;
        self.makeResp(resp, r.err())
    }
}

// Static lock handlers.
// All have the same signature.
pub static lockRPCForceUnlock: Lazy<grid::SingleHandler<dsync::LockArgs, dsync::LockResp>> = Lazy::new(|| newLockHandler(grid::HandlerLockForceUnlock));
pub static lockRPCRefresh: Lazy<grid::SingleHandler<dsync::LockArgs, dsync::LockResp>> = Lazy::new(|| newLockHandler(grid::HandlerLockRefresh));
pub static lockRPCLock: Lazy<grid::SingleHandler<dsync::LockArgs, dsync::LockResp>> = Lazy::new(|| newLockHandler(grid::HandlerLockLock));
pub static lockRPCUnlock: Lazy<grid::SingleHandler<dsync::LockArgs, dsync::LockResp>> = Lazy::new(|| newLockHandler(grid::HandlerLockUnlock));
pub static lockRPCRLock: Lazy<grid::SingleHandler<dsync::LockArgs, dsync::LockResp>> = Lazy::new(|| newLockHandler(grid::HandlerLockRLock));
pub static lockRPCRUnlock: Lazy<grid::SingleHandler<dsync::LockArgs, dsync::LockResp>> = Lazy::new(|| newLockHandler(grid::HandlerLockRUnlock));

pub fn newLockHandler(h: grid::HandlerID) -> grid::SingleHandler<dsync::LockArgs, dsync::LockResp> {
    grid::NewSingleHandler::<dsync::LockArgs, dsync::LockResp>(h, Arc::new(|| dsync::LockArgs::default()), Arc::new(|| dsync::LockResp::default()))
}

// registerLockRESTHandlers - register lock rest router.
pub fn registerLockRESTHandlers(gm: &grid::Manager) {
    let lockServer = Arc::new(lockRESTServer {
        ll: Arc::new(newLocker()),
    });

    // TODO(port): grid handlers are sync closures in the Rust grid port while the localLocker methods are async;
    // bridge with block_in_place + block_on for now.
    macro_rules! reg {
        ($h:expr, $m:ident) => {{
            let ls = lockServer.clone();
            logger::FatalIf(
                $h.Register(gm, Arc::new(move |args: &mut dsync::LockArgs| {
                    s3lite_rt::block_on(ls.$m(args))
                }), &[]).err().as_ref(),
                "unable to register handler",
                &[],
            );
        }};
    }
    reg!(lockRPCForceUnlock, ForceUnlockHandler);
    reg!(lockRPCRefresh, RefreshHandler);
    reg!(lockRPCLock, LockHandler);
    reg!(lockRPCUnlock, UnlockHandler);
    reg!(lockRPCRLock, RLockHandler);
    reg!(lockRPCRUnlock, RUnlockHandler);

    *globalLockServer.write() = Some(lockServer.ll.clone());

    spawn_supervised("lock maintenance", GlobalContext.to_token().clone(), || lockMaintenance(GlobalContext.to_token().clone()));
}

impl lockRESTServer {
    pub fn makeResp(&self, dst: dsync::LockResp, err: Option<Error>) -> (dsync::LockResp, Option<grid::RemoteErr>) {
        let mut dst = dsync::LockResp { Code: dsync::RespOK, ..Default::default() };
        match err {
            None => {}
            Some(err) => {
                let msg = err.to_string();
                if msg == LockError::NotInitialized.to_string() {
                    dst.Code = dsync::RespLockNotInitialized;
                } else if msg == LockError::Conflict.to_string() {
                    dst.Code = dsync::RespLockConflict;
                } else if msg == LockError::NotFound.to_string() {
                    dst.Code = dsync::RespLockNotFound;
                } else {
                    dst.Code = dsync::RespErr;
                    dst.Err = msg;
                }
            }
        }
        (dst, None)
    }
}

// Lock maintenance interval.
pub const lockMaintenanceInterval: Duration = Duration::from_secs(60);

// Lock validity duration
pub const lockValidityDuration: Duration = Duration::from_secs(60);

// lockMaintenance loops over all locks and discards locks
// that have not been refreshed for some time.
pub async fn lockMaintenance(ctx: CancellationToken) {
    if !globalIsDistErasure.load(std::sync::atomic::Ordering::SeqCst) {
        return;
    }

    // Initialize a new ticker with 1 minute between each ticks.
    let mut lkTimer = Box::pin(tokio::time::sleep(lockMaintenanceInterval));
    // Stop the timer upon returning.

    loop {
        // Verifies every minute for locks held more than 2 minutes.
        tokio::select! {
            _ = ctx.cancelled() => {
                return;
            }
            _ = &mut lkTimer => {
                globalLockServer.read().clone().unwrap().expireOldLocks(lockValidityDuration);

                // Reset the timer for next cycle.
                lkTimer.as_mut().reset(tokio::time::Instant::now() + lockMaintenanceInterval);
            }
        }
    }
}
