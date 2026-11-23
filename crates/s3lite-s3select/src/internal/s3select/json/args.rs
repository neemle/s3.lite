//! PORT OF go-src/internal/s3select/json/args.go (96 lines)
#![warn(unused_must_use)]
use anyhow::anyhow;
use crate::internal::s3select::json::errors::err_invalid_json_type;
use crate::prelude::{Error, Result};
use serde::Deserialize;
use base64::Engine as _;

use crate::internal::s3select::xmldecode::Decoder;

// Copyright (c) 2015-2021 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
// (GNU AGPLv3, see original source header)

const DEFAULT_RECORD_DELIMITER: &str = "\n";

/// How the JSON input is laid out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum JsonType {
    /// one document, possibly spread over lines, or several documents one after another
    Document,
    /// one document per line
    Lines,
}

impl JsonType {
    fn from_text(text: &str) -> Result<JsonType> {
        match text.to_lowercase().as_str() {
            "document" => Ok(JsonType::Document),
            "lines" => Ok(JsonType::Lines),
            other => Err(Error::new(err_invalid_json_type(anyhow!("invalid ContentType '{other}'")))),
        }
    }
}

/// ReaderArgs - represents elements inside <InputSerialization><JSON/> in request XML.
#[derive(Debug, Clone)]
pub(crate) struct ReaderArgs {
    pub content_type: JsonType,
}

impl ReaderArgs {
    /// UnmarshalXML - decodes the child elements of <JSON> from the token stream.
    pub(crate) fn from_tokens(decoder: &mut Decoder) -> Result<ReaderArgs> {
        let mut content_type = String::new();
        decoder.decode_struct(|decoder, start| {
            if start.name.local != "Type" {
                return Ok(false);
            }
            content_type = decoder.decode_string()?;
            Ok(true)
        })?;
        Ok(ReaderArgs { content_type: JsonType::from_text(&content_type)? })
    }
}

/// WriterArgs - represents elements inside <OutputSerialization><JSON/> in request XML.
#[derive(Debug, Clone)]
pub(crate) struct WriterArgs {
    pub record_delimiter: String,
}

impl WriterArgs {
    /// UnmarshalXML - decodes the child elements of <JSON> from the token stream.
    pub(crate) fn from_tokens(decoder: &mut Decoder) -> Result<WriterArgs> {
        let mut record_delimiter = String::new();
        decoder.decode_struct(|decoder, start| {
            if start.name.local != "RecordDelimiter" {
                return Ok(false);
            }
            record_delimiter = decoder.decode_string()?;
            Ok(true)
        })?;
        WriterArgs::with_record_delimiter(record_delimiter)
    }

    /// An empty delimiter selects the default, up to two bytes are taken as they are.
    fn with_record_delimiter(record_delimiter: String) -> Result<WriterArgs> {
        match record_delimiter.len() {
            0 => Ok(WriterArgs { record_delimiter: DEFAULT_RECORD_DELIMITER.to_string() }),
            1 | 2 => Ok(WriterArgs { record_delimiter }),
            _ => Err(anyhow!("invalid RecordDelimiter '{record_delimiter}'")),
        }
    }
}

// serde based decoding (used through the restore request decoder; mirrors the token stream decoding above).
#[derive(Deserialize)]
#[serde(rename = "subReaderArgsDe")]
struct SubReaderArgsDe {
    #[serde(rename = "Type", default)]
    content_type: Option<String>,
}

impl<'de> Deserialize<'de> for ReaderArgs {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        SubReaderArgsDe::deserialize(deserializer).and_then(|sub| {
            JsonType::from_text(&sub.content_type.unwrap_or_default())
                .map(|content_type| ReaderArgs { content_type })
                .map_err(|error| <D::Error as serde::de::Error>::custom(error.to_string()))
        })
    }
}

#[derive(Deserialize)]
#[serde(rename = "subWriterArgsDe")]
struct SubWriterArgsDe {
    #[serde(rename = "RecordDelimiter", default)]
    record_delimiter: Option<String>,
}

impl<'de> Deserialize<'de> for WriterArgs {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        SubWriterArgsDe::deserialize(deserializer).and_then(|sub| WriterArgs::with_record_delimiter(sub.record_delimiter.unwrap_or_default()).map_err(<D::Error as serde::de::Error>::custom))
    }
}
