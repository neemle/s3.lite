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
use crate::internal::s3select::select::input_serialization::InputSerialization;
use crate::internal::s3select::select::output_serialization::OutputSerialization;
use crate::internal::s3select::select::request_progress::RequestProgress;
use crate::internal::s3select::select::scan_range_args::ScanRangeArgs;

/// Make subtype to avoid recursive UnmarshalXML().
#[derive(Default, Deserialize)]
#[serde(rename = "subS3Select")]
pub struct SubS3Select {
    #[serde(rename = "Expression", default)]
    pub(crate) expression: String,
    #[serde(rename = "ExpressionType", default)]
    pub(crate) expression_type: String,
    #[serde(rename = "InputSerialization", default)]
    pub(crate) input: Option<InputSerialization>,
    #[serde(rename = "OutputSerialization", default)]
    pub(crate) output: Option<OutputSerialization>,
    #[serde(rename = "RequestProgress", default)]
    pub(crate) progress: RequestProgress,
    #[serde(rename = "ScanRange", default)]
    pub(crate) scan_range: Option<ScanRangeArgs>,
}
