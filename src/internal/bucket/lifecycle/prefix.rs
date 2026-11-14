//! PORT OF go-src/internal/bucket/lifecycle/prefix.go (52 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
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
    pub Unused: (), // Needed for GOB compatibility
}

impl xml_Unmarshaler for Prefix {
    /// UnmarshalXML - decodes XML data.
    fn UnmarshalXML(&mut self, d: &mut xml_Decoder, start: &xml_StartElement) -> Result<()> {
        let mut s = String::new();
        d.DecodeElement(&mut s, start)?;
        *self = Prefix { string: s, set: true, Unused: () };
        Ok(())
    }
}

impl xml_Marshaler for Prefix {
    /// MarshalXML - decodes XML data.
    fn MarshalXML(&self, e: &mut xml_Encoder, startElement: xml_StartElement) -> Result<()> {
        if !self.set {
            return Ok(());
        }
        e.EncodeElement(&self.string, startElement)
    }
}

impl Prefix {
    /// String returns the prefix string
    pub fn String(&self) -> String {
        self.string.clone()
    }
}

impl std::fmt::Display for Prefix {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.string)
    }
}
