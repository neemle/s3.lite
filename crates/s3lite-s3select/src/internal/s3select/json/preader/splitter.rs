use parking_lot::Mutex as PMutex;
use crate::internal::s3select::json::errors::{err_json_parsing_error, err_line_too_long, err_over_max_record_size};
use crate::internal::s3select::json::record::Record;
use crate::prelude::{Error, Result};
use std::io::Read;
use std::sync::Arc;
use crossbeam_channel::{Receiver, Sender, bounded, select};
use crate::internal::bpool;
use crate::internal::ioutil::IoReadCloser;
use crate::internal::s3select::csv::{BufioErr, BufioReader, bufio_new_reader_size, io_eof};
use crate::internal::s3select::{jstream, sql};
use crate::internal::s3select::json::preader::queue_item::QueueItem;
use crate::internal::s3select::json::preader::next_read::next_split;
use crate::internal::s3select::json::preader::constants::JSON_SPLIT_SIZE;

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
