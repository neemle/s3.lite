use parking_lot::RwLock as PlRwLock;
use s3lite_bucket_rules::internal::event::{Event, TargetID, TargetIDSet, TargetLookup};
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use std::collections::HashMap;
use std::sync::Arc;
use s3lite_rt::supervisor::spawn_supervised;
use std::sync::atomic::{AtomicI64, Ordering};
use tokio_util::sync::CancellationToken;
use crate::internal::{logger, store};
use s3lite_ctx::Ctx;
use crate::internal::event::targetlist::constants::{LOG_SUBSYS, MAX_CONCURRENT_ASYNC_SEND};
use crate::internal::event::targetlist::target_list::TargetList;
use crate::internal::event::targetlist::async_event::AsyncEvent;

// Logs (once) a failure of the target `id`, tagged with its ID.
pub(super) fn log_target_error(id: &TargetID, err: &Error) {
    let req_info = logger::ReqInfo::default();
    req_info.append_tags("targetID", &id.string());
    // TODO(port): context.Background() dropped; SetReqInfo(ctx, reqInfo)
    logger::log_once_if(&logger::set_req_info(&s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT, req_info), LOG_SUBSYS, err, &id.string(), &[]);
}

// One send worker: takes events off the queue and sends them until the list is cancelled.
pub(super) async fn run_send_worker(list: Arc<TargetList>) {
    while let Some(av) = next_async_event(&list).await {
        s3lite_rt::blocking(|| list.send_sync(av.ev, av.target_set));
    }
}

// The next queued event; None once the list is cancelled or the queue closed.
async fn next_async_event(list: &TargetList) -> Option<AsyncEvent> {
    let mut receiver = list.queue_rx.lock().await;
    tokio::select! {
        av = receiver.recv() => av,
        _ = list.ctx.cancelled() => None,
    }
}

// NewTargetList - creates TargetList.
pub fn new_target_list(ctx: &Ctx) -> Arc<TargetList> {
        let ctx: tokio_util::sync::CancellationToken = ctx.to_token();
    let (sender, receiver) = tokio::sync::mpsc::channel::<AsyncEvent>(MAX_CONCURRENT_ASYNC_SEND);
    
    Arc::new(TargetList {
        current_send_calls: AtomicI64::new(0),
        total_events: AtomicI64::new(0),
        events_skipped: AtomicI64::new(0),
        events_errors_total: AtomicI64::new(0),
        targets: PlRwLock::new(HashMap::new()),
        queue: sender,
        queue_rx: Arc::new(tokio::sync::Mutex::new(receiver)),
        ctx: ctx,
        stat_lock: PlRwLock::new(()),
        target_stats: PlRwLock::new(HashMap::new()),
        start_once: std::sync::Once::new(),
    })
}
