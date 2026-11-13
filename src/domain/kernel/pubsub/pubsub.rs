//! PORT OF go-src/internal/pubsub/pubsub.go (196 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)]
use super::*;
use crate::prelude::*;

use std::sync::atomic::{AtomicI32, AtomicU64, Ordering};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::vendor::sync::WaitGroup;

// GetByteBuffer returns a byte buffer from the pool.
pub static GetByteBuffer: parking_lot::RwLock<fn() -> Vec<u8>> = parking_lot::RwLock::new(|| Vec::with_capacity(4096));

// Sub - subscriber entity.
pub struct Sub<T: Maskable> {
    ch: mpsc::Sender<T>,
    types: Mask,
    filter: Option<Arc<dyn Fn(&T) -> bool + Send + Sync>>,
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
            if sub.types.Contains(Mask(item.Mask())) && (sub.filter.is_none() || (sub.filter.as_ref().unwrap())(&item)) {
                let _ = sub.ch.try_send(item.clone());
            }
        }
    }

    // Subscribe - Adds a subscriber to pubsub system
    pub fn Subscribe(self: &Arc<Self>, mask: M, subCh: mpsc::Sender<T>, doneCh: CancellationToken, filter: Option<Arc<dyn Fn(&T) -> bool + Send + Sync>>) -> Result<()> {
        let totalSubs = self.numSubscribers.fetch_add(1, Ordering::SeqCst) + 1;
        if self.maxSubscribers > 0 && totalSubs > self.maxSubscribers {
            self.numSubscribers.fetch_add(-1, Ordering::SeqCst);
            return Err(anyhow!("the limit of `{}` subscribers is reached", self.maxSubscribers));
        }
        let mut subs = self.subs.write();

        let sub = Arc::new(Sub { ch: subCh, types: Mask(mask.Mask()), filter });
        subs.push(sub.clone());

        // We hold a lock, so we are safe to update
        let mut combined = Mask(self.types.load(Ordering::SeqCst));
        combined.Merge(Mask(mask.Mask()));
        self.types.store(combined.0, Ordering::SeqCst);

        let ps = self.clone();
        tokio::spawn(async move {
            doneCh.cancelled().await;

            let mut subs = ps.subs.write();
            let mut remainTypes = Mask::default();
            let mut kept: Vec<Arc<Sub<T>>> = Vec::with_capacity(subs.len());
            for s in subs.iter() {
                if Arc::ptr_eq(s, &sub) {
                    // removed
                } else {
                    remainTypes.Merge(s.types);
                    kept.push(s.clone());
                }
            }
            *subs = kept;
            ps.types.store(remainTypes.0, Ordering::SeqCst);
            ps.numSubscribers.fetch_add(-1, Ordering::SeqCst);
        });

        Ok(())
    }

    // SubscribeJSON - Adds a subscriber to pubsub system and returns results with JSON encoding.
    pub fn SubscribeJSON(self: &Arc<Self>, mask: M, subCh: mpsc::Sender<Vec<u8>>, doneCh: CancellationToken, filter: Option<Arc<dyn Fn(&T) -> bool + Send + Sync>>, wg: Option<Arc<WaitGroup>>) -> Result<()>
    where
        T: Serialize,
    {
        let totalSubs = self.numSubscribers.fetch_add(1, Ordering::SeqCst) + 1;
        if self.maxSubscribers > 0 && totalSubs > self.maxSubscribers {
            self.numSubscribers.fetch_add(-1, Ordering::SeqCst);
            return Err(anyhow!("the limit of `{}` subscribers is reached", self.maxSubscribers));
        }
        let mut subs = self.subs.write();
        let (subChTx, mut subChT) = mpsc::channel::<T>(10000);
        let sub = Arc::new(Sub { ch: subChTx, types: Mask(mask.Mask()), filter });
        subs.push(sub.clone());

        // We hold a lock, so we are safe to update
        let mut combined = Mask(self.types.load(Ordering::SeqCst));
        combined.Merge(Mask(mask.Mask()));
        self.types.store(combined.0, Ordering::SeqCst);
        if let Some(wg) = &wg {
            wg.Add(1);
        }
        let ps = self.clone();
        tokio::spawn(async move {
            // defer func() { ... }()
            let cleanup = || {
                if let Some(wg) = &wg {
                    wg.Done();
                }
                // Clean up and de-register the subscriber
                let mut subs = ps.subs.write();
                let mut remainTypes = Mask::default();
                let mut kept: Vec<Arc<Sub<T>>> = Vec::with_capacity(subs.len());
                for s in subs.iter() {
                    if Arc::ptr_eq(s, &sub) {
                        // removed
                    } else {
                        remainTypes.Merge(s.types);
                        kept.push(s.clone());
                    }
                }
                *subs = kept;
                ps.types.store(remainTypes.0, Ordering::SeqCst);
                ps.numSubscribers.fetch_add(-1, Ordering::SeqCst);
            };

            // Read from subChT and write to subCh
            let mut buf: Vec<u8> = Vec::new();
            loop {
                tokio::select! {
                    _ = doneCh.cancelled() => {
                        cleanup();
                        return;
                    }
                    v = subChT.recv() => {
                        let v = match v {
                            Some(v) => v,
                            None => {
                                cleanup();
                                return;
                            }
                        };
                        buf.clear();
                        // enc.Encode(v) writes the JSON followed by a newline
                        if let Err(_) = serde_json::to_writer(&mut buf, &v) {
                            cleanup();
                            return;
                        }
                        buf.push(b'\n');

                        let mut out = (GetByteBuffer.read())();
                        out.clear();
                        out.extend_from_slice(&buf);
                        tokio::select! {
                            r = subCh.send(out) => {
                                continue;
                            }
                            _ = doneCh.cancelled() => {
                                cleanup();
                                return;
                            }
                        }
                    }
                }
            }
        });

        Ok(())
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
