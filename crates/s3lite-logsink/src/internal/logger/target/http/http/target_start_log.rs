use anyhow::anyhow;
use crate::prelude::{Error, Result};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use crossbeam_channel::Receiver;
use serde_json::Value;
use tokio_util::sync::CancellationToken;
use tokio_util::task::task_tracker::TaskTrackerToken;
use crate::internal::store;
use crate::internal::logger::target::stored::existing_only;
use crate::internal::logger::target::http::http::queue_worker::QueueWorker;
use crate::internal::logger::target::http::http::constants::{LOG_CH_BUFFERS, LOG_CH_LOCK, STATUS_CLOSED};
use crate::internal::logger::target::http::http::LogChan;
use crate::internal::logger::target::http::http::Payload;
use crate::internal::logger::target::http::http::block_batch::{batch_count, block_on};
use crate::internal::logger::target::http::http::Target;

impl Target {
    pub(super) fn spawn_queue_processor(self: &Arc<Self>, ctx: CancellationToken, main_worker: bool) {
        // Track before scheduling so cancellation waits for workers queued in the blocking pool.
        let worker = self.track_queue_processor();
        let target = self.clone();
        tokio::task::spawn_blocking(move || target.run_queue_processor(ctx, main_worker, worker));
    }

    // Run a queue worker on the current blocking thread.
    pub fn start_queue_processor(self: &Arc<Self>, ctx: CancellationToken, main_worker: bool) {
        self.run_queue_processor(ctx, main_worker, self.track_queue_processor());
    }

    fn track_queue_processor(&self) -> Option<(Receiver<Value>, TaskTrackerToken)> {
        let log_ch = self.log_ch.read();
        if self.status.load(Ordering::SeqCst) == STATUS_CLOSED {
            return None;
        }
        log_ch.as_ref().map(|(_, receiver)| (receiver.clone(), self.tracker.token()))
    }

    fn run_queue_processor(
        self: &Arc<Self>,
        ctx: CancellationToken,
        main_worker: bool,
        worker: Option<(Receiver<Value>, TaskTrackerToken)>,
    ) {
        let Some((log_rx, _tracked)) = worker else { return };
        self.workers.fetch_add(1, Ordering::SeqCst);
        let mut worker = QueueWorker::new(self, ctx, main_worker, log_rx);
        worker.run();
        // defer func() { ... }()
        worker.hand_over_pending();

        self.workers.fetch_add(-1, Ordering::SeqCst);
    }

pub(super) fn log_once_if(&self, ctx: CancellationToken, err: Error, id: &str) {
        if let Some(f) = &self.config.log_once_if {
            f(ctx, &err, id);
        }
    }

// SendFromStore - reads the log from store and sends it to webhook.
    pub fn send_from_store(&self, key: store::Key) -> Result<()> {
        let state = self.store.read().clone().unwrap();
        existing_only(state.get_raw(&key)).and_then(|stored| {
            stored.map_or(Ok(()), |event_data| {
                // The queue store parses the batch size out of the filename into item_count.
                let count = if key.item_count > 1 {
                    key.item_count as isize
                } else {
                    batch_count(&key.name)?
                };
                let payload = Payload { bytes: &event_data, count, content_type: &self.payload_type };
                block_on(self.send(CancellationToken::new(), &payload, self.http_timeout))
                    // Delete the event from store.
                    .and_then(|()| state.delete_key(&key))
            })
        })
    }

// Send the log message 'entry' to the http target.
    // Messages are queued in the disk if the store is enabled
    // If Cancel has been called the message is ignored.
    pub fn deliver_entry(&self, ctx: CancellationToken, entry: Value) -> Result<()> {
        let log_ch = self.log_ch.read();
        if self.status.load(Ordering::SeqCst) == STATUS_CLOSED {
            drop(log_ch);
            let mt = self.migrate_target.lock().clone();
            if let Some(mt) = mt {
                return mt.deliver_entry(ctx, entry);
            }
            return Ok(());
        }

        log_ch.as_ref().map_or(Ok(()), |(sender, _)| match sender.try_send(entry) {
            // The worker counts accepted entries when it takes them from the queue.
            Ok(()) => Ok(()),
            Err(_) => {
                if ctx.is_cancelled() {
                    // return error only for context timedout.
                    // TODO(port): CancellationToken cannot tell DeadlineExceeded from Canceled
                    return Ok(());
                }
                self.total_messages.fetch_add(1, Ordering::SeqCst);
                self.failed_messages.fetch_add(1, Ordering::SeqCst);
                Err(anyhow!("log buffer full"))
            }
        })
    }

    // Cancel waits for workers to flush queued messages or hand them to the replacement.
    // New messages go to the replacement if one was assigned.
    pub fn cancel(&self) {
        {
            let _log_ch = self.log_ch.write();
            self.status.store(STATUS_CLOSED, Ordering::SeqCst);
        }
        if let Some(cancel) = self.store_ctx_cancel.lock().as_ref() {
            cancel.cancel();
        }

        // Wait for messages to be sent...
        s3lite_rt::close_and_wait(&self.tracker);

        // Set logch to nil and close it.
        // This will block all Send operations,
        // and finish the existing ones.
        // All future ones will be discarded.
        let mut log_ch = self.log_ch.write();
        self.hand_queued_to_migrate_buffer(&log_ch);
        // xioutil.SafeClose(h.logCh); h.logCh = nil
        *log_ch = None;
    }

// Hand entries that no worker drained to the replacement, for example
    // when the queue store never opened and no worker was started.
    pub(super) fn hand_queued_to_migrate_buffer(&self, log_ch: &Option<LogChan>) {
        let _l = LOG_CH_LOCK.lock();
        let migrate_buffer = LOG_CH_BUFFERS.lock().get(&self.name()).cloned();
        let (Some(migrate_buffer), Some((_, receiver))) = (migrate_buffer, log_ch) else { return };
        while let Ok(value) = receiver.try_recv() {
            if migrate_buffer.0.try_send(value).is_err() {
                break;
            }
        }
    }
}

#[cfg(test)]
#[path = "target_start_log_tests.rs"]
mod tests;
