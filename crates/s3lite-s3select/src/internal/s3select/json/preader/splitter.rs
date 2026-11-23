use parking_lot::Mutex as PMutex;
use std::sync::Arc;
use crossbeam_channel::{Receiver, Sender, bounded, select};
use crate::internal::bpool;
use crate::internal::s3select::csv::BufioReader;
use crate::internal::s3select::json::preader::QueueItem;
use crate::internal::s3select::json::preader::next_split;
use crate::internal::s3select::json::preader::JSON_SPLIT_SIZE;

/// The splitter thread: cuts the input into blocks and hands them to the queue and to the parsers.
pub(super) struct Splitter {
    pub(super) buf: Arc<PMutex<BufioReader>>,
    pub(super) buffer_pool: Arc<bpool::Pool<Vec<u8>>>,
    pub(super) close_rx: Receiver<()>,
    pub(super) queue_tx: Sender<Arc<QueueItem>>,
    pub(super) input_tx: Sender<Arc<QueueItem>>,
}

impl Splitter {
// defer close(r.input); close(r.queue); readerWg.Done() - senders drop on return
    pub(super) fn run(self) {
        loop {
            let (next, error) = next_split(&self.buf, JSON_SPLIT_SIZE, self.buffer_pool.get_value());
            let has_err = error.is_some();
            let item = Arc::new(QueueItem { input: PMutex::new(Some(next)), dst: bounded(1), err: PMutex::new(error) });
            if !self.publish(item) || has_err {
                // Closed, or exit on any error.
                return;
            }
        }
    }

// sends the block to the ordered queue and to the workers; false when the reader was closed meanwhile
    fn publish(&self, item: Arc<QueueItem>) -> bool {
        self.send_unless_closed(&self.queue_tx, item.clone()) && self.send_unless_closed(&self.input_tx, item)
    }

// sends the block to one of the queues; false when the reader was closed first
    fn send_unless_closed(&self, queue: &Sender<Arc<QueueItem>>, item: Arc<QueueItem>) -> bool {
        select! {
            recv(self.close_rx) -> _ => false,
            send(queue, item) -> _ => true,
        }
    }
}
