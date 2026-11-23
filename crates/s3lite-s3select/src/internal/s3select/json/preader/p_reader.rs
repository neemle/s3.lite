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
use crate::internal::s3select::json::preader::splitter::Splitter;
use crate::internal::s3select::json::preader::block_parser::BlockParser;
use crate::internal::s3select::json::preader::constants::JSON_SPLIT_SIZE;

/// PReader - JSON record reader for S3Select.
/// Operates concurrently on line-delimited JSON.
pub(crate) struct PReader {
    pub(super) read_closer: Arc<PMutex<Box<dyn IoReadCloser + Send>>>, // raw input
    pub(super) buf: Arc<PMutex<BufioReader>>,                         // input to the splitter
    pub(super) current: Vec<jstream::KVS>,                             // current block of results to be returned
    pub(super) records_read: usize,                                     // number of records read in current slice
    pub(super) input: Option<Receiver<Arc<QueueItem>>>,                // input for workers
    pub(super) queue: Option<Receiver<Arc<QueueItem>>>,                // output from workers in order
    pub(super) err: Option<s3lite_errkit::Shared>,                     // global error state, only touched by Reader.Read
    pub(super) buffer_pool: Arc<bpool::Pool<Vec<u8>>>,                  // pool of []byte objects for input
    pub(super) kv_dst_pool: Arc<bpool::Pool<Vec<jstream::KVS>>>,         // pool of []jstream.KVS used for output
    pub(super) close: Option<Sender<()>>,                              // used for shutting down the splitter before end of stream
    pub(super) reader_wg: Option<std::thread::JoinHandle<()>>,          // used to keep track of async reader.
}

impl PReader {
/// Read - reads single record.
    /// Once Read is called the previous record should no longer be referenced.
    pub fn read_into(&mut self) -> Result<Box<dyn sql::Record>> {
        let reader = self;
        reader.advance_to_unread_record()?;
        let kv_record = std::mem::take(&mut reader.current[reader.records_read]);
        reader.records_read += 1;

        let mut dst_rec = Box::<Record>::default();
        dst_rec.kvs = kv_record;
        dst_rec.select_format = sql::SELECT_FMT_JSON;
        Ok(dst_rec)
    }

// moves on to the next decoded block until an unread record is available;
    // records left in the current block are returned before any error.
    fn advance_to_unread_record(&mut self) -> Result<()> {
        let reader = self;
        while reader.current.len() <= reader.records_read {
            if let Some(error) = &reader.err {
                return Err(error.error());
            }
            // Move to next block
            // (the splitter ends the queue after a block that carries the error of the end of the input, and a closed
            // reader has its error: the queue is never empty and closed)
            let item = reader.queue.as_ref().unwrap().recv().expect("a block of the splitter");
            reader.kv_dst_pool.put(std::mem::take(&mut reader.current));
            reader.current = item.dst.1.recv().unwrap_or_default();
            reader.err = item.err.lock().take().map(s3lite_errkit::Shared::new);
            reader.records_read = 0;
        }
        Ok(())
    }

/// Close - closes underlying reader.
    pub fn close(&mut self) -> Result<()> {
        let reader = self;
        // (the splitter is started with its close channel)
        if let Some(handle) = reader.reader_wg.take() {
            drop(reader.close.take()); // close(r.close)
            let _ = handle.join(); // r.readerWg.Wait()
        }
        reader.records_read = reader.current.len();
        if reader.err.is_none() {
            reader.err = Some(s3lite_errkit::Shared::new(io_eof()));
        }
        reader.read_closer.lock().close()
    }

/// startReaders will read the header if needed and spin up a parser
    /// and a number of workers based on GOMAXPROCS.
    /// If an error is returned no goroutines have been started and r.err will have been set.
    pub(crate) fn start_readers(&mut self) {
        let reader = self;
        Arc::get_mut(&mut reader.buffer_pool).unwrap().new = Some(Box::new(|| vec![0u8; JSON_SPLIT_SIZE + 1024]));

        // Create queue
        let gomaxprocs = std::thread::available_parallelism().map(std::num::NonZero::get).unwrap_or(1);
        let (queue_tx, queue_rx) = bounded::<Arc<QueueItem>>(gomaxprocs);
        let (input_tx, input_rx) = bounded::<Arc<QueueItem>>(gomaxprocs);
        reader.queue = Some(queue_rx);
        reader.input = Some(input_rx.clone());
        let (close_tx, close_rx) = bounded::<()>(0);
        reader.close = Some(close_tx);

        // Start splitter
        let splitter = Splitter { buf: reader.buf.clone(), buffer_pool: reader.buffer_pool.clone(), close_rx, queue_tx, input_tx };
        reader.reader_wg = Some(std::thread::spawn(move || splitter.run()));

        // Start parsers
        for _ in 0..gomaxprocs {
            let parser = BlockParser {
                input_rx: input_rx.clone(),
                buffer_pool: reader.buffer_pool.clone(),
                kv_dst_pool: reader.kv_dst_pool.clone(),
            };
            std::thread::spawn(move || parser.run());
        }
    }
}
