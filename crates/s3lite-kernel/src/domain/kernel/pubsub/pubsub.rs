//! PORT OF go-src/internal/pubsub/pubsub.go (196 lines)
#![warn(unused_must_use)]
use anyhow::anyhow;
use crate::domain::kernel::pubsub::mask;
use crate::domain::kernel::pubsub::mask::{Mask, Maskable};
use crate::prelude::Result;
use serde::Serialize;
use std::sync::Arc;
use base64::Engine as _;

use std::sync::atomic::{AtomicI32, AtomicU64, Ordering};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use tokio_util::task::task_tracker::TaskTrackerToken;
use tokio_util::task::TaskTracker;

// defaultByteBuffer - the byte buffer source of a subscription that names none (`SubscribeJSONOpts::byteBuffer`).
fn default_byte_buffer() -> Vec<u8> {
    Vec::with_capacity(4096)
}

// Sub - subscriber entity.
pub(crate) struct Sub<T: Maskable> {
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
    pub byte_buffer: Option<fn() -> Vec<u8>>,
}

// JSONPump - the task state of one SubscribeJSON subscriber: reads items, writes them JSON encoded.
struct JSONPump<T: Maskable, M: Maskable> {
    ps: Arc<PubSub<T, M>>,
    sub: Arc<Sub<T>>,
    rx: mpsc::Receiver<T>,
    out: mpsc::Sender<Vec<u8>>,
    done: CancellationToken,
    byte_buffer: fn() -> Vec<u8>,
    // dropped with the pump, after the subscriber is removed: releases `SubscribeJSONOpts::tracker`
    _tracked: Option<TaskTrackerToken>,
}

impl<T: Maskable + Clone + Send + Sync + Serialize + 'static, M: Maskable + 'static> JSONPump<T, M> {
    // Read from the subscriber channel and write to the output channel until cancelled or closed.
    async fn run(mut self) {
        let mut buffer: Vec<u8> = Vec::new();
        loop {
            let next = tokio::select! {
                _ = self.done.cancelled() => None,
                received = self.rx.recv() => received,
            };
            let Some(value) = next else {
                return self.cleanup();
            };
            if !self.forward(&mut buffer, &value).await {
                return self.cleanup();
            }
        }
    }

    // forward - encodes one item and sends it; false when the pump has to stop.
    async fn forward(&self, buffer: &mut Vec<u8>, value: &T) -> bool {
        buffer.clear();
        // enc.Encode(v) writes the JSON followed by a newline
        if serde_json::to_writer(&mut *buffer, value).is_err() {
            return false;
        }
        buffer.push(b'\n');

        let mut out = (self.byte_buffer)();
        out.clear();
        out.extend_from_slice(buffer);
        tokio::select! {
            _ = self.out.send(out) => true,
            _ = self.done.cancelled() => false,
        }
    }

    // defer func() { ... }(): clean up and de-register the subscriber
    fn cleanup(&self) {
        self.ps.remove_sub(&self.sub);
    }
}

// PubSub holds publishers and subscribers
pub struct PubSub<T: Maskable, M: Maskable> {
    // atomics, keep at top:
    types: AtomicU64,
    num_subscribers: AtomicI32,
    max_subscribers: i32,

    // not atomics:
    // (embedded sync.RWMutex guards subs)
    subs: parking_lot::RwLock<Vec<Arc<Sub<T>>>>,
    _m: std::marker::PhantomData<fn(M)>,
}

impl<T: Maskable + Clone + Send + Sync + 'static, M: Maskable + 'static> PubSub<T, M> {
    // Publish message to the subscribers.
    // Note that publish is always non-blocking send so that we don't block on slow receivers.
    // Hence receivers should use buffered channel so as not to miss the published events.
    pub fn publish(&self, item: T) {
        let subs = self.subs.read();
        for sub in subs.iter() {
            if sub.types.includes(Mask(item.mask())) && sub.filter.as_ref().is_none_or(|f| f(&item)) {
                let _ = sub.ch.try_send(item.clone());
            }
        }
    }

    // Subscribe - Adds a subscriber to pubsub system
    pub fn subscribe(
        self: &Arc<Self>,
        mask: M,
        sub_ch: mpsc::Sender<T>,
        done_ch: CancellationToken,
        filter: SubFilter<T>,
    ) -> Result<()> {
        let sub = self.add_sub(&mask, sub_ch, filter)?;
        let ps = self.clone();
        tokio::spawn(async move {
            done_ch.cancelled().await;
            ps.remove_sub(&sub);
        });

        Ok(())
    }

    // SubscribeJSON - Adds a subscriber to pubsub system and returns results with JSON encoding.
    pub fn subscribe_json(
        self: &Arc<Self>,
        mask: M,
        sub_ch: mpsc::Sender<Vec<u8>>,
        done_ch: CancellationToken,
        options: SubscribeJSONOpts<T>,
    ) -> Result<()>
    where
        T: Serialize,
    {
        let (sub_ch_tx, sub_ch_t) = mpsc::channel::<T>(10000);
        let sub = self.add_sub(&mask, sub_ch_tx, options.filter)?;
        let tracked = options.tracker.as_ref().map(TaskTracker::token);
        let pump = JSONPump {
            ps: self.clone(),
            sub,
            rx: sub_ch_t,
            out: sub_ch,
            done: done_ch,
            byte_buffer: options.byte_buffer.unwrap_or(default_byte_buffer),
            _tracked: tracked,
        };
        tokio::spawn(pump.run());

        Ok(())
    }

    // addSub - registers a subscriber (checking the subscriber limit) and extends the subscribed types.
    fn add_sub(&self, mask: &M, ch: mpsc::Sender<T>, filter: SubFilter<T>) -> Result<Arc<Sub<T>>> {
        let total_subs = self.num_subscribers.fetch_add(1, Ordering::SeqCst) + 1;
        if self.max_subscribers > 0 && total_subs > self.max_subscribers {
            self.num_subscribers.fetch_add(-1, Ordering::SeqCst);
            return Err(anyhow!("the limit of `{}` subscribers is reached", self.max_subscribers));
        }
        let mut subs = self.subs.write();

        let sub = Arc::new(Sub {
            ch,
            types: Mask(mask.mask()),
            filter,
        });
        subs.push(sub.clone());

        // We hold a lock, so we are safe to update
        let mut combined = Mask(self.types.load(Ordering::SeqCst));
        combined.merge(Mask(mask.mask()));
        self.types.store(combined.0, Ordering::SeqCst);
        Ok(sub)
    }

    // removeSub - de-registers a subscriber and recomputes the subscribed types.
    fn remove_sub(&self, sub: &Arc<Sub<T>>) {
        let mut subs = self.subs.write();
        let mut remain_types = Mask::default();
        let mut kept: Vec<Arc<Sub<T>>> = Vec::with_capacity(subs.len());
        for subscriber in subs.iter().filter(|subscriber| !Arc::ptr_eq(subscriber, sub)) {
            remain_types.merge(subscriber.types);
            kept.push(subscriber.clone());
        }
        *subs = kept;
        self.types.store(remain_types.0, Ordering::SeqCst);
        self.num_subscribers.fetch_add(-1, Ordering::SeqCst);
    }

    // NumSubscribers returns the number of current subscribers,
    // The mask is checked against the active subscribed types,
    // and 0 will be returned if nobody is subscribed for the type(s).
    pub fn num_subscribers(&self, mask: M) -> i32 {
        let types = Mask(self.types.load(Ordering::SeqCst));
        if !types.overlaps(Mask(mask.mask())) {
            return 0;
        }
        self.num_subscribers.load(Ordering::SeqCst)
    }

    // Subscribers returns the number of current subscribers for all types.
    pub fn subscribers(&self) -> i32 {
        self.num_subscribers.load(Ordering::SeqCst)
    }
}

// New inits a PubSub system with a limit of maximum
// subscribers unless zero is specified
pub fn new<T: Maskable, M: Maskable>(max_subscribers: i32) -> Arc<PubSub<T, M>> {
    Arc::new(PubSub {
        types: AtomicU64::new(0),
        num_subscribers: AtomicI32::new(0),
        max_subscribers,
        subs: parking_lot::RwLock::new(Vec::new()),
        _m: std::marker::PhantomData,
    })
}
