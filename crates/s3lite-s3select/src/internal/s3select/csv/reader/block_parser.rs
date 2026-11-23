use parking_lot::Mutex as PMutex;
use crate::vendor::csvparser as csv;
use crate::internal::s3select::csv::args::{FileHeaderInfo, ReaderArgs};
use crate::prelude::{Error, Result};
use std::collections::HashMap;
use std::io::Read;
use std::sync::Arc;
use crossbeam_channel::{Receiver, Sender, bounded, select};
use crate::internal::bpool;
use crate::internal::ioutil::IoReadCloser;
use crate::internal::s3select::csv::errors::{
    err_csv_parsing_error, err_invalid_text_encoding_error, err_line_too_long,
    err_over_max_record_size,
};
use crate::internal::s3select::csv::record::Record;
use crate::internal::s3select::csv::recordtransform::RecordTransform;
use s3lite_errkit::Shared;
use crate::internal::s3select::sql;
use crate::internal::s3select::csv::reader::eof_read::read_all_records;
use crate::internal::s3select::csv::reader::queue_item::QueueItem;
use crate::internal::s3select::csv::reader::new_csv_reader::NewCsvReader;

/// A parser worker: turns blocks of raw input into decoded records.
pub(super) struct BlockParser {
    pub(super) input_rx: Receiver<Arc<QueueItem>>,
    pub(super) buffer_pool: Arc<bpool::Pool<Vec<u8>>>,
    pub(super) csv_dst_pool: Arc<bpool::Pool<Vec<Vec<String>>>>,
    pub(super) new_reader: NewCsvReader,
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
            if let Some(error) = error {
                *in_.err.lock() = Some(error);
            }
            // We don't need the input any more.
            *in_.input.lock() = None;
            let _ = in_.dst.0.send(all);
        }
    }

// An empty block (this happens on oversized line errors where parsing is intentionally skipped):
    // return the empty pooled buffer as well and answer with no records.
    fn skip_empty_block(&self, in_: &QueueItem, block: Vec<u8>) {
        self.buffer_pool.put(block);
        let _ = in_.dst.0.send(Vec::new());
    }

// decodes all records of one block
    fn parse_block(&self, input: Vec<u8>) -> (Vec<Vec<String>>, Option<Error>) {
        let mut destination = self.csv_dst_pool.get_value();
        if destination.len() < 1000 {
            destination = Vec::with_capacity(1000);
        }

        // TODO(port): bytes.NewBuffer(in.input) shares the buffer with the pool; here the
        // buffer is moved into the csv reader and not returned to bufferPool.
        let mut cr = (self.new_reader)(input);
        let mut all: Vec<Vec<String>> = Vec::with_capacity(destination.capacity());
        let err = read_all_records(&mut cr, &mut all).err();
        (all, err)
    }
}
