//! Items lowered out of `cmd/shared_lock` so that the crates form a DAG (services split, phase A).

use s3lite_ports::ports::object::ObjectLayer;
use std::sync::Arc;
use s3lite_kernel::domain::kernel::dynamic_timeouts::DynamicTimeout;
use s3lite_types::reloc::locking::LockContext;
use s3lite_rt::supervisor::spawn_supervised;
use tokio::sync::mpsc;
use s3lite_ctx::Ctx;

pub struct SharedLock {
    // chan LockContext (Go unbuffered channel): sender half + receiver half
    pub lock_context: mpsc::Sender<LockContext>,
    pub lock_context_rx: Arc<tokio::sync::Mutex<mpsc::Receiver<LockContext>>>,
    // how long a try to take the leader lock may wait
    pub timeout: Arc<DynamicTimeout>,
}

impl SharedLock {
    pub(crate) async fn background_routine(&self, ctx: Ctx, obj_api: Arc<dyn ObjectLayer>, lock_name: String) {
        loop {
            // Once the context is done the lock cannot be taken again: do not ask for it without end.
            if ctx.is_cancelled() {
                return;
            }
            let locker = obj_api.new_ns_lock(obj_api.sys_dirs().meta(), &[lock_name.as_str()]);
            let Ok(lkctx) = locker.get_lock(&ctx, &self.timeout).await else { continue };

            // keepLock:
            loop {
                tokio::select! {
                    _ = ctx.cancelled() => {
                        return;
                    }
                    _ = lkctx.context().cancelled() => {
                        // The context of the lock is canceled, this can happen
                        // if one lock lost quorum due to cluster instability
                        // in that case, try to lock again.
                        break; // break keepLock
                    }
                    _ = self.lock_context.send(lkctx.clone()) => {
                        // Send the lock context to anyone asking for it
                    }
                }
            }
        }
    }
}

pub(crate) fn merge_context(ctx1: &Ctx, ctx2: &Ctx) -> Ctx {
    let ctx = Ctx::background().child();
    let cancel = ctx.clone();
    {
        let ctx1 = ctx1.clone();
        let ctx2 = ctx2.clone();
        let ctx = ctx.clone();
        tokio::spawn(async move {
            tokio::select! {
                _ = ctx1.cancelled() => {}
                _ = ctx2.cancelled() => {}
                // The lock acquirer decides to cancel, exit this goroutine
                _ = ctx.cancelled() => {}
            }

            cancel.cancel();
        });
    }
    ctx
}

impl SharedLock {
    pub(crate) async fn get_lock(&self, ctx: &Ctx) -> Ctx {
        let l = self.lock_context_rx.lock().await.recv().await.unwrap();
        merge_context(&l.context(), ctx)
    }
}

pub(crate) fn new_shared_lock(ctx: Ctx, obj_api: Arc<dyn ObjectLayer>, lock_name: String, timeout: Arc<DynamicTimeout>) -> Arc<SharedLock> {
    let (sender, receiver) = mpsc::channel::<LockContext>(1);
    let l = Arc::new(SharedLock {
        lock_context: sender,
        lock_context_rx: Arc::new(tokio::sync::Mutex::new(receiver)),
        timeout,
    });
    {
        let l = l.clone();
        spawn_supervised("shared lock", ctx.to_token(), move || {
            let (l, ctx, obj_api, lock_name) = (l.clone(), ctx.clone(), obj_api.clone(), lock_name.clone());
            async move { l.background_routine(ctx, obj_api, lock_name).await }
        });
    }

    l
}
