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
use crate::internal::s3select::select::compression_type::CompressionType;
use crate::internal::s3select::select::input_format::InputFormat;
use crate::internal::s3select::select::sub_input_serialization::SubInputSerialization;

/// InputSerialization - represents elements inside <InputSerialization/> in request XML: how the object is compressed
/// and which format its records are in.
#[derive(Clone)]
pub(crate) struct InputSerialization {
    pub(crate) compression_type: CompressionType,
    pub(crate) format: InputFormat,
}

impl<'de> Deserialize<'de> for InputSerialization {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        SubInputSerialization::deserialize(deserializer)?.into_input().map_err(D::Error::custom)
    }
}
