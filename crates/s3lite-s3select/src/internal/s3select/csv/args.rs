//! PORT OF go-src/internal/s3select/csv/args.go (212 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use crate::internal::s3select::xmldecode::{Decoder, StartElement, Token, XmlErr};

// Copyright (c) 2015-2021 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
// (GNU AGPLv3, see original source header)

pub const none: &str = "none";
pub const r#use: &str = "use";
pub const ignore: &str = "ignore";

pub const defaultRecordDelimiter: &str = "\n";
pub const defaultFieldDelimiter: &str = ",";
pub const defaultQuoteCharacter: &str = "\"";
pub const defaultQuoteEscapeCharacter: &str = "\"";
pub const defaultCommentCharacter: &str = "#";

pub const asneeded: &str = "asneeded";

/// ReaderArgs - represents elements inside <InputSerialization><CSV> in request XML.
#[derive(Debug, Clone, Default)]
pub struct ReaderArgs {
    pub FileHeaderInfo: String,           // xml:"FileHeaderInfo"
    pub RecordDelimiter: String,          // xml:"RecordDelimiter"
    pub FieldDelimiter: String,           // xml:"FieldDelimiter"
    pub QuoteCharacter: String,           // xml:"QuoteCharacter"
    pub QuoteEscapeCharacter: String,     // xml:"QuoteEscapeCharacter"
    pub CommentCharacter: String,         // xml:"Comments"
    pub AllowQuotedRecordDelimiter: bool, // xml:"AllowQuotedRecordDelimiter"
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
        let args = self;
        args.FileHeaderInfo = none.to_string();
        args.RecordDelimiter = defaultRecordDelimiter.to_string();
        args.FieldDelimiter = defaultFieldDelimiter.to_string();
        args.QuoteCharacter = defaultQuoteCharacter.to_string();
        args.QuoteEscapeCharacter = defaultQuoteEscapeCharacter.to_string();
        args.CommentCharacter = defaultCommentCharacter.to_string();
        args.AllowQuotedRecordDelimiter = false;

        loop {
            // Read tokens from the XML document in a stream.
            let t = match d.Token() {
                Ok(t) => t,
                Err(XmlErr::Eof) => break,
                Err(err) => return Err(err.into()),
            };

            if let Token::StartElement(se) = t {
                args.element(d, &se)?;
            }
        }

        args.unmarshaled = true;
        Ok(())
    }

    // one child element of <CSV>: the element is decoded first, then its name decides what the text means
    fn element(&mut self, d: &mut Decoder, se: &StartElement) -> Result<()> {
        if se.Name.Local == "AllowQuotedRecordDelimiter" {
            self.AllowQuotedRecordDelimiter = d.DecodeBool()?;
            return Ok(());
        }
        let s = d.DecodeString()?;
        match se.Name.Local.as_str() {
            "FileHeaderInfo" => self.setFileHeaderInfo(s),
            "RecordDelimiter" => {
                if s.len() != 0 {
                    self.RecordDelimiter = s;
                }
                Ok(())
            }
            "FieldDelimiter" => {
                if s.len() != 0 {
                    self.FieldDelimiter = s;
                }
                Ok(())
            }
            "QuoteCharacter" => {
                if s.chars().count() > 1 {
                    return Err(anyhow!("unsupported QuoteCharacter '{}'", s));
                }
                self.QuoteCharacter = s;
                Ok(())
            }
            "QuoteEscapeCharacter" => self.setQuoteEscapeCharacter(s),
            "Comments" => {
                if s.len() != 0 {
                    self.CommentCharacter = s;
                }
                Ok(())
            }
            _ => Err(anyhow!("unrecognized option")),
        }
    }

    fn setFileHeaderInfo(&mut self, s: String) -> Result<()> {
        let s = s.to_lowercase();
        if s.len() != 0 {
            if s != none && s != r#use && s != ignore {
                return Err(anyhow!("unsupported FileHeaderInfo"));
            }
            self.FileHeaderInfo = s;
        }
        Ok(())
    }

    fn setQuoteEscapeCharacter(&mut self, s: String) -> Result<()> {
        match s.chars().count() {
            0 => self.QuoteEscapeCharacter = defaultQuoteEscapeCharacter.to_string(),
            1 => self.QuoteEscapeCharacter = s,
            _ => return Err(anyhow!("unsupported QuoteEscapeCharacter '{}'", s)),
        }
        Ok(())
    }
}

/// WriterArgs - represents elements inside <OutputSerialization><CSV/> in request XML.
#[derive(Debug, Clone, Default)]
pub struct WriterArgs {
    pub QuoteFields: String,          // xml:"QuoteFields"
    pub RecordDelimiter: String,      // xml:"RecordDelimiter"
    pub FieldDelimiter: String,       // xml:"FieldDelimiter"
    pub QuoteCharacter: String,       // xml:"QuoteCharacter"
    pub QuoteEscapeCharacter: String, // xml:"QuoteEscapeCharacter"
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
        let args = self;
        args.QuoteFields = asneeded.to_string();
        args.RecordDelimiter = defaultRecordDelimiter.to_string();
        args.FieldDelimiter = defaultFieldDelimiter.to_string();
        args.QuoteCharacter = defaultQuoteCharacter.to_string();
        args.QuoteEscapeCharacter = defaultQuoteCharacter.to_string();

        loop {
            // Read tokens from the XML document in a stream.
            let t = match d.Token() {
                Ok(t) => t,
                Err(XmlErr::Eof) => break,
                Err(err) => return Err(err.into()),
            };

            if let Token::StartElement(se) = t {
                let s = d.DecodeString()?;
                args.element(&se.Name.Local, s)?;
            }
        }

        args.unmarshaled = true;
        Ok(())
    }

    fn element(&mut self, tag: &str, s: String) -> Result<()> {
        match tag {
            "QuoteFields" => self.QuoteFields = s.to_lowercase(),
            "RecordDelimiter" => self.RecordDelimiter = s,
            "FieldDelimiter" => self.FieldDelimiter = s,
            "QuoteCharacter" => match s.chars().count() {
                0 => self.QuoteCharacter = "\x00".to_string(),
                1 => self.QuoteCharacter = s,
                _ => return Err(anyhow!("unsupported QuoteCharacter '{}'", s)),
            },
            "QuoteEscapeCharacter" => match s.chars().count() {
                0 => self.QuoteEscapeCharacter = defaultQuoteEscapeCharacter.to_string(),
                1 => self.QuoteEscapeCharacter = s,
                _ => return Err(anyhow!("unsupported QuoteCharacter '{}'", s)),
            },
            _ => return Err(anyhow!("unrecognized option")),
        }
        Ok(())
    }
}

// serde based decoding (used through the select request decoder; mirrors UnmarshalXML above).
// goBool - encoding/xml's bool decoding: empty text is false, anything else goes through strconv.ParseBool
fn goBool<'de, D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Option<bool>, D::Error> {
    let Some(s) = Option::<String>::deserialize(d)? else {
        return Ok(None);
    };
    match s.trim() {
        "" => Ok(Some(false)),
        "1" | "t" | "T" | "TRUE" | "true" | "True" => Ok(Some(true)),
        "0" | "f" | "F" | "FALSE" | "false" | "False" => Ok(Some(false)),
        other => Err(<D::Error as serde::de::Error>::custom(format!("strconv.ParseBool: parsing {:?}: invalid syntax", other))),
    }
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct subReaderArgsDe {
    #[serde(rename = "FileHeaderInfo", default)]
    FileHeaderInfo: Option<String>,
    #[serde(rename = "RecordDelimiter", default)]
    RecordDelimiter: Option<String>,
    #[serde(rename = "FieldDelimiter", default)]
    FieldDelimiter: Option<String>,
    #[serde(rename = "QuoteCharacter", default)]
    QuoteCharacter: Option<String>,
    #[serde(rename = "QuoteEscapeCharacter", default)]
    QuoteEscapeCharacter: Option<String>,
    #[serde(rename = "Comments", default)]
    Comments: Option<String>,
    #[serde(rename = "AllowQuotedRecordDelimiter", default, deserialize_with = "goBool")]
    AllowQuotedRecordDelimiter: Option<bool>,
}

impl<'de> Deserialize<'de> for ReaderArgs {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        let sub = subReaderArgsDe::deserialize(deserializer)?;
        let bad = |m: String| <D::Error as serde::de::Error>::custom(m);
        let mut args = ReaderArgs {
            FileHeaderInfo: none.to_string(),
            RecordDelimiter: defaultRecordDelimiter.to_string(),
            FieldDelimiter: defaultFieldDelimiter.to_string(),
            QuoteCharacter: defaultQuoteCharacter.to_string(),
            QuoteEscapeCharacter: defaultQuoteEscapeCharacter.to_string(),
            CommentCharacter: defaultCommentCharacter.to_string(),
            AllowQuotedRecordDelimiter: false,
            unmarshaled: true,
        };
        if let Some(s) = sub.FileHeaderInfo {
            let s = s.to_lowercase();
            if s.len() != 0 {
                if s != none && s != r#use && s != ignore {
                    return Err(bad("unsupported FileHeaderInfo".to_string()));
                }
                args.FileHeaderInfo = s;
            }
        }
        if let Some(s) = sub.RecordDelimiter {
            if s.len() != 0 {
                args.RecordDelimiter = s;
            }
        }
        if let Some(s) = sub.FieldDelimiter {
            if s.len() != 0 {
                args.FieldDelimiter = s;
            }
        }
        if let Some(s) = sub.QuoteCharacter {
            if s.chars().count() > 1 {
                return Err(bad(format!("unsupported QuoteCharacter '{}'", s)));
            }
            args.QuoteCharacter = s;
        }
        if let Some(s) = sub.QuoteEscapeCharacter {
            match s.chars().count() {
                0 => {}
                1 => args.QuoteEscapeCharacter = s,
                _ => return Err(bad(format!("unsupported QuoteEscapeCharacter '{}'", s))),
            }
        }
        if let Some(s) = sub.Comments {
            if s.len() != 0 {
                args.CommentCharacter = s;
            }
        }
        if let Some(b) = sub.AllowQuotedRecordDelimiter {
            args.AllowQuotedRecordDelimiter = b;
        }
        Ok(args)
    }
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct subWriterArgsDe {
    #[serde(rename = "QuoteFields", default)]
    QuoteFields: Option<String>,
    #[serde(rename = "RecordDelimiter", default)]
    RecordDelimiter: Option<String>,
    #[serde(rename = "FieldDelimiter", default)]
    FieldDelimiter: Option<String>,
    #[serde(rename = "QuoteCharacter", default)]
    QuoteCharacter: Option<String>,
    #[serde(rename = "QuoteEscapeCharacter", default)]
    QuoteEscapeCharacter: Option<String>,
}

impl<'de> Deserialize<'de> for WriterArgs {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        let sub = subWriterArgsDe::deserialize(deserializer)?;
        let bad = |m: String| <D::Error as serde::de::Error>::custom(m);
        let mut args = WriterArgs {
            QuoteFields: asneeded.to_string(),
            RecordDelimiter: defaultRecordDelimiter.to_string(),
            FieldDelimiter: defaultFieldDelimiter.to_string(),
            QuoteCharacter: defaultQuoteCharacter.to_string(),
            QuoteEscapeCharacter: defaultQuoteCharacter.to_string(),
            unmarshaled: true,
        };
        if let Some(s) = sub.QuoteFields {
            args.QuoteFields = s.to_lowercase();
        }
        if let Some(s) = sub.RecordDelimiter {
            args.RecordDelimiter = s;
        }
        if let Some(s) = sub.FieldDelimiter {
            args.FieldDelimiter = s;
        }
        if let Some(s) = sub.QuoteCharacter {
            match s.chars().count() {
                0 => args.QuoteCharacter = "\x00".to_string(),
                1 => args.QuoteCharacter = s,
                _ => return Err(bad(format!("unsupported QuoteCharacter '{}'", s))),
            }
        }
        if let Some(s) = sub.QuoteEscapeCharacter {
            match s.chars().count() {
                0 => args.QuoteEscapeCharacter = defaultQuoteEscapeCharacter.to_string(),
                1 => args.QuoteEscapeCharacter = s,
                _ => return Err(bad(format!("unsupported QuoteCharacter '{}'", s))),
            }
        }
        Ok(args)
    }
}
