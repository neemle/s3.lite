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

/// queueItem is an item in the queue.
pub(crate) struct QueueItem {
    pub(super) input: PMutex<Option<Vec<u8>>>,               // raw input sent to the worker
    pub(super) dst: (Sender<Vec<Vec<String>>>, Receiver<Vec<Vec<String>>>), // result of block decode
    pub(super) err: PMutex<Option<Error>>,                   // any error encountered will be set here
}
