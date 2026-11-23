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

/// A parser worker: turns blocks of raw input into decoded records.
pub(super) struct BlockParser {
    pub(super) input_rx: Receiver<Arc<QueueItem>>,
    pub(super) buffer_pool: Arc<bpool::Pool<Vec<u8>>>,
    pub(super) kv_dst_pool: Arc<bpool::Pool<Vec<jstream::KVS>>>,
}

impl BlockParser {
pub(super) fn run(self) {
        while let Ok(in_) = self.input_rx.recv() {
            let input = in_.input.lock().take().unwrap_or_default();
            if input.is_empty() {
                self.skip_empty_block(&in_, input);
                continue;
            }
            let (all, error) = self.parse_block(input);
            // We don't need the input any more.
            *in_.input.lock() = None;
            if let Some(error) = error {
                *in_.err.lock() = Some(error);
            }
            let _ = in_.dst.0.send(all);
        }
    }

// An empty block: return the empty pooled buffer and answer with no records.
    fn skip_empty_block(&self, in_: &QueueItem, block: Vec<u8>) {
        self.buffer_pool.put(block);
        let _ = in_.dst.0.send(Vec::new());
    }

// decodes all JSON values of one block
    fn parse_block(&self, input: Vec<u8>) -> (Vec<jstream::KVS>, Option<Error>) {
        let mut destination = self.kv_dst_pool.get_value();
        if destination.len() < 1000 {
            destination = Vec::with_capacity(1000);
        }

        // TODO(port): bytes.NewBuffer(in.input) shares the buffer with the pool; here the
        // buffer is moved into the decoder and not returned to bufferPool.
        let mut decoder = jstream::new_decoder(Box::new(std::io::Cursor::new(input))).settle_fills();
        let stream = decoder.stream();
        let mut all: Vec<jstream::KVS> = Vec::with_capacity(destination.capacity());
        all.extend(stream.iter().map(jstream::document_kvs));
        let err = decoder.err().map(|err| Error::new(err_json_parsing_error(err)));
        (all, err)
    }
}
