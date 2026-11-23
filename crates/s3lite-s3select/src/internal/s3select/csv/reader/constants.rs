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

/// csvSplitSize is the size of each block.
/// Blocks will read this much and find the first following newline.
/// 128KB appears to be a very reasonable default.
pub(crate) const CSV_SPLIT_SIZE: usize = 128 << 10;

/// S3 Select allows up to 1 MiB per input record.
pub(crate) const MAX_CHARS_PER_RECORD: usize = 1 << 20;
