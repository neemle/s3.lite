use anyhow::anyhow;
use crate::prelude::Result;
use serde::Deserialize;
use crate::internal::s3select::xmldecode::{Decoder, Token, XmlErr};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
#[serde(rename = "subWriterArgsDe")]
pub(super) struct SubWriterArgsDe {
    #[serde(rename = "QuoteFields", default)]
    pub(super) quote_fields: Option<String>,
    #[serde(rename = "RecordDelimiter", default)]
    pub(super) record_delimiter: Option<String>,
    #[serde(rename = "FieldDelimiter", default)]
    pub(super) field_delimiter: Option<String>,
    #[serde(rename = "QuoteCharacter", default)]
    pub(super) quote_character: Option<String>,
    #[serde(rename = "QuoteEscapeCharacter", default)]
    pub(super) quote_escape_character: Option<String>,
}
