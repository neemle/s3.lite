//! PORT OF go-src/internal/s3select/parquet/reader.go (142 lines)
#![allow(unused, dead_code)] #![warn(unused_must_use)]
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
    pub Closer: Box<dyn crate::internal::s3select::ReadSeekCloser>,
    pub r: parquetgo::FileReader,
}

// NewParquetReader creates a Reader2 from a io.ReadSeekCloser.
pub fn NewParquetReader(rsc: Box<dyn crate::internal::s3select::ReadSeekCloser>, _: Option<&ReaderArgs>) -> Result<Reader> {
    let mut rsc = rsc;
    let fr = match (|| -> Result<parquetgo::FileReader> {
        // Load the whole content (the parquet reader works on an in-memory buffer).
        std::io::Seek::seek(&mut rsc, std::io::SeekFrom::Start(0))?;
        let mut buf: Vec<u8> = Vec::new();
        std::io::Read::read_to_end(&mut *rsc, &mut buf)?;
        parquetgo::NewFileReaderFromBytes(buf)
    })() {
        Ok(fr) => fr,
        Err(err) => return Err(errParquetParsingError(err).into()),
    };

    Ok(Reader { Closer: rsc, r: fr })
}

impl Reader {
    pub fn Close(&mut self) -> Result<()> {
        self.Closer.Close()
    }

    // Read returns io.EOF (as an anyhow error, see s3lite_rt::io::EOF) at end of input.
    pub fn Read(&mut self, dst: Option<Box<dyn sql::Record>>) -> Result<Box<dyn sql::Record>> {
        let nextRow = match self.r.NextRow() {
            Ok(r) => r,
            Err(err) if s3lite_errkit::is_stream_end(&err) => return Err(err),
            Err(err) => return Err(errParquetParsingError(err).into()),
        };

        let kvs = self.rowToKVS(&nextRow)?;

        // Reuse destination if we can.
        let mut dstRec = jsonfmt::reuseRecord(dst);
        dstRec.SelectFormat = sql::SelectFmtParquet;
        dstRec.KVS = kvs;
        Ok(dstRec)
    }

    // the record of one row: every column in schema order, null for the columns the row has no value for
    fn rowToKVS(&self, nextRow: &HashMap<String, parquetgo::Value>) -> Result<jstream::KVS> {
        let mut kvs = jstream::KVS::default();
        for col in self.r.Columns() {
            let mut value: sql::any = None;
            if let Some(v) = nextRow.get(&col.FlatName()) {
                value = convertFromAnnotation(col.Element(), v).map_err(errParquetParsingError)?;
            }
            kvs.0.push(jstream::KV { Key: col.FlatName(), Value: sql::AnyToJSON(&value) });
        }
        Ok(kvs)
    }
}

// convertFromAnnotation - converts values based on the Parquet column's type
// annotations. LogicalType annotations if present override the deprecated
// ConvertedType annotations. Ref:
// https://github.com/apache/parquet-format/blob/master/LogicalTypes.md
pub fn convertFromAnnotation(se: Option<&parquettypes::SchemaElement>, v: &parquetgo::Value) -> Result<sql::any> {
    let Some(se) = se else { return Ok(v.to_any()) };

    match v {
        // TODO: only strings are supported in s3select output (not
        // binary arrays) - perhaps we need to check the annotation to
        // ensure it's UTF8 encoded.
        parquetgo::Value::Bytes(val) => Ok(Some(Arc::new(String::from_utf8_lossy(val).into_owned()))),
        // TODO: This is returned for the parquet INT96 type. We just
        // treat it same as []byte (but AWS S3 treats it as a large int)
        // - fix this later.
        parquetgo::Value::Int96(val) => Ok(Some(Arc::new(String::from_utf8_lossy(&val[..]).into_owned()))),
        parquetgo::Value::Int32(val) => Ok(convertInt32(se, *val as i64)),
        parquetgo::Value::Int64(val) => convertInt64(se, *val),
        parquetgo::Value::Float32(val) => Ok(Some(Arc::new(*val as f64))),
        _ => Ok(v.to_any()),
    }
}

// an INT32 column: a DATE annotation makes it a timestamp (days since the epoch), otherwise it stays an integer
fn convertInt32(se: &parquettypes::SchemaElement, val: i64) -> sql::any {
    let isDate = match se.GetLogicalType() {
        Some(logicalType) => logicalType.IsSetDATE(),
        None => se.GetConvertedType() == parquettypes::ConvertedType_DATE,
    };
    if !isDate {
        return Some(Arc::new(val));
    }
    let date = chrono::DateTime::from_timestamp(60 * 60 * 24 * val, 0).unwrap().fixed_offset();
    Some(Arc::new(sql::FormatSQLTimestamp(date)))
}

// an INT64 column: a timestamp annotation makes it a timestamp, otherwise it stays an integer
fn convertInt64(se: &parquettypes::SchemaElement, val: i64) -> Result<sql::any> {
    let Some(logicalType) = se.GetLogicalType() else { return Ok(Some(Arc::new(val))) };
    match logicalType.GetTIMESTAMP() {
        Some(ts) => logicalTimestamp(&ts, val),
        None => Ok(convertedTimestamp(se, val)),
    }
}

// the timestamp (since the epoch) after `duration`, in the SQL timestamp format
fn timestampAfterEpoch(duration: chrono::Duration) -> sql::any {
    let at = (chrono::DateTime::from_timestamp(0, 0).unwrap() + duration).fixed_offset();
    Some(Arc::new(sql::FormatSQLTimestamp(at)))
}

// a TIMESTAMP logical type; only UTC normalized timestamps are supported, others stay integers.
fn logicalTimestamp(ts: &parquettypes::TimestampType, val: i64) -> Result<sql::any> {
    if !ts.IsAdjustedToUTC {
        return Ok(Some(Arc::new(val)));
    }
    let duration = if ts.Unit.IsSetNANOS() {
        chrono::Duration::nanoseconds(val)
    } else if ts.Unit.IsSetMILLIS() {
        chrono::Duration::milliseconds(val)
    } else if ts.Unit.IsSetMICROS() {
        chrono::Duration::microseconds(val)
    } else {
        return Err(anyhow!("Invalid LogicalType annotation found"));
    };
    Ok(timestampAfterEpoch(duration))
}

// the deprecated TIMESTAMP_MILLIS / TIMESTAMP_MICROS converted types
fn convertedTimestamp(se: &parquettypes::SchemaElement, val: i64) -> sql::any {
    let converted = se.GetConvertedType();
    if converted == parquettypes::ConvertedType_TIMESTAMP_MILLIS {
        return timestampAfterEpoch(chrono::Duration::milliseconds(val));
    }
    if converted == parquettypes::ConvertedType_TIMESTAMP_MICROS {
        return timestampAfterEpoch(chrono::Duration::microseconds(val));
    }
    Some(Arc::new(val))
}
