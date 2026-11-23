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
use crate::internal::s3select::csv::reader::eof_read::{io_eof, is_eof, new_reader, next_split};
use crate::internal::s3select::csv::reader::bufio_reader::BufioReader;
use crate::internal::s3select::csv::reader::queue_item::QueueItem;
use crate::internal::s3select::csv::reader::new_csv_reader::NewCsvReader;
use crate::internal::s3select::csv::reader::splitter::Splitter;
use crate::internal::s3select::csv::reader::block_parser::BlockParser;
use crate::internal::s3select::csv::reader::constants::CSV_SPLIT_SIZE;

// ---- Reader -------------------------------------------------------------------------------------

/// Reader - CSV record reader for S3Select.
pub struct Reader {
    pub(super) args: Arc<ReaderArgs>,
    pub(super) read_closer: Arc<PMutex<Box<dyn IoReadCloser + Send>>>, // raw input
    pub(super) buf: Arc<PMutex<BufioReader>>,                         // input to the splitter
    pub(super) column_names: Option<Arc<Vec<String>>>,                  // names of columns
    pub(super) name_index_map: Option<Arc<HashMap<String, i64>>>,        // name to column index
    pub(super) current: Vec<Vec<String>>,                              // current block of results to be returned
    pub(super) records_read: usize,                                     // number of records read in current slice
    pub(super) input: Option<Receiver<Arc<QueueItem>>>,                // input for workers
    pub(super) queue: Option<Receiver<Arc<QueueItem>>>,                // output from workers in order
    pub(super) err: Option<s3lite_errkit::Shared>,                    // global error state, only touched by Reader.Read
    pub(super) buffer_pool: Arc<bpool::Pool<Vec<u8>>>,                  // pool of []byte objects for input
    pub(super) csv_dst_pool: Arc<bpool::Pool<Vec<Vec<String>>>>,         // pool of [][]string used for output
    pub(super) close: Option<Sender<()>>,                              // used for shutting down the splitter before end of stream
    pub(super) reader_wg: Option<std::thread::JoinHandle<()>>,          // used to keep track of async reader.
}

impl Reader {
/// Read - reads single record.
    /// Once Read is called the previous record should no longer be referenced.
    pub fn read_into(&mut self) -> Result<Box<dyn sql::Record>> {
        let reader = self;
        reader.advance_to_unread_record()?;
        let csv_record = std::mem::take(&mut reader.current[reader.records_read]);
        reader.records_read += 1;

        // If no column names are set, use _(index)
        if reader.column_names.is_none() {
            let column_names: Vec<String> = (1..=csv_record.len()).map(|i| format!("_{i}")).collect();
            reader.column_names = Some(Arc::new(column_names));
        }

        // If no index map, add that.
        if reader.name_index_map.is_none() {
            let column_names = reader.column_names.as_ref().unwrap();
            let name_index_map: HashMap<String, i64> =
                column_names.iter().enumerate().map(|(i, name)| (name.clone(), i as i64)).collect();
            reader.name_index_map = Some(Arc::new(name_index_map));
        }
        let mut dst_rec = Box::<Record>::default();
        dst_rec.column_names = reader.column_names.clone().unwrap();
        dst_rec.csv_record = csv_record;
        dst_rec.name_index_map = reader.name_index_map.clone().unwrap();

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

            reader.csv_dst_pool.put(std::mem::take(&mut reader.current));
            reader.current = item.dst.1.recv().unwrap_or_default();
            reader.err = item.err.lock().take().map(Shared::new);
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
            reader.err = Some(Shared::new(io_eof()));
        }
        reader.read_closer.lock().close()
    }

/// nextSplit will attempt to skip a number of bytes and
    /// return the buffer until the next newline occurs.
    /// The last block will be sent along with an io.EOF.
    pub(crate) fn next_split(&self, skip: usize, destination: Vec<u8>) -> (Vec<u8>, Option<Error>) {
        next_split(&self.buf, skip, destination)
    }

/// startReaders will read the header if needed and spin up a parser
    /// and a number of workers based on GOMAXPROCS.
    /// If an error is returned no goroutines have been started and r.err will have been set.
    pub(crate) fn start_readers(&mut self, new_reader: NewCsvReader) -> Result<()> {
        let reader = self;
        if reader.args.file_header_info != FileHeaderInfo::None {
            reader.read_header(&new_reader)?;
        }

        // r.bufferPool.New = ...
        Arc::get_mut(&mut reader.buffer_pool).unwrap().new = Some(Box::new(|| vec![0u8; CSV_SPLIT_SIZE + 1024]));

        // Return first block
        let (next, next_err) = reader.next_split(CSV_SPLIT_SIZE, reader.buffer_pool.get_value());
        // Check if first block is valid.
        if std::str::from_utf8(&next).is_err() {
            return Err(Error::new(err_invalid_text_encoding_error()));
        }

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
        reader.reader_wg = Some(std::thread::spawn(move || splitter.run(next, next_err)));

        // Start parsers
        for _ in 0..gomaxprocs {
            let parser = BlockParser {
                input_rx: input_rx.clone(),
                buffer_pool: reader.buffer_pool.clone(),
                csv_dst_pool: reader.csv_dst_pool.clone(),
                new_reader: new_reader.clone(),
            };
            std::thread::spawn(move || parser.run());
        }
        Ok(())
    }

// reads the header line: the column names are kept for FileHeaderInfo=USE.
    fn read_header(&mut self, new_reader: &NewCsvReader) -> Result<()> {
        // Read column names
        // Get one line.
        let (block, err) = self.next_split(0, Vec::new());
        if let Some(err) = err {
            return Err(self.fail_with(err));
        }
        if std::str::from_utf8(&block).is_err() {
            return Err(Error::new(err_invalid_text_encoding_error()));
        }
        let mut reader = new_reader(block);
        let record = match reader.read_into() {
            Ok(record) => record,
            Err(err) => return Err(self.fail_header_read(err)),
        };

        if self.args.file_header_info == FileHeaderInfo::Use {
            // Copy column names since records will be reused.
            let columns: Vec<String> = record.iter().cloned().collect();
            self.column_names = Some(Arc::new(columns));
        }
        Ok(())
    }

// remembers `err` as the global error state and returns the error to report
    fn fail_with(&mut self, err: Error) -> Error {
        let shared = Shared::new(err);
        self.err = Some(shared.clone());
        shared.error()
    }

// a header line that could not be parsed: real parse errors are reported as CSV parsing errors
    fn fail_header_read(&mut self, err: Error) -> Error {
        if is_eof(&err) {
            return self.fail_with(err);
        }
        let error = err_csv_parsing_error(err);
        self.err = Some(Shared::new(Error::new(error.clone())));
        Error::new(error)
    }
}
