use crate::internal::s3select::errors::err_object_serialization_conflict;
use anyhow::anyhow;
use crate::prelude::Result;
use serde::Deserialize;
use crate::internal::s3select::{csv, json};
use crate::internal::s3select::select::OutputFormat;
use crate::internal::s3select::select::OutputSerialization;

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
