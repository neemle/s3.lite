//! PORT OF go-src/internal/s3select/csv/args.go (212 lines)
#![warn(unused_must_use)]
use crate::prelude::*;

use crate::internal::s3select::xmldecode::{Decoder, StartElement, Token, XmlErr};

// Copyright (c) 2015-2021 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
// (GNU AGPLv3, see original source header)

pub const NONE: &str = "none";
pub const USE: &str = "use";
pub const IGNORE: &str = "ignore";

pub(crate) const DEFAULT_RECORD_DELIMITER: &str = "\n";
pub(crate) const DEFAULT_FIELD_DELIMITER: &str = ",";
pub(crate) const DEFAULT_QUOTE_CHARACTER: &str = "\"";
pub(crate) const DEFAULT_QUOTE_ESCAPE_CHARACTER: &str = "\"";
pub(crate) const DEFAULT_COMMENT_CHARACTER: &str = "#";

pub(crate) const ASNEEDED: &str = "asneeded";

/// ReaderArgs - represents elements inside <InputSerialization><CSV> in request XML.
#[derive(Debug, Clone, Default)]
pub(crate) struct ReaderArgs {
    pub file_header_info: String,           // xml:"FileHeaderInfo"
    pub record_delimiter: String,          // xml:"RecordDelimiter"
    pub field_delimiter: String,           // xml:"FieldDelimiter"
    pub quote_character: String,           // xml:"QuoteCharacter"
    pub quote_escape_character: String,     // xml:"QuoteEscapeCharacter"
    pub comment_character: String,         // xml:"Comments"
    pub allow_quoted_record_delimiter: bool, // xml:"AllowQuotedRecordDelimiter"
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
        let args = self;
        args.reset_defaults();

        loop {
            // Read tokens from the XML document in a stream.
            let token = match decoder.token() {
                Ok(token) => token,
                Err(XmlErr::Eof) => break,
                Err(error) => return Err(error.into()),
            };

            if let Token::StartElement(se) = token {
                args.element(decoder, &se)?;
            }
        }

        args.unmarshaled = true;
        Ok(())
    }

    fn defaults() -> Self {
        ReaderArgs {
            file_header_info: NONE.to_string(),
            record_delimiter: DEFAULT_RECORD_DELIMITER.to_string(),
            field_delimiter: DEFAULT_FIELD_DELIMITER.to_string(),
            quote_character: DEFAULT_QUOTE_CHARACTER.to_string(),
            quote_escape_character: DEFAULT_QUOTE_ESCAPE_CHARACTER.to_string(),
            comment_character: DEFAULT_COMMENT_CHARACTER.to_string(),
            allow_quoted_record_delimiter: false,
            unmarshaled: false,
        }
    }

    // every option back to its default; the `unmarshaled` flag is left as it is
    fn reset_defaults(&mut self) {
        *self = ReaderArgs { unmarshaled: self.unmarshaled, ..Self::defaults() };
    }

    // one child element of <CSV>: the element is decoded first, then its name decides what the text means
    fn element(&mut self, decoder: &mut Decoder, se: &StartElement) -> Result<()> {
        if se.name.local == "AllowQuotedRecordDelimiter" {
            self.allow_quoted_record_delimiter = decoder.decode_bool()?;
            return Ok(());
        }
        let text = decoder.decode_string()?;
        match se.name.local.as_str() {
            "FileHeaderInfo" => self.set_file_header_info(text),
            "RecordDelimiter" => Ok(set_if_nonempty(&mut self.record_delimiter, Some(text))),
            "FieldDelimiter" => Ok(set_if_nonempty(&mut self.field_delimiter, Some(text))),
            "QuoteCharacter" => self.set_quote_character(text),
            "QuoteEscapeCharacter" => self.set_quote_escape_character(text),
            "Comments" => Ok(set_if_nonempty(&mut self.comment_character, Some(text))),
            _ => Err(anyhow!("unrecognized option")),
        }
    }

    fn set_quote_character(&mut self, text: String) -> Result<()> {
        if text.chars().count() > 1 {
            return Err(anyhow!("unsupported QuoteCharacter '{text}'"));
        }
        self.quote_character = text;
        Ok(())
    }

    // applies the options of a serde-decoded <CSV> element on top of the defaults
    fn apply_sub(&mut self, sub: SubReaderArgsDe) -> Result<()> {
        if let Some(info) = sub.file_header_info {
            self.set_file_header_info(info)?;
        }
        set_if_nonempty(&mut self.record_delimiter, sub.record_delimiter);
        set_if_nonempty(&mut self.field_delimiter, sub.field_delimiter);
        if let Some(quote) = sub.quote_character {
            self.set_quote_character(quote)?;
        }
        if let Some(escape) = sub.quote_escape_character {
            self.set_quote_escape_character(escape)?;
        }
        set_if_nonempty(&mut self.comment_character, sub.comments);
        if let Some(allowed) = sub.allow_quoted_record_delimiter {
            self.allow_quoted_record_delimiter = allowed;
        }
        Ok(())
    }

    fn set_file_header_info(&mut self, text: String) -> Result<()> {
        let text = text.to_lowercase();
        if !text.is_empty() {
            if text != NONE && text != USE && text != IGNORE {
                return Err(anyhow!("unsupported FileHeaderInfo"));
            }
            self.file_header_info = text;
        }
        Ok(())
    }

    fn set_quote_escape_character(&mut self, text: String) -> Result<()> {
        self.quote_escape_character = single_char_or(text, DEFAULT_QUOTE_ESCAPE_CHARACTER, "QuoteEscapeCharacter")?;
        Ok(())
    }
}

// the new value when it is present and not empty, otherwise `dst` keeps what it has
fn set_if_nonempty(destination: &mut String, value: Option<String>) {
    if let Some(text) = value
        && !text.is_empty()
    {
        *destination = text;
    }
}

// a single-character option: empty text selects `empty`, more than one character is an error naming `what`
fn single_char_or(text: String, empty: &str, what: &str) -> Result<String> {
    match text.chars().count() {
        0 => Ok(empty.to_string()),
        1 => Ok(text),
        _ => Err(anyhow!("unsupported {what} '{text}'")),
    }
}

/// WriterArgs - represents elements inside <OutputSerialization><CSV/> in request XML.
#[derive(Debug, Clone, Default)]
pub(crate) struct WriterArgs {
    pub quote_fields: String,          // xml:"QuoteFields"
    pub record_delimiter: String,      // xml:"RecordDelimiter"
    pub field_delimiter: String,       // xml:"FieldDelimiter"
    pub quote_character: String,       // xml:"QuoteCharacter"
    pub quote_escape_character: String, // xml:"QuoteEscapeCharacter"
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
        let args = self;
        args.reset_defaults();

        loop {
            // Read tokens from the XML document in a stream.
            let token = match decoder.token() {
                Ok(token) => token,
                Err(XmlErr::Eof) => break,
                Err(error) => return Err(error.into()),
            };

            if let Token::StartElement(se) = token {
                let text = decoder.decode_string()?;
                args.element(&se.name.local, text)?;
            }
        }

        args.unmarshaled = true;
        Ok(())
    }

    fn defaults() -> Self {
        WriterArgs {
            quote_fields: ASNEEDED.to_string(),
            record_delimiter: DEFAULT_RECORD_DELIMITER.to_string(),
            field_delimiter: DEFAULT_FIELD_DELIMITER.to_string(),
            quote_character: DEFAULT_QUOTE_CHARACTER.to_string(),
            quote_escape_character: DEFAULT_QUOTE_CHARACTER.to_string(),
            unmarshaled: false,
        }
    }

    // every option back to its default; the `unmarshaled` flag is left as it is
    fn reset_defaults(&mut self) {
        *self = WriterArgs { unmarshaled: self.unmarshaled, ..Self::defaults() };
    }

    fn element(&mut self, tag: &str, text: String) -> Result<()> {
        match tag {
            "QuoteFields" => self.quote_fields = text.to_lowercase(),
            "RecordDelimiter" => self.record_delimiter = text,
            "FieldDelimiter" => self.field_delimiter = text,
            "QuoteCharacter" => self.quote_character = single_char_or(text, "\x00", "QuoteCharacter")?,
            // the message names QuoteCharacter for the escape option too (as the original does)
            "QuoteEscapeCharacter" => {
                self.quote_escape_character = single_char_or(text, DEFAULT_QUOTE_ESCAPE_CHARACTER, "QuoteCharacter")?
            }
            _ => return Err(anyhow!("unrecognized option")),
        }
        Ok(())
    }

    // applies the options of a serde-decoded <CSV> element on top of the defaults
    fn apply_sub(&mut self, sub: SubWriterArgsDe) -> Result<()> {
        if let Some(policy) = sub.quote_fields {
            self.element("QuoteFields", policy)?;
        }
        if let Some(delimiter) = sub.record_delimiter {
            self.record_delimiter = delimiter;
        }
        if let Some(delimiter) = sub.field_delimiter {
            self.field_delimiter = delimiter;
        }
        if let Some(quote) = sub.quote_character {
            self.element("QuoteCharacter", quote)?;
        }
        if let Some(escape) = sub.quote_escape_character {
            self.element("QuoteEscapeCharacter", escape)?;
        }
        Ok(())
    }
}

// serde based decoding (used through the select request decoder; mirrors UnmarshalXML above).
// goBool - encoding/xml's bool decoding: empty text is false, anything else goes through strconv.ParseBool
fn go_bool<'de, D: serde::Deserializer<'de>>(deserializer: D) -> std::result::Result<Option<bool>, D::Error> {
    let Some(text) = Option::<String>::deserialize(deserializer)? else {
        return Ok(None);
    };
    match text.trim() {
        "" => Ok(Some(false)),
        "1" | "t" | "T" | "TRUE" | "true" | "True" => Ok(Some(true)),
        "0" | "f" | "F" | "FALSE" | "false" | "False" => Ok(Some(false)),
        other => Err(<D::Error as serde::de::Error>::custom(format!("strconv.ParseBool: parsing {other:?}: invalid syntax"))),
    }
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
#[serde(rename = "subReaderArgsDe")]
struct SubReaderArgsDe {
    #[serde(rename = "FileHeaderInfo", default)]
    file_header_info: Option<String>,
    #[serde(rename = "RecordDelimiter", default)]
    record_delimiter: Option<String>,
    #[serde(rename = "FieldDelimiter", default)]
    field_delimiter: Option<String>,
    #[serde(rename = "QuoteCharacter", default)]
    quote_character: Option<String>,
    #[serde(rename = "QuoteEscapeCharacter", default)]
    quote_escape_character: Option<String>,
    #[serde(rename = "Comments", default)]
    comments: Option<String>,
    #[serde(rename = "AllowQuotedRecordDelimiter", default, deserialize_with = "go_bool")]
    allow_quoted_record_delimiter: Option<bool>,
}

impl<'de> Deserialize<'de> for ReaderArgs {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        let sub = SubReaderArgsDe::deserialize(deserializer)?;
        let mut args = ReaderArgs { unmarshaled: true, ..ReaderArgs::defaults() };
        args.apply_sub(sub).map_err(|error| <D::Error as serde::de::Error>::custom(error.to_string()))?;
        Ok(args)
    }
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
#[serde(rename = "subWriterArgsDe")]
struct SubWriterArgsDe {
    #[serde(rename = "QuoteFields", default)]
    quote_fields: Option<String>,
    #[serde(rename = "RecordDelimiter", default)]
    record_delimiter: Option<String>,
    #[serde(rename = "FieldDelimiter", default)]
    field_delimiter: Option<String>,
    #[serde(rename = "QuoteCharacter", default)]
    quote_character: Option<String>,
    #[serde(rename = "QuoteEscapeCharacter", default)]
    quote_escape_character: Option<String>,
}

impl<'de> Deserialize<'de> for WriterArgs {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        let sub = SubWriterArgsDe::deserialize(deserializer)?;
        let mut args = WriterArgs { unmarshaled: true, ..WriterArgs::defaults() };
        args.apply_sub(sub).map_err(|error| <D::Error as serde::de::Error>::custom(error.to_string()))?;
        Ok(args)
    }
}
