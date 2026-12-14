//! The rows of a parquet file as records: every kind of column, the annotations that make a timestamp, groups, optional and
//! repeated columns, the end of the rows, and what a file that is not parquet, is cut short or is damaged does.
use super::*;
use ::parquet::data_type::{BoolType, ByteArray, ByteArrayType, DataType, DoubleType, FloatType, Int32Type, Int64Type};
use ::parquet::file::properties::WriterProperties;
use ::parquet::file::writer::{SerializedFileWriter, SerializedRowGroupWriter};
use ::parquet::schema::parser::parse_message_type;
use serde_json::{json, Value};
use std::io::{Cursor, Read, Seek, SeekFrom};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

#[macro_use]
#[path = "reader_tests/reader_columns.rs"]
mod reader_columns;
#[path = "reader_tests/reader_damaged_files.rs"]
mod reader_damaged_files;
use reader_columns::{open, put, rows, text};
