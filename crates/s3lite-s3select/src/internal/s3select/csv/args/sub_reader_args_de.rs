use crate::internal::s3select::csv::args::nonempty_char::go_bool;
use anyhow::anyhow;
use crate::prelude::Result;
use serde::Deserialize;
use crate::internal::s3select::xmldecode::{Decoder, Token, XmlErr};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
#[serde(rename = "subReaderArgsDe")]
pub(super) struct SubReaderArgsDe {
    #[serde(rename = "FileHeaderInfo", default)]
    pub(super) file_header_info: Option<String>,
    #[serde(rename = "RecordDelimiter", default)]
    pub(super) record_delimiter: Option<String>,
    #[serde(rename = "FieldDelimiter", default)]
    pub(super) field_delimiter: Option<String>,
    #[serde(rename = "QuoteCharacter", default)]
    pub(super) quote_character: Option<String>,
    #[serde(rename = "QuoteEscapeCharacter", default)]
    pub(super) quote_escape_character: Option<String>,
    #[serde(rename = "Comments", default)]
    pub(super) comments: Option<String>,
    /// read for its syntax check only: the reader does not use it
    #[serde(rename = "AllowQuotedRecordDelimiter", default, deserialize_with = "go_bool")]
    pub(super) _allow_quoted_record_delimiter: (),
}
