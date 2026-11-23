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

/// Shared handle to the raw input: used by the splitter (through buf) and by Close.
pub(super) struct SharedRC(pub(super) Arc<PMutex<Box<dyn IoReadCloser + Send>>>);

impl Read for SharedRC {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        self.0.lock().read(buffer)
    }
}
