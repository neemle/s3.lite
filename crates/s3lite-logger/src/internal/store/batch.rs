//! PORT OF go-src/internal/store/batch.go (140 lines)
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use s3lite_ctx::Ctx;
use super::*;
use crate::prelude::*;

// ErrBatchFull indicates that the batch is full
// (errors.New("batch is full"))
pub const ErrBatchFull: &str = "batch is full";

pub const defaultCommitTimeout: Duration = Duration::from_secs(30);

// Batch represents an ordered batch
pub struct Batch<I> {
    // items is guarded by the embedded sync.Mutex in Go
    items: parking_lot::Mutex<Vec<I>>,
    limit: u32,
    store: Option<Arc<dyn Store<I>>>,
    quitCh: parking_lot::Mutex<Option<std::sync::mpsc::Sender<()>>>,
}

// BatchConfig represents the batch config
pub struct BatchConfig<I> {
    pub Limit: u32,
    pub Store: Option<Arc<dyn Store<I>>>,
    pub CommitTimeout: Duration,
    pub Log: Option<logger>,
}

impl<I: Clone + Send + 'static> Batch<I> {
    // Add adds the item to the batch
    pub fn Add(&self, item: I) -> Result<()> {
        let mut items = self.items.lock();

        if self.isFull(&items) {
            if self.store.is_none() {
                return Err(anyhow!(ErrBatchFull));
            }
            // commit batch to store
            self.commit(&mut items)?;
        }

        items.push(item);
        Ok(())
    }

    // Len returns the no of items in the batch
    pub fn Len(&self) -> i32 {
        let items = self.items.lock();

        items.len() as i32
    }

    fn isFull(&self, items: &Vec<I>) -> bool {
        items.len() >= self.limit as usize
    }

    fn commit(&self, items: &mut Vec<I>) -> Result<()> {
        // a batch without a store is memory only: nothing to persist (Go dereferences the nil store and panics)
        let Some(store) = &self.store else { return Ok(()) };
        match items.len() {
            0 => return Ok(()),
            1 => {
                // _, err := b.store.Put(b.items[0]); return err
                return store.Put(items[0].clone()).map(|_| ());
            }
            _ => {}
        }
        store.PutMultiple(std::mem::take(items))?;
        *items = Vec::with_capacity(self.limit as usize);
        Ok(())
    }

    fn commitPending(&self) -> Result<()> {
        let mut items = self.items.lock();
        self.commit(&mut items)
    }

    // runCommitter commits the pending items every `CommitTimeout` until the batch is closed.
    fn runCommitter(self: Arc<Self>, quitRx: std::sync::mpsc::Receiver<()>, CommitTimeout: Duration, Log: Option<logger>) {
        // <-batch.quitCh ends the loop
        while let Err(std::sync::mpsc::RecvTimeoutError::Timeout) = quitRx.recv_timeout(CommitTimeout) {
            if let Err(err) = self.commitPending()
                && let Some(Log) = &Log
            {
                Log(&Ctx::background(), Some(&err), "", &[]);
            }
        }
    }

    // Close commits the pending items and quits the goroutines
    pub fn Close(&self) -> Result<()> {
        let r = self.commitPending();
        // defer close(b.quitCh)
        self.quitCh.lock().take();
        r
    }
}

// NewBatch creates a new batch
pub fn NewBatch<I: Clone + Send + 'static>(mut config: BatchConfig<I>) -> Arc<Batch<I>> {
    if config.CommitTimeout == Duration::ZERO {
        config.CommitTimeout = defaultCommitTimeout;
    }
    let (quitTx, quitRx) = std::sync::mpsc::channel::<()>();
    let batch = Arc::new(Batch {
        items: parking_lot::Mutex::new(Vec::with_capacity(config.Limit as usize)),
        limit: config.Limit,
        store: config.Store,
        quitCh: parking_lot::Mutex::new(Some(quitTx)),
    });
    if batch.store.is_some() {
        let batch = batch.clone();
        let CommitTimeout = config.CommitTimeout;
        let Log = config.Log;
        // goroutine
        std::thread::spawn(move || batch.runCommitter(quitRx, CommitTimeout, Log));
    }
    batch
}
