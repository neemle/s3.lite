use crate::prelude::*;
use crate::*;
use s3lite_ports::ports::locking::RWLocker;
use rand::RngExt;
use s3lite_ctx::Ctx;
use crate::erasure_server_pool_locks::erasure_server_pool_locks_functions::{context_error, ctx_with_timeout, release_held};
use crate::erasure_server_pool_locks::ns_lock_request::NsLockRequest;
use crate::erasure_server_pool_locks::constants::{NS_LOCK_RETRY_WAIT, NS_LOCK_TRY_TIMEOUT};
use crate::erasure_server_pool_locks::held::Held;
use crate::erasure_server_pool_locks::ns_lock_attempt::NsLockAttempt;
use crate::erasure_server_pool_locks::attempt_failure::AttemptFailure;

// NsLockAcquisition takes the locks of one getNSLocks call.
pub struct NsLockAcquisition<'a, 'b> {
    pub(super) ctx: &'a Ctx,
    pub(super) locks: &'a [NsLockRequest<'b>],
    pub(super) timeout: &'a DynamicTimeout,
    pub(super) start: std::time::Instant,
    pub(super) deadline: std::time::Instant,
}

impl NsLockAcquisition<'_, '_> {
pub(super) async fn run(&self) -> Result<(LockContext, Box<dyn FnOnce() + Send>)> {
        loop {
            match self.attempt().await {
                Ok(attempt) => return Ok(self.granted(attempt)),
                Err(failure) => self.recover(failure).await?,
            }
        }
    }

fn remaining(&self) -> Duration {
        self.deadline.saturating_duration_since(std::time::Instant::now())
    }

// Fail as a single lock does: a canceled request with its own error,
    // anything else as a timeout.
    fn failed(&self) -> Error {
        if let Some(err) = context_error(self.ctx)
            && s3lite_ctx::is_canceled(&err)
        {
            return err;
        }
        Error::from(OperationTimedOut {})
    }

fn granted(&self, attempt: NsLockAttempt) -> (LockContext, Box<dyn FnOnce() + Send>) {
        self.timeout.log_success(self.start.elapsed());
        if attempt.held.is_empty() {
            return (LockContext { ctx: self.ctx.clone(), cancel: Some(Arc::new(|| {})) }, Box::new(|| {}));
        }
        (LockContext { ctx: attempt.lock_ctx, cancel: Some(Arc::new(|| {})) }, Box::new(move || release_held(attempt.held)))
    }

// Takes every lock in their order, each in the context of the one before.
    async fn attempt(&self) -> std::result::Result<NsLockAttempt, AttemptFailure> {
        let mut held: Vec<Held> = Vec::with_capacity(self.locks.len());
        let mut lock_ctx = self.ctx.clone();
        for (position, request) in self.locks.iter().enumerate() {
            let mut wait = self.remaining();
            if !held.is_empty() || !request.atomic {
                wait = std::cmp::min(wait, NS_LOCK_TRY_TIMEOUT);
            }
            if wait.is_zero() {
                release_held(held);
                return Err(AttemptFailure { err: Error::from(OperationTimedOut {}), blocked: None });
            }
            match self.take(request, &lock_ctx, wait).await {
                Ok((lock, lkctx)) => {
                    lock_ctx = lkctx.context();
                    held.push(Held { lock, write: request.write, lkctx });
                }
                Err(err) => {
                    let blocked = (!held.is_empty() && request.atomic && s3lite_errkit::find::<_, OperationTimedOut>(&err).is_some()).then_some(position);
                    release_held(held);
                    return Err(AttemptFailure { err, blocked });
                }
            }
        }
        Ok(NsLockAttempt { held, lock_ctx })
    }

pub(super) async fn take(&self, request: &NsLockRequest<'_>, lock_ctx: &Ctx, wait: Duration) -> Result<(Arc<dyn RWLocker>, LockContext)> {
        let lock = (request.new_lock)();
        let try_timeout = new_dynamic_timeout(wait, wait);
        // The local backend waits up to the timeout for each name: bound
        // the whole attempt by its context instead.
        let (attempt_ctx, cancel) = if request.atomic {
            (lock_ctx.clone(), None)
        } else {
            let (bounded, cancel) = ctx_with_timeout(lock_ctx, wait);
            (bounded, Some(cancel))
        };
        let result = request.lock(&lock, &attempt_ctx, &try_timeout).await;
        if let Some(cancel) = cancel {
            cancel();
        }
        let mut lkctx = result?;
        if !request.atomic {
            lkctx.ctx = lock_ctx.clone();
        }
        Ok((lock, lkctx))
    }

// Ends the acquisition with the error of a final failure, otherwise prepares the next attempt.
    async fn recover(&self, failure: AttemptFailure) -> Result<()> {
        let AttemptFailure { err, blocked } = failure;
        // A lost lease cancels the context of a later wait; only the
        // request's own context ends the attempts.
        if context_error(self.ctx).is_some() || (s3lite_errkit::find::<_, OperationTimedOut>(&err).is_none() && !s3lite_ctx::is_canceled(&err)) {
            return Err(err);
        }
        if let Some(blocked) = blocked {
            self.wait_alone(&self.locks[blocked]).await?;
        }
        self.pause().await
    }

// Wait for the lock that timed out alone, holding nothing, with
    // a fresh instance, and release it once it is free: the next
    // attempt takes every lock again in their order.
    async fn wait_alone(&self, request: &NsLockRequest<'_>) -> Result<()> {
        let wait = self.remaining();
        if wait.is_zero() {
            self.timeout.log_failure();
            return Err(Error::from(OperationTimedOut {}));
        }
        let lock = (request.new_lock)();
        let try_timeout = new_dynamic_timeout(wait, wait);
        match request.lock(&lock, self.ctx, &try_timeout).await {
            Ok(lkctx) => {
                if request.write {
                    lock.unlock_exclusive(lkctx);
                } else {
                    lock.r_unlock(lkctx);
                }
                Ok(())
            }
            Err(err) => {
                if context_error(self.ctx).is_some() {
                    return Err(self.failed());
                }
                if s3lite_errkit::find::<_, OperationTimedOut>(&err).is_some() {
                    self.timeout.log_failure();
                }
                Err(err)
            }
        }
    }

async fn pause(&self) -> Result<()> {
        let pause = Duration::from_nanos(rand::rng().random_range(0..NS_LOCK_RETRY_WAIT.as_nanos() as u64)) + Duration::from_millis(1);
        if self.remaining() <= pause {
            self.timeout.log_failure();
            return Err(Error::from(OperationTimedOut {}));
        }
        tokio::select! {
            _ = self.ctx.cancelled() => Err(self.failed()),
            _ = tokio::time::sleep(pause) => Ok(()),
        }
    }
}
