//! PORT OF go-src/internal/s3select/json/args.go (96 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use crate::internal::s3select::xmldecode::{Decoder, StartElement};

// Copyright (c) 2015-2021 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
// (GNU AGPLv3, see original source header)

pub const DOCUMENT: &str = "document";
pub const LINES: &str = "lines";

pub(crate) const DEFAULT_RECORD_DELIMITER: &str = "\n";

/// ReaderArgs - represents elements inside <InputSerialization><JSON/> in request XML.
#[derive(Debug, Clone, Default)]
pub(crate) struct ReaderArgs {
    pub content_type: String, // xml:"Type"
    pub unmarshaled: bool,
}

impl ReaderArgs {
    /// IsEmpty - returns whether reader args is empty or not.
    pub fn is_blank(&self) -> bool {
        !self.unmarshaled
    }
}

impl ReaderArgs {
    /// UnmarshalXML - decodes XML data.
    pub fn unmarshal_xml(&mut self, decoder: &mut Decoder, _start: &StartElement) -> Result<()> {
        // Make subtype to avoid recursive UnmarshalXML().
        // type subReaderArgs ReaderArgs
        let mut parsed_args = ReaderArgs::default();
        decoder.decode_struct(|decoder, se| {
            if se.name.local != "Type" {
                return Ok(false);
            }
            parsed_args.content_type = decoder.decode_string()?;
            Ok(true)
        })?;

        parsed_args.content_type = parsed_args.content_type.to_lowercase();
        match parsed_args.content_type.as_str() {
            DOCUMENT | LINES => {}
            _ => {
                return Err(Error::new(err_invalid_json_type(anyhow!("invalid ContentType '{}'", parsed_args.content_type))));
            }
        }

        *self = parsed_args;
        self.unmarshaled = true;
        Ok(())
    }
}

/// WriterArgs - represents elements inside <OutputSerialization><JSON/> in request XML.
#[derive(Debug, Clone, Default)]
pub(crate) struct WriterArgs {
    pub record_delimiter: String, // xml:"RecordDelimiter"
    pub unmarshaled: bool,
}

impl WriterArgs {
    /// IsEmpty - returns whether writer args is empty or not.
    pub fn is_blank(&self) -> bool {
        !self.unmarshaled
    }
}

impl WriterArgs {
    /// UnmarshalXML - decodes XML data.
    pub fn unmarshal_xml(&mut self, decoder: &mut Decoder, _start: &StartElement) -> Result<()> {
        // Make subtype to avoid recursive UnmarshalXML().
        // type subWriterArgs WriterArgs
        let mut parsed_args = WriterArgs::default();
        decoder.decode_struct(|decoder, se| {
            if se.name.local != "RecordDelimiter" {
                return Ok(false);
            }
            parsed_args.record_delimiter = decoder.decode_string()?;
            Ok(true)
        })?;

        match parsed_args.record_delimiter.len() {
            0 => {
                parsed_args.record_delimiter = DEFAULT_RECORD_DELIMITER.to_string();
            }
            1 | 2 => {}
            _ => {
                return Err(anyhow!("invalid RecordDelimiter '{}'", parsed_args.record_delimiter));
            }
        }

        *self = parsed_args;
        self.unmarshaled = true;
        Ok(())
    }
}

// serde based decoding (used through the select request decoder; mirrors UnmarshalXML above).
#[derive(Deserialize, Default)]
#[serde(rename = "subReaderArgsDe")]
struct SubReaderArgsDe {
    #[serde(rename = "Type", default)]
    content_type: Option<String>,
}

impl<'de> Deserialize<'de> for ReaderArgs {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        let sub = SubReaderArgsDe::deserialize(deserializer)?;
        let content_type = sub.content_type.unwrap_or_default().to_lowercase();
        match content_type.as_str() {
            DOCUMENT | LINES => {}
            _ => {
                return Err(<D::Error as serde::de::Error>::custom(err_invalid_json_type(anyhow!("invalid ContentType '{content_type}'")).error_message()));
            }
        }
        Ok(ReaderArgs { content_type: content_type, unmarshaled: true })
    }
}

#[derive(Deserialize, Default)]
#[serde(rename = "subWriterArgsDe")]
struct SubWriterArgsDe {
    #[serde(rename = "RecordDelimiter", default)]
    record_delimiter: Option<String>,
}

impl<'de> Deserialize<'de> for WriterArgs {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        let sub = SubWriterArgsDe::deserialize(deserializer)?;
        let mut delim = sub.record_delimiter.unwrap_or_default();
        match delim.len() {
            0 => delim = DEFAULT_RECORD_DELIMITER.to_string(),
            1 | 2 => {}
            _ => return Err(<D::Error as serde::de::Error>::custom(format!("invalid RecordDelimiter '{delim}'"))),
        }
        Ok(WriterArgs { record_delimiter: delim, unmarshaled: true })
    }
}
