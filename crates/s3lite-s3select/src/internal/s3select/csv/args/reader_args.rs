use anyhow::anyhow;
use crate::prelude::Result;
use serde::Deserialize;
use crate::internal::s3select::xmldecode::{Decoder, Token, XmlErr};
use crate::internal::s3select::csv::args::constants::{DEFAULT_COMMENT_CHARACTER, DEFAULT_FIELD_DELIMITER, DEFAULT_QUOTE_CHARACTER, DEFAULT_RECORD_DELIMITER};
use crate::internal::s3select::csv::args::file_header_info::FileHeaderInfo;
use crate::internal::s3select::csv::args::nonempty_char::{set_first_char, set_if_nonempty, single_char_or};
use crate::internal::s3select::csv::args::sub_reader_args_de::SubReaderArgsDe;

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
    pub(super) fn element(&mut self, decoder: &mut Decoder, name: &str) -> Result<()> {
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
    pub(super) fn apply_sub(&mut self, sub: SubReaderArgsDe) -> Result<()> {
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

impl<'de> Deserialize<'de> for ReaderArgs {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        SubReaderArgsDe::deserialize(deserializer).and_then(|sub| {
            let mut args = ReaderArgs::default();
            args.apply_sub(sub).map(|()| args).map_err(|error| <D::Error as serde::de::Error>::custom(error.to_string()))
        })
    }
}
