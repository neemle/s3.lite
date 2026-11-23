// The queue worker of one http target: it collects log entries into a batch and sends it, retrying failed sends.
use anyhow::anyhow;
use crate::internal::logger::target::http::http::part_01_log_chan::{
    LOG_CH_BUFFERS, LOG_CH_LOCK, LogChan, Payload, Target, block_on,
};
use crate::internal::logger::target::http::http::part_03_create_or_adjust_global_buffer::new;
use crate::prelude::Result;
use std::sync::Arc;
use std::time::Duration;
use base64::Engine as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use crossbeam_channel::{Receiver, bounded, select, tick};
use serde_json::Value;
use std::sync::atomic::Ordering;
use std::time::Instant;
use tokio_util::sync::CancellationToken;

// What woke the worker up.
enum Event {
    Tick,
    Poll,
    Entry(Value),
}

// What the worker does after one round of collecting.
enum Step {
    Exit,
    Wait,
    Flush,
}

pub(super) struct QueueWorker<'a> {
    target: &'a Arc<Target>,
    ctx: CancellationToken,
    main_worker: bool,
    name: String,
    is_dir_queue: bool,
    log_rx: Receiver<Value>,
    global_buffer: LogChan,
    ticker: Receiver<Instant>,
    // wakes up the select so ctx.Done() is observed
    ctx_poll: Receiver<Instant>,
    entries: Vec<Value>,
    buf: Vec<u8>,
    count: isize,
    last_batch_process: Instant,
}

impl<'a> QueueWorker<'a> {
    pub(super) fn new(target: &'a Arc<Target>, ctx: CancellationToken, main_worker: bool, log_rx: Receiver<Value>) -> Self {
        let name = target.name();
        // globalBuffer is always created or adjusted before the worker is launched.
        // The first target of a name has no global buffer (only a re-configuration creates one, see
        // CreateOrAdjustGlobalBuffer): Go then selects on a nil channel, which never fires. A channel that is never
        // written to (its sender stays alive here) does the same.
        let never_written: LogChan = bounded(0);
        let global_buffer: LogChan = {
            let _l = LOG_CH_LOCK.lock();
            LOG_CH_BUFFERS.lock().get(&name).cloned().unwrap_or(never_written)
        };
        Self {
            target,
            ctx,
            main_worker,
            name,
            is_dir_queue: target.config.queue_dir != "",
            log_rx,
            global_buffer,
            ticker: tick(Duration::from_secs(1)),
            ctx_poll: tick(Duration::from_millis(100)),
            entries: Vec::new(),
            buf: Vec::new(),
            count: 0,
            last_batch_process: Instant::now(),
        }
    }

    // run collects and sends batches until the context is cancelled, the queue is closed or an idle helper retires.
    pub(super) fn run(&mut self) {
        loop {
            let step = if self.count < self.target.batch_size { self.collect() } else { Step::Flush };
            match step {
                Step::Exit => return,
                Step::Wait => continue,
                Step::Flush => {}
            }
            // if we have reached the count send at once
            // or we have crossed last second before batch was sent, send at once
            self.last_batch_process = Instant::now();
            if !self.send_with_retries() {
                return;
            }
            self.reset_batch();
            if self.should_retire() {
                return;
            }
        }
    }

    // handOverPending hands what the worker still holds to the current global buffer, which a new target may have
    // replaced meanwhile; the main worker also drains the queue itself.
    pub(super) fn hand_over_pending(self) {
        let current: Option<LogChan> = {
            let _l = LOG_CH_LOCK.lock();
            LOG_CH_BUFFERS.lock().get(&self.name).cloned()
        };
        let Some(current) = current else { return };
        for entry in self.entries {
            let _ = current.0.try_send(entry);
        }
        if self.main_worker {
            while let Ok(entry) = self.log_rx.try_recv() {
                let _ = current.0.send(entry);
            }
        }
    }

    fn await_event(&self) -> Event {
        select! {
            recv(self.ticker) -> _ => Event::Tick,
            // Both channels keep a sender alive (the worker holds one of the global buffer, the target one of its queue until
            // the workers are gone), so a receive error does not happen; it would only make the worker look at its context.
            recv(self.global_buffer.1) -> received => received.map_or(Event::Poll, Event::Entry),
            recv(self.log_rx) -> received => received.map_or(Event::Poll, Event::Entry),
            recv(self.ctx_poll) -> _ => Event::Poll,
        }
    }

    fn collect(&mut self) -> Step {
        match self.await_event() {
            Event::Poll => return if self.ctx.is_cancelled() { Step::Exit } else { Step::Wait },
            Event::Entry(entry) => self.accept(entry),
            Event::Tick => {}
        }
        if self.must_keep_collecting() { Step::Wait } else { Step::Flush }
    }

    // accept adds one entry to the batch (the JSON text of a value always encodes).
    fn accept(&mut self, entry: Value) {
        self.target.total_messages.fetch_add(1, Ordering::SeqCst);
        if self.is_dir_queue {
            self.entries.push(entry);
        } else {
            self.buf.extend_from_slice(entry.to_string().as_bytes());
            self.buf.push(b'\n');
        }
        self.count += 1;
    }

    // mustKeepCollecting: something is in the log queue (process it first, even if we tickered first), or no event
    // has been received yet (still wait on it), or batching has to wait at least a second before sending, even if
    // there is nothing in the queue.
    fn must_keep_collecting(&self) -> bool {
        !self.log_rx.is_empty()
            || !self.global_buffer.1.is_empty()
            || self.count == 0
            || (self.target.batch_size > 1 && self.last_batch_process.elapsed() < Duration::from_secs(1))
    }

    // sendWithRetries sends the batch; false when the context was cancelled meanwhile.
    fn send_with_retries(&self) -> bool {
        let config = &self.target.config;
        let retry_intvl = if config.retry_intvl.is_zero() { Duration::from_secs(3) } else { config.retry_intvl };
        let mut retries: isize = 0;
        loop {
            self.maybe_spawn_worker();
            let Err(error) = self.send_batch() else { return true };
            // errors.Is(err, context.Canceled)
            if self.ctx.is_cancelled() {
                return false;
            }
            self.target.log_once_if(
                CancellationToken::new(),
                anyhow!("unable to send audit/log entry(s) to '{}' err '{error}': {}", self.name, self.count),
                &self.name,
            );
            std::thread::sleep(retry_intvl);
            if config.max_retry == 0 {
                continue;
            }
            retries += 1;
            if retries > config.max_retry {
                return true;
            }
        }
    }

    fn send_batch(&self) -> Result<()> {
        if self.is_dir_queue {
            let state = self.target.store.read().clone().unwrap();
            return state.put_multiple(self.entries.clone()).map(|_| ());
        }
        let payload = Payload { bytes: &self.buf, count: self.count, content_type: &self.target.payload_type };
        block_on(self.target.send(self.ctx.clone(), &payload, self.target.http_timeout))
    }

    // If the channel reaches above half capacity the main worker spawns more workers. The workers spawned from
    // it exit once the channel drops below half capacity and when it's been at least 30 seconds since we launched
    // a new worker.
    fn maybe_spawn_worker(&self) {
        let target = self.target;
        // (the conditions are cheap and read together)
        let queue_is_busy = self.main_worker & (self.log_rx.len() > self.half_capacity());
        let room_for_one_more = (target.workers.load(Ordering::SeqCst) < target.max_workers) & (target.last_started.lock().elapsed().as_millis() > 10);
        if queue_is_busy & room_for_one_more {
            *target.last_started.lock() = Instant::now();
            let (me, context) = (target.clone(), self.ctx.clone());
            tokio::task::spawn_blocking(move || me.start_queue_processor(context, false));
        }
    }

    fn reset_batch(&mut self) {
        self.entries = Vec::new();
        self.count = 0;
        if !self.is_dir_queue {
            self.buf.clear();
        }
    }

    // A spare worker retires once the queue is below half capacity and no worker was started for a while (30 seconds unless
    // the configuration says otherwise).
    fn should_retire(&self) -> bool {
        let configured = self.target.config.idle_worker_lifetime;
        let lifetime = if configured.is_zero() { Duration::from_secs(30) } else { configured };
        !self.main_worker & (self.log_rx.len() < self.half_capacity()) & (self.target.last_started.lock().elapsed() > lifetime)
    }

    fn half_capacity(&self) -> usize {
        self.log_rx.capacity().unwrap_or(0) / 2
    }
}
