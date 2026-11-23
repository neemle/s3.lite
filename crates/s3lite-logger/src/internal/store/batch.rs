//! PORT OF go-src/internal/store/batch.go (140 lines)
#![warn(unused_must_use)]
use s3lite_ctx::Ctx;
use anyhow::anyhow;
use crate::internal::store::{batch, store};
use crate::internal::store::store::{Logger, Store};
use crate::prelude::Result;
use std::sync::Arc;
use std::time::Duration;
use base64::Engine as _;
use crate::internal::logger::ReqInfoPtr as _;
use crate::internal::store::store::Store as _;

// ErrBatchFull indicates that the batch is full
// (errors.New("batch is full"))
pub const ERR_BATCH_FULL: &str = "batch is full";

pub(crate) const DEFAULT_COMMIT_TIMEOUT: Duration = Duration::from_secs(30);

// Batch represents an ordered batch
pub struct Batch<I> {
    // items is guarded by the embedded sync.Mutex in Go
    items: parking_lot::Mutex<Vec<I>>,
    limit: u32,
    store: Option<Arc<dyn Store<I>>>,
    quit_ch: parking_lot::Mutex<Option<std::sync::mpsc::Sender<()>>>,
}

// BatchConfig represents the batch config
pub struct BatchConfig<I> {
    pub limit: u32,
    pub store: Option<Arc<dyn Store<I>>>,
    pub commit_timeout: Duration,
    pub log: Option<Logger>,
}

impl<I: Clone + Send + 'static> Batch<I> {
    // Add adds the item to the batch
    pub fn add_entry(&self, item: I) -> Result<()> {
        let mut items = self.items.lock();

        if self.is_full(&items) {
            if self.store.is_none() {
                return Err(anyhow!(ERR_BATCH_FULL));
            }
            // commit batch to store
            self.commit(&mut items)?;
        }

        items.push(item);
        Ok(())
    }

    // Len returns the no of items in the batch
    pub fn length(&self) -> i32 {
        let items = self.items.lock();

        items.len() as i32
    }

    fn is_full(&self, items: &Vec<I>) -> bool {
        items.len() >= self.limit as usize
    }

    fn commit(&self, items: &mut Vec<I>) -> Result<()> {
        // a batch without a store is memory only: nothing to persist (Go dereferences the nil store and panics)
        let Some(store) = &self.store else { return Ok(()) };
        match items.len() {
            0 => return Ok(()),
            1 => {
                // _, err := b.store.Put(b.items[0]); return err
                return store.put(items[0].clone()).map(|_| ());
            }
            _ => {}
        }
        store.put_multiple(std::mem::take(items))?;
        *items = Vec::with_capacity(self.limit as usize);
        Ok(())
    }

    fn commit_pending(&self) -> Result<()> {
        let mut items = self.items.lock();
        self.commit(&mut items)
    }

    // runCommitter commits the pending items every `CommitTimeout` until the batch is closed.
    fn run_committer(self: Arc<Self>, quit_rx: std::sync::mpsc::Receiver<()>, commit_timeout: Duration, log: Option<Logger>) {
        // <-batch.quitCh ends the loop
        while let Err(std::sync::mpsc::RecvTimeoutError::Timeout) = quit_rx.recv_timeout(commit_timeout) {
            if let Err(error) = self.commit_pending()
                && let Some(log) = &log
            {
                log(&Ctx::background(), Some(&error), "", &[]);
            }
        }
    }

    // Close commits the pending items and quits the goroutines
    pub fn close(&self) -> Result<()> {
        let commit_result = self.commit_pending();
        // defer close(b.quitCh)
        self.quit_ch.lock().take();
        commit_result
    }
}

// NewBatch creates a new batch
pub fn new_batch<I: Clone + Send + 'static>(mut config: BatchConfig<I>) -> Arc<Batch<I>> {
    if config.commit_timeout == Duration::ZERO {
        config.commit_timeout = DEFAULT_COMMIT_TIMEOUT;
    }
    let (quit_tx, quit_rx) = std::sync::mpsc::channel::<()>();
    let batch = Arc::new(Batch {
        items: parking_lot::Mutex::new(Vec::with_capacity(config.limit as usize)),
        limit: config.limit,
        store: config.store,
        quit_ch: parking_lot::Mutex::new(Some(quit_tx)),
    });
    if batch.store.is_some() {
        let batch = batch.clone();
        let commit_timeout = config.commit_timeout;
        let log = config.log;
        // goroutine
        std::thread::spawn(move || batch.run_committer(quit_rx, commit_timeout, log));
    }
    batch
}
