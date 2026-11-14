//! PORT OF go-src/internal/s3select/csv/record.go (148 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use std::any::Any;
use std::io::Write;

use crate::internal::s3select::jstream;
use crate::internal::s3select::sql;
use crate::vendor::csvparser as csv; // github.com/minio/csvparser

// Copyright (c) 2015-2021 MinIO, Inc.
//
// This file is part of MinIO Object Storage stack
// (GNU AGPLv3, see original source header)

/// Record - is a CSV record.
#[derive(Debug, Clone, Default)]
pub struct Record {
    // columnNames / nameIndexMap are shared with the Reader (slices/maps in Go); Arc + make_mut here.
    pub columnNames: Arc<Vec<String>>,
    pub csvRecord: Vec<String>,
    pub nameIndexMap: Arc<HashMap<String, i64>>,
}

// NOTE(port): sql.Record is an interface; the trait is assumed to also carry `into_any` for the
// `dst.(*Record)` type assertions.
impl sql::Record for Record {
    /// Get - gets the value for a column name. CSV fields do not have any
    /// defined type (other than the default string). So this function
    /// always returns fields using sql.FromBytes so that the type
    /// specified/implied by the query can be used, or can be automatically
    /// converted based on the query.
    fn Get(&self, name: &str) -> Result<Option<Box<sql::Value>>> {
        let r = self;
        let found = r.nameIndexMap.get(name);
        let index = match found {
            None => {
                // Check if index.
                if let Some(after) = name.strip_prefix("_") {
                    let idx = match after.parse::<isize>() {
                        Ok(idx) => idx,
                        Err(_) => return Err(anyhow!("column {} not found", name)),
                    };
                    // The position count starts at 1.
                    let idx = idx - 1;
                    if idx >= r.csvRecord.len() as isize || idx < 0 {
                        // If field index > number of columns, return null
                        return Ok(Some(sql::FromNull()));
                    }
                    return Ok(Some(sql::FromBytes(r.csvRecord[idx as usize].as_bytes().to_vec())));
                }
                // TODO: Return Missing?
                return Err(anyhow!("column {} not found", name));
            }
            Some(index) => *index,
        };

        if index >= r.csvRecord.len() as i64 {
            // No value found for column 'name', hence return null
            // value
            return Ok(Some(sql::FromNull()));
        }

        Ok(Some(sql::FromBytes(r.csvRecord[index as usize].as_bytes().to_vec())))
    }

    /// Set - sets the value for a column name.
    fn Set(mut self: Box<Self>, name: &str, value: Box<sql::Value>) -> Result<Box<dyn sql::Record>> {
        Arc::make_mut(&mut self.columnNames).push(name.to_string());
        self.csvRecord.push(value.CSVString());
        // Go returns r itself.
        Ok(self)
    }

    /// Reset data in record.
    fn Reset(&mut self) {
        let r = self;
        if r.columnNames.len() > 0 {
            Arc::make_mut(&mut r.columnNames).truncate(0);
        }
        if r.csvRecord.len() > 0 {
            r.csvRecord.truncate(0);
        }
        if !r.nameIndexMap.is_empty() {
            Arc::make_mut(&mut r.nameIndexMap).clear();
        }
    }

    /// Clone the record.
    fn Clone(&self, dst: Option<Box<dyn sql::Record>>) -> Box<dyn sql::Record> {
        let r = self;
        let mut other: Box<Record> = match dst {
            Some(dst) => match dst.into_any().downcast::<Record>() {
                Ok(other) => other,
                Err(_) => Box::new(Record::default()),
            },
            None => Box::new(Record::default()),
        };
        if other.columnNames.len() > 0 {
            Arc::make_mut(&mut other.columnNames).truncate(0);
        }
        if other.csvRecord.len() > 0 {
            other.csvRecord.truncate(0);
        }
        Arc::make_mut(&mut other.columnNames).extend(r.columnNames.iter().cloned());
        other.csvRecord.extend(r.csvRecord.iter().cloned());
        other
    }

    /// WriteCSV - encodes to CSV data.
    fn WriteCSV(&self, writer: &mut dyn Write, opts: sql::WriteCSVOpts) -> Result<()> {
        let r = self;
        let mut w = csv::NewWriter(writer);
        w.Comma = opts.FieldDelimiter;
        w.AlwaysQuote = opts.AlwaysQuote;
        w.Quote = opts.Quote;
        w.QuoteEscape = opts.QuoteEscape;
        w.Write(&r.csvRecord)?;
        w.Flush();
        w.Error()
    }

    /// WriteJSON - encodes to JSON data.
    fn WriteJSON(&self, writer: &mut dyn Write) -> Result<()> {
        let r = self;
        let mut kvs: jstream::KVS = jstream::KVS(Vec::with_capacity(r.columnNames.len()));
        for (i, cn) in r.columnNames.iter().enumerate() {
            if i < r.csvRecord.len() {
                kvs.0.push(jstream::KV { Key: cn.clone(), Value: serde_json::Value::String(r.csvRecord[i].clone()) });
            }
        }
        // json.NewEncoder(writer).Encode(kvs) - KVS has a custom MarshalJSON; Encode appends '\n'.
        let b = kvs.MarshalJSON()?;
        writer.write_all(&b)?;
        writer.write_all(b"\n")?;
        Ok(())
    }

    /// Raw - returns the underlying data with format info.
    fn Raw(&self) -> (sql::SelectObjectFormat, sql::any) {
        let r = self;
        // TODO(port): Go returns the *Record itself, here a copy
        (sql::SelectFmtCSV, Some(Arc::new(r.clone())))
    }

    /// Replace - is not supported for CSV
    fn Replace(&mut self, _: sql::any) -> Result<()> {
        Err(anyhow!("Replace is not supported for CSV"))
    }

    fn into_any(self: Box<Self>) -> Box<dyn Any> {
        self
    }
}

/// NewRecord - creates new CSV record.
pub fn NewRecord() -> Record {
    Record::default()
}
