use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::sync::mpsc::{Receiver, Sender};
use crate::metacache_server_pool::listing_terminal::ListingTerminal;

// Writes the listing to the results and to the cache saver.
pub struct EntryForwarder {
    pub(super) options: ListPathOptions,
    pub(super) ctx: Ctx,
    pub(super) caller_returned: Arc<AtomicBool>,
    pub(super) terminal: Arc<ListingTerminal>,
    pub(super) input: Receiver<MetaCacheEntry>,
    pub(super) results: Option<Sender<MetaCacheEntry>>,
    pub(super) saver: Sender<MetaCacheEntry>,
}

impl EntryForwarder {
pub(super) async fn run(mut self) {
        let mut returned = false;
        while let Some(mut entry) = self.input.recv().await {
            if self.options.should_skip(&self.ctx, &mut entry) {
                continue;
            }
            if !returned {
                returned = self.caller_returned.load(Ordering::SeqCst);
                self.send_result(&entry, returned).await;
            }
            entry.reusable = returned;
            let _ = self.saver.send(entry).await;
        }
        // The typed scan result is enough to finish the HTTP response.
        self.terminal.done.cancelled().await;
        drop(self.results.take()); // xioutil.SafeClose(outCh)
        // Closing saveCh writes an end-of-stream cache block. On failure,
        // wait until the error is recorded and the writer is canceled.
        let cache_error_done = self.terminal.cache_error_done.lock().unwrap().clone();
        if let Some(cache_error_done) = cache_error_done {
            cache_error_done.cancelled().await;
        }
        // The saver sender is dropped with `self`: xioutil.SafeClose(saveCh)
    }

async fn send_result(&mut self, entry: &MetaCacheEntry, returned: bool) {
        if let Some(sender) = &self.results {
            let _ = sender.send(entry.clone()).await;
        }
        if returned {
            self.results = None; // xioutil.SafeClose(outCh)
        }
    }
}
