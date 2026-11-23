use anyhow::anyhow;
use crate::prelude::Result;
use serde::Deserialize;
use crate::internal::s3select::xmldecode::{Decoder, Token, XmlErr};

/// What <FileHeaderInfo> says about the first record of the input.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FileHeaderInfo {
    /// no header: every record is data
    None,
    /// the first record names the columns
    Use,
    /// the first record is skipped
    Ignore,
}

impl FileHeaderInfo {
pub(super) fn from_text(text: &str) -> Result<FileHeaderInfo> {
        match text.to_lowercase().as_str() {
            "none" => Ok(FileHeaderInfo::None),
            "use" => Ok(FileHeaderInfo::Use),
            "ignore" => Ok(FileHeaderInfo::Ignore),
            _ => Err(anyhow!("unsupported FileHeaderInfo")),
        }
    }
}
