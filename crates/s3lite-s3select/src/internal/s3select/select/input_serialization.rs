use serde::de::Error as _;
use serde::Deserialize;
use crate::internal::s3select::select::CompressionType;
use crate::internal::s3select::select::InputFormat;
use crate::internal::s3select::select::SubInputSerialization;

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
