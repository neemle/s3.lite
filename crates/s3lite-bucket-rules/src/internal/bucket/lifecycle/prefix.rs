//! PORT OF go-src/internal/bucket/lifecycle/prefix.go (52 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// Copyright (c) 2015-2021 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
// (GNU AGPLv3, see original source header)

/// Prefix holds the prefix xml tag in <Rule> and <Filter>
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Prefix {
    pub string: String, // embedded string
    pub set: bool,
    #[serde(rename = "Unused")]
    pub unused: (), // Needed for GOB compatibility
}

impl XmlUnmarshaler for Prefix {
    /// UnmarshalXML - decodes XML data.
    fn unmarshal_xml(&mut self, decoder: &mut XmlDecoder, start: &XmlStartElement) -> Result<()> {
        let mut text = String::new();
        decoder.decode_element(&mut text, start)?;
        *self = Prefix { string: text, set: true, unused: () };
        Ok(())
    }
}

impl XmlMarshaler for Prefix {
    /// MarshalXML - decodes XML data.
    fn marshal_xml(&self, encoder: &mut XmlEncoder, start_element: XmlStartElement) -> Result<()> {
        if !self.set {
            return Ok(());
        }
        encoder.encode_element(&self.string, start_element)
    }
}

impl Prefix {
    /// String returns the prefix string
    pub fn string(&self) -> String {
        self.string.clone()
    }
}

impl std::fmt::Display for Prefix {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.string)
    }
}
