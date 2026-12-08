use crate::internal::s3select::csv::args::nonempty_char::wire_bool;
use serde::Deserialize;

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
    #[serde(rename = "AllowQuotedRecordDelimiter", default, deserialize_with = "wire_bool")]
    pub(super) _allow_quoted_record_delimiter: (),
}
