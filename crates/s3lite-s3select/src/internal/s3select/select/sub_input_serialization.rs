use crate::internal::s3select::errors::{
    err_invalid_data_source, err_invalid_request_parameter,
};
use anyhow::anyhow;
use crate::prelude::Result;
use serde::Deserialize;
use crate::internal::s3select::{csv, json, parquet};
use crate::internal::s3select::select::CompressionType;
use crate::internal::s3select::select::InputFormat;
use crate::internal::s3select::select::InputSerialization;

/// Make subtype to avoid recursive UnmarshalXML(): the elements of the request as they are, before the check that
/// exactly one format is named.
#[derive(Default, Deserialize)]
#[serde(rename = "subInputSerialization")]
pub(crate) struct SubInputSerialization {
    #[serde(rename = "CompressionType", default)]
    pub compression_type: Option<CompressionType>,
    #[serde(rename = "CSV", default)]
    pub csv: Option<csv::ReaderArgs>,
    #[serde(rename = "JSON", default)]
    pub json: Option<json::ReaderArgs>,
    #[serde(rename = "Parquet", default)]
    pub parquet: Option<parquet::ReaderArgs>,
}

impl SubInputSerialization {
// the one data source the input serialization names
    pub(super) fn into_input(self) -> Result<InputSerialization> {
        // If no compression is specified, set to noneType
        let compression_type = self.compression_type.unwrap_or(CompressionType::None);
        if self.parquet.is_some() && compression_type != CompressionType::None {
            return Err(err_invalid_request_parameter(Some(anyhow!("CompressionType must be NONE for Parquet format"))).into());
        }
        let format = match (self.csv, self.json, self.parquet) {
            (Some(args), None, None) => InputFormat::Csv(args),
            (None, Some(args), None) => InputFormat::Json(args),
            (None, None, Some(args)) => InputFormat::Parquet(args),
            _ => return Err(err_invalid_data_source(None).into()),
        };
        Ok(InputSerialization { compression_type, format })
    }
}
