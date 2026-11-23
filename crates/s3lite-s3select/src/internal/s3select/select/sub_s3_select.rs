use serde::Deserialize;
use crate::internal::s3select::select::InputSerialization;
use crate::internal::s3select::select::OutputSerialization;
use crate::internal::s3select::select::RequestProgress;
use crate::internal::s3select::select::ScanRangeArgs;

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
