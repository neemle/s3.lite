//! PORT OF go-src/internal/s3select/parquet/reader.go (142 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// Copyright (c) 2015-2021 MinIO, Inc. (AGPLv3, see go-src)

use crate::vendor::parquetgo;
use crate::vendor::parquetgo::parquet as parquettypes;
use crate::internal::s3select::json as jsonfmt;
use crate::internal::s3select::jstream;
use crate::internal::s3select::sql;

// Reader implements reading records from parquet input.
pub struct Reader {
    pub closer: Box<dyn crate::internal::s3select::ReadSeekCloser>,
    pub(crate) file_reader: parquetgo::FileReader,
}

// NewParquetReader creates a Reader2 from a io.ReadSeekCloser.
pub(crate) fn new_parquet_reader(rsc: Box<dyn crate::internal::s3select::ReadSeekCloser>, _: Option<&ReaderArgs>) -> Result<Reader> {
    let mut rsc = rsc;
    let fr = match (|| -> Result<parquetgo::FileReader> {
        // Load the whole content (the parquet reader works on an in-memory buffer).
        std::io::Seek::seek(&mut rsc, std::io::SeekFrom::Start(0))?;
        let mut buffer: Vec<u8> = Vec::new();
        std::io::Read::read_to_end(&mut *rsc, &mut buffer)?;
        parquetgo::new_file_reader_from_bytes(buffer)
    })() {
        Ok(fr) => fr,
        Err(error) => return Err(err_parquet_parsing_error(error).into()),
    };

    Ok(Reader { closer: rsc, file_reader: fr })
}

impl Reader {
    pub fn close(&mut self) -> Result<()> {
        self.closer.close()
    }

    // Read returns io.EOF (as an anyhow error, see s3lite_rt::io::EOF) at end of input.
    pub fn read_into(&mut self, destination: Option<Box<dyn sql::Record>>) -> Result<Box<dyn sql::Record>> {
        let next_row = match self.file_reader.next_row() {
            Ok(reader) => reader,
            Err(error) if s3lite_errkit::is_stream_end(&error) => return Err(error),
            Err(error) => return Err(err_parquet_parsing_error(error).into()),
        };

        let kvs = self.row_to_kvs(&next_row)?;

        // Reuse destination if we can.
        let mut dst_rec = jsonfmt::reuse_record(destination);
        dst_rec.select_format = sql::SELECT_FMT_PARQUET;
        dst_rec.kvs = kvs;
        Ok(dst_rec)
    }

    // the record of one row: every column in schema order, null for the columns the row has no value for
    fn row_to_kvs(&self, next_row: &HashMap<String, parquetgo::Value>) -> Result<jstream::KVS> {
        let mut kvs = jstream::KVS::default();
        for col in self.file_reader.columns() {
            let mut value: sql::Any = None;
            if let Some(column_value) = next_row.get(&col.flat_name()) {
                value = convert_from_annotation(col.element(), column_value).map_err(err_parquet_parsing_error)?;
            }
            kvs.0.push(jstream::KV { key: col.flat_name(), value: sql::any_to_json(&value) });
        }
        Ok(kvs)
    }
}

// convertFromAnnotation - converts values based on the Parquet column's type
// annotations. LogicalType annotations if present override the deprecated
// ConvertedType annotations. Ref:
// https://github.com/apache/parquet-format/blob/master/LogicalTypes.md
pub(crate) fn convert_from_annotation(se: Option<&parquettypes::SchemaElement>, value: &parquetgo::Value) -> Result<sql::Any> {
    let Some(se) = se else { return Ok(value.to_any()) };

    match value {
        // TODO: only strings are supported in s3select output (not
        // binary arrays) - perhaps we need to check the annotation to
        // ensure it's UTF8 encoded.
        parquetgo::Value::Bytes(val) => Ok(Some(Arc::new(String::from_utf8_lossy(val).into_owned()))),
        // TODO: This is returned for the parquet INT96 type. We just
        // treat it same as []byte (but AWS S3 treats it as a large int)
        // - fix this later.
        parquetgo::Value::Int96(val) => Ok(Some(Arc::new(String::from_utf8_lossy(&val[..]).into_owned()))),
        parquetgo::Value::Int32(val) => Ok(convert_int32(se, *val as i64)),
        parquetgo::Value::Int64(val) => convert_int64(se, *val),
        parquetgo::Value::Float32(val) => Ok(Some(Arc::new(*val as f64))),
        _ => Ok(value.to_any()),
    }
}

// an INT32 column: a DATE annotation makes it a timestamp (days since the epoch), otherwise it stays an integer
fn convert_int32(se: &parquettypes::SchemaElement, value: i64) -> sql::Any {
    let is_date = match se.get_logical_type() {
        Some(logical_type) => logical_type.is_set_date(),
        None => se.get_converted_type() == parquettypes::CONVERTED_TYPE_DATE,
    };
    if !is_date {
        return Some(Arc::new(value));
    }
    let date = chrono::DateTime::from_timestamp(60 * 60 * 24 * value, 0).unwrap().fixed_offset();
    Some(Arc::new(sql::format_sql_timestamp(date)))
}

// an INT64 column: a timestamp annotation makes it a timestamp, otherwise it stays an integer
fn convert_int64(se: &parquettypes::SchemaElement, value: i64) -> Result<sql::Any> {
    let Some(logical_type) = se.get_logical_type() else { return Ok(Some(Arc::new(value))) };
    match logical_type.get_timestamp() {
        Some(ts) => logical_timestamp(&ts, value),
        None => Ok(converted_timestamp(se, value)),
    }
}

// the timestamp (since the epoch) after `duration`, in the SQL timestamp format
fn timestamp_after_epoch(duration: chrono::Duration) -> sql::Any {
    let at = (chrono::DateTime::from_timestamp(0, 0).unwrap() + duration).fixed_offset();
    Some(Arc::new(sql::format_sql_timestamp(at)))
}

// a TIMESTAMP logical type; only UTC normalized timestamps are supported, others stay integers.
fn logical_timestamp(ts: &parquettypes::TimestampType, value: i64) -> Result<sql::Any> {
    if !ts.is_adjusted_to_utc {
        return Ok(Some(Arc::new(value)));
    }
    let duration = if ts.unit.is_set_nanos() {
        chrono::Duration::nanoseconds(value)
    } else if ts.unit.is_set_millis() {
        chrono::Duration::milliseconds(value)
    } else if ts.unit.is_set_micros() {
        chrono::Duration::microseconds(value)
    } else {
        return Err(anyhow!("Invalid LogicalType annotation found"));
    };
    Ok(timestamp_after_epoch(duration))
}

// the deprecated TIMESTAMP_MILLIS / TIMESTAMP_MICROS converted types
fn converted_timestamp(se: &parquettypes::SchemaElement, value: i64) -> sql::Any {
    let converted = se.get_converted_type();
    if converted == parquettypes::CONVERTED_TYPE_TIMESTAMP_MILLIS {
        return timestamp_after_epoch(chrono::Duration::milliseconds(value));
    }
    if converted == parquettypes::CONVERTED_TYPE_TIMESTAMP_MICROS {
        return timestamp_after_epoch(chrono::Duration::microseconds(value));
    }
    Some(Arc::new(value))
}
