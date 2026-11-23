use serde::de::Error as _;
use crate::internal::s3select::errors::{
    err_invalid_compression_format, err_malformed_xml,
};
use anyhow::anyhow;
use crate::prelude::Result;
use serde::Deserialize;

/// CompressionType - represents value inside <CompressionType/> in request XML.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CompressionType {
    None,
    Gzip,
    Bzip2,
    Zstd,
    Lz4,
    S2,
    Snappy,
}

impl CompressionType {
/// The name the request spells it with (case does not matter there).
    pub(crate) fn name(self) -> &'static str {
        match self {
            CompressionType::None => "NONE",
            CompressionType::Gzip => "GZIP",
            CompressionType::Bzip2 => "BZIP2",
            CompressionType::Zstd => "ZSTD",
            CompressionType::Lz4 => "LZ4",
            CompressionType::S2 => "S2",
            CompressionType::Snappy => "SNAPPY",
        }
    }

pub(super) fn from_string(text: &str) -> Result<CompressionType> {
        const ALL: [CompressionType; 7] = [
            CompressionType::None,
            CompressionType::Gzip,
            CompressionType::Bzip2,
            CompressionType::Snappy,
            CompressionType::S2,
            CompressionType::Zstd,
            CompressionType::Lz4,
        ];
        if text.is_empty() {
            return Ok(CompressionType::None);
        }
        match ALL.into_iter().find(|candidate| candidate.name() == text.to_uppercase()) {
            Some(found) => Ok(found),
            None => Err(err_invalid_compression_format(Some(anyhow!("invalid compression format '{text}'"))).into()),
        }
    }
}

impl<'de> Deserialize<'de> for CompressionType {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        // InputSerialization.UnmarshalXML wraps the error of the nested CompressionType decode in errMalformedXML
        String::deserialize(deserializer).and_then(|name| CompressionType::from_string(&name).map_err(|error| D::Error::custom(err_malformed_xml(Some(error)))))
    }
}
