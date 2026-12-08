use anyhow::anyhow;
use crate::prelude::Result;
use serde::Deserialize;
use crate::internal::s3select::xmldecode::{Decoder, Token, XmlErr};
use crate::internal::s3select::csv::args::constants::{DEFAULT_FIELD_DELIMITER, DEFAULT_QUOTE_CHARACTER, DEFAULT_RECORD_DELIMITER, NO_QUOTE_CHARACTER};
use crate::internal::s3select::csv::args::nonempty_char::single_char_or;
use crate::internal::s3select::csv::args::sub_writer_args_de::SubWriterArgsDe;

/// WriterArgs - represents elements inside <OutputSerialization><CSV/> in request XML.
#[derive(Debug, Clone)]
pub(crate) struct WriterArgs {
    /// QuoteFields is ALWAYS: every field is quoted (otherwise only the fields that need it)
    pub always_quote: bool,
    pub record_delimiter: String,
    /// None: an empty FieldDelimiter, which makes writing a record fail like the reference server's index out
    /// of range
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

pub(super) fn element(&mut self, tag: &str, text: &str) -> Result<()> {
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
    pub(super) fn apply_sub(&mut self, sub: SubWriterArgsDe) -> Result<()> {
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

impl<'de> Deserialize<'de> for WriterArgs {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        SubWriterArgsDe::deserialize(deserializer).and_then(|sub| {
            let mut args = WriterArgs::default();
            args.apply_sub(sub).map(|()| args).map_err(|error| <D::Error as serde::de::Error>::custom(error.to_string()))
        })
    }
}
