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

/// ScanRange represents the ScanRange parameter as the request spells it.
#[derive(Default, Clone, Deserialize)]
pub(crate) struct ScanRangeArgs {
    /// Start is the byte offset to read from (from the start of the file).
    #[serde(rename = "Start", default)]
    pub start: Option<u64>,
    /// End is the offset of the last byte that should be returned when Start
    /// is set, otherwise it is the offset from EOF to start reading.
    #[serde(rename = "End", default)]
    pub end: Option<u64>,
}
