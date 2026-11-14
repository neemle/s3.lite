//! PORT OF go-src/internal/s3select/json/args.go (96 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use crate::internal::bucket::lifecycle::{xml_Decoder, xml_IsEOF, xml_StartElement, xml_Token, xml_Unmarshaler};

// Copyright (c) 2015-2021 MinIO, Inc.
//
// This file is part of MinIO Object Storage stack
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

impl xml_Unmarshaler for ReaderArgs {
    /// UnmarshalXML - decodes XML data.
    fn UnmarshalXML(&mut self, d: &mut xml_Decoder, start: &xml_StartElement) -> Result<()> {
        let args = self;
        // Make subtype to avoid recursive UnmarshalXML().
        // type subReaderArgs ReaderArgs
        let mut parsedArgs = ReaderArgs::default();
        // d.DecodeElement(&parsedArgs, &start) - reflection based decoding: only <Type> is mapped.
        loop {
            let t = match d.Token() {
                Ok(t) => t,
                Err(err) => {
                    if xml_IsEOF(&err) {
                        break;
                    }
                    return Err(err);
                }
            };
            if let xml_Token::StartElement(se) = t {
                match se.Name.Local.as_str() {
                    "Type" => d.DecodeElement(&mut parsedArgs.ContentType, &se)?,
                    _ => d.Skip()?,
                }
            }
        }

        parsedArgs.ContentType = parsedArgs.ContentType.to_lowercase();
        match parsedArgs.ContentType.as_str() {
            document | lines => {}
            _ => {
                return Err(Error::new(errInvalidJSONType(anyhow!("invalid ContentType '{}'", parsedArgs.ContentType))));
            }
        }

        *args = parsedArgs;
        args.unmarshaled = true;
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

impl xml_Unmarshaler for WriterArgs {
    /// UnmarshalXML - decodes XML data.
    fn UnmarshalXML(&mut self, d: &mut xml_Decoder, start: &xml_StartElement) -> Result<()> {
        let args = self;
        // Make subtype to avoid recursive UnmarshalXML().
        // type subWriterArgs WriterArgs
        let mut parsedArgs = WriterArgs::default();
        // d.DecodeElement(&parsedArgs, &start) - reflection based decoding: only <RecordDelimiter> is mapped.
        loop {
            let t = match d.Token() {
                Ok(t) => t,
                Err(err) => {
                    if xml_IsEOF(&err) {
                        break;
                    }
                    return Err(err);
                }
            };
            if let xml_Token::StartElement(se) = t {
                match se.Name.Local.as_str() {
                    "RecordDelimiter" => d.DecodeElement(&mut parsedArgs.RecordDelimiter, &se)?,
                    _ => d.Skip()?,
                }
            }
        }

        match parsedArgs.RecordDelimiter.len() {
            0 => {
                parsedArgs.RecordDelimiter = defaultRecordDelimiter.to_string();
            }
            1 | 2 => {}
            _ => {
                return Err(anyhow!("invalid RecordDelimiter '{}'", parsedArgs.RecordDelimiter));
            }
        }

        *args = parsedArgs;
        args.unmarshaled = true;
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
