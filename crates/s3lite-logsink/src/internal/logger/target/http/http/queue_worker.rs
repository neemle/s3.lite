// The queue worker of one http target: it collects log entries into a batch and sends it, retrying failed sends.
use super::super::*;
use super::*;
use crate::prelude::*;
use crossbeam_channel::{Receiver, bounded, select, tick};
use serde_json::Value;
use std::sync::atomic::Ordering;
use std::time::Instant;
use tokio_util::sync::CancellationToken;

// What woke the worker up.
enum Event {
    Tick,
    Poll,
    Idle,
    Closed,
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
    mainWorker: bool,
    name: String,
    isDirQueue: bool,
    logRx: Receiver<Value>,
    globalBuffer: LogChan,
    ticker: Receiver<Instant>,
    // wakes up the select so ctx.Done() is observed
    ctxPoll: Receiver<Instant>,
    entries: Vec<Value>,
    buf: Vec<u8>,
    count: isize,
    lastBatchProcess: Instant,
}

impl<'a> QueueWorker<'a> {
    pub(super) fn new(target: &'a Arc<Target>, ctx: CancellationToken, mainWorker: bool, logRx: Receiver<Value>) -> Self {
        let name = target.Name();
        // globalBuffer is always created or adjusted before the worker is launched.
        // The first target of a name has no global buffer (only a re-configuration creates one, see
        // CreateOrAdjustGlobalBuffer): Go then selects on a nil channel, which never fires. A channel that is never
        // written to (its sender stays alive here) does the same.
        let neverWritten: LogChan = bounded(0);
        let globalBuffer: LogChan = {
            let _l = logChLock.lock();
            logChBuffers.lock().get(&name).cloned().unwrap_or(neverWritten)
        };
        Self {
            target,
            ctx,
            mainWorker,
            name,
            isDirQueue: target.config.QueueDir != "",
            logRx,
            globalBuffer,
            ticker: tick(Duration::from_secs(1)),
            ctxPoll: tick(Duration::from_millis(100)),
            entries: Vec::new(),
            buf: Vec::new(),
            count: 0,
            lastBatchProcess: Instant::now(),
        }
    }

    // run collects and sends batches until the context is cancelled, the queue is closed or an idle helper retires.
    pub(super) fn run(&mut self) {
        loop {
            let step = if self.count < self.target.batchSize { self.collect() } else { Step::Flush };
            match step {
                Step::Exit => return,
                Step::Wait => continue,
                Step::Flush => {}
            }
            // if we have reached the count send at once
            // or we have crossed last second before batch was sent, send at once
            self.lastBatchProcess = Instant::now();
            if !self.sendWithRetries() {
                return;
            }
            self.resetBatch();
            if self.shouldRetire() {
                return;
            }
        }
    }

    // handOverPending hands what the worker still holds to the current global buffer, which a new target may have
    // replaced meanwhile; the main worker also drains the queue itself.
    pub(super) fn handOverPending(self) {
        let current: Option<LogChan> = {
            let _l = logChLock.lock();
            logChBuffers.lock().get(&self.name).cloned()
        };
        let Some(current) = current else { return };
        for v in self.entries {
            let _ = current.0.try_send(v);
        }
        if self.mainWorker {
            while let Ok(v) = self.logRx.try_recv() {
                let _ = current.0.send(v);
            }
        }
    }

    fn awaitEvent(&self) -> Event {
        select! {
            recv(self.ticker) -> _ => Event::Tick,
            recv(self.globalBuffer.1) -> v => v.map_or(Event::Idle, Event::Entry),
            recv(self.logRx) -> v => v.map_or(Event::Closed, Event::Entry),
            recv(self.ctxPoll) -> _ => Event::Poll,
        }
    }

    fn collect(&mut self) -> Step {
        match self.awaitEvent() {
            Event::Closed => return Step::Exit,
            Event::Poll => return if self.ctx.is_cancelled() { Step::Exit } else { Step::Wait },
            Event::Idle => return Step::Wait,
            Event::Entry(entry) => {
                if !self.accept(entry) {
                    return Step::Wait;
                }
            }
            Event::Tick => {}
        }
        if self.mustKeepCollecting() { Step::Wait } else { Step::Flush }
    }

    // accept adds one entry to the batch; false when it could not be encoded and was dropped.
    fn accept(&mut self, entry: Value) -> bool {
        self.target.totalMessages.fetch_add(1, Ordering::SeqCst);
        if self.isDirQueue {
            self.entries.push(entry);
        } else if !self.appendEncoded(&entry) {
            return false;
        }
        self.count += 1;
        true
    }

    fn appendEncoded(&mut self, entry: &Value) -> bool {
        match serde_json::to_vec(entry) {
            Ok(mut b) => {
                b.push(b'\n');
                self.buf.extend_from_slice(&b);
                true
            }
            Err(err) => {
                self.target.logOnceIf(
                    self.ctx.clone(),
                    anyhow!("unable to encode webhook log entry, err  '{err}' entry: {entry}\n"),
                    &self.name,
                );
                self.target.failedMessages.fetch_add(1, Ordering::SeqCst);
                false
            }
        }
    }

    // mustKeepCollecting: something is in the log queue (process it first, even if we tickered first), or no event
    // has been received yet (still wait on it), or batching has to wait at least a second before sending, even if
    // there is nothing in the queue.
    fn mustKeepCollecting(&self) -> bool {
        !self.logRx.is_empty()
            || !self.globalBuffer.1.is_empty()
            || self.count == 0
            || (self.target.batchSize > 1 && self.lastBatchProcess.elapsed() < Duration::from_secs(1))
    }

    // sendWithRetries sends the batch; false when the context was cancelled meanwhile.
    fn sendWithRetries(&self) -> bool {
        let config = &self.target.config;
        let retryIntvl = if config.RetryIntvl.is_zero() { Duration::from_secs(3) } else { config.RetryIntvl };
        let mut retries: isize = 0;
        loop {
            self.maybeSpawnWorker();
            let Err(err) = self.sendBatch() else { return true };
            // errors.Is(err, context.Canceled)
            if self.ctx.is_cancelled() {
                return false;
            }
            self.target.logOnceIf(
                CancellationToken::new(),
                anyhow!("unable to send audit/log entry(s) to '{}' err '{err}': {}", self.name, self.count),
                &self.name,
            );
            std::thread::sleep(retryIntvl);
            if config.MaxRetry == 0 {
                continue;
            }
            retries += 1;
            if retries > config.MaxRetry {
                return true;
            }
        }
    }

    fn sendBatch(&self) -> Result<()> {
        if self.isDirQueue {
            let st = self.target.store.read().clone().unwrap();
            return st.PutMultiple(self.entries.clone()).map(|_| ());
        }
        let payload = Payload { bytes: &self.buf, count: self.count, contentType: &self.target.payloadType };
        block_on(self.target.send(self.ctx.clone(), &payload, self.target.httpTimeout))
    }

    // If the channel reaches above half capacity the main worker spawns more workers. The workers spawned from
    // it exit once the channel drops below half capacity and when it's been at least 30 seconds since we launched
    // a new worker.
    fn maybeSpawnWorker(&self) {
        if !self.mainWorker || self.logRx.len() <= self.halfCapacity() {
            return;
        }
        let target = self.target;
        if target.workers.load(Ordering::SeqCst) < target.maxWorkers
            && target.lastStarted.lock().elapsed().as_millis() > 10
        {
            *target.lastStarted.lock() = Instant::now();
            let (me, c) = (target.clone(), self.ctx.clone());
            tokio::task::spawn_blocking(move || me.startQueueProcessor(c, false));
        }
    }

    fn resetBatch(&mut self) {
        self.entries = Vec::new();
        self.count = 0;
        if !self.isDirQueue {
            self.buf.clear();
        }
    }

    fn shouldRetire(&self) -> bool {
        !self.mainWorker
            && self.logRx.len() < self.halfCapacity()
            && self.target.lastStarted.lock().elapsed().as_secs_f64() > 30.0
    }

    fn halfCapacity(&self) -> usize {
        self.logRx.capacity().unwrap_or(0) / 2
    }
}
