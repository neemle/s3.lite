//! Deadline timers: a task on the current tokio runtime, or a plain thread where no runtime exists
//! (static initializers). `Ctx::err` also checks the deadline lazily, so a late timer is never observable.

use crate::{Ctx, CtxError};
use std::time::Duration;
use tokio::time::Instant;

const THREAD_STEP: Duration = Duration::from_millis(50);

pub(crate) fn arm(ctx: &Ctx, at: Instant) {
    let ctx = ctx.clone();
    match tokio::runtime::Handle::try_current() {
        Ok(rt) => {
            rt.spawn(async move {
                if tokio::time::timeout_at(at, ctx.cancelled()).await.is_err() {
                    ctx.finish(CtxError::DeadlineExceeded, None);
                }
            });
        }
        Err(_) => spawn_thread(ctx, at),
    }
}

fn spawn_thread(ctx: Ctx, at: Instant) {
    let name = "ctx-deadline".to_string();
    // A failed spawn only loses the eager wake-up: `Ctx::err` still reports the deadline when it is asked.
    let _ = std::thread::Builder::new()
        .name(name)
        .spawn(move || poll_until(&ctx, at));
}

pub(crate) fn poll_until(ctx: &Ctx, at: Instant) {
    loop {
        if ctx.token().is_cancelled() {
            return;
        }
        let now = Instant::now();
        if now >= at {
            ctx.finish(CtxError::DeadlineExceeded, None);
            return;
        }
        std::thread::sleep(THREAD_STEP.min(at - now));
    }
}
