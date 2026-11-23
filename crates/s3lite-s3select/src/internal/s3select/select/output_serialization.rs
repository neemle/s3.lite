use serde::de::Error as _;
use serde::Deserialize;
use crate::internal::s3select::select::OutputFormat;
use crate::internal::s3select::select::SubOutputSerialization;

/// OutputSerialization - represents elements inside <OutputSerialization/> in request XML.
#[derive(Clone)]
pub(crate) struct OutputSerialization {
    pub(crate) format: OutputFormat,
}

impl<'de> Deserialize<'de> for OutputSerialization {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        SubOutputSerialization::deserialize(deserializer)?.into_output().map_err(D::Error::custom)
    }
}
