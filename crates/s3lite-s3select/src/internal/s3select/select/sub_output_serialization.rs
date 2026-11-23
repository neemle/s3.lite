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
use crate::internal::s3select::select::output_format::OutputFormat;
use crate::internal::s3select::select::output_serialization::OutputSerialization;

/// Make subtype to avoid recursive UnmarshalXML(): the elements of the request as they are, before the check that
/// exactly one format is named.
#[derive(Default, Deserialize)]
#[serde(rename = "subOutputSerialization")]
pub(crate) struct SubOutputSerialization {
    #[serde(rename = "CSV", default)]
    pub csv: Option<csv::WriterArgs>,
    #[serde(rename = "JSON", default)]
    pub json: Option<json::WriterArgs>,
}

impl SubOutputSerialization {
pub(super) fn into_output(self) -> Result<OutputSerialization> {
        let format = match (self.csv, self.json) {
            (Some(args), None) => OutputFormat::Csv(args),
            (None, Some(args)) => OutputFormat::Json(args),
            _ => return Err(err_object_serialization_conflict(Some(anyhow!("either CSV or JSON should be present in OutputSerialization"))).into()),
        };
        Ok(OutputSerialization { format })
    }
}
