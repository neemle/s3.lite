use crate::internal::logger::target::loggertypes as types;
use crate::pkg::net as xnet;
use s3lite_logger::internal::store::Store;
use s3lite_ctx::Ctx;
use anyhow::anyhow;
use bytes::Bytes;
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};
use std::path::Path;
use std::sync::atomic::{AtomicI32, AtomicI64, Ordering};
use crossbeam_channel::{Receiver, Sender, bounded};
use serde_json::Value;
use tokio_util::sync::CancellationToken;
use crate::internal::{logger, once, store};
use crate::domain::kernel::roundtrip::{DEFAULT_TRANSPORT, RoundTripper};
use tokio_util::task::TaskTracker;
use crate::internal::logger::target::stored::existing_only;
use crate::internal::logger::target::http::http::queue_worker::QueueWorker;
use crate::internal::logger::target::http::http::constants::{LOG_CH_BUFFERS, LOG_CH_LOCK, STATUS_CLOSED};
use crate::internal::logger::target::http::http::log_chan::LogChan;
use crate::internal::logger::target::http::http::payload::Payload;
use crate::internal::logger::target::http::http::block_batch::{batch_count, block_on};
use crate::internal::logger::target::http::http::target::Target;

impl Target {
// Blocking worker (Go goroutine); run it via spawn_blocking.
    pub fn start_queue_processor(self: &Arc<Self>, ctx: CancellationToken, main_worker: bool) {
        // h.logChMu.RLock() ... h.logCh == nil
        let Some(log_rx) = self.log_ch.read().as_ref().map(|(_, receiver)| receiver.clone()) else { return };

        self.workers.fetch_add(1, Ordering::SeqCst);

        let _tracked = self.tracker.token();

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
                batch_count(&key.name).and_then(|count| {
                    let payload = Payload { bytes: &event_data, count, content_type: &self.payload_type };
                    block_on(self.send(CancellationToken::new(), &payload, self.http_timeout))
                        // Delete the event from store.
                        .and_then(|()| state.delete_key(&key))
                })
            })
        })
    }

// Send the log message 'entry' to the http target.
    // Messages are queued in the disk if the store is enabled
    // If Cancel has been called the message is ignored.
    pub fn deliver_entry(&self, ctx: CancellationToken, entry: Value) -> Result<()> {
        if self.status.load(Ordering::SeqCst) == STATUS_CLOSED {
            let mt = self.migrate_target.lock().clone();
            if let Some(mt) = mt {
                return mt.deliver_entry(ctx, entry);
            }
            return Ok(());
        }

        // the channel is gone once Cancel ran (an entry that raced it is dropped)
        self.log_ch.read().as_ref().map_or(Ok(()), |(sender, _)| match sender.try_send(entry) {
            Ok(()) => {
                self.total_messages.fetch_add(1, Ordering::SeqCst);
                Ok(())
            }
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

// Cancel - cancels the target.
    // All queued messages are flushed and the function returns afterwards.
    // All messages sent to the target after this function has been called will be dropped.
    pub fn cancel(&self) {
        self.status.store(STATUS_CLOSED, Ordering::SeqCst);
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
