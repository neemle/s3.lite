//! PORT OF go-src/internal/s3select/sql/record.go (142 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use crate::internal::s3select::jstream;

// SelectObjectFormat specifies the format of the underlying data of a JSON record
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SelectObjectFormat {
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
pub struct WriteCSVOpts {
    pub field_delimiter: char,
    pub quote: char,
    pub quote_escape: char,
    pub always_quote: bool,
}

// Record - is a type containing columns and their values.
pub trait Record: std::any::Any + Send {
    // Get returns Ok(None) for Go's (nil, nil).
    fn get_value(&self, name: &str) -> Result<Option<Box<Value>>>;

    // Set a value.
    // Can return a different record type.
    fn set(self: Box<Self>, name: &str, value: Box<Value>) -> Result<Box<dyn Record>>;
    fn write_csv(&self, writer: &mut dyn std::io::Write, options: WriteCSVOpts) -> Result<()>;
    fn write_json(&self, writer: &mut dyn std::io::Write) -> Result<()>;

    // Clone the record and if possible use the destination provided.
    fn duplicate(&self, destination: Option<Box<dyn Record>>) -> Box<dyn Record>;
    fn reset(&mut self);

    // The fields of the record when it is an object: JSON and Parquet records (None for CSV)
    fn kvs(&self) -> Option<&jstream::KVS>;

    // The fields of the record when it comes from JSON input (the only input with a FROM path)
    fn json_kvs(&self) -> Option<&jstream::KVS>;

    // Rust-only helper to emulate Go's `dst.(*T)` type assertions.
    fn into_any(self: Box<Self>) -> Box<dyn std::any::Any>;
}
