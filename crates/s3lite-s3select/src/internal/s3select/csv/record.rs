//! PORT OF go-src/internal/s3select/csv/record.go (148 lines)
#![warn(unused_must_use)]
use crate::prelude::*;

use std::any::Any;
use std::io::Write;

use crate::internal::s3select::jstream;
use crate::internal::s3select::sql;
use crate::vendor::csvparser as csv; // csvparser

// Copyright (c) 2015-2021 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
// (GNU AGPLv3, see original source header)

/// Record - is a CSV record.
#[derive(Debug, Clone, Default)]
pub struct Record {
    // columnNames / nameIndexMap are shared with the Reader (slices/maps in Go); Arc + make_mut here.
    pub column_names: Arc<Vec<String>>,
    pub csv_record: Vec<String>,
    pub name_index_map: Arc<HashMap<String, i64>>,
}

// NOTE(port): sql.Record is an interface; the trait is assumed to also carry `into_any` for the
// `dst.(*Record)` type assertions.
impl sql::Record for Record {
    /// Get - gets the value for a column name. CSV fields do not have any
    /// defined type (other than the default string). So this function
    /// always returns fields using sql.FromBytes so that the type
    /// specified/implied by the query can be used, or can be automatically
    /// converted based on the query.
    fn get_value(&self, name: &str) -> Result<Option<Box<sql::Value>>> {
        let record = self;
        let Some(&index) = record.name_index_map.get(name) else {
            return record.get_by_position(name);
        };
        Ok(Some(record.field_at(index)))
    }

    /// Set - sets the value for a column name.
    fn set(mut self: Box<Self>, name: &str, value: Box<sql::Value>) -> Result<Box<dyn sql::Record>> {
        Arc::make_mut(&mut self.column_names).push(name.to_string());
        self.csv_record.push(value.csv_string());
        // Go returns r itself.
        Ok(self)
    }

    /// Reset data in record.
    fn reset(&mut self) {
        let record = self;
        if !record.column_names.is_empty() {
            Arc::make_mut(&mut record.column_names).truncate(0);
        }
        if !record.csv_record.is_empty() {
            record.csv_record.truncate(0);
        }
        if !record.name_index_map.is_empty() {
            Arc::make_mut(&mut record.name_index_map).clear();
        }
    }

    /// Clone the record.
    fn duplicate(&self, destination: Option<Box<dyn sql::Record>>) -> Box<dyn sql::Record> {
        let record = self;
        let mut other = reuse_record(destination);
        if !other.column_names.is_empty() {
            Arc::make_mut(&mut other.column_names).truncate(0);
        }
        if !other.csv_record.is_empty() {
            other.csv_record.truncate(0);
        }
        Arc::make_mut(&mut other.column_names).extend(record.column_names.iter().cloned());
        other.csv_record.extend(record.csv_record.iter().cloned());
        other
    }

    /// WriteCSV - encodes to CSV data.
    fn write_csv(&self, writer: &mut dyn Write, options: sql::WriteCSVOpts) -> Result<()> {
        let record = self;
        let mut w = csv::new_writer(writer);
        w.comma = options.field_delimiter;
        w.always_quote = options.always_quote;
        w.quote = options.quote;
        w.quote_escape = options.quote_escape;
        w.write_from(&record.csv_record)?;
        w.flush_pending();
        w.error()
    }

    /// WriteJSON - encodes to JSON data.
    fn write_json(&self, writer: &mut dyn Write) -> Result<()> {
        let record = self;
        let mut kvs: jstream::KVS = jstream::KVS(Vec::with_capacity(record.column_names.len()));
        for (i, cn) in record.column_names.iter().enumerate() {
            if i < record.csv_record.len() {
                kvs.0.push(jstream::KV { key: cn.clone(), value: serde_json::Value::String(record.csv_record[i].clone()) });
            }
        }
        // json.NewEncoder(writer).Encode(kvs) - KVS has a custom MarshalJSON; Encode appends '\n'.
        let bytes = kvs.marshal_json()?;
        writer.write_all(&bytes)?;
        writer.write_all(b"\n")?;
        Ok(())
    }

    /// Raw - returns the underlying data with format info.
    fn raw(&self) -> (sql::SelectObjectFormat, sql::Any) {
        let record = self;
        // TODO(port): Go returns the *Record itself, here a copy
        (sql::SELECT_FMT_CSV, Some(Arc::new(record.clone())))
    }

    /// Replace - is not supported for CSV
    fn replace(&mut self, _: sql::Any) -> Result<()> {
        Err(anyhow!("Replace is not supported for CSV"))
    }

    fn into_any(self: Box<Self>) -> Box<dyn Any> {
        self
    }
}

impl Record {
    // the value of the field at `index`: null when the record has no such field
    fn field_at(&self, index: i64) -> Box<sql::Value> {
        if index >= self.csv_record.len() as i64 {
            // No value found for column 'name', hence return null
            // value
            return sql::from_null();
        }
        sql::from_bytes(self.csv_record[index as usize].as_bytes().to_vec())
    }

    // a column that is not in the name index: `_N` addresses the Nth field (counting from 1)
    fn get_by_position(&self, name: &str) -> Result<Option<Box<sql::Value>>> {
        // TODO: Return Missing?
        let Some(after) = name.strip_prefix("_") else {
            return Err(anyhow!("column {name} not found"));
        };
        let Ok(index) = after.parse::<isize>() else {
            return Err(anyhow!("column {name} not found"));
        };
        // The position count starts at 1.
        let index = index - 1;
        if index < 0 {
            // If field index > number of columns, return null
            return Ok(Some(sql::from_null()));
        }
        Ok(Some(self.field_at(index as i64)))
    }
}

/// reuseRecord - the record handed back by the caller when it is a csv Record, a new one otherwise.
pub(crate) fn reuse_record(destination: Option<Box<dyn sql::Record>>) -> Box<Record> {
    destination.and_then(|destination| destination.into_any().downcast::<Record>().ok()).unwrap_or_default()
}

/// NewRecord - creates new CSV record.
pub(crate) fn new_record() -> Record {
    Record::default()
}
