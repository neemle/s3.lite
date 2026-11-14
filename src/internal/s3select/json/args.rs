//! PORT OF go-src/internal/s3select/json/args.go (96 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use crate::internal::s3select::xmldecode::{Decoder, StartElement};

// Copyright (c) 2015-2021 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
// (GNU AGPLv3, see original source header)

pub const document: &str = "document";
pub const lines: &str = "lines";

pub const defaultRecordDelimiter: &str = "\n";

/// ReaderArgs - represents elements inside <InputSerialization><JSON/> in request XML.
#[derive(Debug, Clone, Default)]
pub struct ReaderArgs {
    pub ContentType: String, // xml:"Type"
    pub unmarshaled: bool,
}

impl ReaderArgs {
    /// IsEmpty - returns whether reader args is empty or not.
    pub fn IsEmpty(&self) -> bool {
        !self.unmarshaled
    }
}

impl ReaderArgs {
    /// UnmarshalXML - decodes XML data.
    pub fn UnmarshalXML(&mut self, d: &mut Decoder, start: &StartElement) -> Result<()> {
        // Make subtype to avoid recursive UnmarshalXML().
        // type subReaderArgs ReaderArgs
        let mut parsedArgs = ReaderArgs::default();
        d.DecodeStruct(|d, se| {
            if se.Name.Local != "Type" {
                return Ok(false);
            }
            parsedArgs.ContentType = d.DecodeString()?;
            Ok(true)
        })?;

        parsedArgs.ContentType = parsedArgs.ContentType.to_lowercase();
        match parsedArgs.ContentType.as_str() {
            document | lines => {}
            _ => {
                return Err(Error::new(errInvalidJSONType(anyhow!("invalid ContentType '{}'", parsedArgs.ContentType))));
            }
        }

        *self = parsedArgs;
        self.unmarshaled = true;
        Ok(())
    }
}

/// WriterArgs - represents elements inside <OutputSerialization><JSON/> in request XML.
#[derive(Debug, Clone, Default)]
pub struct WriterArgs {
    pub RecordDelimiter: String, // xml:"RecordDelimiter"
    pub unmarshaled: bool,
}

impl WriterArgs {
    /// IsEmpty - returns whether writer args is empty or not.
    pub fn IsEmpty(&self) -> bool {
        !self.unmarshaled
    }
}

impl WriterArgs {
    /// UnmarshalXML - decodes XML data.
    pub fn UnmarshalXML(&mut self, d: &mut Decoder, start: &StartElement) -> Result<()> {
        // Make subtype to avoid recursive UnmarshalXML().
        // type subWriterArgs WriterArgs
        let mut parsedArgs = WriterArgs::default();
        d.DecodeStruct(|d, se| {
            if se.Name.Local != "RecordDelimiter" {
                return Ok(false);
            }
            parsedArgs.RecordDelimiter = d.DecodeString()?;
            Ok(true)
        })?;

        match parsedArgs.RecordDelimiter.len() {
            0 => {
                parsedArgs.RecordDelimiter = defaultRecordDelimiter.to_string();
            }
            1 | 2 => {}
            _ => {
                return Err(anyhow!("invalid RecordDelimiter '{}'", parsedArgs.RecordDelimiter));
            }
        }

        *self = parsedArgs;
        self.unmarshaled = true;
        Ok(())
    }
}

// serde based decoding (used through the select request decoder; mirrors UnmarshalXML above).
#[derive(Deserialize, Default)]
struct subReaderArgsDe {
    #[serde(rename = "Type", default)]
    ContentType: Option<String>,
}

impl<'de> Deserialize<'de> for ReaderArgs {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        let sub = subReaderArgsDe::deserialize(deserializer)?;
        let contentType = sub.ContentType.unwrap_or_default().to_lowercase();
        match contentType.as_str() {
            document | lines => {}
            _ => {
                return Err(<D::Error as serde::de::Error>::custom(errInvalidJSONType(anyhow!("invalid ContentType '{}'", contentType)).ErrorMessage()));
            }
        }
        Ok(ReaderArgs { ContentType: contentType, unmarshaled: true })
    }
}

#[derive(Deserialize, Default)]
struct subWriterArgsDe {
    #[serde(rename = "RecordDelimiter", default)]
    RecordDelimiter: Option<String>,
}

impl<'de> Deserialize<'de> for WriterArgs {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        let sub = subWriterArgsDe::deserialize(deserializer)?;
        let mut delim = sub.RecordDelimiter.unwrap_or_default();
        match delim.len() {
            0 => delim = defaultRecordDelimiter.to_string(),
            1 | 2 => {}
            _ => return Err(<D::Error as serde::de::Error>::custom(format!("invalid RecordDelimiter '{}'", delim))),
        }
        Ok(WriterArgs { RecordDelimiter: delim, unmarshaled: true })
    }
}
