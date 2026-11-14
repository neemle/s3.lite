//! PORT OF go-src/internal/s3select/simdj/record.go (228 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use crate::vendor::csvparser as csv;
use crate::internal::s3select::json;
use crate::internal::s3select::jstream;
use crate::internal::s3select::sql;
use crate::vendor::simdjson;

// Record - is JSON record.
#[derive(Default, Clone)]
pub struct Record {
    // object
    pub object: simdjson::Object,
}

impl Record {
    // Get - gets the value for a column name.
    pub fn Get(&self, name: &str) -> Result<Option<Box<sql::Value>>> {
        let elem = self.object.FindKey(name, None);
        match elem {
            None => Ok(None),
            Some(elem) => iterToValue(elem.Iter).map(Some),
        }
    }

    // Reset the record.
    pub fn Reset(&mut self) {
        self.object = simdjson::Object::default();
    }

    // Clone the record and if possible use the destination provided.
    pub fn Clone(&self, dst: Option<Box<dyn sql::Record>>) -> Box<dyn sql::Record> {
        let mut other = match dst.and_then(|d| d.into_any().downcast::<Record>().ok()) {
            Some(o) => o,
            None => Box::new(Record::default()),
        };
        other.object = self.object.clone();
        other
    }

    // CloneTo clones the record to a json Record.
    // Values are only unmashaled on object level.
    pub fn CloneTo(&self, dst: Option<Box<json::Record>>) -> Result<Box<dyn sql::Record>> {
        let mut dst = match dst {
            None => Box::new(json::Record { SelectFormat: sql::SelectFmtJSON, ..Default::default() }),
            Some(d) => d,
        };
        sql::Record::Reset(&mut *dst);
        let elems = self.object.Parse(None)?;
        if dst.KVS.0.capacity() < elems.Elements.len() {
            dst.KVS = jstream::KVS(Vec::with_capacity(elems.Elements.len()));
        }
        for elem in elems.Elements.iter() {
            let v = match elem.Iter.MarshalJSON().and_then(|b| Ok(serde_json::from_slice::<serde_json::Value>(&b)?)) {
                Ok(v) => v,
                Err(err) => panic!("{}", err),
            };
            dst.KVS.0.push(jstream::KV {
                Key: elem.Name.clone(),
                Value: v,
            });
        }
        Ok(dst)
    }

    // Set - sets the value for a column name.
    pub fn Set(&self, name: &str, value: Box<sql::Value>) -> Result<Box<dyn sql::Record>> {
        let dst = self.CloneTo(None)?;
        dst.Set(name, value)
    }

    // WriteCSV - encodes to CSV data.
    pub fn WriteCSV(&self, writer: &mut dyn std::io::Write, opts: sql::WriteCSVOpts) -> Result<()> {
        let mut csvRecord: Vec<String> = Vec::with_capacity(10);
        let mut tmp = simdjson::Iter::default();
        let mut obj = self.object.clone();
        'allElems: loop {
            let (_, typ) = obj.NextElement(&mut tmp)?;
            let columnValue: String;
            match typ {
                simdjson::Type::Null
                | simdjson::Type::Float
                | simdjson::Type::Uint
                | simdjson::Type::Int
                | simdjson::Type::Bool
                | simdjson::Type::String => {
                    let val = tmp.StringCvt()?;
                    columnValue = val;
                }
                simdjson::Type::Object | simdjson::Type::Array => {
                    let b = tmp.MarshalJSON()?;
                    columnValue = String::from_utf8_lossy(&b).into_owned();
                }
                simdjson::Type::None => break 'allElems,
                _ => {
                    return Err(anyhow!("cannot marshal unhandled type: {}", typ.String()));
                }
            }
            csvRecord.push(columnValue);
        }
        let mut w = csv::NewWriter(writer);
        w.Comma = opts.FieldDelimiter;
        w.Quote = opts.Quote;
        w.QuoteEscape = opts.QuoteEscape;
        w.AlwaysQuote = opts.AlwaysQuote;
        w.Write(&csvRecord)?;
        w.Flush();
        w.Error()
    }

    // Raw - returns the underlying representation.
    pub fn Raw(&self) -> (sql::SelectObjectFormat, sql::any) {
        (sql::SelectFmtSIMDJSON, Some(Arc::new(self.object.clone())))
    }

    // WriteJSON - encodes to JSON data.
    pub fn WriteJSON(&self, writer: &mut dyn std::io::Write) -> Result<()> {
        let o = self.object.clone();
        let elems = o.Parse(None)?;
        let b = elems.MarshalJSON()?;
        writer.write_all(&b)?;
        Ok(())
    }

    // Replace the underlying buffer of json data.
    pub fn Replace(&mut self, k: sql::any) -> Result<()> {
        let v = match k.as_ref().and_then(|a| a.downcast_ref::<simdjson::Object>()) {
            Some(v) => v.clone(),
            None => return Err(anyhow!("cannot replace internal data in simd json record with type {}", "T")),
        };
        self.object = v;
        Ok(())
    }
}

impl sql::Record for Record {
    fn Get(&self, name: &str) -> Result<Option<Box<sql::Value>>> {
        Record::Get(self, name)
    }
    fn Set(self: Box<Self>, name: &str, value: Box<sql::Value>) -> Result<Box<dyn sql::Record>> {
        Record::Set(&self, name, value)
    }
    fn WriteCSV(&self, writer: &mut dyn std::io::Write, opts: sql::WriteCSVOpts) -> Result<()> {
        Record::WriteCSV(self, writer, opts)
    }
    fn WriteJSON(&self, writer: &mut dyn std::io::Write) -> Result<()> {
        Record::WriteJSON(self, writer)
    }
    fn Clone(&self, dst: Option<Box<dyn sql::Record>>) -> Box<dyn sql::Record> {
        Record::Clone(self, dst)
    }
    fn Reset(&mut self) {
        Record::Reset(self)
    }
    fn Raw(&self) -> (sql::SelectObjectFormat, sql::any) {
        Record::Raw(self)
    }
    fn Replace(&mut self, k: sql::any) -> Result<()> {
        Record::Replace(self, k)
    }
    fn into_any(self: Box<Self>) -> Box<dyn std::any::Any> {
        self
    }
}

pub fn iterToValue(iter: simdjson::Iter) -> Result<Box<sql::Value>> {
    match iter.Type() {
        simdjson::Type::String => {
            let v = iter.String()?;
            return Ok(sql::FromString(&v));
        }
        simdjson::Type::Float => {
            let v = iter.Float()?;
            return Ok(sql::FromFloat(v));
        }
        simdjson::Type::Int => {
            let v = iter.Int()?;
            return Ok(sql::FromInt(v));
        }
        simdjson::Type::Uint => {
            match iter.Int() {
                Err(err) => {
                    // Can't fit into int, convert to float.
                    let v = iter.Float()?;
                    return Ok(sql::FromFloat(v));
                }
                Ok(v) => {
                    return Ok(sql::FromInt(v));
                }
            }
        }
        simdjson::Type::Bool => {
            let v = iter.Bool()?;
            return Ok(sql::FromBool(v));
        }
        simdjson::Type::Null => {
            return Ok(sql::FromNull());
        }
        simdjson::Type::Object | simdjson::Type::Array => {
            let b = iter.MarshalJSON()?;
            return Ok(sql::FromBytes(b));
        }
        _ => {}
    }
    Err(anyhow!("iterToValue: unknown JSON type: {}", iter.Type().String()))
}

// NewRecord - creates new empty JSON record.
pub fn NewRecord(f: sql::SelectObjectFormat, obj: simdjson::Object) -> Record {
    Record { object: obj }
}
