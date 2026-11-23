//! PORT OF go-src/internal/s3select/sql/record.go (142 lines)
#![warn(unused_must_use)]
use crate::internal::s3select::sql::value::Value;
use crate::prelude::Result;
use base64::Engine as _;

use crate::internal::s3select::jstream;

// SelectObjectFormat specifies the format of the underlying data of a JSON record
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum SelectObjectFormat {
    // unknown format (default value)
    #[default]
    Unknown,
    // JSON format
    Json,
    // Parquet format
    Parquet,
}

pub(crate) const SELECT_FMT_UNKNOWN: SelectObjectFormat = SelectObjectFormat::Unknown;
pub(crate) const SELECT_FMT_JSON: SelectObjectFormat = SelectObjectFormat::Json;
pub(crate) const SELECT_FMT_PARQUET: SelectObjectFormat = SelectObjectFormat::Parquet;

// WriteCSVOpts - encapsulates options for Select CSV output
#[derive(Debug, Clone, Default)]
pub(crate) struct WriteCSVOpts {
    pub field_delimiter: char,
    pub quote: char,
    pub quote_escape: char,
    pub always_quote: bool,
}

// Record - is a type containing columns and their values.
pub trait Record: std::any::Any + Send {
    // Set a value.
    // Can return a different record type.
    fn set(self: Box<Self>, name: &str, value: Box<Value>) -> Box<dyn Record>;
    // appends the record as a CSV line to `out`; the error is a field delimiter that csv cannot write
    fn write_csv(&self, out: &mut Vec<u8>, options: WriteCSVOpts) -> Result<()>;
    // appends the record as a JSON object and a newline to `out`
    fn write_json(&self, out: &mut Vec<u8>);

    // Clone the record and if possible use the destination provided.
    fn duplicate(&self, destination: Option<Box<dyn Record>>) -> Box<dyn Record>;
    fn reset(&mut self);

    // How the columns of the record are found: by key in the object of a JSON or Parquet record, by name or position
    // in a CSV record
    fn fields(&self) -> Fields<'_>;

    // The fields of the record when it comes from JSON input (the only input with a FROM path)
    fn json_kvs(&self) -> Option<&jstream::KVS>;

    // Rust-only helper to emulate Go's `dst.(*T)` type assertions.
    fn into_any(self: Box<Self>) -> Box<dyn std::any::Any>;
}

// The columns of a record, as the paths of an expression find them.
pub(crate) enum Fields<'a> {
    // the fields of an object
    Object(&'a jstream::KVS),
    // the columns of a record that has no structure
    Columns(&'a dyn Columns),
}

// The record of a CSV object: its columns are found by name, or by position (_1, _2, ...).
pub(crate) trait Columns {
    // the value of a column: null when the record has no such field
    fn get_value(&self, name: &str) -> Result<Box<Value>>;
}
