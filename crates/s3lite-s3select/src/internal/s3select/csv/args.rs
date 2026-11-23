//! PORT OF go-src/internal/s3select/csv/args.go (212 lines)
#![warn(unused_must_use)]
use anyhow::anyhow;
use crate::prelude::Result;
use serde::Deserialize;
use base64::Engine as _;

use crate::internal::s3select::xmldecode::{Decoder, Token, XmlErr};

// Copyright (c) 2015-2021 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
// (GNU AGPLv3, see original source header)

const DEFAULT_RECORD_DELIMITER: &str = "\n";
const DEFAULT_FIELD_DELIMITER: char = ',';
const DEFAULT_QUOTE_CHARACTER: char = '"';
const DEFAULT_COMMENT_CHARACTER: char = '#';
/// What an empty QuoteCharacter of the output means: no quote character at all.
const NO_QUOTE_CHARACTER: char = '\0';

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
    fn from_text(text: &str) -> Result<FileHeaderInfo> {
        match text.to_lowercase().as_str() {
            "none" => Ok(FileHeaderInfo::None),
            "use" => Ok(FileHeaderInfo::Use),
            "ignore" => Ok(FileHeaderInfo::Ignore),
            _ => Err(anyhow!("unsupported FileHeaderInfo")),
        }
    }
}

/// ReaderArgs - represents elements inside <InputSerialization><CSV> in request XML.
#[derive(Debug, Clone)]
pub(crate) struct ReaderArgs {
    pub file_header_info: FileHeaderInfo,
    pub record_delimiter: String,
    pub field_delimiter: char,
    /// None: the input has no quote character
    pub quote_character: Option<char>,
    pub quote_escape_character: char,
    pub comment_character: char,
}

impl Default for ReaderArgs {
    fn default() -> Self {
        ReaderArgs {
            file_header_info: FileHeaderInfo::None,
            record_delimiter: DEFAULT_RECORD_DELIMITER.to_string(),
            field_delimiter: DEFAULT_FIELD_DELIMITER,
            quote_character: Some(DEFAULT_QUOTE_CHARACTER),
            quote_escape_character: DEFAULT_QUOTE_CHARACTER,
            comment_character: DEFAULT_COMMENT_CHARACTER,
        }
    }
}

impl ReaderArgs {
    /// UnmarshalXML - decodes the child elements of <CSV> from the token stream.
    pub(crate) fn from_tokens(decoder: &mut Decoder) -> Result<ReaderArgs> {
        let mut args = ReaderArgs::default();
        loop {
            // Read tokens from the XML document in a stream.
            let token = match decoder.token() {
                Ok(token) => token,
                Err(XmlErr::Eof) => break,
                Err(error) => return Err(error.into()),
            };

            if let Token::StartElement(start) = token {
                args.element(decoder, &start.name.local)?;
            }
        }
        Ok(args)
    }

    // one child element of <CSV>: the element is decoded first, then its name decides what the text means
    fn element(&mut self, decoder: &mut Decoder, name: &str) -> Result<()> {
        if name == "AllowQuotedRecordDelimiter" {
            // read for its syntax check only: the reader does not use it
            decoder.decode_bool()?;
            return Ok(());
        }
        let text = decoder.decode_string()?;
        match name {
            "FileHeaderInfo" => self.set_file_header_info(&text),
            "RecordDelimiter" => Ok(set_if_nonempty(&mut self.record_delimiter, Some(text))),
            "FieldDelimiter" => Ok(set_first_char(&mut self.field_delimiter, Some(&text))),
            "QuoteCharacter" => self.set_quote_character(&text),
            "QuoteEscapeCharacter" => self.set_quote_escape_character(&text),
            "Comments" => Ok(set_first_char(&mut self.comment_character, Some(&text))),
            _ => Err(anyhow!("unrecognized option")),
        }
    }

    fn set_quote_character(&mut self, text: &str) -> Result<()> {
        if text.chars().count() > 1 {
            return Err(anyhow!("unsupported QuoteCharacter '{text}'"));
        }
        self.quote_character = text.chars().next();
        Ok(())
    }

    // applies the options of a serde-decoded <CSV> element on top of the defaults
    fn apply_sub(&mut self, sub: SubReaderArgsDe) -> Result<()> {
        if let Some(info) = sub.file_header_info {
            self.set_file_header_info(&info)?;
        }
        set_if_nonempty(&mut self.record_delimiter, sub.record_delimiter);
        set_first_char(&mut self.field_delimiter, sub.field_delimiter.as_deref());
        if let Some(quote) = sub.quote_character {
            self.set_quote_character(&quote)?;
        }
        if let Some(escape) = sub.quote_escape_character {
            self.set_quote_escape_character(&escape)?;
        }
        set_first_char(&mut self.comment_character, sub.comments.as_deref());
        Ok(())
    }

    // an empty text leaves the setting as it is
    fn set_file_header_info(&mut self, text: &str) -> Result<()> {
        if !text.is_empty() {
            self.file_header_info = FileHeaderInfo::from_text(text)?;
        }
        Ok(())
    }

    fn set_quote_escape_character(&mut self, text: &str) -> Result<()> {
        self.quote_escape_character = single_char_or(text, DEFAULT_QUOTE_CHARACTER, "QuoteEscapeCharacter")?;
        Ok(())
    }
}

// the new value when it is present and not empty, otherwise `destination` keeps what it has
fn set_if_nonempty(destination: &mut String, value: Option<String>) {
    if let Some(text) = value
        && !text.is_empty()
    {
        *destination = text;
    }
}

// the first character of the text when there is one, otherwise `destination` keeps what it has
fn set_first_char(destination: &mut char, text: Option<&str>) {
    if let Some(first) = text.and_then(|text| text.chars().next()) {
        *destination = first;
    }
}

// a single-character option: empty text selects `empty`, more than one character is an error naming `what`
fn single_char_or(text: &str, empty: char, what: &str) -> Result<char> {
    let mut characters = text.chars();
    match (characters.next(), characters.next()) {
        (None, _) => Ok(empty),
        (Some(single), None) => Ok(single),
        (Some(_), Some(_)) => Err(anyhow!("unsupported {what} '{text}'")),
    }
}

/// WriterArgs - represents elements inside <OutputSerialization><CSV/> in request XML.
#[derive(Debug, Clone)]
pub(crate) struct WriterArgs {
    /// QuoteFields is ALWAYS: every field is quoted (otherwise only the fields that need it)
    pub always_quote: bool,
    pub record_delimiter: String,
    /// None: an empty FieldDelimiter, which makes writing a record fail like the Go server's index out of range
    pub field_delimiter: Option<char>,
    pub quote_character: char,
    pub quote_escape_character: char,
}

impl Default for WriterArgs {
    fn default() -> Self {
        WriterArgs {
            always_quote: false,
            record_delimiter: DEFAULT_RECORD_DELIMITER.to_string(),
            field_delimiter: Some(DEFAULT_FIELD_DELIMITER),
            quote_character: DEFAULT_QUOTE_CHARACTER,
            quote_escape_character: DEFAULT_QUOTE_CHARACTER,
        }
    }
}

impl WriterArgs {
    /// UnmarshalXML - decodes the child elements of <CSV> from the token stream.
    pub(crate) fn from_tokens(decoder: &mut Decoder) -> Result<WriterArgs> {
        let mut args = WriterArgs::default();
        loop {
            // Read tokens from the XML document in a stream.
            let token = match decoder.token() {
                Ok(token) => token,
                Err(XmlErr::Eof) => break,
                Err(error) => return Err(error.into()),
            };

            if let Token::StartElement(start) = token {
                let text = decoder.decode_string()?;
                args.element(&start.name.local, &text)?;
            }
        }
        Ok(args)
    }

    fn element(&mut self, tag: &str, text: &str) -> Result<()> {
        match tag {
            "QuoteFields" => self.set_quote_fields(text),
            "RecordDelimiter" => self.record_delimiter = text.to_string(),
            "FieldDelimiter" => self.set_field_delimiter(text),
            "QuoteCharacter" => self.quote_character = single_char_or(text, NO_QUOTE_CHARACTER, "QuoteCharacter")?,
            // the message names QuoteCharacter for the escape option too (as the original does)
            "QuoteEscapeCharacter" => self.quote_escape_character = single_char_or(text, DEFAULT_QUOTE_CHARACTER, "QuoteCharacter")?,
            _ => return Err(anyhow!("unrecognized option")),
        }
        Ok(())
    }

    fn set_quote_fields(&mut self, policy: &str) {
        self.always_quote = policy.eq_ignore_ascii_case("always");
    }

    fn set_field_delimiter(&mut self, text: &str) {
        self.field_delimiter = text.chars().next();
    }

    // applies the options of a serde-decoded <CSV> element on top of the defaults
    fn apply_sub(&mut self, sub: SubWriterArgsDe) -> Result<()> {
        if let Some(policy) = sub.quote_fields {
            self.set_quote_fields(&policy);
        }
        if let Some(delimiter) = sub.record_delimiter {
            self.record_delimiter = delimiter;
        }
        if let Some(delimiter) = sub.field_delimiter {
            self.set_field_delimiter(&delimiter);
        }
        if let Some(quote) = sub.quote_character {
            self.element("QuoteCharacter", &quote)?;
        }
        if let Some(escape) = sub.quote_escape_character {
            self.element("QuoteEscapeCharacter", &escape)?;
        }
        Ok(())
    }
}

// serde based decoding (used through the restore request decoder; mirrors the token stream decoding above).
// goBool - encoding/xml's bool decoding checked for its syntax: empty text is false, anything else goes through
// strconv.ParseBool
fn go_bool<'de, D: serde::Deserializer<'de>>(deserializer: D) -> std::result::Result<(), D::Error> {
    Option::<String>::deserialize(deserializer).and_then(|text| match text.unwrap_or_default().trim() {
        "" | "0" | "f" | "F" | "FALSE" | "false" | "False" | "1" | "t" | "T" | "TRUE" | "true" | "True" => Ok(()),
        other => Err(<D::Error as serde::de::Error>::custom(format!("strconv.ParseBool: parsing {other:?}: invalid syntax"))),
    })
}

#[derive(Deserialize)]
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
    /// read for its syntax check only: the reader does not use it
    #[serde(rename = "AllowQuotedRecordDelimiter", default, deserialize_with = "go_bool")]
    _allow_quoted_record_delimiter: (),
}

impl<'de> Deserialize<'de> for ReaderArgs {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        SubReaderArgsDe::deserialize(deserializer).and_then(|sub| {
            let mut args = ReaderArgs::default();
            args.apply_sub(sub).map(|()| args).map_err(|error| <D::Error as serde::de::Error>::custom(error.to_string()))
        })
    }
}

#[derive(Deserialize)]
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
        SubWriterArgsDe::deserialize(deserializer).and_then(|sub| {
            let mut args = WriterArgs::default();
            args.apply_sub(sub).map(|()| args).map_err(|error| <D::Error as serde::de::Error>::custom(error.to_string()))
        })
    }
}
