//! PORT OF go-src/internal/s3select/csv/args.go (212 lines)
#![warn(unused_must_use)]
use crate::prelude::*;

use crate::internal::s3select::xmldecode::{Decoder, StartElement, Token, XmlErr};

// Copyright (c) 2015-2021 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
// (GNU AGPLv3, see original source header)

pub const none: &str = "none";
pub const r#use: &str = "use";
pub const ignore: &str = "ignore";

pub(crate) const defaultRecordDelimiter: &str = "\n";
pub(crate) const defaultFieldDelimiter: &str = ",";
pub(crate) const defaultQuoteCharacter: &str = "\"";
pub(crate) const defaultQuoteEscapeCharacter: &str = "\"";
pub(crate) const defaultCommentCharacter: &str = "#";

pub(crate) const asneeded: &str = "asneeded";

/// ReaderArgs - represents elements inside <InputSerialization><CSV> in request XML.
#[derive(Debug, Clone, Default)]
pub(crate) struct ReaderArgs {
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
    pub fn UnmarshalXML(&mut self, d: &mut Decoder, _start: &StartElement) -> Result<()> {
        let args = self;
        args.reset_defaults();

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

    fn defaults() -> Self {
        ReaderArgs {
            FileHeaderInfo: none.to_string(),
            RecordDelimiter: defaultRecordDelimiter.to_string(),
            FieldDelimiter: defaultFieldDelimiter.to_string(),
            QuoteCharacter: defaultQuoteCharacter.to_string(),
            QuoteEscapeCharacter: defaultQuoteEscapeCharacter.to_string(),
            CommentCharacter: defaultCommentCharacter.to_string(),
            AllowQuotedRecordDelimiter: false,
            unmarshaled: false,
        }
    }

    // every option back to its default; the `unmarshaled` flag is left as it is
    fn reset_defaults(&mut self) {
        *self = ReaderArgs { unmarshaled: self.unmarshaled, ..Self::defaults() };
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
            "RecordDelimiter" => Ok(set_if_nonempty(&mut self.RecordDelimiter, Some(s))),
            "FieldDelimiter" => Ok(set_if_nonempty(&mut self.FieldDelimiter, Some(s))),
            "QuoteCharacter" => self.setQuoteCharacter(s),
            "QuoteEscapeCharacter" => self.setQuoteEscapeCharacter(s),
            "Comments" => Ok(set_if_nonempty(&mut self.CommentCharacter, Some(s))),
            _ => Err(anyhow!("unrecognized option")),
        }
    }

    fn setQuoteCharacter(&mut self, s: String) -> Result<()> {
        if s.chars().count() > 1 {
            return Err(anyhow!("unsupported QuoteCharacter '{s}'"));
        }
        self.QuoteCharacter = s;
        Ok(())
    }

    // applies the options of a serde-decoded <CSV> element on top of the defaults
    fn apply_sub(&mut self, sub: subReaderArgsDe) -> Result<()> {
        if let Some(s) = sub.FileHeaderInfo {
            self.setFileHeaderInfo(s)?;
        }
        set_if_nonempty(&mut self.RecordDelimiter, sub.RecordDelimiter);
        set_if_nonempty(&mut self.FieldDelimiter, sub.FieldDelimiter);
        if let Some(s) = sub.QuoteCharacter {
            self.setQuoteCharacter(s)?;
        }
        if let Some(s) = sub.QuoteEscapeCharacter {
            self.setQuoteEscapeCharacter(s)?;
        }
        set_if_nonempty(&mut self.CommentCharacter, sub.Comments);
        if let Some(b) = sub.AllowQuotedRecordDelimiter {
            self.AllowQuotedRecordDelimiter = b;
        }
        Ok(())
    }

    fn setFileHeaderInfo(&mut self, s: String) -> Result<()> {
        let s = s.to_lowercase();
        if !s.is_empty() {
            if s != none && s != r#use && s != ignore {
                return Err(anyhow!("unsupported FileHeaderInfo"));
            }
            self.FileHeaderInfo = s;
        }
        Ok(())
    }

    fn setQuoteEscapeCharacter(&mut self, s: String) -> Result<()> {
        self.QuoteEscapeCharacter = single_char_or(s, defaultQuoteEscapeCharacter, "QuoteEscapeCharacter")?;
        Ok(())
    }
}

// the new value when it is present and not empty, otherwise `dst` keeps what it has
fn set_if_nonempty(dst: &mut String, value: Option<String>) {
    if let Some(s) = value
        && !s.is_empty()
    {
        *dst = s;
    }
}

// a single-character option: empty text selects `empty`, more than one character is an error naming `what`
fn single_char_or(s: String, empty: &str, what: &str) -> Result<String> {
    match s.chars().count() {
        0 => Ok(empty.to_string()),
        1 => Ok(s),
        _ => Err(anyhow!("unsupported {what} '{s}'")),
    }
}

/// WriterArgs - represents elements inside <OutputSerialization><CSV/> in request XML.
#[derive(Debug, Clone, Default)]
pub(crate) struct WriterArgs {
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
    pub fn UnmarshalXML(&mut self, d: &mut Decoder, _start: &StartElement) -> Result<()> {
        let args = self;
        args.reset_defaults();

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

    fn defaults() -> Self {
        WriterArgs {
            QuoteFields: asneeded.to_string(),
            RecordDelimiter: defaultRecordDelimiter.to_string(),
            FieldDelimiter: defaultFieldDelimiter.to_string(),
            QuoteCharacter: defaultQuoteCharacter.to_string(),
            QuoteEscapeCharacter: defaultQuoteCharacter.to_string(),
            unmarshaled: false,
        }
    }

    // every option back to its default; the `unmarshaled` flag is left as it is
    fn reset_defaults(&mut self) {
        *self = WriterArgs { unmarshaled: self.unmarshaled, ..Self::defaults() };
    }

    fn element(&mut self, tag: &str, s: String) -> Result<()> {
        match tag {
            "QuoteFields" => self.QuoteFields = s.to_lowercase(),
            "RecordDelimiter" => self.RecordDelimiter = s,
            "FieldDelimiter" => self.FieldDelimiter = s,
            "QuoteCharacter" => self.QuoteCharacter = single_char_or(s, "\x00", "QuoteCharacter")?,
            // the message names QuoteCharacter for the escape option too (as the original does)
            "QuoteEscapeCharacter" => {
                self.QuoteEscapeCharacter = single_char_or(s, defaultQuoteEscapeCharacter, "QuoteCharacter")?
            }
            _ => return Err(anyhow!("unrecognized option")),
        }
        Ok(())
    }

    // applies the options of a serde-decoded <CSV> element on top of the defaults
    fn apply_sub(&mut self, sub: subWriterArgsDe) -> Result<()> {
        if let Some(s) = sub.QuoteFields {
            self.element("QuoteFields", s)?;
        }
        if let Some(s) = sub.RecordDelimiter {
            self.RecordDelimiter = s;
        }
        if let Some(s) = sub.FieldDelimiter {
            self.FieldDelimiter = s;
        }
        if let Some(s) = sub.QuoteCharacter {
            self.element("QuoteCharacter", s)?;
        }
        if let Some(s) = sub.QuoteEscapeCharacter {
            self.element("QuoteEscapeCharacter", s)?;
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
        other => Err(<D::Error as serde::de::Error>::custom(format!("strconv.ParseBool: parsing {other:?}: invalid syntax"))),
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
        let mut args = ReaderArgs { unmarshaled: true, ..ReaderArgs::defaults() };
        args.apply_sub(sub).map_err(|e| <D::Error as serde::de::Error>::custom(e.to_string()))?;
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
        let mut args = WriterArgs { unmarshaled: true, ..WriterArgs::defaults() };
        args.apply_sub(sub).map_err(|e| <D::Error as serde::de::Error>::custom(e.to_string()))?;
        Ok(args)
    }
}
