//! PORT OF go-src/internal/s3select/parquet/reader.go (142 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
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
            Err(err) => {
                if s3lite_errkit::is_stream_end(&err) {
                    return Err(err);
                }
                return Err(errParquetParsingError(err).into());
            }
        };

        let mut kvs = jstream::KVS::default();
        for col in self.r.Columns() {
            let mut value: sql::any = None;
            if let Some(v) = nextRow.get(&col.FlatName()) {
                value = match convertFromAnnotation(col.Element(), v) {
                    Ok(v) => v,
                    Err(err) => return Err(errParquetParsingError(err).into()),
                };
            }
            kvs.0.push(jstream::KV { Key: col.FlatName(), Value: sql::AnyToJSON(&value) });
        }

        // Reuse destination if we can.
        let mut dstRec = match dst.and_then(|d| d.into_any().downcast::<jsonfmt::Record>().ok()) {
            Some(r) => r,
            None => Box::new(jsonfmt::Record::default()),
        };
        dstRec.SelectFormat = sql::SelectFmtParquet;
        dstRec.KVS = kvs;
        Ok(dstRec)
    }
}

// convertFromAnnotation - converts values based on the Parquet column's type
// annotations. LogicalType annotations if present override the deprecated
// ConvertedType annotations. Ref:
// https://github.com/apache/parquet-format/blob/master/LogicalTypes.md
pub fn convertFromAnnotation(se: Option<&parquettypes::SchemaElement>, v: &parquetgo::Value) -> Result<sql::any> {
    let se = match se {
        None => return Ok(v.to_any()),
        Some(se) => se,
    };

    let mut value: sql::any;
    match v {
        parquetgo::Value::Bytes(val) => {
            // TODO: only strings are supported in s3select output (not
            // binary arrays) - perhaps we need to check the annotation to
            // ensure it's UTF8 encoded.
            value = Some(Arc::new(String::from_utf8_lossy(val).into_owned()));
        }
        parquetgo::Value::Int96(val) => {
            // TODO: This is returned for the parquet INT96 type. We just
            // treat it same as []byte (but AWS S3 treats it as a large int)
            // - fix this later.
            value = Some(Arc::new(String::from_utf8_lossy(&val[..]).into_owned()));
        }
        parquetgo::Value::Int32(val) => {
            value = Some(Arc::new(*val as i64));
            if let Some(logicalType) = se.GetLogicalType() {
                if logicalType.IsSetDATE() {
                    value = Some(Arc::new(sql::FormatSQLTimestamp(chrono::DateTime::from_timestamp(60 * 60 * 24 * (*val as i64), 0).unwrap().fixed_offset())));
                }
            } else if se.GetConvertedType() == parquettypes::ConvertedType_DATE {
                value = Some(Arc::new(sql::FormatSQLTimestamp(chrono::DateTime::from_timestamp(60 * 60 * 24 * (*val as i64), 0).unwrap().fixed_offset())));
            }
        }
        parquetgo::Value::Int64(val) => {
            value = Some(Arc::new(*val));
            if let Some(logicalType) = se.GetLogicalType() {
                if let Some(ts) = logicalType.GetTIMESTAMP() {
                    let duration: chrono::Duration;
                    // Only support UTC normalized timestamps.
                    if ts.IsAdjustedToUTC {
                        if ts.Unit.IsSetNANOS() {
                            duration = chrono::Duration::nanoseconds(*val);
                        } else if ts.Unit.IsSetMILLIS() {
                            duration = chrono::Duration::milliseconds(*val);
                        } else if ts.Unit.IsSetMICROS() {
                            duration = chrono::Duration::microseconds(*val);
                        } else {
                            return Err(anyhow!("Invalid LogicalType annotation found"));
                        }
                        value = Some(Arc::new(sql::FormatSQLTimestamp((chrono::DateTime::from_timestamp(0, 0).unwrap() + duration).fixed_offset())));
                    }
                } else if se.GetConvertedType() == parquettypes::ConvertedType_TIMESTAMP_MILLIS {
                    let duration = chrono::Duration::milliseconds(*val);
                    value = Some(Arc::new(sql::FormatSQLTimestamp((chrono::DateTime::from_timestamp(0, 0).unwrap() + duration).fixed_offset())));
                } else if se.GetConvertedType() == parquettypes::ConvertedType_TIMESTAMP_MICROS {
                    let duration = chrono::Duration::microseconds(*val);
                    value = Some(Arc::new(sql::FormatSQLTimestamp((chrono::DateTime::from_timestamp(0, 0).unwrap() + duration).fixed_offset())));
                }
            }
        }
        parquetgo::Value::Float32(val) => {
            value = Some(Arc::new(*val as f64));
        }
        _ => {
            value = v.to_any();
        }
    }
    Ok(value)
}
