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

// jstream::KVS needs Default for bpool::Pool<Vec<KVS>> only through Vec; nothing extra required.

/// queueItem is an item in the queue.
pub(crate) struct QueueItem {
    pub(super) input: PMutex<Option<Vec<u8>>>,                                // raw input sent to the worker
    pub(super) dst: (Sender<Vec<jstream::KVS>>, Receiver<Vec<jstream::KVS>>), // result of block decode
    pub(super) err: PMutex<Option<Error>>,                                    // any error encountered will be set here
}
