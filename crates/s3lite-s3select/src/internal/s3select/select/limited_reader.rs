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

/// io.LimitedReader
pub(crate) struct LimitedReader {
    pub reader: Box<dyn IoReadCloser + Send>,
    pub n: i64,
}

impl Read for LimitedReader {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        if self.n <= 0 {
            return Ok(0);
        }
        let mut window = buffer;
        if window.len() as i64 > self.n {
            window = &mut window[..self.n as usize];
        }
        let n = self.reader.read(window)?;
        self.n -= n as i64;
        Ok(n)
    }
}
