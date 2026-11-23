use serde::de::Error as _;
use parking_lot::Mutex as PMutex;
use crate::internal::s3select::errors::{
    GoPanic, as_select_error, err_invalid_compression, err_invalid_compression_format,
    err_invalid_data_source, err_invalid_expression_type, err_invalid_request_parameter,
    err_invalid_scan_range_parameter, err_malformed_xml, err_missing_required_parameter,
    err_object_serialization_conflict,
};
use crate::internal::s3select::message::{BytesBuffer, MessageWriter, ProgressSource, new_message_writer};
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use serde::Deserialize;
use std::sync::{Arc, LazyLock};
use crate::internal::{ResponseSink, bpool, config};
use crate::internal::s3select::{csv, json, parquet, rawbytes, sql};
use crate::pkg::env;
use crate::internal::s3select::progress::{ProgressReader, ProgressReaderHandle, new_progress_reader};
use crate::internal::ioutil::{IoCloser, IoReadCloser};
use crate::internal::s3select::comperr::CompErr;
use std::io::Read;
use crate::internal::s3select::select::limited_reader::LimitedReader;

/// limitedReadCloser is like io.LimitedReader, but also implements io.Closer.
pub(crate) struct LimitedReadCloser {
    pub limited_reader: LimitedReader,
    // io.Closer is the same object as LimitedReader.R
}

impl Read for LimitedReadCloser {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        self.limited_reader.read(buffer)
    }
}

impl IoCloser for LimitedReadCloser {
    fn close(&mut self) -> Result<()> {
        self.limited_reader.reader.close()
    }
}
