//! PORT OF go-src/internal/pubsub/pubsub.go (196 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use std::sync::atomic::{AtomicI32, AtomicU64, Ordering};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use tokio_util::task::task_tracker::TaskTrackerToken;
use tokio_util::task::TaskTracker;

// defaultByteBuffer - the byte buffer source of a subscription that names none (`SubscribeJSONOpts::byteBuffer`).
fn defaultByteBuffer() -> Vec<u8> {
    Vec::with_capacity(4096)
}

// Sub - subscriber entity.
pub struct Sub<T: Maskable> {
    ch: mpsc::Sender<T>,
    types: Mask,
    filter: SubFilter<T>,
}

// SubFilter - optional per-subscriber filter applied before an item is delivered.
pub type SubFilter<T> = Option<Arc<dyn Fn(&T) -> bool + Send + Sync>>;

// SubscribeJSONOpts - the optional parts of a SubscribeJSON subscription: an item filter, a task tracker
// that stays non-empty until the subscriber has been de-registered (`close()` + `wait()` waits for it) and the
// source of the byte buffers the encoded items are sent in (Go: `pubsub.GetByteBuffer`, injected by the grid
// package to break an import cycle; here the caller names it).
pub struct SubscribeJSONOpts<T> {
    pub filter: SubFilter<T>,
    pub tracker: Option<TaskTracker>,
    pub byteBuffer: Option<fn() -> Vec<u8>>,
}

// JSONPump - the task state of one SubscribeJSON subscriber: reads items, writes them JSON encoded.
struct JSONPump<T: Maskable, M: Maskable> {
    ps: Arc<PubSub<T, M>>,
    sub: Arc<Sub<T>>,
    rx: mpsc::Receiver<T>,
    out: mpsc::Sender<Vec<u8>>,
    done: CancellationToken,
    byteBuffer: fn() -> Vec<u8>,
    // dropped with the pump, after the subscriber is removed: releases `SubscribeJSONOpts::tracker`
    _tracked: Option<TaskTrackerToken>,
}

impl<T: Maskable + Clone + Send + Sync + Serialize + 'static, M: Maskable + 'static> JSONPump<T, M> {
    // Read from the subscriber channel and write to the output channel until cancelled or closed.
    async fn run(mut self) {
        let mut buf: Vec<u8> = Vec::new();
        loop {
            let next = tokio::select! {
                _ = self.done.cancelled() => None,
                v = self.rx.recv() => v,
            };
            let Some(v) = next else {
                return self.cleanup();
            };
            if !self.forward(&mut buf, &v).await {
                return self.cleanup();
            }
        }
    }

    // forward - encodes one item and sends it; false when the pump has to stop.
    async fn forward(&self, buf: &mut Vec<u8>, v: &T) -> bool {
        buf.clear();
        // enc.Encode(v) writes the JSON followed by a newline
        if serde_json::to_writer(&mut *buf, v).is_err() {
            return false;
        }
        buf.push(b'\n');

        let mut out = (self.byteBuffer)();
        out.clear();
        out.extend_from_slice(buf);
        tokio::select! {
            _ = self.out.send(out) => true,
            _ = self.done.cancelled() => false,
        }
    }

    // defer func() { ... }(): clean up and de-register the subscriber
    fn cleanup(&self) {
        self.ps.removeSub(&self.sub);
    }
}

// PubSub holds publishers and subscribers
pub struct PubSub<T: Maskable, M: Maskable> {
    // atomics, keep at top:
    types: AtomicU64,
    numSubscribers: AtomicI32,
    maxSubscribers: i32,

    // not atomics:
    // (embedded sync.RWMutex guards subs)
    subs: parking_lot::RwLock<Vec<Arc<Sub<T>>>>,
    _m: std::marker::PhantomData<fn(M)>,
}

impl<T: Maskable + Clone + Send + Sync + 'static, M: Maskable + 'static> PubSub<T, M> {
    // Publish message to the subscribers.
    // Note that publish is always non-blocking send so that we don't block on slow receivers.
    // Hence receivers should use buffered channel so as not to miss the published events.
    pub fn Publish(&self, item: T) {
        let subs = self.subs.read();
        for sub in subs.iter() {
            if sub.types.Contains(Mask(item.Mask())) && (sub.filter.is_none() || (sub.filter.as_ref().unwrap())(&item))
            {
                let _ = sub.ch.try_send(item.clone());
            }
        }
    }

    // Subscribe - Adds a subscriber to pubsub system
    pub fn Subscribe(
        self: &Arc<Self>,
        mask: M,
        subCh: mpsc::Sender<T>,
        doneCh: CancellationToken,
        filter: SubFilter<T>,
    ) -> Result<()> {
        let sub = self.addSub(&mask, subCh, filter)?;
        let ps = self.clone();
        tokio::spawn(async move {
            doneCh.cancelled().await;
            ps.removeSub(&sub);
        });

        Ok(())
    }

    // SubscribeJSON - Adds a subscriber to pubsub system and returns results with JSON encoding.
    pub fn SubscribeJSON(
        self: &Arc<Self>,
        mask: M,
        subCh: mpsc::Sender<Vec<u8>>,
        doneCh: CancellationToken,
        opts: SubscribeJSONOpts<T>,
    ) -> Result<()>
    where
        T: Serialize,
    {
        let (subChTx, subChT) = mpsc::channel::<T>(10000);
        let sub = self.addSub(&mask, subChTx, opts.filter)?;
        let tracked = opts.tracker.as_ref().map(TaskTracker::token);
        let pump = JSONPump {
            ps: self.clone(),
            sub,
            rx: subChT,
            out: subCh,
            done: doneCh,
            byteBuffer: opts.byteBuffer.unwrap_or(defaultByteBuffer),
            _tracked: tracked,
        };
        tokio::spawn(pump.run());

        Ok(())
    }

    // addSub - registers a subscriber (checking the subscriber limit) and extends the subscribed types.
    fn addSub(&self, mask: &M, ch: mpsc::Sender<T>, filter: SubFilter<T>) -> Result<Arc<Sub<T>>> {
        let totalSubs = self.numSubscribers.fetch_add(1, Ordering::SeqCst) + 1;
        if self.maxSubscribers > 0 && totalSubs > self.maxSubscribers {
            self.numSubscribers.fetch_add(-1, Ordering::SeqCst);
            return Err(anyhow!("the limit of `{}` subscribers is reached", self.maxSubscribers));
        }
        let mut subs = self.subs.write();

        let sub = Arc::new(Sub {
            ch,
            types: Mask(mask.Mask()),
            filter,
        });
        subs.push(sub.clone());

        // We hold a lock, so we are safe to update
        let mut combined = Mask(self.types.load(Ordering::SeqCst));
        combined.Merge(Mask(mask.Mask()));
        self.types.store(combined.0, Ordering::SeqCst);
        Ok(sub)
    }

    // removeSub - de-registers a subscriber and recomputes the subscribed types.
    fn removeSub(&self, sub: &Arc<Sub<T>>) {
        let mut subs = self.subs.write();
        let mut remainTypes = Mask::default();
        let mut kept: Vec<Arc<Sub<T>>> = Vec::with_capacity(subs.len());
        for s in subs.iter().filter(|s| !Arc::ptr_eq(s, sub)) {
            remainTypes.Merge(s.types);
            kept.push(s.clone());
        }
        *subs = kept;
        self.types.store(remainTypes.0, Ordering::SeqCst);
        self.numSubscribers.fetch_add(-1, Ordering::SeqCst);
    }

    // NumSubscribers returns the number of current subscribers,
    // The mask is checked against the active subscribed types,
    // and 0 will be returned if nobody is subscribed for the type(s).
    pub fn NumSubscribers(&self, mask: M) -> i32 {
        let types = Mask(self.types.load(Ordering::SeqCst));
        if !types.Overlaps(Mask(mask.Mask())) {
            return 0;
        }
        self.numSubscribers.load(Ordering::SeqCst)
    }

    // Subscribers returns the number of current subscribers for all types.
    pub fn Subscribers(&self) -> i32 {
        self.numSubscribers.load(Ordering::SeqCst)
    }
}

// New inits a PubSub system with a limit of maximum
// subscribers unless zero is specified
pub fn New<T: Maskable, M: Maskable>(maxSubscribers: i32) -> Arc<PubSub<T, M>> {
    Arc::new(PubSub {
        types: AtomicU64::new(0),
        numSubscribers: AtomicI32::new(0),
        maxSubscribers,
        subs: parking_lot::RwLock::new(Vec::new()),
        _m: std::marker::PhantomData,
    })
}
